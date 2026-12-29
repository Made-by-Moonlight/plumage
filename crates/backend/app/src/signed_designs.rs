use std::collections::BTreeSet;

use plumage_backend_domain::Item;
use plumage_kernel::{DesignWait, ProjectId};

use crate::{ChatStore, ItemStoreError};

/// The designs that the given items wait for and that have a signed-off version.
pub(crate) async fn signed_off_designs<'a, S: ChatStore>(
    store: &S,
    items: impl IntoIterator<Item = &'a Item>,
) -> Result<BTreeSet<DesignWait>, ItemStoreError> {
    let projects: BTreeSet<ProjectId> = items
        .into_iter()
        .filter_map(|item| item.links.design.as_ref())
        .map(|wait| wait.project.clone())
        .collect();
    let mut signed = BTreeSet::new();
    for project in projects {
        for sign_off in store.sign_offs(&project).await? {
            signed.insert(DesignWait {
                project: project.clone(),
                name: sign_off.name,
            });
        }
    }
    Ok(signed)
}
