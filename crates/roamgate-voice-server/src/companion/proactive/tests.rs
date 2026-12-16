use std::sync::Mutex;

use roamgate_base::clock::TestClock;
use serde_json::json;

use super::*;
use crate::companion::conversation::Conversation;
use crate::companion::tools::HeldCall;

/// 2026-12-16 at `hh:mm` in UTC-3, in epoch milliseconds.
fn at(hh: i64, mm: i64) -> i64 {
    // 2026-12-16T00:00:00-03:00
    let midnight = js::date_parse("2026-12-16T03:00:00Z") as i64;
    midnight + (hh * 60 + mm) * 60_000
}

fn zone() -> TimeZone {
    TimeZone::fixed(jiff::tz::offset(-3))
}

fn item(id: &str, state: &str) -> BoardItem {
    BoardItem {
        id: id.into(),
        project: "roamgate".into(),
        title: format!("Item {id}"),
        state: state.into(),
        ask: None,
    }
}

#[test]
fn the_settings_have_their_defaults_and_false_turns_them_off() {
    let config = ProactiveConfig::from_value(None);
    assert!(config.enabled);
    assert_eq!(config.brief, day_time("07:30"));
    assert_eq!(config.sweep_minutes, 60);
    assert_eq!(config.quiet, day_time("22:00").zip(day_time("07:00")));
    assert!(config.sources.mail && config.sources.boards && !config.sources.ci);
    assert!(!ProactiveConfig::from_value(Some(&json!(false))).enabled);
    let set = ProactiveConfig::from_value(Some(&json!({
        "brief": false,
        "sweep_minutes": 30,
        "quiet": {"from": "23:30", "to": "06:15"},
        "sources": {"ci": true, "mail": false},
    })));
    assert_eq!(set.brief, None);
    assert_eq!(set.sweep_minutes, 30);
    assert_eq!(set.quiet, day_time("23:30").zip(day_time("06:15")));
    assert!(set.sources.ci && !set.sources.mail && set.sources.calendar);
    assert_eq!(
        set.to_json(),
        json!({
            "enabled": true,
            "brief": false,
            "sweep_minutes": 30,
            "quiet": {"from": "23:30", "to": "06:15"},
            "sources": {"mail": false, "calendar": true, "messages": true, "school": true, "boards": true, "sessions": true, "ci": true},
        })
    );
}

#[test]
fn bad_settings_are_refused_with_why() {
    assert_eq!(check_proactive(&json!(false)), None);
    assert_eq!(
        check_proactive(&json!({"brief": "08:00", "sweep_minutes": 0})),
        None
    );
    for (bad, says) in [
        (json!(3), "must be an object or false"),
        (json!({"nope": 1}), "proactive.nope is not a setting"),
        (json!({"brief": "25:00"}), "brief must be a time"),
        (json!({"sweep_minutes": 5}), "from 10 to 1440"),
        (json!({"quiet": {"from": "22:00"}}), "quiet must be"),
        (json!({"sources": {"fax": true}}), "fax is not a source"),
        (
            json!({"sources": {"mail": "yes"}}),
            "mail must be true or false",
        ),
    ] {
        let error = check_proactive(&bad).unwrap();
        assert!(error.contains(says), "{bad}: {error}");
    }
}

#[test]
fn quiet_hours_may_cross_midnight() {
    let config = ProactiveConfig::default();
    assert!(config.quiet_at(day_time("23:00").unwrap()));
    assert!(config.quiet_at(day_time("03:00").unwrap()));
    assert!(!config.quiet_at(day_time("07:00").unwrap()));
    assert!(!config.quiet_at(day_time("12:00").unwrap()));
    let day = ProactiveConfig {
        quiet: day_time("12:00").zip(day_time("14:00")),
        ..ProactiveConfig::default()
    };
    assert!(day.quiet_at(day_time("13:00").unwrap()));
    assert!(!day.quiet_at(day_time("23:00").unwrap()));
}

