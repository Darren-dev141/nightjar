//! Settings → App → Save a backup and Restore a backup: the file dialogs and the work off the UI
//! thread, between the dialogs (`ui/dialogs/backup_dialogs.rs`), the files
//! (`config::backup`) and the encryption (`nightjar_core::backup`).

use std::path::{Path, PathBuf};

use nightjar_core::backup::{self, BackupError};
use nightjar_core::hosts::IdentityFile;
use nightjar_core::http::ClientIdentity;

use super::*;
use crate::config::backup::{Contents, ContentsError, collect};

/// Where a backup or a restore stands.
#[derive(Default)]
pub(crate) enum BackupStep {
    #[default]
    Idle,
    /// The player says where the backup goes.
    Placing {
        password: String,
        pairings: bool,
        file: sdl::FileChoice,
    },
    Saving(Receiver<Result<(), String>>),
    /// The player looks for the backup to restore.
    Choosing(sdl::FileChoice),
    /// The file was read; the dialog asks for its password.
    Locked(Arc<String>),
    Opening(Arc<String>, Receiver<Result<Contents, OpenError>>),
    /// Open, until the player says yes or no.
    Open(Contents),
}

pub(crate) enum OpenError {
    Envelope(BackupError),
    Contents(ContentsError),
}

impl OpenError {
    fn words(&self) -> &'static str {
        match self {
            Self::Envelope(BackupError::WrongPassword) => {
                tr("The password is wrong, or the file was changed.")
            }
            Self::Envelope(BackupError::Newer) | Self::Contents(ContentsError::Newer) => {
                tr("This backup is from a newer Nightjar. Update Nightjar first.")
            }
            Self::Contents(ContentsError::OtherApp) => {
                tr("This backup is from Nightjar for Android. Its settings don’t fit here.")
            }
            Self::Envelope(_) | Self::Contents(ContentsError::Damaged) => {
                tr("This file is not a Nightjar backup, or it is damaged.")
            }
        }
    }
}

fn save(dir: &Path, to: &Path, password: &str, pairings: bool) -> Result<(), String> {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |since| since.as_millis() as u64);
    let plain = collect(dir, pairings, VERSION, now).map_err(|e| e.to_string())?;
    let sealed = backup::seal(&plain, password).map_err(|e| format!("{e:?}"))?;
    // Whole or not at all, so a full disk doesn't cost the backup that was there before.
    config::write_private(to, sealed.as_bytes()).map_err(|e| format!("{}: {e}", to.display()))
}

fn read(path: &Path) -> Result<String, String> {
    use std::io::Read as _;
    let mut text = String::new();
    std::fs::File::open(path)
        .and_then(|file| {
            file.take(backup::MAX_FILE_BYTES as u64 + 1)
                .read_to_string(&mut text)
        })
        .map_err(|e| format!("{}: {e}", path.display()))?;
    Ok(text)
}

fn unlock(text: &str, password: &str) -> Result<Contents, OpenError> {
    let plain = backup::open(text, password).map_err(OpenError::Envelope)?;
    Contents::parse(&plain, fits).map_err(OpenError::Contents)
}

/// Whether Nightjar can start with this pairing key.
fn fits(identity: &IdentityFile) -> bool {
    ClientIdentity::from_pem(
        identity.unique_id.as_str(),
        &identity.certificate_pem,
        &identity.private_key_pem,
    )
    .is_ok()
}

/// The name with the ending Android gives and looks for: some file dialogs leave it off. A file of
/// that longer name is one the dialog never asked about, so it is left alone.
fn with_ending(path: PathBuf) -> PathBuf {
    let named = path.with_extension("njbackup");
    if path.extension().is_some() || named.exists() {
        path
    } else {
        named
    }
}

impl App {
    pub(crate) fn backup_command(&mut self, command: Command) {
        match command {
            Command::Backup => self.launcher.ask(Dialog::BackupSave {
                password: String::new(),
                pairings: false,
                error: None,
            }),
            Command::SaveBackup { password, pairings } => {
                self.backup = BackupStep::Placing {
                    password,
                    pairings,
                    file: sdl::choose_backup_file(self.window, true),
                };
            }
            Command::ChooseBackup => {
                self.backup = BackupStep::Choosing(sdl::choose_backup_file(self.window, false));
            }
            Command::OpenBackup { password } => {
                let BackupStep::Locked(text) = &self.backup else {
                    return;
                };
                let text = text.clone();
                let (sender, answer) = channel();
                let (sealed, waker) = (text.clone(), self.waker.clone());
                std::thread::spawn(move || {
                    let _ = sender.send(unlock(&sealed, &password));
                    waker();
                });
                self.backup = BackupStep::Opening(text, answer);
            }
            Command::RestoreBackup { pairings } => {
                let BackupStep::Open(contents) = std::mem::take(&mut self.backup) else {
                    return;
                };
                match contents.stage(self.store.dir(), pairings) {
                    Ok(()) => {
                        eprintln!("nightjar: a restore waits for the next start");
                        self.running = false;
                    }
                    Err(e) => self
                        .launcher
                        .message(tr("Could not restore the backup"), e.to_string()),
                }
            }
            _ => {}
        }
    }

