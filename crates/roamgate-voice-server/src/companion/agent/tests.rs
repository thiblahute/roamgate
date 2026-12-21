use std::fs;

use serde_json::json;

use super::*;

struct Setup {
    _dirs: tempfile::TempDir,
    config: CompanionAgentConfig,
    home: PathBuf,
    repo: PathBuf,
    elsewhere: PathBuf,
}

/// A home, a scratch folder, a repository and a plain folder elsewhere.
fn setup() -> Setup {
    let dirs = tempfile::tempdir().unwrap();
    let root = dirs.path().canonicalize().unwrap();
    // A file tool gets `D:\...`, not the `\\?\` form canonicalize gives
    // on Windows (whose `?` would read as a glob).
    #[cfg(windows)]
    let root = PathBuf::from(
        root.to_string_lossy()
            .strip_prefix(r"\\?\")
            .map(str::to_owned)
            .unwrap_or_else(|| root.to_string_lossy().into_owned()),
    );
    let data = root.join("data");
    let repo = root.join("repo");
    let elsewhere = root.join("elsewhere");
    let scratch = root.join("scratch");
    for dir in [&data, &repo.join(".git"), &elsewhere, &scratch] {
        fs::create_dir_all(dir).unwrap();
    }
    let mut config = CompanionAgentConfig::defaults(&data);
    config.scratch = vec![scratch];
    fs::create_dir_all(&config.home).unwrap();
    let home = config.home.clone();
    Setup {
        _dirs: dirs,
        config,
        home,
        repo,
        elsewhere,
    }
}

fn bash(setup: &Setup, command: &str) -> Verdict {
    classify("Bash", &json!({ "command": command }), &setup.config)
}

fn is_allow(verdict: &Verdict) -> bool {
    *verdict == Verdict::Allow
}

fn asks(verdict: &Verdict, words: &str) -> bool {
    matches!(verdict, Verdict::Ask(line) if line.contains(words))
}

fn never(verdict: &Verdict) -> bool {
    matches!(verdict, Verdict::Never(_))
}

#[test]
fn reading_anything_is_allowed() {
    let s = setup();
    for tool in [
        "Read",
        "Glob",
        "Grep",
        "WebSearch",
        "WebFetch",
        "Task",
        "Agent",
        "TodoWrite",
        "ToolSearch",
    ] {
        assert!(
            is_allow(&classify(
                tool,
                &json!({"file_path": "/etc/passwd"}),
                &s.config
            )),
            "{tool}"
        );
    }
    let repo = s.repo.to_string_lossy().to_string();
    for command in [
        "ls -la /etc",
        "cat /etc/os-release | head -3",
        &format!("cd {repo} && git log --oneline -5 && git status"),
        &format!("git -C {repo} diff HEAD~1"),
        &format!("cd {repo} && grep -rn foo . | wc -l"),
        "gh pr list --repo a/b",
        "glab mr view 12",
        "curl -s https://example.org",
        "systemctl status roamgate",
        "dnf search ripgrep",
        "journalctl --user -n 50",
    ] {
        assert!(
            is_allow(&bash(&s, command)),
            "{command}: {:?}",
            bash(&s, command)
        );
    }
}

#[test]
fn local_work_in_its_home_and_scratch_is_allowed() {
    let s = setup();
    let home = s.home.to_string_lossy().to_string();
    let copy = format!("cp /etc/hosts {home}/hosts.copy");
    for command in [
        "echo hello > notes.md",
        "mkdir -p trips/2027 && touch trips/2027/plan.md",
        "rm -rf build tmp/*",
        "python3 -c 'print(1)' >> log.txt 2>&1",
        "git init notes && cd notes && git add -A && git commit -m 'First notes'",
        "git clone https://example.org/a/b.git",
        "curl -sL https://example.org/file.pdf -o file.pdf",
        "tar xzf archive.tgz",
        "sed -i 's/a/b/' plan.md",
        "sleep 30 & kill %1",
        // A Windows path is no shell word: its `\` are escapes in a command.
        if cfg!(unix) {
            &copy
        } else {
            "echo hello > notes.md"
        },
    ] {
        assert!(
            is_allow(&bash(&s, command)),
            "{command}: {:?}",
            bash(&s, command)
        );
    }
    let scratch = s.config.scratch[0].join("x.txt");
    assert!(is_allow(&classify(
        "Write",
        &json!({"file_path": scratch}),
        &s.config
    )));
    assert!(is_allow(&classify(
        "Edit",
        &json!({"file_path": "notes/plan.md"}),
        &s.config
    )));
    assert!(is_allow(&classify(
        "Write",
        &json!({"file_path": s.home.join("a/b.md")}),
        &s.config
    )));
}

#[test]
fn public_actions_and_sends_ask() {
    let s = setup();
    for (command, words) in [
        ("git push origin main", "Push to a remote"),
        ("cd sub && git push", "Push to a remote"),
        ("gh pr create --title x --body y", "Act on GitHub as you"),
        ("gh issue comment 3 --body hi", "Act on GitHub as you"),
        ("gh pr close 9", "Act on GitHub as you"),
        ("glab mr create --title x", "Act on GitLab as you"),
        ("glab mr note 4 -m hi", "Act on GitLab as you"),
        (
            "glab api projects/1/merge_requests --method POST --field title=x",
            "Send to GitLab as you",
        ),
        (
            "gh api repos/a/b/issues -f title=x",
            "Send to GitHub as you",
        ),
        (
            "curl -X POST https://hooks.example.org -d '{}'",
            "Send data to a website",
        ),
        (
            "curl --json '{\"a\":1}' https://api.example.org",
            "Send data to a website",
        ),
        (
            "echo hi | mail -s subject someone@example.org",
            "Send a mail",
        ),
        ("matrix-commander -m hello", "Send a message"),
    ] {
        let verdict = bash(&s, command);
        assert!(asks(&verdict, words), "{command}: {verdict:?}");
    }
}

#[test]
fn ci_pipelines_stay_allowed() {
    let s = setup();
    for command in [
        "glab ci retry 12",
        "gh run rerun 34",
        "gh workflow run build.yml",
        "glab ci run",
    ] {
        assert!(is_allow(&bash(&s, command)), "{command}");
    }
}

#[test]
fn files_outside_its_home_ask() {
    let s = setup();
    let elsewhere = s.elsewhere.join("old.txt").to_string_lossy().to_string();
    let mut commands = vec!["rm -rf ~/Documents/old".to_owned(), "rm $TARGET".to_owned()];
    // A Windows path is no shell word: its `\` are escapes in a command.
    if cfg!(unix) {
        commands.extend([
            format!("rm {elsewhere}"),
            format!("mv {elsewhere} {elsewhere}.bak"),
            format!("echo x > {elsewhere}"),
            format!("cp notes.md {elsewhere}"),
        ]);
    }
    for command in commands {
        let verdict = bash(&s, &command);
        assert!(matches!(verdict, Verdict::Ask(_)), "{command}: {verdict:?}");
    }
    let verdict = classify("Write", &json!({"file_path": elsewhere}), &s.config);
    assert!(asks(&verdict, "outside its home"), "{verdict:?}");
    // A link out of the home is where the write lands.
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(&s.elsewhere, s.home.join("out")).unwrap();
        assert!(asks(&bash(&s, "echo x > out/file"), "outside its home"));
    }
    assert!(asks(&bash(&s, "rm ../../elsewhere/x"), "outside its home"));
}

