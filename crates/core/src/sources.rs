//! Configuration of external sources: a local command per platform that
//! downloads the comments, and the file it leaves behind.
//!
//! Pure domain: it describes the command, validates it and fingerprints it. The
//! process is started by the desktop crate. The configuration lives in a local
//! file outside the repository; nothing about a real command is ever written in
//! code or tests.
//!
//! Safety model: a command is a program plus an argument list (never a shell
//! line), it is shown to the user exactly as it will run, and it only runs after
//! the user confirmed *that exact* command ([`ExternalSource::fingerprint`]).

use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::community::Platform;

/// How the output file is read.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SourceFormat {
    /// The comments file written by the TikTok download script (see `tiktok`).
    Tiktok,
    /// The common model of this crate: `{ "posts": [...], "threads": [...] }`.
    Common,
}

/// A command that refreshes the comments of one platform.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExternalSource {
    pub platform: Platform,
    /// Name shown in the interface.
    #[serde(default)]
    pub label: String,
    /// Executable. Never a shell, never a command line.
    pub program: String,
    /// One argument per element, passed as is (no interpolation).
    #[serde(default)]
    pub args: Vec<String>,
    /// Working directory of the process.
    #[serde(default)]
    pub cwd: Option<String>,
    /// File the command leaves, read when it ends well.
    pub output: String,
    pub format: SourceFormat,
    /// The process is killed after this many seconds (default 1800).
    #[serde(default)]
    pub timeout_secs: Option<u64>,
}

/// Seconds a source may run when the configuration does not say.
pub const DEFAULT_TIMEOUT_SECS: u64 = 1800;

/// Longest timeout accepted (a day).
pub const MAX_TIMEOUT_SECS: u64 = 86_400;

/// What a command may not be: interpreters that would turn the argument list back
/// into a shell line.
const SHELLS: &[&str] = &[
    "sh",
    "bash",
    "zsh",
    "fish",
    "dash",
    "ksh",
    "csh",
    "cmd",
    "command",
    "powershell",
    "pwsh",
    "wscript",
    "cscript",
    "mshta",
];

#[derive(Debug, Error, PartialEq, Eq)]
pub enum SourceConfigError {
    #[error("falta el programa a ejecutar")]
    NoProgram,
    #[error("falta la ruta del archivo de salida")]
    NoOutput,
    #[error("`{0}` es una shell: la app ejecuta un programa con sus argumentos, sin shell")]
    ShellProgram(String),
    #[error("el {0} tiene caracteres de control (saltos de línea o nulos)")]
    ControlChars(&'static str),
    #[error("el tiempo máximo debe estar entre 1 y {MAX_TIMEOUT_SECS} segundos")]
    BadTimeout,
    #[error("hay dos fuentes para la misma plataforma")]
    DuplicatePlatform,
    #[error("la configuración de fuentes no es un JSON válido: {0}")]
    Json(String),
}

fn has_control(s: &str) -> bool {
    s.chars().any(|c| c.is_control())
}

/// File name of a program path, without folders or extension, lowercase.
fn program_stem(program: &str) -> String {
    let name = program.rsplit(['/', '\\']).next().unwrap_or(program);
    let stem = name.rsplit_once('.').map_or(name, |(s, _)| s);
    stem.to_lowercase()
}

impl ExternalSource {
    /// Checks the command is something the app agrees to run.
    pub fn validate(&self) -> Result<(), SourceConfigError> {
        if self.program.trim().is_empty() {
            return Err(SourceConfigError::NoProgram);
        }
        if self.output.trim().is_empty() {
            return Err(SourceConfigError::NoOutput);
        }
        if has_control(&self.program) {
            return Err(SourceConfigError::ControlChars("programa"));
        }
        if self.args.iter().any(|a| has_control(a)) {
            return Err(SourceConfigError::ControlChars("argumento"));
        }
        if self.cwd.as_deref().is_some_and(has_control) || has_control(&self.output) {
            return Err(SourceConfigError::ControlChars(
                "directorio o archivo de salida",
            ));
        }
        let stem = program_stem(&self.program);
        if SHELLS.contains(&stem.as_str()) {
            return Err(SourceConfigError::ShellProgram(self.program.clone()));
        }
        if matches!(self.timeout_secs, Some(0))
            || self.timeout_secs.is_some_and(|t| t > MAX_TIMEOUT_SECS)
        {
            return Err(SourceConfigError::BadTimeout);
        }
        Ok(())
    }

    /// Seconds the process may run.
    pub fn timeout(&self) -> u64 {
        self.timeout_secs.unwrap_or(DEFAULT_TIMEOUT_SECS)
    }

