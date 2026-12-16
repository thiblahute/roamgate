//! The command fakes of the parity suite, one multi-call binary: the run's
//! `bin/` directory links it under each program's name (ssh, glab, gh,
//! claude, agy, systemctl, ...), and it acts as the program its name says. It
//! can also be run as `parity-fake <program> [args...]`.
//!
//! Every call is logged and answered from the run's scripts
//! (roamgate_parity::fakes::script); the fakes with their own protocol (ssh,
//! claude, the voice helper) fall back to it when no rule answers.

use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

use roamgate_parity::fakes::script::{self, Call, Script};
use roamgate_parity::fakes::{agy, claude, codex, forge, maki, respond, ssh, voice};

fn program_name() -> (String, Vec<String>) {
    let mut args = std::env::args();
    let zero = args.next().unwrap_or_default();
    let name = Path::new(&zero)
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default();
    // Windows' PATHEXT spells it `.EXE`: a program found on PATH.
    let name = match name.len().checked_sub(4) {
        Some(at) if name.is_char_boundary(at) && name[at..].eq_ignore_ascii_case(".exe") => {
            name[..at].to_owned()
        }
        _ => name,
    };
    let rest: Vec<String> = args.collect();
    if name == "parity-fake" {
        let mut rest = rest.into_iter();
        let program = rest.next().unwrap_or_default();
        return (program, rest.collect());
    }
    let name = name.strip_prefix("fake-").unwrap_or(&name).to_owned();
    (name, rest)
}

fn read_stdin() -> String {
    let mut text = String::new();
    let _ = std::io::stdin().read_to_string(&mut text);
    text
}

/// What a program does when no rule answers.
fn fallback(program: &str, args: &[String]) -> i32 {
    match program {
        "gamemoded" => {
            println!("gamemode is inactive");
            0
        }
        "herdr" if args.first().map(String::as_str) == Some("--version") => {
            println!("herdr {}", herdr_api::HERDR_VERSION);
            0
        }
        // host-spawn runs its command on the host: here, the host is local
        // (its own options, --no-pty, are left out).
        "host-spawn" if args.iter().any(|arg| !arg.starts_with("--")) => {
            let command: Vec<&String> = args
                .iter()
                .skip_while(|arg| arg.starts_with("--"))
                .collect();
            Command::new(command[0])
                .args(&command[1..])
                .status()
                .map(|status| status.code().unwrap_or(1))
                .unwrap_or(127)
        }
        // No GUI session (`launchctl print gui/<uid>`, as over ssh): the
        // accounts work never waits on a launchd job nothing runs.
        "launchctl"
            if args.len() == 2
                && args[0] == "print"
                && args[1].strip_prefix("gui/").is_some_and(|uid| {
                    !uid.is_empty() && uid.bytes().all(|b| b.is_ascii_digit())
                }) =>
        {
            eprintln!("Bad request.\nCould not find domain for {}", args[1]);
            113
        }
        "security" => keychain(args),
        "systemctl" | "journalctl" | "launchctl" | "schtasks" | "powershell" | "pwsh"
        | "xdg-open" | "open" | "explorer" | "lsof" | "ss" | "ps" | "nvidia-smi" | "rocm-smi"
        | "system_profiler" => 0,
        _ => {
            eprintln!(
                "parity fake {program}: no scripted answer for: {}",
                args.join(" ")
            );
            1
        }
    }
}

/// Apple's `security` over an empty Keychain of the run's own (files
/// under the fakes directory, `<service>@<account>`), as Roamgate calls it:
/// find-generic-password -w (44 when absent), add-generic-password -U,
/// delete-generic-password, and `-i`'s lines on stdin.
fn keychain(args: &[String]) -> i32 {
    let Some(store) = script::fakes_dir().map(|fakes| fakes.join("keychain")) else {
        return 127;
    };
    if args.first().map(String::as_str) == Some("-i") {
        for line in read_stdin().lines() {
            let Some(words) = split_line(line) else {
                return 1;
            };
            if words.is_empty() {
                continue;
            }
            let code = keychain_command(&store, &words);
            if code != 0 {
                return code;
            }
        }
        return 0;
    }
    keychain_command(&store, args)
}

