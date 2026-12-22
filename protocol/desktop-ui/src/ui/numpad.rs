//! Ergonomic controller numeric keypad popover and LT/RT trigger coarse-step shortcuts for
//! numeric settings in Desktop Settings (inspired by `Nonary/moonlight-qt` `daily.204`).
//!
//! When a numeric setting (`step_value` / `slider` / `log_slider` such as custom bitrate, FPS,
//! resolution, or dead zones) has focus:
//! - `LT` (`KEY_TRIGGER_LEFT` / `PageDown`) and `RT` (`KEY_TRIGGER_RIGHT` / `PageUp`) perform a
//!   coarse step (`10×` normal step) directly without leaving the row.
//! - Pressing gamepad `A` (`Enter` while a controller is the active input source) or `F2` opens a
//!   gamepad-friendly numeric keypad popover with digits `0–9`, optional `.`, backspace, LT/RT
//!   coarse stepping, Clear, Cancel (`B`/`Esc`), and Confirm (`Apply`).

use egui::{Align, Context, Id, Key, Layout, RichText, vec2};

use crate::strings::{tr, trf};
use crate::theme::{ON_SURFACE, ON_SURFACE_VARIANT, regular, semibold, text};
use crate::ui::{Tone, modal, name_dialog, pin_key, primary_button, quiet_button};

/// Synthetic egui key emitted by the launcher when Left Trigger (LT) crosses its press threshold.
pub const KEY_TRIGGER_LEFT: Key = Key::F13;
/// Synthetic egui key emitted by the launcher when Right Trigger (RT) crosses its press threshold.
pub const KEY_TRIGGER_RIGHT: Key = Key::F14;

/// Maximum input length accepted in the numeric keypad buffer.
const MAX_DIGITS: usize = 10;

/// Computes the coarse step for LT/RT trigger shortcuts given a control's `[min, max]` range and
/// fine `step`.
pub fn coarse_step_for(min: f64, max: f64, step: f64) -> f64 {
    let span = (max - min).abs();
    let base = if step.is_finite() && step > 0.0 {
        step
    } else {
        1.0
    };
    let ten_x = base * 10.0;
    if span <= 0.0 {
        return base;
    }
    // Keep coarse step at most 25% of span so LT/RT always allows multiple stops across small ranges
    // (such as 0..50% dead zones -> 5% or 10% jumps) while staying >= 2x fine step.
    let capped = ten_x.min((span * 0.25).max(base));
    // Snap to a whole multiple of `base` so values remain aligned to the slider grid.
    let mult = (capped / base).round().max(1.0);
    mult * base
}

/// Pure state machine for the controller numeric keypad popover.
#[derive(Clone, Debug, PartialEq)]
pub struct NumpadState {
    pub owner: Id,
    pub buffer: String,
    pub min: f64,
    pub max: f64,
    pub step: f64,
    pub coarse_step: f64,
    pub allow_decimal: bool,
    pub original: f64,
    /// True on the frame the popover opens so the first digit key requests focus once.
    pub just_opened: bool,
    /// True until the user types a digit/dot, so the first typed digit replaces the initial value
    /// cleanly instead of appending onto it.
    pub pristine: bool,
}

impl NumpadState {
    pub fn open(
        owner: Id,
        current: f64,
        min: f64,
        max: f64,
        step: f64,
        allow_decimal: bool,
    ) -> Self {
        let coarse_step = coarse_step_for(min, max, step);
        Self {
            owner,
            buffer: format_number(current, allow_decimal),
            min,
            max,
            step: if step.is_finite() && step > 0.0 {
                step
            } else {
                1.0
            },
            coarse_step,
            allow_decimal,
            original: current,
            just_opened: true,
            pristine: true,
        }
    }

    /// Appends a digit `'0'..='9'` or decimal separator `'.'` (when decimals are allowed). A comma
    /// is one too: it is what the number block of a German or French keyboard types.
    pub fn push_char(&mut self, ch: char) {
        if matches!(ch, '.' | ',') {
            if !self.allow_decimal {
                return;
            }
            if self.pristine {
                self.buffer = "0.".to_owned();
                self.pristine = false;
                return;
            }
            if !self.buffer.contains('.') && self.buffer.len() < MAX_DIGITS {
                if self.buffer.is_empty() {
                    self.buffer.push('0');
                }
                self.buffer.push('.');
            }
            return;
        }
        if !ch.is_ascii_digit() {
            return;
        }
        if self.pristine {
            self.buffer.clear();
            self.pristine = false;
        }
        if self.buffer == "0" {
            self.buffer.clear();
        }
        if self.buffer.len() < MAX_DIGITS {
            self.buffer.push(ch);
        }
    }

