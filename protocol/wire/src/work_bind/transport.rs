//! Framed Work records on one already authenticated TLS connection.
//! The caller owns admission and the connection-loss callback. There is no
//! listener, dialer, automatic reconnect or fallback to a gaming connection.

mod clipboard;
pub use clipboard::ClipboardSend;

use super::{
    Client, Context, Error, REQUEST_LEN, Result, Route, Server, Service,
    framing::{self, FrameError, Peer},
};
use crate::work_clipboard::Revision;
use hmac::Mac;
use rustls::{ClientConnection, ServerConnection, StreamOwned};
use std::{
    collections::BTreeMap,
    io::{self, Read, Write},
    net::{Shutdown, TcpStream},
    sync::Weak,
    time::{Duration, Instant},
};
use subtle::ConstantTimeEq;

/// Bound the entire record, including the length and any TLS control traffic.
/// A peer sending a byte at a time cannot restart the timeout on each read.
pub const MAX_RECORD_TIME: Duration = Duration::from_secs(30);
// Bound socket work even when a large clipboard image is already queued.
// Include TLS control writes, which rustls can perform inside a read.
const POLL_OPERATIONS: usize = 16;
const POLL_BYTES: usize = 64 * 1024;

struct Budget {
    operations: usize,
    bytes: usize,
}

struct Socket {
    tcp: TcpStream,
    until: Instant,
    budget: Option<Budget>,
    first_byte: Option<Instant>,
    last_read: Option<Instant>,
}

impl Socket {
    fn new(tcp: TcpStream, timeout: Duration) -> Result<Self> {
        if timeout.is_zero() || timeout > MAX_RECORD_TIME {
            return Err(Error::Invalid);
        }
        tcp.set_nonblocking(false).map_err(|_| Error::Unavailable)?;
        tcp.set_nodelay(true).map_err(|_| Error::Unavailable)?;
        Ok(Self {
            tcp,
            until: Instant::now(),
            budget: None,
            first_byte: None,
            last_read: None,
        })
    }

    fn start_poll(&mut self) -> Result<()> {
        self.remaining().map_err(|_| Error::Unavailable)?;
        self.tcp
            .set_nonblocking(true)
            .map_err(|_| Error::Unavailable)?;
        self.budget = Some(Budget {
            operations: POLL_OPERATIONS,
            bytes: POLL_BYTES,
        });
        Ok(())
    }

    fn end_poll(&mut self) -> Result<()> {
        self.tcp
            .set_nonblocking(false)
            .map_err(|_| Error::Unavailable)?;
        self.budget = None;
        Ok(())
    }

    fn start_operation(&mut self) -> io::Result<Option<Duration>> {
        let remaining = self.remaining()?;
        if let Some(budget) = &mut self.budget {
            budget.operations = budget
                .operations
                .checked_sub(1)
                .ok_or(io::ErrorKind::WouldBlock)?;
            Ok(None)
        } else {
            Ok(Some(remaining))
        }
    }

    fn remaining(&self) -> io::Result<Duration> {
        self.until
            .checked_duration_since(Instant::now())
            .filter(|t| !t.is_zero())
            .ok_or_else(|| io::ErrorKind::TimedOut.into())
    }
}

impl Read for Socket {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if let Some(remaining) = self.start_operation()? {
            self.tcp.set_read_timeout(Some(remaining))?;
        }
        let n = if let Some(budget) = &mut self.budget {
            if budget.bytes == 0 {
                return Err(io::ErrorKind::WouldBlock.into());
            }
            let take = budget.bytes.min(buf.len());
            let n = self.tcp.read(&mut buf[..take])?;
            budget.bytes -= n;
            n
        } else {
            self.tcp.read(buf)?
        };
        if n != 0 {
            let now = Instant::now();
            self.first_byte.get_or_insert(now);
            self.last_read = Some(now);
        }
        Ok(n)
    }
}

impl Write for Socket {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        if let Some(remaining) = self.start_operation()? {
            self.tcp.set_write_timeout(Some(remaining))?;
        }
        self.tcp.write(buf)
    }
    fn flush(&mut self) -> io::Result<()> {
        self.tcp.flush()
    }
}

