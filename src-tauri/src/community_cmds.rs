//! Commands of the community view: what still waits for an answer, on YouTube and
//! TikTok, read only.
//!
//! Each platform source loads a snapshot (a [`Community`]) into the app state. The
//! view -- pending items, summary, source status -- is always computed from the
//! snapshots by `sdp-core`, once, so both platforms follow the same rules. Nothing
//! here writes to YouTube or TikTok.

use std::collections::BTreeMap;
use std::sync::Mutex;

use chrono::{DateTime, Utc};
use sdp_core::{
    parse_tiktok, pending, ranking_inputs, summarize, Community, PendingItem, PendingSummary,
    Platform, Thread,
};
use secrecy::SecretString;
use serde::Serialize;
use tauri::State;

use crate::youtube::YoutubeClient;
use crate::{Analysis, CommandError};

/// Pages of 100 threads read from YouTube when the interface does not say (30
/// pages = 3000 threads = about 30 quota units).
const DEFAULT_YOUTUBE_PAGES: usize = 30;
const MAX_YOUTUBE_PAGES: usize = 200;

/// `origin` of the invented data.
const DEMO_ORIGIN: &str = "demo";

/// What one platform loaded.
struct Snapshot {
    community: Community,
    /// File name (TikTok), channel (YouTube) or `demo`.
    origin: String,
    loaded_at: DateTime<Utc>,
    /// When the source says its data was downloaded (TikTok file).
    downloaded_at: Option<DateTime<Utc>>,
    incomplete: bool,
    reason: Option<String>,
}

/// Snapshots by platform, shared by every command.
#[derive(Default)]
pub struct CommunityState(Mutex<BTreeMap<Platform, Snapshot>>);

impl CommunityState {
    /// Stores a platform's snapshot. Real data never shares the screen with the
    /// demo: loading a real source drops any demo platform first.
    fn set(&self, platform: Platform, snap: Snapshot) -> CommunityView {
        let mut guard = self.0.lock().unwrap_or_else(|p| p.into_inner());
        if snap.origin != DEMO_ORIGIN {
            guard.retain(|_, s| s.origin != DEMO_ORIGIN);
        }
        guard.insert(platform, snap);
        build_view(&guard)
    }

    /// Replaces a platform's comments with what an external source left. The data
    /// is stamped now; `origin` is the output file name, for display.
    pub fn load(&self, platform: Platform, community: Community, origin: String) {
        self.set(
            platform,
            Snapshot {
                community,
                origin,
                loaded_at: Utc::now(),
                downloaded_at: None,
                incomplete: false,
                reason: None,
            },
        );
    }

    /// Forgets every platform.
    fn clear(&self) {
        self.0.lock().unwrap_or_else(|p| p.into_inner()).clear();
    }

    fn view(&self) -> CommunityView {
        build_view(&self.0.lock().unwrap_or_else(|p| p.into_inner()))
    }

    fn threads(&self, platform: Option<Platform>) -> Vec<Thread> {
        let guard = self.0.lock().unwrap_or_else(|p| p.into_inner());
        guard
            .iter()
            .filter(|(p, _)| platform.is_none() || platform == Some(**p))
            .flat_map(|(_, s)| s.community.threads.iter().cloned())
            .collect()
    }
}

/// Where a platform's data comes from and how fresh it is.
#[derive(Debug, Serialize)]
pub struct SourceStatus {
    pub platform: Platform,
    pub origin: String,
    pub threads: usize,
    pub loaded_at: DateTime<Utc>,
    pub downloaded_at: Option<DateTime<Utc>>,
    pub incomplete: bool,
    pub reason: Option<String>,
}

/// Everything the "unanswered" screen needs, computed by the core.
#[derive(Debug, Serialize)]
pub struct CommunityView {
    pub items: Vec<PendingItem>,
    pub summary: PendingSummary,
    pub sources: Vec<SourceStatus>,
}

