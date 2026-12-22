//! Keeping the core recent enough, as the Herdr app does (herdr-app's
//! update.rs): a core older than [`core_min`](crate::hello::core_min) is
//! brought to at least that version with `hc update`, never downgraded; a
//! core a package manager owns is left alone, its owner named; a release
//! of another API generation is never taken.

use std::path::{Path, PathBuf};
use std::time::Duration;

use roamgate_exec::install::{curl_transport_args, failure_text, fetch_text};
use roamgate_exec::process::ProcessRunner;
use serde::Deserialize;

use crate::bin::{Install, Places, bare_version, find, install, installed_by, update_to, version};
use crate::hello::older;

/// The oldest core with `hc update --version`.
const UPDATE_VERSION_FLAG: &str = "0.1.5";

/// `core/latest.json`: the newest release and its API generation.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Release {
    pub version: String,
    #[serde(default)]
    pub generation: Option<u64>,
}

/// The newest core release at `releases`.
pub async fn latest(runner: &ProcessRunner, releases: &str) -> Result<Release, String> {
    let url = format!("{}/core/latest.json", releases.trim_end_matches('/'));
    let output = fetch_text(
        runner,
        &url,
        &curl_transport_args(&url),
        64 * 1024,
        Duration::from_secs(30),
    )
    .await
    .map_err(|error| format!("core/latest.json: {error}"))?;
    if !output.success() {
        return Err(format!(
            "core/latest.json: {}",
            failure_text(&output, "curl failed", 300)
        ));
    }
    serde_json::from_str(&output.stdout_text())
        .map_err(|error| format!("core/latest.json: {error}"))
}

/// What to do with the core found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Plan {
    /// Recent enough.
    Ready,
    /// `hc update`, to at least this version (None: a core too old for
    /// `--version`, which takes its own generation's latest).
    Update { at_least: Option<String> },
    /// Too old, and a package manager owns it: its owner updates it.
    Owned { by: String },
}

/// The plan for a core at `have` (`hc X.Y.Z` or `X.Y.Z`) that `owner`
/// installed, against the oldest version Roamgate works with.
pub fn plan(have: &str, owner: Option<&str>, min: &str) -> Plan {
    if !older(have, min) {
        return Plan::Ready;
    }
    if let Some(by) = owner {
        return Plan::Owned { by: by.to_owned() };
    }
    Plan::Update {
        at_least: (!older(have, UPDATE_VERSION_FLAG)).then(|| min.to_owned()),
    }
}

/// The version to bring a core to after Roamgate itself updated: the
/// latest release when it is of Roamgate's generation and newer, else the
/// minimum. None: a core too old for `--version`.
pub fn after_update_target(
    have: &str,
    latest: Option<&Release>,
    generation: u64,
    min: &str,
) -> Option<String> {
    if older(have, UPDATE_VERSION_FLAG) {
        return None;
    }
    Some(match latest {
        Some(latest) if latest.generation == Some(generation) && older(have, &latest.version) => {
            latest.version.clone()
        }
        _ => min.to_owned(),
    })
}

/// How the owner of a core updates it.
pub fn owner_hint(by: &str) -> String {
    match by {
        "homebrew" => "brew upgrade herdr-core".into(),
        "mise" => "mise upgrade herdr-core".into(),
        "nix" => "update herdr-core in your Nix profile".into(),
        other => format!("update herdr-core with the {other}"),
    }
}

/// The core Roamgate runs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Core {
    pub bin: PathBuf,
    /// `X.Y.Z`.
    pub version: String,
    pub installed_by: Option<String>,
    /// Roamgate installed it now.
    pub installed: bool,
    /// Roamgate updated it now, from this version.
    pub updated_from: Option<String>,
}

/// Finds the core, installs the official release when there is none, and
/// brings a replaceable core to at least `min`. Err: why there is no core
/// Roamgate can run, with what to do.
pub async fn ensure(
    runner: &ProcessRunner,
    places: &Places,
    installer: &Install,
    min: &str,
) -> Result<Core, String> {
    let (bin, installed) = match find(runner, places).await {
        Some(bin) => (bin, false),
        None => (install(runner, installer).await?, true),
    };
    let have = running_version(runner, &bin).await?;
    let owner = installed_by(&bin).map(str::to_owned);
    let core = |version: String, updated_from| Core {
        bin: bin.clone(),
        version,
        installed_by: owner.clone(),
        installed,
        updated_from,
    };
    match plan(&have, owner.as_deref(), min) {
        Plan::Ready => Ok(core(have, None)),
        Plan::Owned { by } => Err(format!(
            "herdr-core {have} at {} is older than {min} and belongs to the {by}: {}",
            bin.display(),
            owner_hint(&by)
        )),
        Plan::Update { at_least } => {
            update_to(runner, &bin, at_least.as_deref()).await?;
            let now = running_version(runner, &bin).await?;
            if older(&now, min) {
                return Err(format!(
                    "herdr-core is {now} after its update, older than {min}"
                ));
            }
            Ok(core(now, Some(have)))
        }
    }
}

async fn running_version(runner: &ProcessRunner, bin: &Path) -> Result<String, String> {
    version(runner, bin)
        .await
        .map(|line| bare_version(&line).to_owned())
        .ok_or_else(|| format!("{} doesn't run", bin.display()))
}

#[cfg(all(test, unix))]
mod tests;
