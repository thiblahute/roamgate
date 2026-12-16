//! A harness's standing rules: what it runs without asking anyone, by its
//! own configuration (maki's `permissions.toml` and `always_yolo`, AGY's
//! `settings.json` `permissions.allow`). Roamgate only decides the calls
//! a harness asks about, so before a turn every standing rule is held to
//! the caller's policy ([`HarnessPolicy::allows_unasked`]): one that could
//! let through a call the policy would ask about or refuse means the
//! harness cannot be held to it, and the turn does not start.
//!
//! A command rule is never within a policy that decides commands: maki and
//! AGY match a command rule against the whole command line, redirections
//! included (`grep *` lets `grep x > /etc/f` run unasked).

use std::path::{Path, PathBuf};

use serde_json::{Value, json};

use crate::call::{HarnessCall, acp_call};
use crate::kind::{Harness, HarnessUse};
use crate::policy::HarnessPolicy;

/// One rule: the file it is in, and what it lets run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StandingRule {
    pub file: PathBuf,
    /// The harness's tool (`bash`, `write`, `mcp.server`, `command`).
    pub tool: String,
    /// What of it: a pattern, or None for all of it.
    pub scope: Option<String>,
}

impl StandingRule {
    fn as_written(&self) -> String {
        match &self.scope {
            Some(scope) => format!("{} {scope}", self.tool),
            None => format!("all of {}", self.tool),
        }
    }
}

/// Where a harness's configuration is.
#[derive(Debug, Clone)]
pub struct HarnessHome {
    /// The home the harness runs with (a profile's `HOME`, else yours).
    pub home: PathBuf,
    /// Its `XDG_CONFIG_HOME`, when set.
    pub xdg_config_home: Option<String>,
    /// The folder its turns run in (its project configuration's).
    pub cwd: PathBuf,
}

impl HarnessHome {
    /// Where `command`'s harness reads its configuration when run in
    /// `cwd`: its profile's `HOME` and `XDG_CONFIG_HOME`, else this
    /// process's.
    pub fn of(command: &roamgate_claude::driver::ClaudeCommand, cwd: &Path) -> Self {
        let var = |name: &str| {
            command
                .env
                .iter()
                .find(|(key, value)| key == name && !value.is_empty())
                .map(|(_, value)| value.clone())
                .or_else(|| {
                    (!command.unset.iter().any(|unset| unset == name))
                        .then(|| std::env::var(name).ok())
                        .flatten()
                })
        };
        Self {
            home: var("HOME").map(PathBuf::from).unwrap_or_default(),
            xdg_config_home: var("XDG_CONFIG_HOME"),
            cwd: cwd.to_path_buf(),
        }
    }
}

/// maki's built-in tools Ranger runs without (`--allowed-tools todo_write`).
const MAKI_RANGER_TOOLS: [&str; 1] = ["todo_write"];
const MAKI_WRITE_TOOLS: [&str; 4] = ["write", "edit", "multiedit", "edit_lines"];

fn read(path: &Path) -> Option<String> {
    std::fs::read_to_string(path).ok()
}

fn scopes(value: Option<&toml::Value>) -> Option<Vec<Option<String>>> {
    match value? {
        toml::Value::Boolean(true) => Some(vec![None]),
        toml::Value::Array(items) => Some(
            items
                .iter()
                .filter_map(toml::Value::as_str)
                .map(|scope| {
                    let scope = scope.trim();
                    (!scope.is_empty() && scope != "*" && scope != "**").then(|| scope.to_owned())
                })
                .collect(),
        ),
        _ => None,
    }
}

fn allows_by_default(table: &toml::Table) -> bool {
    table.get("default").and_then(toml::Value::as_str) == Some("allow")
}

/// maki's rules in one `permissions.toml`.
fn maki_file(file: &Path, rules: &mut Vec<StandingRule>) {
    let Some(table) = read(file).and_then(|text| text.parse::<toml::Table>().ok()) else {
        return;
    };
    let rule = |tool: &str, scope: Option<String>| StandingRule {
        file: file.to_path_buf(),
        tool: tool.to_owned(),
        scope,
    };
    if allows_by_default(&table) {
        rules.push(rule("*", None));
    }
    for (key, value) in &table {
        let Some(section) = value.as_table() else {
            continue;
        };
        if key == "mcp" {
            for (server, server_value) in section {
                let Some(server_table) = server_value.as_table() else {
                    continue;
                };
                let name = format!("mcp.{server}");
                if allows_by_default(server_table) {
                    rules.push(rule(&name, None));
                }
                for scope in scopes(server_table.get("allow")).unwrap_or_default() {
                    rules.push(rule(&name, scope));
                }
            }
            continue;
        }
        if allows_by_default(section) {
            rules.push(rule(key, None));
        }
        for scope in scopes(section.get("allow")).unwrap_or_default() {
            rules.push(rule(key, scope));
        }
    }
}