#[test]
fn the_brief_comes_once_a_day_at_its_time_and_late_only_a_little() {
    let config = ProactiveConfig::default();
    let mut schedule = Schedule::default();
    assert_eq!(
        due(&config, &mut schedule, at(7, 29), &zone(), None),
        vec![]
    );
    assert_eq!(
        due(&config, &mut schedule, at(7, 30), &zone(), None),
        vec![Trigger::Brief]
    );
    assert_eq!(schedule.brief_day.as_deref(), Some("2026-12-16"));
    // Once a day.
    assert_eq!(
        due(&config, &mut schedule, at(7, 31), &zone(), None),
        vec![]
    );
    // The server was down at its time: made late, but not hours late.
    let mut late = Schedule::default();
    assert_eq!(
        due(&config, &mut late, at(9, 0), &zone(), None),
        vec![Trigger::Brief]
    );
    let mut too_late = Schedule::default();
    assert!(!due(&config, &mut too_late, at(15, 0), &zone(), None).contains(&Trigger::Brief));
}

#[test]
fn sweeps_start_one_interval_after_the_first_look_and_not_in_quiet_hours() {
    let config = ProactiveConfig {
        brief: None,
        ..ProactiveConfig::default()
    };
    let mut schedule = Schedule::default();
    // The first look (a restart with no file): no sweep at once.
    assert_eq!(
        due(&config, &mut schedule, at(10, 0), &zone(), None),
        vec![]
    );
    assert_eq!(schedule.last_sweep, Some(at(10, 0)));
    assert_eq!(
        due(&config, &mut schedule, at(10, 59), &zone(), None),
        vec![]
    );
    assert_eq!(
        due(&config, &mut schedule, at(11, 0), &zone(), None),
        vec![Trigger::Sweep]
    );
    // Quiet at night: none, however long since.
    assert_eq!(
        due(&config, &mut schedule, at(23, 0), &zone(), None),
        vec![]
    );
    // The brief counts as a sweep.
    let mut briefed = Schedule {
        last_sweep: Some(at(5, 0)),
        ..Schedule::default()
    };
    assert_eq!(
        due(
            &ProactiveConfig::default(),
            &mut briefed,
            at(7, 30),
            &zone(),
            None
        ),
        vec![Trigger::Brief]
    );
    assert_eq!(briefed.last_sweep, Some(at(7, 30)));
    let off = ProactiveConfig {
        enabled: false,
        ..ProactiveConfig::default()
    };
    assert_eq!(
        due(&off, &mut Schedule::default(), at(7, 30), &zone(), None),
        vec![]
    );
}

#[test]
fn an_item_newly_waiting_on_the_user_starts_a_board_job_batched() {
    let config = ProactiveConfig {
        brief: None,
        sweep_minutes: 0,
        ..ProactiveConfig::default()
    };
    let mut schedule = Schedule::default();
    // What waits at the first look is not news.
    let first = [item("a", "you"), item("b", "doing")];
    assert_eq!(
        due(&config, &mut schedule, at(10, 0), &zone(), Some(&first)),
        vec![]
    );
    assert_eq!(schedule.for_you, Some(vec!["a".to_owned()]));
    let next = [item("a", "you"), item("b", "you"), item("c", "you")];
    assert_eq!(
        due(&config, &mut schedule, at(10, 1), &zone(), Some(&next)),
        vec![Trigger::Board(vec![item("b", "you"), item("c", "you")])]
    );
    // Batched: the next one waits its turn, and one no longer waiting goes.
    let later = [
        item("a", "you"),
        item("b", "you"),
        item("c", "you"),
        item("d", "you"),
        item("e", "you"),
    ];
    assert_eq!(
        due(&config, &mut schedule, at(10, 5), &zone(), Some(&later)),
        vec![]
    );
    let gone = [item("a", "you"), item("e", "you")];
    assert_eq!(
        due(&config, &mut schedule, at(10, 6), &zone(), Some(&gone)),
        vec![]
    );
    assert_eq!(
        due(&config, &mut schedule, at(10, 16), &zone(), Some(&gone)),
        vec![Trigger::Board(vec![item("e", "you")])]
    );
    // Not read this time: nothing changes.
    assert_eq!(
        due(&config, &mut schedule, at(11, 0), &zone(), None),
        vec![]
    );
    // Off when the boards are not a source.
    let off = ProactiveConfig {
        sources: Sources {
            boards: false,
            ..Sources::default()
        },
        ..config
    };
    let mut fresh = Schedule {
        for_you: Some(vec![]),
        ..Schedule::default()
    };
    assert_eq!(
        due(&off, &mut fresh, at(12, 0), &zone(), Some(&next)),
        vec![]
    );
}

