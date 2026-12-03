//! Commands of the external sources: configure a local command per platform,
//! confirm it, run it, follow its output and cancel it.
//!
//! The configuration is a local file (outside the repository, in the app data
//! folder unless `COMMUNITY_HANDLER_SOURCES` points elsewhere). A command only
//! runs after the user confirmed its exact fingerprint, and the fingerprint
//! changes with any edit of the command. Nothing here talks to YouTube or TikTok:
//! the commands do, and what they leave in a file is read as comments.
//!
//! Limit of the guarantee (same boundary as the API key and the cost gate): the
//! confirmation is a user gesture in the interface. A webview running arbitrary
//! code could call the commands itself; the app loads no remote content, so that
//! is the same trust boundary as the rest of this single-user desktop app.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use sdp_core::{ExternalSource, Platform, SourceFormat, SourcesConfig};
use serde::Serialize;
use tauri::{Emitter, Manager, State};

use crate::community_cmds::CommunityState;
use crate::external::{execute, LogLine, Notice, RunState, Runs};
use crate::CommandError;

/// Environment variable that moves the configuration file elsewhere.
const CONFIG_ENV: &str = "COMMUNITY_HANDLER_SOURCES";
const CONFIG_FILE: &str = "sources.json";

/// Shared state of the external sources.
#[derive(Default)]
pub struct ExternalState {
    runs: Arc<Runs>,
    /// Serialises writes of the configuration and confirmation files.
    files: tokio::sync::Mutex<()>,
}

// ---------------------------------------------------------------------------
// Files (pure over a path, tested with a temporary folder)
// ---------------------------------------------------------------------------

/// Where the configuration lives: the override if set, else `<data dir>/sources.json`.
fn config_path(data_dir: &Path, override_path: Option<String>) -> PathBuf {
    match override_path.filter(|p| !p.trim().is_empty()) {
        Some(p) => PathBuf::from(p),
        None => data_dir.join(CONFIG_FILE),
    }
}

/// The confirmations sit next to the configuration.
fn confirmed_path(config: &Path) -> PathBuf {
    let mut name = config
        .file_name()
        .map(|n| n.to_os_string())
        .unwrap_or_default();
    name.push(".confirmed");
    config.with_file_name(name)
}

fn bad(msg: impl Into<String>) -> CommandError {
    CommandError::BadInput(msg.into())
}

/// Reads the configuration; a missing file is an empty configuration.
async fn read_config(path: &Path) -> Result<SourcesConfig, CommandError> {
    match tokio::fs::read_to_string(path).await {
        Ok(text) => Ok(SourcesConfig::parse(&text).map_err(|e| bad(e.to_string()))?),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(SourcesConfig::default()),
        Err(e) => Err(bad(format!(
            "no se pudo leer la configuración de fuentes: {e}"
        ))),
    }
}

/// Writes a file in one step (temporary file, then rename) so a crash never
/// leaves half a configuration.
async fn write_atomic(path: &Path, text: &str) -> Result<(), CommandError> {
    if let Some(dir) = path.parent().filter(|d| !d.as_os_str().is_empty()) {
        tokio::fs::create_dir_all(dir)
            .await
            .map_err(|e| bad(format!("no se pudo crear la carpeta de configuración: {e}")))?;
    }
    let tmp = confirmed_tmp(path);
    tokio::fs::write(&tmp, text)
        .await
        .map_err(|e| bad(format!("no se pudo guardar la configuración: {e}")))?;
    tokio::fs::rename(&tmp, path)
        .await
        .map_err(|e| bad(format!("no se pudo guardar la configuración: {e}")))
}

fn confirmed_tmp(path: &Path) -> PathBuf {
    let mut name = path
        .file_name()
        .map(|n| n.to_os_string())
        .unwrap_or_default();
    name.push(".tmp");
    path.with_file_name(name)
}

async fn write_config(path: &Path, cfg: &SourcesConfig) -> Result<(), CommandError> {
    let text = serde_json::to_string_pretty(cfg).map_err(|e| bad(e.to_string()))?;
    write_atomic(path, &text).await
}

