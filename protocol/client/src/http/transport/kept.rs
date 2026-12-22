//! One HTTPS connection for the requests that follow each other in a launch, instead of a TCP
//! and a TLS handshake (two round trips and two signatures) for each.
//!
//! Only towards a host whose answers say how long it keeps an idle connection
//! (`Keep-Alive: timeout=<seconds>`); every other host is asked to close after each answer, as
//! before. The pinned certificate was checked when the connection opened, and the connection
//! is only used by a request with the same TLS configuration. Sessions are never resumed.

use std::io::{ErrorKind, Write};
use std::net::TcpStream;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use rustls::ClientConfig;

use super::super::Error;
use super::super::wire::{Head, Reader, read_body, read_final_head};
use super::{
    Abort, Cancel, Deadline, Host, Request, Response, TlsStream, connect_with_cancels, handshake,
    head_on, io_tls_error, socket, write_timeout,
};

/// The longest a connection waits for the next request: a launch's follow each other at once.
const IDLE: Duration = Duration::from_secs(4);

/// A host that said it keeps connections.
struct Keeping {
    host: Host,
    port: u16,
    certificate: Vec<u8>,
    /// How long an idle connection may wait for a request.
    idle: Duration,
}

impl Keeping {
    fn is(&self, host: &Host, port: u16, certificate: &[u8]) -> bool {
        self.host == *host && self.port == port && self.certificate == certificate
    }
}

static KEEPING: Mutex<Vec<Keeping>> = Mutex::new(Vec::new());

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// How long a connection to this host may wait for a request, once one of its answers said so.
pub(crate) fn idle_time(host: &Host, port: u16, certificate: &[u8]) -> Option<Duration> {
    lock(&KEEPING)
        .iter()
        .find(|keeping| keeping.is(host, port, certificate))
        .map(|keeping| keeping.idle)
}

/// Notes what an answer says about keeping connections; one without the header takes it back.
pub(crate) fn learn(host: &Host, port: u16, certificate: &[u8], response: &Response) {
    let idle = response.header("Keep-Alive").and_then(idle_of);
    let mut keeping = lock(&KEEPING);
    keeping.retain(|known| !known.is(host, port, certificate));
    if let Some(idle) = idle {
        keeping.push(Keeping {
            host: host.clone(),
            port,
            certificate: certificate.to_vec(),
            idle,
        });
    }
}

/// Half of the host's `timeout=<seconds>`, so a request never meets the host closing it.
fn idle_of(keep_alive: &str) -> Option<Duration> {
    let seconds: u32 = keep_alive
        .split(',')
        .find_map(|part| part.trim().strip_prefix("timeout="))?
        .parse()
        .ok()?;
    (seconds > 0).then(|| (Duration::from_secs(seconds.into()) / 2).min(IDLE))
}

/// A client's idle connection, if it has one.
#[derive(Default)]
pub(crate) struct Kept(Mutex<Option<Connection>>);

struct Connection {
    stream: TlsStream,
    port: u16,
    tls: Arc<ClientConfig>,
    /// When it is too old for another request.
    until: Instant,
}

/// Whether a request may leave its connection open for the next one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum After {
    /// Keep it this long. Such a request only reads, so it goes again on a new connection
    /// when a kept one fails.
    Keep(Duration),
    /// The host closes it after the answer. The request goes once, whatever happens.
    Close,
}

impl Kept {
    /// Closes an idle connection.
    pub(crate) fn clear(&self) {
        *lock(&self.0) = None;
    }

    /// The idle connection for `request`, if it still answers for it.
    fn take(&self, request: &Request<'_>, tls: &Arc<ClientConfig>) -> Option<Connection> {
        let kept = lock(&self.0).take()?;
        (kept.port == request.port
            && Arc::ptr_eq(&kept.tls, tls)
            && Instant::now() < kept.until
            && quiet(&kept.stream.sock.socket))
        .then_some(kept)
    }

    /// A GET over the idle connection, or a new one.
    pub(crate) fn get(
        &self,
        request: &Request<'_>,
        tls: &Arc<ClientConfig>,
        cancel: &Cancel,
        after: After,
    ) -> Result<Response, Error> {
        let deadline = request
            .timeouts
            .read
            .map(|read| Instant::now() + request.timeouts.connect.saturating_add(read));
        if let Some(mut kept) = self.take(request, tls) {
            kept.stream.sock.start(request, deadline)?;
            match exchange(&mut kept.stream, request, cancel, after) {
                Err(Error::Cancelled) => return Err(Error::Cancelled),
                Err(_) if after != After::Close => {}
                answered => return self.answered(answered, kept, after),
            }
        }
        let mut connection = Connection {
            stream: open(request, tls, cancel, deadline)?,
            port: request.port,
            tls: tls.clone(),
            until: Instant::now(),
        };
        let answered = exchange(&mut connection.stream, request, cancel, after);
        self.answered(answered, connection, after)
    }

