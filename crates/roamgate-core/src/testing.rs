//! Fake cores for the tests (Unix: shell scripts).

use std::path::{Path, PathBuf};

/// A fake core: `--version` says `hc <version>` (its version in
/// `<bin>.version`), `update --json [--version X]` moves it to X (or 9.0.0)
/// and answers `now`, unless `<bin>.fail` holds an error to answer.
pub fn fake_core(path: &Path, version: &str) -> PathBuf {
    use std::os::unix::fs::PermissionsExt;
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(
        path,
        r#"#!/bin/sh
state="$0.version"
case "$1" in
--version) printf 'hc %s\n' "$(cat "$state")" ;;
update)
    if [ -f "$0.fail" ]; then cat "$0.fail" >&2; exit 1; fi
    want=9.0.0
    while [ $# -gt 0 ]; do
        if [ "$1" = --version ]; then want=$2; fi
        shift
    done
    printf '%s' "$want" > "$state"
    printf '{"now":"hc %s"}\n' "$want" ;;
*) exit 2 ;;
esac
"#,
    )
    .unwrap();
    std::fs::write(format!("{}.version", path.display()), version).unwrap();
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
    path.to_path_buf()
}

pub fn script(path: &Path, body: &str) {
    use std::os::unix::fs::PermissionsExt;
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, format!("#!/bin/sh\n{body}\n")).unwrap();
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
}
