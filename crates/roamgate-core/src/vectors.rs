//! contract/vectors/core-bin.json, replayed.

use roamgate_protocol::vectors::load;
use serde_json::{Value, json};

use crate::hello::Mismatch;
use crate::update::{Plan, Release};

fn text(value: &Value) -> &str {
    value
        .as_str()
        .unwrap_or_else(|| panic!("not a string: {value}"))
}

fn optional(value: &Value) -> Option<&str> {
    value.as_str()
}

fn result<T: Into<Value>, E: Into<Value>>(result: Result<T, E>) -> Value {
    match result {
        Ok(value) => json!({ "ok": value.into() }),
        Err(error) => json!({ "err": error.into() }),
    }
}

fn mismatch(mismatch: Mismatch) -> Value {
    match mismatch {
        Mismatch::TooOld { have, need } => json!({ "too_old": { "have": have, "need": need } }),
        Mismatch::Newer { generation } => json!({ "newer": generation }),
        Mismatch::Missing(methods) => json!({ "missing": methods }),
    }
}

fn plan(plan: Plan) -> Value {
    match plan {
        Plan::Ready => json!("ready"),
        Plan::Update { at_least } => json!({ "update": at_least }),
        Plan::Owned { by } => json!({ "owned": by }),
    }
}

fn call(name: &str, args: &[Value]) -> Value {
    match name {
        "bin.login_path_answer" => json!(crate::bin::login_path_answer(text(&args[0]))),
        "bin.expand" => json!(
            crate::bin::expand(text(&args[0]), std::path::Path::new(text(&args[1])))
                .to_string_lossy()
                .replace('\\', "/")
        ),
        "bin.pathext_names" => json!(crate::bin::pathext_names(text(&args[0]))),
        "bin.manager_of" => json!(crate::bin::manager_of(text(&args[0]))),
        "bin.update_answer" => result(crate::bin::update_answer(
            args[0].as_bool().unwrap(),
            text(&args[1]),
            text(&args[2]),
        )),
        "hello.check_against" => match crate::hello::check_against(&args[0], text(&args[1])) {
            Ok(()) => json!({ "ok": null }),
            Err(error) => json!({ "err": mismatch(error) }),
        },
        "update.plan" => plan(crate::update::plan(
            text(&args[0]),
            optional(&args[1]),
            text(&args[2]),
        )),
        "update.after_update_target" => {
            let latest: Option<Release> = serde_json::from_value(args[1].clone()).unwrap();
            json!(crate::update::after_update_target(
                text(&args[0]),
                latest.as_ref(),
                args[2].as_u64().unwrap(),
                text(&args[3]),
            ))
        }
        "update.owner_hint" => json!(crate::update::owner_hint(text(&args[0]))),
        other => panic!("core-bin.json calls {other}, which this replay does not know"),
    }
}

#[test]
fn core_bin_vectors() {
    let file = load("core-bin");
    assert!(!file.cases.is_empty());
    for case in &file.cases {
        for each in &case.calls {
            let got = call(&each.target(), &each.args);
            let want = each.result.clone().unwrap_or(Value::Null);
            assert_eq!(got, want, "{}: {}", case.title(), each.target());
        }
    }
}

fn hex(text: &str) -> Vec<u8> {
    roamgate_protocol::vectors::hex(text)
}

fn to_hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn frame_call(name: &str, args: &[Value]) -> Result<Value, String> {
    use crate::frame::{Credit, Decoder, Frame, Lines};
    Ok(match name {
        "frame.encode" => json!(to_hex(
            &Frame::new(
                args[0].as_u64().unwrap() as u32,
                args[1].as_u64().unwrap() as u8,
                hex(text(&args[2])),
            )
            .encode()
        )),
        "frame.decode" => {
            let mut decoder = Decoder::default();
            let mut frames = Vec::new();
            for chunk in args[0].as_array().unwrap() {
                decoder.push(&hex(text(chunk)));
                while let Some(frame) = decoder.next_frame().map_err(|error| error.to_string())? {
                    frames.push(json!({
                        "channel": frame.channel,
                        "kind": frame.kind,
                        "payload": to_hex(&frame.payload),
                    }));
                }
            }
            json!(frames)
        }
        "frame.size" => {
            let frame = Frame::new(1, args[0].as_u64().unwrap() as u8, hex(text(&args[1])));
            json!(frame.size())
        }
        "frame.size_control" => {
            let frame = Frame::new(1, crate::frame::SIZE_CONTROL, hex(text(&args[0])));
            json!(frame.size_control())
        }
        "frame.credit" => {
            let mut credit = Credit::new(args[0].as_u64().unwrap() as u32);
            let sent: Vec<Option<u32>> = args[1]
                .as_array()
                .unwrap()
                .iter()
                .map(|bytes| credit.consumed(bytes.as_u64().unwrap() as usize))
                .collect();
            json!({ "sent": sent, "flush": credit.flush() })
        }
        "frame.lines" => {
            let mut lines = Lines::default();
            json!(
                args[0]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|chunk| lines.push(text(chunk).as_bytes()))
                    .collect::<Vec<_>>()
            )
        }
        other => panic!("core-frames.json calls {other}, which this replay does not know"),
    })
}

#[test]
fn core_frames_vectors() {
    let file = load("core-frames");
    for case in &file.cases {
        for each in &case.calls {
            match (frame_call(&each.target(), &each.args), &each.throws) {
                (Ok(got), None) => assert_eq!(
                    got,
                    each.result.clone().unwrap_or(Value::Null),
                    "{}: {}",
                    case.title(),
                    each.target()
                ),
                (Err(got), Some(want)) => assert_eq!(&got, want, "{}", case.title()),
                (got, want) => panic!("{}: got {got:?}, want {want:?}", case.title()),
            }
        }
    }
}

fn projection(terminal: &crate::types::Terminal) -> Value {
    json!({
        "address": terminal.address,
        "state": terminal.state,
        "labels": terminal.labels,
        "title": terminal.title,
        "turn": terminal.turn,
        "keep": terminal.keep,
        "cols": terminal.cols,
        "rows": terminal.rows,
        "reason": terminal.reason,
        "exit_code": terminal.exit_code,
        "pid": terminal.pid,
        "foreground": terminal.foreground.as_ref().map(|foreground| foreground.name.clone()),
        "status": terminal.status.as_ref().map(|status| status.state.clone()),
        "status_ms": terminal.status_ms,
    })
}

#[test]
fn core_events_vectors() {
    use crate::events::{Notification, Snapshot};
    let file = load("core-events");
    for case in &file.cases {
        for each in &case.calls {
            assert_eq!(each.target(), "events.fold", "{}", case.title());
            let labels = serde_json::from_value(each.args[1].clone()).unwrap();
            let mut snapshot = Snapshot::new(&each.args[0], labels);
            let applied: Vec<Value> = each.args[2]
                .as_array()
                .unwrap()
                .iter()
                .map(|message| match Notification::parse(message) {
                    Some(notification) => {
                        let applied = snapshot.apply(&notification);
                        json!({
                            "terminals": applied.terminals,
                            "docs": applied.docs,
                            "resynced": applied.resynced,
                            "doc_names": applied.doc_names,
                        })
                    }
                    None => Value::Null,
                })
                .collect();
            let got = json!({
                "applied": applied,
                "seq": snapshot.seq,
                "terminals": snapshot.terminals.iter().map(projection).collect::<Vec<_>>(),
            });
            assert_eq!(Some(got), each.result.clone(), "{}", case.title());
        }
    }
}