    /// Keeps `connection` when the answer left it usable.
    fn answered(
        &self,
        answered: Result<(Response, bool), Error>,
        mut connection: Connection,
        after: After,
    ) -> Result<Response, Error> {
        let (response, reusable) = answered?;
        if let After::Keep(idle) = after
            && reusable
        {
            connection.until = Instant::now() + idle;
            *lock(&self.0) = Some(connection);
        }
        Ok(response)
    }
}

/// Whether nothing arrived on an idle connection: a host that closed it, or bytes no request
/// asked for, make it useless.
fn quiet(socket: &TcpStream) -> bool {
    if socket.set_nonblocking(true).is_err() {
        return false;
    }
    let nothing = matches!(socket.peek(&mut [0]), Err(e) if e.kind() == ErrorKind::WouldBlock);
    socket.set_nonblocking(false).is_ok() && nothing
}

fn open(
    request: &Request<'_>,
    tls: &Arc<ClientConfig>,
    cancel: &Cancel,
    deadline: Option<Instant>,
) -> Result<TlsStream, Error> {
    if cancel.is_cancelled() {
        return Err(Error::Cancelled);
    }
    let result = connect_with_cancels(
        request.host,
        request.port,
        request.timeouts.connect,
        deadline,
        &[cancel],
    )
    .and_then(|tcp| {
        let abort = Abort::new(&tcp)?;
        let id = cancel.register(&abort)?;
        let deadline = deadline.map_or(Deadline::None, Deadline::At);
        let opened = socket(
            request,
            tcp,
            abort,
            deadline,
            Some(write_timeout(request)),
            None,
        )
        .and_then(|(tcp, peer)| handshake(tls, request.host, peer, tcp));
        cancel.unregister(id);
        opened
    });
    cancelled_or(result, cancel)
}

/// Sends `request` and reads its answer, and whether the connection takes another one.
fn exchange(
    stream: &mut TlsStream,
    request: &Request<'_>,
    cancel: &Cancel,
    after: After,
) -> Result<(Response, bool), Error> {
    let connection = match after {
        After::Keep(_) => "keep-alive",
        After::Close => "close",
    };
    let head = head_on(connection, "GET", request, &[], None)?;
    let id = cancel.register(&stream.sock.abort)?;
    let result = (|| -> Result<(Response, bool), Error> {
        stream.write_all(head.as_bytes()).map_err(io_tls_error)?;
        stream.flush().map_err(io_tls_error)?;
        let mut reader = Reader {
            stream: &mut *stream,
            buffer: Vec::new(),
            eof: false,
        };
        let head = read_final_head(&mut reader)?;
        let framed = stays_open(&head);
        let body = read_body(&mut reader, &head, request.body_limit)?;
        let whole = framed && reader.buffer.is_empty() && !reader.eof;
        let reusable = whole
            && stream.conn.process_new_packets().is_ok_and(|state| {
                !state.peer_has_closed() && state.plaintext_bytes_to_read() == 0
            });
        Ok((head.into_response(body), reusable))
    })();
    cancel.unregister(id);
    cancelled_or(result, cancel)
}

/// Whether the answer ends without the connection ending, and the host does not close it.
fn stays_open(head: &Head) -> bool {
    let closes = head
        .header("Connection")
        .is_some_and(|value| value.to_ascii_lowercase().contains("close"));
    let framed = matches!(head.status, 204 | 304)
        || head.header("Content-Length").is_some()
        || head
            .header("Transfer-Encoding")
            .is_some_and(|value| value.eq_ignore_ascii_case("chunked"));
    !closes && framed
}

fn cancelled_or<T>(result: Result<T, Error>, cancel: &Cancel) -> Result<T, Error> {
    match result {
        Err(_) if cancel.is_cancelled() => Err(Error::Cancelled),
        other => other,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_host_says_how_long_it_keeps_a_connection() {
        for (header, idle) in [
            ("timeout=10", Some(4000)),
            ("timeout=5, max=100", Some(2500)),
            ("max=100, timeout=2", Some(1000)),
            ("timeout=0", None),
            ("timeout=-3", None),
            ("max=100", None),
            ("", None),
        ] {
            assert_eq!(idle_of(header), idle.map(Duration::from_millis), "{header}");
        }
    }

    #[test]
    fn only_a_framed_answer_that_does_not_close_leaves_the_connection_open() {
        for (head, open) in [
            ("Content-Length: 3", true),
            ("Transfer-Encoding: chunked", true),
            ("Content-Length: 3\r\nConnection: close", false),
            ("Content-Length: 3\r\nConnection: Close", false),
            ("Content-Type: text/xml", false),
        ] {
            let raw = format!("HTTP/1.1 200 OK\r\n{head}\r\n\r\n");
            let mut bytes = raw.as_bytes();
            let mut reader = Reader {
                stream: &mut bytes,
                buffer: Vec::new(),
                eof: false,
            };
            assert_eq!(
                stays_open(&read_final_head(&mut reader).unwrap()),
                open,
                "{head}"
            );
        }
    }
}