/// Platform key → fingerprint the user confirmed.
type Confirmed = BTreeMap<String, String>;

async fn read_confirmed(path: &Path) -> Confirmed {
    match tokio::fs::read_to_string(path).await {
        Ok(text) => serde_json::from_str(&text).unwrap_or_default(),
        Err(_) => Confirmed::new(),
    }
}

async fn write_confirmed(path: &Path, confirmed: &Confirmed) -> Result<(), CommandError> {
    let text = serde_json::to_string_pretty(confirmed).map_err(|e| bad(e.to_string()))?;
    write_atomic(path, &text).await
}

fn is_confirmed(confirmed: &Confirmed, src: &ExternalSource) -> bool {
    confirmed.get(src.platform.key()) == Some(&src.fingerprint())
}

// ---------------------------------------------------------------------------
// What the interface sees
// ---------------------------------------------------------------------------

#[derive(Debug, Serialize)]
pub struct SourceView {
    pub platform: Platform,
    pub label: String,
    /// The exact command, as the confirmation shows it.
    pub command: String,
    pub fingerprint: String,
    pub confirmed: bool,
    pub format: SourceFormat,
    /// The saved command, to fill the edit form.
    pub source: ExternalSource,
    pub state: RunState,
}

#[derive(Debug, Serialize)]
pub struct ExternalOverview {
    pub sources: Vec<SourceView>,
    /// Where the configuration file is (to edit it by hand).
    pub config_path: String,
    /// Set when the file exists but is not valid; no source is offered then.
    pub error: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct Preview {
    pub command: String,
    pub fingerprint: String,
    pub error: Option<String>,
}

fn overview(
    cfg: &SourcesConfig,
    confirmed: &Confirmed,
    runs: &Runs,
    config_path: &Path,
    error: Option<String>,
) -> ExternalOverview {
    let sources = cfg
        .sources
        .iter()
        .map(|s| SourceView {
            platform: s.platform,
            label: if s.label.trim().is_empty() {
                format!("Actualizar {}", platform_name(s.platform))
            } else {
                s.label.clone()
            },
            command: s.display_command(),
            fingerprint: s.fingerprint(),
            confirmed: is_confirmed(confirmed, s),
            format: s.format,
            source: s.clone(),
            state: runs.state(s.platform),
        })
        .collect();
    ExternalOverview {
        sources,
        config_path: config_path.to_string_lossy().into_owned(),
        error,
    }
}

fn platform_name(p: Platform) -> &'static str {
    match p {
        Platform::YouTube => "YouTube",
        Platform::TikTok => "TikTok",
    }
}

fn resolve_config<R: tauri::Runtime>(app: &tauri::AppHandle<R>) -> Result<PathBuf, CommandError> {
    let dir = app
        .path()
        .app_data_dir()
        .map_err(|e| CommandError::DataDir(e.to_string()))?;
    Ok(config_path(&dir, std::env::var(CONFIG_ENV).ok()))
}

/// Loads configuration and confirmations and builds the overview. An invalid file
/// is reported in `error` instead of failing the whole screen.
async fn current_overview<R: tauri::Runtime>(
    app: &tauri::AppHandle<R>,
    state: &ExternalState,
) -> Result<ExternalOverview, CommandError> {
    let path = resolve_config(app)?;
    let confirmed = read_confirmed(&confirmed_path(&path)).await;
    Ok(match read_config(&path).await {
        Ok(cfg) => overview(&cfg, &confirmed, &state.runs, &path, None),
        Err(e) => overview(
            &SourcesConfig::default(),
            &confirmed,
            &state.runs,
            &path,
            Some(e.to_string()),
        ),
    })
}

// ---------------------------------------------------------------------------
// Commands
// ---------------------------------------------------------------------------

#[tauri::command]
pub async fn list_external_sources<R: tauri::Runtime>(
    app: tauri::AppHandle<R>,
    state: State<'_, ExternalState>,
) -> Result<ExternalOverview, CommandError> {
    current_overview(&app, &state).await
}

