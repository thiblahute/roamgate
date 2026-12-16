//! A harness's own model list: `maki models` (`provider/model` per line),
//! `agy models` (`id<TAB>name` per line, each id naming its effort),
//! Claude Code's aliases. Listed once in a while, kept a few minutes.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use roamgate_claude::driver::ClaudeCommand;
use serde_json::{Value, json};

use crate::kind::Harness;

/// A model a harness offers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HarnessModel {
    pub id: String,
    pub label: String,
}

/// Claude Code's models, as its `--model` takes them.
pub const CLAUDE_CODE_MODELS: [(&str, &str); 3] =
    [("opus", "Opus"), ("sonnet", "Sonnet"), ("haiku", "Haiku")];

/// How long a list is kept.
const KEPT: Duration = Duration::from_secs(10 * 60);
/// A failed listing is retried after this.
const FAILED_KEPT: Duration = Duration::from_secs(60);
/// How long a listing may take.
const LISTING: Duration = Duration::from_secs(45);

/// The models a listing command's output names.
pub fn parse_listing(harness: Harness, text: &str) -> Vec<HarnessModel> {
    text.lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .filter(|line| !line.starts_with("warning:") && !line.starts_with("Fetching "))
        .filter_map(|line| {
            let (id, label) = match line.split_once('\t') {
                Some((id, label)) => (id.trim(), label.trim()),
                None => (line, line),
            };
            let ok = !id.is_empty() && !id.contains(char::is_whitespace);
            ok.then(|| HarnessModel {
                id: id.to_owned(),
                label: if label.is_empty() { id } else { label }.to_owned(),
            })
        })
        .filter(|_| harness.acp())
        .collect()
}

/// Lists a harness's models with its command (its profile's program and
/// environment).
pub async fn list_models(
    harness: Harness,
    command: &ClaudeCommand,
) -> Result<Vec<HarnessModel>, String> {
    if !harness.acp() {
        return Ok(CLAUDE_CODE_MODELS
            .iter()
            .map(|(id, label)| HarnessModel {
                id: (*id).to_owned(),
                label: (*label).to_owned(),
            })
            .collect());
    }
    let mut process = tokio::process::Command::new(&command.program);
    process
        .arg("models")
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .kill_on_drop(true);
    for name in &command.unset {
        process.env_remove(name);
    }
    for (name, value) in &command.env {
        process.env(name, value);
    }
    let output = tokio::time::timeout(LISTING, process.output())
        .await
        .map_err(|_| format!("{} models took too long", command.program))?
        .map_err(|error| format!("{} cannot run: {error}", command.program))?;
    if !output.status.success() {
        let said = String::from_utf8_lossy(&output.stderr);
        let said = said
            .lines()
            .rev()
            .find(|l| !l.trim().is_empty())
            .unwrap_or("");
        return Err(format!(
            "{} models failed: {}",
            command.program,
            said.trim()
        ));
    }
    let models = parse_listing(harness, &String::from_utf8_lossy(&output.stdout));
    if models.is_empty() {
        return Err(format!("{} lists no models", harness.label()));
    }
    Ok(models)
}

/// The models as the settings list them.
pub fn models_json(models: &[HarnessModel]) -> Value {
    Value::Array(
        models
            .iter()
            .map(|m| json!({"id": m.id, "label": m.label}))
            .collect(),
    )
}

type Entry = (Instant, Result<Vec<HarnessModel>, String>);

/// Model lists kept a few minutes, by harness and command.
#[derive(Clone, Default)]
pub struct ModelCache(Arc<Mutex<HashMap<(Harness, String), Entry>>>);

impl ModelCache {
    /// The process's own.
    pub fn shared() -> Self {
        static CACHE: std::sync::OnceLock<ModelCache> = std::sync::OnceLock::new();
        CACHE.get_or_init(ModelCache::default).clone()
    }

    /// The kept list when fresh, else listed again.
    pub async fn models(
        &self,
        harness: Harness,
        command: &ClaudeCommand,
    ) -> Result<Vec<HarnessModel>, String> {
        let key = (harness, command.key());
        if let Some((at, kept)) = self.0.lock().unwrap().get(&key) {
            let fresh = if kept.is_ok() { KEPT } else { FAILED_KEPT };
            if at.elapsed() < fresh {
                return kept.clone();
            }
        }
        let listed = list_models(harness, command).await;
        self.0
            .lock()
            .unwrap()
            .insert(key, (Instant::now(), listed.clone()));
        listed
    }

    /// The kept list, fresh or not, without listing.
    pub fn kept(&self, harness: Harness, command: &ClaudeCommand) -> Option<Vec<HarnessModel>> {
        let key = (harness, command.key());
        self.0.lock().unwrap().get(&key)?.1.clone().ok()
    }

    /// Forgets every list (a refresh).
    pub fn clear(&self) {
        self.0.lock().unwrap().clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn listings_of_maki_and_agy_parse() {
        let maki = parse_listing(
            Harness::Maki,
            "warning: keymap mode\nproxy/claude-opus-5-5\nproxy/gpt-6.3-astra\n",
        );
        assert_eq!(
            maki.iter().map(|m| m.id.as_str()).collect::<Vec<_>>(),
            ["proxy/claude-opus-5-5", "proxy/gpt-6.3-astra"]
        );
        let agy = parse_listing(
            Harness::Agy,
            "Fetching available models...\ngemini-4-neon-high\tGemini 4 Neon (High)\n",
        );
        assert_eq!(
            agy,
            [HarnessModel {
                id: "gemini-4-neon-high".into(),
                label: "Gemini 4 Neon (High)".into()
            }]
        );
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn a_listing_runs_the_profiles_program_and_is_kept() {
        let dir = tempfile::tempdir().unwrap();
        let program = dir.path().join("fake-maki");
        let count = dir.path().join("count");
        std::fs::write(
            &program,
            format!(
                "#!/bin/sh\necho x >> {}\necho \"proxy/$MODEL_SUFFIX\"\n",
                count.display()
            ),
        )
        .unwrap();
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
        let mut command = ClaudeCommand::program(program.to_string_lossy());
        command.env.push(("MODEL_SUFFIX".into(), "m1".into()));
        let cache = ModelCache::default();
        for _ in 0..2 {
            let models = cache.models(Harness::Maki, &command).await.unwrap();
            assert_eq!(models[0].id, "proxy/m1");
        }
        assert_eq!(std::fs::read_to_string(&count).unwrap().lines().count(), 1);
    }
}
