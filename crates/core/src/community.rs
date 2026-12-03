//! Community model shared by every platform (YouTube, TikTok) and the logic
//! that decides which comments still wait for an answer.
//!
//! The platform sources (the YouTube client, the TikTok importer) only map their
//! data into [`Thread`]s. Everything else -- "unanswered", the kind of each
//! pending item, its content category, the summaries and the rankings -- is
//! computed here once, so both platforms follow exactly the same rules.
//! Pure domain: no network, no I/O.

use std::collections::{BTreeMap, HashMap, HashSet};

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use crate::models::{Comment, Commenter};

/// Where a comment lives.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Platform {
    YouTube,
    TikTok,
}

impl Platform {
    /// Stable lowercase key (same as the serde name).
    pub fn key(self) -> &'static str {
        match self {
            Platform::YouTube => "youtube",
            Platform::TikTok => "tiktok",
        }
    }
}

/// A video (YouTube) or post (TikTok) that received comments.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Post {
    pub platform: Platform,
    pub id: String,
    /// Title (YouTube) or description (TikTok). May be empty.
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub url: Option<String>,
}

/// One message: a top-level comment or a reply, on any platform.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Message {
    pub id: String,
    /// Stable handle or channel id of the author.
    pub user: String,
    /// Name shown next to the message (may equal `user`).
    #[serde(default)]
    pub display_name: String,
    pub text: String,
    pub published_at: DateTime<Utc>,
    #[serde(default)]
    pub likes: u64,
    /// `true` when the message was written by the observed account.
    #[serde(default)]
    pub is_mine: bool,
    /// Id of the reply this one answers (TikTok only), when it is not the root.
    #[serde(default)]
    pub reply_to: Option<String>,
}

/// A top-level comment with all the replies it received.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Thread {
    pub platform: Platform,
    pub post_id: String,
    pub root: Message,
    #[serde(default)]
    pub replies: Vec<Message>,
}

/// Everything one platform source returns.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Community {
    pub posts: Vec<Post>,
    pub threads: Vec<Thread>,
}

/// Why a message is waiting for an answer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PendingKind {
    /// A top-level comment that has no reply of ours.
    New,
    /// We already answered in the thread and the other person wrote after us.
    FollowUp,
    /// Somebody replied to a comment we wrote ourselves, and we did not answer after.
    ReplyToMine,
}

/// What the message says. Exactly one per pending item; the order of the
/// variants is the order the rules are tried in [`classify_content`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ContentCategory {
    /// Sticker, GIF or image without text.
    Sticker,
    OnlyEmojis,
    /// "first", "second": arrived early.
    FirstSecond,
    /// Asks for couples ("yaoi", "ship", "name x name"...).
    Ships,
    /// Asks for more or asks when the next one comes out.
    AsksMore,
    /// Praise, laughter, thanks.
    Praise,
    /// 12 characters or fewer.
    Short,
    /// Opinion, doubt or question: everything else.
    Opinion,
}

/// A message that still waits for an answer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PendingItem {
    pub platform: Platform,
    pub post_id: String,
    /// Id of the top-level comment of the thread.
    pub thread_id: String,
    pub kind: PendingKind,
    pub content: ContentCategory,
    pub message: Message,
    /// Text of the top-level comment when the pending message is a reply.
    pub root_text: Option<String>,
    /// Our latest reply in the thread, when there is one.
    pub my_last_reply: Option<String>,
    /// Messages in the thread, root included.
    pub thread_len: usize,
}

