use plumage_backend_app::{ChatStore, ItemStore, Revision};
use plumage_backend_domain::Item;
use plumage_kernel::{ItemName, Project, ProjectId, Title, UnixMillis};

pub use crate::item_store_contract::Breach;
use crate::item_store_contract::{ensure, item, must};

pub const BEFORE_ITEMS_HAD_A_PROJECT: [&str; 7] = [
    "INSERT INTO projects (id, title, created_at) VALUES ('finch', 'Finch', 1), ('heron', 'Heron', 2)",
    "INSERT INTO chat_work (project, id, position, label, done, archived) VALUES \
     ('finch', 'plan', 1, 'Plan', FALSE, FALSE), ('heron', 'plan', 1, 'Plan', FALSE, FALSE), \
     ('heron', 'solo', 2, 'Solo', FALSE, FALSE)",
    "INSERT INTO chat_decisions (project, work, number, by_name, at, decided, why, considered) VALUES \
     ('finch', 'plan', 1, 'kit', 3, 'One', 'Because.', ''), \
     ('heron', 'plan', 1, 'kit', 3, 'Two', 'Because.', ''), \
     ('heron', 'solo', 1, 'kit', 3, 'Three', 'Because.', '')",
    "INSERT INTO chat_proposals (project, work, number, by_name, at) VALUES \
     ('finch', 'plan', 1, 'wren', 4), ('heron', 'plan', 1, 'wren', 4)",
    "INSERT INTO chat_drafts (project, work, proposal, name, position, title, decision, tags, outcome, \
     checks, paths, out_of_scope, needs, reads, issues, priority, judge, sent_by, sent_at, sent_position) VALUES \
     ('finch', 'plan', 1, 'sent', 0, 'Sent', 1, '', 'It works.', '', '', '', '', '', '', FALSE, '', 'kit', 5, 1), \
     ('finch', 'plan', 1, 'left', 1, 'Left', 1, '', 'It works.', '', '', '', '', '', '', FALSE, '', 'kit', 5, 2), \
     ('heron', 'plan', 1, 'right', 0, 'Right', 1, '', 'It works.', '', '', '', '', '', '', FALSE, '', 'kit', 5, 1), \
     ('heron', 'plan', 1, 'sent', 1, 'Sent', 1, '', 'It works.', '', '', '', '', '', '', FALSE, '', NULL, NULL, NULL), \
     ('heron', 'plan', 1, 'mistake', 2, 'Mistake', 1, '', 'It works.', '', '', '', '', '', '', FALSE, '', 'kit', 5, 2)",
    "INSERT INTO items (name, title, tags, outcome, added_at, state, revision, repo, decided_in, verifies, \
     reworks, parent) VALUES \
     ('sent', 'Sent', '', 'It works.', 5, 'open', 1, 'shell', 'plan-d1', NULL, NULL, NULL), \
     ('ruled', 'Ruled', '', 'It works.', 5, 'open', 1, 'nest', 'solo-d1', NULL, NULL, NULL), \
     ('unsure', 'Unsure', '', 'It works.', 5, 'open', 1, NULL, 'plan-d1', NULL, NULL, NULL), \
     ('left', 'Left', '', 'It works.', 5, 'open', 1, 'shared', 'plan-d1', NULL, NULL, NULL), \
     ('right', 'Right', '', 'It works.', 5, 'open', 1, 'shared', 'plan-d1', NULL, NULL, NULL), \
     ('right-check', 'Check', '', NULL, 6, 'open', 1, 'shared', NULL, 'right', NULL, NULL), \
     ('right-again', 'Again', '', 'It works.', 7, 'open', 1, 'shared', NULL, NULL, 'right-check', NULL), \
     ('right-again-check', 'Check', '', NULL, 8, 'open', 1, 'shared', NULL, 'right-again', NULL, NULL), \
     ('ruled-part', 'Part', '', 'It works.', 6, 'open', 1, 'nest', NULL, NULL, NULL, 'ruled'), \
     ('by-hand', 'By hand', '', 'It works.', 6, 'open', 1, 'shell', NULL, NULL, NULL, NULL), \
     ('by-hand-check', 'Check', '', NULL, 7, 'open', 1, NULL, NULL, 'by-hand', NULL, NULL), \
     ('by-hand-part', 'Part', '', 'It works.', 7, 'open', 1, 'nest', NULL, NULL, NULL, 'by-hand'), \
     ('orphan', 'Orphan', '', 'It works.', 7, 'open', 1, 'shell', NULL, NULL, NULL, 'deleted'), \
     ('rootless', 'Rootless', '', 'It works.', 7, 'open', 1, NULL, NULL, NULL, NULL, NULL), \
     ('rootless-part', 'Part', '', 'It works.', 8, 'open', 1, 'shell', NULL, NULL, NULL, 'rootless'), \
     ('rootless-part-check', 'Check', '', NULL, 9, 'open', 1, NULL, NULL, 'rootless-part', NULL, NULL), \
     ('between', 'Between', '', 'It works.', 7, 'open', 1, 'shared', NULL, NULL, NULL, NULL), \
     ('between-check', 'Check', '', NULL, 8, 'open', 1, 'shared', NULL, 'between', NULL, NULL), \
     ('stray', 'Stray', '', 'It works.', 7, 'open', 1, 'elsewhere', NULL, NULL, NULL, NULL), \
     ('loop-a', 'Loop', '', 'It works.', 7, 'open', 1, NULL, NULL, NULL, NULL, 'loop-b'), \
     ('loop-b', 'Loop', '', 'It works.', 7, 'open', 1, NULL, NULL, NULL, NULL, 'loop-a')",
    "INSERT INTO items (name, title, tags, outcome, added_at, state, revision, repo, decided_in, \
     withdrawn_by, withdrawn_at, withdrawn_reason) VALUES \
     ('mistake', 'Mistake', '', 'It works.', 5, 'open', 1, 'shell', 'plan-d1', 'kit', 9, 'Not here.')",
];

