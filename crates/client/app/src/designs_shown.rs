use plumage_kernel::{ChatMessage, DesignVersion, Preview, ProjectId};

use crate::{ProjectApi, ProjectApiError};

/// One version of a design as a person sees it in the thread.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShownDesign {
    pub version: DesignVersion,
    /// Its picture, or why there is none. Not set while no roost has drawn it yet.
    pub preview: Option<Preview>,
}

impl ShownDesign {
    /// Whether the reply `message` made this version.
    pub fn made_in(&self, message: &ChatMessage) -> bool {
        self.version.by == message.by && self.version.at == message.at
    }
}

/// Every version of every design of the project, earlier ones too, each with its preview if it
/// has one.
pub async fn show_designs<A: ProjectApi>(
    api: &A,
    project: &ProjectId,
) -> Result<Vec<ShownDesign>, ProjectApiError> {
    let versions = api.list_designs(project).await?;
    let previewed = api.list_previewed(project).await?;
    let mut shown = Vec::with_capacity(versions.len());
    for version in versions {
        let has_preview = previewed
            .iter()
            .any(|made| made.name == version.name && made.version == version.version);
        let preview = if has_preview {
            Some(
                api.read_design_preview(project, &version.name, version.version)
                    .await?
                    .preview,
            )
        } else {
            None
        };
        shown.push(ShownDesign { version, preview });
    }
    Ok(shown)
}