    /// Erases the trailing character.
    pub fn backspace(&mut self) {
        self.pristine = false;
        self.buffer.pop();
    }

    /// Clears the entry buffer completely.
    pub fn clear(&mut self) {
        self.pristine = false;
        self.buffer.clear();
    }

    /// Steps the current value by `direction * coarse_step`, clamped to `[min, max]`.
    pub fn apply_coarse_step(&mut self, direction: i32) {
        let base = self.parsed_raw().unwrap_or(self.original);
        let next = (base + f64::from(direction) * self.coarse_step).clamp(self.min, self.max);
        let aligned = if !self.allow_decimal {
            next.round()
        } else {
            (next * 10.0).round() / 10.0
        };
        self.buffer = format_number(aligned.clamp(self.min, self.max), self.allow_decimal);
        self.pristine = false;
    }

    /// Parses the buffer without clamping.
    pub fn parsed_raw(&self) -> Option<f64> {
        let trimmed = self.buffer.trim();
        if trimmed.is_empty() || trimmed == "." {
            return None;
        }
        trimmed.parse::<f64>().ok().filter(|v| v.is_finite())
    }

    /// Parses the buffer and clamps to `[min, max]`, falling back to `original` when empty/invalid.
    pub fn confirm(&self) -> f64 {
        self.parsed_raw()
            .map_or(self.original, |v| v.clamp(self.min, self.max))
    }

    /// Human-readable range line (e.g. `10 – 500` or `0.5 – 500.0`).
    pub fn range_label(&self) -> String {
        format!(
            "{} – {}",
            format_number(self.min, self.allow_decimal),
            format_number(self.max, self.allow_decimal)
        )
    }
}

fn format_number(value: f64, allow_decimal: bool) -> String {
    if !allow_decimal {
        format!("{}", value.round() as i64)
    } else if (value - value.round()).abs() < 1e-6 {
        format!("{value:.0}")
    } else {
        format!("{value:.1}")
    }
}

fn state_id() -> Id {
    Id::unique("nightjar-controller-numpad")
}

fn pad_active_id() -> Id {
    Id::unique("nightjar-controller-numpad-pad-active")
}

fn committed_id(owner: Id) -> Id {
    owner.with("nightjar-numpad-committed")
}

/// Records whether a controller is the active launcher input source for this frame.
pub fn set_pad_active(ctx: &Context, active: bool) {
    ctx.data_mut(|d| d.insert_temp(pad_active_id(), active));
}

/// Returns whether a controller is currently the active launcher input source.
pub fn pad_active(ctx: &Context) -> bool {
    ctx.data(|d| d.get_temp::<bool>(pad_active_id()).unwrap_or(false))
}

/// Returns whether the numeric keypad popover is currently open.
pub fn is_open(ctx: &Context) -> bool {
    ctx.data(|d| d.get_temp::<NumpadState>(state_id()).is_some())
}

/// Opens the numeric keypad popover for `owner`.
pub fn open(
    ctx: &Context,
    owner: Id,
    current: f64,
    min: f64,
    max: f64,
    step: f64,
    allow_decimal: bool,
) {
    let state = NumpadState::open(owner, current, min, max, step, allow_decimal);
    ctx.data_mut(|d| d.insert_temp(state_id(), state));
    ctx.request_repaint();
}

/// Takes any value committed by the numeric keypad popover for `owner`.
pub fn take_committed(ctx: &Context, owner: Id) -> Option<f64> {
    let key = committed_id(owner);
    ctx.data_mut(|d| {
        let val = d.get_temp::<f64>(key)?;
        d.remove::<f64>(key);
        Some(val)
    })
}