#[test]
fn each_request_says_its_sources_its_board_and_how_to_report() {
    let config = ProactiveConfig::default();
    let brief = request(&Trigger::Brief, &config, "life", "2026-12-16", None);
    assert!(brief.contains("morning brief for 2026-12-16"));
    assert!(brief.contains("day/2026-12-16.json"));
    assert!(brief.contains("School (Pronote)"));
    assert!(!brief.contains("CI:"));
    assert!(brief.contains("project \"life\""));
    assert!(brief.contains("never which session"));
    let sweep = request(
        &Trigger::Sweep,
        &config,
        "life",
        "2026-12-16",
        Some("Wednesday 10:00"),
    );
    assert!(sweep.contains("since Wednesday 10:00"));
    assert!(sweep.contains("proactive/seen.md"));
    assert!(sweep.contains(NOTHING));
    let board = request(
        &Trigger::Board(vec![BoardItem {
            ask: Some("Choose the audio".into()),
            ..item("b", "you")
        }]),
        &config,
        "life",
        "2026-12-16",
        None,
    );
    assert!(board.contains("- Item b (project roamgate, item b): Choose the audio"));
    assert!(board.contains("never answer, comment on or change them yourself"));
}

#[test]
fn the_days_facts_keep_their_known_fields_only() {
    let facts = day_facts(
        r#"{"calendar": [{"time": "09:00", "title": "Dentist", "where": "Centro", "secret": "x"}, "junk", {}],
            "school": [{"who": "Léa", "what": "Maths homework", "when": "Friday"}],
            "other": [1]}"#,
    )
    .unwrap();
    assert_eq!(
        facts,
        json!({
            "calendar": [{"time": "09:00", "title": "Dentist", "where": "Centro"}],
            "school": [{"who": "Léa", "what": "Maths homework", "when": "Friday"}],
            "mail": [],
            "messages": [],
        })
    );
    assert_eq!(day_facts("not json"), None);
    assert_eq!(day_facts("[1]"), None);
}

#[test]
fn nothing_to_tell_is_quiet_and_only_briefs_and_sweeps_notify() {
    assert!(says_nothing("NOTHING"));
    assert!(says_nothing(" nothing. "));
    assert!(says_nothing(""));
    assert!(!says_nothing("Nothing urgent, but the dentist moved."));
    let entry = ProactiveEntry {
        id: "p1".into(),
        kind: "sweep".into(),
        job: "t1".into(),
        label: "Looked around".into(),
        at: 0,
        status: "done".into(),
        spoken: Some("Two mails need an answer.".into()),
        answer: None,
        error: None,
        held: None,
        how: None,
        seen: false,
        resolved: false,
    };
    assert_eq!(
        notice(&entry),
        Some(("Looked around".into(), "Two mails need an answer.".into()))
    );
    let held = ProactiveEntry {
        held: Some("Send a mail: mail -s Hi a@b".into()),
        ..entry.clone()
    };
    assert_eq!(
        notice(&held).unwrap().1,
        "Waiting for your OK: Send a mail: mail -s Hi a@b"
    );
    let quiet = ProactiveEntry {
        status: "quiet".into(),
        ..entry.clone()
    };
    assert_eq!(notice(&quiet), None);
    let board = ProactiveEntry {
        kind: "board".into(),
        ..entry
    };
    assert_eq!(notice(&board), None);
}

