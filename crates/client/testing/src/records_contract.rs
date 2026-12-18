use plumage_client_app::{
    Conversation, Duty, KnownProcess, Offered, PlumeRecord, PlumeRecords, PlumeSetup,
    RemoteAddress, Removal, RepoSource, Role, SessionId, SessionMarker, SessionTrace, Submission,
    Tally, UnsavedWork,
};
use plumage_kernel::{ItemName, NameError, TextError, UnixMillis};

pub use crate::contract::Breach;
use crate::contract::{ensure, must};

fn setup(name: &str) -> Result<PlumeSetup, Breach> {
    Ok(PlumeSetup {
        plume: must::<_, NameError>(name.parse(), "a plume has a name")?,
        harness: "claude".to_owned(),
        model: Some("haiku".to_owned()),
        repo: RepoSource {
            name: must::<_, TextError>("made-by-moonlight/plumage".parse(), "a repo has a name")?,
            remote: RemoteAddress::new("https://me:s3cret@example.com/repo"),
        },
        tags: vec![must::<_, NameError>("auth".parse(), "a tag has a name")?],
        role: Role::Builder,
    })
}

fn full(name: &str) -> Result<PlumeRecord, Breach> {
    let item = must::<ItemName, NameError>("token-rotation".parse(), "an item has a name")?;
    let summary = must::<_, TextError>("Done.\n\"Twice\".".parse(), "a summary has text")?;
    let commit = must::<_, _>("a1".repeat(20).parse(), "a commit has an id")?;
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
        duty: Duty::Working {
            item,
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
            Duty::Working { item, .. } | Duty::Submitted { item } => {
                Duty::Submitted { item: item.clone() }
            }
            Duty::Free => Duty::Free,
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
    ensure(paused.is_none(), "a pause ends", paused)
}
