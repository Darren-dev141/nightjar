//! Which of a foldable's two screens a stream plays on, and when to tell the PC, so that its
//! virtual display takes that screen's size (`rubylight_protocol::screen_change`, 0x555E).
//!
//! A fold comes as a burst: on a Galaxy Z Fold the display passes through sizes that belong to
//! neither screen before it settles. [`screens`] names the two screens before the launch, and
//! [`Follow`] turns what the display reports into the few things to do, always in this order:
//! wait until the screen is certain, ask for the picture, wait until a frame of it was shown,
//! tell the PC. A newer change takes an unanswered request back first. The PC refusing or
//! staying silent leaves the stream as it is: scaled, and running.
//!
//! The Android app feeds it from its display callbacks. Desktop, iOS and webOS do not use it.

pub use rubylight_protocol::screen_change::{Panel, Reason};

use rubylight_protocol::screen_change::fits;

/// The display must have looked the same for this long before a screen counts as in use.
pub const QUIET_MS: u64 = 500;
/// A size of neither screen that stays this long is no fold: the picture follows it as in any
/// other stream, and the PC hears nothing.
pub const ASTRAY_MS: u64 = 2_000;
/// How long the picture may take to show the new screen's shape.
pub const PICTURE_MS: u64 = 3_000;
/// How long the PC may take to answer. After that it is not asked again on this connection, so
/// it is as long as a slow PC can need. Nothing waits meanwhile: the picture runs, scaled.
pub const ANSWER_MS: u64 = rubylight_protocol::screen_change::ANSWER_WITHIN_MS as u64;

/// Two sizes have one shape when their aspect ratios are this close.
const SHAPE_TOLERANCE: f64 = 0.01;
/// How far a scaled picture's short side may be from the screen's exact shape, in pixels.
const ROUNDING: f64 = 2.0;

/// The two screens' own sizes in the stream's orientation, as the launch names them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Screens {
    /// The one in use at the launch ([`Panel::A`]).
    pub first: (u16, u16),
    /// The other one ([`Panel::B`]), rounded down to even sides.
    pub other: (u16, u16),
}

impl Screens {
    fn size(&self, panel: Panel) -> (u16, u16) {
        match panel {
            Panel::A => self.first,
            Panel::B => self.other,
        }
    }
}

/// The display as Android reports it at one moment, in pixels and either way round.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Sample {
    /// The display's real bounds.
    pub bounds: (u32, u32),
    /// The size of its active mode.
    pub mode: (u32, u32),
    /// The stream is in front and fills the device's own screen: no split screen, desktop window
    /// or picture-in-picture, no other display, and nothing drawn over it while a game starts.
    pub in_front: bool,
}

/// Something for the app to do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    /// Take the unanswered request back.
    Cancel { sequence: u32 },
    /// The screen is certain: ask for its picture now, as the stream always does.
    Picture,
    /// The picture is there: tell the PC which screen it is, with the size shown.
    Select {
        sequence: u32,
        panel: Panel,
        width: u16,
        height: u16,
    },
    /// Say, once in this stream, that the PC's display did not follow.
    Notice,
}

/// The bounds and mode of a screen, as far as they are known.
type Seen = (Option<(u32, u32)>, Option<(u32, u32)>);

/// Longer side first, none for an empty size.
fn flat((width, height): (u32, u32)) -> Option<(u32, u32)> {
    (width > 0 && height > 0).then_some((width.max(height), width.min(height)))
}

fn same_shape(a: (u32, u32), b: (u32, u32)) -> bool {
    let ratio = |(long, short): (u32, u32)| f64::from(long) / f64::from(short);
    (ratio(a) - ratio(b)).abs() <= ratio(b) * SHAPE_TOLERANCE
}

/// The one screen the display's bounds and mode both have the shape of, none for any other
/// display.
fn on_screen(sizes: &[(u32, u32)], bounds: (u32, u32), mode: (u32, u32)) -> Option<usize> {
    let (bounds, mode) = (flat(bounds)?, flat(mode)?);
    let mut found = sizes
        .iter()
        .enumerate()
        .filter(|(_, size)| same_shape(bounds, **size) && same_shape(mode, **size));
    let (index, _) = found.next()?;
    found.next().is_none().then_some(index)
}

