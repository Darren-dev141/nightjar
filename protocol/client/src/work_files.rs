//! Private Work file transport for a single explicitly selected file.
//! A download stays in a caller-supplied exclusive staging handle until the
//! host authorizes publication. No path is derived from a clipboard name.

use nightjar_policy::workstation::{FrameStamp, Refusal, WorkSession, files::FileBinding};
use rand_core::{OsRng, RngCore};
use ring::digest::{Context, SHA256};
use rubylight_wire::work_clipboard::FileEntry;
use rubylight_wire::work_files::{Channel, Record};
pub use rubylight_wire::work_files::{Direction, Error, File, Invitation, MAX_CHUNK, Request};
use std::fs::File as Handle;
use std::io::{Read, Seek, SeekFrom, Write};
use std::sync::{Arc, Mutex, Weak};
use std::time::SystemTime;
use zeroize::Zeroizing;

/// The selected receiving object must be resolved locally. A display name
/// is never an object identity or a filesystem instruction.
pub fn reference(direction: Direction, entry: &FileEntry, destination: u64) -> Result<File, Error> {
    let file = File {
        direction,
        share: entry.share,
        source: entry.source,
        version: entry.version,
        destination,
        size: entry.size,
        sha256: entry.sha256,
    };
    file.validate()?;
    Ok(file)
}

fn denied(error: Refusal) -> Error {
    match error {
        Refusal::NotOwner => Error::Denied,
        Refusal::QueueFull => Error::Conflict,
        _ => Error::Stale,
    }
}

fn io(_: std::io::Error) -> Error {
    Error::Unavailable
}

struct Object {
    handle: Option<Handle>,
    modified: Option<SystemTime>,
    staged: bool,
}

impl Drop for Object {
    fn drop(&mut self) {
        // Arm cleanup only after checking a previously empty private
        // destination. Never truncate an upload or a rejected existing file.
        if self.staged
            && let Some(file) = &self.handle
        {
            let _ = file.set_len(0);
        }
    }
}

impl Object {
    fn verify(&mut self, length: u64) -> Result<&mut Handle, Error> {
        let handle = self.handle.as_mut().ok_or(Error::Stale)?;
        let metadata = handle.metadata().map_err(io)?;
        let modified = metadata.modified().map_err(io)?;
        if !metadata.is_file()
            || metadata.len() != length
            || self.modified.is_some_and(|stamp| stamp != modified)
        {
            return Err(Error::Conflict);
        }
        self.modified = Some(modified);
        Ok(handle)
    }

    fn digest(&mut self, file: File) -> Result<[u8; 32], Error> {
        let handle = self.verify(file.size)?;
        handle.rewind().map_err(io)?;
        let mut hash = Context::new(&SHA256);
        let mut bytes = Zeroizing::new(vec![0; MAX_CHUNK]);
        let mut remaining = file.size;
        while remaining > 0 {
            let count = remaining.min(MAX_CHUNK as u64) as usize;
            handle.read_exact(&mut bytes[..count]).map_err(io)?;
            hash.update(&bytes[..count]);
            remaining -= count as u64;
        }
        self.verify(file.size)?.rewind().map_err(io)?;
        let result = hash.finish();
        if result.as_ref() != file.sha256 {
            return Err(Error::Integrity);
        }
        Ok(file.sha256)
    }
}

/// One local consent for a new file or a reattached transfer. The host
/// must return a fresh invitation for this exact reference and offset.
pub struct Pending {
    transfer: Transfer,
    request: Request,
    resume: bool,
}

impl Pending {
    /// Uploads require an already approved, read-only source. Downloads
    /// require an empty private staging file with no other writers.
    pub fn new(
        session: &WorkSession,
        stamp: FrameStamp,
        file: File,
        handle: Handle,
    ) -> Result<Self, Error> {
        file.validate()?;
        let (binding, object) = session
            .begin_file(
                stamp,
                Mutex::new(Object {
                    handle: Some(handle),
                    modified: None,
                    staged: false,
                }),
            )
            .map_err(denied)?;
        Transfer {
            binding: Some(binding),
            object,
            channel: Weak::new(),
            file,
            offset: 0,
            outstanding: None,
            finishing: false,
            tls_paired: false,
        }
        .negotiate(session, false)
    }