/// Computes every message that waits for an answer.
///
/// - A top-level comment that is not ours and has no reply of ours: [`PendingKind::New`].
/// - A top-level comment that is not ours, where we answered: each reply from
///   others written after our last reply is a [`PendingKind::FollowUp`].
/// - A top-level comment that is ours: each reply from others with no later reply
///   of ours is a [`PendingKind::ReplyToMine`].
///
/// Dates decide the order (replies may come newest first). Result order: by
/// thread as given, then by date inside the thread.
pub fn pending(threads: &[Thread]) -> Vec<PendingItem> {
    let mut out = Vec::new();
    for t in threads {
        let mine: Vec<&Message> = t.replies.iter().filter(|r| r.is_mine).collect();
        let my_last = mine
            .iter()
            .max_by_key(|m| m.published_at)
            .map(|m| m.text.clone());
        let thread_len = 1 + t.replies.len();
        let mut push = |m: &Message, kind: PendingKind, is_root: bool| {
            out.push(PendingItem {
                platform: t.platform,
                post_id: t.post_id.clone(),
                thread_id: t.root.id.clone(),
                kind,
                content: classify_content(&m.text),
                message: m.clone(),
                root_text: (!is_root).then(|| t.root.text.clone()),
                my_last_reply: my_last.clone(),
                thread_len,
            });
        };
        let mut others: Vec<&Message> = t.replies.iter().filter(|r| !r.is_mine).collect();
        others.sort_by_key(|r| r.published_at);

        if t.root.is_mine {
            for r in others {
                if !mine.iter().any(|m| m.published_at > r.published_at) {
                    push(r, PendingKind::ReplyToMine, false);
                }
            }
        } else if mine.is_empty() {
            push(&t.root, PendingKind::New, true);
        } else {
            let last = mine
                .iter()
                .map(|m| m.published_at)
                .max()
                .expect("mine is not empty");
            for r in others {
                if r.published_at > last {
                    push(r, PendingKind::FollowUp, false);
                }
            }
        }
    }
    out
}

// ---------------------------------------------------------------------------
// Content classification
// ---------------------------------------------------------------------------

/// Longest text (in characters) that counts as [`ContentCategory::Short`].
pub const SHORT_MAX_CHARS: usize = 12;

/// Lowercase, no accents, punctuation turned into spaces, spaces collapsed.
pub fn normalize(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars().flat_map(char::to_lowercase) {
        let c = match c {
            'á' | 'à' | 'ä' | 'â' => 'a',
            'é' | 'è' | 'ë' | 'ê' => 'e',
            'í' | 'ì' | 'ï' | 'î' => 'i',
            'ó' | 'ò' | 'ö' | 'ô' => 'o',
            'ú' | 'ù' | 'ü' | 'û' => 'u',
            other => other,
        };
        if c.is_alphanumeric() {
            out.push(c);
        } else if !out.ends_with(' ') {
            out.push(' ');
        }
    }
    out.trim().to_string()
}

/// Collapses runs of three or more equal characters into one ("graciassss" ->
/// "gracias", "primerooooo" -> "primero"). Two in a row are kept: Spanish has
/// legitimate doubles ("jaja", "xdd" still match by prefix anyway).
fn squeeze(text: &str) -> String {
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::with_capacity(text.len());
    let mut i = 0;
    while i < chars.len() {
        let mut j = i;
        while j < chars.len() && chars[j] == chars[i] {
            j += 1;
        }
        let run = j - i;
        for _ in 0..(if run >= 3 { 1 } else { run }) {
            out.push(chars[i]);
        }
        i = j;
    }
    out
}

fn is_emoji_char(c: char) -> bool {
    matches!(c as u32,
        0x1F000..=0x1FAFF   // emoticons, symbols, flags, extended pictographs
        | 0x2190..=0x21FF   // arrows (↩, ↔...)
        | 0x2300..=0x23FF   // misc technical (⌚, ⏰...)
        | 0x2600..=0x27BF   // misc symbols and dingbats (❤, ✨...)
        | 0x2B00..=0x2BFF   // stars and arrows (⭐, ⬆...)
        | 0x00A9 | 0x00AE | 0x203C | 0x2049 | 0x2122 | 0x3030 | 0x303D
        | 0x200D            // zero width joiner
        | 0xFE0F            // variation selector
        | 0x20E3            // keycap
    )
}

