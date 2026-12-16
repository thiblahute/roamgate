//! One turn on an ACP harness (maki, AGY): its process started for the
//! turn, its session opened (loaded when it has one), its model set, the
//! prompt sent, and every permission it asks answered by the caller's
//! policy, over conversation mode's shared ACP codec
//! ([`roamgate_conversation::acp`], with maki's or AGY's flavor).
//!
//! Each call the harness reports is also checked once it ran: one the
//! harness ran without asking that the policy would not let run alone (a
//! standing rule of the harness's own let it through) stops the turn at
//! once ([`AcpOutcome::tripped`]).

use std::collections::HashMap;
use std::path::PathBuf;
use std::time::Duration;

use roamgate_agents::js;
use roamgate_claude::background::LineSession;
use roamgate_claude::driver::ClaudeCommand;
use roamgate_conversation::driver::{
    CodecHints, DriverCodec, DriverEvent, DriverMessage, Object, UNNAMED_SESSION_ID,
};
use serde_json::{Value, json};
use tokio_util::sync::CancellationToken;

use crate::call::{CONTAINER_TOOLS, HarnessCall, acp_call};
use crate::kind::{Harness, HarnessUse};
use crate::policy::{Decision, HarnessPolicy};

const MODEL_REQUEST: &str = "roamgate-harness-model";
const STOP_REQUEST: &str = "roamgate-harness-stop";
/// How long a cancelled turn may take to end before its process is killed.
const CANCEL_GRACE: Duration = Duration::from_secs(5);
/// How long a harness may take to open its session, by default.
pub const DEFAULT_STARTUP: Duration = Duration::from_secs(90);

/// One turn's input.
#[derive(Debug, Clone)]
pub struct AcpTurn {
    pub harness: Harness,
    pub cwd: PathBuf,
    /// The session to load; None: a new one.
    pub session: Option<String>,
    /// ACP's `mcpServers`: the caller's tools ([`acp_servers`]).
    pub mcp_servers: Vec<Value>,
    /// None: the harness's own default.
    pub model: Option<String>,
    pub text: String,
    /// How long the session may take to open.
    pub startup: Duration,
}

/// What a turn reports while it runs.
#[derive(Debug, Clone, PartialEq)]
pub enum HarnessEvent {
    /// Text streamed into the current message.
    Delta(String),
    /// A message finished: its whole text.
    Message(String),
    /// The turn's visible reasoning so far, one entry per step.
    Thinking(Vec<String>),
    Tool {
        id: String,
        name: String,
        /// `running`, `completed` or `failed`.
        status: &'static str,
        input: Option<Value>,
        output: Option<String>,
    },
}

/// How a turn ended.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct AcpOutcome {
    /// The harness's session, to load for the next turn.
    pub session: Option<String>,
    /// The answer's text.
    pub text: String,
    /// Why it failed, in words for the user.
    pub error: Option<String>,
    /// A call the harness ran without asking that the policy would not
    /// let run alone: the turn was stopped there.
    pub tripped: Option<String>,
    /// Stopped by the caller.
    pub interrupted: bool,
}

/// The arguments of a harness's ACP process for `usage`: maki gets the
/// system prompt with `--append-system-prompt` and, for Ranger, none of
/// its built-in tools but its task list (`--allowed-tools todo_write`);
/// AGY takes no system prompt on its command line
/// ([`prompt_with_instructions`]). maki starts on `model` (`acp -m`).
pub fn acp_args(
    harness: Harness,
    usage: HarnessUse,
    system_prompt: Option<&str>,
    model: Option<&str>,
) -> Vec<String> {
    let mut args = Vec::new();
    match harness {
        Harness::Maki => {
            if let Some(prompt) = system_prompt.filter(|p| !p.is_empty()) {
                args.extend(["--append-system-prompt".to_owned(), prompt.to_owned()]);
            }
            if usage == HarnessUse::Ranger {
                args.extend(["--allowed-tools".to_owned(), "todo_write".to_owned()]);
            }
            args.push("acp".to_owned());
            // maki without a model of its own to start on exits at once.
            if let Some(model) = model.filter(|m| !m.is_empty()) {
                args.extend(["-m".to_owned(), model.to_owned()]);
            }
        }
        Harness::Agy => args.extend(["acp".to_owned(), "--stdio".to_owned()]),
        Harness::ClaudeCode => {}
    }
    args
}

