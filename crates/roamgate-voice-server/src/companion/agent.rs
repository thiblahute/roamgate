//! The companion as a full agent (voice.json `companion_agent`): its tool
//! jobs get Claude Code's built-in tools (shell, files, web, subagents) in
//! a working directory of their own, and Roamgate decides each call those
//! tools make, by kind of action ([`classify`]), not the model:
//!
//! - allowed alone: reading anything; file edits in its home and its
//!   scratch folders, and there the commands it knows to act only on the
//!   files they name; web search and fetch; its own subagents;
//! - asked each time, with a one-line summary read back to the user (the
//!   held call of [`super::tools`]): anything public or sent as the user
//!   (git push, a merge request, an issue or a comment, a mail, a message,
//!   data posted to a site), money, deleting or overwriting files outside
//!   its home, changes inside another repository, sudo and system changes,
//!   stopping processes it did not start, and any program it does not know
//!   (an interpreter, a build, a network tool: it may do any of those);
//! - never: pruning git worktrees, force pushes, Claude attribution in a
//!   commit, a merge request or an issue.
//!
//! The kinds and their decisions are fixed here: settings can only add
//! commands to ask about (`ask`) or to refuse (`never`), never let one
//! through.

use std::path::{Component, Path, PathBuf};
use std::sync::LazyLock;

use regex::Regex;
use serde_json::{Map, Value, json};

use roamgate_harness::choice::check_fields;
use roamgate_harness::{Harness, HarnessChoice, HarnessUse};

use super::proactive::{ProactiveConfig, check_proactive};
use super::rules::{CompanionLanguage, check_language};

/// Whether `name` may be the agent's board: a Work project's name.
pub fn board_name_ok(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 40
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

/// The model of the agent's jobs when `companion_agent` names none.
pub const DEFAULT_AGENT_MODEL: &str = "opus";
/// Its effort when `companion_agent` names none.
pub const DEFAULT_AGENT_EFFORT: &str = "medium";
/// A job still running after this many minutes is stopped.
pub const DEFAULT_AGENT_MINUTES: u64 = 30;
/// Where the home is, under Roamgate's data folder, when not set.
pub const DEFAULT_HOME_DIR: &str = "companion-home";
/// Its own Work board project when not set.
pub const DEFAULT_BOARD: &str = "life";
/// The efforts Claude Code takes.
pub const EFFORTS: [&str; 4] = ["low", "medium", "high", "max"];

/// Claude Code's built-in tools the agent's jobs have.
pub const AGENT_TOOLS: [&str; 15] = [
    "Bash",
    "Read",
    "Edit",
    "Write",
    "NotebookEdit",
    "Glob",
    "Grep",
    "WebSearch",
    "WebFetch",
    "Task",
    "Agent",
    "TodoWrite",
    "TaskStop",
    "Monitor",
    "ToolSearch",
];

/// The built-in tools whose every call Claude Code sends to Roamgate (an
/// "ask" permission rule wins over any "allow" a settings file has).
pub const ASKED_TOOLS: [&str; 6] = [
    "Bash",
    "Edit",
    "Write",
    "NotebookEdit",
    "Monitor",
    "WebFetch",
];

/// Words in an MCP tool's name that mean it spends money: always asked.
pub const MONEY_WORDS: [&str; 9] = [
    "pay", "payment", "purchase", "buy", "checkout", "donate", "invoice", "refund", "order",
];

/// voice.json's `companion_agent`, read with its defaults.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CompanionAgentConfig {
    /// The tool jobs are the full agent (true by default).
    pub enabled: bool,
    /// Its working directory, where it works without asking.
    pub home: PathBuf,
    /// Other folders it may change without asking.
    pub scratch: Vec<PathBuf>,
    /// The harness its jobs run on (roamgate-harness's one choice; Claude
    /// Code unless set).
    pub harness: Harness,
    /// The model of its jobs: Claude Code's alias, or one of the
    /// harness's own models ("" for the harness's default).
    pub model: String,
    /// Claude Code's effort ("" on a harness that sets its own).
    pub effort: String,
    /// The settings.json profile the harness runs with (its account).
    pub profile: Option<String>,
    /// A job still running after this is stopped.
    pub minutes: u64,
    /// Commands (`*` for any text) always asked, beyond the built-in kinds.
    pub ask: Vec<String>,
    /// Commands always refused.
    pub never: Vec<String>,
    /// Its own Work board project: items of it it changes without asking.
    pub board: String,
    /// What it does on its own ([`super::proactive`]).
    pub proactive: ProactiveConfig,
    /// The language everything it writes for the user is in
    /// ([`super::rules`]).
    pub language: CompanionLanguage,
}

fn expand_home(path: &str, user_home: &Path) -> PathBuf {
    match path.strip_prefix("~") {
        Some("") => user_home.to_path_buf(),
        Some(rest) if rest.starts_with('/') => user_home.join(&rest[1..]),
        _ => PathBuf::from(path),
    }
}

fn user_home() -> PathBuf {
    std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("/"))
}

impl CompanionAgentConfig {
    /// The defaults: home under `data`, the system's temporary folder as
    /// scratch.
    pub fn defaults(data: &Path) -> Self {
        Self {
            enabled: true,
            home: data.join(DEFAULT_HOME_DIR),
            scratch: vec![std::env::temp_dir()],
            harness: Harness::ClaudeCode,
            model: DEFAULT_AGENT_MODEL.into(),
            effort: DEFAULT_AGENT_EFFORT.into(),
            profile: None,
            minutes: DEFAULT_AGENT_MINUTES,
            ask: Vec::new(),
            never: Vec::new(),
            board: DEFAULT_BOARD.into(),
            proactive: ProactiveConfig::default(),
            language: CompanionLanguage::Follow,
        }
    }

    /// From voice.json's `companion_agent` (checked when read by
    /// [`check_agent_settings`]); `false` turns the agent off.
    pub fn from_value(value: Option<&Value>, data: &Path) -> Self {
        let mut config = Self::defaults(data);
        let Some(value) = value else {
            return config;
        };
        if value == &Value::Bool(false) {
            config.enabled = false;
            return config;
        }
        let home_dir = user_home();
        let strings = |key: &str| {
            value.get(key).and_then(Value::as_array).map(|list| {
                list.iter()
                    .filter_map(Value::as_str)
                    .map(str::trim)
                    .filter(|item| !item.is_empty())
                    .map(str::to_owned)
                    .collect::<Vec<_>>()
            })
        };
        if let Some(enabled) = value.get("enabled").and_then(Value::as_bool) {
            config.enabled = enabled;
        }
        if let Some(home) = value.get("home").and_then(Value::as_str).map(str::trim)
            && !home.is_empty()
        {
            config.home = expand_home(home, &home_dir);
        }
        if let Some(scratch) = strings("scratch") {
            config.scratch = scratch.iter().map(|p| expand_home(p, &home_dir)).collect();
        }
        let choice = value
            .as_object()
            .map(HarnessChoice::from_fields)
            .unwrap_or_else(HarnessChoice::claude_code);
        config.harness = choice.harness;
        config.profile = choice.profile;
        if config.harness.acp() {
            // The harness's own models, its own effort.
            config.model = String::new();
            config.effort = String::new();
        }
        if let Some(model) = value.get("model").and_then(Value::as_str).map(str::trim)
            && !model.is_empty()
        {
            config.model = model.to_owned();
        }
        if let Some(effort) = value.get("effort").and_then(Value::as_str)
            && EFFORTS.contains(&effort)
            && config.harness.has_efforts()
        {
            config.effort = effort.to_owned();
        }
        if let Some(minutes) = value.get("minutes").and_then(Value::as_u64)
            && minutes > 0
        {
            config.minutes = minutes;
        }
        if let Some(ask) = strings("ask") {
            config.ask = ask;
        }
        if let Some(never) = strings("never") {
            config.never = never;
        }
        if let Some(board) = value.get("board").and_then(Value::as_str).map(str::trim)
            && board_name_ok(board)
        {
            config.board = board.to_owned();
        }
        config.proactive = ProactiveConfig::from_value(value.get("proactive"));
        config.language = CompanionLanguage::from_value(value.get("language"));
        config
    }

    /// As the settings page shows it.
    pub fn to_json(&self) -> Value {
        json!({
            "enabled": self.enabled,
            "home": self.home.to_string_lossy(),
            "scratch": self.scratch.iter().map(|p| p.to_string_lossy()).collect::<Vec<_>>(),
            "harness": self.harness.id(),
            "model": self.model,
            "effort": self.effort,
            "profile": self.profile,
            "minutes": self.minutes,
            "ask": self.ask,
            "never": self.never,
            "board": self.board,
            "proactive": self.proactive.to_json(),
            "language": self.language.to_json(),
        })
    }

    /// The job's time limit, in milliseconds.
    pub fn limit_ms(&self) -> u64 {
        self.minutes.saturating_mul(60_000)
    }
}

/// Why voice.json's `companion_agent` is not valid, None when it is.
pub fn check_agent_settings(value: &Value) -> Option<String> {
    if value == &Value::Bool(false) {
        return None;
    }
    let Some(object) = value.as_object() else {
        return Some("companion_agent must be an object or false".into());
    };
    let known = [
        "enabled",
        "home",
        "scratch",
        "harness",
        "model",
        "effort",
        "profile",
        "minutes",
        "ask",
        "never",
        "board",
        "proactive",
        "language",
    ];
    if let Some(key) = object.keys().find(|key| !known.contains(&key.as_str())) {
        return Some(format!("companion_agent.{key} is not a setting"));
    }
    if object.get("enabled").is_some_and(|v| !v.is_boolean()) {
        return Some("companion_agent.enabled must be true or false".into());
    }
    for key in ["home", "model"] {
        if object
            .get(key)
            .is_some_and(|v| !v.as_str().is_some_and(|s| !s.trim().is_empty()))
        {
            return Some(format!("companion_agent.{key} must be a non-empty string"));
        }
    }
    if let Some(home) = object.get("home").and_then(Value::as_str) {
        let home = home.trim();
        if !(home.starts_with('/') || home.starts_with("~/") || home == "~") {
            return Some("companion_agent.home must be an absolute path".into());
        }
    }
    if let Some(error) = check_fields(object, "companion_agent", HarnessUse::Companion) {
        return Some(error);
    }
    if object
        .get("minutes")
        .is_some_and(|v| !v.as_u64().is_some_and(|m| (1..=24 * 60).contains(&m)))
    {
        return Some("companion_agent.minutes must be a number of minutes from 1 to 1440".into());
    }
    for key in ["scratch", "ask", "never"] {
        if object.get(key).is_some_and(|v| {
            !v.as_array().is_some_and(|items| {
                items
                    .iter()
                    .all(|item| item.as_str().is_some_and(|s| !s.trim().is_empty()))
            })
        }) {
            return Some(format!("companion_agent.{key} must be a list of strings"));
        }
    }
    if object
        .get("board")
        .is_some_and(|v| !v.as_str().is_some_and(|b| board_name_ok(b.trim())))
    {
        return Some(
            "companion_agent.board must be a project name (letters, digits, - and _)".into(),
        );
    }
    if let Some(proactive) = object.get("proactive")
        && let Some(error) = check_proactive(proactive)
    {
        return Some(error);
    }
    if let Some(error) = object.get("language").and_then(check_language) {
        return Some(error);
    }
    if let Some(scratch) = object.get("scratch").and_then(Value::as_array) {
        for dir in scratch.iter().filter_map(Value::as_str) {
            let dir = dir.trim();
            if !(dir.starts_with('/') || dir.starts_with("~/")) || dir == "/" {
                return Some("companion_agent.scratch must list absolute folders".into());
            }
        }
    }
    // Where it works alone: never the whole system, the user's home or a
    // folder holding it, or a system folder, however written.
    let user = user_home();
    let folders = object
        .get("home")
        .and_then(Value::as_str)
        .map(|home| ("home", home))
        .into_iter()
        .chain(
            object
                .get("scratch")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
                .map(|dir| ("scratch", dir)),
        );
    for (key, dir) in folders {
        let path = expand_home(dir.trim(), &user);
        if broad_folder(&path, &user) {
            return Some(format!(
                "companion_agent.{key} cannot be {}: the system's root, your home folder or one holding it, or a system folder",
                dir.trim()
            ));
        }
    }
    None
}

/// Whether `dir`, resolved, is a folder the agent may not work in alone:
/// a root (`/`, `C:\`), `user_home` or a folder holding it, a system
/// root (`/var`, `/opt`, `/Users`...) or a folder in a system tree
/// (`/etc`, `/usr`, `/bin`, `/System`, `C:\Windows`...).
fn broad_folder(dir: &Path, user_home: &Path) -> bool {
    let dir = resolved(dir);
    if dir.parent().is_none() {
        return true;
    }
    if resolved(user_home).starts_with(&dir) {
        return true;
    }
    // A folder of these, and anything in them.
    let mut trees: Vec<PathBuf> = [
        "/etc",
        "/usr",
        "/bin",
        "/sbin",
        "/lib",
        "/lib32",
        "/lib64",
        "/libx32",
        "/boot",
        "/dev",
        "/proc",
        "/sys",
        "/System",
        "/Library",
        "/Applications",
        "/private/etc",
        "/nix/store",
    ]
    .iter()
    .map(PathBuf::from)
    .collect();
    // These themselves (homes, temporary folders and mounts are inside).
    let mut roots: Vec<PathBuf> = [
        "/var",
        "/opt",
        "/srv",
        "/root",
        "/run",
        "/home",
        "/Users",
        "/mnt",
        "/media",
        "/Volumes",
        "/private",
        "/private/var",
        "/snap",
        "/nix",
    ]
    .iter()
    .map(PathBuf::from)
    .collect();
    for (var, tree) in [
        ("SystemRoot", true),
        ("windir", true),
        ("ProgramFiles", true),
        ("ProgramFiles(x86)", true),
        ("ProgramW6432", true),
        ("ProgramData", true),
        ("PUBLIC", false),
    ] {
        if let Some(value) = std::env::var_os(var).filter(|v| !v.is_empty()) {
            let path = PathBuf::from(value);
            if tree {
                trees.push(path);
            } else {
                roots.push(path);
            }
        }
    }
    trees
        .iter()
        .any(|tree| dir.starts_with(resolved(tree)) || dir.starts_with(tree))
        || roots
            .iter()
            .any(|root| dir == resolved(root) || dir == *root)
}

/// The policy's rows, as the settings page lists them: each kind of
/// action, what happens to it, and examples.
pub fn policy_rules() -> Value {
    let row = |kind: &str, decision: &str, examples: &str| json!({"kind": kind, "decision": decision, "examples": examples});
    Value::Array(vec![
        row(
            "Reading",
            "allow",
            "Files anywhere, git log and diff, listings, calendars and mail it may read",
        ),
        row(
            "Local work",
            "allow",
            "Notes and file edits in its home and scratch folders, and there the commands it knows to change only the files they name",
        ),
        row("The web", "allow", "Web search, fetching pages"),
        row("Its own helpers", "allow", "Subagents, its task list"),
        row(
            "Its own board",
            "allow",
            "Adding, changing and closing items of its Work board project",
        ),
        row(
            "Your other boards",
            "ask",
            "Adding, changing, commenting on or answering any other Work item",
        ),
        row(
            "Public or as you",
            "ask",
            "git push, opening or commenting on a merge request or an issue, mails, messages, posting data to a site",
        ),
        row("Money", "ask", "Paying, buying, ordering"),
        row(
            "Files outside its home",
            "ask",
            "Deleting, moving or overwriting them",
        ),
        row(
            "Other repositories",
            "ask",
            "Editing, committing or running commands in another repository or worktree",
        ),
        row(
            "The system",
            "ask",
            "sudo, services, packages, the host, other machines over SSH",
        ),
        row(
            "Other processes",
            "ask",
            "Stopping a process it did not start",
        ),
        row(
            "Other programs",
            "ask",
            "A program it does not know, in its home too: python3 -c, node -e, nc, make, a script",
        ),
        row("Pruning worktrees", "never", "git worktree prune"),
        row(
            "Force pushes",
            "never",
            "git push --force, --force-with-lease, +refspec",
        ),
        row(
            "Claude attribution",
            "never",
            "Co-Authored-By: Claude, Generated with Claude Code, session links",
        ),
    ])
}

/// What a call of the agent is: allowed alone, asked (with the one line
/// the user hears), or never done (with why).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Verdict {
    Allow,
    Ask(String),
    Never(String),
}