fn only_emojis(text: &str) -> bool {
    let mut seen = false;
    for c in text.chars() {
        if is_emoji_char(c) {
            // The joiner and the selector alone do not count as an emoji.
            seen |= !matches!(c as u32, 0x200D | 0xFE0F | 0x20E3);
        } else if !(c.is_whitespace() || matches!(c, '!' | '?' | '.' | ',' | '¡' | '¿' | '~')) {
            return false;
        }
    }
    seen
}

fn is_sticker(text: &str) -> bool {
    let t = text.trim();
    t.is_empty() || t.to_lowercase().starts_with("[sin texto")
}

fn is_first_second(norm: &str) -> bool {
    let words: Vec<&str> = norm.split(' ').collect();
    words.len() <= 5
        && words.iter().any(|w| {
            w.starts_with("primer")
                || w.starts_with("segund")
                || w.starts_with("sugund")
                || w.starts_with("tercer")
                || w.starts_with("tempran")
                || *w == "first"
                || *w == "second"
        })
}

fn is_ship_request(norm: &str) -> bool {
    const TERMS: &[&str] = &[
        "yaoi", "yuri", "shonenai", "ship", "shipp", "shippeo", "shipear",
    ];
    let words: Vec<&str> = norm.split(' ').collect();
    if words.iter().any(|w| TERMS.contains(w)) {
        return true;
    }
    // "name x name": a lone "x" between two real words, in a short text.
    words.len() <= 8
        && words
            .windows(3)
            .any(|w| w[1] == "x" && w[0].chars().count() >= 3 && w[2].chars().count() >= 3)
}

fn asks_more(norm: &str) -> bool {
    let padded = format!(" {norm} ");
    let words: HashSet<&str> = norm.split(' ').collect();
    let has = |ws: &[&str]| ws.iter().any(|w| words.contains(w));
    if has(&[
        "quiero", "queremos", "necesito", "espero", "ojala", "pido", "pedimos",
    ]) && has(&[
        "mas",
        "continuacion",
        "siguiente",
        "parte",
        "capitulo",
        "capitulos",
        "proximo",
        "proxima",
        "episodio",
    ]) {
        return true;
    }
    if has(&[
        "sube", "subi", "subas", "subir", "saca", "haz", "haga", "hagan",
    ]) && has(&["mas"])
    {
        return true;
    }
    [
        " cuando sale ",
        " cuando salen ",
        " cuando sube ",
        " cuando suben ",
        " cuando subes ",
        " cuando subis ",
        " cuando viene ",
        " cuando vendra ",
        " cuando continua ",
        " cuando sigue ",
        " cuando habra ",
        " cuando hay ",
        " cuando va a ",
        " cuando la parte ",
        " cuando el proximo ",
        " cuando el siguiente ",
        " mas capitulos ",
        " mas partes ",
        " mas episodios ",
        " mas videos ",
        " mas de esto ",
        " haya mas ",
        " hay mas ",
        " hagan mas ",
        " que duren ",
        " que dure ",
        " continuacion ",
        " continua ",
        " continuara ",
        " siguiente ",
        " proxima parte ",
        " proximo capitulo ",
        " proximo episodio ",
        " sigue ",
        " otra parte ",
        " otro capitulo ",
        " otro cap ",
        " nuevo cap ",
        " nuevo capitulo ",
        " nueva parte ",
        " avisenme ",
        " avisame ",
    ]
    .iter()
    .any(|p| padded.contains(p))
}

/// Praise needs a short message: a long text that happens to say "me gusta" is
/// an opinion.
const PRAISE_MAX_WORDS: usize = 8;

