//! Runs the external sources: the local commands that download the comments.
//!
//! The command comes from the local configuration (`sdp_core::ExternalSource`),
//! never from a comment or from the network. It is started as a program with an
//! argument list (no shell, no interpolation), one at a time per platform, with
//! its output streamed line by line, a time limit and a cancel that kills the
//! whole process tree. When it ends well its output file is read and mapped into
//! the common model; a file that was not written by this run is refused.
//!
//! Nothing here touches Tauri: the desktop layer feeds it a callback for the
//! notices and a snapshot sink, so the whole thing is tested with a fake source.

use std::collections::{HashMap, VecDeque};
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime};

use sdp_core::{parse_tiktok, Community, ExternalSource, Platform, SourceFormat};
use serde::Serialize;
use tokio::io::{AsyncBufReadExt, AsyncRead, BufReader};
use tokio::process::Command;
use tokio::sync::{mpsc, watch};

/// Lines of output kept per platform (for a view opened after the run started).
const LOG_CAP: usize = 500;
/// Longest line kept; longer ones are cut so a noisy command cannot flood the UI.
const LINE_MAX_CHARS: usize = 2000;
/// How long to keep reading output after the process ended (a grandchild that
/// inherited the pipes could hold them open forever).
const DRAIN: Duration = Duration::from_millis(400);
/// A file written before the run started by more than this is considered old.
const MTIME_SLACK: Duration = Duration::from_secs(2);

#[derive(Debug, thiserror::Error)]
pub enum ExternalError {
    #[error("{0}")]
    Config(#[from] sdp_core::SourceConfigError),
    #[error("ya hay una actualización de esa plataforma en curso")]
    Busy,
    #[error("no se pudo iniciar el comando: {0}")]
    SpawnFailed(String),
    #[error("el comando terminó con error (código {})", code_text(.0))]
    Failed(Option<i32>),
    #[error("cancelado")]
    Cancelled,
    #[error("el comando pasó del tiempo máximo ({0} s) y se detuvo")]
    TimedOut(u64),
    #[error("el comando terminó bien pero no dejó el archivo de salida `{0}`")]
    NoOutput(String),
    #[error("el archivo de salida `{0}` no se actualizó en esta ejecución")]
    StaleOutput(String),
    #[error("el archivo de salida no se pudo leer: {0}")]
    BadOutput(String),
}

fn code_text(code: &Option<i32>) -> String {
    code.map_or_else(|| "desconocido".to_string(), |c| c.to_string())
}

/// Which stream a line came from (`info` is the app talking).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Stream {
    Stdout,
    Stderr,
    Info,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct LogLine {
    pub stream: Stream,
    pub text: String,
}

/// Where a platform's source is.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum RunState {
    Idle,
    Running,
    Succeeded,
    Failed { code: Option<i32> },
    Cancelled,
    TimedOut,
    Error { message: String },
}

/// What a run tells the outside while it goes on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Notice {
    Line(LogLine),
    State(RunState),
}

struct Entry {
    state: RunState,
    log: VecDeque<LogLine>,
    cancel: Option<watch::Sender<bool>>,
}

/// One entry per platform: state, output tail and the cancel switch.
#[derive(Default)]
pub struct Runs {
    inner: Mutex<HashMap<Platform, Entry>>,
}