impl Verdict {
    fn rank(&self) -> u8 {
        match self {
            Self::Allow => 0,
            Self::Ask(_) => 1,
            Self::Never(_) => 2,
        }
    }

    /// The stronger of two: never over ask over allow; the first of equals.
    fn and(self, other: Self) -> Self {
        if other.rank() > self.rank() {
            other
        } else {
            self
        }
    }
}

/// A command shortened for the line read back.
fn short(text: &str) -> String {
    let flat: String = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if flat.chars().count() <= 140 {
        flat
    } else {
        format!("{}...", flat.chars().take(137).collect::<String>())
    }
}

/// What a call of a built-in tool is (an MCP tool is the companion's
/// `companion_mcp` policy's).
pub fn classify(tool: &str, input: &Value, config: &CompanionAgentConfig) -> Verdict {
    let text = |key: &str| input.get(key).and_then(Value::as_str).unwrap_or("");
    match tool {
        "Read" | "Glob" | "Grep" | "LS" | "NotebookRead" | "WebSearch" | "WebFetch" | "Task"
        | "Agent" | "TodoWrite" | "ToolSearch" | "TaskStop" | "TaskOutput" | "BashOutput"
        | "KillShell" | "KillBash" => Verdict::Allow,
        "Edit" | "Write" | "MultiEdit" | "NotebookEdit" => {
            let path = match text("file_path") {
                "" => text("notebook_path"),
                path => path,
            };
            if path.is_empty() {
                return Verdict::Ask(format!("{tool} a file it does not name"));
            }
            Policy::new(config).write_verdict(
                &Target::Path(path.to_owned()),
                &config.home,
                "Change",
            )
        }
        "Bash" | "Monitor" => {
            let command = text("command");
            let policy = Policy::new(config);
            let verdict = policy.command(command, &config.home);
            // A link made by the line is not there when the rest of it
            // is judged: what writes through it would land unseen.
            if policy.links.get() && policy.segments.get() > 1 {
                return verdict.and(Verdict::Ask(format!(
                    "Make a link and use it in the same command: {}",
                    short(command)
                )));
            }
            verdict
        }
        _ => Verdict::Ask(format!("Use {tool}")),
    }
}

/// Whether an MCP tool's name says it spends money.
pub fn spends_by_name(tool: &str) -> bool {
    let name = match tool
        .strip_prefix("mcp__")
        .and_then(|rest| rest.split_once("__"))
    {
        Some((_, name)) => name,
        None => tool,
    };
    name.to_lowercase()
        .split(|c: char| !c.is_ascii_alphabetic())
        .any(|word| MONEY_WORDS.contains(&word))
}

/// Verbs in an MCP tool's name that mean it only reads: run alone by the
/// agent when the tool is in no list and nothing else in its name acts.
/// Only verbs: a noun (message, thread, text, content, status...) says
/// nothing of what the tool does with it.
pub const READ_WORDS: [&str; 15] = [
    "get",
    "list",
    "search",
    "read",
    "find",
    "fetch",
    "show",
    "view",
    "describe",
    "count",
    "lookup",
    "inspect",
    "whoami",
    "screenshot",
    "snapshot",
];

/// Parts of an MCP tool's name's words that mean it changes something,
/// wherever they are in a word (`unlabel`, `sendMessage`, `bookmark`): held
/// like a write.
pub const WRITE_PARTS: [&str; 15] = [
    "label", "mark", "trash", "move", "send", "post", "create", "update", "delete", "set", "add",
    "remove", "reply", "forward", "share",
];

/// Words holding one of [`WRITE_PARTS`] that only name things read.
const READ_NOUNS: &[&str] = &[
    "labels",
    "settings",
    "setting",
    "assets",
    "asset",
    "address",
    "addresses",
    "shared",
    "posts",
    "bookmarks",
    "markdown",
    "dataset",
    "datasets",
    "offset",
    "subset",
    "preset",
    "presets",
];

/// Words starting with `un` that undo nothing.
const UN_WORDS: &[&str] = &[
    "unread",
    "unique",
    "unit",
    "units",
    "until",
    "under",
    "unicode",
    "universal",
    "unanswered",
];

/// Whether an MCP tool's name says it changes something by a part of its
/// words: an `un...` word (unlabel, untrash, unmark...), or a word holding
/// one of [`WRITE_PARTS`].
fn writes_by_parts(words: &[String]) -> bool {
    words.iter().any(|word| {
        let w = word.as_str();
        (w.len() > 2 && w.starts_with("un") && !UN_WORDS.contains(&w))
            || (WRITE_PARTS.iter().any(|part| w.contains(part)) && !READ_NOUNS.contains(&w))
    })
}

/// Words in an MCP tool's name that mean it acts, on a page (browser
/// control) or on something running: held like a write.
pub const ACT_WORDS: [&str; 39] = [
    "navigate",
    "click",
    "type",
    "fill",
    "form",
    "input",
    "javascript",
    "evaluate",
    "execute",
    "run",
    "upload",
    "press",
    "drag",
    "hover",
    "scroll",
    "select",
    "close",
    "open",
    "switch",
    "resize",
    "emulate",
    "computer",
    "dialog",
    "goto",
    "back",
    "reload",
    "tap",
    "swipe",
    "install",
    "launch",
    "kill",
    "set",
    "play",
    "pause",
    "next",
    "previous",
    "resume",
    "transfer",
    "volume",
];

/// An MCP tool's name after its server, split in lowercase words.
fn mcp_words(tool: &str) -> Vec<String> {
    let name = match tool
        .strip_prefix("mcp__")
        .and_then(|rest| rest.split_once("__"))
    {
        Some((_, name)) => name,
        None => tool,
    };
    name.to_lowercase()
        .split(|c: char| !c.is_ascii_alphabetic())
        .filter(|word| !word.is_empty())
        .map(str::to_owned)
        .collect()
}

/// What the agent may do with an MCP tool voice.json's `companion_mcp`
/// lists nowhere, by its name: a read runs alone; money, a write, a send
/// or an action (browser control: navigate, click, type...) is asked, and
/// so is a name that says neither.
pub fn classify_mcp(tool: &str) -> Verdict {
    let words = mcp_words(tool);
    let label = super::tools::tool_label(tool);
    if spends_by_name(tool) {
        return Verdict::Ask(format!("Spend money: {label}"));
    }
    if super::tools::writes_by_name(tool) || writes_by_parts(&words) {
        return Verdict::Ask(format!("Change or send something: {label}"));
    }
    if words.iter().any(|word| ACT_WORDS.contains(&word.as_str())) {
        return Verdict::Ask(format!("Act on a page or an app: {label}"));
    }
    if words.iter().any(|word| READ_WORDS.contains(&word.as_str())) {
        return Verdict::Allow;
    }
    Verdict::Ask(format!("Use {label}"))
}

static ATTRIBUTION: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?i)co-authored-by:\s*claude|generated with \[?claude|claude\.ai/code|noreply@anthropic\.com|claude-session:",
    )
    .unwrap()
});

/// Commands that write what they are given as their arguments' text into
/// commits, merge requests or issues.
static PUBLISHES_TEXT: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"\bgit\s+(-C\s+\S+\s+)?(commit|tag|notes|commit-tree)\b|\bgh\s|\bglab\s").unwrap()
});

/// Read-only commands: run anywhere. A command that reads but has an
/// option that writes or runs a program (sort -o, tree -o, man -P, awk's
/// system(), sed's e and w...) is judged by its own rule instead.
const READ_ONLY: &[&str] = &[
    "ls",
    "cat",
    "head",
    "tail",
    "less",
    "more",
    "wc",
    "grep",
    "egrep",
    "fgrep",
    "rg",
    "ag",
    "fd",
    "file",
    "stat",
    "du",
    "df",
    "which",
    "whereis",
    "type",
    "echo",
    "pwd",
    "printenv",
    "uname",
    "id",
    "whoami",
    "uptime",
    "ps",
    "free",
    "lsblk",
    "jq",
    "cut",
    "tr",
    "diff",
    "cmp",
    "md5sum",
    "sha1sum",
    "sha256sum",
    "sha512sum",
    "od",
    "strings",
    "realpath",
    "readlink",
    "dirname",
    "basename",
    "test",
    "[",
    "[[",
    "journalctl",
    "date",
    "hostname",
    "ss",
    "true",
    "false",
    "sleep",
    "seq",
    "column",
    "nl",
    "tac",
    "rev",
    "fold",
    "fmt",
    "comm",
    "join",
    "paste",
    "expand",
    "help",
    "lscpu",
    "nproc",
    "sensors",
    "nvidia-smi",
    "cal",
    "bc",
    "expr",
    "tput",
    "locale",
    "getent",
    "pgrep",
    "lsof",
    "whatis",
    "zcat",
    "bzcat",
    "xzcat",
    "zgrep",
    "identify",
    "ffprobe",
    "mediainfo",
    "w",
    "who",
    "last",
    "groups",
    "tty",
    "set",
    "unset",
    "wait",
    "jobs",
    "exit",
    "return",
    "shift",
    ":",
];

/// Prefixes run before the real command: stripped.
const WRAPPERS: &[&str] = &[
    "command",
    "builtin",
    "exec",
    "nohup",
    "time",
    "nice",
    "ionice",
    "stdbuf",
    "setsid",
    "timeout",
    "unbuffer",
    "chronic",
    "caffeinate",
];

const GIT_READ: &[&str] = &[
    "status",
    "log",
    "diff",
    "show",
    "blame",
    "fetch",
    "ls-files",
    "ls-tree",
    "ls-remote",
    "rev-parse",
    "describe",
    "shortlog",
    "grep",
    "reflog",
    "cat-file",
    "for-each-ref",
    "show-ref",
    "merge-base",
    "name-rev",
    "rev-list",
    "count-objects",
    "check-ignore",
    "version",
    "help",
    "whatchanged",
    "range-diff",
    "var",
    "cherry",
    "difftool",
    "show-branch",
    "annotate",
];

/// git subcommands that change only the repository they run in: run alone
/// in its folders, asked elsewhere. Any other one (an alias, send-email,
/// send-pack, credential, lfs, maintenance, mergetool...) is asked: git
/// runs another program for it, sends, or changes settings.
const GIT_LOCAL: &[&str] = &[
    "add",
    "am",
    "apply",
    "bisect",
    "checkout",
    "checkout-index",
    "cherry-pick",
    "clean",
    "commit",
    "commit-graph",
    "commit-tree",
    "fsck",
    "gc",
    "hash-object",
    "index-pack",
    "merge",
    "merge-file",
    "merge-tree",
    "mktag",
    "mktree",
    "multi-pack-index",
    "mv",
    "notes",
    "pack-objects",
    "pack-refs",
    "prune",
    "prune-packed",
    "pull",
    "read-tree",
    "rebase",
    "repack",
    "replace",
    "rerere",
    "reset",
    "restore",
    "revert",
    "rm",
    "sparse-checkout",
    "stage",
    "stash",
    "switch",
    "symbolic-ref",
    "unpack-objects",
    "update-index",
    "update-ref",
    "worktree",
    "write-tree",
    "branch",
    "tag",
    "remote",
    "submodule",
    "interpret-trailers",
    "stripspace",
    "mailinfo",
    "mailsplit",
];

/// Settings of a repository that name a program git runs: hooks, a
/// pager, an editor, ssh, a filter, a diff or merge driver, an alias,
/// fsmonitor, a credential helper, an included file.
static GIT_CONFIG_RUNS: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r#"(?im)^\s*(\[\s*(alias|include|includeif|filter|pager|protocol)\b|(hookspath|fsmonitor|sshcommand|pager|editor|askpass|gitproxy|external|textconv|command|cmd|clean|smudge|process|program|helper|tool|driver|uploadpack|receivepack|packobjectshook|worktree)\s*(=|$))"#,
    )
    .unwrap()
});

/// gh and glab words that act on the forge as the user.
const FORGE_WRITES: &[&str] = &[
    "create",
    "edit",
    "comment",
    "close",
    "reopen",
    "merge",
    "delete",
    "review",
    "ready",
    "lock",
    "unlock",
    "transfer",
    "pin",
    "unpin",
    "fork",
    "archive",
    "unarchive",
    "rename",
    "sync",
    "upload",
    "develop",
    "update",
    "note",
    "approve",
    "unapprove",
    "revoke",
    "subscribe",
    "unsubscribe",
    "set",
    "add",
    "remove",
    "publish",
    "rebase",
    "checkout",
    "clone",
    "accept",
    "invite",
    "send",
    "star",
    "unstar",
    "watch",
    "install",
    "exec",
    "ssh",
    "cp",
];

/// CI words that are always fine (trigger, retry, cancel pipelines).
const FORGE_CI: &[&str] = &["run", "workflow", "ci", "pipeline", "job"];

const MAIL_PROGRAMS: &[&str] = &[
    "mail", "mailx", "sendmail", "mutt", "neomutt", "msmtp", "s-nail", "swaks", "ssmtp",
];

const MESSAGE_PROGRAMS: &[&str] = &[
    "matrix-commander",
    "signal-cli",
    "telegram-send",
    "slack",
    "slack-cli",
    "wacli",
    "mdtx",
    "notify-send-remote",
    "twurl",
    "toot",
];

const SYSTEM_PROGRAMS: &[&str] = &[
    "reboot",
    "shutdown",
    "poweroff",
    "halt",
    "mount",
    "umount",
    "fdisk",
    "parted",
    "mkfs",
    "useradd",
    "usermod",
    "userdel",
    "groupadd",
    "passwd",
    "chsh",
    "firewall-cmd",
    "setenforce",
    "modprobe",
    "insmod",
    "rmmod",
    "hostnamectl",
    "update-alternatives",
    "grub2-mkconfig",
    "dracut",
    "bootctl",
    "efibootmgr",
    "iptables",
    "nft",
    "ufw",
    "swapon",
    "swapoff",
    "cryptsetup",
    "losetup",
    "chroot",
];

const PACKAGE_MANAGERS: &[&str] = &[
    "dnf",
    "yum",
    "apt",
    "apt-get",
    "rpm-ostree",
    "snap",
    "brew",
    "rpm",
    "zypper",
    "pacman",
    "flatpak",
    "toolbox",
    "distrobox",
    "port",
];

const PACKAGE_READS: &[&str] = &[
    "search",
    "info",
    "list",
    "show",
    "provides",
    "repoquery",
    "status",
    "-q",
    "--query",
    "-qa",
    "-qi",
    "-ql",
    "-qf",
    "history",
    "check-update",
    "policy",
    "--version",
    "-V",
    "ps",
];

#[derive(Debug, Clone, PartialEq, Eq)]
enum Target {
    Path(String),
    /// Built at run time ($VAR, a substitution): where is not known.
    Unknown(String),
}

/// A word of a command: its text, and whether part of it is expanded when
/// it runs ($VAR, $(...), `...` outside single quotes).
#[derive(Debug, Clone, PartialEq, Eq)]
struct Word {
    text: String,
    dynamic: bool,
    /// An operator (;, &&, |, a redirection...), not a word.
    op: bool,
}

/// What a `$( ... )` runs: its command, or, for an arithmetic `$(( ...
/// ))`, the commands substituted in its expression.
fn substitution(text: String, inner: &mut Vec<String>) {
    if text.starts_with('(') {
        // `$((a + 1))` is arithmetic when the paren it opens closes last;
        // `$((cd x; ls) )` is a subshell's command.
        let mut depth = 0;
        let mut closes = None;
        for (at, c) in text.char_indices() {
            match c {
                '(' => depth += 1,
                ')' => {
                    depth -= 1;
                    if depth == 0 {
                        closes = Some(at);
                        break;
                    }
                }
                _ => {}
            }
        }
        if closes == Some(text.len() - 1) {
            let (_, nested) = tokenize(&text[1..text.len() - 1]);
            inner.extend(nested);
            return;
        }
    }
    inner.push(text);
}

