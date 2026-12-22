//! iPhone and iPad: a stream on a connected monitor or TV, with the device as its touchpad. What
//! needs no UIKit: when a monitor counts as connected, where the picture goes, what the PC is asked
//! for, and what the device's own screen does meanwhile. Android's part is `GameVideoOutput`.

use crate::touch_modes::TouchMode;

/// A monitor or TV that iOS offers for full-screen content of our own.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Monitor {
    /// Differs each time iOS offers a scene, so a monitor taken off and put back is a new one.
    pub id: u64,
    pub width: u32,
    pub height: u32,
    pub refresh_hz: f32,
}

impl Monitor {
    fn usable(&self) -> bool {
        self.width >= 320 && self.height >= 240
    }
}

/// How long a new or changed monitor has to stay the same: an adapter reports several sizes, and
/// sometimes none, while it and the monitor agree on one.
pub const SETTLE_MS: u64 = 500;

/// What became of the monitor.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Change {
    /// The picture goes to this monitor, or follows its new size or rate.
    Show(Monitor),
    /// The picture returns to the device.
    Leave,
}

/// Follows what iOS offers, once a pass.
#[derive(Clone, Copy, Debug, Default)]
pub struct Follow {
    shown: Option<Monitor>,
    /// The monitor that waits to be shown, and since when it has stayed the same.
    waiting: Option<(Monitor, u64)>,
}

impl Follow {
    pub fn shown(&self) -> Option<Monitor> {
        self.shown
    }

    /// `offered`: the monitor there is now, None without one or with the setting off. `settled`: the
    /// stream starts with it, so it was there before and need not wait.
    pub fn step(&mut self, now_ms: u64, offered: Option<Monitor>, settled: bool) -> Option<Change> {
        let Some(monitor) = offered.filter(Monitor::usable) else {
            self.waiting = None;
            return self.shown.take().map(|_| Change::Leave);
        };
        if self.shown == Some(monitor) {
            self.waiting = None;
            return None;
        }
        // Another scene than the one shown: that one is gone, whatever takes its place.
        if self.shown.is_some_and(|shown| shown.id != monitor.id) {
            self.shown = None;
            self.waiting = Some((monitor, now_ms));
            return Some(Change::Leave);
        }
        let since = match self.waiting {
            Some((same, since)) if same == monitor => since,
            _ => now_ms,
        };
        if settled || now_ms.saturating_sub(since) >= SETTLE_MS {
            self.waiting = None;
            self.shown = Some(monitor);
            return Some(Change::Show(monitor));
        }
        self.waiting = Some((monitor, since));
        None
    }

    /// The monitor could not take the picture: it is offered anew after [`SETTLE_MS`].
    pub fn refused(&mut self) {
        self.shown = None;
        self.waiting = None;
    }
}

/// How long the monitor's scene may stay in the background, with the app in front, before the picture
/// returns to the device.
pub const BURIED_AFTER_MS: u64 = 2_000;

/// Notices a scene that iOS offers but does not show, for instance with another app's window on the
/// monitor: the picture would play where nobody sees it.
#[derive(Clone, Copy, Debug, Default)]
pub struct Buried {
    background_since: Option<u64>,
    scene: Option<u64>,
}

impl Buried {
    /// Once a pass: whether scene `id` can take the picture. `attached`: it holds our window. A scene
    /// without one may well be in the background, so only one that stayed there with it counts as
    /// buried, until iOS brings it to the front or offers another.
    pub fn free(&mut self, now_ms: u64, id: u64, foreground: bool, attached: bool) -> bool {
        if foreground {
            *self = Self::default();
            return true;
        }
        if self.scene == Some(id) {
            return false;
        }
        self.scene = None;
        if !attached {
            self.background_since = None;
            return true;
        }
        let since = *self.background_since.get_or_insert(now_ms);
        if now_ms.saturating_sub(since) < BURIED_AFTER_MS {
            return true;
        }
        self.background_since = None;
        self.scene = Some(id);
        false
    }
}

/// Whether the scene iOS offers takes the picture. With Stage Manager on a connected display the
/// app's own window can stand on that monitor: the stream then fills that window, as on the device.
pub fn takes_picture(setting: bool, has_video: bool, app_window_on_it: bool) -> bool {
    setting && has_video && !app_window_on_it
}

