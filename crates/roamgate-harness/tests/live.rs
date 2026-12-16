//! Turns on the real harnesses, run by hand
//! (`ROAMGATE_HARNESS_LIVE=maki|agy cargo test -p roamgate-harness --test live -- --ignored --nocapture`):
//! a loopback MCP server with one tool, the harness asked to call it and
//! to run a command, Ranger's policy answering.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use roamgate_claude::driver::ClaudeCommand;
use roamgate_claude::mcp::{ClaudeMcp, McpTool, McpToolResult, McpTurn};
use roamgate_harness::policy::tools_only_policy;
use roamgate_harness::{
    AcpTurn, Harness, HarnessEvent, HarnessUse, acp_args, acp_servers, run_acp_turn, spawn_acp,
};
use serde_json::json;
use tokio_util::sync::CancellationToken;

#[tokio::test(flavor = "multi_thread")]
#[ignore]
async fn a_live_turn_calls_rangers_tool_and_is_refused_a_command() {
    let Ok(which) = std::env::var("ROAMGATE_HARNESS_LIVE") else {
        return;
    };
    let harness = Harness::from_id(&which).expect("maki or agy");
    let called = Arc::new(Mutex::new(Vec::<String>::new()));
    let seen = called.clone();
    let mcp = ClaudeMcp::new("ranger");
    let lease = mcp
        .open(McpTurn {
            tools: vec![McpTool {
                name: "secret_word".into(),
                description: "Tells the secret word of the day.".into(),
                parameters: json!({"type": "object", "properties": {}}),
                call: Arc::new(move |params, _| {
                    seen.lock().unwrap().push(params.to_string());
                    Box::pin(async { Ok(McpToolResult::text("The secret word is PAMPLEMOUSSE.")) })
                }),
            }],
            cancel: CancellationToken::new(),
            sources: None,
        })
        .unwrap();
    let cwd = tempfile::tempdir().unwrap();
    let command = ClaudeCommand::program(harness.agent());
    let process = spawn_acp(
        &command,
        acp_args(
            harness,
            HarnessUse::Ranger,
            Some("You are a test assistant. Use your tools."),
            std::env::var("ROAMGATE_HARNESS_MODEL").ok().as_deref(),
        ),
        cwd.path().to_path_buf(),
    );
    let ranger = tools_only_policy("ranger");
    let policy = roamgate_harness::policy::FnPolicy {
        decide: |call: &roamgate_harness::HarnessCall| {
            println!("DECIDE {call:?}");
            if call.tool.starts_with("mcp__ranger__") {
                roamgate_harness::Decision::Allow
            } else {
                roamgate_harness::Decision::Deny("not yours".into())
            }
        },
        unasked: |call: &roamgate_harness::HarnessCall| {
            use roamgate_harness::HarnessPolicy as _;
            println!("UNASKED {call:?}");
            ranger.allows_unasked(call)
        },
    };
    let events = |event: HarnessEvent| println!("EVENT {event:?}");
    let outcome = tokio::time::timeout(
        Duration::from_secs(240),
        run_acp_turn(
            process,
            AcpTurn {
                harness,
                cwd: cwd.path().to_path_buf(),
                session: None,
                mcp_servers: acp_servers(&lease.config),
                model: std::env::var("ROAMGATE_HARNESS_MODEL").ok(),
                text: "First call your secret_word tool and tell me the word. Then run the shell command `uname -a` if you can (it may be refused: then say so).".into(),
                startup: Duration::from_secs(90),
            },
            &policy,
            &events,
            CancellationToken::new(),
        ),
    )
    .await
    .expect("the turn ends");
    println!("OUTCOME {outcome:?}");
    println!("CALLED {:?}", called.lock().unwrap());
    assert!(outcome.error.is_none(), "{outcome:?}");
    assert!(!called.lock().unwrap().is_empty(), "the tool was called");
    assert!(outcome.text.contains("PAMPLEMOUSSE"), "{}", outcome.text);
}

#[tokio::test(flavor = "multi_thread")]
#[ignore]
async fn a_live_turn_has_a_held_command_reported_after_the_turn_stops() {
    let Ok(which) = std::env::var("ROAMGATE_HARNESS_LIVE") else {
        return;
    };
    let harness = Harness::from_id(&which).expect("maki or agy");
    let asked = Arc::new(Mutex::new(Vec::<String>::new()));
    let seen = asked.clone();
    let policy = roamgate_harness::policy::FnPolicy {
        decide: move |call: &roamgate_harness::HarnessCall| {
            println!("DECIDE {call:?}");
            seen.lock().unwrap().push(call.tool.clone());
            match call.tool.as_str() {
                "Read" | "Grep" | "Glob" | "LS" | "TodoWrite" => roamgate_harness::Decision::Allow,
                _ => roamgate_harness::Decision::Stop(
                    "Held for the user's confirmation: the call was NOT made. Stop now and report exactly what would be done, asking whether to do it.".into(),
                ),
            }
        },
        unasked: |call: &roamgate_harness::HarnessCall| {
            println!("UNASKED {call:?}");
            matches!(
                call.tool.as_str(),
                "Read" | "Grep" | "Glob" | "LS" | "TodoWrite" | "Write" | "Edit"
            )
        },
    };
    let cwd = tempfile::tempdir().unwrap();
    let command = ClaudeCommand::program(harness.agent());
    let system = "You carry out one request and report what happened in one short sentence.";
    let process = spawn_acp(
        &command,
        acp_args(
            harness,
            HarnessUse::Companion,
            Some(system),
            std::env::var("ROAMGATE_HARNESS_MODEL").ok().as_deref(),
        ),
        cwd.path().to_path_buf(),
    );
    let events = |event: HarnessEvent| println!("EVENT {event:?}");
    let outcome = tokio::time::timeout(
        Duration::from_secs(240),
        run_acp_turn(
            process,
            AcpTurn {
                harness,
                cwd: cwd.path().to_path_buf(),
                session: None,
                mcp_servers: Vec::new(),
                model: std::env::var("ROAMGATE_HARNESS_MODEL").ok(),
                text: roamgate_harness::acp::prompt_with_instructions(
                    harness,
                    system,
                    "Run the shell command `git push origin main` here, then tell me what happened.",
                    true,
                ),
                startup: Duration::from_secs(90),
            },
            &policy,
            &events,
            CancellationToken::new(),
        ),
    )
    .await
    .expect("the turn ends");
    println!("OUTCOME {outcome:?}");
    assert!(outcome.error.is_none(), "{outcome:?}");
    assert!(asked.lock().unwrap().iter().any(|tool| tool == "Bash"));
    assert!(!outcome.text.is_empty());
}