/// Validates a command and returns how it would be shown and fingerprinted, so the
/// form can show the user exactly what they are about to confirm. Saves nothing.
#[tauri::command]
pub fn preview_external_source(source: ExternalSource) -> Preview {
    Preview {
        command: source.display_command(),
        fingerprint: source.fingerprint(),
        error: source.validate().err().map(|e| e.to_string()),
    }
}

/// Saves the command of a platform. Any earlier confirmation of that platform stops
/// being valid unless the command did not change.
#[tauri::command]
pub async fn save_external_source<R: tauri::Runtime>(
    app: tauri::AppHandle<R>,
    source: ExternalSource,
    state: State<'_, ExternalState>,
) -> Result<ExternalOverview, CommandError> {
    source.validate().map_err(|e| bad(e.to_string()))?;
    {
        let _guard = state.files.lock().await;
        let path = resolve_config(&app)?;
        let mut cfg = read_config(&path).await?;
        cfg.set(source);
        write_config(&path, &cfg).await?;
        // Keep only confirmations that still match what is saved.
        let cpath = confirmed_path(&path);
        let mut confirmed = read_confirmed(&cpath).await;
        confirmed.retain(|key, fp| {
            cfg.sources
                .iter()
                .any(|s| s.platform.key() == key && &s.fingerprint() == fp)
        });
        write_confirmed(&cpath, &confirmed).await?;
    }
    current_overview(&app, &state).await
}

/// Records that the user confirmed this exact command. `fingerprint` is the one the
/// interface displayed: if the saved command changed since, the confirmation is
/// refused.
#[tauri::command]
pub async fn confirm_external_source<R: tauri::Runtime>(
    app: tauri::AppHandle<R>,
    platform: Platform,
    fingerprint: String,
    state: State<'_, ExternalState>,
) -> Result<ExternalOverview, CommandError> {
    {
        let _guard = state.files.lock().await;
        let path = resolve_config(&app)?;
        let cfg = read_config(&path).await?;
        let src = cfg
            .get(platform)
            .ok_or_else(|| bad("no hay una fuente configurada para esa plataforma"))?;
        if src.fingerprint() != fingerprint {
            return Err(bad(
                "el comando cambió desde que lo viste: volvé a abrirlo y confirmá de nuevo",
            ));
        }
        let cpath = confirmed_path(&path);
        let mut confirmed = read_confirmed(&cpath).await;
        confirmed.insert(platform.key().to_string(), fingerprint);
        write_confirmed(&cpath, &confirmed).await?;
    }
    current_overview(&app, &state).await
}

#[tauri::command]
pub async fn remove_external_source<R: tauri::Runtime>(
    app: tauri::AppHandle<R>,
    platform: Platform,
    state: State<'_, ExternalState>,
) -> Result<ExternalOverview, CommandError> {
    {
        let _guard = state.files.lock().await;
        let path = resolve_config(&app)?;
        let mut cfg = read_config(&path).await?;
        if cfg.remove(platform) {
            write_config(&path, &cfg).await?;
        }
        let cpath = confirmed_path(&path);
        let mut confirmed = read_confirmed(&cpath).await;
        if confirmed.remove(platform.key()).is_some() {
            write_confirmed(&cpath, &confirmed).await?;
        }
    }
    current_overview(&app, &state).await
}

#[derive(Serialize, Clone)]
struct OutputEvent {
    platform: Platform,
    #[serde(flatten)]
    line: LogLine,
}

#[derive(Serialize, Clone)]
struct StatusEvent {
    platform: Platform,
    #[serde(flatten)]
    state: RunState,
}

