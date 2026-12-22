//! Three- and four-finger taps on a touch screen of Windows or Linux. Every touch goes to the PC at
//! once, as it always did; when the fingers of one of the player's taps lift, the PC is told that
//! they were taken back (`touch_event::CANCEL`) instead of lifted, so nothing under them is clicked.
//!
//! Windows 11 has gestures of its own with three and four fingers and by default gives an app none
//! of those touches (learn.microsoft.com, "Three-finger and four-finger touch interactions don't
//! work in Windows apps"). [`system_keeps_taps`] says so; the round Control Center button then
//! stands in for the tap.

use std::sync::atomic::{AtomicBool, Ordering};

use nightjar_policy::finger_taps::{Tap, TapActions};
use nightjar_policy::touch_modes::FingerTapAction;
use sdl3_sys::everything::*;

use super::touch::Touch;
use crate::config::Settings;

/// Whether touch screens here have the taps: iPhone and iPad have a touch engine of their own.
pub const OFFERED: bool = cfg!(any(target_os = "windows", target_os = "linux"));

/// A tap came through since Nightjar started, so the system does not keep them, whatever its
/// setting says.
static CAME_THROUGH: AtomicBool = AtomicBool::new(false);

/// What the taps do. The on-screen controller is only on iPhone and iPad.
pub fn actions(settings: &Settings) -> TapActions {
    let here = |action| match action {
        FingerTapAction::OnScreenControls => FingerTapAction::None,
        other => other,
    };
    TapActions {
        three: here(settings.three_finger_tap),
        four: here(settings.four_finger_tap),
    }
}

impl Touch {
    /// Looks at a finger's event on its way to the PC, in a window of `size` points. Returns the
    /// event as the PC should see it, and the tap it finished.
    pub(super) fn follow_taps(
        &mut self,
        event: &SDL_Event,
        size: (f32, f32),
        actions: TapActions,
    ) -> (SDL_Event, Option<Tap>) {
        let mut to_pc = *event;
        // SAFETY: the caller passes only `SDL_EVENT_FINGER_*`, whose member is `tfinger`.
        let finger = unsafe { event.tfinger };
        let id = (finger.touchID.0, finger.fingerID.0);
        let at = (finger.x * size.0, finger.y * size.1);
        // SDL's own time of the touch: a loop that was held up would make a slow tap look quick.
        let now_ms = finger.timestamp / 1_000_000;
        let canceled = finger.r#type == SDL_EVENT_FINGER_CANCELED;
        let mut tap = None;
        if finger.r#type == SDL_EVENT_FINGER_DOWN {
            self.taps.down(id, at, now_ms);
        } else if finger.r#type == SDL_EVENT_FINGER_MOTION {
            self.taps.moved(id, at);
        } else if canceled || finger.r#type == SDL_EVENT_FINGER_UP {
            let lift = self.taps.up(id, now_ms, canceled, actions);
            if lift.take_back {
                to_pc.r#type = SDL_EVENT_FINGER_CANCELED.0;
            }
            tap = lift.tap;
        }
        if tap.is_some() {
            CAME_THROUGH.store(true, Ordering::Relaxed);
        }
        (to_pc, tap)
    }
}

/// Whether this system keeps three- and four-finger touches for itself.
pub fn system_keeps_taps() -> bool {
    !CAME_THROUGH.load(Ordering::Relaxed) && kept()
}

/// Windows 11's first build; Windows 10 has no such gestures on a touch screen.
#[cfg(any(windows, test))]
const WINDOWS_11: u32 = 22_000;

/// Whether Windows of this `build` keeps the touches, with its "Three- and four-finger touch
/// gestures" as stored. Nothing stored is the default, on.
#[cfg(any(windows, test))]
fn windows_keeps(build: u32, stored: Option<u32>) -> bool {
    build >= WINDOWS_11 && stored != Some(0)
}

#[cfg(not(windows))]
fn kept() -> bool {
    false
}

