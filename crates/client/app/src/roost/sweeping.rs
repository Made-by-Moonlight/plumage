use std::sync::{Mutex, PoisonError};
use std::time::Duration;

use super::keeper::{Desk, Keeper};
use super::roster::Known;
use super::trouble::Trouble;
use crate::{
    CleanError, Clock as _, DiskSpace, Doing, Duty, Place, PlumeRecord, ResourceLimit, RoostPorts,
    Toolchain, ToolchainVariable, Workspaces as _, full_reason,
};
use plumage_kernel::RepoName;

const CACHE_FOLDER: &str = "SCCACHE_DIR";
const CACHE_WRAPPER: &str = "RUSTC_WRAPPER";
const CACHE_PROGRAM: &str = "sccache";

const BUILD_JOBS: &str = "CARGO_BUILD_JOBS";
const DEBUG_INFO: [&str; 2] = ["CARGO_PROFILE_DEV_DEBUG", "CARGO_PROFILE_TEST_DEBUG"];
/// Leaves out the debug information. Symbols stay, so a panic still names where it was raised, but
/// a backtrace loses file and line. Line tables alone still took most of the saving's space.
const NO_DEBUG_INFO: &str = "0";

pub(super) const BUILD_OUTPUT_KEPT: &str = "build output was not removed";
pub(super) const CHECKS_FOLDER_KEPT: &str = "the folder its checks ran in was not removed";
pub(super) const READS_KEPT: &str = "the repos it read were not removed";

/// What a notice about a clean-up that failed says, naming the repo whose folder it was.
pub(super) fn not_removed(what: &str, repo: &RepoName, why: &str) -> String {
    format!("{what} in {repo}: {why}")
}

/// Drops the notices of earlier clean-ups of the same place, once one went through.
pub(super) fn removed(record: &mut PlumeRecord, what: &str, repo: &RepoName) {
    let about = format!("{what} in {repo}: ");
    record.notices.retain(|notice| !notice.starts_with(&about));
}

/// How many times longer than usual work is given while the machine is held to a limit, which is
/// by default half of it.
pub(super) const HELD_BACK_SLOWDOWN: u32 = 2;