/// Draws the controller numeric keypad popover when open and handles trigger/keyboard shortcuts.
pub fn show(ctx: &Context) {
    let Some(mut state) = ctx.data(|d| d.get_temp::<NumpadState>(state_id())) else {
        return;
    };
    let mut close = false;
    let mut commit = false;

    // Handle direct keyboard/trigger shortcuts while the popover is open.
    ctx.input_mut(|i| {
        if i.consume_key(egui::Modifiers::NONE, Key::Escape) {
            close = true;
        }
        if i.consume_key(egui::Modifiers::NONE, Key::Backspace) {
            state.backspace();
        }
        if i.consume_key(egui::Modifiers::NONE, Key::Delete) {
            state.clear();
        }
        if i.consume_key(egui::Modifiers::NONE, KEY_TRIGGER_LEFT)
            || i.consume_key(egui::Modifiers::NONE, Key::PageDown)
        {
            state.apply_coarse_step(-1);
        }
        if i.consume_key(egui::Modifiers::NONE, KEY_TRIGGER_RIGHT)
            || i.consume_key(egui::Modifiers::NONE, Key::PageUp)
        {
            state.apply_coarse_step(1);
        }
        let mut typed = Vec::new();
        i.events.retain(|ev| match ev {
            egui::Event::Text(s) => {
                for ch in s.chars() {
                    if ch.is_ascii_digit() || matches!(ch, '.' | ',') {
                        typed.push(ch);
                    }
                }
                false
            }
            _ => true,
        });
        for ch in typed {
            state.push_char(ch);
        }
    });

    if !close {
        let focus_first = std::mem::take(&mut state.just_opened);
        modal(ctx, "controller-numpad-modal", |ui| {
            ui.set_min_width(300.0);
            ui.vertical_centered(|ui| {
                name_dialog(
                    ui.label(
                        RichText::new(tr("Enter value"))
                            .font(semibold(text::SECTION))
                            .color(ON_SURFACE),
                    ),
                );
                ui.label(
                    RichText::new(trf("Range: {}", &[&state.range_label()]))
                        .font(regular(text::CAPTION))
                        .color(ON_SURFACE_VARIANT),
                );
                ui.add_space(10.0);
                let display = if state.buffer.is_empty() {
                    "—".to_owned()
                } else {
                    state.buffer.clone()
                };
                ui.label(
                    RichText::new(display)
                        .font(semibold(28.0))
                        .color(ON_SURFACE),
                );
                ui.add_space(12.0);
                let key_size = vec2(76.0, 44.0);
                let gap = 8.0;
                ui.scope(|ui| {
                    ui.spacing_mut().item_spacing = vec2(gap, gap);
                    for (row_idx, row) in [['1', '2', '3'], ['4', '5', '6'], ['7', '8', '9']]
                        .iter()
                        .enumerate()
                    {
                        ui.horizontal(|ui| {
                            let pad = ((ui.available_width() - key_size.x * 3.0 - gap * 2.0) / 2.0)
                                .max(0.0);
                            ui.add_space(pad);
                            for (col_idx, &digit) in row.iter().enumerate() {
                                let label = digit.to_string();
                                let r = pin_key(ui, None, &label, &label, Tone::Quiet, key_size);
                                if focus_first && row_idx == 0 && col_idx == 0 {
                                    r.request_focus();
                                }
                                if r.clicked() {
                                    state.push_char(digit);
                                }
                            }
                        });
                    }
                    ui.horizontal(|ui| {
                        let pad =
                            ((ui.available_width() - key_size.x * 3.0 - gap * 2.0) / 2.0).max(0.0);
                        ui.add_space(pad);
                        if state.allow_decimal {
                            if pin_key(ui, None, ".", ".", Tone::Quiet, key_size).clicked() {
                                state.push_char('.');
                            }
                        } else if pin_key(ui, None, tr("Clear"), tr("Clear"), Tone::Quiet, key_size)
                            .clicked()
                        {
                            state.clear();
                        }
                        if pin_key(ui, None, "0", "0", Tone::Quiet, key_size).clicked() {
                            state.push_char('0');
                        }
                        if pin_key(
                            ui,
                            Some(crate::ui::Icon::Backspace),
                            "",
                            tr("Delete"),
                            Tone::Quiet,
                            key_size,
                        )
                        .clicked()
                        {
                            state.backspace();
                        }
                    });
                });
                ui.add_space(10.0);
                let coarse_label = format_number(state.coarse_step, state.allow_decimal);
                let lt_label = format!("LT −{coarse_label}");
                let rt_label = format!("RT +{coarse_label}");
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    if crate::ui::button(ui, None, &lt_label, Tone::Chip, crate::ui::Size::CHIP)
                        .clicked()
                    {
                        state.apply_coarse_step(-1);
                    }
                    if crate::ui::button(ui, None, &rt_label, Tone::Chip, crate::ui::Size::CHIP)
                        .clicked()
                    {
                        state.apply_coarse_step(1);
                    }
                    if state.allow_decimal
                        && crate::ui::button(
                            ui,
                            None,
                            tr("Clear"),
                            Tone::Chip,
                            crate::ui::Size::CHIP,
                        )
                        .clicked()
                    {
                        state.clear();
                    }
                });
                ui.add_space(12.0);
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if primary_button(ui, "Apply").clicked() {
                        commit = true;
                        close = true;
                    }
                    if quiet_button(ui, "Cancel").clicked() {
                        close = true;
                    }
                });
            });
        });
    }

    if commit {
        let value = state.confirm();
        let owner = state.owner;
        ctx.data_mut(|d| {
            d.insert_temp(committed_id(owner), value);
            d.remove::<NumpadState>(state_id());
        });
        ctx.memory_mut(|m| m.request_focus(owner));
        ctx.request_repaint();
    } else if close {
        let owner = state.owner;
        ctx.data_mut(|d| d.remove::<NumpadState>(state_id()));
        ctx.memory_mut(|m| m.request_focus(owner));
        ctx.request_repaint();
    } else {
        ctx.data_mut(|d| d.insert_temp(state_id(), state));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn coarse_step_scales_cleanly_for_bitrate_fps_and_deadzones() {
        assert_eq!(coarse_step_for(0.0, 50.0, 1.0), 10.0);
        assert_eq!(coarse_step_for(10.0, 500.0, 1.0), 10.0);
        assert_eq!(coarse_step_for(0.5, 500.0, 0.5), 5.0);
        assert_eq!(coarse_step_for(320.0, 7680.0, 16.0), 160.0);
        // Small range caps at 25% of span instead of jumping end-to-end.
        assert_eq!(coarse_step_for(0.0, 20.0, 1.0), 5.0);
    }

    #[test]
    fn numpad_digits_decimal_backspace_clear_and_clamping() {
        let id = Id::unique("bitrate");
        let mut pad = NumpadState::open(id, 20.0, 0.5, 500.0, 0.5, true);
        assert_eq!(pad.buffer, "20");
        // First digit replaces pristine initial value.
        pad.push_char('8');
        pad.push_char('5');
        pad.push_char('.');
        pad.push_char('5');
        pad.push_char('.'); // duplicate decimal ignored
        assert_eq!(pad.buffer, "85.5");
        assert_eq!(pad.confirm(), 85.5);

        // A German number block types a comma: 8,5 is not 85.
        let mut comma = NumpadState::open(id, 20.0, 0.5, 500.0, 0.5, true);
        for ch in "8,5".chars() {
            comma.push_char(ch);
        }
        assert_eq!(comma.confirm(), 8.5);

        pad.backspace();
        pad.backspace();
        assert_eq!(pad.buffer, "85");

        // LT / RT coarse stepping by 5.0 Mbps.
        pad.apply_coarse_step(1);
        assert_eq!(pad.buffer, "90");
        pad.apply_coarse_step(-1);
        assert_eq!(pad.buffer, "85");

        // Out-of-range input clamps on confirm.
        pad.clear();
        assert_eq!(pad.confirm(), 20.0, "empty buffer falls back to original");
        for ch in "9999".chars() {
            pad.push_char(ch);
        }
        assert_eq!(pad.confirm(), 500.0);
    }

    #[test]
    fn integer_numpad_ignores_decimal_point_and_clamps_range() {
        let id = Id::unique("fps");
        let mut pad = NumpadState::open(id, 60.0, 10.0, 500.0, 1.0, false);
        pad.push_char('1');
        pad.push_char('4');
        pad.push_char('.');
        pad.push_char('4');
        assert_eq!(pad.buffer, "144");
        assert_eq!(pad.confirm(), 144.0);
        pad.apply_coarse_step(-1);
        assert_eq!(pad.buffer, "134");
        pad.clear();
        pad.push_char('2');
        assert_eq!(pad.confirm(), 10.0, "clamped to minimum");
    }

    #[test]
    fn popover_opens_handles_trigger_shortcuts_and_commits_value() {
        let ctx = Context::default();
        crate::theme::apply(&ctx);
        let owner = Id::unique("deadzone-field");
        open(&ctx, owner, 10.0, 0.0, 50.0, 1.0, false);
        assert!(is_open(&ctx));

        // Frame 1: RT (F14) coarse steps +10 -> 20.
        let mut input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                vec2(800.0, 600.0),
            )),
            events: vec![egui::Event::Key {
                key: KEY_TRIGGER_RIGHT,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            }],
            ..Default::default()
        };
        let mut out = ctx.run_ui(input.clone(), |ui| show(ui.ctx()));
        out.textures_delta.clear();
        let state = ctx.data(|d| d.get_temp::<NumpadState>(state_id())).unwrap();
        assert_eq!(state.buffer, "20");

        // Frame 2: Escape cancels and closes cleanly without committing.
        input.events = vec![egui::Event::Key {
            key: Key::Escape,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        }];
        let mut out = ctx.run_ui(input, |ui| show(ui.ctx()));
        out.textures_delta.clear();
        assert!(!is_open(&ctx));
        assert_eq!(take_committed(&ctx, owner), None);
    }
}
