use super::*;

fn home() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    std::fs::create_dir_all(root.join("day")).unwrap();
    std::fs::create_dir_all(root.join(".claude")).unwrap();
    std::fs::write(root.join("day/2026-12-16.json"), r#"{"calendar": []}"#).unwrap();
    std::fs::write(root.join("draft.md"), "# A draft").unwrap();
    std::fs::create_dir_all(root.join("proactive")).unwrap();
    std::fs::write(root.join("proactive/seen.md"), "- seen").unwrap();
    std::fs::write(root.join(".secret"), "no").unwrap();
    std::fs::write(root.join(".claude/settings.json"), "{}").unwrap();
    std::fs::write(root.join("blob.bin"), [0xff, 0xfe, 0x00]).unwrap();
    dir
}

#[test]
fn the_homes_files_are_listed_but_not_the_hidden_ones_nor_its_notes() {
    let dir = home();
    let mut paths: Vec<String> = list(dir.path()).into_iter().map(|o| o.path).collect();
    paths.sort();
    assert_eq!(paths, vec!["blob.bin", "day/2026-12-16.json", "draft.md"]);
    assert_eq!(list(&dir.path().join("none")), vec![]);
}

#[test]
fn a_file_is_read_only_inside_the_home_and_as_text() {
    let dir = home();
    let root = dir.path();
    assert_eq!(read(root, "draft.md").as_deref(), Ok("# A draft"));
    assert_eq!(
        read(root, "day/2026-12-16.json").as_deref(),
        Ok(r#"{"calendar": []}"#)
    );
    for bad in [
        "../x",
        "/etc/passwd",
        ".secret",
        ".claude/settings.json",
        "day/../draft.md",
        "",
    ] {
        assert_eq!(read(root, bad), Err(Refused::BadPath), "{bad}");
    }
    assert_eq!(read(root, "nope.md"), Err(Refused::Missing));
    assert_eq!(read(root, "day"), Err(Refused::Missing));
    assert_eq!(read(root, "blob.bin"), Err(Refused::NotText));
    std::fs::write(
        root.join("big.txt"),
        vec![b'a'; MAX_READ_BYTES as usize + 1],
    )
    .unwrap();
    assert_eq!(read(root, "big.txt"), Err(Refused::TooLarge));
}

#[cfg(unix)]
#[test]
fn a_link_is_neither_listed_nor_read() {
    let dir = home();
    let root = dir.path();
    let outside = tempfile::tempdir().unwrap();
    std::fs::write(outside.path().join("private.txt"), "secret").unwrap();
    std::os::unix::fs::symlink(outside.path().join("private.txt"), root.join("link.txt")).unwrap();
    std::os::unix::fs::symlink(outside.path(), root.join("out")).unwrap();
    let paths: Vec<String> = list(root).into_iter().map(|o| o.path).collect();
    assert!(
        !paths
            .iter()
            .any(|p| p.starts_with("link") || p.starts_with("out"))
    );
    assert_eq!(read(root, "link.txt"), Err(Refused::Missing));
    assert_eq!(read(root, "out/private.txt"), Err(Refused::Missing));
}
