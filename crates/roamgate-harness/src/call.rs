//! A tool call of a harness, in one vocabulary for every policy: Claude
//! Code's (`Bash {command}`, `Edit {file_path}`, `mcp__<server>__<tool>`),
//! whatever the harness calls it. maki's `bash` and AGY's `run_command`
//! both reach a policy as `Bash`, so Ranger's and the companion's rules
//! are written once.

use serde_json::{Map, Value, json};

/// One call: what the policy reads, and what the harness said.
#[derive(Debug, Clone, PartialEq)]
pub struct HarnessCall {
    /// The harness's id of the call, when it gave one.
    pub id: Option<String>,
    /// In Claude Code's vocabulary (`Bash`, `Read`, `Edit`, `Write`,
    /// `WebFetch`, `WebSearch`, `Task`, `TodoWrite`, `mcp__s__t`), else the
    /// harness's own name.
    pub tool: String,
    /// Its input as Claude Code's tool takes it (`command`, `file_path`,
    /// `url`), or the harness's own when it is none of those.
    pub input: Value,
    /// The harness's own name of the tool.
    pub harness_tool: String,
    /// ACP's kind of the call (`execute`, `edit`, `read`...).
    pub kind: Option<String>,
}

/// Tools that run other tools, each of which the harness checks itself
/// (maki's `batch`, its `code_execution` sandbox): never a call of their
/// own to a policy.
pub const CONTAINER_TOOLS: [&str; 2] = ["batch", "code_execution"];

fn text<'a>(input: &'a Value, keys: &[&str]) -> Option<&'a str> {
    keys.iter()
        .find_map(|key| input.get(*key).and_then(Value::as_str))
        .map(str::trim)
        .filter(|text| !text.is_empty())
}

const PATH_KEYS: [&str; 8] = [
    "file_path",
    "path",
    "filePath",
    "TargetFile",
    "AbsolutePath",
    "target_file",
    "notebook_path",
    "File",
];
const COMMAND_KEYS: [&str; 3] = ["command", "CommandLine", "cmd"];
const URL_KEYS: [&str; 3] = ["url", "Url", "URL"];

/// What a tool's name says it is, by its name in either harness.
fn by_name(name: &str) -> Option<&'static str> {
    Some(match name {
        "bash" | "run_command" | "shell" | "execute_command" => "Bash",
        "read" | "view_file" | "view_image" | "view_file_outline" | "view_code_item"
        | "read_file" => "Read",
        "write" | "write_to_file" | "write_file" | "create_file" => "Write",
        "edit"
        | "multiedit"
        | "edit_lines"
        | "replace_file_content"
        | "multi_replace_file_content"
        | "edit_file" => "Edit",
        "grep" | "grep_search" | "codebase_search" => "Grep",
        "glob" | "find_by_name" => "Glob",
        "list" | "list_dir" | "index" => "LS",
        "webfetch" | "read_url_content" | "fetch" => "WebFetch",
        "websearch" | "search_web" | "web_search" => "WebSearch",
        "task" | "task_message" | "invoke_subagent" => "Task",
        "task_stop" => "TaskStop",
        "todo_write" | "todo" | "update_plan" => "TodoWrite",
        // Loads MCP tools' schemas (Claude Code's ToolSearch).
        "tool_search" | "toolsearch" => "ToolSearch",
        _ => return None,
    })
}

/// What ACP's kind says a call is when its name says nothing.
fn by_kind(kind: &str) -> Option<&'static str> {
    Some(match kind {
        "execute" => "Bash",
        "read" | "search" => "Read",
        "edit" => "Edit",
        "fetch" => "WebFetch",
        "think" | "switch_mode" => "TodoWrite",
        _ => return None,
    })
}

/// `mcp__<server>__<tool>` when `name` is a tool of one of `servers` as a
/// harness names it (`mcp__ranger__x`, `ranger__x`, `ranger_x`,
/// `ranger/x`, `ranger:x`, `mcp_ranger_x`, `ranger.x`).
fn mcp_name(name: &str, servers: &[&str]) -> Option<String> {
    for server in servers {
        // maki names a server as its `mcp.toml` does: `roamgate_work` is
        // its `roamgate-work`.
        let spellings = [
            server.to_string(),
            server.replace(|c: char| !c.is_ascii_alphanumeric(), "-"),
        ];
        let prefixes = spellings.iter().flat_map(|spelling| {
            [
                format!("mcp__{spelling}__"),
                format!("{spelling}__"),
                format!("mcp_{spelling}_"),
                format!("{spelling}/"),
                format!("{spelling}:"),
                format!("{spelling}."),
                format!("{spelling}_"),
            ]
        });
        for prefix in prefixes {
            if let Some(tool) = name.strip_prefix(prefix.as_str()) {
                let tool = tool.trim();
                if !tool.is_empty() {
                    return Some(format!("mcp__{server}__{tool}"));
                }
            }
        }
    }
    if let Some(rest) = name.strip_prefix("mcp__")
        && rest.contains("__")
    {
        return Some(name.to_owned());
    }
    None
}

