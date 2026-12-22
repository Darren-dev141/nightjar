//! Takes over the PCs from the Moonlight on this computer: where its settings are on each system,
//! reading them on a worker thread once the player asked, and applying what
//! `nightjar_core::hosts::moonlight` decided. Moonlight's settings are never written to, and
//! nothing of them but names of files and counts is logged.

#[cfg(any(target_os = "linux", target_os = "macos", test))]
use std::path::Path;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::mpsc::channel;

use nightjar_core::hosts::moonlight::{self, KeyUse, MoonlightSettings};
use nightjar_core::hosts::{IdentityFile, IdentityStore};
use nightjar_core::http::ClientIdentity;

use crate::config::Store;
use crate::hosts::Hosts;
use crate::strings::{en, tr, trf};
use crate::ui::{Command, FromMoonlight};
use crate::{App, sdl};

/// Moonlight's folder as Flathub's Moonlight has it, which a sandboxed Nightjar can only name.
const FLATPAK_FOLDER: &str =
    "~/.var/app/com.moonlight_stream.Moonlight/config/Moonlight Game Streaming Project";

/// Where Moonlight's settings are.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Source {
    /// An INI file: Linux, or a portable copy.
    File(PathBuf),
    #[cfg(windows)]
    Registry,
    #[cfg(target_os = "macos")]
    Preferences,
}

/// Why nothing was read.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Problem {
    NotMoonlights,
    Unreadable(String),
}

/// What the launcher can offer here. Looks only whether Moonlight's settings exist.
pub(crate) fn offer() -> Option<FromMoonlight> {
    if cfg!(any(
        target_os = "ios",
        target_os = "tvos",
        feature = "demo-library"
    )) {
        return None;
    }
    let sandboxed = cfg!(target_os = "linux") && std::path::Path::new("/.flatpak-info").exists();
    Some(FromMoonlight {
        found: !sources().is_empty(),
        folder: sandboxed.then(|| FLATPAK_FOLDER.to_owned()),
    })
}

/// The settings files Moonlight can have on Linux: its own packages', then Flathub's.
#[cfg(any(target_os = "linux", test))]
fn linux_files(home: Option<&Path>, config: Option<&Path>) -> Vec<PathBuf> {
    let folders = [
        config
            .filter(|dir| dir.is_absolute())
            .map(Path::to_path_buf),
        home.map(|home| home.join(".config")),
        home.map(|home| home.join(moonlight::FLATPAK_CONFIG)),
    ];
    let mut files: Vec<PathBuf> = Vec::new();
    for folder in folders.into_iter().flatten() {
        let file = folder.join(moonlight::LINUX_FILE);
        if !files.contains(&file) {
            files.push(file);
        }
    }
    files
}

#[cfg(target_os = "linux")]
fn sources() -> Vec<Source> {
    let home = std::env::var_os("HOME").map(PathBuf::from);
    let config = std::env::var_os("XDG_CONFIG_HOME").map(PathBuf::from);
    linux_files(home.as_deref(), config.as_deref())
        .into_iter()
        .filter(|file| file.is_file())
        .map(Source::File)
        .collect()
}

#[cfg(windows)]
fn sources() -> Vec<Source> {
    if registry::has_pcs() {
        vec![Source::Registry]
    } else {
        Vec::new()
    }
}

#[cfg(target_os = "macos")]
fn sources() -> Vec<Source> {
    let file = format!("Library/Preferences/{}.plist", moonlight::MAC_DOMAIN);
    let there = std::env::var_os("HOME").is_some_and(|home| Path::new(&home).join(file).is_file());
    if there {
        vec![Source::Preferences]
    } else {
        Vec::new()
    }
}

#[cfg(not(any(target_os = "linux", windows, target_os = "macos")))]
fn sources() -> Vec<Source> {
    Vec::new()
}

