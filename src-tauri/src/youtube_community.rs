//! YouTube source of the community view: every comment thread of a channel, with
//! its replies, mapped into the common model of `sdp-core`.
//!
//! Read only. One request returns up to 100 threads (1 quota unit); a thread that
//! has more replies than the API embeds costs one extra request. No OAuth is
//! needed to read public comments: the API key is enough.
//!
//! This is a child module of `youtube` so it can reuse the private client
//! (`get`, the API key and the shared comment structs) without widening them.

use std::collections::{BTreeSet, HashMap, HashSet};

use chrono::{DateTime, Utc};
use sdp_core::{Community, Message, Platform, Post, Thread};
use serde::Deserialize;

use super::{limit_reason, CommentSnippet, TopLevelComment, YoutubeClient, YoutubeError};

/// Id of the post that groups threads that are not about a video (comments on
/// the channel page itself).
const CHANNEL_POST_ID: &str = "channel";

#[derive(Debug, Deserialize)]
struct ThreadList {
    #[serde(default)]
    items: Vec<FullThread>,
    #[serde(rename = "nextPageToken")]
    next_page_token: Option<String>,
}

#[derive(Debug, Deserialize)]
struct FullThread {
    snippet: FullThreadSnippet,
    #[serde(default)]
    replies: Option<Replies>,
}

#[derive(Debug, Deserialize)]
struct FullThreadSnippet {
    #[serde(rename = "topLevelComment")]
    top_level_comment: TopLevelComment,
    #[serde(rename = "totalReplyCount", default)]
    total_reply_count: u64,
}

#[derive(Debug, Deserialize)]
struct Replies {
    #[serde(default)]
    comments: Vec<ReplyItem>,
}

#[derive(Debug, Deserialize)]
struct ReplyItem {
    id: String,
    snippet: CommentSnippet,
}

#[derive(Debug, Deserialize)]
struct ReplyList {
    #[serde(default)]
    items: Vec<ReplyItem>,
    #[serde(rename = "nextPageToken")]
    next_page_token: Option<String>,
}

/// What a fetch of a channel's community returns. `incomplete` means the data
/// is partial but valid (page cap reached, quota exhausted midway).
#[derive(Debug, Default)]
pub struct CommunityFetch {
    pub community: Community,
    pub pages: usize,
    pub incomplete: bool,
    pub incomplete_reason: Option<String>,
}

/// Maps one comment snippet to a [`Message`]. PURE. `channel_id` is the observed
/// channel: its own comments are marked `is_mine`.
fn snippet_to_message(
    id: &str,
    s: &CommentSnippet,
    channel_id: &str,
    fetched_at: DateTime<Utc>,
) -> Message {
    let author = s
        .author_channel_id
        .as_ref()
        .and_then(|a| a.value.clone())
        .unwrap_or_default();
    // `textOriginal` is the raw text; `textDisplay` can carry HTML entities.
    let text = s
        .text_original
        .clone()
        .or_else(|| s.text_display.clone())
        .unwrap_or_default();
    Message {
        id: id.to_string(),
        is_mine: !author.is_empty() && author == channel_id,
        user: author,
        display_name: s.author_display_name.clone().unwrap_or_default(),
        text,
        published_at: s.published_at.unwrap_or(fetched_at),
        likes: s.like_count,
        reply_to: None,
    }
}

/// Maps one API thread to a [`Thread`] and says how many replies the API did not
/// embed (to fetch them separately). PURE.
fn to_thread(t: &FullThread, channel_id: &str, fetched_at: DateTime<Utc>) -> (Thread, usize) {
    let top = &t.snippet.top_level_comment;
    let post_id = top
        .snippet
        .video_id
        .clone()
        .unwrap_or_else(|| CHANNEL_POST_ID.to_string());
    let replies: Vec<Message> = t
        .replies
        .iter()
        .flat_map(|r| r.comments.iter())
        .map(|r| snippet_to_message(&r.id, &r.snippet, channel_id, fetched_at))
        .collect();
    let missing = (t.snippet.total_reply_count as usize).saturating_sub(replies.len());
    let thread = Thread {
        platform: Platform::YouTube,
        post_id,
        root: snippet_to_message(&top.id, &top.snippet, channel_id, fetched_at),
        replies,
    };
    (thread, missing)
}

fn video_url(id: &str) -> Option<String> {
    (id != CHANNEL_POST_ID).then(|| format!("https://www.youtube.com/watch?v={id}"))
}