impl Runs {
    fn lock(&self) -> std::sync::MutexGuard<'_, HashMap<Platform, Entry>> {
        self.inner.lock().unwrap_or_else(|p| p.into_inner())
    }

    /// Marks a platform as running (only one process per platform at a time) and
    /// returns the receiver the run watches for a cancel.
    pub fn begin(&self, platform: Platform) -> Result<watch::Receiver<bool>, ExternalError> {
        let mut map = self.lock();
        if matches!(map.get(&platform), Some(e) if e.state == RunState::Running) {
            return Err(ExternalError::Busy);
        }
        let (tx, rx) = watch::channel(false);
        map.insert(
            platform,
            Entry {
                state: RunState::Running,
                log: VecDeque::new(),
                cancel: Some(tx),
            },
        );
        Ok(rx)
    }

    fn push(&self, platform: Platform, line: LogLine) {
        if let Some(e) = self.lock().get_mut(&platform) {
            if e.log.len() == LOG_CAP {
                e.log.pop_front();
            }
            e.log.push_back(line);
        }
    }

    fn end(&self, platform: Platform, state: RunState) {
        if let Some(e) = self.lock().get_mut(&platform) {
            e.state = state;
            e.cancel = None;
        }
    }

    /// Asks the running process to stop. `false` if nothing was running.
    pub fn cancel(&self, platform: Platform) -> bool {
        match self.lock().get(&platform).and_then(|e| e.cancel.as_ref()) {
            Some(tx) => tx.send(true).is_ok(),
            None => false,
        }
    }

    pub fn state(&self, platform: Platform) -> RunState {
        self.lock()
            .get(&platform)
            .map_or(RunState::Idle, |e| e.state.clone())
    }

    pub fn lines(&self, platform: Platform) -> Vec<LogLine> {
        self.lock()
            .get(&platform)
            .map(|e| e.log.iter().cloned().collect())
            .unwrap_or_default()
    }
}

fn clip_line(raw: &[u8]) -> String {
    let text = String::from_utf8_lossy(raw);
    let text = text.trim_end_matches(['\r', '\n']);
    if text.chars().count() > LINE_MAX_CHARS {
        let cut: String = text.chars().take(LINE_MAX_CHARS).collect();
        format!("{cut}…")
    } else {
        text.to_string()
    }
}

/// Reads a pipe line by line (lossy UTF-8) into the channel until it closes.
fn pump<R: AsyncRead + Unpin + Send + 'static>(
    pipe: R,
    stream: Stream,
    tx: mpsc::UnboundedSender<LogLine>,
) {
    tokio::spawn(async move {
        let mut reader = BufReader::new(pipe);
        let mut buf = Vec::new();
        loop {
            buf.clear();
            match reader.read_until(b'\n', &mut buf).await {
                Ok(0) | Err(_) => break,
                Ok(_) => {
                    let line = LogLine {
                        stream,
                        text: clip_line(&buf),
                    };
                    if tx.send(line).is_err() {
                        break;
                    }
                }
            }
        }
    });
}

/// Stops a process and everything it started (a download script may launch a
/// browser; killing only its parent would leave that behind).
async fn kill_tree(child: &mut tokio::process::Child) {
    #[cfg(windows)]
    if let Some(pid) = child.id() {
        let mut cmd = Command::new("taskkill");
        cmd.args(["/PID", &pid.to_string(), "/T", "/F"]);
        cmd.stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null());
        cmd.creation_flags(CREATE_NO_WINDOW);
        let _ = cmd.status().await;
    }
    let _ = child.start_kill();
    let _ = child.wait().await;
}

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// How the process ended.
#[derive(Debug, PartialEq, Eq)]
enum Ended {
    Ok,
    Failed(Option<i32>),
    Cancelled,
    TimedOut,
}

async fn run_process(
    src: &ExternalSource,
    mut cancel: watch::Receiver<bool>,
    on_line: &(dyn Fn(LogLine) + Send + Sync),
) -> Result<Ended, ExternalError> {
    let mut cmd = Command::new(&src.program);
    cmd.args(&src.args)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .kill_on_drop(true);
    if let Some(cwd) = src.cwd.as_deref().filter(|c| !c.is_empty()) {
        cmd.current_dir(cwd);
    }
    #[cfg(windows)]
    cmd.creation_flags(CREATE_NO_WINDOW);

    let mut child = cmd
        .spawn()
        .map_err(|e| ExternalError::SpawnFailed(e.to_string()))?;
    let (tx, mut rx) = mpsc::unbounded_channel();
    if let Some(out) = child.stdout.take() {
        pump(out, Stream::Stdout, tx.clone());
    }
    if let Some(err) = child.stderr.take() {
        pump(err, Stream::Stderr, tx.clone());
    }
    drop(tx);

    let limit = tokio::time::sleep(Duration::from_secs(src.timeout()));
    tokio::pin!(limit);
    let mut rx_open = true;
    let ended = loop {
        tokio::select! {
            line = rx.recv(), if rx_open => match line {
                Some(l) => on_line(l),
                None => rx_open = false,
            },
            status = child.wait() => {
                break match status {
                    Ok(s) if s.success() => Ended::Ok,
                    Ok(s) => Ended::Failed(s.code()),
                    Err(_) => Ended::Failed(None),
                };
            }
            changed = cancel.changed() => {
                if changed.is_ok() && *cancel.borrow() {
                    kill_tree(&mut child).await;
                    break Ended::Cancelled;
                }
            }
            () = &mut limit => {
                kill_tree(&mut child).await;
                break Ended::TimedOut;
            }
        }
    };
    // Whatever the process printed right before ending.
    while let Ok(Some(l)) = tokio::time::timeout(DRAIN, rx.recv()).await {
        on_line(l);
    }
    Ok(ended)
}

