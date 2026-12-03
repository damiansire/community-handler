# Memoria de community-handler

Hechos sueltos con fecha y fuente. Lo nuevo arriba; se agrega, no se reescribe. Es un archivo
de un repo público: sin datos reales (ver D-8).

- 2026-12-03 — Documentación al día: README reescrito (alcance, formatos, categorías, fuentes
  locales, arquitectura, tres modelos de amenaza), `CLAUDE.md`, `plan.md` (estado y pendientes),
  `justfile` (`just ci` = gate del CI) y D-12/D-13. Los ejemplos del README los parsea un test.
- 2026-12-03 — Pendiente de confirmar con quien mantiene el repo: `plan.md` decía que los
  commits van «sin atribución a Claude», pero los commits actuales llevan el trailer de
  coautoría; se dejó escrito solo «commits en inglés, conventional commits».
- 2026-12-03 — Cómo ver la ventana real desde una sesión: lanzar `target/debug/sdp-desktop.exe`
  con `WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS=--remote-debugging-port=9222` y hablarle por CDP
  (`ws://127.0.0.1:9222/devtools/page/…`) para ejecutar JS y sacar capturas de la página sin
  tocar la pantalla. Cada cambio de `app/` pide recompilar (`cargo build -p sdp-desktop`)
  porque Tauri embebe los assets.
- 2026-12-03 — Probado en la ventana real con datos locales en cuatro tamaños de ventana y con
  una clave de API inválida (la llamada real vuelve `badRequest` sin imprimir la clave).
  **Sin probar:** lectura de YouTube con una clave real (solo con wiremock).
- 2026-12-03 — Pendiente: abrir el video desde la tarjeta, guardar lo último leído de YouTube
  para no gastar cuota al abrir, y la etapa de responder.
