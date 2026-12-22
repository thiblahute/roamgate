//! Finding herdr-core (`hc`) on this machine, as the Herdr app does
//! (herdr-app's core_bin.rs): Roamgate carries no core, it uses the one
//! people installed, or installs the core's own release.
//!
//! Where it looks, in order: the configured path; this process's PATH and
//! the usual install places; then the login shell's PATH (a service or an
//! app opened from a launcher doesn't get it). A candidate counts only if
//! `--version` says `hc ...`: some window managers ship an unrelated `hc`.
//! A core Homebrew, Nix or mise installed is used but never replaced:
//! [`installed_by`] names its owner.

use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};
use std::time::Duration;

use roamgate_base::env::Env;
use roamgate_exec::process::{Command, ProcessRunner};

/// The core's release site (HERDR_RELEASES_URL overrides it).
pub const RELEASES: &str = "https://releases.herdr.dev";

/// How long `--version` may take.
const VERSION_TIMEOUT: Duration = Duration::from_secs(5);
/// How long the login shell may take to say its PATH.
const LOGIN_SHELL_TIMEOUT: Duration = Duration::from_secs(3);
/// How long the installer and `hc update` may take.
const INSTALL_TIMEOUT: Duration = Duration::from_secs(300);

/// Where to look for a core: what [`find`] reads, so tests give their own.
#[derive(Debug, Clone, Default)]
pub struct Places {
    pub home: PathBuf,
    /// The configured core, `~/` allowed.
    pub configured: Option<String>,
    /// This process's PATH.
    pub path: OsString,
    /// HERDR_CORE_DIRS (tests): replaces every place but the configured one.
    pub core_dirs: Option<OsString>,
    /// SHELL, for the login shell's PATH.
    pub shell: Option<String>,
    /// LOCALAPPDATA (Windows).
    pub local_app_data: Option<PathBuf>,
}

impl Places {
    /// The places this environment names.
    pub fn from_env(env: &dyn Env, home: &Path, configured: Option<String>) -> Self {
        Self {
            home: home.to_path_buf(),
            configured: configured.filter(|path| !path.trim().is_empty()),
            path: env.var("PATH").map(OsString::from).unwrap_or_default(),
            core_dirs: env.var("HERDR_CORE_DIRS").map(OsString::from),
            shell: env.var("SHELL").filter(|shell| !shell.is_empty()),
            local_app_data: env.var("LOCALAPPDATA").map(PathBuf::from),
        }
    }
}

/// `hc X.Y.Z` if this binary is herdr-core and runs.
pub async fn version(runner: &ProcessRunner, bin: &Path) -> Option<String> {
    let command =
        Command::new([bin.display().to_string(), "--version".into()]).timeout(VERSION_TIMEOUT);
    let output = runner.run(&command).await.ok()?;
    let text = output.stdout_text().trim().to_owned();
    (output.success() && text.starts_with("hc ")).then_some(text)
}

/// The version a `--version` line says, without its `hc `.
pub fn bare_version(line: &str) -> &str {
    line.trim().trim_start_matches("hc ").trim()
}

/// The first herdr-core found, or None.
pub async fn find(runner: &ProcessRunner, places: &Places) -> Option<PathBuf> {
    if let Some(configured) = &places.configured
        && let Some(found) = pick(runner, vec![expand(configured, &places.home)]).await
    {
        return Some(found);
    }
    if let Some(dirs) = &places.core_dirs {
        return pick(runner, candidates(std::env::split_paths(dirs))).await;
    }
    // The quick places first; the login shell (slow) only if they have none.
    let quick = std::env::split_paths(&places.path)
        .chain(usual_dirs(&places.home, places.local_app_data.as_deref()));
    if let Some(found) = pick(runner, candidates(quick)).await {
        return Some(found);
    }
    let login = login_shell_path(runner, places.shell.as_deref()).await?;
    pick(runner, candidates(std::env::split_paths(&login))).await
}