/// Reads the output file of a source that ended well, refusing one that this run
/// did not write.
pub async fn load_output(
    src: &ExternalSource,
    started_at: SystemTime,
) -> Result<Community, ExternalError> {
    let path = Path::new(&src.output);
    let meta = tokio::fs::metadata(path)
        .await
        .map_err(|_| ExternalError::NoOutput(src.output.clone()))?;
    let fresh = meta
        .modified()
        .map(|m| m + MTIME_SLACK >= started_at)
        .unwrap_or(true);
    if !fresh {
        return Err(ExternalError::StaleOutput(src.output.clone()));
    }
    let text = tokio::fs::read_to_string(path)
        .await
        .map_err(|e| ExternalError::BadOutput(e.to_string()))?;
    match src.format {
        SourceFormat::Tiktok => parse_tiktok(&text)
            .map(|i| i.community)
            .map_err(|e| ExternalError::BadOutput(e.to_string())),
        SourceFormat::Common => serde_json::from_str::<Community>(&text)
            .map_err(|e| ExternalError::BadOutput(format!("no es el formato común: {e}"))),
    }
}

fn info(text: impl Into<String>) -> LogLine {
    LogLine {
        stream: Stream::Info,
        text: text.into(),
    }
}

/// Runs a source start to finish: the process, then its output file.
///
/// `notify` receives every output line and every state change, in order. When
/// the output was read, `on_loaded` gets the community *before* the final
/// `Succeeded` notice, so whoever reacts to that notice already finds the data.
pub async fn execute(
    runs: &Runs,
    src: &ExternalSource,
    notify: Arc<dyn Fn(Notice) + Send + Sync>,
    on_loaded: impl FnOnce(Community),
) -> Result<(), ExternalError> {
    src.validate()?;
    let platform = src.platform;
    let cancel = runs.begin(platform)?;
    notify(Notice::State(RunState::Running));

    let line_sink = {
        let notify = Arc::clone(&notify);
        // `runs` is borrowed for the whole call, so the closure can log into it.
        move |l: LogLine| notify(Notice::Line(l))
    };
    let logged = |l: LogLine| {
        runs.push(platform, l.clone());
        line_sink(l);
    };

    logged(info(format!("$ {}", src.display_command())));
    let started_at = SystemTime::now();
    let result = match run_process(src, cancel, &logged).await {
        Ok(Ended::Ok) => load_output(src, started_at).await.map(Some),
        Ok(Ended::Failed(code)) => Err(ExternalError::Failed(code)),
        Ok(Ended::Cancelled) => Err(ExternalError::Cancelled),
        Ok(Ended::TimedOut) => Err(ExternalError::TimedOut(src.timeout())),
        Err(e) => Err(e),
    };

    match result {
        Ok(community) => {
            if let Some(c) = community {
                logged(info(format!(
                    "Leídos {} hilos del archivo de salida.",
                    c.threads.len()
                )));
                on_loaded(c);
            }
            runs.end(platform, RunState::Succeeded);
            notify(Notice::State(RunState::Succeeded));
            Ok(())
        }
        Err(e) => {
            let state = match &e {
                ExternalError::Failed(code) => RunState::Failed { code: *code },
                ExternalError::Cancelled => RunState::Cancelled,
                ExternalError::TimedOut(_) => RunState::TimedOut,
                other => RunState::Error {
                    message: other.to_string(),
                },
            };
            logged(info(e.to_string()));
            runs.end(platform, state.clone());
            notify(Notice::State(state));
            Err(e)
        }
    }
}

