//! Benchmark de competidores (F11). **Heurístico y determinista**: no agrega
//! endpoints; compone la metadata de videos (F9) y las keywords (F6) ya
//! ingestadas para perfilar canales y detectar brechas accionables (keywords que
//! la competencia cubre y vos no, cadencia de publicación, engagement).
//!
//! Dominio puro: `lib.rs` arma los perfiles desde lo persistido y llama acá.

use std::collections::{HashMap, HashSet};

use serde::{Deserialize, Serialize};

use crate::models::{Comment, VideoMeta};
use crate::text::{content_tokens, extract_keywords};

/// Cuántas keywords top describen lo que "cubre" un canal.
const TOP_KEYWORDS: usize = 12;
/// How many of them can be words that most videos repeat. Some channels paste the same tags under
/// every video, and without a limit those tags would leave no room for anything else.
const MAX_REPEATED: usize = TOP_KEYWORDS / 2;

/// Perfil agregado de un canal, derivado de su metadata de videos (+ comentarios
/// si los hay). Los promedios son `None` cuando ningún video informa esa métrica
/// (estadísticas ocultas): no se inventan ceros.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ChannelProfile {
    pub channel_id: String,
    pub video_count: usize,
    pub avg_views: Option<f64>,
    pub avg_likes: Option<f64>,
    pub avg_comments: Option<f64>,
    /// Lo que el canal cubre (keywords de títulos/tags/descripciones + comentarios).
    pub top_keywords: Vec<String>,
    /// Días promedio entre publicaciones (None si hay < 2 videos).
    pub posting_cadence_days: Option<f64>,
}

/// Tipo de brecha detectada frente a un competidor.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum BenchmarkGapKind {
    /// Keywords que el competidor cubre y el canal propio no.
    MissingKeywords,
    /// El competidor publica más seguido.
    Cadence,
    /// El competidor tiene más engagement (vistas promedio).
    Engagement,
    /// No hay datos ingestados de ese competidor.
    NoData,
}

/// Una brecha accionable respecto de un competidor puntual.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BenchmarkGap {
    pub kind: BenchmarkGapKind,
    pub competitor_id: String,
    pub detail: String,
}

/// Reporte de benchmark: mi perfil, los de los competidores y las brechas.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BenchmarkReport {
    pub mine: ChannelProfile,
    pub competitors: Vec<ChannelProfile>,
    pub gaps: Vec<BenchmarkGap>,
}

/// Promedio de los valores presentes (ignora `None`); `None` si no hay ninguno.
fn mean_present(values: impl Iterator<Item = Option<u64>>) -> Option<f64> {
    let present: Vec<u64> = values.flatten().collect();
    if present.is_empty() {
        None
    } else {
        Some(present.iter().sum::<u64>() as f64 / present.len() as f64)
    }
}

/// Días promedio entre publicaciones consecutivas (None si < 2 videos).
fn cadence_days(videos: &[VideoMeta]) -> Option<f64> {
    if videos.len() < 2 {
        return None;
    }
    let mut dates: Vec<_> = videos.iter().map(|v| v.published_at).collect();
    dates.sort();
    let total_secs: i64 = dates.windows(2).map(|w| (w[1] - w[0]).num_seconds()).sum();
    let gaps = (dates.len() - 1) as f64;
    Some(total_secs as f64 / 86_400.0 / gaps)
}