/// Reads at most [`moonlight::MAX_BYTES`] of a settings file.
fn read_file(path: &std::path::Path) -> Result<MoonlightSettings, Problem> {
    use std::io::Read;
    let unreadable = |e: std::io::Error| Problem::Unreadable(e.to_string());
    // Looked at first: opening a pipe would wait for its other end.
    if !std::fs::metadata(path).map_err(unreadable)?.is_file() {
        return Err(Problem::NotMoonlights);
    }
    let file = std::fs::File::open(path).map_err(unreadable)?;
    let mut data = Vec::new();
    file.take(moonlight::MAX_BYTES as u64 + 1)
        .read_to_end(&mut data)
        .map_err(unreadable)?;
    if data.len() > moonlight::MAX_BYTES {
        return Err(Problem::NotMoonlights);
    }
    Ok(MoonlightSettings::from_ini(&data))
}

/// What `defaults` prints, since macOS may not have written the preferences to their file yet.
#[cfg(target_os = "macos")]
fn read_preferences() -> Result<MoonlightSettings, Problem> {
    let output = std::process::Command::new("/usr/bin/defaults")
        .args(["export", moonlight::MAC_DOMAIN, "-"])
        .stdin(std::process::Stdio::null())
        .output()
        .map_err(|e| Problem::Unreadable(e.to_string()))?;
    // Its error text is not shown: nothing it printed leaves this function.
    if !output.status.success() || output.stdout.len() > moonlight::MAX_BYTES {
        return Err(Problem::Unreadable(output.status.to_string()));
    }
    let xml = String::from_utf8(output.stdout).map_err(|_| Problem::NotMoonlights)?;
    Ok(MoonlightSettings::from_plist(&xml))
}

fn read(source: &Source) -> Result<MoonlightSettings, Problem> {
    let settings = match source {
        Source::File(path) => read_file(path)?,
        #[cfg(windows)]
        Source::Registry => registry::read(),
        #[cfg(target_os = "macos")]
        Source::Preferences => read_preferences()?,
    };
    if settings.is_moonlight() {
        Ok(settings)
    } else {
        Err(Problem::NotMoonlights)
    }
}

/// Reads the copy used last that knows a PC. Each copy has a key of its own, so two are never
/// mixed.
fn read_newest(mut sources: Vec<Source>) -> Result<MoonlightSettings, Problem> {
    let changed = |source: &Source| match source {
        Source::File(path) => std::fs::metadata(path).and_then(|m| m.modified()).ok(),
        #[cfg(any(windows, target_os = "macos"))]
        _ => None,
    };
    sources.sort_by_key(|source| std::cmp::Reverse(changed(source)));
    let mut first = None;
    for source in &sources {
        let settings = read(source);
        if settings.as_ref().is_ok_and(|s| s.host_list().is_some()) {
            return settings;
        }
        first.get_or_insert(settings);
    }
    first.unwrap_or(Err(Problem::NotMoonlights))
}

#[cfg(windows)]
mod registry {
    //! Reads Moonlight's values under `HKEY_CURRENT_USER`, by name and never past a limit.

    use nightjar_core::hosts::moonlight::{
        HOST_LISTS, HOST_VALUES, MAX_VALUE_BYTES, MoonlightSettings, OWN_VALUES, REGISTRY_KEY,
    };
    use windows::Win32::Foundation::ERROR_SUCCESS;
    use windows::Win32::System::Registry::{
        HKEY_CURRENT_USER, REG_BINARY, REG_DWORD, REG_QWORD, REG_SZ, REG_VALUE_TYPE, RRF_RT_ANY,
        RegGetValueW,
    };
    use windows::core::HSTRING;

    /// The registry's parts of a name such as `hosts/1/uuid`: its key and its value.
    fn place(name: &str) -> (HSTRING, HSTRING) {
        let (key, value) = name.rsplit_once('/').unwrap_or(("", name));
        let key = if key.is_empty() {
            REGISTRY_KEY.to_owned()
        } else {
            format!("{REGISTRY_KEY}\\{}", key.replace('/', "\\"))
        };
        (HSTRING::from(key), HSTRING::from(value))
    }

    /// Whether a list of PCs is there, without reading it.
    pub(super) fn has_pcs() -> bool {
        HOST_LISTS.iter().any(|list| {
            let (key, value) = place(&format!("{list}/size"));
            // SAFETY: both strings live across the call, and nothing is asked back.
            let answer = unsafe {
                RegGetValueW(
                    HKEY_CURRENT_USER,
                    &key,
                    &value,
                    RRF_RT_ANY,
                    None,
                    None,
                    None,
                )
            };
            answer == ERROR_SUCCESS
        })
    }