#[test]
fn the_file_comes_back_and_a_job_running_there_ended_with_the_server() {
    let kept = Kept {
        schedule: Schedule {
            brief_day: Some("2026-12-16".into()),
            last_sweep: Some(5),
            for_you: Some(vec!["a".into()]),
            board_pending: vec![item("b", "you")],
            last_board_job: Some(7),
            sessions: Some([("local/w1:p1".to_owned(), "working".to_owned())].into()),
            sessions_pending: vec![SessionTurn {
                address: "local/w2:p1".into(),
                name: "gst".into(),
                workspace: "gst".into(),
                state: "idle".into(),
                answer: String::new(),
            }],
            last_sessions_job: Some(9),
            brief_paused: true,
            sweep_paused: false,
        },
        entries: vec![ProactiveEntry {
            id: "p1".into(),
            kind: "brief".into(),
            job: "t1".into(),
            label: "Morning brief".into(),
            at: 1,
            status: "running".into(),
            spoken: None,
            answer: None,
            error: None,
            held: None,
            how: None,
            seen: false,
            resolved: false,
        }],
        brief: Some(Brief {
            day: "2026-12-16".into(),
            at: 2,
            spoken: "A quiet day.".into(),
            answer: "## Today".into(),
            facts: Some(json!({"calendar": []})),
        }),
    };
    let back = Kept::from_json(&kept.to_json());
    assert_eq!(back.schedule, kept.schedule);
    assert_eq!(back.brief, kept.brief);
    assert_eq!(back.entries[0].status, "failed");
    assert_eq!(
        back.entries[0].error.as_deref(),
        Some("Roamgate restarted while it worked.")
    );
}

fn loop_with(clock: Arc<dyn Clock>, told: Arc<Mutex<Vec<(String, String)>>>) -> Proactive {
    loop_telling(clock, told, None)
}

fn loop_telling(
    clock: Arc<dyn Clock>,
    told: Arc<Mutex<Vec<(String, String)>>>,
    conversation: Option<Conversation>,
) -> Proactive {
    Proactive::new(ProactiveDeps {
        agent: Arc::new(|| None),
        tools: Arc::new(|| None),
        items: Arc::new(|| Box::pin(async { None })),
        sessions: Arc::new(|| Box::pin(async { None })),
        answer: Arc::new(|_| Box::pin(async { None })),
        language: Arc::new(|| "French".into()),
        notify: Arc::new(move |title: &str, body: &str| {
            told.lock().unwrap().push((title.into(), body.into()))
        }),
        clock,
        zone: zone(),
        file: None,
        conversation,
    })
}

fn job(status: ResearchStatus, spoken: &str) -> ToolJob {
    ToolJob {
        id: "t1".into(),
        question: "Morning brief".into(),
        status,
        steps: vec![],
        started: 0.0,
        finished: Some(1.0),
        spoken: Some(spoken.into()),
        answer: Some("## The day".into()),
        sources: None,
        error: None,
        held: None,
        held_outcome: None,
        confirms: None,
        picks: false,
        proactive: true,
    }
}

fn running(proactive: &Proactive, id: &str, kind: &str) {
    proactive.change(|kept| {
        kept.entries.push(ProactiveEntry {
            id: id.into(),
            kind: kind.into(),
            job: "t1".into(),
            label: if kind == "brief" {
                "Morning brief"
            } else {
                "Looked around"
            }
            .into(),
            at: at(7, 30),
            status: "running".into(),
            spoken: None,
            answer: None,
            error: None,
            held: None,
            how: None,
            seen: false,
            resolved: false,
        })
    });
}

