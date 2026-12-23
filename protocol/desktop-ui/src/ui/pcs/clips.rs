//! Recordings kept on a PC: the list, saving one here and deleting one, for the page of its details.

use super::super::*;

/// Host DVR clip API calls for the Host Details Clips browser; implemented for `HostClient` in
/// `nightjar-desktop` and fakes in unit tests.
pub trait DvrClipSource: Send + Sync {
    fn list(
        &self,
        limit: u32,
        cursor: Option<&str>,
    ) -> Result<rubylight_native_api::dvr::ClipList, String>;
    fn download(
        &self,
        id: &str,
        dest: &std::path::Path,
        progress: &mut dyn FnMut(u64, u64),
    ) -> Result<(std::path::PathBuf, u64), String>;
    fn delete(&self, id: &str) -> Result<(), String>;
    fn cancel(&self);
}

/// Live atomic byte progress of an in-flight DVR clip download.
#[derive(Default)]
pub struct ClipDownloadProgress {
    done: std::sync::atomic::AtomicU64,
    total: std::sync::atomic::AtomicU64,
}

impl ClipDownloadProgress {
    pub fn get(&self) -> (u64, u64) {
        use std::sync::atomic::Ordering;
        (
            self.done.load(Ordering::Relaxed),
            self.total.load(Ordering::Relaxed),
        )
    }

    pub fn set(&self, done: u64, total: u64) {
        use std::sync::atomic::Ordering;
        self.done.store(done, Ordering::Relaxed);
        self.total.store(total, Ordering::Relaxed);
    }
}

/// Active clip download shown with a progress bar on Host Details.
pub struct ActiveClipDownload {
    pub id: String,
    pub title: String,
    pub progress: std::sync::Arc<ClipDownloadProgress>,
}

enum ClipAnswer {
    Listed {
        ask: u64,
        append: bool,
        result: Result<rubylight_native_api::dvr::ClipList, String>,
    },
    Downloaded {
        id: String,
        result: Result<(std::path::PathBuf, u64), String>,
    },
    Deleted {
        id: String,
        result: Result<(), String>,
    },
}

/// Async Host Details browser for Stream DVR clips (list, Save to device, Delete).
#[derive(Default)]
pub struct DvrClips {
    open: Option<OpenDvrClips>,
    failed: Option<(u64, String)>,
}

pub struct OpenDvrClips {
    pub host: u64,
    source: std::sync::Arc<dyn DvrClipSource>,
    dest_dir: Result<std::path::PathBuf, String>,
    waker: crate::hosts::Waker,
    pub clips: Vec<rubylight_native_api::dvr::ClipSummary>,
    pub next_cursor: Option<String>,
    pub quota_used_bytes: u64,
    pub quota_limit_bytes: u64,
    pub loading: bool,
    ask: u64,
    pub downloading: Option<ActiveClipDownload>,
    pub deleting_id: Option<String>,
    pub confirm_delete_id: Option<String>,
    pub error: Option<String>,
    pub action_error: Option<String>,
    pub done: Option<String>,
    /// The clip `done` tells of, when it was saved on this device.
    pub saved: Option<std::path::PathBuf>,
    sender: std::sync::mpsc::Sender<ClipAnswer>,
    answers: std::sync::mpsc::Receiver<ClipAnswer>,
}

impl Drop for OpenDvrClips {
    fn drop(&mut self) {
        self.source.cancel();
    }
}

impl DvrClips {
    const PAGE_LIMIT: u32 = 50;

    /// Opens the Clips browser for `host` and fetches the first page asynchronously.
    pub fn open(
        &mut self,
        host: u64,
        source: std::sync::Arc<dyn DvrClipSource>,
        dest_dir: Result<std::path::PathBuf, String>,
        waker: crate::hosts::Waker,
    ) {
        let (sender, answers) = std::sync::mpsc::channel();
        self.failed = None;
        self.open = Some(OpenDvrClips {
            host,
            source,
            dest_dir,
            waker,
            clips: Vec::new(),
            next_cursor: None,
            quota_used_bytes: 0,
            quota_limit_bytes: 0,
            loading: false,
            ask: 0,
            downloading: None,
            deleting_id: None,
            confirm_delete_id: None,
            error: None,
            action_error: None,
            done: None,
            saved: None,
            sender,
            answers,
        });
        self.list(false);
    }

