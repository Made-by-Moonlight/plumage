use super::keeper::Keeper;
use super::trouble::Trouble;
use crate::{Duty, Place, RoostPorts, Toolchain, ToolchainVariable, Workspaces as _, full_reason};

const CACHE_FOLDER: &str = "SCCACHE_DIR";
const CACHE_WRAPPER: &str = "RUSTC_WRAPPER";
const CACHE_PROGRAM: &str = "sccache";

impl<P: RoostPorts> Keeper<P> {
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
        if let Err(error) = self.ports.workspaces().trim(limit, &busy).await {
            failures.push(format!(
                "old build output was not removed: {}",
                full_reason(&error)
            ));
        }
        self.unswept = !failures.is_empty();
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