impl Drop for Socket {
    fn drop(&mut self) {
        // Never block teardown on pending application data or a TLS alert.
        let _ = self.tcp.shutdown(Shutdown::Both);
    }
}

trait Wire: Read + Write + Send {
    fn socket(&mut self) -> &mut Socket;
    fn buffered(&mut self) -> io::Result<bool>;
    fn write_part(&mut self, frame: &[u8]) -> io::Result<()>;
    fn read_input(&mut self, buf: &mut [u8]) -> io::Result<usize>;
}

impl<C, S> Wire for StreamOwned<C, Socket>
where
    C: Send + std::ops::DerefMut<Target = rustls::ConnectionCommon<S>>,
    Self: Read + Write,
{
    fn socket(&mut self) -> &mut Socket {
        &mut self.sock
    }

    fn write_part(&mut self, frame: &[u8]) -> io::Result<()> {
        // Queue one whole framed piece in rustls before attempting socket
        // I/O. Only backpressure from the socket itself is retryable.
        if !frame.is_empty() {
            self.conn
                .writer()
                .write_all(frame)
                .map_err(|_| io::ErrorKind::WriteZero)?;
        }
        while self.conn.wants_write() {
            if self.conn.write_tls(&mut self.sock)? == 0 {
                return Err(io::ErrorKind::WriteZero.into());
            }
        }
        Ok(())
    }

    fn read_input(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        // StreamOwned normally flushes pending output before a read. If both
        // senders are blocked on full buffers that would strand both readers.
        // Leave the pending write to the next authorized clipboard tick.
        loop {
            match self.conn.reader().read(buf) {
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => {}
                result => return result,
            }
            if self.conn.read_tls(&mut self.sock)? == 0 {
                return Err(io::ErrorKind::UnexpectedEof.into());
            }
            self.conn
                .process_new_packets()
                .map_err(|_| io::ErrorKind::InvalidData)?;
        }
    }

    fn buffered(&mut self) -> io::Result<bool> {
        // A previous read may have decrypted multiple frames at once.
        match self.conn.reader().into_first_chunk() {
            Ok(bytes) => Ok(!bytes.is_empty()),
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => Ok(false),
            Err(e) => Err(e),
        }
    }
}

struct InputOnly<'a>(&'a mut dyn Wire);

impl Read for InputOnly<'_> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.0.read_input(buf)
    }
}

struct Incoming {
    until: Instant,
    clipboard: Option<Revision>,
}

struct Records {
    stream: Box<dyn Wire>,
    sender: Peer,
    generation: u64,
    timeout: Duration,
    pending: Option<[u8; REQUEST_LEN]>,
    decoder: framing::Decoder,
    incoming: Option<Incoming>,
    copies: clipboard::Copies,
}

fn frame_error(error: FrameError) -> Error {
    match error {
        FrameError::Invalid => Error::Invalid,
        FrameError::Closed | FrameError::Io => Error::Unavailable,
    }
}

impl Records {
    fn deadline(&self) -> Option<Instant> {
        self.incoming
            .as_ref()
            .map(|r| r.until)
            .into_iter()
            .chain(self.copies.deadline())
            .min()
    }

    fn write(&mut self, bytes: &[u8]) -> Result<()> {
        // Never block a control message behind a stalled clipboard write or
        // flush that copy without another check of its original authority.
        if self.copies.draining() {
            return Err(Error::Unavailable);
        }
        self.stream.socket().until = self
            .deadline()
            .unwrap_or_else(|| Instant::now() + self.timeout);
        self.stream
            .socket()
            .remaining()
            .map_err(|_| Error::Unavailable)?;
        framing::write(&mut self.stream, self.sender, self.generation, bytes)
            .map_err(frame_error)?;
        // rustls can accept plaintext before the socket reports a failed write.
        self.stream.flush().map_err(|_| Error::Unavailable)?;
        self.stream
            .socket()
            .remaining()
            .map_err(|_| Error::Unavailable)?;
        Ok(())
    }

