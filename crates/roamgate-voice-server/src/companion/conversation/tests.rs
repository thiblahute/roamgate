use std::sync::Arc;

use roamgate_base::clock::TokioClock;
use serde_json::json;

use super::*;

fn clock() -> Arc<dyn Clock> {
    Arc::new(TokioClock::starting_at(1_000))
}

fn said(kind: &'static str, text: &str) -> Said {
    Said {
        kind,
        text: text.to_owned(),
        ..Said::default()
    }
}

#[tokio::test(start_paused = true)]
async fn every_turn_is_appended_and_read_back_after_a_restart() {
    let root = tempfile::tempdir().unwrap();
    let path = conversation_path(root.path());
    let conversation = Conversation::new(Some(path.clone()), clock());
    assert_eq!(conversation.record(said("heard", "  hello ")), Some(1));
    assert_eq!(
        conversation.record(Said {
            page: Some("pg1".into()),
            channel: Some("typed"),
            ..said("said", "Hi there")
        }),
        Some(2)
    );
    assert_eq!(conversation.record(said("said", "   ")), None);
    let again = Conversation::new(Some(path.clone()), clock());
    let page = again.page(None, None, PAGE_ENTRIES);
    assert_eq!(page.last, 2);
    assert!(!page.more);
    assert_eq!(
        page.to_json(),
        json!({"entries": [
            {"seq": 1, "at": 1000, "kind": "heard", "speaker": "user", "text": "hello"},
            {"seq": 2, "at": 1000, "kind": "said", "speaker": "assistant", "text": "Hi there",
             "channel": "typed", "page": "pg1"},
        ], "more": false, "last": 2, "reacted": 0})
    );
    // It goes on from there.
    assert_eq!(again.record(said("heard", "next")), Some(3));
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(&path).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
    }
}

#[tokio::test(start_paused = true)]
async fn a_line_cut_short_is_skipped_and_the_next_one_starts_on_its_own_line() {
    let root = tempfile::tempdir().unwrap();
    let path = conversation_path(root.path());
    std::fs::write(
        &path,
        "{\"seq\":1,\"at\":5,\"kind\":\"heard\",\"text\":\"a\"}\n{\"seq\":2,\"at\":6,\"ki",
    )
    .unwrap();
    let conversation = Conversation::new(Some(path.clone()), clock());
    assert_eq!(conversation.record(said("said", "b")), Some(2));
    let again = Conversation::new(Some(path), clock());
    let texts: Vec<_> = again
        .page(None, None, 10)
        .entries
        .into_iter()
        .map(|e| e.text)
        .collect();
    assert_eq!(texts, ["a", "b"]);
}

#[tokio::test(start_paused = true)]
async fn pages_go_back_and_forth_by_seq() {
    let conversation = Conversation::new(None, clock());
    for n in 1..=7 {
        conversation.record(said("heard", &format!("t{n}")));
    }
    let seqs = |page: &ConversationPage| page.entries.iter().map(|e| e.seq).collect::<Vec<_>>();
    let newest = conversation.page(None, None, 3);
    assert_eq!(seqs(&newest), [5, 6, 7]);
    assert!(newest.more);
    let older = conversation.page(Some(5), None, 3);
    assert_eq!(seqs(&older), [2, 3, 4]);
    assert!(older.more);
    let oldest = conversation.page(Some(2), None, 3);
    assert_eq!(seqs(&oldest), [1]);
    assert!(!oldest.more);
    let newer = conversation.page(None, Some(5), 10);
    assert_eq!(seqs(&newer), [6, 7]);
    assert_eq!(newer.last, 7);
    assert!(conversation.page(None, Some(7), 10).entries.is_empty());
}

#[tokio::test(start_paused = true)]
async fn the_same_answer_polled_twice_is_one_entry() {
    let conversation = Conversation::new(None, clock());
    assert!(
        conversation
            .record(Said {
                who: Some("claude".into()),
                channel: Some("nowhere"),
                ..said("answer", "Build green")
            })
            .is_some()
    );
    let first = &conversation.page(None, None, 1).entries[0];
    assert_eq!(first.speaker, "claude");
    assert_eq!(first.channel, None);
    assert!(conversation.record(said("answer", "Build green")).is_none());
    assert!(conversation.record(said("said", "Build green")).is_some());
}

#[tokio::test(start_paused = true)]
async fn a_new_conversation_starts_from_the_memory_not_summed_up() {
    let root = tempfile::tempdir().unwrap();
    let memory = root.path().join("companion-memory.json");
    std::fs::write(
        &memory,
        json!({"version": 1, "epoch": 0, "summary": "s", "log": [
            {"seq": 1, "at": 10, "kind": "heard", "text": "earlier"},
            {"seq": 2, "at": 11, "kind": "work", "text": "fix it", "who": "the current session"},
            {"seq": 3, "at": 12, "kind": "bogus", "text": "x"},
        ]})
        .to_string(),
    )
    .unwrap();
    let path = conversation_path(root.path());
    let conversation = Conversation::new(Some(path.clone()), clock());
    conversation.seed_from_memory(&memory);
    let page = conversation.page(None, None, 10);
    assert_eq!(page.entries.len(), 2);
    assert_eq!(page.entries[1].who.as_deref(), Some("the current session"));
    assert_eq!(page.entries[0].at, 10.0);
    // Once it has its file, the memory is never read into it again.
    let again = Conversation::new(Some(path), clock());
    again.seed_from_memory(&memory);
    assert_eq!(again.page(None, None, 10).entries.len(), 2);
}

#[tokio::test(start_paused = true)]
async fn how_and_reactions_are_kept_and_read_back_after_a_restart() {
    let root = tempfile::tempdir().unwrap();
    let path = conversation_path(root.path());
    let conversation = Conversation::new(Some(path.clone()), clock());
    conversation.record(said("heard", "lance les tests"));
    let seq = conversation
        .record(Said {
            how: Some("  Sent to roamgate ".into()),
            ..said("said", "Je lance les tests.")
        })
        .unwrap();
    assert_eq!(
        conversation.react(seq, "👍", true),
        Some(vec!["👍".to_owned()])
    );
    assert_eq!(
        conversation.react(seq, "🎉", true),
        Some(vec!["👍".to_owned(), "🎉".to_owned()])
    );
    assert_eq!(
        conversation.react(seq, "👍", false),
        Some(vec!["🎉".to_owned()])
    );
    assert_eq!(conversation.react(99, "👍", true), None);
    assert_eq!(conversation.react(seq, "  ", true), None);
    let again = Conversation::new(Some(path), clock());
    let entry = again.page(None, None, 10).entries[1].to_json();
    assert_eq!(entry["how"], "Sent to roamgate");
    assert_eq!(entry["reactions"], serde_json::json!(["🎉"]));
    // A reaction line is no entry: the next seq follows the last entry.
    assert_eq!(again.record(said("said", "Les tests passent.")), Some(3));
}

#[tokio::test(start_paused = true)]
async fn the_language_last_spoken_is_french_unless_it_looks_english() {
    let conversation = Conversation::new(None, clock());
    assert_eq!(conversation.last_language(), "French");
    conversation.record(said("heard", "what is on my calendar today"));
    assert_eq!(conversation.last_language(), "English");
    conversation.record(said("said", "Nothing today."));
    assert_eq!(conversation.last_language(), "English");
    conversation.record(said("heard", "qu'est-ce que j'ai demain"));
    assert_eq!(conversation.last_language(), "French");
}
