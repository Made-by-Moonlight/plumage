use std::num::{NonZeroU32, NonZeroU64};

use plumage_client_app::{
    Awaited, CheckRun, Conversation, Duty, GitIdentity, KnownProcess, Offered, PlumeRecord,
    PlumeRecords, PlumeSetup, PullState, RemoteAddress, Removal, RepoSource, ResourceChoice,
    ResourceLimit, Role, SessionId, SessionMarker, SessionTrace, SettledPull, Submission, Tally,
    Toolchain, ToolchainVariable, UnsavedWork, Waiting,
};
use plumage_kernel::{BranchName, CommitId, ItemName, NameError, RepoName, TextError, UnixMillis};
use std::path::PathBuf;

pub use crate::contract::Breach;
use crate::contract::{ensure, must};

fn setup(name: &str) -> Result<PlumeSetup, Breach> {
    Ok(PlumeSetup {
        plume: must::<_, NameError>(name.parse(), "a plume has a name")?,
        harness: "claude".to_owned(),
        model: Some("haiku".to_owned()),
        effort: Some("high".to_owned()),
        tags: vec![must::<_, NameError>("auth".parse(), "a tag has a name")?],
        role: Role::Builder,
    })
}

fn repo(name: &str, remote: &str) -> Result<RepoSource, Breach> {
    Ok(RepoSource {
        name: must::<_, TextError>(name.parse(), "a repo has a name")?,
        remote: RemoteAddress::new(remote),
        checks: Vec::new(),
    })
}

fn every_wait(item: &ItemName, commit: &CommitId) -> Result<Vec<Waiting>, Breach> {
    let conversation = Conversation {
        session: SessionId::new("sess-0"),
        item: item.clone(),
        submitted: true,
    };
    let run = CheckRun {
        command: must("just check".parse(), "a check is a command")?,
        passed: true,
        output: Some(must("All \"well\".\n".parse(), "a check has output")?),
    };
    let repo = repo("made-by-moonlight/plumage", "")?.name;
    let kinds = [
        Awaited::Checks {
            commit: commit.clone(),
            runs: vec![run],
            failed_checks: 1,
            conversation: Some(conversation.clone()),
        },
        Awaited::PutRight {
            facts: vec!["It conflicts.\nIn \"src\".".to_owned()],
            failed_checks: 2,
            conversation: Some(conversation),
        },
        Awaited::Merge { work: item.clone() },
        Awaited::Rework,
    ];
    Ok(kinds
        .into_iter()
        .zip(1..)
        .map(|(what, updates)| Waiting {
            item: item.clone(),
            repo: repo.clone(),
            since: UnixMillis::new(1_800_000_000_000),
            priority: updates == 3,
            updates,
            what,
        })
        .collect())
}

fn full(name: &str) -> Result<PlumeRecord, Breach> {
    let item = must::<ItemName, NameError>("token-rotation".parse(), "an item has a name")?;
    let summary = must::<_, TextError>("Done.\n\"Twice\".".parse(), "a summary has text")?;
    let commit: CommitId = must::<_, _>("a1".repeat(20).parse(), "a commit has an id")?;
    Ok(PlumeRecord {
        setup: PlumeSetup {
            role: Role::Designer,
            ..setup(name)?
        },
        session: Some(SessionTrace {
            marker: SessionMarker::new("PLUMAGE_SESSION_1"),
            processes: vec![KnownProcess {
                id: 4_000_000,
                started: 1_800_000_000,
            }],
        }),
        conversation: Some(Conversation {
            session: SessionId::new("sess-1"),
            item: item.clone(),
            submitted: true,
        }),
        waiting: every_wait(&item, &commit)?,
        duty: Duty::Working {
            item,
            repo: repo("made-by-moonlight/plumage", "")?.name,
            submitted_before: Some(Offered {
                work: Submission {
                    summary,
                    final_commit: Some(commit),
                },
                checked: true,
            }),
        },
        tally: Tally {
            never_asked: 1,
            unfinished: 2,
            failed_checks: 7,
            broken_off: 3,
            given_back: 4,
            lost: 5,
            no_files: 6,
        },
        faulty: Some("it never called `whoami`".to_owned()),
        notices: vec!["first".to_owned(), "second".to_owned()],
        removal: Some(Removal {
            unsaved: UnsavedWork::Delete,
        }),
        identity: Some(must(
            GitIdentity::parse("Plume Wren", "wren@example.com"),
            "a plume can have an identity of its own",
        )?),
        paused: true,
    })
}

