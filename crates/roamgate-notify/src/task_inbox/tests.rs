use std::sync::atomic::AtomicI64;

use roamgate_base::paths::Platform;
use tokio::sync::oneshot;

use super::*;

const HOUR: i64 = 60 * 60 * 1_000;

fn inbox(dir: &Path, path: PathBuf, now: Arc<AtomicI64>) -> Arc<TaskInbox> {
    Arc::new(TaskInbox::new(
        DataContext::new(dir, Platform::Unix, None),
        Arc::new(move || Ok(path.clone())),
        Arc::new(move || now.load(Ordering::SeqCst)),
    ))
}

fn source(id: &str, fingerprint: &str, label: &str) -> Source {
    Source {
        connection_id: id.into(),
        fingerprint: fingerprint.into(),
        connection_label: label.into(),
    }
}

const NONE: Option<std::future::Ready<Metadata>> = None;

/// task-inbox.test.ts: "task history survives reopening, expires, and
/// routes against the current connection".
#[tokio::test]
async fn task_history_survives_reopening_expires_and_routes_against_the_current_connection() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("inbox.sqlite");
    let now = Arc::new(AtomicI64::new(30 * HOUR));
    let first = inbox(dir.path(), path.clone(), now.clone());
    let second = inbox(dir.path(), path.clone(), now.clone());
    let alpha = source("alpha", "host-a", "Alpha");
    let beta = source("beta", "host-b", "Beta");
    let at = now.load(Ordering::SeqCst);
    let event = |terminal: &str, kind: &str| json!({"agent": "Codex", "workspaceId": "w1", "paneId": "w1:p1", "terminalId": terminal, "kind": kind});
    first
        .add(&event("term-a", "completed"), &alpha, at, NONE)
        .await
        .unwrap();
    second
        .add(&event("term-b", "blocked"), &beta, at + 1, NONE)
        .await
        .unwrap();
    second
        .add(
            &json!({"agent": "Agent", "kind": "completed", "title": "Custom notification"}),
            &alpha,
            at + 2,
            NONE,
        )
        .await
        .unwrap();
    first.close();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(&path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600);
    }

    let entries = first
        .list(|_, fingerprint| (fingerprint == "host-a").then_some(7))
        .unwrap();
    let pairs: Vec<(&str, &str)> = entries
        .iter()
        .map(|entry| {
            (
                entry["connectionLabel"].as_str().unwrap(),
                entry["kind"].as_str().unwrap(),
            )
        })
        .collect();
    assert_eq!(
        pairs,
        [
            ("Alpha", "completed"),
            ("Beta", "blocked"),
            ("Alpha", "completed")
        ]
    );
    let targets: Vec<&Value> = entries.iter().map(|entry| &entry["target"]).collect();
    assert_eq!(
        targets,
        [
            &Value::Null,
            &Value::Null,
            &json!({
                "connectionId": "alpha",
                "runtimeGeneration": 7,
                "workspaceId": "w1",
                "paneId": "w1:p1",
                "terminalId": "term-a",
            }),
        ]
    );
    assert!(entries[2].get("fingerprint").is_none());
    now.fetch_add(24 * HOUR + 1, Ordering::SeqCst);
    let titles: Vec<Value> = second
        .list(|_, _| Some(10))
        .unwrap()
        .iter()
        .map(|entry| entry["title"].clone())
        .collect();
    assert_eq!(titles, [json!("Custom notification")]);
}

