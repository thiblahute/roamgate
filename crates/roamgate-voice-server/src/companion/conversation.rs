//! The assistant's conversation with the user: one, continuous, whole.
//! Every turn the voice companion takes (what it heard and said, by voice
//! or typed, on any page and any call), the work and searches it started,
//! the agents' answers and what it did on its own are appended to
//! `assistant-conversation.jsonl` under the data root, one JSON object a
//! line, and never compacted: the model's memory
//! ([`crate::companion::memory`]) is bounded and summed up for speed, this
//! is what the user reads back. Starting over forgets the memory, never
//! this. It names no companion: the assistant's other ways in (a text
//! chat, the Claude app) are channels of the same conversation.
//!
//! Each entry: `{seq, at, kind, speaker, text, channel?, who?, page?,
//! ref?, how?, reactions?}`. `speaker` is who said it (`user`, `assistant`, or the agent
//! that answered); `channel` is where it was taken (`voice`, `typed`,
//! `chat`, `app`, `job`); `page` is the page that took it (each page load
//! names itself), so that page can tell its own turns from the other
//! devices'; `ref` is the proactive entry an entry tells; `how` is the
//! one written line on how it was done (the session it went to, the
//! answer it tells), folded under it, never said aloud; `reactions` are
//! the user's emoji on it. A reaction is appended as its own line
//! (`{react: seq, emoji, on, at}`) and folded into its entry on load.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use roamgate_base::clock::Clock;
use serde_json::{Value, json};

use crate::js;

pub const CONVERSATION_FILE: &str = "assistant-conversation.jsonl";

pub fn conversation_path(root: &Path) -> PathBuf {
    root.join(CONVERSATION_FILE)
}

/// An entry's text kept, at most (characters): whole, short of a runaway.
pub const MAX_TEXT_CHARS: usize = 50_000;
/// Entries a page asks at once, by default and at most.
pub const PAGE_ENTRIES: usize = 100;
pub const MAX_PAGE_ENTRIES: usize = 500;
/// The same answer within this many entries is one (a page heard it and
/// another polled it).
const SAME_ANSWER_WITHIN: usize = 10;

/// An entry's reactions, at most, and an emoji's length (UTF-16 units).
pub const MAX_REACTIONS: usize = 12;
const MAX_EMOJI_UNITS: usize = 16;
/// A "how" line kept, at most (UTF-16 units).
pub const MAX_HOW_UNITS: usize = 160;

/// What an entry is.
pub const KINDS: [&str; 6] = ["heard", "said", "work", "lookup", "answer", "proactive"];
/// Where a turn was taken: on a call, typed to the companion, in a text
/// chat, in the Claude app, or by a job on its own.
pub const CHANNELS: [&str; 5] = ["voice", "typed", "chat", "app", "job"];