fn is_praise(text: &str, norm: &str) -> bool {
    if text.contains('?') || norm.split(' ').count() > PRAISE_MAX_WORDS {
        return false;
    }
    const WORDS: &[&str] = &[
        "gracias",
        "genial",
        "excelente",
        "increible",
        "hermoso",
        "hermosa",
        "ermoso",
        "ermosa",
        "fan",
        "diva",
        "god",
        "peak",
        "siu",
        "vamo",
        "vamos",
        "buenos",
        "buenas",
        "mejores",
        "divertido",
        "divertidos",
        "divertida",
        "amor",
        "lindo",
        "linda",
        "crack",
        "epico",
        "epica",
        "brutal",
        "wow",
        "buenisimo",
        "buenisima",
        "bueno",
        "buena",
        "buen",
        "bien",
        "amo",
        "encanta",
        "encanto",
        "mejor",
        "perfecto",
        "perfecta",
        "felicidades",
        "fire",
        "best",
        "top",
        "gran",
        "xd",
        "lol",
        "jaja",
    ];
    const PREFIXES: &[&str] = &[
        "jaj", "jej", "jij", "joj", "jsj", "haha", "kkk", "xdd", "ajaj",
    ];
    norm.split(' ')
        .any(|w| WORDS.contains(&w) || PREFIXES.iter().any(|p| w.starts_with(p)))
}

/// Classifies one message by what it says. The first rule that matches wins:
/// sticker, only emojis, first/second, ships, asks more, praise, short, opinion.
pub fn classify_content(text: &str) -> ContentCategory {
    if is_sticker(text) {
        return ContentCategory::Sticker;
    }
    if only_emojis(text) {
        return ContentCategory::OnlyEmojis;
    }
    let norm = squeeze(&normalize(text));
    if is_first_second(&norm) {
        return ContentCategory::FirstSecond;
    }
    if is_ship_request(&norm) {
        return ContentCategory::Ships;
    }
    if asks_more(&norm) {
        return ContentCategory::AsksMore;
    }
    if is_praise(text, &norm) {
        return ContentCategory::Praise;
    }
    if text.trim().chars().count() <= SHORT_MAX_CHARS {
        return ContentCategory::Short;
    }
    ContentCategory::Opinion
}

// ---------------------------------------------------------------------------
// Summaries
// ---------------------------------------------------------------------------

/// A key and how many items have it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Tally<K> {
    pub key: K,
    pub count: usize,
}

/// Pending items of one post.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PostPending {
    pub platform: Platform,
    pub post_id: String,
    pub title: String,
    pub url: Option<String>,
    pub count: usize,
}

/// A person with several pending messages.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Repeater {
    pub platform: Platform,
    pub user: String,
    pub display_name: String,
    pub count: usize,
}

/// Numbers the interface shows next to the pending list.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PendingSummary {
    pub total: usize,
    pub people: usize,
    pub posts: usize,
    pub by_platform: Vec<Tally<Platform>>,
    pub by_kind: Vec<Tally<PendingKind>>,
    pub by_content: Vec<Tally<ContentCategory>>,
    /// Most pending first, then platform and id.
    pub by_post: Vec<PostPending>,
    /// People with two or more pending messages, most first.
    pub repeaters: Vec<Repeater>,
}

fn tally<K: Ord + Copy>(keys: impl Iterator<Item = K>) -> Vec<Tally<K>> {
    let mut map: BTreeMap<K, usize> = BTreeMap::new();
    for k in keys {
        *map.entry(k).or_default() += 1;
    }
    map.into_iter()
        .map(|(key, count)| Tally { key, count })
        .collect()
}

