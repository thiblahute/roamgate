//! Other GPU users the voice makes room for (voice.json `gpu_peers`): a
//! local model server that loads its weights only while it is used, such
//! as llama.cpp's server with `--sleep-idle-seconds`. While a peer is
//! awake, it holds the low-GPU profile on (low_gpu.rs) under its own name,
//! so the voice drops its GPU models once no call needs them; once the
//! peer sleeps again (or cannot be reached), it lets go and the full set
//! comes back. A call always wins: the profile only switches when the call
//! ends (VoiceLowGpu::apply).
//!
//! ```json
//! "gpu_peers": [{"name": "llm-brief", "url": "http://127.0.0.1:8080/props"}]
//! ```
//!
//! `url` answers JSON with `is_sleeping` (llama-server's `/props`, which
//! answers while asleep without waking it): `false` is awake, anything else
//! (true, missing, an error, no answer) is asleep.

use std::collections::HashMap;
use std::time::Duration;

use serde_json::{Map, Value};
use tokio::task::AbortHandle;

use crate::low_gpu::{HoldChange, VoiceLowGpu, is_holder_name};

/// How often each peer is asked.
pub const POLL_MS: u64 = 5_000;
/// How long a peer may take to answer.
const TIMEOUT_MS: u64 = 2_000;

/// One peer: the holder name it holds the profile under, and where it says
/// whether it sleeps.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Peer {
    pub name: String,
    pub url: String,
}

/// voice.json's `gpu_peers`, the entries with a valid holder name and an
/// http(s) url.
pub fn peers_of(config: &Map<String, Value>) -> Vec<Peer> {
    config
        .get("gpu_peers")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|entry| {
            let name = entry.get("name")?.as_str()?.trim();
            let url = entry.get("url")?.as_str()?.trim();
            (is_holder_name(name) && (url.starts_with("http://") || url.starts_with("https://")))
                .then(|| Peer {
                    name: name.into(),
                    url: url.into(),
                })
        })
        .collect()
}

/// Whether a peer's answer says it is awake: only an explicit
/// `"is_sleeping": false`.
pub fn awake_of(answer: Option<&Value>) -> bool {
    answer
        .and_then(|body| body.get("is_sleeping"))
        .and_then(Value::as_bool)
        == Some(false)
}

/// The last state seen of each peer; `seen` returns the hold change a new
/// reading calls for, if any.
#[derive(Debug, Default)]
pub struct Tracker {
    awake: HashMap<String, bool>,
}

impl Tracker {
    /// `held`: whether the profile file already has the peer as a holder
    /// (a peer seen for the first time asleep while still held, left over
    /// from before a restart, is let go).
    pub fn seen(&mut self, peer: &str, awake: bool, held: bool) -> Option<bool> {
        let before = self.awake.insert(peer.into(), awake);
        match before {
            Some(was) if was == awake => None,
            Some(_) => Some(awake),
            None if awake != held => Some(awake),
            None => None,
        }
    }

    /// A peer gone from voice.json: let go if it held.
    pub fn forget(&mut self, peer: &str) -> bool {
        self.awake.remove(peer) == Some(true)
    }

    pub fn known(&self) -> Vec<String> {
        self.awake.keys().cloned().collect()
    }
}

async fn ask(client: &reqwest::Client, url: &str) -> Option<Value> {
    let answer = client
        .get(url)
        .timeout(Duration::from_millis(TIMEOUT_MS))
        .send()
        .await
        .ok()?;
    if !answer.status().is_success() {
        return None;
    }
    let body = answer.bytes().await.ok()?;
    serde_json::from_slice::<Value>(&body).ok()
}

/// Stops the watch when dropped.
pub struct PeersWatch {
    task: AbortHandle,
}

impl Drop for PeersWatch {
    fn drop(&mut self) {
        self.task.abort();
    }
}

