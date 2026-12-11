//! Whether a call is up, for what runs outside the server: a file in the
//! data root that the voice socket writes as its first call starts and
//! removes as its last one ends (`voice-call.json`, `{pid, since}`). The
//! helper's unit is up for a dictation or a transcription too, so it says
//! nothing about a call; this file does. A file whose process is gone (the
//! server was killed) is stale: no call.

use std::path::{Path, PathBuf};

use serde_json::{Value, json};

/// The file's name in the data root.
pub const CALL_FILE: &str = "voice-call.json";

/// `<data root>/voice-call.json`.
pub fn call_file(root: &Path) -> PathBuf {
    root.join(CALL_FILE)
}

/// Writes and removes the call file.
#[derive(Debug, Clone)]
pub struct CallMarker {
    path: PathBuf,
    pid: u32,
}

impl CallMarker {
    /// The marker of this process.
    pub fn new(path: PathBuf) -> Self {
        Self::with_pid(path, std::process::id())
    }

    pub fn with_pid(path: PathBuf, pid: u32) -> Self {
        Self { path, pid }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// A call is up (`since`, ms since the epoch) or none is.
    pub fn set(&self, live: bool, since: i64) -> std::io::Result<()> {
        if !live {
            return match std::fs::remove_file(&self.path) {
                Err(error) if error.kind() != std::io::ErrorKind::NotFound => Err(error),
                _ => Ok(()),
            };
        }
        if let Some(dir) = self.path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let partial = self.path.with_extension("json.partial");
        std::fs::write(
            &partial,
            json!({"pid": self.pid, "since": since}).to_string(),
        )?;
        std::fs::rename(&partial, &self.path)
    }

    /// Forgets a file a previous server left (it was killed mid-call).
    pub fn clear(&self) -> std::io::Result<()> {
        self.set(false, 0)
    }
}

/// Whether the file at `path` says a call is up: it exists, names a pid,
/// and that process still runs.
pub fn call_live(path: &Path) -> bool {
    let Ok(text) = std::fs::read_to_string(path) else {
        return false;
    };
    let Some(pid) = serde_json::from_str::<Value>(&text)
        .ok()
        .and_then(|value| value.get("pid")?.as_u64())
        .and_then(|pid| u32::try_from(pid).ok())
        .filter(|pid| *pid > 0)
    else {
        return false;
    };
    process_runs(pid)
}

#[cfg(unix)]
fn process_runs(pid: u32) -> bool {
    let Ok(pid) = i32::try_from(pid) else {
        return false;
    };
    let Some(pid) = rustix::process::Pid::from_raw(pid) else {
        return false;
    };
    match rustix::process::test_kill_process(pid) {
        Ok(()) => true,
        // Another user's process: it runs.
        Err(error) => error == rustix::io::Errno::PERM,
    }
}

/// Without a way to ask here, a named process is taken as running.
#[cfg(not(unix))]
fn process_runs(_pid: u32) -> bool {
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_call_writes_the_file_and_its_end_removes_it() {
        let dir = tempfile::tempdir().unwrap();
        let path = call_file(dir.path());
        let marker = CallMarker::new(path.clone());
        assert!(!call_live(&path));
        marker.set(true, 1_700_000_000_000).unwrap();
        let written: Value =
            serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(
            written,
            json!({"pid": std::process::id(), "since": 1_700_000_000_000_i64})
        );
        assert!(call_live(&path));
        marker.set(false, 0).unwrap();
        assert!(!path.exists());
        assert!(!call_live(&path));
        // Ending twice is fine.
        marker.set(false, 0).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn a_file_whose_process_is_gone_is_no_call() {
        let dir = tempfile::tempdir().unwrap();
        let path = call_file(dir.path());
        let mut child = std::process::Command::new("true").spawn().unwrap();
        let gone = child.id();
        child.wait().unwrap();
        CallMarker::with_pid(path.clone(), gone)
            .set(true, 1)
            .unwrap();
        assert!(!call_live(&path));
    }

    #[test]
    fn a_broken_file_is_no_call() {
        let dir = tempfile::tempdir().unwrap();
        let path = call_file(dir.path());
        for text in [
            "",
            "{",
            "{}",
            r#"{"pid": 0}"#,
            r#"{"pid": "12"}"#,
            r#"{"pid": -3}"#,
        ] {
            std::fs::write(&path, text).unwrap();
            assert!(!call_live(&path), "{text}");
        }
    }

    #[test]
    fn clear_forgets_a_stale_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = call_file(dir.path());
        CallMarker::new(path.clone()).set(true, 1).unwrap();
        CallMarker::new(path.clone()).clear().unwrap();
        assert!(!path.exists());
    }
}