/// Summarises a list of pending items. `posts` supplies titles and links.
pub fn summarize(items: &[PendingItem], posts: &[Post]) -> PendingSummary {
    let info: HashMap<(Platform, &str), &Post> = posts
        .iter()
        .map(|p| ((p.platform, p.id.as_str()), p))
        .collect();

    let mut per_post: HashMap<(Platform, &str), usize> = HashMap::new();
    let mut per_person: HashMap<(Platform, &str), (usize, &str)> = HashMap::new();
    for it in items {
        *per_post
            .entry((it.platform, it.post_id.as_str()))
            .or_default() += 1;
        let e = per_person
            .entry((it.platform, it.message.user.as_str()))
            .or_insert((0, it.message.display_name.as_str()));
        e.0 += 1;
    }

    let mut by_post: Vec<PostPending> = per_post
        .into_iter()
        .map(|((platform, id), count)| {
            let p = info.get(&(platform, id));
            PostPending {
                platform,
                post_id: id.to_string(),
                title: p.map(|p| p.title.clone()).unwrap_or_default(),
                url: p.and_then(|p| p.url.clone()),
                count,
            }
        })
        .collect();
    by_post.sort_by(|a, b| {
        b.count
            .cmp(&a.count)
            .then(a.platform.cmp(&b.platform))
            .then(a.post_id.cmp(&b.post_id))
    });

    let mut repeaters: Vec<Repeater> = per_person
        .iter()
        .filter(|(_, (n, _))| *n >= 2)
        .map(|((platform, user), (count, name))| Repeater {
            platform: *platform,
            user: (*user).to_string(),
            display_name: (*name).to_string(),
            count: *count,
        })
        .collect();
    repeaters.sort_by(|a, b| {
        b.count
            .cmp(&a.count)
            .then(a.platform.cmp(&b.platform))
            .then(a.user.cmp(&b.user))
    });

    PendingSummary {
        total: items.len(),
        people: per_person.len(),
        posts: by_post.len(),
        by_platform: tally(items.iter().map(|i| i.platform)),
        by_kind: tally(items.iter().map(|i| i.kind)),
        by_content: tally(items.iter().map(|i| i.content)),
        by_post,
        repeaters,
    }
}

// ---------------------------------------------------------------------------
// Rankings across platforms
// ---------------------------------------------------------------------------

/// Id used for a person in the ranking: the same handle on two platforms is two
/// different identities.
pub fn person_key(platform: Platform, user: &str) -> String {
    format!("{}:{user}", platform.key())
}