/// maki's standing rules: its global and project `permissions.toml`, and
/// `always_yolo` in its `init.lua` (YOLO allows everything).
pub fn maki_rules(at: &HarnessHome) -> Vec<StandingRule> {
    let dir = roamgate_agent_client::maki_integration::config_dir(
        &at.home,
        at.xdg_config_home.as_deref(),
    );
    let mut rules = Vec::new();
    maki_file(
        &dir.join(roamgate_agent_client::maki_integration::PERMISSIONS_FILE),
        &mut rules,
    );
    maki_file(&at.cwd.join(".maki").join("permissions.toml"), &mut rules);
    let init = dir.join("init.lua");
    if read(&init).is_some_and(|text| {
        text.lines()
            .map(|line| line.split("--").next().unwrap_or(""))
            .any(|line| line.contains("always_yolo") && line.contains("true"))
    }) {
        rules.push(StandingRule {
            file: init,
            tool: "*".into(),
            scope: Some("(always_yolo)".into()),
        });
    }
    rules
}

/// AGY's standing rules: `permissions.allow` of its `settings.json`
/// (`command(git add)`, `mcp(server/*)`).
pub fn agy_rules(at: &HarnessHome) -> Vec<StandingRule> {
    let file = at.home.join(roamgate_agy::acp::SETTINGS_FILE);
    let Some(settings) = read(&file).and_then(|text| serde_json::from_str::<Value>(&text).ok())
    else {
        return Vec::new();
    };
    settings
        .get("permissions")
        .and_then(|p| p.get("allow"))
        .and_then(Value::as_array)
        .map(|allow| {
            allow
                .iter()
                .filter_map(Value::as_str)
                .map(|entry| {
                    let entry = entry.trim();
                    let (tool, scope) = match entry.split_once('(') {
                        Some((tool, rest)) => (
                            tool.trim(),
                            Some(rest.trim_end_matches(')').trim().to_owned())
                                .filter(|s| !s.is_empty() && s != "*"),
                        ),
                        None => (entry, None),
                    };
                    StandingRule {
                        file: file.clone(),
                        tool: tool.to_owned(),
                        scope,
                    }
                })
                .collect()
        })
        .unwrap_or_default()
}

/// The text of a scope up to its first wildcard.
fn literal(scope: &str) -> &str {
    let end = scope.find(['*', '?', '[', '{']).unwrap_or(scope.len());
    &scope[..end]
}

/// The call a rule lets run that is the hardest for the policy, or None
/// when no single call stands for it (a command, all of a tool): then the
/// rule is never within a policy.
fn worst_call(harness: Harness, rule: &StandingRule, cwd: &Path) -> Option<HarnessCall> {
    let tool = rule.tool.as_str();
    if tool == "*" || matches!(tool, "bash" | "command" | "run_command") {
        return None;
    }
    if let Some(server) = tool
        .strip_prefix("mcp.")
        .or_else(|| (tool == "mcp").then_some(""))
    {
        // maki's `[mcp.server]`, AGY's `mcp(server/tool)`.
        let (server, name) = match (server, rule.scope.as_deref()) {
            ("", Some(scope)) => scope.split_once('/').unwrap_or((scope, "*")),
            ("", None) => return None,
            (server, scope) => (server, scope.unwrap_or("*")),
        };
        let name = if literal(name).len() < name.len() || name.is_empty() {
            // A wildcard: the hardest tool of the server is one the policy
            // knows nothing of.
            "roamgate_unnamed_tool".to_owned()
        } else {
            name.to_owned()
        };
        return Some(acp_call(
            None,
            &format!("mcp__{server}__{name}"),
            None,
            &json!({}),
            &[],
            &[],
        ));
    }
    let writes = MAKI_WRITE_TOOLS.contains(&tool)
        || matches!(tool, "write_to_file" | "replace_file_content");
    if writes {
        let scope = rule.scope.as_deref()?;
        let prefix = literal(scope);
        if prefix.is_empty() {
            return None;
        }
        let path = Path::new(prefix);
        let path = if path.is_absolute() {
            path.to_path_buf()
        } else {
            cwd.join(path)
        };
        let file = path.join("roamgate-standing-rule-check");
        return Some(acp_call(
            None,
            tool,
            Some("edit"),
            &json!({"path": file.to_string_lossy()}),
            &[],
            &[],
        ));
    }
    let _ = harness;
    Some(acp_call(None, tool, None, &json!({}), &[], &[]))
}

