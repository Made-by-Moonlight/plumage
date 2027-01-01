use plumage_client_app::{Allowance, CiState, PullLook, PullLooks, PullState, RepoLookup};
use plumage_kernel::{BranchName, CommitId, UnixMillis};
use serde::Deserialize;
use serde_json::Value;

use crate::fault::GithubFault;
use crate::remote::Repository;

pub const GRAPHQL: &str = "graphql";

const PULLS_PER_BRANCH: u32 = 20;

const OPEN_ONES: u32 = 100;

const PULL_FIELDS: &str = "nodes { state headRefOid mergeable headRepositoryOwner { login } \
                           commits(last: 1) { nodes { commit { statusCheckRollup { state } } } } }";

pub struct HostLook<'a> {
    pub host: String,
    repos: Vec<(Repository, &'a RepoLookup)>,
}

impl<'a> HostLook<'a> {
    pub fn by_host(lookups: &'a [RepoLookup]) -> Result<Vec<Self>, GithubFault> {
        let mut hosts: Vec<Self> = Vec::new();
        for lookup in lookups {
            let parsed = Repository::parse(&lookup.repo.remote)?;
            match hosts.iter_mut().find(|one| one.host == parsed.host) {
                Some(host) => host.repos.push((parsed, lookup)),
                None => hosts.push(Self {
                    host: parsed.host.clone(),
                    repos: vec![(parsed, lookup)],
                }),
            }
        }
        Ok(hosts)
    }

    pub fn query(&self) -> String {
        let mut parts = vec!["query { rateLimit { limit remaining resetAt }".to_owned()];
        for (at, (repo, lookup)) in self.repos.iter().enumerate() {
            parts.push(format!(
                " r{at}: repository(owner: {}, name: {}) {{",
                quoted(&repo.owner),
                quoted(&repo.name)
            ));
            for (which, branch) in lookup.branches.iter().enumerate() {
                parts.push(format!(
                    " b{which}: pullRequests(headRefName: {}, first: {PULLS_PER_BRANCH}, \
                     orderBy: {{field: CREATED_AT, direction: DESC}}) {{ {PULL_FIELDS} }}",
                    quoted(branch.as_str())
                ));
            }
            if lookup.open_ones {
                parts.push(format!(
                    " open: pullRequests(states: OPEN, first: {OPEN_ONES}, \
                     orderBy: {{field: UPDATED_AT, direction: DESC}}) {{ nodes {{ headRefName }} }}"
                ));
            }
            parts.push(" }".to_owned());
        }
        parts.push(" }".to_owned());
        parts.concat()
    }

    pub fn read(&self, answer: &[u8], found: &mut PullLooks) -> Result<(), GithubFault> {
        let bad = |source| GithubFault::BadJson {
            endpoint: GRAPHQL.to_owned(),
            source,
        };
        let answer: Answer = serde_json::from_slice(answer).map_err(bad)?;
        let data = answer.data.unwrap_or(Value::Null);
        if let Some(limit) = data.get("rateLimit").filter(|limit| !limit.is_null()) {
            let limit: RateLimit = serde_json::from_value(limit.clone()).map_err(bad)?;
            found.allowance = Some(limit.allowance()?);
        }
        for (at, (repo, lookup)) in self.repos.iter().enumerate() {
            let pulls = data.get(format!("r{at}")).unwrap_or(&Value::Null);
            for (which, branch) in lookup.branches.iter().enumerate() {
                let nodes = nodes_of(pulls.get(format!("b{which}")));
                let own: Vec<PullNode> = nodes
                    .into_iter()
                    .map(serde_json::from_value::<PullNode>)
                    .collect::<Result<Vec<_>, _>>()
                    .map_err(bad)?
                    .into_iter()
                    .filter(|node| node.is_from(&repo.owner))
                    .collect();
                found
                    .looks
                    .insert((lookup.repo.name.clone(), branch.clone()), look_of(&own)?);
            }
            if lookup.open_ones {
                let open: Vec<BranchName> = nodes_of(pulls.get("open"))
                    .iter()
                    .filter_map(|node| node.get("headRefName").and_then(Value::as_str))
                    .flat_map(BranchName::parse)
                    .collect();
                found.open.insert(lookup.repo.name.clone(), open);
            }
        }
        Ok(())
    }
}

