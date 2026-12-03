# CLAUDE.md — community-handler

App de escritorio **Tauri v2** (backend Rust + webview de HTML/JS sin framework ni build)
que muestra los comentarios **sin responder** de varias plataformas (YouTube y TikTok hoy),
con categorías, filtros y búsqueda. Es de **solo lectura**: no publica, responde ni borra
nada. Además conserva lo del proyecto original (*YouTube Community Parser*): análisis de
comunidad (rankings), histórico local en SQLite y herramientas de creador, con refinado por
IA **pago** detrás de un gate de confirmación de costo. La documentación para humanos está en
`README.md`; acá van las reglas de trabajo.

## Regla del repo: es PÚBLICO — cero datos reales, cero referencias

Nada real va a git ni a GitHub, de ningún tipo: ni nombres de canales, cuentas, obras o
personas, ni usuarios, textos, fechas, ids o cifras reales, ni rutas de la máquina de quien
desarrolla. Vale para código, tests, fixtures, docs, mensajes de commit, nombres de ramas,
capturas y el historial.

- Los datos reales viven solo en `datos-reales/` (ignorada por git) o fuera del árbol; el
  archivo de fuentes locales vive en la carpeta de datos de la app.
- Tests, fixtures y la captura del README usan datos inventados y genéricos (`user_a`,
  «great video»); el modo de ejemplo de la app (`load_community_demo`) también.
- Cada máquina de desarrollo debería tener guardas locales **sin versionar** (`pre-commit`,
  `commit-msg`, `pre-push`) que lean una lista de términos prohibidos de un archivo **fuera**
  del repo y bloqueen un commit o push que la contenga. Antes de cada commit se lee
  `git diff --cached` completo; los commits nombran sus archivos (`git add -- <rutas>`).
- La API key de YouTube se pide en la UI; no se guarda ni se imprime.
- Commits y comentarios de código en inglés (conventional commits: `feat(core): …`).

## Estructura

- Workspace Rust: `crates/core` (dominio puro `sdp-core`), `crates/storage` (`sdp-storage`,
  SQLite), `crates/llm` (`sdp-llm`), `src-tauri` (`sdp-desktop`). Los crates conservan el
  prefijo histórico `sdp-` (el proyecto se llamó `youtube-community-parser`).
- `crates/core`: `community.rs` (formato común `Thread`/`Message`, `pending()`,
  `classify_content()`, `summarize()`, `ranking_inputs()`), `tiktok.rs` (lector del archivo
  de comentarios), `sources.rs` (configuración de fuentes locales: validación y huella),
  más los módulos de las herramientas de creador (`text`, `ideas`, `seo`, `benchmark`,
  `cost`, `insight`). **Toda la lógica de «sin responder» y de categorías vive ahí, una sola
  vez**; las fuentes solo traducen al formato común y la interfaz solo filtra.
- `src-tauri/src`: `youtube.rs` y `youtube_community.rs` (cliente de la API),
  `community_cmds.rs` (comandos y estado de la vista), `external.rs` (ejecuta comandos
  locales) y `external_cmds.rs` (sus comandos), `confirm.rs` (gate de costo), `lib.rs`.
- `app/`: `index.html`, `styles.css`, `main.js` (rankings y herramientas), `pending-view.js`
  (pantalla «sin responder»), `sources-view.js` (fuentes locales), `lib/` (helpers puros con
  tests de Node: filtros, formulario de fuentes, nombres globales, `escapeHtml`).
- `docs/`: la captura del README (datos inventados). Archivos del proyecto: `README.md`,
  `plan.md`, `memoria.md` (hechos con fecha), `decisiones.md` (D-n, no se borran: se
  reemplazan y se marcan).

## Fuentes locales (seguridad)

Un comando por plataforma, en un archivo local (`sources.json` en la carpeta de datos de la
app, o la ruta de `COMMUNITY_HANDLER_SOURCES`), nunca del repo. Programa y argumentos como
lista, **sin shell** (se rechazan `cmd`, `powershell`, `bash`…); un comando solo corre si el
usuario confirmó su huella exacta (cualquier cambio la invalida); un proceso por plataforma,
con tope de tiempo y cancelar que mata el árbol. Las claves no pasan por argumentos. Detalle
en `README.md` (modelos de amenaza) y en `decisiones.md` (D-10, D-11).

## Toolchain y gate local

Necesita Rust estable con target MSVC, los VS C++ Build Tools, WebView2 y Node 22+ (ver «Gate
MSVC»). Antes de pushear, correr el mismo gate que corre el CI (`just ci` lo resume):

```bash
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo build --workspace
node --test "app/lib/*.test.js"
```

Abrir la app: `cargo run -p sdp-desktop`. La interfaz (`app/`) se embebe al compilar: tras
editarla hay que volver a compilar. Si tu entorno no permite ejecutar binarios compilados bajo
el `target/` del repo, apuntá `CARGO_TARGET_DIR` a otra ubicación donde sí se pueda.

Un test (`crates/core/tests/readme_examples.rs`) parsea con el código real los ejemplos JSON
del README y comprueba sus links internos: al cambiar un formato, actualizar el README.

## Gate MSVC

`src-tauri` linkea con MSVC (necesita los VS C++ Build Tools + WebView2). El CI
(`.github/workflows/ci.yml`) corre `fmt + clippy + test + build` y los tests del front en
`windows-latest`. `RUSTFLAGS: -D warnings` — clippy no tolera warnings.