    pub fn fail(&mut self, host: u64, error: String) {
        self.open = None;
        self.failed = Some((host, error));
    }

    pub fn close(&mut self) {
        self.open = None;
        self.failed = None;
    }

    pub fn failure_for(&self, host: u64) -> Option<&str> {
        self.failed
            .as_ref()
            .filter(|(h, _)| *h == host)
            .map(|(_, e)| e.as_str())
    }

    pub fn state_for(&self, host: u64) -> Option<&OpenDvrClips> {
        self.open.as_ref().filter(|open| open.host == host)
    }

    pub fn request_confirm_delete(&mut self, host: u64, clip_id: Option<String>) {
        if let Some(open) = self.open.as_mut().filter(|o| o.host == host) {
            open.confirm_delete_id = clip_id;
        }
    }

    pub fn list(&mut self, append: bool) {
        let Some(open) = &mut self.open else { return };
        let cursor = if append {
            match open.next_cursor.clone() {
                Some(c) if !c.is_empty() => Some(c),
                _ => return,
            }
        } else {
            None
        };
        open.ask += 1;
        open.loading = true;
        open.error = None;
        let (ask, source, sender, waker) = (
            open.ask,
            open.source.clone(),
            open.sender.clone(),
            open.waker.clone(),
        );
        if let Err(e) = std::thread::Builder::new()
            .name("dvr-clips-list".into())
            .spawn(move || {
                let result = source.list(Self::PAGE_LIMIT, cursor.as_deref());
                let _ = sender.send(ClipAnswer::Listed {
                    ask,
                    append,
                    result,
                });
                waker();
            })
        {
            open.loading = false;
            open.error = Some(e.to_string());
        }
    }

    /// Downloads `clip` into OS Videos/`Nightjar Clips` on a background thread.
    pub fn save_clip(&mut self, host: u64, clip: &rubylight_native_api::dvr::ClipSummary) {
        let Some(open) = self.open.as_mut().filter(|o| o.host == host) else {
            return;
        };
        if open.downloading.is_some() {
            return;
        }
        let dir = match &open.dest_dir {
            Ok(dir) => dir.clone(),
            Err(why) => {
                open.action_error = Some(why.clone());
                return;
            }
        };
        let dest = clip_destination_path(&dir, clip);
        let progress = std::sync::Arc::new(ClipDownloadProgress::default());
        progress.set(0, clip.size_bytes);
        let id = clip.id.clone();
        let title = if clip.app_title.trim().is_empty() {
            tr("Desktop").to_owned()
        } else {
            clip.app_title.clone()
        };
        open.downloading = Some(ActiveClipDownload {
            id: id.clone(),
            title,
            progress: progress.clone(),
        });
        open.action_error = None;
        open.done = None;
        open.saved = None;
        let (source, sender, waker) =
            (open.source.clone(), open.sender.clone(), open.waker.clone());
        if let Err(e) = std::thread::Builder::new()
            .name("dvr-clip-download".into())
            .spawn(move || {
                let mut on_progress = |done: u64, total: u64| {
                    progress.set(done, total);
                    waker();
                };
                let result = source.download(&id, &dest, &mut on_progress);
                let _ = sender.send(ClipAnswer::Downloaded { id, result });
                waker();
            })
        {
            open.downloading = None;
            open.action_error = Some(e.to_string());
        }
    }

