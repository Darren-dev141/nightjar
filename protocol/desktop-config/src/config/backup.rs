//! What a backup of the desktop app holds: its settings, PCs and lists as the files of the config
//! folder, and the pairing key only if the player asked for it. A restore is set down as one file
//! and carried out by the next start, before anything reads the folder: the running app would write
//! its own state over the files again. `nightjar_core::backup` encrypts it.

use std::path::Path;

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use nightjar_policy::hosts::IdentityFile;

use super::files::{LAST_WAIT, turn};
use super::store::{HOTKEYS_FILE, PAD_SHORTCUTS_FILE, back_up, back_up_copy, write_private};

/// The files a backup takes along. Caches, the window's place and the last games stay behind, and so
/// does the PIN lock: a restore must not lift it. The keys for game facts, wake relays and links to
/// other services have files of their own and stay behind too.
const FILES: [&str; 9] = [
    HOSTS,
    "settings.json",
    "profiles.json",
    "controllers.json",
    "shortcuts.json",
    PAD_SHORTCUTS_FILE,
    HOTKEYS_FILE,
    "favourites.json",
    "hidden-games.json",
];
const HOSTS: &str = "hosts.json";
const IDENTITY: &str = "identity.json";
/// The restore waiting for the next start. It may hold the pairing key, as private as that file.
const PENDING: &str = "restore-pending.json";
const SCHEMA: u32 = 1;

/// Android's `ClientBackupManager` has the same outer shape with sections of its own.
#[derive(Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct Payload {
    schema_version: u32,
    app_version_name: String,
    exported_at_ms: u64,
    sections: Sections,
}

#[derive(Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct Sections {
    #[serde(skip_serializing_if = "Option::is_none")]
    desktop_files: Option<Map<String, Value>>,
    /// The certificate the PCs know this device by. It is no secret.
    #[serde(skip_serializing_if = "Option::is_none")]
    desktop_certificate: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    desktop_identity: Option<Value>,
}

/// A backup that was opened, until the player says yes or no.
pub struct Contents {
    files: Map<String, Value>,
    certificate: Option<String>,
    identity: Option<IdentityFile>,
}

/// Why an opened backup cannot be used here.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ContentsError {
    /// It has nothing of the desktop app: one from Android, whose settings are others.
    OtherApp,
    Newer,
    Damaged,
}

fn read(dir: &Path, name: &str) -> std::io::Result<Option<Value>> {
    let bytes = match std::fs::read(dir.join(name)) {
        Ok(bytes) => bytes,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(std::io::Error::new(e.kind(), format!("{name}: {e}"))),
    };
    serde_json::from_slice(&bytes)
        .map(Some)
        .map_err(|e| std::io::Error::other(format!("{name}: {e}")))
}

fn certificate_of(identity: &Value) -> Option<String> {
    identity
        .get("certificate_pem")
        .and_then(Value::as_str)
        .map(str::to_owned)
}

/// The backup of the config folder `dir`. A file that cannot be read fails it: a backup without
/// the PCs must not look like a good one.
pub fn collect(
    dir: &Path,
    with_pairings: bool,
    version: &str,
    now_ms: u64,
) -> std::io::Result<Vec<u8>> {
    let mut files = Map::new();
    for name in FILES {
        if let Some(value) = read(dir, name)? {
            files.insert(name.to_owned(), value);
        }
    }
    let identity = read(dir, IDENTITY)?;
    let payload = Payload {
        schema_version: SCHEMA,
        app_version_name: version.to_owned(),
        exported_at_ms: now_ms,
        sections: Sections {
            desktop_files: Some(files),
            desktop_certificate: identity.as_ref().and_then(certificate_of),
            desktop_identity: identity.filter(|_| with_pairings),
        },
    };
    serde_json::to_vec(&payload).map_err(std::io::Error::other)
}

