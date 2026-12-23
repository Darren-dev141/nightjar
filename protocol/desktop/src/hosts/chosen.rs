//! The pictures chosen on this device (`nightjar_core::console::pictures`), which show in place of
//! a PC's covers, and what an app would show without the one chosen for it.

use nightjar_core::console::pictures::ChosenPictures;

use super::covers::{PcCover, cover_from, cover_sized, pc_cover};
use super::*;

/// What `app` of PC `host` would show without the picture chosen for it.
pub(super) struct AutomaticArt {
    pub host: u64,
    pub app: i32,
    /// The version of the PC's cover it was asked for at.
    pub version: String,
    pub art: Art,
}

impl Hosts {
    /// Shows the pictures in `chosen` from here on. A cover whose choice is another one now, or none,
    /// is asked for anew.
    pub fn set_chosen(&mut self, chosen: Arc<Vec<Chosen>>) {
        for host in &mut self.list {
            let id = &host.record.unique_id;
            let now = |app| chosen_art(&chosen, id, &host.apps, host.library(), app);
            let left: Vec<i32> = host
                .art_versions
                .iter()
                .filter(|&(&app, shown)| is_chosen(shown) && now(app) != Some(shown.as_str()))
                .map(|(&app, _)| app)
                .collect();
            for app in left {
                Arc::make_mut(&mut host.art).remove(&app);
                Arc::make_mut(&mut host.art_versions).remove(&app);
                Arc::make_mut(&mut host.art_sized).remove(&app);
                Arc::make_mut(&mut host.art_retry).remove(&app);
            }
        }
        self.chosen = chosen;
        self.automatic = None;
    }

    /// Loads the picture chosen for `app`, which `version` names. It is a file of this device: neither
    /// the PC nor a lookup is asked, not even when it is gone.
    pub(super) fn request_chosen_art(&mut self, id: u64, app: i32, version: &str, store: &Store) {
        let Some(host) = self.get_mut(id) else {
            return;
        };
        let Some(version) = host.begin_art(app, version) else {
            return;
        };
        if version == OWN_TILE {
            Arc::make_mut(&mut host.art).insert(app, Art::Missing);
            return;
        }
        let file = ChosenPictures::open(store.dir()).path(&version);
        let scale = self.art_scale;
        self.load_art(move || {
            let (image, prepared, sized) = cover_from(std::fs::read(file).ok(), scale);
            Some(Event::Art {
                id,
                app,
                version,
                image,
                prepared,
                sized,
            })
        });
    }

    /// Loads what `app` would show without the picture chosen for it, for the dialog that offers both:
    /// the PC's cover at `version`, else the one looked up. One app at a time.
    pub fn request_automatic_art(&mut self, id: u64, app: i32, version: &str, store: &Store) {
        let asked = |a: &AutomaticArt| (a.host, a.app, a.version.as_str()) == (id, app, version);
        if self.automatic.as_ref().is_some_and(asked) {
            return;
        }
        let (Some(identity), Some(host)) = (self.identity.clone(), self.get(id)) else {
            return;
        };
        let fallback = self.cover_fallback(host, app);
        let record = (host.reach == Reach::Online).then(|| host.connect_record());
        let cache = store.art_path(&host.record.unique_id, app, version);
        let files = self.art_files.clone();
        let scale = self.art_scale;
        self.automatic = Some(AutomaticArt {
            host: id,
            app,
            version: version.to_owned(),
            art: Art::Loading,
        });
        self.load_art(move || {
            let image = match pc_cover(&identity, record.as_ref(), &cache, &files, app) {
                PcCover::Here(_, image) => image,
                PcCover::Away | PcCover::Failed => None,
            };
            match (image, fallback) {
                (None, Some(fallback)) => fallback.preview(id, app, scale),
                (image, _) => Some(Event::AutomaticArt {
                    id,
                    app,
                    image: image.map(|image| cover_sized(image, scale).0),
                }),
            }
        });
    }
}
