//! Work clipboard adapter bridging `nightjar_core::work_clipboard` (UTF-8 text,
//! RGBA8 images, and display-only file offers) with live SDL3 OS clipboard
//! (`SDL_GetClipboardText` / `SDL_SetClipboardText`), revision tracking, loop
//! prevention, grant ceilings, and immediate teardown wipe.
//!
//! File offers carry only display names and opaque share/source/version/hash
//! metadata—never filesystem paths—and always require explicit user acceptance
//! before starting a [`nightjar_core::work_files::Transfer`].

use std::collections::BTreeMap;
use std::ffi::{CStr, CString};

use nightjar_core::work_clipboard::{Access, Error as ClipboardError, FileEntry, Format, Item, Revision};
use sdl3_sys::everything::*;

/// Platform OS clipboard read/write interface for Workstation Mode.
pub trait WorkClipboardBackend {
    /// Reads current UTF-8 text from the local OS clipboard, if any.
    fn get_text(&self) -> Result<Option<String>, String>;
    /// Writes UTF-8 text to the local OS clipboard.
    fn set_text(&mut self, text: &str) -> Result<(), String>;
    /// Clears any local session bridge state on teardown or revocation.
    fn clear_session_state(&mut self) {}
}

/// Live SDL3 OS clipboard backend (`SDL_GetClipboardText` / `SDL_SetClipboardText`).
#[derive(Default)]
pub struct SdlWorkClipboard;

impl SdlWorkClipboard {
    pub fn new() -> Self {
        Self
    }
}

impl WorkClipboardBackend for SdlWorkClipboard {
    fn get_text(&self) -> Result<Option<String>, String> {
        // SAFETY: SDL clipboard APIs require video subsystem initialization on the main thread.
        unsafe {
            if SDL_WasInit(SDL_INIT_VIDEO) == 0 {
                return Ok(None);
            }
            if !SDL_HasClipboardText() {
                return Ok(None);
            }
            let ptr = SDL_GetClipboardText();
            if ptr.is_null() {
                return Err(crate::sdl::error());
            }
            let text = CStr::from_ptr(ptr).to_string_lossy().into_owned();
            SDL_free(ptr.cast());
            Ok(Some(text))
        }
    }

    fn set_text(&mut self, text: &str) -> Result<(), String> {
        // SAFETY: SDL clipboard APIs require video subsystem initialization on the main thread.
        unsafe {
            if SDL_WasInit(SDL_INIT_VIDEO) == 0 {
                return Ok(());
            }
        }
        let cstr = CString::new(text).map_err(|e| e.to_string())?;
        // SAFETY: valid NUL-terminated UTF-8 string copied by SDL3.
        if unsafe { SDL_SetClipboardText(cstr.as_ptr()) } {
            Ok(())
        } else {
            Err(crate::sdl::error())
        }
    }
}

/// Pending workstation file offer awaiting explicit user acceptance.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PendingFileOffer {
    pub offer_id: u64,
    pub share: u64,
    pub source: u64,
    pub version: u64,
    pub size: u64,
    pub sha256: [u8; 32],
    pub name: String,
    pub accepted: bool,
}

/// Decoded clipboard payload published to or read from the local desktop OS.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DesktopClipboardPayload {
    Text(String),
    RgbaImage {
        width: u32,
        height: u32,
        rgba: Vec<u8>,
    },
    FileOffers(Vec<PendingFileOffer>),
}

/// Stateful desktop adapter for the private Work clipboard channel.
pub struct WorkClipboardAdapter {
    access: Access,
    local_revision: u64,
    next_offer_id: u64,
    pending_offers: BTreeMap<u64, PendingFileOffer>,
    last_received: Option<DesktopClipboardPayload>,
    /// True when an inbound remote text payload has not yet been written to the OS clipboard.
    pending_os_publish: bool,
    /// Last UTF-8 text synchronized across the OS boundary (loop prevention).
    last_synced_text: Option<String>,
    /// Revision at which `last_synced_text` was recorded.
    last_synced_revision: Option<Revision>,
}

impl Default for WorkClipboardAdapter {
    fn default() -> Self {
        Self::new()
    }
}

impl WorkClipboardAdapter {
    pub fn new() -> Self {
        Self {
            access: Access::default(),
            local_revision: 1,
            next_offer_id: 1,
            pending_offers: BTreeMap::new(),
            last_received: None,
            pending_os_publish: false,
            last_synced_text: None,
            last_synced_revision: None,
        }
    }

    pub fn access(&self) -> Access {
        self.access
    }

    /// Updates the local clipboard consent ceiling (caller must intersect with host grants).
    pub fn set_access(&mut self, access: Access) {
        self.access = access;
        if !access.read {
            self.pending_os_publish = false;
        }
        if !access.read && !access.write {
            self.clear_staged();
        }
    }