#[cfg(test)]
mod tests {
    //! Fake sources: tiny `node -e` scripts that print and write invented JSON.
    use super::*;
    use sdp_core::{ExternalSource, SourceFormat};
    use std::path::PathBuf;

    struct TempDir(PathBuf);
    impl TempDir {
        fn new(name: &str) -> Self {
            let p = std::env::temp_dir().join(format!("ch-ext-{}-{name}", std::process::id()));
            let _ = std::fs::remove_dir_all(&p);
            std::fs::create_dir_all(&p).unwrap();
            TempDir(p)
        }
        fn file(&self, name: &str) -> String {
            self.0.join(name).to_string_lossy().into_owned()
        }
    }
    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    const TIKTOK_JSON: &str = r#"{"bajado":"2025-01-01T00:00:00Z","posts":[{"id":"p1","descripcion":"Sample post","comentarios":[
        {"id":"c1","usuario":"user_a","nombre":"User A","es_mio":false,"texto":"great video","fecha":"2025-01-01T00:00:00Z","likes":1,"respuestas":[]}]}]}"#;

    /// A source that runs `node -e <script> <output>`.
    fn node_source(script: &str, output: &str) -> ExternalSource {
        ExternalSource {
            platform: Platform::TikTok,
            label: "fake".into(),
            program: "node".into(),
            args: vec!["-e".into(), script.into(), output.into()],
            cwd: None,
            output: output.into(),
            format: SourceFormat::Tiktok,
            timeout_secs: Some(30),
        }
    }

    type Notifier = Arc<dyn Fn(Notice) + Send + Sync>;
    type Seen = Arc<Mutex<Vec<Notice>>>;

    /// Notices collected in order.
    fn recorder() -> (Notifier, Seen) {
        let seen = Arc::new(Mutex::new(Vec::new()));
        let sink = Arc::clone(&seen);
        (Arc::new(move |n| sink.lock().unwrap().push(n)), seen)
    }

    fn write_script() -> String {
        format!(
            "console.log('start'); console.error('warn: slow'); \
             require('fs').writeFileSync(process.argv[1], {});",
            serde_json::to_string(TIKTOK_JSON).unwrap()
        )
    }

    #[tokio::test]
    async fn success_streams_output_and_loads_the_file() {
        let dir = TempDir::new("ok");
        let out = dir.file("comments.json");
        let src = node_source(&write_script(), &out);
        let runs = Runs::default();
        let (notify, seen) = recorder();
        let loaded = Arc::new(Mutex::new(None));
        let slot = Arc::clone(&loaded);

        execute(&runs, &src, notify, move |c| {
            *slot.lock().unwrap() = Some(c)
        })
        .await
        .expect("the fake source succeeds");

        let community = loaded.lock().unwrap().take().expect("data was loaded");
        assert_eq!(community.threads.len(), 1);
        assert_eq!(community.threads[0].root.user, "user_a");
        assert_eq!(runs.state(Platform::TikTok), RunState::Succeeded);

        let notices = seen.lock().unwrap().clone();
        assert_eq!(notices.first(), Some(&Notice::State(RunState::Running)));
        assert_eq!(notices.last(), Some(&Notice::State(RunState::Succeeded)));
        let lines: Vec<_> = notices
            .iter()
            .filter_map(|n| match n {
                Notice::Line(l) => Some(l.clone()),
                _ => None,
            })
            .collect();
        assert!(lines
            .iter()
            .any(|l| l.stream == Stream::Info && l.text.starts_with("$ ")));
        assert!(lines.contains(&LogLine {
            stream: Stream::Stdout,
            text: "start".into()
        }));
        assert!(lines.contains(&LogLine {
            stream: Stream::Stderr,
            text: "warn: slow".into()
        }));
        // The tail kept for a late viewer has the same lines.
        assert_eq!(runs.lines(Platform::TikTok).len(), lines.len());
    }

    #[tokio::test]
    async fn the_loaded_data_arrives_before_the_succeeded_notice() {
        let dir = TempDir::new("order");
        let out = dir.file("c.json");
        let src = node_source(&write_script(), &out);
        let (notify, seen) = recorder();
        let order = Arc::clone(&seen);
        execute(&Runs::default(), &src, notify, move |_| {
            // At this point the final notice must not have been sent yet.
            assert!(!order
                .lock()
                .unwrap()
                .contains(&Notice::State(RunState::Succeeded)));
        })
        .await
        .unwrap();
    }

    #[tokio::test]
    async fn a_nonzero_exit_fails_with_its_code_and_loads_nothing() {
        let dir = TempDir::new("fail");
        let src = node_source(
            "console.error('boom'); process.exit(3)",
            &dir.file("o.json"),
        );
        let runs = Runs::default();
        let (notify, _) = recorder();
        let err = execute(&runs, &src, notify, |_| panic!("must not load"))
            .await
            .unwrap_err();
        assert!(matches!(err, ExternalError::Failed(Some(3))), "{err:?}");
        assert_eq!(
            runs.state(Platform::TikTok),
            RunState::Failed { code: Some(3) }
        );
        assert!(runs
            .lines(Platform::TikTok)
            .iter()
            .any(|l| l.text == "boom"));
    }

    #[tokio::test]
    async fn a_program_that_does_not_exist_is_a_clear_error() {
        let mut src = node_source("", "unused.json");
        src.program = "definitely-not-a-real-program-xyz".into();
        let runs = Runs::default();
        let (notify, _) = recorder();
        let err = execute(&runs, &src, notify, |_| panic!())
            .await
            .unwrap_err();
        assert!(matches!(err, ExternalError::SpawnFailed(_)), "{err:?}");
        assert!(matches!(
            runs.state(Platform::TikTok),
            RunState::Error { .. }
        ));
    }

    #[tokio::test]
    async fn success_without_an_output_file_is_an_error() {
        let dir = TempDir::new("nofile");
        let src = node_source("console.log('did nothing')", &dir.file("missing.json"));
        let (notify, _) = recorder();
        let err = execute(&Runs::default(), &src, notify, |_| panic!())
            .await
            .unwrap_err();
        assert!(matches!(err, ExternalError::NoOutput(_)), "{err:?}");
    }

    #[tokio::test]
    async fn an_old_output_file_is_refused() {
        let dir = TempDir::new("stale");
        let out = dir.file("old.json");
        std::fs::write(&out, TIKTOK_JSON).unwrap();
        let old = SystemTime::now() - Duration::from_secs(3600);
        std::fs::File::options()
            .write(true)
            .open(&out)
            .unwrap()
            .set_modified(old)
            .unwrap();
        // The command succeeds but leaves the file untouched.
        let src = node_source("console.log('no write')", &out);
        let (notify, _) = recorder();
        let err = execute(&Runs::default(), &src, notify, |_| panic!())
            .await
            .unwrap_err();
        assert!(matches!(err, ExternalError::StaleOutput(_)), "{err:?}");
    }

    #[tokio::test]
    async fn an_invalid_output_file_is_an_error() {
        let dir = TempDir::new("bad");
        let out = dir.file("bad.json");
        let src = node_source(
            "require('fs').writeFileSync(process.argv[1], 'this is not json')",
            &out,
        );
        let (notify, _) = recorder();
        let err = execute(&Runs::default(), &src, notify, |_| panic!())
            .await
            .unwrap_err();
        assert!(matches!(err, ExternalError::BadOutput(_)), "{err:?}");
    }

    #[tokio::test]
    async fn the_common_format_is_read_too() {
        let dir = TempDir::new("common");
        let out = dir.file("common.json");
        let community = r#"{"posts":[],"threads":[{"platform":"youtube","post_id":"v1",
            "root":{"id":"c1","user":"user_a","text":"hi","published_at":"2025-01-01T00:00:00Z"}}]}"#;
        let script = format!(
            "require('fs').writeFileSync(process.argv[1], {});",
            serde_json::to_string(community).unwrap()
        );
        let mut src = node_source(&script, &out);
        src.platform = Platform::YouTube;
        src.format = SourceFormat::Common;
        let loaded = Arc::new(Mutex::new(None));
        let slot = Arc::clone(&loaded);
        let (notify, _) = recorder();
        execute(&Runs::default(), &src, notify, move |c| {
            *slot.lock().unwrap() = Some(c)
        })
        .await
        .unwrap();
        let c = loaded.lock().unwrap().take().unwrap();
        assert_eq!(c.threads[0].platform, Platform::YouTube);
    }

    #[tokio::test]
    async fn cancel_stops_the_process_and_reports_cancelled() {
        let dir = TempDir::new("cancel");
        let src = node_source(
            "console.log('started'); setInterval(() => {}, 1000)",
            &dir.file("o.json"),
        );
        let runs = Arc::new(Runs::default());
        let seen_started = Arc::new(tokio::sync::Notify::new());
        let waker = Arc::clone(&seen_started);
        let notify: Arc<dyn Fn(Notice) + Send + Sync> = Arc::new(move |n| {
            if matches!(&n, Notice::Line(l) if l.text == "started") {
                waker.notify_one();
            }
        });
        let task = {
            let runs = Arc::clone(&runs);
            tokio::spawn(async move { execute(&runs, &src, notify, |_| panic!()).await })
        };
        tokio::time::timeout(Duration::from_secs(20), seen_started.notified())
            .await
            .expect("the process printed its first line");
        assert_eq!(runs.state(Platform::TikTok), RunState::Running);
        assert!(runs.cancel(Platform::TikTok));
        let res = tokio::time::timeout(Duration::from_secs(20), task)
            .await
            .expect("cancel returns promptly")
            .unwrap();
        assert!(matches!(res, Err(ExternalError::Cancelled)));
        assert_eq!(runs.state(Platform::TikTok), RunState::Cancelled);
        assert!(!runs.cancel(Platform::TikTok), "nothing left to cancel");
    }

    #[tokio::test]
    async fn the_time_limit_kills_a_command_that_does_not_end() {
        let dir = TempDir::new("timeout");
        let mut src = node_source("setInterval(() => {}, 1000)", &dir.file("o.json"));
        src.timeout_secs = Some(1);
        let (notify, _) = recorder();
        let runs = Runs::default();
        let started = std::time::Instant::now();
        let err = execute(&runs, &src, notify, |_| panic!())
            .await
            .unwrap_err();
        assert!(matches!(err, ExternalError::TimedOut(1)), "{err:?}");
        assert!(started.elapsed() < Duration::from_secs(15));
        assert_eq!(runs.state(Platform::TikTok), RunState::TimedOut);
    }

    #[tokio::test]
    async fn only_one_run_per_platform_at_a_time() {
        let runs = Runs::default();
        let _rx = runs.begin(Platform::TikTok).unwrap();
        assert!(matches!(
            runs.begin(Platform::TikTok),
            Err(ExternalError::Busy)
        ));
        // Another platform is independent.
        assert!(runs.begin(Platform::YouTube).is_ok());
        // Once it ends, a new run may start.
        runs.end(Platform::TikTok, RunState::Succeeded);
        assert!(runs.begin(Platform::TikTok).is_ok());
    }

    #[tokio::test]
    async fn an_invalid_source_never_starts() {
        let mut src = node_source("", "o.json");
        src.program = "bash".into();
        let runs = Runs::default();
        let (notify, seen) = recorder();
        let err = execute(&runs, &src, notify, |_| panic!())
            .await
            .unwrap_err();
        assert!(matches!(err, ExternalError::Config(_)), "{err:?}");
        assert_eq!(runs.state(Platform::TikTok), RunState::Idle);
        assert!(seen.lock().unwrap().is_empty());
    }

    #[test]
    fn long_lines_are_cut_and_line_endings_removed() {
        let long = "x".repeat(LINE_MAX_CHARS + 50);
        let cut = clip_line(long.as_bytes());
        assert_eq!(cut.chars().count(), LINE_MAX_CHARS + 1);
        assert!(cut.ends_with('…'));
        assert_eq!(clip_line(b"hello\r\n"), "hello");
        assert!(
            !clip_line(&[0xff, 0xfe, b'a']).is_empty(),
            "invalid UTF-8 is replaced, not dropped"
        );
    }

    #[test]
    fn the_log_keeps_only_the_tail() {
        let runs = Runs::default();
        let _rx = runs.begin(Platform::TikTok).unwrap();
        for i in 0..(LOG_CAP + 10) {
            runs.push(Platform::TikTok, info(format!("l{i}")));
        }
        let lines = runs.lines(Platform::TikTok);
        assert_eq!(lines.len(), LOG_CAP);
        assert_eq!(lines[0].text, "l10");
    }
}
