use super::*;

fn strings(items: &[&str]) -> Vec<String> {
    items.iter().map(|item| (*item).to_owned()).collect()
}

fn state(load: &str, active: &str) -> UnitState {
    UnitState {
        load: load.into(),
        active: active.into(),
    }
}

#[test]
fn the_unit_is_the_wrappers_user_unit() {
    let wrapper = strings(&[
        "systemd-run",
        "--user",
        "--unit=roamgate-voice",
        "--pipe",
        "--",
    ]);
    assert_eq!(
        user_unit(&wrapper).as_deref(),
        Some("roamgate-voice.service")
    );
    let wrapper = strings(&[
        "/usr/bin/systemd-run",
        "--user",
        "-u",
        "voice.service",
        "--",
    ]);
    assert_eq!(user_unit(&wrapper).as_deref(), Some("voice.service"));
    let wrapper = strings(&["systemd-run", "--unit", "voice", "--user"]);
    assert_eq!(user_unit(&wrapper).as_deref(), Some("voice.service"));
}

#[test]
fn no_unit_is_cleared_for_other_wrappers() {
    // A system unit, a scope, no name, a name past `--`, another program.
    for wrapper in [
        &["systemd-run", "--unit=roamgate-voice", "--"][..],
        &[
            "systemd-run",
            "--user",
            "--scope",
            "--unit=roamgate-voice",
            "--",
        ],
        &["systemd-run", "--user", "--pipe", "--"],
        &["systemd-run", "--user", "--", "--unit=roamgate-voice"],
        &["/bin/sh", "--user", "--unit=roamgate-voice"],
        &[],
    ] {
        assert_eq!(user_unit(&strings(wrapper)), None, "{wrapper:?}");
    }
}

#[test]
fn show_lines_are_read() {
    assert_eq!(
        parse_show("LoadState=loaded\nActiveState=active\n"),
        state("loaded", "active")
    );
    assert_eq!(parse_show(""), UnitState::default());
}

#[test]
fn a_running_unit_is_stopped_unless_a_call_is_up() {
    for active in ["active", "activating", "deactivating", "reloading"] {
        assert_eq!(decide(&state("loaded", active), false), Takeover::Stop);
        assert_eq!(
            decide(&state("loaded", active), true),
            Takeover::KeepForCall
        );
    }
}

#[test]
fn a_failed_unit_is_cleared_even_in_a_call() {
    // reset-failed stops nothing.
    for call_up in [false, true] {
        assert_eq!(
            decide(&state("loaded", "failed"), call_up),
            Takeover::ResetFailed
        );
        assert_eq!(
            decide(&state("loaded", "inactive"), call_up),
            Takeover::ResetFailed
        );
    }
}

#[test]
fn no_unit_leaves_nothing_to_do() {
    for call_up in [false, true] {
        assert_eq!(
            decide(&state("not-found", "inactive"), call_up),
            Takeover::Nothing
        );
        assert_eq!(decide(&UnitState::default(), call_up), Takeover::Nothing);
    }
}

#[cfg(unix)]
mod with_systemctl {
    use std::path::{Path, PathBuf};
    use std::sync::{Arc, Mutex};

    use super::*;

    /// A systemd-run path whose systemctl beside it says `active` and
    /// writes each call in `calls`.
    fn fake(dir: &Path, active: &str) -> (Vec<String>, PathBuf) {
        use std::os::unix::fs::PermissionsExt;
        let calls = dir.join("calls");
        let systemctl = dir.join("systemctl");
        std::fs::write(
            &systemctl,
            format!(
                "#!/bin/sh\necho \"$*\" >> '{}'\n[ \"$2\" = show ] && printf 'LoadState=loaded\\nActiveState={active}\\n'\nexit 0\n",
                calls.display()
            ),
        )
        .unwrap();
        std::fs::set_permissions(&systemctl, std::fs::Permissions::from_mode(0o755)).unwrap();
        let wrapper = vec![
            dir.join("systemd-run").to_string_lossy().into_owned(),
            "--user".into(),
            "--unit=roamgate-voice".into(),
            "--".into(),
        ];
        (wrapper, calls)
    }

    fn sink() -> (crate::helper::ErrorSink, Arc<Mutex<Vec<String>>>) {
        let lines = Arc::new(Mutex::new(Vec::new()));
        let kept = lines.clone();
        (
            Arc::new(move |line: &str| kept.lock().unwrap().push(line.to_owned())),
            lines,
        )
    }

    fn calls(path: &Path) -> Vec<String> {
        std::fs::read_to_string(path)
            .unwrap_or_default()
            .lines()
            .map(str::to_owned)
            .collect()
    }

    #[test]
    fn an_earlier_servers_unit_is_stopped_and_cleared() {
        let dir = tempfile::tempdir().unwrap();
        let (wrapper, recorded) = fake(dir.path(), "active");
        let (errors, lines) = sink();
        let call_file = dir.path().join("voice-call.json");
        assert_eq!(
            clear_orphan_unit(&wrapper, &call_file, &errors),
            Takeover::Stop
        );
        assert_eq!(
            calls(&recorded),
            [
                "--user show -p LoadState -p ActiveState roamgate-voice.service",
                "--user stop roamgate-voice.service",
                "--user reset-failed roamgate-voice.service",
            ]
        );
        assert_eq!(
            *lines.lock().unwrap(),
            ["[voice] roamgate-voice.service is active for a server that is gone: stopping it"]
        );
    }

    #[test]
    fn the_unit_is_left_alone_while_a_call_is_up() {
        let dir = tempfile::tempdir().unwrap();
        let (wrapper, recorded) = fake(dir.path(), "active");
        let (errors, _lines) = sink();
        let call_file = dir.path().join("voice-call.json");
        std::fs::write(&call_file, r#"{"pid":1,"since":0}"#).unwrap();
        assert_eq!(
            clear_orphan_unit(&wrapper, &call_file, &errors),
            Takeover::KeepForCall
        );
        assert_eq!(
            calls(&recorded),
            ["--user show -p LoadState -p ActiveState roamgate-voice.service"]
        );
    }
}