    pub fn request(&self) -> Request {
        self.request
    }

    pub fn is_resume(&self) -> bool {
        self.resume
    }

    fn check_tls(
        &self,
        session: &WorkSession,
        tls: &rubylight_wire::work_bind::Client,
    ) -> Result<(), Error> {
        let stamp = self.transfer.binding()?.check(session).map_err(denied)?;
        if stamp.generation != tls.generation() {
            return Err(Error::Stale);
        }
        self.transfer.check_object(session)?;
        session
            .pin_controller(stamp, tls.connection_id(), |owner| {
                tls.pin_owner(owner).is_ok()
            })
            .map_err(|_| Error::Stale)
    }

    /// Bind this local consent to the exact authenticated Work generation and
    /// produce the request bytes for the caller to send over TLS.
    pub fn negotiate(
        self,
        session: &WorkSession,
        tls: &mut rubylight_wire::work_bind::Client,
    ) -> Result<(Negotiation, [u8; rubylight_wire::work_bind::REQUEST_LEN]), Error> {
        if self.resume && !self.transfer.tls_paired {
            return Err(Error::Stale);
        }
        self.check_tls(session, tls)?;
        let (wire, bytes) = tls.begin_file(self.request, self.resume)?;
        Ok((
            Negotiation {
                pending: self,
                wire,
            },
            bytes,
        ))
    }

    /// Bind this local consent to the exact authenticated Work generation for a
    /// direct shared-folder transfer over `RWBN` kind `11` (`DIRECT_FILE_KIND`)
    /// without a prior clipboard offer. Sets `tls_paired = true` upon acceptance
    /// so a subsequent disconnect can resume over `RWBN` kind `8` via [`Self::negotiate`].
    pub fn negotiate_direct(
        self,
        session: &WorkSession,
        tls: &mut rubylight_wire::work_bind::Client,
        policy_revision: u64,
    ) -> Result<(Negotiation, [u8; rubylight_wire::work_bind::REQUEST_LEN]), Error> {
        if self.resume {
            return Err(Error::Invalid);
        }
        self.check_tls(session, tls)?;
        let (wire, bytes) = tls.begin_direct_file(self.request, policy_revision)?;
        Ok((
            Negotiation {
                pending: self,
                wire,
            },
            bytes,
        ))
    }

    pub fn accept(
        self,
        session: &WorkSession,
        attachment: &str,
        invite: Invitation,
    ) -> Result<Transfer, Error> {
        if self.transfer.tls_paired {
            return Err(Error::Stale);
        }
        self.install(session, attachment, invite)
    }

    fn install(
        mut self,
        session: &WorkSession,
        attachment: &str,
        invite: Invitation,
    ) -> Result<Transfer, Error> {
        let stamp = self.transfer.binding()?.check(session).map_err(denied)?;
        let channel = invite.accept(attachment, stamp.generation, self.request)?;
        self.transfer.check_object(session)?;
        self.transfer.channel = self
            .transfer
            .binding()?
            .retain_channel(session, Mutex::new(channel))
            .map_err(denied)?;
        Ok(self.transfer)
    }
}

/// One outstanding TLS file negotiation retaining the local consent and the
/// authenticated wire request until the matching reply is consumed. Keep it
/// private: it cannot be cloned or formatted.
pub struct Negotiation {
    pending: Pending,
    wire: rubylight_wire::work_bind::Pending,
}

impl Negotiation {
    /// Validate local consent and generation again, then consume the matching
    /// TLS reply and install the authenticated file channel.
    pub fn accept(
        self,
        session: &WorkSession,
        tls: &mut rubylight_wire::work_bind::Client,
        response: &[u8],
    ) -> Result<Transfer, Error> {
        self.pending.check_tls(session, tls)?;
        let Self { mut pending, wire } = self;
        let invitation = tls.finish(wire, response)?;
        let rubylight_wire::work_bind::Invitation::File(invite) = invitation else {
            return Err(Error::Invalid);
        };
        pending.transfer.tls_paired = true;
        pending.install(session, tls.attachment(), invite)
    }
}

