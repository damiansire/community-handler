# Comandos de desarrollo de community-handler.
# `just ci` corre el mismo gate que el CI (.github/workflows/ci.yml).

# Formatear el código.
fmt:
    cargo fmt --all

# Formato verificado + clippy sin warnings (todo el workspace, incluidos los tests).
check:
    cargo fmt --all -- --check
    cargo clippy --workspace --all-targets -- -D warnings

# Tests del workspace y del front (filtros, formulario de fuentes, nombres globales).
test:
    cargo test --workspace
    node --test "app/lib/*.test.js"

# Build de todo el workspace.
build:
    cargo build --workspace

# El gate completo del CI (mismos comandos).
ci: check test build

# Build optimizado.
build-release:
    cargo build --release

# Abrir la app de escritorio. La interfaz (app/) se embebe al compilar: tras
# editarla, volver a correr este comando.
run:
    cargo run -p sdp-desktop

# Modo dev de Tauri (requiere `cargo install tauri-cli`).
dev:
    cargo tauri dev
