use std::path::{Path, PathBuf};

use plumage_client_app::{
    CheckoutError, CheckoutOrder, DeleteBranchError, DesignOrder, DiscardError, Leftovers, Needed,
    Opening, Place, PrepareError, Prepared, PublishError, ReadOrder, RepoSource, ResumeError,
    Review, ReviewError, ReviewOrder, SavedKind, SharedCopy, StartFrom, UnsavedWork, WorkOrder,
    Workspaces,
};
use plumage_kernel::{
    BranchName, CommitId, DesignVersion, ItemName, KeptDesign, Line, PlumeName, RepoName,
    UnixMillis,
};

pub use crate::contract::Breach;
use crate::contract::{ensure, must};

pub trait Hands {
    fn write(&self, workspace: &Path, file: &str, text: &str);
    fn read(&self, workspace: &Path, file: &str) -> Option<String>;
    fn commit(&self, workspace: &Path) -> Option<CommitId>;
    fn push_from_elsewhere(
        &self,
        repo: &RepoName,
        branch: &str,
        file: &str,
        text: &str,
    ) -> Option<CommitId>;
    fn on_remote(&self, repo: &RepoName, branch: &str) -> Option<CommitId>;
}

pub const DEFAULT_BRANCH: &str = "main";

struct Scene<'a, W, H> {
    workspaces: &'a W,
    hands: &'a H,
    repo: &'a RepoSource,
    plume: PlumeName,
    other: PlumeName,
}

fn item(name: &str) -> Result<ItemName, Breach> {
    must(ItemName::parse(name), "the contract's names are valid")
}

fn plume(name: &str) -> Result<PlumeName, Breach> {
    must(PlumeName::parse(name), "the contract's names are valid")
}

fn subject() -> Result<Line, Breach> {
    must(
        Line::parse("feat: finish it"),
        "the contract's subject is valid",
    )
}

fn no_commit() -> Breach {
    Breach {
        check: "the contract can commit",
        detail: String::new(),
    }
}

fn work_of(leftovers: &[Leftovers]) -> Result<(BranchName, CommitId), Breach> {
    leftovers
        .iter()
        .flat_map(|leftovers| &leftovers.saved)
        .find(|saved| saved.kind == SavedKind::Work)
        .map(|saved| (saved.branch.clone(), saved.commit.clone()))
        .ok_or_else(|| Breach {
            check: "leftover work is reported with its branch",
            detail: format!("{leftovers:?}"),
        })
}

pub async fn run<W: Workspaces, H: Hands>(
    workspaces: &W,
    hands: &H,
    repo: &RepoSource,
) -> Result<(), Breach> {
    let scene = Scene {
        workspaces,
        hands,
        repo,
        plume: plume("contract-tawny")?,
        other: plume("contract-snowy")?,
    };
    scene.land("readme", "hello")?;
    scene.an_item_keeps_its_changes_until_the_next().await?;
    scene.saved_work_is_brought_up_to_date().await?;
    scene.a_conflict_is_left_for_the_agent().await?;
    scene.needed_work_is_merged_in().await?;
    scene
        .needed_work_that_clashes_is_left_for_the_agent()
        .await?;
    scene.saving_leaves_the_workspace_alone().await?;
    scene
        .submitted_work_is_kept_without_a_saved_branch()
        .await?;
    scene.reach_names_what_each_side_changed().await?;
    scene.publishing_never_overwrites().await?;
    scene.merged_branches_are_deleted().await?;
    scene.a_start_must_exist().await?;
    scene.a_review_is_exact_and_separate().await?;
    scene.a_session_stays_in_one_folder().await?;
    scene.a_repo_to_read_is_fresh_apart_and_never_kept().await?;
    scene
        .a_signed_design_is_written_whole_beside_the_work()
        .await?;
    scene.checks_run_on_exactly_one_commit().await?;
    scene
        .a_workspace_is_packed_up_before_it_is_discarded()
        .await?;
    scene
        .the_copy_goes_with_the_last_workspace_unless_it_holds_work()
        .await
}

