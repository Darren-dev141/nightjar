//! The screen a page stands on: its form, the sizes that follow from it, and the room the bar on top and
//! what is fixed at the bottom take. Pages ask here instead of comparing widths themselves.

#[cfg(test)]
use egui::vec2;
use egui::{Color32, Context, Id, Rangef, Rect, Vec2};

use super::design_tokens as t;
use super::safe_area;
use crate::theme::{Look, NIGHT, look};

/// The kind of screen the launcher is on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Form {
    /// Narrow: one column, the destinations across the bottom.
    Phone,
    /// Wide but low: a handheld, a phone held sideways, a flat window.
    Handheld,
    Desktop,
    Tv,
}

/// Narrower than this a window is laid out as a phone's.
const PHONE_BELOW: f32 = 600.0;
/// Lower than this a wide window packs closer, as a handheld's does.
const LOW_BELOW: f32 = 580.0;
/// A desktop window narrower than this keeps less margin, and nothing stands beside each other in it.
const NARROW_BELOW: f32 = 900.0;

impl Form {
    pub(super) fn of(ctx: &Context) -> Self {
        Self::of_size(ctx.content_rect().size(), safe_area::is_tv(ctx))
    }

    pub(super) fn of_size(size: Vec2, tv: bool) -> Self {
        if tv {
            Self::Tv
        } else if size.x < PHONE_BELOW {
            Self::Phone
        } else if size.y < LOW_BELOW {
            Self::Handheld
        } else {
            Self::Desktop
        }
    }

    /// Between the edge of a window `width` wide and a page.
    fn margin(self, width: f32) -> f32 {
        match self {
            Self::Phone => t::LAYOUT_PHONE_MARGIN,
            Self::Handheld => 24.0,
            Self::Desktop if width < NARROW_BELOW => 24.0,
            Self::Desktop => 40.0,
            Self::Tv => t::LAYOUT_SAFE_TV,
        }
    }

    /// A small wide screen: the page packs closer, because it has no height to give away.
    pub(super) fn is_low(self) -> bool {
        matches!(self, Self::Handheld | Self::Tv)
    }

    /// Above and below the row that names a page.
    pub(super) fn head_gaps(self) -> (f32, f32) {
        match self {
            Self::Phone => (0.0, 12.0),
            Self::Tv => (8.0, 12.0),
            Self::Handheld | Self::Desktop => (16.0, 16.0),
        }
    }
}

/// Whether a wide window has no room for two columns, or for words beside a stage's art.
pub(super) fn is_narrow(ctx: &Context) -> bool {
    Form::of(ctx) == Form::Desktop && ctx.content_rect().width() < NARROW_BELOW
}

/// The colour every page stands on. A TV's is a step darker by night: its room is dark.
pub(super) fn canvas(ctx: &Context) -> Color32 {
    if safe_area::is_tv(ctx) && look() == Look::Night {
        t::COLOR_CANVAS_TV
    } else {
        *NIGHT
    }
}

/// How far in from a side the bar and the pages keep at least, past the safe area `inset` there: a
/// TV's margin covers its overscan, elsewhere there is a little air beside a notch.
pub(super) fn side_clear(ctx: &Context, inset: f32) -> f32 {
    if safe_area::is_tv(ctx) {
        t::LAYOUT_SAFE_TV.max(inset)
    } else if inset > 0.0 {
        inset + 12.0
    } else {
        0.0
    }
}

/// A page's left and right margins. Very wide windows keep the page in the middle.
pub(super) fn margins(ctx: &Context) -> (f32, f32) {
    let width = ctx.content_rect().width();
    let middle = (width - t::LAYOUT_STAGE_MAX_WIDTH) / 2.0;
    safe_area::page_sides(ctx, middle.max(Form::of(ctx).margin(width)))
}

/// The air above and below the bar's 48 high buttons.
const BAR_PAD: f32 = 12.0;

/// The bar's buttons from top to bottom, from the window's top.
pub(super) fn bar_band(ctx: &Context) -> Rangef {
    let safe = safe_area::safe_area(ctx).top;
    let top = match Form::of(ctx) {
        // A phone's status bar and a TV's overscan are air enough.
        Form::Phone | Form::Tv => safe.max(BAR_PAD),
        Form::Handheld | Form::Desktop => safe + BAR_PAD,
    };
    Rangef::new(top, top + t::SIZE_TOUCH_MIN)
}