/// The prompt of a turn with the instructions a harness takes no flag for
/// (AGY's) put first, in a new session only (a loaded one has them).
pub fn prompt_with_instructions(
    harness: Harness,
    system_prompt: &str,
    text: &str,
    new_session: bool,
) -> String {
    if harness != Harness::Agy || !new_session || system_prompt.is_empty() {
        return text.to_owned();
    }
    format!("<instructions>\n{system_prompt}\n</instructions>\n\n{text}")
}

/// Starts a harness's ACP process (its profile's environment, Roamgate's
/// own `HERDR_*` left out).
pub fn spawn_acp(command: &ClaudeCommand, args: Vec<String>, cwd: PathBuf) -> LineSession {
    roamgate_claude::background::spawn_lines(command, args, cwd)
}

/// A turn's `--mcp-config` (`{"mcpServers": {name: {type: "http", url,
/// headers}}}`, roamgate-claude's loopback server) as ACP's `mcpServers`.
pub fn acp_servers(mcp_config: &str) -> Vec<Value> {
    let Some(servers) = js::parse(mcp_config)
        .and_then(|config| config.get("mcpServers").cloned())
        .and_then(|servers| servers.as_object().cloned())
    else {
        return Vec::new();
    };
    servers
        .into_iter()
        .filter_map(|(name, server)| {
            let url = server.get("url")?.as_str()?.to_owned();
            let headers: Vec<Value> = server
                .get("headers")
                .and_then(Value::as_object)
                .map(|headers| {
                    headers
                        .iter()
                        .filter_map(|(key, value)| {
                            Some(json!({"name": key, "value": value.as_str()?}))
                        })
                        .collect()
                })
                .unwrap_or_default();
            Some(json!({"type": "http", "name": name, "url": url, "headers": headers}))
        })
        .collect()
}

fn codec_of(harness: Harness) -> Box<dyn DriverCodec> {
    match harness {
        Harness::Agy => Box::new(roamgate_agy::acp::AgyAcpCodec::default()),
        _ => Box::new(roamgate_maki::acp::MakiAcpCodec::default()),
    }
}

/// The mode a turn runs in: the harness's own asking mode, never one that
/// approves calls by itself (AGY's `auto`, maki's YOLO).
fn asking_mode(harness: Harness) -> &'static str {
    match harness {
        Harness::Agy => "default",
        _ => "build",
    }
}

/// A call the harness reported, as its updates said it.
#[derive(Debug, Default)]
struct Tracked {
    name: String,
    kind: Option<String>,
    raw: Value,
    locations: Vec<String>,
    asked: bool,
    checked: bool,
}

fn locations_of(value: &Value) -> Vec<String> {
    value
        .get("locations")
        .and_then(Value::as_array)
        .map(|locations| {
            locations
                .iter()
                .filter_map(|l| l.get("path").and_then(Value::as_str).map(str::to_owned))
                .collect()
        })
        .unwrap_or_default()
}

fn content_text(update: &Value) -> String {
    match update.get("content") {
        Some(Value::Object(content)) => content
            .get("text")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_owned(),
        _ => String::new(),
    }
}

struct Run<'a> {
    harness: Harness,
    servers: Vec<String>,
    codec: Box<dyn DriverCodec>,
    input: tokio::sync::mpsc::UnboundedSender<String>,
    policy: &'a dyn HarnessPolicy,
    events: &'a (dyn Fn(HarnessEvent) + Send + Sync),
    tools: HashMap<String, Tracked>,
    block: String,
    thinking: Vec<String>,
    thinking_open: bool,
    outcome: AcpOutcome,
    /// What a stopping refusal tells the harness, once its turn ends.
    follow_up: Option<String>,
    followed_up: bool,
    ready: bool,
    prompted: bool,
    model_wait: bool,
    model_asked: bool,
    finished: bool,
    stopping: bool,
}

