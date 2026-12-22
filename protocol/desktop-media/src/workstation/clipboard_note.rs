//! A note beside Nightjar's settings while something from Work is on this computer's clipboard. Leaving Work
//! clears it; when Nightjar crashes or is killed instead, or another program keeps the clipboard busy, the next
//! window that gets the focus does.
//!
//! The note never holds the text: only 32 bits of a salted hash, enough to recognise the copy and too few to
//! tell which of many guesses it was.

use std::fs::{File, OpenOptions};
use std::io::{Read, Seek, Write};
use std::path::{Path, PathBuf};

use nightjar_core::http::launch::random_ri_key;
use nightjar_core::update::sha256_hex;
use rubylight_protocol::clipboard_sync::content_hash_rgba;

use super::clipboard::WorkClipboardBackend;
use super::volatile_zero_string;

const NAME: &str = "work-clipboard.note";
const SALT: usize = 32;
const MARK: usize = 8;

/// `inner` with the note. The note's file is locked while its Nightjar runs, so a second one leaves it alone.
pub struct NotedClipboard<B> {
    inner: B,
    path: PathBuf,
    note: Option<File>,
    /// Work still runs and wants its copy to stay.
    live: bool,
}

fn mark(salt: &str, content: &[u8]) -> String {
    let mut salted = salt.as_bytes().to_vec();
    salted.extend_from_slice(content);
    let mut hash = sha256_hex(&salted);
    super::volatile_zero_bytes(&mut salted);
    hash.truncate(MARK);
    hash
}

fn picture(width: u32, height: u32, rgba: &[u8]) -> Vec<u8> {
    let mut content = b"picture".to_vec();
    content.extend(width.to_le_bytes());
    content.extend(height.to_le_bytes());
    content.extend(content_hash_rgba(width, height, rgba).to_le_bytes());
    content
}

impl<B: WorkClipboardBackend> NotedClipboard<B> {
    pub fn new(inner: B, dir: &Path) -> Self {
        Self {
            inner,
            path: dir.join(NAME),
            note: None,
            live: false,
        }
    }

    /// The note's file, locked. `None` if there is none or another Nightjar holds it.
    fn open(&self, create: bool) -> Option<File> {
        let mut options = OpenOptions::new();
        options.read(true).write(true).create(create);
        // OS intent: on POSIX only the owner reads the note; Windows' settings folder is the owner's anyway.
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
        let file = options.open(&self.path).ok()?;
        file.try_lock().ok()?;
        Some(file)
    }

    fn remember(&mut self, content: &[u8]) {
        self.live = true;
        if self.note.is_none() {
            self.note = self.open(true);
        }
        let salt = sha256_hex(&random_ri_key());
        let salt = &salt[..SALT];
        let line = format!("{salt}{}", mark(salt, content));
        let written = self.note.as_mut().is_some_and(|file| {
            file.set_len(0).is_ok()
                && file.rewind().is_ok()
                && file.write_all(line.as_bytes()).is_ok()
        });
        if !written {
            eprintln!(
                "Work's copy could not be noted; it stays on the clipboard if Nightjar is killed"
            );
        }
    }

    fn forget(&mut self) {
        self.live = false;
        if self.note.take().is_some() {
            let _ = std::fs::remove_file(&self.path);
        }
    }

    /// Whether the clipboard holds what `line` stands for. `None`: it can't be read just now.
    fn holds(&self, line: &str) -> Option<bool> {
        let (salt, noted) = line.split_at_checked(SALT)?;
        if let Some(mut text) = self.inner.get_text().ok()? {
            let same = mark(salt, text.as_bytes()) == noted;
            volatile_zero_string(&mut text);
            return Some(same);
        }
        let Some((width, height, mut rgba)) = self.inner.get_image_rgba().ok()? else {
            return Some(false);
        };
        let same = mark(salt, &picture(width, height, &rgba)) == noted;
        super::volatile_zero_bytes(&mut rgba);
        Some(same)
    }
}

impl<B: WorkClipboardBackend> WorkClipboardBackend for NotedClipboard<B> {
    fn get_text(&self) -> Result<Option<String>, String> {
        self.inner.get_text()
    }

    fn set_text(&mut self, text: &str) -> Result<(), String> {
        self.inner.set_text(text)?;
        self.remember(text.as_bytes());
        Ok(())
    }

    fn get_image_rgba(&self) -> Result<Option<(u32, u32, Vec<u8>)>, String> {
        self.inner.get_image_rgba()
    }

    fn set_image_rgba(&mut self, width: u32, height: u32, rgba: &[u8]) -> Result<(), String> {
        self.inner.set_image_rgba(width, height, rgba)?;
        self.remember(&picture(width, height, rgba));
        Ok(())
    }

    fn note_external_clipboard_update(&mut self) {
        let before = self.inner.local_change_seq();
        self.inner.note_external_clipboard_update();
        if self.inner.local_change_seq() != before {
            self.forget();
        }
    }

    fn local_change_seq(&self) -> u64 {
        self.inner.local_change_seq()
    }

    fn owns_current_os_clipboard(&self) -> bool {
        self.inner.owns_current_os_clipboard()
    }

    fn clear_session_state(&mut self) {
        self.inner.clear_session_state();
        self.live = false;
        self.clear_left_over();
    }

    fn clear_os(&mut self) {
        self.inner.clear_os();
    }