    /// Deletes a saved DVR clip on the host asynchronously (caller checks `host_control`).
    pub fn delete_clip(&mut self, host: u64, id: String) {
        let Some(open) = self.open.as_mut().filter(|o| o.host == host) else {
            return;
        };
        if open.deleting_id.is_some() {
            return;
        }
        open.confirm_delete_id = None;
        open.deleting_id = Some(id.clone());
        open.action_error = None;
        open.done = None;
        open.saved = None;
        let (source, sender, waker) =
            (open.source.clone(), open.sender.clone(), open.waker.clone());
        if let Err(e) = std::thread::Builder::new()
            .name("dvr-clip-delete".into())
            .spawn(move || {
                let result = source.delete(&id);
                let _ = sender.send(ClipAnswer::Deleted { id, result });
                waker();
            })
        {
            open.deleting_id = None;
            open.action_error = Some(e.to_string());
        }
    }

    /// Whether a clip is being saved on this device, which leaving the PC's page cancels.
    pub fn downloading(&self) -> bool {
        self.open
            .as_ref()
            .is_some_and(|open| open.downloading.is_some())
    }

    /// Polls async results and closes the browser cleanly when leaving its Host Details page.
    /// Returns an optional toast message for completed saves or deletes.
    pub fn poll(&mut self, page: Option<u64>) -> Option<String> {
        if self
            .open
            .as_ref()
            .is_some_and(|open| page != Some(open.host))
        {
            self.open = None;
        }
        if self.failed.as_ref().is_some_and(|(h, _)| page != Some(*h)) {
            self.failed = None;
        }
        let Some(open) = &mut self.open else {
            return None;
        };
        let mut toast = None;
        while let Ok(answer) = open.answers.try_recv() {
            match answer {
                ClipAnswer::Listed {
                    ask,
                    append,
                    result,
                } => {
                    if ask != open.ask {
                        continue;
                    }
                    open.loading = false;
                    match result {
                        Ok(list) => {
                            if append {
                                for clip in list.clips {
                                    if !open.clips.iter().any(|c| c.id == clip.id) {
                                        open.clips.push(clip);
                                    }
                                }
                            } else {
                                open.clips = list.clips;
                            }
                            open.next_cursor = list.next_cursor;
                            open.quota_used_bytes = list.quota_used_bytes;
                            open.quota_limit_bytes = list.quota_limit_bytes;
                            open.error = None;
                        }
                        Err(e) => {
                            open.error = Some(e);
                        }
                    }
                }
                ClipAnswer::Downloaded { id, result } => {
                    if open.downloading.as_ref().is_some_and(|d| d.id == id) {
                        open.downloading = None;
                    }
                    match result {
                        Ok((saved_path, _)) => {
                            let msg = trf(
                                en("Saved clip to {}"),
                                &[&nightjar_desktop_config::shown_path(&saved_path)],
                            );
                            open.done = Some(msg.clone());
                            open.saved = Some(saved_path);
                            open.action_error = None;
                            toast = Some(msg);
                        }
                        Err(e) => {
                            open.action_error = Some(trf(en("Could not save clip: {}"), &[&e]));
                        }
                    }
                }
                ClipAnswer::Deleted { id, result } => {
                    if open.deleting_id.as_deref() == Some(id.as_str()) {
                        open.deleting_id = None;
                    }
                    match result {
                        Ok(()) => {
                            if let Some(pos) = open.clips.iter().position(|c| c.id == id) {
                                let removed = open.clips.remove(pos);
                                open.quota_used_bytes =
                                    open.quota_used_bytes.saturating_sub(removed.size_bytes);
                            }
                            let msg = tr(en("Clip deleted.")).to_owned();
                            open.done = Some(msg.clone());
                            // A clip saved while this one went: its Share and folder would stand
                            // beside "Clip deleted."
                            open.saved = None;
                            open.action_error = None;
                            toast = Some(msg);
                        }
                        Err(e) => {
                            open.action_error = Some(trf(en("Could not delete clip: {}"), &[&e]));
                        }
                    }
                }
            }
        }
        toast
    }
}