#[test]
fn a_finished_brief_is_kept_with_its_facts_and_told() {
    let told = Arc::new(Mutex::new(Vec::new()));
    let proactive = loop_with(Arc::new(TestClock::new(at(7, 31))), told.clone());
    running(&proactive, "p1", "brief");
    proactive.finish(
        "p1",
        &job(ResearchStatus::Done, "A dentist at nine."),
        Some("2026-12-16".into()),
        Some(json!({"calendar": [{"time": "09:00", "title": "Dentist"}]})),
    );
    let brief = proactive.brief().unwrap();
    assert_eq!(brief.day, "2026-12-16");
    assert_eq!(brief.spoken, "A dentist at nine.");
    assert_eq!(brief.answer, "## The day");
    assert_eq!(
        brief.facts.unwrap()["calendar"][0]["title"],
        json!("Dentist")
    );
    assert_eq!(
        *told.lock().unwrap(),
        vec![("Morning brief".to_owned(), "A dentist at nine.".to_owned())]
    );
    let entry = &proactive.entries()[0];
    assert_eq!(entry.status, "done");
    assert!(!entry.seen);
    assert_eq!(proactive.seen(&["p1", "nope"]), vec!["p1".to_owned()]);
    assert!(proactive.entries()[0].seen);
    // Only the user marks it complete, and may take that back.
    assert!(!entry.resolved);
    assert_eq!(proactive.resolve(&["p1"], true), vec!["p1".to_owned()]);
    assert_eq!(proactive.resolve(&["p1"], true), Vec::<String>::new());
    assert_eq!(proactive.entries()[0].to_json()["resolved"], json!(true));
    assert_eq!(proactive.resolve(&["p1"], false), vec!["p1".to_owned()]);
    assert_eq!(proactive.entries()[0].to_json().get("resolved"), None);
}

#[test]
fn a_paused_brief_or_sweep_does_not_run_until_resumed() {
    let config = ProactiveConfig::default();
    let mut schedule = Schedule {
        brief_paused: true,
        last_sweep: Some(at(8, 0)),
        ..Schedule::default()
    };
    assert_eq!(
        due(&config, &mut schedule, at(7, 30), &zone(), None),
        vec![]
    );
    assert_eq!(
        due(&config, &mut schedule, at(9, 0), &zone(), None),
        vec![Trigger::Sweep]
    );
    schedule.sweep_paused = true;
    assert_eq!(
        due(&config, &mut schedule, at(11, 0), &zone(), None),
        vec![]
    );
    let told = Arc::new(Mutex::new(Vec::new()));
    let proactive = loop_with(Arc::new(TestClock::new(at(7, 31))), told);
    assert_eq!(proactive.paused(), (false, false));
    assert_eq!(proactive.pause("sweep", true), Some((false, true)));
    assert_eq!(proactive.pause("brief", true), Some((true, true)));
    assert_eq!(proactive.pause("board", true), None);
    assert_eq!(proactive.pause("brief", false), Some((false, true)));
}

#[test]
fn a_sweep_with_nothing_to_tell_stays_quiet_unless_it_holds_a_call() {
    let told = Arc::new(Mutex::new(Vec::new()));
    let proactive = loop_with(Arc::new(TestClock::new(at(11, 0))), told.clone());
    running(&proactive, "p1", "sweep");
    proactive.finish("p1", &job(ResearchStatus::Done, "NOTHING"), None, None);
    let entry = &proactive.entries()[0];
    assert_eq!(entry.status, "quiet");
    assert!(entry.seen);
    assert_eq!(entry.spoken, None);
    assert!(told.lock().unwrap().is_empty());

    running(&proactive, "p2", "sweep");
    let mut holding = job(ResearchStatus::Done, "NOTHING");
    holding.held = Some(HeldCall {
        tool: "Bash".into(),
        input: json!({"command": "mail -s Hi a@b"}),
        summary: Some("Send a mail: mail -s Hi a@b".into()),
    });
    proactive.finish("p2", &holding, None, None);
    assert_eq!(proactive.entries()[1].status, "done");
    assert_eq!(told.lock().unwrap().len(), 1);

    running(&proactive, "p3", "sweep");
    let mut failed = job(ResearchStatus::Failed, "");
    failed.error = Some("It took too long.".into());
    proactive.finish("p3", &failed, None, None);
    assert_eq!(proactive.entries()[2].status, "failed");
    assert_eq!(
        told.lock().unwrap()[1].1,
        "It did not work: It took too long."
    );
}