    fn read(
        &mut self,
        wait: bool,
        clipboard: Option<Revision>,
        route: Option<&Route>,
    ) -> Result<Option<Received<Vec<u8>>>> {
        let peer = match self.sender {
            Peer::Nightjar => Peer::Host,
            Peer::Host => Peer::Nightjar,
        };
        self.copies.observe(clipboard);
        let mut read = self.incoming.take().unwrap_or_else(|| Incoming {
            until: Instant::now() + self.timeout,
            clipboard,
        });
        if read.clipboard != clipboard {
            read.clipboard = None;
        }
        if self.stream.buffered().map_err(|_| Error::Unavailable)? {
            self.stream
                .socket()
                .first_byte
                .get_or_insert_with(Instant::now);
        }
        let socket = self.stream.socket();
        socket.until = self
            .copies
            .deadline()
            .map_or(read.until, |until| read.until.min(until));
        socket.last_read = None;
        socket.remaining().map_err(|_| Error::Unavailable)?;
        if !wait {
            socket.start_poll()?;
        }
        let result = if self.copies.draining() {
            self.decoder.poll_for(
                &mut InputOnly(self.stream.as_mut()),
                peer,
                self.generation,
                route,
            )
        } else {
            self.decoder
                .poll_for(&mut self.stream, peer, self.generation, route)
        };
        let socket = self.stream.socket();
        if !wait {
            socket.end_poll()?;
        }
        let record = result.map_err(frame_error)?;
        if !wait && record.is_none() && socket.first_byte.is_none() {
            return Ok(None); // A quiet socket has no running record deadline.
        }
        socket.remaining().map_err(|_| Error::Unavailable)?;
        let Some(data) = record else {
            if wait {
                return Err(Error::Unavailable);
            }
            self.incoming = Some(read);
            return Ok(None);
        };
        let started = socket.first_byte.take().ok_or(Error::Unavailable)?;
        let last_read = socket.last_read;
        if self.stream.buffered().map_err(|_| Error::Unavailable)? {
            // The next frame is already in rustls. If we only drained
            // buffered bytes this turn, carry forward their original
            // timestamp and any loss of the local clipboard destination.
            let (next, destination) = match last_read {
                Some(at) => (at, clipboard),
                None => (started, read.clipboard),
            };
            self.stream.socket().first_byte = Some(next);
            self.incoming = Some(Incoming {
                until: next + self.timeout,
                clipboard: destination,
            });
        }
        Ok(Some(Received {
            data,
            started,
            clipboard: read.clipboard,
        }))
    }

    // Only one outstanding bind per connection. Already bound channels may
    // continue in either direction while an answer is pending.
    fn request(&mut self, bytes: &[u8]) -> Result<()> {
        if self.pending.is_some() {
            return Err(Error::Conflict);
        }
        self.pending = Some(bytes.try_into().map_err(|_| Error::Invalid)?);
        Ok(())
    }

    fn answer(&mut self, bytes: &[u8]) -> Result<()> {
        let request = self.pending.take().ok_or(Error::Stale)?;
        // Kind, generation, sequence and consent challenge must correlate.
        // The channel adapters also verify the full negotiated grant.
        if bytes.get(..6) != Some(&request[..6])
            || !matches!(bytes.get(7).copied(), Some(1 | super::REFUSED))
            || bytes.get(8..40) != Some(&request[8..40])
        {
            return Err(Error::Stale);
        }
        Ok(())
    }
}

struct Live<B> {
    binding: B,
    context: fn(&B) -> &Context,
    records: Records,
    routes: BTreeMap<Service, Route>,
}

/// A framed message on the current socket. The typed adapter still checks
/// the grant, local consent, nonce and inner authentication before any I/O.
pub enum Delivery {
    Binding(Service, Vec<u8>),
    Data(Route, Vec<u8>),
    Stopped(Route),
    Superseded,
    /// File and video records retain their own selection and lifetime.
    Other(Vec<u8>),
}

/// Local observations for one received record. The destination revision
/// survives only if supplied and unchanged across every poll.
pub struct Received<T> {
    pub data: T,
    pub started: Instant,
    pub clipboard: Option<Revision>,
}

/// A completed step of the private controller loop. The other protocols
/// (file transfers and video subscriptions) use their own typed adapters.
pub enum Event {
    Bound(Route),
    Refused(Service),
    Received(Route),
    Stopped(Route),
    Superseded,
    Other(Vec<u8>),
}