async fn pick(runner: &ProcessRunner, candidates: Vec<PathBuf>) -> Option<PathBuf> {
    for candidate in candidates {
        if candidate.is_file() && version(runner, &candidate).await.is_some() {
            return Some(candidate);
        }
    }
    None
}

fn candidates(dirs: impl Iterator<Item = PathBuf>) -> Vec<PathBuf> {
    dirs.flat_map(|dir| names(&dir)).collect()
}

/// `~/x` under `home`, else the path as written.
pub fn expand(path: &str, home: &Path) -> PathBuf {
    match path.strip_prefix("~/") {
        Some(rest) => home.join(rest),
        None => PathBuf::from(path),
    }
}

/// The core's file names in a folder: `herdr-core`, then `hc`.
pub fn names(dir: &Path) -> [PathBuf; 2] {
    let exe = std::env::consts::EXE_SUFFIX;
    [
        dir.join(format!("herdr-core{exe}")),
        dir.join(format!("hc{exe}")),
    ]
}

/// Where herdr-core gets installed: its own installer (~/.local/bin),
/// Homebrew, mise, Nix, cargo; on macOS its app bundle; on Windows its
/// installer's folder.
pub fn usual_dirs(home: &Path, local_app_data: Option<&Path>) -> Vec<PathBuf> {
    if cfg!(windows) {
        let local = local_app_data
            .map(Path::to_path_buf)
            .unwrap_or_else(|| home.join("AppData/Local"));
        return vec![local.join("Programs/herdr-core"), home.join(".cargo/bin")];
    }
    let mut dirs = vec![
        home.join(".local/bin"),
        PathBuf::from("/opt/homebrew/bin"),
        PathBuf::from("/usr/local/bin"),
        home.join(".local/share/mise/shims"),
        home.join(".nix-profile/bin"),
        PathBuf::from("/run/current-system/sw/bin"),
        home.join(".cargo/bin"),
    ];
    if cfg!(target_os = "macos") {
        dirs.push(home.join(".local/share/herdr-core/current/Contents/MacOS"));
        // Older installers placed the bundle directly in herdr-core.
        dirs.push(home.join(".local/share/herdr-core/Herdr Core.app/Contents/MacOS"));
    }
    dirs
}

/// The PATH the login shell sets up, or None if it doesn't answer quickly.
async fn login_shell_path(runner: &ProcessRunner, shell: Option<&str>) -> Option<OsString> {
    if cfg!(windows) {
        return None;
    }
    let command = Command::new([
        shell.unwrap_or("/bin/sh").to_owned(),
        "-lc".into(),
        "printf 'herdr-path[%s]herdr-path' \"$PATH\"".into(),
    ])
    .timeout(LOGIN_SHELL_TIMEOUT);
    let output = runner.run(&command).await.ok()?;
    login_path_answer(&output.stdout_text()).map(OsString::from)
}

/// The PATH inside the probe's frame: a chatty profile prints around it,
/// and a shell that doesn't speak sh (nushell) answers an error, nothing,
/// or `$PATH` literally.
pub fn login_path_answer(out: &str) -> Option<String> {
    let (_, rest) = out.split_once("herdr-path[")?;
    let (path, _) = rest.rsplit_once("]herdr-path")?;
    (!path.is_empty() && path != "$PATH").then(|| path.to_owned())
}