/// Starts the command of a platform and returns at once: the process runs in the
/// background and reports through the `source-output` and `source-status` events.
/// When it ends well, its output replaces that platform's comments. Refuses a
/// command the user has not confirmed, and a second run of the same platform.
#[tauri::command]
pub async fn run_external_source<R: tauri::Runtime>(
    app: tauri::AppHandle<R>,
    platform: Platform,
    state: State<'_, ExternalState>,
) -> Result<(), CommandError> {
    let path = resolve_config(&app)?;
    let cfg = read_config(&path).await?;
    let src = cfg
        .get(platform)
        .cloned()
        .ok_or_else(|| bad("no hay una fuente configurada para esa plataforma"))?;
    src.validate().map_err(|e| bad(e.to_string()))?;
    let confirmed = read_confirmed(&confirmed_path(&path)).await;
    if !is_confirmed(&confirmed, &src) {
        return Err(bad("este comando todavía no está confirmado"));
    }
    if state.runs.state(platform) == RunState::Running {
        return Err(bad(crate::external::ExternalError::Busy.to_string()));
    }

    let runs = Arc::clone(&state.runs);
    let handle = app.clone();
    tokio::spawn(async move {
        let emitter = handle.clone();
        let notify: Arc<dyn Fn(Notice) + Send + Sync> = Arc::new(move |n| match n {
            Notice::Line(line) => {
                let _ = emitter.emit("source-output", OutputEvent { platform, line });
            }
            Notice::State(state) => {
                let _ = emitter.emit("source-status", StatusEvent { platform, state });
            }
        });
        let origin = Path::new(&src.output)
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        let sink = handle.clone();
        let result = execute(&runs, &src, notify, move |community| {
            sink.state::<CommunityState>()
                .load(platform, community, origin);
        })
        .await;
        if let Err(e) = result {
            tracing::warn!(platform = platform.key(), "fuente externa: {e}");
        }
    });
    Ok(())
}

/// Stops the running command of a platform. `false` if none was running.
#[tauri::command]
pub fn cancel_external_source(platform: Platform, state: State<'_, ExternalState>) -> bool {
    state.runs.cancel(platform)
}

/// The output kept for a platform (for a view opened after the run started).
#[tauri::command]
pub fn external_log(platform: Platform, state: State<'_, ExternalState>) -> Vec<LogLine> {
    state.runs.lines(platform)
}

#[cfg(test)]
mod tests {
    use super::*;
    use sdp_core::SourceFormat;

    fn src(platform: Platform) -> ExternalSource {
        ExternalSource {
            platform,
            label: String::new(),
            program: "fake-tool".into(),
            args: vec!["--fetch".into()],
            cwd: None,
            output: "out.json".into(),
            format: SourceFormat::Tiktok,
            timeout_secs: None,
        }
    }

    struct TempDir(PathBuf);
    impl TempDir {
        fn new(name: &str) -> Self {
            let p = std::env::temp_dir().join(format!("ch-cfg-{}-{name}", std::process::id()));
            let _ = std::fs::remove_dir_all(&p);
            std::fs::create_dir_all(&p).unwrap();
            TempDir(p)
        }
    }
    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn config_lives_in_the_data_dir_unless_overridden() {
        let dir = Path::new("/data");
        assert_eq!(
            config_path(dir, None),
            Path::new("/data").join("sources.json")
        );
        assert_eq!(
            config_path(dir, Some("  ".into())),
            Path::new("/data").join("sources.json")
        );
        assert_eq!(
            config_path(dir, Some("/elsewhere/s.json".into())),
            PathBuf::from("/elsewhere/s.json")
        );
        assert_eq!(
            confirmed_path(Path::new("/elsewhere/s.json")),
            PathBuf::from("/elsewhere/s.json.confirmed")
        );
    }

    #[tokio::test]
    async fn a_missing_config_is_empty_and_a_saved_one_round_trips() {
        let dir = TempDir::new("roundtrip");
        let path = dir.0.join("nested").join("sources.json");
        assert_eq!(read_config(&path).await.unwrap(), SourcesConfig::default());

        let mut cfg = SourcesConfig::default();
        cfg.set(src(Platform::TikTok));
        write_config(&path, &cfg).await.unwrap();
        assert_eq!(read_config(&path).await.unwrap(), cfg);
        assert!(
            !confirmed_tmp(&path).exists(),
            "no temporary file left behind"
        );
    }