    pub fn current_revision(&self) -> Revision {
        Revision::new(self.local_revision.max(1)).expect("nonzero local revision")
    }

    /// Revision at which the last OS clipboard text was synchronized, if any.
    pub fn last_synced_revision(&self) -> Option<Revision> {
        self.last_synced_revision
    }

    /// Advances and returns the next local clipboard revision (e.g. on local copy or paste).
    pub fn bump_revision(&mut self) -> Result<Revision, ClipboardError> {
        let next = self
            .local_revision
            .checked_add(1)
            .ok_or(ClipboardError::Stale)?;
        self.local_revision = next;
        Revision::new(next).ok_or(ClipboardError::Stale)
    }

    /// Validates that `format` is permitted for outbound copy (client -> workstation).
    pub fn can_copy(&self, format: Format) -> bool {
        match format {
            Format::Text | Format::Image => self.access.write,
            Format::Files => self.access.write && self.access.files_write,
        }
    }

    /// Validates that `format` is permitted for inbound paste (workstation -> client).
    pub fn can_paste(&self, format: Format) -> bool {
        match format {
            Format::Text | Format::Image => self.access.read,
            Format::Files => self.access.read && self.access.files_read,
        }
    }

    /// Converts an authenticated inbound [`Item`] from `work_clipboard::Clipboard::paste`
    /// into a [`DesktopClipboardPayload`], enforcing local read grants and registering
    /// display-only file offers without writing anything to disk.
    pub fn accept_remote_item(
        &mut self,
        expected: Revision,
        item: Item,
    ) -> Result<(Revision, DesktopClipboardPayload), ClipboardError> {
        if expected != self.current_revision() {
            return Err(ClipboardError::Conflict);
        }
        let format = item.format();
        if !self.can_paste(format) {
            return Err(ClipboardError::Denied);
        }
        item.validate()?;
        let payload = match &item {
            Item::Text(text) => DesktopClipboardPayload::Text(text.clone()),
            Item::Image {
                width,
                height,
                rgba,
            } => DesktopClipboardPayload::RgbaImage {
                width: *width,
                height: *height,
                rgba: rgba.clone(),
            },
            Item::Files(entries) => {
                let offers = self.register_file_offers(entries);
                DesktopClipboardPayload::FileOffers(offers)
            }
        };
        let next = self.bump_revision()?;
        self.pending_os_publish = matches!(payload, DesktopClipboardPayload::Text(_));
        self.last_received = Some(payload.clone());
        Ok((next, payload))
    }

    /// Publishes any newly arrived remote UTF-8 text payload into the local OS clipboard
    /// (`backend`), strictly gated by `access.read` and recording loop-suppression state.
    pub fn publish_inbound_to_os<B: WorkClipboardBackend + ?Sized>(
        &mut self,
        backend: &mut B,
    ) -> Result<bool, String> {
        if !self.access.read {
            self.pending_os_publish = false;
            return Ok(false);
        }
        if !self.pending_os_publish {
            return Ok(false);
        }
        let Some(DesktopClipboardPayload::Text(text)) = self.last_received.clone() else {
            self.pending_os_publish = false;
            return Ok(false);
        };
        backend.set_text(&text)?;
        self.replace_last_synced_text(Some(text));
        self.last_synced_revision = Some(self.current_revision());
        self.pending_os_publish = false;
        Ok(true)
    }

    /// Reads local OS clipboard text for outbound sync to the workstation, strictly gated
    /// by `access.write` and suppressing echo loops for text we just published or sent.
    pub fn read_outbound_from_os<B: WorkClipboardBackend + ?Sized>(
        &self,
        backend: &B,
    ) -> Result<Option<DesktopClipboardPayload>, String> {
        if !self.access.write {
            return Ok(None);
        }
        let Some(text) = backend.get_text()? else {
            return Ok(None);
        };
        if text.is_empty() {
            return Ok(None);
        }
        if self.last_synced_text.as_deref() == Some(text.as_str()) {
            return Ok(None);
        }
        let payload = DesktopClipboardPayload::Text(text);
        if self.prepare_outbound_item(payload.clone()).is_err() {
            return Ok(None);
        }
        Ok(Some(payload))
    }

    /// Records `text` as the most recently synchronized outbound clipboard text at the
    /// current revision so subsequent OS polls do not re-send the same content.
    pub fn note_outbound_synced(&mut self, text: &str) {
        self.replace_last_synced_text(Some(text.to_owned()));
        self.last_synced_revision = Some(self.current_revision());
    }

    fn replace_last_synced_text(&mut self, next: Option<String>) {
        if let Some(mut old) = self.last_synced_text.take() {
            // SAFETY: overwriting UTF-8 bytes with NUL keeps valid UTF-8 before drop.
            unsafe { old.as_bytes_mut().fill(0) };
        }
        self.last_synced_text = next;
    }