/// PATH where `hc` finds `bin`, or None if it already does. The folder goes
/// just before the first entry that may hold another `hc`, so NixOS keeps
/// /run/wrappers/bin ahead of it.
pub fn path_for_core(path: &OsStr, bin: &Path, hc_names: &[String]) -> Option<OsString> {
    let dir = bin.parent()?;
    let dirs: Vec<PathBuf> = if path.is_empty() {
        Vec::new()
    } else {
        std::env::split_paths(path).collect()
    };
    // Relative entries (``, `.`) are another folder in each pane: assume
    // an `hc` there. Shells pick different names, so another folder is
    // ours only if every `hc` in it is the core.
    let hcs_in = |d: &Path| {
        hc_names
            .iter()
            .map(|name| d.join(name))
            .filter(|hc| hc.is_file())
            .collect::<Vec<_>>()
    };
    let stop = dirs
        .iter()
        .position(|d| d.is_relative() || !hcs_in(d).is_empty());
    if let Some(d) = stop.map(|i| &dirs[i])
        && d.is_absolute()
        && (d == dir
            || bin.canonicalize().is_ok_and(|core| {
                hcs_in(d)
                    .iter()
                    .all(|hc| hc.canonicalize().is_ok_and(|hc| hc == core))
            }))
    {
        return None;
    }
    let (before, after) = dirs.split_at(stop.unwrap_or(0));
    let others = |d: &&PathBuf| *d != dir;
    let joined = before
        .iter()
        .filter(others)
        .map(PathBuf::as_path)
        .chain([dir])
        .chain(after.iter().filter(others).map(PathBuf::as_path));
    std::env::join_paths(joined).ok()
}

/// The file names a shell runs for `hc`: `hc` on Unix; on Windows each
/// PATHEXT extension and PowerShell's `.ps1`, so an earlier `hc.cmd` or
/// `hc.ps1` wins over the core's `hc.exe`.
pub fn hc_names(pathext: Option<&str>) -> Vec<String> {
    if cfg!(windows) {
        pathext_names(pathext.unwrap_or_default())
    } else {
        vec!["hc".into()]
    }
}

/// [`hc_names`] on Windows, for a PATHEXT.
pub fn pathext_names(pathext: &str) -> Vec<String> {
    let pathext = if pathext.trim().is_empty() {
        ".COM;.EXE;.BAT;.CMD"
    } else {
        pathext
    };
    pathext
        .split(';')
        .map(str::trim)
        .filter(|ext| !ext.is_empty())
        .chain([".ps1"])
        .map(|ext| format!("hc{}", ext.to_ascii_lowercase()))
        .collect()
}

/// The package manager a path belongs to (herdr-core's own rule).
pub fn manager_of(path: &str) -> Option<&'static str> {
    [
        ("/Cellar/", "homebrew"),
        ("/nix/store/", "nix"),
        ("/mise/installs/", "mise"),
    ]
    .into_iter()
    .find(|(mark, _)| path.contains(mark))
    .map(|(_, manager)| manager)
}

/// Who owns this core, as `server.status` says `installed_by`: the package
/// manager its real path belongs to, or "system package manager" when its
/// folder can't be written. None: a plain install Roamgate may update.
pub fn installed_by(bin: &Path) -> Option<&'static str> {
    let path = bin.canonicalize().unwrap_or_else(|_| bin.to_path_buf());
    manager_of(&path.to_string_lossy())
        .or_else(|| (!can_replace(&path)).then_some("system package manager"))
}

/// Whether the folder of `path` can take a new file.
#[cfg(unix)]
fn can_replace(path: &Path) -> bool {
    use rustix::fs::{Access, access};
    path.parent()
        .is_some_and(|dir| access(dir, Access::WRITE_OK | Access::EXEC_OK).is_ok())
}

#[cfg(not(unix))]
fn can_replace(_: &Path) -> bool {
    true
}

/// What an install works with.
#[derive(Debug, Clone)]
pub struct Install {
    pub home: PathBuf,
    /// HERDR_RELEASES_URL, else [`RELEASES`].
    pub releases: String,
    /// HC_INSTALL_DIR, else the installer's own folder.
    pub install_dir: Option<PathBuf>,
    pub local_app_data: Option<PathBuf>,
}

impl Install {
    pub fn from_env(env: &dyn Env, home: &Path) -> Self {
        Self {
            home: home.to_path_buf(),
            releases: env
                .var("HERDR_RELEASES_URL")
                .filter(|url| !url.trim().is_empty())
                .unwrap_or_else(|| RELEASES.into()),
            install_dir: env
                .var("HC_INSTALL_DIR")
                .filter(|dir| !dir.is_empty())
                .map(PathBuf::from),
            local_app_data: env.var("LOCALAPPDATA").map(PathBuf::from),
        }
    }

