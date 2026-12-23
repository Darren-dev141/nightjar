//! The log's line about the surface the pictures are drawn into: how many pixels it really has,
//! and whether the picture lies on them one to one.

use super::*;

/// How long the sizes have to stay before they are said, so a window dragged by its edge gives one
/// line and a start that goes from window to fullscreen the size it ends with.
const SETTLED_US: u64 = 500_000;

/// The sizes the line is about, in pixels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Sizes {
    pub surface: (i32, i32),
    pub picture: (i32, i32),
    /// The place the picture takes on the surface.
    pub placed: (i32, i32),
}

/// Which sizes were said, and which wait to be.
#[derive(Clone, Copy, Debug, Default)]
pub(in crate::stream) struct SurfaceLine {
    said: Option<Sizes>,
    waiting: Option<(Sizes, u64)>,
}

impl SurfaceLine {
    /// Whether to say `sizes` now: once for the stream and once after each change.
    fn due(&mut self, sizes: Sizes, now_us: u64) -> bool {
        if self.said == Some(sizes) {
            self.waiting = None;
            return false;
        }
        let since_us = match self.waiting {
            Some((waiting, since_us)) if waiting == sizes => since_us,
            _ => now_us,
        };
        let settled = now_us.saturating_sub(since_us) >= SETTLED_US;
        self.waiting = (!settled).then_some((sizes, since_us));
        if settled {
            self.said = Some(sizes);
        }
        settled
    }

    /// Says the surface of `window`, null for a surface of its own (a monitor on an iPad).
    pub(super) fn note(&mut self, sizes: Sizes, window: *mut SDL_Window, now_us: u64) {
        if sizes.picture.0 <= 0 || sizes.picture.1 <= 0 || !self.due(sizes, now_us) {
            return;
        }
        let whose = if window.is_null() {
            "no window".to_owned()
        } else {
            let (mut w, mut h) = (0, 0);
            // SAFETY: the caller's live window, on the main thread.
            let (density, fullscreen, own_mode) = unsafe {
                SDL_GetWindowSize(window, &mut w, &mut h);
                (
                    SDL_GetWindowPixelDensity(window),
                    SDL_GetWindowFlags(window) & SDL_WINDOW_FULLSCREEN != 0,
                    !SDL_GetWindowFullscreenMode(window).is_null(),
                )
            };
            let kind = match (fullscreen, own_mode) {
                (false, _) => "windowed",
                (true, false) => "borderless",
                (true, true) => "fullscreen with a mode of its own",
            };
            format!("window {w}x{h} at density {density}, {kind}")
        };
        eprintln!("nightjar: {}", line(sizes, &whose));
    }
}

fn line(sizes: Sizes, whose: &str) -> String {
    let Sizes {
        surface,
        picture,
        placed,
    } = sizes;
    let fit = if placed == picture {
        "pixel for pixel".to_owned()
    } else {
        format!("on {}x{} of them", placed.0, placed.1)
    };
    format!(
        "surface {}x{} pixels ({whose}), the {}x{} picture {fit}",
        surface.0, surface.1, picture.0, picture.1
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    const SCREEN: Sizes = Sizes {
        surface: (3840, 2160),
        picture: (3840, 2160),
        placed: (3840, 2160),
    };
    const HALF: Sizes = Sizes {
        surface: (1920, 1080),
        placed: (1920, 1080),
        ..SCREEN
    };

    #[test]
    fn a_surface_is_said_once_it_stays_and_again_after_a_change() {
        let mut said = SurfaceLine::default();
        // The start: a window for a moment, then the whole screen.
        assert!(!said.due(HALF, 1_000));
        assert!(!said.due(SCREEN, 100_000));
        assert!(!said.due(SCREEN, 599_000));
        assert!(said.due(SCREEN, 600_000));
        assert!(
            !said.due(SCREEN, 9_000_000),
            "the same surface is said once"
        );
        // A change that goes back before it settles says nothing, one that stays does.
        assert!(!said.due(HALF, 9_100_000));
        assert!(!said.due(SCREEN, 9_200_000));
        assert!(!said.due(HALF, 9_700_000));
        assert!(said.due(HALF, 10_200_000));
        assert!(!said.due(SCREEN, 10_300_000));
        assert!(said.due(SCREEN, 10_800_000));
    }

    #[test]
    fn the_line_tells_a_picture_that_lost_pixels() {
        assert_eq!(
            line(SCREEN, "window 1920x1080 at density 2, borderless"),
            "surface 3840x2160 pixels (window 1920x1080 at density 2, borderless), the 3840x2160 picture pixel for pixel"
        );
        assert_eq!(
            line(
                HALF,
                "window 1920x1080 at density 1, fullscreen with a mode of its own"
            ),
            "surface 1920x1080 pixels (window 1920x1080 at density 1, fullscreen with a mode of its own), the 3840x2160 picture on 1920x1080 of them"
        );
    }
}
