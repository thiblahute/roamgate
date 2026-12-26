//! A Claude profile's endpoint (`ANTHROPIC_BASE_URL` of its environment)
//! as Roamgate last saw it: a profile may name a `health` URL that Roamgate
//! checks (the agent_profiles family's checker), and while that check
//! fails, the profile's new panes start without the endpoint, on the
//! account's own path. A profile may also say its endpoint handles usage
//! limits itself (`handles_limits`: it chooses the account per request);
//! while that endpoint answers, the account chain leaves the sessions the
//! profile starts on their account.

use std::collections::BTreeSet;
use std::sync::Mutex;

use serde_json::Value;

use super::model_step::endpoint_of;
use super::store::{SessionProfiles, default_launch_profile, profiles_list, profiles_of};

/// The endpoints whose health check fails now (their `ANTHROPIC_BASE_URL`,
/// trimmed). An endpoint not checked yet is up.
static DOWN: Mutex<BTreeSet<String>> = Mutex::new(BTreeSet::new());

fn down_set() -> std::sync::MutexGuard<'static, BTreeSet<String>> {
    DOWN.lock().unwrap_or_else(|error| error.into_inner())
}

/// Records what the last checks of `endpoint` said.
pub fn set_down(endpoint: &str, down: bool) {
    let endpoint = endpoint.trim().to_owned();
    let mut set = down_set();
    if down {
        set.insert(endpoint);
    } else {
        set.remove(&endpoint);
    }
}

/// Whether `endpoint`'s health check fails now.
pub fn is_down(endpoint: &str) -> bool {
    down_set().contains(endpoint.trim())
}

/// Forgets every endpoint's state: an endpoint no profile checks any more
/// is up again.
pub fn keep_only(endpoints: &[String]) {
    down_set().retain(|endpoint| endpoints.iter().any(|kept| kept.trim() == endpoint));
}

/// The client of the requests to the profiles' endpoints (their health
/// checks, their settings): a new connection each time, so an endpoint
/// replaced on its port (a new process taking it over) is seen at once,
/// not through a kept-alive connection to the old one.
pub fn client(timeout: std::time::Duration) -> Option<reqwest::Client> {
    reqwest::Client::builder()
        .timeout(timeout)
        .pool_max_idle_per_host(0)
        .build()
        .ok()
}

/// A profile's health URL (`health`), when it names one.
pub fn health_of(profile: &Value) -> Option<&str> {
    profile
        .get("health")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|url| !url.is_empty())
}

/// The checks the settings ask for: each profile's endpoint with its health
/// URL (an endpoint once, the first profile's URL).
pub fn checks(settings: Option<&Value>) -> Vec<(String, String)> {
    let mut checks: Vec<(String, String)> = Vec::new();
    for profile in profiles_list(&profiles_of(settings)) {
        let (Some(endpoint), Some(health)) = (endpoint_of(&profile), health_of(&profile)) else {
            continue;
        };
        if checks.iter().all(|(seen, _)| seen != endpoint) {
            checks.push((endpoint.to_owned(), health.to_owned()));
        }
    }
    checks
}

/// Whether a session's profile sends its requests to an endpoint that
/// answers: an `ANTHROPIC_BASE_URL` of its own whose health check (when
/// one is named) does not fail.
pub fn reachable(profile: &Value) -> bool {
    endpoint_of(profile).is_some_and(|endpoint| !is_down(endpoint))
}

/// The launch profile a session starts with: its own choice, else the
/// default one.
pub fn launch_for_session(
    settings: Option<&Value>,
    session_id: Option<&str>,
    store: Option<&SessionProfiles>,
) -> Value {
    super::store::session_choices(settings, session_id, store)
        .1
        .unwrap_or_else(|| default_launch_profile(settings))
}

/// Whether a launch profile's endpoint handles usage limits itself now:
/// it says so (`handles_limits`), and it answers.
pub fn handles_limits(launch: &Value) -> bool {
    launch.get("handles_limits") == Some(&Value::Bool(true)) && reachable(launch)
}

/// Whether the account chain leaves a session alone: a Claude session whose
/// launch profile's endpoint handles usage limits itself now.
pub fn left_to_endpoint(
    settings: Option<&Value>,
    session_id: &str,
    store: Option<&SessionProfiles>,
) -> bool {
    let launch = launch_for_session(settings, Some(session_id), store);
    super::shared::profile_agent(&launch) == "claude" && handles_limits(&launch)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    // DOWN is the process's: each test uses endpoints of its own.

    #[test]
    fn an_endpoint_whose_check_fails_is_not_reachable() {
        let profile = json!({"name": "Gw", "agent": "claude",
            "env": {"ANTHROPIC_BASE_URL": " http://127.0.0.1:1/ "},
            "health": "http://127.0.0.1:1/healthz"});
        assert!(reachable(&profile));
        set_down("http://127.0.0.1:1/", true);
        assert!(!reachable(&profile));
        set_down("http://127.0.0.1:1/", false);
        assert!(reachable(&profile));
        assert!(!reachable(&json!({"name": "Work", "agent": "claude"})));
    }

    #[test]
    fn the_checks_are_the_profiles_that_name_a_health_url() {
        let settings = json!({"profiles": {"list": [
            {"name": "Gw", "agent": "claude", "env": {"ANTHROPIC_BASE_URL": "http://127.0.0.1:2"},
             "health": "http://127.0.0.1:2/healthz"},
            {"name": "Gw model", "agent": "claude",
             "env": {"ANTHROPIC_BASE_URL": "http://127.0.0.1:2", "ANTHROPIC_MODEL": "m"},
             "health": "http://127.0.0.1:2/other"},
            {"name": "Plain gw", "agent": "claude", "env": {"ANTHROPIC_BASE_URL": "https://gw"}},
        ]}});
        assert_eq!(
            checks(Some(&settings)),
            vec![(
                "http://127.0.0.1:2".to_owned(),
                "http://127.0.0.1:2/healthz".to_owned()
            )]
        );
    }

    #[test]
    fn the_chain_leaves_a_session_to_an_endpoint_that_handles_limits_while_it_answers() {
        let settings = json!({"profiles": {
            "list": [
                {"name": "Gw", "agent": "claude", "env": {"ANTHROPIC_BASE_URL": "http://127.0.0.1:3"},
                 "health": "http://127.0.0.1:3/healthz", "handles_limits": true},
                {"name": "Work", "agent": "claude", "account": {"id": "work"}},
            ],
            "default": "Claude", "launch": "Gw"}});
        assert!(left_to_endpoint(Some(&settings), "s1", None));
        set_down("http://127.0.0.1:3", true);
        assert!(!left_to_endpoint(Some(&settings), "s1", None));
        set_down("http://127.0.0.1:3", false);
        // Without handles_limits, or launched as installed: the chain's.
        let mut plain = settings.clone();
        plain["profiles"]["list"][0]
            .as_object_mut()
            .unwrap()
            .remove("handles_limits");
        assert!(!left_to_endpoint(Some(&plain), "s1", None));
        let mut installed = settings.clone();
        installed["profiles"]
            .as_object_mut()
            .unwrap()
            .remove("launch");
        assert!(!left_to_endpoint(Some(&installed), "s1", None));
    }
}
