//! The layout document and its writer against the pinned herdr-core, in a
//! sandbox.

#![cfg(target_os = "linux")]

mod support;

use std::sync::Arc;
use std::time::Duration;

use roamgate_core::client::{Client, Endpoint, Options};
use roamgate_core::labels;
use roamgate_core::layout::actor::{self, Layout};
use roamgate_core::layout::{Axis, Node, Space, Tab, fresh_id};
use roamgate_core::types::ErrorKind;
use serde_json::{Value, json};
use support::ScratchCore;

async fn connect(core: &ScratchCore) -> Arc<Client> {
    Arc::new(
        Client::connect(&Endpoint::Socket(core.socket.clone()), &Options::default())
            .await
            .unwrap(),
    )
}

/// Starts a terminal labelled for `space` and `tab`, as Roamgate starts
/// one; answers its address.
async fn run(client: &Client, space: &str, tab: &str) -> String {
    let run = client
        .call(
            "terminal.run",
            json!({"argv": ["sh", "-c", "sleep 60"], "labels": labels::started(space, tab)}),
        )
        .await
        .unwrap();
    run["address"]
        .as_str()
        .or_else(|| run["terminal"]["address"].as_str())
        .unwrap_or_else(|| panic!("terminal.run answered {run}"))
        .to_owned()
}

/// Waits until `terminal` is finished or gone.
async fn ended(client: &Client, terminal: &str) {
    for _ in 0..100 {
        match client
            .call("terminal.get", json!({ "terminal": terminal }))
            .await
        {
            Ok(answer) => {
                let state = answer["state"]
                    .as_str()
                    .or_else(|| answer["terminal"]["state"].as_str());
                if state == Some("finished") {
                    return;
                }
            }
            Err(error) if error.is(&ErrorKind::NotFound) => return,
            Err(error) => panic!("terminal.get {terminal}: {error:?}"),
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    panic!("{terminal} still runs after it closed");
}

async fn live(client: &Client, terminal: &str) -> bool {
    let answer = client
        .call("terminal.get", json!({ "terminal": terminal }))
        .await
        .unwrap();
    answer["state"]
        .as_str()
        .or_else(|| answer["terminal"]["state"].as_str())
        == Some("live")
}

#[tokio::test]
async fn a_space_is_split_read_back_and_closed_with_its_terminals() {
    let Some(core) = ScratchCore::start().await else {
        return;
    };
    let client = connect(&core).await;
    let layout = Layout::spawn(client.clone(), None);
    let (space, tab) = (fresh_id("s"), fresh_id("t"));
    let (pane_a, pane_b, row) = (fresh_id("p"), fresh_id("p"), fresh_id("n"));
    let first = run(&client, &space, &tab).await;
    let second = run(&client, &space, &tab).await;

    let (written, _) = layout
        .edit({
            let (space, tab, pane_a, first) =
                (space.clone(), tab.clone(), pane_a.clone(), first.clone());
            move |document| {
                document.add_space(Space::new(
                    &space,
                    "work",
                    "/tmp",
                    Tab::new(&tab, "main", &pane_a, &first),
                ));
                Ok(Value::Null)
            }
        })
        .await
        .unwrap();
    assert_eq!(written.version, 1);
    layout
        .edit({
            let (pane_a, pane_b, row, second) =
                (pane_a.clone(), pane_b.clone(), row.clone(), second.clone());
            move |document| {
                document.split(
                    &pane_a,
                    Axis::Row,
                    Node::pane(pane_b.clone(), second.clone()),
                    row.clone(),
                )?;
                Ok(Value::Null)
            }
        })
        .await
        .unwrap();

    // Another client (the app, or Roamgate after a restart) reads the same
    // layout, in the app's format.
    let other = connect(&core).await;
    let read = actor::read(&other, None).await.unwrap();
    assert_eq!(read.version, 2);
    let tab_read = read.document.tab(&tab).expect("the tab");
    let mut terminals = tab_read.root.terminals();
    terminals.sort();
    let mut want = vec![first.clone(), second.clone()];
    want.sort();
    assert_eq!(terminals, want);
    assert_eq!(
        read.document.pane_of(&second).map(|pane| pane.id.clone()),
        Some(pane_b.clone())
    );
    let raw = other.doc_get("herdr-app", None).await.unwrap().value;
    assert_eq!(raw["spaces"][0]["id"], json!(space));
    assert_eq!(raw["spaces"][0]["tabs"][0]["id"], json!(tab));

    // Closing a pane ends its terminal and keeps the other.
    let (_, closed) = layout
        .close({
            let pane_b = pane_b.clone();
            move |document| document.close_pane(&pane_b)
        })
        .await
        .unwrap();
    assert_eq!(closed.terminals, vec![second.clone()]);
    assert!(!closed.tab && !closed.space);
    ended(&client, &second).await;
    assert!(live(&client, &first).await);

    // Closing the space ends the rest and leaves no space.
    let (written, closed) = layout
        .close({
            let space = space.clone();
            move |document| document.close_space(&space)
        })
        .await
        .unwrap();
    assert_eq!(closed.terminals, vec![first.clone()]);
    assert!(closed.space);
    assert!(written.document.spaces.is_empty());
    ended(&client, &first).await;
}

#[tokio::test]
async fn two_writers_both_land_by_reading_again() {
    let Some(core) = ScratchCore::start().await else {
        return;
    };
    let (one, two) = (connect(&core).await, connect(&core).await);
    let first = Layout::spawn(one.clone(), None);
    let second = Layout::spawn(two.clone(), None);
    first
        .edit(|document| {
            document.add_space(Space::new(
                "s1",
                "one",
                "/tmp",
                Tab::new("t1", "main", "p1", "x1"),
            ));
            Ok(Value::Null)
        })
        .await
        .unwrap();

    // Each writer renames or adds while the other writes too: every edit
    // lands, none overwrites the other's.
    let edits = (0..6).map(|index| {
        let writer = if index % 2 == 0 {
            first.clone()
        } else {
            second.clone()
        };
        async move {
            writer
                .edit(move |document| {
                    let id = format!("tab{index}");
                    document.add_tab(
                        "s1",
                        Tab::new(&id, &id, &format!("p{index}x"), &format!("x{index}")),
                    )?;
                    Ok(Value::Null)
                })
                .await
        }
    });
    for result in futures_join(edits).await {
        result.unwrap();
    }
    // A stale write by hand is refused, as the writer expects.
    let stale = one
        .doc_set("herdr-app", &json!({"spaces": []}), 1, None)
        .await
        .unwrap_err();
    assert!(stale.is(&ErrorKind::Conflict), "{stale:?}");

    let read = actor::read(&two, None).await.unwrap();
    let names: Vec<&str> = read.document.spaces[0]
        .tabs
        .iter()
        .map(|tab| tab.id.as_str())
        .collect();
    assert_eq!(names.len(), 7, "{names:?}");
    for index in 0..6 {
        assert!(names.contains(&format!("tab{index}").as_str()), "{names:?}");
    }
    assert_eq!(read.version, 7);
}

/// Runs the futures side by side and answers their results in order.
async fn futures_join<F: std::future::Future + Send + 'static>(
    futures: impl Iterator<Item = F>,
) -> Vec<F::Output>
where
    F::Output: Send + 'static,
{
    let handles: Vec<_> = futures.map(tokio::spawn).collect();
    let mut results = Vec::new();
    for handle in handles {
        results.push(handle.await.unwrap());
    }
    results
}
