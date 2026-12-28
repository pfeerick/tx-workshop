// SPDX-License-Identifier: GPL-3.0-or-later

//! Downloads a file, without a user interface. Only the addresses that the
//! callers give are opened, and only when a person asked for it.

use std::io::{Read, Write};
use std::ops::ControlFlow;
use std::sync::Arc;
use std::time::Duration;

use ureq::ResponseExt;
use ureq::http::{HeaderMap, StatusCode, header};

/// A server that sends nothing for this long is given up on. A slow one isn't.
const SILENCE_LIMIT: Duration = Duration::from_secs(30);
const PIECE: usize = 64 * 1024;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("the download was cancelled")]
    Cancelled,
    /// The server has no such file. The address may be out of date.
    #[error("{0} doesn't exist")]
    NotThere(String),
    #[error("the file is larger than expected")]
    TooLarge,
    #[error("the download stopped after {received} of {expected} bytes")]
    Incomplete { received: u64, expected: u64 },
    #[error("{0}")]
    Http(#[from] ureq::Error),
    /// Reading from the server or writing the file failed.
    #[error("{0}")]
    Io(#[from] std::io::Error),
}

/// How far a download is, in bytes. The server may not say how long the file is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Progress {
    pub received: u64,
    pub expected: Option<u64>,
}

/// What to get, and what to refuse.
#[derive(Clone, Debug)]
pub struct Request<'a> {
    pub address: &'a str,
    /// More bytes than this are an error.
    pub limit: u64,
    /// The [`Received::tag`] of a copy that is there already. If the server
    /// still has the same file, it isn't sent again.
    pub unless_tag: Option<&'a str>,
}

/// What the server said about a file that it sent.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Received {
    pub bytes: u64,
    /// The server's name for this version of the file.
    pub tag: Option<String>,
    /// When the file was last changed, in the server's words.
    pub changed: Option<String>,
    /// The addresses that the first one led to, in order. The last is where the
    /// file came from.
    pub redirects: Vec<String>,
}

/// Gets a file and writes it to `to`, or returns `None` if it is still the one
/// that [`Request::unless_tag`] names. Blocks, and calls `progress` before it
/// starts and then often; to cancel, return `Break` from it. It isn't called while
/// waiting for the server to answer, which can take half a minute or longer. What
/// was written until then is of no use after an error.
pub fn fetch(
    request: &Request,
    to: &mut dyn Write,
    progress: &mut dyn FnMut(Progress) -> ControlFlow<()>,
) -> Result<Option<Received>, Error> {
    fetch_from(request, to, progress, true)
}

/// A `progress` for [`fetch`] that only asks whether the file is still the same,
/// and doesn't get it. If it isn't the same, `fetch` returns [`Error::Cancelled`].
pub fn only_ask() -> impl FnMut(Progress) -> ControlFlow<()> {
    // The first call comes before the server has answered.
    let mut is_asked = false;
    move |_| match std::mem::replace(&mut is_asked, true) {
        true => ControlFlow::Break(()),
        false => ControlFlow::Continue(()),
    }
}

fn fetch_from(
    request: &Request,
    to: &mut dyn Write,
    progress: &mut dyn FnMut(Progress) -> ControlFlow<()>,
    https_only: bool,
) -> Result<Option<Received>, Error> {
    let start = Progress {
        received: 0,
        expected: None,
    };
    if progress(start).is_break() {
        return Err(Error::Cancelled);
    }
    let mut call = agent(https_only).get(request.address);
    if let Some(tag) = request.unless_tag {
        call = call.header(header::IF_NONE_MATCH, tag);
    }
    let mut response = match call.call() {
        Err(ureq::Error::StatusCode(404)) => {
            return Err(Error::NotThere(request.address.to_owned()));
        }
        response => response?,
    };
    if response.status() == StatusCode::NOT_MODIFIED {
        return Ok(None);
    }
    let headers = response.headers();
    let expected: Option<u64> =
        text(headers, header::CONTENT_LENGTH).and_then(|length| length.parse().ok());
    if expected.is_some_and(|expected| expected > request.limit) {
        return Err(Error::TooLarge);
    }
    let history = response.get_redirect_history().unwrap_or_default();
    let mut received = Received {
        bytes: 0,
        tag: text(headers, header::ETAG),
        changed: text(headers, header::LAST_MODIFIED),
        redirects: history.iter().skip(1).map(|uri| uri.to_string()).collect(),
    };
    let mut body = response.body_mut().as_reader();
    let mut piece = vec![0; PIECE];
    loop {
        let so_far = Progress {
            received: received.bytes,
            expected,
        };
        if progress(so_far).is_break() {
            return Err(Error::Cancelled);
        }
        let length = body.read(&mut piece)?;
        if length == 0 {
            break;
        }
        received.bytes += length as u64;
        if received.bytes > request.limit {
            return Err(Error::TooLarge);
        }
        to.write_all(&piece[..length])?;
    }
    match expected {
        Some(expected) if expected != received.bytes => Err(Error::Incomplete {
            received: received.bytes,
            expected,
        }),
        _ => Ok(Some(received)),
    }
}

fn text(headers: &HeaderMap, name: header::HeaderName) -> Option<String> {
    Some(headers.get(name)?.to_str().ok()?.to_owned())
}

fn agent(https_only: bool) -> ureq::Agent {
    ureq::Agent::config_builder()
        .https_only(https_only)
        .timeout_connect(Some(SILENCE_LIMIT))
        .timeout_per_read(Some(SILENCE_LIMIT))
        .save_redirect_history(true)
        // Nothing here names the person or their computer.
        .user_agent("tx-workshop")
        .tls_config(
            ureq::tls::TlsConfig::builder()
                .unversioned_rustls_crypto_provider(Arc::new(
                    rustls::crypto::aws_lc_rs::default_provider(),
                ))
                .root_certs(ureq::tls::RootCerts::PlatformVerifier)
                .build(),
        )
        .build()
        .into()
}

