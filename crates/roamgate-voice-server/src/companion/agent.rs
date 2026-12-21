//! The companion as a full agent (voice.json `companion_agent`): its tool
//! jobs get Claude Code's built-in tools (shell, files, web, subagents) in
//! a working directory of their own, and Roamgate decides each call those
//! tools make, by kind of action ([`classify`]), not the model:
//!
//! - allowed alone: reading anything; commands and file edits in its home
//!   and its scratch folders; web search and fetch; its own subagents;
//! - asked each time, with a one-line summary read back to the user (the
//!   held call of [`super::tools`]): anything public or sent as the user
//!   (git push, a merge request, an issue or a comment, a mail, a message,
//!   data posted to a site), money, deleting or overwriting files outside
//!   its home, changes inside another repository, sudo and system changes,
//!   stopping processes it did not start;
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
    None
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
            "Commands, notes and file edits in its home and scratch folders",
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
            Policy::new(config).command(command, &config.home)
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

/// Words in an MCP tool's name that mean it only reads: run alone by the
/// agent when the tool is in no list and nothing else in its name acts.
pub const READ_WORDS: [&str; 58] = [
    "get",
    "list",
    "search",
    "read",
    "find",
    "fetch",
    "query",
    "context",
    "status",
    "screenshot",
    "snapshot",
    "show",
    "view",
    "info",
    "describe",
    "count",
    "lookup",
    "check",
    "history",
    "inspect",
    "whoami",
    "recent",
    "saved",
    "top",
    "devices",
    "contacts",
    "messages",
    "message",
    "threads",
    "thread",
    "labels",
    "logs",
    "events",
    "calendar",
    "calendars",
    "homework",
    "grades",
    "timetable",
    "news",
    "rooms",
    "playlists",
    "items",
    "playing",
    "played",
    "children",
    "discussions",
    "discussion",
    "absences",
    "evaluations",
    "files",
    "content",
    "metadata",
    "permissions",
    "revisions",
    "chats",
    "receipts",
    "results",
    "text",
];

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
    if super::tools::writes_by_name(tool) {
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

/// Read-only commands: run anywhere.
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
    "tree",
    "which",
    "whereis",
    "type",
    "echo",
    "printf",
    "pwd",
    "date",
    "printenv",
    "uname",
    "id",
    "whoami",
    "hostname",
    "uptime",
    "ps",
    "free",
    "lsblk",
    "jq",
    "yq",
    "sort",
    "uniq",
    "cut",
    "tr",
    "awk",
    "diff",
    "cmp",
    "md5sum",
    "sha1sum",
    "sha256sum",
    "sha512sum",
    "base64",
    "xxd",
    "od",
    "strings",
    "realpath",
    "readlink",
    "dirname",
    "basename",
    "test",
    "[",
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
    "man",
    "help",
    "ping",
    "dig",
    "host",
    "nslookup",
    "ss",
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
    "journalctl",
    "lsof",
    "whatis",
    "zcat",
    "bzcat",
    "xzcat",
    "zgrep",
    "pdftotext",
    "exiftool",
    "identify",
    "ffprobe",
    "mediainfo",
    "w",
    "who",
    "last",
    "groups",
    "tty",
    "env",
    "set",
    "export",
    "unset",
    "local",
    "read",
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
    "env",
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

/// The words of a command line, and the commands substituted in it (to
/// be judged too).
fn tokenize(line: &str) -> (Vec<Word>, Vec<String>) {
    let chars: Vec<char> = line.chars().collect();
    let mut words = Vec::new();
    let mut inner = Vec::new();
    let mut current = String::new();
    let mut dynamic = false;
    let mut started = false;
    let mut heredocs: Vec<String> = Vec::new();
    let mut want_heredoc = false;
    let mut i = 0;
    let push = |words: &mut Vec<Word>,
                current: &mut String,
                dynamic: &mut bool,
                started: &mut bool,
                want_heredoc: &mut bool,
                heredocs: &mut Vec<String>| {
        if *started {
            if *want_heredoc {
                heredocs.push(current.clone());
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
                );
                words.push(Word {
                    text: ";".into(),
                    dynamic: false,
                    op: true,
                });
                i += 1;
                // A here-document's lines are its text, not commands.
                for delimiter in std::mem::take(&mut heredocs) {
                    loop {
                        let end = chars[i..].iter().position(|c| *c == '\n').map(|p| p + i);
                        let line: String = chars[i..end.unwrap_or(chars.len())].iter().collect();
                        i = end.map(|e| e + 1).unwrap_or(chars.len());
                        if line.trim() == delimiter || i >= chars.len() {
                            break;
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
                );
                i += 1;
            }
            '\\' => {
                if let Some(next) = chars.get(i + 1)
                    && *next != '\n'
                {
                    current.push(*next);
                    started = true;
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
                i = end + 1;
            }
            '"' => {
                started = true;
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
                            inner.push(text);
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
                inner.push(text);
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
    );
    (words, inner)
}

const SEPARATORS: &[&str] = &[";", "&&", "||", "|", "&", "|&", "(", ")", ";;"];

fn is_redirect(op: &str) -> bool {
    op.starts_with('>') || op.starts_with("&>") || op == "<" || op.starts_with("<<") || op == "<>"
}

struct Policy<'a> {
    config: &'a CompanionAgentConfig,
    free: Vec<PathBuf>,
    /// The shell variables the command line being judged sets itself
    /// (`f=day/x.json`, `for f in proactive/*.md`): a path built from one
    /// of them lands where its values do.
    bindings: std::cell::RefCell<Vec<(String, Vec<String>)>>,
}

/// A shell variable the line sets: `NAME=value` or `for NAME in values`.
static ASSIGNMENT: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?:^|[;&|(\s])([A-Za-z_][A-Za-z0-9_]*)=("[^"$`]*"|'[^']*'|[^\s;&|$`()]+)"#)
        .unwrap()
});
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

/// The longest existing part of `path` with its links resolved, then the
/// rest: where a write lands.
fn resolved(path: &Path) -> PathBuf {
    let mut normal = PathBuf::new();
    for part in path.components() {
        match part {
            Component::ParentDir => {
                normal.pop();
            }
            Component::CurDir => {}
            other => normal.push(other),
        }
    }
    let mut existing = normal.clone();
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
            _ => return normal,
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
        Self {
            config,
            free,
            bindings: Default::default(),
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
        let home = user_home();
        let text = text
            .strip_prefix("$HOME")
            .map(|rest| format!("~{rest}"))
            .unwrap_or_else(|| text.to_owned());
        let path = expand_home(&text, &home);
        let path = if path.is_absolute() {
            path
        } else {
            cwd.join(path)
        };
        resolved(&path)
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
                    return Verdict::Allow;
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
                let path = self.absolute(&text, cwd);
                if self.is_free(&path) {
                    return Verdict::Allow;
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
        for word in words {
            if word.op {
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
        let mut at = 0;
        // Variable assignments, then wrappers and their options.
        while at < words.len() {
            let word = &words[at].text;
            let assignment = word.split_once('=').is_some_and(|(name, _)| {
                !name.is_empty() && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
            });
            if assignment || word == "{" || word == "}" || word == "!" {
                at += 1;
                continue;
            }
            let name = Path::new(word)
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or(word);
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
                        || next.contains('=') && name == "env"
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
        let words = &words[at..];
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
        match name {
            "cd" | "pushd" => {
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
                if target != "-" {
                    *cwd = self.absolute(target, cwd);
                }
                Verdict::Allow
            }
            "popd" => Verdict::Allow,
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
            "curl" | "wget" | "http" | "https" | "xh" => self.web_call(name, args, cwd, text),
            "git" => self.git(args, cwd, text),
            "gh" | "glab" | "tea" | "hub" => self.forge(name, args, text),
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
            "cp" | "install" | "ln" => {
                let target = args
                    .windows(2)
                    .find(|pair| pair[0].text == "-t" || pair[0].text == "--target-directory")
                    .map(|pair| &pair[1])
                    .or_else(|| positional.last().copied());
                target
                    .map(|w| self.write_verdict(&Self::target(w), cwd, "Overwrite"))
                    .unwrap_or(Verdict::Allow)
            }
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
            "sed" | "perl"
                if has_prefix("--in-place")
                    || args.iter().any(|w| {
                        w.text.starts_with('-') && !w.text.starts_with("--") && w.text.contains('i')
                    }) =>
            {
                let scripted = has("-e") || has("-f") || has_prefix("--expression");
                let files = if scripted {
                    &positional[..]
                } else {
                    positional.get(1..).unwrap_or(&[])
                };
                writes_all(files, cwd, "Edit")
            }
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
            "patch" => self.write_verdict(&Target::Path(".".into()), cwd, "Patch files in"),
            "find" | "fd" => {
                let acts = args.iter().any(|w| {
                    matches!(
                        w.text.as_str(),
                        "-delete"
                            | "-exec"
                            | "-execdir"
                            | "-ok"
                            | "-okdir"
                            | "-fprint"
                            | "-x"
                            | "--exec"
                            | "-X"
                            | "--exec-batch"
                    )
                });
                if !acts {
                    return Verdict::Allow;
                }
                let roots: Vec<&Word> = if name == "find" {
                    args.iter()
                        .take_while(|w| !w.text.starts_with('-') && w.text != "(" && w.text != "!")
                        .collect()
                } else {
                    positional.get(1..).unwrap_or(&[]).to_vec()
                };
                if roots.is_empty() {
                    self.write_verdict(&Target::Path(".".into()), cwd, "Change files under")
                } else {
                    writes_all(&roots, cwd, "Change files under")
                }
            }
            "xargs" | "parallel" => {
                // Its command gets the arguments read: where it acts is
                // not known.
                let rest: Vec<&Word> = args
                    .iter()
                    .skip_while(|w| w.text.starts_with('-'))
                    .collect();
                match rest.first() {
                    None => Verdict::Allow,
                    Some(inner) if READ_ONLY.contains(&inner.text.as_str()) => Verdict::Allow,
                    Some(_) => {
                        let inner: Vec<Word> = rest.iter().map(|w| (*w).clone()).collect();
                        let found = self.builtin_kinds(&inner, &mut cwd.clone(), text);
                        if found == Verdict::Allow && self.is_free(cwd) {
                            Verdict::Allow
                        } else {
                            found.and(Verdict::Ask(format!(
                                "Run on paths only known when it runs: {}",
                                short(text)
                            )))
                        }
                    }
                }
            }
            "bash" | "sh" | "zsh" | "dash" | "fish" | "ksh" => {
                match args.windows(2).find(|pair| {
                    pair[0].text == "-c" || pair[0].text == "-lc" || pair[0].text == "-ec"
                }) {
                    Some(pair) => self.command(&pair[1].text, cwd),
                    None => self.in_folder(cwd, text),
                }
            }
            "eval" | "source" | "." => self.in_folder(cwd, text).and(if name == "eval" {
                Verdict::Ask(format!("Run text built when it runs: {}", short(text)))
            } else {
                Verdict::Allow
            }),
            _ if READ_ONLY.contains(&name) => Verdict::Allow,
            _ => self.in_folder(cwd, text),
        }
    }

    /// Whether `cwd` has a Python virtual environment active or near.
    fn inside_venv(&self, cwd: &Path) -> bool {
        std::env::var_os("VIRTUAL_ENV").is_some()
            || cwd.join(".venv").exists()
            || cwd.join("venv").exists()
    }

    /// Any other command: run alone in its folders, asked elsewhere (it may
    /// change the repository or folder it runs in).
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
                    | "--post-data"
                    | "--post-file"
                    | "--body-data"
                    | "--body-file"
            ) || t.starts_with("--data")
                || t.starts_with("--post")
                || t.starts_with("--json")
                || t.starts_with("-d") && t.len() > 2 && name == "curl"
                || ((t == "-X" || t == "--request" || t == "--method")
                    && next.is_some_and(|m| m != "GET" && m != "HEAD"))
                || t.starts_with("-X") && t.len() > 2 && !t.ends_with("GET") && !t.ends_with("HEAD")
                || t.starts_with("--method=") && !t.to_uppercase().ends_with("GET")
                || (matches!(name, "http" | "https" | "xh")
                    && i == 0
                    && matches!(
                        t.to_uppercase().as_str(),
                        "POST" | "PUT" | "PATCH" | "DELETE"
                    ))
                || (matches!(name, "http" | "https" | "xh")
                    && (t.contains(":=")
                        || (t.contains('=') && !t.starts_with('-') && !t.contains("://"))))
        });
        if sends {
            return Verdict::Ask(format!("Send data to a website: {}", short(text)));
        }
        let output = args
            .windows(2)
            .find(|pair| {
                matches!(
                    pair[0].text.as_str(),
                    "-o" | "--output" | "-O" | "--output-document"
                )
            })
            .map(|pair| &pair[1]);
        match output {
            Some(file) if file.text != "-" && file.text != "/dev/null" => {
                self.write_verdict(&Self::target(file), cwd, "Download into")
            }
            _ if args
                .iter()
                .any(|w| w.text == "-O" || w.text == "--remote-name")
                && name == "curl" =>
            {
                self.write_verdict(&Target::Path(".".into()), cwd, "Download into")
            }
            _ if name == "wget" && output.is_none() => {
                self.write_verdict(&Target::Path(".".into()), cwd, "Download into")
            }
            _ => Verdict::Allow,
        }
    }

    fn git(&self, args: &[Word], cwd: &Path, text: &str) -> Verdict {
        let mut repo = cwd.to_path_buf();
        let mut at = 0;
        while at < args.len() {
            match args[at].text.as_str() {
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
                "-c" | "--git-dir" | "--work-tree" | "--namespace" => at += 2,
                flag if flag.starts_with('-') => at += 1,
                _ => break,
            }
        }
        let Some(sub) = args.get(at).map(|w| w.text.as_str()) else {
            return Verdict::Allow;
        };
        let rest = &args[(at + 1).min(args.len())..];
        let rest_has = |flag: &str| rest.iter().any(|w| w.text == flag);
        let positional: Vec<&Word> = rest.iter().filter(|w| !w.text.starts_with('-')).collect();
        match sub {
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
                    self.repo_change(&repo, text)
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
                            | "--list"
                            | "-l"
                            | "--show-origin"
                            | "get"
                            | "list"
                    )
                });
                if reads
                    || positional.len() <= 1
                        && !rest.iter().any(|w| {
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
                            )
                        })
                        && positional.len() == 1
                {
                    Verdict::Allow
                } else {
                    self.repo_change(&repo, text)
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
            "clone" => {
                let dest = if positional.len() >= 2 {
                    Self::target(positional[positional.len() - 1])
                } else {
                    let url = positional.first().map(|w| w.text.as_str()).unwrap_or("");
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
            "init" => {
                let dest = positional
                    .first()
                    .map(|w| Self::target(w))
                    .unwrap_or_else(|| Target::Path(".".into()));
                self.write_verdict(&dest, &repo, "Make a repository in")
            }
            _ if GIT_READ.contains(&sub) => Verdict::Allow,
            _ => self.repo_change(&repo, text),
        }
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

    fn forge(&self, name: &str, args: &[Word], text: &str) -> Verdict {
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
            let method = args
                .windows(2)
                .find(|pair| matches!(pair[0].text.as_str(), "-X" | "--method"))
                .map(|pair| pair[1].text.to_uppercase())
                .or_else(|| {
                    args.iter()
                        .find_map(|w| w.text.strip_prefix("--method=").map(str::to_uppercase))
                });
            let fields = args.iter().any(|w| {
                matches!(
                    w.text.as_str(),
                    "-f" | "-F" | "--field" | "--raw-field" | "--input"
                ) || w.text.starts_with("--field=")
                    || w.text.starts_with("--raw-field=")
            });
            let graphql_mutation =
                positional.get(1) == Some(&"graphql") && text.to_lowercase().contains("mutation");
            let writes = match method.as_deref() {
                Some("GET") | Some("HEAD") => graphql_mutation,
                Some(_) => true,
                None => fields && positional.get(1) != Some(&"graphql") || graphql_mutation,
            };
            return if writes {
                Verdict::Ask(format!("Send to {forge} as you: {}", short(text)))
            } else {
                Verdict::Allow
            };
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