    /// The command exactly as it will run, for the confirmation dialog: program
    /// and arguments in quotes, one per element, so spaces and empty arguments
    /// are visible.
    pub fn display_command(&self) -> String {
        let mut out = format!("{:?}", self.program);
        for a in &self.args {
            out.push(' ');
            out.push_str(&format!("{a:?}"));
        }
        if let Some(cwd) = self.cwd.as_deref().filter(|c| !c.is_empty()) {
            out.push_str(&format!("\n  en la carpeta {cwd:?}"));
        }
        out.push_str(&format!("\n  deja el archivo {:?}", self.output));
        out
    }

    /// Stable fingerprint of everything that changes what runs (FNV-1a 64 over the
    /// program, the arguments, the folder, the output and the format). The user
    /// confirms a fingerprint; any change to the command changes it and the
    /// confirmation stops being valid.
    pub fn fingerprint(&self) -> String {
        let mut h: u64 = 0xcbf2_9ce4_8422_2325;
        let mut eat = |bytes: &[u8]| {
            for b in bytes {
                h ^= u64::from(*b);
                h = h.wrapping_mul(0x0100_0000_01b3);
            }
            // Separator, so ["ab","c"] and ["a","bc"] differ.
            h ^= 0xff;
            h = h.wrapping_mul(0x0100_0000_01b3);
        };
        eat(self.platform.key().as_bytes());
        eat(self.program.as_bytes());
        for a in &self.args {
            eat(a.as_bytes());
        }
        eat(b"--cwd");
        eat(self.cwd.as_deref().unwrap_or("").as_bytes());
        eat(b"--out");
        eat(self.output.as_bytes());
        eat(format!("{:?}", self.format).as_bytes());
        format!("{h:016x}")
    }
}

/// The local configuration file: one source per platform.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SourcesConfig {
    #[serde(default)]
    pub sources: Vec<ExternalSource>,
}

impl SourcesConfig {
    /// Parses and validates the configuration file.
    pub fn parse(json: &str) -> Result<Self, SourceConfigError> {
        let cfg: SourcesConfig =
            serde_json::from_str(json).map_err(|e| SourceConfigError::Json(e.to_string()))?;
        cfg.validate()?;
        Ok(cfg)
    }

    /// Every source is valid and no platform appears twice.
    pub fn validate(&self) -> Result<(), SourceConfigError> {
        let mut seen = std::collections::HashSet::new();
        for s in &self.sources {
            s.validate()?;
            if !seen.insert(s.platform) {
                return Err(SourceConfigError::DuplicatePlatform);
            }
        }
        Ok(())
    }

    pub fn get(&self, platform: Platform) -> Option<&ExternalSource> {
        self.sources.iter().find(|s| s.platform == platform)
    }

    /// Sets the source of its platform, replacing the previous one.
    pub fn set(&mut self, source: ExternalSource) {
        self.sources.retain(|s| s.platform != source.platform);
        self.sources.push(source);
        self.sources.sort_by_key(|s| s.platform);
    }