/// Asks every peer of voice.json every `interval_ms`, holding or letting go
/// of the low-GPU profile under its name as it wakes or sleeps.
pub fn watch(profile: &VoiceLowGpu, interval_ms: u64) -> PeersWatch {
    let profile = profile.clone();
    let task = tokio::spawn(async move {
        let client = reqwest::Client::new();
        let mut tracker = Tracker::default();
        let mut interval = tokio::time::interval(Duration::from_millis(interval_ms));
        interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        loop {
            interval.tick().await;
            let peers = profile
                .raw_config()
                .map(|raw| peers_of(&raw))
                .unwrap_or_default();
            for gone in tracker.known() {
                if !peers.iter().any(|peer| peer.name == gone) && tracker.forget(&gone) {
                    profile.let_go(&gone).await;
                }
            }
            for peer in &peers {
                let awake = awake_of(ask(&client, &peer.url).await.as_ref());
                let held = profile.holders().contains(&peer.name);
                match tracker.seen(&peer.name, awake, held) {
                    Some(true) => {
                        profile.note(&format!(
                            "[voice] {} is using the GPU: the voice drops its GPU models once no call needs them",
                            peer.name
                        ));
                        let _ = profile
                            .hold(&HoldChange {
                                on: true,
                                holder: Some(peer.name.clone()),
                                now: false,
                            })
                            .await;
                    }
                    Some(false) => {
                        profile.note(&format!(
                            "[voice] {} left the GPU: the voice takes its GPU models back",
                            peer.name
                        ));
                        profile.let_go(&peer.name).await;
                    }
                    None => {}
                }
            }
        }
    });
    PeersWatch {
        task: task.abort_handle(),
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn map(value: Value) -> Map<String, Value> {
        value.as_object().unwrap().clone()
    }

    #[test]
    fn peers_need_a_holder_name_and_an_http_url() {
        let config = map(json!({"gpu_peers": [
            {"name": "llm-brief", "url": "http://127.0.0.1:8080/props"},
            {"name": "bad name", "url": "http://x/props"},
            {"name": "file", "url": "file:///etc/passwd"},
            {"url": "http://y/props"},
        ]}));
        assert_eq!(
            peers_of(&config),
            vec![Peer {
                name: "llm-brief".into(),
                url: "http://127.0.0.1:8080/props".into()
            }]
        );
        assert!(peers_of(&map(json!({}))).is_empty());
    }

    #[test]
    fn only_an_explicit_is_sleeping_false_is_awake() {
        assert!(awake_of(Some(&json!({"is_sleeping": false}))));
        assert!(!awake_of(Some(&json!({"is_sleeping": true}))));
        assert!(!awake_of(Some(&json!({"model_path": "x"}))));
        assert!(!awake_of(None));
    }

    #[test]
    fn a_peer_holds_while_awake_and_lets_go_when_it_sleeps() {
        let mut tracker = Tracker::default();
        // First seen asleep, not held: nothing to do.
        assert_eq!(tracker.seen("llm-brief", false, false), None);
        assert_eq!(tracker.seen("llm-brief", true, false), Some(true));
        assert_eq!(tracker.seen("llm-brief", true, true), None);
        assert_eq!(tracker.seen("llm-brief", false, true), Some(false));
        assert_eq!(tracker.seen("llm-brief", false, false), None);
    }

    #[test]
    fn a_hold_left_from_before_a_restart_is_let_go_or_kept() {
        let mut tracker = Tracker::default();
        assert_eq!(tracker.seen("llm-brief", false, true), Some(false));
        let mut tracker = Tracker::default();
        assert_eq!(tracker.seen("llm-brief", true, true), None);
        let mut tracker = Tracker::default();
        assert_eq!(tracker.seen("llm-brief", true, false), Some(true));
    }

    #[test]
    fn a_peer_removed_from_voice_json_lets_go_only_if_it_held() {
        let mut tracker = Tracker::default();
        tracker.seen("a", true, false);
        tracker.seen("b", false, false);
        assert!(tracker.forget("a"));
        assert!(!tracker.forget("b"));
    }
}
