mod http;
mod pages;
mod sign;
mod state;
#[cfg(test)]
mod tests;
mod trouble;

use std::collections::BTreeMap;
use std::fmt;
use std::path::PathBuf;

use plumage_backend_app::{
    Brain, BrainStore, BrainStoreError, Clock, Edit, Freshness, Overlap, Written,
};
use plumage_backend_domain::{render_page, settle};
use plumage_kernel::{EntryName, UnixMillis};
use tokio::sync::Mutex;

use crate::http::{Request, Response, send};
use crate::sign::{Signer, sha256_hex};
use crate::state::{State, parse_manifest, render_manifest};
use crate::trouble::Trouble;

const MOST_ATTEMPTS: usize = 5;
const MANIFEST: &str = "manifest";
const SYNCED_AT: &str = ".plumage-synced-at";

#[derive(Clone, PartialEq, Eq)]
pub struct Secret(pub String);

impl fmt::Debug for Secret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Secret(..)")
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct S3BrainPlace {
    pub dir: PathBuf,
    pub endpoint: String,
    pub bucket: String,
    pub prefix: String,
    pub region: String,
    pub access_key: String,
    pub secret_key: Secret,
}

#[derive(Debug)]
pub struct S3Brain<C> {
    place: S3BrainPlace,
    clock: C,
    working: Mutex<()>,
}

enum Manifest {
    Unchanged,
    Found {
        etag: Option<String>,
        pages: BTreeMap<EntryName, String>,
    },
}

impl<C: Clock> S3Brain<C> {
    pub fn new(place: S3BrainPlace, clock: C) -> Self {
        Self {
            place,
            clock,
            working: Mutex::new(()),
        }
    }

