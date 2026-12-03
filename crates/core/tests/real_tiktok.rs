//! Smoke test against a real `tiktok.json` download. Ignored by default: the file
//! is private and never lives in the repo. Run it with
//!
//! ```text
//! COMMUNITY_TIKTOK_JSON=$PWD/datos-reales/tiktok.json cargo test -p sdp-core --test real_tiktok -- --ignored --nocapture
//! ```
//!
//! It prints only counts, never comment text or user names.

use sdp_core::{parse_tiktok, pending, summarize};

#[test]
#[ignore = "needs a private tiktok.json (COMMUNITY_TIKTOK_JSON)"]
fn real_file_gives_sane_numbers() {
    let path = std::env::var("COMMUNITY_TIKTOK_JSON").expect("set COMMUNITY_TIKTOK_JSON");
    let json = std::fs::read_to_string(path).unwrap();
    let imp = parse_tiktok(&json).unwrap();
    let items = pending(&imp.community.threads);
    let s = summarize(&items, &imp.community.posts);
    println!(
        "pending {} from {} people in {} posts",
        s.total, s.people, s.posts
    );
    println!("by kind:    {:?}", s.by_kind);
    println!("by content: {:?}", s.by_content);
    assert!(s.total > 0);
    assert_eq!(s.by_kind.iter().map(|t| t.count).sum::<usize>(), s.total);
    assert_eq!(s.by_content.iter().map(|t| t.count).sum::<usize>(), s.total);
}
