//! The pictures people chose for their PCs' apps, over the PC's own and the one looked up by itself:
//! a list (`<base>/console/pictures.json`) and one file for each picture
//! (`<base>/console/pictures/<name>`). They live with the app's own files, never in its cache, and go
//! with the PC ([`super::ConsoleRepository::forget_host`]).
//!
//! A picture's name is a UUID made from its content, version 8, which no key of a PC's cover has. An
//! app's artwork key is `<app id>-<name>` either way, so every cache and every reader of keys keeps
//! chosen pictures and the PC's apart without knowing of them.

use crate::hosts::io::{GuardedJsonFile, back_up, write_atomic};
pub use nightjar_policy::console::pictures::PcApp;
use nightjar_policy::console::pictures::{Chosen, chosen, is_chosen};
use std::collections::{BTreeMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock, RwLock};

/// The largest picture kept. Both apps save a chosen one at a cover's size, far below this.
const MOST_BYTES: usize = 5 * 1024 * 1024;

/// What somebody chose for an app.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Choice {
    /// Nightjar's own tile, although there may be a picture.
    OwnTile,
    /// The picture of this name ([`ChosenPictures::path`]).
    Picture(String),
}

/// The store. One per folder and process ([`ChosenPictures::open`]): every cover on screen asks it, so
/// it keeps the list in memory.
pub struct ChosenPictures {
    file: GuardedJsonFile,
    dir: PathBuf,
    /// The list, once read.
    entries: RwLock<Option<Arc<Vec<Chosen>>>>,
}

static OPEN: OnceLock<Mutex<BTreeMap<PathBuf, Arc<ChosenPictures>>>> = OnceLock::new();

impl ChosenPictures {
    pub fn open(base_dir: &Path) -> Arc<Self> {
        let mut open = OPEN
            .get_or_init(Mutex::default)
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        Arc::clone(open.entry(base_dir.to_owned()).or_insert_with(|| {
            Arc::new(Self {
                file: super::store::console_file(base_dir, "pictures.json"),
                dir: base_dir.join("console").join("pictures"),
                entries: RwLock::new(None),
            })
        }))
    }

    /// Where the picture `name` lies.
    pub fn path(&self, name: &str) -> PathBuf {
        self.dir.join(name)
    }

    /// Every choice, for the pages that look for their covers' themselves (`chosen`).
    pub fn list(&self) -> Arc<Vec<Chosen>> {
        self.entries()
    }

    /// Reads the list again before it is asked or changed next: on a computer another window of the
    /// app may have changed the file. Between this and the change the caller keeps the windows apart.
    pub fn read_again(&self) {
        let _guard = self.file.lock();
        *self.entries.write().unwrap_or_else(|e| e.into_inner()) = None;
    }

    fn entries(&self) -> Arc<Vec<Chosen>> {
        if let Some(known) = &*self.entries.read().unwrap_or_else(|e| e.into_inner()) {
            return Arc::clone(known);
        }
        let _guard = self.file.lock();
        self.read_locked()
    }

    /// The list as known, or read once. The file's lock is held.
    fn read_locked(&self) -> Arc<Vec<Chosen>> {
        let mut known = self.entries.write().unwrap_or_else(|e| e.into_inner());
        if let Some(known) = &*known {
            return Arc::clone(known);
        }
        let mut list: Vec<Chosen> = match self.file.read_text().map(|t| serde_json::from_str(&t)) {
            None => Vec::new(),
            Some(Ok(list)) => list,
            Some(Err(error)) => {
                eprintln!(
                    "nightjar: the list of chosen pictures is damaged ({error}); starting a new one"
                );
                if let Err(error) = back_up(self.file.path(), "bad") {
                    self.file.mark_unreadable(&error);
                }
                Vec::new()
            }
        };
        // A choice whose picture is gone would show nothing for good: the PC and the lookup have it again.
        list.retain(|entry| {
            let picture = entry.picture.as_deref();
            picture.is_none_or(|name| is_chosen(name) && self.path(name).is_file())
        });
        let list = Arc::new(list);
        *known = Some(Arc::clone(&list));
        list
    }

    fn write_locked(&self, list: Vec<Chosen>) -> Result<(), String> {
        let json = serde_json::to_vec(&list).map_err(|e| e.to_string())?;
        self.file.write_bytes(&json).map_err(|e| e.to_string())?;
        let list = Arc::new(list);
        *self.entries.write().unwrap_or_else(|e| e.into_inner()) = Some(Arc::clone(&list));
        // Pictures nobody has any more go, also one a stopped run left behind.
        let kept: HashSet<&str> = list.iter().filter_map(|e| e.picture.as_deref()).collect();
        for file in fs::read_dir(&self.dir).into_iter().flatten().flatten() {
            if !file
                .file_name()
                .to_str()
                .is_some_and(|name| kept.contains(name))
            {
                let _ = fs::remove_file(file.path());
            }
        }
        Ok(())
    }

