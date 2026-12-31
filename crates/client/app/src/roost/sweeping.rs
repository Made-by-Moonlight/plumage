use super::keeper::{Desk, Keeper};
use super::trouble::Trouble;
use crate::{
    Duty, Place, ResourceLimit, RoostPorts, Toolchain, ToolchainVariable, Workspaces as _,
    full_reason,
};

const CACHE_FOLDER: &str = "SCCACHE_DIR";
const CACHE_WRAPPER: &str = "RUSTC_WRAPPER";
const CACHE_PROGRAM: &str = "sccache";

const BUILD_JOBS: &str = "CARGO_BUILD_JOBS";

/// How many times longer than usual work is given while the machine is held to a limit, which is
/// by default half of it.
pub(super) const HELD_BACK_SLOWDOWN: u32 = 2;

/// Tells builds how many cores they have, unless a person set that already.
pub(super) fn with_build_jobs(toolchain: Toolchain, limit: Option<ResourceLimit>) -> Toolchain {
    let Some(limit) = limit else {
        return toolchain;
    };
    if toolchain
        .variables()
        .iter()
        .any(|set| set.name == BUILD_JOBS)
    {
        return toolchain;
    }
    toolchain.with_variables([ToolchainVariable {
        name: BUILD_JOBS.to_owned(),
        value: limit.cores.to_string(),
    }])
}

impl<P: RoostPorts> Desk<P> {
    /// Adds the shared compiler cache to what a person set, which wins where both name a variable.
    pub(super) fn with_shared_cache(&self, toolchain: Toolchain) -> Toolchain {
        let Some(folder) = self.ports.pace().disk.compiler_cache.as_ref() else {
            return toolchain;
        };
        let shared = [
            (CACHE_FOLDER, folder.display().to_string()),
            (CACHE_WRAPPER, CACHE_PROGRAM.to_owned()),
        ];
        let missing: Vec<ToolchainVariable> = shared
            .into_iter()
            .filter(|(name, _)| !toolchain.variables().iter().any(|set| set.name == *name))
            .map(|(name, value)| ToolchainVariable {
                name: name.to_owned(),
                value,
            })
            .collect();
        toolchain.with_variables(missing)
    }
}

impl<P: RoostPorts> Keeper<P> {
    /// Once the plume holds no item, removes the build output its item left, and then the build
    /// output of the oldest workspaces while all of them take more than the limit. A failure is
    /// told to a person and tried again with the next item.
    pub(super) async fn sweep(&mut self) -> Result<(), Trouble> {
        let record = self.ledger.record();
        if !matches!(record.duty, Duty::Free) {
            self.unswept = true;
            return Ok(());
        }
        if !self.unswept {
            return Ok(());
        }
        let mut failures = Vec::new();
        let mut left_alone = Vec::new();
        for repo in self.repos() {
            let place = Place {
                plume: record.setup.plume.clone(),
                repo: repo.name,
            };
            if let Err(error) = self.ports.workspaces().clear_build_output(&place).await {
                failures.push(format!(
                    "build output was not removed: {}",
                    full_reason(&error)
                ));
            }
        }
        let busy = self.busy_places();
        let limit = self.ports.pace().disk.workspace_limit;
        match self.ports.workspaces().trim(limit, &busy).await {
            Ok(trimmed) => {
                if trimmed.failed > 0 {
                    failures.push(format!(
                        "{} workspaces could not be cleaned",
                        trimmed.failed
                    ));
                }
                for stranger in trimmed.strangers {
                    left_alone.push(format!(
                        "{} is not Plumage's and was left alone, it takes {} bytes",
                        stranger.path.display(),
                        stranger.size
                    ));
                }
            }
            Err(error) => failures.push(format!(
                "old build output was not removed: {}",
                full_reason(&error)
            )),
        }
        self.unswept = !failures.is_empty();
        failures.extend(left_alone);
        self.ledger.change(|record| {
            for notice in failures {
                if !record.notices.contains(&notice) {
                    record.notices.push(notice);
                }
            }
        })?;
        Ok(())
    }

    /// The workspaces of items that plumes are still working on, or that await their checks.
    fn busy_places(&self) -> Vec<Place> {
        let known = self.known_plumes();
        known
            .into_iter()
            .filter_map(|other| {
                let (_, repo) = other.duty.holding()?;
                Some(Place {
                    plume: other.setup.plume.clone(),
                    repo: repo.clone(),
                })
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use std::num::{NonZeroU32, NonZeroU64};

    use super::with_build_jobs;
    use crate::{ResourceLimit, Toolchain, ToolchainVariable};

    fn limit(cores: u32) -> ResourceLimit {
        ResourceLimit {
            cores: NonZeroU32::new(cores).unwrap(),
            memory_mib: NonZeroU64::new(1024).unwrap(),
        }
    }

    fn jobs(toolchain: &Toolchain) -> Vec<&str> {
        toolchain
            .variables()
            .iter()
            .filter(|set| set.name == "CARGO_BUILD_JOBS")
            .map(|set| set.value.as_str())
            .collect()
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
