//! Reads the TikTok comments file (`tiktok.json`) into the common community model.
//!
//! The file is written by the download scripts of the channel owner:
//! `{ bajado, posts: [{ id, url, descripcion, comentarios: [...] }] }`,
//! where each comment has `respuestas` and a reply may carry `responde_a` (the id
//! of the reply it answers). Pure: it parses a string, the caller reads the file.

use chrono::{DateTime, Utc};
use serde::Deserialize;
use thiserror::Error;

use crate::community::{Community, Message, Platform, Post, Thread};

/// Result of an import.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TiktokImport {
    pub community: Community,
    /// When the file was downloaded, if it says so.
    pub downloaded_at: Option<DateTime<Utc>>,
}

#[derive(Debug, Error)]
pub enum TiktokError {
    #[error("el archivo de TikTok no es un JSON válido: {0}")]
    Json(#[from] serde_json::Error),
    #[error("el archivo no tiene la lista `posts`: ¿es el tiktok.json correcto?")]
    NotTiktok,
}

#[derive(Debug, Deserialize)]
struct File {
    #[serde(default)]
    bajado: Option<DateTime<Utc>>,
    posts: Option<Vec<RawPost>>,
}

#[derive(Debug, Deserialize)]
struct RawPost {
    id: String,
    #[serde(default)]
    url: Option<String>,
    #[serde(default)]
    descripcion: String,
    #[serde(default)]
    comentarios: Vec<RawComment>,
}

#[derive(Debug, Deserialize)]
struct RawComment {
    #[serde(flatten)]
    msg: RawMessage,
    #[serde(default)]
    respuestas: Vec<RawMessage>,
}

#[derive(Debug, Deserialize)]
struct RawMessage {
    id: String,
    #[serde(default)]
    usuario: String,
    #[serde(default)]
    nombre: String,
    #[serde(default)]
    es_mio: bool,
    #[serde(default)]
    texto: String,
    fecha: DateTime<Utc>,
    #[serde(default)]
    likes: u64,
    #[serde(default)]
    responde_a: Option<String>,
}

impl From<RawMessage> for Message {
    fn from(r: RawMessage) -> Self {
        Message {
            id: r.id,
            user: r.usuario,
            display_name: r.nombre,
            text: r.texto,
            published_at: r.fecha,
            likes: r.likes,
            is_mine: r.es_mio,
            reply_to: r.responde_a,
        }
    }
}

/// Parses the contents of a `tiktok.json` file.
pub fn parse_tiktok(json: &str) -> Result<TiktokImport, TiktokError> {
    let file: File = serde_json::from_str(json)?;
    let raw_posts = file.posts.ok_or(TiktokError::NotTiktok)?;

    let mut posts = Vec::with_capacity(raw_posts.len());
    let mut threads = Vec::new();
    for p in raw_posts {
        posts.push(Post {
            platform: Platform::TikTok,
            id: p.id.clone(),
            title: p.descripcion,
            url: p.url,
        });
        for c in p.comentarios {
            threads.push(Thread {
                platform: Platform::TikTok,
                post_id: p.id.clone(),
                root: c.msg.into(),
                replies: c.respuestas.into_iter().map(Message::from).collect(),
            });
        }
    }
    Ok(TiktokImport {
        community: Community { posts, threads },
        downloaded_at: file.bajado,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = r#"{
      "bajado": "2026-12-03T06:28:46.179Z",
      "posts": [
        { "id": "p1", "url": "https://example.invalid/p1", "descripcion": "Video de prueba",
          "comentarios": [
            { "id": "c1", "usuario": "ana_demo", "nombre": "Ana", "es_mio": false,
              "texto": "hola", "fecha": "2026-11-20T03:38:40.000Z", "likes": 8,
              "respuestas": [
                { "id": "r2", "usuario": "own_account", "nombre": "Demo", "es_mio": true,
                  "texto": "gracias", "fecha": "2026-11-22T15:45:56.000Z", "likes": 0 },
                { "id": "r1", "usuario": "beto_demo", "nombre": "Beto", "es_mio": false,
                  "texto": "yo tambien", "fecha": "2026-11-22T15:00:00.000Z", "likes": 1,
                  "responde_a": "c1" }
              ] },
            { "id": "c2", "usuario": "caro_demo", "nombre": "Caro", "es_mio": false,
              "texto": "[sin texto: sticker, GIF o imagen]", "fecha": "2026-11-21T00:00:00.000Z",
              "likes": 0, "respuestas": [] }
          ] },
        { "id": "p2", "descripcion": "", "comentarios": [] }
      ]
    }"#;

    #[test]
    fn maps_posts_threads_and_replies() {
        let imp = parse_tiktok(SAMPLE).unwrap();
        assert!(imp.downloaded_at.is_some());
        let c = &imp.community;
        assert_eq!(c.posts.len(), 2);
        assert_eq!(c.posts[0].title, "Video de prueba");
        assert_eq!(c.posts[1].url, None);
        assert_eq!(c.threads.len(), 2);
        let t = &c.threads[0];
        assert_eq!(t.platform, Platform::TikTok);
        assert_eq!(t.post_id, "p1");
        assert_eq!(t.root.user, "ana_demo");
        assert_eq!(t.root.likes, 8);
        assert_eq!(t.replies.len(), 2);
        assert!(t.replies[0].is_mine);
        assert_eq!(t.replies[1].reply_to.as_deref(), Some("c1"));
    }

    #[test]
    fn imported_threads_feed_the_pending_logic() {
        let imp = parse_tiktok(SAMPLE).unwrap();
        let items = crate::pending(&imp.community.threads);
        // c1 was answered after beto's reply; c2 (a sticker) is new.
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].message.id, "c2");
        assert_eq!(items[0].content, crate::ContentCategory::Sticker);
    }

    #[test]
    fn rejects_json_without_posts() {
        assert!(matches!(
            parse_tiktok(r#"{"hola": 1}"#),
            Err(TiktokError::NotTiktok)
        ));
    }

    #[test]
    fn rejects_invalid_json() {
        assert!(matches!(
            parse_tiktok("no es json"),
            Err(TiktokError::Json(_))
        ));
    }

    #[test]
    fn missing_optional_fields_use_defaults() {
        let json = r#"{ "posts": [ { "id": "p", "comentarios": [
            { "id": "c", "fecha": "2026-11-20T03:38:40Z" } ] } ] }"#;
        let imp = parse_tiktok(json).unwrap();
        assert_eq!(imp.downloaded_at, None);
        let root = &imp.community.threads[0].root;
        assert_eq!(root.text, "");
        assert!(!root.is_mine);
    }
}
