//! The agent harness Ranger and the voice companion's full agent run on,
//! one piece for both: which harness ([`kind`], one setting type in
//! [`choice`]), a turn on an ACP harness ([`acp`]: maki or AGY, over
//! conversation mode's shared ACP codec, given its caller's tools over
//! MCP), and the one permission hook every call goes through ([`policy`]):
//! the caller's policy decides each call the harness asks about, judges
//! each it ran unasked, and holds its standing rules ([`standing`]) before
//! a turn starts. Claude Code stays its callers' own driver; this crate
//! names it, lists its models and checks its choice like the others'.
//!
//! Codex is left out ([`kind::CODEX_LEFT_OUT`]).

pub mod acp;
pub mod call;
pub mod choice;
pub mod kind;
pub mod models;
pub mod policy;
pub mod standing;

pub use acp::{AcpOutcome, AcpTurn, HarnessEvent, acp_args, acp_servers, run_acp_turn, spawn_acp};
pub use call::HarnessCall;
pub use choice::HarnessChoice;
pub use kind::{Harness, HarnessUse};
pub use policy::{Decision, HarnessPolicy};
