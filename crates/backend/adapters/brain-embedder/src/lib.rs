use std::future::Future;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use model2vec_rs::model::StaticModel;
use plumage_backend_app::{Embedder, EmbedderError};
use plumage_kernel::Fault;
use tokio::process::Command;

pub const MODEL_REPO: &str = "minishlab/potion-retrieval-32M";
const MODEL_FILES: [&str; 3] = ["config.json", "tokenizer.json", "model.safetensors"];

#[derive(Debug, thiserror::Error)]
pub enum ModelError {
    #[error("cannot start curl to fetch the model")]
    CurlNotStarted(#[source] std::io::Error),
    #[error("curl could not fetch {file} of the model: {stderr}")]
    FetchFailed { file: &'static str, stderr: String },
    #[error("cannot create the model folder {0}")]
    FolderNotCreated(PathBuf, #[source] std::io::Error),
    #[error("the model in {dir} cannot be loaded: {reason}")]
    NotLoaded { dir: PathBuf, reason: String },
}

#[derive(Debug, thiserror::Error)]
#[error("embedding task ended without an answer")]
struct TaskLost(#[source] tokio::task::JoinError);
pub async fn fetch_model(dir: &Path) -> Result<(), ModelError> {
    tokio::fs::create_dir_all(dir)
        .await
        .map_err(|source| ModelError::FolderNotCreated(dir.to_owned(), source))?;
    for file in MODEL_FILES {
        let target = dir.join(file);
        if tokio::fs::try_exists(&target).await.unwrap_or(false) {
            continue;
        }
        let partial = dir.join(format!("{file}.part"));
        let url = format!("https://huggingface.co/{MODEL_REPO}/resolve/main/{file}");
        let done = Command::new("curl")
            .args([
                "--fail",
                "--silent",
                "--show-error",
                "--location",
                "--output",
            ])
            .arg(&partial)
            .arg(&url)
            .output()
            .await
            .map_err(ModelError::CurlNotStarted)?;
        if !done.status.success() {
            return Err(ModelError::FetchFailed {
                file,
                stderr: String::from_utf8_lossy(&done.stderr).trim().to_owned(),
            });
        }
        tokio::fs::rename(&partial, &target)
            .await
            .map_err(|source| ModelError::FolderNotCreated(dir.to_owned(), source))?;
    }
    Ok(())
}
#[derive(Clone)]
pub struct Model2VecEmbedder {
    model: Arc<StaticModel>,
}

impl Model2VecEmbedder {
    pub fn load(dir: &Path) -> Result<Self, ModelError> {
        StaticModel::from_pretrained(dir, None, None, None)
            .map(|model| Self {
                model: Arc::new(model),
            })
            .map_err(|error| ModelError::NotLoaded {
                dir: dir.to_owned(),
                reason: format!("{error:#}"),
            })
    }
}

impl Embedder for Model2VecEmbedder {
    fn embed(
        &self,
        texts: &[String],
    ) -> impl Future<Output = Result<Vec<Vec<f32>>, EmbedderError>> + Send {
        let model = Arc::clone(&self.model);
        let texts = texts.to_vec();
        async move {
            tokio::task::spawn_blocking(move || model.encode(&texts))
                .await
                .map_err(|error| EmbedderError::Unavailable(Fault::new(TaskLost(error))))
        }
    }
}
