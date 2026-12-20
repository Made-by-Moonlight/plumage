use std::collections::BTreeMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use plumage_backend_app::{BrainStore, BrainStoreError, Freshness};
use plumage_backend_testing::FixedClock;
use plumage_backend_testing::brain_store_contract::{self, edit, entry, name};
use plumage_kernel::{Tag, UnixMillis};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::task::JoinHandle;

use crate::{S3Brain, S3BrainPlace, Secret};

#[derive(Default)]
struct Bucket {
    objects: Mutex<BTreeMap<String, (Vec<u8>, String)>>,
    versions: AtomicUsize,
    reject_puts: AtomicUsize,
    log: Mutex<Vec<String>>,
    unsigned: AtomicUsize,
}

impl Bucket {
    fn objects(&self) -> std::sync::MutexGuard<'_, BTreeMap<String, (Vec<u8>, String)>> {
        self.objects.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn log(&self) -> Vec<String> {
        self.log
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    fn answer(&self, request: &Parsed) -> (u16, Vec<(String, String)>, Vec<u8>) {
        let mut objects = self.objects();
        let held = objects.get(&request.path).cloned();
        let etag_header = |etag: &str| vec![("ETag".to_owned(), etag.to_owned())];
        match request.method.as_str() {
            "GET" => match held {
                None => (404, Vec::new(), Vec::new()),
                Some((_, etag)) if request.header("if-none-match") == Some(etag.as_str()) => {
                    (304, etag_header(&etag), Vec::new())
                }
                Some((body, etag)) => (200, etag_header(&etag), body),
            },
            "PUT" => {
                let refused = self
                    .reject_puts
                    .try_update(Ordering::SeqCst, Ordering::SeqCst, |left| {
                        left.checked_sub(1)
                    })
                    .is_ok();
                let conflict = match (request.header("if-match"), request.header("if-none-match")) {
                    (Some(wanted), _) => {
                        held.as_ref().map(|(_, etag)| etag.as_str()) != Some(wanted)
                    }
                    (None, Some("*")) => held.is_some(),
                    (None, _) => false,
                };
                if refused || conflict {
                    return (412, Vec::new(), Vec::new());
                }
                let version = self.versions.fetch_add(1, Ordering::SeqCst) + 1;
                let etag = format!("\"v{version}\"");
                objects.insert(request.path.clone(), (request.body.clone(), etag.clone()));
                (200, etag_header(&etag), Vec::new())
            }
            _ => (405, Vec::new(), Vec::new()),
        }
    }
}

struct Parsed {
    method: String,
    path: String,
    headers: Vec<(String, String)>,
    body: Vec<u8>,
}

impl Parsed {
    fn header(&self, wanted: &str) -> Option<&str> {
        self.headers
            .iter()
            .find_map(|(name, value)| (name == wanted).then_some(value.as_str()))
    }
}

async fn more(stream: &mut TcpStream, chunk: &mut [u8]) -> Option<usize> {
    let Ok(read) = stream.read(chunk).await else {
        return None;
    };
    Some(read)
}

async fn read_request(stream: &mut TcpStream) -> Option<Parsed> {
    let mut raw = Vec::new();
    let mut chunk = [0_u8; 4096];
    let split = loop {
        if let Some(at) = raw.windows(4).position(|window| window == b"\r\n\r\n") {
            break at;
        }
        let read = more(stream, &mut chunk).await?;
        if read == 0 {
            return None;
        }
        raw.extend_from_slice(&chunk[..read]);
    };
    let head = String::from_utf8_lossy(&raw[..split]).into_owned();
    let mut lines = head.lines();
    let mut first = lines.next()?.split_whitespace();
    let (method, path) = (first.next()?.to_owned(), first.next()?.to_owned());
    let headers: Vec<(String, String)> = lines
        .filter_map(|line| {
            let (name, value) = line.split_once(':')?;
            Some((name.trim().to_ascii_lowercase(), value.trim().to_owned()))
        })
        .collect();
    let length = headers
        .iter()
        .find_map(|(name, value)| (name == "content-length").then(|| value.parse::<usize>()))?;
    let Ok(length) = length else {
        return None;
    };
    let mut body = raw[split + 4..].to_vec();
    while body.len() < length {
        let read = more(stream, &mut chunk).await?;
        if read == 0 {
            return None;
        }
        body.extend_from_slice(&chunk[..read]);
    }
    Some(Parsed {
        method,
        path,
        headers,
        body,
    })
}

async fn serve(bucket: Arc<Bucket>, mut stream: TcpStream) {
    let Some(request) = read_request(&mut stream).await else {
        return;
    };
    let signed = request
        .header("authorization")
        .is_some_and(|value| value.starts_with("AWS4-HMAC-SHA256 Credential=AK/"));
    if !signed {
        bucket.unsigned.fetch_add(1, Ordering::SeqCst);
    }
    let (status, headers, body) = bucket.answer(&request);
    bucket
        .log
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .push(format!("{} {} {status}", request.method, request.path));
    let mut lines = vec![
        format!("HTTP/1.1 {status} Whatever"),
        format!("Content-Length: {}", body.len()),
        "Connection: close".to_owned(),
    ];
    lines.extend(
        headers
            .iter()
            .map(|(name, value)| format!("{name}: {value}")),
    );
    let head = format!("{}\r\n\r\n", lines.join("\r\n"));
    let _written = stream.write_all(head.as_bytes()).await;
    let _written = stream.write_all(&body).await;
    let _closed = stream.shutdown().await;
}

struct Server {
    endpoint: String,
    bucket: Arc<Bucket>,
    accepting: JoinHandle<()>,
}

impl Server {
    async fn start() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let endpoint = listener.local_addr().unwrap().to_string();
        let bucket = Arc::new(Bucket::default());
        let shared = Arc::clone(&bucket);
        let accepting = tokio::spawn(async move {
            while let Ok((stream, _)) = listener.accept().await {
                tokio::spawn(serve(Arc::clone(&shared), stream));
            }
        });
        Self {
            endpoint,
            bucket,
            accepting,
        }
    }