#[cfg(windows)]
fn kept() -> bool {
    use windows::Win32::Foundation::ERROR_SUCCESS;
    use windows::Win32::System::Registry::{
        HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, RRF_RT_REG_DWORD, RRF_RT_REG_SZ, RegGetValueW,
    };
    use windows::core::w;

    let mut build = [0u16; 16];
    let mut size = std::mem::size_of_val(&build) as u32;
    // SAFETY: constant NUL-terminated wide strings; `build` has the `size` bytes it is said to have.
    let status = unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            w!(r"SOFTWARE\Microsoft\Windows NT\CurrentVersion"),
            w!("CurrentBuildNumber"),
            RRF_RT_REG_SZ,
            None,
            Some(build.as_mut_ptr().cast()),
            Some(&mut size),
        )
    };
    if status != ERROR_SUCCESS {
        return false;
    }
    let digits = build.iter().take_while(|&&c| c != 0).copied();
    let build = String::from_utf16_lossy(&digits.collect::<Vec<_>>())
        .parse()
        .unwrap_or(0);

    let mut on = 0u32;
    let mut size = std::mem::size_of::<u32>() as u32;
    // SAFETY: constant NUL-terminated wide strings; `on` and `size` are valid stack locals.
    let status = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            w!(r"Control Panel\Desktop"),
            w!("TouchGestureSetting"),
            RRF_RT_REG_DWORD,
            None,
            Some(std::ptr::from_mut(&mut on).cast()),
            Some(&mut size),
        )
    };
    windows_keeps(build, (status == ERROR_SUCCESS).then_some(on))
}

#[cfg(test)]
mod tests {
    use super::super::present::letterbox;
    use super::*;
    use nightjar_core::control::HostCapabilities;
    use nightjar_core::input::{InputQueue, packets::touch_event};

    const TAPS: TapActions = TapActions {
        three: FingerTapAction::PcKeyboard,
        four: FingerTapAction::ControlCenter,
    };
    const AREA: (i32, i32) = (1000, 500);

    fn finger(kind: SDL_EventType, id: u64, x: f32, at_ms: u64) -> SDL_Event {
        SDL_Event {
            tfinger: SDL_TouchFingerEvent {
                r#type: kind,
                timestamp: at_ms * 1_000_000,
                touchID: SDL_TouchID(1),
                fingerID: SDL_FingerID(id),
                x,
                y: 0.5,
                pressure: 0.5,
                ..Default::default()
            },
        }
    }

    /// What the PC gets for `events`, as the stream sends them, and the taps on the way. Without
    /// `taps` as they went before there were any.
    fn sent(events: &[SDL_Event], taps: Option<TapActions>) -> (Vec<Vec<u8>>, Vec<Tap>) {
        let mut touch = Touch::default();
        let mut q = InputQueue::new(&HostCapabilities {
            feature_flags: 1,
            ..Default::default()
        });
        // A new queue starts with the message that turns the controllers' rumble on.
        q.drain(std::time::Instant::now(), false, &mut Vec::new());
        let (mut packets, mut found) = (Vec::new(), Vec::new());
        for event in events {
            let to_pc = match taps {
                Some(actions) => {
                    let (to_pc, tap) = touch.follow_taps(event, (1000.0, 500.0), actions);
                    found.extend(tap);
                    to_pc
                }
                None => *event,
            };
            touch.handle(&to_pc, letterbox(AREA, AREA), AREA, 1.0, &mut q);
            // One at a time: the queue joins moves that wait together.
            let mut out = Vec::new();
            q.drain(std::time::Instant::now(), false, &mut out);
            packets.extend(out.into_iter().map(|p| p.data.to_vec()));
        }
        (packets, found)
    }

    fn hand(fingers: u64, down: u64, up: u64) -> Vec<SDL_Event> {
        let at = |i: u64| 0.2 + 0.07 * i as f32;
        let mut events: Vec<_> = (0..fingers)
            .map(|i| finger(SDL_EVENT_FINGER_DOWN, i, at(i), down + i))
            .collect();
        events.extend((0..fingers).map(|i| finger(SDL_EVENT_FINGER_UP, i, at(i), up + i)));
        events
    }

    #[test]
    fn the_pc_takes_a_tap_back_and_nothing_waits() {
        for (fingers, action) in [
            (3, FingerTapAction::PcKeyboard),
            (4, FingerTapAction::ControlCenter),
        ] {
            let events = hand(fingers, 1000, 1080);
            let (packets, taps) = sent(&events, Some(TAPS));
            assert_eq!(taps.len(), 1);
            assert_eq!(taps[0].action, action);
            assert_eq!(packets.len(), events.len(), "one packet an event, at once");
            let kinds: Vec<u8> = packets.iter().map(|p| p[8]).collect();
            let (down, up) = kinds.split_at(fingers as usize);
            assert!(down.iter().all(|&k| k == touch_event::DOWN));
            assert!(up.iter().all(|&k| k == touch_event::CANCEL), "{kinds:?}");
        }
    }