#[test]
fn changes_in_other_repositories_ask() {
    let s = setup();
    let repo = s.repo.to_string_lossy().to_string();
    let file = s.repo.join("src/lib.rs");
    assert!(asks(
        &classify("Edit", &json!({"file_path": file}), &s.config),
        "in the repository"
    ));
    // A Windows path is no shell word: its `\` are escapes in a command.
    if !cfg!(unix) {
        return;
    }
    for command in [
        format!("cd {repo} && git commit -am fix"),
        format!("git -C {repo} checkout -b topic"),
        format!("cd {repo} && make"),
        format!("cd {repo} && git branch -D old"),
        format!("cd {repo} && cargo build"),
    ] {
        let verdict = bash(&s, &command);
        assert!(asks(&verdict, "repository"), "{command}: {verdict:?}");
    }
}

#[test]
fn system_changes_and_foreign_processes_ask() {
    let s = setup();
    for (command, words) in [
        ("sudo dnf install ripgrep", "Run as root"),
        ("dnf install ripgrep", "Install or change system software"),
        (
            "systemctl --user restart roamgate",
            "Change a system service",
        ),
        ("host-spawn gamemoded -s", "Run on the host system"),
        ("ssh server uptime", "another machine"),
        ("kill 1234", "Stop a process it did not start"),
        ("pkill -f roamgate", "Stop a process it did not start"),
        ("cargo install ripgrep", "Install a program"),
        ("npm install -g typescript", "Install a program"),
        (
            "gsettings set org.gnome.desktop.interface color-scheme prefer-dark",
            "system setting",
        ),
        ("reboot", "Change the system"),
    ] {
        let verdict = bash(&s, command);
        assert!(asks(&verdict, words), "{command}: {verdict:?}");
    }
}

