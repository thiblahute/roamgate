//! The health checks of the profiles' endpoints: each Claude profile that
//! names a `health` URL has it fetched every few seconds; two failed
//! checks in a row mark its endpoint down (its new panes start on the
//! direct path, roamgate_connections::agent_profiles::endpoint), one
//! answer marks it up again.

use std::collections::HashMap;
use std::time::Duration;

use roamgate_base::log::Logger;
use roamgate_channel::family::FamilyContext;
use roamgate_connections::agent_profiles::endpoint::{checks, keep_only, set_down};
use serde_json::json;

/// How often the endpoints are checked.
pub const CHECK_EVERY: Duration = Duration::from_secs(10);
/// How long a health check waits.
const HEALTH_TIMEOUT: Duration = Duration::from_secs(3);
/// Failed checks in a row before an endpoint is down.
pub const DOWN_AFTER: u32 = 2;

/// The client of the checks: a new connection each time, so an endpoint
/// replaced on its port (a new process taking it over) is seen at once,
/// not through a kept-alive connection to the old one.
pub fn health_client() -> Option<reqwest::Client> {
    reqwest::Client::builder()
        .timeout(HEALTH_TIMEOUT)
        .pool_max_idle_per_host(0)
        .build()
        .ok()
}

async fn answers(client: &reqwest::Client, url: &str) -> bool {
    client
        .get(url)
        .send()
        .await
        .is_ok_and(|answer| answer.status().is_success())
}

/// What a check makes of an endpoint: its failures in a row after it, and
/// whether it is down now.
pub fn judge(failures: u32, answered: bool) -> (u32, bool) {
    if answered {
        (0, false)
    } else {
        let failures = failures.saturating_add(1);
        (failures, failures >= DOWN_AFTER)
    }
}

/// The checker: its settings are the agent_profiles family's
/// (`profiles.host`).
pub fn spawn(cx: FamilyContext, logger: Logger) -> tokio::task::JoinHandle<()> {
    tokio::spawn(async move {
        let Some(client) = health_client() else {
            return;
        };
        let mut failures: HashMap<String, (u32, bool)> = HashMap::new();
        let mut ticks = cx.clock.interval(CHECK_EVERY);
        loop {
            ticks.tick().await;
            let Ok(settings) = cx.reverse("profiles.host", json!({"op": "settings"})).await else {
                continue;
            };
            let checks = checks(Some(&settings));
            let endpoints: Vec<String> = checks
                .iter()
                .map(|(endpoint, _)| endpoint.clone())
                .collect();
            keep_only(&endpoints);
            failures.retain(|endpoint, _| endpoints.contains(endpoint));
            for (endpoint, url) in checks {
                let answered = answers(&client, &url).await;
                let (was_failures, was_down) =
                    failures.get(&endpoint).copied().unwrap_or((0, false));
                let (now_failures, down) = judge(was_failures, answered);
                if down != was_down {
                    logger.info(
                        if down {
                            "profiles: an endpoint's health check fails; its panes start on the direct path"
                        } else {
                            "profiles: an endpoint answers its health check again"
                        },
                        json!({"endpoint": endpoint}).as_object(),
                    );
                }
                set_down(&endpoint, down);
                failures.insert(endpoint, (now_failures, down));
            }
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn two_failed_checks_in_a_row_make_an_endpoint_down_and_one_answer_up() {
        assert_eq!(judge(0, false), (1, false));
        assert_eq!(judge(1, false), (2, true));
        assert_eq!(judge(2, false), (3, true));
        assert_eq!(judge(3, true), (0, false));
    }
}