/// The words of a command line, and the commands substituted in it (to
/// be judged too).
fn tokenize(line: &str) -> (Vec<Word>, Vec<String>) {
    let chars: Vec<char> = line.chars().collect();
    let mut words = Vec::new();
    let mut inner = Vec::new();
    let mut current = String::new();
    let mut dynamic = false;
    let mut started = false;
    // A here-document's delimiter, and whether it was quoted (its body
    // then taken as it is, else expanded).
    let mut heredocs: Vec<(String, bool)> = Vec::new();
    let mut want_heredoc = false;
    let mut quoted = false;
    let mut i = 0;
    let push = |words: &mut Vec<Word>,
                current: &mut String,
                dynamic: &mut bool,
                started: &mut bool,
                want_heredoc: &mut bool,
                heredocs: &mut Vec<(String, bool)>,
                quoted: &mut bool| {
        if *started {
            if *want_heredoc {
                heredocs.push((current.clone(), *quoted));
                *want_heredoc = false;
            }
            words.push(Word {
                text: std::mem::take(current),
                dynamic: *dynamic,
                op: false,
            });
        }
        *dynamic = false;
        *started = false;
        *quoted = false;
    };
    // The text of a $( ... ) or ` ... ` from `start` (after its opening),
    // and the index after its closing.
    let balanced = |from: usize, backtick: bool| -> (String, usize) {
        let mut depth = 1;
        let mut j = from;
        let mut quote: Option<char> = None;
        while j < chars.len() {
            let c = chars[j];
            match quote {
                Some(q) => {
                    if c == q {
                        quote = None;
                    } else if c == '\\' && q == '"' {
                        j += 1;
                    }
                }
                None => {
                    if backtick && c == '`' {
                        return (chars[from..j].iter().collect(), j + 1);
                    }
                    match c {
                        '\\' => j += 1,
                        '\'' | '"' => quote = Some(c),
                        '(' if !backtick => depth += 1,
                        ')' if !backtick => {
                            depth -= 1;
                            if depth == 0 {
                                return (chars[from..j].iter().collect(), j + 1);
                            }
                        }
                        _ => {}
                    }
                }
            }
            j += 1;
        }
        (chars[from..].iter().collect(), chars.len())
    };
    while i < chars.len() {
        let c = chars[i];
        match c {
            '\n' => {
                push(
                    &mut words,
                    &mut current,
                    &mut dynamic,
                    &mut started,
                    &mut want_heredoc,
                    &mut heredocs,
                    &mut quoted,
                );
                words.push(Word {
                    text: ";".into(),
                    dynamic: false,
                    op: true,
                });
                i += 1;
                // A here-document's lines are its text, not commands; but
                // an unquoted delimiter's body is expanded: what its
                // $(...) and backticks run is judged.
                for (delimiter, quoted) in std::mem::take(&mut heredocs) {
                    let start = i;
                    let mut end_of_body = chars.len();
                    loop {
                        let line_start = i;
                        let end = chars[i..].iter().position(|c| *c == '\n').map(|p| p + i);
                        let line: String = chars[i..end.unwrap_or(chars.len())].iter().collect();
                        i = end.map(|e| e + 1).unwrap_or(chars.len());
                        if line.trim() == delimiter {
                            end_of_body = line_start;
                            break;
                        }
                        if i >= chars.len() {
                            break;
                        }
                    }
                    if !quoted {
                        let mut j = start;
                        while j < end_of_body {
                            match chars[j] {
                                '\\' => j += 2,
                                '$' if chars.get(j + 1) == Some(&'(') => {
                                    let (text, next) = balanced(j + 2, false);
                                    substitution(text, &mut inner);
                                    j = next;
                                }
                                '`' => {
                                    let (text, next) = balanced(j + 1, true);
                                    inner.push(text);
                                    j = next;
                                }
                                _ => j += 1,
                            }
                        }
                    }
                }
            }
            ' ' | '\t' => {
                push(
                    &mut words,
                    &mut current,
                    &mut dynamic,
                    &mut started,
                    &mut want_heredoc,
                    &mut heredocs,
                    &mut quoted,
                );
                i += 1;
            }
            '\\' => {
                if let Some(next) = chars.get(i + 1)
                    && *next != '\n'
                {
                    current.push(*next);
                    started = true;
                    quoted = true;
                }
                i += 2;
            }
            '\'' => {
                let end = chars[i + 1..]
                    .iter()
                    .position(|c| *c == '\'')
                    .map(|p| p + i + 1);
                let end = end.unwrap_or(chars.len());
                current.extend(&chars[i + 1..end]);
                started = true;
                quoted = true;
                i = end + 1;
            }
            '"' => {
                started = true;
                quoted = true;
                i += 1;
                while i < chars.len() && chars[i] != '"' {
                    match chars[i] {
                        '\\' => {
                            if let Some(next) = chars.get(i + 1) {
                                current.push(*next);
                            }
                            i += 2;
                        }
                        '$' if chars.get(i + 1) == Some(&'(') => {
                            let (text, next) = balanced(i + 2, false);
                            substitution(text, &mut inner);
                            dynamic = true;
                            i = next;
                        }
                        '`' => {
                            let (text, next) = balanced(i + 1, true);
                            inner.push(text);
                            dynamic = true;
                            i = next;
                        }
                        '$' => {
                            dynamic = true;
                            current.push('$');
                            i += 1;
                        }
                        other => {
                            current.push(other);
                            i += 1;
                        }
                    }
                }
                i += 1;
            }
            '$' if chars.get(i + 1) == Some(&'(') => {
                let (text, next) = balanced(i + 2, false);
                substitution(text, &mut inner);
                dynamic = true;
                started = true;
                i = next;
            }
            '`' => {
                let (text, next) = balanced(i + 1, true);
                inner.push(text);
                dynamic = true;
                started = true;
                i = next;
            }
            '$' => {
                dynamic = true;
                started = true;
                current.push('$');
                i += 1;
            }
            ';' | '&' | '|' | '(' | ')' | '<' | '>' => {
                // `2>` and `&>`: the number or & goes with the operator.
                let fd =
                    started && !dynamic && current.chars().all(|c| c.is_ascii_digit()) && c == '>';
                if fd {
                    current.clear();
                    started = false;
                } else {
                    push(
                        &mut words,
                        &mut current,
                        &mut dynamic,
                        &mut started,
                        &mut want_heredoc,
                        &mut heredocs,
                        &mut quoted,
                    );
                }
                let mut op = String::from(c);
                let mut j = i + 1;
                while j < chars.len() && ";&|<>".contains(chars[j]) && op.len() < 3 {
                    // `>&2`, `&&`, `||`, `>>`, `<<`, `<<-`, `&>`, `|&`.
                    if (op == ";" && chars[j] != ';')
                        || (op == "|" && chars[j] != '|' && chars[j] != '&')
                    {
                        break;
                    }
                    op.push(chars[j]);
                    j += 1;
                }
                if op == "<<" && chars.get(j) == Some(&'-') {
                    op.push('-');
                    j += 1;
                }
                // <( and >(: a process substitution's command.
                if (op == "<" || op == ">") && chars.get(j) == Some(&'(') {
                    let (text, next) = balanced(j + 1, false);
                    inner.push(text);
                    words.push(Word {
                        text: "<(...)".into(),
                        dynamic: true,
                        op: false,
                    });
                    i = next;
                    continue;
                }
                if op == "<<" || op == "<<-" {
                    want_heredoc = true;
                }
                words.push(Word {
                    text: op,
                    dynamic: false,
                    op: true,
                });
                i = j;
            }
            _ => {
                current.push(c);
                started = true;
                i += 1;
            }
        }
    }
    push(
        &mut words,
        &mut current,
        &mut dynamic,
        &mut started,
        &mut want_heredoc,
        &mut heredocs,
        &mut quoted,
    );
    (words, inner)
}

const SEPARATORS: &[&str] = &[";", "&&", "||", "|", "&", "|&", "(", ")", ";;"];

fn is_redirect(op: &str) -> bool {
    op.starts_with('>') || op.starts_with("&>") || op == "<" || op.starts_with("<<") || op == "<>"
}

/// Shell keywords that open or go on with a compound command: the command
/// after them is judged as any other.
const KEYWORDS: &[&str] = &[
    "if", "then", "else", "elif", "fi", "do", "done", "while", "until", "esac", "{", "}", "!",
];

/// Programs that change only the files they are given or the folder they
/// run in, and run no other program: run alone in its folders, the files
/// they name judged as writes (a compressor's output lands beside its
/// input). Any other program the policy does not know is asked, in its
/// home too, as it may write anywhere, run anything or reach the network
/// (`python3 -c`, `node -e`, `nc`, `socat`, `rclone`, `make`...).
const KNOWN_LOCAL: &[&str] = &[
    "gzip", "gunzip", "bzip2", "bunzip2", "xz", "unxz", "zstd", "unzstd", "lz4", "unlz4",
    "dos2unix", "unix2dos", "split", "csplit",
];

/// Reading commands whose arguments xargs may give from what it reads:
/// none has an option that writes or runs a program.
const XARGS_SAFE: &[&str] = &[
    "cat",
    "head",
    "tail",
    "wc",
    "grep",
    "egrep",
    "fgrep",
    "ls",
    "stat",
    "file",
    "du",
    "md5sum",
    "sha1sum",
    "sha256sum",
    "sha512sum",
    "echo",
    "basename",
    "dirname",
    "realpath",
    "readlink",
    "test",
    "[",
    "true",
    "false",
    "strings",
];

/// The name a `NAME=value` word sets, when it is one.
fn assignment_name(word: &str) -> Option<&str> {
    let (name, _) = word.split_once('=')?;
    let valid = !name.is_empty()
        && !name.starts_with(|c: char| c.is_ascii_digit())
        && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_');
    valid.then_some(name)
}

/// Whether a variable changes which programs run or what they load
/// (`PATH`, `LD_PRELOAD`, a pager or an editor, git's own...).
fn steers_programs(name: &str) -> bool {
    const NAMES: &[&str] = &[
        "PATH",
        "BASH_ENV",
        "ENV",
        "IFS",
        "PS4",
        "PROMPT_COMMAND",
        "SHELLOPTS",
        "BASHOPTS",
        "HOME",
        "XDG_CONFIG_HOME",
        "ZDOTDIR",
        "PAGER",
        "MANPAGER",
        "MANOPT",
        "BROWSER",
        "EDITOR",
        "VISUAL",
        "LESSOPEN",
        "LESSCLOSE",
        "SSH_ASKPASS",
        "SUDO_ASKPASS",
        "PERL5OPT",
        "PERL5LIB",
        "PERLLIB",
        "PYTHONPATH",
        "PYTHONSTARTUP",
        "PYTHONHOME",
        "NODE_OPTIONS",
        "NODE_PATH",
        "RUBYOPT",
        "RUBYLIB",
        "CURL_HOME",
        "WGETRC",
        "TMPDIR",
        "RIPGREP_CONFIG_PATH",
        "TAR_OPTIONS",
        "CLAUDE_CONFIG_DIR",
    ];
    NAMES.contains(&name)
        || name.starts_with("LD_")
        || name.starts_with("DYLD_")
        || name.starts_with("GIT_")
}

/// A word as the shell reads it again: quoted unless built at run time.
fn shell_word(word: &Word) -> String {
    if word.dynamic {
        word.text.clone()
    } else {
        format!("'{}'", word.text.replace('\'', r"'\''"))
    }
}

/// An argument of a command: an option (`-o`, `--output`) with the value
/// it takes, or an operand.
#[derive(Debug, Clone)]
enum Arg {
    Opt(String, Option<Word>),
    Operand(Word),
}

/// A command's arguments, short option clusters split (`-sLo file` is
/// `-s`, `-L`, `-o file`): a letter of `short_values` takes the rest of
/// its cluster, else the next word; a long option of `long_values` the
/// next word unless written `--name=value`.
fn parse_args(args: &[Word], short_values: &str, long_values: &[&str]) -> Vec<Arg> {
    let mut out = Vec::new();
    let mut ended = false;
    let mut i = 0;
    while i < args.len() {
        let word = &args[i];
        let t = word.text.as_str();
        if ended || t == "-" || !t.starts_with('-') {
            out.push(Arg::Operand(word.clone()));
            i += 1;
            continue;
        }
        if t == "--" {
            ended = true;
            i += 1;
            continue;
        }
        let value_of = |text: &str| Word {
            text: text.to_owned(),
            dynamic: word.dynamic,
            op: false,
        };
        if t.starts_with("--") {
            match t.split_once('=') {
                Some((name, value)) => out.push(Arg::Opt(name.to_owned(), Some(value_of(value)))),
                None if long_values.contains(&t) => {
                    out.push(Arg::Opt(t.to_owned(), args.get(i + 1).cloned()));
                    i += 1;
                }
                None => out.push(Arg::Opt(t.to_owned(), None)),
            }
            i += 1;
            continue;
        }
        for (k, letter) in t.char_indices().skip(1) {
            if short_values.contains(letter) {
                let rest = &t[k + letter.len_utf8()..];
                let value = if rest.is_empty() {
                    i += 1;
                    args.get(i).cloned()
                } else {
                    Some(value_of(rest))
                };
                out.push(Arg::Opt(format!("-{letter}"), value));
                break;
            }
            out.push(Arg::Opt(format!("-{letter}"), None));
        }
        i += 1;
    }
    out
}

/// The value of the first of `names` given (`Some(None)` for one without
/// a value).
fn option<'w>(parsed: &'w [Arg], names: &[&str]) -> Option<&'w Option<Word>> {
    parsed.iter().find_map(|arg| match arg {
        Arg::Opt(name, value) if names.contains(&name.as_str()) => Some(value),
        _ => None,
    })
}

fn operands(parsed: &[Arg]) -> Vec<&Word> {
    parsed
        .iter()
        .filter_map(|arg| match arg {
            Arg::Operand(word) => Some(word),
            Arg::Opt(..) => None,
        })
        .collect()
}

/// The operands of a command whose options are single words, those of
/// `values` followed by their value.
fn operands_after<'w>(args: &'w [Word], values: &[&str]) -> Vec<&'w Word> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < args.len() {
        let t = args[i].text.as_str();
        if values.contains(&t) {
            i += 2;
            continue;
        }
        if !t.starts_with('-') || t == "-" {
            out.push(&args[i]);
        }
        i += 1;
    }
    out
}

/// `command` with each placeholder replaced by `path` (find's `{}`), and
/// the path put last when none is there and `append` says so (fd).
fn with_paths(command: &[Word], path: &Word, placeholders: &[&str], append: bool) -> Vec<Word> {
    let mut found = false;
    let mut words: Vec<Word> = command
        .iter()
        .map(|word| {
            let mut out = word.clone();
            for placeholder in placeholders {
                if out.text.contains(placeholder) {
                    out.text = out.text.replace(placeholder, &path.text);
                    out.dynamic |= path.dynamic;
                    found = true;
                }
            }
            out
        })
        .collect();
    if append && !found && !words.is_empty() {
        words.push(path.clone());
    }
    words
}

/// The command string a shell is given with `-c` (in a cluster too:
/// `-ec`, `-euc`), None when it runs a script or reads its input.
fn shell_command(args: &[Word]) -> Option<&Word> {
    let mut at = 0;
    let mut command = false;
    while at < args.len() {
        let t = args[at].text.as_str();
        if t == "--" {
            at += 1;
            break;
        }
        if (t.starts_with('-') || t.starts_with('+')) && t.len() > 1 && !t.starts_with("--") {
            if t[1..].contains('c') && t.starts_with('-') {
                command = true;
            }
            // `-o pipefail`: the option's name.
            if t[1..].ends_with('o') {
                at += 1;
            }
            at += 1;
            continue;
        }
        if t.starts_with("--") {
            at += 1;
            continue;
        }
        break;
    }
    command.then(|| args.get(at)).flatten()
}

/// Whether an awk program runs commands, writes files or reaches the
/// network (`system()`, a pipe, `print >`, `/inet`), or is read from a
/// file or loads extensions.
fn awk_acts(args: &[Word]) -> bool {
    static PIPE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(^|[^|])\|([^|]|$)").unwrap());
    static PRINT_TO: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"\bprintf?\b[^;{}\n]*>").unwrap());
    let mut program: Option<String> = None;
    let mut at = 0;
    while at < args.len() {
        let t = args[at].text.as_str();
        match t {
            "-f" | "--file" | "-i" | "--include" | "-l" | "--load" | "-E" | "--exec" | "-W" => {
                return true;
            }
            "-v" | "-F" | "--assign" | "--field-separator" => at += 2,
            "-e" | "--source" => {
                program = args.get(at + 1).map(|w| w.text.clone());
                at += 2;
            }
            "--" => {
                at += 1;
                break;
            }
            _ if t.starts_with("-f")
                || t.starts_with("-i")
                || t.starts_with("-l")
                || t.starts_with("-E")
                || t.starts_with("-W")
                || t.starts_with("--file")
                || t.starts_with("--include")
                || t.starts_with("--load")
                || t.starts_with("--exec")
                || t.starts_with("-o")
                || t.starts_with("--pretty-print")
                || t.starts_with("-p")
                || t.starts_with("--profile")
                || t.starts_with("-d")
                || t.starts_with("--dump-variables") =>
            {
                return true;
            }
            _ if t.starts_with('-') && t != "-" => at += 1,
            _ => break,
        }
    }
    let program = match program {
        Some(program) => program,
        None => match args.get(at) {
            Some(word) if word.dynamic => return true,
            Some(word) => word.text.clone(),
            None => return false,
        },
    };
    program.contains("system")
        || program.contains("/inet")
        || program.contains("@load")
        || program.contains("@include")
        || PIPE.is_match(&program)
        || PRINT_TO.is_match(&program)
}

