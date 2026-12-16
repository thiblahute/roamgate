//! Ranger on an ACP harness (maki): each turn a `maki acp` process with
//! none of maki's built-in tools but its task list, Ranger's tools served
//! over the same loopback MCP server Claude Code gets them from, and every
//! call maki asks about decided by Ranger's policy (its own tools only,
//! [`roamgate_harness::policy::tools_only_policy`]); its standing rules
//! are held to that policy before the turn starts. The harness and its
//! profile are roamgate-harness's one choice; the session is kept as
//! `{type: "ranger-harness", harness, session}`.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use roamgate_base::env::ProcessEnv;
use roamgate_base::paths::DataContext;
use roamgate_base::settings::{Settings, read_current};
use roamgate_claude::driver::{ClaudeCommand, bounded, which};
use roamgate_claude::mcp::{ClaudeMcp, McpTurn, RANGER_MCP_SERVER, SourcesSink};
use roamgate_connections::agent_profiles::store::harness_command;
use roamgate_harness::models::ModelCache;
use roamgate_harness::policy::tools_only_policy;
use roamgate_harness::standing::{HarnessHome, audit};
use roamgate_harness::{
    AcpTurn, Harness, HarnessEvent, HarnessUse, acp::DEFAULT_STARTUP,
    acp::prompt_with_instructions, acp_args, acp_servers, run_acp_turn, spawn_acp,
};
use serde_json::{Value, json};
use tokio_util::sync::CancellationToken;

use crate::claude_driver::{claude_command, mcp_tool};
use crate::driver::{AssistantDriver, LoginInteraction, RunEvent, RunInput};
use crate::errors::{AssistantError, AssistantResult};
use crate::tools::{BoxFuture, ranger_system_prompt, ranger_tools};
use crate::wire::{ASSISTANT_MAX_TOOL_ARGUMENTS, ASSISTANT_MAX_TOOL_OUTPUT, is_uuid};

/// The saved context's type.
pub const HARNESS_POINTER: &str = "ranger-harness";

/// The ACP harnesses Ranger's picker lists: those it may run on, and those
/// it may not (with why).
pub const RANGER_ACP_HARNESSES: [Harness; 2] = [Harness::Maki, Harness::Agy];

pub use crate::wire::is_harness_provider;

/// `{type: "ranger-harness", harness, session}` of `harness`.
pub fn harness_pointer(harness: Harness, session: &str) -> Value {
    json!({"type": HARNESS_POINTER, "harness": harness.id(), "session": session})
}

/// The session a saved context keeps for `harness`, if it is its.
pub fn harness_session(entries: &[Value], harness: Harness) -> Option<String> {
    let [entry] = entries else {
        return None;
    };
    (entry.get("type").and_then(Value::as_str) == Some(HARNESS_POINTER)
        && entry.get("harness").and_then(Value::as_str) == Some(harness.id()))
    .then(|| entry.get("session").and_then(Value::as_str))
    .flatten()
    .filter(|session| {
        !session.is_empty()
            && session.len() <= 128
            && session
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
            || is_uuid(session)
    })
    .map(str::to_owned)
}

fn home() -> PathBuf {
    std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_default()
}

/// The command `harness` runs for Ranger: its profile
/// (`ranger.harness_profiles`), else the harness as installed.
pub fn ranger_harness_command(harness: Harness) -> Result<ClaudeCommand, String> {
    let settings = read_current(&ProcessEnv);
    let profile = settings
        .as_ref()
        .and_then(|s| s.ranger_harness_profile(harness.id()))
        .map(str::to_owned);
    let value = settings.map(Settings::into_value);
    harness_command(value.as_ref(), &home(), harness.agent(), profile.as_deref())
        .map(claude_command)
}

/// Where a command's harness reads its configuration.
pub fn harness_home(command: &ClaudeCommand, cwd: &Path) -> HarnessHome {
    HarnessHome::of(command, cwd)
}

/// The tool's name as Ranger shows it: without its server's prefix.
fn ranger_name(name: &str) -> String {
    let server = RANGER_MCP_SERVER;
    for prefix in [format!("mcp__{server}__"), format!("{server}__")] {
        if let Some(rest) = name.strip_prefix(&prefix) {
            return rest.to_owned();
        }
    }
    name.to_owned()
}

/// A harness's event as Ranger's run reports it.
pub fn harness_run_event(event: HarnessEvent) -> RunEvent {
    match event {
        HarnessEvent::Delta(text) => RunEvent::Delta(text),
        HarnessEvent::Message(text) => RunEvent::Message(text),
        HarnessEvent::Thinking(steps) => RunEvent::Thinking(steps),
        HarnessEvent::Tool {
            id,
            name,
            status,
            input,
            output,
        } => {
            let mut details = serde_json::Map::new();
            if let Some(input) = input {
                let text = roamgate_agents::js::stringify(&input);
                details.insert(
                    "arguments".into(),
                    json!(bounded(&text, ASSISTANT_MAX_TOOL_ARGUMENTS)),
                );
            }
            if let Some(output) = output {
                details.insert(
                    "output".into(),
                    json!(bounded(&output, ASSISTANT_MAX_TOOL_OUTPUT)),
                );
            }
            RunEvent::Tool {
                id,
                name: ranger_name(&name),
                status: status.to_owned(),
                details: Some(Value::Object(details)),
            }
        }
    }
}