    /// What was chosen for `app`; None leaves it to the PC and the lookup.
    pub fn of(&self, app: &PcApp) -> Option<Choice> {
        let entries = self.entries();
        Some(match &chosen(&entries, app)?.picture {
            Some(name) => Choice::Picture(name.clone()),
            None => Choice::OwnTile,
        })
    }

    /// Shows `picture`, the bytes of an image, for `app` from now on, or Nightjar's own tile without.
    pub fn choose(&self, app: PcApp, picture: Option<&[u8]>) -> Result<Choice, String> {
        if !app.is_known() {
            return Err("the app has no name to keep a picture by".into());
        }
        let _guard = self.file.try_lock()?;
        let picture = match picture {
            None => None,
            Some(bytes) if bytes.is_empty() || bytes.len() > MOST_BYTES => {
                return Err(format!("a picture of {} bytes", bytes.len()));
            }
            Some(bytes) => {
                let name = name_of(bytes);
                write_atomic(&self.path(&name), bytes, false).map_err(|e| e.to_string())?;
                Some(name)
            }
        };
        let choice = picture.clone().map_or(Choice::OwnTile, Choice::Picture);
        let mut list = self.without(&app);
        list.push(Chosen { app, picture });
        self.write_locked(list)?;
        Ok(choice)
    }

    /// Leaves the picture of `app` to the PC and the lookup again.
    pub fn automatic(&self, app: &PcApp) -> Result<(), String> {
        let _guard = self.file.try_lock()?;
        self.write_locked(self.without(app))
    }

    fn without(&self, app: &PcApp) -> Vec<Chosen> {
        self.read_locked()
            .iter()
            .filter(|entry| entry.app.same(app).is_none())
            .cloned()
            .collect()
    }

    /// What was chosen for PC `from` goes on for `to`: the same PC, set up again. A choice made there
    /// since is the newer one and stays.
    pub fn move_host(&self, from: &str, to: &str) -> Result<(), String> {
        let _guard = self.file.try_lock()?;
        let (old, mut list): (Vec<Chosen>, Vec<Chosen>) = self
            .read_locked()
            .iter()
            .cloned()
            .partition(|e| e.app.host == from);
        if old.is_empty() || from.is_empty() || to.is_empty() {
            return Ok(());
        }
        let there = list.len();
        for mut entry in old {
            entry.app.host = to.to_owned();
            if list[..there]
                .iter()
                .all(|e| e.app.same(&entry.app).is_none())
            {
                list.push(entry);
            }
        }
        self.write_locked(list)
    }

    /// Drops everything chosen for a PC that was removed.
    pub fn forget_host(&self, host: &str) -> Result<(), String> {
        let _guard = self.file.try_lock()?;
        let list = self.read_locked();
        if list.iter().all(|entry| entry.app.host != host) {
            return Ok(());
        }
        self.write_locked(
            list.iter()
                .filter(|e| e.app.host != host)
                .cloned()
                .collect(),
        )
    }
}