    fn stop(&self) {
        self.accepting.abort();
    }

    fn roost(&self, dir: &std::path::Path, at: i64) -> S3Brain<FixedClock> {
        let place = S3BrainPlace {
            dir: dir.to_owned(),
            endpoint: self.endpoint.clone(),
            bucket: "brain".to_owned(),
            prefix: "plumage/".to_owned(),
            region: "us-east-1".to_owned(),
            access_key: "AK".to_owned(),
            secret_key: Secret("secret".to_owned()),
        };
        S3Brain::new(place, FixedClock::at(UnixMillis::new(at)))
    }
}

#[tokio::test]
async fn keeps_the_brain_store_contract() {
    let server = Server::start().await;
    let dir = tempfile::tempdir().unwrap();
    let store = server.roost(dir.path(), 1_000);
    assert_eq!(brain_store_contract::run(&store).await, Ok(()));
    assert_eq!(server.bucket.unsigned.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn a_page_in_the_bucket_is_a_markdown_file_a_wiki_renders() {
    let server = Server::start().await;
    let dir = tempfile::tempdir().unwrap();
    let store = server.roost(dir.path(), 1_000);
    let page = name("tokens-rotate").unwrap();
    store
        .write(&edit(&page, None, entry("Tokens rotate weekly.").unwrap()).unwrap())
        .await
        .unwrap();
    let objects = server.bucket.objects();
    let (body, _) = &objects["/brain/plumage/tokens-rotate.md"];
    let text = String::from_utf8(body.clone()).unwrap();
    assert!(text.starts_with("---\nkind: decision\nrepos:\n"));
    assert!(text.ends_with("---\n\nTokens rotate weekly.\n\nSee also: [[token-store]]\n"));
    let manifest = String::from_utf8(objects["/brain/plumage/manifest"].0.clone()).unwrap();
    assert!(manifest.starts_with("tokens-rotate\t\"v"));
}

#[tokio::test]
async fn a_sync_that_finds_nothing_new_is_one_conditional_request() {
    let server = Server::start().await;
    let (first, second) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let writer = server.roost(first.path(), 1_000);
    let reader = server.roost(second.path(), 2_000);
    let page = name("shared").unwrap();
    writer
        .write(&edit(&page, None, entry("Shared.").unwrap()).unwrap())
        .await
        .unwrap();
    reader.sync().await.unwrap();
    assert_eq!(reader.brain().await.unwrap().entries.len(), 1);
    let before = server.bucket.log().len();
    assert_eq!(
        reader.sync().await.unwrap(),
        Freshness::Synced(UnixMillis::new(2_000))
    );
    let idle = server.bucket.log()[before..].to_vec();
    assert_eq!(idle, ["GET /brain/plumage/manifest 304"]);
}

#[tokio::test]
async fn edits_from_two_roosts_are_rebased_or_kept_in_both_wordings() {
    let server = Server::start().await;
    let (first, second) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let one = server.roost(first.path(), 1_000);
    let two = server.roost(second.path(), 1_000);
    let page = name("shared").unwrap();
    let base = entry("Tokens rotate.").unwrap();
    one.write(&edit(&page, None, base.clone()).unwrap())
        .await
        .unwrap();
    two.sync().await.unwrap();
    let mut tagged = base.clone();
    tagged.tags.push(Tag::parse("ui").unwrap());
    one.write(&edit(&page, Some(&base), tagged).unwrap())
        .await
        .unwrap();
    server.bucket.reject_puts.store(1, Ordering::SeqCst);
    let rebased = two
        .write(&edit(&page, Some(&base), entry("Tokens rotate daily.").unwrap()).unwrap())
        .await
        .unwrap();
    assert!(rebased.overlap.is_none());
    assert_eq!(rebased.entry.tags.len(), 2);
    let clash = one
        .write(&edit(&page, Some(&base), entry("Tokens never rotate.").unwrap()).unwrap())
        .await
        .unwrap();
    assert!(clash.overlap.is_some());
    assert!(clash.entry.text.as_str().contains("Tokens rotate daily."));
    assert!(clash.entry.text.as_str().contains("Tokens never rotate."));
    two.sync().await.unwrap();
    let brain = two.brain().await.unwrap();
    assert_eq!(brain.entries[0].entry.as_ref(), Ok(&clash.entry));
}

#[tokio::test]
async fn an_unreachable_server_serves_the_local_copy_and_says_how_old_it_is() {
    let server = Server::start().await;
    let dir = tempfile::tempdir().unwrap();
    let store = server.roost(dir.path(), 7_000);
    store
        .write(&edit(&name("kept").unwrap(), None, entry("Kept.").unwrap()).unwrap())
        .await
        .unwrap();
    server.stop();
    tokio::task::yield_now().await;
    assert!(matches!(
        store.sync().await,
        Err(BrainStoreError::Unreachable(_))
    ));
    let lost = store
        .write(&edit(&name("lost").unwrap(), None, entry("Lost.").unwrap()).unwrap())
        .await;
    assert!(matches!(lost, Err(BrainStoreError::Unreachable(_))));
    let brain = store.brain().await.unwrap();
    assert_eq!(brain.entries.len(), 1);
    assert_eq!(brain.freshness, Freshness::Synced(UnixMillis::new(7_000)));
}

#[tokio::test]
async fn a_new_roost_builds_its_copy_from_the_bucket_and_drops_what_is_gone() {
    let server = Server::start().await;
    let (first, second) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let one = server.roost(first.path(), 1_000);
    one.write(&edit(&name("a-page").unwrap(), None, entry("A.").unwrap()).unwrap())
        .await
        .unwrap();
    let newcomer = server.roost(second.path(), 3_000);
    assert_eq!(
        newcomer.brain().await.unwrap().freshness,
        Freshness::NeverSynced
    );
    newcomer.sync().await.unwrap();
    assert_eq!(newcomer.brain().await.unwrap().entries.len(), 1);
    server.bucket.objects().remove("/brain/plumage/manifest");
    newcomer.sync().await.unwrap();
    assert_eq!(newcomer.brain().await.unwrap().entries.len(), 0);
}

#[test]
fn a_secret_stays_out_of_debug_output() {
    assert_eq!(format!("{:?}", Secret("hunter2".to_owned())), "Secret(..)");
}