fn accepted(id: Weak<()>, reply: &[u8]) -> Result<Option<Route>> {
    if reply[7] == 1 && Service::from_kind(reply[5]).is_some() {
        return Route::from_reply(id, reply).map(Some);
    }
    Ok(None)
}

/// Retain the weak connection ID for the local disconnect callback. Any I/O
/// failure drops the binding before returning, fencing dependent deliveries
/// even if the callback has not yet run.
pub struct Transport<B> {
    live: Option<Live<B>>,
    id: Weak<()>,
}
pub type ClientTransport = Transport<Client>;
pub type ServerTransport = Transport<Server>;

impl<B> Transport<B> {
    fn attach(
        binding: B,
        id: Weak<()>,
        stream: impl Wire + 'static,
        sender: Peer,
        context: fn(&B) -> &Context,
        timeout: Duration,
    ) -> Self {
        let generation = context(&binding).generation;
        Self {
            live: Some(Live {
                binding,
                context,
                routes: BTreeMap::new(),
                records: Records {
                    stream: Box::new(stream),
                    sender,
                    generation,
                    timeout,
                    pending: None,
                    decoder: framing::Decoder::default(),
                    incoming: None,
                    copies: clipboard::Copies::default(),
                },
            }),
            id,
        }
    }

    pub fn awaiting_reply(&self) -> bool {
        self.live
            .as_ref()
            .is_some_and(|live| live.records.pending.is_some())
    }

    /// Poll by this deadline even when the socket has gone quiet. It covers
    /// incoming records and unfinished clipboard copies in either direction.
    pub fn receive_deadline(&self) -> Option<Instant> {
        self.live.as_ref()?.records.deadline()
    }

    /// Check before reading a local device or invoking a handler, even if
    /// there is no socket activity. Retire the binding on a missed deadline.
    pub fn check_deadline(&mut self) -> Result<()> {
        if self.live.is_none() {
            return Err(Error::Stale);
        }
        if self
            .receive_deadline()
            .is_some_and(|until| Instant::now() >= until)
        {
            self.close();
            return Err(Error::Unavailable);
        }
        Ok(())
    }

    pub fn connection_id(&self) -> Weak<()> {
        self.id.clone()
    }

    pub fn close(&mut self) {
        self.live = None;
    }

    /// Snapshot this handle when registering a callback. Never look up a
    /// replacement by service on behalf of an old callback.
    pub fn route(&self, service: Service) -> Option<&Route> {
        self.live.as_ref()?.routes.get(&service)
    }

    /// Call after retiring local delivery. A delayed local stop must leave a
    /// replacement binding, and the rest of the connection, intact.
    pub fn stop(&mut self, route: &Route) -> Result<()> {
        self.check_deadline()?;
        if self.route(route.service()) != Some(route) {
            return Err(Error::Stale);
        }
        self.run(|live| {
            live.records.copies.retire(route.service())?;
            live.routes.remove(&route.service());
            let record = route.encode((live.context)(&live.binding), live.records.sender)?;
            live.records.write(&record)
        })
    }

    // Taking ownership here also retires the lease if a handler unwinds.
    fn run<T>(&mut self, f: impl FnOnce(&mut Live<B>) -> Result<T>) -> Result<T> {
        let mut live = self.live.take().ok_or(Error::Stale)?;
        let value = f(&mut live)?;
        self.live = Some(live);
        Ok(value)
    }

    /// Write one sealed channel record or a Nightjar bind request. Only
    /// ServerTransport::respond can send an affirmative bind response.
    pub fn send(&mut self, bytes: &[u8]) -> Result<()> {
        if bytes.starts_with(b"RWST")
            || bytes.starts_with(b"RWCF")
            || (bytes.starts_with(b"RWCB")
                && self
                    .route(Service::Clipboard)
                    .is_some_and(Route::interleaved))
        {
            return Err(Error::Denied);
        }
        self.run(|live| {
            let r = &mut live.records;
            if bytes.starts_with(b"RWBN") {
                if r.sender != Peer::Nightjar {
                    return Err(Error::Denied);
                }
                r.request(bytes)?;
            }
            r.write(bytes)
        })
    }