    fn register_file_offers(&mut self, entries: &[FileEntry]) -> Vec<PendingFileOffer> {
        self.pending_offers.clear();
        let mut out = Vec::with_capacity(entries.len());
        for entry in entries {
            let offer_id = self.next_offer_id;
            self.next_offer_id = self.next_offer_id.saturating_add(1);
            let offer = PendingFileOffer {
                offer_id,
                share: entry.share,
                source: entry.source,
                version: entry.version,
                size: entry.size,
                sha256: entry.sha256,
                name: entry.name.clone(),
                accepted: false,
            };
            self.pending_offers.insert(offer_id, offer.clone());
            out.push(offer);
        }
        out
    }

    /// Builds an outbound [`Item`] from local desktop text or RGBA8 image bytes, enforcing
    /// write grants and wire item validation before sealing.
    pub fn prepare_outbound_item(
        &self,
        payload: DesktopClipboardPayload,
    ) -> Result<Item, ClipboardError> {
        let item = match payload {
            DesktopClipboardPayload::Text(text) => Item::Text(text),
            DesktopClipboardPayload::RgbaImage {
                width,
                height,
                rgba,
            } => Item::Image {
                width,
                height,
                rgba,
            },
            DesktopClipboardPayload::FileOffers(offers) => {
                let entries = offers
                    .into_iter()
                    .map(|offer| FileEntry {
                        share: offer.share,
                        source: offer.source,
                        version: offer.version,
                        size: offer.size,
                        sha256: offer.sha256,
                        name: offer.name,
                    })
                    .collect();
                Item::Files(entries)
            }
        };
        if !self.can_copy(item.format()) {
            return Err(ClipboardError::Denied);
        }
        item.validate()?;
        Ok(item)
    }

    /// Lists all pending workstation file offers awaiting explicit user consent.
    pub fn pending_file_offers(&self) -> Vec<PendingFileOffer> {
        self.pending_offers.values().cloned().collect()
    }

    /// Marks a pending file offer as accepted by the user and returns its metadata for transfer.
    pub fn accept_file_offer(&mut self, offer_id: u64) -> Option<PendingFileOffer> {
        let offer = self.pending_offers.get_mut(&offer_id)?;
        offer.accepted = true;
        Some(offer.clone())
    }

    /// Declines and removes a pending file offer.
    pub fn decline_file_offer(&mut self, offer_id: u64) -> bool {
        self.pending_offers.remove(&offer_id).is_some()
    }

    /// Returns the last received remote payload, if not cleared.
    pub fn last_received(&self) -> Option<&DesktopClipboardPayload> {
        self.last_received.as_ref()
    }

    fn clear_staged(&mut self) {
        self.pending_offers.clear();
        self.pending_os_publish = false;
        self.last_synced_revision = None;
        self.replace_last_synced_text(None);
        if let Some(payload) = self.last_received.take() {
            match payload {
                DesktopClipboardPayload::Text(mut text) => {
                    // SAFETY: overwriting UTF-8 buffer with NUL bytes keeps valid UTF-8.
                    unsafe { text.as_bytes_mut().fill(0) };
                }
                DesktopClipboardPayload::RgbaImage { mut rgba, .. } => {
                    rgba.fill(0);
                }
                DesktopClipboardPayload::FileOffers(_) => {}
            }
        }
    }

    /// Immediately revokes clipboard grants and wipes all staged payloads and pending offers
    /// (called on focus loss, ReleaseInput, disconnect, handoff, or revocation).
    pub fn teardown(&mut self) {
        self.access = Access::default();
        self.clear_staged();
    }

    /// Immediately revokes clipboard grants, wipes all staged state, and resets `backend`.
    pub fn teardown_with_backend<B: WorkClipboardBackend + ?Sized>(&mut self, backend: &mut B) {
        self.teardown();
        backend.clear_session_state();
    }
}