/// Offsets advance only after an entire download chunk is staged, or a
/// matching authenticated upload acknowledgement is received.
pub struct Transfer {
    binding: Option<FileBinding>,
    object: Weak<Mutex<Object>>,
    channel: Weak<Mutex<Channel>>,
    file: File,
    offset: u64,
    outstanding: Option<u64>,
    finishing: bool,
    tls_paired: bool,
}

impl Transfer {
    pub fn offset(&self) -> u64 {
        self.offset
    }

    fn binding(&self) -> Result<&FileBinding, Error> {
        self.binding.as_ref().ok_or(Error::Stale)
    }

    /// Reject a delayed callback on a detached session without disrupting
    /// its private file. Once actual I/O begins, any error is terminal.
    /// Drop both the traffic keys and the staging handle immediately.
    fn process<T>(
        &mut self,
        session: &WorkSession,
        operation: impl FnOnce(&mut Self) -> Result<T, Error>,
    ) -> Result<T, Error> {
        self.channel(session)?;
        let result = operation(self);
        if result.is_err() {
            self.binding = None;
        }
        result
    }

    fn object(&self, session: &WorkSession) -> Result<Arc<Mutex<Object>>, Error> {
        self.binding()?.check(session).map_err(denied)?;
        self.object.upgrade().ok_or(Error::Stale)
    }

    fn check_object(&self, session: &WorkSession) -> Result<(), Error> {
        let len = match self.file.direction {
            Direction::Upload => self.file.size,
            Direction::Download => self.offset,
        };
        self.object(session)?
            .lock()
            .map_err(|_| Error::Unavailable)?
            .verify(len)?;
        Ok(())
    }

    fn negotiate(self, session: &WorkSession, resume: bool) -> Result<Pending, Error> {
        self.check_object(session)?;
        if self.file.direction == Direction::Upload {
            // Verify the exact selected object before sending any bytes,
            // including on a fresh rebind after disconnection.
            self.object(session)?
                .lock()
                .map_err(|_| Error::Unavailable)?
                .digest(self.file)?;
        }
        let mut challenge = [0; 16];
        OsRng
            .try_fill_bytes(&mut challenge)
            .map_err(|_| Error::Unavailable)?;
        let request = Request {
            challenge,
            file: self.file,
            offset: self.offset,
        };
        request.validate()?;
        Ok(Pending {
            transfer: self,
            request,
            resume,
        })
    }

    /// Requires a clean disconnect followed by explicit fresh consent on
    /// this same Work session. A pending upload is re-read from its last
    /// acknowledged offset. The host authenticates the retry independently.
    pub fn resume(mut self, session: &WorkSession, stamp: FrameStamp) -> Result<Pending, Error> {
        self.binding
            .as_mut()
            .ok_or(Error::Stale)?
            .resume(session, stamp)
            .map_err(denied)?;
        self.outstanding = None;
        self.finishing = false;
        self.negotiate(session, true)
    }

    fn channel(&self, session: &WorkSession) -> Result<Arc<Mutex<Channel>>, Error> {
        self.binding()?.check(session).map_err(denied)?;
        self.channel.upgrade().ok_or(Error::Stale)
    }

    fn seal(&self, session: &WorkSession, record: &Record) -> Result<Vec<u8>, Error> {
        self.channel(session)?
            .lock()
            .map_err(|_| Error::Unavailable)?
            .seal(record)
    }

    fn open(&self, session: &WorkSession, bytes: &[u8]) -> Result<Record, Error> {
        self.channel(session)?
            .lock()
            .map_err(|_| Error::Unavailable)?
            .open(bytes)
    }

    fn chunk_len(&self, direction: Direction) -> Result<usize, Error> {
        if self.file.direction != direction {
            return Err(Error::Denied);
        }
        if self.finishing || self.outstanding.is_some() || self.offset >= self.file.size {
            return Err(Error::Conflict);
        }
        Ok((self.file.size - self.offset).min(MAX_CHUNK as u64) as usize)
    }