    /// Read one record. Dispatch it through the corresponding typed channel
    /// before delivery. A frame header alone cannot authorize an operation.
    pub fn receive(&mut self) -> Result<Vec<u8>> {
        self.read_record(true, None)?
            .map(|record| record.data)
            .ok_or(Error::Unavailable)
    }

    fn read_record(
        &mut self,
        wait: bool,
        clipboard: Option<Revision>,
    ) -> Result<Option<Received<Vec<u8>>>> {
        let id = self.id.clone();
        self.run(|live| {
            let record = loop {
                let Some(record) =
                    live.records
                        .read(wait, clipboard, live.routes.get(&Service::Clipboard))?
                else {
                    return Ok(None);
                };
                if let Some(record) = live.assemble(record)? {
                    break record;
                }
                if !wait {
                    return Ok(None);
                }
            };
            let r = &mut live.records;
            let bytes = record.data.as_slice();
            if bytes.starts_with(b"RWBN") {
                match r.sender {
                    Peer::Nightjar => {
                        // Correlate and authenticate the reply even when the
                        // user cancelled during the round trip. We may have
                        // to stop the newly opened remote route immediately.
                        let request = r.pending.as_ref().ok_or(Error::Stale)?;
                        let context = (live.context)(&live.binding);
                        if bytes[7] == super::REFUSED {
                            if !bool::from(context.refusal(request).as_slice().ct_eq(bytes)) {
                                return Err(Error::Stale);
                            }
                        } else {
                            let (body, tag) = bytes.split_at(bytes.len() - 32);
                            context
                                .mac(2, request, body)
                                .verify_slice(tag)
                                .map_err(|_| Error::Stale)?;
                        }
                        r.answer(bytes)?;
                        if let Some(route) = accepted(id, bytes)? {
                            live.records.copies.retire(route.service())?;
                            live.routes.insert(route.service(), route);
                        }
                    }
                    Peer::Host => r.request(bytes)?,
                }
            }
            Ok(Some(record))
        })
    }

    /// Return control on a partial record so the caller can service local
    /// releases and privacy changes. A later blocking receive can finish it.
    pub fn receive_if_ready(&mut self) -> Result<Option<Vec<u8>>> {
        Ok(self.read_record(false, None)?.map(|record| record.data))
    }

    pub fn delivery(&mut self, wait: bool) -> Result<Option<Delivery>> {
        Ok(self.delivery_at(wait, None)?.map(|record| record.data))
    }

    /// Keep a local clipboard destination stable through a fragmented read.
    /// No clipboard bytes or device state are read by this transport.
    pub fn delivery_at(
        &mut self,
        wait: bool,
        clipboard: Option<Revision>,
    ) -> Result<Option<Received<Delivery>>> {
        let Some(Received {
            data,
            started,
            clipboard,
        }) = self.read_record(wait, clipboard)?
        else {
            return Ok(None);
        };
        Ok(Some(Received {
            data: self.classify(data)?,
            started,
            clipboard,
        }))
    }

    // Match the exact stream ID before a delayed event can reach a replacement.
    fn classify(&mut self, bytes: Vec<u8>) -> Result<Delivery> {
        let id = self.id.clone();
        self.run(|live| {
            let service = match &bytes[..4] {
                b"RWST" => {
                    let sender = match live.records.sender {
                        Peer::Nightjar => Peer::Host,
                        Peer::Host => Peer::Nightjar,
                    };
                    let ctx = (live.context)(&live.binding);
                    let route = Route::decode(ctx, id, sender, &bytes)?;
                    if route.sequence() > ctx.sequence {
                        return Err(Error::Stale);
                    }
                    if live.routes.get(&route.service()) != Some(&route) {
                        return Ok(Delivery::Superseded);
                    }
                    live.records.copies.retire(route.service())?;
                    live.routes.remove(&route.service());
                    return Ok(Delivery::Stopped(route));
                }
                b"RWBN" => {
                    return Ok(match Service::from_kind(bytes[5]) {
                        Some(kind) => Delivery::Binding(kind, bytes),
                        None => Delivery::Other(bytes),
                    });
                }
                b"RWIP" => Service::Input,
                b"RWCB" => Service::Clipboard,
                b"RWWA" => Service::WebAuthn,
                b"RWCF" => return Ok(Delivery::Superseded),
                b"RWAU" => Service::from_kind(bytes[5]).ok_or(Error::Invalid)?,
                b"RWFT" | b"RWVD" => return Ok(Delivery::Other(bytes)),
                _ => return Err(Error::Invalid),
            };
            Ok(match live.routes.get(&service) {
                Some(route) if route.matches_stream(&bytes[16..32]) => {
                    Delivery::Data(route.clone(), bytes)
                }
                _ => Delivery::Superseded,
            })
        })
    }
}