fn build_view(snaps: &BTreeMap<Platform, Snapshot>) -> CommunityView {
    let threads: Vec<Thread> = snaps
        .values()
        .flat_map(|s| s.community.threads.iter().cloned())
        .collect();
    let posts: Vec<_> = snaps
        .values()
        .flat_map(|s| s.community.posts.iter().cloned())
        .collect();
    let mut items = pending(&threads);
    // Newest first; the id breaks ties so the order is stable.
    items.sort_by(|a, b| {
        b.message
            .published_at
            .cmp(&a.message.published_at)
            .then(a.message.id.cmp(&b.message.id))
    });
    let summary = summarize(&items, &posts);
    let sources = snaps
        .iter()
        .map(|(platform, s)| SourceStatus {
            platform: *platform,
            origin: s.origin.clone(),
            threads: s.community.threads.len(),
            loaded_at: s.loaded_at,
            downloaded_at: s.downloaded_at,
            incomplete: s.incomplete,
            reason: s.reason.clone(),
        })
        .collect();
    CommunityView {
        items,
        summary,
        sources,
    }
}

/// Reads a TikTok file already in memory. `origin` is only its name, for display.
fn tiktok_snapshot(text: &str, origin: &str) -> Result<Snapshot, CommandError> {
    let imp = parse_tiktok(text)?;
    Ok(Snapshot {
        community: imp.community,
        origin: origin.to_string(),
        loaded_at: Utc::now(),
        downloaded_at: imp.downloaded_at,
        incomplete: false,
        reason: None,
    })
}

/// Loads the TikTok comments from a `tiktok.json` on disk.
#[tauri::command]
pub async fn import_tiktok_path(
    path: String,
    state: State<'_, CommunityState>,
) -> Result<CommunityView, CommandError> {
    let path = path.trim().trim_matches('"').to_string();
    if path.is_empty() {
        return Err(CommandError::BadInput(
            "falta la ruta del tiktok.json".into(),
        ));
    }
    let text = tokio::fs::read_to_string(&path)
        .await
        .map_err(|e| CommandError::BadInput(format!("no se pudo leer `{path}`: {e}")))?;
    let name = std::path::Path::new(&path)
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| path.clone());
    Ok(state.set(Platform::TikTok, tiktok_snapshot(&text, &name)?))
}

/// Loads the TikTok comments from the text of a file the user picked.
#[tauri::command]
pub async fn import_tiktok_text(
    text: String,
    name: String,
    state: State<'_, CommunityState>,
) -> Result<CommunityView, CommandError> {
    Ok(state.set(Platform::TikTok, tiktok_snapshot(&text, &name)?))
}

/// A channel id is `UC` plus 22 characters; a handle (`@name`) is not accepted by
/// the comments endpoint, so say so instead of failing with an opaque API error.
fn validate_channel_id(raw: &str) -> Result<String, CommandError> {
    let id = raw.trim();
    if id.is_empty() {
        return Err(CommandError::BadInput("falta el ID del canal".into()));
    }
    if id.starts_with('@') || id.contains('/') {
        return Err(CommandError::BadInput(
            "pegá el ID del canal (empieza con UC…), no el @nombre ni el link".into(),
        ));
    }
    Ok(id.to_string())
}

/// Reads the comments of a YouTube channel (read only, API key, no OAuth).
#[tauri::command]
pub async fn load_youtube_community(
    channel_id: String,
    api_key: String,
    max_pages: Option<usize>,
    state: State<'_, CommunityState>,
) -> Result<CommunityView, CommandError> {
    let channel_id = validate_channel_id(&channel_id)?;
    if api_key.trim().is_empty() {
        return Err(CommandError::BadInput(
            "falta la API key de YouTube Data v3".into(),
        ));
    }
    let pages = max_pages
        .unwrap_or(DEFAULT_YOUTUBE_PAGES)
        .clamp(1, MAX_YOUTUBE_PAGES);
    let client = YoutubeClient::new(SecretString::from(api_key.trim().to_string()))?;
    let fetch = client.fetch_community(&channel_id, pages).await?;
    tracing::info!(
        threads = fetch.community.threads.len(),
        pages = fetch.pages,
        incomplete = fetch.incomplete,
        "comentarios de YouTube leídos"
    );
    Ok(state.set(
        Platform::YouTube,
        Snapshot {
            community: fetch.community,
            origin: channel_id,
            loaded_at: Utc::now(),
            downloaded_at: None,
            incomplete: fetch.incomplete,
            reason: fetch.incomplete_reason,
        },
    ))
}

