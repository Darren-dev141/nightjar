//! What sits in the 8 places of the Hold Start wheel (`crate::radial_wheel`): the usual actions, a
//! tile of the Control Center, a built-in chord such as Alt + Tab, a saved keyboard shortcut or
//! nothing, as the player chose.
//!
//! The setting is 8 short texts in the places' order, separated by commas:
//! `action:screenshot`, `tile:zoom`, `keys:switch_window`, `shortcut:user-3:CTRL+SHIFT+ESC`, `none`.
//! An empty setting is the usual wheel. A place whose text is missing or unknown keeps its usual
//! action, so a setting from another version never takes the wheel away.
//!
//! A saved shortcut is named by its ID and its keys, as `crate::shortcuts::pad` does: the desktop
//! gives a deleted shortcut's ID to the next new one, and the wheel must never send that instead.

use crate::http::HostPlatform;
use crate::radial_wheel::{Place, SECTOR_COUNT, Sector};
use crate::shortcuts::{self, BuiltIn, MAX_KEYS, Shortcut, pad::same_keys};
use crate::stream_menu::{self, NO_TILE};

/// Longer than any 8 places this version writes.
pub const MAX_BYTES: usize = 8 * 1024;

/// One place's choice.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Slot {
    /// One of the wheel's own actions.
    Action(Sector),
    /// A Control Center tile, by its ID in [`stream_menu::TILES`].
    Tile(&'static str),
    /// A built-in chord, by its ID in [`shortcuts::BUILT_INS`]; the keys are the PC's system's own.
    BuiltIn(&'static str),
    /// A saved shortcut, as long as it still has these keys.
    Shortcut {
        id: String,
        keys: Vec<String>,
    },
    Empty,
}

/// The tiles the wheel can hold besides its own actions, in the menu's order. PC commands are left
/// out for now: each asks first today, and the wheel has no question.
pub fn tiles() -> impl Iterator<Item = &'static stream_menu::Tile> {
    stream_menu::TILES
        .iter()
        .filter(|tile| matches!(Slot::tile(tile.id), Some(Slot::Tile(id)) if id == tile.id))
}

impl Slot {
    /// A Control Center tile's place: the wheel's own action where it has the same one, so nothing
    /// has two names.
    pub fn tile(id: &str) -> Option<Self> {
        let id = stream_menu::saved_choice(id);
        Some(match id {
            "controller_mouse" => Self::Action(Sector::ControllerMouse),
            "pc_keyboard" => Self::Action(Sector::VirtualKeyboard),
            "overlay" => Self::Action(Sector::StatsOverlay),
            "microphone" => Self::Action(Sector::MicMute),
            "disconnect" => Self::Action(Sector::Disconnect),
            "server_commands" => return None,
            id => Self::Tile(
                stream_menu::tile(id)
                    .filter(|t| stream_menu::assignable(t))?
                    .id,
            ),
        })
    }

    pub fn built_in(id: &str) -> Option<Self> {
        shortcuts::BUILT_INS
            .iter()
            .find(|chord| chord.id == id)
            .map(|chord| Self::BuiltIn(chord.id))
    }

    /// A saved shortcut's place; None for an ID or key names no client saves.
    pub fn shortcut(id: &str, keys: &[String]) -> Option<Self> {
        let named = shortcuts::valid_id(id)
            && (1..=MAX_KEYS).contains(&keys.len())
            && keys.iter().all(|key| shortcuts::valid_id(key));
        named.then(|| Self::Shortcut {
            id: id.to_owned(),
            keys: keys.to_vec(),
        })
    }

    /// Reads what [`Self::text`] wrote.
    pub fn parse(text: &str) -> Option<Self> {
        if text == NO_TILE {
            return Some(Self::Empty);
        }
        let (kind, name) = text.split_once(':')?;
        match kind {
            "action" => Sector::from_key(name).map(Self::Action),
            "tile" => Self::tile(name),
            "keys" => Self::built_in(name),
            "shortcut" => {
                let (id, keys) = name.split_once(':')?;
                let keys: Vec<String> = keys.split('+').map(str::to_owned).collect();
                Self::shortcut(id, &keys)
            }
            _ => None,
        }
    }

