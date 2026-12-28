use std::future::Future;

/// A page could not be drawn as a picture.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum DrawError {
    #[error("no browser was found on this machine and none could be fetched: {why}")]
    NoBrowser { why: String },
    #[error("{browser} could not draw the page: {why}")]
    Refused { browser: String, why: String },
}

/// Draws a self-contained page as a picture of the whole page, with scripts and the network off.
/// Implemented over a headless browser in `client/adapters/browser`.
pub trait DesignPictures: Send + Sync {
    /// The PNG of the whole page, found with a browser the machine has or fetches itself.
    fn draw(&self, html: &str) -> impl Future<Output = Result<Vec<u8>, DrawError>> + Send;
}
