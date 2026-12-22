use std::ffi::OsString;
use std::path::{Path, PathBuf};

use roamgate_exec::process::ProcessRunner;

use super::*;
#[cfg(unix)]
use crate::testing::{fake_core, script};

fn places(home: &Path) -> Places {
    Places {
        home: home.to_path_buf(),
        // Nowhere real: the tests never find the machine's own core.
        shell: Some("/nonexistent-shell".into()),
        ..Places::default()
    }
}

#[cfg(unix)]
#[tokio::test]
async fn reads_the_version_of_a_core_and_refuses_another_hc() {
    let dir = tempfile::tempdir().unwrap();
    let runner = ProcessRunner::system();
    let core = fake_core(&dir.path().join("core/hc"), "0.1.23");
    assert_eq!(version(&runner, &core).await.as_deref(), Some("hc 0.1.23"));
    let other = dir.path().join("wm/hc");
    script(&other, "echo 'herbstclient 0.9.5'");
    assert_eq!(version(&runner, &other).await, None);
    script(&dir.path().join("broken/hc"), "echo 'hc 1.0.0'; exit 1");
    assert_eq!(version(&runner, &dir.path().join("broken/hc")).await, None);
    assert_eq!(version(&runner, &dir.path().join("missing")).await, None);
}

#[cfg(unix)]
#[tokio::test]
async fn finds_the_configured_core_first_then_the_test_dirs_in_order() {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path().join("home");
    let runner = ProcessRunner::system();
    let configured = fake_core(&home.join("bin/my-hc"), "0.1.30");
    let first = dir.path().join("a");
    let second = fake_core(&dir.path().join("b/hc"), "0.1.23");
    // An unrelated hc in the first folder is passed over.
    script(&first.join("hc"), "echo herbstclient");
    let mut lookup = places(&home);
    lookup.core_dirs = Some(std::env::join_paths([&first, &dir.path().join("b")]).unwrap());
    assert_eq!(find(&runner, &lookup).await, Some(second.clone()));
    lookup.configured = Some("~/bin/my-hc".into());
    assert_eq!(find(&runner, &lookup).await, Some(configured));
    // A configured path that is no core falls back to the others.
    lookup.configured = Some("~/bin/none".into());
    assert_eq!(find(&runner, &lookup).await, Some(second));
    // herdr-core is taken before hc in one folder.
    let both = fake_core(&first.join("herdr-core"), "0.1.24");
    assert_eq!(find(&runner, &lookup).await, Some(both));
}

#[cfg(unix)]
#[tokio::test]
async fn finds_a_core_on_path_then_on_the_login_shell_s_path() {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path().join("home");
    let runner = ProcessRunner::system();
    let mut lookup = places(&home);
    assert_eq!(find(&runner, &lookup).await, None);
    let login_dir = dir.path().join("login-bin");
    let core = fake_core(&login_dir.join("herdr-core"), "0.1.23");
    let shell = dir.path().join("shell");
    script(
        &shell,
        &format!(
            "echo 'Welcome'; printf 'herdr-path[%s]herdr-path' '/nowhere:{}'",
            login_dir.display()
        ),
    );
    lookup.shell = Some(shell.display().to_string());
    assert_eq!(find(&runner, &lookup).await, Some(core.clone()));
    let on_path = fake_core(&dir.path().join("path-bin/hc"), "0.1.23");
    lookup.path = OsString::from(dir.path().join("path-bin"));
    assert_eq!(find(&runner, &lookup).await, Some(on_path));
    // The usual places: ~/.local/bin.
    lookup.path = OsString::new();
    lookup.shell = Some("/nonexistent-shell".into());
    let usual = fake_core(&home.join(".local/bin/herdr-core"), "0.1.23");
    assert_eq!(find(&runner, &lookup).await, Some(usual));
}

#[cfg(unix)]
#[test]
fn puts_the_core_s_folder_before_any_other_hc() {
    let dir = tempfile::tempdir().unwrap();
    let core_dir = dir.path().join("core");
    let core = fake_core(&core_dir.join("herdr-core"), "0.1.23");
    let other = dir.path().join("other");
    script(&other.join("hc"), "echo herbstclient");
    let plain = dir.path().join("plain");
    std::fs::create_dir_all(&plain).unwrap();
    let names = vec!["hc".to_owned()];
    let path = std::env::join_paths([&plain, &other]).unwrap();
    assert_eq!(
        path_for_core(&path, &core, &names),
        Some(std::env::join_paths([&plain, &core_dir, &other]).unwrap())
    );
    // Already first among the folders with an hc: nothing to change.
    let path = std::env::join_paths([&plain, &core_dir, &other]).unwrap();
    std::os::unix::fs::symlink(&core, core_dir.join("hc")).unwrap();
    assert_eq!(path_for_core(&path, &core, &names), None);
    // A folder whose hc is a link to the core counts as the core's.
    let linked = dir.path().join("linked");
    std::fs::create_dir_all(&linked).unwrap();
    std::os::unix::fs::symlink(&core, linked.join("hc")).unwrap();
    let path = std::env::join_paths([&linked, &other]).unwrap();
    assert_eq!(path_for_core(&path, &core, &names), None);
    // A relative entry may hold another hc: the core goes before it.
    let path = std::env::join_paths([&plain, Path::new("."), &other]).unwrap();
    assert_eq!(
        path_for_core(&path, &core, &names),
        Some(std::env::join_paths([&plain, &core_dir, Path::new("."), &other]).unwrap())
    );
    // An empty PATH gets the core's folder alone.
    assert_eq!(
        path_for_core(OsStr::new(""), &core, &names),
        Some(core_dir.clone().into_os_string())
    );
}