/// Sets the variables a person has not set in the toolchain, which wins where both name one.
fn unless_set(
    toolchain: Toolchain,
    defaults: impl IntoIterator<Item = (&'static str, String)>,
) -> Toolchain {
    let missing: Vec<ToolchainVariable> = defaults
        .into_iter()
        .filter(|(name, _)| !toolchain.variables().iter().any(|set| set.name == *name))
        .map(|(name, value)| ToolchainVariable {
            name: name.to_owned(),
            value,
        })
        .collect();
    toolchain.with_variables(missing)
}

/// Keeps builds from writing debug information that only a debugger reads, unless a person set how
/// much to keep. Plumes and checks read panics and backtraces; they do not step through programs.
pub(super) fn with_debug_info(toolchain: Toolchain) -> Toolchain {
    unless_set(
        toolchain,
        DEBUG_INFO.map(|name| (name, NO_DEBUG_INFO.to_owned())),
    )
}

/// Tells builds how many cores they have, unless a person set that already.
pub(super) fn with_build_jobs(toolchain: Toolchain, limit: Option<ResourceLimit>) -> Toolchain {
    let Some(limit) = limit else {
        return toolchain;
    };
    unless_set(toolchain, [(BUILD_JOBS, limit.cores.to_string())])
}

impl<P: RoostPorts> Desk<P> {
    /// Adds the shared compiler cache to what a person set, which wins where both name a variable.
    pub(super) fn with_shared_cache(&self, toolchain: Toolchain) -> Toolchain {
        let Some(folder) = self.ports.pace().disk.compiler_cache.as_ref() else {
            return toolchain;
        };
        unless_set(
            toolchain,
            [
                (CACHE_FOLDER, folder.display().to_string()),
                (CACHE_WRAPPER, CACHE_PROGRAM.to_owned()),
            ],
        )
    }
}

impl<P: RoostPorts> Keeper<P> {
    /// Once the plume holds no item, removes the build output its item left, and then the build
    /// output of the oldest workspaces while all of them take more than the limit. A failure is
    /// told to a person and tried again with the next item.
    ///
    /// Returns how long to wait if the disk is too full to start anything.
    pub(super) async fn sweep(&mut self) -> Result<Option<Duration>, Trouble> {
        if matches!(self.ledger.record().duty, Duty::Free)
            && self.ledger.status().doing.is_at_work()
        {
            self.ledger.show(Doing::LookingForWork);
        }
        self.clear_after_work().await?;
        Ok(self.hold_for_room().await)
    }

    async fn clear_after_work(&mut self) -> Result<(), Trouble> {
        let record = self.ledger.record();
        if !matches!(record.duty, Duty::Free) {
            self.unswept = true;
            return Ok(());
        }
        if !self.unswept {
            return Ok(());
        }
        let mut failures = Vec::new();
        let mut cleared = Vec::new();
        for repo in self.repos() {
            let place = Place {
                plume: record.setup.plume.clone(),
                repo: repo.name.clone(),
            };
            match self.ports.workspaces().clear_build_output(&place).await {
                Ok(()) => cleared.push(repo.name),
                Err(error) => failures.push(not_removed(
                    BUILD_OUTPUT_KEPT,
                    &repo.name,
                    &full_reason(&error),
                )),
            }
        }
        let tidied = tidy(&*self.ports, &self.known, None).await;
        self.unswept = !failures.is_empty() || tidied.is_err();
        let all_cleared = failures.is_empty();
        self.ledger.change(|record| {
            for repo in &cleared {
                removed(record, BUILD_OUTPUT_KEPT, repo);
            }
            if all_cleared {
                let earlier = format!("{BUILD_OUTPUT_KEPT}: ");
                record
                    .notices
                    .retain(|notice| !notice.starts_with(&earlier));
            }
            for notice in failures {
                if !record.notices.contains(&notice) {
                    record.notices.push(notice);
                }
            }
        })?;
        Ok(())
    }

    /// Holds the plume back while less than a tenth of the disk is free even after everything that
    /// can go has gone, and says why. Returns how long to wait before looking again.
    pub(super) async fn hold_for_room(&mut self) -> Option<Duration> {
        let disk = &self.ports.pace().disk;
        let (part, limit) = (disk.least_free_part, disk.workspace_limit);
        let Ok(space) = self.ports.workspaces().disk_space().await else {
            return None;
        };
        let short = |space: DiskSpace| space.free.saturating_mul(part) < space.total;
        if !short(space) {
            self.known().short_of_room = None;
            return None;
        }
        let tidied = tidy(&*self.ports, &self.known, Some(0)).await;
        let space = match tidied {
            Ok(()) => self.ports.workspaces().disk_space().await.unwrap_or(space),
            Err(_) => space,
        };
        if !short(space) {
            self.known().short_of_room = None;
            return None;
        }
        let why = format!(
            "less than a tenth of the disk is free ({} of {} bytes) and no build output is left to remove, so no new work starts; workspaces may take {limit} bytes",
            space.free, space.total
        );
        let wait = self.ask.step();
        self.known().short_of_room = Some(why.clone());
        self.ledger.show(Doing::Held {
            why,
            until: self.ports.clock().now().plus(wait),
        });
        Some(wait)
    }
}

/// Removes build output from the workspaces of plumes that hold no item, oldest first, while all
/// of them take more than `limit` bytes, which is the roost's limit unless one is given. What a
/// cleaning finds is kept for the roost's status and advice.
pub(super) async fn tidy<P: RoostPorts>(
    ports: &P,
    known: &Mutex<Known<P>>,
    limit: Option<u64>,
) -> Result<(), CleanError> {
    let busy = known
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .busy_places();
    let allowed = ports.pace().disk.workspace_limit;
    let trimmed = ports
        .workspaces()
        .trim(limit.unwrap_or(allowed), &busy)
        .await;
    let mut known = known.lock().unwrap_or_else(PoisonError::into_inner);
    match trimmed {
        Ok(trimmed) => {
            known.cleaned(&trimmed, allowed, ports.clock().now());
            Ok(())
        }
        Err(error) => {
            known.could_not_clean(&full_reason(&error));
            Err(error)
        }
    }
}

#[cfg(test)]
mod tests {
    use std::num::{NonZeroU32, NonZeroU64};

    use super::{with_build_jobs, with_debug_info};
    use crate::{ResourceLimit, Toolchain, ToolchainVariable};

    fn limit(cores: u32) -> ResourceLimit {
        ResourceLimit {
            cores: NonZeroU32::new(cores).unwrap(),
            memory_mib: NonZeroU64::new(1024).unwrap(),
        }
    }

    fn jobs(toolchain: &Toolchain) -> Vec<&str> {
        values_of(toolchain, "CARGO_BUILD_JOBS")
    }

    fn values_of<'a>(toolchain: &'a Toolchain, name: &str) -> Vec<&'a str> {
        toolchain
            .variables()
            .iter()
            .filter(|set| set.name == name)
            .map(|set| set.value.as_str())
            .collect()
    }

    fn said(name: &str, value: &str) -> Toolchain {
        Toolchain::default().with_variables([ToolchainVariable {
            name: name.to_owned(),
            value: value.to_owned(),
        }])
    }

    #[test]
    fn builds_leave_out_debug_info_unless_a_person_said_how_much_to_keep() {
        let told = with_debug_info(Toolchain::default());
        assert_eq!(values_of(&told, "CARGO_PROFILE_DEV_DEBUG"), ["0"]);
        assert_eq!(values_of(&told, "CARGO_PROFILE_TEST_DEBUG"), ["0"]);
        let kept = with_debug_info(said("CARGO_PROFILE_TEST_DEBUG", "2"));
        assert_eq!(values_of(&kept, "CARGO_PROFILE_TEST_DEBUG"), ["2"]);
        assert_eq!(values_of(&kept, "CARGO_PROFILE_DEV_DEBUG"), ["0"]);
    }

    #[test]
    fn builds_are_told_how_many_cores_they_have_unless_a_person_said_otherwise() {
        let told = with_build_jobs(Toolchain::default(), Some(limit(6)));
        assert_eq!(jobs(&told), ["6"]);
        let said = Toolchain::default().with_variables([ToolchainVariable {
            name: "CARGO_BUILD_JOBS".to_owned(),
            value: "2".to_owned(),
        }]);
        assert_eq!(jobs(&with_build_jobs(said, Some(limit(6)))), ["2"]);
        assert_eq!(jobs(&with_build_jobs(Toolchain::default(), None)).len(), 0);
    }
}