/// A call as a policy reads it: `name` the harness's tool name (its
/// first `tool_call` title for maki, its `name` for AGY), `kind` ACP's,
/// `raw` its raw input, `locations` the paths it said, `servers` the MCP
/// servers Roamgate gave it.
pub fn acp_call(
    id: Option<&str>,
    name: &str,
    kind: Option<&str>,
    raw: &Value,
    locations: &[String],
    servers: &[&str],
) -> HarnessCall {
    let name = name.trim();
    let raw = if raw.is_object() {
        raw.clone()
    } else {
        Value::Object(Map::new())
    };
    let call = |tool: String, input: Value| HarnessCall {
        id: id.map(str::to_owned),
        tool,
        input,
        harness_tool: name.to_owned(),
        kind: kind.map(str::to_owned),
    };
    if let Some(tool) = mcp_name(name, servers) {
        return call(tool, raw);
    }
    let path = text(&raw, &PATH_KEYS)
        .map(str::to_owned)
        .or_else(|| locations.first().cloned());
    let tool = by_name(name).or_else(|| match kind {
        Some("delete" | "move") => Some("Bash"),
        Some(kind) => by_kind(kind),
        None => None,
    });
    let Some(tool) = tool else {
        return call(name.to_owned(), raw);
    };
    let input = match tool {
        "Bash" => {
            let command = match (text(&raw, &COMMAND_KEYS), kind) {
                (Some(command), _) => command.to_owned(),
                // A deletion or a move said as a path: the command it is.
                (None, Some("delete")) => {
                    format!("rm -- {}", shell_word(path.as_deref().unwrap_or("")))
                }
                (None, Some("move")) => {
                    let from = path.clone().unwrap_or_default();
                    let to = text(&raw, &["destination", "new_path", "to", "Destination"])
                        .map(str::to_owned)
                        .or_else(|| locations.get(1).cloned())
                        .unwrap_or_default();
                    format!("mv -- {} {}", shell_word(&from), shell_word(&to))
                }
                _ => String::new(),
            };
            json!({"command": command})
        }
        "Read" | "Edit" | "Write" => match &path {
            Some(path) => json!({"file_path": path}),
            None => json!({}),
        },
        "WebFetch" => json!({"url": text(&raw, &URL_KEYS).unwrap_or("")}),
        _ => raw,
    };
    call(tool.to_owned(), input)
}

/// A word quoted for a shell when it needs it.
fn shell_word(word: &str) -> String {
    if !word.is_empty()
        && word
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "@%+=:,./-_~".contains(c))
    {
        word.to_owned()
    } else {
        format!("'{}'", word.replace('\'', "'\\''"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn makis_and_agys_commands_are_both_bash() {
        let maki = acp_call(
            Some("c1"),
            "bash",
            Some("execute"),
            &json!({"command": "uname -a > /tmp/x", "description": "d"}),
            &[],
            &[],
        );
        assert_eq!(maki.tool, "Bash");
        assert_eq!(maki.input, json!({"command": "uname -a > /tmp/x"}));
        let agy = acp_call(
            None,
            "run_command",
            Some("execute"),
            &json!({"CommandLine": "git push", "WaitMsBeforeAsync": 5000}),
            &[],
            &[],
        );
        assert_eq!(
            (agy.tool.as_str(), agy.input),
            ("Bash", json!({"command": "git push"}))
        );
    }

    #[test]
    fn edits_name_their_file_from_the_input_or_the_locations() {
        let write = acp_call(
            None,
            "write",
            Some("edit"),
            &json!({"path": "/h/n.txt", "content": "hi"}),
            &[],
            &[],
        );
        assert_eq!(
            (write.tool.as_str(), write.input),
            ("Write", json!({"file_path": "/h/n.txt"}))
        );
        let edit = acp_call(
            None,
            "replace_file_content",
            Some("edit"),
            &json!({}),
            &["/etc/x".into()],
            &[],
        );
        assert_eq!(
            (edit.tool.as_str(), edit.input),
            ("Edit", json!({"file_path": "/etc/x"}))
        );
        let delete = acp_call(
            None,
            "remove",
            Some("delete"),
            &json!({}),
            &["/a b".into()],
            &[],
        );
        assert_eq!(delete.input, json!({"command": "rm -- '/a b'"}));
    }

    #[test]
    fn mcp_tools_take_claude_codes_names() {
        for name in [
            "mcp__ranger__workspace_list",
            "ranger__workspace_list",
            "ranger_workspace_list",
            "ranger/workspace_list",
        ] {
            let call = acp_call(
                None,
                name,
                Some("other"),
                &json!({"a": 1}),
                &[],
                &["ranger"],
            );
            assert_eq!(call.tool, "mcp__ranger__workspace_list", "{name}");
            assert_eq!(call.input, json!({"a": 1}));
        }
        assert_eq!(
            acp_call(None, "frobnicate", None, &json!({}), &[], &["ranger"]).tool,
            "frobnicate"
        );
        let work = acp_call(
            None,
            "roamgate-work__life_add",
            None,
            &json!({}),
            &[],
            &["roamgate_work"],
        );
        assert_eq!(work.tool, "mcp__roamgate_work__life_add");
    }
}