fn quoted(text: &str) -> String {
    Value::String(text.to_owned()).to_string()
}

fn nodes_of(pulls: Option<&Value>) -> Vec<Value> {
    pulls
        .and_then(|pulls| pulls.get("nodes"))
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default()
}

fn look_of(nodes: &[PullNode]) -> Result<PullLook, GithubFault> {
    let chosen = nodes
        .iter()
        .find(|node| node.state == "OPEN")
        .or_else(|| nodes.iter().find(|node| node.state == "MERGED"))
        .or_else(|| nodes.first());
    let Some(node) = chosen else {
        return Ok(PullLook {
            state: PullState::Missing,
            head: None,
            checks: None,
            mergeable: None,
        });
    };
    let state = match node.state.as_str() {
        "OPEN" => PullState::Open,
        "MERGED" => PullState::Merged,
        _ => PullState::Closed,
    };
    let head = node
        .head_ref_oid
        .as_deref()
        .map(|raw| {
            CommitId::parse(raw).map_err(|source| GithubFault::BadCommitId {
                raw: raw.to_owned(),
                source,
            })
        })
        .transpose()?;
    Ok(PullLook {
        state,
        head,
        checks: node.checks(),
        mergeable: match node.mergeable.as_deref() {
            Some("MERGEABLE") => Some(true),
            Some("CONFLICTING") => Some(false),
            Some(_) | None => None,
        },
    })
}

#[derive(Deserialize)]
struct Answer {
    #[serde(default)]
    data: Option<Value>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RateLimit {
    limit: u32,
    remaining: u32,
    reset_at: String,
}

impl RateLimit {
    fn allowance(&self) -> Result<Allowance, GithubFault> {
        let resets: jiff::Timestamp =
            self.reset_at
                .parse()
                .map_err(|error: jiff::Error| GithubFault::Command {
                    endpoint: GRAPHQL.to_owned(),
                    reason: format!("its rateLimit.resetAt {:?}: {error}", self.reset_at),
                })?;
        Ok(Allowance {
            remaining: self.remaining,
            limit: self.limit,
            resets_at: UnixMillis::new(resets.as_millisecond()),
        })
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct PullNode {
    state: String,
    #[serde(default)]
    head_ref_oid: Option<String>,
    #[serde(default)]
    mergeable: Option<String>,
    #[serde(default)]
    head_repository_owner: Option<Owner>,
    #[serde(default)]
    commits: Option<Commits>,
}

#[derive(Deserialize)]
struct Owner {
    login: String,
}

#[derive(Deserialize)]
struct Commits {
    #[serde(default)]
    nodes: Vec<CommitNode>,
}

#[derive(Deserialize)]
struct CommitNode {
    commit: RolledUp,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RolledUp {
    #[serde(default)]
    status_check_rollup: Option<Rollup>,
}

#[derive(Deserialize)]
struct Rollup {
    state: String,
}

impl PullNode {
    fn is_from(&self, owner: &str) -> bool {
        self.head_repository_owner
            .as_ref()
            .is_none_or(|head| head.login.eq_ignore_ascii_case(owner))
    }

    fn checks(&self) -> Option<CiState> {
        let rollup = self
            .commits
            .as_ref()?
            .nodes
            .last()?
            .commit
            .status_check_rollup
            .as_ref()?;
        match rollup.state.as_str() {
            "SUCCESS" => Some(CiState::Passed),
            "FAILURE" | "ERROR" => Some(CiState::Failed),
            "PENDING" | "EXPECTED" => Some(CiState::Pending),
            _ => None,
        }
    }
}
