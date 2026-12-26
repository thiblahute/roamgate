//! The settings a Claude profile's endpoint (`ANTHROPIC_BASE_URL`) offers
//! to show under that profile in Roamgate's Settings: `GET
//! <base>/roamgate/settings` answers a small schema, `{fields: [{key,
//! label, type, value, ...}]}`, and `PUT <base>/roamgate/settings` with
//! `{key: value}` changes them, answering the schema again. The home asks
//! (settings.profiles.endpoint_settings.*), never the browser; what the
//! endpoint answers is held to the limits below, and a field of a type
//! Roamgate does not know is left out. Cases: contract/vectors/
//! endpoint-settings.json.

use std::collections::BTreeMap;
use std::sync::Mutex;
use std::time::Duration;

use serde_json::{Map, Value, json};

use super::model_step::endpoint_of;
use super::shared::profile_agent;

/// How long a request to the endpoint waits.
pub const TIMEOUT: Duration = Duration::from_secs(3);
/// The largest answer read from the endpoint.
pub const MAX_BODY: usize = 64 * 1024;
/// The most fields an endpoint may offer.
pub const MAX_FIELDS: usize = 32;
/// The most choices a choice field may offer.
pub const MAX_CHOICES: usize = 32;
const MAX_KEY: usize = 64;
const MAX_LABEL: usize = 120;
const MAX_HELP: usize = 400;
const MAX_UNIT: usize = 24;
const MAX_CHOICE: usize = 120;
const MAX_ERROR: usize = 300;

/// Where the endpoint of `base` serves its settings.
pub fn settings_url(base: &str) -> String {
    format!("{}/roamgate/settings", base.trim().trim_end_matches('/'))
}

fn text<'a>(
    field: &'a Map<String, Value>,
    key: &str,
    max: usize,
) -> Result<Option<&'a str>, String> {
    match field.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(text)) if text.chars().count() <= max => Ok(Some(text.as_str())),
        Some(Value::String(_)) => Err(format!("{key} is longer than {max} characters")),
        Some(_) => Err(format!("{key} is not a string")),
    }
}

fn number(field: &Map<String, Value>, key: &str) -> Result<Option<f64>, String> {
    match field.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Number(number)) => number
            .as_f64()
            .filter(|number| number.is_finite())
            .map(Some)
            .ok_or_else(|| format!("{key} is not a finite number")),
        Some(_) => Err(format!("{key} is not a number")),
    }
}

fn valid_key(key: &str) -> bool {
    !key.is_empty()
        && key.len() <= MAX_KEY
        && key
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'.' | b'-'))
}