/// Where the bar ends, from the window's top.
pub(super) fn bar_end(ctx: &Context) -> f32 {
    bar_band(ctx).max + BAR_PAD
}

/// Where a page without a stage starts: under the bar, or on a phone, which has its destinations at the
/// bottom, in the row where the bar would be.
pub(super) fn page_top(ctx: &Context) -> f32 {
    let form = Form::of(ctx);
    if form == Form::Phone {
        bar_band(ctx).min
    } else {
        bar_end(ctx) + form.head_gaps().0
    }
}

/// Whether the destinations are across the bottom.
pub(super) fn has_bottom_bar(ctx: &Context) -> bool {
    Form::of(ctx) == Form::Phone && safe_area::duo(ctx).is_none()
}

/// The room under the page for the button hints, with a line of them in it.
const HINTS_H: f32 = 38.0;
/// Between the hints' line and the window's bottom.
const HINTS_AT: f32 = 18.0;
/// The last of the page over the hints, in which what goes on below dissolves: a line of text, so none is
/// cut in half right over them.
pub(super) const HINTS_FADE: f32 = 24.0;

fn hints_id() -> Id {
    Id::unique("frame-hints")
}

/// Says for this frame whether the page keeps room for button hints at its foot.
pub(super) fn keep_hints(ctx: &Context, keep: bool) {
    ctx.data_mut(|d| d.insert_temp(hints_id(), keep));
}

/// The middle of the hints' line from the window's bottom, or None on a page without.
pub(super) fn hints_at(ctx: &Context) -> Option<f32> {
    let keep = ctx
        .data(|d| d.get_temp::<bool>(hints_id()))
        .unwrap_or(false);
    (keep && !has_bottom_bar(ctx)).then(|| safe_area::safe_area(ctx).bottom.max(HINTS_AT) + 10.0)
}

/// What is fixed at the window's bottom: a phone's destinations, or the button hints.
pub(crate) fn foot(ctx: &Context) -> f32 {
    let safe = safe_area::safe_area(ctx).bottom;
    if has_bottom_bar(ctx) {
        t::SIZE_TAB_BAR_HEIGHT + safe
    } else if hints_at(ctx).is_some() {
        HINTS_H - HINTS_AT + safe.max(HINTS_AT)
    } else {
        0.0
    }
}

/// The part of the window a page scrolls in: all of it but what is fixed at the foot.
pub(super) fn page_rect(ctx: &Context) -> Rect {
    let full = ctx.content_rect();
    full.with_max_y((full.bottom() - foot(ctx)).max(full.top() + 1.0))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_screen_gets_the_form_its_size_asks_for() {
        for (size, form) in [
            (vec2(393.0, 852.0), Form::Phone),
            (vec2(852.0, 393.0), Form::Handheld),
            (vec2(960.0, 540.0), Form::Handheld),
            (vec2(834.0, 1194.0), Form::Desktop),
            (vec2(720.0, 600.0), Form::Desktop),
            (vec2(1280.0, 720.0), Form::Desktop),
            (vec2(1280.0, 800.0), Form::Desktop),
            (vec2(1920.0, 1080.0), Form::Desktop),
        ] {
            assert_eq!(Form::of_size(size, false), form, "{size:?}");
            assert_eq!(Form::of_size(size, true), Form::Tv);
        }
    }

    #[test]
    fn a_page_keeps_its_margin_and_stays_in_the_middle_of_a_very_wide_window() {
        let ctx = Context::default();
        let at = |width: f32| {
            let mut out = (0.0, 0.0);
            let input = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(width, 900.0))),
                ..Default::default()
            };
            let mut frame = ctx.run_ui(input, |ui| out = margins(ui.ctx()));
            frame.textures_delta.clear();
            out
        };
        assert_eq!(at(1280.0), (40.0, 40.0));
        assert_eq!(at(720.0), (24.0, 24.0));
        assert_eq!(at(393.0), (16.0, 16.0));
        assert_eq!(at(3840.0), (1040.0, 1040.0));
    }
}