#[cfg(test)]
mod tests {
    use std::io::{BufRead, BufReader};
    use std::net::TcpListener;

    use super::*;

    /// Answers one request after another with `answers`, and returns the
    /// address and the requests' lines.
    fn server(answers: Vec<String>) -> (String, std::thread::JoinHandle<Vec<String>>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = format!("http://{}", listener.local_addr().unwrap());
        let host = address.clone();
        let requests = std::thread::spawn(move || {
            let answer = |answer: String| {
                let (mut stream, _) = listener.accept().unwrap();
                let lines = BufReader::new(stream.try_clone().unwrap()).lines();
                let request: Vec<String> = (lines
                    .map(Result::unwrap)
                    .take_while(|line| !line.is_empty()))
                .collect();
                stream
                    .write_all(answer.replace("HOST", &host).as_bytes())
                    .unwrap();
                request.join("\n").to_lowercase()
            };
            answers.into_iter().map(answer).collect()
        });
        (address, requests)
    }

    fn get(
        address: &str,
        limit: u64,
        tag: Option<&str>,
    ) -> (Result<Option<Received>, Error>, Vec<u8>) {
        let request = Request {
            address,
            limit,
            unless_tag: tag,
        };
        let mut bytes = Vec::new();
        let result = fetch_from(
            &request,
            &mut bytes,
            &mut |_| ControlFlow::Continue(()),
            false,
        );
        (result, bytes)
    }

    const HELLO: &str = "HTTP/1.1 200 OK\r\nETag: \"one\"\r\nLast-Modified: today\r\n\
                         Content-Length: 5\r\nConnection: close\r\n\r\nhello";

    #[test]
    fn follows_redirects_and_says_what_it_got() {
        let moved = "HTTP/1.1 302 Found\r\nLocation: HOST/v1/file\r\nContent-Length: 0\r\n\
                     Connection: close\r\n\r\n";
        let (address, requests) = server(vec![moved.into(), HELLO.into()]);
        let (result, bytes) = get(&format!("{address}/latest/file"), 5, None);
        assert_eq!(bytes, b"hello");
        let received = result.unwrap().unwrap();
        assert_eq!(
            received,
            Received {
                bytes: 5,
                tag: Some("\"one\"".into()),
                changed: Some("today".into()),
                redirects: vec![format!("{address}/v1/file")],
            }
        );
        let requests = requests.join().unwrap();
        assert!(requests[0].starts_with("get /latest/file"));
        assert!(requests[0].contains("user-agent: tx-workshop"));
    }

    #[test]
    fn doesnt_get_the_same_file_twice() {
        let same = "HTTP/1.1 304 Not Modified\r\nConnection: close\r\n\r\n";
        let (address, requests) = server(vec![same.into()]);
        let (result, bytes) = get(&address, 5, Some("\"one\""));
        assert_eq!(result.unwrap(), None);
        assert!(bytes.is_empty());
        assert!(requests.join().unwrap()[0].contains("if-none-match: \"one\""));
    }

    #[test]
    fn asks_without_getting_the_file() {
        let (address, requests) = server(vec![HELLO.into()]);
        let request = Request {
            address: &address,
            limit: 5,
            unless_tag: Some("\"old\""),
        };
        let mut bytes = Vec::new();
        let result = fetch_from(&request, &mut bytes, &mut only_ask(), false);
        assert!(matches!(result, Err(Error::Cancelled)) && bytes.is_empty());
        // The server was asked.
        assert_eq!(requests.join().unwrap().len(), 1);
    }

    #[test]
    fn refuses_files_that_are_missing_cut_off_or_too_large() {
        let missing = "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
        let cut_off = HELLO.replace("Length: 5", "Length: 9");
        let unknown_length = HELLO.replace("Content-Length: 5\r\n", "");
        let (address, requests) = server(vec![
            missing.into(),
            cut_off,
            HELLO.into(),
            unknown_length.clone(),
            unknown_length,
        ]);
        assert!(matches!(get(&address, 9, None).0, Err(Error::NotThere(_))));
        assert!(get(&address, 9, None).0.is_err());
        let (result, bytes) = get(&address, 4, None);
        assert!(matches!(result, Err(Error::TooLarge)) && bytes.is_empty());
        assert!(matches!(get(&address, 4, None).0, Err(Error::TooLarge)));
        assert_eq!(get(&address, 5, None).0.unwrap().unwrap().bytes, 5);
        requests.join().unwrap();
    }

    #[test]
    fn can_be_cancelled_and_refuses_plain_http() {
        let (address, requests) = server(vec![HELLO.into()]);
        let request = Request {
            address: &address,
            limit: 5,
            unless_tag: None,
        };
        let mut bytes = Vec::new();
        // Before it asks the server, and after the answer has begun.
        for calls in [0, 1] {
            let mut left = calls;
            let mut stop = |_| {
                left -= 1;
                if left < 0 {
                    ControlFlow::Break(())
                } else {
                    ControlFlow::Continue(())
                }
            };
            let result = fetch_from(&request, &mut bytes, &mut stop, false);
            assert!(matches!(result, Err(Error::Cancelled)) && bytes.is_empty());
        }
        assert_eq!(requests.join().unwrap().len(), 1);
        let mut go_on = |_| ControlFlow::Continue(());
        assert!(fetch(&request, &mut bytes, &mut go_on).is_err_and(|error| {
            // Without trying to connect, as nobody answers any more.
            matches!(error, Error::Http(ureq::Error::RequireHttpsOnly(_)))
        }));
    }
}
