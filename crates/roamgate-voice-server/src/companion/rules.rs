//! What every text the companion writes for the user follows, in one
//! place: the language it is written in (voice.json
//! `companion_agent.language`), and what never reaches the user (a source
//! that failed, advertising). The brief, the sweeps, the board runs, the
//! tool and agent jobs, the front's replies, the web searches and the
//! memory notes all take their lines from here. Dictation and the cleaner
//! do not: they keep the user's own words in the language said.

use crate::js;
use serde_json::Value;

/// `companion_agent.language`'s value that follows the language the user
/// last spoke or wrote in.
pub const FOLLOW: &str = "follow";

/// The languages the settings page offers (any other name is kept too).
pub const LANGUAGES: [&str; 6] = [
    "French",
    "English",
    "Spanish",
    "German",
    "Italian",
    "Portuguese",
];

/// The language the companion writes in.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum CompanionLanguage {
    /// The language the user last spoke or wrote to it in.
    #[default]
    Follow,
    /// Always this one ("French").
    Fixed(String),
}

impl CompanionLanguage {
    /// From `companion_agent.language` (checked by [`check_language`]).
    pub fn from_value(value: Option<&Value>) -> Self {
        match value.and_then(Value::as_str).map(str::trim) {
            Some(name) if !name.is_empty() && !name.eq_ignore_ascii_case(FOLLOW) => {
                Self::Fixed(name.to_owned())
            }
            _ => Self::Follow,
        }
    }

    /// As voice.json and the settings page have it.
    pub fn to_json(&self) -> Value {
        Value::String(match self {
            Self::Follow => FOLLOW.to_owned(),
            Self::Fixed(name) => name.clone(),
        })
    }

    /// The fixed language, None when it follows the user.
    pub fn fixed(&self) -> Option<&str> {
        match self {
            Self::Follow => None,
            Self::Fixed(name) => Some(name),
        }
    }

    /// The language to write in: the fixed one, else `spoken()` (the one
    /// the user last used).
    pub fn resolve(&self, spoken: impl FnOnce() -> String) -> String {
        self.fixed().map_or_else(spoken, str::to_owned)
    }
}

/// voice.json's fixed companion language from its `companion_agent`, None
/// when it follows the user (or the companion is off).
pub fn fixed_language(companion_agent: Option<&Value>) -> Option<String> {
    CompanionLanguage::from_value(companion_agent?.get("language"))
        .fixed()
        .map(str::to_owned)
}

/// Why `companion_agent.language` is not valid, None when it is.
pub fn check_language(value: &Value) -> Option<String> {
    let ok = value.as_str().is_some_and(|name| {
        let name = name.trim();
        !name.is_empty()
            && name.chars().count() <= 40
            && name
                .chars()
                .all(|c| c.is_alphabetic() || c == ' ' || c == '-')
    });
    (!ok).then(|| {
        format!(
            "companion_agent.language must be \"{FOLLOW}\" or a language name ({})",
            LANGUAGES.join(", ")
        )
    })
}

/// What a job or a model is told of the language it writes in.
pub fn language_line(language: &str) -> String {
    format!(
        "Language: write every text meant for the user (\"spoken\", \"answer\", \"title\", task cards, board items, notes and drafts for them) in {language}, whatever language the request, the sources or other agents use. Names, quotes and messages the user dictates stay as they are."
    )
}

/// What the front is given with its state when the language is fixed.
pub fn reply_language_line(language: &str) -> String {
    format!(
        "Reply language: {language}. Every \"reply\", EVENT line and text you write for the user is in {language}, whatever language the user, the sessions or the sources use."
    )
}

