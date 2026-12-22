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
    assert_eq!(config.board_minutes, 60);
    assert_eq!(config.quiet, day_time("22:00").zip(day_time("07:00")));
    assert!(config.sources.mail && config.sources.boards);
    assert!(config.personal_boards.is_empty());
    assert!(!ProactiveConfig::from_value(Some(&json!(false))).enabled);
    let set = ProactiveConfig::from_value(Some(&json!({
        "brief": false,
        "sweep_minutes": 30,
        "board_minutes": 120,
        "quiet": {"from": "23:30", "to": "06:15"},
        "sources": {"ci": true, "sessions": true, "mail": false},
        "personal_boards": ["family", " ", "home"],
    })));
    assert_eq!(set.brief, None);
    assert_eq!(set.sweep_minutes, 30);
    assert_eq!(set.board_minutes, 120);
    assert_eq!(set.quiet, day_time("23:30").zip(day_time("06:15")));
    assert!(!set.sources.mail && set.sources.calendar);
    assert_eq!(set.personal_boards, vec!["family", "home"]);
    assert!(set.personal("life", "life") && set.personal("life", "home"));
    assert!(!set.personal("life", "roamgate"));
    assert_eq!(
        set.to_json(),
        json!({
            "enabled": true,
            "brief": false,
            "sweep_minutes": 30,
            "board_minutes": 120,
            "quiet": {"from": "23:30", "to": "06:15"},
            "sources": {"mail": false, "calendar": true, "messages": true, "school": true, "boards": true},
            "personal_boards": ["family", "home"],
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
        (
            json!({"board_minutes": 5}),
            "board_minutes must be from 10 to 1440",
        ),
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
    // At most every board_minutes (an hour by default).
    assert_eq!(
        due(&config, &mut schedule, at(10, 16), &zone(), Some(&gone)),
        vec![]
    );
    assert_eq!(
        due(&config, &mut schedule, at(11, 1), &zone(), Some(&gone)),
        vec![Trigger::Board(vec![item("e", "you")])]
    );
    // Not read this time: nothing changes.
    assert_eq!(
        due(&config, &mut schedule, at(11, 30), &zone(), None),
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
    let brief = request(
        &Trigger::Brief,
        &config,
        "life",
        "2026-12-16",
        None,
        &Known::default(),
    );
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
        &Known::default(),
    );
    assert!(sweep.contains("since Wednesday 10:00"));
    assert!(sweep.contains("proactive/seen.md"));
    assert!(sweep.contains(NOTHING));
    // A dated item whose date passed is asked about, never left in
    // you or verify without an ask.
    for request in [&brief, &sweep] {
        assert!(request.contains(
            "state \"you\" with ask \"C'était fait ?\" and answers \"Fait\" and \"Reporté\""
        ));
        assert!(request.contains("Never move an item to \"you\" or \"verify\" without an ask"));
    }
    let board = request(
        &Trigger::Board(vec![BoardItem {
            ask: Some("Choose the audio".into()),
            ..item("b", "you")
        }]),
        &config,
        "life",
        "2026-12-16",
        None,
        &Known::default(),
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
        subject: None,
        updates: 0,
        updated: None,
        into: None,
        card: None,
        told: false,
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
            subject: None,
            updates: 0,
            updated: None,
            into: None,
            card: None,
            told: false,
        }],
        brief: Some(Brief {
            day: "2026-12-16".into(),
            at: 2,
            spoken: "A quiet day.".into(),
            answer: "## Today".into(),
            facts: Some(json!({"calendar": []})),
        }),
        subjects: Default::default(),
        told: None,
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
        title: None,
        subject: None,
        sources: None,
        error: None,
        held: None,
        held_outcome: None,
        confirms: None,
        picks: false,
        proactive: true,
        card: None,
    }
}