impl Run<'_> {
    fn write(&self, lines: Vec<String>) {
        for line in lines {
            let _ = self.input.send(format!("{line}\n"));
        }
    }

    fn flush(&mut self) {
        let lines = self.codec.pending_writes();
        self.write(lines);
    }

    fn server_names(&self) -> Vec<&str> {
        self.servers.iter().map(String::as_str).collect()
    }

    fn call_of(&self, id: &str, fallback: Option<&DriverEvent>) -> HarnessCall {
        let servers = self.server_names();
        match self.tools.get(id) {
            Some(tool) => acp_call(
                Some(id),
                &tool.name,
                tool.kind.as_deref(),
                &tool.raw,
                &tool.locations,
                &servers,
            ),
            None => {
                let event = fallback.cloned().unwrap_or_default();
                let locations: Vec<String> = event
                    .get("locations")
                    .and_then(Value::as_array)
                    .map(|l| {
                        l.iter()
                            .filter_map(|p| p.as_str().map(str::to_owned))
                            .collect()
                    })
                    .unwrap_or_default();
                acp_call(
                    Some(id),
                    js::sv(event.get("tool_name")),
                    event.get("tool_kind").and_then(Value::as_str),
                    event.get("input").unwrap_or(&Value::Null),
                    &locations,
                    &servers,
                )
            }
        }
    }

    fn send_prompt(&mut self, text: String) {
        let lines = self.codec.message(&DriverMessage {
            text,
            images: Vec::new(),
            uuid: roamgate_base_uuid(),
            prelude: Vec::new(),
            steer: false,
        });
        self.write(lines);
        self.prompted = true;
    }

    fn stop(&mut self) {
        if self.stopping {
            return;
        }
        self.stopping = true;
        let lines = self.codec.interrupt(STOP_REQUEST);
        self.write(lines);
    }

    /// Reads a raw line for what the codec keeps to itself: the calls'
    /// names, kinds, inputs and statuses, and the reasoning's words.
    fn track(&mut self, line: &str) -> Option<String> {
        let message = js::parse(line)?;
        if message.get("method").and_then(Value::as_str) != Some("session/update") {
            return None;
        }
        let update = message.get("params")?.get("update")?;
        match update.get("sessionUpdate").and_then(Value::as_str)? {
            "agent_thought_chunk" => {
                let text = content_text(update);
                if !text.is_empty() {
                    if !self.thinking_open || self.thinking.is_empty() {
                        self.thinking.push(String::new());
                        self.thinking_open = true;
                    }
                    self.thinking.last_mut().unwrap().push_str(&text);
                    (self.events)(HarnessEvent::Thinking(self.thinking.clone()));
                }
                None
            }
            "agent_message_chunk" => {
                self.thinking_open = false;
                None
            }
            kind @ ("tool_call" | "tool_call_update") => {
                self.thinking_open = false;
                let id = update.get("toolCallId")?.as_str()?.to_owned();
                let tool = self.tools.entry(id.clone()).or_default();
                if (kind == "tool_call" || tool.name.is_empty())
                    && let Some(name) = update
                        .get("name")
                        .or_else(|| update.get("title"))
                        .and_then(Value::as_str)
                        .filter(|name| !name.is_empty())
                {
                    tool.name = name.to_owned();
                }
                if let Some(kind) = update.get("kind").and_then(Value::as_str) {
                    tool.kind = Some(kind.to_owned());
                }
                if let Some(raw) = update
                    .get("rawInput")
                    .or_else(|| update.get("args"))
                    .filter(|raw| raw.is_object())
                {
                    tool.raw = raw.clone();
                }
                let locations = locations_of(update);
                if !locations.is_empty() {
                    tool.locations = locations;
                }
                let done = update.get("status").and_then(Value::as_str) == Some("completed");
                (done && !tool.asked && !tool.checked).then_some(id)
            }
            _ => None,
        }
    }

    /// A call that ran without asking: within the policy, or the turn stops.
    fn check_unasked(&mut self, id: &str) {
        let Some(tool) = self.tools.get_mut(id) else {
            return;
        };
        tool.checked = true;
        if CONTAINER_TOOLS.contains(&tool.name.as_str()) {
            return;
        }
        let call = self.call_of(id, None);
        if self.policy.allows_unasked(&call) {
            return;
        }
        let what = match call.input.get("command").and_then(Value::as_str) {
            Some(command) => format!("{} `{command}`", call.tool),
            None => match call.input.get("file_path").and_then(Value::as_str) {
                Some(path) => format!("{} {path}", call.tool),
                None => call.tool.clone(),
            },
        };
        let reason = format!(
            "{label} ran {what} without asking Roamgate, which would not let it run alone, so the turn was stopped: {label}'s own settings or defaults let it run that unasked.",
            label = self.harness.label(),
        );
        self.outcome.tripped = Some(reason);
        self.follow_up = None;
        self.stop();
    }

    async fn event(&mut self, event: DriverEvent) {
        let kind = js::sv(event.get("kind")).to_owned();
        match kind.as_str() {
            "init" => {
                if let Some(session) = event.get("session_id").and_then(Value::as_str) {
                    self.outcome.session = Some(session.to_owned());
                }
                self.ready = true;
            }
            "delta" => {
                let text = js::sv(event.get("text")).to_owned();
                self.block.push_str(&text);
                (self.events)(HarnessEvent::Delta(text));
            }
            "block_stop" => {
                if !self.block.is_empty() {
                    (self.events)(HarnessEvent::Message(std::mem::take(&mut self.block)));
                }
            }
            "tool_use" => {
                let id = js::sv(event.get("tool_use_id")).to_owned();
                (self.events)(HarnessEvent::Tool {
                    name: js::sv(event.get("name")).to_owned(),
                    id,
                    status: "running",
                    input: event.get("input").cloned(),
                    output: None,
                });
            }
            "tool_result" => {
                let id = js::sv(event.get("tool_use_id")).to_owned();
                let name = self
                    .tools
                    .get(&id)
                    .map(|t| t.name.clone())
                    .unwrap_or_default();
                let failed = event.get("is_error") == Some(&Value::Bool(true));
                (self.events)(HarnessEvent::Tool {
                    id,
                    name,
                    status: if failed { "failed" } else { "completed" },
                    input: None,
                    output: Some(js::sv(event.get("text")).to_owned()),
                });
            }
            "permission_request" => {
                let id = js::sv(event.get("tool_use_id")).to_owned();
                if let Some(tool) = self.tools.get_mut(&id) {
                    tool.asked = true;
                }
                let call = self.call_of(&id, Some(&event));
                let decision = if self.stopping {
                    Decision::Deny("The turn is stopping.".into())
                } else {
                    self.policy.decide(&call).await
                };
                let word = if decision == Decision::Allow {
                    "allow"
                } else {
                    "deny"
                };
                let lines = self.codec.answer(&event, Some(&Value::String(word.into())));
                self.write(lines);
                if let Decision::Stop(message) = decision
                    && !self.followed_up
                    && self.outcome.tripped.is_none()
                {
                    self.follow_up = Some(message);
                    self.stop();
                }
            }
            "control_response" if js::sv(event.get("request_id")) == MODEL_REQUEST => {
                self.model_wait = false;
                if let Some(error) = event
                    .get("error")
                    .and_then(Value::as_str)
                    .filter(|e| !e.is_empty())
                {
                    self.outcome.error = Some(format!(
                        "{} cannot use that model: {error}",
                        self.harness.label()
                    ));
                    self.finished = true;
                }
            }
            "result" => {
                if let Some(session) = event.get("session_id").and_then(Value::as_str)
                    && !session.is_empty()
                {
                    self.outcome.session = Some(session.to_owned());
                }
                if !self.block.is_empty() {
                    (self.events)(HarnessEvent::Message(std::mem::take(&mut self.block)));
                }
                if let Some(message) = self.follow_up.take() {
                    // The refusal's why, in a message of its own: its answer
                    // is the turn's.
                    self.followed_up = true;
                    self.stopping = false;
                    self.send_prompt(format!("<roamgate>\n{message}\n</roamgate>"));
                    return;
                }
                self.outcome.text = js::sv(event.get("text")).to_owned();
                self.outcome.interrupted = event.get("interrupted") == Some(&Value::Bool(true));
                if event.get("is_error") == Some(&Value::Bool(true)) {
                    let message = event
                        .get("turn_error")
                        .and_then(|e| e.get("message"))
                        .and_then(Value::as_str)
                        .map(str::to_owned)
                        .unwrap_or_else(|| self.outcome.text.clone());
                    self.outcome.error = Some(if message.trim().is_empty() {
                        format!("{} failed", self.harness.label())
                    } else {
                        message
                    });
                } else if event.get("silent") == Some(&Value::Bool(true)) {
                    self.outcome.error = Some(format!(
                        "{} ended the turn without a word (its provider may be failing)",
                        self.harness.label()
                    ));
                }
                self.finished = true;
            }
            _ => {}
        }
    }
}