/// A stream's size and rate (thousandths of a frame a second).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Mode {
    pub width: u32,
    pub height: u32,
    pub fps_millihz: u32,
}

/// What the PC is asked for once the picture moved.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ask {
    /// The running stream fits, or is shown scaled.
    Keep,
    /// The PC changes the running stream.
    InPlace,
    /// The PC cannot: the stream connects again to the same game, once.
    Reconnect,
    /// As Reconnect, but the stream is too young for it: asked again on the next pass.
    Later,
}

/// No reconnect for a monitor earlier than this after the stream's start: an adapter that comes and
/// goes would otherwise keep the stream connecting.
pub const RECONNECT_AFTER_MS: u64 = 10_000;

/// `wanted`: what the settings ask for with the screen the picture is on now (a fixed size or rate
/// is the same on every screen). A rate alone is not worth a break of a few seconds.
pub fn ask(
    running: Mode,
    wanted: Mode,
    in_place: bool,
    can_reconnect: bool,
    stream_ms: u64,
) -> Ask {
    if running == wanted {
        Ask::Keep
    } else if in_place {
        Ask::InPlace
    } else if !can_reconnect || (running.width, running.height) == (wanted.width, wanted.height) {
        Ask::Keep
    } else if stream_ms < RECONNECT_AFTER_MS {
        Ask::Later
    } else {
        Ask::Reconnect
    }
}

/// The finger mode while the picture is on a monitor. The finger does not see what it touches, so
/// only the relative modes are left; Off stays off.
pub fn touch_mode(chosen: TouchMode) -> TouchMode {
    match chosen {
        TouchMode::Off | TouchMode::Touchpad => chosen,
        TouchMode::Trackpad
        | TouchMode::Direct
        | TouchMode::LocalCursor
        | TouchMode::MultiTouch => TouchMode::Trackpad,
    }
}

/// How much brighter than white the picture may go on the monitor. iOS reports no headroom of now
/// (1.0) until something bright is shown there, so the most it can do counts until then.
pub fn headroom(now: f32, most: f32) -> f32 {
    let usable = |v: f32| v.is_finite() && v > 1.05;
    if usable(now) {
        now
    } else if usable(most) {
        most
    } else {
        1.0
    }
}

/// Whether the headroom moved so far that the picture is drawn for a new one: a monitor dimming
/// passes through many small steps.
pub fn headroom_moved(drawn: f32, now: f32) -> bool {
    drawn <= 0.0 || !(0.8..1.25).contains(&(now / drawn))
}

/// The most pictures that wait for the monitor: the one it shows next and one behind it.
pub const WAITING_PICTURES: u32 = 2;

/// How often the device's own screen is drawn while pictures arrive and nothing on it asked for it.
pub const DEVICE_REDRAW_MS: u64 = 250;

/// What one pass draws.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Pass {
    pub monitor: bool,
    pub device: bool,
    /// The picture was not taken: it is tried again shortly.
    pub refused: bool,
    /// The monitor still owes a redraw that had no new picture.
    pub again: bool,
}

/// `picture`: a new picture is due. `redraw`: something asked for a redraw. `waiting`: pictures the
/// monitor has not shown yet. `device_ms`: since the device's screen was drawn, None before.
pub fn pass(picture: bool, redraw: bool, waiting: u32, device_ms: Option<u64>) -> Pass {
    let room = waiting < WAITING_PICTURES;
    Pass {
        monitor: room,
        device: redraw || device_ms.is_none_or(|ms| ms >= DEVICE_REDRAW_MS),
        refused: picture && !room,
        again: !picture && !room,
    }
}

/// How long the monitor may leave a picture unshown before it counts as asleep.
pub const ASLEEP_AFTER_MS: u64 = 500;

/// How often a monitor that sleeps is offered a picture.
pub const WAKE_EVERY_MS: u64 = 2_000;

/// The most layers with pictures the system keeps, the one in use among them. A picture of a 4K HDR
/// monitor takes 66 MB, so a monitor that sleeps for an hour must not collect them.
pub const MOST_LAYERS: u32 = 3;

/// A try that failed after this long waited for the monitor, and the next one would again.
const BLOCKED_MS: u64 = 100;