pub fn run<R: PlumeRecords>(records: &R) -> Result<(), Breach> {
    let found = must(records.load(), "a new roost has readable records")?;
    ensure(found.is_empty(), "a new roost knows no plumes", &found)?;
    let paused = must(records.paused_since(), "a new roost knows if it is paused")?;
    ensure(paused.is_none(), "a new roost is not paused", paused)?;
    let since = Some(UnixMillis::new(1_000));
    must(records.set_paused(since), "a pause is written")?;
    let paused = must(records.paused_since(), "a pause can be read")?;
    ensure(paused == since, "a pause comes back", paused)?;
    let found = must(records.load(), "a paused roost has readable records")?;
    ensure(found.is_empty(), "a pause is not a plume", &found)?;

    let (snowy, tawny) = (full("snowy")?, PlumeRecord::new(setup("tawny")?));
    must(records.store(&tawny), "a record is written")?;
    must(records.store(&snowy), "a second record is written")?;
    let found = must(records.load(), "records can be read")?;
    ensure(
        found == [snowy.clone(), tawny.clone()],
        "everything comes back, by name",
        &found,
    )?;

    let submitted = PlumeRecord {
        duty: match &snowy.duty {
            Duty::Working { item, repo, .. } | Duty::Submitted { item, repo } => Duty::Submitted {
                item: item.clone(),
                repo: repo.clone(),
            },
            Duty::Free => Duty::Free,
            Duty::Merging { item, repo } => Duty::Merging {
                item: item.clone(),
                repo: repo.clone(),
            },
        },
        session: None,
        removal: Some(Removal {
            unsaved: UnsavedWork::Keep,
        }),
        ..snowy
    };
    must(records.store(&submitted), "a record is replaced")?;
    must(records.remove(&tawny.setup.plume), "a record is removed")?;
    must(records.remove(&tawny.setup.plume), "removing twice is fine")?;
    let found = must(records.load(), "records can be read again")?;
    ensure(
        found == [submitted],
        "only the last version is kept",
        &found,
    )?;
    let paused = must(records.paused_since(), "a pause can be read again")?;
    ensure(
        paused == since,
        "a pause outlives changes to plumes",
        paused,
    )?;
    must(records.set_paused(None), "a pause is ended")?;
    must(records.set_paused(None), "ending it twice is fine")?;
    let paused = must(records.paused_since(), "the end of a pause can be read")?;
    ensure(paused.is_none(), "a pause ends", paused)?;
    toolchain(records)?;
    identity(records)?;
    work_limit(records)?;
    resource_limit(records)?;
    settled_pulls(records)?;
    repos(records)
}

fn settled_pulls<R: PlumeRecords>(records: &R) -> Result<(), Breach> {
    let none = must(
        records.settled_pulls(),
        "a new roost knows its settled pulls",
    )?;
    ensure(none.is_empty(), "a new roost has none settled", &none)?;
    let pulls = [
        SettledPull {
            repo: must(RepoName::parse("widgets"), "a repo name")?,
            branch: BranchName::for_item(&must(ItemName::parse("merged-one"), "an item")?),
            state: PullState::Merged,
        },
        SettledPull {
            repo: must(RepoName::parse("widgets"), "a repo name")?,
            branch: BranchName::for_item(&must(ItemName::parse("closed-one"), "an item")?),
            state: PullState::Closed,
        },
    ];
    must(
        records.set_settled_pulls(&pulls),
        "settled pulls are written",
    )?;
    let read = must(records.settled_pulls(), "settled pulls can be read")?;
    ensure(read == pulls, "settled pulls come back", &read)?;
    let found = must(records.load(), "records can be read beside settled pulls")?;
    ensure(
        found
            .iter()
            .all(|record| !record.setup.plume.as_str().starts_with('_')),
        "settled pulls are not plumes",
        &found,
    )?;
    must(records.set_settled_pulls(&[]), "settled pulls are cleared")?;
    let read = must(records.settled_pulls(), "no settled pulls can be read")?;
    ensure(read.is_empty(), "cleared settled pulls are gone", &read)
}

fn repos<R: PlumeRecords>(records: &R) -> Result<(), Breach> {
    let none = must(records.repos(), "a new roost knows its repos")?;
    ensure(none.is_empty(), "a new roost has no repos", &none)?;
    let both = [
        repo(
            "made-by-moonlight/plumage",
            "https://me:s3cret@example.com/repo",
        )?,
        repo("design", "/srv/git/design.git")?,
    ];
    must(records.set_repos(&both), "repos are written")?;
    let read = must(records.repos(), "repos can be read")?;
    ensure(read == both, "repos come back in order", &read)?;
    let found = must(records.load(), "records can be read beside repos")?;
    ensure(
        found
            .iter()
            .all(|record| !record.setup.plume.as_str().starts_with('_')),
        "repos are not plumes",
        &found,
    )?;
    must(records.set_repos(&[]), "repos are cleared")?;
    let read = must(records.repos(), "no repos can be read")?;
    ensure(read.is_empty(), "cleared repos are gone", &read)
}