/// One field of the schema as Roamgate draws it, or None for a type it
/// does not know.
fn parse_field(raw: &Value) -> Result<Option<Value>, String> {
    let field = raw.as_object().ok_or("a field is not an object")?;
    let key = field
        .get("key")
        .and_then(Value::as_str)
        .filter(|key| valid_key(key))
        .ok_or("a field's key is missing or not [A-Za-z0-9_.-]{1,64}")?;
    let fail = |error: String| format!("{key}: {error}");
    let label = text(field, "label", MAX_LABEL)
        .map_err(fail)?
        .filter(|label| !label.trim().is_empty())
        .ok_or_else(|| fail("label is missing".into()))?;
    let help = text(field, "help", MAX_HELP).map_err(fail)?;
    let kind = field
        .get("type")
        .and_then(Value::as_str)
        .ok_or_else(|| fail("type is missing".into()))?;
    let mut out = Map::new();
    out.insert("key".into(), json!(key));
    out.insert("label".into(), json!(label));
    out.insert("type".into(), json!(kind));
    if let Some(help) = help {
        out.insert("help".into(), json!(help));
    }
    match kind {
        "bool" => {
            let value = field
                .get("value")
                .and_then(Value::as_bool)
                .ok_or_else(|| fail("value is not a boolean".into()))?;
            out.insert("value".into(), json!(value));
        }
        "number" => {
            number(field, "value")
                .map_err(fail)?
                .ok_or_else(|| fail("value is missing".into()))?;
            let min = number(field, "min").map_err(fail)?;
            let max = number(field, "max").map_err(fail)?;
            if let (Some(min), Some(max)) = (min, max)
                && min > max
            {
                return Err(fail("min is above max".into()));
            }
            if let Some(unit) = text(field, "unit", MAX_UNIT).map_err(fail)? {
                out.insert("unit".into(), json!(unit));
            }
            // As the endpoint wrote them: 30 stays 30, not 30.0.
            for key in ["value", "min", "max"] {
                if field.get(key).is_some_and(Value::is_number) {
                    out.insert(key.into(), field[key].clone());
                }
            }
        }
        "choice" => {
            let raw = field
                .get("choices")
                .and_then(Value::as_array)
                .filter(|choices| !choices.is_empty() && choices.len() <= MAX_CHOICES)
                .ok_or_else(|| fail(format!("choices is not a list of 1 to {MAX_CHOICES}")))?;
            let mut choices = Vec::new();
            for choice in raw {
                let (value, label) = match choice {
                    Value::String(value) => (value.as_str(), value.as_str()),
                    Value::Object(choice) => {
                        let value = text(choice, "value", MAX_CHOICE)
                            .map_err(fail)?
                            .ok_or_else(|| fail("a choice has no value".into()))?;
                        let label = text(choice, "label", MAX_CHOICE)
                            .map_err(fail)?
                            .unwrap_or(value);
                        (value, label)
                    }
                    _ => return Err(fail("a choice is not a string or {value, label}".into())),
                };
                if value.is_empty() || value.chars().count() > MAX_CHOICE {
                    return Err(fail("a choice's value is empty or too long".into()));
                }
                if choices.iter().any(|seen: &Value| seen["value"] == value) {
                    return Err(fail(format!("the choice {value} is offered twice")));
                }
                choices.push(json!({"value": value, "label": label}));
            }
            let value = field
                .get("value")
                .and_then(Value::as_str)
                .filter(|value| choices.iter().any(|choice| choice["value"] == *value))
                .ok_or_else(|| fail("value is not one of its choices".into()))?;
            out.insert("value".into(), json!(value));
            out.insert("choices".into(), Value::Array(choices));
        }
        _ => return Ok(None),
    }
    Ok(Some(Value::Object(out)))
}

/// The fields of an endpoint's answer, held to the schema's limits: the
/// whole answer is refused when one field of a known type is wrong.
pub fn parse_schema(answer: &Value) -> Result<Vec<Value>, String> {
    let raw = answer
        .get("fields")
        .and_then(Value::as_array)
        .ok_or("the answer has no fields list")?;
    if raw.len() > MAX_FIELDS {
        return Err(format!("more than {MAX_FIELDS} fields"));
    }
    let mut fields: Vec<Value> = Vec::new();
    for raw in raw {
        let Some(field) = parse_field(raw)? else {
            continue;
        };
        if fields.iter().any(|seen| seen["key"] == field["key"]) {
            return Err(format!(
                "the key {} is offered twice",
                field["key"].as_str().unwrap_or("")
            ));
        }
        fields.push(field);
    }
    Ok(fields)
}

/// A change the browser asks for, held to the fields the endpoint
/// offered: known keys, values of their type, numbers within their range,
/// choices among theirs.
pub fn check_values(fields: &[Value], values: &Value) -> Result<Map<String, Value>, String> {
    let values = values
        .as_object()
        .filter(|values| !values.is_empty())
        .ok_or("values must name at least one field")?;
    let mut out = Map::new();
    for (key, value) in values {
        let field = fields
            .iter()
            .find(|field| field["key"] == *key)
            .ok_or_else(|| format!("The endpoint offers no setting {key}"))?;
        let label = field["label"].as_str().unwrap_or(key);
        let ok = match field["type"].as_str() {
            Some("bool") => value.is_boolean(),
            Some("number") => value.as_f64().is_some_and(|number| {
                number.is_finite()
                    && field["min"].as_f64().is_none_or(|min| number >= min)
                    && field["max"].as_f64().is_none_or(|max| number <= max)
            }),
            Some("choice") => field["choices"]
                .as_array()
                .is_some_and(|choices| choices.iter().any(|choice| choice["value"] == *value)),
            _ => false,
        };
        if !ok {
            return Err(match field["type"].as_str() {
                Some("number") => {
                    let range = match (field["min"].as_f64(), field["max"].as_f64()) {
                        (Some(min), Some(max)) => format!(" from {min} to {max}"),
                        (Some(min), None) => format!(" of at least {min}"),
                        (None, Some(max)) => format!(" of at most {max}"),
                        (None, None) => String::new(),
                    };
                    format!("{label} must be a number{range}")
                }
                Some("bool") => format!("{label} must be on or off"),
                _ => format!("{label} must be one of its choices"),
            });
        }
        out.insert(key.clone(), value.clone());
    }
    Ok(out)
}