    fn value(name: &str) -> Option<(REG_VALUE_TYPE, Vec<u8>)> {
        let (key, value) = place(name);
        let mut size = 0u32;
        // SAFETY: both strings and the out size live across the call.
        let answer = unsafe {
            RegGetValueW(
                HKEY_CURRENT_USER,
                &key,
                &value,
                RRF_RT_ANY,
                None,
                None,
                Some(&mut size),
            )
        };
        // Text is UTF-16 with a NUL at its end.
        if answer != ERROR_SUCCESS || size as usize > 2 * MAX_VALUE_BYTES + 2 {
            return None;
        }
        // Room for the NUL that is added to text stored without one.
        size += 2;
        let mut data = vec![0u8; size as usize];
        let mut kind = REG_VALUE_TYPE::default();
        // SAFETY: as above, and the buffer holds `size` bytes.
        let answer = unsafe {
            RegGetValueW(
                HKEY_CURRENT_USER,
                &key,
                &value,
                RRF_RT_ANY,
                Some(&mut kind),
                Some(data.as_mut_ptr().cast()),
                Some(&mut size),
            )
        };
        if answer != ERROR_SUCCESS {
            return None;
        }
        data.truncate(size as usize);
        Some((kind, data))
    }

    fn take(settings: &mut MoonlightSettings, name: &str) {
        let Some((kind, data)) = value(name) else {
            return;
        };
        match kind {
            REG_DWORD => {
                if let Ok(bytes) = data.try_into() {
                    settings.put_number(name, i64::from(u32::from_le_bytes(bytes)));
                }
            }
            REG_QWORD => {
                if let Ok(bytes) = data.try_into() {
                    settings.put_number(name, i64::from_le_bytes(bytes));
                }
            }
            // Qt stores text with a NUL inside as binary, still UTF-16.
            REG_SZ | REG_BINARY => {
                let mut text: Vec<u16> = data
                    .as_chunks()
                    .0
                    .iter()
                    .map(|pair| u16::from_le_bytes(*pair))
                    .collect();
                if kind == REG_SZ
                    && let Some(end) = text.iter().position(|&unit| unit == 0)
                {
                    text.truncate(end);
                }
                settings.put_text(name, &text);
            }
            _ => {}
        }
    }

    pub(super) fn read() -> MoonlightSettings {
        let mut settings = MoonlightSettings::new();
        for name in OWN_VALUES {
            take(&mut settings, name);
        }
        for list in HOST_LISTS {
            take(&mut settings, &format!("{list}/size"));
        }
        if let Some((list, size)) = settings.host_list() {
            for n in 1..=size {
                for name in HOST_VALUES {
                    take(&mut settings, &format!("{list}/{n}/{name}"));
                }
            }
        }
        settings
    }
}