/// Replaces both platforms with invented data, to see the screen without keys.
#[tauri::command]
pub fn load_community_demo(state: State<'_, CommunityState>) -> CommunityView {
    let (youtube, tiktok) = demo::communities();
    // The demo carries its own invented clock, so its screen shows no real date.
    let now = demo::loaded_at();
    let snap = |community, origin: &str| Snapshot {
        community,
        origin: origin.to_string(),
        loaded_at: now,
        downloaded_at: None,
        incomplete: false,
        reason: None,
    };
    state.clear();
    state.set(Platform::YouTube, snap(youtube, DEMO_ORIGIN));
    state.set(Platform::TikTok, snap(tiktok, DEMO_ORIGIN))
}

/// The current view, without loading anything.
#[tauri::command]
pub fn community_view(state: State<'_, CommunityState>) -> CommunityView {
    state.view()
}

/// The commenter rankings (most and least active) over the loaded platforms, or
/// over one of them. Same computation the YouTube-only analysis uses.
#[tauri::command]
pub fn community_ranking(platform: Option<Platform>, state: State<'_, CommunityState>) -> Analysis {
    let threads = state.threads(platform);
    let (comments, people) = ranking_inputs(&threads, None);
    Analysis::build(&comments, &people, 5)
}

mod demo {
    //! Invented data: no real person, comment or video.

    use sdp_core::{Community, Message, Platform, Post, Thread};

    const BASE: i64 = 1_700_000_000; // an arbitrary instant, in seconds

    fn msg(
        id: &str,
        user: &str,
        name: &str,
        text: &str,
        ago_h: i64,
        likes: u64,
        mine: bool,
    ) -> Message {
        Message {
            id: id.into(),
            user: user.into(),
            display_name: name.into(),
            text: text.into(),
            published_at: chrono::DateTime::from_timestamp(BASE - ago_h * 3600, 0)
                .expect("valid timestamp"),
            likes,
            is_mine: mine,
            reply_to: None,
        }
    }

    fn thread(platform: Platform, post: &str, root: Message, replies: Vec<Message>) -> Thread {
        Thread {
            platform,
            post_id: post.into(),
            root,
            replies,
        }
    }

    pub(super) fn loaded_at() -> chrono::DateTime<chrono::Utc> {
        chrono::DateTime::from_timestamp(BASE, 0).expect("valid timestamp")
    }

    pub(super) fn communities() -> (Community, Community) {
        (youtube(), tiktok())
    }

    fn youtube() -> Community {
        let yt = Platform::YouTube;
        let posts = vec![
            Post {
                platform: yt,
                id: "yt1".into(),
                title: "Video de ejemplo 1".into(),
                url: None,
            },
            Post {
                platform: yt,
                id: "yt2".into(),
                title: "Video de ejemplo 2".into(),
                url: None,
            },
        ];
        let threads = vec![
            thread(yt, "yt1", msg("y1", "UC_ana", "Ana Demo", "Genial el capítulo, gracias por subirlo", 3, 4, false), vec![]),
            thread(yt, "yt1", msg("y2", "UC_beto", "Beto Demo", "¿Y si el protagonista le dice la verdad a su amiga? Creo que cambiaría el final", 9, 11, false), vec![]),
            thread(yt, "yt1", msg("y3", "UC_caro", "Caro Demo", "primero", 20, 0, false), vec![]),
            thread(yt, "yt2", msg("y4", "UC_dani", "Dani Demo", "la 4", 5, 1, false), vec![]),
            thread(yt, "yt2", msg("y5", "UC_eli", "Eli Demo", "Ninguna", 6, 0, false), vec![]),
            thread(yt, "yt2", msg("y6", "UC_fede", "Fede Demo", "[sin texto]", 30, 0, false), vec![]),
            thread(
                yt,
                "yt1",
                msg("y7", "UC_gus", "Gus Demo", "Cuándo sale la siguiente parte?", 50, 2, false),
                vec![
                    msg("y7a", "UC_canal", "Canal Demo", "Pronto, gracias por esperar", 40, 0, true),
                    msg("y7b", "UC_gus", "Gus Demo", "Genial, aviso a mis amigos", 10, 0, false),
                ],
            ),
            thread(
                yt,
                "yt1",
                msg("y8", "UC_hana", "Hana Demo", "Excelente edición", 60, 7, false),
                vec![msg("y8a", "UC_canal", "Canal Demo", "Gracias!", 55, 1, true)],
            ),
        ];
        Community { posts, threads }
    }

