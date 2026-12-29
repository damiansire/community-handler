# Decisiones de community-handler

Decisiones del proyecto (D-n). Nunca se borran: se reemplazan. Antes de cambiar algo,
revisar que no contradiga una vigente; toda decisión nueva va en el mismo commit que el cambio.

## D-1 — El repo se llama `community-handler`

Antes era `youtube-community-parser` (app Tauri v2, núcleo Rust, interfaz HTML/JS). La app
sirve para varias plataformas, así que cambió el nombre del repo, del README, de
`Cargo.toml`, de `tauri.conf.json` (`productName` y título de la ventana) y de la interfaz.
**No cambian** los crates internos (siguen con el prefijo histórico `sdp-`) ni el
`identifier` de Tauri: cambiarlo movería la carpeta de datos de la app y dejaría huérfano el
histórico SQLite local.

## D-2 — Primera versión solo lectura

La app muestra lo que falta responder; **no publica, responde ni borra** nada en ninguna
plataforma. Responder desde la app es una etapa posterior.

## D-3 — Un formato común y la lógica una sola vez, en `sdp-core`

Cada fuente solo traduce sus datos a `Thread`/`Message` (`crates/core/src/community.rs`).
«Sin responder», el tipo de cada pendiente, la categoría por contenido, los resúmenes y los
rankings se calculan ahí, con tests, y son idénticos para todas las plataformas. La interfaz
no decide qué es un pendiente: solo filtra y busca sobre lo ya clasificado.

## D-4 — Qué es «sin responder»

Se comparan fechas reales (algunas fuentes entregan las respuestas más nuevas primero):

- comentario de otra persona **sin ninguna respuesta nuestra** → *comentario nuevo*;
- ya respondimos en el hilo: cada respuesta de otros **posterior a nuestra última** →
  *te contestó después de tu respuesta*;
- comentario escrito por nosotros: cada respuesta de otros **sin respuesta nuestra después** →
  *respuesta a un comentario tuyo*.

El canal propio se reconoce por el identificador de autor (YouTube) o por el marcador
`es_mio` del archivo (TikTok).

## D-5 — Categorías por contenido: reglas explícitas, la primera que coincide gana

Orden: sticker/GIF/imagen sin texto → solo emojis → primero/segundo (llegó temprano; texto de
5 palabras o menos) → pide parejas (términos genéricos y la forma «a x b») → pide más o
cuándo sale → elogio/risa/gracias (texto de 8 palabras o menos y sin «?») → corto (12
caracteres o menos) → opinión, duda o pregunta. Se ignora el alargado de letras. Las reglas
son léxicos genéricos en español: no llevan nombres de personajes, de canales ni de obras.

## D-6 — YouTube se lee por `commentThreads` con API key

`allThreadsRelatedToChannelId` trae los hilos de todo el canal sin recorrer sus videos (1
unidad por 100 hilos); los hilos con más respuestas de las que la API incluye se completan
con `comments.list` (1 unidad c/u); los títulos, con `videos.list`. No hace falta OAuth para
leer. El canal se ingresa en la interfaz: el código no trae ninguno. La clave se pide en la
interfaz, vive solo en memoria (`SecretString`) y viaja en un encabezado, nunca en la URL, para
que no quede en un registro ni en un mensaje de error; tampoco se siguen redirecciones, que la
llevarían a otro servidor. Tope por defecto: 30 páginas; si se alcanza o se acaba la cuota, se
muestra lo leído marcado como parcial.

## D-7 — TikTok se importa de un archivo JSON

Se elige el archivo o se pega su ruta (se recuerda la última). No hay conexión directa con
TikTok. **Ampliada por D-10**: además se puede ejecutar un comando local que deja ese archivo
(sigue vigente la importación manual).

## D-8 — El repo es público: no lleva nada real, de ningún tipo

