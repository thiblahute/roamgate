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

fn layout_op(document: &mut crate::layout::Document, op: &Value) -> Value {
    use crate::layout::{Axis, Edge, Node, Space, Tab};
    let s = |key: &str| op[key].as_str().unwrap_or_default().to_owned();
    let axis = |name: &str| {
        if name == "column" {
            Axis::Column
        } else {
            Axis::Row
        }
    };
    let tab = |tab: &Value| {
        Tab::new(
            tab["id"].as_str().unwrap(),
            tab["name"].as_str().unwrap(),
            tab["pane"].as_str().unwrap(),
            tab["terminal"].as_str().unwrap(),
        )
    };
    let closed = |closed: Result<crate::layout::Closed, crate::layout::EditError>| match closed {
        Ok(closed) => {
            json!({"terminals": closed.terminals, "tab": closed.tab, "space": closed.space})
        }
        Err(error) => json!({ "error": error.to_string() }),
    };
    let done = |result: Result<(), crate::layout::EditError>| match result {
        Ok(()) => Value::Null,
        Err(error) => json!({ "error": error.to_string() }),
    };
    match op["op"].as_str().unwrap() {
        "split" => done(document.split(
            &s("target"),
            axis(&s("axis")),
            Node::pane(s("pane"), s("terminal")),
            s("container"),
        )),
        "close_pane" => closed(document.close_pane(&s("id"))),
        "close_tab" => closed(document.close_tab(&s("id"))),
        "close_space" => closed(document.close_space(&s("id"))),
        "add_tab" => done(document.add_tab(&s("space"), tab(&op["tab"]))),
        "add_space" => {
            document.add_space(Space::new(
                &s("id"),
                &s("name"),
                &s("folder"),
                tab(&op["tab"]),
            ));
            Value::Null
        }
        "move_pane" => {
            let edge = match op["edge"].as_str() {
                Some("left") => Some(Edge::Left),
                Some("right") => Some(Edge::Right),
                Some("top") => Some(Edge::Top),
                Some("bottom") => Some(Edge::Bottom),
                _ => None,
            };
            done(document.move_pane(&s("source"), &s("target"), edge, s("container")))
        }
        "move_tab" => done(document.move_tab(&s("id"), op["index"].as_u64().unwrap() as usize)),
        "move_space" => done(document.move_space(&s("id"), op["index"].as_u64().unwrap() as usize)),
        "rename" => done(document.rename(&s("id"), &s("name"))),
        other => panic!("unknown layout op {other}"),
    }
}

fn layout_call(name: &str, args: &[Value]) -> Value {
    use crate::labels;
    use crate::layout::Document;
    let document = || -> Document { serde_json::from_value(args[0].clone()).unwrap() };
    let labels_arg = |at: usize| -> std::collections::BTreeMap<String, String> {
        serde_json::from_value(args[at].clone()).unwrap()
    };
    match name {
        "layout.roundtrip" => serde_json::to_value(document()).unwrap(),
        "layout.edit" => {
            let mut document = document();
            let answers: Vec<Value> = args[1]
                .as_array()
                .unwrap()
                .iter()
                .map(|op| layout_op(&mut document, op))
                .collect();
            json!({ "document": document, "answers": answers })
        }
        "layout.qualified" => json!(document().qualified(args[1].as_str())),
        "layout.localized" => json!(document().localized(args[1].as_str())),
        "labels.attention" => json!(
            labels::attention(args[0].as_str(), args[1].as_u64().unwrap(), &labels_arg(2)).map(
                |attention| match attention {
                    labels::Attention::NeedsYou => "needs_you",
                    labels::Attention::Working => "working",
                    labels::Attention::Done => "done",
                    labels::Attention::Idle => "idle",
                }
            )
        ),
        "labels.seen_to_write" => json!(labels::seen_to_write(
            args[0].as_u64().unwrap(),
            &labels_arg(1),
            args[2].as_u64()
        )),
        "labels.unread" => json!(labels::unread(args[0].as_u64().unwrap())),
        "labels.pinned" => json!(labels::pinned(&labels_arg(0))),
        "labels.pin" => json!(labels::pin(args[0].as_bool().unwrap())),
        "labels.started" => json!(labels::started(text(&args[0]), text(&args[1]))),
        "labels.placement" => json!(labels::placement(&labels_arg(0))),
        other => panic!("herdr-app-doc.json calls {other}, which this replay does not know"),
    }
}

#[test]
fn herdr_app_doc_vectors() {
    let file = load("herdr-app-doc");
    for case in &file.cases {
        for each in &case.calls {
            let got = layout_call(&each.target(), &each.args);
            assert_eq!(
                got,
                each.result.clone().unwrap_or(Value::Null),
                "{}: {}",
                case.title(),
                each.target()
            );
        }
    }
}