/// What Ranger's instructions add on a harness: how its tools are named.
fn system_prompt(automatic: bool) -> String {
    format!(
        "{}\nYour tools come from the MCP server named {RANGER_MCP_SERVER} (named {RANGER_MCP_SERVER}__<name> or mcp__{RANGER_MCP_SERVER}__<name>); these instructions name them without that prefix. You have no other tools.",
        ranger_system_prompt(automatic)
    )
}

/// Ranger's driver for its ACP harnesses.
#[derive(Clone)]
pub struct RangerHarness {
    directory: PathBuf,
    data: DataContext,
    mcp: ClaudeMcp,
    models: ModelCache,
    active: Arc<Mutex<Option<CancellationToken>>>,
}

impl RangerHarness {
    /// On Ranger's loopback MCP server (`mcp`, Claude Code's).
    pub fn new(directory: PathBuf, data: DataContext, mcp: ClaudeMcp) -> Self {
        Self {
            directory,
            data,
            mcp,
            models: ModelCache::shared(),
            active: Arc::default(),
        }
    }

    /// One harness's provider and models.
    async fn listing(&self, harness: Harness) -> (Value, Vec<Value>) {
        let refused = harness.refused_for(HarnessUse::Ranger);
        let provider = |configured: bool, detail: Option<String>| {
            let mut provider = json!({
                "id": harness.id(),
                "label": harness.label(),
                "methods": [],
                "configured": configured,
            });
            if let Some(detail) = detail {
                provider["detail"] = json!(detail);
            }
            provider
        };
        if let Some(reason) = refused {
            return (
                provider(false, Some(format!("Not offered for Ranger: {reason}"))),
                Vec::new(),
            );
        }
        let command = match ranger_harness_command(harness) {
            Ok(command) => command,
            Err(error) => return (provider(false, Some(error)), Vec::new()),
        };
        if which(&command.program).is_none() {
            return (
                provider(
                    false,
                    Some(format!("{} was not found on this machine", command.program)),
                ),
                Vec::new(),
            );
        }
        let policy = tools_only_policy(RANGER_MCP_SERVER);
        if let Err(error) = audit(
            harness,
            HarnessUse::Ranger,
            &policy,
            &harness_home(&command, &self.directory.join("harness")),
        ) {
            return (provider(false, Some(error)), Vec::new());
        }
        match self.models.models(harness, &command).await {
            Ok(models) => (
                provider(true, None),
                models
                    .into_iter()
                    .map(|model| json!({"provider": harness.id(), "id": model.id, "label": model.label}))
                    .collect(),
            ),
            Err(error) => (provider(false, Some(error)), Vec::new()),
        }
    }

    async fn turn(
        &self,
        input: RunInput,
        cancel: CancellationToken,
    ) -> AssistantResult<Vec<Value>> {
        let provider = input
            .config
            .get("provider")
            .and_then(Value::as_str)
            .unwrap_or("");
        let harness = Harness::from_id(provider)
            .filter(|harness| harness.acp())
            .ok_or_else(|| AssistantError::internal("Not a harness"))?;
        if let Some(reason) = harness.refused_for(HarnessUse::Ranger) {
            return Err(AssistantError::User(format!(
                "Ranger cannot run on {}: {reason}",
                harness.label()
            )));
        }
        let session = harness_session(&input.entries, harness);
        if input.recover {
            if let Some(checkpoint) = &input.checkpoint {
                checkpoint(Vec::new()).await?;
            }
            return Err(AssistantError::User(format!(
                "The {} turn was interrupted. It was not retried because an operation may already have run. Review the action receipts and send a new question.",
                harness.label()
            )));
        }
        let command = ranger_harness_command(harness).map_err(AssistantError::User)?;
        if which(&command.program).is_none() {
            return Err(AssistantError::User(format!(
                "{} was not found on this machine",
                command.program
            )));
        }
        // A private, empty folder: no project instructions or settings.
        let cwd = self.directory.join("harness");
        self.data
            .assert_safe_data_path(&cwd.join("session"))
            .map_err(|e| AssistantError::internal(e.to_string()))?;
        roamgate_base::private::create_dir_all_mode(&cwd)
            .map_err(|e| AssistantError::internal(e.to_string()))?;
        let policy = tools_only_policy(RANGER_MCP_SERVER);
        audit(
            harness,
            HarnessUse::Ranger,
            &policy,
            &harness_home(&command, &cwd),
        )
        .map_err(AssistantError::User)?;
        let automatic = input.config.get("approval_mode").and_then(Value::as_str) == Some("auto");
        let events = input.events.clone();
        let sources: SourcesSink = {
            let events = events.clone();
            Arc::new(move |sources| events(RunEvent::Sources(Value::Array(sources))))
        };
        let turn_token = cancel.child_token();
        let lease = self
            .mcp
            .open(McpTurn {
                tools: ranger_tools(&input.handlers, automatic)
                    .into_iter()
                    .map(mcp_tool)
                    .collect(),
                cancel: turn_token.clone(),
                sources: Some(sources),
            })
            .map_err(|e| AssistantError::internal(e.to_string()))?;
        let system = system_prompt(automatic);
        let model = input
            .config
            .get("model")
            .and_then(Value::as_str)
            .filter(|m| !m.is_empty())
            .map(str::to_owned);
        let process = spawn_acp(
            &command,
            acp_args(harness, HarnessUse::Ranger, Some(&system), model.as_deref()),
            cwd.clone(),
        );
        let report = move |event: HarnessEvent| events(harness_run_event(event));
        let outcome = run_acp_turn(
            process,
            AcpTurn {
                harness,
                cwd,
                mcp_servers: acp_servers(&lease.config),
                model,
                text: prompt_with_instructions(harness, &system, &input.text, session.is_none()),
                session,
                startup: DEFAULT_STARTUP,
            },
            &policy,
            &report,
            cancel.clone(),
        )
        .await;
        turn_token.cancel();
        drop(lease);
        let entries: Vec<Value> = outcome
            .session
            .iter()
            .map(|session| harness_pointer(harness, session))
            .collect();
        if let Some(checkpoint) = &input.checkpoint {
            checkpoint(entries.clone()).await?;
        }
        if outcome.interrupted && outcome.tripped.is_none() {
            return Ok(entries);
        }
        if let Some(error) = outcome.error {
            return Err(AssistantError::User(error));
        }
        Ok(entries)
    }
}

