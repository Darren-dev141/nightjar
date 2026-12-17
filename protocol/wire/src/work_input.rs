//! Private, ordered Work window input stream. The authenticated controller
//! seals pointer, button and keyboard events for one pinned window feed and
//! the host opens them in exact sequence before applying any input.

use chacha20poly1305::{ChaCha20Poly1305, KeyInit, aead::AeadInPlace};
use hmac::{Hmac, Mac};
use sha2::{Digest, Sha256};
use subtle::ConstantTimeEq;
use zeroize::{Zeroize, Zeroizing};

const MAGIC: &[u8; 4] = b"RWIP";
const VERSION: u8 = 1;
const HEADER: usize = 48;
const PLAINTEXT: usize = 16;
const TAG: usize = 16;
const RECORD: usize = HEADER + PLAINTEXT + TAG;
const COORD_LIMIT: u32 = 16384;

/// A single input event carried by a sealed record. The type deliberately
/// exposes no formatting so no coordinates or input details leak in logs.
#[derive(Clone, Copy, Eq, PartialEq)]
pub enum Event {
    Key {
        code: u16,
        down: bool,
    },
    Move {
        x: u32,
        y: u32,
    },
    Button {
        x: u32,
        y: u32,
        button: u16,
        down: bool,
    },
    Release,
}

fn is_hid_usage(code: u16) -> bool {
    (0x04u16..=0xa4).contains(&code) || (0xe0u16..=0xe7).contains(&code)
}

fn valid_coordinates(x: u32, y: u32) -> bool {
    x < COORD_LIMIT && y < COORD_LIMIT
}

impl Event {
    /// Reject values the reserved protocol cannot encode canonically.
    pub fn validate(&self) -> Result<(), Error> {
        match *self {
            Self::Key { code, .. } if is_hid_usage(code) => Ok(()),
            Self::Key { .. } => Err(Error::Invalid),
            Self::Move { x, y } => {
                if valid_coordinates(x, y) {
                    Ok(())
                } else {
                    Err(Error::Invalid)
                }
            }
            Self::Button { x, y, button, .. }
                if (1u16..=5).contains(&button) && valid_coordinates(x, y) =>
            {
                Ok(())
            }
            Self::Button { .. } => Err(Error::Invalid),
            Self::Release => Ok(()),
        }
    }

    /// Encode the exact 16-byte canonical plaintext for an authenticated
    /// record. Reserved bytes and unused fields are always zero.
    pub fn encode(&self) -> Result<[u8; PLAINTEXT], Error> {
        self.validate()?;
        let mut bytes = [0u8; PLAINTEXT];
        match *self {
            Self::Key { code, down } => {
                bytes[0] = if down { 1 } else { 2 };
                bytes[2..4].copy_from_slice(&code.to_le_bytes());
            }
            Self::Move { x, y } => {
                bytes[0] = 3;
                bytes[4..8].copy_from_slice(&x.to_le_bytes());
                bytes[8..12].copy_from_slice(&y.to_le_bytes());
            }
            Self::Button { x, y, button, down } => {
                bytes[0] = if down { 4 } else { 5 };
                bytes[2..4].copy_from_slice(&button.to_le_bytes());
                bytes[4..8].copy_from_slice(&x.to_le_bytes());
                bytes[8..12].copy_from_slice(&y.to_le_bytes());
            }
            Self::Release => {
                bytes[0] = 6;
            }
        }
        Ok(bytes)
    }

    /// Decode strictly canonical plaintext. Nonzero reserved or unused
    /// fields and unknown kinds are refused.
    pub fn decode(bytes: &[u8]) -> Result<Self, Error> {
        if bytes.len() != PLAINTEXT {
            return Err(Error::Invalid);
        }
        let mut buffer = Zeroizing::new([0u8; PLAINTEXT]);
        buffer.copy_from_slice(bytes);
        let raw: &[u8] = &buffer[..];
        if raw[1] != 0 || raw[12..16] != [0u8, 0, 0, 0] {
            return Err(Error::Invalid);
        }
        let code = u16::from_le_bytes(raw[2..4].try_into().unwrap());
        let x = u32::from_le_bytes(raw[4..8].try_into().unwrap());
        let y = u32::from_le_bytes(raw[8..12].try_into().unwrap());
        match raw[0] {
            1 | 2 => {
                if x != 0 || y != 0 {
                    return Err(Error::Invalid);
                }
                let event = Self::Key {
                    code,
                    down: raw[0] == 1,
                };
                event.validate()?;
                Ok(event)
            }
            3 => {
                if code != 0 {
                    return Err(Error::Invalid);
                }
                let event = Self::Move { x, y };
                event.validate()?;
                Ok(event)
            }
            4 | 5 => {
                let event = Self::Button {
                    x,
                    y,
                    button: code,
                    down: raw[0] == 4,
                };
                event.validate()?;
                Ok(event)
            }
            6 => {
                if code != 0 || x != 0 || y != 0 {
                    return Err(Error::Invalid);
                }
                Ok(Self::Release)
            }
            _ => Err(Error::Invalid),
        }
    }
}

