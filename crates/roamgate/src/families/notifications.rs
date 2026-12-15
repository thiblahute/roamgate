//! The notifications family in the core: roamgate-notify's feed and Web
//! Push, while the notification socket stays with the Bun front until
//! Phase 7 (contract/wire/core-channel.md).
//!
//! - Browser calls: `bridge.notifications.status` (the feed's numbers here,
//!   the sockets from the front's `notifications.clients`).
//! - HTTP: `/api/notifications/push` (GET, POST, DELETE), Bun's checks;
//!   `/api/notifications/inbox` (GET, POST), the task inbox
//!   ([`roamgate_notify::task_inbox`]): its entries, their unread count, an
//!   entry marked read.
//! - The front's own calls: `internal.notifications.state`, `.publish`,
//!   `.clear_tag`, `.clear_pane`, `.clear_blocked_pane`, `.clear_prompt`.
//! - Reverse calls: `notifications.feed` after each change (the events, and
//!   those to send now), one at a time and in order; `notifications.current`
//!   before a Web Push send of a notification that carries a token;
//!   `notifications.clients`; `notifications.inbox_connections` before the
//!   task inbox's entries are listed (where each may go).
//! - CLI: `roamgate push`.
//!
//! The feed and Web Push read their files when the core starts owning the
//! family and stop (Web Push's queue dropped) when it stops.

use std::sync::{Arc, OnceLock};

use roamgate_base::clock::{Clock, SystemClock};
use roamgate_base::env::ProcessEnv;
use roamgate_base::log::{Logger, RecoveryReporter};
use roamgate_base::paths::DataContext;
use roamgate_base::settings::settings_path;
use roamgate_channel::family::{CoreFamily, FamilyContext};
use roamgate_channel::peer::{BodyReceiver, BoxFuture, HttpRequest, HttpResponse, IncomingCall};
use roamgate_channel::protocol::RpcError;
use roamgate_notify::feed::{Change, Extra, notification_feed_path};
use roamgate_notify::service::{Notifications, Options};
use roamgate_notify::task_inbox::{TaskInbox, task_inbox_path};
use roamgate_notify::web_push::{
    Answer, HttpsSender, IsCurrent, MAX_BODY_BYTES, web_push_path, web_push_subject,
};
use serde_json::{Map, Value, json};
use tokio::sync::mpsc;

use super::update::{header, json_response, path_of};

pub const FAMILY: &str = "notifications";
pub const PUSH_PATH: &str = "/api/notifications/push";
pub const INBOX_PATH: &str = "/api/notifications/inbox";
/// The largest body `POST /api/notifications/inbox` reads.
const INBOX_BODY_BYTES: usize = 128;
/// `Number.MAX_SAFE_INTEGER`.
const MAX_SAFE_INTEGER: f64 = 9_007_199_254_740_991.0;

/// The task inbox of this server, with the reporter of its storage's
/// failures: one for the family's HTTP route and the connections' task
/// events.
pub(crate) struct Inbox {
    pub inbox: TaskInbox,
    pub recovery: RecoveryReporter,
}

impl Inbox {
    /// A storage failure, logged once per run of equal ones.
    pub fn failed(&self, error: &roamgate_base::sqlite::SqliteError) {
        self.recovery.failure(
            &roamgate_connections::manager::sanitize_connection_error(&error.to_string()),
            None,
        );
    }
}

static INBOX: OnceLock<Arc<Inbox>> = OnceLock::new();

/// The server's task inbox, `<settings.json>.task-inbox.sqlite`, opened on
/// first use.
pub(crate) fn task_inbox(cx: &FamilyContext) -> Arc<Inbox> {
    INBOX
        .get_or_init(|| {
            let context = DataContext::from_env(&ProcessEnv);
            let paths = context.clone();
            let clock = cx.clock.clone();
            let now: roamgate_base::log::NowFn = Arc::new(move || clock.now());
            Arc::new(Inbox {
                inbox: TaskInbox::new(
                    context,
                    Arc::new(move || Ok(task_inbox_path(&settings_path(&ProcessEnv, &paths)?))),
                    now.clone(),
                ),
                recovery: RecoveryReporter::new(
                    super::limit_resume::scoped_logger(cx, "bridge").child("notifications"),
                    "Task inbox storage failed",
                    "Task inbox storage recovered",
                    now,
                ),
            })
        })
        .clone()
}

/// The family, once this build implements it.
pub fn family() -> Option<Arc<dyn CoreFamily>> {
    Some(Arc::new(NotificationsFamily::default()))
}

#[derive(Default)]
struct NotificationsFamily {
    service: OnceLock<Arc<Notifications>>,
    /// The feed's changes, sent to the front one at a time.
    changes: OnceLock<mpsc::UnboundedSender<Vec<i64>>>,
}

