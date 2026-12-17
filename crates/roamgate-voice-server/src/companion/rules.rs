//! What every text the companion writes for the user follows, in one
//! place: the language it is written in (voice.json
//! `companion_agent.language`), and what never reaches the user (a source
//! that failed, advertising). The brief, the sweeps, the board runs, the
//! tool and agent jobs, the front's replies, the web searches and the
//! memory notes all take their lines from here. Dictation and the cleaner
//! do not: they keep the user's own words in the language said.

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

#[cfg(test)]
mod tests;