impl YoutubeClient {
    /// Every reply of one thread (`comments.list` with `parentId`), paginated.
    async fn all_replies(
        &self,
        parent_id: &str,
        channel_id: &str,
        fetched_at: DateTime<Utc>,
    ) -> Result<Vec<Message>, YoutubeError> {
        let mut out = Vec::new();
        let mut page_token = String::new();
        loop {
            let list: ReplyList = self
                .get(
                    "comments",
                    &[
                        ("parentId", parent_id),
                        ("part", "snippet"),
                        ("maxResults", "100"),
                        ("textFormat", "plainText"),
                        ("pageToken", &page_token),
                    ],
                )
                .await?;
            out.extend(
                list.items
                    .iter()
                    .map(|r| snippet_to_message(&r.id, &r.snippet, channel_id, fetched_at)),
            );
            match list.next_page_token {
                Some(t) => page_token = t,
                None => return Ok(out),
            }
        }
    }

    /// Reads up to `max_pages` pages (100 threads each, newest first) of all the
    /// comments around a channel, with replies, and the titles of their videos.
    ///
    /// A failure on the first page is an error. A failure later (typically
    /// `quotaExceeded`) returns what was already read, marked incomplete.
    pub async fn fetch_community(
        &self,
        channel_id: &str,
        max_pages: usize,
    ) -> Result<CommunityFetch, YoutubeError> {
        let fetched_at = Utc::now();
        let mut fetch = CommunityFetch::default();
        let mut threads: Vec<(Thread, usize)> = Vec::new();
        let mut page_token = String::new();

        loop {
            if fetch.pages >= max_pages {
                fetch.incomplete = true;
                fetch.incomplete_reason = Some(limit_reason("páginas de comentarios"));
                break;
            }
            let list: Result<ThreadList, YoutubeError> = self
                .get(
                    "commentThreads",
                    &[
                        ("allThreadsRelatedToChannelId", channel_id),
                        ("part", "snippet,replies"),
                        ("maxResults", "100"),
                        ("textFormat", "plainText"),
                        ("order", "time"),
                        ("pageToken", &page_token),
                    ],
                )
                .await;
            let list = match list {
                Ok(l) => l,
                Err(e) if fetch.pages == 0 => return Err(e),
                Err(e) => {
                    fetch.incomplete = true;
                    fetch.incomplete_reason = Some(e.to_string());
                    break;
                }
            };
            fetch.pages += 1;
            threads.extend(
                list.items
                    .iter()
                    .map(|t| to_thread(t, channel_id, fetched_at)),
            );
            match list.next_page_token {
                Some(t) => page_token = t,
                None => break,
            }
        }

        // Replies the API did not embed (it returns at most a handful per thread).
        let mut deleted: HashSet<String> = HashSet::new();
        for (thread, missing) in threads.iter_mut().filter(|(_, m)| *m > 0) {
            match self
                .all_replies(&thread.root.id, channel_id, fetched_at)
                .await
            {
                // The thread said that it had more replies than the ones that came with it, so
                // an empty list means that something was deleted meanwhile. Keep the ones that came.
                Ok(all) if all.is_empty() => {}
                Ok(all) => {
                    thread.replies = all;
                    *missing = 0;
                }
                Err(e) if e.is_comment_not_found() => {
                    deleted.insert(thread.root.id.clone());
                }
                Err(e) => {
                    fetch.incomplete = true;
                    fetch.incomplete_reason.get_or_insert_with(|| e.to_string());
                    break;
                }
            }
        }

        if !deleted.is_empty() {
            tracing::info!("{} deleted threads were left out", deleted.len());
            threads.retain(|(thread, _)| !deleted.contains(&thread.root.id));
        }

        // Titles of the videos, from `videos.list` (1 unit per 50).
        let video_ids: BTreeSet<String> = threads
            .iter()
            .map(|(t, _)| t.post_id.clone())
            .filter(|id| id != CHANNEL_POST_ID)
            .collect();
        let ids: Vec<String> = video_ids.iter().cloned().collect();
        let titles: HashMap<String, String> = match self.fetch_video_meta(&ids).await {
            Ok(metas) => metas.into_iter().map(|m| (m.video_id, m.title)).collect(),
            Err(e) => {
                tracing::warn!("no se pudieron traer los títulos de los videos: {e}");
                HashMap::new()
            }
        };

        let mut posts: Vec<Post> = video_ids
            .into_iter()
            .map(|id| Post {
                platform: Platform::YouTube,
                title: titles.get(&id).cloned().unwrap_or_default(),
                url: video_url(&id),
                id,
            })
            .collect();
        if threads.iter().any(|(t, _)| t.post_id == CHANNEL_POST_ID) {
            posts.push(Post {
                platform: Platform::YouTube,
                id: CHANNEL_POST_ID.to_string(),
                title: "Comentarios del canal".to_string(),
                url: None,
            });
        }
        fetch.community = Community {
            posts,
            threads: threads.into_iter().map(|(t, _)| t).collect(),
        };
        Ok(fetch)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture(json: serde_json::Value) -> FullThread {
        serde_json::from_value(json).unwrap()
    }

    fn at() -> DateTime<Utc> {
        "2026-12-01T00:00:00Z".parse().unwrap()
    }

    fn comment(id: &str, author: &str, text: &str, when: &str) -> serde_json::Value {
        serde_json::json!({
            "id": id,
            "snippet": {
                "videoId": "vid1",
                "textOriginal": text,
                "textDisplay": text,
                "authorDisplayName": format!("Name {author}"),
                "authorChannelId": { "value": author },
                "likeCount": 3,
                "publishedAt": when
            }
        })
    }

    #[test]
    fn maps_a_thread_and_marks_our_replies() {
        let t = fixture(serde_json::json!({
            "snippet": {
                "topLevelComment": comment("c1", "UCana", "hola", "2026-11-30T10:00:00Z"),
                "totalReplyCount": 1
            },
            "replies": { "comments": [
                comment("c1.r1", "UCmine", "gracias", "2026-11-30T11:00:00Z")
            ] }
        }));
        let (thread, missing) = to_thread(&t, "UCmine", at());
        assert_eq!(missing, 0);
        assert_eq!(thread.platform, Platform::YouTube);
        assert_eq!(thread.post_id, "vid1");
        assert!(!thread.root.is_mine);
        assert_eq!(thread.root.likes, 3);
        assert_eq!(thread.root.display_name, "Name UCana");
        assert!(thread.replies[0].is_mine);
        // Thread answered by us: nothing pending.
        assert!(sdp_core::pending(&[thread]).is_empty());
    }

    #[test]
    fn counts_replies_the_api_did_not_embed() {
        let t = fixture(serde_json::json!({
            "snippet": {
                "topLevelComment": comment("c1", "UCana", "hola", "2026-11-30T10:00:00Z"),
                "totalReplyCount": 7
            },
            "replies": { "comments": [
                comment("c1.r1", "UCbeto", "yo tambien", "2026-11-30T11:00:00Z")
            ] }
        }));
        let (thread, missing) = to_thread(&t, "UCmine", at());
        assert_eq!(thread.replies.len(), 1);
        assert_eq!(missing, 6);
    }

    #[test]
    fn thread_without_video_goes_to_the_channel_post() {
        let t = fixture(serde_json::json!({
            "snippet": { "topLevelComment": {
                "id": "c1",
                "snippet": { "authorChannelId": { "value": "UCana" }, "textDisplay": "hola" }
            } }
        }));
        let (thread, _) = to_thread(&t, "UCmine", at());
        assert_eq!(thread.post_id, CHANNEL_POST_ID);
        assert_eq!(
            thread.root.published_at,
            at(),
            "missing date falls back to the fetch time"
        );
        assert_eq!(video_url(CHANNEL_POST_ID), None);
        assert_eq!(
            video_url("abc").as_deref(),
            Some("https://www.youtube.com/watch?v=abc")
        );
    }

    #[test]
    fn empty_author_is_never_mine() {
        let t = fixture(serde_json::json!({
            "snippet": { "topLevelComment": {
                "id": "c1",
                "snippet": { "textDisplay": "hola" }
            } }
        }));
        let (thread, _) = to_thread(&t, "", at());
        assert!(!thread.root.is_mine);
    }
}

#[cfg(test)]
mod http_tests {
    use super::*;
    use secrecy::SecretString;
    use wiremock::matchers::{path, query_param};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    fn client_for(base: &str) -> YoutubeClient {
        YoutubeClient::with_base(SecretString::from("test-key".to_string()), base.to_string())
            .unwrap()
    }