/// The name of a picture: a version 8 UUID of its SHA-256, so one picture is one file.
fn name_of(bytes: &[u8]) -> String {
    let digest = ring::digest::digest(&ring::digest::SHA256, bytes);
    let mut id = [0u8; 16];
    id.copy_from_slice(&digest.as_ref()[..16]);
    id[6] = id[6] & 0x0f | 0x80;
    id[8] = id[8] & 0x3f | 0x80;
    let hex: String = id.iter().map(|b| format!("{b:02x}")).collect();
    format!(
        "{}-{}-{}-{}-{}",
        &hex[..8],
        &hex[8..12],
        &hex[12..16],
        &hex[16..20],
        &hex[20..]
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "nightjar-chosen-pictures-{name}-{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// A second run of the app: nothing is known in memory.
    fn restarted(base: &Path) -> Arc<ChosenPictures> {
        OPEN.get_or_init(Mutex::default)
            .lock()
            .unwrap()
            .remove(base);
        ChosenPictures::open(base)
    }

    fn app(host: &str, install_id: &str, app_uuid: &str, app_id: u32, title: &str) -> PcApp {
        PcApp {
            host: host.into(),
            install_id: install_id.into(),
            app_uuid: app_uuid.into(),
            app_id,
            title: title.into(),
        }
    }

    fn files(store: &ChosenPictures) -> usize {
        fs::read_dir(&store.dir).map_or(0, Iterator::count)
    }

    #[test]
    fn a_choice_holds_for_one_app_of_one_pc_and_over_a_restart() {
        let base = folder("restart");
        let store = ChosenPictures::open(&base);
        let desktop = app("pc", "", "", 881_448_767, "Desktop");
        assert_eq!(store.of(&desktop), None);
        let Ok(Choice::Picture(name)) = store.choose(desktop.clone(), Some(b"a picture")) else {
            panic!("no picture");
        };
        assert!(Arc::ptr_eq(&store, &ChosenPictures::open(&base)));

        let store = restarted(&base);
        assert_eq!(store.of(&desktop), Some(Choice::Picture(name.clone())));
        assert_eq!(fs::read(store.path(&name)).unwrap(), b"a picture");
        assert_eq!(
            store.of(&app("other", "", "", 881_448_767, "Desktop")),
            None
        );
        assert_eq!(store.of(&app("pc", "", "", 7, "Hades")), None);

        store.choose(desktop.clone(), None).unwrap();
        assert_eq!(restarted(&base).of(&desktop), Some(Choice::OwnTile));
        store.automatic(&desktop).unwrap();
        assert_eq!(restarted(&base).of(&desktop), None);
    }

    #[test]
    fn a_name_is_a_uuid_no_pc_cover_has() {
        let name = name_of(b"a picture");
        assert_eq!(name, name_of(b"a picture"));
        assert_ne!(name, name_of(b"another"));
        let at: Vec<usize> = name.match_indices('-').map(|(i, _)| i).collect();
        assert_eq!((name.len(), at), (36, vec![8, 13, 18, 23]));
        // Java's nameUUIDFromBytes, which names a PC's cover, makes version 3.
        assert_eq!(&name[14..15], "8");
    }

    #[test]
    fn the_app_is_found_by_whatever_name_a_list_has() {
        let base = folder("names");
        let store = ChosenPictures::open(&base);
        let chosen = |app: &PcApp| store.of(app).is_some();
        // Chosen on Home, which knows the library's id and the number.
        store
            .choose(app("pc", "Lib-1", "", 5, "Hades"), Some(b"1"))
            .unwrap();
        assert!(
            chosen(&app("pc", "", "AB-UUID", 5, "Hades")),
            "/applist has its own UUID"
        );
        assert!(
            chosen(&app("pc", "", "lib-1", 9, "Hades II")),
            "renumbered and renamed"
        );
        assert!(
            chosen(&app("pc", "", "", 5, "")),
            "a shortcut has the number alone"
        );
        assert!(
            !chosen(&app("pc", "lib-2", "", 9, "Hades")),
            "another game of that title"
        );
        assert!(!chosen(&app("", "Lib-1", "", 5, "Hades")));

        // Sunshine names no app but by its number, which its picture is part of.
        store
            .choose(app("pc", "", "", 70, "Desktop"), Some(b"2"))
            .unwrap();
        assert!(
            chosen(&app("pc", "", "", 71, "desktop ")),
            "a new cover there"
        );
        assert!(!chosen(&app("pc", "", "", 72, "Steam")));

        // The surest wins: the number over the title, a lasting name over both.
        store
            .choose(app("pc", "", "", 80, "Prey"), Some(b"3"))
            .unwrap();
        store
            .choose(app("pc", "", "u-81", 81, "Prey (2006)"), None)
            .unwrap();
        assert_eq!(
            store.of(&app("pc", "", "u-81", 80, "Prey")),
            Some(Choice::OwnTile)
        );
        assert_eq!(files(&store), 3);
    }

    #[test]
    fn a_picture_nobody_has_any_more_goes_and_a_shared_one_stays() {
        let base = folder("files");
        let store = ChosenPictures::open(&base);
        let (one, two, away) = (
            app("pc", "", "", 1, "One"),
            app("pc", "", "", 2, "Two"),
            app("away", "", "", 1, "One"),
        );
        for app in [&one, &two, &away] {
            store.choose(app.clone(), Some(b"shared")).unwrap();
        }
        assert_eq!(files(&store), 1);
        store.choose(one.clone(), Some(b"own")).unwrap();
        assert_eq!(files(&store), 2);
        store.forget_host("pc").unwrap();
        assert_eq!((store.of(&one), store.of(&two)), (None, None));
        assert!(store.of(&away).is_some());
        assert_eq!(files(&store), 1);
        // The way an app takes when somebody removes a PC.
        super::super::ConsoleRepository::new(&base).forget_host("away");
        assert_eq!((store.of(&away), files(&store)), (None, 0));
    }

    /// Two windows of the computer's app: each knows the list as it read it.
    #[test]
    fn a_choice_made_in_another_window_stays() {
        let base = folder("windows");
        let first = ChosenPictures::open(&base);
        let (one, two, three) = (
            app("pc", "", "", 1, "One"),
            app("pc", "", "", 2, "Two"),
            app("pc", "", "", 3, "Three"),
        );
        first.choose(one.clone(), Some(b"1")).unwrap();
        let second = restarted(&base);
        second.choose(two.clone(), Some(b"2")).unwrap();
        assert_eq!(first.of(&two), None);
        first.read_again();
        first.choose(three.clone(), None).unwrap();
        for app in [&one, &two, &three] {
            assert!(first.of(app).is_some(), "{}", app.title);
        }
        assert_eq!((first.list().len(), files(&first)), (3, 2));
    }

    #[test]
    fn a_pc_set_up_again_keeps_its_pictures() {
        let base = folder("moved");
        let store = ChosenPictures::open(&base);
        store
            .choose(app("old", "", "u", 1, "One"), Some(b"1"))
            .unwrap();
        store.choose(app("away", "", "", 1, "One"), None).unwrap();
        store.move_host("old", "new").unwrap();
        store.forget_host("old").unwrap();
        let store = restarted(&base);
        assert!(matches!(
            store.of(&app("new", "", "u", 9, "")),
            Some(Choice::Picture(name)) if store.path(&name).is_file()
        ));
        assert_eq!(store.of(&app("old", "", "u", 1, "One")), None);
        assert!(store.of(&app("away", "", "", 1, "One")).is_some());
        store.move_host("away", "").unwrap();
        assert!(store.of(&app("away", "", "", 1, "One")).is_some());

        // Somebody has chosen for the new card before the old one went.
        store
            .choose(app("back", "", "u", 4, "One"), Some(b"newer"))
            .unwrap();
        store
            .choose(app("new", "", "w", 5, "Two"), Some(b"2"))
            .unwrap();
        store.move_host("new", "back").unwrap();
        let of = |uuid: &str| store.of(&app("back", "", uuid, 0, ""));
        let picture = |bytes| Some(Choice::Picture(name_of(bytes)));
        assert_eq!((of("u"), of("w")), (picture(b"newer"), picture(b"2")));
        // The older picture went with its choice.
        assert_eq!((store.list().len(), files(&store)), (3, 2));
    }

    #[test]
    fn what_cannot_be_kept_changes_nothing() {
        let base = folder("refused");
        let store = ChosenPictures::open(&base);
        let one = app("pc", "", "", 1, "One");
        store.choose(one.clone(), Some(b"first")).unwrap();
        let before = store.of(&one);
        assert!(store.choose(one.clone(), Some(b"")).is_err());
        assert!(
            store
                .choose(one.clone(), Some(&vec![0; MOST_BYTES + 1]))
                .is_err()
        );
        assert!(store.choose(app("", "", "", 1, "One"), Some(b"x")).is_err());
        assert!(
            store
                .choose(app("pc", "", "", 0, "One"), Some(b"x"))
                .is_err()
        );
        assert_eq!((store.of(&one), files(&store)), (before, 1));
    }

    #[test]
    fn a_choice_without_its_picture_is_none() {
        let base = folder("gone");
        let store = ChosenPictures::open(&base);
        let (one, two, tile) = (
            app("pc", "", "", 1, "One"),
            app("pc", "", "", 2, "Two"),
            app("pc", "", "", 3, "Three"),
        );
        store.choose(one.clone(), Some(b"1")).unwrap();
        store.choose(two.clone(), Some(b"2")).unwrap();
        store.choose(tile.clone(), None).unwrap();
        fs::remove_file(store.path(&name_of(b"1"))).unwrap();
        let store = restarted(&base);
        assert_eq!(store.of(&one), None);
        assert!(store.of(&two).is_some());
        assert_eq!(store.of(&tile), Some(Choice::OwnTile));

        // A list from elsewhere names no file outside the folder.
        let list = base.join("console").join("pictures.json");
        let text = fs::read_to_string(&list).unwrap();
        fs::write(&list, text.replace(&name_of(b"2"), "../pictures.json")).unwrap();
        assert_eq!(restarted(&base).of(&two), None);
    }

    #[test]
    fn a_damaged_list_is_kept_beside_the_new_one() {
        let base = folder("damaged");
        let list = base.join("console").join("pictures.json");
        fs::create_dir_all(list.parent().unwrap()).unwrap();
        fs::write(&list, "[{").unwrap();
        let store = ChosenPictures::open(&base);
        let one = app("pc", "", "", 1, "One");
        assert_eq!(store.of(&one), None);
        store.choose(one.clone(), Some(b"x")).unwrap();
        assert!(restarted(&base).of(&one).is_some());
        assert_eq!(
            fs::read_to_string(list.with_file_name("pictures.json.bad")).unwrap(),
            "[{"
        );
    }
}