/// Errors contain neither input events nor key or attachment material.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Error {
    Invalid,
    Denied,
    Stale,
    Unavailable,
    Conflict,
}

/// The receiving endpoint's fresh per-binding challenge and first presented
/// picture for the pinned window feed.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Request {
    pub window: u64,
    pub incarnation: u64,
    pub challenge: [u8; 16],
    pub first_picture: u64,
}

fn attachment_digest(token: &str) -> Result<[u8; 32], Error> {
    if token.is_empty()
        || token.len() > 128
        || !token
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
    {
        return Err(Error::Invalid);
    }
    Ok(Sha256::digest(token.as_bytes()).into())
}

fn derive_key(
    secret: &[u8; 32],
    id: [u8; 16],
    attachment: [u8; 32],
    generation: u64,
    request: Request,
) -> Zeroizing<[u8; 32]> {
    let mut mac =
        <Hmac<Sha256> as Mac>::new_from_slice(secret).expect("HMAC accepts a 32-byte key");
    mac.update(MAGIC);
    mac.update(&[VERSION, 0, 0, 0]);
    mac.update(&generation.to_le_bytes());
    mac.update(&id);
    mac.update(&attachment);
    mac.update(&request.challenge);
    mac.update(&request.first_picture.to_le_bytes());
    mac.update(&request.window.to_le_bytes());
    mac.update(&request.incarnation.to_le_bytes());
    Zeroizing::new(mac.finalize().into_bytes().into())
}

fn nonce(sequence: u64) -> [u8; 12] {
    let mut nonce = [0; 12];
    nonce[4..].copy_from_slice(&sequence.to_le_bytes());
    nonce
}

/// One-shot handoff through the authenticated owner attachment only. Neither
/// endpoint can clone, serialize or log the key through this API.
pub struct Invitation {
    receiver: Channel,
    attachment: Zeroizing<[u8; 32]>,
    request: Request,
}

