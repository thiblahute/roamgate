//! A scratch herdr-core for the tests: the pinned release (`core-version`),
//! downloaded once and checked against its SHA-256, run as `herdr-core
//! serve` with its own HOME, XDG dirs and socket under a temp dir. It never
//! reaches the machine's own core: the tests talk to its socket directly
//! (no `hc connect`, so no autostart), and with XDG_RUNTIME_DIR in the
//! temp dir the core finds no systemd user manager to start holders in.
//! Dropped: the core and every process it started are killed.
//!
//! Linux only (x86_64, aarch64). ROAMGATE_CORE_TEST_BIN names a core to
//! use instead of the download; without network and without it, the tests
//! that need a core say so and pass.

#![allow(dead_code)]

use std::path::{Path, PathBuf};
use std::time::Duration;

use roamgate_exec::install::{download, sha256_file};
use roamgate_exec::process::{Command, ProcessRunner};

/// The pinned release's archives and their SHA-256 (its manifest.json).
const TARGETS: &[(&str, &str)] = &[
    (
        "linux-x86_64",
        "c2779a183d8dae5183e08a3492b7fcb24e95d5da26386428365a884a9c02066d",
    ),
    (
        "linux-aarch64",
        "7ea2d4a3ed1d5b8b93331f72666aabf6e219dc73c1791a84ab4ff4a6ef93483d",
    ),
];

pub fn version() -> &'static str {
    include_str!("../../../../core-version").trim()
}

fn target() -> Option<(&'static str, &'static str)> {
    let name = match (std::env::consts::OS, std::env::consts::ARCH) {
        ("linux", "x86_64") => "linux-x86_64",
        ("linux", "aarch64") => "linux-aarch64",
        _ => return None,
    };
    TARGETS.iter().copied().find(|(target, _)| *target == name)
}

/// The pinned core's binary, downloaded into the temp dir's cache once.
pub async fn binary() -> Result<PathBuf, String> {
    if let Some(bin) = std::env::var_os("ROAMGATE_CORE_TEST_BIN") {
        return Ok(PathBuf::from(bin));
    }
    let (target, sha256) = target().ok_or("no pinned herdr-core for this platform")?;
    let cache = std::env::temp_dir()
        .join("roamgate-core-test")
        .join(version());
    let bin = cache.join("herdr-core");
    if bin.is_file() {
        return Ok(bin);
    }
    std::fs::create_dir_all(&cache).map_err(|error| error.to_string())?;
    let staging = tempfile::tempdir_in(&cache).map_err(|error| error.to_string())?;
    let archive = staging.path().join("core.tar.gz");
    let runner = ProcessRunner::system();
    let url = format!(
        "https://releases.herdr.dev/core/{}/herdr-core-{target}.tar.gz",
        version()
    );
    download(
        &runner,
        &url,
        &archive,
        Duration::from_secs(120),
        "herdr-core",
    )
    .await?;
    if sha256_file(&archive).map_err(|error| error.to_string())? != sha256 {
        return Err(format!("{url}: checksum mismatch"));
    }
    let untar = Command::new([
        "tar".to_owned(),
        "-xzf".into(),
        archive.display().to_string(),
        "-C".into(),
        staging.path().display().to_string(),
    ]);
    let output = runner
        .run(&untar)
        .await
        .map_err(|error| error.to_string())?;
    if !output.success() {
        return Err(format!("tar: {}", output.stderr_text()));
    }
    // Several test binaries may race here: the rename publishes one whole.
    std::fs::rename(staging.path().join("herdr-core"), &bin).map_err(|error| error.to_string())?;
    Ok(bin)
}

/// A running scratch core.
pub struct ScratchCore {
    pub root: tempfile::TempDir,
    pub bin: PathBuf,
    pub socket: PathBuf,
    child: Option<std::process::Child>,
}

impl ScratchCore {
    /// Starts one, or None (with the reason printed) where none can run.
    pub async fn start() -> Option<Self> {
        let bin = match binary().await {
            Ok(bin) => bin,
            Err(error) => {
                eprintln!("no scratch herdr-core, test skipped: {error}");
                return None;
            }
        };
        // Short: holder sockets add to the path, and SUN_LEN is ~108.
        let root = tempfile::Builder::new()
            .prefix("rgc")
            .tempdir_in("/tmp")
            .expect("temp dir");
        let socket = root.path().join("run/core.sock");
        for dir in ["home", "run", "state", "config"] {
            std::fs::create_dir_all(root.path().join(dir)).unwrap();
        }
        let mut core = Self {
            root,
            bin,
            socket,
            child: None,
        };
        core.serve().await;
        Some(core)
    }

    /// Runs `herdr-core serve` and waits for its socket.
    async fn serve(&mut self) {
        let mut command = std::process::Command::new(&self.bin);
        command.arg("serve").env_clear();
        for (key, value) in self.env() {
            command.env(key, value);
        }
        let log = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(self.root.path().join("serve.log"))
            .unwrap();
        command
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(log);
        self.child = Some(command.spawn().expect("herdr-core serve"));
        for _ in 0..200 {
            if self.socket.exists() && std::os::unix::net::UnixStream::connect(&self.socket).is_ok()
            {
                return;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        panic!(
            "the scratch core did not listen: {}",
            std::fs::read_to_string(self.root.path().join("serve.log")).unwrap_or_default()
        );
    }

    /// Kills the core (its terminals' holders stay) and starts a new one
    /// on the same state and socket.
    pub async fn restart(&mut self) {
        self.kill_core();
        let _ = std::fs::remove_file(&self.socket);
        self.serve().await;
    }

    /// Kills the core process only.
    pub fn kill_core(&mut self) {
        if let Some(mut child) = self.child.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }

    /// The environment of the core and of any `hc` the tests run against it.
    pub fn env_for(root: &Path, socket: &Path) -> Vec<(String, String)> {
        let at = |dir: &str| root.join(dir).display().to_string();
        vec![
            ("PATH".into(), "/usr/bin:/bin".into()),
            ("HOME".into(), at("home")),
            ("XDG_RUNTIME_DIR".into(), at("run")),
            ("XDG_STATE_HOME".into(), at("state")),
            ("XDG_CONFIG_HOME".into(), at("config")),
            ("TMPDIR".into(), root.display().to_string()),
            ("HC_SOCKET".into(), socket.display().to_string()),
            ("SHELL".into(), "/bin/sh".into()),
        ]
    }

    pub fn env(&self) -> Vec<(String, String)> {
        Self::env_for(self.root.path(), &self.socket)
    }

    /// The pids of every process that runs with this core's root in its
    /// command line or environment: the core, its holders, their programs.
    fn processes(&self) -> Vec<i32> {
        let root = self.root.path().display().to_string();
        let me = std::process::id() as i32;
        let Ok(entries) = std::fs::read_dir("/proc") else {
            return Vec::new();
        };
        entries
            .filter_map(Result::ok)
            .filter_map(|entry| entry.file_name().to_str()?.parse::<i32>().ok())
            .filter(|pid| *pid != me)
            .filter(|pid| {
                ["cmdline", "environ"].iter().any(|file| {
                    std::fs::read(format!("/proc/{pid}/{file}"))
                        .is_ok_and(|bytes| String::from_utf8_lossy(&bytes).contains(&root))
                })
            })
            .collect()
    }
}

impl Drop for ScratchCore {
    fn drop(&mut self) {
        self.kill_core();
        for pid in self.processes() {
            let _ = std::process::Command::new("kill")
                .args(["-KILL", &pid.to_string()])
                .status();
        }
    }
}