/// Builds a sanitized, non-clobbering local destination path inside `dir` for a saved DVR clip.
pub(crate) fn clip_destination_path(
    dir: &std::path::Path,
    clip: &rubylight_native_api::dvr::ClipSummary,
) -> std::path::PathBuf {
    let mut stem: String = clip
        .app_title
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, ' ' | '-' | '_') {
                c
            } else {
                '_'
            }
        })
        .collect();
    let trimmed = stem.trim().trim_matches('_');
    stem = if trimmed.is_empty() {
        "clip".to_owned()
    } else {
        trimmed.chars().take(48).collect()
    };
    let ext = match clip.container.trim().to_ascii_lowercase().as_str() {
        "mkv" => "mkv",
        "webm" => "webm",
        _ => "mp4",
    };
    let base = format!("{stem}-{}", clip.id);
    let candidate = dir.join(format!("{base}.{ext}"));
    if !candidate.exists() {
        return candidate;
    }
    (2u64..)
        .map(|n| dir.join(format!("{base} ({n}).{ext}")))
        .find(|p| !p.exists())
        .unwrap_or_else(|| dir.join(format!("{base}-{}.{ext}", std::process::id())))
}

/// Formats clip duration from milliseconds (`00:30` or `1:02:14`).
pub(crate) fn format_clip_duration(duration_ms: u64) -> String {
    let secs = duration_ms.div_ceil(1000);
    let h = secs / 3600;
    let m = (secs / 60) % 60;
    let s = secs % 60;
    if h > 0 {
        format!("{h}:{m:02}:{s:02}")
    } else {
        format!("{m:02}:{s:02}")
    }
}

/// Formats a UTC Unix-ms timestamp into `YYYY-MM-DD HH:MM UTC` without external date crates.
pub(crate) fn format_clip_timestamp(unix_ms: u64) -> String {
    if unix_ms == 0 {
        return String::new();
    }
    let total_secs = (unix_ms / 1000) as i64;
    let days = total_secs.div_euclid(86_400);
    let secs_of_day = total_secs.rem_euclid(86_400);
    let hour = secs_of_day / 3_600;
    let minute = (secs_of_day % 3_600) / 60;
    // Howard Hinnant's civil_from_days algorithm (days since 1970-01-01).
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = y + i64::from(month <= 2);
    format!("{year:04}-{month:02}-{day:02} {hour:02}:{minute:02}")
}

#[cfg(test)]
mod tests {
    use super::*;

    struct FakeClipSource {
        list: std::sync::Mutex<Result<rubylight_native_api::dvr::ClipList, String>>,
        deleted: std::sync::Mutex<Vec<String>>,
        downloaded: std::sync::Mutex<Vec<(String, std::path::PathBuf)>>,
    }

    impl DvrClipSource for FakeClipSource {
        fn list(
            &self,
            _limit: u32,
            _cursor: Option<&str>,
        ) -> Result<rubylight_native_api::dvr::ClipList, String> {
            self.list.lock().unwrap().clone()
        }
        fn download(
            &self,
            id: &str,
            dest: &std::path::Path,
            progress: &mut dyn FnMut(u64, u64),
        ) -> Result<(std::path::PathBuf, u64), String> {
            progress(512, 1024);
            progress(1024, 1024);
            self.downloaded
                .lock()
                .unwrap()
                .push((id.to_owned(), dest.to_path_buf()));
            Ok((dest.to_path_buf(), 1024))
        }
        fn delete(&self, id: &str) -> Result<(), String> {
            self.deleted.lock().unwrap().push(id.to_owned());
            Ok(())
        }
        fn cancel(&self) {}
    }