/// What the companion never brings to the user, whoever asked the job:
/// advertising, and when it may be told anyway.
pub const ADVERTISING: &str = "Advertising is never brought to the user. Judge what a mail, a message, a post or an item is, not its words: promotions, offers, sales, newsletters, products, services, and events, camps, workshops or activities that are sold or advertised (to parents too, even when they come through the school, a club or a known sender), and anything posted or forwarded to a group (a WhatsApp group included). For it: no board item, no reminder, no \"to decide\", no mention in \"spoken\" or in a brief; at most one quiet line under \"Details\" at the end of \"answer\".
It is told only when ALL of these hold: (1) personal: a real person sent it to the user themselves: a one-to-one message, a mail addressed to them, or a group message that names or answers the user; not a company, a newsletter, a school or club broadcast, a mailing list, nor a post or forward to a group; (2) known to the user: family, a friend or a colleague, as an earlier conversation with them, the contacts or your memory show; not a stranger or a business account; (3) their own words: the person says why the user should consider it (\"tu devrais regarder ça pour les filles\", \"on y va ?\"), not a bare forward. When unsure of any of them, stay quiet. When it is told, say who said it and what they ask, in one short line (\"Marie te propose le stage pour les filles\"), never the ad's content.
Always told, ads or not: what the user asked about, and real obligations (a school form to return, a payment owed, an appointment).
Examples: a summer camp a club advertises by mail to parents with a sign-up deadline: quiet. A promotion posted in a WhatsApp group: quiet. A friend's bare forward of an offer, no words of their own: quiet. A colleague writing to the user alone \"tu devrais tester ce service\": told. The user's partner writing \"on inscrit les filles ?\" with the camp's link: told. A school form to sign by Friday: told.";

/// What a job running on its own (the brief, a sweep, a board run) does
/// with a source that failed.
pub const QUIET_FAILURES: &str = "Technical failures are not news: when a source or a tool fails (a saved search or a list that no longer exists, a server that cannot be reached, an error), leave it out of \"spoken\", the brief and the title, tell what the other sources gave, and put it in one short line under \"Details\" at the end of \"answer\". Only when the user has something to do to fix it (sign in again to an account or a connector), say so once, in plain words and as something to do, without technical terms; when your task cards already say it, do not say it again.";

/// The rules a job the companion starts on its own is given: its
/// language, quiet failures and advertising.
pub fn own_job_rules(language: &str) -> String {
    format!(
        "{}\n\n{QUIET_FAILURES}\n\n{ADVERTISING}",
        language_line(language)
    )
}

/// The rules the job making a confirmed call of a job on its own is
/// given: as that job, in the fixed language (else the request's).
pub fn confirmed_own_job_rules(language: Option<&str>) -> String {
    match language {
        Some(language) => own_job_rules(language),
        None => format!("{QUIET_FAILURES}\n\n{ADVERTISING}"),
    }
}

/// The rules a job the user asked for is given: advertising, and the
/// language when it is fixed (else the job answers in the request's).
pub fn asked_job_rules(language: Option<&str>) -> String {
    match language {
        Some(language) => format!("{}\n\n{ADVERTISING}", language_line(language)),
        None => ADVERTISING.to_owned(),
    }
}

/// The sources a task card names (its icon): where it came from.
pub const CARD_SOURCES: [&str; 9] = [
    "mail",
    "messages",
    "school",
    "calendar",
    "board",
    "web",
    "files",
    "suggested",
    "other",
];

/// Why a card is worth the user's attention: the five rules of
/// "Important" (decided with the user, 2026-12-21).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Rule {
    /// It needs the user's decision or reply.
    Decision,
    /// It has a deadline within 48 hours.
    Deadline,
    /// It comes personally from someone close (the [`ADVERTISING`] criteria).
    Close,
    /// A real obligation about money, health, the kids or school.
    Obligation,
    /// A failure the user must act on (sign in again).
    Action,
}

impl Rule {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Decision => "decision",
            Self::Deadline => "deadline",
            Self::Close => "close",
            Self::Obligation => "obligation",
            Self::Action => "action",
        }
    }

    pub fn parse(text: &str) -> Option<Self> {
        Some(match text.trim() {
            "decision" => Self::Decision,
            "deadline" => Self::Deadline,
            "close" => Self::Close,
            "obligation" => Self::Obligation,
            "action" => Self::Action,
            _ => return None,
        })
    }
}

/// What a task card says of itself, as its job gives it: its source, why
/// it is there in one line, the plan, which rules make it important, its
/// due day, and whether it is ready or waits for the user to start it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Card {
    /// One of [`CARD_SOURCES`].
    pub source: String,
    /// Why it is there, in one short line ("Le cabinet dentaire n'a rien mercredi").
    pub why: String,
    /// The steps, done or to do, in a few words each.
    pub plan: Vec<String>,
    /// The rules it meets; none: it is a suggestion, never notified.
    pub rules: Vec<Rule>,
    /// Its deadline's day, `YYYY-MM-DD`, when it has one.
    pub due: Option<String>,
    /// It waits for the user's "Commencer": the job could not prepare it
    /// alone (it would need the user's word to even begin).
    pub proposed: bool,
}

