use plumage_client_app::{McpToolMark, PermissionPolicy, SessionLaunch};
use serde_json::{Value, json};

use crate::wire::{text, tool_kind};

#[derive(Debug, Clone)]
pub struct Gatekeeper {
    marks: Vec<McpToolMark>,
    always_allowed: Vec<String>,
    policy: PermissionPolicy,
}

impl Gatekeeper {
    pub fn new(launch: &SessionLaunch) -> Self {
        Self {
            marks: launch.harness.mcp_tools.clone(),
            always_allowed: launch
                .mcp_servers
                .iter()
                .filter(|server| server.always_allowed)
                .map(|server| server.name.clone())
                .collect(),
            policy: launch.permissions.clone(),
        }
    }

    #[cfg(test)]
    pub fn with_policy(policy: PermissionPolicy) -> Self {
        Self {
            marks: Vec::new(),
            always_allowed: Vec::new(),
            policy,
        }
    }

    pub fn answer(&self, call: &Value, options: &Value) -> Value {
        let allowed = self.is_always_allowed(call) || self.policy.allows(tool_kind(call));
        let wanted = if allowed {
            ["allow_once", "allow_always"]
        } else {
            ["reject_once", "reject_always"]
        };
        let option = wanted.into_iter().find_map(|kind| {
            options
                .as_array()?
                .iter()
                .find(|option| text(option, "kind") == Some(kind))
                .and_then(|option| text(option, "optionId"))
        });
        match option {
            Some(id) => json!({ "outcome": { "outcome": "selected", "optionId": id } }),
            None => cancelled(),
        }
    }

    fn is_always_allowed(&self, call: &Value) -> bool {
        self.marks.iter().any(|mark| {
            self.always_allowed
                .iter()
                .any(|server| belongs_to(mark, server, call))
        })
    }
}

pub fn cancelled() -> Value {
    json!({ "outcome": { "outcome": "cancelled" } })
}

fn belongs_to(mark: &McpToolMark, server: &str, call: &Value) -> bool {
    if !mark.is.contains("{server}") || server.is_empty() {
        return false;
    }
    let Some(found) = call.pointer(&mark.at).and_then(Value::as_str) else {
        return false;
    };
    let expected = mark.is.replace("{server}", server);
    match expected.split_once("{tool}") {
        None => found == expected,
        Some((before, after)) => found
            .strip_prefix(before)
            .and_then(|rest| rest.strip_suffix(after))
            .is_some_and(is_tool_name),
    }
}

fn is_tool_name(name: &str) -> bool {
    !name.is_empty()
        && name
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_' || byte == b'-')
}

#[cfg(test)]
mod tests {
    use plumage_client_app::{McpToolMark, PermissionPolicy};
    use serde_json::{Value, json};

    use super::Gatekeeper;
    use crate::definitions::shipped_definitions;

    fn gatekeeper(harness: &str) -> Gatekeeper {
        let definition = shipped_definitions()
            .unwrap()
            .into_iter()
            .find(|definition| definition.name == harness)
            .unwrap();
        Gatekeeper {
            marks: definition.mcp_tools,
            always_allowed: vec!["plumage".to_owned()],
            policy: PermissionPolicy::AllowOnly(Vec::new()),
        }
    }

    fn allows(gatekeeper: &Gatekeeper, call: &Value) -> bool {
        let options = json!([
            { "optionId": "yes", "kind": "allow_once" },
            { "optionId": "no", "kind": "reject_once" },
        ]);
        gatekeeper.answer(call, &options)["outcome"]["optionId"] == "yes"
    }

    #[test]
    fn recognises_plumage_tools_as_each_harness_names_them() {
        for (harness, call) in [
            (
                "claude",
                json!({ "name": "mcp__plumage__whoami", "title": "plumage: whoami", "kind": "other", "rawInput": {} }),
            ),
            (
                "codex",
                json!({ "title": "plumage: whoami", "kind": "execute", "rawInput": { "server": "plumage", "tool": "whoami", "arguments": {} } }),
            ),
            (
                "antigravity",
                json!({ "name": "mcp_plumage_whoami", "title": "Run mcp_plumage_whoami", "kind": "other" }),
            ),
            (
                "antigravity",
                json!({ "name": "mcp_plumage_8a5e5236_whoami", "title": "Run mcp_plumage_8a5e5236_whoami", "kind": "other" }),
            ),
        ] {
            assert!(allows(&gatekeeper(harness), &call), "{harness}: {call}");
        }
    }

    #[test]
    fn a_command_or_another_server_that_mentions_plumage_is_not_a_plumage_tool() {
        for (harness, call) in [
            (
                "claude",
                json!({ "name": "Bash", "title": "mcp__plumage__whoami", "kind": "execute", "rawInput": { "command": "mcp__plumage__whoami" } }),
            ),
            (
                "claude",
                json!({ "name": "mcp__other__mcp__plumage__whoami", "kind": "other" }),
            ),
            (
                "claude",
                json!({ "name": "mcp__plumage__", "kind": "other" }),
            ),
            (
                "claude",
                json!({ "title": "mcp__plumage__whoami", "kind": "other" }),
            ),
            (
                "codex",
                json!({ "name": "exec_command", "title": "plumage: whoami", "kind": "execute", "rawInput": { "command": "plumage: whoami" } }),
            ),
            (
                "codex",
                json!({ "title": "other: whoami", "kind": "execute", "rawInput": { "server": "other", "tool": "plumage", "arguments": { "server": "plumage" } } }),
            ),
            (
                "antigravity",
                json!({ "name": "run_command", "title": "Run mcp_plumage_whoami", "kind": "execute", "rawInput": { "CommandLine": "Run mcp_plumage_whoami" } }),
            ),
            (
                "antigravity",
                json!({ "name": "mcp_plumage_whoami; rm -rf /", "kind": "other" }),
            ),
        ] {
            assert!(!allows(&gatekeeper(harness), &call), "{harness}: {call}");
        }
    }

    #[test]
    fn a_mark_that_does_not_name_the_server_matches_nothing() {
        let careless = Gatekeeper {
            marks: vec![McpToolMark {
                at: "/name".to_owned(),
                is: "{tool}".to_owned(),
            }],
            ..gatekeeper("claude")
        };
        assert!(!allows(&careless, &json!({ "name": "Bash" })));
    }

    #[test]
    fn prefers_an_answer_that_is_not_remembered() {
        let everything = Gatekeeper {
            policy: PermissionPolicy::AllowAll,
            ..gatekeeper("claude")
        };
        let chosen = |options: Value| everything.answer(&json!({}), &options)["outcome"].clone();
        let always = json!({ "optionId": "always", "kind": "allow_always" });
        let once = json!({ "optionId": "once", "kind": "allow_once" });
        assert_eq!(
            chosen(json!([always, once])),
            json!({ "outcome": "selected", "optionId": "once" })
        );
        assert_eq!(
            chosen(json!([always])),
            json!({ "outcome": "selected", "optionId": "always" })
        );
        for nothing_to_choose in [json!([]), json!(null), json!([{ "kind": "allow_once" }])] {
            assert_eq!(chosen(nothing_to_choose), json!({ "outcome": "cancelled" }));
        }
    }
}