/// Words that more than half of the videos have in their title or tags: what the channel is about.
/// The ones that more titles say go first, because some channels paste the same tags every time.
/// Between equals, the one that is said more times, counting the comments (`times_said`).
///
/// They need their own rule because tf-idf gives 0 to a word that is everywhere. Descriptions do
/// not count: most channels paste the same links under every video.
fn repeated_in_titles(videos: &[VideoMeta], times_said: &HashMap<&str, u64>) -> Vec<String> {
    let mut in_titles: HashMap<String, usize> = HashMap::new();
    let mut in_videos: HashMap<String, usize> = HashMap::new();
    for video in videos {
        let title: HashSet<String> = content_tokens(&video.title).into_iter().collect();
        let mut words = title.clone();
        words.extend(content_tokens(&video.tags.join(" ")));
        for word in title {
            *in_titles.entry(word).or_insert(0) += 1;
        }
        for word in words {
            *in_videos.entry(word).or_insert(0) += 1;
        }
    }
    let strength = |word: &str| {
        (
            in_titles.get(word).copied().unwrap_or(0),
            in_videos[word],
            times_said.get(word).copied().unwrap_or(0),
        )
    };
    let mut repeated: Vec<String> = in_videos
        .iter()
        .filter(|(_, count)| **count >= 2 && **count * 2 > videos.len())
        .map(|(word, _)| word.clone())
        .collect();
    repeated.sort_by(|a, b| strength(b).cmp(&strength(a)).then_with(|| a.cmp(b)));
    repeated
}

/// Perfila un canal a partir de su metadata de videos (F9) y, opcionalmente, sus
/// comentarios (para enriquecer las keywords). Reusa `extract_keywords` (F6).
pub fn profile_channel(
    channel_id: &str,
    videos: &[VideoMeta],
    comments: &[Comment],
) -> ChannelProfile {
    // Corpus que define lo que el canal "cubre": texto de cada video + comentarios.
    let mut docs: Vec<String> = videos
        .iter()
        .map(|v| format!("{} {} {}", v.title, v.tags.join(" "), v.description))
        .collect();
    docs.extend(comments.iter().map(|c| c.text.clone()));

    // First what the channel is about, then what sets its videos apart. The repeated words that
    // do not fit in their part go last, in case there is room.
    let keywords = extract_keywords(&docs, usize::MAX);
    let times_said = keywords
        .iter()
        .map(|k| (k.term.as_str(), k.total_count))
        .collect();
    let mut about = repeated_in_titles(videos, &times_said);
    let left_over = about.split_off(about.len().min(MAX_REPEATED));
    let distinctive = keywords
        .iter()
        .map(|k| k.term.clone())
        .filter(|term| !about.contains(term) && !left_over.contains(term))
        .take(TOP_KEYWORDS);
    let top_keywords: Vec<String> = about
        .iter()
        .cloned()
        .chain(distinctive)
        .chain(left_over.iter().cloned())
        .take(TOP_KEYWORDS)
        .collect();

    ChannelProfile {
        channel_id: channel_id.to_string(),
        video_count: videos.len(),
        avg_views: mean_present(videos.iter().map(|v| v.view_count)),
        avg_likes: mean_present(videos.iter().map(|v| v.like_count)),
        avg_comments: mean_present(videos.iter().map(|v| v.comment_count)),
        top_keywords,
        posting_cadence_days: cadence_days(videos),
    }
}