Ni nombres de canales, perfiles, obras o personajes, ni usuarios, textos, fechas, ids o cifras
reales, ni rutas de la máquina de quien desarrolla. Esto vale para código, tests, fixtures,
README, documentación, mensajes de commit, capturas y el historial. Los tests, la captura del
README y el modo de ejemplo (`load_community_demo`) usan datos inventados y genéricos. Los
datos reales viven solo en `datos-reales/` (en `.gitignore`) o fuera del árbol. La prueba
contra un archivo real (`crates/core/tests/real_tiktok.rs`) está `#[ignore]`, lee la ruta de
`COMMUNITY_TIKTOK_JSON` e imprime solo cantidades. Antes de cada commit y de cada push se
busca en el árbol y en el historial (`git grep` con los términos prohibidos).

## D-9 — El CI se arregla y suma los tests del front

El CI estaba en rojo por `clippy::double_must_use` (toolchain más nuevo) en el trait de
`sdp-llm`: se silencia con un `allow` comentado. Se suma `node --test "app/lib/*.test.js"`
(filtros y búsqueda) al workflow y al `justfile`.

## D-10 — Fuentes locales: la app ejecuta comandos que el usuario configura

Además de importar un archivo, la app puede ejecutar el comando local que baja los comentarios
de una plataforma y cargar el archivo que deja. Contrato genérico: un comando por plataforma
(programa, argumentos, carpeta, archivo de salida, formato `tiktok` o `common`, tope de
tiempo), guardado en un archivo local fuera del repo (carpeta de datos de la app o
`COMMUNITY_HANDLER_SOURCES`). Nada de un comando real se escribe en código, tests ni docs;
los tests usan una fuente falsa (`node -e`) que escribe JSON inventado.

## D-11 — Seguridad de las fuentes locales

- Programa y argumentos como lista, **sin shell ni interpolación**; se rechazan las shells
  (`cmd`, `powershell`, `bash`…) y los caracteres de control. Nada de un comentario ni de la
  red entra jamás en un comando.
- Se muestra el comando exacto y hay que **confirmarlo**; la confirmación es una huella
  (FNV-1a) del programa, los argumentos, la carpeta, la salida y el formato. Cualquier cambio
  la invalida; un comando sin confirmar no corre. Límite honesto: la confirmación es un gesto
  de la interfaz; un webview comprometido podría llamar a los comandos, el mismo borde de
  confianza que la API key y el gate de costo (la app no carga contenido remoto).
- Un proceso por plataforma a la vez, en segundo plano, con salida en vivo, tope de tiempo
  (30 min por defecto) y cancelación que mata el árbol de procesos (`taskkill /T` en Windows).
- Las claves no pasan por argumentos: el hijo hereda el entorno de la app y nunca se leen,
  guardan ni imprimen. Al terminar bien se lee el archivo de salida, y se rechaza uno que esa
  ejecución no escribió (fecha de modificación anterior al inicio).

## D-12 — La documentación se verifica con tests

Los ejemplos JSON del README (formato común, archivo de TikTok y `sources.json`) se parsean
con el código real y sus links y anclas internos se comprueban
(`crates/core/tests/readme_examples.rs`): un formato que cambia sin actualizar el README rompe
el build. El README es la documentación para humanos (formatos, categorías con sus reglas,
fuentes, arquitectura y modelos de amenaza); `CLAUDE.md` tiene las reglas de trabajo y
`plan.md` el estado y lo pendiente. Los comandos documentados son los del CI.

## D-13 — Guardas locales para el repo público

Además de D-8, cada máquina de desarrollo lleva guardas locales **sin versionar**
(`pre-commit`, `commit-msg`, `pre-push`) que leen una lista de términos prohibidos de un archivo
**fuera** del repo (los términos mismos son referencias) y bloquean: términos en el diff, en un
nombre de archivo, en el mensaje, en la identidad del autor o en el nombre de la rama; archivos
de `datos-reales/` o de la carpeta de datos de la app; y `.json`/`.md`/imágenes nuevos fuera de
las rutas acordadas (documentos del proyecto y carpetas `fixtures`). `pre-push` revisa todos los
commits que se suben. Si falta la lista, bloquean (fallan cerrado). El historial se reescribió una
vez para cumplir D-8; GitHub puede conservar los commits viejos por su SHA hasta que su soporte
los purgue.
