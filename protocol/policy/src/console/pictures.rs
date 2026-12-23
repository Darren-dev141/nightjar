//! Which of a PC's apps a picture was chosen for, and what a choice is called. The app keeps the
//! choices (`nightjar_core::console::pictures`); whatever draws a cover asks here which one is its.

use serde::{Deserialize, Serialize};

/// The name of Nightjar's own tile, chosen in place of a picture. No picture has it.
pub const OWN_TILE: &str = "00000000-0000-8000-8000-000000000000";

/// Whether an artwork version is the name of something chosen: a UUID of version 8, which no PC
/// gives a cover. The PC and the lookup have no say in it then.
pub fn is_chosen(version: &str) -> bool {
    version.len() == OWN_TILE.len()
        && version.bytes().zip(OWN_TILE.bytes()).all(|(b, form)| {
            if form == b'-' {
                b == b'-'
            } else {
                b.is_ascii_hexdigit()
            }
        })
        && version.as_bytes()[14] == b'8'
}

/// An app of a PC by all it is known by. Which of the names a list has depends on the PC and on the
/// screen: the library's own id, the UUID of `/applist`, or the number alone.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct PcApp {
    pub host: String,
    pub install_id: String,
    pub app_uuid: String,
    pub app_id: u32,
    pub title: String,
}

impl From<super::Favourite> for PcApp {
    fn from(game: super::Favourite) -> Self {
        Self {
            host: game.host,
            install_id: game.install_id,
            app_id: game.app_id,
            title: game.title,
            ..Self::default()
        }
    }
}

/// How surely two entries are one app, the surest last.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Same {
    /// The PC gave the app a new number and one side has no lasting name for it: Sunshine numbers an
    /// app by its name and picture, so a new cover there makes a new number.
    Title,
    Number,
    Name,
}

impl PcApp {
    fn names(&self) -> impl Iterator<Item = &str> {
        [self.install_id.as_str(), self.app_uuid.as_str()]
            .into_iter()
            .filter(|name| !name.is_empty())
    }

    /// Whether anything but its title tells the app from the PC's others: a choice is kept by that.
    pub fn is_known(&self) -> bool {
        !self.host.is_empty() && (self.app_id != 0 || self.names().next().is_some())
    }

    pub fn same(&self, other: &PcApp) -> Option<Same> {
        if self.host.is_empty() || self.host != other.host {
            return None;
        }
        // A list may hand on the library's id as the UUID, so any name both have counts.
        if self
            .names()
            .any(|a| other.names().any(|b| a.eq_ignore_ascii_case(b)))
        {
            return Some(Same::Name);
        }
        if self.app_id != 0 && self.app_id == other.app_id {
            return Some(Same::Number);
        }
        let nameless = self.names().next().is_none() || other.names().next().is_none();
        let title = self.title.trim();
        (nameless && !title.is_empty() && title.to_lowercase() == other.title.trim().to_lowercase())
            .then_some(Same::Title)
    }
}

/// What somebody chose for an app.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Chosen {
    #[serde(flatten)]
    pub app: PcApp,
    /// The picture's name; none for Nightjar's own tile.
    #[serde(default)]
    pub picture: Option<String>,
}

impl Chosen {
    /// The artwork version the app's cover has from the choice on ([`is_chosen`]).
    pub fn version(&self) -> &str {
        self.picture.as_deref().unwrap_or(OWN_TILE)
    }
}

/// What `list` has for `app`: of several that may be it, the surest. None leaves the picture to the
/// PC and the lookup.
pub fn chosen<'a>(list: &'a [Chosen], app: &PcApp) -> Option<&'a Chosen> {
    list.iter()
        .filter_map(|entry| Some((entry.app.same(app)?, entry)))
        .max_by_key(|(same, _)| *same)
        .map(|(_, entry)| entry)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_choice_has_a_name_no_pc_gives_a_cover() {
        assert!(is_chosen(OWN_TILE));
        assert!(is_chosen("3f0c5a52-9a1e-8c4d-a1b2-0123456789ab"));
        for other in [
            "",
            "1.4",
            // What a PC's library calls a cover, and Java's UUID of a name.
            "3f0c5a529a1e8c4da1b20123456789ab0123",
            "3f0c5a52-9a1e-3c4d-a1b2-0123456789ab",
            "../pictures.json/8000-8000-0000000000",
        ] {
            assert!(!is_chosen(other), "{other}");
        }
    }

    #[test]
    fn the_surest_choice_is_the_apps() {
        let entry = |install_id: &str, app_id, title: &str, picture: Option<&str>| Chosen {
            app: PcApp {
                host: "pc".into(),
                install_id: install_id.into(),
                app_uuid: String::new(),
                app_id,
                title: title.into(),
            },
            picture: picture.map(str::to_owned),
        };
        let list = [
            entry("u-81", 81, "Prey (2006)", None),
            entry("", 80, "Prey", Some("a")),
        ];
        let app = |host: &str, app_uuid: &str, app_id| PcApp {
            host: host.into(),
            app_uuid: app_uuid.into(),
            app_id,
            title: "Prey".into(),
            ..PcApp::default()
        };
        let of = |app: PcApp| chosen(&list, &app).map(Chosen::version);
        assert_eq!(of(app("pc", "U-81", 80)), Some(OWN_TILE), "its lasting id");
        assert_eq!(of(app("pc", "", 80)), Some("a"), "its number");
        assert_eq!(of(app("pc", "", 7)), Some("a"), "its title, renumbered");
        assert_eq!(of(app("other", "", 80)), None);
        assert!(!PcApp::default().is_known());
        assert!(
            !app("pc", "", 0).is_known(),
            "a title alone may be two apps"
        );
        assert!(app("pc", "", 80).is_known());
    }
}