/// A card that needs the user's decision (rule 1): it is told.
fn decision() -> Option<crate::companion::rules::Card> {
    crate::companion::rules::Card::from_json(Some(&json!({
        "source": "mail", "why": "Alex waits for an answer", "rules": ["decision"]
    })))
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
            subject: None,
            updates: 0,
            updated: None,
            into: None,
            card: None,
            told: false,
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
fn a_finished_job_takes_the_title_it_gave_but_the_brief_keeps_its_name() {
    let told = Arc::new(Mutex::new(Vec::new()));
    let proactive = loop_with(Arc::new(TestClock::new(at(7, 31))), told.clone());
    running(&proactive, "p1", "brief");
    running(&proactive, "p2", "sweep");
    let titled = ToolJob {
        title: Some("Answer Alex".into()),
        card: decision(),
        ..job(ResearchStatus::Done, "Alex asked about Sunday.")
    };
    proactive.finish("p1", &titled, None, None);
    proactive.finish("p2", &titled, None, None);
    let labels: Vec<String> = proactive.entries().into_iter().map(|e| e.label).collect();
    assert_eq!(labels, vec!["Morning brief", "Answer Alex"]);
    assert_eq!(told.lock().unwrap()[1].0, "Answer Alex");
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

    // A technical failure is not news: kept in the list, not told.
    running(&proactive, "p3", "sweep");
    let mut failed = job(ResearchStatus::Failed, "");
    failed.error = Some("It took too long.".into());
    proactive.finish("p3", &failed, None, None);
    assert_eq!(proactive.entries()[2].status, "failed");
    assert_eq!(told.lock().unwrap().len(), 1);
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
    // The failed sweep is not news: only the brief is told.
    assert_eq!(
        kept,
        [("proactive", "## The day", Some("Morning brief"), Some("p2"))]
    );
}

#[test]
fn only_cards_that_meet_the_rules_interrupt_within_three_a_day() {
    use crate::companion::rules::Card;
    let told = Arc::new(Mutex::new(Vec::new()));
    let proactive = loop_with(Arc::new(TestClock::new(at(11, 0))), told.clone());
    let card = |rules: serde_json::Value, due: Option<&str>| {
        let mut value = json!({"source": "mail", "why": "x", "rules": rules});
        if let Some(due) = due {
            value["due"] = json!(due);
        }
        Card::from_json(Some(&value))
    };
    let run = |id: &str, card: Option<Card>| {
        running(&proactive, id, "sweep");
        let finished = ToolJob {
            card,
            subject: Some(format!("subject {id}")),
            ..job(ResearchStatus::Done, &format!("Told {id}."))
        };
        proactive.finish(id, &finished, None, None);
    };
    // A suggestion (no rule), an obligation and a far deadline: quiet.
    run("s1", card(json!([]), None));
    run("s2", card(json!(["obligation"]), None));
    run("s3", card(json!(["deadline"]), Some("2026-12-18")));
    assert!(told.lock().unwrap().is_empty());
    let quiet = proactive.entries();
    assert!(quiet.iter().all(|e| e.status == "done" && !e.told));
    assert_eq!(quiet[1].to_json()["important"], json!(true));
    assert_eq!(quiet[0].to_json()["important"], json!(false));
    // A deadline today and decisions: told, three a day.
    run("d1", card(json!(["deadline"]), Some("2026-12-16")));
    run("d2", card(json!(["decision"]), None));
    run("d3", card(json!(["decision"]), None));
    run("d4", card(json!(["decision"]), None));
    assert_eq!(told.lock().unwrap().len(), 3);
    // A decision due today always gets through.
    run(
        "d5",
        card(json!(["decision", "deadline"]), Some("2026-12-16")),
    );
    assert_eq!(told.lock().unwrap().len(), 4);
    let told_ids: Vec<String> = proactive
        .entries()
        .into_iter()
        .filter(|e| e.told)
        .map(|e| e.id)
        .collect();
    assert_eq!(told_ids, ["d1", "d2", "d3", "d5"]);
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

#[test]
fn only_personal_boards_and_no_code_work_reach_the_loop() {
    // Retired sources are still read, and ignored.
    assert_eq!(
        check_proactive(&json!({"sources": {"sessions": true, "ci": false}})),
        None
    );
    assert!(
        check_proactive(&json!({"personal_boards": "home"}))
            .unwrap()
            .contains("must be a list of board names")
    );
    let config = ProactiveConfig::from_value(Some(&json!({"personal_boards": ["home"]})));
    let asked = request(
        &Trigger::Sweep,
        &config,
        "life",
        "2026-12-16",
        None,
        &Known::default(),
    );
    assert!(asked.starts_with("You are the user's personal assistant"));
    assert!(asked.contains("stay out of them, never make a task"));
    assert!(asked.contains("personal boards (projects \"life\", \"home\")"));
    assert!(asked.contains("Every other board is the user's work"));
    assert!(!asked.contains("Agent sessions") && !asked.contains("CI:"));
    assert!(asked.contains("Also give \"title\""));
    let brief = request(
        &Trigger::Brief,
        &config,
        "life",
        "2026-12-16",
        None,
        &Known::default(),
    );
    assert!(brief.contains("only how many items wait on the user there"));
    let prompt = crate::companion::tools::AGENT_SYSTEM_PROMPT;
    assert!(prompt.contains("never make a task, a reminder or a board item about code"));
}

#[test]
fn a_card_says_what_it_is_about() {
    let one = BoardItem {
        title: "Sam's dentist appointment Friday 13:00".into(),
        ..item("a", "you")
    };
    assert_eq!(board_label(std::slice::from_ref(&one)), one.title);
    assert_eq!(
        board_label(&[one.clone(), item("b", "you"), item("c", "you")]),
        "Sam's dentist appointment Friday 13:00 and 2 more"
    );
}

#[test]
fn older_code_runs_are_kept_but_not_listed() {
    let config = ProactiveConfig::from_value(Some(&json!({"personal_boards": ["home"]})));
    let entry = |kind: &str, how: Option<&str>| ProactiveEntry {
        id: "p1".into(),
        kind: kind.into(),
        job: "t1".into(),
        label: "x".into(),
        at: 0,
        status: "done".into(),
        spoken: None,
        answer: None,
        error: None,
        held: None,
        how: how.map(str::to_owned),
        seen: false,
        resolved: false,
        subject: None,
        updates: 0,
        updated: None,
        into: None,
        card: None,
        told: false,
    };
    let personal = Some(("life", &config));
    assert!(!personal_entry(&entry("sessions", None), personal));
    assert!(!personal_entry(&entry("sessions", None), None));
    assert!(personal_entry(&entry("sweep", None), personal));
    let work = entry(
        "board",
        Some("Items waiting on you: Pick a negotiation (gst2), Land it (roamgate)"),
    );
    assert!(!personal_entry(&work, personal));
    let mixed = entry(
        "board",
        Some("Items waiting on you: Pick (gst2), School trip (Paris) form (home)"),
    );
    assert!(personal_entry(&mixed, personal));
    // Kept in the file as it was.
    assert_eq!(ProactiveEntry::from_json(&work.to_json()), Some(work));
}

#[test]
fn a_job_on_its_own_reports_with_the_companions_rules() {
    let asked = with_rules("Look around.", "French");
    assert!(asked.starts_with("Look around.\n\n"));
    assert!(asked.contains(&crate::companion::rules::own_job_rules("French")));
    assert!(asked.ends_with(crate::companion::rules::TRIAGE));
    // The job's own prompt says this is the user's one exception to their
    // English rule, for the companion only, and takes the request's
    // Language line.
    let prompt = crate::companion::tools::AGENT_SYSTEM_PROMPT;
    assert!(prompt.contains("in the language its Language line names"));
    assert!(prompt.contains("This is the one exception the user chose for you, their companion, to their rule to always respond in English"));
    assert!(prompt.contains("never for you"));
}

fn about(spoken: &str, subject: &str) -> ToolJob {
    ToolJob {
        title: Some("Answer Alex".into()),
        subject: Some(subject.into()),
        card: decision(),
        ..job(ResearchStatus::Done, spoken)
    }
}

#[test]
fn one_card_per_subject_updated_only_when_something_changed() {
    let told = Arc::new(Mutex::new(Vec::new()));
    let proactive = loop_with(Arc::new(TestClock::new(at(9, 0))), told.clone());
    running(&proactive, "p1", "sweep");
    proactive.finish(
        "p1",
        &about("Alex asks about Saturday.", "Mail  Alex: Saturday"),
        None,
        None,
    );
    // The same subject, the same words: no update, nothing told.
    running(&proactive, "p2", "sweep");
    proactive.finish(
        "p2",
        &about("alex asks about  Saturday.", "mail alex: saturday"),
        None,
        None,
    );
    // Something changed: the card is updated and told under its id.
    running(&proactive, "p3", "sweep");
    proactive.finish(
        "p3",
        &about("Alex now asks for Sunday.", "mail alex: saturday"),
        None,
        None,
    );
    let entries = proactive.entries();
    let cards = entries
        .iter()
        .filter(|e| e.status == "done")
        .collect::<Vec<_>>();
    assert_eq!(cards.len(), 1);
    assert_eq!(cards[0].id, "p1");
    assert_eq!(cards[0].subject.as_deref(), Some("mail alex: saturday"));
    assert_eq!(
        cards[0].spoken.as_deref(),
        Some("Alex now asks for Sunday.")
    );
    assert_eq!(cards[0].updates, 1);
    assert_eq!(cards[0].updated, Some(at(9, 0)));
    assert!(!cards[0].seen);
    for id in ["p2", "p3"] {
        let run = entries.iter().find(|e| e.id == id).unwrap();
        assert_eq!(run.status, "quiet");
        assert_eq!(run.into.as_deref(), Some("p1"));
    }
    assert_eq!(
        told.lock()
            .unwrap()
            .iter()
            .map(|(_, body)| body.as_str())
            .collect::<Vec<_>>(),
        vec!["Alex asks about Saturday.", "Alex now asks for Sunday."]
    );
    // Once the user resolved it, the subject makes a new card.
    proactive.resolve(&["p1"], true);
    running(&proactive, "p4", "sweep");
    proactive.finish(
        "p4",
        &about("Alex wrote again.", "mail alex: saturday"),
        None,
        None,
    );
    let p4 = proactive
        .entries()
        .into_iter()
        .find(|e| e.id == "p4")
        .unwrap();
    assert_eq!((p4.status.as_str(), p4.into), ("done", None));
}

#[test]
fn a_quiet_run_makes_no_card() {
    let told = Arc::new(Mutex::new(Vec::new()));
    let proactive = loop_with(Arc::new(TestClock::new(at(9, 0))), told.clone());
    running(&proactive, "p1", "sweep");
    proactive.finish("p1", &about(NOTHING, "mail alex: saturday"), None, None);
    let entry = &proactive.entries()[0];
    assert_eq!(entry.status, "quiet");
    assert!(entry.seen);
    assert!(told.lock().unwrap().is_empty());
    assert!(proactive.known("2026-12-16").cards.is_empty());
}

#[test]
fn the_subject_index_is_kept_and_trimmed_with_its_cards() {
    let mut kept = Kept::default();
    kept.subjects.insert("item b".into(), "p1".into());
    kept.subjects.insert("event dentist".into(), "p9".into());
    let card = ProactiveEntry {
        id: "p1".into(),
        kind: "board".into(),
        job: "t1".into(),
        label: "Choose the audio".into(),
        at: at(9, 0),
        status: "done".into(),
        spoken: Some("It waits on you.".into()),
        answer: None,
        error: None,
        held: None,
        how: None,
        seen: true,
        resolved: false,
        subject: Some("item b".into()),
        updates: 2,
        updated: Some(at(10, 0)),
        into: None,
        card: None,
        told: false,
    };
    kept.entries.push(card.clone());
    let back = Kept::from_json(&kept.to_json());
    assert_eq!(back.subjects, kept.subjects);
    assert_eq!(back.entries[0], card);
    // A subject whose card is gone or resolved leaves the index.
    let mut trimmed = back;
    trimmed.trim(at(10, 0));
    assert_eq!(trimmed.subjects.keys().collect::<Vec<_>>(), vec!["item b"]);
    trimmed.entries[0].resolved = true;
    trimmed.trim(at(10, 0));
    assert!(trimmed.subjects.is_empty());
}

#[test]
fn a_job_is_told_its_open_cards_and_todays_brief_but_the_brief_is_not() {
    let proactive = loop_with(Arc::new(TestClock::new(at(9, 0))), Default::default());
    running(&proactive, "p0", "brief");
    proactive.finish(
        "p0",
        &job(ResearchStatus::Done, "A dentist at nine."),
        Some("2026-12-16".into()),
        None,
    );
    running(&proactive, "p1", "sweep");
    proactive.finish(
        "p1",
        &about("Alex asks about Saturday.", "mail alex: saturday"),
        None,
        None,
    );
    let known = proactive.known("2026-12-16");
    assert_eq!(
        known.cards,
        vec![(
            "mail alex: saturday".to_owned(),
            "Answer Alex".to_owned(),
            "Alex asks about Saturday.".to_owned()
        )]
    );
    assert_eq!(known.brief.as_deref(), Some("## The day"));
    assert_eq!(proactive.known("2026-12-17").brief, None);
    let config = ProactiveConfig::default();
    let sweep = request(&Trigger::Sweep, &config, "life", "2026-12-16", None, &known);
    assert!(sweep.contains("Today's morning brief already told the user"));
    assert!(
        sweep.contains("- subject \"mail alex: saturday\": Answer Alex: Alex asks about Saturday.")
    );
    let brief = request(&Trigger::Brief, &config, "life", "2026-12-16", None, &known);
    assert!(!brief.contains("morning brief already told"));
    assert!(brief.contains("Already on the user's task cards"));
}

#[test]
fn the_users_comments_on_an_item_ask_for_one_action_and_an_answer_in_each_thread() {
    let item = BoardItem {
        project: "life".into(),
        title: "Rendez-vous dentiste de Sam".into(),
        ..item("fe5c7365", "open")
    };
    let comments =
        "- [d79e89cb] on the item:\n  Yes, confirm\n\n- [5a61c8c9] on the item:\n  Yes, confirm";
    let trigger = Trigger::Comment(item, comments.into());
    assert_eq!(trigger.kind(), "comment");
    assert_eq!(
        trigger.how().as_deref(),
        Some("Your comments on Rendez-vous dentiste de Sam (life)")
    );
    let asked = request(
        &trigger,
        &ProactiveConfig::default(),
        "life",
        "2026-12-17",
        None,
        &Known::default(),
    );
    assert!(asked.contains("item fe5c7365"));
    assert!(asked.contains(comments));
    assert!(asked.contains("life_list tool (item: fe5c7365)"));
    assert!(asked.contains("act on it once, and answer each thread"));
    assert!(asked.contains("never do it twice"));
    assert!(asked.contains("waits for the user's yes"));
    assert!(asked.contains("life_reply tool (item: fe5c7365"));
}

#[test]
fn a_comment_job_notifies_only_what_it_holds_for_the_users_yes() {
    let entry = ProactiveEntry {
        id: "p1".into(),
        kind: "comment".into(),
        job: "t1".into(),
        label: "Rendez-vous dentiste de Sam".into(),
        at: 0,
        status: "done".into(),
        spoken: Some("Réponse donnée dans le fil.".into()),
        answer: None,
        error: None,
        held: None,
        how: None,
        seen: false,
        resolved: false,
        subject: Some("item fe5c7365".into()),
        updates: 0,
        updated: None,
        into: None,
        card: None,
        told: false,
    };
    assert_eq!(notice(&entry), None);
    let held = ProactiveEntry {
        held: Some("Send a mail to the health centre".into()),
        ..entry
    };
    assert_eq!(
        notice(&held).unwrap().1,
        "Waiting for your OK: Send a mail to the health centre"
    );
    assert!(personal_entry(&held, None));
}

#[test]
fn without_the_agent_no_comment_is_taken() {
    let proactive = loop_with(
        Arc::new(TestClock::new(at(9, 0))),
        Arc::new(Mutex::new(Vec::new())),
    );
    assert!(!proactive.takes("life"));
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let refused = rt.block_on(proactive.comment("fe5c7365", "Yes, confirm"));
    assert_eq!(
        refused.unwrap_err(),
        "the companion's agent does not run its jobs"
    );
}

#[test]
fn routine_line_says_what_the_companion_runs_itself() {
    let data = std::env::temp_dir();
    let agent = CompanionAgentConfig::from_value(
        Some(&json!({
            "board": "life",
            "language": "French",
            "proactive": {
                "brief": "07:30",
                "sweep_minutes": 60,
                "board_minutes": 90,
                "quiet": {"from": "22:00", "to": "07:00"},
                "sources": {"school": false},
                "personal_boards": ["home"],
            },
        })),
        &data,
    );
    let line = routine_line(&agent);
    assert!(line.contains("not Ranger"), "{line}");
    assert!(
        line.contains("a morning brief every day at 07:30"),
        "{line}"
    );
    assert!(
        line.contains("a look around every 60 minutes, except from 22:00 to 07:00"),
        "{line}"
    );
    assert!(
        line.contains("your own board (life), home, gathered at most every 90 minutes"),
        "{line}"
    );
    assert!(
        line.contains("It reads: mail, calendar, messages, boards."),
        "{line}"
    );
    assert!(line.contains("in French"), "{line}");
    assert!(line.contains("Preferences > Companion"), "{line}");
}

#[test]
fn routine_line_says_when_the_routine_is_off() {
    let data = std::env::temp_dir();
    let agent =
        CompanionAgentConfig::from_value(Some(&json!({"proactive": {"enabled": false}})), &data);
    assert!(routine_line(&agent).contains("is off"));
}