fn roamgate_base_uuid() -> String {
    // A prompt's id: unique within the process is enough.
    use std::sync::atomic::{AtomicU64, Ordering};
    static NEXT: AtomicU64 = AtomicU64::new(1);
    format!("roamgate-harness-{}", NEXT.fetch_add(1, Ordering::Relaxed))
}

/// Runs one turn on `process` (started with [`acp_args`]), every call it
/// asks about decided by `policy`; kills the process when the turn ends.
pub async fn run_acp_turn(
    process: LineSession,
    turn: AcpTurn,
    policy: &dyn HarnessPolicy,
    events: &(dyn Fn(HarnessEvent) + Send + Sync),
    cancel: CancellationToken,
) -> AcpOutcome {
    let servers: Vec<String> = turn
        .mcp_servers
        .iter()
        .filter_map(|server| {
            server
                .get("name")
                .and_then(Value::as_str)
                .map(str::to_owned)
        })
        .collect();
    let LineSession {
        input,
        mut lines,
        kill,
    } = process;
    let mut run = Run {
        harness: turn.harness,
        servers,
        codec: codec_of(turn.harness),
        input,
        policy,
        events,
        tools: HashMap::new(),
        block: String::new(),
        thinking: Vec::new(),
        thinking_open: false,
        outcome: AcpOutcome::default(),
        follow_up: None,
        followed_up: false,
        ready: false,
        prompted: false,
        model_wait: false,
        model_asked: false,
        finished: false,
        stopping: false,
    };
    run.codec.hint(&CodecHints {
        mode: Some(asking_mode(turn.harness).to_owned()),
        mcp_servers: turn.mcp_servers.clone(),
    });
    let session = turn
        .session
        .clone()
        .unwrap_or_else(|| UNNAMED_SESSION_ID.to_owned());
    let cwd = turn.cwd.to_string_lossy().into_owned();
    let start = run.codec.on_start(&session, &cwd);
    run.write(start);
    let startup = tokio::time::sleep(turn.startup);
    tokio::pin!(startup);
    let mut grace: Option<std::pin::Pin<Box<tokio::time::Sleep>>> = None;
    let label = turn.harness.label();
    while !run.finished {
        let line = tokio::select! {
            line = lines.recv() => line,
            _ = cancel.cancelled(), if grace.is_none() => {
                run.stop();
                grace = Some(Box::pin(tokio::time::sleep(CANCEL_GRACE)));
                run.outcome.interrupted = true;
                continue;
            }
            _ = async { grace.as_mut().unwrap().await }, if grace.is_some() => break,
            _ = &mut startup, if !run.ready => {
                run.outcome.error = Some(format!("{label} did not open its session in time"));
                break;
            }
        };
        let Some(line) = line else {
            if run.outcome.error.is_none() && !run.outcome.interrupted {
                run.outcome.error = Some(format!(
                    "{label} stopped before answering: run it once by hand to see why (it may have no model to start on)"
                ));
            }
            break;
        };
        let unasked = run.track(&line);
        let decoded = run.codec.line(&line);
        run.flush();
        for event in decoded {
            run.event(event).await;
            run.flush();
            if run.finished {
                break;
            }
        }
        if let Some(id) = unasked
            && !run.finished
        {
            run.check_unasked(&id);
            if run.outcome.tripped.is_some() && grace.is_none() {
                grace = Some(Box::pin(tokio::time::sleep(CANCEL_GRACE)));
            }
        }
        if run.ready && !run.prompted && !run.model_wait && !run.finished {
            if let Some(model) = turn.model.clone().filter(|m| !m.is_empty())
                && !run.model_asked
            {
                run.model_asked = true;
                let mut params = Object::new();
                params.insert("model".into(), Value::String(model));
                if let Some(lines) = run.codec.request("set_model", &params, MODEL_REQUEST) {
                    // The prompt goes once the model is set.
                    run.model_wait = true;
                    run.write(lines);
                    continue;
                }
            }
            run.send_prompt(turn.text.clone());
        }
    }
    if run.outcome.tripped.is_some() && run.outcome.error.is_none() {
        run.outcome.error = run.outcome.tripped.clone();
    }
    let outcome = std::mem::take(&mut run.outcome);
    drop(run);
    kill();
    outcome
}