impl Drop for WorkClipboardAdapter {
    fn drop(&mut self) {
        self.clear_staged();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Default)]
    struct FakeClipboardBackend {
        os_text: Option<String>,
        get_calls: std::cell::Cell<u64>,
        set_calls: u64,
        clear_calls: u64,
    }

    impl WorkClipboardBackend for FakeClipboardBackend {
        fn get_text(&self) -> Result<Option<String>, String> {
            self.get_calls.set(self.get_calls.get() + 1);
            Ok(self.os_text.clone())
        }

        fn set_text(&mut self, text: &str) -> Result<(), String> {
            self.set_calls += 1;
            self.os_text = Some(text.to_owned());
            Ok(())
        }

        fn clear_session_state(&mut self) {
            self.clear_calls += 1;
        }
    }

    #[test]
    fn os_clipboard_gating_loop_suppression_and_revocation_teardown() {
        let mut adapter = WorkClipboardAdapter::new();
        let mut backend = FakeClipboardBackend {
            os_text: Some("private-local-secret".into()),
            ..Default::default()
        };

        // Write denied: outbound read must NOT even query the OS clipboard.
        assert_eq!(adapter.read_outbound_from_os(&backend).unwrap(), None);
        assert_eq!(backend.get_calls.get(), 0);

        // Grant read+write and accept a remote item -> publishes to OS once.
        adapter.set_access(Access {
            read: true,
            write: true,
            files_read: false,
            files_write: false,
        });
        let rev1 = adapter.current_revision();
        let (rev2, _) = adapter
            .accept_remote_item(rev1, Item::Text("from-workstation".into()))
            .unwrap();
        assert!(adapter.publish_inbound_to_os(&mut backend).unwrap());
        assert_eq!(backend.os_text.as_deref(), Some("from-workstation"));
        assert_eq!(backend.set_calls, 1);
        assert_eq!(adapter.last_synced_revision(), Some(rev2));

        // Second publish is a no-op; polling OS clipboard suppresses echo loop!
        assert!(!adapter.publish_inbound_to_os(&mut backend).unwrap());
        assert_eq!(adapter.read_outbound_from_os(&backend).unwrap(), None);
        assert_eq!(backend.get_calls.get(), 1);

        // User copies new text locally -> outbound read yields it once, then loop-suppresses.
        backend.os_text = Some("copied-on-client".into());
        assert_eq!(
            adapter.read_outbound_from_os(&backend).unwrap(),
            Some(DesktopClipboardPayload::Text("copied-on-client".into()))
        );
        adapter.note_outbound_synced("copied-on-client");
        assert_eq!(adapter.read_outbound_from_os(&backend).unwrap(), None);

        // Revoking read blocks inbound publish even if a remote item was accepted earlier.
        let rev3 = adapter.current_revision();
        let _ = adapter
            .accept_remote_item(rev3, Item::Text("should-not-publish".into()))
            .unwrap();
        adapter.set_access(Access {
            read: false,
            write: true,
            files_read: false,
            files_write: false,
        });
        assert!(!adapter.publish_inbound_to_os(&mut backend).unwrap());
        assert_eq!(backend.set_calls, 1);

        // Teardown revokes everything, wipes staged state, and notifies backend.
        adapter.teardown_with_backend(&mut backend);
        assert_eq!(adapter.access(), Access::default());
        assert!(adapter.last_received().is_none());
        assert!(adapter.last_synced_revision().is_none());
        assert_eq!(backend.clear_calls, 1);
        let calls_before = backend.get_calls.get();
        assert_eq!(adapter.read_outbound_from_os(&backend).unwrap(), None);
        assert_eq!(backend.get_calls.get(), calls_before);
    }

    #[test]
    fn enforces_grants_revision_and_teardown_wipe() {
        let mut adapter = WorkClipboardAdapter::new();
        let rev = adapter.current_revision();

        // Deny-all by default.
        assert_eq!(
            adapter.accept_remote_item(rev, Item::Text("hello".into())),
            Err(ClipboardError::Denied)
        );

        adapter.set_access(Access {
            read: true,
            write: false,
            files_read: true,
            files_write: false,
        });

        let (rev2, payload) = adapter
            .accept_remote_item(rev, Item::Text("hello".into()))
            .unwrap();
        assert_eq!(payload, DesktopClipboardPayload::Text("hello".into()));
        assert!(rev2 > rev);

        // Stale revision conflicts.
        assert_eq!(
            adapter.accept_remote_item(rev, Item::Text("again".into())),
            Err(ClipboardError::Conflict)
        );

        // Outbound copy denied when write == false.
        assert!(matches!(
            adapter.prepare_outbound_item(DesktopClipboardPayload::Text("out".into())),
            Err(ClipboardError::Denied)
        ));

        // File offer requires explicit accept and carries no path.
        let entry = FileEntry {
            share: 1,
            source: 2,
            version: 3,
            size: 1024,
            sha256: [9u8; 32],
            name: "report.pdf".into(),
        };
        let (_, payload) = adapter
            .accept_remote_item(rev2, Item::Files(vec![entry]))
            .unwrap();
        let DesktopClipboardPayload::FileOffers(offers) = payload else {
            panic!("expected file offers");
        };
        assert_eq!(offers.len(), 1);
        assert!(!offers[0].accepted);
        let accepted = adapter.accept_file_offer(offers[0].offer_id).unwrap();
        assert!(accepted.accepted);
        assert_eq!(accepted.name, "report.pdf");

        // Teardown wipes staged items, offers, and access.
        adapter.teardown();
        assert_eq!(adapter.access(), Access::default());
        assert!(adapter.pending_file_offers().is_empty());
        assert!(adapter.last_received().is_none());
    }
}