    #[tokio::test]
    async fn an_invalid_config_file_is_an_error_not_a_crash() {
        let dir = TempDir::new("invalid");
        let path = dir.0.join("sources.json");
        std::fs::write(&path, r#"{"sources":[{"platform":"tiktok","program":"bash","output":"o","format":"tiktok"}]}"#).unwrap();
        let err = read_config(&path).await.unwrap_err();
        assert!(err.to_string().contains("shell"), "{err}");
        std::fs::write(&path, "garbage").unwrap();
        assert!(read_config(&path).await.is_err());
    }

    #[tokio::test]
    async fn confirmations_are_per_exact_command() {
        let dir = TempDir::new("confirm");
        let cpath = dir.0.join("sources.json.confirmed");
        let tiktok = src(Platform::TikTok);

        let mut confirmed = read_confirmed(&cpath).await;
        assert!(!is_confirmed(&confirmed, &tiktok), "nothing confirmed yet");

        confirmed.insert(tiktok.platform.key().into(), tiktok.fingerprint());
        write_confirmed(&cpath, &confirmed).await.unwrap();
        let confirmed = read_confirmed(&cpath).await;
        assert!(is_confirmed(&confirmed, &tiktok));

        // Any change to the command needs a new confirmation.
        let edited = ExternalSource {
            args: vec!["--fetch".into(), "--all".into()],
            ..tiktok.clone()
        };
        assert!(!is_confirmed(&confirmed, &edited));
        // Another platform is not covered by it.
        assert!(!is_confirmed(&confirmed, &src(Platform::YouTube)));
    }

    #[tokio::test]
    async fn a_corrupt_confirmation_file_confirms_nothing() {
        let dir = TempDir::new("corrupt");
        let cpath = dir.0.join("c.confirmed");
        std::fs::write(&cpath, "{{{").unwrap();
        assert!(read_confirmed(&cpath).await.is_empty());
    }

    #[test]
    fn overview_marks_confirmation_state_and_names_the_source() {
        let mut cfg = SourcesConfig::default();
        cfg.set(src(Platform::TikTok));
        let mut confirmed = Confirmed::new();
        let runs = Runs::default();

        let o = overview(&cfg, &confirmed, &runs, Path::new("c.json"), None);
        assert_eq!(o.sources.len(), 1);
        assert!(!o.sources[0].confirmed);
        assert_eq!(o.sources[0].label, "Actualizar TikTok", "default label");
        assert_eq!(o.sources[0].state, RunState::Idle);
        assert!(o.sources[0].command.contains("\"fake-tool\" \"--fetch\""));

        confirmed.insert("tiktok".into(), cfg.sources[0].fingerprint());
        let o = overview(&cfg, &confirmed, &runs, Path::new("c.json"), None);
        assert!(o.sources[0].confirmed);
    }

    #[test]
    fn preview_reports_validation_errors_without_saving() {
        let ok = preview_external_source(src(Platform::TikTok));
        assert!(ok.error.is_none());
        let shell = ExternalSource {
            program: "cmd.exe".into(),
            ..src(Platform::TikTok)
        };
        assert!(preview_external_source(shell).error.is_some());
        let empty = ExternalSource {
            output: String::new(),
            ..src(Platform::TikTok)
        };
        assert!(preview_external_source(empty).error.is_some());
    }

    #[test]
    fn events_have_the_flat_shape_the_interface_reads() {
        let line = serde_json::to_value(OutputEvent {
            platform: Platform::TikTok,
            line: LogLine {
                stream: crate::external::Stream::Stdout,
                text: "hi".into(),
            },
        })
        .unwrap();
        assert_eq!(line["platform"], "tiktok");
        assert_eq!(line["stream"], "stdout");
        assert_eq!(line["text"], "hi");
        let status = serde_json::to_value(StatusEvent {
            platform: Platform::YouTube,
            state: RunState::Failed { code: Some(2) },
        })
        .unwrap();
        assert_eq!(status["platform"], "youtube");
        assert_eq!(status["state"], "failed");
        assert_eq!(status["code"], 2);
    }
}