fn keychain_command(store: &Path, args: &[String]) -> i32 {
    let option = |flag: &str| {
        args.iter()
            .position(|arg| arg == flag)
            .and_then(|at| args.get(at + 1))
            .cloned()
    };
    let (Some(service), Some(account)) = (option("-s"), option("-a")) else {
        eprintln!("parity fake security: no -s and -a in: {}", args.join(" "));
        return 2;
    };
    let path = store.join(format!("{service}@{account}").replace(['/', '\\'], "_"));
    match args[0].as_str() {
        "find-generic-password" => match std::fs::read_to_string(&path) {
            Ok(secret) => {
                println!("{secret}");
                0
            }
            Err(_) => {
                eprintln!(
                    "security: SecKeychainSearchCopyNext: The specified item could not be found in the keychain."
                );
                44
            }
        },
        "add-generic-password" => {
            let Some(secret) = option("-w") else {
                return 2;
            };
            let written =
                std::fs::create_dir_all(store).and_then(|()| std::fs::write(&path, secret));
            i32::from(written.is_err())
        }
        "delete-generic-password" => {
            if std::fs::remove_file(&path).is_ok() {
                0
            } else {
                44
            }
        }
        other => {
            eprintln!("parity fake security: no fake for {other}");
            2
        }
    }
}

/// One `security -i` line in words: blanks split them, `"..."` holds
/// blanks, `\\` escapes the next character.
fn split_line(line: &str) -> Option<Vec<String>> {
    let (mut words, mut word, mut quoted, mut started) = (Vec::new(), String::new(), false, false);
    let mut chars = line.chars();
    while let Some(ch) = chars.next() {
        match ch {
            '\\' => {
                word.push(chars.next()?);
                started = true;
            }
            '"' => {
                quoted = !quoted;
                started = true;
            }
            ch if ch.is_whitespace() && !quoted => {
                if started {
                    words.push(std::mem::take(&mut word));
                    started = false;
                }
            }
            ch => {
                word.push(ch);
                started = true;
            }
        }
    }
    if quoted {
        return None;
    }
    if started {
        words.push(word);
    }
    Some(words)
}

fn main() -> ExitCode {
    let (program, args) = program_name();
    let Some(fakes) = script::fakes_dir() else {
        eprintln!("parity fake {program}: PARITY_FAKES_DIR is not set");
        return ExitCode::from(127);
    };
    let script: Script = script::load(&fakes, &program);
    let cwd = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
    let env = script::recorded_env_keys(&program)
        .into_iter()
        .filter_map(|key| std::env::var(&key).ok().map(|value| (key, value)))
        .collect();

    // Protocol fakes read their stdin as a stream; the others read it
    // only when a rule looks at it.
    let streaming = matches!(
        program.as_str(),
        "claude" | "agy" | "maki" | "codex" | "roamgate-voice" | "ssh"
    );
    let stdin = if !streaming && script.rules.iter().any(|rule| rule.needs_stdin()) {
        Some(read_stdin())
    } else {
        None
    };
    let picked = script::pick(&fakes, &program, &script, &args, stdin.as_deref());
    script::log_call(
        &fakes,
        &Call {
            program: program.clone(),
            argv: args.clone(),
            cwd: cwd.to_string_lossy().into_owned(),
            stdin,
            env,
            rule: picked.as_ref().map(|(index, _)| *index),
            pid: std::process::id(),
        },
    );
    if let Some((index, _)) = &picked {
        script::count_hit(&fakes, &program, *index);
    }
    let picked = picked.map(|(_, answer)| answer);

    let code = match program.as_str() {
        "ssh" => ssh::run(&args, picked, &fakes),
        "claude" => claude::run(&args, &script, picked),
        "agy" => agy::run(&args, &script, picked),
        "maki" => maki::run(&args, &script, picked),
        "codex" => codex::run(&args, &script, picked),
        "roamgate-voice" => voice::run(&script),
        "glab" | "gh" => match picked.or_else(|| script.default.clone()) {
            Some(found) => forge::run(&args, &found, &cwd),
            None => fallback(&program, &args),
        },
        _ => match picked.or_else(|| script.default.clone()) {
            Some(found) => respond(&found, &cwd),
            None => fallback(&program, &args),
        },
    };
    ExitCode::from(u8::try_from(code.clamp(0, 255)).unwrap_or(1))
}