fn identity<R: PlumeRecords>(records: &R) -> Result<(), Breach> {
    let none = must(records.identity(), "a new roost knows its identity")?;
    ensure(none.is_none(), "a new roost has no identity", &none)?;
    let set = must(
        GitIdentity::parse("Kit Wren", "kit@example.com"),
        "a name and an email make an identity",
    )?;
    must(records.set_identity(Some(&set)), "an identity is written")?;
    let read = must(records.identity(), "an identity can be read")?;
    ensure(read.as_ref() == Some(&set), "an identity comes back", &read)?;
    let found = must(records.load(), "records can be read beside an identity")?;
    ensure(
        found
            .iter()
            .all(|record| !record.setup.plume.as_str().starts_with('_')),
        "an identity is not a plume",
        &found,
    )?;
    must(records.set_identity(None), "an identity is cleared")?;
    let read = must(records.identity(), "a cleared identity can be read")?;
    ensure(read.is_none(), "a cleared identity is gone", read)
}

fn work_limit<R: PlumeRecords>(records: &R) -> Result<(), Breach> {
    let none = must(records.work_limit(), "a new roost knows its work limit")?;
    ensure(none.is_none(), "a new roost has no limit", none)?;
    let two = NonZeroU32::new(2);
    must(records.set_work_limit(two), "a limit is written")?;
    let read = must(records.work_limit(), "a limit can be read")?;
    ensure(read == two, "a limit comes back", read)?;
    let found = must(records.load(), "records can be read beside a limit")?;
    ensure(
        found
            .iter()
            .all(|record| record.setup.plume.as_str() != "_work_limit"),
        "a limit is not a plume",
        &found,
    )?;
    must(records.set_work_limit(None), "a limit is cleared")?;
    let read = must(records.work_limit(), "a cleared limit can be read")?;
    ensure(read.is_none(), "a cleared limit is no limit", read)
}

fn resource_limit<R: PlumeRecords>(records: &R) -> Result<(), Breach> {
    let none = must(
        records.resource_limit(),
        "a new roost knows its resource limit",
    )?;
    ensure(
        none == ResourceChoice::Unchosen,
        "a new roost has no resource limit",
        none,
    )?;
    let limit = ResourceLimit {
        cores: NonZeroU32::new(4).unwrap_or(NonZeroU32::MIN),
        memory_mib: NonZeroU64::new(8192).unwrap_or(NonZeroU64::MIN),
    };
    must(
        records.set_resource_limit(Some(limit)),
        "a resource limit is written",
    )?;
    let read = must(records.resource_limit(), "a resource limit can be read")?;
    ensure(
        read == ResourceChoice::Limited(limit),
        "a resource limit comes back",
        read,
    )?;
    must(
        records.set_resource_limit(None),
        "no resource limit is written",
    )?;
    let read = must(records.resource_limit(), "no limit can be read")?;
    ensure(
        read == ResourceChoice::Unlimited,
        "no limit is not the same as never said",
        read,
    )?;
    let found = must(
        records.load(),
        "records can be read beside a resource limit",
    )?;
    ensure(
        found
            .iter()
            .all(|record| !record.setup.plume.as_str().starts_with("_resource")),
        "a resource limit is not a plume",
        &found,
    )
}

fn toolchain<R: PlumeRecords>(records: &R) -> Result<(), Breach> {
    let none = must(records.toolchain(), "a new roost knows its toolchain")?;
    ensure(none.is_empty(), "a new roost puts nothing on PATH", &none)?;
    let folders = vec![
        PathBuf::from("/home/kit/.local/share/mise/shims"),
        "/opt/tools".into(),
    ];
    let set = must(Toolchain::new(folders), "absolute folders make a toolchain")?;
    let trust = must(
        ToolchainVariable::parse("MISE_TRUSTED_CONFIG_PATHS=/home/kit/workspaces"),
        "a variable is read",
    )?;
    let set = set.with_variables([trust]);
    must(records.set_toolchain(&set), "a toolchain is written")?;
    let read = must(records.toolchain(), "a toolchain can be read")?;
    ensure(read == set, "a toolchain comes back in order", &read)?;
    let found = must(records.load(), "records can be read beside a toolchain")?;
    ensure(
        found
            .iter()
            .all(|record| record.setup.plume.as_str() != "_toolchain"),
        "a toolchain is not a plume",
        &found,
    )?;
    must(
        records.set_toolchain(&Toolchain::default()),
        "a toolchain is cleared",
    )?;
    let read = must(records.toolchain(), "a cleared toolchain can be read")?;
    ensure(
        read.is_empty(),
        "a cleared toolchain puts nothing on PATH",
        &read,
    )
}