    fn clear_left_over(&mut self) {
        if self.live {
            return;
        }
        if self.note.is_none() {
            self.note = self.open(false);
        }
        let mut line = String::new();
        let Some(Ok(_)) = self.note.as_mut().map(|file| {
            file.rewind()?;
            file.read_to_string(&mut line)
        }) else {
            return;
        };
        if line.len() != SALT + MARK || !line.is_ascii() {
            return self.forget();
        }
        if self.holds(&line) == Some(true) {
            self.inner.clear_os();
        }
        // Busy, or not cleared: the next focus tries again.
        if self.holds(&line) == Some(false) {
            self.forget();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;
    use std::rc::Rc;

    /// The computer's clipboard, which outlives a Nightjar.
    #[derive(Default)]
    struct Os {
        text: Option<String>,
        image: Option<(u32, u32, Vec<u8>)>,
        busy: bool,
        changes: u64,
    }

    #[derive(Clone, Default)]
    struct Fake(Rc<RefCell<Os>>);

    impl WorkClipboardBackend for Fake {
        fn get_text(&self) -> Result<Option<String>, String> {
            let os = self.0.borrow();
            if os.busy {
                Err("busy".into())
            } else {
                Ok(os.text.clone())
            }
        }
        fn set_text(&mut self, text: &str) -> Result<(), String> {
            self.0.borrow_mut().text = Some(text.into());
            Ok(())
        }
        fn get_image_rgba(&self) -> Result<Option<(u32, u32, Vec<u8>)>, String> {
            Ok(self.0.borrow().image.clone())
        }
        fn set_image_rgba(&mut self, width: u32, height: u32, rgba: &[u8]) -> Result<(), String> {
            let mut os = self.0.borrow_mut();
            (os.text, os.image) = (None, Some((width, height, rgba.to_vec())));
            Ok(())
        }
        fn note_external_clipboard_update(&mut self) {
            self.0.borrow_mut().changes += 1;
        }
        fn local_change_seq(&self) -> u64 {
            self.0.borrow().changes
        }
        fn clear_session_state(&mut self) {
            self.clear_os();
        }
        fn clear_os(&mut self) {
            let mut os = self.0.borrow_mut();
            if !os.busy {
                (os.text, os.image) = (None, None);
            }
        }
    }

    struct Folder(PathBuf);

    impl Folder {
        fn new(name: &str) -> Self {
            let path = std::env::temp_dir().join(format!("nightjar-{name}-{}", std::process::id()));
            std::fs::create_dir_all(&path).unwrap();
            Self(path)
        }
        fn note(&self) -> PathBuf {
            self.0.join(NAME)
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn text(os: &Fake) -> Option<String> {
        os.0.borrow().text.clone()
    }

    #[test]
    fn a_killed_nightjar_s_copy_goes_with_the_next_ones_first_focus() {
        let (folder, os) = (Folder::new("note-killed"), Fake::default());
        let mut killed = NotedClipboard::new(os.clone(), &folder.0);
        killed.set_text("from Work").unwrap();
        let line = std::fs::read_to_string(folder.note()).unwrap_or_default();
        assert!(!line.contains("Work"));

        let mut second = NotedClipboard::new(os.clone(), &folder.0);
        second.clear_left_over();
        assert_eq!(
            text(&os).as_deref(),
            Some("from Work"),
            "the first one still runs"
        );
        killed.clear_left_over();
        assert_eq!(
            text(&os).as_deref(),
            Some("from Work"),
            "and Work in it goes on"
        );

        drop(killed);
        os.0.borrow_mut().busy = true;
        second.clear_left_over();
        os.0.borrow_mut().busy = false;
        assert_eq!(text(&os).as_deref(), Some("from Work"));
        second.clear_left_over();
        assert_eq!(text(&os), None);
        assert!(!folder.note().exists());
    }

    #[test]
    fn a_picture_is_recognised_and_another_program_s_copy_stays() {
        let (folder, os) = (Folder::new("note-other"), Fake::default());
        let mut killed = NotedClipboard::new(os.clone(), &folder.0);
        killed.set_image_rgba(1, 2, &[7; 8]).unwrap();
        drop(killed);
        let mut next = NotedClipboard::new(os.clone(), &folder.0);
        next.clear_left_over();
        assert!(os.0.borrow().image.is_none());

        next.set_text("from Work").unwrap();
        drop(next);
        os.0.borrow_mut().text = Some("mine".into());
        let mut next = NotedClipboard::new(os.clone(), &folder.0);
        next.clear_left_over();
        assert_eq!(text(&os).as_deref(), Some("mine"));
        assert!(!folder.note().exists());
    }

    #[test]
    fn leaving_work_and_a_newer_copy_take_the_note_along() {
        let (folder, os) = (Folder::new("note-end"), Fake::default());
        let mut work = NotedClipboard::new(os.clone(), &folder.0);
        work.set_text("from Work").unwrap();
        assert!(folder.note().exists());
        work.note_external_clipboard_update();
        assert!(!folder.note().exists());

        work.set_text("more").unwrap();
        os.0.borrow_mut().busy = true;
        work.clear_session_state();
        os.0.borrow_mut().busy = false;
        assert_eq!(
            text(&os).as_deref(),
            Some("more"),
            "another program kept it busy"
        );
        work.clear_left_over();
        assert_eq!(text(&os), None);
        assert!(!folder.note().exists());
    }
}