impl Card {
    /// From a job's `card` object; None when it gave none.
    pub fn from_json(value: Option<&Value>) -> Option<Self> {
        let value = value?.as_object()?;
        let text = |key: &str, max: i64| {
            value
                .get(key)
                .and_then(Value::as_str)
                .map(|t| js::slice16(t.trim(), 0, Some(max)))
                .filter(|t| !t.is_empty())
        };
        let source = text("source", 20)
            .filter(|s| CARD_SOURCES.contains(&s.as_str()))
            .unwrap_or_else(|| "other".into());
        let mut rules: Vec<Rule> = value
            .get("rules")
            .and_then(Value::as_array)
            .map(|rules| {
                rules
                    .iter()
                    .filter_map(Value::as_str)
                    .filter_map(Rule::parse)
                    .collect()
            })
            .unwrap_or_default();
        rules.sort();
        rules.dedup();
        let due = text("due", 10).filter(|d| {
            d.len() == 10
                && d.as_bytes()[4] == b'-'
                && d.as_bytes()[7] == b'-'
                && d.chars()
                    .enumerate()
                    .all(|(i, c)| i == 4 || i == 7 || c.is_ascii_digit())
        });
        let plan = value
            .get("plan")
            .and_then(Value::as_array)
            .map(|steps| {
                steps
                    .iter()
                    .filter_map(Value::as_str)
                    .map(|s| js::slice16(s.trim(), 0, Some(160)))
                    .filter(|s| !s.is_empty())
                    .take(8)
                    .collect()
            })
            .unwrap_or_default();
        Some(Self {
            source,
            why: text("why", 200).unwrap_or_default(),
            plan,
            rules,
            due,
            proposed: value
                .get("proposed")
                .and_then(Value::as_bool)
                .unwrap_or(false),
        })
    }

    pub fn to_json(&self) -> Value {
        let mut out = serde_json::Map::new();
        out.insert("source".into(), Value::String(self.source.clone()));
        out.insert("why".into(), Value::String(self.why.clone()));
        out.insert("plan".into(), serde_json::json!(self.plan));
        out.insert(
            "rules".into(),
            serde_json::json!(self.rules.iter().map(|r| r.as_str()).collect::<Vec<_>>()),
        );
        if let Some(due) = &self.due {
            out.insert("due".into(), Value::String(due.clone()));
        }
        if self.proposed {
            out.insert("proposed".into(), Value::Bool(true));
        }
        Value::Object(out)
    }

    /// It goes in "Important" (and counts in the badge).
    pub fn important(&self) -> bool {
        !self.rules.is_empty()
    }
}

/// Interruptions a day outside the morning brief (decided 2026-12-21).
pub const NOTIFY_CAP: u32 = 3;

/// Whether a card is spoken or notified, for `today` (`YYYY-MM-DD`): only
/// a decision, or a deadline due today. A decision due today always gets
/// through the cap.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Interrupt {
    /// Stays quiet: in the list, in the next brief.
    No,
    /// Told, within the day's cap.
    Capped,
    /// Told whatever the cap.
    Always,
}

pub fn interrupt(card: &Card, today: &str) -> Interrupt {
    let due_today = card.due.as_deref() == Some(today);
    let decision = card.rules.contains(&Rule::Decision);
    if decision && due_today {
        Interrupt::Always
    } else if decision || (due_today && card.rules.contains(&Rule::Deadline)) {
        Interrupt::Capped
    } else {
        Interrupt::No
    }
}

/// What a job of the loop is told to give of its card, and the rules of
/// what reaches the user (one shared block: the brief, the sweeps, the
/// board runs and the comment jobs).
pub const TRIAGE: &str = r#"Only what really matters reaches the user. Also give "card", a JSON object: {"source": "mail|messages|school|calendar|board|web|files|suggested|other", "why": "why it is here, one short line for the user (who wants what, the deadline)", "plan": ["the steps, a few words each"], "rules": [...], "due": "YYYY-MM-DD or omit", "proposed": false}.
"rules" lists every one of these that holds, [] when none does: "decision" (it needs the user's decision or reply: an answer to pick, a message to approve, a payment to confirm), "deadline" (something is due within 48 hours: an appointment, a form, a payment), "close" (it comes personally from someone close, under the advertising rules above), "obligation" (a real obligation about money, health, the kids or school), "action" (a failure the user must fix themselves, like signing in again). With [] it is only a suggestion: it waits quietly in the user's list and is never spoken; then keep "spoken" to a few words.
Prepare on your own what you may (read, look up, draft, write in your folder): never wait to be told to start. "proposed": true only when you could not even begin without the user's word. Anything sent as the user, published or paid waits for their yes, as your tools hold it."#;

#[cfg(test)]
mod tests;