/// Compara mi perfil contra el de cada competidor y devuelve brechas accionables.
/// Determinista; un competidor sin datos produce una brecha `NoData` en vez de
/// fallar (estilo `incomplete`).
pub fn benchmark(mine: ChannelProfile, competitors: Vec<ChannelProfile>) -> BenchmarkReport {
    let mine_keywords: HashSet<String> = mine.top_keywords.iter().cloned().collect();
    let mut gaps = Vec::new();

    for comp in &competitors {
        if comp.video_count == 0 {
            gaps.push(BenchmarkGap {
                kind: BenchmarkGapKind::NoData,
                competitor_id: comp.channel_id.clone(),
                detail: "Sin datos ingestados de este canal: traé su metadata para compararlo."
                    .into(),
            });
            continue;
        }

        // Keywords que el competidor cubre y yo no (ordenadas, deterministas).
        let mut missing: Vec<String> = comp
            .top_keywords
            .iter()
            .filter(|k| !mine_keywords.contains(*k))
            .cloned()
            .collect();
        missing.sort();
        if !missing.is_empty() {
            gaps.push(BenchmarkGap {
                kind: BenchmarkGapKind::MissingKeywords,
                competitor_id: comp.channel_id.clone(),
                detail: format!("Cubre temas que vos no: {}.", missing.join(", ")),
            });
        }

        // Cadencia: publica más seguido (cadencia menor = más frecuente).
        if let (Some(mine_c), Some(comp_c)) = (mine.posting_cadence_days, comp.posting_cadence_days)
        {
            if comp_c < mine_c {
                gaps.push(BenchmarkGap {
                    kind: BenchmarkGapKind::Cadence,
                    competitor_id: comp.channel_id.clone(),
                    detail: format!("Publica cada {comp_c:.1} días vs tus {mine_c:.1}.",),
                });
            }
        }

        // Engagement: más vistas promedio.
        if let (Some(mine_v), Some(comp_v)) = (mine.avg_views, comp.avg_views) {
            if comp_v > mine_v {
                gaps.push(BenchmarkGap {
                    kind: BenchmarkGapKind::Engagement,
                    competitor_id: comp.channel_id.clone(),
                    detail: format!("Promedia {comp_v:.0} vistas vs tus {mine_v:.0}.",),
                });
            }
        }
    }

    BenchmarkReport {
        mine,
        competitors,
        gaps,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::{TimeZone, Utc};

    fn video(id: &str, channel: &str, day: u32, views: Option<u64>, title: &str) -> VideoMeta {
        VideoMeta {
            video_id: id.into(),
            channel_id: channel.into(),
            title: title.into(),
            description: String::new(),
            tags: vec![],
            view_count: views,
            like_count: Some(10),
            comment_count: Some(2),
            published_at: Utc
                .with_ymd_and_hms(2024, 1, day, 0, 0, 0)
                .single()
                .unwrap(),
        }
    }

    #[test]
    fn perfila_promedios_ignorando_none_y_cadencia() {
        let videos = vec![
            video("v1", "yo", 1, Some(100), "angular signals"),
            video("v2", "yo", 11, None, "angular routing"), // vistas ocultas
            video("v3", "yo", 21, Some(300), "angular forms"),
        ];
        let p = profile_channel("yo", &videos, &[]);
        assert_eq!(p.video_count, 3);
        // promedio sobre las 2 presentes: (100+300)/2 = 200.
        assert_eq!(p.avg_views, Some(200.0));
        // publicaciones día 1, 11, 21 -> 10 días entre cada una.
        assert_eq!(p.posting_cadence_days, Some(10.0));
        assert!(p.top_keywords.contains(&"angular".to_string()));
    }

    #[test]
    fn cadencia_none_con_menos_de_dos_videos() {
        let one = vec![video("v1", "yo", 1, Some(1), "uno")];
        assert_eq!(profile_channel("yo", &one, &[]).posting_cadence_days, None);
        assert_eq!(profile_channel("yo", &[], &[]).avg_views, None);
    }

    #[test]
    fn detecta_brechas_keywords_cadencia_y_engagement() {
        let mine = profile_channel(
            "yo",
            &[
                video("a", "yo", 1, Some(100), "angular basico"),
                video("b", "yo", 31, Some(100), "angular intermedio"), // cadencia 30 días
            ],
            &[],
        );
        let rival = profile_channel(
            "rival",
            &[
                video("c", "rival", 1, Some(500), "react hooks"),
                video("d", "rival", 8, Some(500), "react server components"), // cadencia 7 días
            ],
            &[],
        );
        let report = benchmark(mine, vec![rival]);
        let kinds: Vec<_> = report.gaps.iter().map(|g| g.kind).collect();
        assert!(
            kinds.contains(&BenchmarkGapKind::MissingKeywords),
            "react debería ser keyword faltante"
        );
        assert!(
            kinds.contains(&BenchmarkGapKind::Cadence),
            "el rival publica más seguido"
        );
        assert!(
            kinds.contains(&BenchmarkGapKind::Engagement),
            "el rival tiene más vistas"
        );
        // la brecha de keywords menciona "react".
        let kw = report
            .gaps
            .iter()
            .find(|g| g.kind == BenchmarkGapKind::MissingKeywords)
            .unwrap();
        assert!(kw.detail.contains("react"));
    }

    #[test]
    fn the_topic_of_every_video_leads_the_profile_and_is_a_gap() {
        // A channel about gardening: every video says it, and each one adds its own words.
        let rival = profile_channel(
            "rival",
            &[
                video(
                    "a",
                    "rival",
                    1,
                    Some(10),
                    "jardineria tomates riego semillas abono",
                ),
                video(
                    "b",
                    "rival",
                    2,
                    Some(10),
                    "jardineria rosas poda injertos macetas",
                ),
                video(
                    "c",
                    "rival",
                    3,
                    Some(10),
                    "jardineria cactus arena piedras invierno",
                ),
            ],
            &[],
        );
        assert_eq!(rival.top_keywords[0], "jardineria");

        let mine = profile_channel("yo", &[video("d", "yo", 1, Some(10), "cocina")], &[]);
        let report = benchmark(mine, vec![rival]);
        let gap = report
            .gaps
            .iter()
            .find(|g| g.kind == BenchmarkGapKind::MissingKeywords)
            .unwrap();
        assert!(gap.detail.contains("jardineria"), "{}", gap.detail);
    }

    #[test]
    fn the_same_links_under_every_video_are_not_a_topic() {
        let titles = [
            "jardineria tomates",
            "jardineria rosas",
            "jardineria cactus",
        ];
        let videos: Vec<_> = titles
            .iter()
            .enumerate()
            .map(|(i, title)| VideoMeta {
                description: "Suscribite https://example.com/discord https://example.com/tienda"
                    .into(),
                ..video(&format!("v{i}"), "rival", i as u32 + 1, Some(10), title)
            })
            .collect();
        let profile = profile_channel("rival", &videos, &[]);
        assert_eq!(profile.top_keywords[0], "jardineria");
        for topic in ["tomates", "rosas", "cactus"] {
            let place = |word: &str| profile.top_keywords.iter().position(|k| k == word);
            let links = place("https").unwrap_or(usize::MAX);
            assert!(
                place(topic).is_some_and(|i| i < links),
                "{:?}",
                profile.top_keywords
            );
        }
    }

    #[test]
    fn the_same_tags_on_every_video_leave_room_for_the_rest() {
        let titles = [
            "jardineria tomates",
            "jardineria rosas",
            "jardineria cactus",
        ];
        let videos: Vec<_> = titles
            .iter()
            .enumerate()
            .map(|(i, title)| VideoMeta {
                tags: ('a'..='p').map(|c| format!("etiqueta{c}")).collect(),
                ..video(&format!("v{i}"), "rival", i as u32 + 1, Some(10), title)
            })
            .collect();
        let profile = profile_channel("rival", &videos, &[]);
        assert_eq!(profile.top_keywords[0], "jardineria");
        for topic in ["tomates", "rosas", "cactus"] {
            assert!(
                profile.top_keywords.iter().any(|k| k == topic),
                "{:?}",
                profile.top_keywords
            );
        }
    }

    #[test]
    fn the_same_tags_do_not_come_back_with_the_comments() {
        // With a comment, a word that every video has is no longer in every text: tf-idf gives
        // it a weight again.
        let videos: Vec<_> = ["tomates", "rosas", "cactus"]
            .iter()
            .enumerate()
            .map(|(i, title)| VideoMeta {
                tags: ('a'..='p').map(|c| format!("etiqueta{c}")).collect(),
                ..video(&format!("v{i}"), "rival", i as u32 + 1, Some(10), title)
            })
            .collect();
        let comments: Vec<_> = (0..3)
            .map(|i| Comment {
                id: format!("c{i}"),
                video_id: "v0".into(),
                author_channel_id: "ana".into(),
                text: "hola".into(),
                like_count: 0,
                published_at: videos[0].published_at,
            })
            .collect();
        let profile = profile_channel("rival", &videos, &comments);
        for topic in ["tomates", "rosas", "cactus"] {
            assert!(
                profile.top_keywords.iter().any(|k| k == topic),
                "{:?}",
                profile.top_keywords
            );
        }
    }

    #[test]
    fn a_topic_that_is_only_in_the_tags_is_kept_when_people_talk_about_it() {
        let tags = [
            "agua",
            "balcon",
            "casa",
            "diy",
            "ecologia",
            "flores",
            "hogar",
            "jardineria",
        ];
        let videos: Vec<_> = ["tomates", "rosas", "cactus"]
            .iter()
            .enumerate()
            .map(|(i, title)| VideoMeta {
                tags: tags.map(String::from).to_vec(),
                ..video(&format!("v{i}"), "rival", i as u32 + 1, Some(10), title)
            })
            .collect();
        let comments: Vec<_> = (0..60)
            .map(|i| Comment {
                id: format!("c{i}"),
                video_id: "v0".into(),
                author_channel_id: "ana".into(),
                text: "amo la jardineria".into(),
                like_count: 0,
                published_at: videos[0].published_at,
            })
            .collect();
        let profile = profile_channel("rival", &videos, &comments);
        assert_eq!(profile.top_keywords[0], "jardineria");
    }

    #[test]
    fn many_comments_do_not_hide_what_the_titles_repeat() {
        let videos = [
            video("a", "rival", 1, Some(10), "jardineria tomates"),
            video("b", "rival", 2, Some(10), "jardineria rosas"),
        ];
        let comments: Vec<_> = (0..200)
            .map(|i| Comment {
                id: format!("c{i}"),
                video_id: "a".into(),
                author_channel_id: "ana".into(),
                text: format!("gracias por el video, saludos desde lejos, palabra{i}"),
                like_count: 0,
                published_at: videos[0].published_at,
            })
            .collect();
        let profile = profile_channel("rival", &videos, &comments);
        assert_eq!(profile.top_keywords[0], "jardineria");
        assert_eq!(profile.top_keywords.len(), TOP_KEYWORDS);
    }

    #[test]
    fn competidor_sin_datos_da_gap_nodata_sin_fallar() {
        let mine = profile_channel("yo", &[video("a", "yo", 1, Some(10), "algo")], &[]);
        let empty = profile_channel("fantasma", &[], &[]);
        let report = benchmark(mine, vec![empty]);
        assert_eq!(report.gaps.len(), 1);
        assert_eq!(report.gaps[0].kind, BenchmarkGapKind::NoData);
    }

    #[test]
    fn sin_brechas_cuando_voy_igual_o_mejor_y_es_determinista() {
        let mine = profile_channel(
            "yo",
            &[
                video("a", "yo", 1, Some(1000), "angular signals"),
                video("b", "yo", 8, Some(1000), "angular routing"), // cadencia 7
            ],
            &[],
        );
        // Mismo tema, menos vistas, publica más lento: ninguna brecha.
        let weaker = profile_channel(
            "weak",
            &[
                video("c", "weak", 1, Some(10), "angular signals"),
                video("d", "weak", 31, Some(10), "angular routing"), // cadencia 30
            ],
            &[],
        );
        let report = benchmark(mine.clone(), vec![weaker.clone()]);
        assert!(
            report.gaps.is_empty(),
            "no debería haber brechas, hubo: {:?}",
            report.gaps
        );
        // determinismo
        assert_eq!(report, benchmark(mine, vec![weaker]));
    }
}