impl ClientTransport {
    /// Consume the completed, dedicated mTLS stream and the live host pin.
    pub fn new(
        stream: StreamOwned<ClientConnection, TcpStream>,
        paired_host: &[u8],
        token: &str,
        generation: u64,
        timeout: Duration,
    ) -> Result<Self> {
        let binding = Client::from_tls(&stream.conn, paired_host, token, generation)?;
        let id = binding.connection_id();
        let stream = StreamOwned::new(stream.conn, Socket::new(stream.sock, timeout)?);
        Ok(Self::attach(
            binding,
            id,
            stream,
            Peer::Nightjar,
            |client| &client.context,
            timeout,
        ))
    }

    /// Borrow the binding for the matching Nightjar negotiation or acceptance.
    pub fn binding(&mut self) -> Result<&mut Client> {
        self.check_deadline()?;
        self.live
            .as_mut()
            .map(|l| &mut l.binding)
            .ok_or(Error::Stale)
    }
}

impl ServerTransport {
    /// Check the attachment before pinning this connection to a controller.
    pub fn matches(&self, token: &str, generation: u64) -> bool {
        self.live.as_ref().is_some_and(|live| {
            let ctx = &live.binding.0;
            ctx.generation == generation && bool::from(ctx.token.as_bytes().ct_eq(token.as_bytes()))
        })
    }

    /// Consume the completed, dedicated mTLS stream and the live client pin.
    pub fn new(
        stream: StreamOwned<ServerConnection, TcpStream>,
        paired_client: &[u8],
        token: &str,
        generation: u64,
        timeout: Duration,
    ) -> Result<Self> {
        let binding = Server::from_tls(&stream.conn, paired_client, token, generation)?;
        let id = binding.connection_id();
        let stream = StreamOwned::new(stream.conn, Socket::new(stream.sock, timeout)?);
        Ok(Self::attach(
            binding,
            id,
            stream,
            Peer::Host,
            |server| &server.0,
            timeout,
        ))
    }

    /// Apply the host's live policy to the exact received request. An
    /// undeliverable answer returns false inside the handler so it can unwind
    /// the new route immediately. Only a verified, consumed request is
    /// eligible for a refusal that keeps the other channels open.
    pub fn respond<T, E: From<Error>>(
        &mut self,
        bind: impl FnOnce(
            &mut Server,
            &[u8],
            &mut dyn FnMut(&[u8]) -> bool,
        ) -> std::result::Result<T, E>,
    ) -> std::result::Result<T, E> {
        self.check_deadline()?;
        let id = self.id.clone();
        self.run(|live| {
            let r = &mut live.records;
            let request = r.pending.ok_or(Error::Stale)?;
            let expected = live.binding.0.next()?;
            if expected != super::number(&request, 16) {
                return Err(Error::Stale);
            }
            let mut delivered = None;
            let mut active = None;
            let result = bind(&mut live.binding, &request, &mut |reply| {
                let sent = delivered.is_none()
                    && reply.get(7) == Some(&1)
                    && r.answer(reply)
                        .and_then(|_| {
                            active = accepted(id.clone(), reply)?;
                            r.write(reply)
                        })
                        .is_ok();
                delivered = Some(sent);
                sent
            });
            if live.binding.0.sequence != expected {
                return Err(Error::Stale);
            }
            match (delivered, &result) {
                (Some(true), Ok(_)) => {
                    if let Some(route) = active {
                        live.records.copies.retire(route.service())?;
                        live.routes.insert(route.service(), route);
                    }
                }
                (None, Err(_)) => {
                    let refusal = live.binding.0.refusal(&request);
                    r.answer(&refusal)?;
                    r.write(&refusal)?;
                }
                _ => return Err(Error::Unavailable),
            }
            Ok(result)
        })?
    }
}