    #[test]
    fn every_other_touch_sends_the_packets_it_always_did() {
        let mut drag = vec![finger(SDL_EVENT_FINGER_DOWN, 0, 0.1, 0)];
        drag.extend((1..20).map(|i| {
            finger(
                SDL_EVENT_FINGER_MOTION,
                0,
                0.1 + 0.02 * i as f32,
                8 * i as u64,
            )
        }));
        drag.push(finger(SDL_EVENT_FINGER_UP, 0, 0.5, 170));

        let mut pinch = vec![
            finger(SDL_EVENT_FINGER_DOWN, 0, 0.4, 0),
            finger(SDL_EVENT_FINGER_DOWN, 1, 0.6, 5),
        ];
        for i in 1..6 {
            let by = 0.03 * i as f32;
            pinch.push(finger(SDL_EVENT_FINGER_MOTION, 0, 0.4 - by, 10 * i as u64));
            pinch.push(finger(SDL_EVENT_FINGER_MOTION, 1, 0.6 + by, 10 * i as u64));
        }
        pinch.push(finger(SDL_EVENT_FINGER_UP, 1, 0.75, 70));
        pinch.push(finger(SDL_EVENT_FINGER_UP, 0, 0.25, 75));

        let mut swipe = hand(3, 0, 200);
        for i in 0..3 {
            swipe.insert(3 + i, finger(SDL_EVENT_FINGER_MOTION, i as u64, 0.9, 50));
        }

        let mut canceled = hand(4, 0, 60);
        for event in &mut canceled[4..] {
            event.r#type = SDL_EVENT_FINGER_CANCELED.0;
        }

        let mut resting = vec![finger(SDL_EVENT_FINGER_DOWN, 50, 0.95, 0)];
        resting.extend(hand(3, 2000, 2060));
        resting.push(finger(SDL_EVENT_FINGER_UP, 50, 0.95, 3000));

        for (name, events) in [
            ("one finger", hand(1, 0, 60)),
            ("two fingers", hand(2, 0, 60)),
            ("five fingers", hand(5, 0, 60)),
            ("ten fingers", hand(10, 0, 60)),
            ("a slow tap with three", hand(3, 0, 900)),
            ("a slow tap with four", hand(4, 0, 900)),
            ("a drag", drag),
            ("a pinch", pinch),
            ("a swipe with three", swipe),
            ("a tap the system took away", canceled),
            ("a tap beside a resting finger", resting),
        ] {
            let (packets, taps) = sent(&events, Some(TAPS));
            assert!(taps.is_empty(), "{name}");
            assert_eq!(packets, sent(&events, None).0, "{name}");
            assert_eq!(packets.len(), events.len(), "{name}");
        }
        // And with both off, a quick tap too.
        for fingers in [3, 4] {
            let events = hand(fingers, 0, 60);
            let (packets, taps) = sent(&events, Some(TapActions::default()));
            assert!(taps.is_empty());
            assert_eq!(packets, sent(&events, None).0);
        }
    }

    #[test]
    fn losing_the_focus_in_the_middle_ends_it() {
        let mut touch = Touch::default();
        let mut q = InputQueue::new(&HostCapabilities {
            feature_flags: 1,
            ..Default::default()
        });
        let events = hand(4, 0, 60);
        let (down, up) = events.split_at(4);
        for event in down {
            let (to_pc, _) = touch.follow_taps(event, (1000.0, 500.0), TAPS);
            touch.handle(&to_pc, letterbox(AREA, AREA), AREA, 1.0, &mut q);
        }
        touch.release(&mut q);
        let mut out = Vec::new();
        q.drain(std::time::Instant::now(), false, &mut out);
        assert_eq!(out.last().unwrap().data[8], touch_event::CANCEL_ALL);
        out.clear();
        for event in up {
            let (to_pc, tap) = touch.follow_taps(event, (1000.0, 500.0), TAPS);
            assert!(tap.is_none());
            touch.handle(&to_pc, letterbox(AREA, AREA), AREA, 1.0, &mut q);
        }
        q.drain(std::time::Instant::now(), false, &mut out);
        assert!(out.is_empty(), "the PC let go of them already");
    }

    #[test]
    fn windows_11_keeps_the_touches_unless_told_not_to() {
        assert!(windows_keeps(22_631, None));
        assert!(windows_keeps(26_100, Some(1)));
        assert!(!windows_keeps(26_100, Some(0)));
        assert!(!windows_keeps(19_045, None), "Windows 10");
        assert!(!windows_keeps(0, None), "unknown");
    }

    #[test]
    fn the_on_screen_controller_is_not_a_choice_here() {
        let settings = Settings {
            three_finger_tap: FingerTapAction::OnScreenControls,
            four_finger_tap: FingerTapAction::Escape,
            ..Settings::default()
        };
        assert_eq!(
            actions(&settings),
            TapActions {
                three: FingerTapAction::None,
                four: FingerTapAction::Escape,
            }
        );
    }
}