    #[test]
    fn dvr_clips_lists_downloads_and_deletes_with_sanitized_filenames() {
        use rubylight_native_api::dvr::{ClipKind, ClipList, ClipSummary};
        let clip = ClipSummary {
            id: "20261126-120000-replay-ab12".into(),
            app_title: "Cyber: Drift / 2099".into(),
            created_unix_ms: 1_764_158_400_000, // 2025-11-26 12:00 UTC
            duration_ms: 30_000,
            width: 2560,
            height: 1440,
            fps: 120.0,
            codec: "hevc".into(),
            hdr: true,
            container: "mp4".into(),
            size_bytes: 42_000_000,
            kind: ClipKind::Replay,
            recovered: false,
        };
        assert_eq!(format_clip_duration(30_000), "00:30");
        assert_eq!(format_clip_duration(3_734_000), "1:02:14");
        assert_eq!(format_clip_timestamp(1_764_158_400_000), "2025-11-26 12:00");
        let dest = clip_destination_path(std::path::Path::new("/tmp/Nightjar Clips"), &clip);
        assert_eq!(
            dest.file_name().and_then(|n| n.to_str()),
            Some("Cyber_ Drift _ 2099-20261126-120000-replay-ab12.mp4")
        );

        let src = std::sync::Arc::new(FakeClipSource {
            list: std::sync::Mutex::new(Ok(ClipList {
                clips: vec![clip.clone()],
                next_cursor: None,
                quota_used_bytes: 42_000_000,
                quota_limit_bytes: 20_000_000_000,
            })),
            deleted: Default::default(),
            downloaded: Default::default(),
        });
        let mut browser = DvrClips::default();
        browser.open(
            7,
            src.clone(),
            Ok(std::path::PathBuf::from("/tmp/Nightjar Clips")),
            std::sync::Arc::new(|| {}),
        );
        for _ in 0..100 {
            let _ = browser.poll(Some(7));
            if browser
                .state_for(7)
                .is_some_and(|s| !s.loading && !s.clips.is_empty())
            {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        assert_eq!(browser.state_for(7).unwrap().clips.len(), 1);

        browser.save_clip(7, &clip);
        let mut save_toast = None;
        for _ in 0..100 {
            if let Some(t) = browser.poll(Some(7)) {
                save_toast = Some(t);
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        assert!(save_toast.is_some());
        assert_eq!(src.downloaded.lock().unwrap().len(), 1);
        assert_eq!(
            browser.state_for(7).unwrap().saved,
            Some(src.downloaded.lock().unwrap()[0].1.clone())
        );

        browser.delete_clip(7, clip.id.clone());
        let mut del_toast = None;
        for _ in 0..100 {
            if let Some(t) = browser.poll(Some(7)) {
                del_toast = Some(t);
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        assert!(del_toast.is_some());
        assert!(browser.state_for(7).unwrap().clips.is_empty());
        assert!(
            browser.state_for(7).unwrap().saved.is_none(),
            "no Share beside \"Clip deleted.\""
        );
        assert_eq!(src.deleted.lock().unwrap().as_slice(), &[clip.id]);

        // Leaving Host Details closes the browser cleanly.
        let _ = browser.poll(None);
        assert!(browser.state_for(7).is_none());
    }

    #[test]
    fn clip_destination_path_never_returns_existing_file_on_collision() {
        use rubylight_native_api::dvr::{ClipKind, ClipSummary};
        let dir =
            std::env::temp_dir().join(format!("nightjar-pcs-clip-dest-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let clip = ClipSummary {
            id: "20261126-120000-replay-ab12".into(),
            app_title: "Game".into(),
            created_unix_ms: 1_764_158_400_000,
            duration_ms: 10_000,
            width: 1920,
            height: 1080,
            fps: 60.0,
            codec: "hevc".into(),
            hdr: false,
            container: "mp4".into(),
            size_bytes: 1024,
            kind: ClipKind::Replay,
            recovered: false,
        };
        let first = clip_destination_path(&dir, &clip);
        std::fs::write(&first, b"1").unwrap();
        let second = clip_destination_path(&dir, &clip);
        assert_ne!(second, first);
        assert!(!second.exists());
        assert_eq!(
            second.file_name().and_then(|n| n.to_str()),
            Some("Game-20261126-120000-replay-ab12 (2).mp4")
        );
        std::fs::write(&second, b"2").unwrap();
        let third = clip_destination_path(&dir, &clip);
        assert!(!third.exists());
        assert_eq!(
            third.file_name().and_then(|n| n.to_str()),
            Some("Game-20261126-120000-replay-ab12 (3).mp4")
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
}