/// What the player reads once it is done: a line that passes, or a message to close.
#[derive(Debug, PartialEq, Eq)]
enum Notice {
    Toast(&'static str),
    Message(&'static str, String),
}

const NOT_READ: &str = en("Could not read Moonlight’s PCs");

fn notice_of(key: KeyUse, added: usize) -> Notice {
    match key {
        _ if added == 0 => Notice::Message(
            tr("Nothing to add"),
            tr("Moonlight knows no PC that is missing here.").to_owned(),
        ),
        KeyUse::Taken => Notice::Toast(tr("Moonlight’s PCs are here, already paired.")),
        KeyUse::KeptOwn => Notice::Toast(tr("Moonlight’s PCs were added. Pair each of them once.")),
        KeyUse::Unusable => Notice::Message(
            tr("Moonlight’s PCs were added"),
            tr("Nightjar can’t use Moonlight’s pairing key, so pair each PC once.").to_owned(),
        ),
    }
}

fn notice_of_problem(problem: Problem) -> Notice {
    let why = match problem {
        Problem::NotMoonlights => tr(
            "This is not Moonlight’s settings file. It is called Moonlight.conf, or Moonlight.ini in a portable copy.",
        )
        .to_owned(),
        Problem::Unreadable(why) => trf("Moonlight’s settings could not be read: {}", &[&why]),
    };
    Notice::Message(tr(NOT_READ), why)
}

/// `identity` as its file has it.
fn file_of(identity: &ClientIdentity) -> IdentityFile {
    IdentityFile {
        unique_id: identity.unique_id().to_owned(),
        certificate_pem: identity.certificate_pem().to_owned(),
        private_key_pem: identity.private_key_pem().to_owned(),
    }
}

/// Takes over what `settings` knows: how the key went and how many PCs are new. Saves the key first;
/// the caller saves the PCs after it: a stop in between leaves no PC paired, and the offer comes back.
/// A PC paired meanwhile, here or in another window, keeps Nightjar's own key.
fn take(
    settings: &MoonlightSettings,
    store: &Store,
    keys: &IdentityStore,
    hosts: &mut Hosts,
) -> std::io::Result<(KeyUse, usize)> {
    let own = hosts.identity().map(|own| own.unique_id().to_owned());
    let own = own.unwrap_or_default();
    let paired = hosts.has_paired_pc();
    // No other window can save a pairing between the look and the new key.
    let import = store.alone(|| {
        let import = settings.import(&own, paired || store.has_paired_pc_saved());
        if let Some(identity) = &import.identity {
            keys.replace_identity(&file_of(identity))?;
        }
        std::io::Result::Ok(import)
    })?;
    if let Some(identity) = import.identity {
        hosts.set_identity(Arc::new(identity));
    }
    let found = import.hosts.len();
    let added = hosts.adopt(&import.hosts);
    eprintln!(
        "nightjar: Moonlight knows {found} PCs, {added} taken over ({:?})",
        import.key
    );
    Ok((import.key, added))
}

impl App {
    /// Starts reading Moonlight's settings: the ones on this computer, or the chosen `file`.
    pub(crate) fn read_moonlight(&mut self, file: Option<PathBuf>) {
        if self.moonlight_read.is_some() || self.launcher.from_moonlight.is_none() {
            return;
        }
        let (sender, receiver) = channel();
        let waker = self.waker.clone();
        std::thread::spawn(move || {
            let _ = sender.send(match file {
                Some(file) => read(&Source::File(file)),
                None => read_newest(sources()),
            });
            waker();
        });
        self.moonlight_read = Some(receiver);
    }

    pub(crate) fn choose_moonlight_file(&mut self) {
        if self.moonlight_file.is_none() && self.launcher.from_moonlight.is_some() {
            // The dialog runs outside the sandbox, so it can open the folder Nightjar can't see.
            let folder = self
                .launcher
                .from_moonlight
                .as_ref()
                .and_then(|offer| offer.folder.as_deref())
                .and_then(|folder| folder.strip_prefix('~'))
                .and_then(|rest| Some(format!("{}{rest}", std::env::var("HOME").ok()?)));
            self.moonlight_file = Some(sdl::choose_moonlight_file(self.window, folder.as_deref()));
        }
    }

    /// Takes in the file dialog's and the reader's answers. True when something changed.
    pub(crate) fn poll_moonlight(&mut self) -> bool {
        let mut changed = false;
        if let Some(result) = self
            .moonlight_file
            .as_ref()
            .and_then(|receiver| receiver.try_recv().ok())
        {
            changed = true;
            self.moonlight_file = None;
            match result {
                Ok(Some(path)) => self.read_moonlight(Some(path)),
                Ok(None) => {}
                Err(e) => self.launcher.message(tr("File dialog unavailable"), e),
            }
        }
        if let Some(result) = self
            .moonlight_read
            .as_ref()
            .and_then(|receiver| receiver.try_recv().ok())
        {
            changed = true;
            self.moonlight_read = None;
            let notice = match result {
                Ok(settings) => self.take_from_moonlight(&settings),
                Err(problem) => notice_of_problem(problem),
            };
            match notice {
                Notice::Toast(words) => self.launcher.toast(words),
                Notice::Message(title, body) => self.launcher.notify(title, body),
            }
        }
        changed
    }

    /// Saves the key a new device just made. A window that started at the same moment may have saved
    /// its own already, and paired a PC with it: this one goes on with that.
    pub(crate) fn keep_first_identity(&mut self, made: ClientIdentity) -> ClientIdentity {
        let file = file_of(&made);
        let saved = self
            .store
            .alone(|| self.identity_store.save_first(&file))
            .and_then(|saved| {
                if saved == file {
                    return Ok(None);
                }
                ClientIdentity::from_pem(
                    saved.unique_id,
                    &saved.certificate_pem,
                    &saved.private_key_pem,
                )
                .map(Some)
                .map_err(|e| std::io::Error::other(e.to_string()))
            });
        match saved {
            Ok(others) => others.unwrap_or(made),
            Err(e) => {
                eprintln!("nightjar: saving the pairing key failed: {e}");
                self.launcher.notify(
                    tr("Could not save this choice"),
                    trf(
                        "The pairing key could not be saved, so the PCs paired with this device have to be paired again after a restart: {}",
                        &[&e],
                    ),
                );
                made
            }
        }
    }

    fn take_from_moonlight(&mut self, settings: &MoonlightSettings) -> Notice {
        if self.hosts.identity().is_none() {
            return Notice::Message(
                tr(NOT_READ),
                tr("Nightjar has no client identity yet. Restart Nightjar and try again.")
                    .to_owned(),
            );
        };
        if self.hosts.is_pairing() {
            return Notice::Message(
                tr(NOT_READ),
                tr("A PC is being paired. Finish that first, then try again.").to_owned(),
            );
        }
        let taken = take(settings, &self.store, &self.identity_store, &mut self.hosts);
        let (key, added) = match taken {
            Ok(taken) => taken,
            Err(e) => {
                eprintln!("nightjar: Moonlight's pairing was not taken over: {e}");
                return Notice::Message(
                    tr("Changes could not be saved"),
                    trf("Nothing was taken over from Moonlight: {}", &[&e]),
                );
            }
        };
        if added > 0 {
            self.save_hosts();
            self.launcher.settings.moonlight_offer_seen = true;
            self.command(Command::SaveSettings);
        }
        notice_of(key, added)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LIST: &str = "[General]\ncertificate=@ByteArray(x)\n\n[hosts]\nsize=1\n1\\uuid=";

    fn temp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "nightjar-from-moonlight-{name}-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn linux_looks_at_packages_and_flathubs_copy() {
        let home = std::env::temp_dir().join("home");
        let flatpak = home
            .join(".var/app/com.moonlight_stream.Moonlight/config")
            .join("Moonlight Game Streaming Project/Moonlight.conf");
        let own = home.join(".config/Moonlight Game Streaming Project/Moonlight.conf");
        assert_eq!(
            linux_files(Some(&home), None),
            [own.clone(), flatpak.clone()]
        );
        // The usual folder named outright is not looked at twice; a relative one not at all.
        let config = home.join(".config");
        assert_eq!(
            linux_files(Some(&home), Some(&config)),
            [own.clone(), flatpak.clone()]
        );
        assert_eq!(
            linux_files(Some(&home), Some(Path::new("config"))),
            [own, flatpak.clone()]
        );
        let elsewhere = std::env::temp_dir().join("settings");
        assert_eq!(linux_files(Some(&home), Some(&elsewhere)).len(), 3);
        assert!(linux_files(None, None).is_empty());
        // The folder a sandboxed Nightjar names is the one looked at here.
        assert_eq!(
            home.join(FLATPAK_FOLDER.strip_prefix("~/").unwrap()),
            flatpak.parent().unwrap()
        );
    }

    #[test]
    fn the_newest_copy_that_knows_a_pc_is_read_and_none_is_written() {
        let dir = temp("newest");
        let write = |name: &str, text: &str, age: u64| {
            let path = dir.join(name);
            std::fs::write(&path, text).unwrap();
            let at = std::time::SystemTime::now() - std::time::Duration::from_secs(age);
            std::fs::File::options()
                .write(true)
                .open(&path)
                .unwrap()
                .set_modified(at)
                .unwrap();
            Source::File(path)
        };
        let old = write("old", &format!("{LIST}old\n1\\localaddress=a.lan\n"), 300);
        let new = write("new", &format!("{LIST}new\n1\\localaddress=b.lan\n"), 200);
        // Used last, but it never found a PC.
        let empty = write("empty", "[General]\ncertificate=@ByteArray(x)\n", 100);
        let other = write("other", "[General]\nname=x\n", 50);
        let before = std::fs::read(dir.join("new")).unwrap();
        let settings =
            read_newest(vec![old.clone(), empty.clone(), new.clone(), other.clone()]).unwrap();
        assert_eq!(
            settings.import("id", false).hosts[0].shared.unique_id,
            "new"
        );
        assert_eq!(std::fs::read(dir.join("new")).unwrap(), before);
        assert!(read_newest(vec![empty]).unwrap().host_list().is_none());
        assert_eq!(
            read_newest(vec![other]).unwrap_err(),
            Problem::NotMoonlights
        );
        assert_eq!(read_newest(Vec::new()).unwrap_err(), Problem::NotMoonlights);
        assert!(matches!(
            read(&Source::File(dir.join("missing"))),
            Err(Problem::Unreadable(_))
        ));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The PC the other window paired knows only Nightjar's own key.
    #[test]
    fn moonlights_key_is_not_taken_beside_a_pc_paired_in_another_window() {
        let key = |name: &str| {
            let read = |ending: &str| {
                let fixtures =
                    Path::new(env!("CARGO_MANIFEST_DIR")).join("../client/tests/fixtures/tls");
                std::fs::read_to_string(fixtures.join(format!("{name}.{ending}"))).unwrap()
            };
            ClientIdentity::from_pem("0123456789abcdef", &read("pem"), &read("key")).unwrap()
        };
        let (own, moonlights) = (Arc::new(key("client")), key("other"));
        let bytes = |pem: &str| format!("\"@ByteArray({})\"", pem.replace('\n', "\\n"));
        let file = format!(
            "[General]\ncertificate={}\nkey={}\n\n[hosts]\n1\\localaddress=192.0.2.9\n1\\srvcert={}\n1\\uuid=den\nsize=1\n",
            bytes(moonlights.certificate_pem()),
            bytes(moonlights.private_key_pem()),
            bytes(own.certificate_pem()),
        );
        for paired_there in [false, true] {
            let dir = temp(if paired_there { "paired-there" } else { "free" });
            let path = dir.join("Moonlight.conf");
            std::fs::write(&path, &file).unwrap();
            let settings = read(&Source::File(path)).unwrap();
            let (here, there) = (Store::at(dir.clone()), Store::at(dir.clone()));
            let (here, there) = (here.unwrap(), there.unwrap());
            let keys = IdentityStore::open(&dir);
            keys.save_identity(&file_of(&own)).unwrap();
            let mut hosts = Hosts::without_discovery(here.hosts(), Arc::new(|| {}));
            hosts.set_identity(own.clone());
            let pc = crate::config::HostRecord {
                unique_id: "attic".into(),
                address: "192.0.2.10".into(),
                server_certificate: paired_there.then(|| own.certificate_pem().to_owned()),
                ..Default::default()
            };
            there.save_hosts(&[pc]).unwrap();

            let (used, added) = take(&settings, &here, &keys, &mut hosts).unwrap();
            assert_eq!(added, 1);
            let expected = if paired_there { &*own } else { &moonlights };
            assert_eq!(used == KeyUse::Taken, !paired_there);
            let saved = keys.identity().unwrap().unwrap();
            assert_eq!(saved.certificate_pem, expected.certificate_pem());
            let in_use = hosts.identity().unwrap();
            assert_eq!(in_use.certificate_pem(), expected.certificate_pem());
            assert_eq!(hosts.has_paired_pc(), !paired_there);
            let _ = std::fs::remove_dir_all(&dir);
        }
    }

    #[test]
    fn a_file_past_the_limit_is_not_read() {
        let dir = temp("limit");
        let path = dir.join("Moonlight.conf");
        let file = std::fs::File::create(&path).unwrap();
        file.set_len(moonlight::MAX_BYTES as u64 + 1).unwrap();
        assert_eq!(read_file(&path).unwrap_err(), Problem::NotMoonlights);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_notice_says_whether_a_pin_is_still_needed() {
        assert!(matches!(notice_of(KeyUse::Taken, 0), Notice::Message(..)));
        let paired = notice_of(KeyUse::Taken, 2);
        assert_eq!(
            paired,
            Notice::Toast("Moonlight’s PCs are here, already paired.")
        );
        assert_ne!(notice_of(KeyUse::KeptOwn, 2), paired);
        assert!(matches!(
            notice_of(KeyUse::Unusable, 2),
            Notice::Message(..)
        ));
    }
}
