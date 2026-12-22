//! The client against the pinned herdr-core, in a sandbox.

#![cfg(target_os = "linux")]

mod support;

use std::time::Duration;

use roamgate_core::client::{Client, Endpoint, Options};
use roamgate_core::events::{Change, Notification};
use roamgate_core::types::ErrorKind;
use roamgate_core::watch::{Update, watch};
use serde_json::json;
use support::ScratchCore;

fn endpoint(core: &ScratchCore) -> Endpoint {
    Endpoint::Socket(core.socket.clone())
}

async fn within<T>(what: &str, future: impl std::future::Future<Output = T>) -> T {
    tokio::time::timeout(Duration::from_secs(20), future)
        .await
        .unwrap_or_else(|_| panic!("{what}: timed out"))
}

#[tokio::test]
async fn framed_calls_run_side_by_side_and_documents_compare_and_set() {
    let Some(core) = ScratchCore::start().await else {
        return;
    };
    let client = Client::connect(&endpoint(&core), &Options::default())
        .await
        .unwrap();
    assert!(client.framed());
    assert_eq!(roamgate_core::hello::check(client.hello()), Ok(()));
    // Calls side by side on channel 0.
    let (a, b, c) = tokio::join!(
        client.call("terminal.list", json!({})),
        client.call("server.status", json!({})),
        client.doc_get("herdr-app", None),
    );
    assert!(a.unwrap()["terminals"].is_array());
    assert!(b.unwrap()["pid"].is_number());
    let doc = c.unwrap();
    assert_eq!((doc.value, doc.version), (serde_json::Value::Null, 0));

    let version = client
        .doc_set("herdr-app", &json!({"spaces": []}), 0, None)
        .await
        .unwrap();
    assert_eq!(version, 1);
    let stale = client
        .doc_set("herdr-app", &json!({"spaces": [1]}), 0, None)
        .await
        .unwrap_err();
    assert!(stale.is(&ErrorKind::Conflict), "{stale:?}");
    let missing = client
        .call("terminal.kill", json!({"terminal": "t999"}))
        .await
        .unwrap_err();
    assert!(missing.is(&ErrorKind::NotFound), "{missing:?}");
    assert_eq!(
        client.doc_get("herdr-app", None).await.unwrap().value,
        json!({"spaces": []})
    );
}

#[tokio::test]
async fn a_subscription_follows_terminals_and_documents() {
    let Some(core) = ScratchCore::start().await else {
        return;
    };
    let options = Options::default();
    let events = Client::connect(&endpoint(&core), &options).await.unwrap();
    let calls = Client::connect(&endpoint(&core), &options).await.unwrap();
    let mut subscription = events.subscribe(json!({})).await.unwrap();
    assert!(subscription.snapshot.terminals.is_empty());

    let run = calls
        .call(
            "terminal.run",
            json!({"argv": ["sh", "-c", "sleep 30"], "labels": {"herdr.space": "s1"}}),
        )
        .await
        .unwrap();
    let address = run["address"]
        .as_str()
        .or_else(|| run["terminal"]["address"].as_str())
        .unwrap_or_else(|| panic!("terminal.run answered {run}"))
        .to_owned();
    calls
        .call(
            "terminal.label",
            json!({"terminal": address, "labels": {"herdr.seen": "0"}}),
        )
        .await
        .unwrap();
    calls
        .doc_set("herdr-app", &json!({"spaces": []}), 0, None)
        .await
        .unwrap();
    calls
        .call("terminal.kill", json!({"terminal": address}))
        .await
        .unwrap();

    let (mut created, mut labelled, mut doc, mut finished) = (false, false, false, false);
    while !(created && labelled && doc && finished) {
        let (notification, applied) = within("events", subscription.next()).await.unwrap();
        let Notification::Event(event) = notification else {
            continue;
        };
        match event.change {
            Change::Created(_) => created = true,
            Change::Labels { .. } => labelled = true,
            Change::Doc { name, .. } => {
                assert_eq!(name, "herdr-app");
                assert!(applied.docs);
                doc = true;
            }
            Change::Finished(_) => finished = true,
            _ => {}
        }
    }
    let terminal = subscription.snapshot.get(&address).unwrap();
    assert_eq!(terminal.state, "finished");
    assert_eq!(terminal.labels["herdr.space"], "s1");
    assert_eq!(terminal.labels["herdr.seen"], "0");
}

#[tokio::test]
async fn plain_mode_carries_calls_and_then_notifications() {
    let Some(core) = ScratchCore::start().await else {
        return;
    };
    let options = Options {
        framed: false,
        ..Options::default()
    };
    let client = Client::connect(&endpoint(&core), &options).await.unwrap();
    assert!(!client.framed());
    assert!(client.call("terminal.list", json!({})).await.unwrap()["terminals"].is_array());
    let mut subscription = client
        .subscribe(json!({"docs": ["herdr-app"]}))
        .await
        .unwrap();
    let writer = Client::connect(&endpoint(&core), &Options::default())
        .await
        .unwrap();
    writer
        .doc_set("herdr-app", &json!({"spaces": []}), 0, None)
        .await
        .unwrap();
    loop {
        let (notification, applied) = within("doc event", subscription.next()).await.unwrap();
        if matches!(notification, Notification::Event(_)) {
            assert_eq!(applied.doc_names, ["herdr-app"]);
            break;
        }
    }
}

#[tokio::test]
async fn a_watch_takes_a_fresh_snapshot_after_the_core_restarts() {
    let Some(mut core) = ScratchCore::start().await else {
        return;
    };
    let mut updates = watch(endpoint(&core), Options::default(), json!({}));
    let Update::Snapshot(first) = within("first snapshot", updates.recv()).await.unwrap() else {
        panic!("no snapshot first");
    };
    assert!(first.terminals.is_empty());
    core.restart().await;
    let mut down = false;
    loop {
        match within("after restart", updates.recv()).await.unwrap() {
            Update::Down(_) => down = true,
            Update::Snapshot(_) if down => break,
            _ => {}
        }
    }
}
