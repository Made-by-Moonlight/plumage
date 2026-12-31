use std::future::Future;
use std::pin::Pin;
use std::task::{Context, Poll};
use std::time::Duration;

use plumage_protocol::board::v1 as pb;
use tokio::sync::watch;
use tokio::time::{Instant, interval_at};
use tokio_stream::StreamExt;
use tokio_stream::wrappers::{IntervalStream, WatchStream};
use tonic::codegen::http::{Request, Response};
use tower::{Layer, Service};

const LAPSE_CHECK: Duration = Duration::from_secs(30);
const READS: [&str; 4] = ["List", "Get", "Watch", "Read"];

pub type Watching =
    Pin<Box<dyn tokio_stream::Stream<Item = Result<pb::WatchBoardResponse, tonic::Status>> + Send>>;

#[derive(Clone)]
pub struct Changes {
    sender: watch::Sender<u64>,
}

impl Changes {
    pub fn new() -> Self {
        Self {
            sender: watch::Sender::new(0),
        }
    }

    pub fn announce(&self) {
        self.sender
            .send_modify(|count| *count = count.wrapping_add(1));
    }

    pub fn watch(&self) -> Watching {
        let changed = WatchStream::new(self.sender.subscribe()).map(|_| ());
        let lapses =
            IntervalStream::new(interval_at(Instant::now() + LAPSE_CHECK, LAPSE_CHECK)).map(|_| ());
        Box::pin(
            changed
                .merge(lapses)
                .map(|()| Ok(pb::WatchBoardResponse {})),
        )
    }
}

impl Default for Changes {
    fn default() -> Self {
        Self::new()
    }
}

fn alters(path: &str) -> bool {
    let method = path.rsplit('/').next().unwrap_or_default();
    !READS.iter().any(|read| method.starts_with(read))
}

#[derive(Clone)]
pub struct Announcing {
    changes: Changes,
}

impl Announcing {
    pub fn new(changes: Changes) -> Self {
        Self { changes }
    }
}

impl<S> Layer<S> for Announcing {
    type Service = Announce<S>;

    fn layer(&self, inner: S) -> Self::Service {
        Announce {
            inner,
            changes: self.changes.clone(),
        }
    }
}

#[derive(Clone)]
pub struct Announce<S> {
    inner: S,
    changes: Changes,
}

impl<S, In, Out> Service<Request<In>> for Announce<S>
where
    S: Service<Request<In>, Response = Response<Out>> + Clone + Send + 'static,
    S::Future: Send + 'static,
    In: Send + 'static,
{
    type Response = S::Response;
    type Error = S::Error;
    type Future = Pin<Box<dyn Future<Output = Result<Self::Response, Self::Error>> + Send>>;

    fn poll_ready(&mut self, context: &mut Context<'_>) -> Poll<Result<(), Self::Error>> {
        self.inner.poll_ready(context)
    }

    fn call(&mut self, request: Request<In>) -> Self::Future {
        let ready = self.inner.clone();
        let mut inner = std::mem::replace(&mut self.inner, ready);
        let changes = self.changes.clone();
        let announces = alters(request.uri().path());
        Box::pin(async move {
            let response = inner.call(request).await;
            if announces {
                changes.announce();
            }
            response
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_do_not_announce() {
        assert!(!alters("/plumage.board.v1.BoardService/ListItems"));
        assert!(!alters("/plumage.board.v1.BoardService/GetItem"));
        assert!(!alters("/plumage.board.v1.BoardService/WatchBoard"));
        assert!(!alters("/plumage.project.v1.ProjectService/ListProjects"));
    }

    #[test]
    fn everything_else_announces() {
        assert!(alters("/plumage.board.v1.BoardService/AddItem"));
        assert!(alters("/plumage.project.v1.ProjectService/SayInProject"));
    }
}