/// What [`Sleep::look`] asks for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Look {
    /// Nothing changed.
    Same,
    /// The monitor owes answers that may never come: its layer is made anew, which takes a picture at
    /// once, and gets the newest one.
    Renew,
    /// It shows pictures again: the newest one goes there.
    Woke,
}

/// Notices a monitor that is there but shows nothing: switched off at its button, or an AirPlay
/// receiver that hangs. Its few pictures are all taken then, and asking for one more holds up the main
/// thread for up to a second. So it gets one picture every [`WAKE_EVERY_MS`] until it shows one, and the
/// device goes on meanwhile.
#[derive(Clone, Copy, Debug, Default)]
pub struct Sleep {
    /// The pictures it had not shown at the last look, with those that went since.
    waiting: u32,
    /// Its last sign of life, or the last try to wake it.
    since_ms: u64,
    asleep: bool,
    /// The one picture for a monitor that sleeps has yet to go.
    tries: bool,
}

impl Sleep {
    /// Once a pass, before anything is drawn. `waiting`: pictures the monitor has not shown yet.
    pub fn look(&mut self, now_ms: u64, waiting: u32) -> Look {
        let before = std::mem::replace(&mut self.waiting, waiting);
        if waiting < before || (waiting == 0 && !self.asleep) {
            self.since_ms = now_ms;
            self.tries = false;
            return if std::mem::take(&mut self.asleep) {
                Look::Woke
            } else {
                Look::Same
            };
        }
        let patience_ms = if self.asleep {
            WAKE_EVERY_MS
        } else {
            ASLEEP_AFTER_MS
        };
        if now_ms.saturating_sub(self.since_ms) < patience_ms {
            return Look::Same;
        }
        *self = Self {
            waiting: 0,
            since_ms: now_ms,
            asleep: true,
            tries: true,
        };
        Look::Renew
    }

    /// The layer could not be made anew ([`MOST_LAYERS`]): the picture goes to the one there is, if
    /// that has room.
    pub fn kept(&mut self, waiting: u32) {
        self.waiting = waiting;
        self.tries = waiting < WAITING_PICTURES;
    }

    pub fn asleep(&self) -> bool {
        self.asleep
    }

    /// As [`pass`]. While the monitor sleeps no picture is refused and no redraw owed: the newest one
    /// goes there once it wakes.
    pub fn pass(&self, picture: bool, redraw: bool, waiting: u32, device_ms: Option<u64>) -> Pass {
        let awake = pass(picture, redraw, waiting, device_ms);
        if !self.asleep {
            return awake;
        }
        Pass {
            monitor: self.tries,
            refused: false,
            again: false,
            ..awake
        }
    }

    /// The monitor was given a picture at `now_ms`, which took `took_ms`, and took it or not. False
    /// when that picture is not worth another try now.
    pub fn gave(&mut self, now_ms: u64, took_ms: u64, taken: bool) -> bool {
        self.tries = false;
        if taken {
            self.waiting += 1;
        } else if took_ms >= BLOCKED_MS {
            self.asleep = true;
            self.since_ms = now_ms;
        }
        !self.asleep
    }
}

/// Where something on the monitor lies on the device's surface: `rect` (x, y, width, height) within
/// `area`, both the monitor's pixels, spread over `surface`. A Pencil and an absolute mouse use the
/// whole surface as a tablet for the whole monitor.
pub fn on_surface(
    rect: (f32, f32, f32, f32),
    area: (i32, i32),
    surface: (f32, f32),
) -> (f32, f32, f32, f32) {
    let (x, y) = (
        surface.0 / area.0.max(1) as f32,
        surface.1 / area.1.max(1) as f32,
    );
    (rect.0 * x, rect.1 * y, rect.2 * x, rect.3 * y)
}

#[cfg(test)]
mod tests {
    use super::*;

    const TV: Monitor = Monitor {
        id: 1,
        width: 3840,
        height: 2160,
        refresh_hz: 60.0,
    };
    const SMALL: Monitor = Monitor {
        width: 1920,
        height: 1080,
        ..TV
    };
    const BACK: Monitor = Monitor { id: 2, ..TV };
    const NONE: Monitor = Monitor {
        width: 0,
        height: 0,
        ..TV
    };

