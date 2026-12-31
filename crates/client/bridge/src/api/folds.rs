use plumage_client_app::{ThreadFolds, full_reason};
use plumage_client_records::FoldFile;

use super::runtime;
use super::updates::plumage_home;

pub struct FoldsFailure {
    pub reason: String,
}

fn failed(reason: String) -> FoldsFailure {
    FoldsFailure { reason }
}

fn file() -> Result<FoldFile, FoldsFailure> {
    plumage_home()
        .map(|home| FoldFile::in_home(&home))
        .ok_or_else(|| failed("there is no home folder for Plumage".to_owned()))
}

fn block_on<T>(work: impl Future<Output = T>) -> Result<T, FoldsFailure> {
    let runtime =
        runtime().map_err(|_unstartable| failed("the app has no async runtime".to_owned()))?;
    Ok(runtime.block_on(work))
}

pub fn folded_threads(project: &str) -> Result<Vec<String>, FoldsFailure> {
    let file = file()?;
    block_on(file.folded(project))?.map_err(|error| failed(full_reason(&error)))
}

pub fn fold_thread(project: &str, work: &str, folded: bool) -> Result<(), FoldsFailure> {
    let file = file()?;
    block_on(file.fold(project, work, folded))?.map_err(|error| failed(full_reason(&error)))
}
