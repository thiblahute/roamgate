//! The harnesses, and which use each may serve.

use serde_json::{Value, json};

/// An agent harness: the program a Ranger turn or a companion job runs in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Harness {
    /// `claude -p` over stream-json (the default).
    ClaudeCode,
    /// `maki acp`.
    Maki,
    /// `agy acp --stdio`.
    Agy,
}

/// What a harness is used for: Ranger's chat and tasks, or the companion's
/// full agent. Each holds the harness to its own policy.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HarnessUse {
    /// Ranger: its own tools only, nothing else.
    Ranger,
    /// The companion's full agent: built-in tools, decided by kind.
    Companion,
}

/// Every harness, in the order the settings list them.
pub const HARNESSES: [Harness; 3] = [Harness::ClaudeCode, Harness::Maki, Harness::Agy];

/// Why Codex is not offered (the docs and the settings say it).
pub const CODEX_LEFT_OUT: &str = "Codex is not offered: its app server asks only about commands and patches its sandbox escalates, runs every read and its MCP tool calls unasked, and takes Roamgate's tools only as stdio servers, so Roamgate cannot decide each of its calls.";

impl Harness {
    /// Its id in settings (Ranger's provider id, `companion_agent.harness`).
    pub fn id(self) -> &'static str {
        match self {
            Self::ClaudeCode => "claude-code",
            Self::Maki => "maki",
            Self::Agy => "agy",
        }
    }

    /// Its name as the user reads it.
    pub fn label(self) -> &'static str {
        match self {
            Self::ClaudeCode => "Claude Code",
            Self::Maki => "maki",
            Self::Agy => "AGY",
        }
    }

    /// The program its profile runs when none is set, and the agent a
    /// profile must name to run it.
    pub fn agent(self) -> &'static str {
        match self {
            Self::ClaudeCode => "claude",
            Self::Maki => "maki",
            Self::Agy => "agy",
        }
    }

    pub fn from_id(id: &str) -> Option<Self> {
        HARNESSES.into_iter().find(|harness| harness.id() == id)
    }

    /// Whether it speaks ACP (every harness but Claude Code).
    pub fn acp(self) -> bool {
        !matches!(self, Self::ClaudeCode)
    }

    /// Whether it has efforts of its own to choose from (Claude Code's
    /// `--effort`); maki keeps its own, AGY's models name theirs.
    pub fn has_efforts(self) -> bool {
        matches!(self, Self::ClaudeCode)
    }

    /// Why it may not serve `usage`; None when it may. A harness that
    /// cannot be held to that use's policy is never offered for it.
    pub fn refused_for(self, usage: HarnessUse) -> Option<&'static str> {
        match (self, usage) {
            (Self::Agy, HarnessUse::Ranger) => Some(
                "AGY's built-in tools (files, commands, the web) cannot be turned off over ACP, and Ranger may only use its own tools.",
            ),
            _ => None,
        }
    }

    /// The harnesses `usage` may run on.
    pub fn offered(usage: HarnessUse) -> impl Iterator<Item = Harness> {
        HARNESSES
            .into_iter()
            .filter(move |harness| harness.refused_for(usage).is_none())
    }

    /// Why it cannot serve a use, or what it gives it, for the settings.
    pub fn to_json(self, usage: HarnessUse) -> Value {
        let mut out = json!({
            "id": self.id(),
            "label": self.label(),
            "acp": self.acp(),
            "efforts": self.has_efforts(),
        });
        if let Some(reason) = self.refused_for(usage) {
            out["refused"] = json!(reason);
        }
        out
    }
}

/// Every harness for `usage`'s settings, the refused ones with why.
pub fn harnesses_json(usage: HarnessUse) -> Value {
    Value::Array(HARNESSES.iter().map(|h| h.to_json(usage)).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_round_trip_and_claude_code_is_first() {
        for harness in HARNESSES {
            assert_eq!(Harness::from_id(harness.id()), Some(harness));
        }
        assert_eq!(HARNESSES[0], Harness::ClaudeCode);
        assert_eq!(Harness::from_id("codex"), None);
    }

    #[test]
    fn agy_is_refused_for_ranger_only() {
        assert_eq!(
            Harness::offered(HarnessUse::Ranger).collect::<Vec<_>>(),
            [Harness::ClaudeCode, Harness::Maki]
        );
        assert_eq!(Harness::offered(HarnessUse::Companion).count(), 3);
        assert!(harnesses_json(HarnessUse::Ranger)[2]["refused"].is_string());
    }
}