/// Whether a sed script runs commands (`e`, the `e` flag of `s`) or
/// writes files (`w`, `W`, the `w` flag), as far as its text shows: an
/// `e` or a `w` outside the patterns of `s` and `y` and the addresses
/// counts, and so does one where brackets make the patterns unclear.
fn sed_script_acts(script: &str) -> bool {
    let chars: Vec<char> = script.chars().collect();
    let acting = |c: char| matches!(c, 'e' | 'w' | 'W');
    if script.contains('[') && chars.iter().any(|c| acting(*c)) {
        return true;
    }
    let mut i = 0;
    // Skips a delimited part from `i` (after its opening): false when it
    // does not close.
    let skip = |i: &mut usize, delimiter: char| -> bool {
        while *i < chars.len() {
            match chars[*i] {
                '\\' => *i += 2,
                c if c == delimiter => {
                    *i += 1;
                    return true;
                }
                _ => *i += 1,
            }
        }
        false
    };
    while i < chars.len() {
        let c = chars[i];
        match c {
            '\\' => {
                // `\%regex%`: an address with its own delimiter.
                let Some(&delimiter) = chars.get(i + 1) else {
                    return true;
                };
                i += 2;
                if !skip(&mut i, delimiter) {
                    return true;
                }
            }
            '/' => {
                i += 1;
                if !skip(&mut i, '/') {
                    return true;
                }
            }
            's' | 'y'
                if chars
                    .get(i + 1)
                    .is_some_and(|d| !d.is_alphanumeric() && !d.is_whitespace() && *d != '\\') =>
            {
                let delimiter = chars[i + 1];
                i += 2;
                if !skip(&mut i, delimiter) || !skip(&mut i, delimiter) {
                    return true;
                }
                if c == 's' {
                    while i < chars.len() && chars[i].is_alphanumeric() {
                        if acting(chars[i]) {
                            return true;
                        }
                        i += 1;
                    }
                }
            }
            c if acting(c) => return true,
            _ => i += 1,
        }
    }
    false
}

/// Whether exiftool writes (a tag set, an output file, a restore), or
/// runs code (`-if`, `-p` formats, `-config`, `${...}`), or reads its
/// arguments from a file.
fn exiftool_acts(args: &[Word]) -> bool {
    const PREFIXES: &[&str] = &[
        "-if",
        "-config",
        "-printformat",
        "-api",
        "-userparam",
        "-tagsfromfile",
        "-execute",
        "-geotag",
        "-geosync",
        "-geotime",
        "-overwrite_original",
        "-delete_original",
        "-restore_original",
        "-srcfile",
        "-stay_open",
        "-efile",
        "-textout",
        "-tagout",
        "-@",
    ];
    const EXACT: &[&str] = &[
        "-o", "-out", "-w", "-w!", "-w+", "-p", "-p-", "-W", "-W!", "-W+",
    ];
    args.iter().any(|w| {
        let lower = w.text.to_lowercase();
        lower.contains('=')
            || lower.contains("${")
            || EXACT.contains(&w.text.as_str())
            || PREFIXES.iter().any(|prefix| lower.starts_with(prefix))
    })
}

struct Policy<'a> {
    config: &'a CompanionAgentConfig,
    free: Vec<PathBuf>,
    /// The shell variables the command line being judged sets itself
    /// (`f=day/x.json`, `for f in proactive/*.md`): a path built from one
    /// of them lands where its values do.
    bindings: std::cell::RefCell<Vec<(String, Vec<String>)>>,
    /// The functions the line defines: calling one runs what was judged.
    functions: std::cell::RefCell<Vec<String>>,
    /// A symbolic link is made on the line (`ln -s`, `cp -s`).
    links: std::cell::Cell<bool>,
    /// The simple commands judged on the line.
    segments: std::cell::Cell<usize>,
    /// Claude Code's output folders of its sessions, resolved.
    output: Vec<PathBuf>,
}