impl AssistantDriver for RangerHarness {
    fn catalog(&self, _source: &str) -> BoxFuture<AssistantResult<Value>> {
        let this = self.clone();
        Box::pin(async move {
            let mut providers = Vec::new();
            let mut models = Vec::new();
            for harness in RANGER_ACP_HARNESSES {
                let (provider, listed) = this.listing(harness).await;
                providers.push(provider);
                models.extend(listed);
            }
            Ok(json!({"providers": providers, "models": models}))
        })
    }

    fn login(
        &self,
        provider: &str,
        _method: &str,
        _source: &str,
        _interaction: Arc<dyn LoginInteraction>,
        _cancel: CancellationToken,
    ) -> BoxFuture<AssistantResult<()>> {
        let label = Harness::from_id(provider).map_or("The harness", Harness::label);
        let message = format!("{label} signs in on this machine, or through its profile");
        Box::pin(async move { Err(AssistantError::internal(message)) })
    }

    fn run(
        &self,
        input: RunInput,
        cancel: CancellationToken,
    ) -> BoxFuture<AssistantResult<Vec<Value>>> {
        let this = self.clone();
        Box::pin(async move {
            let token = cancel.child_token();
            {
                let mut active = this.active.lock().unwrap();
                if active.is_some() {
                    return Err(AssistantError::internal("Ranger is already running"));
                }
                *active = Some(token.clone());
            }
            let result = this.turn(input, token).await;
            *this.active.lock().unwrap() = None;
            result
        })
    }

    fn stop(&self) -> BoxFuture<AssistantResult<()>> {
        if let Some(token) = self.active.lock().unwrap().as_ref() {
            token.cancel();
        }
        Box::pin(async { Ok(()) })
    }

    fn dispose(&self) -> BoxFuture<AssistantResult<()>> {
        self.stop()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_wires_harness_providers_are_the_listed_harnesses() {
        assert_eq!(
            RANGER_ACP_HARNESSES.map(Harness::id),
            crate::wire::ASSISTANT_HARNESS_PROVIDERS
        );
    }

    #[test]
    fn a_harness_session_is_kept_for_its_own_harness_only() {
        let entries = vec![harness_pointer(Harness::Maki, "Ci5t6yFEdwp4BvDVzZSkp")];
        assert_eq!(
            harness_session(&entries, Harness::Maki).as_deref(),
            Some("Ci5t6yFEdwp4BvDVzZSkp")
        );
        assert_eq!(harness_session(&entries, Harness::Agy), None);
        assert_eq!(
            harness_session(
                &[json!({"type": HARNESS_POINTER, "harness": "maki", "session": "a b"})],
                Harness::Maki
            ),
            None
        );
    }

    #[test]
    fn harness_tools_reach_ranger_without_their_servers_prefix() {
        let event = harness_run_event(HarnessEvent::Tool {
            id: "t".into(),
            name: "ranger__workspace_list".into(),
            status: "completed",
            input: Some(json!({})),
            output: Some("ok".into()),
        });
        assert_eq!(
            event,
            RunEvent::Tool {
                id: "t".into(),
                name: "workspace_list".into(),
                status: "completed".into(),
                details: Some(json!({"arguments": "{}", "output": "ok"})),
            }
        );
    }
}
