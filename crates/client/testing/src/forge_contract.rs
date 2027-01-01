use plumage_client_app::{
    CiState, Forge, MergeError, MergeMethod, OpenPullRequestError, PullState, ReadCiError,
    RemoteAddress, RepoLookup, RepoSource,
};
use plumage_kernel::{BranchName, CommitId, RepoName};

use crate::FakeForge;
pub use crate::contract::Breach;
use crate::contract::{ensure, must};

pub const NUMBER: u64 = 1;
pub const BRANCH: &str = "plumage/token-rotation";
pub const HEAD: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
pub const MOVED: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Scene {
    Pull(PullState),
    Looked(PullState),
    NotPushed,
    Checks(CiState),
    UnknownCommit,
    Mergeable,
    AlreadyMerged,
    HeadMoved,
    Conflicting,
    Behind,
    Computing,
    Draft,
    RebaseRefused,
    Unreachable,
}

pub trait Stage {
    type Forge: Forge;

    fn remote(&self) -> &'static str;

    fn forge(&mut self, scene: Scene) -> Self::Forge;
}

pub async fn forge_contract(stage: &mut impl Stage) -> Result<(), Breach> {
    let repo = RepoSource {
        name: must(RepoName::parse("widgets"), "a repo name")?,
        remote: RemoteAddress::new(stage.remote()),
        checks: Vec::new(),
    };
    let branch = must(BranchName::parse(BRANCH), "a branch name")?;
    let head = must(CommitId::parse(HEAD), "a commit")?;
    pulls(stage, &repo, &branch, &head).await?;
    checks(stage, &repo, &head).await?;
    merges(stage, &repo, &head).await?;
    unreachable(stage, &repo, &branch, &head).await
}

async fn pulls(
    stage: &mut impl Stage,
    repo: &RepoSource,
    branch: &BranchName,
    head: &CommitId,
) -> Result<(), Breach> {
    for state in [
        PullState::Open,
        PullState::Merged,
        PullState::Closed,
        PullState::Missing,
    ] {
        let forge = stage.forge(Scene::Looked(state));
        let lookup = RepoLookup {
            repo: repo.clone(),
            branches: vec![branch.clone()],
            open_ones: false,
        };
        let looks = must(
            forge.look_at_pulls(&[lookup]).await,
            "the state is read in a batch",
        )?;
        let found = looks
            .looks
            .get(&(repo.name.clone(), branch.clone()))
            .map(|look| look.state);
        ensure(
            found == Some(state),
            "the state is the forge's",
            (found, state),
        )?;
        let forge = stage.forge(Scene::Pull(state));
        let pull = must(
            forge.find(repo, branch).await,
            "a pull request is looked for",
        )?;
        let found = match &pull {
            None => PullState::Missing,
            Some(pull) if pull.closed => PullState::Closed,
            Some(pull) if pull.merged => PullState::Merged,
            Some(_) => PullState::Open,
        };
        ensure(
            found == state,
            "looking for a pull request finds it as it stands and opens none",
            (pull, state),
        )?;
    }
    for merged in [false, true] {
        let forge = stage.forge(Scene::Pull(if merged {
            PullState::Merged
        } else {
            PullState::Open
        }));
        let pull = must(
            forge.find_or_open(repo, branch, "feat: Rotate").await,
            "the pull request is found",
        )?;
        ensure(
            pull.number == NUMBER
                && pull.name.ends_with(&NUMBER.to_string())
                && pull.head == *head
                && pull.merged == merged
                && pull.merge_commit.is_some() == merged,
            "the pull request found is the branch's own",
            pull,
        )?;
    }
    let missing = stage
        .forge(Scene::NotPushed)
        .find_or_open(repo, branch, "feat: Rotate")
        .await;
    ensure(
        matches!(&missing, Err(OpenPullRequestError::BranchNotPushed(name)) if name == branch),
        "a branch that is not on the forge is named",
        missing,
    )
}

async fn checks(stage: &mut impl Stage, repo: &RepoSource, head: &CommitId) -> Result<(), Breach> {
    for state in [
        CiState::Absent,
        CiState::Unreported,
        CiState::Pending,
        CiState::Passed,
        CiState::Failed,
    ] {
        let forge = stage.forge(Scene::Checks(state));
        let found = must(forge.ci_at(repo, head).await, "the checks are read")?;
        ensure(found == state, "the checks are the forge's", (found, state))?;
    }
    let unknown = stage.forge(Scene::UnknownCommit).ci_at(repo, head).await;
    ensure(
        matches!(&unknown, Err(ReadCiError::UnknownCommit(commit)) if commit == head),
        "a commit the forge does not know is named",
        unknown,
    )
}

