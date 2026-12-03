# CLAUDE.md — community-handler

App de escritorio **Tauri v2** (backend Rust + webview vanilla JS) que muestra los
comentarios **sin responder** de YouTube y TikTok (solo lectura), con categorías,
filtros y búsqueda; además ingiere comentarios de YouTube, persiste un histórico
local (SQLite) y ofrece refinado con IA **pago** tras un gate de confirmación de costo.

- Workspace Rust: `crates/core` (dominio `sdp-core`), `crates/storage`
  (`sdp-storage`, SQLite), `crates/llm` (`sdp-llm`), `src-tauri` (`sdp-desktop`).
- Frontend: `app/` (index.html + main.js + styles.css), sin framework ni build.
- Antes se llamaba `youtube-community-parser` (y su origen es Subscriptor-Data-Parser);
  los crates conservan el prefijo histórico `sdp-`.

## Regla del repo: es PÚBLICO

Nunca commitear comentarios reales, nombres de usuario reales ni claves. Los datos
reales van en `datos-reales/` (ignorada por git); los tests usan datos inventados. La
API key de YouTube se pide en la UI y no se guarda ni se imprime.

## Qué hace la vista «sin responder»

- `crates/core/src/community.rs`: formato común (`Thread`/`Message`), `pending()`
  (nuevo / te contestó después de tu respuesta / respuesta a un comentario tuyo),
  `classify_content()` (8 categorías, la primera regla que coincide gana),
  `summarize()` y `ranking_inputs()`. Toda esa lógica vive ahí, una sola vez.
- `crates/core/src/tiktok.rs`: lee el `tiktok.json`. `src-tauri/src/youtube_community.rs`:
  lee `commentThreads` de un canal. `src-tauri/src/community_cmds.rs`: comandos y estado.
- `app/lib/pending-filter.js` (filtros y búsqueda, con tests de Node) y
  `app/pending-view.js` (pantalla).
- `crates/core/src/sources.rs` (configuración de fuentes locales: validación, huella),
  `src-tauri/src/external.rs` (ejecuta el proceso: sin shell, uno por plataforma, salida en
  vivo, tope de tiempo, cancelar mata el árbol) y `src-tauri/src/external_cmds.rs` (comandos,
  confirmación del comando exacto). UI: `app/sources-view.js` y `app/lib/source-form.js`.
  Un comando solo corre si el usuario confirmó su huella; el archivo de configuración es local
  (carpeta de datos de la app o `COMMUNITY_HANDLER_SOURCES`), nunca del repo.
- Esta versión **no publica ni borra nada** en YouTube ni TikTok.

## Toolchain y gate local

Necesita Rust estable con target MSVC, los VS C++ Build Tools y WebView2 (ver
"Gate MSVC" abajo). Antes de pushear, correr el mismo gate que corre el CI:

```bash
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo build --workspace
node --test "app/lib/*.test.js"
```

Si tu entorno no permite ejecutar binarios compilados bajo el `target/` del
repo, apuntá `CARGO_TARGET_DIR` a otra ubicación donde sí se pueda.

## Gate MSVC

`src-tauri` linkea con MSVC (necesita los VS C++ Build Tools + WebView2). El CI
(`.github/workflows/ci.yml`) corre `fmt + clippy + test + build` en
`windows-latest`. `RUSTFLAGS: -D warnings` — clippy no tolera warnings.