fn not_owner() -> RpcError {
    RpcError::with_code("the core does not own the notifications", "not_owner")
}

fn string(params: &Value, name: &str) -> Result<String, RpcError> {
    params
        .get(name)
        .and_then(Value::as_str)
        .map(str::to_owned)
        .ok_or_else(|| RpcError::new(format!("{name} must be a string")))
}

impl NotificationsFamily {
    fn service(&self, cx: &FamilyContext) -> Arc<Notifications> {
        self.service
            .get_or_init(|| {
                let env = ProcessEnv;
                let context = DataContext::from_env(&env);
                let root = context.data_root();
                let logger: Logger = super::limit_resume::scoped_logger(cx, "bridge");
                Arc::new(Notifications::new(Options {
                    feed_path: notification_feed_path(&env, &root),
                    push_path: web_push_path(&env, &root),
                    subject: web_push_subject(&env),
                    context,
                    clock: cx.clock.clone(),
                    sender: Arc::new(HttpsSender::new()),
                    warn: Arc::new(move |message: &str| logger.warn(message, None)),
                }))
            })
            .clone()
    }

    /// Hands a change to the front: the feed's events as they are when it
    /// is sent, and the ids to deliver (several changes waiting go as one).
    fn changed(&self, cx: &FamilyContext, change: Change) {
        if !change.changed() {
            return;
        }
        let sender = self.changes.get_or_init(|| {
            let (tx, mut rx) = mpsc::unbounded_channel::<Vec<i64>>();
            let service = self.service(cx);
            let cx = cx.clone();
            tokio::spawn(async move {
                while let Some(mut deliver) = rx.recv().await {
                    while let Ok(more) = rx.try_recv() {
                        deliver.extend(more);
                    }
                    let Ok(state) = service.state() else {
                        continue;
                    };
                    let args = json!({
                        "last": state["last"],
                        "events": state["events"],
                        "deliver": deliver,
                    });
                    if let Err(error) = cx.reverse("notifications.feed", args).await {
                        tracing::warn!(
                            scope = "bridge.notifications",
                            "the front did not take the notification feed: {}",
                            error.message
                        );
                    }
                }
            });
            tx
        });
        let _ = sender.send(change.deliver);
    }

    fn publish(&self, cx: &FamilyContext, params: &Value) -> Result<Value, RpcError> {
        let task: Map<String, Value> = params
            .get("task")
            .and_then(Value::as_object)
            .cloned()
            .ok_or_else(|| RpcError::new("task must be an object"))?;
        let extra = Extra {
            kind: params.get("kind").filter(|kind| kind.is_string()).cloned(),
            actions: params
                .get("actions")
                .filter(|value| value.is_array())
                .cloned(),
            prompt: params
                .get("prompt")
                .filter(|value| value.is_object())
                .cloned(),
            path: params
                .get("path")
                .and_then(Value::as_str)
                .map(str::to_owned),
        };
        let android_connected = params.get("android_connected") == Some(&Value::Bool(true));
        let is_current: Option<IsCurrent> =
            params.get("current").and_then(Value::as_u64).map(|token| {
                let cx = cx.clone();
                let check: IsCurrent = Arc::new(move || {
                    let cx = cx.clone();
                    Box::pin(async move {
                        cx.reverse("notifications.current", json!({ "token": token }))
                            .await
                            .is_ok_and(|current| current == Value::Bool(true))
                    })
                });
                check
            });
        let (id, change) = self
            .service(cx)
            .publish(&task, &extra, android_connected, is_current)
            .map_err(|_| not_owner())?;
        self.changed(cx, change);
        Ok(json!({ "id": id }))
    }
}