/// task-inbox.test.ts: "task receipts persist while optional metadata
/// reads are pending".
#[tokio::test]
async fn task_receipts_persist_while_optional_metadata_reads_are_pending() {
    let dir = tempfile::tempdir().unwrap();
    let received_at = 30 * HOUR;
    let now = Arc::new(AtomicI64::new(received_at));
    let inbox = inbox(dir.path(), dir.path().join("inbox.sqlite"), now);
    let event =
        json!({"kind": "blocked", "agent": "Codex", "workspaceId": "w1", "paneId": "w1:p1"});
    let source = source("alpha", "host-a", "Alpha");
    let metadata = || Metadata {
        workspace_label: Some("Alpha workspace".into()),
        terminal_id: Some("term-a".into()),
    };
    let start = |at: i64, pending: oneshot::Receiver<Metadata>| {
        let inbox = inbox.clone();
        let event = event.clone();
        let source = source.clone();
        tokio::spawn(async move {
            inbox
                .add(
                    &event,
                    &source,
                    at,
                    Some(async move { pending.await.unwrap_or_default() }),
                )
                .await
        })
    };
    let (tell, pending) = oneshot::channel();
    let enriched = start(received_at, pending);
    // The receipt is kept before the metadata comes.
    let before = loop {
        let listed = inbox.list(|_, _| Some(1)).unwrap();
        if let Some(entry) = listed.into_iter().next() {
            break entry;
        }
        tokio::task::yield_now().await;
    };
    assert_eq!(before["receivedAt"], received_at);
    assert_eq!(before["workspaceLabel"], Value::Null);
    assert_eq!(before["target"], Value::Null);
    tell.send(metadata()).unwrap();
    enriched.await.unwrap().unwrap();
    let listed = inbox.list(|_, _| Some(1)).unwrap();
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0]["id"], before["id"]);
    assert_eq!(listed[0]["receivedAt"], received_at);
    assert_eq!(listed[0]["workspaceLabel"], "Alpha workspace");
    assert_eq!(listed[0]["target"]["terminalId"], "term-a");

    let (tell, interrupted) = oneshot::channel();
    let finishing = start(received_at + 1, interrupted);
    while inbox.list(|_, _| Some(1)).unwrap().len() < 2 {
        tokio::task::yield_now().await;
    }
    inbox.close();
    let after_restart = inbox.list(|_, _| Some(1)).unwrap();
    let kept: Vec<(Value, Value)> = after_restart
        .iter()
        .map(|entry| (entry["receivedAt"].clone(), entry["workspaceLabel"].clone()))
        .collect();
    assert_eq!(
        kept,
        [
            (json!(received_at + 1), Value::Null),
            (json!(received_at), json!("Alpha workspace")),
        ]
    );
    tell.send(metadata()).unwrap();
    finishing.await.unwrap().unwrap();
    assert_eq!(inbox.list(|_, _| Some(1)).unwrap(), after_restart);
}

/// task-inbox.test.ts: "read state migrates existing receipts and is
/// shared across inbox clients".
#[tokio::test]
async fn read_state_migrates_existing_receipts_and_is_shared_across_inbox_clients() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("inbox.sqlite");
    let now = Arc::new(AtomicI64::new(30 * HOUR));
    let first = inbox(dir.path(), path.clone(), now.clone());
    let second = inbox(dir.path(), path.clone(), now.clone());
    let source = source("alpha", "host-a", "Alpha");
    let at = now.load(Ordering::SeqCst);
    first
        .add(
            &json!({"agent": "Codex", "kind": "completed"}),
            &source,
            at,
            NONE,
        )
        .await
        .unwrap();
    first.close();
    rusqlite::Connection::open(&path)
        .unwrap()
        .execute_batch("ALTER TABLE events DROP COLUMN isRead")
        .unwrap();

    assert_eq!(second.unread_count().unwrap(), 1);
    let entry = first.list(|_, _| None).unwrap().remove(0);
    assert_eq!(entry["read"], false);
    assert_eq!(entry["target"], Value::Null);
    let id = entry["id"].as_i64().unwrap();
    first.mark_read(id).unwrap();
    second.mark_read(id).unwrap();
    assert_eq!(second.unread_count().unwrap(), 0);
    let mut read = entry.clone();
    read["read"] = json!(true);
    assert_eq!(second.list(|_, _| None).unwrap(), [read]);

    second
        .add(
            &json!({"agent": "Codex", "kind": "blocked"}),
            &source,
            at,
            NONE,
        )
        .await
        .unwrap();
    first.close();
    assert_eq!(first.unread_count().unwrap(), 1);
    let states: Vec<Value> = first
        .list(|_, _| None)
        .unwrap()
        .iter()
        .map(|entry| entry["read"].clone())
        .collect();
    assert_eq!(states, [json!(false), json!(true)]);
    now.fetch_add(24 * HOUR, Ordering::SeqCst);
    assert_eq!(second.unread_count().unwrap(), 0);
    assert!(second.list(|_, _| None).unwrap().is_empty());
}

/// A file the Bun server made (no user_version, the same table) opens.
#[test]
fn a_bun_inbox_file_opens_as_it_is() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("inbox.sqlite");
    {
        let conn = rusqlite::Connection::open(&path).unwrap();
        conn.execute_batch(SCHEMA).unwrap();
        conn.execute(
            "INSERT INTO events (receivedAt, kind, agent, connectionId, fingerprint, connectionLabel) VALUES (?, 'completed', 'Codex', 'alpha', 'host-a', 'Alpha')",
            params![30 * HOUR],
        )
        .unwrap();
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).unwrap();
    }
    let inbox = inbox(dir.path(), path, Arc::new(AtomicI64::new(30 * HOUR + 1)));
    assert_eq!(inbox.unread_count().unwrap(), 1);
}

#[test]
fn labels_are_trimmed_and_cut_at_200_utf16_units() {
    assert_eq!(label(Some("  x  ")).as_deref(), Some("x"));
    assert_eq!(label(Some("   ")), None);
    assert_eq!(label(None), None);
    assert_eq!(label(Some(&"a".repeat(300))).unwrap().len(), 200);
    assert_eq!(
        label(Some(&"\u{1F600}".repeat(150)))
            .unwrap()
            .chars()
            .count(),
        100
    );
}
