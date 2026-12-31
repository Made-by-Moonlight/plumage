use std::future::Future;

use plumage_kernel::Fault;

#[derive(Debug, thiserror::Error)]
pub enum ThreadFoldsError {
    #[error("the folded threads could not be read")]
    Unreadable(#[source] Fault),
    #[error("the folded threads could not be written")]
    NotWritten(#[source] Fault),
}

/// Which threads of a project's chat a person folded to their header on this machine.
pub trait ThreadFolds: Send + Sync {
    /// The work ids of the folded threads, in no particular order.
    fn folded(
        &self,
        project: &str,
    ) -> impl Future<Output = Result<Vec<String>, ThreadFoldsError>> + Send;

    fn fold(
        &self,
        project: &str,
        work: &str,
        folded: bool,
    ) -> impl Future<Output = Result<(), ThreadFoldsError>> + Send;
}