    fn tiktok() -> Community {
        let tk = Platform::TikTok;
        let posts = vec![
            Post {
                platform: tk,
                id: "tk1".into(),
                title: "Publicación de ejemplo 1 | Parte 4".into(),
                url: None,
            },
            Post {
                platform: tk,
                id: "tk2".into(),
                title: "Publicación de ejemplo 2 | Parte 7".into(),
                url: None,
            },
            Post {
                platform: tk,
                id: "tk3".into(),
                title: "Publicación de ejemplo 3 | Parte 12".into(),
                url: None,
            },
        ];
        let c = |post: &str, root: Message, replies: Vec<Message>| thread(tk, post, root, replies);
        let threads = vec![
            c("tk1", msg("t1", "ana_demo", "Ana", "jajajaja amo este", 2, 9, false), vec![]),
            c("tk1", msg("t2", "beto_demo", "Beto", "😭😭😭", 4, 3, false), vec![]),
            c("tk1", msg("t3", "caro_demo", "Caro", "[sin texto: sticker, GIF o imagen]", 5, 0, false), vec![]),
            c("tk1", msg("t4", "dani_demo", "Dani", "segundo", 7, 0, false), vec![]),
            c("tk1", msg("t5", "eli_demo", "Eli", "sube más porfa, no me dejes así", 8, 12, false), vec![]),
            c("tk1", msg("t6", "fede_demo", "Fede", "quiero ver yaoi", 9, 1, false), vec![]),
            c("tk2", msg("t7", "gus_demo", "Gus", "No entiendo por qué ella no le dijo la verdad desde el principio, habría evitado todo", 11, 15, false), vec![]),
            c("tk2", msg("t8", "hana_demo", "Hana", "la 2", 12, 0, false), vec![]),
            c("tk2", msg("t9", "ivan_demo", "Iván", "me gustó mucho cómo termina esta parte, el final me dejó pensando", 14, 6, false), vec![]),
            c("tk2", msg("t10", "ana_demo", "Ana", "gracias por responder jaja", 15, 2, false), vec![]),
            c(
                "tk2",
                msg("t11", "juli_demo", "Juli", "¿Hay más partes de esta historia?", 30, 1, false),
                vec![
                    msg("t11a", "own_account", "Own Account", "Sí, esta semana sale otra", 26, 0, true),
                    msg("t11b", "juli_demo", "Juli", "Y cuándo exactamente? Quiero verla apenas salga", 3, 0, false),
                ],
            ),
            c(
                "tk3",
                msg("t12", "own_account", "Own Account", "Gracias por ver, díganme qué parte les gustó más", 80, 5, true),
                vec![msg("t12a", "kari_demo", "Kari", "La escena de la lluvia, me hizo llorar", 70, 1, false)],
            ),
            c("tk3", msg("t13", "beto_demo", "Beto", "que bueno 🔥", 20, 0, false), vec![]),
            c("tk3", msg("t14", "luna_demo", "Luna", "primero!!", 22, 0, false), vec![]),
            c("tk3", msg("t15", "beto_demo", "Beto", "Esperaba otra cosa del final, pero igual está bien armado el episodio", 25, 4, false), vec![]),
            c(
                "tk3",
                msg("t16", "mia_demo", "Mía", "genial", 90, 0, false),
                vec![msg("t16a", "own_account", "Own Account", "Gracias Mía!", 88, 0, true)],
            ),
            c("tk3", msg("t17", "nico_demo", "Nico", "ya", 35, 0, false), vec![]),
        ];
        Community { posts, threads }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sdp_core::{ContentCategory, PendingKind};

    fn demo_state() -> CommunityState {
        let state = CommunityState::default();
        let (youtube, tiktok) = demo::communities();
        for (platform, community) in [(Platform::YouTube, youtube), (Platform::TikTok, tiktok)] {
            state.set(
                platform,
                Snapshot {
                    community,
                    origin: DEMO_ORIGIN.into(),
                    loaded_at: Utc::now(),
                    downloaded_at: None,
                    incomplete: false,
                    reason: None,
                },
            );
        }
        state
    }

    #[test]
    fn demo_covers_every_kind_and_category() {
        let view = demo_state().view();
        let kinds: Vec<_> = view.summary.by_kind.iter().map(|t| t.key).collect();
        assert_eq!(
            kinds,
            [
                PendingKind::New,
                PendingKind::FollowUp,
                PendingKind::ReplyToMine
            ]
        );
        let cats: std::collections::HashSet<_> =
            view.summary.by_content.iter().map(|t| t.key).collect();
        assert_eq!(
            cats.len(),
            8,
            "the demo should show all eight categories: {cats:?}"
        );
        assert!(cats.contains(&ContentCategory::Ships));
        assert_eq!(view.summary.by_platform.len(), 2);
        assert_eq!(view.sources.len(), 2);
        assert!(!view.summary.repeaters.is_empty());
    }

    #[test]
    fn view_is_newest_first_and_consistent_with_the_summary() {
        let view = demo_state().view();
        assert_eq!(view.items.len(), view.summary.total);
        assert!(view
            .items
            .windows(2)
            .all(|w| w[0].message.published_at >= w[1].message.published_at));
    }

    #[test]
    fn view_without_sources_is_empty() {
        let view = CommunityState::default().view();
        assert!(view.items.is_empty() && view.sources.is_empty());
        assert_eq!(view.summary.total, 0);
    }

    fn real(origin: &str, community: Community) -> Snapshot {
        Snapshot {
            community,
            origin: origin.into(),
            loaded_at: Utc::now(),
            downloaded_at: None,
            incomplete: false,
            reason: None,
        }
    }

    #[test]
    fn replacing_a_platform_keeps_the_other() {
        let (youtube, tiktok) = demo::communities();
        let state = CommunityState::default();
        state.set(Platform::YouTube, real("UCchannel", youtube));
        state.set(Platform::TikTok, real("first.json", tiktok));
        let view = state.set(Platform::TikTok, real("second.json", Community::default()));
        assert_eq!(view.sources.len(), 2);
        assert!(view.items.iter().all(|i| i.platform == Platform::YouTube));
        let tiktok_src = view.sources.iter().find(|s| s.platform == Platform::TikTok);
        assert_eq!(tiktok_src.unwrap().origin, "second.json");
    }

    #[test]
    fn loading_a_real_source_drops_the_demo() {
        let state = demo_state();
        let real = Snapshot {
            community: Community::default(),
            origin: "tiktok.json".into(),
            loaded_at: Utc::now(),
            downloaded_at: None,
            incomplete: false,
            reason: None,
        };
        let view = state.set(Platform::TikTok, real);
        assert_eq!(
            view.sources.len(),
            1,
            "demo YouTube must not stay next to real TikTok"
        );
        assert_eq!(view.sources[0].origin, "tiktok.json");
    }

    #[test]
    fn threads_can_be_filtered_by_platform() {
        let state = demo_state();
        let all = state.threads(None).len();
        let yt = state.threads(Some(Platform::YouTube)).len();
        let tk = state.threads(Some(Platform::TikTok)).len();
        assert_eq!(all, yt + tk);
        assert!(yt > 0 && tk > 0);
    }

    #[test]
    fn tiktok_snapshot_rejects_garbage() {
        assert!(tiktok_snapshot("not json", "x").is_err());
        assert!(tiktok_snapshot(r#"{"a":1}"#, "x").is_err());
    }

    #[test]
    fn channel_id_validation() {
        assert_eq!(validate_channel_id("  UCabc  ").unwrap(), "UCabc");
        assert!(validate_channel_id("").is_err());
        assert!(validate_channel_id("@canal").is_err());
        assert!(validate_channel_id("https://youtube.com/channel/UCabc").is_err());
    }
}
