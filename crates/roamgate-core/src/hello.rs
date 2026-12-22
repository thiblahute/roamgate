//! Whether a core can serve Roamgate, from its `hello` answer (herdr-app's
//! hc.rs `check`): its API generation, its version against the oldest core
//! Roamgate works with (the repository's `core-version`), and the methods
//! Roamgate calls.

use std::cmp::Ordering;

use roamgate_base::version::compare_version;
use serde_json::Value;

/// The core API generation Roamgate speaks; a new generation needs a
/// Roamgate update.
pub const GENERATION: u64 = 1;

/// What Roamgate calls on the core: a core without one of them can't run it.
pub const USES: &[&str] = &[
    "terminal.run",
    "terminal.list",
    "terminal.kill",
    "terminal.label",
    "terminal.attach",
    "terminal.keep",
    "doc.get",
    "doc.set",
    "events.subscribe",
];

/// The oldest core Roamgate works with (`core-version`).
pub fn core_min() -> &'static str {
    include_str!("../../../core-version").trim()
}

/// Why a running core can't serve Roamgate.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Mismatch {
    /// Older than [`core_min`], or an older generation: update the core.
    TooOld { have: String, need: String },
    /// A newer generation than Roamgate speaks: update Roamgate.
    Newer { generation: u64 },
    /// It lacks methods Roamgate calls (an unusual build): update the core.
    Missing(Vec<String>),
}

impl std::fmt::Display for Mismatch {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::TooOld { have, need } => {
                write!(f, "herdr-core {have} is older than {need}")
            }
            Self::Newer { generation } => write!(
                f,
                "herdr-core speaks API generation {generation}, Roamgate {GENERATION}"
            ),
            Self::Missing(methods) => {
                write!(f, "herdr-core lacks {}", methods.join(", "))
            }
        }
    }
}

/// Whether `have` is older than `need` (an unreadable version is).
pub fn older(have: &str, need: &str) -> bool {
    !matches!(
        compare_version(crate::bin::bare_version(have), need),
        Ok(Ordering::Greater | Ordering::Equal)
    )
}

/// Whether a core's hello says it can serve Roamgate, against `min`.
pub fn check_against(hello: &Value, min: &str) -> Result<(), Mismatch> {
    let generation = hello.get("generation").and_then(Value::as_u64).unwrap_or(0);
    if generation > GENERATION {
        return Err(Mismatch::Newer { generation });
    }
    let have = hello
        .get("version")
        .and_then(Value::as_str)
        .unwrap_or("0.0.0")
        .to_owned();
    if generation < GENERATION || older(&have, min) {
        return Err(Mismatch::TooOld {
            have,
            need: min.to_owned(),
        });
    }
    let methods: Vec<&str> = hello
        .get("methods")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .collect();
    let missing: Vec<String> = USES
        .iter()
        .filter(|method| !methods.contains(method))
        .map(|method| (*method).to_owned())
        .collect();
    if missing.is_empty() {
        Ok(())
    } else {
        Err(Mismatch::Missing(missing))
    }
}

/// [`check_against`] Roamgate's [`core_min`].
pub fn check(hello: &Value) -> Result<(), Mismatch> {
    check_against(hello, core_min())
}