    /// Takes the answers of the file dialogs and the workers. True when something changed.
    pub(crate) fn backup_step(&mut self) -> bool {
        let next = match &self.backup {
            BackupStep::Idle => return false,
            BackupStep::Placing {
                password,
                pairings,
                file,
            } => {
                let Ok(chosen) = file.try_recv() else {
                    return false;
                };
                match chosen {
                    Ok(Some(path)) => {
                        let (password, pairings) = (password.clone(), *pairings);
                        // What was changed on an open settings page belongs to the backup.
                        if let Some(command) = self.launcher.screen.save_command() {
                            self.command(command);
                        }
                        self.save_hosts();
                        // Also what still waits for another window to finish its save.
                        self.store.finish_saves();
                        let (sender, answer) = channel();
                        let (dir, waker) = (self.store.dir().to_owned(), self.waker.clone());
                        std::thread::spawn(move || {
                            let named = with_ending(path.clone());
                            let mut result = save(&dir, &named, &password, pairings);
                            // A Flatpak may write only the very file its portal gave.
                            if result.is_err() && named != path {
                                result = save(&dir, &path, &password, pairings);
                            }
                            let _ = sender.send(result);
                            waker();
                        });
                        BackupStep::Saving(answer)
                    }
                    Ok(None) => BackupStep::Idle,
                    Err(e) => {
                        self.launcher.message(tr("File dialog unavailable"), e);
                        BackupStep::Idle
                    }
                }
            }
            BackupStep::Saving(answer) => {
                let Ok(result) = answer.try_recv() else {
                    return false;
                };
                match result {
                    Ok(()) => self.launcher.toast(tr("Backup saved.")),
                    Err(e) => self.launcher.notify(tr("Could not save the backup"), e),
                }
                BackupStep::Idle
            }
            BackupStep::Choosing(file) => {
                let Ok(chosen) = file.try_recv() else {
                    return false;
                };
                match chosen {
                    Ok(Some(path)) => match read(&path) {
                        Ok(text) => {
                            self.launcher.ask(Dialog::BackupOpen {
                                password: String::new(),
                                error: None,
                            });
                            BackupStep::Locked(Arc::new(text))
                        }
                        Err(e) => {
                            self.launcher.message(tr("Could not open the backup"), e);
                            BackupStep::Idle
                        }
                    },
                    Ok(None) => BackupStep::Idle,
                    Err(e) => {
                        self.launcher.message(tr("File dialog unavailable"), e);
                        BackupStep::Idle
                    }
                }
            }
            BackupStep::Opening(text, answer) => {
                let Ok(result) = answer.try_recv() else {
                    return false;
                };
                match result {
                    Ok(contents) => {
                        self.launcher.ask(Dialog::BackupReview {
                            pcs: contents.pcs(),
                            has_pairings: contents.has_pairings(),
                            pairings: false,
                        });
                        BackupStep::Open(contents)
                    }
                    Err(e @ OpenError::Envelope(BackupError::WrongPassword)) => {
                        self.launcher.ask(Dialog::BackupOpen {
                            password: String::new(),
                            error: Some(e.words().to_owned()),
                        });
                        BackupStep::Locked(text.clone())
                    }
                    Err(e) => {
                        self.launcher
                            .message(tr("Could not open the backup"), e.words());
                        BackupStep::Idle
                    }
                }
            }
            // Cancelled: the opened backup, maybe with its key, doesn't stay in memory.
            BackupStep::Locked(_) if !matches!(self.launcher.dialog, Dialog::BackupOpen { .. }) => {
                BackupStep::Idle
            }
            BackupStep::Open(_) if !matches!(self.launcher.dialog, Dialog::BackupReview { .. }) => {
                BackupStep::Idle
            }
            BackupStep::Locked(_) | BackupStep::Open(_) => return false,
        };
        self.backup = next;
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_backup_travels_from_one_folder_to_another_through_its_file() {
        let root = std::env::temp_dir().join(format!("nightjar-app-backup-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let (old, new) = (root.join("old"), root.join("new"));
        std::fs::create_dir_all(&old).unwrap();
        std::fs::create_dir_all(&new).unwrap();
        std::fs::write(old.join("settings.json"), r#"{"fps":90}"#).unwrap();
        let file = with_ending(root.join("mine"));
        assert!(file.ends_with("mine.njbackup"));
        save(&old, &file, "long enough", false).unwrap();
        // The dialog asked about "mine", not about the backup that is there now.
        assert!(with_ending(root.join("mine")).ends_with("mine"));

        let text = read(&file).unwrap();
        assert!(!text.contains("fps"));
        let wrong = unlock(&text, "another one").err().unwrap();
        assert!(matches!(
            wrong,
            OpenError::Envelope(BackupError::WrongPassword)
        ));
        unlock(&text, "long enough")
            .ok()
            .unwrap()
            .stage(&new, false)
            .unwrap();
        assert!(config::backup::apply_pending(&new).unwrap());
        let settings = std::fs::read_to_string(new.join("settings.json")).unwrap();
        assert!(settings.contains("90"));
        let _ = std::fs::remove_dir_all(&root);
    }

    /// Nightjar refuses to start with a key it cannot use, so a backup must not bring one.
    #[test]
    fn a_backup_with_a_key_that_is_none_is_refused() {
        let sealed = |identity: &IdentityFile| {
            let plain = serde_json::json!({"schemaVersion": 1, "sections": {
                "desktopFiles": {"settings.json": {}}, "desktopIdentity": identity}});
            backup::seal(plain.to_string().as_bytes(), "long enough").unwrap()
        };
        let good = ClientIdentity::generate().unwrap();
        let other = ClientIdentity::generate().unwrap();
        let file = |certificate: &ClientIdentity, key: &str| IdentityFile {
            unique_id: certificate.unique_id().to_owned(),
            certificate_pem: certificate.certificate_pem().to_owned(),
            private_key_pem: key.to_owned(),
        };
        let whole = file(&good, good.private_key_pem());
        assert!(unlock(&sealed(&whole), "long enough").is_ok_and(|c| c.has_pairings()));
        for bad in [file(&good, "KEY"), file(&other, good.private_key_pem())] {
            assert!(matches!(
                unlock(&sealed(&bad), "long enough"),
                Err(OpenError::Contents(ContentsError::Damaged))
            ));
        }
    }
}
