use std::fmt;
use std::io;

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use tokio::io::{AsyncBufRead, AsyncBufReadExt, AsyncReadExt, AsyncWrite, AsyncWriteExt};

pub(crate) const MAX_ARGUMENTS: usize = 512 * 1024;
pub(crate) const MAX_REQUEST: usize = 1024 * 1024;
pub(crate) const MAX_REPLY: usize = 16 * 1024 * 1024;

#[derive(Serialize, Deserialize)]
pub(crate) struct Request {
    pub(crate) token: String,
    pub(crate) tool: String,
    pub(crate) arguments: Map<String, Value>,
}

impl fmt::Debug for Request {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Request")
            .field("tool", &self.tool)
            .finish_non_exhaustive()
    }
}

#[derive(Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub(crate) enum Reply {
    Working,
    Answer { text: String, failed: bool },
}

#[derive(Debug, thiserror::Error)]
pub(crate) enum WireError {
    #[error("the other side closed the connection")]
    Closed,
    #[error("the message is too long")]
    TooLong,
    #[error("the message makes no sense")]
    Malformed(#[source] serde_json::Error),
    #[error("the connection broke")]
    Broken(#[source] io::Error),
}

pub(crate) async fn receive<T, R>(from: &mut R, limit: usize) -> Result<T, WireError>
where
    T: for<'de> Deserialize<'de>,
    R: AsyncBufRead + Unpin,
{
    let mut line = Vec::new();
    let most = u64::try_from(limit).unwrap_or(u64::MAX);
    from.take(most)
        .read_until(b'\n', &mut line)
        .await
        .map_err(WireError::Broken)?;
    if line.last() != Some(&b'\n') {
        return Err(if line.len() >= limit {
            WireError::TooLong
        } else {
            WireError::Closed
        });
    }
    serde_json::from_slice(&line).map_err(WireError::Malformed)
}

pub(crate) async fn send<T, W>(to: &mut W, message: &T) -> Result<(), WireError>
where
    T: Serialize,
    W: AsyncWrite + Unpin,
{
    let mut line = serde_json::to_vec(message).map_err(WireError::Malformed)?;
    line.push(b'\n');
    to.write_all(&line).await.map_err(WireError::Broken)?;
    to.flush().await.map_err(WireError::Broken)
}

#[cfg(test)]
mod tests {
    use super::{Reply, WireError, receive, send};

    #[tokio::test]
    async fn a_message_is_one_line() {
        let reply = Reply::Answer {
            text: "two\nlines".to_owned(),
            failed: false,
        };
        let mut bytes = Vec::new();
        send(&mut bytes, &reply).await.unwrap();
        assert_eq!(bytes.split(|byte| *byte == b'\n').count(), 2);
        let read: Reply = receive(&mut bytes.as_slice(), 1024).await.unwrap();
        assert_eq!(read, reply);
    }

    #[tokio::test]
    async fn bad_lines_are_told_apart() {
        let read = async |bytes: &[u8]| receive::<Reply, _>(&mut { bytes }, 8).await;
        assert!(matches!(read(b"").await, Err(WireError::Closed)));
        assert!(matches!(read(b"{\"a").await, Err(WireError::Closed)));
        assert!(matches!(read(b"{}\n").await, Err(WireError::Malformed(_))));
        assert!(matches!(
            read(b"123456789\n").await,
            Err(WireError::TooLong)
        ));
    }
}
