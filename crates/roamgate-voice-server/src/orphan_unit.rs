//! A helper unit an earlier server left. A `systemd-run --user
//! --unit=NAME` wrapper names a transient unit, and systemd refuses to
//! start a second one of that name ("Unit NAME.service was already loaded
//! or has a fragment file"). A server that restarts, or that runs again in
//! another container, leaves its helper's unit behind, and every spawn
//! then fails. The helper speaks on its unit's pipe to the server that
//! started it, so no other server can use it: before spawning one, the
//! server stops a running unit of that name and clears a failed one. It
//! leaves the unit alone while a call is up (`voice-call.json` exists),
//! as stopping it would cut the call.

use std::path::Path;

/// What is done with a unit of the helper's name before spawning.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Takeover {
    /// None is loaded: spawn.
    Nothing,
    /// It is failed or inactive and still loaded: `reset-failed` unloads
    /// it.
    ResetFailed,
    /// It runs, for a server that is gone: stop it, then `reset-failed`.
    Stop,
    /// It runs and a call is up: leave it.
    KeepForCall,
}

/// The unit's states, as `systemctl show -p LoadState -p ActiveState`
/// says them.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct UnitState {
    pub load: String,
    pub active: String,
}

/// Reads `systemctl show`'s `Key=value` lines.
pub fn parse_show(text: &str) -> UnitState {
    let mut state = UnitState::default();
    for line in text.lines() {
        match line.split_once('=') {
            Some(("LoadState", value)) => state.load = value.trim().to_owned(),
            Some(("ActiveState", value)) => state.active = value.trim().to_owned(),
            _ => {}
        }
    }
    state
}

/// What to do with the unit in `state`, a call up or not.
pub fn decide(state: &UnitState, call_up: bool) -> Takeover {
    match state.active.as_str() {
        "" | "inactive" if state.load.is_empty() || state.load == "not-found" => Takeover::Nothing,
        "" | "inactive" | "failed" => Takeover::ResetFailed,
        _ if call_up => Takeover::KeepForCall,
        _ => Takeover::Stop,
    }
}

/// The user unit a `systemd-run --user` wrapper starts the helper in
/// (`--unit=NAME`, `--unit NAME`, `-u NAME`), `.service` added to a bare
/// name; none for a wrapper of another program, a system unit, a scope
/// (it runs in the server's own process) or a wrapper naming no unit.
pub fn user_unit(wrapper: &[String]) -> Option<String> {
    if !crate::config::is_systemd_run(wrapper) {
        return None;
    }
    let options: Vec<&str> = wrapper[1..]
        .iter()
        .map(String::as_str)
        .take_while(|arg| *arg != "--")
        .collect();
    if !options.contains(&"--user") || options.contains(&"--scope") {
        return None;
    }
    let mut name = None;
    let mut args = options.iter();
    while let Some(arg) = args.next() {
        if let Some(value) = arg.strip_prefix("--unit=") {
            name = Some(value.to_owned());
        } else if *arg == "--unit" || *arg == "-u" {
            name = args.next().map(|value| (*value).to_owned());
        }
    }
    let name = name.filter(|name| !name.is_empty())?;
    Some(if name.contains('.') {
        name
    } else {
        format!("{name}.service")
    })
}

/// systemctl beside the wrapper's systemd-run when it is a path, else the
/// one on PATH.
pub fn systemctl_for(wrapper: &str) -> String {
    Path::new(wrapper)
        .parent()
        .filter(|dir| !dir.as_os_str().is_empty())
        .map(|dir| dir.join("systemctl"))
        .filter(|path| path.exists())
        .map(|path| path.to_string_lossy().into_owned())
        .unwrap_or_else(|| "systemctl".into())
}

#[cfg(unix)]
mod run {
    use std::process::{Command, Stdio};
    use std::time::{Duration, Instant};

    /// How long a stop is waited for before the unit is killed.
    const STOP_WAIT: Duration = Duration::from_secs(10);

    fn systemctl(program: &str, args: &[&str]) -> Command {
        let mut command = Command::new(program);
        command
            .arg("--user")
            .args(args)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        command
    }

    pub fn show(program: &str, unit: &str) -> Option<String> {
        let output = systemctl(
            program,
            &["show", "-p", "LoadState", "-p", "ActiveState", unit],
        )
        .stdout(Stdio::piped())
        .output()
        .ok()?;
        output
            .status
            .success()
            .then(|| String::from_utf8_lossy(&output.stdout).into_owned())
    }

    pub fn reset_failed(program: &str, unit: &str) {
        let _ = systemctl(program, &["reset-failed", unit]).status();
    }

    /// Stops the unit, killing it if the stop takes longer than
    /// STOP_WAIT; whether it stopped in time.
    pub fn stop(program: &str, unit: &str) -> bool {
        let Ok(mut child) = systemctl(program, &["stop", unit]).spawn() else {
            return false;
        };
        let deadline = Instant::now() + STOP_WAIT;
        loop {
            match child.try_wait() {
                Ok(Some(status)) => return status.success(),
                Ok(None) if Instant::now() < deadline => {
                    std::thread::sleep(Duration::from_millis(50));
                }
                _ => break,
            }
        }
        let _ = child.kill();
        let _ = child.wait();
        let _ = systemctl(program, &["kill", "--signal=SIGKILL", unit]).status();
        false
    }
}

/// Clears the unit an earlier server's helper left, before this server
/// spawns its own; `call_file` is `voice-call.json`. Returns what was
/// done.
#[cfg(unix)]
pub fn clear_orphan_unit(
    wrapper: &[String],
    call_file: &Path,
    errors: &crate::helper::ErrorSink,
) -> Takeover {
    let Some(unit) = user_unit(wrapper) else {
        return Takeover::Nothing;
    };
    let program = systemctl_for(&wrapper[0]);
    let Some(shown) = run::show(&program, &unit) else {
        return Takeover::Nothing;
    };
    let state = parse_show(&shown);
    let takeover = decide(&state, call_file.exists());
    match takeover {
        Takeover::Nothing => {}
        Takeover::ResetFailed => {
            errors(&format!(
                "[voice] {unit} is {} from an earlier helper: clearing it",
                state.active
            ));
            run::reset_failed(&program, &unit);
        }
        Takeover::Stop => {
            errors(&format!(
                "[voice] {unit} is {} for a server that is gone: stopping it",
                state.active
            ));
            if !run::stop(&program, &unit) {
                errors(&format!("[voice] {unit} did not stop in time: killed it"));
            }
            run::reset_failed(&program, &unit);
        }
        Takeover::KeepForCall => {
            errors(&format!(
                "[voice] {unit} is {} and a call is up ({}): left alone",
                state.active,
                call_file.display()
            ));
        }
    }
    takeover
}

#[cfg(not(unix))]
pub fn clear_orphan_unit(
    _wrapper: &[String],
    _call_file: &Path,
    _errors: &crate::helper::ErrorSink,
) -> Takeover {
    Takeover::Nothing
}

#[cfg(test)]
mod tests;
