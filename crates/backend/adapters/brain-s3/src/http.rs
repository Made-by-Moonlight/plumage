use std::time::Duration;

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::time::timeout;

use crate::trouble::Trouble;

const PATIENCE: Duration = Duration::from_secs(10);

pub struct Request<'a> {
    pub method: &'static str,
    pub path: &'a str,
    pub headers: Vec<(&'static str, String)>,
    pub body: Vec<u8>,
}

pub struct Response {
    pub status: u16,
    pub etag: Option<String>,
    pub body: Vec<u8>,
}

fn not_http(what: &str) -> Trouble {
    Trouble::NotHttp(what.chars().take(80).collect())
}

fn dechunk(mut rest: &[u8]) -> Result<Vec<u8>, Trouble> {
    let mut body = Vec::new();
    loop {
        let Some(at) = rest.windows(2).position(|pair| pair == b"\r\n") else {
            return Err(not_http("a chunk without a size"));
        };
        let size_line = String::from_utf8_lossy(rest.get(..at).unwrap_or_default()).into_owned();
        let size =
            usize::from_str_radix(size_line.split(';').next().unwrap_or_default().trim(), 16)
                .map_err(|bad| not_http(&format!("{size_line}: {bad}")))?;
        rest = rest.get(at + 2..).unwrap_or_default();
        if size == 0 {
            return Ok(body);
        }
        let Some(chunk) = rest.get(..size) else {
            return Err(not_http("a short chunk"));
        };
        body.extend_from_slice(chunk);
        rest = rest.get(size + 2..).unwrap_or_default();
    }
}

fn parse(raw: &[u8]) -> Result<Response, Trouble> {
    let Some(split) = raw.windows(4).position(|window| window == b"\r\n\r\n") else {
        return Err(not_http("no end of headers"));
    };
    let head = String::from_utf8_lossy(raw.get(..split).unwrap_or_default()).into_owned();
    let body = raw.get(split + 4..).unwrap_or_default();
    let mut lines = head.lines();
    let status_line = lines.next().unwrap_or_default();
    let Some(code) = status_line.split_whitespace().nth(1) else {
        return Err(not_http(status_line));
    };
    let status = code
        .parse()
        .map_err(|bad| not_http(&format!("{status_line}: {bad}")))?;
    let header = |wanted: &str| {
        lines.clone().find_map(|line| {
            let (name, value) = line.split_once(':')?;
            name.trim()
                .eq_ignore_ascii_case(wanted)
                .then(|| value.trim().to_owned())
        })
    };
    let chunked =
        header("transfer-encoding").is_some_and(|value| value.eq_ignore_ascii_case("chunked"));
    Ok(Response {
        status,
        etag: header("etag"),
        body: if chunked {
            dechunk(body)?
        } else {
            body.to_vec()
        },
    })
}

async fn exchange(endpoint: &str, request: &Request<'_>) -> Result<Response, Trouble> {
    let mut stream = TcpStream::connect(endpoint)
        .await
        .map_err(Trouble::Network)?;
    let mut lines = vec![
        format!("{} {} HTTP/1.1", request.method, request.path),
        format!("Host: {endpoint}"),
        "Connection: close".to_owned(),
        format!("Content-Length: {}", request.body.len()),
    ];
    lines.extend(
        request
            .headers
            .iter()
            .map(|(name, value)| format!("{name}: {value}")),
    );
    let head = format!("{}\r\n\r\n", lines.join("\r\n"));
    stream
        .write_all(head.as_bytes())
        .await
        .map_err(Trouble::Network)?;
    stream
        .write_all(&request.body)
        .await
        .map_err(Trouble::Network)?;
    let mut raw = Vec::new();
    stream
        .read_to_end(&mut raw)
        .await
        .map_err(Trouble::Network)?;
    parse(&raw)
}

pub async fn send(endpoint: &str, request: &Request<'_>) -> Result<Response, Trouble> {
    timeout(PATIENCE, exchange(endpoint, request))
        .await
        .unwrap_or(Err(Trouble::TimedOut))
}