const GIVEN: [(&str, Option<&str>); 22] = [
    ("between", None),
    ("between-check", None),
    ("by-hand", Some("finch")),
    ("by-hand-check", Some("finch")),
    ("by-hand-part", Some("finch")),
    ("left", Some("finch")),
    ("loop-a", None),
    ("loop-b", None),
    ("mistake", Some("heron")),
    ("orphan", Some("finch")),
    ("right", Some("heron")),
    ("right-again", Some("heron")),
    ("right-again-check", Some("heron")),
    ("right-check", Some("heron")),
    ("rootless", None),
    ("rootless-part", Some("finch")),
    ("rootless-part-check", Some("finch")),
    ("ruled", Some("heron")),
    ("ruled-part", Some("heron")),
    ("sent", Some("finch")),
    ("stray", None),
    ("unsure", None),
];

pub async fn gives_the_items_there_already_a_project<S: ItemStore>(
    store: &S,
) -> Result<(), Breach> {
    let check = "gives each item already on the board the project its work or its repo tells";
    let board = must(store.list().await, check)?;
    let given: Vec<(&str, Option<&str>)> = board
        .iter()
        .map(|stored| {
            let project = stored.item.links.project.as_ref();
            (stored.item.name.as_str(), project.map(ProjectId::as_str))
        })
        .collect();
    ensure(given == GIVEN, check, &given)
}

pub async fn keeps_the_items_of_a_removed_project<S: ItemStore + ChatStore>(
    store: &S,
) -> Result<(), Breach> {
    let check = "keeps the items of a removed project, belonging to none";
    let ids = "fixture ids are valid";
    for raw in ["finch", "heron"] {
        let project = Project {
            id: must(ProjectId::parse(raw), ids)?,
            title: must(Title::parse(raw), ids)?,
            created_at: UnixMillis::new(1),
            suspended: None,
        };
        must(store.add_project(&project).await, check)?;
        let mut own: Item = item(
            &format!("{raw}-item"),
            plumage_backend_domain::Task::Work,
            UnixMillis::new(2),
        )?;
        own.links.project = Some(project.id);
        must(store.insert(&own).await, check)?;
    }
    let finch = must(ProjectId::parse("finch"), ids)?;
    must(store.remove_project(&finch).await, check)?;
    for (raw, project, revision) in [
        ("finch-item", None, Revision::FIRST.next()),
        ("heron-item", Some("heron"), Revision::FIRST),
    ] {
        let name = must(ItemName::parse(raw), ids)?;
        let kept = must(store.get(&name).await, check)?;
        let holds = kept.as_ref().is_some_and(|kept| {
            kept.item.links.project.as_ref().map(ProjectId::as_str) == project
                && kept.revision == revision
        });
        ensure(holds, check, &kept)?;
    }
    Ok(())
}
