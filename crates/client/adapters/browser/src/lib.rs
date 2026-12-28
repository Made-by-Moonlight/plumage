mod crop;
mod fetch;
mod find;
mod run;
#[cfg(test)]
mod tests;

use std::ffi::OsString;
use std::future::Future;
use std::path::PathBuf;
use std::sync::Arc;

use plumage_client_app::{DesignPictures, DrawError};
use tokio::sync::Mutex;

pub use find::Browser;
pub use run::Isolation;

#[derive(Debug, Clone)]
pub struct Browsers {
    cache: PathBuf,
    path: Option<OsString>,
    applications: Vec<PathBuf>,
    fetching: Arc<Mutex<()>>,
}

impl Browsers {
    pub fn new(cache: PathBuf, path: Option<OsString>, applications: Vec<PathBuf>) -> Self {
        Self {
            cache,
            path,
            applications,
            fetching: Arc::new(Mutex::new(())),
        }
    }

    async fn browser(&self) -> Result<Browser, DrawError> {
        if let Some(found) = find::installed(self.path.as_deref(), &self.applications)
            .or_else(|| find::fetched(&self.cache))
        {
            return Ok(found);
        }
        let _one_at_a_time = self.fetching.lock().await;
        fetch::fetch(&self.cache, self.path.as_deref())
            .await
            .map_err(|error| DrawError::NoBrowser {
                why: error.to_string(),
            })
    }
}

impl DesignPictures for Browsers {
    fn draw(&self, html: &str) -> impl Future<Output = Result<Vec<u8>, DrawError>> + Send {
        let html = html.to_owned();
        async move {
            let browser = self.browser().await?;
            let isolation = Isolation::of_this_machine(self.path.as_deref());
            run::render(&browser, &isolation, &html)
                .await
                .map_err(|error| DrawError::Refused {
                    browser: browser.name,
                    why: error.to_string(),
                })
        }
    }
}
