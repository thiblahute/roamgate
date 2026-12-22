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