    /// Where the installer puts the core.
    pub fn dir(&self) -> PathBuf {
        self.install_dir.clone().unwrap_or_else(|| {
            if cfg!(windows) {
                usual_dirs(&self.home, self.local_app_data.as_deref()).remove(0)
            } else {
                self.home.join(".local/bin")
            }
        })
    }

    /// The installer's command line: the core's own script, piped to the
    /// shell as its docs say.
    pub fn argv(&self) -> Vec<String> {
        let releases = self.releases.trim_end_matches('/');
        if cfg!(windows) {
            vec![
                "powershell.exe".into(),
                "-NoProfile".into(),
                "-Command".into(),
                format!("irm {releases}/core/install.ps1 | iex"),
            ]
        } else {
            vec![
                "sh".into(),
                "-c".into(),
                format!("curl -fsSL {releases}/core/install.sh | sh"),
            ]
        }
    }
}

/// Installs the core's latest release with its own installer, then finds
/// it. Err: what went wrong.
pub async fn install(runner: &ProcessRunner, install: &Install) -> Result<PathBuf, String> {
    let mut command = Command::new(install.argv()).timeout(INSTALL_TIMEOUT);
    if let Some(dir) = &install.install_dir {
        command = command.env("HC_INSTALL_DIR", dir.display().to_string());
    }
    let output = runner
        .run(&command)
        .await
        .map_err(|error| format!("cannot run the installer: {error}"))?;
    if !output.success() {
        let error = output.stderr_text().trim().to_owned();
        return Err(if error.is_empty() {
            "the installer failed".into()
        } else {
            error
        });
    }
    let bin = install
        .dir()
        .join(format!("herdr-core{}", std::env::consts::EXE_SUFFIX));
    match version(runner, &bin).await {
        Some(_) => Ok(bin),
        None => Err("installed, but herdr-core doesn't run".into()),
    }
}

/// `hc update --json [--version X]`: the latest release of the core's
/// generation, or at least X (a newer core stays; terminals keep running).
/// Ok: the version it runs now. Err: what it said, e.g. "belongs to
/// Homebrew (brew upgrade herdr-core)".
pub async fn update_to(
    runner: &ProcessRunner,
    bin: &Path,
    at_least: Option<&str>,
) -> Result<String, String> {
    let mut argv = vec![bin.display().to_string(), "update".into(), "--json".into()];
    if let Some(version) = at_least {
        argv.extend(["--version".into(), version.to_owned()]);
    }
    let output = runner
        .run(&Command::new(argv).timeout(INSTALL_TIMEOUT))
        .await
        .map_err(|error| format!("cannot run hc update: {error}"))?;
    update_answer(
        output.success(),
        &output.stdout_text(),
        &output.stderr_text(),
    )
}

/// What `hc update --json` answered: `now` on success, else its JSON
/// error's message and hint, else its stderr.
pub fn update_answer(success: bool, stdout: &str, stderr: &str) -> Result<String, String> {
    if success {
        let reply: serde_json::Value = serde_json::from_str(stdout).unwrap_or_default();
        return Ok(reply
            .get("now")
            .and_then(|now| now.as_str())
            .unwrap_or("the latest")
            .to_owned());
    }
    let error: serde_json::Value = serde_json::from_str(stderr).unwrap_or_default();
    let message = error.pointer("/error/message").and_then(|m| m.as_str());
    let hint = error
        .pointer("/error/hint")
        .and_then(|h| h.as_str())
        .map(|hint| format!(" ({hint})"))
        .unwrap_or_default();
    Err(message.map_or_else(
        || stderr.trim().to_owned(),
        |message| message.to_owned() + &hint,
    ))
}

#[cfg(test)]
mod tests;