    pub fn text(&self) -> String {
        match self {
            Self::Action(sector) => format!("action:{}", sector.key()),
            Self::Tile(id) => format!("tile:{id}"),
            Self::BuiltIn(id) => format!("keys:{id}"),
            Self::Shortcut { id, keys } => format!("shortcut:{id}:{}", keys.join("+")),
            Self::Empty => NO_TILE.to_owned(),
        }
    }

    /// Whether it ends the stream or the game: it counts down for two seconds first, in any place.
    pub fn counts_down(&self) -> bool {
        match self {
            Self::Action(sector) => sector.requires_countdown(),
            Self::Tile(id) => *id == "quit_game",
            _ => false,
        }
    }

    /// Whether it leads out of the stream or to the menu that does. The wheel always keeps one.
    pub fn is_way_out(&self) -> bool {
        matches!(
            self,
            Self::Action(Sector::ControlCenter | Sector::Disconnect)
        )
    }
}

/// What a place shows and runs now, with the shortcuts saved at the moment.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Seat<'a> {
    Action(Sector),
    Tile(&'static str),
    /// `keys` is None where the PC's system has no such chord.
    BuiltIn {
        id: &'static str,
        keys: Option<&'static [&'static str]>,
    },
    Shortcut(&'a Shortcut),
    /// Nothing, or a shortcut that is gone.
    Empty,
}

/// The change would have left the wheel without a way to the Control Center or out of the stream.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LastWayOut;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Wheel {
    places: [Slot; SECTOR_COUNT],
}

impl Default for Wheel {
    /// The usual wheel.
    fn default() -> Self {
        Self {
            places: Sector::ALL.map(Slot::Action),
        }
    }
}

impl Wheel {
    /// The chords a Windows PC needs most from a controller, with the ways out where they were.
    pub fn windows() -> Self {
        Self {
            places: [
                Slot::Action(Sector::ControlCenter),
                Slot::BuiltIn("switch_window"),
                Slot::BuiltIn("start_menu"),
                Slot::BuiltIn("task_manager"),
                Slot::BuiltIn("game_bar"),
                Slot::Action(Sector::Screenshot),
                Slot::Action(Sector::VirtualKeyboard),
                Slot::Action(Sector::Disconnect),
            ],
        }
    }

    pub fn parse(text: &str) -> Self {
        let mut wheel = Self::default();
        if text.is_empty() || text.len() > MAX_BYTES || text.split(',').count() > SECTOR_COUNT {
            return wheel;
        }
        for (slot, text) in wheel.places.iter_mut().zip(text.split(',')) {
            if let Some(chosen) = Slot::parse(text.trim()) {
                *slot = chosen;
            }
        }
        if !wheel.places.iter().any(Slot::is_way_out) {
            // No client saves this; a file changed by hand still gets a way out.
            wheel.places[0] = Slot::Action(Sector::ControlCenter);
        }
        wheel
    }

    /// The setting's text; empty for the usual wheel.
    pub fn encode(&self) -> String {
        if *self == Self::default() {
            return String::new();
        }
        let texts: Vec<String> = self.places.iter().map(Slot::text).collect();
        texts.join(",")
    }

    pub fn slot(&self, place: Place) -> &Slot {
        &self.places[place.index()]
    }

    /// The places that count down first, for `RadialWheelState::set_countdown_places`.
    pub fn countdown_places(&self) -> u8 {
        Place::ALL
            .into_iter()
            .filter(|place| self.slot(*place).counts_down())
            .fold(0, |mask, place| mask | place.bit())
    }

    /// Whether this place holds the wheel's last way out: it can only take another way out.
    pub fn is_last_way_out(&self, place: Place) -> bool {
        self.slot(place).is_way_out()
            && self.places.iter().filter(|slot| slot.is_way_out()).count() == 1
    }

