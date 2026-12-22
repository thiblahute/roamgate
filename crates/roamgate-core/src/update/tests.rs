use roamgate_exec::process::ProcessRunner;

use super::*;
use crate::testing::fake_core;

fn lookup(dir: &Path) -> (Places, Install) {
    let home = dir.join("home");
    let places = Places {
        home: home.clone(),
        core_dirs: Some(dir.join("cores").into_os_string()),
        shell: Some("/nonexistent-shell".into()),
        ..Places::default()
    };
    let install = Install {
        home,
        releases: format!("file://{}", dir.join("releases").display()),
        install_dir: Some(dir.join("cores")),
        local_app_data: None,
    };
    (places, install)
}

#[tokio::test]
async fn uses_a_recent_core_as_it_is() {
    let dir = tempfile::tempdir().unwrap();
    let (places, install) = lookup(dir.path());
    let bin = fake_core(&dir.path().join("cores/herdr-core"), "0.1.30");
    let runner = ProcessRunner::system();
    assert_eq!(
        ensure(&runner, &places, &install, "0.1.23").await,
        Ok(Core {
            bin,
            version: "0.1.30".into(),
            installed_by: None,
            installed: false,
            updated_from: None,
        })
    );
}

#[tokio::test]
async fn installs_the_official_release_when_there_is_no_core() {
    let dir = tempfile::tempdir().unwrap();
    let (places, install) = lookup(dir.path());
    let source = fake_core(&dir.path().join("source/herdr-core"), "0.1.23");
    std::fs::create_dir_all(dir.path().join("releases/core")).unwrap();
    std::fs::write(
        dir.path().join("releases/core/install.sh"),
        format!(
            "mkdir -p \"$HC_INSTALL_DIR\" && cp '{0}' '{0}.version' \"$HC_INSTALL_DIR\"/\n",
            source.display()
        ),
    )
    .unwrap();
    let runner = ProcessRunner::system();
    let core = ensure(&runner, &places, &install, "0.1.23").await.unwrap();
    assert_eq!(core.bin, dir.path().join("cores/herdr-core"));
    assert!(core.installed);
    assert_eq!(core.version, "0.1.23");
}

#[tokio::test]
async fn brings_an_old_replaceable_core_to_the_minimum() {
    let dir = tempfile::tempdir().unwrap();
    let (places, install) = lookup(dir.path());
    fake_core(&dir.path().join("cores/hc"), "0.1.18");
    let runner = ProcessRunner::system();
    let core = ensure(&runner, &places, &install, "0.1.23").await.unwrap();
    assert_eq!(core.version, "0.1.23");
    assert_eq!(core.updated_from.as_deref(), Some("0.1.18"));
}

#[tokio::test]
async fn leaves_a_package_manager_s_old_core_alone_and_says_who_updates_it() {
    let dir = tempfile::tempdir().unwrap();
    let (mut places, install) = lookup(dir.path());
    let cellar = dir.path().join("Cellar/herdr-core/0.1.18/bin");
    let bin = fake_core(&cellar.join("herdr-core"), "0.1.18");
    places.core_dirs = Some(cellar.into_os_string());
    let runner = ProcessRunner::system();
    let error = ensure(&runner, &places, &install, "0.1.23")
        .await
        .unwrap_err();
    assert!(error.contains("older than 0.1.23"), "{error}");
    assert!(error.ends_with("brew upgrade herdr-core"), "{error}");
    // Untouched.
    assert_eq!(
        crate::bin::version(&runner, &bin).await.as_deref(),
        Some("hc 0.1.18")
    );
}