    async fn call(
        &self,
        method: &'static str,
        key: &str,
        headers: Vec<(&'static str, String)>,
        body: Vec<u8>,
    ) -> Result<Response, Trouble> {
        let place = &self.place;
        let path = format!("/{}/{}{key}", place.bucket, place.prefix);
        let signer = Signer {
            access_key: &place.access_key,
            secret_key: &place.secret_key.0,
            region: &place.region,
        };
        let now = self.clock.now();
        let authorization = signer
            .authorization(method, &path, &place.endpoint, now, &body)
            .map_err(Trouble::Signing)?;
        let mut all = vec![
            ("x-amz-date", sign::stamps(now).0),
            ("x-amz-content-sha256", sha256_hex(&body)),
            ("Authorization", authorization),
        ];
        all.extend(headers);
        let request = Request {
            method,
            path: &sign::escape(&path),
            headers: all,
            body,
        };
        send(&place.endpoint, &request).await
    }

    fn failed(method: &'static str, key: &str, response: &Response) -> Trouble {
        Trouble::Status {
            method,
            path: key.to_owned(),
            status: response.status,
        }
    }

    async fn manifest(&self, known: Option<&str>) -> Result<Manifest, Trouble> {
        let headers = known
            .map(|etag| vec![("If-None-Match", etag.to_owned())])
            .unwrap_or_default();
        let response = self.call("GET", MANIFEST, headers, Vec::new()).await?;
        match response.status {
            304 => Ok(Manifest::Unchanged),
            404 => Ok(Manifest::Found {
                etag: None,
                pages: BTreeMap::new(),
            }),
            200 => Ok(Manifest::Found {
                etag: response.etag,
                pages: parse_manifest(&String::from_utf8_lossy(&response.body))?,
            }),
            _ => Err(Self::failed("GET", MANIFEST, &response)),
        }
    }

    async fn fetch_page(&self, name: &EntryName) -> Result<Option<Response>, Trouble> {
        let key = format!("{name}.md");
        let response = self.call("GET", &key, Vec::new(), Vec::new()).await?;
        match response.status {
            200 => Ok(Some(response)),
            404 => Ok(None),
            _ => Err(Self::failed("GET", &key, &response)),
        }
    }

    async fn record_sync(&self) -> Result<Freshness, Trouble> {
        let now: UnixMillis = self.clock.now();
        let path = self.place.dir.join(SYNCED_AT);
        tokio::fs::write(&path, now.get().to_string())
            .await
            .map_err(|error| Trouble::io("record the sync in", &path, error))?;
        Ok(Freshness::Synced(now))
    }

    async fn freshness(&self) -> Freshness {
        match tokio::fs::read_to_string(self.place.dir.join(SYNCED_AT)).await {
            Ok(text) => text.trim().parse().map_or(Freshness::NeverSynced, |at| {
                Freshness::Synced(UnixMillis::new(at))
            }),
            Err(_) => Freshness::NeverSynced,
        }
    }

    async fn sync_now(&self) -> Result<Freshness, Trouble> {
        let dir = &self.place.dir;
        let mut state = State::load(dir).await?;
        let Manifest::Found {
            etag,
            pages: remote,
        } = self.manifest(state.manifest_etag.as_deref()).await?
        else {
            return self.record_sync().await;
        };
        for (name, page_etag) in &remote {
            if state.pages.get(name) == Some(page_etag) {
                continue;
            }
            let Some(response) = self.fetch_page(name).await? else {
                continue;
            };
            let path = pages::path_of(dir, name);
            tokio::fs::create_dir_all(dir)
                .await
                .map_err(|error| Trouble::io("create", dir, error))?;
            tokio::fs::write(&path, &response.body)
                .await
                .map_err(|error| Trouble::io("write", &path, error))?;
            state.pages.insert(
                name.clone(),
                response.etag.unwrap_or_else(|| page_etag.clone()),
            );
        }
        let gone: Vec<EntryName> = state
            .pages
            .keys()
            .filter(|name| !remote.contains_key(*name))
            .cloned()
            .collect();
        for name in gone {
            let path = pages::path_of(dir, &name);
            tokio::fs::remove_file(&path)
                .await
                .map_err(|error| Trouble::io("remove", &path, error))?;
            state.pages.remove(&name);
        }
        state.manifest_etag = etag;
        state.save(dir).await?;
        self.record_sync().await
    }

    async fn list_in_manifest(&self, name: &EntryName, etag: &str) -> Result<(), Trouble> {
        for _ in 0..MOST_ATTEMPTS {
            let (known, mut listed) = match self.manifest(None).await? {
                Manifest::Found { etag, pages } => (etag, pages),
                Manifest::Unchanged => (None, BTreeMap::new()),
            };
            listed.insert(name.clone(), etag.to_owned());
            let condition = match known {
                Some(known) => ("If-Match", known),
                None => ("If-None-Match", "*".to_owned()),
            };
            let response = self
                .call(
                    "PUT",
                    MANIFEST,
                    vec![condition],
                    render_manifest(&listed).into_bytes(),
                )
                .await?;
            match response.status {
                200 | 201 | 204 => return Ok(()),
                409 | 412 => {}
                _ => return Err(Self::failed("PUT", MANIFEST, &response)),
            }
        }
        Err(Trouble::KeptChanging)
    }

    async fn write_now(&self, edit: &Edit) -> Result<Written, Trouble> {
        let dir = &self.place.dir;
        self.sync_now().await?;
        let key = format!("{}.md", edit.name);
        for _ in 0..MOST_ATTEMPTS {
            let mut state = State::load(dir).await?;
            let current = pages::page(dir, &edit.name).await?.and_then(Result::ok);
            let settled = settle(edit.base.as_ref(), &edit.entry, current.as_ref());
            let condition = match state.pages.get(&edit.name) {
                Some(etag) => ("If-Match", etag.clone()),
                None => ("If-None-Match", "*".to_owned()),
            };
            let body = render_page(&settled.entry).into_bytes();
            let response = self
                .call("PUT", &key, vec![condition], body.clone())
                .await?;
            match response.status {
                200 | 201 | 204 => {}
                409 | 412 => {
                    self.sync_now().await?;
                    continue;
                }
                _ => return Err(Self::failed("PUT", &key, &response)),
            }
            let etag = response.etag.unwrap_or_else(|| sha256_hex(&body));
            let path = pages::path_of(dir, &edit.name);
            tokio::fs::create_dir_all(dir)
                .await
                .map_err(|error| Trouble::io("create", dir, error))?;
            tokio::fs::write(&path, &body)
                .await
                .map_err(|error| Trouble::io("write", &path, error))?;
            state.pages.insert(edit.name.clone(), etag.clone());
            state.save(dir).await?;
            self.list_in_manifest(&edit.name, &etag).await?;
            let overlap = (!settled.overlaps.is_empty()).then(|| Overlap {
                name: edit.name.clone(),
                fields: settled.overlaps,
            });
            return Ok(Written {
                entry: settled.entry,
                overlap,
            });
        }
        Err(Trouble::KeptChanging)
    }
}

impl<C: Clock> BrainStore for S3Brain<C> {
    async fn brain(&self) -> Result<Brain, BrainStoreError> {
        Ok(Brain {
            entries: pages::pages(&self.place.dir)
                .await
                .map_err(Trouble::unavailable)?,
            freshness: self.freshness().await,
        })
    }

    async fn sync(&self) -> Result<Freshness, BrainStoreError> {
        let _working = self.working.lock().await;
        self.sync_now().await.map_err(Trouble::into_store_error)
    }

    async fn write(&self, edit: &Edit) -> Result<Written, BrainStoreError> {
        let _working = self.working.lock().await;
        self.write_now(edit)
            .await
            .map_err(Trouble::into_store_error)
    }
}