    /// Removes the source of a platform; says whether there was one.
    pub fn remove(&mut self, platform: Platform) -> bool {
        let before = self.sources.len();
        self.sources.retain(|s| s.platform != platform);
        self.sources.len() != before
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn src() -> ExternalSource {
        ExternalSource {
            platform: Platform::TikTok,
            label: "Fake source".into(),
            program: "fake-tool".into(),
            args: vec!["--fetch".into(), "some value".into()],
            cwd: Some("work/dir".into()),
            output: "out/comments.json".into(),
            format: SourceFormat::Tiktok,
            timeout_secs: None,
        }
    }

    #[test]
    fn a_plain_command_is_valid() {
        assert_eq!(src().validate(), Ok(()));
        assert_eq!(src().timeout(), DEFAULT_TIMEOUT_SECS);
    }

    #[test]
    fn needs_program_and_output() {
        let mut s = src();
        s.program = "  ".into();
        assert_eq!(s.validate(), Err(SourceConfigError::NoProgram));
        let mut s = src();
        s.output = String::new();
        assert_eq!(s.validate(), Err(SourceConfigError::NoOutput));
    }

    #[test]
    fn shells_are_rejected_however_they_are_written() {
        for p in [
            "sh",
            "/bin/bash",
            "cmd",
            "cmd.exe",
            "C:\\Windows\\System32\\cmd.exe",
            "PowerShell.EXE",
            "pwsh",
            "C:/tools/Zsh",
        ] {
            let mut s = src();
            s.program = p.into();
            assert!(
                matches!(s.validate(), Err(SourceConfigError::ShellProgram(_))),
                "{p} must be rejected"
            );
        }
        // A program that merely contains a shell's name is fine.
        let mut s = src();
        s.program = "bash-completion-tool".into();
        assert_eq!(s.validate(), Ok(()));
    }

    #[test]
    fn control_characters_are_rejected() {
        let mut s = src();
        s.args.push("a\nb".into());
        assert_eq!(
            s.validate(),
            Err(SourceConfigError::ControlChars("argumento"))
        );
        let mut s = src();
        s.program = "tool\0".into();
        assert_eq!(
            s.validate(),
            Err(SourceConfigError::ControlChars("programa"))
        );
    }

    #[test]
    fn timeout_bounds() {
        let mut s = src();
        s.timeout_secs = Some(0);
        assert_eq!(s.validate(), Err(SourceConfigError::BadTimeout));
        s.timeout_secs = Some(MAX_TIMEOUT_SECS + 1);
        assert_eq!(s.validate(), Err(SourceConfigError::BadTimeout));
        s.timeout_secs = Some(60);
        assert_eq!(s.validate(), Ok(()));
        assert_eq!(s.timeout(), 60);
    }

    #[test]
    fn the_displayed_command_shows_each_argument_quoted() {
        let shown = src().display_command();
        assert!(
            shown.starts_with("\"fake-tool\" \"--fetch\" \"some value\""),
            "{shown}"
        );
        assert!(shown.contains("work/dir") && shown.contains("out/comments.json"));
        // An empty argument is visible, not swallowed.
        let mut s = src();
        s.args = vec![String::new()];
        assert!(s.display_command().contains("\"fake-tool\" \"\""));
    }

    #[test]
    fn fingerprint_changes_with_anything_that_changes_what_runs() {
        let base = src().fingerprint();
        assert_eq!(base, src().fingerprint(), "stable");
        let changed = [
            ExternalSource {
                program: "other".into(),
                ..src()
            },
            ExternalSource {
                args: vec!["--fetch".into()],
                ..src()
            },
            ExternalSource {
                args: vec!["--fetch".into(), "some".into(), "value".into()],
                ..src()
            },
            ExternalSource { cwd: None, ..src() },
            ExternalSource {
                output: "elsewhere.json".into(),
                ..src()
            },
            ExternalSource {
                format: SourceFormat::Common,
                ..src()
            },
            ExternalSource {
                platform: Platform::YouTube,
                ..src()
            },
        ];
        for c in changed {
            assert_ne!(base, c.fingerprint(), "{c:?}");
        }
        // Label and timeout do not change what runs.
        let same = ExternalSource {
            label: "x".into(),
            timeout_secs: Some(5),
            ..src()
        };
        assert_eq!(base, same.fingerprint());
    }

    #[test]
    fn argument_boundaries_matter() {
        let a = ExternalSource {
            args: vec!["ab".into(), "c".into()],
            ..src()
        };
        let b = ExternalSource {
            args: vec!["a".into(), "bc".into()],
            ..src()
        };
        assert_ne!(a.fingerprint(), b.fingerprint());
    }

    #[test]
    fn config_parses_validates_and_rejects_duplicates() {
        let json = r#"{ "sources": [
            { "platform": "tiktok", "program": "tool", "output": "o.json", "format": "tiktok" },
            { "platform": "youtube", "program": "tool2", "args": ["-x"], "output": "y.json",
              "format": "common", "timeout_secs": 30 }
        ] }"#;
        let cfg = SourcesConfig::parse(json).unwrap();
        assert_eq!(cfg.sources.len(), 2);
        assert_eq!(cfg.get(Platform::YouTube).unwrap().timeout(), 30);

        let dup = r#"{ "sources": [
            { "platform": "tiktok", "program": "a", "output": "o", "format": "tiktok" },
            { "platform": "tiktok", "program": "b", "output": "o", "format": "tiktok" } ] }"#;
        assert_eq!(
            SourcesConfig::parse(dup),
            Err(SourceConfigError::DuplicatePlatform)
        );

        let shell = r#"{ "sources": [
            { "platform": "tiktok", "program": "bash", "output": "o", "format": "tiktok" } ] }"#;
        assert!(matches!(
            SourcesConfig::parse(shell),
            Err(SourceConfigError::ShellProgram(_))
        ));
        assert!(matches!(
            SourcesConfig::parse("nope"),
            Err(SourceConfigError::Json(_))
        ));
        assert_eq!(
            SourcesConfig::parse("{}").unwrap(),
            SourcesConfig::default()
        );
    }

    #[test]
    fn set_replaces_the_platform_and_remove_reports() {
        let mut cfg = SourcesConfig::default();
        cfg.set(src());
        cfg.set(ExternalSource {
            program: "newer".into(),
            ..src()
        });
        assert_eq!(cfg.sources.len(), 1);
        assert_eq!(cfg.get(Platform::TikTok).unwrap().program, "newer");
        assert!(cfg.remove(Platform::TikTok));
        assert!(!cfg.remove(Platform::TikTok));
        assert!(cfg.get(Platform::TikTok).is_none());
    }
}
