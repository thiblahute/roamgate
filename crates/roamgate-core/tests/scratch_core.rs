//! The pinned herdr-core, run in a sandbox: what phase 0 reads of it.

#![cfg(target_os = "linux")]

mod support;

use std::io::{BufRead, BufReader, Write};
use std::time::Duration;

use roamgate_core::{bin, hello, update};
use roamgate_exec::process::ProcessRunner;
use serde_json::{Value, json};
use support::ScratchCore;

/// One plain-mode JSON-RPC call on a fresh connection.
fn call(core: &ScratchCore, method: &str, params: Value) -> Value {
    let mut stream = std::os::unix::net::UnixStream::connect(&core.socket).unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(10)))
        .unwrap();
    let request = json!({"jsonrpc": "2.0", "id": 1, "method": method, "params": params});
    writeln!(stream, "{request}").unwrap();
    let mut line = String::new();
    BufReader::new(&stream).read_line(&mut line).unwrap();
    let reply: Value = serde_json::from_str(&line).unwrap();
    assert!(reply.get("error").is_none(), "{method}: {reply}");
    reply["result"].clone()
}

#[tokio::test]
async fn the_pinned_core_is_found_and_passes_the_hello_check() {
    let Some(core) = ScratchCore::start().await else {
        return;
    };
    let runner = ProcessRunner::system();
    let line = bin::version(&runner, &core.bin).await.unwrap();
    assert_eq!(bin::bare_version(&line), support::version());
    let places = bin::Places {
        home: core.root.path().join("home"),
        core_dirs: Some(core.bin.parent().unwrap().as_os_str().to_owned()),
        ..bin::Places::default()
    };
    assert_eq!(bin::find(&runner, &places).await, Some(core.bin.clone()));
    assert_eq!(
        update::plan(&line, bin::installed_by(&core.bin), hello::core_min()),
        update::Plan::Ready
    );

    let answer = call(&core, "hello", json!({}));
    assert_eq!(answer["generation"], hello::GENERATION);
    assert_eq!(hello::check(&answer), Ok(()), "{answer}");
    // The machine's own core is never the one answering.
    let status = call(&core, "server.status", json!({}));
    assert_eq!(status["installed_by"], Value::Null, "{status}");
    assert_eq!(status["live"], 0, "{status}");
}
