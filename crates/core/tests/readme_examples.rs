//! The README is documentation that must stay true: its JSON examples are parsed by the
//! real code, and its internal links and anchors must resolve. A stale example or a
//! broken link fails the build instead of rotting.

use std::path::Path;

use sdp_core::{parse_tiktok, pending, Community, SourcesConfig};

fn readme() -> String {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../README.md");
    std::fs::read_to_string(path).expect("README.md must exist")
}

/// Contents of the fenced code blocks whose info string is exactly `lang`.
fn blocks(text: &str, lang: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut current: Option<String> = None;
    for line in text.lines() {
        match (&mut current, line.trim_start()) {
            (None, l) if l.trim_end() == format!("```{lang}") => current = Some(String::new()),
            (Some(buf), l) if l.starts_with("```") => {
                out.push(std::mem::take(buf));
                current = None;
            }
            (Some(buf), _) => {
                buf.push_str(line);
                buf.push('\n');
            }
            _ => {}
        }
    }
    out
}

/// Removes `// ...` comments, leaving string contents (and the `//` in URLs) alone.
fn strip_comments(json: &str) -> String {
    let mut out = String::new();
    let mut chars = json.chars().peekable();
    let mut in_string = false;
    while let Some(c) = chars.next() {
        if in_string {
            out.push(c);
            if c == '\\' {
                out.extend(chars.next());
            } else if c == '"' {
                in_string = false;
            }
        } else if c == '"' {
            in_string = true;
            out.push(c);
        } else if c == '/' && chars.peek() == Some(&'/') {
            for n in chars.by_ref() {
                if n == '\n' {
                    out.push('\n');
                    break;
                }
            }
        } else {
            out.push(c);
        }
    }
    out
}

#[test]
fn the_common_format_example_parses() {
    let text = readme();
    let jsonc = blocks(&text, "jsonc");
    assert!(
        jsonc.len() >= 2,
        "expected the common and the TikTok examples"
    );
    let community: Community = serde_json::from_str(&strip_comments(&jsonc[0]))
        .expect("the common-format example must parse as a Community");
    assert_eq!(community.threads.len(), 1);
    assert_eq!(community.threads[0].replies.len(), 1);
    // We replied after the comment: nothing is pending.
    assert!(pending(&community.threads).is_empty());
}

#[test]
fn the_tiktok_file_example_parses() {
    let text = readme();
    let jsonc = blocks(&text, "jsonc");
    let import = parse_tiktok(&strip_comments(&jsonc[1]))
        .expect("the TikTok example must be accepted by the reader");
    assert!(import.downloaded_at.is_some());
    assert_eq!(import.community.threads.len(), 1);
    assert!(import.community.threads[0].replies[0].is_mine);
}

#[test]
fn the_sources_example_is_a_valid_configuration() {
    let text = readme();
    let json = blocks(&text, "json");
    assert_eq!(json.len(), 1, "one `json` block: the sources example");
    let cfg = SourcesConfig::parse(&json[0]).expect("the sources example must validate");
    assert_eq!(cfg.sources.len(), 1);
    assert_eq!(cfg.sources[0].timeout(), 900);
}

/// GitHub's anchor for a heading: lowercase, spaces to dashes, punctuation dropped.
fn slug(heading: &str) -> String {
    heading
        .trim()
        .to_lowercase()
        .chars()
        .filter_map(|c| match c {
            ' ' => Some('-'),
            c if c.is_alphanumeric() || c == '-' || c == '_' => Some(c),
            _ => None,
        })
        .collect()
}

#[test]
fn internal_links_and_anchors_resolve() {
    let text = readme();
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let anchors: Vec<String> = text
        .lines()
        .filter(|l| l.starts_with('#'))
        .map(|l| slug(l.trim_start_matches('#')))
        .collect();
    let mut checked = 0;
    for (i, _) in text.match_indices("](") {
        let rest = &text[i + 2..];
        let target = &rest[..rest.find(')').expect("unclosed link")];
        if target.starts_with("http") {
            continue;
        }
        checked += 1;
        if let Some(anchor) = target.strip_prefix('#') {
            assert!(
                anchors.iter().any(|a| a == anchor),
                "broken anchor: #{anchor}"
            );
        } else {
            assert!(root.join(target).exists(), "broken link: {target}");
        }
    }
    assert!(
        checked >= 8,
        "the README should link its sections and files ({checked} found)"
    );
}
