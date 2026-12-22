//! The button hints: what Go and More do to what has the focus, on the keys of the device in the hand.
//! They have a line of their own at the page's foot, so they never stand over it.

use super::*;
use crate::glyphs;
use crate::input_source::InputSource;

impl Launcher {
    /// Whether this page keeps a line for hints: its items have options, and a device with buttons is in
    /// use. The line stays while the focus moves, so nothing jumps.
    pub(in crate::ui) fn wants_hints(&self) -> bool {
        self.input_source != InputSource::None
            && self.work_host.is_none()
            && matches!(
                self.screen,
                Screen::Home
                    | Screen::AllGames
                    | Screen::Apps(_)
                    | Screen::Hosts
                    | Screen::Game { .. }
            )
    }

    pub(in crate::ui) fn paint_hints(&self, page: &Ui, view: &View<'_>) {
        const BETWEEN: f32 = 24.0;
        const CAP_GAP: f32 = 8.0;
        let ctx = page.ctx();
        let Some(up) = frame::hints_at(ctx) else {
            return;
        };
        if self.panel_is_up(view) {
            return;
        }
        let Some(go) = hint_said(ctx) else { return };
        let swap = self.settings.swap_face_buttons;
        let screen = ctx.content_rect();
        let mut x = screen.left() + frame::margins(ctx).0;
        let y = screen.bottom() - up;
        let hints = [
            (self.input_source.go(swap), tr(go)),
            (self.input_source.more(swap), tr("Options")),
        ];
        for (pieces, word) in hints {
            // No word for a press this device has no key for.
            if pieces.is_empty() {
                continue;
            }
            x += glyphs::paint_hint(page, pos2(x, y), &pieces) + CAP_GAP;
            let word = page.painter().layout_no_wrap(
                word.to_owned(),
                regular(t::TYPE_CAPTION_SIZE),
                *ON_SURFACE_VARIANT,
            );
            let width = word.size().x;
            let at = pos2(x, y - word.size().y / 2.0);
            page.painter().galley(at, word, *ON_SURFACE_VARIANT);
            x += width + BETWEEN;
        }
    }
}
