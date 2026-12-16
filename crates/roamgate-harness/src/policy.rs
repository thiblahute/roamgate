//! The one permission hook every harness answers through: its caller's
//! policy decides each call the harness asks about, and judges each call
//! it ran without asking (a standing rule of its own let it through).

use futures_util::future::BoxFuture;

use crate::call::HarnessCall;

/// What a call the harness asks about is answered.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Decision {
    Allow,
    /// Refused; the turn goes on (the harness hears a refusal).
    Deny(String),
    /// Refused, and the turn stops there: the harness is told why in a
    /// message of its own (ACP's refusal carries none) and answers it, its
    /// answer the turn's (a call held for the user's yes).
    Stop(String),
}

/// A caller's policy: Ranger's (its tools only) or the companion's (by
/// kind of action).
pub trait HarnessPolicy: Send + Sync {
    /// Decides a call the harness asks about.
    fn decide(&self, call: &HarnessCall) -> BoxFuture<'static, Decision>;
    /// Whether a call the harness made without asking is one the policy
    /// lets run alone. When not, the turn is stopped at once: the harness
    /// was not held to the policy.
    fn allows_unasked(&self, call: &HarnessCall) -> bool;
}

/// A policy of two plain functions (tests, small callers).
pub struct FnPolicy<D, U>
where
    D: Fn(&HarnessCall) -> Decision + Send + Sync,
    U: Fn(&HarnessCall) -> bool + Send + Sync,
{
    pub decide: D,
    pub unasked: U,
}

impl<D, U> HarnessPolicy for FnPolicy<D, U>
where
    D: Fn(&HarnessCall) -> Decision + Send + Sync,
    U: Fn(&HarnessCall) -> bool + Send + Sync,
{
    fn decide(&self, call: &HarnessCall) -> BoxFuture<'static, Decision> {
        let decision = (self.decide)(call);
        Box::pin(async move { decision })
    }

    fn allows_unasked(&self, call: &HarnessCall) -> bool {
        (self.unasked)(call)
    }
}

/// Ranger's policy on any harness: only its own MCP server's tools run,
/// everything else is refused (a harness's built-in tools, other MCP
/// servers). Ranger's high-permission semantics stay its tools' own: they
/// propose, or act in automatic mode, as on Claude Code.
pub fn tools_only_policy(server: &str) -> impl HarnessPolicy + 'static {
    let prefix = format!("mcp__{server}__");
    let unasked = prefix.clone();
    FnPolicy {
        decide: move |call: &HarnessCall| {
            if call.tool.starts_with(&prefix) {
                Decision::Allow
            } else {
                Decision::Deny(format!(
                    "{} is not one of your tools: use only your own tools.",
                    call.harness_tool
                ))
            }
        },
        unasked: move |call: &HarnessCall| {
            call.tool.starts_with(&unasked)
                || matches!(call.tool.as_str(), "TodoWrite" | "ToolSearch")
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::call::acp_call;
    use serde_json::json;

    #[tokio::test]
    async fn ranger_runs_its_own_tools_only() {
        let policy = tools_only_policy("ranger");
        let own = acp_call(
            None,
            "ranger__workspace_list",
            None,
            &json!({}),
            &[],
            &["ranger"],
        );
        let bash = acp_call(
            None,
            "bash",
            Some("execute"),
            &json!({"command": "ls"}),
            &[],
            &["ranger"],
        );
        let other = acp_call(
            None,
            "mcp__spotify__play",
            None,
            &json!({}),
            &[],
            &["ranger"],
        );
        assert_eq!(policy.decide(&own).await, Decision::Allow);
        assert!(matches!(policy.decide(&bash).await, Decision::Deny(_)));
        assert!(matches!(policy.decide(&other).await, Decision::Deny(_)));
        assert!(policy.allows_unasked(&own));
        assert!(!policy.allows_unasked(&bash));
        let search = acp_call(None, "tool_search", None, &json!({}), &[], &["ranger"]);
        assert!(policy.allows_unasked(&search));
    }
}
