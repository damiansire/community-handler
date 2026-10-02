# CLAUDE.md — youtube-community-parser

App de escritorio **Tauri v2** (backend Rust + webview vanilla JS) que ingiere
comentarios de YouTube, persiste un histórico local (SQLite) y ofrece refinado
con IA **pago** tras un gate de confirmación de costo.

- Workspace Rust: `crates/core` (dominio `sdp-core`), `crates/storage`
  (`sdp-storage`, SQLite), `crates/llm` (`sdp-llm`), `src-tauri` (`sdp-desktop`).
- Frontend: `app/` (index.html + main.js + styles.css), sin framework ni build.
- Es un **clone** de github.com/damiansire/Subscriptor-Data-Parser.

## Toolchain y gate local

Necesita Rust estable con target MSVC, los VS C++ Build Tools y WebView2 (ver
"Gate MSVC" abajo). Antes de pushear, correr el mismo gate que corre el CI:

```bash
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo build --workspace
```

Si tu entorno no permite ejecutar binarios compilados bajo el `target/` del
repo, apuntá `CARGO_TARGET_DIR` a otra ubicación donde sí se pueda.

## Gate MSVC

`src-tauri` linkea con MSVC (necesita los VS C++ Build Tools + WebView2). El CI
(`.github/workflows/ci.yml`) corre `fmt + clippy + test + build` en
`windows-latest`. `RUSTFLAGS: -D warnings` — clippy no tolera warnings.
