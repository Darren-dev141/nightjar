//! Match the file selected on each side without putting a stable file
//! identifier, content hash or local path in a binding message.

use super::{
    BODY, Client, Context, Error, Pending, REQUEST_LEN, Request, Response, Result, Verified, files,
    number,
};
use hmac::Mac;
use subtle::ConstantTimeEq;

#[derive(Clone, Copy)]
pub struct FileClaim {
    resume: bool,
    direction: files::Direction,
    challenge: [u8; 16],
    offset: u64,
    tag: [u8; 16],
}

impl FileClaim {
    pub fn resume(self) -> bool {
        self.resume
    }

    pub fn direction(self) -> files::Direction {
        self.direction
    }

    fn from_selection(ctx: &Context, request: files::Request, resume: bool) -> Result<Self> {
        request.validate().map_err(|_| Error::Invalid)?;
        if !resume && request.offset != 0 {
            return Err(Error::Invalid);
        }
        let file = request.file;
        let mut mac = ctx.mac(4, &[kind(resume), file.direction as u8], &request.challenge);
        for value in [
            request.offset,
            file.share,
            file.source,
            file.version,
            file.destination,
            file.size,
        ] {
            mac.update(&value.to_le_bytes());
        }
        mac.update(&file.sha256);
        let mut tag = [0; 16];
        tag.copy_from_slice(&mac.finalize().into_bytes()[..16]);
        Ok(Self {
            resume,
            direction: file.direction,
            challenge: request.challenge,
            offset: request.offset,
            tag,
        })
    }

    pub(super) fn write(self, bytes: &mut [u8; BODY]) -> (u8, [u8; 16]) {
        bytes[6] = self.direction as u8;
        bytes[40..48].copy_from_slice(&self.offset.to_le_bytes());
        bytes[48..64].copy_from_slice(&self.tag);
        (kind(self.resume), self.challenge)
    }

    pub(super) fn read(raw: &[u8; REQUEST_LEN]) -> Result<Self> {
        let resume = raw[5] == 8;
        let offset = number(raw, 40);
        if (!resume && offset != 0) || offset > files::MAX_SIZE {
            return Err(Error::Invalid);
        }
        let direction = match raw[6] {
            1 => files::Direction::Download,
            2 => files::Direction::Upload,
            _ => return Err(Error::Invalid),
        };
        Ok(Self {
            resume,
            direction,
            challenge: raw[24..40].try_into().expect("fixed challenge"),
            offset,
            tag: raw[48..64].try_into().expect("fixed selection tag"),
        })
    }
}

fn kind(resume: bool) -> u8 {
    if resume { 8 } else { 7 }
}

impl Client {
    /// Retain the approved reference locally until the matching reply arrives.
    pub fn begin_file(
        &mut self,
        request: files::Request,
        resume: bool,
    ) -> Result<(Pending, [u8; REQUEST_LEN])> {
        let claim = FileClaim::from_selection(&self.context, request, resume)?;
        self.begin_selected(Request::File(claim), Some(request))
    }
}

impl Verified<'_> {
    /// Resolve against the host's own current offer or paused job. The caller
    /// keeps the reply private until storage and live grants have been checked.
    pub fn file(
        self,
        id: [u8; 16],
        file: files::File,
        resume: bool,
    ) -> Result<(files::Request, files::Channel, Response)> {
        let Request::File(claim) = self.kind else {
            return Err(Error::Invalid);
        };
        if claim.resume != resume || claim.direction != file.direction {
            return Err(Error::Denied);
        }
        let request = files::Request {
            challenge: claim.challenge,
            file,
            offset: claim.offset,
        };
        let local = FileClaim::from_selection(self.context, request, resume)?;
        if !bool::from(local.tag.ct_eq(&claim.tag)) {
            return Err(Error::Stale);
        }
        let (mut secret, reply) = self.prepare(id, file.direction as u8)?;
        let (channel, _) = files::Channel::pair(
            &mut secret,
            id,
            &self.context.token,
            self.context.generation,
            request,
        )
        .map_err(|_| Error::Invalid)?;
        Ok((request, channel, reply))
    }
}