    /// Puts `slot` in `place`; nothing changes when that would take the last way out.
    pub fn set(&mut self, place: Place, slot: Slot) -> Result<(), LastWayOut> {
        if self.is_last_way_out(place) && !slot.is_way_out() {
            return Err(LastWayOut);
        }
        self.places[place.index()] = slot;
        Ok(())
    }

    pub fn seat<'a>(
        &self,
        place: Place,
        saved: &'a [Shortcut],
        platform: HostPlatform,
    ) -> Seat<'a> {
        match self.slot(place) {
            Slot::Action(sector) => Seat::Action(*sector),
            Slot::Tile(id) => Seat::Tile(*id),
            Slot::BuiltIn(id) => Seat::BuiltIn {
                id: *id,
                keys: chords(platform)
                    .iter()
                    .find(|c| c.id == *id)
                    .map(|c| c.keys),
            },
            Slot::Shortcut { id, keys } => saved
                .iter()
                .find(|s| s.id == *id && same_keys(&s.keys, keys))
                .map_or(Seat::Empty, Seat::Shortcut),
            Slot::Empty => Seat::Empty,
        }
    }

    /// The saved shortcuts are about to change from `before` to `after` in the app's own editor: a
    /// place follows its shortcut to new keys and is empty once the shortcut is deleted. For an
    /// imported list, [`Self::retain`] comes first. True when a place changed.
    pub fn follow(&mut self, before: &[Shortcut], after: &[Shortcut]) -> bool {
        let mut changed = false;
        for slot in &mut self.places {
            let next = match &*slot {
                Slot::Shortcut { id, keys }
                    if before
                        .iter()
                        .any(|s| s.id == *id && same_keys(&s.keys, keys)) =>
                {
                    match after.iter().find(|s| s.id == *id) {
                        Some(now) if same_keys(&now.keys, keys) => continue,
                        Some(now) => Slot::shortcut(id, &now.keys).unwrap_or(Slot::Empty),
                        None => Slot::Empty,
                    }
                }
                _ => continue,
            };
            *slot = next;
            changed = true;
        }
        changed
    }
}

impl Wheel {
    /// The saved shortcuts were replaced by another list: a place keeps only a shortcut that is in
    /// it with the same ID and keys. True when a place changed.
    pub fn retain(&mut self, saved: &[Shortcut]) -> bool {
        let mut changed = false;
        for slot in &mut self.places {
            if let Slot::Shortcut { id, keys } = &*slot
                && !saved
                    .iter()
                    .any(|s| s.id == *id && same_keys(&s.keys, keys))
            {
                *slot = Slot::Empty;
                changed = true;
            }
        }
        changed
    }
}

fn chords(platform: HostPlatform) -> &'static [BuiltIn] {
    match platform {
        HostPlatform::Linux => shortcuts::BUILT_INS_LINUX,
        HostPlatform::MacOs => shortcuts::BUILT_INS_MACOS,
        HostPlatform::Windows | HostPlatform::Unknown => shortcuts::BUILT_INS,
    }
}

/// The JSON calls Android makes through JNI (`NightjarInputJni.wheelCall`): one request in, one
/// answer out, `{"ok": …}` or `{"error": code}`.
pub mod json {
    use super::*;
    use serde::Deserialize;
    use serde_json::{Value, json};

    #[derive(Deserialize)]
    #[serde(tag = "op", rename_all = "snake_case")]
    enum Request {
        /// Each place as it shows and runs now.
        Read {
            slots: String,
            saved: Vec<Shortcut>,
            #[serde(default)]
            host_platform: Option<String>,
        },
        /// Everything a place can hold, by group, with the text `Set` takes.
        Choices { saved: Vec<Shortcut> },
        /// The setting with `text` in `place`.
        Set {
            slots: String,
            place: usize,
            text: String,
        },
        /// The setting after the app's own editor changed the saved shortcuts.
        Follow {
            slots: String,
            before: Vec<Shortcut>,
            after: Vec<Shortcut>,
        },
        /// The setting after an import replaced the saved shortcuts.
        Retain { slots: String, saved: Vec<Shortcut> },
        /// The setting of the Windows suggestion.
        Windows,
    }