impl Invitation {
    pub fn accept(
        self,
        attachment: &str,
        generation: u64,
        request: Request,
    ) -> Result<Channel, Error> {
        let digest = attachment_digest(attachment)?;
        let bound: &[u8] = &self.attachment[..];
        if self.receiver.generation != generation
            || self.request != request
            || !bool::from(bound.ct_eq(&digest[..]))
        {
            return Err(Error::Stale);
        }
        Ok(self.receiver)
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Role {
    Host,
    Client,
}

/// One live route with its own derived key and counters. The key is wiped on
/// retirement and drop; neither endpoint can clone or format the channel.
pub struct Channel {
    key: [u8; 32],
    id: [u8; 16],
    generation: u64,
    role: Role,
    picture: u64,
    sent: u64,
    received: u64,
    retired: bool,
}

impl Channel {
    /// Called once by the host with fresh random key material per binding.
    /// The secret is cleared even when validation fails.
    pub fn pair(
        secret: &mut [u8; 32],
        id: [u8; 16],
        attachment: &str,
        generation: u64,
        request: Request,
    ) -> Result<(Self, Invitation), Error> {
        let secret = Zeroizing::new(std::mem::take(secret));
        if id == [0; 16]
            || request.challenge == [0; 16]
            || generation == 0
            || request.window == 0
            || request.incarnation == 0
            || request.first_picture == 0
            || *secret == [0; 32]
        {
            return Err(Error::Invalid);
        }
        let attachment = attachment_digest(attachment)?;
        let key = derive_key(&secret, id, attachment, generation, request);
        let create = |role| {
            let mut material = [0u8; 32];
            material.copy_from_slice(&*key);
            Self {
                key: material,
                id,
                generation,
                role,
                picture: request.first_picture,
                sent: 0,
                received: 0,
                retired: false,
            }
        };
        Ok((
            create(Role::Host),
            Invitation {
                receiver: create(Role::Client),
                attachment: Zeroizing::new(attachment),
                request,
            },
        ))
    }

    fn retire(&mut self) {
        self.key.zeroize();
        self.retired = true;
    }

    /// Seal one event for the presented picture. The controller is the only
    /// sender. A successful release permanently retires the route.
    pub fn seal(&mut self, picture: u64, event: Event) -> Result<Vec<u8>, Error> {
        if self.role != Role::Client {
            return Err(Error::Denied);
        }
        if self.retired {
            return Err(Error::Unavailable);
        }
        if picture < self.picture {
            return Err(Error::Stale);
        }
        let plaintext = Zeroizing::new(event.encode()?);
        let seq = match self.sent.checked_add(1) {
            Some(seq) => seq,
            None => {
                self.retire();
                return Err(Error::Stale);
            }
        };
        let mut header = [0u8; HEADER];
        header[0..4].copy_from_slice(MAGIC);
        header[4..8].copy_from_slice(&[VERSION, 0, 0, 0]);
        header[8..16].copy_from_slice(&self.generation.to_le_bytes());
        header[16..32].copy_from_slice(&self.id);
        header[32..40].copy_from_slice(&seq.to_le_bytes());
        header[40..48].copy_from_slice(&picture.to_le_bytes());
        let mut ciphertext = Zeroizing::new([0u8; PLAINTEXT]);
        ciphertext.copy_from_slice(&plaintext[..]);
        let nonce = nonce(seq);
        let cipher = ChaCha20Poly1305::new((&self.key).into());
        let tag =
            match cipher.encrypt_in_place_detached((&nonce).into(), &header, &mut ciphertext[..]) {
                Ok(tag) => tag,
                Err(_) => {
                    self.retire();
                    return Err(Error::Invalid);
                }
            };
        let mut record = Vec::with_capacity(RECORD);
        record.extend_from_slice(&header);
        record.extend_from_slice(&ciphertext[..]);
        record.extend_from_slice(&tag);
        self.sent = seq;
        self.picture = picture;
        if matches!(event, Event::Release) {
            self.retire();
        }
        Ok(record)
    }

    /// Authenticate one exact next record on the host. Any failed record
    /// permanently retires the route so a possibly applied event is never
    /// retried, and a successful release retires it as well.
    pub fn open(&mut self, record: &[u8]) -> Result<(u64, Event), Error> {
        if self.role != Role::Host {
            return Err(Error::Denied);
        }
        if self.retired {
            return Err(Error::Unavailable);
        }
        match self.open_inner(record) {
            Ok((picture, event)) => {
                if matches!(event, Event::Release) {
                    self.retire();
                }
                Ok((picture, event))
            }
            Err(error) => {
                self.retire();
                Err(error)
            }
        }
    }

    fn open_inner(&mut self, record: &[u8]) -> Result<(u64, Event), Error> {
        if record.len() != RECORD {
            return Err(Error::Invalid);
        }
        let (header, body) = record.split_at(HEADER);
        if &header[..4] != MAGIC
            || header[4..8] != [VERSION, 0, 0, 0]
            || header[8..16] != self.generation.to_le_bytes()
            || header[16..32] != self.id
        {
            return Err(Error::Stale);
        }
        let seq = u64::from_le_bytes(header[32..40].try_into().unwrap());
        let expected = self.received.checked_add(1).ok_or(Error::Stale)?;
        if seq != expected {
            return Err(Error::Stale);
        }
        let picture = u64::from_le_bytes(header[40..48].try_into().unwrap());
        if picture < self.picture {
            return Err(Error::Stale);
        }
        let (encrypted, tag) = body.split_at(PLAINTEXT);
        let mut plaintext = Zeroizing::new([0u8; PLAINTEXT]);
        plaintext.copy_from_slice(encrypted);
        let nonce = nonce(seq);
        let cipher = ChaCha20Poly1305::new((&self.key).into());
        cipher
            .decrypt_in_place_detached((&nonce).into(), header, &mut plaintext[..], tag.into())
            .map_err(|_| Error::Invalid)?;
        let event = Event::decode(&plaintext[..])?;
        self.received = seq;
        self.picture = picture;
        Ok((picture, event))
    }
}

impl Drop for Channel {
    fn drop(&mut self) {
        self.key.zeroize();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const OWNER: &str = "local-test-attachment";
    const ID: [u8; 16] = [1; 16];
    const GENERATION: u64 = 3;
    const CHALLENGE: [u8; 16] = [4; 16];
    const FIRST: u64 = 100;
    const SECRET: u8 = 9;

    fn request() -> Request {
        Request {
            window: 27,
            incarnation: 53,
            challenge: CHALLENGE,
            first_picture: FIRST,
        }
    }

    fn invite() -> (Channel, Invitation) {
        invite_with(SECRET, ID, OWNER, GENERATION, request())
    }

    fn invite_with(
        secret: u8,
        id: [u8; 16],
        attachment: &str,
        generation: u64,
        request: Request,
    ) -> (Channel, Invitation) {
        let mut key = [secret; 32];
        let pair = Channel::pair(&mut key, id, attachment, generation, request).unwrap();
        assert_eq!(key, [0; 32]);
        pair
    }

    fn peers() -> (Channel, Channel) {
        peers_with(SECRET, ID, OWNER, GENERATION, request())
    }

    fn peers_with(
        secret: u8,
        id: [u8; 16],
        attachment: &str,
        generation: u64,
        request: Request,
    ) -> (Channel, Channel) {
        let (host, invitation) = invite_with(secret, id, attachment, generation, request);
        let client = invitation.accept(attachment, generation, request).unwrap();
        (host, client)
    }

    fn error<T>(result: Result<T, Error>) -> Error {
        match result {
            Ok(_) => panic!("expected an error"),
            Err(error) => error,
        }
    }

    #[test]
    fn event_bounds_and_strict_canonical_encoding() {
        for code in [0x04, 0x05, 0x29, 0xa4, 0xe0, 0xe7] {
            for down in [false, true] {
                let event = Event::Key { code, down };
                event.validate().unwrap();
                let encoded = event.encode().unwrap();
                assert_eq!(encoded[0], if down { 1 } else { 2 });
                assert_eq!(encoded[1], 0);
                assert_eq!(&encoded[2..4], &code.to_le_bytes());
                assert_eq!(&encoded[4..16], &[0; 12]);
                assert!(Event::decode(&encoded).unwrap() == event);
            }
        }
        for code in [0, 1, 0x03, 0xa5, 0xdf, 0xe8, 0xffff] {
            let event = Event::Key { code, down: true };
            assert_eq!(error(event.validate()), Error::Invalid);
            assert_eq!(error(event.encode()), Error::Invalid);
        }

        for (x, y) in [(0, 0), (0, 16383), (16383, 0), (16383, 16383)] {
            let event = Event::Move { x, y };
            event.validate().unwrap();
            let encoded = event.encode().unwrap();
            assert_eq!(encoded[0], 3);
            assert_eq!(&encoded[2..4], &[0, 0]);
            assert_eq!(&encoded[4..8], &x.to_le_bytes());
            assert_eq!(&encoded[8..12], &y.to_le_bytes());
            assert_eq!(&encoded[12..16], &[0; 4]);
            assert!(Event::decode(&encoded).unwrap() == event);
        }
        for (x, y) in [
            (16384, 0),
            (0, 16384),
            (16384, 16384),
            (u32::MAX, 0),
            (0, u32::MAX),
        ] {
            let event = Event::Move { x, y };
            assert_eq!(error(event.validate()), Error::Invalid);
            assert_eq!(error(event.encode()), Error::Invalid);
        }

        for button in 1..=5 {
            for down in [false, true] {
                let event = Event::Button {
                    x: 17,
                    y: 16383,
                    button,
                    down,
                };
                event.validate().unwrap();
                let encoded = event.encode().unwrap();
                assert_eq!(encoded[0], if down { 4 } else { 5 });
                assert_eq!(&encoded[2..4], &button.to_le_bytes());
                assert_eq!(&encoded[4..8], &17u32.to_le_bytes());
                assert_eq!(&encoded[8..12], &16383u32.to_le_bytes());
                assert_eq!(&encoded[12..16], &[0; 4]);
                assert!(Event::decode(&encoded).unwrap() == event);
            }
        }
        for button in [0, 6, 0xffff] {
            let event = Event::Button {
                x: 0,
                y: 0,
                button,
                down: true,
            };
            assert_eq!(error(event.validate()), Error::Invalid);
            assert_eq!(error(event.encode()), Error::Invalid);
        }
        for (x, y) in [(16384, 0), (0, 16384)] {
            let event = Event::Button {
                x,
                y,
                button: 1,
                down: true,
            };
            assert_eq!(error(event.validate()), Error::Invalid);
            assert_eq!(error(event.encode()), Error::Invalid);
        }

        let release = Event::Release;
        release.validate().unwrap();
        let encoded = release.encode().unwrap();
        assert_eq!(encoded, [6, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
        assert!(Event::decode(&encoded).unwrap() == release);

        // Strict canonical decoding rejects length, reserved, kind and
        // non-zero unused-field variations.
        assert_eq!(error(Event::decode(&[])), Error::Invalid);
        assert_eq!(error(Event::decode(&[0; 15])), Error::Invalid);
        assert_eq!(error(Event::decode(&[0; 17])), Error::Invalid);
        for kind in [0u8, 7, 8, 255] {
            let mut bytes = encoded;
            bytes[0] = kind;
            assert_eq!(error(Event::decode(&bytes)), Error::Invalid);
        }
        let mut bad = encoded;
        bad[1] = 1;
        assert_eq!(error(Event::decode(&bad)), Error::Invalid);
        for index in 12..16 {
            let mut bad = encoded;
            bad[index] = 1;
            assert_eq!(error(Event::decode(&bad)), Error::Invalid);
        }
        for kind in [1u8, 2] {
            let mut bytes = [0u8; PLAINTEXT];
            bytes[0] = kind;
            bytes[2..4].copy_from_slice(&0x04u16.to_le_bytes());
            bytes[4..8].copy_from_slice(&1u32.to_le_bytes());
            assert_eq!(error(Event::decode(&bytes)), Error::Invalid);
        }
        let mut bytes = [0u8; PLAINTEXT];
        bytes[0] = 3;
        bytes[2..4].copy_from_slice(&1u16.to_le_bytes());
        assert_eq!(error(Event::decode(&bytes)), Error::Invalid);
        bytes[2..4].copy_from_slice(&[0, 0]);
        bytes[4..8].copy_from_slice(&COORD_LIMIT.to_le_bytes());
        assert_eq!(error(Event::decode(&bytes)), Error::Invalid);
        let mut bytes = [0u8; PLAINTEXT];
        bytes[0] = 4;
        bytes[2..4].copy_from_slice(&6u16.to_le_bytes());
        assert_eq!(error(Event::decode(&bytes)), Error::Invalid);
        let mut bytes = [0u8; PLAINTEXT];
        bytes[0] = 6;
        bytes[2..4].copy_from_slice(&1u16.to_le_bytes());
        assert_eq!(error(Event::decode(&bytes)), Error::Invalid);
        let mut bytes = [0u8; PLAINTEXT];
        bytes[0] = 6;
        bytes[4..8].copy_from_slice(&1u32.to_le_bytes());
        assert_eq!(error(Event::decode(&bytes)), Error::Invalid);
        let mut bytes = [0u8; PLAINTEXT];
        bytes[0] = 6;
        bytes[8..12].copy_from_slice(&1u32.to_le_bytes());
        assert_eq!(error(Event::decode(&bytes)), Error::Invalid);
    }

    #[test]
    fn invitation_scope_challenge_and_key_clearing() {
        let (host, invitation) = invite();
        let client = invitation.accept(OWNER, GENERATION, request()).unwrap();
        assert!(!client.retired);
        let mut host = host;
        assert_eq!(error(host.seal(FIRST, Event::Release)), Error::Denied);

        for (token, generation, request) in [
            ("different", GENERATION, request()),
            (OWNER, GENERATION + 1, request()),
            (
                OWNER,
                GENERATION,
                Request {
                    window: 28,
                    ..request()
                },
            ),
            (
                OWNER,
                GENERATION,
                Request {
                    incarnation: 54,
                    ..request()
                },
            ),
            (
                OWNER,
                GENERATION,
                Request {
                    challenge: [2; 16],
                    ..request()
                },
            ),
            (
                OWNER,
                GENERATION,
                Request {
                    first_picture: FIRST + 1,
                    ..request()
                },
            ),
        ] {
            assert_eq!(
                error(invite().1.accept(token, generation, request)),
                Error::Stale
            );
        }
        assert_eq!(
            error(invite().1.accept("", GENERATION, request())),
            Error::Invalid
        );

        let long = "a".repeat(129);
        let max = "a".repeat(128);
        for (secret, id, token, generation, challenge, first_picture) in [
            (0, ID, OWNER, GENERATION, CHALLENGE, FIRST),
            (1, [0; 16], OWNER, GENERATION, CHALLENGE, FIRST),
            (1, ID, "", GENERATION, CHALLENGE, FIRST),
            (1, ID, long.as_str(), GENERATION, CHALLENGE, FIRST),
            (1, ID, "not a token", GENERATION, CHALLENGE, FIRST),
            (1, ID, OWNER, 0, CHALLENGE, FIRST),
            (1, ID, OWNER, GENERATION, [0; 16], FIRST),
            (1, ID, OWNER, GENERATION, CHALLENGE, 0),
        ] {
            let mut key = [secret; 32];
            let request = Request {
                challenge,
                first_picture,
                ..request()
            };
            assert_eq!(
                error(Channel::pair(&mut key, id, token, generation, request)),
                Error::Invalid
            );
            assert_eq!(key, [0; 32]);
        }
        let mut key = [9; 32];
        let (host, invitation) = Channel::pair(&mut key, ID, &max, GENERATION, request()).unwrap();
        assert_eq!(key, [0; 32]);
        let mut client = invitation.accept(&max, GENERATION, request()).unwrap();
        assert_eq!(&host.id, &ID);
        let record = client
            .seal(
                FIRST,
                Event::Key {
                    code: 0x04,
                    down: true,
                },
            )
            .unwrap();
        assert_eq!(record.len(), RECORD);
    }

    #[test]
    fn record_layout_and_independent_crypto() {
        use ring::{aead, digest, hmac};

        let (mut host, mut client) = peers();
        let event = Event::Move { x: 17, y: 9000 };
        let picture = FIRST + 2;
        let record = client.seal(picture, event).unwrap();
        assert_eq!(record.len(), RECORD);
        assert_eq!(&record[..4], b"RWIP");
        assert_eq!(&record[4..8], &[1, 0, 0, 0]);
        assert_eq!(&record[8..16], &GENERATION.to_le_bytes());
        assert_eq!(&record[16..32], &ID);
        assert_eq!(&record[32..40], &1u64.to_le_bytes());
        assert_eq!(&record[40..48], &picture.to_le_bytes());

        let mut context = record[..32].to_vec();
        context.extend_from_slice(digest::digest(&digest::SHA256, OWNER.as_bytes()).as_ref());
        context.extend_from_slice(&CHALLENGE);
        context.extend_from_slice(&FIRST.to_le_bytes());
        context.extend_from_slice(&27u64.to_le_bytes());
        context.extend_from_slice(&53u64.to_le_bytes());
        let material = hmac::sign(&hmac::Key::new(hmac::HMAC_SHA256, &[SECRET; 32]), &context);
        let key = aead::UnboundKey::new(&aead::CHACHA20_POLY1305, material.as_ref()).unwrap();
        let mut nonce = [0u8; 12];
        nonce[4..].copy_from_slice(&1u64.to_le_bytes());
        let mut encrypted = record[48..].to_vec();
        let plain = aead::LessSafeKey::new(key)
            .open_in_place(
                aead::Nonce::assume_unique_for_key(nonce),
                aead::Aad::from(&record[..48]),
                &mut encrypted,
            )
            .unwrap();
        let expected = event.encode().unwrap();
        assert_eq!(&plain[..], &expected[..]);

        let (opened_picture, opened_event) = host.open(&record).unwrap();
        assert_eq!(opened_picture, picture);
        assert!(opened_event == event);
        assert_eq!(host.received, 1);
        assert_eq!(host.picture, picture);
    }

    #[test]
    fn record_bounds_and_corruption_fail_closed() {
        for index in 0..RECORD {
            let (mut host, mut client) = peers();
            let record = client
                .seal(
                    FIRST,
                    Event::Button {
                        x: 4,
                        y: 5,
                        button: 2,
                        down: true,
                    },
                )
                .unwrap();
            let mut bad = record.clone();
            bad[index] ^= 0x80;
            assert!(matches!(
                error(host.open(&bad)),
                Error::Invalid | Error::Stale
            ));
            assert!(host.retired);
            assert_eq!(host.key, [0; 32]);
            assert_eq!(error(host.open(&record)), Error::Unavailable);
            assert_eq!(host.received, 0);
        }

        for length in [0usize, 1, 47, 48, 63, 64, 79] {
            let (mut host, mut client) = peers();
            let record = client
                .seal(
                    FIRST,
                    Event::Key {
                        code: 0x04,
                        down: true,
                    },
                )
                .unwrap();
            assert_eq!(error(host.open(&record[..length])), Error::Invalid);
            assert!(host.retired);
            assert_eq!(host.key, [0; 32]);
        }
        let (mut host, mut client) = peers();
        let record = client.seal(FIRST, Event::Release).unwrap();
        let mut longer = record.clone();
        longer.push(0);
        assert_eq!(error(host.open(&longer)), Error::Invalid);
        assert!(host.retired);

        // A previously authenticated event followed by corruption still
        // retires the receiver without advancing to the bad record.
        let (mut host, mut client) = peers();
        let first = client
            .seal(
                FIRST,
                Event::Key {
                    code: 0x04,
                    down: true,
                },
            )
            .unwrap();
        let second = client
            .seal(
                FIRST,
                Event::Key {
                    code: 0x04,
                    down: false,
                },
            )
            .unwrap();
        host.open(&first).unwrap();
        let mut bad = second;
        bad[70] ^= 1;
        assert_eq!(error(host.open(&bad)), Error::Invalid);
        assert!(host.retired);
        assert_eq!(host.received, 1);
        assert_eq!(error(host.open(&first)), Error::Unavailable);
    }

    #[test]
    fn ordered_sequence_replay_omission_and_terminal_release() {
        let (mut host, mut client) = peers();
        let first = client
            .seal(
                FIRST,
                Event::Key {
                    code: 0xe0,
                    down: true,
                },
            )
            .unwrap();
        let second = client
            .seal(
                FIRST,
                Event::Key {
                    code: 0xe0,
                    down: false,
                },
            )
            .unwrap();
        let third = client
            .seal(FIRST + 1, Event::Move { x: 10, y: 20 })
            .unwrap();
        assert_eq!(&first[32..40], &1u64.to_le_bytes());
        assert_eq!(&second[32..40], &2u64.to_le_bytes());
        assert_eq!(&third[32..40], &3u64.to_le_bytes());
        assert!(
            host.open(&first).unwrap().1
                == Event::Key {
                    code: 0xe0,
                    down: true
                }
        );
        assert_eq!(error(host.open(&first)), Error::Stale);
        assert!(host.retired);
        assert_eq!(error(host.open(&second)), Error::Unavailable);
        assert_eq!(host.received, 1);

        let (mut host, mut client) = peers();
        let first = client
            .seal(
                FIRST,
                Event::Key {
                    code: 0x04,
                    down: true,
                },
            )
            .unwrap();
        let second = client
            .seal(
                FIRST,
                Event::Key {
                    code: 0x04,
                    down: false,
                },
            )
            .unwrap();
        assert_eq!(error(host.open(&second)), Error::Stale);
        assert!(host.retired);
        assert_eq!(error(host.open(&first)), Error::Unavailable);
        assert_eq!(host.received, 0);

        let (mut host, mut client) = peers();
        let press = client
            .seal(
                FIRST,
                Event::Key {
                    code: 0x04,
                    down: true,
                },
            )
            .unwrap();
        let release = client.seal(FIRST + 3, Event::Release).unwrap();
        assert_eq!(&release[32..40], &2u64.to_le_bytes());
        assert!(
            host.open(&press).unwrap().1
                == Event::Key {
                    code: 0x04,
                    down: true
                }
        );
        let (picture, event) = host.open(&release).unwrap();
        assert_eq!(picture, FIRST + 3);
        assert!(event == Event::Release);
        assert!(host.retired);
        assert_eq!(host.key, [0; 32]);
        assert_eq!(error(host.open(&release)), Error::Unavailable);

        let (mut host2, mut client2) = peers();
        let release = client2.seal(FIRST, Event::Release).unwrap();
        assert!(client2.retired);
        assert_eq!(client2.key, [0; 32]);
        assert_eq!(
            error(client2.seal(
                FIRST,
                Event::Key {
                    code: 0x04,
                    down: true
                }
            )),
            Error::Unavailable
        );
        assert!(host2.open(&release).unwrap().1 == Event::Release);
        assert!(host2.retired);
        assert_eq!(host2.key, [0; 32]);

        // Rejected local encoding or stale picture does not consume a
        // sequence or retire the sender before any record was produced.
        let (mut host, mut client) = peers();
        assert_eq!(
            error(client.seal(
                FIRST,
                Event::Key {
                    code: 0x03,
                    down: true
                }
            )),
            Error::Invalid
        );
        assert_eq!(error(client.seal(FIRST - 1, Event::Release)), Error::Stale);
        assert_eq!(client.sent, 0);
        assert!(!client.retired);
        let record = client.seal(FIRST, Event::Release).unwrap();
        assert_eq!(&record[32..40], &1u64.to_le_bytes());
        host.open(&record).unwrap();
    }

    #[test]
    fn picture_counters_and_sequence_exhaustion() {
        let (mut host, mut client) = peers();
        assert_eq!(error(client.seal(FIRST - 1, Event::Release)), Error::Stale);
        assert_eq!(error(client.seal(0, Event::Release)), Error::Stale);
        assert_eq!(client.sent, 0);
        let first = client
            .seal(
                FIRST,
                Event::Key {
                    code: 0x04,
                    down: true,
                },
            )
            .unwrap();
        let same = client
            .seal(
                FIRST,
                Event::Key {
                    code: 0x04,
                    down: false,
                },
            )
            .unwrap();
        let later = client.seal(FIRST + 50, Event::Move { x: 1, y: 2 }).unwrap();
        assert_eq!(error(client.seal(FIRST - 1, Event::Release)), Error::Stale);
        assert_eq!(client.sent, 3);
        assert!(
            host.open(&first).unwrap().1
                == Event::Key {
                    code: 0x04,
                    down: true
                }
        );
        assert!(
            host.open(&same).unwrap().1
                == Event::Key {
                    code: 0x04,
                    down: false
                }
        );
        let (picture, event) = host.open(&later).unwrap();
        assert_eq!(picture, FIRST + 50);
        assert!(event == Event::Move { x: 1, y: 2 });

        // A buggy sender can still authenticate a regressing picture.
        // Set only its local floor back, leaving the host floor intact.
        let (mut host, mut client) = peers();
        client.picture = FIRST - 1;
        let lower_first = client.seal(FIRST - 1, Event::Move { x: 1, y: 1 }).unwrap();
        assert_eq!(error(host.open(&lower_first)), Error::Stale);
        assert!(host.retired);
        assert_eq!(host.key, [0; 32]);

        let (mut host, mut client) = peers();
        let first = client.seal(FIRST + 5, Event::Move { x: 2, y: 3 }).unwrap();
        host.open(&first).unwrap();
        client.picture = FIRST + 4;
        let lower_next = client.seal(FIRST + 4, Event::Move { x: 2, y: 3 }).unwrap();
        assert_eq!(error(host.open(&lower_next)), Error::Stale);
        assert!(host.retired);
        assert_eq!(host.received, 1);

        let (mut host, mut client) = peers();
        client.sent = u64::MAX - 1;
        host.received = u64::MAX - 1;
        let last = client
            .seal(
                FIRST,
                Event::Key {
                    code: 0x04,
                    down: true,
                },
            )
            .unwrap();
        assert_eq!(&last[32..40], &u64::MAX.to_le_bytes());
        assert_eq!(
            error(client.seal(
                FIRST,
                Event::Key {
                    code: 0x04,
                    down: false
                }
            )),
            Error::Stale
        );
        assert!(client.retired);
        assert_eq!(client.key, [0; 32]);
        let (picture, event) = host.open(&last).unwrap();
        assert_eq!(picture, FIRST);
        assert!(
            event
                == Event::Key {
                    code: 0x04,
                    down: true
                }
        );
        assert_eq!(host.received, u64::MAX);
        assert_eq!(error(host.open(&last)), Error::Stale);
        assert!(host.retired);
        assert_eq!(host.key, [0; 32]);
    }

    #[test]
    fn role_reflection_cross_session_and_key_separation() {
        let (mut host, mut client) = peers();
        assert_eq!(error(host.seal(FIRST, Event::Release)), Error::Denied);
        assert_eq!(error(client.open(&[])), Error::Denied);
        assert!(!host.retired);
        assert!(!client.retired);
        assert_eq!(host.sent, 0);
        assert_eq!(client.received, 0);
        let first = client
            .seal(
                FIRST,
                Event::Key {
                    code: 0x04,
                    down: true,
                },
            )
            .unwrap();
        let second = client
            .seal(
                FIRST,
                Event::Key {
                    code: 0x04,
                    down: false,
                },
            )
            .unwrap();
        assert_eq!(error(client.open(&first)), Error::Denied);
        assert_eq!(
            error(host.seal(FIRST, Event::Move { x: 0, y: 0 })),
            Error::Denied
        );
        assert!(!client.retired);
        assert!(!host.retired);
        assert!(
            host.open(&first).unwrap().1
                == Event::Key {
                    code: 0x04,
                    down: true
                }
        );
        assert!(
            host.open(&second).unwrap().1
                == Event::Key {
                    code: 0x04,
                    down: false
                }
        );

        // Another session with the same observable header identifiers but a
        // fresh secret, challenge or first picture derives a different key.
        for (secret, challenge, first_picture) in [
            (SECRET + 1, CHALLENGE, FIRST),
            (SECRET, [5; 16], FIRST),
            (SECRET, CHALLENGE, FIRST + 1),
        ] {
            let (_other_host, mut other_client) = peers_with(
                secret,
                ID,
                OWNER,
                GENERATION,
                Request {
                    challenge,
                    first_picture,
                    ..request()
                },
            );
            let record = other_client
                .seal(first_picture, Event::Move { x: 1, y: 2 })
                .unwrap();
            let (mut fresh_host, _) = peers();
            assert_eq!(error(fresh_host.open(&record)), Error::Invalid);
            assert!(fresh_host.retired);
            assert_eq!(fresh_host.key, [0; 32]);
        }

        // Different binding identifiers are rejected before authentication.
        for (id, generation) in [([2; 16], GENERATION), (ID, GENERATION + 1)] {
            let (_other_host, mut other_client) =
                peers_with(SECRET, id, OWNER, generation, request());
            let record = other_client
                .seal(FIRST, Event::Move { x: 1, y: 2 })
                .unwrap();
            let (mut fresh_host, _) = peers();
            assert_eq!(error(fresh_host.open(&record)), Error::Stale);
            assert!(fresh_host.retired);
        }

        let secret = [17; 32];
        let attachment = attachment_digest(OWNER).unwrap();
        let base = derive_key(&secret, ID, attachment, GENERATION, request());
        for other in [
            derive_key(&[18; 32], ID, attachment, GENERATION, request()),
            derive_key(&secret, [2; 16], attachment, GENERATION, request()),
            derive_key(
                &secret,
                ID,
                attachment_digest("different").unwrap(),
                GENERATION,
                request(),
            ),
            derive_key(&secret, ID, attachment, GENERATION + 1, request()),
        ] {
            assert_ne!(*base, *other);
        }
        for other in [
            Request {
                challenge: [2; 16],
                ..request()
            },
            Request {
                first_picture: FIRST + 1,
                ..request()
            },
            Request {
                window: 28,
                ..request()
            },
            Request {
                incarnation: 54,
                ..request()
            },
        ] {
            assert_ne!(
                *base,
                *derive_key(&secret, ID, attachment, GENERATION, other)
            );
        }
    }
}
