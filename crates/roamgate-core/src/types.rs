//! The core's records as Roamgate reads them (schema/hc.openrpc.json):
//! typed where Roamgate uses a field, every other field kept in `rest`, so
//! a newer core's additions survive a read and a write back.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

/// One terminal (`Terminal`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Terminal {
    /// `t7`, or `machine/t7` for one on another machine.
    pub address: String,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub argv: Vec<String>,
    #[serde(default)]
    pub cwd: String,
    /// `live` or `finished`.
    #[serde(default)]
    pub state: String,
    #[serde(default)]
    pub labels: BTreeMap<String, String>,
    #[serde(default)]
    pub cols: u16,
    #[serde(default)]
    pub rows: u16,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub status: Option<StatusRecord>,
    #[serde(default)]
    pub records: BTreeMap<String, StatusRecord>,
    #[serde(default)]
    pub reported: bool,
    #[serde(default)]
    pub status_ms: Option<u64>,
    #[serde(default)]
    pub turn: u64,
    #[serde(default)]
    pub foreground: Option<Foreground>,
    #[serde(default)]
    pub parent: Option<String>,
    #[serde(default)]
    pub pid: Option<u32>,
    #[serde(default)]
    pub keep: bool,
    #[serde(default)]
    pub exit_code: Option<i32>,
    #[serde(default)]
    pub signal: Option<i32>,
    #[serde(default)]
    pub reason: Option<String>,
    #[serde(default)]
    pub finished_ms: Option<u64>,
    #[serde(default)]
    pub created_ms: u64,
    #[serde(flatten)]
    pub rest: Map<String, Value>,
}

impl Terminal {
    pub fn is_live(&self) -> bool {
        self.state == "live"
    }
}

/// One OSC 7501 record (`Status`): the program's own words.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StatusRecord {
    /// idle, working, done, blocked or error.
    pub state: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub progress: Option<u8>,
    #[serde(flatten)]
    pub rest: Map<String, Value>,
}

/// What runs in a terminal now (`Foreground`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Foreground {
    pub pid: i32,
    pub name: String,
    #[serde(default)]
    pub argv: Vec<String>,
    #[serde(default)]
    pub cwd: String,
}

/// A document and its version (`doc.get`); version 0 was never written.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Doc {
    pub value: Value,
    pub version: u64,
}

/// The core's error kinds (`data.kind`), as Roamgate tells them apart.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ErrorKind {
    NotFound,
    Conflict,
    Unavailable,
    InvalidParams,
    Finished,
    NeedsFramed,
    NeedsUpdate,
    MachineUnknown,
    Unreachable,
    Denied,
    UnsupportedGeneration,
    Internal,
    /// Any other kind, as the core named it.
    Other(String),
}

impl ErrorKind {
    pub fn parse(kind: &str) -> Self {
        match kind {
            "not_found" => Self::NotFound,
            "conflict" => Self::Conflict,
            "unavailable" => Self::Unavailable,
            "invalid_params" => Self::InvalidParams,
            "finished" => Self::Finished,
            "needs_framed" => Self::NeedsFramed,
            "needs_update" => Self::NeedsUpdate,
            "machine_unknown" => Self::MachineUnknown,
            "unreachable" => Self::Unreachable,
            "denied" => Self::Denied,
            "unsupported_generation" => Self::UnsupportedGeneration,
            "internal" => Self::Internal,
            other => Self::Other(other.to_owned()),
        }
    }

    pub fn name(&self) -> &str {
        match self {
            Self::NotFound => "not_found",
            Self::Conflict => "conflict",
            Self::Unavailable => "unavailable",
            Self::InvalidParams => "invalid_params",
            Self::Finished => "finished",
            Self::NeedsFramed => "needs_framed",
            Self::NeedsUpdate => "needs_update",
            Self::MachineUnknown => "machine_unknown",
            Self::Unreachable => "unreachable",
            Self::Denied => "denied",
            Self::UnsupportedGeneration => "unsupported_generation",
            Self::Internal => "internal",
            Self::Other(kind) => kind,
        }
    }
}

/// A failed call: the core's JSON-RPC error, or the connection's end.
#[derive(Debug, Clone, PartialEq)]
pub enum CoreError {
    /// The core answered with an error.
    Rpc {
        code: i64,
        message: String,
        kind: Option<ErrorKind>,
        hint: Option<String>,
    },
    /// The connection closed or broke before the answer.
    Closed(String),
    /// The core said something that isn't the protocol.
    Protocol(String),
}

impl CoreError {
    /// From a JSON-RPC `error` object.
    pub fn from_rpc(error: &Value) -> Self {
        Self::Rpc {
            code: error.get("code").and_then(Value::as_i64).unwrap_or(0),
            message: error
                .get("message")
                .and_then(Value::as_str)
                .unwrap_or("core call failed")
                .to_owned(),
            kind: error
                .pointer("/data/kind")
                .and_then(Value::as_str)
                .map(ErrorKind::parse),
            hint: error
                .pointer("/data/hint")
                .and_then(Value::as_str)
                .map(str::to_owned),
        }
    }

    pub fn kind(&self) -> Option<&ErrorKind> {
        match self {
            Self::Rpc { kind, .. } => kind.as_ref(),
            _ => None,
        }
    }

    pub fn is(&self, kind: &ErrorKind) -> bool {
        self.kind() == Some(kind)
    }
}

impl std::fmt::Display for CoreError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Rpc { message, hint, .. } => {
                write!(f, "{message}")?;
                if let Some(hint) = hint {
                    write!(f, " ({hint})")?;
                }
                Ok(())
            }
            Self::Closed(why) => write!(f, "herdr-core connection closed: {why}"),
            Self::Protocol(why) => write!(f, "herdr-core protocol error: {why}"),
        }
    }
}

impl std::error::Error for CoreError {}