#[test]
fn money_is_asked_by_name() {
    assert!(spends_by_name("mcp__shop__checkout_cart"));
    assert!(spends_by_name("mcp__bank__make_payment"));
    assert!(!spends_by_name("mcp__spotify__transfer"));
    assert!(!spends_by_name("mcp__claude_ai_Gmail__search_threads"));
}

#[test]
fn hard_rules_are_never_done() {
    let s = setup();
    for command in [
        "git worktree prune",
        "cd x && git worktree prune --dry-run",
        "git push --force origin main",
        "git push -f",
        "git push --force-with-lease origin topic",
        "git push origin +topic",
        "git commit -m 'Fix\n\nCo-Authored-By: Claude <noreply@anthropic.com>'",
        "gh pr create --body 'Generated with [Claude Code](https://claude.ai/code)'",
        "git commit -m \"$(cat <<'EOF'\nFix it\n\nCo-Authored-By: Claude Opus <noreply@anthropic.com>\nEOF\n)\"",
    ] {
        let verdict = bash(&s, command);
        assert!(never(&verdict), "{command}: {verdict:?}");
    }
    // Reading about attribution is fine.
    assert!(is_allow(&bash(
        &s,
        "grep -rn 'Co-Authored-By: Claude' notes"
    )));
}

#[test]
fn substitutions_and_shells_are_judged_too() {
    let s = setup();
    assert!(asks(&bash(&s, "echo $(git push origin main)"), "Push"));
    assert!(asks(&bash(&s, "bash -c 'git push'"), "Push"));
    let elsewhere = s.elsewhere.to_string_lossy().to_string();
    assert!(asks(
        &bash(&s, &format!("cd {elsewhere} && ls | xargs rm")),
        "only known when it runs"
    ));
    assert!(is_allow(&bash(&s, "ls | xargs rm")));
    assert!(asks(&bash(&s, "eval \"$CMD\""), "built when it runs"));
    // A here-document's text is not run.
    assert!(is_allow(&bash(
        &s,
        "cat > note.md <<'EOF'\nrm -rf /\ngit push\nEOF"
    )));
}

#[test]
fn settings_add_asks_and_nevers() {
    let mut s = setup();
    s.config.ask = vec!["docker *".into()];
    s.config.never = vec!["rm -rf *".into()];
    assert!(asks(&bash(&s, "docker run alpine"), "your settings ask"));
    assert!(never(&bash(&s, "rm -rf trips")));
    assert!(is_allow(&bash(&s, "rm trips/a.md")));
}

#[test]
fn reads_and_checks_its_settings() {
    let data = Path::new("/data");
    let defaults = CompanionAgentConfig::from_value(None, data);
    assert!(defaults.enabled);
    assert_eq!(defaults.home, data.join(DEFAULT_HOME_DIR));
    assert_eq!(defaults.model, DEFAULT_AGENT_MODEL);
    assert_eq!(defaults.limit_ms(), DEFAULT_AGENT_MINUTES * 60_000);
    assert!(!CompanionAgentConfig::from_value(Some(&json!(false)), data).enabled);
    let read = CompanionAgentConfig::from_value(
        Some(
            &json!({"home": "/srv/companion", "effort": "high", "minutes": 10, "ask": ["docker *"], "scratch": ["/scratch"]}),
        ),
        data,
    );
    assert_eq!(read.home, PathBuf::from("/srv/companion"));
    assert_eq!(read.effort, "high");
    assert_eq!(read.minutes, 10);
    assert_eq!(read.ask, vec!["docker *"]);
    assert_eq!(read.scratch, vec![PathBuf::from("/scratch")]);
    assert_eq!(
        check_agent_settings(&json!({"home": "/a", "ask": ["x"]})),
        None
    );
    assert_eq!(check_agent_settings(&json!(false)), None);
    for (bad, message) in [
        (json!(3), "companion_agent must be an object or false"),
        (
            json!({"home": "relative"}),
            "companion_agent.home must be an absolute path",
        ),
        (
            json!({"effort": "huge"}),
            "companion_agent.effort must be one of low, medium, high, max",
        ),
        (
            json!({"minutes": 0}),
            "companion_agent.minutes must be a number of minutes from 1 to 1440",
        ),
        (
            json!({"ask": "docker"}),
            "companion_agent.ask must be a list of strings",
        ),
        (
            json!({"scratch": ["/"]}),
            "companion_agent.scratch must list absolute folders",
        ),
        (
            json!({"allow": ["x"]}),
            "companion_agent.allow is not a setting",
        ),
    ] {
        assert_eq!(
            check_agent_settings(&bad).as_deref(),
            Some(message),
            "{bad}"
        );
    }
}

