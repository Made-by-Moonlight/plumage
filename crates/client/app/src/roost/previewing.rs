use plumage_kernel::{
    ChatImage, DesignPreview, DesignVersion, Line, Preview, PreviewFailure, ProjectId,
};

use super::keeper::Keeper;
use crate::{DesignPictures as _, ProjectApi as _, RoostPorts};

impl<P: RoostPorts> Keeper<P> {
    /// Draws a picture of each design version in any project that has none yet, and keeps it on
    /// the server; where it cannot, keeps why, so the failure shows instead of the picture.
    pub(super) async fn draw_previews(&self) {
        let projects = self.ports.projects();
        let Ok(listed) = projects.list_projects(false).await else {
            return;
        };
        for open in listed.projects {
            let id = open.project.id;
            let Ok(versions) = projects.list_designs(&id).await else {
                continue;
            };
            let Ok(done) = projects.list_previewed(&id).await else {
                continue;
            };
            for version in versions {
                let drawn = done
                    .iter()
                    .any(|have| have.name == version.name && have.version == version.version);
                if !drawn && !self.draw_one(&id, &version).await {
                    return;
                }
            }
        }
    }

    async fn draw_one(&self, project: &ProjectId, version: &DesignVersion) -> bool {
        let projects = self.ports.projects();
        let Ok(kept) = projects
            .read_design(project, &version.name, version.version)
            .await
        else {
            return true;
        };
        let preview = match self.ports.pictures().draw(&kept.html).await {
            Ok(bytes) => picture_or_failure(project, &version.name, version.version, bytes),
            Err(error) => failure(project, &version.name, version.version, &error.to_string()),
        };
        projects
            .keep_design_preview(project, &preview)
            .await
            .is_ok()
    }
}

fn picture_or_failure(
    project: &ProjectId,
    name: &Line,
    version: u32,
    bytes: Vec<u8>,
) -> DesignPreview {
    match ChatImage::parse(name.as_str(), bytes) {
        Ok(picture) => DesignPreview {
            name: name.clone(),
            version,
            preview: Preview::Picture(picture),
        },
        Err(error) => failure(
            project,
            name,
            version,
            &format!("the browser's picture cannot be kept: {error}"),
        ),
    }
}

fn failure(project: &ProjectId, name: &Line, version: u32, reason: &str) -> DesignPreview {
    DesignPreview {
        name: name.clone(),
        version,
        preview: Preview::Failed(PreviewFailure::new(project, name, version, reason)),
    }
}