/// Whether the harness's standing rules are all within `policy` for
/// `usage`; Err says which are not and what to do.
pub fn audit(
    harness: Harness,
    usage: HarnessUse,
    policy: &dyn HarnessPolicy,
    at: &HarnessHome,
) -> Result<(), String> {
    let rules = match harness {
        Harness::Maki => maki_rules(at),
        Harness::Agy => agy_rules(at),
        Harness::ClaudeCode => return Ok(()),
    };
    let outside: Vec<&StandingRule> = rules
        .iter()
        .filter(|rule| {
            // Ranger's maki has no built-in tool but its task list.
            if harness == Harness::Maki
                && usage == HarnessUse::Ranger
                && !rule.tool.starts_with("mcp")
                && rule.tool != "*"
                && !MAKI_RANGER_TOOLS.contains(&rule.tool.as_str())
            {
                return false;
            }
            match worst_call(harness, rule, &at.cwd) {
                Some(call) => !policy.allows_unasked(&call),
                None => true,
            }
        })
        .collect();
    if outside.is_empty() {
        return Ok(());
    }
    let mut files: Vec<String> = outside
        .iter()
        .map(|rule| rule.file.to_string_lossy().into_owned())
        .collect();
    files.dedup();
    let listed: Vec<String> = outside
        .iter()
        .take(5)
        .map(|rule| rule.as_written())
        .collect();
    let more = if outside.len() > 5 {
        format!(" and {} more", outside.len() - 5)
    } else {
        String::new()
    };
    Err(format!(
        "{label} cannot be held to Roamgate's permissions: its own settings let it run {rules}{more} without asking ({files}). Roamgate must decide those calls: remove these rules, or use another harness.",
        label = harness.label(),
        rules = listed.join(", "),
        files = files.join(", "),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::policy::{Decision, FnPolicy};

    fn companion_like() -> impl HarnessPolicy {
        FnPolicy {
            decide: |_: &HarnessCall| Decision::Allow,
            unasked: |call: &HarnessCall| match call.tool.as_str() {
                "Read" | "Grep" | "Glob" | "LS" | "WebFetch" | "WebSearch" | "TodoWrite"
                | "Task" => true,
                "Write" | "Edit" => call
                    .input
                    .get("file_path")
                    .and_then(Value::as_str)
                    .is_some_and(|p| p.starts_with("/home/u/companion")),
                _ => false,
            },
        }
    }

    fn at(dir: &Path) -> HarnessHome {
        HarnessHome {
            home: dir.to_path_buf(),
            xdg_config_home: None,
            cwd: PathBuf::from("/home/u/companion"),
        }
    }

    #[test]
    fn makis_command_rules_stop_the_companion_but_not_ranger() {
        let dir = tempfile::tempdir().unwrap();
        let config = dir.path().join(".config/maki");
        std::fs::create_dir_all(&config).unwrap();
        std::fs::write(
            config.join("permissions.toml"),
            "[websearch]\nallow = [\"x\"]\n[bash]\nallow = [\"grep *\", \"sort *\"]\n[write]\nallow = [\"/home/u/companion/**\"]\n",
        )
        .unwrap();
        let policy = companion_like();
        let error = audit(
            Harness::Maki,
            HarnessUse::Companion,
            &policy,
            &at(dir.path()),
        )
        .unwrap_err();
        assert!(error.contains("bash grep *, bash sort *"), "{error}");
        assert!(!error.contains("websearch"), "{error}");
        assert!(!error.contains("write"), "{error}");
        let ranger = crate::policy::tools_only_policy("ranger");
        assert_eq!(
            audit(Harness::Maki, HarnessUse::Ranger, &ranger, &at(dir.path())),
            Ok(())
        );
    }

    #[test]
    fn writes_outside_the_home_mcp_servers_and_yolo_are_outside() {
        let dir = tempfile::tempdir().unwrap();
        let config = dir.path().join(".config/maki");
        std::fs::create_dir_all(&config).unwrap();
        std::fs::write(
            config.join("permissions.toml"),
            "[write]\nallow = [\"/etc/**\"]\n[mcp.spotify]\nallow = true\n",
        )
        .unwrap();
        std::fs::write(
            config.join("init.lua"),
            "-- always_yolo = true\nmaki.always_yolo = true\n",
        )
        .unwrap();
        let error = audit(
            Harness::Maki,
            HarnessUse::Companion,
            &companion_like(),
            &at(dir.path()),
        )
        .unwrap_err();
        assert!(error.contains("write /etc/**"), "{error}");
        assert!(error.contains("all of mcp.spotify"), "{error}");
        assert!(error.contains("(always_yolo)"), "{error}");
        let ranger = crate::policy::tools_only_policy("ranger");
        let error = audit(Harness::Maki, HarnessUse::Ranger, &ranger, &at(dir.path())).unwrap_err();
        assert!(
            error.contains("all of mcp.spotify") && !error.contains("/etc"),
            "{error}"
        );
    }

    #[test]
    fn agys_allow_list_is_read() {
        let dir = tempfile::tempdir().unwrap();
        let settings = dir.path().join(roamgate_agy::acp::SETTINGS_FILE);
        std::fs::create_dir_all(settings.parent().unwrap()).unwrap();
        std::fs::write(
            &settings,
            r#"{"permissions": {"allow": ["command(git add)", "mcp(roamgate/*)"]}}"#,
        )
        .unwrap();
        let error = audit(
            Harness::Agy,
            HarnessUse::Companion,
            &companion_like(),
            &at(dir.path()),
        )
        .unwrap_err();
        assert!(error.contains("command git add, mcp roamgate/*"), "{error}");
        std::fs::write(&settings, r#"{"permissions": {"allow": []}}"#).unwrap();
        assert_eq!(
            audit(
                Harness::Agy,
                HarnessUse::Companion,
                &companion_like(),
                &at(dir.path())
            ),
            Ok(())
        );
    }
}
