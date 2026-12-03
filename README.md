# Community Handler

[![CI](https://github.com/damiansire/community-handler/actions/workflows/ci.yml/badge.svg)](https://github.com/damiansire/community-handler/actions/workflows/ci.yml)
[![License: MIT](https://img.shields.io/badge/license-MIT-blue.svg)](LICENSE)

A desktop app to **handle your community**: it shows, for YouTube and TikTok, every
comment that still waits for your answer, sorted into categories you can filter and
search, and it keeps the original community analysis (who comments the **most**, who
the **least**).

**Read only.** This version never posts, replies to or deletes anything on YouTube or
TikTok. Answering from the app is a later stage.

![Unanswered view with sample data](docs/pending-view.png)

The goal is to help communities become stronger and get to know each other
better. Use it ethically and for the common good.

## The unanswered view

- **What counts as unanswered** (one rule, computed once in `sdp-core`, the same on
  both platforms): a top-level comment with no reply of yours (*new comment*); a reply
  somebody wrote in a thread after your last reply there (*replied after your answer*);
  a reply to a comment you wrote yourself, with no later reply of yours (*reply to your
  comment*).
- **Content categories**, one per message, tried in this order: sticker/GIF/image
  without text, only emojis, first/second (arrived early), asks for couples, asks for
  more or when the next one comes out, praise/laughter/thanks, short (12 characters or
  fewer), and *opinion, doubt or question* as the rest. They are plain rules with tests
  (`crates/core/src/community.rs`).
- **Filters and search**: platform, type, content, video, only people with several
  pending messages ("repeaters") and free text (accent and case insensitive). Each chip
  shows how many messages you would get.
- **Rankings** (most and least active commenters) work over the loaded platforms, all
  together or one by one, in the *Comunidad* tab.

### Sources

| Platform | How it gets the comments |
|---|---|
| YouTube | `commentThreads` of the Data API v3 with an **API key** (no OAuth needed to read): the threads of the whole channel with their replies (1 quota unit per 100 threads, plus 1 for each thread with more replies than the API embeds). Enter the channel id (`UC…`) and the key in the app. |
| TikTok | Imports a JSON file of comments (`posts` → `comentarios` → `respuestas`, with `es_mio` marking your own messages) written by a download script. Pick the file or paste its path. |

### Local sources: refresh with your own download command

Besides importing a file, the app can run the command that downloads the comments
(**Fuentes locales → Configurar…**), follow its output live, and load the file it
leaves. The command is yours and lives only on your machine:

- It is saved in a local file (`sources.json` in the app data folder, or the path in
  `COMMUNITY_HANDLER_SOURCES`), never in the repository. One command per platform:
  program, arguments (one per line), working folder, the output file and its format
  (the TikTok file, or the common model `{ "posts": [...], "threads": [...] }`).
- **No shell.** The program and each argument are passed as is; shells (`cmd`,
  `powershell`, `bash`…) are refused. Nothing from a comment or from the network ever
  becomes part of a command.
- **You confirm the exact command.** The dialog shows it as it will run. Any change to
  the program, an argument, the folder, the output or the format needs a new
  confirmation; an unconfirmed command does not run.
- **Background, one at a time per platform.** The button *Actualizar* starts it and the
  window stays usable; the output (stdout/stderr) streams into a panel, with the state
  (running, finished, failed with its exit code, cancelled, timed out), a **Cancel**
  that stops the whole process tree and a time limit (30 minutes unless you set another).
  When it ends well its output file replaces that platform's comments; a file this run
  did not write is refused.
- **Keys never go through arguments.** The process inherits the app's environment, so a
  key it needs goes in an environment variable of your user; the app does not read,
  store or print it.

Example of the saved file (invented names):

```json
{ "sources": [ {
  "platform": "tiktok", "label": "Get comments",
  "program": "node", "args": ["download-comments.js", "--out", "comments.json"],
  "cwd": "path/to/your/scripts", "output": "path/to/your/scripts/comments.json",
  "format": "tiktok", "timeout_secs": 900
} ] }
```

Real exports are private: keep them in `datos-reales/` (ignored by git). The repo is
public and its tests only use invented data.

## Architecture

```
channel / video
   │
   ▼
[ src-tauri/src/youtube.rs ]  native client (reqwest, async): hits the
   │                       YouTube Data API v3 (commentThreads/playlistItems) → core types
   ▼
[ sdp-core ]    pure Rust domain: common community model (Thread/Message), unanswered
   │                       logic, content categories, summaries, rankings (testable, UI-free)
   │
   ▼
[ src-tauri ]   Tauri v2 desktop app: #[tauri::command] commands
   │
   ▼
[ app ]         webview UI (HTML/CSS/JS): spectrum + commenter roster
```

Ingestion is **native in Rust** (there is no Node sidecar): an async `reqwest`
client that hits the [YouTube Data API v3](https://developers.google.com/youtube/v3)
directly. This makes the app **distributable** (it doesn't require `node` or the
source tree on the end user's machine).

Internal crates use the historical `sdp-` prefix (from "Subscriber Data Parser",
the project's original name).

| Folder           | What it is                                                            |
|------------------|----------------------------------------------------------------------|
| `crates/core`    | Domain: the common community model, unanswered logic, categories, TikTok file parser, the local-source configuration (validation, fingerprint), `Commenter`, `Comment` and the rankings. No network, no UI. |
| `crates/storage` | Local SQLite persistence of the history. Each analysis is saved (idempotent upsert, covered by `crates/storage/tests/`) and `analyze_history` re-analyzes it without spending quota again. |
| `crates/llm`     | `sdp-llm`: multi-provider AI refinement layer (async `dyn`-compatible trait) behind the paid cost-confirmation gate. Adapters tested against a mocked HTTP server (`wiremock`, see `crates/llm/tests/`), no real network. |
| `src-tauri`      | Tauri v2 backend + native YouTube client (`src/youtube.rs`, `src/youtube_community.rs`) + the community commands (`src/community_cmds.rs`) + the local sources runner (`src/external.rs`) and its commands (`src/external_cmds.rs`). |
| `app`            | Webview frontend. `lib/pending-filter.js` and `lib/source-form.js` (pure, tested with `node --test`), `pending-view.js` (the unanswered screen) and `sources-view.js` (local sources). |

## API key threat model

The YouTube Data API v3 key is entered in the UI and used to authenticate the
calls. Decisions and scope:

- **What it protects.** The key travels over IPC to the native process and, as
  soon as it crosses that boundary, it is wrapped in
  [`secrecy::SecretString`](https://docs.rs/secrecy): it is not logged, not
  printed via `Debug`, and is **zeroized** on drop, so it doesn't stay in the
  clear in process memory longer than necessary. The value is exposed only for
  the exact instant needed to encode it into the request URL.
- **What it does NOT protect (and why that's acceptable here).** This is a
  **single-user desktop app**: the key is **not persisted** (not saved to disk
  or to a keychain), it is requested every session. It doesn't defend against
  another process of the same user inspecting the process memory (an attacker
  with that level of access already controls the session). A full OS keychain
  (Stronghold/keyring) would be **disproportionate** for the use case and adds
  dependency surface; it stays as an optional improvement if persisting the key
  across sessions is decided later.
- **Basic hygiene.** The key goes over the HTTPS request URL (TLS encrypts it in
  transit) and never through argv or a subprocess environment (there is no
  subprocess anymore). It doesn't reintroduce the old Node-sidecar risk, where
  the key crossed into another process's `env`.

## Cost-confirmation gate threat model

Paid AI operations go through an **estimate → confirm → execute** flow bound by a
single-use token (`src-tauri/src/confirm.rs`). `estimate_*` returns the exact
cost plus a token tied to a fingerprint (operation + amount + hash of the corpus
to process); `run_*` consumes the token and re-checks the fingerprint server-side
at execution time.

- **What it protects.** **Accidental** spend (you can't execute without going
  through `estimate_*` first), **TOCTOU** (the amount or corpus can't change
  between estimating and executing without invalidating the token), and **replay**
  (the token is one-time-use). This targets the real, frequent risk: a
  double-click, an accidental retry, or a UI bug spending money on a mismatched
  amount.
- **What it does NOT protect (and why that's acceptable here).** It does **not**
  defend against a **compromised webview**. The token proves that estimate and
  execution agree — not that a human saw the modal and accepted. A front with
  arbitrary code execution (e.g. `withGlobalTauri: true` + XSS) can call
  `estimate_*` itself to mint a legitimate token and chain it into `run_*`,
  spending without ever showing a modal. Truly defending that case requires the
  **backend** to drive confirmation (a native dialog via `tauri-plugin-dialog`
  inside `run_*`), not the webview. It is deferred on purpose: for a single-user
  desktop app, a front running arbitrary code already controls the session (the
  same boundary as the API-key threat model above). It stays as an optional
  hardening if the app ever loads untrusted web content.

## Requirements

- **Rust + Cargo** with the **MSVC** toolchain (`stable-x86_64-pc-windows-msvc`).
  The `windows-gnu` toolchain does **not** work for Tauri on Windows.
- **Visual Studio C++ Build Tools** (the "Desktop development with C++"
  workload): it provides the `link.exe` linker and the Windows SDK that
  Tauri/WebView2 need. Without it, the desktop app won't link.
- **WebView2 Runtime** (ships by default on Windows 11).
- **YouTube Data API v3 key**
  ([how to get one](https://developers.google.com/youtube/v3/getting-started)).

> On Windows, once the Build Tools are installed, pin the MSVC toolchain for
> this repo: `rustup override set stable-x86_64-pc-windows-msvc`.

## Development

```bash
# Domain + AI-layer tests (pure Rust, works with any toolchain)
cargo test -p sdp-core -p sdp-llm

# Native YouTube client + persistence tests (requires MSVC to link)
cargo test -p sdp-desktop -p sdp-storage

# Front-end tests (filters and search)
node --test "app/lib/*.test.js"

# Sanity numbers over a private tiktok.json (prints counts only)
COMMUNITY_TIKTOK_JSON=$PWD/datos-reales/tiktok.json cargo test -p sdp-core --test real_tiktok -- --ignored --nocapture

# Launch the desktop app (requires MSVC + Build Tools + @tauri-apps/cli)
cargo tauri dev
```

The app has a **"Ver con datos de ejemplo"** button to explore the unanswered view
without keys. For real data import a TikTok file and/or enter the YouTube channel id
and your API key.

## Status

Done: the read-only unanswered view for YouTube (API key) and TikTok (file import)
with explicit, tested categories, filters, search and cross-platform rankings.
The app can also run a local download command per platform (see above). Pending: answering from the app (a later stage, needs OAuth for YouTube and has no
public API on TikTok), opening a post from its card, persisting the last read, and
packaging/installing the desktop app (requires the Build Tools above).

This project grew out of *YouTube Community Parser* (the community analysis and the
creator tools below the *Herramientas* tab are still there).