impl CoreFamily for NotificationsFamily {
    fn name(&self) -> &'static str {
        FAMILY
    }

    fn call(&self, cx: &FamilyContext, call: IncomingCall) -> BoxFuture<Result<Value, RpcError>> {
        let service = self.service(cx);
        // The front's own calls are this family's work too (the core notes
        // only browser calls): the parity suite's proof that Rust served it.
        if call
            .method
            .starts_with(roamgate_channel::family::INTERNAL_PREFIX)
        {
            roamgate_channel::core::note_served(&ProcessEnv, FAMILY, &call.method);
        }
        let params = call.params;
        let outcome: Result<Value, RpcError> = match call.method.as_str() {
            "internal.notifications.state" => service.state().map_err(|_| not_owner()),
            "internal.notifications.publish" => self.publish(cx, &params),
            "internal.notifications.clear_tag" => string(&params, "tag")
                .and_then(|tag| service.clear_tag(&tag).map_err(|_| not_owner()))
                .map(|change| {
                    self.changed(cx, change);
                    json!({ "ok": true })
                }),
            "internal.notifications.clear_pane" | "internal.notifications.clear_blocked_pane" => {
                let blocked = call.method.ends_with("clear_blocked_pane");
                string(&params, "connection_id")
                    .and_then(|connection| Ok((connection, string(&params, "pane_id")?)))
                    .and_then(|(connection, pane)| {
                        if blocked {
                            service.clear_blocked_pane(&connection, &pane)
                        } else {
                            service.clear_pane(&connection, &pane)
                        }
                        .map_err(|_| not_owner())
                    })
                    .map(|change| {
                        self.changed(cx, change);
                        json!({ "ok": true })
                    })
            }
            "internal.notifications.clear_prompt" => string(&params, "prompt_id")
                .and_then(|prompt| service.clear_prompt(&prompt).map_err(|_| not_owner()))
                .map(|change| {
                    self.changed(cx, change);
                    json!({ "ok": true })
                }),
            "bridge.notifications.status" => {
                return Box::pin(status(service, cx.clone()));
            }
            method => Err(RpcError::with_code(
                format!("unknown method {method}"),
                "unknown_method",
            )),
        };
        Box::pin(async move { outcome })
    }

    fn http(
        &self,
        cx: &FamilyContext,
        request: HttpRequest,
        body: Option<BodyReceiver>,
    ) -> BoxFuture<Result<HttpResponse, RpcError>> {
        let service = self.service(cx);
        if path_of(&request.url) == INBOX_PATH {
            return Box::pin(inbox_http(cx.clone(), request, body));
        }
        Box::pin(async move {
            if path_of(&request.url) != PUSH_PATH {
                return Ok(HttpResponse::status(404));
            }
            let method = request.method.to_ascii_uppercase();
            // At most one byte past the limit: enough to refuse it.
            let bytes = match body {
                Some(mut body) if method == "POST" || method == "DELETE" => {
                    let mut all = Vec::new();
                    while let Some(chunk) = body.chunk().await {
                        all.extend(chunk);
                        if all.len() > MAX_BODY_BYTES {
                            break;
                        }
                    }
                    Some(all)
                }
                _ => None,
            };
            let answer = service
                .http(&method, &|name| header(&request, name), bytes.as_deref())
                .map_err(|_| not_owner())?;
            Ok(match answer {
                Answer::Json(status, body) => json_response(status, &body),
                Answer::Text(status, text) => text_response(status, text),
            })
        })
    }

    fn owned(&self, cx: &FamilyContext, owned: bool) {
        let service = self.service(cx);
        if owned {
            service.start();
        } else {
            service.stop();
            if let Some(inbox) = INBOX.get() {
                inbox.inbox.close();
            }
        }
    }
}

/// `bridge.notifications.status`: the feed's numbers, and the sockets the
/// front holds.
async fn status(service: Arc<Notifications>, cx: FamilyContext) -> Result<Value, RpcError> {
    let (last, events) = service.counts().map_err(|_| not_owner())?;
    let clients = cx.reverse("notifications.clients", json!({})).await?;
    Ok(json!({
        "last": last,
        "events": events,
        "android_connected": clients.get("android_connected").cloned().unwrap_or(Value::Bool(false)),
        "clients": clients.get("clients").cloned().unwrap_or_else(|| json!([])),
    }))
}

/// An answer of the inbox route without a body.
fn no_body(status: u16, allow: Option<&str>) -> HttpResponse {
    let mut headers = vec![("cache-control".into(), "no-store".into())];
    if let Some(allow) = allow {
        headers.push(("allow".into(), allow.into()));
    }
    HttpResponse {
        status,
        headers,
        body: None,
    }
}