    #[test]
    fn a_monitor_counts_once_it_settled_and_its_loss_counts_at_once() {
        use Change::*;
        // (time, offered, what follows)
        let steps = [
            (0, None, None),
            (100, Some(NONE), None),
            (200, Some(SMALL), None),
            (600, Some(SMALL), None),
            // Another size: the wait starts over.
            (650, Some(TV), None),
            (1149, Some(TV), None),
            (1150, Some(TV), Some(Show(TV))),
            (1200, Some(TV), None),
            // The monitor's mode changes: the picture stays on it and follows later.
            (2000, Some(SMALL), None),
            (2500, Some(SMALL), Some(Show(SMALL))),
            (3000, None, Some(Leave)),
            (3001, None, None),
            (3100, Some(BACK), None),
            (3600, Some(BACK), Some(Show(BACK))),
            // Taken off and put back between two passes.
            (4000, Some(TV), Some(Leave)),
            (4499, Some(TV), None),
            (4500, Some(TV), Some(Show(TV))),
        ];
        let mut follow = Follow::default();
        for (now, offered, expected) in steps {
            assert_eq!(follow.step(now, offered, false), expected, "at {now}");
        }
    }

    #[test]
    fn a_glitch_during_a_mode_change_does_not_show_a_size_that_is_gone() {
        let mut follow = Follow::default();
        assert_eq!(follow.step(0, Some(TV), true), Some(Change::Show(TV)));
        assert_eq!(follow.step(10, Some(SMALL), false), None);
        assert_eq!(follow.step(400, Some(TV), false), None);
        assert_eq!(follow.step(600, Some(SMALL), false), None);
        assert_eq!(follow.step(1099, Some(SMALL), false), None);
        assert_eq!(follow.shown(), Some(TV));
    }

    #[test]
    fn a_monitor_that_was_there_before_the_stream_is_shown_at_once_unless_unusable() {
        assert_eq!(
            Follow::default().step(0, Some(TV), true),
            Some(Change::Show(TV))
        );
        assert_eq!(Follow::default().step(0, Some(NONE), true), None);
        assert_eq!(Follow::default().step(0, None, true), None);
    }

    #[test]
    fn a_refused_monitor_is_tried_again_after_the_wait() {
        let mut follow = Follow::default();
        assert!(follow.step(0, Some(TV), true).is_some());
        follow.refused();
        assert_eq!(follow.step(16, Some(TV), false), None);
        assert_eq!(follow.step(515, Some(TV), false), None);
        assert_eq!(follow.step(516, Some(TV), false), Some(Change::Show(TV)));
    }

    #[test]
    fn a_scene_that_stays_in_the_background_with_our_window_gives_the_picture_back() {
        let mut buried = Buried::default();
        // (time, scene, foreground, attached, free)
        for (now, id, foreground, attached, free) in [
            // Without our window the background says nothing.
            (0, 1, false, false, true),
            (5_000, 1, false, false, true),
            (5_100, 1, false, true, true),
            (7_099, 1, false, true, true),
            (7_100, 1, false, true, false),
            // Our window is gone, and the scene is not tried again by itself.
            (7_116, 1, false, false, false),
            (20_000, 1, false, false, false),
            // Another scene, or this one in front.
            (20_016, 2, false, false, true),
            (20_032, 2, true, true, true),
            // Short trips to the background change nothing.
            (21_000, 2, false, true, true),
            (22_000, 2, true, true, true),
            (22_500, 2, false, true, true),
            (24_499, 2, false, true, true),
            (24_500, 2, false, true, false),
            (24_600, 2, true, false, true),
        ] {
            assert_eq!(buried.free(now, id, foreground, attached), free, "at {now}");
        }
    }

    #[test]
    fn the_scene_takes_the_picture_only_when_wanted_and_free() {
        for (setting, video, own_window, takes) in [
            (true, true, false, true),
            (false, true, false, false),
            (true, false, false, false),
            (true, true, true, false),
        ] {
            assert_eq!(takes_picture(setting, video, own_window), takes);
        }
    }