    fn comment(id: &str, author: &str, text: &str, when: &str, video: &str) -> serde_json::Value {
        serde_json::json!({
            "id": id,
            "snippet": {
                "videoId": video,
                "textOriginal": text,
                "authorDisplayName": author,
                "authorChannelId": { "value": author },
                "likeCount": 0,
                "publishedAt": when
            }
        })
    }

    fn thread(
        id: &str,
        author: &str,
        video: &str,
        total: u64,
        replies: Vec<serde_json::Value>,
    ) -> serde_json::Value {
        serde_json::json!({
            "snippet": {
                "topLevelComment": comment(id, author, "texto", "2026-11-30T10:00:00Z", video),
                "totalReplyCount": total
            },
            "replies": { "comments": replies }
        })
    }

    #[tokio::test]
    async fn reads_pages_replies_and_titles() {
        let server = MockServer::start().await;
        // Page 1: an unanswered thread and a thread with 3 replies (1 embedded).
        Mock::given(path("/commentThreads"))
            .and(query_param("allThreadsRelatedToChannelId", "UCmine"))
            .and(query_param("pageToken", "NEXT"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "items": [thread("t3", "UCcarla", "vidB", 0, vec![])]
            })))
            .expect(1)
            .mount(&server)
            .await;
        Mock::given(path("/commentThreads"))
            .and(query_param("allThreadsRelatedToChannelId", "UCmine"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "items": [
                    thread("t1", "UCana", "vidA", 0, vec![]),
                    thread("t2", "UCbeto", "vidA", 3, vec![
                        comment("t2.r1", "UCmine", "gracias", "2026-11-30T11:00:00Z", "vidA")
                    ])
                ],
                "nextPageToken": "NEXT"
            })))
            .mount(&server)
            .await;
        Mock::given(path("/comments"))
            .and(query_param("parentId", "t2"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "items": [
                    comment("t2.r1", "UCmine", "gracias", "2026-11-30T11:00:00Z", "vidA"),
                    comment("t2.r2", "UCbeto", "de nada", "2026-11-30T12:00:00Z", "vidA"),
                    comment("t2.r3", "UCbeto", "una cosa mas", "2026-11-30T13:00:00Z", "vidA")
                ]
            })))
            .expect(1)
            .mount(&server)
            .await;
        Mock::given(path("/videos"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "items": [
                    { "id": "vidA", "snippet": { "channelId": "UCmine", "title": "Video A" } },
                    { "id": "vidB", "snippet": { "channelId": "UCmine", "title": "Video B" } }
                ]
            })))
            .mount(&server)
            .await;

        let fetch = client_for(&server.uri())
            .fetch_community("UCmine", 5)
            .await
            .unwrap();
        assert!(!fetch.incomplete);
        assert_eq!(fetch.pages, 2);
        let c = &fetch.community;
        assert_eq!(c.threads.len(), 3);
        assert_eq!(
            c.threads[1].replies.len(),
            3,
            "the missing replies were fetched"
        );
        assert_eq!(c.posts.len(), 2);
        assert_eq!(c.posts[0].title, "Video A");
        assert_eq!(
            c.posts[1].url.as_deref(),
            Some("https://www.youtube.com/watch?v=vidB")
        );

        // t1 and t3 are new; t2 has a follow-up (two replies after ours).
        let pending = sdp_core::pending(&c.threads);
        let ids: Vec<_> = pending.iter().map(|p| p.message.id.as_str()).collect();
        assert_eq!(ids, ["t1", "t2.r2", "t2.r3", "t3"]);
    }

    #[tokio::test]
    async fn a_comment_deleted_meanwhile_does_not_stop_the_other_threads() {
        let server = MockServer::start().await;
        Mock::given(path("/commentThreads"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "items": [
                    thread("deleted", "UCana", "vidA", 9, vec![]),
                    thread("t2", "UCana", "vidA", 1, vec![])
                ]
            })))
            .mount(&server)
            .await;
        Mock::given(path("/comments"))
            .and(query_param("parentId", "deleted"))
            .respond_with(ResponseTemplate::new(404).set_body_json(serde_json::json!({
                "error": { "code": 404, "message": "x", "errors": [{ "reason": "commentNotFound" }] }
            })))
            .mount(&server)
            .await;
        Mock::given(path("/comments"))
            .and(query_param("parentId", "t2"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "items": [comment("t2.r1", "UCmine", "gracias", "2026-11-30T11:00:00Z", "vidA")]
            })))
            .mount(&server)
            .await;
        Mock::given(path("/videos"))
            .respond_with(
                ResponseTemplate::new(200).set_body_json(serde_json::json!({ "items": [] })),
            )
            .mount(&server)
            .await;

        let fetch = client_for(&server.uri())
            .fetch_community("UCmine", 1)
            .await
            .unwrap();
        assert!(!fetch.incomplete, "{:?}", fetch.incomplete_reason);
        // t2 is answered. Without its reply it would be shown as waiting for one.
        let ids: Vec<_> = fetch
            .community
            .threads
            .iter()
            .map(|t| t.root.id.as_str())
            .collect();
        assert_eq!(ids, ["t2"]);
        assert!(sdp_core::pending(&fetch.community.threads).is_empty());
    }

    #[tokio::test]
    async fn an_empty_list_of_replies_does_not_erase_the_ones_that_came() {
        let server = MockServer::start().await;
        let ours = comment("t1.r1", "UCmine", "gracias", "2026-11-30T11:00:00Z", "vidA");
        Mock::given(path("/commentThreads"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "items": [thread("t1", "UCana", "vidA", 9, vec![ours])]
            })))
            .mount(&server)
            .await;
        Mock::given(path("/comments"))
            .respond_with(
                ResponseTemplate::new(200).set_body_json(serde_json::json!({ "items": [] })),
            )
            .mount(&server)
            .await;
        Mock::given(path("/videos"))
            .respond_with(
                ResponseTemplate::new(200).set_body_json(serde_json::json!({ "items": [] })),
            )
            .mount(&server)
            .await;

        let fetch = client_for(&server.uri())
            .fetch_community("UCmine", 1)
            .await
            .unwrap();
        assert_eq!(fetch.community.threads[0].replies.len(), 1);
        assert!(sdp_core::pending(&fetch.community.threads).is_empty());
    }

    #[tokio::test]
    async fn page_cap_returns_partial_data() {
        let server = MockServer::start().await;
        Mock::given(path("/commentThreads"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "items": [thread("t1", "UCana", "vidA", 0, vec![])],
                "nextPageToken": "MORE"
            })))
            .mount(&server)
            .await;
        Mock::given(path("/videos"))
            .respond_with(
                ResponseTemplate::new(200).set_body_json(serde_json::json!({ "items": [] })),
            )
            .mount(&server)
            .await;
        let fetch = client_for(&server.uri())
            .fetch_community("UCmine", 1)
            .await
            .unwrap();
        assert!(fetch.incomplete);
        assert_eq!(fetch.pages, 1);
        assert_eq!(fetch.community.threads.len(), 1);
        assert_eq!(
            fetch.community.posts[0].title, "",
            "no title when videos.list has none"
        );
    }

    #[tokio::test]
    async fn quota_error_after_first_page_keeps_what_was_read() {
        let server = MockServer::start().await;
        Mock::given(path("/commentThreads"))
            .and(query_param("pageToken", "P2"))
            .respond_with(ResponseTemplate::new(403).set_body_json(serde_json::json!({
                "error": { "code": 403, "message": "x", "errors": [{ "reason": "quotaExceeded" }] }
            })))
            .mount(&server)
            .await;
        Mock::given(path("/commentThreads"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "items": [thread("t1", "UCana", "vidA", 0, vec![])],
                "nextPageToken": "P2"
            })))
            .mount(&server)
            .await;
        Mock::given(path("/videos"))
            .respond_with(
                ResponseTemplate::new(200).set_body_json(serde_json::json!({ "items": [] })),
            )
            .mount(&server)
            .await;
        let fetch = client_for(&server.uri())
            .fetch_community("UCmine", 10)
            .await
            .unwrap();
        assert!(fetch.incomplete);
        assert!(fetch.incomplete_reason.unwrap().contains("quotaExceeded"));
        assert_eq!(fetch.community.threads.len(), 1);
    }

    #[tokio::test]
    async fn network_errors_show_neither_the_key_nor_the_address() {
        // Nothing listens on this port: the request fails before any response.
        let err = client_for("http://127.0.0.1:9")
            .fetch_community("UCmine", 1)
            .await
            .unwrap_err();
        let msg = format!("{err} / {err:?}");
        assert!(!msg.contains("test-key"), "the key leaked into: {msg}");
        assert!(!msg.contains("UCmine"), "the address leaked into: {msg}");
    }

    #[tokio::test]
    async fn error_on_first_page_is_an_error() {
        let server = MockServer::start().await;
        Mock::given(path("/commentThreads"))
            .respond_with(ResponseTemplate::new(400).set_body_json(serde_json::json!({
                "error": { "code": 400, "message": "bad", "errors": [{ "reason": "keyInvalid" }] }
            })))
            .mount(&server)
            .await;
        let err = client_for(&server.uri())
            .fetch_community("UCmine", 3)
            .await
            .unwrap_err();
        assert!(err.to_string().contains("keyInvalid"));
    }
}