/// A shell variable the line sets: `NAME=value` or `for NAME in values`.
static ASSIGNMENT: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?:^|[;&|(\s])([A-Za-z_][A-Za-z0-9_]*)=("[^"$`]*"|'[^']*'|[^\s;&|$`()]+)"#)
        .unwrap()
});
/// Arithmetic on the line: `$((...))`, `((...))`, `[[ ]]`, `let`, an
/// integer variable.
static ARITHMETIC: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"\(\(|\[\[|(^|[;&|(\s])let\s|\b(declare|typeset|local)\s+-[A-Za-z]*i").unwrap()
});
/// A substitution the shell does not run where it is written: in single
/// quotes, or with its `$` escaped.
static HIDDEN_SUBSTITUTION: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"'[^']*(\$\(|`)[^']*'|\\\$\(|\\`").unwrap());
static FOR_IN: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?:^|[;&|(\s])for\s+([A-Za-z_][A-Za-z0-9_]*)\s+in\s+([^;&|$`()]*?)\s*;"#).unwrap()
});
/// A path that starts with a shell variable: `$f.new`, `${f}/out`.
static LEADING_VAR: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^\$(?:\{([A-Za-z_][A-Za-z0-9_]*)\}|([A-Za-z_][A-Za-z0-9_]*))(.*)$").unwrap()
});

/// The variables `line` sets itself, each with the values it may take.
fn line_bindings(line: &str) -> Vec<(String, Vec<String>)> {
    let mut out: Vec<(String, Vec<String>)> = Vec::new();
    for caps in ASSIGNMENT.captures_iter(line) {
        let value = caps[2].trim_matches(['"', '\'']).to_owned();
        out.push((caps[1].to_owned(), vec![value]));
    }
    for caps in FOR_IN.captures_iter(line) {
        let values = caps[2]
            .split_whitespace()
            .map(|v| v.trim_matches(['"', '\'']).to_owned())
            .filter(|v| !v.is_empty())
            .collect::<Vec<_>>();
        if !values.is_empty() {
            out.push((caps[1].to_owned(), values));
        }
    }
    out
}

/// Where `path` lands: resolved part by part as the system does, each
/// link followed where it stands before a `..` after it is applied (a
/// `link/..` is the parent of the link's target, not the folder holding
/// the link), then the part that does not exist yet as written. The
/// existing part is then canonical (on Windows in its `\\?\` form).
fn resolved(path: &Path) -> PathBuf {
    resolve_parts(path, 0)
}

fn resolve_parts(path: &Path, depth: usize) -> PathBuf {
    let mut at = PathBuf::new();
    let mut missing = false;
    for part in path.components() {
        match part {
            Component::Prefix(_) | Component::RootDir => at.push(part),
            Component::CurDir => {}
            Component::ParentDir => {
                // `at` holds no link: its parent is the real one.
                at.pop();
            }
            Component::Normal(name) => {
                at.push(name);
                if missing {
                    continue;
                }
                match std::fs::symlink_metadata(&at) {
                    Ok(meta) if meta.file_type().is_symlink() => {
                        let Ok(target) = std::fs::read_link(&at) else {
                            continue;
                        };
                        if depth >= 40 {
                            // A loop: the system refuses it too.
                            missing = true;
                            continue;
                        }
                        at.pop();
                        at = resolve_parts(&at.join(target), depth + 1);
                        if std::fs::symlink_metadata(&at).is_err() {
                            missing = true;
                        }
                    }
                    Ok(_) => {}
                    Err(_) => missing = true,
                }
            }
        }
    }
    // Canonical from its longest existing part (a junction on Windows,
    // the `\\?\` form), the rest as it is.
    let mut existing = at.clone();
    let mut rest = Vec::new();
    loop {
        if let Ok(real) = existing.canonicalize() {
            let mut out = real;
            for part in rest.iter().rev() {
                out.push(part);
            }
            return out;
        }
        match (
            existing.file_name().map(|n| n.to_owned()),
            existing.parent(),
        ) {
            (Some(name), Some(parent)) => {
                rest.push(name);
                existing = parent.to_path_buf();
            }
            _ => return at,
        }
    }
}

/// The repository holding `path`, if any.
fn repository_of(path: &Path) -> Option<PathBuf> {
    let mut at = Some(path);
    while let Some(dir) = at {
        if dir.join(".git").exists() {
            return Some(dir.to_path_buf());
        }
        at = dir.parent();
    }
    None
}

/// Where Claude Code keeps the sessions of jobs working in `home`, and
/// with them a long tool result it saves to a file and tells the job to
/// read (`<config>/projects/<home with / and . as ->/<session>/tool-results`):
/// the job's own output, so free like its home. Under `CLAUDE_CONFIG_DIR`
/// when set, and under `~/.claude`.
pub fn harness_output_dirs(home: &Path) -> Vec<PathBuf> {
    let slug: String = home
        .to_string_lossy()
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' {
                c
            } else {
                '-'
            }
        })
        .collect();
    let mut configs = Vec::new();
    if let Some(dir) = std::env::var_os("CLAUDE_CONFIG_DIR").filter(|d| !d.is_empty()) {
        configs.push(PathBuf::from(dir));
    }
    configs.push(user_home().join(".claude"));
    configs
        .into_iter()
        .map(|config| config.join("projects").join(&slug))
        .collect()
}

impl<'a> Policy<'a> {
    fn new(config: &'a CompanionAgentConfig) -> Self {
        let output = harness_output_dirs(&config.home);
        let free = std::iter::once(&config.home)
            .chain(config.scratch.iter())
            .chain(output.iter())
            .map(|dir| resolved(dir))
            .collect();
        let output = output.iter().map(|dir| resolved(dir)).collect();
        Self {
            output,
            config,
            free,
            bindings: Default::default(),
            functions: Default::default(),
            links: Default::default(),
            segments: Default::default(),
        }
    }

    /// The paths a word built at run time may land on, when it starts with
    /// a variable the line set itself and the rest adds no other one
    /// (`$f.new` after `for f in proactive/*.md`); None otherwise.
    fn bound_paths(&self, text: &str) -> Option<Vec<String>> {
        let caps = LEADING_VAR.captures(text)?;
        let name = caps.get(1).or(caps.get(2))?.as_str();
        let rest = caps.get(3).map_or("", |m| m.as_str());
        if rest.contains('$') || rest.contains('`') || rest.contains("..") {
            return None;
        }
        let bindings = self.bindings.borrow();
        let (_, values) = bindings.iter().rev().find(|(n, _)| n == name)?;
        let paths = values
            .iter()
            .map(|value| {
                // A glob's folder is where its matches are.
                let base = match value.find(['*', '?', '[']) {
                    Some(at) => match value[..at].rfind('/') {
                        Some(slash) => value[..=slash].to_owned() + "x",
                        None => "x".to_owned(),
                    },
                    None => value.clone(),
                };
                format!("{base}{rest}")
            })
            .collect::<Vec<_>>();
        (!paths.is_empty() && paths.iter().all(|p| !p.contains('$') && !p.contains("..")))
            .then_some(paths)
    }

    fn absolute(&self, text: &str, cwd: &Path) -> PathBuf {
        resolved(&self.unresolved(text, cwd))
    }

    /// `text` as a path from `cwd`, `~` and `$HOME` expanded, its links
    /// left as they are.
    fn unresolved(&self, text: &str, cwd: &Path) -> PathBuf {
        let home = user_home();
        let text = text
            .strip_prefix("$HOME")
            .map(|rest| format!("~{rest}"))
            .unwrap_or_else(|| text.to_owned());
        let path = expand_home(&text, &home);
        if path.is_absolute() {
            path
        } else {
            cwd.join(path)
        }
    }

    /// In its home or scratch folders, compared as resolved as they are
    /// (on Windows both in canonicalize's `\\?\` form).
    fn is_free(&self, path: &Path) -> bool {
        let path = resolved(path);
        self.free.iter().any(|dir| path.starts_with(dir))
    }

    /// A write, delete or change of `target`: allowed in its folders, else
    /// asked, as a change in another repository when one holds it.
    fn write_verdict(&self, target: &Target, cwd: &Path, what: &str) -> Verdict {
        match target {
            Target::Unknown(text) => {
                // Built from a variable the line set itself: where its
                // values land, its own folder writing alone.
                if let Some(paths) = self.bound_paths(text)
                    && paths.iter().all(|p| self.is_free(&self.absolute(p, cwd)))
                {
                    return paths.iter().fold(Verdict::Allow, |acc, p| {
                        acc.and(self.guard(&self.absolute(p, cwd), what))
                            .and(self.link_guard(&self.unresolved(p, cwd), what))
                    });
                }
                Verdict::Ask(format!(
                    "{what} a path only known when it runs: {}",
                    short(text)
                ))
            }
            Target::Path(text) => {
                // A glob's folder is where it writes.
                let text = match text.find(['*', '?', '[']) {
                    Some(at) => match text[..at].rfind('/') {
                        Some(slash) => text[..=slash].to_owned(),
                        None => ".".to_owned(),
                    },
                    None => text.clone(),
                };
                let unresolved = self.unresolved(&text, cwd);
                let path = resolved(&unresolved);
                if self.is_free(&path) {
                    return self
                        .guard(&path, what)
                        .and(self.link_guard(&unresolved, what));
                }
                let shown = path.to_string_lossy();
                if let Some(repo) = repository_of(&path) {
                    Verdict::Ask(format!(
                        "{what} {shown}, in the repository {}",
                        repo.to_string_lossy()
                    ))
                } else {
                    Verdict::Ask(format!("{what} {shown}, outside its home"))
                }
            }
        }
    }

    /// A write in its folders that is asked all the same: into a git
    /// folder (its hooks and settings run programs), or a harness's
    /// settings (`.claude/`, `.mcp.json`, `.maki/`), whose permissions,
    /// hooks or MCP servers would widen what it may do. Claude Code's own
    /// session output is no setting.
    fn guard(&self, path: &Path, what: &str) -> Verdict {
        let shown = path.to_string_lossy();
        let output = self.output.iter().any(|dir| path.starts_with(dir));
        let settings = path.components().any(|part| {
            let part = part.as_os_str();
            part == ".claude" || part == ".maki" || part == ".mcp.json"
        });
        if settings && !output {
            return Verdict::Ask(format!(
                "{what} {shown}, a harness's settings (they decide what it may do)"
            ));
        }
        if path.components().any(|part| part.as_os_str() == ".git") {
            return Verdict::Ask(format!(
                "{what} {shown}, in a repository's git folder (its hooks and settings run programs)"
            ));
        }
        Verdict::Allow
    }

    /// A write through a link, asked: a symbolic link may be pointed
    /// elsewhere before the write, a file with other names (a hard link)
    /// is changed where those are too.
    fn link_guard(&self, path: &Path, what: &str) -> Verdict {
        let Ok(meta) = std::fs::symlink_metadata(path) else {
            return Verdict::Allow;
        };
        let shown = path.to_string_lossy();
        if meta.file_type().is_symlink() {
            return Verdict::Ask(format!(
                "{what} {shown}, a link (where it lands may change)"
            ));
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            if meta.is_file() && meta.nlink() > 1 {
                return Verdict::Ask(format!(
                    "{what} {shown}, a file with other names that may be outside its home"
                ));
            }
        }
        Verdict::Allow
    }

    fn target(word: &Word) -> Target {
        if word.dynamic
            && (!word.text.starts_with("$HOME") || word.text["$HOME".len()..].contains('$'))
        {
            Target::Unknown(word.text.clone())
        } else {
            Target::Path(word.text.clone())
        }
    }

    /// A whole command line.
    fn command(&self, line: &str, cwd: &Path) -> Verdict {
        let mut verdict = Verdict::Allow;
        if ATTRIBUTION.is_match(line) && PUBLISHES_TEXT.is_match(line) {
            return Verdict::Never(
                "No Claude attribution or session link goes in commits, merge requests or issues."
                    .into(),
            );
        }
        // Arithmetic evaluates the text of the variables it names, and
        // their array subscripts run what they substitute: a substitution
        // kept from the shell by quotes is then run all the same.
        if ARITHMETIC.is_match(line) && HIDDEN_SUBSTITUTION.is_match(line) {
            verdict = Verdict::Ask(format!(
                "Run a command hidden in arithmetic: {}",
                short(line)
            ));
        }
        self.bindings.borrow_mut().extend(line_bindings(line));
        let (words, inner) = tokenize(line);
        for sub in &inner {
            verdict = verdict.and(self.command(sub, cwd));
        }
        let mut cwd = cwd.to_path_buf();
        let mut segment: Vec<Word> = Vec::new();
        let mut redirects: Vec<Word> = Vec::new();
        let mut pending_redirect: Option<String> = None;
        let flush = |segment: &mut Vec<Word>,
                     redirects: &mut Vec<Word>,
                     cwd: &mut PathBuf,
                     verdict: &mut Verdict| {
            let text = segment
                .iter()
                .map(|w| w.text.as_str())
                .collect::<Vec<_>>()
                .join(" ");
            if !segment.is_empty() {
                self.segments.set(self.segments.get() + 1);
                let found = self.segment(segment, cwd, &text);
                *verdict = std::mem::replace(verdict, Verdict::Allow).and(found);
            }
            for target in redirects.iter() {
                let found = self.write_verdict(&Self::target(target), cwd, "Write");
                *verdict = std::mem::replace(verdict, Verdict::Allow).and(found);
            }
            segment.clear();
            redirects.clear();
        };
        let mut words = words.into_iter().peekable();
        while let Some(word) = words.next() {
            if word.op {
                // `name() {`: a function's definition, its body judged
                // as the commands it holds.
                if word.text == "("
                    && segment.len() == 1
                    && redirects.is_empty()
                    && words.peek().is_some_and(|next| next.op && next.text == ")")
                {
                    words.next();
                    let name = segment.remove(0);
                    self.functions.borrow_mut().push(name.text);
                    continue;
                }
                if SEPARATORS.contains(&word.text.as_str()) {
                    flush(&mut segment, &mut redirects, &mut cwd, &mut verdict);
                } else if is_redirect(&word.text) {
                    pending_redirect = Some(word.text);
                }
                continue;
            }
            if let Some(op) = pending_redirect.take() {
                let writes = op.starts_with('>') || op.starts_with("&>") || op == "<>";
                let to_fd =
                    word.text.starts_with('&') || word.text.chars().all(|c| c.is_ascii_digit());
                let quiet = matches!(
                    word.text.as_str(),
                    "/dev/null" | "/dev/stdout" | "/dev/stderr" | "/dev/tty"
                );
                if writes && !to_fd && !quiet {
                    redirects.push(word);
                }
                continue;
            }
            segment.push(word);
        }
        flush(&mut segment, &mut redirects, &mut cwd, &mut verdict);
        verdict
    }

    /// One simple command (no operators), `cwd` changed by `cd`.
    fn segment(&self, words: &[Word], cwd: &mut PathBuf, text: &str) -> Verdict {
        for pattern in &self.config.never {
            if crate::companion::tools::matches_tool(pattern, text) {
                return Verdict::Never(format!("Your settings never allow: {}", short(text)));
            }
        }
        let mut found = self.builtin_kinds(words, cwd, text);
        if found == Verdict::Allow {
            for pattern in &self.config.ask {
                if crate::companion::tools::matches_tool(pattern, text) {
                    found = Verdict::Ask(format!("Run (your settings ask): {}", short(text)));
                }
            }
        }
        found
    }

    fn builtin_kinds(&self, words: &[Word], cwd: &mut PathBuf, text: &str) -> Verdict {
        let mut extra = Verdict::Allow;
        let mut at = 0;
        // Variable assignments, shell keywords, then wrappers and their
        // options.
        while at < words.len() {
            let word = &words[at].text;
            if let Some(name) = assignment_name(word) {
                extra = extra.and(self.sets_variable(name, text));
                at += 1;
                continue;
            }
            if KEYWORDS.contains(&word.as_str()) {
                at += 1;
                continue;
            }
            let name = Path::new(word)
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or(word);
            if name == "env" {
                return extra.and(self.env(&words[at + 1..], cwd, text));
            }
            if WRAPPERS.contains(&name) {
                at += 1;
                // Their options and values: -n 10, -u NAME, a duration.
                while at < words.len() {
                    let next = &words[at].text;
                    let value_option = matches!(
                        next.as_str(),
                        "-n" | "-u"
                            | "-c"
                            | "-s"
                            | "-k"
                            | "--signal"
                            | "--kill-after"
                            | "-o"
                            | "-e"
                            | "-i"
                    );
                    if value_option {
                        at += 2;
                    } else if next.starts_with('-')
                        || next.chars().next().is_some_and(|c| c.is_ascii_digit())
                    {
                        at += 1;
                    } else {
                        break;
                    }
                }
                continue;
            }
            break;
        }
        extra.and(self.program(&words[at..], cwd, text))
    }

    /// A variable the line sets (`NAME=value`, `export NAME`, `read
    /// NAME`): one that changes which program runs or what it loads is
    /// asked.
    fn sets_variable(&self, name: &str, text: &str) -> Verdict {
        if steers_programs(name) {
            Verdict::Ask(format!(
                "Run with {name} set, which changes what programs run: {}",
                short(text)
            ))
        } else {
            Verdict::Allow
        }
    }

    /// `env`'s options and assignments, then the command it runs: in the
    /// folder `-C` names, the string `-S` splits judged as a command line.
    fn env(&self, args: &[Word], cwd: &Path, text: &str) -> Verdict {
        let mut extra = Verdict::Allow;
        let mut dir: Option<PathBuf> = None;
        let mut split: Option<Word> = None;
        let mut at = 0;
        while at < args.len() && split.is_none() {
            let word = &args[at];
            let t = word.text.as_str();
            if t == "--" {
                at += 1;
                break;
            }
            if let Some(name) = assignment_name(t) {
                extra = extra.and(self.sets_variable(name, text));
                at += 1;
                continue;
            }
            if !t.starts_with('-') || t == "-" {
                break;
            }
            let value = |rest: &str, at: &mut usize| -> Option<Word> {
                if rest.is_empty() {
                    *at += 1;
                    args.get(*at).cloned()
                } else {
                    Some(Word {
                        text: rest.to_owned(),
                        dynamic: word.dynamic,
                        op: false,
                    })
                }
            };
            let mut chdir = None;
            if let Some(long) = t.strip_prefix("--") {
                let (option, attached) = match long.split_once('=') {
                    Some((option, rest)) => (option, Some(rest)),
                    None => (long, None),
                };
                let takes = matches!(option, "chdir" | "split-string" | "unset");
                let found = match attached {
                    Some(rest) => Some(Word {
                        text: rest.to_owned(),
                        dynamic: word.dynamic,
                        op: false,
                    }),
                    None if takes => value("", &mut at),
                    None => None,
                };
                match option {
                    "chdir" => chdir = found,
                    "split-string" => split = found,
                    _ => {}
                }
            } else {
                for (k, letter) in t.char_indices().skip(1) {
                    if matches!(letter, 'u' | 'C' | 'S') {
                        let found = value(&t[k + 1..], &mut at);
                        match letter {
                            'C' => chdir = found,
                            'S' => split = found,
                            _ => {}
                        }
                        break;
                    }
                }
            }
            if let Some(folder) = chdir {
                if folder.dynamic {
                    return Verdict::Ask(format!(
                        "Run in a folder only known when it runs: {}",
                        short(text)
                    ));
                }
                let base = dir.clone().unwrap_or_else(|| cwd.to_path_buf());
                dir = Some(self.absolute(&folder.text, &base));
            }
            at += 1;
        }
        let mut here = dir.unwrap_or_else(|| cwd.to_path_buf());
        if let Some(split) = split {
            if split.dynamic {
                return Verdict::Ask(format!(
                    "Run a command only known when it runs: {}",
                    short(text)
                ));
            }
            // The string's words, then the rest as they were.
            let line = std::iter::once(split.text.clone())
                .chain(args[at.min(args.len())..].iter().map(shell_word))
                .collect::<Vec<_>>()
                .join(" ");
            return extra.and(self.command(&line, &here));
        }
        extra.and(self.builtin_kinds(&args[at.min(args.len())..], &mut here, text))
    }

    /// The command after its prefixes.
    fn program(&self, words: &[Word], cwd: &mut PathBuf, text: &str) -> Verdict {
        let Some(first) = words.first() else {
            return Verdict::Allow;
        };
        if first.dynamic {
            return Verdict::Ask(format!(
                "Run a command only known when it runs: {}",
                short(text)
            ));
        }
        let program = first.text.as_str();
        let name = Path::new(program)
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or(program);
        let args = &words[1..];
        let positional: Vec<&Word> = args.iter().filter(|w| !w.text.starts_with('-')).collect();
        let has = |flag: &str| args.iter().any(|w| w.text == flag);
        let has_prefix = |prefix: &str| args.iter().any(|w| w.text.starts_with(prefix));
        let writes_all = |list: &[&Word], cwd: &Path, what: &str| {
            list.iter().fold(Verdict::Allow, |acc, w| {
                acc.and(self.write_verdict(&Self::target(w), cwd, what))
            })
        };
        let unknown = || self.unknown_program(name, cwd, text);
        match name {
            "cd" => {
                if args.iter().any(|w| w.text == "-") {
                    return Verdict::Ask(format!(
                        "Run in the folder it was in before: {}",
                        short(text)
                    ));
                }
                let target = positional.first().map(|w| w.text.as_str()).unwrap_or("~");
                if positional
                    .first()
                    .is_some_and(|w| w.dynamic && !w.text.starts_with("$HOME"))
                {
                    return Verdict::Ask(format!(
                        "Run in a folder only known when it runs: {}",
                        short(text)
                    ));
                }
                *cwd = self.absolute(target, cwd);
                Verdict::Allow
            }
            // The directory stack's folders are not followed.
            "pushd" | "popd" => Verdict::Ask(format!(
                "Change folders through the directory stack: {}",
                short(text)
            )),
            "for" | "select" => match positional.first() {
                Some(var) => self.sets_variable(&var.text, text),
                None => Verdict::Allow,
            },
            "case" => Verdict::Allow,
            "function" => {
                // `function name { body`: the body's first command.
                if let Some(name) = positional.first() {
                    self.functions.borrow_mut().push(name.text.clone());
                }
                match args.iter().position(|w| w.text == "{") {
                    Some(open) => self.builtin_kinds(&args[open + 1..], cwd, text),
                    None => Verdict::Allow,
                }
            }
            "export" | "declare" | "typeset" | "readonly" | "local" => positional
                .iter()
                .map(|w| w.text.split('=').next().unwrap_or(""))
                .fold(Verdict::Allow, |acc, var| {
                    acc.and(self.sets_variable(var, text))
                }),
            "read" => positional.iter().fold(Verdict::Allow, |acc, w| {
                acc.and(self.sets_variable(&w.text, text))
            }),
            "printf" => match args.windows(2).find(|pair| pair[0].text == "-v") {
                Some(pair) => self.sets_variable(&pair[1].text, text),
                None => Verdict::Allow,
            },
            "sudo" | "su" | "doas" | "pkexec" | "run0" => {
                Verdict::Ask(format!("Run as root: {}", short(text)))
            }
            "host-spawn" | "flatpak-spawn" | "distrobox-host-exec" => {
                Verdict::Ask(format!("Run on the host system: {}", short(text)))
            }
            "systemctl" | "loginctl" | "launchctl" | "service" => {
                let reads = [
                    "status",
                    "show",
                    "cat",
                    "is-active",
                    "is-enabled",
                    "is-failed",
                    "list-units",
                    "list-timers",
                    "list-unit-files",
                    "list-jobs",
                    "list-sessions",
                    "show-session",
                    "list",
                    "print",
                ];
                match positional.first() {
                    Some(sub) if reads.contains(&sub.text.as_str()) => Verdict::Allow,
                    None => Verdict::Allow,
                    _ => Verdict::Ask(format!("Change a system service: {}", short(text))),
                }
            }
            "crontab" if !has("-l") => {
                Verdict::Ask(format!("Change scheduled jobs: {}", short(text)))
            }
            "gsettings" | "dconf" | "defaults" | "sysctl" | "timedatectl" | "nmcli"
            | "resolvectl"
                if positional.first().is_some_and(|w| {
                    matches!(
                        w.text.as_str(),
                        "set"
                            | "write"
                            | "reset"
                            | "delete"
                            | "load"
                            | "set-time"
                            | "set-timezone"
                            | "connection"
                            | "device"
                            | "radio"
                            | "networking"
                    )
                }) || has("-w") =>
            {
                Verdict::Ask(format!("Change a system setting: {}", short(text)))
            }
            "date" if has("-s") || has_prefix("--set") => {
                Verdict::Ask(format!("Change the system: {}", short(text)))
            }
            "hostname" if !positional.is_empty() => {
                Verdict::Ask(format!("Change the system: {}", short(text)))
            }
            "journalctl"
                if args.iter().any(|w| {
                    let t = w.text.as_str();
                    t.starts_with("--vacuum")
                        || t.starts_with("--rotate")
                        || t.starts_with("--flush")
                        || t.starts_with("--sync")
                        || t.contains("relinquish-var")
                        || t.starts_with("--setup-keys")
                        || t.starts_with("--update-catalog")
                }) =>
            {
                Verdict::Ask(format!("Change the system's logs: {}", short(text)))
            }
            "ss" if has("-K") || has("--kill") => {
                Verdict::Ask(format!("Stop network connections: {}", short(text)))
            }
            _ if SYSTEM_PROGRAMS.contains(&name) || name.starts_with("mkfs") => {
                Verdict::Ask(format!("Change the system: {}", short(text)))
            }
            _ if PACKAGE_MANAGERS.contains(&name) => match positional.first() {
                Some(sub) if PACKAGE_READS.contains(&sub.text.as_str()) => Verdict::Allow,
                None if args
                    .iter()
                    .all(|w| PACKAGE_READS.contains(&w.text.as_str())) =>
                {
                    Verdict::Allow
                }
                _ => Verdict::Ask(format!(
                    "Install or change system software: {}",
                    short(text)
                )),
            },
            "cargo" | "go" | "gem" | "pipx" | "uv"
                if positional.first().is_some_and(|w| w.text == "install")
                    && !(name == "uv" && positional.get(1).is_some_and(|w| w.text != "tool")) =>
            {
                Verdict::Ask(format!("Install a program for the system: {}", short(text)))
            }
            "npm" | "pnpm" | "yarn" | "bun"
                if has("-g")
                    || has("--global")
                    || positional.first().is_some_and(|w| w.text == "global") =>
            {
                Verdict::Ask(format!("Install a program for the system: {}", short(text)))
            }
            "pip" | "pip3" | "python" | "python3"
                if args.iter().any(|w| w.text == "install")
                    && !self.is_free(&self.absolute(program, cwd))
                    && (has("--user") || !self.inside_venv(cwd))
                    && !program.contains('/') =>
            {
                Verdict::Ask(format!(
                    "Install Python packages for the system: {}",
                    short(text)
                ))
            }
            "kill" => {
                let targets: Vec<&&Word> = positional
                    .iter()
                    .filter(|w| !w.text.starts_with('-'))
                    .collect();
                let own = !targets.is_empty()
                    && targets
                        .iter()
                        .all(|w| w.text.starts_with('%') || w.text == "$!");
                if own || has("-l") || has("-L") {
                    Verdict::Allow
                } else {
                    Verdict::Ask(format!("Stop a process it did not start: {}", short(text)))
                }
            }
            "pkill" | "killall" | "xkill" | "skill" => {
                Verdict::Ask(format!("Stop a process it did not start: {}", short(text)))
            }
            _ if MAIL_PROGRAMS.contains(&name) => {
                Verdict::Ask(format!("Send a mail: {}", short(text)))
            }
            _ if MESSAGE_PROGRAMS.contains(&name) => {
                Verdict::Ask(format!("Send a message: {}", short(text)))
            }
            "ssh" | "mosh" | "et" => {
                Verdict::Ask(format!("Run a command on another machine: {}", short(text)))
            }
            // A name or a payload built at run time is data sent out.
            "ping" | "dig" | "host" | "nslookup" => {
                if args.iter().any(|w| w.dynamic) {
                    Verdict::Ask(format!(
                        "Reach the network with words only known when it runs: {}",
                        short(text)
                    ))
                } else {
                    Verdict::Allow
                }
            }
            "scp" | "rsync" | "sftp" => {
                let remote = positional.iter().any(|w| {
                    w.text
                        .split_once(':')
                        .is_some_and(|(host, _)| !host.is_empty() && !host.contains('/'))
                });
                if name == "sftp"
                    || remote && positional.last().is_some_and(|w| w.text.contains(':'))
                {
                    Verdict::Ask(format!("Copy files to another machine: {}", short(text)))
                } else if remote {
                    // From a machine to here.
                    positional
                        .last()
                        .map(|w| self.write_verdict(&Self::target(w), cwd, "Copy into"))
                        .unwrap_or(Verdict::Allow)
                } else {
                    let mut verdict = positional
                        .last()
                        .map(|w| self.write_verdict(&Self::target(w), cwd, "Copy into"))
                        .unwrap_or(Verdict::Allow);
                    if has("--delete") || has_prefix("--remove-source") {
                        verdict = verdict.and(writes_all(&positional, cwd, "Delete in"));
                    }
                    verdict
                }
            }
            "curl" => self.curl(args, cwd, text),
            "wget" => self.wget(args, cwd, text),
            "http" | "https" | "xh" => self.web_call(name, args, cwd, text),
            "git" => self.git(args, cwd, text),
            "gh" | "glab" | "tea" | "hub" => self.forge(name, args, cwd, text),
            "rm" | "rmdir" | "shred" | "unlink" | "trash" | "trash-put" | "gio" => {
                let list: Vec<&Word> = if name == "gio" {
                    if positional.first().is_some_and(|w| {
                        matches!(
                            w.text.as_str(),
                            "trash" | "remove" | "move" | "copy" | "rename" | "set"
                        )
                    }) {
                        positional[1..].to_vec()
                    } else {
                        Vec::new()
                    }
                } else {
                    positional.clone()
                };
                writes_all(&list, cwd, "Delete")
            }
            "mv" => writes_all(&positional, cwd, "Move"),
            "cp" | "install" | "ln" => self.copy_or_link(name, args, cwd),
            "touch" | "mkdir" | "tee" | "truncate" | "mkfifo" => {
                writes_all(&positional, cwd, "Write")
            }
            "chmod" | "chown" | "chgrp" | "setfacl" | "chattr" | "xattr" => {
                writes_all(positional.get(1..).unwrap_or(&[]), cwd, "Change")
            }
            "dd" => args
                .iter()
                .filter_map(|w| {
                    w.text.strip_prefix("of=").map(|path| Word {
                        text: path.to_owned(),
                        dynamic: w.dynamic,
                        op: false,
                    })
                })
                .fold(Verdict::Allow, |acc, w| {
                    acc.and(self.write_verdict(&Self::target(&w), cwd, "Overwrite"))
                }),
            "sed" | "gsed" => self.sed(args, cwd, text),
            "awk" | "gawk" | "mawk" | "nawk" | "busybox-awk" => {
                if awk_acts(args) {
                    Verdict::Ask(format!(
                        "Run an awk program that runs commands or writes files: {}",
                        short(text)
                    ))
                } else {
                    Verdict::Allow
                }
            }
            "sort" => {
                let parsed = parse_args(
                    args,
                    "kotST",
                    &[
                        "--key",
                        "--output",
                        "--field-separator",
                        "--buffer-size",
                        "--temporary-directory",
                        "--compress-program",
                        "--files0-from",
                        "--parallel",
                        "--batch-size",
                        "--sort",
                    ],
                );
                if option(&parsed, &["--compress-program"]).is_some() {
                    return Verdict::Ask(format!(
                        "Run a program to compress sort's files: {}",
                        short(text)
                    ));
                }
                self.option_writes(&parsed, &["-o", "--output"], cwd, "Write")
            }
            "uniq" => {
                let parsed = parse_args(
                    args,
                    "fsw",
                    &["--skip-fields", "--skip-chars", "--check-chars", "--group"],
                );
                match operands(&parsed).get(1) {
                    Some(out) => self.write_verdict(&Self::target(out), cwd, "Write"),
                    None => Verdict::Allow,
                }
            }
            "tree" => {
                let parsed = parse_args(
                    args,
                    "LPIoHT",
                    &[
                        "--charset",
                        "--filelimit",
                        "--timefmt",
                        "--sort",
                        "--gitfile",
                        "--infile",
                        "--hintro",
                        "--houtro",
                    ],
                );
                let mut verdict = self.option_writes(&parsed, &["-o"], cwd, "Write");
                if option(&parsed, &["-R"]).is_some() {
                    let dirs = operands(&parsed);
                    verdict = verdict.and(if dirs.is_empty() {
                        self.write_verdict(&Target::Path(".".into()), cwd, "Write in")
                    } else {
                        dirs.iter().fold(Verdict::Allow, |acc, w| {
                            acc.and(self.write_verdict(&Self::target(w), cwd, "Write in"))
                        })
                    });
                }
                verdict
            }
            "yq" => {
                let parsed = parse_args(
                    args,
                    "opIs",
                    &[
                        "--output-format",
                        "--input-format",
                        "--indent",
                        "--split-exp",
                        "--from-file",
                        "--expression",
                    ],
                );
                let mut verdict = Verdict::Allow;
                if option(&parsed, &["-s", "--split-exp"]).is_some() {
                    verdict = self.write_verdict(&Target::Path(".".into()), cwd, "Write in");
                }
                if option(&parsed, &["-i", "--inplace"]).is_some() {
                    let mut files = operands(&parsed);
                    if files.first().is_some_and(|w| {
                        matches!(w.text.as_str(), "eval" | "e" | "eval-all" | "ea")
                    }) {
                        files.remove(0);
                    }
                    if option(&parsed, &["--from-file", "--expression"]).is_none()
                        && !files.is_empty()
                    {
                        files.remove(0);
                    }
                    verdict = verdict.and(files.iter().fold(Verdict::Allow, |acc, w| {
                        acc.and(self.write_verdict(&Self::target(w), cwd, "Edit"))
                    }));
                }
                verdict
            }
            "man" => {
                let runs = args.iter().any(|w| {
                    let t = w.text.as_str();
                    t.starts_with("-P")
                        || t.starts_with("-H")
                        || t.starts_with("-C")
                        || t.starts_with("--pager")
                        || t.starts_with("--html")
                        || t.starts_with("--config-file")
                });
                if runs {
                    Verdict::Ask(format!("Run man with another program: {}", short(text)))
                } else {
                    Verdict::Allow
                }
            }
            "exiftool" => {
                if exiftool_acts(args) {
                    Verdict::Ask(format!(
                        "Change files or run code with exiftool: {}",
                        short(text)
                    ))
                } else {
                    Verdict::Allow
                }
            }
            "pdftotext" => {
                let files = operands_after(
                    args,
                    &[
                        "-f", "-l", "-r", "-x", "-y", "-W", "-H", "-enc", "-eol", "-opw", "-upw",
                        "-fixed",
                    ],
                );
                match files.get(1) {
                    Some(out) if out.text != "-" => {
                        self.write_verdict(&Self::target(out), cwd, "Write")
                    }
                    _ => Verdict::Allow,
                }
            }
            "xxd" => {
                let files = operands_after(
                    args,
                    &[
                        "-c",
                        "-g",
                        "-l",
                        "-o",
                        "-s",
                        "-n",
                        "-cols",
                        "-len",
                        "-seek",
                        "-groupsize",
                        "-offset",
                        "-name",
                    ],
                );
                match files.get(1) {
                    Some(out) if out.text != "-" => {
                        self.write_verdict(&Self::target(out), cwd, "Write")
                    }
                    _ => Verdict::Allow,
                }
            }
            "base64" | "iconv" => {
                let parsed = parse_args(
                    args,
                    "ofti",
                    &["--output", "--from-code", "--to-code", "--input"],
                );
                self.option_writes(&parsed, &["-o", "--output"], cwd, "Write")
            }
            "rg" if args
                .iter()
                .any(|w| w.text == "--pre" || w.text.starts_with("--pre=")) =>
            {
                Verdict::Ask(format!("Run a program on each file: {}", short(text)))
            }
            "mktemp" => {
                let parsed = parse_args(args, "p", &["--tmpdir", "--suffix"]);
                if option(&parsed, &["-u", "--dry-run"]).is_some() {
                    return Verdict::Allow;
                }
                let template = operands(&parsed).first().map(|w| (*w).clone());
                let dir = option(&parsed, &["-p", "--tmpdir"]).and_then(|v| v.clone());
                match (dir, template) {
                    (Some(dir), _) => {
                        let mut dir = dir;
                        dir.text.push_str("/x");
                        self.write_verdict(&Self::target(&dir), cwd, "Write")
                    }
                    (None, Some(template))
                        if template.text.contains('/') && option(&parsed, &["-t"]).is_none() =>
                    {
                        self.write_verdict(&Self::target(&template), cwd, "Write")
                    }
                    _ => self.write_verdict(
                        &Target::Path(std::env::temp_dir().join("x").to_string_lossy().into()),
                        cwd,
                        "Write",
                    ),
                }
            }
            _ if KNOWN_LOCAL.contains(&name) => {
                // In its folders, its files judged as the writes they are
                // (a compressor's output beside its input, a split's
                // pieces); its standard output alone changes nothing.
                let to_stdout = args.iter().any(|w| {
                    let t = w.text.as_str();
                    matches!(t, "--stdout" | "--to-stdout" | "--test" | "--list")
                        || (t.starts_with('-')
                            && !t.starts_with("--")
                            && t[1..].chars().any(|c| matches!(c, 'c' | 't' | 'l')))
                });
                if to_stdout && name != "split" && name != "csplit" {
                    return Verdict::Allow;
                }
                self.in_folder(cwd, text)
                    .and(writes_all(&positional, cwd, "Change"))
            }
            "patch" => self.write_verdict(&Target::Path(".".into()), cwd, "Patch files in"),
            "tar" | "bsdtar" | "unzip" | "7z" | "unrar" => {
                let dir = args
                    .windows(2)
                    .find(|pair| {
                        matches!(pair[0].text.as_str(), "-C" | "--directory" | "-d" | "-o")
                    })
                    .map(|pair| Self::target(&pair[1]))
                    .unwrap_or_else(|| Target::Path(".".into()));
                // tar's mode: its first word ("xzf", "-xzf") or a short
                // option cluster.
                let cluster = |letter: char| {
                    args.iter().enumerate().any(|(i, w)| {
                        let t = w.text.as_str();
                        (t.starts_with('-') && !t.starts_with("--") && t.contains(letter))
                            || (i == 0 && !t.starts_with('-') && t.contains(letter))
                    })
                };
                let tar = name == "tar" || name == "bsdtar";
                // A program run on the archive: --to-command, --use-compress-program,
                // --checkpoint-action, --info-script, -I, -F.
                if tar
                    && args.iter().any(|w| {
                        let t = w.text.as_str();
                        t.starts_with("--to-command")
                            || t.starts_with("--use-compress-program")
                            || t.starts_with("--checkpoint-action")
                            || t.starts_with("--info-script")
                            || t.starts_with("--new-volume-script")
                            || t.starts_with("--rsh-command")
                            || t == "-I"
                            || t == "-F"
                    })
                {
                    return Verdict::Ask(format!("Run a program on an archive: {}", short(text)));
                }
                let extracts = !tar || has("--extract") || has("--get") || cluster('x');
                let creates = tar && (has("--create") || cluster('c'));
                let mut verdict = if extracts {
                    self.write_verdict(&dir, cwd, "Unpack into")
                } else {
                    Verdict::Allow
                };
                if creates {
                    let file = args.iter().position(|w| {
                        w.text == "-f"
                            || w.text == "--file"
                            || (!w.text.starts_with("--") && w.text.ends_with('f'))
                    });
                    if let Some(file) = file.and_then(|at| args.get(at + 1)) {
                        verdict =
                            verdict.and(self.write_verdict(&Self::target(file), cwd, "Write"));
                    }
                }
                verdict
            }
            "find" => self.find(args, cwd, text),
            "fd" | "fdfind" => self.fd(args, cwd, text),
            "xargs" => self.xargs(args, cwd, text),
            "parallel" => Verdict::Ask(format!(
                "Run commands on words only known when it runs: {}",
                short(text)
            )),
            "bash" | "sh" | "zsh" | "dash" | "fish" | "ksh" => match shell_command(args) {
                Some(script) if script.dynamic => {
                    Verdict::Ask(format!("Run text built when it runs: {}", short(text)))
                }
                Some(script) => self.command(&script.text, cwd),
                None => Verdict::Ask(format!("Run a shell script: {}", short(text))),
            },
            "eval" => Verdict::Ask(format!("Run text built when it runs: {}", short(text))),
            "source" | "." => Verdict::Ask(format!("Run a shell script: {}", short(text))),
            _ if READ_ONLY.contains(&name) => Verdict::Allow,
            _ if self.functions.borrow().iter().any(|f| f == name) => Verdict::Allow,
            _ => unknown(),
        }
    }

    /// cp, install and ln: where they write; a link made on the line is
    /// noted, a hard link to a file outside its folders asked.
    fn copy_or_link(&self, name: &str, args: &[Word], cwd: &Path) -> Verdict {
        let positional: Vec<&Word> = args.iter().filter(|w| !w.text.starts_with('-')).collect();
        let explicit = args
            .windows(2)
            .find(|pair| pair[0].text == "-t" || pair[0].text == "--target-directory")
            .map(|pair| &pair[1]);
        let target = explicit.or_else(|| positional.last().copied());
        let mut verdict = target
            .map(|w| self.write_verdict(&Self::target(w), cwd, "Overwrite"))
            .unwrap_or(Verdict::Allow);
        let short_has = |letter: char| {
            args.iter().any(|w| {
                let t = w.text.as_str();
                t.starts_with('-') && !t.starts_with("--") && t[1..].contains(letter)
            })
        };
        let (symbolic, hard) = match name {
            "ln" => {
                let symbolic = short_has('s') || args.iter().any(|w| w.text == "--symbolic");
                (symbolic, !symbolic)
            }
            "cp" => (
                short_has('s') || args.iter().any(|w| w.text == "--symbolic-link"),
                short_has('l') || args.iter().any(|w| w.text == "--link"),
            ),
            _ => (false, false),
        };
        if symbolic {
            self.links.set(true);
        }
        if hard {
            let sources: Vec<&&Word> = positional
                .iter()
                .filter(|w| explicit.is_some() || !std::ptr::eq(**w, *positional.last().unwrap()))
                .collect();
            for source in sources {
                let path = self.absolute(&source.text, cwd);
                if source.dynamic || !self.is_free(&path) {
                    verdict = verdict.and(Verdict::Ask(format!(
                        "Link to {}, outside its home",
                        path.to_string_lossy()
                    )));
                }
            }
        }
        verdict
    }

    /// sed: a script that runs commands (`e`) or writes files (`w`), or one
    /// read from a file, is asked; `-i` edits its files.
    fn sed(&self, args: &[Word], cwd: &Path, text: &str) -> Verdict {
        let parsed = parse_args(args, "efl", &["--expression", "--file", "--line-length"]);
        if option(&parsed, &["-f", "--file"]).is_some() {
            return Verdict::Ask(format!("Run a sed script from a file: {}", short(text)));
        }
        let mut scripts: Vec<&Word> = parsed
            .iter()
            .filter_map(|arg| match arg {
                Arg::Opt(name, Some(value)) if name == "-e" || name == "--expression" => {
                    Some(value)
                }
                _ => None,
            })
            .collect();
        let mut files = operands(&parsed);
        if scripts.is_empty() && !files.is_empty() {
            scripts.push(files.remove(0));
        }
        // A script built at run time may hold anything.
        if scripts
            .iter()
            .any(|script| script.dynamic || sed_script_acts(&script.text))
        {
            return Verdict::Ask(format!(
                "Run a sed script that runs commands or writes files: {}",
                short(text)
            ));
        }
        let in_place = args.iter().any(|w| {
            let t = w.text.as_str();
            t.starts_with("--in-place")
                || (t.starts_with('-') && !t.starts_with("--") && t.contains('i'))
        });
        if !in_place {
            return Verdict::Allow;
        }
        files.iter().fold(Verdict::Allow, |acc, w| {
            acc.and(self.write_verdict(&Self::target(w), cwd, "Edit"))
        })
    }

    /// The writes of options naming a file (`-o FILE`).
    fn option_writes(&self, parsed: &[Arg], names: &[&str], cwd: &Path, what: &str) -> Verdict {
        parsed
            .iter()
            .filter_map(|arg| match arg {
                Arg::Opt(name, value) if names.contains(&name.as_str()) => Some(value),
                _ => None,
            })
            .fold(Verdict::Allow, |acc, value| {
                acc.and(match value {
                    Some(file) if file.text != "-" => {
                        self.write_verdict(&Self::target(file), cwd, what)
                    }
                    Some(_) => Verdict::Allow,
                    None => Verdict::Ask(format!("{what} a file it does not name")),
                })
            })
    }

    /// find: what its actions do, under its roots: `-delete` deletes
    /// there, `-fprint` and the like write their file, the command of
    /// `-exec`, `-execdir`, `-ok` and `-okdir` is judged on those paths.
    fn find(&self, args: &[Word], cwd: &Path, text: &str) -> Verdict {
        let mut at = 0;
        // -H, -L, -P, -D debugopts, -Olevel come before the roots.
        while at < args.len() {
            match args[at].text.as_str() {
                "-H" | "-L" | "-P" => at += 1,
                "-D" => at += 2,
                t if t.starts_with("-O") => at += 1,
                _ => break,
            }
        }
        let roots: Vec<Word> = args[at..]
            .iter()
            .take_while(|w| !w.text.starts_with('-') && w.text != "(" && w.text != "!")
            .cloned()
            .collect();
        at += roots.len();
        let roots = if roots.is_empty() {
            vec![Word {
                text: ".".into(),
                dynamic: false,
                op: false,
            }]
        } else {
            roots
        };
        let mut verdict = Verdict::Allow;
        while at < args.len() {
            let t = args[at].text.as_str();
            match t {
                "-delete" => {
                    for root in &roots {
                        verdict = verdict.and(self.write_verdict(
                            &Self::target(root),
                            cwd,
                            "Delete files under",
                        ));
                    }
                    at += 1;
                }
                "-fprint" | "-fprint0" | "-fls" | "-fprintf" => {
                    verdict = verdict.and(match args.get(at + 1) {
                        Some(file) => self.write_verdict(&Self::target(file), cwd, "Write"),
                        None => Verdict::Allow,
                    });
                    at += if t == "-fprintf" { 3 } else { 2 };
                }
                "-exec" | "-execdir" | "-ok" | "-okdir" => {
                    let end = args[at + 1..]
                        .iter()
                        .position(|w| w.text == ";" || w.text == "+")
                        .map(|p| p + at + 1)
                        .unwrap_or(args.len());
                    let command = &args[at + 1..end];
                    for root in &roots {
                        let words = with_paths(command, root, &["{}"], false);
                        let mut dir = if t.ends_with("dir") {
                            if root.dynamic {
                                verdict = verdict.and(Verdict::Ask(format!(
                                    "Run in a folder only known when it runs: {}",
                                    short(text)
                                )));
                            }
                            self.absolute(&root.text, cwd)
                        } else {
                            cwd.to_path_buf()
                        };
                        verdict = verdict.and(self.builtin_kinds(&words, &mut dir, text));
                    }
                    at = end + 1;
                }
                _ => at += 1,
            }
        }
        verdict
    }

    /// fd: its `-x` and `-X` command judged on its search paths.
    fn fd(&self, args: &[Word], cwd: &Path, text: &str) -> Verdict {
        let exec = args
            .iter()
            .position(|w| matches!(w.text.as_str(), "-x" | "--exec" | "-X" | "--exec-batch"));
        let Some(exec) = exec else {
            return Verdict::Allow;
        };
        let values = [
            "-e",
            "--extension",
            "-t",
            "--type",
            "-E",
            "--exclude",
            "-d",
            "--max-depth",
            "--min-depth",
            "--exact-depth",
            "-S",
            "--size",
            "-c",
            "--color",
            "-j",
            "--threads",
            "--changed-within",
            "--changed-before",
            "-o",
            "--owner",
            "--max-results",
            "--base-directory",
            "--search-path",
            "--path-separator",
            "--ignore-file",
        ];
        let before = &args[..exec];
        let mut operands = Vec::new();
        let mut paths = Vec::new();
        let mut base = cwd.to_path_buf();
        let mut i = 0;
        while i < before.len() {
            let t = before[i].text.as_str();
            if values.contains(&t) {
                if let Some(value) = before.get(i + 1) {
                    if t == "--search-path" {
                        paths.push(value.clone());
                    } else if t == "--base-directory" {
                        base = self.absolute(&value.text, cwd);
                    }
                }
                i += 2;
            } else {
                if !t.starts_with('-') {
                    operands.push(before[i].clone());
                }
                i += 1;
            }
        }
        paths.extend(operands.into_iter().skip(1));
        if paths.is_empty() {
            paths.push(Word {
                text: ".".into(),
                dynamic: false,
                op: false,
            });
        }
        let end = args[exec + 1..]
            .iter()
            .position(|w| w.text == ";")
            .map(|p| p + exec + 1)
            .unwrap_or(args.len());
        let command = &args[exec + 1..end];
        let mut verdict = Verdict::Allow;
        for path in &paths {
            let words = with_paths(command, path, &["{}", "{/}", "{//}", "{.}", "{/.}"], true);
            verdict = verdict.and(self.builtin_kinds(&words, &mut base.clone(), text));
        }
        verdict
    }

    /// xargs: its command judged, then, as it gets words it reads, asked
    /// unless it is a reading command those words cannot turn into a write.
    fn xargs(&self, args: &[Word], cwd: &Path, text: &str) -> Verdict {
        let mut at = 0;
        while at < args.len() {
            let t = args[at].text.as_str();
            if t == "--" {
                at += 1;
                break;
            }
            if !t.starts_with('-') || t == "-" {
                break;
            }
            if let Some(long) = t.strip_prefix("--") {
                let separate = matches!(
                    long,
                    "arg-file"
                        | "delimiter"
                        | "max-args"
                        | "max-procs"
                        | "max-chars"
                        | "process-slot-var"
                );
                at += if separate { 2 } else { 1 };
                continue;
            }
            let mut skip = 1;
            for (k, letter) in t.char_indices().skip(1) {
                if "adEILnPs".contains(letter) {
                    if t.len() == k + 1 {
                        skip = 2;
                    }
                    break;
                }
                if "eil".contains(letter) {
                    break;
                }
            }
            at += skip;
        }
        let command = &args[at.min(args.len())..];
        let Some(first) = command.first() else {
            return Verdict::Allow;
        };
        let inner = self.builtin_kinds(command, &mut cwd.to_path_buf(), text);
        let name = Path::new(&first.text)
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or(&first.text);
        if XARGS_SAFE.contains(&name) && !first.dynamic {
            inner
        } else {
            inner.and(Verdict::Ask(format!(
                "Run on paths only known when it runs: {}",
                short(text)
            )))
        }
    }

    /// Whether `cwd` has a Python virtual environment active or near.
    fn inside_venv(&self, cwd: &Path) -> bool {
        std::env::var_os("VIRTUAL_ENV").is_some()
            || cwd.join(".venv").exists()
            || cwd.join("venv").exists()
    }

    /// A program the policy does not know: it may run anything, write
    /// anywhere or reach the network, so it is asked, in its home too.
    fn unknown_program(&self, name: &str, cwd: &Path, text: &str) -> Verdict {
        if !self.is_free(cwd) {
            return self.in_folder(cwd, text);
        }
        Verdict::Ask(format!(
            "Run {name}, a program that may act outside its home: {}",
            short(text)
        ))
    }

    /// A program of [`KNOWN_LOCAL`]: run alone in its folders, asked
    /// elsewhere (it may change the repository or folder it runs in).
    fn in_folder(&self, cwd: &Path, text: &str) -> Verdict {
        if self.is_free(cwd) {
            return Verdict::Allow;
        }
        match repository_of(cwd) {
            Some(repo) => Verdict::Ask(format!(
                "Run in the repository {}: {}",
                repo.to_string_lossy(),
                short(text)
            )),
            None => Verdict::Ask(format!(
                "Run in {}, outside its home: {}",
                cwd.to_string_lossy(),
                short(text)
            )),
        }
    }

    /// curl: data sent (a body, a form, an upload, a method other than GET
    /// or HEAD, a config file, mail, FTP commands) is asked; what it saves
    /// is a write.
    fn curl(&self, args: &[Word], cwd: &Path, text: &str) -> Verdict {
        let parsed = parse_args(
            args,
            "AbcCdDeEFHKmoPQrtTuUwxXYyz",
            &[
                "--data",
                "--data-raw",
                "--data-binary",
                "--data-urlencode",
                "--data-ascii",
                "--form",
                "--form-string",
                "--upload-file",
                "--json",
                "--output",
                "--output-dir",
                "--request",
                "--header",
                "--user",
                "--user-agent",
                "--referer",
                "--cookie",
                "--cookie-jar",
                "--config",
                "--max-time",
                "--proxy",
                "--range",
                "--write-out",
                "--dump-header",
                "--trace",
                "--trace-ascii",
                "--stderr",
                "--libcurl",
                "--etag-save",
                "--etag-compare",
                "--hsts",
                "--alt-svc",
                "--mail-rcpt",
                "--mail-from",
                "--mail-auth",
                "--quote",
                "--url",
                "--connect-timeout",
                "--retry",
                "--cacert",
                "--cert",
                "--key",
                "--resolve",
                "--connect-to",
                "--url-query",
                "--variable",
                "--telnet-option",
            ],
        );
        let sends = parsed.iter().any(|arg| match arg {
            Arg::Opt(name, value) => {
                let n = name.as_str();
                matches!(n, "-d" | "-F" | "-T" | "-K" | "-Q" | "-t" | "--config")
                    || n.starts_with("--data")
                    || n.starts_with("--form")
                    || n.starts_with("--json")
                    || n.starts_with("--upload")
                    || n.starts_with("--post")
                    || n.starts_with("--mail-rcpt")
                    || n.starts_with("--mail-from")
                    || n.starts_with("--quote")
                    || n.starts_with("--expand-")
                    || n.starts_with("--telnet")
                    || ((n == "-X" || n == "--request")
                        && value.as_ref().is_none_or(|m| {
                            let m = m.text.to_uppercase();
                            m != "GET" && m != "HEAD"
                        }))
            }
            Arg::Operand(_) => false,
        });
        if sends {
            return Verdict::Ask(format!("Send data to a website: {}", short(text)));
        }
        let mut verdict = self.option_writes(
            &parsed,
            &[
                "-o",
                "--output",
                "-D",
                "--dump-header",
                "-c",
                "--cookie-jar",
                "--trace",
                "--trace-ascii",
                "--stderr",
                "--libcurl",
                "--etag-save",
                "--hsts",
                "--alt-svc",
            ],
            cwd,
            "Download into",
        );
        if let Some(Some(dir)) = option(&parsed, &["--output-dir"]) {
            verdict = verdict.and(self.write_verdict(&Self::target(dir), cwd, "Download into"));
        } else if option(&parsed, &["-O", "--remote-name", "--remote-name-all"]).is_some() {
            verdict =
                verdict.and(self.write_verdict(&Target::Path(".".into()), cwd, "Download into"));
        }
        verdict
    }

    /// wget: a body, a method other than GET or HEAD, wgetrc commands or a
    /// config file are asked; where it saves (and logs) is a write.
    fn wget(&self, args: &[Word], cwd: &Path, text: &str) -> Verdict {
        let parsed = parse_args(
            args,
            "OoaPeitTwUQlARDXIB",
            &[
                "--output-document",
                "--output-file",
                "--append-output",
                "--directory-prefix",
                "--execute",
                "--input-file",
                "--post-data",
                "--post-file",
                "--body-data",
                "--body-file",
                "--method",
                "--config",
                "--header",
                "--user-agent",
                "--tries",
                "--timeout",
                "--wait",
                "--level",
                "--accept",
                "--reject",
                "--domains",
            ],
        );
        let sends = parsed.iter().any(|arg| match arg {
            Arg::Opt(name, value) => {
                let n = name.as_str();
                matches!(n, "-e" | "--execute" | "--config")
                    || n.starts_with("--post")
                    || n.starts_with("--body")
                    || (n == "--method"
                        && value.as_ref().is_none_or(|m| {
                            let m = m.text.to_uppercase();
                            m != "GET" && m != "HEAD"
                        }))
            }
            Arg::Operand(_) => false,
        });
        if sends {
            return Verdict::Ask(format!("Send data to a website: {}", short(text)));
        }
        let mut verdict = self.option_writes(
            &parsed,
            &["-o", "--output-file", "-a", "--append-output"],
            cwd,
            "Write",
        );
        let document = option(&parsed, &["-O", "--output-document"]);
        let prefix = option(&parsed, &["-P", "--directory-prefix"]);
        verdict = verdict.and(match (document, prefix) {
            (Some(Some(file)), _) if file.text == "-" => Verdict::Allow,
            (Some(Some(file)), _) => self.write_verdict(&Self::target(file), cwd, "Download into"),
            (_, Some(Some(dir))) => self.write_verdict(&Self::target(dir), cwd, "Download into"),
            _ => self.write_verdict(&Target::Path(".".into()), cwd, "Download into"),
        });
        verdict
    }

    /// httpie and xh: a method that writes, data items or a form are sent;
    /// `-o` writes its file.
    fn web_call(&self, name: &str, args: &[Word], cwd: &Path, text: &str) -> Verdict {
        let sends = args.iter().enumerate().any(|(i, w)| {
            let t = w.text.as_str();
            let next = args.get(i + 1).map(|n| n.text.to_uppercase());
            matches!(
                t,
                "-d" | "--data"
                    | "--data-raw"
                    | "--data-binary"
                    | "--data-urlencode"
                    | "-F"
                    | "--form"
                    | "--form-string"
                    | "-T"
                    | "--upload-file"
                    | "--json"
                    | "--raw"
            ) || t.starts_with("--data")
                || t.starts_with("--raw")
                || ((t == "-X" || t == "--request" || t == "--method")
                    && next.is_some_and(|m| m != "GET" && m != "HEAD"))
                || t.starts_with("--method=") && !t.to_uppercase().ends_with("GET")
                || (i == 0
                    && matches!(
                        t.to_uppercase().as_str(),
                        "POST" | "PUT" | "PATCH" | "DELETE"
                    ))
                || t.contains(":=")
                || t.contains("=@")
                || t.contains("@") && !t.starts_with('-') && !t.contains("://") && i > 0
                || (t.contains('=') && !t.starts_with('-') && !t.contains("://"))
        });
        let _ = name;
        if sends {
            return Verdict::Ask(format!("Send data to a website: {}", short(text)));
        }
        let output = args
            .windows(2)
            .find(|pair| matches!(pair[0].text.as_str(), "-o" | "--output"))
            .map(|pair| &pair[1]);
        match output {
            Some(file) if file.text != "-" && file.text != "/dev/null" => {
                self.write_verdict(&Self::target(file), cwd, "Download into")
            }
            _ => Verdict::Allow,
        }
    }

    fn git(&self, args: &[Word], cwd: &Path, text: &str) -> Verdict {
        let mut repo = cwd.to_path_buf();
        let mut extra = Verdict::Allow;
        let mut at = 0;
        // Its own settings, another git folder or worktree, other git
        // programs: they decide what runs.
        let configured = || {
            Verdict::Ask(format!(
                "Run git with its settings, folders or programs changed: {}",
                short(text)
            ))
        };
        while at < args.len() {
            let t = args[at].text.as_str();
            match t {
                "-C" => {
                    if let Some(dir) = args.get(at + 1) {
                        if dir.dynamic {
                            return Verdict::Ask(format!(
                                "Change a repository only known when it runs: {}",
                                short(text)
                            ));
                        }
                        repo = self.absolute(&dir.text, &repo);
                    }
                    at += 2;
                }
                "-c" | "--git-dir" | "--work-tree" | "--config-env" => {
                    extra = extra.and(configured());
                    at += 2;
                }
                "--namespace" | "--super-prefix" | "--attr-source" => at += 2,
                _ if t.starts_with("--exec-path")
                    || t.starts_with("--git-dir=")
                    || t.starts_with("--work-tree=")
                    || t.starts_with("--config-env=")
                    || (t.starts_with("-c") && t.len() > 2) =>
                {
                    extra = extra.and(configured());
                    at += 1;
                }
                flag if flag.starts_with('-') => at += 1,
                _ => break,
            }
        }
        let Some(sub) = args.get(at).map(|w| w.text.as_str()) else {
            return extra;
        };
        let rest = &args[(at + 1).min(args.len())..];
        let rest_has = |flag: &str| rest.iter().any(|w| w.text == flag);
        let rest_option = |names: &[&str]| {
            rest.iter().any(|w| {
                names.iter().any(|name| {
                    w.text == *name
                        || (name.starts_with("--") && w.text.starts_with(&format!("{name}=")))
                        || (!name.starts_with("--")
                            && w.text.starts_with(name)
                            && w.text.len() > name.len())
                })
            })
        };
        let positional: Vec<&Word> = rest.iter().filter(|w| !w.text.starts_with('-')).collect();
        // A repository its folders hold whose hooks or settings run
        // programs was not made by git alone (an archive, a copy).
        if (GIT_READ.contains(&sub) || GIT_LOCAL.contains(&sub))
            && let Some(why) = self.repository_runs_programs(&repo)
        {
            extra = extra.and(Verdict::Ask(format!(
                "Run git in a repository whose {why}: {}",
                short(text)
            )));
        }
        let verdict = match sub {
            "worktree" if positional.first().is_some_and(|w| w.text == "prune") => {
                Verdict::Never("Git worktrees are never pruned.".into())
            }
            "push" => {
                let force = rest.iter().any(|w| {
                    let t = w.text.as_str();
                    t == "-f"
                        || t == "--force"
                        || t.starts_with("--force-with-lease")
                        || t == "--force-if-includes"
                        || t == "--mirror"
                        || (t.starts_with('-') && !t.starts_with("--") && t.contains('f'))
                        || (!t.starts_with('-') && t.starts_with('+'))
                });
                if force {
                    Verdict::Never("Force pushes are never done.".into())
                } else {
                    Verdict::Ask(format!("Push to a remote: {}", short(text)))
                }
            }
            "worktree" if positional.first().is_some_and(|w| w.text == "list") => Verdict::Allow,
            "branch" => {
                let writes = rest.iter().any(|w| {
                    matches!(
                        w.text.as_str(),
                        "-d" | "-D"
                            | "-m"
                            | "-M"
                            | "-c"
                            | "-C"
                            | "-f"
                            | "--delete"
                            | "--move"
                            | "--copy"
                            | "--force"
                            | "-u"
                            | "--set-upstream-to"
                            | "--unset-upstream"
                            | "--edit-description"
                    )
                }) || (!positional.is_empty()
                    && !rest_has("--list")
                    && !rest_has("-l")
                    && !rest.iter().any(|w| {
                        w.text.starts_with("--contains")
                            || w.text.starts_with("--merged")
                            || w.text.starts_with("--no-merged")
                            || w.text.starts_with("--points-at")
                            || w.text.starts_with("--format")
                            || w.text.starts_with("--sort")
                    }));
                if writes {
                    self.repo_change(&repo, text)
                } else {
                    Verdict::Allow
                }
            }
            "tag" => {
                if positional.is_empty()
                    || rest_has("-l")
                    || rest_has("--list")
                    || rest.iter().any(|w| {
                        w.text.starts_with("--contains") || w.text.starts_with("--points-at")
                    }) && positional.is_empty()
                {
                    Verdict::Allow
                } else {
                    self.message_file(rest, &repo, text)
                        .and(self.repo_change(&repo, text))
                }
            }
            "remote" => match positional.first().map(|w| w.text.as_str()) {
                None | Some("show") | Some("get-url") => Verdict::Allow,
                _ => self.repo_change(&repo, text),
            },
            "config" => {
                let reads = rest.iter().any(|w| {
                    matches!(
                        w.text.as_str(),
                        "--get"
                            | "--get-all"
                            | "--get-regexp"
                            | "--get-urlmatch"
                            | "--list"
                            | "-l"
                            | "--show-origin"
                            | "--show-scope"
                            | "get"
                            | "list"
                    )
                });
                let writes = rest.iter().any(|w| {
                    matches!(
                        w.text.as_str(),
                        "--unset"
                            | "--unset-all"
                            | "--add"
                            | "--replace-all"
                            | "--remove-section"
                            | "--rename-section"
                            | "-e"
                            | "--edit"
                            | "set"
                            | "unset"
                            | "rename-section"
                            | "remove-section"
                            | "edit"
                    )
                });
                // A value names programs as often as not (core.pager,
                // core.hooksPath, alias.*, filters): any change is asked.
                if !writes && (reads || positional.len() == 1) {
                    Verdict::Allow
                } else {
                    Verdict::Ask(format!("Change git's settings: {}", short(text)))
                }
            }
            "stash"
                if positional
                    .first()
                    .is_some_and(|w| w.text == "list" || w.text == "show") =>
            {
                Verdict::Allow
            }
            "notes"
                if positional
                    .first()
                    .is_none_or(|w| w.text == "list" || w.text == "show") =>
            {
                Verdict::Allow
            }
            "submodule"
                if positional
                    .first()
                    .is_none_or(|w| w.text == "status" || w.text == "summary") =>
            {
                Verdict::Allow
            }
            "submodule" if positional.first().is_some_and(|w| w.text == "foreach") => {
                Verdict::Ask(format!("Run a command in each submodule: {}", short(text)))
            }
            "clone"
                if rest_option(&[
                    "-u",
                    "--upload-pack",
                    "-c",
                    "--config",
                    "--template",
                    "--separate-git-dir",
                ]) =>
            {
                configured()
            }
            "clone" => {
                let operands = operands_after(
                    rest,
                    &[
                        "-b",
                        "--branch",
                        "-o",
                        "--origin",
                        "--depth",
                        "-j",
                        "--jobs",
                        "--reference",
                        "--reference-if-able",
                        "--filter",
                        "--shallow-since",
                        "--shallow-exclude",
                        "--server-option",
                        "--bundle-uri",
                        "--revision",
                    ],
                );
                let dest = if operands.len() >= 2 {
                    Self::target(operands[operands.len() - 1])
                } else {
                    let url = operands.first().map(|w| w.text.as_str()).unwrap_or("");
                    let name = url
                        .trim_end_matches('/')
                        .rsplit(['/', ':'])
                        .next()
                        .unwrap_or("repo")
                        .trim_end_matches(".git");
                    Target::Path(name.to_owned())
                };
                self.write_verdict(&dest, &repo, "Clone into")
            }
            "init" if rest_option(&["--template", "--separate-git-dir"]) => configured(),
            "init" => {
                let dest = positional
                    .first()
                    .map(|w| Self::target(w))
                    .unwrap_or_else(|| Target::Path(".".into()));
                self.write_verdict(&dest, &repo, "Make a repository in")
            }
            "fetch" | "pull" | "ls-remote" if rest_option(&["--upload-pack", "-u"]) => configured(),
            "archive" if rest_option(&["--exec", "--remote"]) => configured(),
            "difftool" if rest_option(&["-x", "--extcmd", "-t", "--tool", "-g", "--gui"]) => {
                configured()
            }
            "difftool" => Verdict::Ask(format!("Run a diff program: {}", short(text))),
            "grep" if rest_option(&["-O", "--open-files-in-pager"]) => configured(),
            "rebase" if rest_option(&["-x", "--exec"]) => {
                Verdict::Ask(format!("Run a command at each commit: {}", short(text)))
            }
            "bisect" if positional.first().is_some_and(|w| w.text == "run") => {
                Verdict::Ask(format!("Run a command at each commit: {}", short(text)))
            }
            "commit" => self
                .message_file(rest, &repo, text)
                .and(self.repo_change(&repo, text)),
            _ if GIT_READ.contains(&sub) => {
                // `git diff --output=FILE`, `git log --output FILE`.
                match rest.iter().enumerate().find_map(|(i, w)| {
                    match w.text.strip_prefix("--output") {
                        Some("") => rest.get(i + 1).cloned(),
                        Some(value) => value.strip_prefix('=').map(|v| Word {
                            text: v.to_owned(),
                            dynamic: w.dynamic,
                            op: false,
                        }),
                        None => None,
                    }
                }) {
                    Some(file) => self.write_verdict(&Self::target(&file), cwd, "Write"),
                    None => Verdict::Allow,
                }
            }
            "format-patch" | "archive" => {
                let out = rest.windows(2).find_map(|pair| {
                    matches!(
                        pair[0].text.as_str(),
                        "-o" | "--output-directory" | "--output"
                    )
                    .then(|| pair[1].clone())
                });
                match (out, sub) {
                    (Some(out), _) => self.write_verdict(&Self::target(&out), cwd, "Write"),
                    (None, "format-patch") => {
                        self.write_verdict(&Target::Path(".".into()), cwd, "Write")
                    }
                    _ => Verdict::Allow,
                }
            }
            "bundle" => match positional.first().map(|w| w.text.as_str()) {
                Some("create") => match positional.get(1) {
                    Some(file) => self.write_verdict(&Self::target(file), cwd, "Write"),
                    None => Verdict::Allow,
                },
                Some("unbundle") => self.repo_change(&repo, text),
                _ => Verdict::Allow,
            },
            "notes" => self
                .message_file(rest, &repo, text)
                .and(self.repo_change(&repo, text)),
            _ if GIT_LOCAL.contains(&sub) => self.repo_change(&repo, text),
            // An alias, send-email, send-pack, credential, lfs, a helper:
            // git runs another program for them.
            _ => Verdict::Ask(format!(
                "Run git {sub}, which may send, change settings or run other programs: {}",
                short(text)
            )),
        };
        extra.and(verdict)
    }

    /// A commit or tag message read from a file (`-F FILE`): Claude
    /// attribution in it is never published, and one not there yet (made
    /// by the same line) is asked.
    fn message_file(&self, rest: &[Word], repo: &Path, text: &str) -> Verdict {
        let mut verdict = Verdict::Allow;
        for (i, word) in rest.iter().enumerate() {
            let t = word.text.as_str();
            let file = match t {
                "-F" | "--file" => rest.get(i + 1).cloned(),
                _ if t.starts_with("--file=") => Some(Word {
                    text: t["--file=".len()..].to_owned(),
                    dynamic: word.dynamic,
                    op: false,
                }),
                _ if t.starts_with("-F") && t.len() > 2 => Some(Word {
                    text: t[2..].to_owned(),
                    dynamic: word.dynamic,
                    op: false,
                }),
                _ => None,
            };
            if let Some(file) = file {
                verdict = verdict.and(self.published_file(&file, repo, text));
            }
        }
        verdict
    }

    /// A file whose text is published (a commit message, a merge
    /// request's body): never with Claude attribution.
    fn published_file(&self, file: &Word, cwd: &Path, text: &str) -> Verdict {
        // Standard input: the line itself holds the text (a here-document),
        // judged with it.
        if file.text == "-" {
            return Verdict::Allow;
        }
        if file.dynamic {
            return Verdict::Ask(format!(
                "Publish the text of a file only known when it runs: {}",
                short(text)
            ));
        }
        match std::fs::read_to_string(self.absolute(&file.text, cwd)) {
            Ok(body) if ATTRIBUTION.is_match(&body) => Verdict::Never(
                "No Claude attribution or session link goes in commits, merge requests or issues."
                    .into(),
            ),
            Ok(_) => Verdict::Allow,
            Err(_) => Verdict::Ask(format!(
                "Publish the text of a file not there yet: {}",
                short(text)
            )),
        }
    }

    /// Why a repository its folders hold runs programs of its own: hooks
    /// that are not git's samples, or settings naming programs. Another
    /// repository is the user's own, its settings theirs.
    fn repository_runs_programs(&self, dir: &Path) -> Option<&'static str> {
        let repo = repository_of(dir)?;
        if !self.is_free(&repo) {
            return None;
        }
        let git = repo.join(".git");
        if !git.is_dir() {
            // A worktree's `.git` file points to a git folder anywhere.
            return Some("git folder is elsewhere");
        }
        if let Ok(entries) = std::fs::read_dir(git.join("hooks"))
            && entries
                .flatten()
                .any(|entry| !entry.file_name().to_string_lossy().ends_with(".sample"))
        {
            return Some("hooks run programs");
        }
        let config = std::fs::read_to_string(git.join("config")).unwrap_or_default();
        GIT_CONFIG_RUNS
            .is_match(&config)
            .then_some("settings run programs")
    }

    /// A change in the repository at `dir`.
    fn repo_change(&self, dir: &Path, text: &str) -> Verdict {
        if self.is_free(dir) {
            return Verdict::Allow;
        }
        let shown = repository_of(dir).unwrap_or_else(|| dir.to_path_buf());
        Verdict::Ask(format!(
            "Change the repository {}: {}",
            shown.to_string_lossy(),
            short(text)
        ))
    }

    fn forge(&self, name: &str, args: &[Word], cwd: &Path, text: &str) -> Verdict {
        let forge = if name == "glab" {
            "GitLab"
        } else if name == "tea" {
            "Gitea"
        } else {
            "GitHub"
        };
        let positional: Vec<&str> = args
            .iter()
            .filter(|w| !w.text.starts_with('-'))
            .map(|w| w.text.as_str())
            .collect();
        if positional.first() == Some(&"api") {
            let parsed = parse_args(
                args,
                "XfFHpqt",
                &[
                    "--method",
                    "--field",
                    "--raw-field",
                    "--input",
                    "--header",
                    "--preview",
                    "--jq",
                    "--template",
                    "--hostname",
                    "--cache",
                ],
            );
            let method = option(&parsed, &["-X", "--method"])
                .map(|value| value.as_ref().map(|m| m.text.to_uppercase()));
            let fields: Vec<Option<&Word>> = parsed
                .iter()
                .filter_map(|arg| match arg {
                    Arg::Opt(name, value)
                        if matches!(name.as_str(), "-f" | "-F" | "--field" | "--raw-field") =>
                    {
                        Some(value.as_ref())
                    }
                    _ => None,
                })
                .collect();
            let input = option(&parsed, &["--input"]).is_some();
            let graphql = operands(&parsed).iter().any(|w| w.text == "graphql");
            // A query read from a file or the input is not seen: it may be
            // a mutation.
            let hidden_query = input
                || fields
                    .iter()
                    .any(|value| value.is_none_or(|v| v.text.contains("=@") || v.dynamic));
            let graphql_mutation =
                graphql && (text.to_lowercase().contains("mutation") || hidden_query);
            let writes = match method {
                Some(Some(m)) if m == "GET" || m == "HEAD" => graphql_mutation,
                Some(_) => true,
                None if graphql => graphql_mutation,
                None => !fields.is_empty() || input,
            };
            return if writes {
                Verdict::Ask(format!("Send to {forge} as you: {}", short(text)))
            } else {
                Verdict::Allow
            };
        }
        // A body read from a file (`--body-file`, gh's `-F`): never with
        // Claude attribution.
        let mut body = Verdict::Allow;
        for (i, word) in args.iter().enumerate() {
            let t = word.text.as_str();
            let file = match t {
                "--body-file" | "-F" => args.get(i + 1).cloned(),
                _ => t.strip_prefix("--body-file=").map(|f| Word {
                    text: f.to_owned(),
                    dynamic: word.dynamic,
                    op: false,
                }),
            };
            if let Some(file) = file {
                body = body.and(self.published_file(&file, cwd, text));
            }
        }
        if matches!(body, Verdict::Never(_)) {
            return body;
        }
        if positional.first().is_some_and(|w| FORGE_CI.contains(w)) {
            return Verdict::Allow;
        }
        if positional.first() == Some(&"auth") || positional.first() == Some(&"config") {
            return match positional.get(1) {
                Some(&"status") | Some(&"get") | Some(&"list") | Some(&"token") | None => {
                    Verdict::Allow
                }
                _ => Verdict::Ask(format!(
                    "Change your {forge} login or settings: {}",
                    short(text)
                )),
            };
        }
        if positional
            .iter()
            .skip(1)
            .take(2)
            .any(|w| FORGE_WRITES.contains(w))
        {
            return Verdict::Ask(format!("Act on {forge} as you: {}", short(text)));
        }
        Verdict::Allow
    }
}

/// The policy as JSON for GET /api/voice/companion-agent: the settings
/// (with their defaults), the defaults alone, and the rules.
pub fn agent_settings_json(stored: Option<&Value>, data: &Path) -> Value {
    let mut out = Map::new();
    out.insert(
        "settings".into(),
        CompanionAgentConfig::from_value(stored, data).to_json(),
    );
    out.insert(
        "defaults".into(),
        CompanionAgentConfig::defaults(data).to_json(),
    );
    out.insert("rules".into(), policy_rules());
    out.insert(
        "harnesses".into(),
        roamgate_harness::kind::harnesses_json(HarnessUse::Companion),
    );
    Value::Object(out)
}

#[cfg(test)]
#[path = "agent/tests.rs"]
mod tests;