impl Contents {
    /// Reads an opened backup. `fits` says whether a pairing key is whole and belongs to its
    /// certificate: Nightjar does not start with one that is not, so it must never get that far.
    pub fn parse(bytes: &[u8], fits: fn(&IdentityFile) -> bool) -> Result<Self, ContentsError> {
        let payload: Payload = serde_json::from_slice(bytes).map_err(|_| ContentsError::Damaged)?;
        if payload.schema_version > SCHEMA {
            return Err(ContentsError::Newer);
        }
        let mut files = payload
            .sections
            .desktop_files
            .ok_or(ContentsError::OtherApp)?;
        // Only names this list has: a file name in a backup never says where to write.
        files.retain(|name, _| FILES.contains(&name.as_str()));
        let shaped = files.iter().all(|(name, value)| match name.as_str() {
            HOSTS | "favourites.json" | "hidden-games.json" => value.is_array(),
            _ => value.is_object(),
        });
        if files.is_empty() || !shaped {
            return Err(ContentsError::Damaged);
        }
        let identity = match payload.sections.desktop_identity {
            Some(value) => Some(
                serde_json::from_value(value)
                    .ok()
                    .filter(fits)
                    .ok_or(ContentsError::Damaged)?,
            ),
            None => None,
        };
        Ok(Self {
            files,
            certificate: payload.sections.desktop_certificate,
            identity,
        })
    }

    pub fn pcs(&self) -> usize {
        self.files
            .get(HOSTS)
            .and_then(Value::as_array)
            .map_or(0, Vec::len)
    }

    pub fn has_pairings(&self) -> bool {
        self.identity.is_some()
    }

    /// Sets the restore down for the next start of the app with the config folder `dir`.
    pub fn stage(mut self, dir: &Path, with_pairings: bool) -> std::io::Result<()> {
        let identity = self.identity.take().filter(|_| with_pairings);
        if identity.is_none() {
            // Another device's pairings are of no use to this one's key: its PCs would look paired
            // and refuse every start.
            let ours = read(dir, IDENTITY)
                .ok()
                .flatten()
                .as_ref()
                .and_then(certificate_of);
            if ours.is_none() || ours != self.certificate {
                self.forget_pairings();
            }
        }
        let mut pending = self.files;
        if let Some(identity) = identity {
            let identity = serde_json::to_value(&identity).map_err(std::io::Error::other)?;
            pending.insert(IDENTITY.to_owned(), identity);
        }
        let bytes = serde_json::to_vec(&pending).map_err(std::io::Error::other)?;
        write_private(&dir.join(PENDING), &bytes)
    }

    fn forget_pairings(&mut self) {
        for host in self
            .files
            .get_mut(HOSTS)
            .and_then(Value::as_array_mut)
            .into_iter()
            .flatten()
            .filter_map(Value::as_object_mut)
        {
            host.remove("server_certificate");
        }
    }
}