/// The fields each endpoint last answered: an endpoint here answered
/// before, so its silence now is said ("unreachable"), not hidden.
static SEEN: Mutex<BTreeMap<String, Vec<Value>>> = Mutex::new(BTreeMap::new());

fn seen() -> std::sync::MutexGuard<'static, BTreeMap<String, Vec<Value>>> {
    SEEN.lock().unwrap_or_else(|error| error.into_inner())
}

/// What an endpoint said, as the browser reads it.
#[derive(Debug, Clone, PartialEq)]
pub enum Answer {
    /// Its fields.
    Fields(Vec<Value>),
    /// No such route (or a refusal of the read): nothing to draw.
    None,
    /// No answer, or one that is not a schema.
    Unreachable(String),
}

/// A request's answer: its status and body (at most [`MAX_BODY`]).
async fn exchange(request: reqwest::RequestBuilder) -> Result<(u16, Value), String> {
    let mut response = request.send().await.map_err(|error| error.to_string())?;
    let status = response.status().as_u16();
    if response
        .content_length()
        .is_some_and(|length| length > MAX_BODY as u64)
    {
        return Err(format!("the answer is larger than {MAX_BODY} bytes"));
    }
    let mut body = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(|error| error.to_string())? {
        if body.len() + chunk.len() > MAX_BODY {
            return Err(format!("the answer is larger than {MAX_BODY} bytes"));
        }
        body.extend_from_slice(&chunk);
    }
    let value = if body.is_empty() {
        Value::Null
    } else {
        serde_json::from_slice(&body).unwrap_or(Value::Null)
    };
    Ok((status, value))
}

/// The fields an answer carries, or why it carries none.
fn answer_of(result: Result<(u16, Value), String>) -> Answer {
    match result {
        Err(error) => Answer::Unreachable(error),
        Ok((status, _)) if !(200..300).contains(&status) => Answer::None,
        Ok((_, body)) => match parse_schema(&body) {
            Ok(fields) => Answer::Fields(fields),
            Err(error) => Answer::Unreachable(format!("not a settings schema: {error}")),
        },
    }
}

/// The endpoint's settings now: asked once, remembered for the next
/// change and for saying it went silent.
pub async fn read(client: &reqwest::Client, endpoint: &str) -> Answer {
    let answer = answer_of(exchange(client.get(settings_url(endpoint))).await);
    let mut seen = seen();
    match &answer {
        Answer::Fields(fields) => {
            seen.insert(endpoint.to_owned(), fields.clone());
        }
        Answer::None => {
            seen.remove(endpoint);
        }
        Answer::Unreachable(_) => {}
    }
    answer
}

/// The profile named `name` whose endpoint may offer settings: a Claude
/// profile with an `ANTHROPIC_BASE_URL`.
pub fn endpoint_for(settings: Option<&Value>, name: &str) -> Option<String> {
    let profiles = super::store::profiles_of(settings);
    let list = super::store::profiles_list(&profiles);
    let profile = super::shared::profile_named(&list, Some(name))?;
    if profile_agent(&profile) != "claude" {
        return None;
    }
    endpoint_of(&profile).map(str::to_owned)
}

/// The reply of settings.profiles.endpoint_settings.get: `state` (`ok`
/// with its `fields`, `none`: nothing to draw, `unreachable`: it answered
/// before and does not now).
pub fn reply(endpoint: &str, answer: &Answer) -> Value {
    match answer {
        Answer::Fields(fields) => json!({"state": "ok", "fields": fields}),
        Answer::Unreachable(_) if seen().contains_key(endpoint) => json!({"state": "unreachable"}),
        _ => json!({"state": "none"}),
    }
}

/// settings.profiles.endpoint_settings.get for the endpoint of a profile.
pub async fn get(client: &reqwest::Client, endpoint: &str) -> Value {
    let answer = read(client, endpoint).await;
    reply(endpoint, &answer)
}

fn refusal(body: &Value, status: u16) -> String {
    let said = body
        .get("error")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|error| !error.is_empty())
        .map(|error| error.chars().take(MAX_ERROR).collect::<String>());
    said.unwrap_or_else(|| format!("The endpoint refused the change (HTTP {status})"))
}