async fn merges(stage: &mut impl Stage, repo: &RepoSource, head: &CommitId) -> Result<(), Breach> {
    type Expected = fn(&Result<CommitId, MergeError>) -> bool;
    let cases: [(Scene, Expected); 8] = [
        (Scene::Mergeable, |end| end.is_ok()),
        (Scene::AlreadyMerged, |end| {
            matches!(end, Err(MergeError::AlreadyMerged))
        }),
        (
            Scene::HeadMoved,
            |end| matches!(end, Err(MergeError::HeadMoved { now_at }) if now_at.as_str() == MOVED),
        ),
        (Scene::Conflicting, |end| {
            matches!(end, Err(MergeError::Conflict))
        }),
        (Scene::Behind, |end| matches!(end, Err(MergeError::Behind))),
        (Scene::Computing, |end| {
            matches!(end, Err(MergeError::Computing))
        }),
        (
            Scene::Draft,
            |end| matches!(end, Err(MergeError::NotClean { state }) if state.contains("draft")),
        ),
        (Scene::RebaseRefused, |end| {
            matches!(end, Err(MergeError::MethodNotAllowed))
        }),
    ];
    for (scene, is_expected) in cases {
        let end = stage
            .forge(scene)
            .merge(repo, NUMBER, head, MergeMethod::Rebase)
            .await;
        ensure(
            is_expected(&end),
            "a merge ends as the forge has it",
            (scene, end),
        )?;
    }
    Ok(())
}

async fn unreachable(
    stage: &mut impl Stage,
    repo: &RepoSource,
    branch: &BranchName,
    head: &CommitId,
) -> Result<(), Breach> {
    const CHECK: &str = "a forge that cannot be reached is told apart";
    let opened = stage
        .forge(Scene::Unreachable)
        .find_or_open(repo, branch, "feat: Rotate")
        .await;
    ensure(
        matches!(opened, Err(OpenPullRequestError::ForgeUnreachable(_))),
        CHECK,
        opened,
    )?;
    let read = stage.forge(Scene::Unreachable).ci_at(repo, head).await;
    ensure(
        matches!(read, Err(ReadCiError::ForgeUnreachable(_))),
        CHECK,
        read,
    )?;
    let merged = stage
        .forge(Scene::Unreachable)
        .merge(repo, NUMBER, head, MergeMethod::Rebase)
        .await;
    ensure(
        matches!(merged, Err(MergeError::ForgeUnreachable(_))),
        CHECK,
        merged,
    )
}

pub struct FakeStage {
    branch: BranchName,
    head: CommitId,
    moved: CommitId,
}

impl FakeStage {
    pub fn new() -> Result<Self, Breach> {
        Ok(Self {
            branch: must(BranchName::parse(BRANCH), "a branch name")?,
            head: must(CommitId::parse(HEAD), "a commit")?,
            moved: must(CommitId::parse(MOVED), "a commit")?,
        })
    }
}

impl Stage for FakeStage {
    type Forge = FakeForge;

    fn remote(&self) -> &'static str {
        "fake"
    }

    fn forge(&mut self, scene: Scene) -> FakeForge {
        let forge = FakeForge::new();
        let open = |forge: &FakeForge| {
            forge.push(&self.branch, &self.head);
            forge.open_pull(&self.branch);
        };
        match scene {
            Scene::Pull(PullState::Missing)
            | Scene::Looked(PullState::Missing)
            | Scene::NotPushed
            | Scene::UnknownCommit => {}
            Scene::Pull(PullState::Open) | Scene::Looked(PullState::Open) | Scene::Mergeable => {
                open(&forge);
            }
            Scene::Pull(PullState::Merged)
            | Scene::Looked(PullState::Merged)
            | Scene::AlreadyMerged => {
                open(&forge);
                forge.merge_pull(&self.branch, &self.moved);
            }
            Scene::Pull(PullState::Closed) | Scene::Looked(PullState::Closed) => {
                open(&forge);
                forge.close_pull(&self.branch);
            }
            Scene::Checks(state) => forge.report_ci(&self.head, state),
            Scene::HeadMoved => {
                open(&forge);
                forge.push(&self.branch, &self.moved);
            }
            Scene::Conflicting => {
                open(&forge);
                forge.conflict(&self.branch);
            }
            Scene::Behind => {
                open(&forge);
                forge.fall_behind_on_next_merge(&self.moved);
            }
            Scene::Computing => forge.fail_next_merge(MergeError::Computing),
            Scene::Draft => forge.fail_next_merge(MergeError::NotClean {
                state: "it is a draft".to_owned(),
            }),
            Scene::RebaseRefused => {
                open(&forge);
                forge.forbid_rebasing(&self.branch);
            }
            Scene::Unreachable => {
                let why = || "injected".to_owned();
                forge.fail_next_open(OpenPullRequestError::ForgeUnreachable(why()));
                forge.fail_next_ci(ReadCiError::ForgeUnreachable(why()));
                forge.fail_next_merge(MergeError::ForgeUnreachable(why()));
            }
        }
        forge
    }
}