/// `GET /api/notifications/inbox` (`?summary=1`: the unread count alone)
/// and `POST` (`{id}`: that entry read, for every client); a POST needs
/// `x-roamgate-inbox: 1`, a same-site request and JSON.
async fn inbox_http(
    cx: FamilyContext,
    request: HttpRequest,
    body: Option<BodyReceiver>,
) -> Result<HttpResponse, RpcError> {
    let method = request.method.to_ascii_uppercase();
    if method != "GET" && method != "POST" {
        return Ok(no_body(405, Some("GET, POST")));
    }
    let inbox = task_inbox(&cx);
    let unavailable = |inbox: &Inbox, error: roamgate_base::sqlite::SqliteError| {
        inbox.failed(&error);
        json_response(503, &json!({ "error": "Task inbox unavailable" }))
    };
    if method == "POST" {
        let content_type = header(&request, "content-type").map(|value| {
            value
                .split(';')
                .next()
                .unwrap_or("")
                .trim()
                .to_ascii_lowercase()
        });
        if header(&request, "x-roamgate-inbox").as_deref() != Some("1")
            || header(&request, "sec-fetch-site").as_deref() == Some("cross-site")
            || content_type.as_deref() != Some("application/json")
        {
            return Ok(json_response(403, &json!({ "error": "Forbidden" })));
        }
        let mut bytes = Vec::new();
        if let Some(mut body) = body {
            while let Some(chunk) = body.chunk().await {
                bytes.extend(chunk);
                if bytes.len() > INBOX_BODY_BYTES {
                    break;
                }
            }
        }
        let id = (bytes.len() <= INBOX_BODY_BYTES)
            .then(|| serde_json::from_slice::<Value>(&bytes).ok())
            .flatten()
            .and_then(|input| input.get("id").and_then(Value::as_f64))
            .filter(|id| id.fract() == 0.0 && *id > 0.0 && *id <= MAX_SAFE_INTEGER);
        let Some(id) = id else {
            return Ok(json_response(
                400,
                &json!({ "error": "Invalid task event ID" }),
            ));
        };
        let marked = {
            let inbox = inbox.clone();
            tokio::task::spawn_blocking(move || inbox.inbox.mark_read(id as i64))
                .await
                .map_err(|error| RpcError::new(error.to_string()))?
        };
        return Ok(match marked {
            Ok(()) => {
                inbox.recovery.recovered(None);
                no_body(204, None)
            }
            Err(error) => unavailable(&inbox, error),
        });
    }
    let summary = request
        .url
        .split_once('?')
        .map(|(_, query)| query.split('#').next().unwrap_or(""))
        .and_then(|query| {
            query
                .split('&')
                .find_map(|pair| match pair.split_once('=') {
                    Some(("summary", value)) => Some(value == "1"),
                    None if pair == "summary" => Some(false),
                    _ => None,
                })
        })
        .unwrap_or(false);
    if summary {
        let counted = {
            let inbox = inbox.clone();
            tokio::task::spawn_blocking(move || inbox.inbox.unread_count())
                .await
                .map_err(|error| RpcError::new(error.to_string()))?
        };
        return Ok(match counted {
            Ok(count) => {
                inbox.recovery.recovered(None);
                json_response(200, &json!({ "unreadCount": count }))
            }
            Err(error) => unavailable(&inbox, error),
        });
    }
    // Where each entry may go: the ready connections, each with the
    // fingerprint of what it connects to and its generation.
    let connections: Vec<(String, String, u64)> = cx
        .reverse("notifications.inbox_connections", json!({}))
        .await
        .ok()
        .and_then(|listed| listed.as_array().cloned())
        .unwrap_or_default()
        .iter()
        .filter_map(|item| {
            Some((
                item.get("id")?.as_str()?.to_owned(),
                item.get("fingerprint")?.as_str()?.to_owned(),
                item.get("generation")?.as_u64()?,
            ))
        })
        .collect();
    let listed = {
        let inbox = inbox.clone();
        tokio::task::spawn_blocking(move || {
            inbox.inbox.list(|connection, fingerprint| {
                connections
                    .iter()
                    .find(|(id, known, _)| id == connection && known == fingerprint)
                    .map(|(_, _, generation)| *generation)
            })
        })
        .await
        .map_err(|error| RpcError::new(error.to_string()))?
    };
    Ok(match listed {
        Ok(entries) => {
            inbox.recovery.recovered(None);
            let unread = entries
                .iter()
                .filter(|entry| entry["read"] != Value::Bool(true))
                .count();
            json_response(200, &json!({ "entries": entries, "unreadCount": unread }))
        }
        Err(error) => unavailable(&inbox, error),
    })
}

/// A plain text answer as Bun's `new Response(text, {headers})` sends it.
fn text_response(status: u16, text: &str) -> HttpResponse {
    let (tx, rx) = mpsc::channel(1);
    let _ = tx.try_send(text.as_bytes().to_vec());
    HttpResponse {
        status,
        headers: vec![
            ("content-type".into(), "text/plain;charset=utf-8".into()),
            ("cache-control".into(), "no-store".into()),
        ],
        body: Some(rx),
    }
}

/// `roamgate push ...`, passed through by the Bun CLI; the exit code.
pub async fn cli(args: &[String]) -> u8 {
    roamgate_channel::core::note_served(&ProcessEnv, FAMILY, "cli push");
    let runtime = super::update::cli_runtime(Arc::new(ProcessEnv));
    super::update::emit(
        roamgate_cli::push::push(
            &runtime,
            Arc::new(HttpsSender::new()),
            SystemClock.now(),
            args,
        )
        .await,
    )
}