/// Carries out a restore [`Contents::stage`] left. Call before anything opens the folder. Each file it
/// replaces is kept as `<name>.before-restore`. If one cannot be written the rest waits for the
/// next start, which begins again. Another window may be open: it holds the same lock for its saves,
/// and puts only its own later changes into the restored files.
pub fn apply_pending(dir: &Path) -> std::io::Result<bool> {
    let path = dir.join(PENDING);
    if !path.try_exists()? {
        return Ok(false);
    }
    let Ok(_turn) = turn(dir, LAST_WAIT) else {
        return Err(std::io::Error::other(
            "another window is saving; the restore waits for the next start",
        ));
    };
    // Read under the lock: another start may have carried it out meanwhile.
    let files = match read(dir, PENDING) {
        Ok(None) => return Ok(false),
        Ok(Some(Value::Object(files))) => files,
        Err(e) if e.kind() != std::io::ErrorKind::Other => return Err(e),
        // Not one of ours: it would fail every start from now on.
        _ => {
            std::fs::remove_file(&path)?;
            return Err(std::io::Error::other("the waiting restore is damaged"));
        }
    };
    for (name, value) in &files {
        if name != IDENTITY && !FILES.contains(&name.as_str()) {
            continue;
        }
        let file = dir.join(name);
        let bytes = serde_json::to_vec_pretty(value).map_err(std::io::Error::other)?;
        if file.try_exists()? {
            back_up(&file, "before-restore")?;
        }
        write_private(&file, &bytes)?;
        back_up_copy(&file, &bytes)?;
    }
    std::fs::remove_file(&path)?;
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Folder(std::path::PathBuf);

    impl Folder {
        fn new(name: &str) -> Self {
            let dir =
                std::env::temp_dir().join(format!("nightjar-backup-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }
        fn put(&self, name: &str, text: &str) {
            std::fs::write(self.0.join(name), text).unwrap();
        }
        fn json(&self, name: &str) -> Value {
            read(&self.0, name).unwrap().unwrap()
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    const HOST: &str =
        r#"[{"unique_id":"A","name":"Den","server_certificate":"PC","settings":{"fps":120}}]"#;

    fn identity(certificate: &str) -> String {
        format!(r#"{{"unique_id":"1","certificate_pem":"{certificate}","private_key_pem":"KEY"}}"#)
    }

    fn old_device() -> Folder {
        let old = Folder::new("old");
        old.put(HOSTS, HOST);
        old.put("settings.json", r#"{"fps":90}"#);
        old.put(IDENTITY, &identity("OLD"));
        old.put("recent.json", "[]");
        old
    }

    fn backup(of: &Folder, with_pairings: bool) -> Contents {
        let bytes = collect(&of.0, with_pairings, "8.0.2", 1).unwrap();
        Contents::parse(&bytes, |_| true).unwrap()
    }

    #[test]
    fn a_new_device_gets_the_settings_and_with_the_key_the_pairings() {
        let old = old_device();
        let new = Folder::new("new-paired");
        new.put("settings.json", r#"{"fps":60}"#);
        new.put(IDENTITY, &identity("NEW"));
        let contents = backup(&old, true);
        assert!(contents.has_pairings());
        assert_eq!(contents.pcs(), 1);
        contents.stage(&new.0, true).unwrap();
        assert_eq!(
            new.json("settings.json")["fps"],
            60,
            "not before the next start"
        );
        assert!(apply_pending(&new.0).unwrap());
        assert_eq!(new.json("settings.json")["fps"], 90);
        assert_eq!(new.json("settings.json.before-restore")["fps"], 60);
        assert_eq!(new.json(HOSTS)[0]["server_certificate"], "PC");
        assert_eq!(new.json(IDENTITY)["certificate_pem"], "OLD");
        assert!(!new.0.join("recent.json").exists());
        assert!(!apply_pending(&new.0).unwrap(), "once");
    }

    #[test]
    fn without_the_key_another_devices_pcs_come_unpaired_and_its_own_stay_paired() {
        let old = old_device();
        let bytes = collect(&old.0, false, "8.0.2", 1).unwrap();
        assert!(!String::from_utf8(bytes).unwrap().contains("KEY"));

        let new = Folder::new("new-unpaired");
        new.put(IDENTITY, &identity("NEW"));
        backup(&old, false).stage(&new.0, true).unwrap();
        apply_pending(&new.0).unwrap();
        assert_eq!(new.json(HOSTS)[0]["name"], "Den");
        assert!(new.json(HOSTS)[0].get("server_certificate").is_none());
        assert_eq!(new.json(IDENTITY)["certificate_pem"], "NEW");

        let kept = backup(&old, false);
        old.put(HOSTS, "[]");
        kept.stage(&old.0, false).unwrap();
        apply_pending(&old.0).unwrap();
        assert_eq!(old.json(HOSTS)[0]["server_certificate"], "PC");
    }

    #[test]
    fn a_restore_does_not_write_while_another_window_does() {
        let new = Folder::new("beside-a-save");
        new.put("settings.json", r#"{"fps":60}"#);
        backup(&old_device(), false).stage(&new.0, false).unwrap();
        let Ok(Some(other)) = turn(&new.0, LAST_WAIT) else {
            panic!("the other window's lock");
        };
        assert!(apply_pending(&new.0).is_err());
        assert_eq!(new.json("settings.json")["fps"], 60, "nothing is written");
        drop(other);
        assert!(apply_pending(&new.0).unwrap(), "it was kept for later");
        assert_eq!(new.json("settings.json")["fps"], 90);
    }

    #[test]
    fn a_player_can_leave_the_key_in_the_backup() {
        let old = old_device();
        let new = Folder::new("declined");
        new.put(IDENTITY, &identity("NEW"));
        backup(&old, true).stage(&new.0, false).unwrap();
        apply_pending(&new.0).unwrap();
        assert_eq!(new.json(IDENTITY)["certificate_pem"], "NEW");
        assert!(new.json(HOSTS)[0].get("server_certificate").is_none());
    }

    #[test]
    fn only_known_files_of_the_right_shape_are_taken() {
        let of = |sections: &str| {
            Contents::parse(
                format!(r#"{{"schemaVersion":1,"sections":{{{sections}}}}}"#).as_bytes(),
                |_| true,
            )
            .map(|contents| contents.files.len())
        };
        assert_eq!(
            of(r#""desktopFiles":{"settings.json":{},"../evil.json":{},"identity.json":{}}"#),
            Ok(1)
        );
        assert_eq!(
            of(r#""defaultPreferences":{}"#),
            Err(ContentsError::OtherApp),
            "Android's"
        );
        assert_eq!(
            of(r#""desktopFiles":{"hosts.json":{}}"#),
            Err(ContentsError::Damaged)
        );
        assert_eq!(of(r#""desktopFiles":{}"#), Err(ContentsError::Damaged));
        assert_eq!(
            Contents::parse(br#"{"schemaVersion":2}"#, |_| true).err(),
            Some(ContentsError::Newer)
        );
        assert_eq!(
            Contents::parse(b"x", |_| true).err(),
            Some(ContentsError::Damaged)
        );
    }

    #[test]
    fn a_key_that_does_not_fit_refuses_the_whole_backup() {
        let of = |identity: &str, fits: fn(&IdentityFile) -> bool| {
            let text = format!(
                r#"{{"schemaVersion":1,"sections":{{"desktopFiles":{{"settings.json":{{}}}},"desktopIdentity":{identity}}}}}"#
            );
            Contents::parse(text.as_bytes(), fits).map(|contents| contents.has_pairings())
        };
        assert_eq!(of(&identity("OLD"), |_| true), Ok(true));
        assert_eq!(of(&identity("OLD"), |_| false), Err(ContentsError::Damaged));
        for not_one in [r#""text""#, "[]", r#"{"certificate_pem":"OLD"}"#] {
            assert_eq!(
                of(not_one, |_| true),
                Err(ContentsError::Damaged),
                "{not_one}"
            );
        }
    }

    /// Whatever a player has set up here, these never leave the device in a backup.
    #[test]
    fn the_pin_lock_and_other_secrets_stay_behind() {
        let old = old_device();
        for name in [
            "pin_lock.json",
            "game_info_keys.json",
            "wake-relay-keys.json",
            "open_play.json",
            "identity.json.before-moonlight",
        ] {
            old.put(name, r#"{"x":"STAYS"}"#);
        }
        old.put(PAD_SHORTCUTS_FILE, r#"{"version":1}"#);
        let bytes = collect(&old.0, true, "8.0.3", 1).unwrap();
        let text = String::from_utf8(bytes).unwrap();
        assert!(!text.contains("STAYS"));
        assert!(text.contains(PAD_SHORTCUTS_FILE));
        for name in ["pin_lock.json", "open_play.json"] {
            assert!(!FILES.contains(&name));
        }
    }

    #[test]
    fn a_file_that_cannot_be_read_fails_the_backup() {
        let old = old_device();
        old.put(HOSTS, "{ not json");
        assert!(collect(&old.0, false, "8.0.2", 1).is_err());
    }
}