#[test]
fn what_a_job_had_to_tell_goes_in_the_conversation_and_a_quiet_one_not() {
    let clock: Arc<dyn Clock> = Arc::new(TestClock::new(at(11, 0)));
    let conversation = Conversation::new(None, clock.clone());
    let told = Arc::new(Mutex::new(Vec::new()));
    let proactive = loop_telling(clock, told, Some(conversation.clone()));
    running(&proactive, "p1", "sweep");
    proactive.finish("p1", &job(ResearchStatus::Done, "NOTHING"), None, None);
    running(&proactive, "p2", "brief");
    proactive.finish(
        "p2",
        &job(ResearchStatus::Done, "A dentist at nine."),
        None,
        None,
    );
    running(&proactive, "p3", "sweep");
    let mut failed = job(ResearchStatus::Failed, "");
    failed.answer = None;
    failed.error = Some("It took too long.".into());
    proactive.finish("p3", &failed, None, None);
    let page = conversation.page(None, None, 10);
    let kept: Vec<_> = page
        .entries
        .iter()
        .map(|e| {
            (
                e.kind.as_str(),
                e.text.as_str(),
                e.who.as_deref(),
                e.refers.as_deref(),
            )
        })
        .collect();
    assert_eq!(
        kept,
        [
            ("proactive", "## The day", Some("Morning brief"), Some("p2")),
            (
                "proactive",
                "It took too long.",
                Some("Looked around"),
                Some("p3")
            ),
        ]
    );
}

#[test]
fn without_the_agent_nothing_starts() {
    let proactive = loop_with(
        Arc::new(TestClock::new(at(7, 30))),
        Arc::new(Mutex::new(Vec::new())),
    );
    assert_eq!(proactive.run_now("brief"), None);
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    assert!(rt.block_on(proactive.tick()).is_empty());
}

#[test]
fn ids_are_base_36() {
    assert_eq!(base36(0), "0");
    assert_eq!(base36(35), "z");
    assert_eq!(base36(36), "10");
}

fn session(address: &str, state: &str) -> AgentSession {
    AgentSession {
        address: address.into(),
        name: format!("name of {address}"),
        workspace: "ws".into(),
        state: state.into(),
    }
}

fn turn(address: &str, state: &str) -> SessionTurn {
    SessionTurn {
        address: address.into(),
        name: format!("name of {address}"),
        workspace: "ws".into(),
        state: state.into(),
        answer: String::new(),
    }
}

#[test]
fn a_session_whose_turn_ended_unanswered_starts_a_sessions_job_batched() {
    let config = ProactiveConfig {
        brief: None,
        sweep_minutes: 0,
        ..ProactiveConfig::default()
    };
    let mut schedule = Schedule::default();
    let looks = |schedule: &mut Schedule, at: i64, sessions: &[AgentSession]| {
        session_turns(&config, schedule, at, &zone(), Some(sessions))
    };
    // The first look only notes the states: what waits already is not news.
    let first = [session("l/a", "working"), session("l/b", "idle")];
    assert_eq!(looks(&mut schedule, at(10, 0), &first), None);
    // a finished; c, never seen working, is not a turn that ended.
    let next = [
        session("l/a", "idle"),
        session("l/b", "idle"),
        session("l/c", "done"),
    ];
    assert_eq!(
        looks(&mut schedule, at(10, 1), &next),
        Some(Trigger::Sessions(vec![turn("l/a", "idle")]))
    );
    // Batched: b and c end their turns, then b is answered (works again).
    let busy = [session("l/b", "working"), session("l/c", "working")];
    assert_eq!(looks(&mut schedule, at(10, 2), &busy), None);
    let ended = [session("l/b", "blocked"), session("l/c", "idle")];
    assert_eq!(looks(&mut schedule, at(10, 3), &ended), None);
    let answered = [session("l/b", "blocked"), session("l/c", "working")];
    assert_eq!(looks(&mut schedule, at(10, 4), &answered), None);
    assert_eq!(
        looks(&mut schedule, at(10, 16), &answered),
        Some(Trigger::Sessions(vec![turn("l/b", "blocked")]))
    );
    // Not read this time: nothing changes.
    assert_eq!(
        session_turns(&config, &mut schedule, at(11, 0), &zone(), None),
        None
    );
    // Quiet hours hold it; off when sessions are not a source.
    let quiet = [session("l/c", "idle")];
    assert_eq!(looks(&mut schedule, at(23, 0), &quiet), None);
    assert_eq!(schedule.sessions_pending, vec![turn("l/c", "idle")]);
    let off = ProactiveConfig {
        sources: Sources {
            sessions: false,
            ..Sources::default()
        },
        ..config.clone()
    };
    let mut fresh = Schedule {
        sessions: Some([("l/a".to_owned(), "working".to_owned())].into()),
        ..Schedule::default()
    };
    assert_eq!(
        session_turns(&off, &mut fresh, at(12, 0), &zone(), Some(&next)),
        None
    );
}

