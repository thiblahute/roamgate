//! State Herdr clients share through terminal labels (herdr-app's
//! docs/labels.md): which agents a person has seen, which are pinned, and
//! where a terminal started elsewhere belongs. Labels end with their
//! terminal; Roamgate's own use the `roamgate.` prefix.

use std::collections::BTreeMap;

/// The last turn a person looked at.
pub const SEEN: &str = "herdr.seen";
/// Present and non-empty: pinned.
pub const PINNED: &str = "herdr.pinned";
/// The space a terminal belongs in (its machine's own id).
pub const SPACE: &str = "herdr.space";
/// The tab a terminal belongs in.
pub const TAB: &str = "herdr.tab";
/// The prefix of Roamgate's own labels.
pub const ROAMGATE_PREFIX: &str = "roamgate.";

/// An agent as a person sees it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Attention {
    /// `blocked` or `error`.
    NeedsYou,
    Working,
    /// A turn ended since the person last looked.
    Done,
    Idle,
}

/// `herdr.seen`, when there is one that reads (a missing one is not 0).
pub fn seen(labels: &BTreeMap<String, String>) -> Option<u64> {
    labels.get(SEEN)?.parse().ok()
}

/// How to show an agent from its status word, its turn and its labels.
/// None when neither working nor waiting and without `herdr.seen`: the
/// client's own seen rules decide.
pub fn attention(
    state: Option<&str>,
    turn: u64,
    labels: &BTreeMap<String, String>,
) -> Option<Attention> {
    match state {
        Some("blocked" | "error") => return Some(Attention::NeedsYou),
        Some("working") => return Some(Attention::Working),
        _ => {}
    }
    let seen = seen(labels)?;
    Some(if turn > seen {
        Attention::Done
    } else {
        Attention::Idle
    })
}

/// What to write as `herdr.seen` while a person looks at a terminal at
/// `turn`: only to raise it (or when it's missing), and once per turn
/// (`written`: the turn this screen last wrote for it), so a "mark unread"
/// elsewhere is not overruled by a screen nobody watches.
pub fn seen_to_write(
    turn: u64,
    labels: &BTreeMap<String, String>,
    written: Option<u64>,
) -> Option<u64> {
    if written == Some(turn) {
        return None;
    }
    match seen(labels) {
        Some(seen) if seen >= turn => None,
        _ => Some(turn),
    }
}

/// "Mark unread": the one lower write, `turn - 1`; nothing at turn 0.
pub fn unread(turn: u64) -> Option<u64> {
    turn.checked_sub(1)
}

pub fn pinned(labels: &BTreeMap<String, String>) -> bool {
    labels.get(PINNED).is_some_and(|value| !value.is_empty())
}

/// The label that pins (`1`) or unpins (empty, which removes it).
pub fn pin(pinned: bool) -> (String, String) {
    (PINNED.into(), if pinned { "1" } else { "" }.into())
}

/// The labels of a terminal Roamgate starts into a space and tab (their
/// machine's own ids): `herdr.space`, `herdr.tab`, and `herdr.seen=0`.
pub fn started(space: &str, tab: &str) -> BTreeMap<String, String> {
    BTreeMap::from([
        (SPACE.to_owned(), space.to_owned()),
        (TAB.to_owned(), tab.to_owned()),
        (SEEN.to_owned(), "0".to_owned()),
    ])
}

/// Where a terminal started elsewhere belongs: its space and tab, when it
/// names a space.
pub fn placement(labels: &BTreeMap<String, String>) -> Option<(&str, Option<&str>)> {
    let space = labels
        .get(SPACE)
        .map(String::as_str)
        .filter(|space| !space.is_empty())?;
    let tab = labels
        .get(TAB)
        .map(String::as_str)
        .filter(|tab| !tab.is_empty());
    Some((space, tab))
}
