use std::collections::BTreeMap;

use plumage_client_app::{
    EnvVar, HarnessDefinition, InstructionChannel, KeyringEntry, KeyringLogin, McpToolMark,
};
use serde::Deserialize;

const SHIPPED: &str = include_str!("../harnesses.toml");

#[derive(Debug, thiserror::Error)]
#[error("the harness definitions are not valid")]
pub struct BadDefinitions(#[source] toml::de::Error);

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct File {
    harness: Vec<Definition>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Definition {
    name: String,
    command: String,
    #[serde(default)]
    args: Vec<String>,
    instructions: Channel,
    mode: Option<String>,
    mcp_tools: Vec<Mark>,
    tested: bool,
    bundle: Option<String>,
    install: String,
    login: String,
    #[serde(default)]
    own_files: Vec<String>,
    #[serde(default)]
    login_files: Vec<String>,
    #[serde(default)]
    login_env: Vec<String>,
    login_keyring: Option<KeyringFile>,
    #[serde(default)]
    build_env: BTreeMap<String, String>,
    #[serde(default)]
    env: BTreeMap<String, String>,
}

#[derive(Deserialize)]
#[serde(tag = "channel", rename_all = "kebab-case", deny_unknown_fields)]
enum Channel {
    SystemPrompt,
    MetaExtension { vendor: String },
    FirstPrompt,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct KeyringFile {
    service: String,
    username: String,
    file: String,
    file_switch: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Mark {
    at: String,
    is: String,
}

impl From<Definition> for HarnessDefinition {
    fn from(definition: Definition) -> Self {
        Self {
            name: definition.name,
            command: definition.command,
            args: definition.args,
            instructions: match definition.instructions {
                Channel::SystemPrompt => InstructionChannel::SystemPrompt,
                Channel::MetaExtension { vendor } => InstructionChannel::MetaExtension { vendor },
                Channel::FirstPrompt => InstructionChannel::FirstPrompt,
            },
            mode: definition.mode,
            mcp_tools: definition
                .mcp_tools
                .into_iter()
                .map(|mark| McpToolMark {
                    at: mark.at,
                    is: mark.is,
                })
                .collect(),
            tested: definition.tested,
            bundle: definition.bundle,
            install: definition.install,
            login: definition.login,
            own_files: definition.own_files,
            login_files: definition.login_files,
            login_env: definition.login_env,
            login_keyring: definition.login_keyring.map(|login| KeyringLogin {
                entry: KeyringEntry {
                    service: login.service,
                    username: login.username,
                },
                file: login.file,
                file_switch: login.file_switch,
            }),
            build_env: variables(definition.build_env),
            env: variables(definition.env),
        }
    }
}

fn variables(given: BTreeMap<String, String>) -> Vec<EnvVar> {
    let given = given.into_iter();
    given.map(|(name, value)| EnvVar { name, value }).collect()
}

pub fn shipped_definitions() -> Result<Vec<HarnessDefinition>, BadDefinitions> {
    parse_definitions(SHIPPED)
}

pub fn parse_definitions(source: &str) -> Result<Vec<HarnessDefinition>, BadDefinitions> {
    let file: File = toml::from_str(source).map_err(BadDefinitions)?;
    Ok(file.harness.into_iter().map(Into::into).collect())
}

#[cfg(test)]
mod tests {
    use super::{parse_definitions, shipped_definitions};

    #[test]
    fn ships_the_four_harnesses_and_says_which_is_untested() {
        let shipped: Vec<(String, bool)> = shipped_definitions()
            .unwrap()
            .into_iter()
            .map(|harness| (harness.name, harness.tested))
            .collect();
        assert_eq!(
            shipped,
            [
                ("claude".to_owned(), true),
                ("codex".to_owned(), true),
                ("opencode".to_owned(), false),
                ("antigravity".to_owned(), true),
            ]
        );
    }

    #[test]
    fn rejects_a_misspelt_definition() {
        assert!(parse_definitions("[[harness]]\nnmae = \"claude\"").is_err());
    }
}