/// Who says an entry of `kind`: the user, the assistant, or the agent
/// that answered (`who`).
pub fn speaker_of(kind: &str, who: Option<&str>) -> String {
    match kind {
        "heard" => "user".into(),
        "answer" => who.unwrap_or("agent").into(),
        _ => "assistant".into(),
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct ConversationEntry {
    pub seq: u64,
    pub at: f64,
    pub kind: String,
    /// Who said it ([`speaker_of`]).
    pub speaker: String,
    pub text: String,
    /// Where it was taken ([`CHANNELS`]); None from before channels.
    pub channel: Option<String>,
    /// The session given work, who answered, or the job's label.
    pub who: Option<String>,
    /// The page that took the turn.
    pub page: Option<String>,
    /// The proactive entry it tells.
    pub refers: Option<String>,
    /// How it was done, in one written line, folded under it.
    pub how: Option<String>,
    /// The user's reactions on it, in the order given.
    pub reactions: Vec<String>,
}

impl ConversationEntry {
    pub fn to_json(&self) -> Value {
        let mut out = json!({
            "seq": self.seq,
            "at": js::number(self.at),
            "kind": self.kind,
            "speaker": self.speaker,
            "text": self.text,
        });
        if let Some(channel) = &self.channel {
            out["channel"] = json!(channel);
        }
        if let Some(who) = &self.who {
            out["who"] = json!(who);
        }
        if let Some(page) = &self.page {
            out["page"] = json!(page);
        }
        if let Some(refers) = &self.refers {
            out["ref"] = json!(refers);
        }
        if let Some(how) = &self.how {
            out["how"] = json!(how);
        }
        if !self.reactions.is_empty() {
            out["reactions"] = json!(self.reactions);
        }
        out
    }

    fn from_json(value: &Value) -> Option<Self> {
        let kind = value.get("kind")?.as_str()?;
        if !KINDS.contains(&kind) {
            return None;
        }
        let text = |key: &str| {
            value
                .get(key)
                .and_then(Value::as_str)
                .filter(|v| !v.is_empty())
                .map(str::to_owned)
        };
        let who = text("who");
        Some(Self {
            seq: value.get("seq")?.as_u64()?,
            at: value.get("at")?.as_f64()?,
            kind: kind.to_owned(),
            speaker: text("speaker").unwrap_or_else(|| speaker_of(kind, who.as_deref())),
            text: value.get("text")?.as_str()?.to_owned(),
            channel: text("channel").filter(|c| CHANNELS.contains(&c.as_str())),
            who,
            page: text("page"),
            refers: text("ref"),
            how: text("how"),
            reactions: Vec::new(),
        })
    }
}

/// What [`Conversation::record`] appends.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Said {
    pub kind: &'static str,
    pub text: String,
    /// One of [`CHANNELS`]; None when not known.
    pub channel: Option<&'static str>,
    pub who: Option<String>,
    pub page: Option<String>,
    pub refers: Option<String>,
    /// How it was done ([`ConversationEntry::how`]).
    pub how: Option<String>,
}

/// One page of the conversation, oldest first.
#[derive(Debug, Clone, PartialEq)]
pub struct ConversationPage {
    pub entries: Vec<ConversationEntry>,
    /// Older entries are kept before the first one.
    pub more: bool,
    /// The newest entry's seq (0 with none).
    pub last: u64,
    /// How many reactions were put or taken back so far: a page that saw
    /// another number reads its entries again for their reactions.
    pub reacted: u64,
}

impl ConversationPage {
    pub fn to_json(&self) -> Value {
        json!({
            "entries": self.entries.iter().map(ConversationEntry::to_json).collect::<Vec<_>>(),
            "more": self.more,
            "last": self.last,
            "reacted": self.reacted,
        })
    }
}

struct State {
    entries: Vec<ConversationEntry>,
    next_seq: u64,
    /// Reactions put or taken back ([`ConversationPage::reacted`]).
    reacted: u64,
    /// The file's last line has no newline (a write cut short).
    needs_newline: bool,
}

struct Inner {
    path: Option<PathBuf>,
    clock: Arc<dyn Clock>,
    state: Mutex<State>,
}

/// Never fails into a turn: a file that cannot be read or written keeps
/// the conversation in memory (and warns).
#[derive(Clone)]
pub struct Conversation(Arc<Inner>);

fn clip(text: &str) -> String {
    let text = js::trim(text);
    if js::len16(text) > MAX_TEXT_CHARS {
        format!("{}...", js::slice16(text, 0, Some(MAX_TEXT_CHARS as i64)))
    } else {
        text.to_owned()
    }
}

fn warn(message: &str, error: impl std::fmt::Display) {
    crate::server_log::server_log("voice").warn(
        message,
        Some(&crate::server_log::error_fields(error.to_string())),
    );
}

impl Conversation {
    /// Loads the file at `path` (None: in memory only, for tests). A line
    /// that does not parse (a write cut short) is skipped.
    pub fn new(path: Option<PathBuf>, clock: Arc<dyn Clock>) -> Self {
        let mut entries = Vec::new();
        let mut needs_newline = false;
        let mut reacted = 0;
        if let Some(path) = &path {
            match std::fs::read_to_string(path) {
                Ok(text) => {
                    needs_newline = !text.is_empty() && !text.ends_with('\n');
                    let mut reactions = Vec::new();
                    for value in text
                        .lines()
                        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
                    {
                        if let Some(seq) = value.get("react").and_then(Value::as_u64) {
                            let emoji = value.get("emoji").and_then(Value::as_str);
                            let on = value.get("on").and_then(Value::as_bool).unwrap_or(true);
                            if let Some(emoji) = emoji {
                                reactions.push((seq, emoji.to_owned(), on));
                            }
                        } else if let Some(entry) = ConversationEntry::from_json(&value) {
                            // Appended in order: a stray older seq is dropped.
                            if entries
                                .last()
                                .is_none_or(|last: &ConversationEntry| entry.seq > last.seq)
                            {
                                entries.push(entry);
                            }
                        }
                    }
                    reacted = reactions.len() as u64;
                    for (seq, emoji, on) in reactions {
                        let at = entries.partition_point(|entry| entry.seq < seq);
                        if let Some(entry) = entries.get_mut(at).filter(|e| e.seq == seq) {
                            toggle(&mut entry.reactions, &emoji, on);
                        }
                    }
                }
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
                Err(error) => warn("companion conversation unreadable", error),
            }
        }
        let next_seq = entries.last().map_or(1, |entry| entry.seq + 1);
        Self(Arc::new(Inner {
            path,
            clock,
            state: Mutex::new(State {
                entries,
                next_seq,
                reacted,
                needs_newline,
            }),
        }))
    }

    /// Whether nothing was ever said.
    pub fn is_empty(&self) -> bool {
        self.0.state.lock().unwrap().entries.is_empty()
    }

    /// A conversation that has no file yet starts from what the memory
    /// file at `memory` holds not summed up (`companion-memory.json`'s
    /// `log`), so turns from before the conversation existed are kept.
    pub fn seed_from_memory(&self, memory: &Path) {
        let exists = self.0.path.as_ref().is_some_and(|path| path.exists());
        if exists || !self.is_empty() {
            return;
        }
        let Some(log) = std::fs::read_to_string(memory)
            .ok()
            .and_then(|text| serde_json::from_str::<Value>(&text).ok())
            .and_then(|value| value.get("log").and_then(Value::as_array).cloned())
        else {
            return;
        };
        for entry in &log {
            let kind = entry.get("kind").and_then(Value::as_str).unwrap_or("");
            let Some(kind) = KINDS.iter().find(|k| **k == kind) else {
                continue;
            };
            let (Some(at), Some(text)) = (
                entry.get("at").and_then(Value::as_f64),
                entry.get("text").and_then(Value::as_str),
            ) else {
                continue;
            };
            self.append_at(
                Said {
                    kind,
                    text: text.to_owned(),
                    who: entry.get("who").and_then(Value::as_str).map(str::to_owned),
                    ..Said::default()
                },
                at,
            );
        }
    }

    /// Appends what was said or done now; its seq, None when it was
    /// empty or the same answer was just kept.
    pub fn record(&self, said: Said) -> Option<u64> {
        let now = self.0.clock.now() as f64;
        self.append_at(said, now)
    }

    fn append_at(&self, said: Said, at: f64) -> Option<u64> {
        let text = clip(&said.text);
        if text.is_empty() {
            return None;
        }
        let short = |value: Option<String>, max: usize| {
            value
                .map(|v| js::trim(&v).to_owned())
                .filter(|v| !v.is_empty())
                .map(|v| js::slice16(&v, 0, Some(max as i64)))
        };
        let mut state = self.0.state.lock().unwrap();
        if said.kind == "answer" {
            let from = state.entries.len().saturating_sub(SAME_ANSWER_WITHIN);
            if state.entries[from..]
                .iter()
                .any(|old| old.kind == "answer" && old.text == text)
            {
                return None;
            }
        }
        let who = short(said.who, 200);
        let entry = ConversationEntry {
            seq: state.next_seq,
            at,
            kind: said.kind.to_owned(),
            speaker: speaker_of(said.kind, who.as_deref()),
            text,
            channel: said
                .channel
                .filter(|c| CHANNELS.contains(c))
                .map(str::to_owned),
            who,
            page: short(said.page, 80),
            refers: short(said.refers, 120),
            how: short(said.how, MAX_HOW_UNITS),
            reactions: Vec::new(),
        };
        state.next_seq += 1;
        self.write(&mut state, &entry.to_json());
        let seq = entry.seq;
        state.entries.push(entry);
        Some(seq)
    }

    fn write(&self, state: &mut State, value: &Value) {
        let Some(path) = &self.0.path else {
            return;
        };
        let mut line = js::stringify(value);
        line.push('\n');
        if state.needs_newline {
            line.insert(0, '\n');
        }
        match append(path, &line) {
            Ok(()) => state.needs_newline = false,
            Err(error) => warn("companion conversation: not saved", error),
        }
    }

    /// Adds (`on`) or takes back the user's `emoji` on the entry `seq`:
    /// its reactions now, None when there is no such entry or no emoji.
    pub fn react(&self, seq: u64, emoji: &str, on: bool) -> Option<Vec<String>> {
        let emoji = js::trim(emoji);
        if emoji.is_empty() || js::len16(emoji) > MAX_EMOJI_UNITS {
            return None;
        }
        let now = self.0.clock.now() as f64;
        let mut state = self.0.state.lock().unwrap();
        let at = state.entries.partition_point(|entry| entry.seq < seq);
        let entry = state.entries.get_mut(at).filter(|e| e.seq == seq)?;
        if on
            && !entry.reactions.iter().any(|r| r == emoji)
            && entry.reactions.len() >= MAX_REACTIONS
        {
            return None;
        }
        toggle(&mut entry.reactions, emoji, on);
        let reactions = entry.reactions.clone();
        state.reacted += 1;
        let line = json!({"react": seq, "emoji": emoji, "on": on, "at": js::number(now)});
        self.write(&mut state, &line);
        Some(reactions)
    }

    /// The language the user last spoke or wrote to the companion in:
    /// French, unless their last words look English (French when nothing
    /// was heard yet).
    pub fn last_language(&self) -> &'static str {
        let state = self.0.state.lock().unwrap();
        let last = state
            .entries
            .iter()
            .rev()
            .find(|entry| entry.kind == "heard" && !entry.text.trim().is_empty());
        match last {
            Some(entry) if !crate::http::companion::looks_french(&entry.text) => "English",
            _ => "French",
        }
    }

    /// Entries oldest first: the newest `limit` of those before `before`
    /// (all with None), or with `after`, the oldest `limit` after it.
    pub fn page(&self, before: Option<u64>, after: Option<u64>, limit: usize) -> ConversationPage {
        let limit = limit.clamp(1, MAX_PAGE_ENTRIES);
        let state = self.0.state.lock().unwrap();
        let all = &state.entries;
        let last = all.last().map_or(0, |entry| entry.seq);
        // Sorted by seq: where a seq starts.
        let index_of = |seq: u64| all.partition_point(|entry| entry.seq < seq);
        let (from, to) = match after {
            Some(after) => {
                let from = index_of(after.saturating_add(1));
                (from, (from + limit).min(all.len()))
            }
            None => {
                let to = before.map_or(all.len(), index_of);
                (to.saturating_sub(limit), to)
            }
        };
        ConversationPage {
            entries: all[from..to].to_vec(),
            more: from > 0,
            last,
            reacted: state.reacted,
        }
    }
}

fn toggle(reactions: &mut Vec<String>, emoji: &str, on: bool) {
    let had = reactions.iter().position(|r| r == emoji);
    match (on, had) {
        (true, None) => reactions.push(emoji.to_owned()),
        (false, Some(at)) => {
            reactions.remove(at);
        }
        _ => {}
    }
}

fn append(path: &Path, line: &str) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let fresh = !path.exists();
    let mut file = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)?;
    if fresh {
        roamgate_base::private::set_mode(path, 0o600)?;
    }
    file.write_all(line.as_bytes())
}

#[cfg(test)]
mod tests;