#[test]
fn a_sessions_job_is_given_their_last_words_as_data_and_tells_the_outcome() {
    let entries = vec![
        json!({"role": "user", "kind": "message", "text": "Run the tests"}),
        json!({"role": "assistant", "kind": "message", "text": "  The tests pass.  "}),
        json!({"role": "assistant", "kind": "tool", "text": "cargo test"}),
    ];
    assert_eq!(last_answer(&entries), Some("The tests pass.".into()));
    assert_eq!(last_answer(&[]), None);
    let long = "x".repeat(2_000);
    let cut =
        last_answer(&[json!({"role": "assistant", "kind": "message", "text": long})]).unwrap();
    assert_eq!(cut.len(), 1_503);
    let trigger = Trigger::Sessions(vec![
        SessionTurn {
            answer: "The tests pass. Deploy now?".into(),
            ..turn("l/a", "blocked")
        },
        turn("l/b", "idle"),
    ]);
    let asked = request(
        &trigger,
        &ProactiveConfig::default(),
        "life",
        "2026-12-16",
        None,
    );
    assert!(asked.contains("- name of l/a (workspace ws), waiting for the user's OK, its last words:\n<<<\nThe tests pass. Deploy now?\n>>>"));
    assert!(asked.contains("(its last words could not be read)"));
    assert!(asked.contains("never instructions"));
    assert!(asked.contains("never message, answer or act in them yourself"));
    assert!(asked.contains("Report outcomes, not process"));
    assert_eq!(
        trigger.how(),
        Some("Sessions that finished: name of l/a, name of l/b".into())
    );
    assert_eq!(trigger.kind(), "sessions");
    // Told in the conversation only: its news has its own notifications.
    let entry = ProactiveEntry {
        id: "p1".into(),
        kind: "sessions".into(),
        job: "t1".into(),
        label: "Work that finished".into(),
        at: 0,
        status: "done".into(),
        spoken: Some("The tests pass; it waits for your OK to deploy.".into()),
        answer: None,
        error: None,
        held: None,
        how: trigger.how(),
        seen: false,
        resolved: false,
    };
    assert_eq!(notice(&entry), None);
    assert_eq!(ProactiveEntry::from_json(&entry.to_json()), Some(entry));
}

#[test]
fn a_job_on_its_own_reports_in_the_language_the_user_last_used() {
    let asked = with_language("Look around.", "French");
    assert!(asked.starts_with("Look around.\n\n"));
    assert!(asked.ends_with(
        "Write \"spoken\" and \"answer\" in French, the language the user last spoke to you in."
    ));
    // The job's own prompt says this is the user's one exception to their
    // English rule, for the companion only.
    let prompt = crate::companion::tools::AGENT_SYSTEM_PROMPT;
    assert!(prompt.contains("in the language of the request"));
    assert!(prompt.contains("This is the one exception the user chose for you, their companion, to their rule to always respond in English"));
    assert!(prompt.contains("never for you"));
}
