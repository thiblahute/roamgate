//! The core's event stream (schema/README.md, Events): `events.subscribe`
//! answers a snapshot (`seq`, terminals); then come `event` notifications,
//! one `seq` up each, a `heartbeat` every 15 s, and `missed` with a fresh
//! snapshot for a subscriber that fell behind. [`Snapshot`] keeps the
//! terminals as the stream says they are now, as herdr-app's EventLines
//! does: an event whose `seq` is not above the snapshot's is dropped.
//! `seq` restarts with each core process: a reconnect takes a new snapshot.

use std::collections::BTreeMap;

use serde_json::Value;

use crate::types::{Foreground, Terminal};

/// One notification of the stream.
#[derive(Debug, Clone, PartialEq)]
pub enum Notification {
    Event(Event),
    Heartbeat { seq: u64 },
    Missed { seq: u64, terminals: Vec<Terminal> },
}

/// One `event`.
#[derive(Debug, Clone, PartialEq)]
pub struct Event {
    pub seq: Option<u64>,
    /// None for a `doc` event.
    pub terminal: Option<String>,
    /// The added machine a `doc` change happened on.
    pub machine: Option<String>,
    pub change: Change,
}

/// What an event says changed.
#[derive(Debug, Clone, PartialEq)]
pub enum Change {
    Created(Box<Terminal>),
    Lost(Ended),
    Restarted(Box<Terminal>),
    Keep(bool),
    Finished(Ended),
    Removed,
    /// The fields present: `status`, `records`, `reported`, `status_ms`.
    Status(serde_json::Map<String, Value>),
    Turn {
        turn: u64,
        state: Option<String>,
    },
    Title(String),
    Labels {
        labels: BTreeMap<String, String>,
        /// The whole terminal, when it newly matches the subscription.
        record: Option<Box<Terminal>>,
    },
    Size {
        cols: u16,
        rows: u16,
    },
    Foreground(Option<Foreground>),
    Doc {
        name: String,
        version: u64,
    },
    /// A type this Roamgate does not know.
    Other {
        kind: String,
        data: Value,
    },
}

/// How a program ended (`lost`, `finished`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ended {
    pub reason: Option<String>,
    pub exit_code: Option<i32>,
    pub signal: Option<i32>,
    pub finished_ms: Option<u64>,
}

fn record(value: &Value) -> Option<Box<Terminal>> {
    serde_json::from_value(value.clone()).ok().map(Box::new)
}

fn ended(data: &Value) -> Ended {
    Ended {
        reason: data["reason"].as_str().map(str::to_owned),
        exit_code: data["exit_code"].as_i64().map(|code| code as i32),
        signal: data["signal"].as_i64().map(|signal| signal as i32),
        finished_ms: data["finished_ms"].as_u64(),
    }
}

impl Notification {
    /// A JSON-RPC notification, or None for anything else (a reply, an
    /// unknown method, a broken event).
    pub fn parse(message: &Value) -> Option<Self> {
        let params = &message["params"];
        match message["method"].as_str()? {
            "heartbeat" => Some(Self::Heartbeat {
                seq: params["seq"].as_u64()?,
            }),
            "missed" => Some(Self::Missed {
                seq: params["seq"].as_u64().unwrap_or(0),
                terminals: terminals(&params["terminals"]),
            }),
            "event" => Event::parse(params).map(Self::Event),
            _ => None,
        }
    }
}

/// The terminals of a snapshot; records that don't read are skipped.
pub fn terminals(value: &Value) -> Vec<Terminal> {
    value
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|terminal| serde_json::from_value(terminal.clone()).ok())
        .collect()
}

impl Event {
    pub fn parse(params: &Value) -> Option<Self> {
        let kind = params["type"].as_str()?;
        let data = &params["data"];
        let change = match kind {
            "created" => Change::Created(record(data)?),
            "restarted" => Change::Restarted(record(data)?),
            "lost" => Change::Lost(ended(data)),
            "finished" => Change::Finished(ended(data)),
            "keep" => Change::Keep(data["keep"].as_bool()?),
            "removed" => Change::Removed,
            "status" => Change::Status(data.as_object()?.clone()),
            "turn" => Change::Turn {
                turn: data["turn"].as_u64()?,
                state: data["state"].as_str().map(str::to_owned),
            },
            "title" => Change::Title(data["title"].as_str()?.to_owned()),
            "labels" => Change::Labels {
                labels: serde_json::from_value(data["labels"].clone()).ok()?,
                record: data.get("record").and_then(record),
            },
            "size" => Change::Size {
                cols: data["cols"].as_u64()? as u16,
                rows: data["rows"].as_u64()? as u16,
            },
            "foreground" => Change::Foreground(serde_json::from_value(data.clone()).ok().flatten()),
            "doc" => Change::Doc {
                name: data["name"].as_str()?.to_owned(),
                version: data["version"].as_u64().unwrap_or(0),
            },
            other => Change::Other {
                kind: other.to_owned(),
                data: data.clone(),
            },
        };
        Some(Self {
            seq: params["seq"].as_u64(),
            terminal: params["terminal"].as_str().map(str::to_owned),
            machine: params["machine"].as_str().map(str::to_owned),
            change,
        })
    }
}