/// A foldable's two screens, from the sizes of every mode of its built-in displays: the largest
/// size of each shape. None unless there are exactly two shapes, the display is on one of them
/// for certain, and the PC takes them as a pair.
pub fn screens(
    modes: &[(u32, u32)],
    bounds: (u32, u32),
    mode: (u32, u32),
    landscape: bool,
) -> Option<Screens> {
    let area = |(long, short): (u32, u32)| u64::from(long) * u64::from(short);
    let mut sizes: Vec<(u32, u32)> = Vec::new();
    for size in modes.iter().filter_map(|&size| flat(size)) {
        match sizes.iter_mut().find(|known| same_shape(size, **known)) {
            Some(known) if area(size) > area(*known) => *known = size,
            Some(_) => {}
            None => sizes.push(size),
        }
    }
    let &[one, two] = sizes.as_slice() else {
        return None;
    };
    let (first, other) = match on_screen(&sizes, bounds, mode)? {
        0 => (one, two),
        _ => (two, one),
    };
    let turned = |(long, short): (u32, u32)| {
        let (long, short) = (u16::try_from(long).ok()?, u16::try_from(short).ok()?);
        Some(if landscape {
            (long, short)
        } else {
            (short, long)
        })
    };
    // The launch size stays the screen's own. An odd one makes no pair.
    let (first, (width, height)) = (turned(first)?, turned(other)?);
    let other = (width & !1, height & !1);
    fits(first, other).then_some(Screens { first, other })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Phase {
    /// Nothing is under way.
    Idle,
    /// The display changed. `since` is its last change, `astray` when it left both screens.
    Settling { since: u64, astray: Option<u64> },
    /// It stayed at a size of neither screen; waiting for the next one.
    Astray,
    /// The picture was asked for; no frame of it was shown yet.
    Picture { until: u64 },
    /// The PC was told and has not answered.
    Asked { sequence: u32, until: u64 },
}

/// One connection's screen changes. Times are milliseconds of any clock that never goes back.
#[derive(Clone, Debug)]
pub struct Follow {
    screens: Screens,
    /// The screen the stream last settled on in full screen.
    on: Panel,
    /// The screen whose size the PC's display has, none after a request whose end is not known.
    pc: Option<Panel>,
    /// The PC has yet to hear about `on`.
    owed: bool,
    phase: Phase,
    /// The bounds and mode last seen, none while the stream is not in front.
    seen: Option<Seen>,
    /// The last sequence number used.
    sequence: u32,
    told: bool,
    stopped: bool,
}

impl Follow {
    /// A stream that started on `screens.first`, which the PC's display has the size of.
    pub fn new(screens: Screens) -> Self {
        Self {
            screens,
            on: Panel::A,
            pc: Some(Panel::A),
            owed: false,
            phase: Phase::Idle,
            seen: None,
            sequence: 0,
            told: false,
            stopped: false,
        }
    }

    /// The display as it is now: after every callback about it, and when [`Follow::wait_ms`]
    /// has passed.
    pub fn sample(&mut self, now: u64, sample: Sample) -> Vec<Action> {
        let mut out = Vec::new();
        if self.stopped {
            return out;
        }
        if !sample.in_front {
            self.withdraw(&mut out);
            self.phase = Phase::Idle;
            self.seen = None;
            return out;
        }
        let panel = self.panel(sample);
        // Turning the device changes neither.
        let geometry = (flat(sample.bounds), flat(sample.mode));
        if self.seen.replace(geometry) != Some(geometry) {
            self.moved(now, panel, &mut out);
        }
        self.pass(now, panel, &mut out);
        out
    }

    /// A frame of this size was really shown. Takes the display's state too: a screen that
    /// changed meanwhile must not be reported.
    pub fn shown(&mut self, now: u64, sample: Sample, width: i32, height: i32) -> Vec<Action> {
        let mut out = self.sample(now, sample);
        let (Ok(width), Ok(height)) = (u16::try_from(width), u16::try_from(height)) else {
            return out;
        };
        if matches!(self.phase, Phase::Picture { .. })
            && has_shape((width, height), self.screens.size(self.on))
        {
            self.sequence += 1;
            self.phase = Phase::Asked {
                sequence: self.sequence,
                until: now + ANSWER_MS,
            };
            out.push(Action::Select {
                sequence: self.sequence,
                panel: self.on,
                width,
                height,
            });
        }
        out
    }

    /// The PC's answer, with the screen whose size its display has. One to a request that was
    /// taken back or given up says nothing certain any more and is ignored.
    pub fn result(&mut self, sequence: u32, reason: Reason, display: Option<Panel>) -> Vec<Action> {
        let mut out = Vec::new();
        if !matches!(self.phase, Phase::Asked { sequence: asked, .. } if asked == sequence) {
            return out;
        }
        self.phase = Phase::Idle;
        self.owed = false;
        self.pc = display;
        if reason != Reason::Applied || display != Some(self.on) {
            // A PC that lost track of its own display is left alone.
            self.stopped = reason == Reason::RollbackUnverified;
            self.tell(&mut out);
        }
        out
    }

    /// An action's message could not be sent: nothing more is asked on this connection.
    pub fn not_sent(&mut self) -> Vec<Action> {
        let mut out = Vec::new();
        if !self.stopped {
            self.stop();
            self.tell(&mut out);
        }
        out
    }

    /// How long the picture must still wait for a certain screen, 0 when it need not. Requests
    /// that follow the screen are held back this long, so that a fold asks for one size.
    pub fn held_ms(&self, now: u64) -> u64 {
        match self.phase {
            Phase::Settling { .. } => self.wait_ms(now).unwrap_or(0).max(1),
            _ => 0,
        }
    }

    /// When to call [`Follow::sample`] again without a callback, none when there is no need.
    pub fn wait_ms(&self, now: u64) -> Option<u64> {
        let at = match self.phase {
            Phase::Idle | Phase::Astray => return None,
            Phase::Settling {
                astray: Some(astray),
                ..
            } => astray + ASTRAY_MS,
            Phase::Settling { since, .. } => since + QUIET_MS,
            Phase::Picture { until } | Phase::Asked { until, .. } => until,
        };
        Some(at.saturating_sub(now))
    }

    fn panel(&self, sample: Sample) -> Option<Panel> {
        let panels = [Panel::A, Panel::B];
        let sizes: [(u32, u32); 2] = panels.map(|panel| {
            let (width, height) = self.screens.size(panel);
            (width.max(height).into(), width.min(height).into())
        });
        on_screen(&sizes, sample.bounds, sample.mode).map(|index| panels[index])
    }

    /// The display's size changed, or the stream came to the front.
    fn moved(&mut self, now: u64, panel: Option<Panel>, out: &mut Vec<Action>) {
        let same = panel == Some(self.on);
        let astray = match self.phase {
            // Another mode of the screen in use is no fold.
            Phase::Picture { .. } | Phase::Asked { .. } if same => return,
            Phase::Idle if same && !self.owed => return,
            Phase::Astray if panel.is_none() => return,
            Phase::Settling { astray, .. } => astray,
            _ => None,
        };
        self.withdraw(out);
        self.phase = Phase::Settling {
            since: now,
            astray: panel.is_none().then(|| astray.unwrap_or(now)),
        };
    }

    /// What is due by now.
    fn pass(&mut self, now: u64, panel: Option<Panel>, out: &mut Vec<Action>) {
        if self.wait_ms(now) != Some(0) {
            return;
        }
        match (self.phase, panel) {
            (Phase::Settling { .. }, None) => self.phase = Phase::Astray,
            (Phase::Settling { .. }, Some(panel)) => {
                let changed = panel != self.on;
                if changed {
                    self.on = panel;
                    self.owed = self.pc != Some(panel);
                }
                if changed || self.owed {
                    out.push(Action::Picture);
                }
                self.phase = if self.owed {
                    Phase::Picture {
                        until: now + PICTURE_MS,
                    }
                } else {
                    Phase::Idle
                };
            }
            (Phase::Picture { .. }, _) => {
                self.phase = Phase::Idle;
                self.owed = false;
                self.tell(out);
            }
            (Phase::Asked { .. }, _) => {
                self.withdraw(out);
                self.stop();
                self.tell(out);
            }
            (Phase::Idle | Phase::Astray, _) => {}
        }
    }

    /// Takes an unanswered request back. The PC may have followed it already, so what its
    /// display has is unknown until it answers the next one.
    fn withdraw(&mut self, out: &mut Vec<Action>) {
        if let Phase::Asked { .. } = self.phase {
            self.sequence += 1;
            self.pc = None;
            self.owed = true;
            out.push(Action::Cancel {
                sequence: self.sequence,
            });
        }
    }

    fn stop(&mut self) {
        self.stopped = true;
        self.owed = false;
        self.pc = None;
        self.phase = Phase::Idle;
    }

    fn tell(&mut self, out: &mut Vec<Action>) {
        if !self.told {
            self.told = true;
            out.push(Action::Notice);
        }
    }
}

/// Whether a picture is a screen's own, at its full size or scaled down with it.
fn has_shape((width, height): (u16, u16), screen: (u16, u16)) -> bool {
    if width == 0 || height == 0 || (width >= height) != (screen.0 >= screen.1) {
        return false;
    }
    let long_first = |(a, b): (u16, u16)| (f64::from(a.max(b)), f64::from(a.min(b)));
    let ((long, short), (screen_long, screen_short)) =
        (long_first((width, height)), long_first(screen));
    (long * screen_short / screen_long - short).abs() <= ROUNDING
}

#[cfg(test)]
mod tests;
