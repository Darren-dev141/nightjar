//! Which controller combo sends which saved keyboard shortcut (nightjar#381), as this device keeps
//! it: apart from the shortcut file both clients share, which never carries a combo in or out.
//!
//! A combo is tied to the shortcut's ID and to its keys. The desktop gives a deleted shortcut's ID
//! to the next new one, and an imported file can bring any ID, so the ID alone could end up sending
//! keys nobody chose for it.

use serde::{Deserialize, Serialize};

use super::{MAX_BYTES, normalize_keys};
use crate::controller::pad_shortcut::Combo;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Entry {
    combo: String,
    id: String,
    keys: Vec<String>,
}

/// A shortcut as far as its combo is concerned: the ID and the key names.
#[derive(Clone, Copy, Debug)]
pub struct Target<'a> {
    pub id: &'a str,
    pub keys: &'a [String],
}

impl<'a> From<&'a super::Shortcut> for Target<'a> {
    fn from(shortcut: &'a super::Shortcut) -> Self {
        Self {
            id: &shortcut.id,
            keys: &shortcut.keys,
        }
    }
}

/// The assigned combos, each combo and each shortcut at most once.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PadShortcuts {
    data: Vec<(Combo, Entry)>,
    /// Combos a newer version has: nothing here uses them, but they stay in the file.
    unknown: Vec<Entry>,
}

#[derive(Serialize, Deserialize)]
struct File {
    version: u8,
    data: Vec<Entry>,
}

/// The same chord: modifiers before or after the other keys, and either spelling of a key's name,
/// make no difference. Android saves some keys the desktop has no name for; a chord with one of
/// them is compared as it is.
pub(crate) fn same_keys(a: &[String], b: &[String]) -> bool {
    a == b || matches!((normalize_keys(a), normalize_keys(b)), (Ok(a), Ok(b)) if a == b)
}

impl Serialize for PadShortcuts {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        File {
            version: 1,
            data: self
                .data
                .iter()
                .map(|(_, entry)| entry)
                .chain(&self.unknown)
                .cloned()
                .collect(),
        }
        .serialize(serializer)
    }
}

impl PadShortcuts {
    /// Reads what [`Self::encode`] wrote. A second combo for a shortcut is left out, and one this
    /// version does not know is kept but not used. A text that is no such file, or a newer version's,
    /// is an error, with nothing assigned.
    pub fn parse(text: &str) -> Result<Self, String> {
        if text.len() > MAX_BYTES {
            return Err("too large".into());
        }
        let file: File = serde_json::from_str(text).map_err(|e| e.to_string())?;
        if file.version != 1 {
            return Err(format!("version {}", file.version));
        }
        let mut all = Self::default();
        for entry in file.data {
            let Some(combo) = Combo::from_key(&entry.combo) else {
                all.unknown.push(entry);
                continue;
            };
            if !all
                .data
                .iter()
                .any(|(taken, other)| *taken == combo || other.id == entry.id)
            {
                all.data.push((combo, entry));
            }
        }
        Ok(all)
    }

    pub fn encode(&self) -> String {
        serde_json::to_string(self).expect("controller combos serialize")
    }

    /// Nothing to keep in a file.
    pub fn is_empty(&self) -> bool {
        self.data.is_empty() && self.unknown.is_empty()
    }

    /// The assigned combos as [`Combo::bit`]s.
    pub fn mask(&self) -> u8 {
        self.data
            .iter()
            .fold(0, |mask, (combo, _)| mask | combo.bit())
    }

    /// The combo of this shortcut, as long as its keys are the ones it was chosen for.
    pub fn combo_of(&self, target: Target) -> Option<Combo> {
        self.data
            .iter()
            .find(|(_, entry)| entry.id == target.id && same_keys(&entry.keys, target.keys))
            .map(|(combo, _)| *combo)
    }

    /// The ID of the shortcut `combo` sends.
    pub fn owner(&self, combo: Combo) -> Option<&str> {
        self.data
            .iter()
            .find(|(taken, _)| *taken == combo)
            .map(|(_, entry)| entry.id.as_str())
    }

    /// Gives the shortcut `combo`, or takes its combo away. False when another shortcut has it:
    /// nothing changes then.
    pub fn assign(&mut self, target: Target, combo: Option<Combo>) -> bool {
        if combo.is_some_and(|combo| self.owner(combo).is_some_and(|id| id != target.id)) {
            return false;
        }
        self.data.retain(|(_, entry)| entry.id != target.id);
        if let Some(combo) = combo {
            self.unknown.retain(|entry| entry.id != target.id);
            self.data.push((
                combo,
                Entry {
                    combo: combo.key().into(),
                    id: target.id.into(),
                    keys: target.keys.to_vec(),
                },
            ));
        }
        true
    }

    /// Drops the combos of shortcuts that are gone or have other keys now; a new name or place in
    /// the list keeps them. Call it whenever the saved shortcuts change. True when one was dropped.
    pub fn retain<'a>(&mut self, shortcuts: impl Iterator<Item = Target<'a>> + Clone) -> bool {
        let fits = |entry: &Entry| {
            shortcuts
                .clone()
                .any(|s| s.id == entry.id && same_keys(&entry.keys, s.keys))
        };
        let before = self.data.len();
        self.data.retain(|(_, entry)| fits(entry));
        self.unknown.retain(fits);
        self.data.len() != before
    }
}