/// settings.profiles.endpoint_settings.update: the change checked against
/// the fields the endpoint last offered (asked again when it never
/// answered), sent, and the fields it answers; `error` when it refused.
pub async fn update(
    client: &reqwest::Client,
    endpoint: &str,
    values: &Value,
) -> Result<Value, String> {
    let known = seen().get(endpoint).cloned();
    let fields = match known {
        Some(fields) => fields,
        None => match read(client, endpoint).await {
            Answer::Fields(fields) => fields,
            answer => return Ok(reply(endpoint, &answer)),
        },
    };
    let values = check_values(&fields, values)?;
    let sent = exchange(
        client
            .put(settings_url(endpoint))
            .header("content-type", "application/json")
            .body(Value::Object(values).to_string()),
    )
    .await;
    match sent {
        Err(_) => Ok(json!({"state": "unreachable", "error": "The endpoint did not answer"})),
        Ok((status, body)) if !(200..300).contains(&status) => {
            let error = refusal(&body, status);
            let mut reply = get(client, endpoint).await;
            reply["error"] = json!(error);
            Ok(reply)
        }
        Ok((_, body)) => match parse_schema(&body) {
            Ok(fields) => {
                seen().insert(endpoint.to_owned(), fields.clone());
                Ok(json!({"state": "ok", "fields": fields}))
            }
            // Changed, but its answer is no schema: what it says now.
            Err(_) => Ok(get(client, endpoint).await),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `contract/vectors/endpoint-settings.json`.
    #[test]
    fn the_endpoint_settings_vectors() {
        let path = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../contract/vectors/endpoint-settings.json"
        );
        let doc: Value = serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
        for case in doc["schemas"].as_array().unwrap() {
            let name = case["name"].as_str().unwrap();
            let got = match parse_schema(&case["answer"]) {
                Ok(fields) => json!({"fields": fields}),
                Err(error) => json!({"error": error}),
            };
            assert_eq!(got, case["result"], "{name}");
        }
        for case in doc["changes"].as_array().unwrap() {
            let name = case["name"].as_str().unwrap();
            let fields = parse_schema(&case["schema"]).unwrap();
            let got = match check_values(&fields, &case["values"]) {
                Ok(values) => json!({"values": values}),
                Err(error) => json!({"error": error}),
            };
            assert_eq!(got, case["result"], "{name}");
        }
    }

    #[test]
    fn a_settings_url_is_under_the_base() {
        assert_eq!(
            settings_url(" http://127.0.0.1:1/ "),
            "http://127.0.0.1:1/roamgate/settings"
        );
        assert_eq!(
            settings_url("https://gw/v1"),
            "https://gw/v1/roamgate/settings"
        );
    }

    #[test]
    fn only_a_claude_profile_with_an_endpoint_offers_settings() {
        let settings = json!({"profiles": {"list": [
            {"name": "Gw", "agent": "claude", "env": {"ANTHROPIC_BASE_URL": "http://127.0.0.1:5"}},
            {"name": "Cx", "agent": "codex", "env": {"ANTHROPIC_BASE_URL": "http://127.0.0.1:6"}},
            {"name": "Work", "agent": "claude"},
        ]}});
        assert_eq!(
            endpoint_for(Some(&settings), "gw").as_deref(),
            Some("http://127.0.0.1:5")
        );
        assert_eq!(endpoint_for(Some(&settings), "Cx"), None);
        assert_eq!(endpoint_for(Some(&settings), "Work"), None);
        assert_eq!(endpoint_for(Some(&settings), "Nope"), None);
    }

    #[test]
    fn an_endpoint_that_answered_before_is_said_unreachable() {
        let endpoint = "http://127.0.0.1:7";
        let silent = Answer::Unreachable("refused".into());
        assert_eq!(reply(endpoint, &silent), json!({"state": "none"}));
        seen().insert(endpoint.into(), Vec::new());
        assert_eq!(reply(endpoint, &silent), json!({"state": "unreachable"}));
        assert_eq!(reply(endpoint, &Answer::None), json!({"state": "none"}));
        assert_eq!(answer_of(Ok((404, Value::Null))), Answer::None);
        assert!(matches!(
            answer_of(Ok((200, json!([])))),
            Answer::Unreachable(_)
        ));
    }
}