#[cfg(unix)]
#[test]
fn a_core_in_a_package_manager_s_place_or_a_read_only_folder_is_owned() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let brew = fake_core(
        &dir.path().join("Cellar/herdr-core/0.2.0/bin/herdr-core"),
        "0.2.0",
    );
    assert_eq!(installed_by(&brew), Some("homebrew"));
    // A link from a plain folder to the Cellar is still Homebrew's.
    let link = dir.path().join("bin/herdr-core");
    std::fs::create_dir_all(link.parent().unwrap()).unwrap();
    std::os::unix::fs::symlink(&brew, &link).unwrap();
    assert_eq!(installed_by(&link), Some("homebrew"));
    let plain = fake_core(&dir.path().join("plain/herdr-core"), "0.1.23");
    assert_eq!(installed_by(&plain), None);
    let locked = dir.path().join("plain");
    std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o555)).unwrap();
    // root writes anywhere: only an ordinary user sees the folder locked.
    if rustix::process::geteuid().as_raw() != 0 {
        assert_eq!(installed_by(&plain), Some("system package manager"));
    }
    std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o755)).unwrap();
}

#[test]
fn the_installer_is_the_core_s_own_script() {
    let install = Install {
        home: PathBuf::from("/home/me"),
        releases: "https://releases.example/".into(),
        install_dir: None,
        local_app_data: None,
    };
    if cfg!(windows) {
        assert_eq!(
            install.argv(),
            [
                "powershell.exe",
                "-NoProfile",
                "-Command",
                "irm https://releases.example/core/install.ps1 | iex"
            ]
        );
    } else {
        assert_eq!(
            install.argv(),
            [
                "sh",
                "-c",
                "curl -fsSL https://releases.example/core/install.sh | sh"
            ]
        );
        assert_eq!(install.dir(), PathBuf::from("/home/me/.local/bin"));
    }
}

#[cfg(unix)]
#[tokio::test]
async fn installs_with_the_release_s_installer_into_the_install_dir() {
    let dir = tempfile::tempdir().unwrap();
    let releases = dir.path().join("releases");
    let fake = fake_core(&dir.path().join("source/herdr-core"), "0.1.23");
    std::fs::create_dir_all(releases.join("core")).unwrap();
    // The installer honours HC_INSTALL_DIR, as the real one does.
    std::fs::write(
        releases.join("core/install.sh"),
        format!(
            "mkdir -p \"$HC_INSTALL_DIR\" && cp '{0}' '{0}.version' \"$HC_INSTALL_DIR\"/\n",
            fake.display()
        ),
    )
    .unwrap();
    let target = dir.path().join("home/.local/bin");
    let install_with = Install {
        home: dir.path().join("home"),
        releases: format!("file://{}", releases.display()),
        install_dir: Some(target.clone()),
        local_app_data: None,
    };
    let runner = ProcessRunner::system();
    assert_eq!(
        install(&runner, &install_with).await,
        Ok(target.join("herdr-core"))
    );
    std::fs::write(
        releases.join("core/install.sh"),
        "echo 'no release for this machine' >&2; exit 1\n",
    )
    .unwrap();
    assert_eq!(
        install(&runner, &install_with).await,
        Err("no release for this machine".into())
    );
}

#[cfg(unix)]
#[tokio::test]
async fn updates_to_at_least_a_version_and_reports_the_core_s_error() {
    let dir = tempfile::tempdir().unwrap();
    let runner = ProcessRunner::system();
    let core = fake_core(&dir.path().join("herdr-core"), "0.1.18");
    assert_eq!(
        update_to(&runner, &core, Some("0.1.23")).await,
        Ok("hc 0.1.23".into())
    );
    assert_eq!(version(&runner, &core).await.as_deref(), Some("hc 0.1.23"));
    std::fs::write(
        format!("{}.fail", core.display()),
        r#"{"error":{"message":"belongs to Homebrew","hint":"brew upgrade herdr-core"}}"#,
    )
    .unwrap();
    assert_eq!(
        update_to(&runner, &core, None).await,
        Err("belongs to Homebrew (brew upgrade herdr-core)".into())
    );
}