    #[test]
    fn the_pc_is_asked_in_place_or_once_by_a_reconnect() {
        let mode = |width, height, fps_millihz| Mode {
            width,
            height,
            fps_millihz,
        };
        let ipad = mode(2752, 2064, 120_000);
        let tv = mode(3840, 2160, 60_000);
        let slow_ipad = mode(2752, 2064, 60_000);
        // (running, wanted, in place, can reconnect, stream's age, answer)
        for (running, wanted, in_place, can, ms, expected) in [
            (tv, tv, true, true, 60_000, Ask::Keep),
            (tv, tv, false, true, 60_000, Ask::Keep),
            (ipad, tv, true, true, 0, Ask::InPlace),
            (ipad, slow_ipad, true, true, 0, Ask::InPlace),
            (ipad, tv, false, true, 60_000, Ask::Reconnect),
            (ipad, tv, false, true, 9_999, Ask::Later),
            (ipad, tv, false, true, 10_000, Ask::Reconnect),
            (ipad, tv, false, false, 60_000, Ask::Keep),
            // The rate alone.
            (ipad, slow_ipad, false, true, 60_000, Ask::Keep),
        ] {
            assert_eq!(
                ask(running, wanted, in_place, can, ms),
                expected,
                "{running:?} to {wanted:?}"
            );
        }
    }

    #[test]
    fn fingers_that_do_not_see_the_picture_move_the_pointer() {
        for mode in TouchMode::ALL {
            let used = touch_mode(mode);
            assert!(matches!(
                used,
                TouchMode::Trackpad | TouchMode::Touchpad | TouchMode::Off
            ));
            assert_eq!(used == TouchMode::Off, mode == TouchMode::Off);
            assert_eq!(touch_mode(used), used);
        }
        assert_eq!(touch_mode(TouchMode::Touchpad), TouchMode::Touchpad);
    }

    #[test]
    fn headroom_falls_back_to_what_the_monitor_can_do() {
        for (now, most, expected) in [
            (1.0, 4.0, 4.0),
            (2.5, 4.0, 2.5),
            (1.0, 1.0, 1.0),
            (0.0, 0.0, 1.0),
            (f32::NAN, f32::INFINITY, 1.0),
        ] {
            assert_eq!(headroom(now, most), expected);
        }
        assert!(headroom_moved(0.0, 1.0));
        assert!(!headroom_moved(4.0, 3.6));
        assert!(headroom_moved(4.0, 2.0));
        assert!(headroom_moved(1.0, 4.0));
        assert!(headroom_moved(f32::NAN, 1.0));
    }

    #[test]
    fn a_full_monitor_refuses_pictures_and_owes_redraws_while_the_device_goes_on() {
        // (picture, redraw, waiting, device drawn ago) -> (monitor, device, refused, again)
        for (picture, redraw, waiting, ago, expected) in [
            (true, false, 0, Some(10), (true, false, false, false)),
            (true, false, 1, Some(250), (true, true, false, false)),
            (true, true, 1, Some(10), (true, true, false, false)),
            (true, false, 0, None, (true, true, false, false)),
            (true, false, 2, Some(10), (false, false, true, false)),
            (true, true, 3, Some(10), (false, true, true, false)),
            (false, true, 2, Some(10), (false, true, false, true)),
            (false, true, 0, Some(10), (true, true, false, false)),
        ] {
            let got = pass(picture, redraw, waiting, ago);
            assert_eq!((got.monitor, got.device, got.refused, got.again), expected);
        }
    }

    /// A made-up monitor that takes three pictures, as a Metal layer does, and holds up whoever asks for
    /// a fourth for a second. It shows one each 16 ms while it is on, and answers then.
    struct Taken {
        pictures: u32,
        /// Even a new layer has none to give.
        blocks: bool,
        /// The replaced layers whose pictures the system keeps while the monitor is off.
        old: u32,
    }