    fn seat(wheel: &Wheel, place: Place, saved: &[Shortcut], platform: HostPlatform) -> Value {
        let slot = wheel.slot(place);
        let mut answer = match wheel.seat(place, saved, platform) {
            Seat::Action(sector) => json!({"kind": "action", "id": sector.key()}),
            Seat::Tile(id) => json!({
                "kind": "tile", "id": id, "label": stream_menu::label(id).map(|l| l.key),
            }),
            Seat::BuiltIn { id, keys } => json!({"kind": "keys", "id": id, "keys": keys}),
            Seat::Shortcut(shortcut) => json!({
                "kind": "shortcut", "id": shortcut.id, "name": shortcut.name, "keys": shortcut.keys,
            }),
            Seat::Empty => json!({"kind": "none"}),
        };
        answer["text"] = slot.text().into();
        answer["countdown"] = slot.counts_down().into();
        answer["last_way_out"] = wheel.is_last_way_out(place).into();
        answer
    }

    fn answer(request: Request) -> Result<Value, &'static str> {
        Ok(match request {
            Request::Read {
                slots,
                saved,
                host_platform,
            } => {
                let wheel = Wheel::parse(&slots);
                let platform = HostPlatform::parse(host_platform.as_deref());
                Place::ALL
                    .into_iter()
                    .map(|place| seat(&wheel, place, &saved, platform))
                    .collect()
            }
            Request::Choices { saved } => json!({
                "actions": Sector::ALL.map(|sector| json!({
                    "text": Slot::Action(sector).text(), "id": sector.key(),
                    "way_out": Slot::Action(sector).is_way_out(),
                })).to_vec(),
                "keys": shortcuts::BUILT_INS.iter().map(|chord| json!({
                    "text": Slot::BuiltIn(chord.id).text(), "id": chord.id,
                })).collect::<Vec<_>>(),
                "tiles": tiles().map(|tile| json!({
                    "text": Slot::Tile(tile.id).text(), "id": tile.id,
                    "label": tile.label.map(|l| l.key),
                })).collect::<Vec<_>>(),
                "shortcuts": saved.iter().filter_map(|s| Some(json!({
                    "text": Slot::shortcut(&s.id, &s.keys)?.text(), "id": s.id, "name": s.name,
                }))).collect::<Vec<_>>(),
            }),
            Request::Set { slots, place, text } => {
                let mut wheel = Wheel::parse(&slots);
                let place = Place::from_index(place).ok_or("invalid")?;
                let slot = Slot::parse(&text).ok_or("invalid")?;
                wheel
                    .set(place, slot)
                    .map_err(|LastWayOut| "last_way_out")?;
                wheel.encode().into()
            }
            Request::Follow {
                slots,
                before,
                after,
            } => {
                let mut wheel = Wheel::parse(&slots);
                // Untouched, the text stays as it was, with what a newer version wrote in it.
                if wheel.follow(&before, &after) {
                    wheel.encode().into()
                } else {
                    slots.into()
                }
            }
            Request::Retain { slots, saved } => {
                let mut wheel = Wheel::parse(&slots);
                if wheel.retain(&saved) {
                    wheel.encode().into()
                } else {
                    slots.into()
                }
            }
            Request::Windows => Wheel::windows().encode().into(),
        })
    }

    /// Answers one request; a malformed one is an error answer, never a panic across JNI.
    pub fn call(request: &str) -> String {
        match serde_json::from_str(request)
            .map_err(|_| "invalid")
            .and_then(answer)
        {
            Ok(value) => json!({"ok": value}),
            Err(code) => json!({"error": code}),
        }
        .to_string()
    }
}

#[cfg(test)]
mod tests;
