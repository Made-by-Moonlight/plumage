use std::collections::BTreeSet;

use plumage_backend_domain::Item;
use plumage_kernel::{DesignWait, GateKind, ProjectId, awaiting_sign_off};

use crate::{ChatStore, ItemStoreError};

/// The designs that the given items wait for and whose latest version a person has dealt with: a
/// design drawn again since its sign-off is not in it until it is signed off again. A project
/// without the design sign-off gate holds nothing for it, so all the designs its items wait for
/// count as signed off.
pub(crate) async fn signed_off_designs<'a, S: ChatStore>(
    store: &S,
    items: impl IntoIterator<Item = &'a Item>,
) -> Result<BTreeSet<DesignWait>, ItemStoreError> {
    let waits: BTreeSet<DesignWait> = items
        .into_iter()
        .filter_map(|item| item.links.design.clone())
        .collect();
    let projects: BTreeSet<ProjectId> = waits.iter().map(|wait| wait.project.clone()).collect();
    let mut signed = BTreeSet::new();
    for project in projects {
        let gate_removed = store
            .merge_gates(&project)
            .await?
            .is_some_and(|gates| !gates.has(GateKind::DesignSignOff));
        if gate_removed {
            signed.extend(waits.iter().filter(|wait| wait.project == project).cloned());
            continue;
        }
        let sign_offs = store.sign_offs(&project).await?;
        let versions = store.designs(&project).await?;
        let waiting = awaiting_sign_off(&versions, &sign_offs);
        for sign_off in sign_offs {
            if waiting.iter().all(|newest| newest.name != sign_off.name) {
                signed.insert(DesignWait {
                    project: project.clone(),
                    name: sign_off.name,
                });
            }
        }
    }
    Ok(signed)
}