    /// Streams 60 pictures a second to it for `until_ms`; `on` says when it is on. How long the main
    /// thread stood still in all, the longest time between two passes, the pictures shown, and the most
    /// layers there were at once.
    fn stream(until_ms: u64, blocks: bool, on: impl Fn(u64) -> bool) -> (u64, u64, Vec<u64>, u32) {
        let mut sleep = Sleep::default();
        let mut layer = Taken {
            pictures: 0,
            blocks,
            old: 0,
        };
        let (mut now, mut stood, mut longest, mut shown) = (0, 0, 0, Vec::new());
        let mut layers = 1;
        while now < until_ms {
            let begun = now;
            if on(now) && layer.pictures > 0 {
                layer.pictures -= 1;
                shown.push(now);
            }
            if on(now) {
                layer.old = 0;
            }
            if sleep.look(now, layer.pictures) == Look::Renew {
                if layer.old + 1 < MOST_LAYERS {
                    layer.old += u32::from(layer.pictures > 0);
                    layer.pictures = 0;
                } else {
                    sleep.kept(layer.pictures);
                }
            }
            layers = layers.max(layer.old + 1);
            if sleep.pass(true, false, layer.pictures, Some(0)).monitor {
                let taken = layer.pictures < 3 && (on(now) || !layer.blocks);
                let took = if taken { 0 } else { 1_000 };
                now += took;
                stood += took;
                layer.pictures += u32::from(taken);
                sleep.gave(now, took, taken);
            }
            now += 16;
            longest = longest.max(now - begun);
        }
        (stood, longest, shown, layers)
    }

    #[test]
    fn a_monitor_that_sleeps_does_not_hold_up_the_device() {
        // On, off from 5 to 65 s, on again.
        let on = |ms: u64| !(5_000..65_000).contains(&ms);
        let (stood, longest, shown, layers) = stream(70_000, false, on);
        assert_eq!((stood, longest), (0, 16));
        assert_eq!(layers, MOST_LAYERS, "pictures of a minute asleep pile up");
        let back = shown.iter().filter(|ms| **ms >= 65_000).count();
        assert!(back > 250, "{back} pictures once it is on again");
        // Even a new layer has nothing to give: one try in a while, not one a pass.
        let (stood, _, shown, _) = stream(70_000, true, on);
        assert!(stood <= 22_000, "stood still for {stood} ms of a minute");
        assert!(shown.iter().any(|ms| *ms > 65_000));
    }

    #[test]
    fn a_monitor_that_sleeps_gets_one_picture_now_and_then_and_the_newest_when_it_wakes() {
        let mut sleep = Sleep::default();
        assert_eq!(sleep.look(0, 0), Look::Same);
        assert!(sleep.gave(0, 0, true) && sleep.gave(16, 0, true));
        // Two wait: the next picture is refused and tried again, as ever.
        assert_eq!(sleep.look(499, 2), Look::Same);
        assert!(sleep.pass(true, false, 2, Some(0)).refused);
        assert_eq!(sleep.look(500, 2), Look::Renew);
        let pass = sleep.pass(false, true, 0, Some(0));
        assert_eq!((pass.monitor, pass.device), (true, true));
        assert!(!sleep.gave(500, 0, true), "nothing is owed to a sleeper");
        // One went: no other until the next try, none refused, no redraw again and again.
        for (now, picture) in [(516, true), (1_000, false), (2_499, true)] {
            assert_eq!(sleep.look(now, 1), Look::Same);
            let pass = sleep.pass(picture, false, 1, Some(0));
            assert_eq!(
                (pass.monitor, pass.refused, pass.again),
                (false, false, false)
            );
        }
        assert_eq!(sleep.look(2_500, 1), Look::Renew);
        sleep.gave(2_500, 0, true);
        // It shows that one, before the next look even.
        assert_eq!(sleep.look(2_516, 0), Look::Woke);
        assert!(sleep.pass(true, false, 0, Some(0)).monitor);
        assert_eq!(sleep.look(9_000, 0), Look::Same, "an idle stream");
        // A picture of another size is refused at once, and tried again.
        assert!(sleep.gave(9_000, 1, false));
        assert!(sleep.pass(true, false, 0, Some(0)).monitor);
    }

    #[test]
    fn the_devices_surface_stands_for_the_whole_monitor() {
        // A 4:3 picture on a 16:9 monitor.
        let on = on_surface((480.0, 0.0, 2880.0, 2160.0), (3840, 2160), (960.0, 1080.0));
        assert_eq!(on, (120.0, 0.0, 720.0, 1080.0));
        assert_eq!(
            on_surface((0.0, 0.0, 10.0, 10.0), (0, 0), (1.0, 1.0)),
            (0.0, 0.0, 10.0, 10.0)
        );
    }
}