/// What a notification changed.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Applied {
    /// The terminals changed.
    pub terminals: bool,
    /// Documents changed, or may have (after `missed`): read them again.
    pub docs: bool,
    /// A fresh snapshot replaced everything.
    pub resynced: bool,
    /// The names of the documents that changed (empty after `missed`).
    pub doc_names: Vec<String>,
}

/// The terminals as the stream says they are now.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Snapshot {
    pub seq: u64,
    pub terminals: Vec<Terminal>,
    /// The subscription's label filter: a terminal that stops carrying
    /// them leaves the view.
    pub labels: BTreeMap<String, String>,
}

impl Snapshot {
    /// From `events.subscribe`'s answer.
    pub fn new(answer: &Value, labels: BTreeMap<String, String>) -> Self {
        Self {
            seq: answer["seq"].as_u64().unwrap_or(0),
            terminals: terminals(&answer["terminals"]),
            labels,
        }
    }

    pub fn get(&self, address: &str) -> Option<&Terminal> {
        self.terminals.iter().find(|t| t.address == address)
    }

    fn matches(&self, labels: &BTreeMap<String, String>) -> bool {
        self.labels
            .iter()
            .all(|(key, value)| labels.get(key) == Some(value))
    }

    /// Applies one notification.
    pub fn apply(&mut self, notification: &Notification) -> Applied {
        match notification {
            Notification::Heartbeat { .. } => Applied::default(),
            Notification::Missed { seq, terminals } => {
                self.seq = *seq;
                self.terminals = terminals.clone();
                Applied {
                    terminals: true,
                    docs: true,
                    resynced: true,
                    doc_names: Vec::new(),
                }
            }
            Notification::Event(event) => {
                if event.seq.is_some_and(|seq| seq <= self.seq) {
                    return Applied::default();
                }
                if let Some(seq) = event.seq {
                    self.seq = seq;
                }
                if let Change::Doc { name, .. } = &event.change {
                    return Applied {
                        docs: true,
                        doc_names: vec![name.clone()],
                        ..Applied::default()
                    };
                }
                Applied {
                    terminals: self.change(event),
                    ..Applied::default()
                }
            }
        }
    }

    /// One event's change to the terminal it names; whether anything changed.
    fn change(&mut self, event: &Event) -> bool {
        let Some(address) = event.terminal.as_deref() else {
            return false;
        };
        let at = self.terminals.iter().position(|t| t.address == address);
        match (&event.change, at) {
            (Change::Created(record) | Change::Restarted(record), at) => {
                let record = (**record).clone();
                match at {
                    Some(at) => self.terminals[at] = record,
                    None => self.terminals.push(record),
                }
                true
            }
            (Change::Labels { labels, record }, at) => {
                match (at, record) {
                    (Some(at), _) => self.terminals[at].labels = labels.clone(),
                    (None, Some(record)) => {
                        let mut record = (**record).clone();
                        record.labels = labels.clone();
                        self.terminals.push(record);
                    }
                    (None, None) => return false,
                }
                if !self.matches(labels) {
                    self.terminals.retain(|t| t.address != address);
                }
                true
            }
            (Change::Removed, Some(at)) => {
                self.terminals.remove(at);
                true
            }
            (_, None) => false,
            (change, Some(at)) => {
                let terminal = &mut self.terminals[at];
                match change {
                    Change::Lost(ended) => {
                        terminal.reason = ended.reason.clone();
                        terminal.exit_code = ended.exit_code;
                        terminal.signal = ended.signal;
                        terminal.finished_ms = None;
                        terminal.pid = None;
                        terminal.foreground = None;
                    }
                    Change::Finished(ended) => {
                        terminal.state = "finished".into();
                        terminal.reason = ended.reason.clone();
                        terminal.exit_code = ended.exit_code;
                        terminal.signal = ended.signal;
                        terminal.finished_ms = ended.finished_ms;
                        terminal.foreground = None;
                    }
                    Change::Keep(keep) => terminal.keep = *keep,
                    Change::Status(fields) => {
                        if let Some(status) = fields.get("status") {
                            terminal.status = serde_json::from_value(status.clone()).ok().flatten();
                        }
                        if let Some(records) = fields.get("records") {
                            terminal.records =
                                serde_json::from_value(records.clone()).unwrap_or_default();
                        }
                        if let Some(reported) = fields.get("reported").and_then(Value::as_bool) {
                            terminal.reported = reported;
                        }
                        // An older core omits it: keep the last known time.
                        if let Some(status_ms) = fields.get("status_ms") {
                            terminal.status_ms = status_ms.as_u64();
                        }
                    }
                    Change::Turn { turn, .. } => terminal.turn = *turn,
                    Change::Title(title) => terminal.title = title.clone(),
                    Change::Size { cols, rows } => {
                        terminal.cols = *cols;
                        terminal.rows = *rows;
                    }
                    Change::Foreground(foreground) => terminal.foreground = foreground.clone(),
                    Change::Other { .. } => return false,
                    Change::Created(_)
                    | Change::Restarted(_)
                    | Change::Labels { .. }
                    | Change::Removed
                    | Change::Doc { .. } => unreachable!("handled above"),
                }
                true
            }
        }
    }
}