impl<W: Workspaces, H: Hands> Scene<'_, W, H> {
    fn place(&self) -> Place {
        Place {
            plume: self.plume.clone(),
            repo: self.repo.name.clone(),
        }
    }

    fn order(&self, name: &str, start: StartFrom) -> Result<WorkOrder, Breach> {
        Ok(WorkOrder {
            plume: self.plume.clone(),
            repo: self.repo.clone(),
            item: item(name)?,
            start,
            needs: Vec::new(),
        })
    }

    async fn prepare_needing(
        &self,
        name: &str,
        start: StartFrom,
        needs: &[&Needed],
    ) -> Result<Prepared, Breach> {
        let mut order = self.order(name, start)?;
        order.needs = needs.iter().map(|&need| need.clone()).collect();
        must(
            self.workspaces.prepare(&order).await,
            "a workspace is prepared with the work it needs",
        )
    }

    async fn finished(&self, name: &str, file: &str, text: &str) -> Result<Needed, Breach> {
        let held = self.prepare(name, StartFrom::DefaultBranch).await?;
        self.hands.write(&held.path, file, text);
        self.commit(&held.path)?;
        let next = self.prepare("between", StartFrom::DefaultBranch).await?;
        let (_, commit) = work_of(&next.leftovers)?;
        Ok(Needed {
            item: item(name)?,
            commit,
        })
    }

    async fn prepare(&self, name: &str, start: StartFrom) -> Result<Prepared, Breach> {
        let order = self.order(name, start)?;
        must(
            self.workspaces.prepare(&order).await,
            "a workspace is prepared",
        )
    }

    fn push_from_elsewhere(
        &self,
        branch: &str,
        file: &str,
        text: &str,
    ) -> Result<CommitId, Breach> {
        self.hands
            .push_from_elsewhere(&self.repo.name, branch, file, text)
            .ok_or_else(no_commit)
    }

    fn land(&self, file: &str, text: &str) -> Result<CommitId, Breach> {
        self.push_from_elsewhere(DEFAULT_BRANCH, file, text)
    }

    fn commit(&self, workspace: &Path) -> Result<CommitId, Breach> {
        self.hands.commit(workspace).ok_or_else(no_commit)
    }

    async fn an_item_keeps_its_changes_until_the_next(&self) -> Result<(), Breach> {
        let tip = self.land("base", "one")?;
        let first = self.prepare("first", StartFrom::DefaultBranch).await?;
        ensure(
            first.commit == tip && first.conflicts.is_empty() && first.leftovers.is_empty(),
            "a new item starts from the latest default branch",
            &first,
        )?;
        ensure(
            first.branch == BranchName::for_item(&item("first")?),
            "an item has its own branch",
            &first,
        )?;
        self.hands.write(&first.path, "draft", "unfinished");

        let wrong = self
            .workspaces
            .resume(&self.place(), &item("second")?)
            .await;
        ensure(
            matches!(&wrong, Err(ResumeError::NotHeld { holds: Some(held) }) if held.as_str() == "first"),
            "only the item a workspace holds can be resumed",
            &wrong,
        )?;
        let resumed = must(
            self.workspaces.resume(&self.place(), &item("first")?).await,
            "an item can be resumed",
        )?;
        ensure(
            resumed.path == first.path
                && self.hands.read(&resumed.path, "draft").as_deref() == Some("unfinished"),
            "resuming keeps changes",
            &resumed,
        )?;

        let second = self.prepare("second", StartFrom::DefaultBranch).await?;
        work_of(&second.leftovers)?;
        ensure(
            second
                .leftovers
                .iter()
                .all(|left| left.item.as_str() == "first"),
            "leftovers name the item they came from",
            &second,
        )?;
        ensure(
            second.path == first.path
                && second.commit == tip
                && self.hands.read(&second.path, "draft").is_none(),
            "nothing carries over to the next item",
            &second,
        )?;
        let again = self.prepare("second", StartFrom::DefaultBranch).await?;
        ensure(
            again == second,
            "preparing twice gives the same answer",
            &again,
        )
    }

    async fn saved_work_is_brought_up_to_date(&self) -> Result<(), Breach> {
        let started = self.prepare("grown", StartFrom::DefaultBranch).await?;
        self.hands.write(&started.path, "committed", "a");
        self.commit(&started.path)?;
        self.hands.write(&started.path, "draft", "b");
        let next = self.prepare("between", StartFrom::DefaultBranch).await?;
        let (branch, _) = work_of(&next.leftovers)?;
        self.land("news", "c")?;
        let grown = self.prepare("grown", StartFrom::Saved(branch)).await?;
        let files = ["committed", "draft", "news"].map(|file| self.hands.read(&grown.path, file));
        ensure(
            grown.conflicts.is_empty()
                && files == ["a", "b", "c"].map(|text| Some(text.to_owned())),
            "saved work continues on top of the latest default branch",
            (&grown, files),
        )?;
        let next = self.prepare("between", StartFrom::DefaultBranch).await?;
        ensure(
            next.leftovers.is_empty(),
            "untouched work is not saved twice",
            &next,
        )
    }

    async fn a_conflict_is_left_for_the_agent(&self) -> Result<(), Breach> {
        let started = self.prepare("clash", StartFrom::DefaultBranch).await?;
        self.hands.write(&started.path, "base", "mine");
        let next = self.prepare("between", StartFrom::DefaultBranch).await?;
        let (branch, commit) = work_of(&next.leftovers)?;
        self.land("base", "theirs")?;
        let clash = self.prepare("clash", StartFrom::Saved(branch)).await?;
        ensure(
            clash.conflicts == [Path::new("base")] && clash.commit == commit,
            "a conflict is a normal answer",
            &clash,
        )?;
        self.is_merge_open(true).await?;
        self.hands.write(&clash.path, "base", "both");
        self.is_merge_open(true).await?;
        self.commit(&clash.path)?;
        self.is_merge_open(false).await?;
        self.prepare("between", StartFrom::DefaultBranch)
            .await
            .map(|_prepared| ())
    }

    async fn needed_work_is_merged_in(&self) -> Result<(), Breach> {
        let one = self.finished("needed-one", "one", "1").await?;
        let two = self.finished("needed-two", "two", "2").await?;
        let tip = self.land("landed", "3")?;
        let both = self
            .prepare_needing("dependent", StartFrom::DefaultBranch, &[&one, &two])
            .await?;
        let files = ["one", "two", "landed"].map(|file| self.hands.read(&both.path, file));
        ensure(
            both.conflicts.is_empty()
                && both.unmerged.is_empty()
                && files == ["1", "2", "3"].map(|text| Some(text.to_owned())),
            "needed work the default branch lacks is merged in",
            (&both, files),
        )?;
        let landed = Needed {
            item: item("landed")?,
            commit: tip.clone(),
        };
        let in_default = self
            .prepare_needing("dependent", StartFrom::DefaultBranch, &[&landed])
            .await?;
        ensure(
            in_default.commit == tip && in_default.conflicts.is_empty(),
            "needed work the default branch has is not merged again",
            &in_default,
        )?;

        self.hands.write(&in_default.path, "mine", "4");
        self.commit(&in_default.path)?;
        let next = self.prepare("between", StartFrom::DefaultBranch).await?;
        let (branch, _) = work_of(&next.leftovers)?;
        let continued = self
            .prepare_needing("dependent", StartFrom::Saved(branch), &[&one])
            .await?;
        let files = ["one", "mine"].map(|file| self.hands.read(&continued.path, file));
        ensure(
            continued.conflicts.is_empty() && files == ["1", "4"].map(|text| Some(text.to_owned())),
            "saved work is brought up to date with the work it needs",
            (&continued, files),
        )?;
        self.hands.write(&continued.path, "mine", "6");
        self.commit(&continued.path)?;
        let next = self.prepare("between", StartFrom::DefaultBranch).await?;
        let (branch, commit) = work_of(&next.leftovers)?;
        let again = self
            .prepare_needing("dependent", StartFrom::Saved(branch), &[&one])
            .await?;
        ensure(
            again.commit == commit,
            "needed work already merged into saved work is not merged twice",
            &again,
        )?;

        let nowhere = must(
            CommitId::parse(&"2".repeat(40)),
            "the contract's names are valid",
        )?;
        let lost = Needed {
            item: item("lost")?,
            commit: nowhere.clone(),
        };
        let mut order = self.order("dependent", StartFrom::DefaultBranch)?;
        order.needs = vec![lost];
        let refused = self.workspaces.prepare(&order).await;
        ensure(
            matches!(&refused, Err(PrepareError::UnknownCommit(commit)) if *commit == nowhere),
            "needed work the repo does not have is refused",
            &refused,
        )?;
        self.prepare("between", StartFrom::DefaultBranch)
            .await
            .map(|_prepared| ())
    }

    async fn needed_work_that_clashes_is_left_for_the_agent(&self) -> Result<(), Breach> {
        let ours = self.finished("needed-ours", "shared", "ours").await?;
        let theirs = self.finished("needed-theirs", "shared", "theirs").await?;
        let later = self.finished("needed-later", "later", "5").await?;
        let clash = self
            .prepare_needing(
                "joined",
                StartFrom::DefaultBranch,
                &[&ours, &theirs, &later],
            )
            .await?;
        ensure(
            clash.conflicts == [Path::new("shared")] && clash.unmerged == [later],
            "a clash between needed work is left open, and what comes after it is named",
            &clash,
        )?;
        self.is_merge_open(true).await?;
        self.hands.write(&clash.path, "shared", "both");
        self.commit(&clash.path)?;
        self.is_merge_open(false).await?;
        self.prepare("between", StartFrom::DefaultBranch)
            .await
            .map(|_prepared| ())
    }

    async fn is_merge_open(&self, expected: bool) -> Result<(), Breach> {
        let check = "saving tells whether a merge is still open";
        let saved = must(self.workspaces.save(&self.place()).await, check)?;
        ensure(saved.merge_open == expected, check, &saved)?;
        let submitted = must(
            self.workspaces.save_submitted(&self.place(), None).await,
            "submitting tells whether a merge is still open",
        )?;
        ensure(
            submitted.merge_open == expected && submitted.commit.is_none() == expected,
            "submitting refuses an open merge",
            &submitted,
        )
    }

    async fn saving_leaves_the_workspace_alone(&self) -> Result<(), Breach> {
        let held = self.prepare("paused", StartFrom::DefaultBranch).await?;
        let nothing = must(
            self.workspaces.save(&self.place()).await,
            "a clean workspace can be saved",
        )?;
        ensure(
            nothing.leftovers.is_none() && nothing.commit.as_ref() == Some(&held.commit),
            "a clean workspace has no leftovers",
            &nothing,
        )?;
        self.hands.write(&held.path, "draft", "kept");
        let saved = must(
            self.workspaces.save(&self.place()).await,
            "changes can be saved",
        )?;
        let (branch, commit) = work_of(saved.leftovers.as_slice())?;
        ensure(
            saved.commit.as_ref() == Some(&commit)
                && self.hands.read(&held.path, "draft").as_deref() == Some("kept"),
            "saving keeps the workspace as it is",
            &saved,
        )?;
        let again = must(
            self.workspaces.save(&self.place()).await,
            "saving twice is fine",
        )?;
        ensure(again == saved, "saving twice gives the same answer", &again)?;

        let published = must(
            self.workspaces.publish_saved(self.repo, &branch).await,
            "a saved branch can be published",
        )?;
        ensure(
            published.commit == commit
                && self.hands.on_remote(&self.repo.name, branch.as_str()) == Some(commit),
            "a published saved branch is on the remote",
            &published,
        )
    }

    async fn submitted_work_is_kept_without_a_saved_branch(&self) -> Result<(), Breach> {
        let held = self.prepare("submitted", StartFrom::DefaultBranch).await?;
        self.hands.write(&held.path, "draft", "finished");
        let refused = must(
            self.workspaces.save_submitted(&self.place(), None).await,
            "uncommitted files are looked for",
        )?;
        ensure(
            refused.commit.is_none() && !refused.merge_open && refused.uncommitted == ["draft"],
            "without a subject uncommitted files are named and nothing is captured",
            &refused,
        )?;
        let first = must(
            self.workspaces
                .save_submitted(&self.place(), Some(&subject()?))
                .await,
            "uncommitted work can be submitted",
        )?;
        let commit = first.commit.clone().ok_or_else(no_commit)?;
        ensure(
            !first.merge_open
                && self.hands.read(&held.path, "draft").as_deref() == Some("finished"),
            "submitting leaves the workspace as it is",
            &first,
        )?;
        let again = must(
            self.workspaces
                .save_submitted(&self.place(), Some(&subject()?))
                .await,
            "submitting twice gives the same commit",
        )?;
        ensure(again == first, "submitting twice is idempotent", &again)?;
        let review = must(
            self.review(&self.other, &commit).await,
            "a submitted commit can be reviewed",
        )?;
        ensure(
            self.hands.read(&review.path, "draft").as_deref() == Some("finished"),
            "the review holds the submitted files",
            &review,
        )?;
        let next = self
            .prepare("after-submit", StartFrom::DefaultBranch)
            .await?;
        ensure(
            next.leftovers.is_empty(),
            "submitted work leaves no unfinished leftovers",
            &next,
        )?;
        let held = self
            .prepare("edited-after", StartFrom::DefaultBranch)
            .await?;
        self.hands.write(&held.path, "draft", "one");
        let own = self.commit(&held.path)?;
        let handed_in = must(
            self.workspaces.save_submitted(&self.place(), None).await,
            "committed work needs no subject",
        )?;
        ensure(
            handed_in.commit == Some(own) && handed_in.uncommitted.is_empty(),
            "committed work is submitted as it is",
            &handed_in,
        )?;
        self.hands.write(&held.path, "draft", "more");
        must(
            self.workspaces
                .save_submitted(&self.place(), Some(&subject()?))
                .await,
            "work can be submitted",
        )?;
        self.hands.write(&held.path, "late", "two");
        let next = self.prepare("between", StartFrom::DefaultBranch).await?;
        work_of(&next.leftovers)?;
        Ok(())
    }

    async fn reach_names_what_each_side_changed(&self) -> Result<(), Breach> {
        let held = self.prepare("reaching", StartFrom::DefaultBranch).await?;
        let clean = must(
            self.workspaces.reach(&self.place(), None).await,
            "a clean workspace has a reach",
        )?;
        ensure(
            clean.own.is_empty() && clean.main.is_empty(),
            "a clean workspace changes nothing",
            &clean,
        )?;
        self.hands.write(&held.path, "reach-mine", "1");
        self.hands.write(&held.path, "reach-shared", "mine");
        self.land("reach-shared", "theirs")?;
        let tip = self.land("reach-theirs", "2")?;
        let stale = must(
            self.workspaces.reach(&self.place(), None).await,
            "uncommitted changes have a reach",
        )?;
        ensure(
            stale.own == ["reach-mine", "reach-shared"],
            "uncommitted files count as changed",
            &stale,
        )?;
        let fresh = must(
            self.workspaces
                .reach(&self.place(), Some(&self.repo.remote))
                .await,
            "a reach can ask the remote first",
        )?;
        ensure(
            fresh.own == ["reach-mine", "reach-shared"]
                && fresh.main.contains(&"reach-theirs".to_owned())
                && fresh.contested() == ["reach-shared"],
            "the reach names what each side changed and where they meet",
            &fresh,
        )?;
        ensure(
            fresh.default.as_ref() == Some(&tip),
            "the reach names the default branch's tip",
            &fresh,
        )?;
        ensure(
            self.hands.read(&held.path, "reach-mine").as_deref() == Some("1"),
            "reading the reach leaves the workspace alone",
            &fresh,
        )?;
        let idle = must(
            self.workspaces
                .reach(
                    &Place {
                        plume: self.other.clone(),
                        repo: self.repo.name.clone(),
                    },
                    None,
                )
                .await,
            "a plume without work has a reach",
        )?;
        ensure(
            idle.own.is_empty() && idle.main.is_empty(),
            "a plume without work changes nothing",
            &idle,
        )
    }

    async fn publishing_never_overwrites(&self) -> Result<(), Breach> {
        let held = self.prepare("shipped", StartFrom::DefaultBranch).await?;
        self.hands.write(&held.path, "feature", "done");
        let commit = self.commit(&held.path)?;
        let name = item("shipped")?;
        for check in ["a branch is published", "publishing twice is fine"] {
            let published = must(
                self.workspaces.publish(&self.plume, self.repo, &name).await,
                check,
            )?;
            let there = self.hands.on_remote(&self.repo.name, held.branch.as_str());
            ensure(
                published.commit == commit && there.as_ref() == Some(&commit),
                check,
                (&published, &there),
            )?;
        }
        let theirs = self.push_from_elsewhere(held.branch.as_str(), "feature", "better")?;
        self.hands.write(&held.path, "feature", "worse");
        self.commit(&held.path)?;
        let late = self.workspaces.publish(&self.plume, self.repo, &name).await;
        ensure(
            matches!(late, Err(PublishError::RemoteMoved))
                && self.hands.on_remote(&self.repo.name, held.branch.as_str()) == Some(theirs),
            "a branch that moved on is never overwritten",
            &late,
        )?;
        let other = self
            .workspaces
            .publish(&self.plume, self.repo, &item("first")?)
            .await;
        ensure(
            matches!(other, Err(PublishError::NotHeld { holds: Some(_) })),
            "only the item a workspace holds is published",
            &other,
        )?;
        let missing = BranchName::for_item(&item("never-saved")?);
        let missing = self.workspaces.publish_saved(self.repo, &missing).await;
        ensure(
            matches!(missing, Err(PublishError::UnknownBranch(_))),
            "only a saved branch is published",
            &missing,
        )
    }

    async fn merged_branches_are_deleted(&self) -> Result<(), Breach> {
        let held = self.prepare("merged", StartFrom::DefaultBranch).await?;
        let before = held.commit.clone();
        self.hands.write(&held.path, "merged", "yes");
        let commit = self.commit(&held.path)?;
        let name = item("merged")?;
        must(
            self.workspaces.publish(&self.plume, self.repo, &name).await,
            "a branch is published",
        )?;
        let moved = self
            .workspaces
            .delete_branch(self.repo, &name, &before)
            .await;
        ensure(
            matches!(&moved, Err(DeleteBranchError::RemoteMoved { now_at }) if *now_at == commit),
            "a branch with more than was merged is kept",
            &moved,
        )?;
        for check in ["a merged branch is deleted", "deleting twice is fine"] {
            must(
                self.workspaces
                    .delete_branch(self.repo, &name, &commit)
                    .await,
                check,
            )?;
            let there = self.hands.on_remote(&self.repo.name, held.branch.as_str());
            ensure(there.is_none(), check, &there)?;
        }
        let next = self.prepare("between", StartFrom::DefaultBranch).await?;
        ensure(
            next.leftovers.is_empty(),
            "published work is not left over once its branch is deleted",
            &next,
        )
    }

    async fn a_start_must_exist(&self) -> Result<(), Breach> {
        let old = self.land("base", "old")?;
        self.land("base", "new")?;
        let held = self
            .prepare("based", StartFrom::Commit(old.clone()))
            .await?;
        ensure(
            held.commit == old && self.hands.read(&held.path, "base").as_deref() == Some("old"),
            "an item can start from a named commit",
            &held,
        )?;
        self.hands.write(&held.path, "draft", "safe");

        let nowhere = must(
            CommitId::parse(&"1".repeat(40)),
            "the contract's names are valid",
        )?;
        let order = self.order("lost", StartFrom::Commit(nowhere.clone()))?;
        let lost = self.workspaces.prepare(&order).await;
        ensure(
            matches!(&lost, Err(PrepareError::UnknownCommit(commit)) if *commit == nowhere),
            "an unknown commit is refused",
            &lost,
        )?;
        let missing = BranchName::for_item(&item("never-saved")?);
        let order = self.order("lost", StartFrom::Saved(missing.clone()))?;
        let lost = self.workspaces.prepare(&order).await;
        ensure(
            matches!(&lost, Err(PrepareError::UnknownBranch(branch)) if *branch == missing),
            "an unknown branch is refused",
            &lost,
        )?;
        must(
            self.workspaces.resume(&self.place(), &item("based")?).await,
            "a refused start changes nothing",
        )?;
        ensure(
            self.hands.read(&held.path, "draft").as_deref() == Some("safe"),
            "a refused start changes nothing",
            &held,
        )
    }

    async fn a_review_is_exact_and_separate(&self) -> Result<(), Breach> {
        let held = self.prepare("reviewed", StartFrom::DefaultBranch).await?;
        self.hands.write(&held.path, "feature", "reviewed");
        let commit = self.commit(&held.path)?;
        let unseen = self.review(&self.other, &commit).await;
        ensure(
            matches!(&unseen, Err(ReviewError::UnknownCommit(missing)) if *missing == commit),
            "only saved or published commits can be reviewed",
            &unseen,
        )?;
        must(
            self.workspaces
                .publish(&self.plume, self.repo, &item("reviewed")?)
                .await,
            "a branch is published",
        )?;
        self.hands.write(&held.path, "feature", "changed since");
        for _ in 0..2 {
            let review = must(
                self.review(&self.other, &commit).await,
                "a review is opened",
            )?;
            let path = review.path;
            ensure(
                path != held.path
                    && self.hands.read(&path, "feature").as_deref() == Some("reviewed")
                    && self.hands.read(&path, "scribble").is_none(),
                "a review holds exactly the commit",
                &path,
            )?;
            self.hands.write(&path, "scribble", "x");
        }
        ensure(
            self.hands.read(&held.path, "feature").as_deref() == Some("changed since"),
            "a review does not touch the builder's work",
            &held,
        )
    }

    async fn review(&self, plume: &PlumeName, commit: &CommitId) -> Result<Review, ReviewError> {
        let name = item("verify").map_err(|_breach| ReviewError::Busy)?;
        let order = ReviewOrder {
            plume: plume.clone(),
            repo: self.repo.clone(),
            item: name,
            commit: commit.clone(),
        };
        self.workspaces.open_review(&order).await
    }

    async fn open(&self, holding: Option<&str>) -> Result<PathBuf, Breach> {
        let opening = Opening {
            plume: self.plume.clone(),
            repo: self.repo.clone(),
            holding: holding.map(item).transpose()?,
        };
        must(
            self.workspaces.open(&opening).await,
            "a folder is opened for a session",
        )
    }

    async fn a_repo_to_read_is_fresh_apart_and_never_kept(&self) -> Result<(), Breach> {
        let held = self.prepare("reading", StartFrom::DefaultBranch).await?;
        let tip = self.land("to-read", "first")?;
        let order = ReadOrder {
            plume: self.plume.clone(),
            beside: self.repo.name.clone(),
            repo: self.repo.clone(),
        };
        let read = must(
            self.workspaces.open_read(&order).await,
            "a repo to read is checked out",
        )?;
        ensure(
            read != held.path
                && !read.starts_with(&held.path)
                && self.hands.read(&read, "to-read").as_deref() == Some("first")
                && self.hands.read(&held.path, "to-read").is_none(),
            "a repo to read is apart from the work, at its latest default branch",
            &read,
        )?;
        let shown = must(
            self.workspaces.reads_folder(&self.place()).await,
            "the folder for repos to read is made",
        )?;
        ensure(
            read.starts_with(&shown) && !shown.starts_with(&held.path) && shown != held.path,
            "a repo to read is inside the folder that a sandbox shows, apart from the work",
            &shown,
        )?;
        self.hands.write(&read, "to-read", "changed");
        self.hands.write(&read, "scribble", "x");
        self.commit(&read)?;
        let tip_after = self.hands.on_remote(&self.repo.name, DEFAULT_BRANCH);
        ensure(
            tip_after.as_ref() == Some(&tip),
            "nothing written in a repo to read reaches its remote",
            &tip_after,
        )?;
        let newer = self.land("to-read", "second")?;
        let again = must(
            self.workspaces.open_read(&order).await,
            "a repo to read is checked out again",
        )?;
        ensure(
            again == read
                && self.hands.read(&again, "to-read").as_deref() == Some("second")
                && self.hands.read(&again, "scribble").is_none(),
            "a repo to read comes back fresh",
            &again,
        )?;
        let tip_after = self.hands.on_remote(&self.repo.name, DEFAULT_BRANCH);
        ensure(
            tip_after.as_ref() == Some(&newer),
            "the remote only has what landed there",
            &tip_after,
        )?;
        must(
            self.workspaces.close_reads(&self.place()).await,
            "repos to read are closed",
        )?;
        must(
            self.workspaces.close_reads(&self.place()).await,
            "closing them twice is fine",
        )?;
        ensure(
            self.hands.read(&read, "to-read").is_none(),
            "closed repos to read are gone",
            &read,
        )?;
        let resumed = self
            .workspaces
            .resume(&self.place(), &item("reading")?)
            .await;
        ensure(
            resumed.is_ok(),
            "closing repos to read leaves the work alone",
            &resumed,
        )
    }

    async fn a_signed_design_is_written_whole_beside_the_work(&self) -> Result<(), Breach> {
        let held = self.prepare("designed", StartFrom::DefaultBranch).await?;
        let order = |html: &str| -> Result<DesignOrder, Breach> {
            Ok(DesignOrder {
                plume: self.plume.clone(),
                beside: self.repo.name.clone(),
                design: KeptDesign {
                    version: DesignVersion {
                        name: must(Line::parse("login"), "the contract's names are valid")?,
                        version: 2,
                        by: self.other.clone(),
                        at: UnixMillis::new(1),
                    },
                    html: html.to_owned(),
                },
            })
        };
        let page = "<!doctype html>\r\n<p>caf\u{e9}  </p>\n\n\t";
        let file = must(
            self.workspaces.put_design(&order(page)?).await,
            "a signed-off design is put beside the work",
        )?;
        let folder = file.parent().map(Path::to_path_buf).unwrap_or_default();
        let name = file
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default();
        let shown = must(
            self.workspaces.reads_folder(&self.place()).await,
            "the folder for designs to read is made",
        )?;
        ensure(
            file.starts_with(&shown),
            "a signed-off design is inside the folder that a sandbox shows",
            &file,
        )?;
        ensure(
            !file.starts_with(&held.path)
                && self.hands.read(&folder, &name).as_deref() == Some(page),
            "the page is kept byte for byte, apart from the work",
            &file,
        )?;
        let other = "<p>newer</p>";
        let again = must(
            self.workspaces.put_design(&order(other)?).await,
            "a design is put again",
        )?;
        ensure(
            again == file && self.hands.read(&folder, &name).as_deref() == Some(other),
            "putting a design again replaces the page at the same path",
            &again,
        )?;
        must(
            self.workspaces.close_reads(&self.place()).await,
            "the design is closed with the repos to read",
        )?;
        ensure(
            self.hands.read(&folder, &name).is_none(),
            "a closed design is gone",
            &file,
        )
    }

    async fn a_session_stays_in_one_folder(&self) -> Result<(), Breach> {
        let held = self.prepare("kept", StartFrom::DefaultBranch).await?;
        self.hands.write(&held.path, "draft", "unfinished");
        let opened = self.open(Some("kept")).await?;
        ensure(
            opened == held.path
                && self.hands.read(&opened, "draft").as_deref() == Some("unfinished"),
            "work on an item the plume still holds is left alone",
            &opened,
        )?;

        let tip = self.land("fresh", "news")?;
        for _ in 0..2 {
            let opened = self.open(None).await?;
            ensure(
                opened == held.path
                    && self.hands.read(&opened, "draft").is_none()
                    && self.hands.read(&opened, "fresh").as_deref() == Some("news"),
                "a session starts on the latest default branch",
                &opened,
            )?;
        }
        let gone = self.workspaces.resume(&self.place(), &item("kept")?).await;
        ensure(
            matches!(gone, Err(ResumeError::NotHeld { holds: None })),
            "a cleaned workspace holds nothing",
            &gone,
        )?;

        self.hands.write(&held.path, "early", "before the item");
        let review = must(
            self.review(&self.plume, &tip).await,
            "a review is opened in the plume's folder",
        )?;
        let (_, commit) = work_of(&review.leftovers)?;
        ensure(
            review.path == held.path
                && review
                    .leftovers
                    .iter()
                    .all(|left| left.item.as_str() == "kept")
                && self.hands.read(&review.path, "early").is_none(),
            "what was cleaned before the session is reported when it gets an item",
            &review,
        )?;
        self.hands.write(&review.path, "scribble", "x");
        let saved = must(
            self.workspaces.save(&self.place()).await,
            "saving during a review is fine",
        )?;
        ensure(
            saved.commit.is_none() && saved.leftovers.is_none(),
            "nothing in a review is saved",
            &saved,
        )?;
        let refused = self
            .workspaces
            .resume(&self.place(), &item("verify")?)
            .await;
        ensure(
            matches!(refused, Err(ResumeError::NotHeld { .. })),
            "a review is not resumed",
            &refused,
        )?;

        let next = self.prepare("after", StartFrom::Commit(commit)).await?;
        ensure(
            next.path == held.path
                && next.leftovers.is_empty()
                && self.hands.read(&next.path, "scribble").is_none()
                && self.hands.read(&next.path, "draft").as_deref() == Some("unfinished"),
            "nothing carries over from a review",
            &next,
        )
    }

    async fn check_out(&self, commit: &CommitId, again: bool) -> Result<PathBuf, CheckoutError> {
        let order = CheckoutOrder {
            plume: self.plume.clone(),
            repo: self.repo.clone(),
            commit: commit.clone(),
            keep_ignored: again,
        };
        self.workspaces.open_checkout(&order).await
    }

    async fn checks_run_on_exactly_one_commit(&self) -> Result<(), Breach> {
        let held = self.prepare("checked", StartFrom::DefaultBranch).await?;
        self.hands.write(&held.path, "feature", "submitted");
        let unseen = self.commit(&held.path)?;
        let refused = self.check_out(&unseen, false).await;
        ensure(
            matches!(&refused, Err(CheckoutError::UnknownCommit(missing)) if *missing == unseen),
            "only saved or published commits can be checked out",
            &refused,
        )?;
        self.hands.write(&held.path, "loose", "captured by saving");
        let saved = must(
            self.workspaces.save(&self.place()).await,
            "a workspace is saved",
        )?;
        let commit = saved.commit.ok_or_else(no_commit)?;
        self.hands.write(&held.path, "feature", "changed since");
        for again in [false, true, false] {
            let path = must(
                self.check_out(&commit, again).await,
                "a commit is checked out",
            )?;
            let read = |file| self.hands.read(&path, file);
            ensure(
                path != held.path
                    && read("feature").as_deref() == Some("submitted")
                    && read("loose").as_deref() == Some("captured by saving")
                    && read("scribble").is_none(),
                "checks see exactly the commit",
                &path,
            )?;
            self.hands.write(&path, "scribble", "x");
            self.hands.write(&path, "feature", "changed by a check");
        }
        for _ in 0..2 {
            must(
                self.workspaces.close_checkout(&self.place()).await,
                "a checkout can be closed twice",
            )?;
        }
        ensure(
            self.hands.read(&held.path, "feature").as_deref() == Some("changed since"),
            "checks do not touch the workspace",
            &held,
        )
    }

    async fn discard(&self, unsaved: UnsavedWork) -> Result<(), DiscardError> {
        self.workspaces.discard(&self.place(), unsaved).await
    }

    async fn pack_up(&self, holding: Option<&ItemName>) -> Result<Vec<Leftovers>, Breach> {
        let packed = self.workspaces.pack_up(&self.place(), holding).await;
        must(packed, "a workspace is packed up")
    }

    async fn a_workspace_is_packed_up_before_it_is_discarded(&self) -> Result<(), Breach> {
        let held = self.prepare("leaving", StartFrom::DefaultBranch).await?;
        let held_item = item("leaving")?;
        self.hands.write(&held.path, "draft", "precious");
        let refused = self.discard(UnsavedWork::Keep).await;
        ensure(
            matches!(refused, Err(DiscardError::NotPackedUp))
                && self.hands.read(&held.path, "draft").is_some(),
            "work that was not saved is not deleted",
            &refused,
        )?;
        let packed = self.pack_up(Some(&held_item)).await?;
        let its_own = packed.iter().filter(|left| left.item == held_item);
        let (branch, commit) = work_of(&its_own.cloned().collect::<Vec<_>>())?;
        ensure(
            self.pack_up(Some(&held_item)).await? == packed,
            "packing up twice gives the same answer",
            &packed,
        )?;
        must(
            self.check_out(&commit, false).await,
            "a commit is checked out",
        )?;
        for _ in 0..2 {
            must(
                self.discard(UnsavedWork::Keep).await,
                "a workspace can be discarded twice",
            )?;
        }
        ensure(
            self.hands.read(&held.path, "readme").is_none() && self.pack_up(None).await?.is_empty(),
            "nothing is left of a discarded workspace",
            &held,
        )?;

        let review = must(
            self.review(&self.plume, &commit).await,
            "a review is opened in the plume's folder",
        )?;
        self.hands.write(&review.path, "scribble", "x");
        let packed = self.pack_up(None).await?;
        ensure(packed.is_empty(), "a review is not saved", &packed)?;
        must(
            self.discard(UnsavedWork::Keep).await,
            "a review is thrown away",
        )?;

        let done = self
            .prepare("finished-item", StartFrom::DefaultBranch)
            .await?;
        self.hands.write(&done.path, "draft", "submitted");
        must(
            self.workspaces
                .save_submitted(&self.place(), Some(&subject()?))
                .await,
            "finished work is submitted",
        )?;
        let packed = self.pack_up(None).await?;
        ensure(
            packed.is_empty(),
            "packing up finished submitted work reports no leftovers",
            &packed,
        )?;
        must(
            self.discard(UnsavedWork::Keep).await,
            "a workspace with only submitted work can be discarded",
        )?;

        let mid_check = self
            .prepare("still-checking", StartFrom::DefaultBranch)
            .await?;
        let mid_item = item("still-checking")?;
        self.hands
            .write(&mid_check.path, "draft", "awaiting checks");
        must(
            self.workspaces
                .save_submitted(&self.place(), Some(&subject()?))
                .await,
            "work awaiting checks is submitted",
        )?;
        let packed = self.pack_up(Some(&mid_item)).await?;
        work_of(&packed)?;
        must(
            self.discard(UnsavedWork::Keep).await,
            "a packed-up workspace awaiting checks can be discarded",
        )?;

        let fresh = self.prepare("leaving", StartFrom::Saved(branch)).await?;
        ensure(
            fresh.leftovers.is_empty()
                && self.hands.read(&fresh.path, "draft").as_deref() == Some("precious"),
            "saved work outlives the workspace, and the next one starts fresh",
            &fresh,
        )?;
        self.hands.write(&fresh.path, "draft", "worthless");
        must(
            self.discard(UnsavedWork::Delete).await,
            "unsaved work is deleted if a person says so",
        )
    }

    async fn the_copy_goes_with_the_last_workspace_unless_it_holds_work(
        &self,
    ) -> Result<(), Breach> {
        let copy = async || {
            must(
                self.workspaces.discard_copy(&self.repo.name).await,
                "the copy of a repo is looked at",
            )
        };
        let used = copy().await?;
        ensure(
            used == SharedCopy::InUse,
            "the copy stays while another plume uses it",
            &used,
        )?;
        let other = Place {
            plume: self.other.clone(),
            repo: self.repo.name.clone(),
        };
        must(
            self.workspaces.discard(&other, UnsavedWork::Keep).await,
            "the other workspace is discarded",
        )?;
        let holding = copy().await?;
        ensure(
            matches!(holding, SharedCopy::HoldsSavedWork(_)),
            "the copy stays while it holds saved work",
            &holding,
        )?;
        let unknown = must(
            RepoName::parse("unheard-of"),
            "the contract's names are valid",
        )?;
        for _ in 0..2 {
            let gone = must(
                self.workspaces.discard_copy(&unknown).await,
                "a copy that is not there can be discarded",
            )?;
            ensure(gone == SharedCopy::Deleted, "there is no copy left", &gone)?;
        }
        Ok(())
    }
}