#[cfg(test)]
mod tests {
    use super::super::Shortcuts;
    use super::*;

    fn saved(entries: &[(&str, &str)]) -> Shortcuts {
        let mut all = Shortcuts::default();
        for (name, chord) in entries {
            all.save_chord(None, name, chord, "desktop").unwrap();
        }
        all
    }

    fn targets(all: &Shortcuts) -> impl Iterator<Item = Target<'_>> + Clone {
        all.data.iter().map(Target::from)
    }

    #[test]
    fn each_combo_belongs_to_one_shortcut() {
        let all = saved(&[("Start", "WIN"), ("Switch", "WIN+TAB")]);
        let [start, switch] = [0, 1].map(|i| Target::from(&all.data[i]));
        let mut pads = PadShortcuts::default();
        assert!(pads.is_empty() && pads.mask() == 0);
        assert!(pads.assign(start, Some(Combo::X)));
        assert!(!pads.assign(switch, Some(Combo::X)), "taken");
        assert_eq!(pads.owner(Combo::X), Some(start.id));
        assert!(pads.assign(switch, Some(Combo::Up)));
        assert_eq!(pads.mask(), Combo::X.bit() | Combo::Up.bit());
        // Another combo for the same shortcut frees the first, and so does none.
        assert!(pads.assign(start, Some(Combo::A)));
        assert_eq!(pads.combo_of(start), Some(Combo::A));
        assert_eq!(pads.owner(Combo::X), None);
        assert!(pads.assign(start, None));
        assert_eq!(pads.combo_of(start), None);
        assert_eq!(PadShortcuts::parse(&pads.encode()), Ok(pads));
    }

    #[test]
    fn a_new_name_or_place_keeps_the_combo_and_other_keys_or_a_deletion_drop_it() {
        let mut all = saved(&[("Start", "WIN"), ("Copy", "CTRL+SHIFT+C")]);
        let id = all.data[1].id.clone();
        let mut pads = PadShortcuts::default();
        assert!(pads.assign(Target::from(&all.data[1]), Some(Combo::X)));
        all.save_chord(Some(&id), "Copy it", "c + ctrl + shift", "desktop")
            .unwrap();
        all.move_to(&id, 0).unwrap();
        assert!(!pads.retain(targets(&all)));
        assert_eq!(pads.combo_of(Target::from(&all.data[0])), Some(Combo::X));

        all.save_chord(Some(&id), "Again", "CTRL+V", "desktop")
            .unwrap();
        assert_eq!(pads.combo_of(Target::from(&all.data[0])), None);
        assert!(pads.retain(targets(&all)));
        assert!(pads.is_empty());
    }

    #[test]
    fn the_id_of_a_deleted_shortcut_brings_no_combo_to_the_next_one() {
        let mut all = saved(&[("Start", "WIN")]);
        let id = all.data[0].id.clone();
        let mut pads = PadShortcuts::default();
        assert!(pads.assign(Target::from(&all.data[0]), Some(Combo::B)));
        all.remove(&id).unwrap();
        assert!(pads.retain(targets(&all)));
        let again = all.save_chord(None, "Lock", "WIN+L", "desktop").unwrap();
        assert_eq!(again, id, "the desktop uses the ID again");
        assert_eq!(pads.combo_of(Target::from(&all.data[0])), None);
        // Even with the deletion missed, its keys give the old entry away.
        let mut stale = PadShortcuts::default();
        let win = ["WIN".to_owned()];
        assert!(stale.assign(
            Target {
                id: &id,
                keys: &win
            },
            Some(Combo::B)
        ));
        assert!(stale.retain(targets(&all)));
    }

    #[test]
    fn a_file_with_unknown_or_repeated_combos_keeps_the_rest() {
        let text = r#"{"version":1,"data":[
            {"combo":"select_x","id":"a","keys":["WIN"]},
            {"combo":"select_x","id":"b","keys":["TAB"]},
            {"combo":"select_start","id":"c","keys":["TAB"]},
            {"combo":"select_b","id":"a","keys":["WIN"]},
            {"combo":"select_up","id":"d","keys":["ANDROID_KEYCODE_300"]}]}"#;
        let pads = PadShortcuts::parse(text).unwrap();
        assert_eq!(pads.mask(), Combo::X.bit() | Combo::Up.bit());
        let odd = ["ANDROID_KEYCODE_300".to_owned()];
        assert_eq!(
            pads.combo_of(Target {
                id: "d",
                keys: &odd
            }),
            Some(Combo::Up)
        );
        // A newer version's combo is still there after a save here, until its shortcut gets one.
        let c = [("c", ["TAB".to_owned()]), ("a", ["WIN".to_owned()])];
        let targets = || c.iter().map(|(id, keys)| Target { id, keys });
        let mut again = PadShortcuts::parse(&pads.encode()).unwrap();
        assert_eq!(again, pads);
        again.retain(targets());
        assert!(again.assign(targets().next().unwrap(), None));
        assert!(again.encode().contains("select_start"));
        assert!(again.assign(targets().next().unwrap(), Some(Combo::A)));
        assert!(!again.encode().contains("select_start"));
        again.retain(targets().skip(1));
        assert_eq!(again.mask(), Combo::X.bit());
        for bad in ["", "[]", r#"{"version":2,"data":[]}"#] {
            assert!(PadShortcuts::parse(bad).is_err(), "{bad}");
        }
    }
}