#[test]
fn the_harness_is_claude_code_unless_set_and_an_acp_one_takes_its_own_models() {
    let data = Path::new("/data");
    let old = CompanionAgentConfig::from_value(Some(&json!({"model": "sonnet"})), data);
    assert_eq!(old.harness, Harness::ClaudeCode);
    assert_eq!(
        (old.model.as_str(), old.effort.as_str()),
        ("sonnet", DEFAULT_AGENT_EFFORT)
    );
    let maki = CompanionAgentConfig::from_value(
        Some(&json!({"harness": "maki", "profile": "work"})),
        data,
    );
    assert_eq!(maki.harness, Harness::Maki);
    assert_eq!((maki.model.as_str(), maki.effort.as_str()), ("", ""));
    assert_eq!(maki.profile.as_deref(), Some("work"));
    assert_eq!(maki.to_json()["harness"], json!("maki"));
    assert_eq!(
        check_agent_settings(&json!({"harness": "agy", "model": "gemini-4-neon-high"})),
        None
    );
    assert_eq!(
        check_agent_settings(&json!({"harness": "maki", "effort": "high"})).unwrap(),
        "companion_agent.effort is Claude Code's only: maki sets its own"
    );
    assert!(check_agent_settings(&json!({"harness": "codex"})).is_some());
    assert_eq!(
        agent_settings_json(None, data)["harnesses"][1]["id"],
        json!("maki")
    );
}

#[test]
fn its_language_is_follow_unless_voice_json_fixes_one() {
    let data = Path::new("/data");
    let config = CompanionAgentConfig::from_value(Some(&json!({})), data);
    assert_eq!(config.language, CompanionLanguage::Follow);
    assert_eq!(config.to_json()["language"], json!("follow"));
    let french = CompanionAgentConfig::from_value(Some(&json!({"language": "French"})), data);
    assert_eq!(french.language, CompanionLanguage::Fixed("French".into()));
    assert_eq!(french.to_json()["language"], json!("French"));
    assert_eq!(check_agent_settings(&json!({"language": "French"})), None);
    assert_eq!(check_agent_settings(&json!({"language": "follow"})), None);
    assert!(
        check_agent_settings(&json!({"language": 2}))
            .is_some_and(|e| e.starts_with("companion_agent.language must be"))
    );
}

/// 2026-12-17's brief: Claude Code saved a long Gmail search to a file of
/// its own and told the job to read it; the read was held as outside its
/// folder, and the confirmed call, a new job, found it gone.
#[test]
fn a_saved_tool_result_of_its_own_is_read_alone() {
    let s = setup();
    let output = harness_output_dirs(&s.home);
    let slug = output.last().unwrap();
    assert_eq!(slug.parent().unwrap().file_name().unwrap(), "projects");
    let name = slug.file_name().unwrap().to_string_lossy().to_string();
    assert!(!name.contains('/') && !name.contains('.') && name.ends_with("companion-home"));
    let results = slug.join("96ef6af6").join("tool-results");
    let command = format!(
        "cd {}/; python3 -I -c \"import json;d=json.load(open('toolu_01.txt'))\nfor t in d['threads'][:15]: print(t)\"",
        results.to_string_lossy()
    );
    assert!(is_allow(&bash(&s, &command)), "{:?}", bash(&s, &command));
    // Another project's results are not its own.
    let other = slug
        .with_file_name("-var-home-someone-repo")
        .join("x")
        .join("tool-results");
    let elsewhere = format!(
        "cd {}/; python3 -I -c \"print(1)\" > out.txt",
        other.to_string_lossy()
    );
    assert!(!is_allow(&bash(&s, &elsewhere)));
}

#[test]
fn a_path_built_from_a_variable_the_line_sets_writes_where_its_values_land() {
    let s = setup();
    // The "$f.new" card of 2026-12-19: a loop over its own notes.
    assert!(is_allow(&bash(
        &s,
        "for f in proactive/*.md; do sed 's/a/b/' \"$f\" > \"$f.new\"; done"
    )));
    assert!(is_allow(&bash(
        &s,
        "f=day/2026-12-21.json; echo '{}' > \"$f.tmp\""
    )));
    let home = s.home.to_string_lossy().to_string();
    assert!(is_allow(&bash(
        &s,
        &format!("out={home}/notes; echo x > ${{out}}/a.md")
    )));
    // Values outside its folders, or a variable it did not set: asked.
    let elsewhere = s.elsewhere.to_string_lossy().to_string();
    assert!(asks(
        &bash(&s, &format!("f={elsewhere}/x; echo x > \"$f.new\"")),
        "only known when it runs"
    ));
    assert!(asks(
        &bash(&s, "echo x > \"$TARGET.new\""),
        "only known when it runs"
    ));
    assert!(asks(
        &bash(&s, "f=notes; echo x > \"$f/../../$g\""),
        "only known when it runs"
    ));
}
