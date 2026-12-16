//! The one setting type of a harness choice, for every use: which
//! harness, its model and effort (from its own list), and the profile it
//! runs with. Ranger keeps it in its chat config (the provider is the
//! harness) and settings.json's `ranger.harness_profiles`; the companion's
//! full agent in voice.json's `companion_agent` (`harness`, `model`,
//! `effort`, `profile`). Both read and check it here.

use roamgate_agents::shared::agent_models::is_model_name;
use serde_json::{Map, Value, json};

use crate::kind::{Harness, HarnessUse};

/// Claude Code's efforts (`--effort`).
pub const CLAUDE_CODE_EFFORTS: [&str; 4] = ["low", "medium", "high", "max"];
/// The longest profile name kept (a profile name's own limit).
pub const MAX_PROFILE_CHARS: usize = 64;

/// A harness, its model and effort, and its profile.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HarnessChoice {
    pub harness: Harness,
    /// None: the harness's own default model.
    pub model: Option<String>,
    /// None: the harness's own default (always None but for Claude Code).
    pub effort: Option<String>,
    /// A settings.json profile naming the harness's agent; None: the
    /// harness's program as installed, with your own sign-in.
    pub profile: Option<String>,
}

/// A profile name as kept: trimmed, short, no control characters.
pub fn profile_name(value: &str) -> Option<String> {
    let name = value.trim();
    (!name.is_empty()
        && name.chars().count() <= MAX_PROFILE_CHARS
        && !name.chars().any(char::is_control))
    .then(|| name.to_owned())
}

impl HarnessChoice {
    /// Claude Code, its defaults.
    pub fn claude_code() -> Self {
        Self::of(Harness::ClaudeCode)
    }

    pub fn of(harness: Harness) -> Self {
        Self {
            harness,
            model: None,
            effort: None,
            profile: None,
        }
    }

    /// From an object's `harness`, `model`, `effort` and `profile` (checked
    /// first by [`check_fields`]): what is missing or unknown is the
    /// default, an absent harness Claude Code (settings from before the
    /// choice existed).
    pub fn from_fields(object: &Map<String, Value>) -> Self {
        let harness = object
            .get("harness")
            .and_then(Value::as_str)
            .and_then(Harness::from_id)
            .unwrap_or(Harness::ClaudeCode);
        let text = |key: &str| {
            object
                .get(key)
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|text| !text.is_empty())
                .map(str::to_owned)
        };
        Self {
            harness,
            model: text("model").filter(|model| is_model_name(model)),
            effort: text("effort").filter(|effort| {
                harness.has_efforts() && CLAUDE_CODE_EFFORTS.contains(&effort.as_str())
            }),
            profile: object
                .get("profile")
                .and_then(Value::as_str)
                .and_then(profile_name),
        }
    }

    /// The fields as kept: the harness always, the rest when set.
    pub fn to_fields(&self) -> Map<String, Value> {
        let mut out = Map::new();
        out.insert("harness".into(), json!(self.harness.id()));
        if let Some(model) = &self.model {
            out.insert("model".into(), json!(model));
        }
        if let Some(effort) = &self.effort {
            out.insert("effort".into(), json!(effort));
        }
        if let Some(profile) = &self.profile {
            out.insert("profile".into(), json!(profile));
        }
        out
    }
}

/// Why an object's harness fields are not valid for `usage` (`prefix` names
/// the section in the message), None when they are.
pub fn check_fields(
    object: &Map<String, Value>,
    prefix: &str,
    usage: HarnessUse,
) -> Option<String> {
    let harness = match object.get("harness") {
        None => Harness::ClaudeCode,
        Some(value) => match value.as_str().and_then(Harness::from_id) {
            Some(harness) => harness,
            None => {
                return Some(format!(
                    "{prefix}.harness must be one of {}",
                    Harness::offered(usage)
                        .map(Harness::id)
                        .collect::<Vec<_>>()
                        .join(", ")
                ));
            }
        },
    };
    if let Some(reason) = harness.refused_for(usage) {
        return Some(format!(
            "{prefix}.harness cannot be {}: {reason}",
            harness.id()
        ));
    }
    if let Some(model) = object.get("model")
        && !model
            .as_str()
            .is_some_and(|model| is_model_name(model.trim()))
    {
        return Some(format!("{prefix}.model must be a model name"));
    }
    if let Some(effort) = object.get("effort") {
        let effort = effort.as_str().unwrap_or("");
        if !harness.has_efforts() {
            return Some(format!(
                "{prefix}.effort is Claude Code's only: {} sets its own",
                harness.label()
            ));
        }
        if !CLAUDE_CODE_EFFORTS.contains(&effort) {
            return Some(format!(
                "{prefix}.effort must be one of {}",
                CLAUDE_CODE_EFFORTS.join(", ")
            ));
        }
    }
    if let Some(profile) = object.get("profile")
        && !profile
            .as_str()
            .is_some_and(|name| profile_name(name).is_some())
    {
        return Some(format!(
            "{prefix}.profile must be a profile's name ({MAX_PROFILE_CHARS} characters at most)"
        ));
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn object(value: Value) -> Map<String, Value> {
        value.as_object().unwrap().clone()
    }

    #[test]
    fn settings_from_before_the_choice_are_claude_code() {
        let choice =
            HarnessChoice::from_fields(&object(json!({"model": "opus", "effort": "high"})));
        assert_eq!(choice.harness, Harness::ClaudeCode);
        assert_eq!(choice.model.as_deref(), Some("opus"));
        assert_eq!(choice.effort.as_deref(), Some("high"));
        assert_eq!(
            check_fields(&object(json!({})), "x", HarnessUse::Ranger),
            None
        );
    }

    #[test]
    fn an_acp_harness_takes_its_own_models_and_no_effort() {
        let fields = object(
            json!({"harness": "maki", "model": "proxy/claude-opus-5-5", "profile": " work "}),
        );
        assert_eq!(
            check_fields(&fields, "companion_agent", HarnessUse::Companion),
            None
        );
        let choice = HarnessChoice::from_fields(&fields);
        assert_eq!(choice.profile.as_deref(), Some("work"));
        assert_eq!(HarnessChoice::from_fields(&choice.to_fields()), choice);
        assert_eq!(
            check_fields(
                &object(json!({"harness": "agy", "effort": "high"})),
                "companion_agent",
                HarnessUse::Companion
            )
            .unwrap(),
            "companion_agent.effort is Claude Code's only: AGY sets its own"
        );
    }

    #[test]
    fn unknown_or_refused_harnesses_are_errors() {
        assert_eq!(
            check_fields(
                &object(json!({"harness": "codex"})),
                "c",
                HarnessUse::Companion
            )
            .unwrap(),
            "c.harness must be one of claude-code, maki, agy"
        );
        assert!(
            check_fields(&object(json!({"harness": "agy"})), "r", HarnessUse::Ranger)
                .unwrap()
                .starts_with("r.harness cannot be agy: ")
        );
        assert!(
            check_fields(&object(json!({"model": "a b"})), "c", HarnessUse::Companion).is_some()
        );
    }
}