/// Turns the messages of other people (replies included, ours excluded) into the
/// inputs of [`crate::rank_commenters`], so the existing rankings work on any
/// platform, or on all of them at once when `platform` is `None`.
pub fn ranking_inputs(
    threads: &[Thread],
    platform: Option<Platform>,
) -> (Vec<Comment>, Vec<Commenter>) {
    let mut comments = Vec::new();
    let mut people: BTreeMap<String, Commenter> = BTreeMap::new();
    for t in threads
        .iter()
        .filter(|t| platform.is_none() || platform == Some(t.platform))
    {
        for m in std::iter::once(&t.root)
            .chain(t.replies.iter())
            .filter(|m| !m.is_mine)
        {
            let key = person_key(t.platform, &m.user);
            people.entry(key.clone()).or_insert_with(|| Commenter {
                channel_id: key.clone(),
                display_name: if m.display_name.is_empty() {
                    format!("@{}", m.user)
                } else {
                    format!("{} (@{})", m.display_name, m.user)
                },
                profile_image_url: None,
                channel_url: None,
            });
            comments.push(Comment {
                id: m.id.clone(),
                video_id: t.post_id.clone(),
                author_channel_id: key,
                text: m.text.clone(),
                like_count: m.likes,
                published_at: m.published_at,
            });
        }
    }
    (comments, people.into_values().collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(minute: u32) -> DateTime<Utc> {
        format!("2026-12-01T10:{minute:02}:00Z").parse().unwrap()
    }

    fn msg(id: &str, user: &str, text: &str, minute: u32, mine: bool) -> Message {
        Message {
            id: id.into(),
            user: user.into(),
            display_name: user.to_uppercase(),
            text: text.into(),
            published_at: at(minute),
            likes: 0,
            is_mine: mine,
            reply_to: None,
        }
    }

    fn thread(root: Message, replies: Vec<Message>) -> Thread {
        Thread {
            platform: Platform::TikTok,
            post_id: "p1".into(),
            root,
            replies,
        }
    }

    #[test]
    fn root_without_our_reply_is_new() {
        let t = thread(msg("c1", "ana", "hola", 1, false), vec![]);
        let items = pending(&[t]);
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].kind, PendingKind::New);
        assert_eq!(items[0].message.id, "c1");
        assert_eq!(items[0].root_text, None);
    }

    #[test]
    fn root_with_replies_only_from_others_is_still_new() {
        let t = thread(
            msg("c1", "ana", "hola", 1, false),
            vec![msg("r1", "beto", "yo tambien", 2, false)],
        );
        let items = pending(&[t]);
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].message.id, "c1");
    }

    #[test]
    fn answered_thread_is_not_pending() {
        let t = thread(
            msg("c1", "ana", "hola", 1, false),
            vec![msg("r1", "yo", "gracias", 2, true)],
        );
        assert!(pending(&[t]).is_empty());
    }

    #[test]
    fn reply_after_our_answer_is_follow_up() {
        let t = thread(
            msg("c1", "ana", "hola", 1, false),
            vec![
                msg("r2", "ana", "y la parte 2?", 5, false),
                msg("r1", "yo", "gracias", 2, true),
            ],
        );
        let items = pending(&[t]);
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].kind, PendingKind::FollowUp);
        assert_eq!(items[0].message.id, "r2");
        assert_eq!(items[0].root_text.as_deref(), Some("hola"));
        assert_eq!(items[0].my_last_reply.as_deref(), Some("gracias"));
        assert_eq!(items[0].thread_len, 3);
    }

    #[test]
    fn reply_before_our_answer_is_not_pending() {
        let t = thread(
            msg("c1", "ana", "hola", 1, false),
            vec![
                msg("r1", "beto", "yo tambien", 2, false),
                msg("r2", "yo", "gracias a los dos", 3, true),
            ],
        );
        assert!(pending(&[t]).is_empty());
    }

    #[test]
    fn reply_to_our_own_comment_is_pending_until_we_answer_after_it() {
        let t = thread(
            msg("c1", "yo", "gracias por ver", 1, true),
            vec![
                msg("r1", "ana", "de nada", 2, false),
                msg("r2", "yo", "jaja", 3, true),
                msg("r3", "beto", "tambien gracias", 4, false),
            ],
        );
        let items = pending(&[t]);
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].kind, PendingKind::ReplyToMine);
        assert_eq!(items[0].message.id, "r3");
    }

    #[test]
    fn our_own_comment_without_replies_is_not_pending() {
        let t = thread(msg("c1", "yo", "gracias por ver", 1, true), vec![]);
        assert!(pending(&[t]).is_empty());
    }

    #[test]
    fn date_decides_not_array_order() {
        // Replies listed newest first, as TikTok returns them.
        let t = thread(
            msg("c1", "ana", "hola", 1, false),
            vec![
                msg("r2", "yo", "segunda respuesta", 9, true),
                msg("r1", "yo", "primera respuesta", 2, true),
            ],
        );
        assert!(pending(&[t]).is_empty());
    }

    #[test]
    fn follow_ups_come_in_date_order() {
        let t = thread(
            msg("c1", "ana", "hola", 1, false),
            vec![
                msg("r3", "ana", "tres", 8, false),
                msg("r1", "yo", "uno", 2, true),
                msg("r2", "ana", "dos", 5, false),
            ],
        );
        let ids: Vec<_> = pending(&[t]).into_iter().map(|i| i.message.id).collect();
        assert_eq!(ids, ["r2", "r3"]);
    }

    #[test]
    fn classify_sticker() {
        assert_eq!(
            classify_content("[sin texto: sticker, GIF o imagen]"),
            ContentCategory::Sticker
        );
        assert_eq!(classify_content("[sin texto]"), ContentCategory::Sticker);
        assert_eq!(classify_content("   "), ContentCategory::Sticker);
    }

    #[test]
    fn classify_only_emojis() {
        assert_eq!(classify_content("😭😭😭"), ContentCategory::OnlyEmojis);
        assert_eq!(classify_content("❤️ 🔥!!"), ContentCategory::OnlyEmojis);
        assert_ne!(classify_content("hola 😭"), ContentCategory::OnlyEmojis);
        // A lone joiner is not an emoji.
        assert_ne!(classify_content("\u{200d}"), ContentCategory::OnlyEmojis);
    }

    #[test]
    fn classify_first_second() {
        for t in [
            "primero",
            "Segundoooo",
            "holaaaa primerooooo",
            "tercero",
            "first",
        ] {
            assert_eq!(classify_content(t), ContentCategory::FirstSecond, "{t}");
        }
        // Long text that mentions the word is not "arrived early".
        assert_ne!(
            classify_content("yo despues de mirar la serie miro mi segundo programa favorito"),
            ContentCategory::FirstSecond
        );
    }

    #[test]
    fn classify_ships() {
        for t in [
            "quiero mas ana x beto porfa",
            "yaoi?",
            "shippeo esto",
            "pareja ana X beto",
        ] {
            assert_eq!(classify_content(t), ContentCategory::Ships, "{t}");
        }
    }

    #[test]
    fn a_lone_x_is_not_a_ship_unless_between_two_words() {
        assert_ne!(classify_content("x"), ContentCategory::Ships);
        assert_ne!(
            classify_content("la opcion x no sirve"),
            ContentCategory::Ships
        );
        assert_ne!(classify_content("en x ay"), ContentCategory::Ships);
    }

    #[test]
    fn classify_asks_more() {
        for t in [
            "cuando sale la parte 5",
            "quiero mas mas mas lo ando disfrutando mucho",
            "sube mas pero que duren",
            "sigue asi",
            "ya saca la sigue",
            "que duren mas los capitulos",
        ] {
            assert_eq!(classify_content(t), ContentCategory::AsksMore, "{t}");
        }
        // "mas parecida" is an answer about the voices, not a request.
        assert_ne!(
            classify_content("la 4 es la mas parecida"),
            ContentCategory::AsksMore
        );
    }

    #[test]
    fn classify_praise() {
        for t in [
            "jajajaja que bueno",
            "Gracias por subir",
            "genial",
            "Me encanta este",
            "XDDD",
        ] {
            assert_eq!(classify_content(t), ContentCategory::Praise, "{t}");
        }
        // A long text that happens to say "bien" is an opinion.
        assert_eq!(
            classify_content(
                "creo que el guion esta bien pero me gustaria que el personaje tenga mas protagonismo"
            ),
            ContentCategory::Opinion
        );
        // A question is not praise.
        assert_ne!(
            classify_content("esta bien que haga eso?"),
            ContentCategory::Praise
        );
    }

    #[test]
    fn stretched_letters_still_match() {
        assert_eq!(classify_content("Graciassssss"), ContentCategory::Praise);
        assert_eq!(classify_content("hermosooooo"), ContentCategory::Praise);
        assert_eq!(
            classify_content("TEMPRANITO TEMPRANITO"),
            ContentCategory::FirstSecond
        );
        assert_eq!(
            classify_content("omgggg avisenme la otra parteeee"),
            ContentCategory::AsksMore
        );
    }

    #[test]
    fn classify_short_and_opinion() {
        assert_eq!(classify_content("la 2"), ContentCategory::Short);
        assert_eq!(classify_content("123456789012"), ContentCategory::Short);
        assert_eq!(
            classify_content("Y si el protagonista le dice todo a su amiga?"),
            ContentCategory::Opinion
        );
    }

    #[test]
    fn rules_are_tried_in_order() {
        // Sticker beats everything; first/second beats praise ("primero genial").
        assert_eq!(
            classify_content("primero genial"),
            ContentCategory::FirstSecond
        );
        // Asking more beats praise.
        assert_eq!(
            classify_content("genial sube mas"),
            ContentCategory::AsksMore
        );
    }

    #[test]
    fn normalize_strips_accents_and_punctuation() {
        assert_eq!(
            normalize("¡Cuándo sale!!  la PARTE 2?"),
            "cuando sale la parte 2"
        );
    }

    fn pending_fixture() -> (Vec<Thread>, Vec<Post>) {
        let posts = vec![
            Post {
                platform: Platform::TikTok,
                id: "p1".into(),
                title: "Video uno".into(),
                url: Some("https://example.invalid/p1".into()),
            },
            Post {
                platform: Platform::TikTok,
                id: "p2".into(),
                title: "Video dos".into(),
                url: None,
            },
        ];
        let mut t3 = thread(msg("c3", "ana", "primero", 3, false), vec![]);
        t3.post_id = "p2".into();
        let threads = vec![
            thread(msg("c1", "ana", "jajaja", 1, false), vec![]),
            thread(
                msg(
                    "c2",
                    "beto",
                    "Y si el protagonista le dice todo a su amiga?",
                    2,
                    false,
                ),
                vec![],
            ),
            t3,
            thread(
                msg("c4", "carla", "hola", 4, false),
                vec![msg("r1", "yo", "hola!", 5, true)],
            ),
        ];
        (threads, posts)
    }

    #[test]
    fn summary_counts_everything_once() {
        let (threads, posts) = pending_fixture();
        let items = pending(&threads);
        let s = summarize(&items, &posts);
        assert_eq!(s.total, 3);
        assert_eq!(s.people, 2);
        assert_eq!(s.posts, 2);
        assert_eq!(
            s.by_platform,
            vec![Tally {
                key: Platform::TikTok,
                count: 3
            }]
        );
        assert_eq!(
            s.by_kind,
            vec![Tally {
                key: PendingKind::New,
                count: 3
            }]
        );
        let content: HashMap<_, _> = s.by_content.iter().map(|t| (t.key, t.count)).collect();
        assert_eq!(content[&ContentCategory::Praise], 1);
        assert_eq!(content[&ContentCategory::Opinion], 1);
        assert_eq!(content[&ContentCategory::FirstSecond], 1);
        // p1 has two pending, p2 has one; titles come from the posts.
        assert_eq!(s.by_post[0].post_id, "p1");
        assert_eq!(s.by_post[0].count, 2);
        assert_eq!(s.by_post[0].title, "Video uno");
        assert_eq!(s.by_post[1].url, None);
        // Only "ana" appears twice.
        assert_eq!(s.repeaters.len(), 1);
        assert_eq!(s.repeaters[0].user, "ana");
        assert_eq!(s.repeaters[0].count, 2);
    }

    #[test]
    fn summary_of_nothing_is_empty() {
        let s = summarize(&[], &[]);
        assert_eq!(s.total, 0);
        assert!(s.by_post.is_empty() && s.repeaters.is_empty() && s.by_content.is_empty());
    }

    #[test]
    fn ranking_inputs_skip_our_messages_and_split_platforms() {
        let mut yt = thread(msg("y1", "ana", "hola", 1, false), vec![]);
        yt.platform = Platform::YouTube;
        let tk = thread(
            msg("c1", "ana", "hola", 1, false),
            vec![
                msg("r1", "yo", "gracias", 2, true),
                msg("r2", "beto", "ey", 3, false),
            ],
        );
        let threads = [yt, tk];

        let (all, people) = ranking_inputs(&threads, None);
        assert_eq!(all.len(), 3, "ours is excluded");
        assert_eq!(people.len(), 3, "ana on two platforms is two people + beto");

        let (only_tk, _) = ranking_inputs(&threads, Some(Platform::TikTok));
        assert_eq!(only_tk.len(), 2);

        let ranking = crate::rank_commenters(&all, &people);
        assert_eq!(ranking.len(), 3);
        assert_eq!(ranking[0].comment_count, 1);
    }

    #[test]
    fn json_shape_uses_lowercase_platform_and_snake_case_kinds() {
        let (threads, _) = pending_fixture();
        let item = &pending(&threads)[0];
        let v = serde_json::to_value(item).unwrap();
        assert_eq!(v["platform"], "tiktok");
        assert_eq!(v["kind"], "new");
        assert_eq!(v["content"], "praise");
    }
}
