# Community Handler

[![CI](https://github.com/damiansire/community-handler/actions/workflows/ci.yml/badge.svg)](https://github.com/damiansire/community-handler/actions/workflows/ci.yml)
[![License: MIT](https://img.shields.io/badge/license-MIT-blue.svg)](LICENSE)

A desktop app (Tauri v2, Rust core, plain HTML/JS interface) to **see, filter and
categorize the comments that still wait for your answer** on several platforms
(YouTube and TikTok today), and to get to know who comments the most and the least.

**Read only.** This version never posts, replies to or deletes anything on any
platform. Answering from the app is a later stage (see [Status](#status)).

![Unanswered view with sample data](docs/pending-view.png)

*The screenshot uses invented sample data (the "Ver con datos de ejemplo" button).
The interface is in Spanish.*

The goal is to help communities become stronger and get to know each other better.
Use it ethically and for the common good.

## Contents

- [What it does](#what-it-does)
- [What counts as unanswered](#what-counts-as-unanswered)
- [Content categories](#content-categories)
- [Common comment format and accepted files](#common-comment-format-and-accepted-files)
- [Sources](#sources)
- [Architecture](#architecture)
- [Threat models](#threat-models)
- [Requirements](#requirements) · [Development](#development) · [Public repository rules](#public-repository-rules)
- [Status](#status)

## What it does

- **Unanswered view** (default tab): every message waiting for an answer, on all the
  loaded platforms, with its type and its content category. Filters by platform,
  type, content and video, an "only repeaters" filter (people with several pending
  messages), accent-insensitive search, and counts that tell how many messages each
  chip would show.
- **Rankings** (tab *Comunidad*): who comments the most and the least, over all the
  loaded platforms together or one by one.
- **Sources**: YouTube read directly with an API key; TikTok from a comments file;
  and **local sources** (a download command you configure, run from the app with an
  *Actualizar* button, with live output and a confirmation of the exact command).
- **Creator tools** (tab *Herramientas*): keywords and topics of the community, video
  ideas, SEO audit, competitor benchmark and a paid, opt-in AI refinement behind a
  cost-confirmation gate. They come from the original project and still work over
  the local history.

## What counts as unanswered

One rule, computed once in `crates/core/src/community.rs` and identical for every
platform. It compares real dates (some sources return the newest replies first).

| Type | When |
|---|---|
| *Comentario nuevo* (new comment) | A top-level comment from someone else with **no reply of yours**. |
| *Te contestó después de tu respuesta* (follow-up) | You already replied in the thread; each reply from others written **after your last reply** is pending. |
| *Respuesta a un comentario tuyo* (reply to your own comment) | A comment you wrote yourself; each reply from others with **no later reply of yours** is pending. |

Your own account is recognized by the author id (YouTube) or by the `es_mio` flag of
the file (TikTok).

## Content categories

Each pending message gets exactly **one** category: the rules are tried in this order
and the first that matches wins. They are plain, tested rules (generic Spanish word
lists, no names of channels, works or people).

| # | Category | Rule |
|---|---|---|
| 1 | Sticker, GIF or image | Empty text, or text starting with `[sin texto`. |
| 2 | Only emojis | Only emoji characters (and joiners, spaces, `! ? . , ¡ ¿ ~`), at least one emoji. |
| 3 | First / second | 5 words or fewer and one starts with `primer`, `segund`, `sugund`, `tercer`, `tempran`, or is `first` / `second`. |
| 4 | Asks for couples | A word among `yaoi`, `yuri`, `shonenai`, `ship`, `shipp`, `shippeo`, `shipear`, or the form "a x b" (a lone `x` between two words of 3+ letters, in 8 words or fewer). |
| 5 | Asks for more | A wish verb (`quiero`, `espero`, `ojalá`…) with a more/next word; `sube`/`saca`/`haz` with `más`; or phrases such as "cuándo sale", "más capítulos", "que duren", "siguiente", "próxima parte", "otra parte", "sigue". |
| 6 | Praise, laughter, thanks | 8 words or fewer, no `?`, and a praise word (`gracias`, `genial`, `excelente`, `bueno`, `amo`, `encanta`, `xd`, `lol`…) or a laugh (`jaja`, `jeje`, `jsjs`, `kkk`…). |
| 7 | Short | 12 characters or fewer. |
| 8 | Opinion, doubt or question | Everything else. |

Text is normalized first: lowercase, no accents, punctuation turned into spaces, and
runs of three or more equal letters collapsed ("graciaaass" → "gracias"). The full
word lists are in `crates/core/src/community.rs`, next to their tests.

## Common comment format and accepted files

Every source is translated into the same shape (`Thread` and `Message`, serialized
with `serde`); nothing downstream knows which platform a comment came from.

```jsonc
// The common format ("format": "common" in a local source). All dates are UTC ISO 8601.
{
  "posts": [
    { "platform": "youtube", "id": "video_1", "title": "Sample video", "url": null }
  ],
  "threads": [
    {
      "platform": "youtube",            // "youtube" | "tiktok"
      "post_id": "video_1",
      "root": {                         // the top-level comment
        "id": "c1", "user": "user_a", "display_name": "User A",
        "text": "great video", "published_at": "2025-01-01T10:00:00Z",
        "likes": 2, "is_mine": false, "reply_to": null
      },
      "replies": [                      // optional, any order
        { "id": "c1.r1", "user": "me", "display_name": "Me", "text": "thanks!",
          "published_at": "2025-01-01T11:00:00Z", "likes": 0, "is_mine": true, "reply_to": null }
      ]
    }
  ]
}
```

`display_name`, `likes`, `is_mine`, `reply_to`, `replies`, `title` and `url` are
optional. `reply_to` is the id of the reply a reply answers, when the platform tells.

**The TikTok comments file** (`"format": "tiktok"`, or imported from the sidebar) is
what a download script of the account owner writes. Its keys are in Spanish because
the file format predates this project:

```jsonc
{
  "bajado": "2025-01-01T12:00:00Z",       // optional: when it was downloaded
  "posts": [ {
    "id": "post_1", "url": "https://example.invalid/post_1", "descripcion": "Sample post",
    "comentarios": [ {
      "id": "c1", "usuario": "user_a", "nombre": "User A", "es_mio": false,
      "texto": "great video", "fecha": "2025-01-01T10:00:00Z", "likes": 2,
      "respuestas": [
        { "id": "r1", "usuario": "me", "nombre": "Me", "es_mio": true,
          "texto": "thanks!", "fecha": "2025-01-01T11:00:00Z", "likes": 0,
          "responde_a": null }            // optional
      ]
    } ]
  } ]
}
```

A comment without text (a sticker) is written as `"[sin texto: sticker, GIF o imagen]"`.

## Sources

| Source | How it gets the comments |
|---|---|
| YouTube | `commentThreads` of the Data API v3 with an **API key** (no OAuth to read): the threads of the whole channel with their replies. 1 quota unit per 100 threads, plus 1 for each thread with more replies than the API embeds, plus 1 per 50 videos for the titles. Enter the channel id (`UC…`, not the `@handle`) and the key in the app; default cap: 30 pages, and a cut by cap or quota shows what was read marked as *partial*. |
| TikTok file | Pick the JSON file or paste its path; the last path is remembered and reloaded at start. |
| Local source | A command you configure that downloads the comments and leaves a file (see below). |

### Local sources: refresh with your own download command

*Fuentes locales → Configurar…* saves **one command per platform** in a local file
that never goes to the repository: `sources.json` in the app's data folder (Tauri
`app_data_dir`), or the path in the `COMMUNITY_HANDLER_SOURCES` environment
variable. You can edit it by hand; the app validates it on every read.

| Field | Meaning |
|---|---|
| `platform` | `"youtube"` or `"tiktok"`; one source per platform. |
| `label` | Text of the button (default "Actualizar <platform>"). |
| `program` | The executable. Never a shell. |
| `args` | List of arguments, one element each, passed as is (no interpolation). |
| `cwd` | Working folder (optional). |
| `output` | The file the command leaves; read when it ends well. |
| `format` | `"tiktok"` (the file above) or `"common"` (the common format). |
| `timeout_secs` | Time limit in seconds (default 1800, maximum 86400). |

```json
{ "sources": [ {
  "platform": "tiktok", "label": "Get comments",
  "program": "node", "args": ["download-comments.js", "--out", "comments.json"],
  "cwd": "path/to/your/scripts", "output": "path/to/your/scripts/comments.json",
  "format": "tiktok", "timeout_secs": 900
} ] }
```

How it behaves:

- The dialog shows the **exact command** and asks to confirm it. The confirmation is a
  fingerprint of platform, program, arguments, folder, output and format: changing any
  of them (not the label or the time limit) needs a new confirmation, and an
  unconfirmed command does not run.
- *Actualizar* starts it **in the background**, one process per platform at a time.
  The output (stdout and stderr) streams into a panel with the state: running,
  finished, failed with its exit code, cancelled, timed out. *Cancelar* stops the
  whole process tree.
- When it ends well, its output file replaces that platform's comments. A file that
  the run did not write (older than the start) is refused.
- The process inherits the app's environment: a key it needs goes in an environment
  variable of your user, never in `args`. The app does not read, store or print it.

## Architecture

```
platform sources                       pure domain                    desktop app
┌───────────────────────────┐   ┌─────────────────────────┐   ┌──────────────────────────┐
│ YouTube Data API (reqwest)│──▶│ sdp-core                │──▶│ src-tauri (Tauri v2)     │
│ TikTok comments file      │──▶│  Thread / Message       │   │  #[tauri::command]s,     │
│ local source (a command   │──▶│  pending(), categories, │   │  state, local runner     │
│   that leaves a file)     │   │  summaries, rankings    │   └────────────┬─────────────┘
└───────────────────────────┘   └─────────────────────────┘                ▼
                                                              app/ (HTML/CSS/JS, no build)
                                                              unanswered view · rankings · tools
```

Each platform only translates its data into the common model; the unanswered logic,
the categories, the summaries and the rankings are computed **once**, in Rust, with
tests. The interface only filters and searches what the core already classified.

Ingestion is **native in Rust** (no Node sidecar, nothing needed on the user's
machine for YouTube). Internal crates keep the historical `sdp-` prefix.

| Folder | What it is |
|---|---|
| `crates/core` | `sdp-core`, pure domain, no network, no UI: `community.rs` (model, unanswered, categories, summaries), `tiktok.rs` (file reader), `sources.rs` (local-source configuration: validation, fingerprint), rankings, and the creator-tool modules (`text`, `ideas`, `seo`, `benchmark`, `cost`, `insight`). |
| `crates/storage` | `sdp-storage`: local SQLite history (idempotent upsert, see `crates/storage/tests/`). |
| `crates/llm` | `sdp-llm`: multi-provider AI refinement behind the paid cost gate, tested against a mocked server. |
| `src-tauri` | `sdp-desktop`: Tauri backend. `youtube.rs` and `youtube_community.rs` (API client), `community_cmds.rs` (unanswered view commands and state), `external.rs` (runs local commands) and `external_cmds.rs` (their commands), `confirm.rs` (cost gate). |
| `app` | The interface. `pending-view.js` (unanswered screen), `sources-view.js` (local sources), `main.js` (rankings and creator tools), and `lib/` (pure helpers tested with `node --test`). |
| `docs` | The screenshot (invented data). |

## Threat models

This is a **single-user desktop app** that loads no remote content. The three
boundaries below share that scope.

### API key (YouTube Data API v3)

- **What it protects.** The key is typed in the UI, crosses IPC once and is wrapped in
  [`secrecy::SecretString`](https://docs.rs/secrecy): never logged, never printed via
  `Debug`, zeroized on drop; exposed only for the instant it takes to put it in a request
  header (`x-goog-api-key`), never in the URL. Redirects are not followed, so it cannot
  reach another server.
- **What it does not protect.** The key is not persisted (asked every session) and the
  app does not defend against another process of the same user reading its memory.
  An OS keychain would be disproportionate here.
- **Hygiene.** The key travels over HTTPS and never through a command line.

### Cost-confirmation gate (paid AI)

Paid operations go **estimate → confirm → execute**, bound by a single-use token
(`src-tauri/src/confirm.rs`) tied to a fingerprint of operation, amount and corpus.
It protects against accidental spend, TOCTOU and replay. It does **not** defend against
a compromised webview (the token proves estimate and execution agree, not that a human
saw the dialog); defending that would need the backend to drive the confirmation, and
it is deferred because the app loads no untrusted content.

### Local sources (running commands)

- **Closed list.** Only commands from the local configuration run, never text that
  comes from a comment or from the network, and never a command nobody confirmed.
- **No shell.** Program and arguments are a list passed as is; shells (`cmd`,
  `powershell`, `bash`…) and control characters are refused.
- **Exact confirmation.** The dialog shows the command as it will run; any change to it
  invalidates the confirmation (fingerprint).
- **Contained run.** One process per platform, in the background, with a time limit
  and a cancel that kills the whole tree. Its output file must have been written by
  that run. Output lines are shown as text, never as HTML.
- **What it does not protect.** The confirmation is a gesture in the interface: a
  webview running arbitrary code could call the commands itself. Same boundary as the
  other two models: the app loads no remote content.

## Requirements

- **Rust + Cargo** with the **MSVC** toolchain (`stable-x86_64-pc-windows-msvc`); the
  `windows-gnu` toolchain does not work for Tauri on Windows. On Windows, pin it with
  `rustup override set stable-x86_64-pc-windows-msvc`.
- **Visual Studio C++ Build Tools** ("Desktop development with C++") and the
  **WebView2 Runtime** (included in Windows 11).
- **Node.js 22+** for the front-end tests (and for the fake source of the local-source
  tests).
- A **YouTube Data API v3 key** to read YouTube
  ([how to get one](https://developers.google.com/youtube/v3/getting-started)).

## Development

The same gate CI runs (see `.github/workflows/ci.yml`; `just check` and `just test`
run the same commands):

```bash
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo build --workspace
node --test "app/lib/*.test.js"
```

Run the app:

```bash
cargo run -p sdp-desktop      # builds and opens the window
```

The interface (`app/`) is embedded in the binary at compile time: after editing it,
build again. `cargo tauri dev` also works if you installed `tauri-cli`.

Useful extras:

```bash
# Sanity numbers over a private comments file (prints counts only, never text)
COMMUNITY_TIKTOK_JSON=$PWD/datos-reales/tiktok.json \
  cargo test -p sdp-core --test real_tiktok -- --ignored --nocapture

# Real YouTube API test (ignored by default; needs a key in the environment)
YOUTUBE_KEY_API=... cargo test -p sdp-desktop verifica_fetch_real -- --ignored
```

The tests of local sources run a tiny `node -e` script as a fake source that writes
invented JSON; nothing of a real command is in the repository.

## Public repository rules

This repository is public. **Nothing real goes in it, of any kind**: no channel,
account, work or person names, no real users, comment texts, dates, ids or figures, no
paths of a developer's machine, in code, tests, fixtures, docs, commit messages,
screenshots or history. Tests, fixtures and the README screenshot use invented, generic
data (`user_a`, "great video"). Real exports live in `datos-reales/` (ignored by git) or
outside the tree, and the local-sources file lives in the app data folder.

Recommended: local git hooks (`pre-commit`, `commit-msg`, `pre-push`) that read a
list of forbidden terms from a file **outside** the repository and block a commit or a
push that contains one. They are not versioned, because the terms themselves are the
references to keep out.

## Status

**Done**

- Unanswered view for YouTube (API key) and TikTok (file), with explicit tested
  categories, filters, search, repeaters and cross-platform rankings.
- Local sources: run a configured command per platform, with live output, cancel,
  time limit and exact-command confirmation.
- Creator tools over the local history, with the paid AI refinement behind its gate.

**Next**

- Answering from the app (YouTube needs OAuth; TikTok has no public API for it).
- More platforms (a platform is a translator into the common model).
- Open a post from its card; persist the last YouTube read to save quota.
- Packaging and installing the desktop app.

This project grew out of *YouTube Community Parser*, the community analysis tool
whose rankings and creator tools are still part of the app.

## License

MIT, see [LICENSE](LICENSE).