    /// Read at most one chunk from a known file. Never fetch the next chunk
    /// while the fate of the previous one is unknown.
    pub fn upload(&mut self, session: &WorkSession) -> Result<Vec<u8>, Error> {
        let count = self.chunk_len(Direction::Upload)?;
        self.process(session, |transfer| {
            let mut bytes = Zeroizing::new(vec![0; count]);
            {
                let slot = transfer.object(session)?;
                let mut object = slot.lock().map_err(|_| Error::Unavailable)?;
                let handle = object.verify(transfer.file.size)?;
                handle.seek(SeekFrom::Start(transfer.offset)).map_err(io)?;
                handle.read_exact(&mut bytes).map_err(io)?;
                object.verify(transfer.file.size)?;
            }
            let record = transfer.seal(
                session,
                &Record::Data {
                    offset: transfer.offset,
                    bytes,
                },
            )?;
            transfer.outstanding = Some(transfer.offset + count as u64);
            Ok(record)
        })
    }

    pub fn acknowledge(&mut self, session: &WorkSession, record: &[u8]) -> Result<(), Error> {
        let expected = self.outstanding.ok_or(Error::Conflict)?;
        self.process(session, |transfer| {
            let Record::Ack { offset } = transfer.open(session, record)? else {
                return Err(Error::Invalid);
            };
            if expected != offset {
                return Err(Error::Stale);
            }
            transfer.check_object(session)?;
            transfer.offset = offset;
            transfer.outstanding = None;
            Ok(())
        })
    }

    /// Authenticate and stage exactly the next chunk. The caller must send
    /// this acknowledgement on the original attachment.
    pub fn download(&mut self, session: &WorkSession, record: &[u8]) -> Result<Vec<u8>, Error> {
        let count = self.chunk_len(Direction::Download)?;
        self.process(session, |transfer| {
            let Record::Data { offset, bytes } = transfer.open(session, record)? else {
                return Err(Error::Invalid);
            };
            if offset != transfer.offset || bytes.len() != count {
                return Err(Error::Stale);
            }
            let next = offset + count as u64;
            {
                let slot = transfer.object(session)?;
                let mut object = slot.lock().map_err(|_| Error::Unavailable)?;
                object.verify(offset)?;
                object.staged = true;
                let handle = object.handle.as_mut().ok_or(Error::Stale)?;
                handle.seek(SeekFrom::Start(offset)).map_err(io)?;
                handle.write_all(&bytes).map_err(io)?;
                handle.flush().map_err(io)?;
                object.modified = None;
                object.verify(next)?;
            }
            transfer.offset = next;
            transfer.seal(session, &Record::Ack { offset: next })
        })
    }

    /// Check actual bytes even for empty transfers. Keep the handle private
    /// until the host has separately checked its grant and worker identity.
    pub fn finish(&mut self, session: &WorkSession) -> Result<Vec<u8>, Error> {
        if self.finishing || self.outstanding.is_some() || self.offset != self.file.size {
            return Err(Error::Conflict);
        }
        self.process(session, |transfer| {
            let slot = transfer.object(session)?;
            let mut object = slot.lock().map_err(|_| Error::Unavailable)?;
            if transfer.file.direction == Direction::Download {
                object.verify(transfer.file.size)?.sync_all().map_err(io)?;
            }
            let sha256 = object.digest(transfer.file)?;
            let record = transfer.seal(session, &Record::Finish { sha256 })?;
            transfer.finishing = true;
            Ok(record)
        })
    }

    /// The only path exposing a downloaded handle. For uploads, the
    /// confirmation reports success and the source is closed.
    pub fn commit(
        self,
        session: &WorkSession,
        confirmation: &[u8],
    ) -> Result<Option<Handle>, Error> {
        if !self.finishing {
            return Err(Error::Conflict);
        }
        let Record::Commit { sha256 } = self.open(session, confirmation)? else {
            return Err(Error::Invalid);
        };
        if self.file.sha256 != sha256 {
            return Err(Error::Integrity);
        }
        if self.file.direction == Direction::Upload {
            return Ok(None);
        }
        let slot = self.object(session)?;
        let mut object = slot.lock().map_err(|_| Error::Unavailable)?;
        object.digest(self.file)?;
        self.binding()?.check(session).map_err(denied)?;
        Ok(object.handle.take())
    }
}
