//! One setting as a row of its group: the name, one muted line and the control. The hint shows while
//! the pointer is over the row or focus is in it; a row of a PC, a game or a profile says where its
//! value comes from. Where the name and the control have no room beside each other, the control goes
//! under the name.

use super::*;

/// How a row in a scoped settings page (PC, game, or profile) relates to the inherited value.
pub(super) enum LayerState {
    /// Inherited from main settings, a PC, or a profile.
    Inherited(String),
    /// Customized in this scope, showing the scope tag and what it would inherit otherwise.
    Customized {
        scope: &'static str,
        otherwise: String,
    },
}

/// Optional contextual visual preview payload for a setting row.
pub(super) struct PreviewSlot {
    pub(super) id: &'static str,
    pub(super) kind: Preview,
    pub(super) picture: Picture,
    pub(super) caption: &'static str,
    pub(super) open: bool,
    pub(super) toggled: bool,
}

/// What a row says beside its control.
pub(super) struct RowText<'a> {
    pub(super) label: &'a str,
    pub(super) hint: &'a str,
    /// A line that always shows, such as a warning about the value.
    pub(super) note: Option<&'a (String, Color32)>,
    pub(super) state: Option<LayerState>,
    /// Keep the hint to hover and focus on a narrow window too (Essentials).
    pub(super) quiet: bool,
}

/// The room a control is given before it was drawn once.
const CONTROL_W: f32 = 240.0;
/// The least a name keeps beside its control before the control goes under it.
const NAME_MIN: f32 = 200.0;
/// A row this wide or wider keeps its hint to hover and focus; a narrower one is a touch screen's
/// or a small window's, where nothing hovers.
const WIDE_FROM: f32 = 520.0;
/// The height of a control's target.
const TARGET_H: f32 = design_tokens::SIZE_TOUCH_MIN;
/// The least a drop-down takes; it is as wide as its value from there.
const COMBO_MIN: f32 = 96.0;
/// Between two lines of a row's text.
const GAP: f32 = 2.0;

/// How wide a control was when it was last drawn, in a row of what width. A row that put it under
/// its name keeps the widest it saw, so it never swaps back and forth.
#[derive(Clone, Copy)]
struct Taken {
    row: f32,
    control: f32,
}

impl Taken {
    fn id(label: &str) -> Id {
        Id::unique(("settings-control-room", label))
    }

    fn read(ui: &Ui, label: &str) -> Option<Self> {
        ui.data(|d| d.get_temp(Self::id(label)))
    }

    fn write(ui: &Ui, label: &str, row: f32, control: f32, under: bool) {
        let before = Self::read(ui, label);
        let control = match before {
            Some(before) if under && (before.row - row).abs() < 0.5 => control.max(before.control),
            _ => control,
        };
        if before.is_none_or(|b| (b.control - control).abs() > 0.5 || (b.row - row).abs() > 0.5) {
            ui.data_mut(|d| d.insert_temp(Self::id(label), Self { row, control }));
            ui.ctx().request_repaint();
        }
    }
}

/// Whether a focused widget should reveal a settings row's hint: it must sit in the row's own
/// layer and over the row. A list open on the row keeps its options in a popup layer of their own,
/// so moving through them never unhides the hints of the rows the open list covers (the ring stays
/// on the list; without this check the rows it sits over would light up their hints behind it).
fn focus_in_row(ui: &Ui, row: Rect) -> bool {
    ui.memory(|m| m.focused())
        .and_then(|id| ui.ctx().read_response(id))
        .is_some_and(|r| r.layer_id == ui.layer_id() && row.contains(r.rect.center()))
}

/// "Show details" under a row with a picture, and "Hide details" while it is open.
fn preview_toggle(ui: &mut Ui, setting_label: &str, open: bool) -> Response {
    const CHEVRON: f32 = 16.0;
    let text = if open {
        tr("Hide details")
    } else {
        tr("Show details")
    };
    let words =
        ui.painter()
            .layout_no_wrap(text.to_owned(), semibold(text::LABEL), Color32::PLACEHOLDER);
    let size = vec2(words.size().x + space::XS + CHEVRON, 32.0);
    let (rect, hit) = ui.allocate_exact_size(size, Sense::hover());
    // The target reaches into the row's own margin below, and as far to both sides.
    let target = Rect::from_min_max(
        rect.min - vec2(space::S, space::XS),
        rect.max + vec2(space::S, space::M),
    );
    let response = ui
        .interact(target, hit.id.with("details"), Sense::click())
        .on_hover_cursor(egui::CursorIcon::PointingHand);
    let said = format!("{}: {}", tr(setting_label), text);
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &said));
    ui.ctx()
        .accesskit_node_builder(response.id, |node| node.set_expanded(open));
    let lit = response.has_focus() || safe_area::shows_hover(ui.ctx(), response.hovered());
    let ink = if lit {
        *ON_SURFACE
    } else {
        *ON_SURFACE_VARIANT
    };
    let y = rect.center().y;
    let at = Pos2::new(rect.left(), y - words.size().y / 2.0);
    let chevron = Rect::from_center_size(
        Pos2::new(rect.right() - CHEVRON / 2.0, y),
        Vec2::splat(CHEVRON),
    );
    ui.painter().galley_with_override_text_color(at, words, ink);
    icons::paint(
        ui.painter(),
        if open { Icon::Up } else { Icon::Down },
        chevron,
        ink,
    );
    focus_ring(
        ui,
        rect.expand2(vec2(space::S, 0.0)),
        &response,
        radius::SMALL,
    );
    response
}

/// A row of the settings, with the picture its `card` holds under it while that is open.
/// `reset_w` is the room its Keep or Reset action takes beside the control.
pub(super) fn settings_row(
    ui: &mut Ui,
    text: &RowText<'_>,
    reset_w: f32,
    card: &std::cell::RefCell<Option<PreviewSlot>>,
    control: impl FnOnce(&mut Ui) -> Response,
) -> Response {
    let mut out = None;
    group_row(ui, |ui| {
        ui.spacing_mut().interact_size.y = TARGET_H;
        ui.spacing_mut().combo_width = COMBO_MIN;
        let row_w = ui.available_width();
        let name = ui
            .painter()
            .layout_no_wrap(tr(text.label).to_owned(), semibold(text::BODY), *ON_SURFACE)
            .size()
            .x;
        let taken = Taken::read(ui, text.label).map_or(CONTROL_W + reset_w, |t| t.control);
        let under = name.min(NAME_MIN) + space::L + taken > row_w;
        let (response, width) = if under {
            control_under(ui, text, reset_w, control)
        } else {
            let text_w = row_w - taken - space::L;
            if row_w < WIDE_FROM {
                beside_narrow(ui, text, text_w, control)
            } else {
                beside(ui, text, text_w, control)
            }
        };
        Taken::write(ui, text.label, row_w, width, under);
        out = Some(response);
        if let Some(slot) = card.borrow_mut().as_mut() {
            details(ui, text.label, slot);
        }
    });
    out.expect("control drawn")
}

fn details(ui: &mut Ui, label: &str, slot: &mut PreviewSlot) {
    if preview_toggle(ui, label, slot.open).clicked() {
        slot.toggled = true;
    }
    if !slot.open {
        return;
    }
    let legend: Vec<(Mark, &str)> = slot
        .kind
        .legend()
        .iter()
        .map(|(mark, meaning)| (*mark, tr(meaning)))
        .collect();
    ui.add_space(space::XS);
    settings_previews::card(
        ui,
        &settings_previews::Card {
            id: Id::unique(("settings-preview", label)),
            title: tr(label),
            caption: slot.caption,
            legend: &legend,
            picture: slot.picture,
        },
    );
    ui.add_space(space::XS);
}

fn muted(ui: &mut Ui, words: &str, ink: Color32) -> Response {
    ui.label(RichText::new(words).font(regular(text::LABEL)).color(ink))
}

/// Where a scoped row's value comes from, as labels on a narrow window.
fn state_labels(ui: &mut Ui, state: &LayerState) {
    match state {
        LayerState::Inherited(from) => {
            muted(ui, from, *ON_SURFACE_VARIANT);
        }
        LayerState::Customized { scope, otherwise } => {
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing.x = space::S;
                ui.label(
                    RichText::new(tr(scope))
                        .font(semibold(text::LABEL))
                        .color(ON_SURFACE),
                );
                muted(ui, otherwise, *ON_SURFACE_VARIANT);
            });
        }
    }
}

/// The lines under a name on a narrow window. A scoped row already says where its value comes from:
/// its controls stay in place during D-pad navigation, with the hint in the tooltip and the
/// accessible name.
fn lines_below(ui: &mut Ui, text: &RowText<'_>, focused: bool) {
    match &text.state {
        Some(state) => state_labels(ui, state),
        None if !text.quiet || focused => {
            muted(ui, tr(text.hint), *ON_SURFACE_VARIANT);
        }
        None => {}
    }
    if let Some((note, ink)) = text.note {
        muted(ui, note, *ink);
    }
}

fn name_label(ui: &mut Ui, label: &str) {
    ui.add(
        egui::Label::new(
            RichText::new(tr(label))
                .font(semibold(text::BODY))
                .color(ON_SURFACE),
        )
        .wrap(),
    );
}

/// The control on a line of its own, under the name and what is said about it.
fn control_under(
    ui: &mut Ui,
    text: &RowText<'_>,
    reset_w: f32,
    control: impl FnOnce(&mut Ui) -> Response,
) -> (Response, f32) {
    let shown = ui.vertical(|ui| {
        ui.spacing_mut().item_spacing.y = GAP;
        name_label(ui, text.label);
        let focus = Id::unique(("settings-row-focus", text.label));
        let focused = ui.data(|d| d.get_temp::<bool>(focus)).unwrap_or(false);
        lines_below(ui, text, focused);
        ui.add_space(space::S);
        let held = ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.y = space::S;
            if text.state.is_some() {
                // Leave room for Keep/Reset beside a short value. A long selection can still use
                // the full line, in which case the action wraps underneath.
                let room = ui.available_width() - reset_w - ui.spacing().item_spacing.x;
                if room >= 160.0 {
                    ui.spacing_mut().combo_width = CONTROL_W.min(room);
                }
            }
            control(ui)
        });
        keep_focus(ui, focus, focused);
        (held.inner, held.response.rect.width())
    });
    shown.response.on_hover_text(tr(text.hint));
    shown.inner
}

/// Remembers for the next frame whether focus is in this row.
fn keep_focus(ui: &Ui, id: Id, before: bool) {
    let row = ui.min_rect().expand2(vec2(18.0, 8.0));
    let now = focus_in_row(ui, row);
    if now != before {
        ui.data_mut(|d| d.insert_temp(id, now));
        ui.ctx().request_repaint();
    }
}

/// The control in `slot`, from its end. Its target is the slot's whole height.
fn control_in(
    ui: &mut Ui,
    slot: Rect,
    control: impl FnOnce(&mut Ui) -> Response,
) -> (Response, f32) {
    let held = ui.scope_builder(
        UiBuilder::new()
            .max_rect(slot)
            .layout(Layout::right_to_left(Align::Center).with_cross_justify(true)),
        control,
    );
    (held.inner, held.response.rect.width())
}

/// The name and its control on one line, and what is said about it under both.
fn beside_narrow(
    ui: &mut Ui,
    text: &RowText<'_>,
    text_w: f32,
    control: impl FnOnce(&mut Ui) -> Response,
) -> (Response, f32) {
    let shown = ui.vertical(|ui| {
        ui.spacing_mut().item_spacing.y = GAP;
        let held = ui
            .horizontal(|ui| {
                ui.set_min_height(TARGET_H);
                ui.allocate_ui_with_layout(
                    vec2(text_w, TARGET_H),
                    Layout::left_to_right(Align::Center),
                    |ui| {
                        ui.set_width(text_w);
                        name_label(ui, text.label);
                    },
                );
                let free = ui.available_rect_before_wrap();
                let slot = Rect::from_center_size(
                    Pos2::new(free.center().x, ui.min_rect().center().y),
                    vec2(free.width(), TARGET_H),
                );
                control_in(ui, slot, control)
            })
            .inner;
        let focus = Id::unique(("settings-row-focus", text.label));
        let focused = ui.data(|d| d.get_temp::<bool>(focus)).unwrap_or(false);
        lines_below(ui, text, focused);
        keep_focus(ui, focus, focused);
        held
    });
    shown.response.on_hover_text(tr(text.hint));
    shown.inner
}

/// What stands under a scoped row's name, laid out.
enum Meta {
    None,
    From(std::sync::Arc<egui::Galley>),
    /// The scope and what the value would be otherwise, beside each other or one under the other.
    Own {
        scope: std::sync::Arc<egui::Galley>,
        otherwise: std::sync::Arc<egui::Galley>,
        inline: bool,
    },
}

impl Meta {
    fn of(ui: &Ui, state: Option<&LayerState>, width: f32) -> Self {
        let line = |words: &str, width: f32| {
            ui.painter().layout(
                words.to_owned(),
                regular(text::LABEL),
                *ON_SURFACE_VARIANT,
                width,
            )
        };
        match state {
            None => Self::None,
            Some(LayerState::Inherited(from)) => Self::From(line(from, width)),
            Some(LayerState::Customized { scope, otherwise }) => {
                let scope = ui.painter().layout_no_wrap(
                    tr(scope).to_owned(),
                    semibold(text::LABEL),
                    *ON_SURFACE,
                );
                let rest = width - scope.size().x - space::S;
                let inline = rest >= 110.0;
                let otherwise = line(otherwise, if inline { rest } else { width });
                Self::Own {
                    scope,
                    otherwise,
                    inline,
                }
            }
        }
    }

    fn height(&self) -> f32 {
        match self {
            Self::None => 0.0,
            Self::From(from) => from.size().y,
            Self::Own {
                scope,
                otherwise,
                inline: true,
            } => scope.size().y.max(otherwise.size().y),
            Self::Own {
                scope, otherwise, ..
            } => scope.size().y + GAP + otherwise.size().y,
        }
    }

    /// Draws it at `at`, as strong as `t`.
    fn paint(&self, painter: &egui::Painter, at: Pos2, t: f32) {
        let draw = |at: Pos2, galley: &std::sync::Arc<egui::Galley>, ink: Color32| {
            painter.galley_with_override_text_color(at, galley.clone(), ink.gamma_multiply(t));
        };
        match self {
            Self::None => {}
            Self::From(from) => draw(at, from, *ON_SURFACE_VARIANT),
            Self::Own {
                scope,
                otherwise,
                inline,
            } => {
                draw(at, scope, *ON_SURFACE);
                let next = if *inline {
                    at + vec2(scope.size().x + space::S, 0.0)
                } else {
                    at + vec2(0.0, scope.size().y + GAP)
                };
                draw(next, otherwise, *ON_SURFACE_VARIANT);
            }
        }
    }
}

/// The name with its lines on the left, `text_w` wide, and the control on the right. The hint fades in
/// while the pointer is over the row or focus is in it: under a pointer one line, cut, so no row
/// below moves; a focused row grows for the whole of it.
fn beside(
    ui: &mut Ui,
    text: &RowText<'_>,
    text_w: f32,
    control: impl FnOnce(&mut Ui) -> Response,
) -> (Response, f32) {
    let RowText { label, hint, .. } = *text;
    ui.horizontal(|ui| {
        let row_w = ui.available_width();
        let painter = ui.painter().clone();
        let name = painter.layout(
            tr(label).to_owned(),
            semibold(text::BODY),
            *ON_SURFACE,
            text_w,
        );
        let meta = Meta::of(ui, text.state.as_ref(), text_w);
        let inherited = matches!(meta, Meta::From(_));
        let open_id = Id::unique(("settings-hint-open", label));
        let was_open = ui.data(|d| d.get_temp::<bool>(open_id)).unwrap_or(false);
        // On an Apple TV the focused row's hint runs under the control too.
        let across = cfg!(target_os = "tvos") && was_open && text.state.is_none();
        let hint_g = if was_open {
            painter.layout(
                tr(hint).to_owned(),
                regular(text::LABEL),
                *ON_SURFACE_VARIANT,
                if across { row_w } else { text_w },
            )
        } else {
            let mut job = egui::text::LayoutJob::simple_singleline(
                tr(hint).to_owned(),
                regular(text::LABEL),
                *ON_SURFACE_VARIANT,
            );
            job.wrap = egui::text::TextWrapping::truncate_at_width(text_w);
            painter.layout_job(job)
        };
        let note = text.note.map(|(words, ink)| {
            let galley = painter.layout(words.clone(), regular(text::LABEL), *ink, text_w);
            (galley, *ink)
        });
        let line = |height: f32| if height > 0.0 { GAP + height } else { 0.0 };
        let (name_h, hint_h, meta_h) = (name.size().y, hint_g.size().y, meta.height());
        let note_h = note.as_ref().map_or(0.0, |(g, _)| line(g.size().y));
        // An inherited row says where its value comes from in the hint's place, and both on focus.
        let sub_h = if inherited && !was_open {
            line(meta_h.max(hint_h))
        } else {
            line(meta_h) + line(hint_h)
        };
        let top_h = name_h.max(TARGET_H);
        let height = if across {
            top_h + sub_h + note_h
        } else {
            (name_h + sub_h + note_h).max(TARGET_H)
        };
        let (text_rect, said) = ui.allocate_exact_size(vec2(text_w, height), Sense::hover());
        // Level with the row as it is with a one-line hint: a hint that wraps grows the row
        // downwards and leaves the control where it was, and so does a scoped row's long note.
        let body = if across {
            top_h
        } else {
            let wrapped = hint_h - hint_h / hint_g.rows.len().max(1) as f32;
            let below = if text.state.is_some() { note_h } else { 0.0 };
            (height - wrapped - below).max(TARGET_H)
        };
        let free = ui.available_rect_before_wrap();
        let slot = Rect::from_center_size(
            Pos2::new(free.center().x, text_rect.top() + body / 2.0),
            vec2(free.width(), TARGET_H),
        );
        let held = control_in(ui, slot, control);

        let content = ui.min_rect();
        let row = content.expand2(vec2(18.0, 8.0));
        let focused = focus_in_row(ui, row);
        if focused != was_open {
            ui.data_mut(|d| d.insert_temp(open_id, focused));
            ui.ctx().request_repaint();
        }
        if hint_g.elided {
            said.on_hover_text(tr(hint).to_owned());
        }
        let active = focused || ui.rect_contains_pointer(row);
        let t = spring::animate(
            ui.ctx(),
            Id::unique(("settings-hint", label)),
            if active { 1.0 } else { 0.0 },
            spring::FOCUS,
        )
        .clamp(0.0, 1.0);

        // What shows now stands in the middle of the row.
        let shown_sub = if inherited {
            sub_h
        } else {
            line(meta_h) + t * line(hint_h)
        };
        let top = if across {
            content.top() + (top_h - name_h) / 2.0
        } else {
            (content.center().y - (name_h + shown_sub + note_h) / 2.0).max(content.top())
        };
        let left = text_rect.left();
        painter.galley(Pos2::new(left, top), name, *ON_SURFACE);
        let mut y = if across {
            content.top() + top_h + GAP
        } else {
            top + name_h + GAP
        };
        let hint_ink = ON_SURFACE_VARIANT.gamma_multiply(t);
        let paint_hint = |y: f32| {
            if t > 0.01 {
                painter.galley_with_override_text_color(
                    Pos2::new(left, y),
                    hint_g.clone(),
                    hint_ink,
                );
            }
        };
        if inherited && !was_open {
            paint_hint(y);
            if 1.0 - t > 0.01 {
                meta.paint(&painter, Pos2::new(left, y), 1.0 - t);
            }
            y += meta_h.max(hint_h) + GAP;
        } else if inherited {
            paint_hint(y);
            meta.paint(&painter, Pos2::new(left, y + hint_h + GAP), 1.0);
            y += hint_h + GAP + meta_h + GAP;
        } else {
            meta.paint(&painter, Pos2::new(left, y), 1.0);
            y += if meta_h > 0.0 { meta_h + GAP } else { 0.0 };
            paint_hint(y);
            y += t * (hint_h + GAP);
        }
        if let Some((note, ink)) = note {
            painter.galley(Pos2::new(left, y), note, ink);
        }
        held
    })
    .inner
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Runs `build` for two frames in `ctx` (one to take focus, one to settle) and returns
    /// `focus_in_row(ui, row)` from the second frame.
    fn reveals(ctx: &egui::Context, row: Rect, build: impl Fn(&mut Ui)) -> bool {
        let mut revealed = false;
        for settle in [false, true] {
            let input = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(400.0, 400.0))),
                ..Default::default()
            };
            let mut output = ctx.run_ui(input, |ui| {
                build(ui);
                if settle {
                    revealed = focus_in_row(ui, row);
                }
            });
            output.textures_delta.clear();
        }
        revealed
    }

    /// An open list keeps its options in a popup layer, so a focused option sitting over a row
    /// behind it does not reveal that row's hint; a control in the row's own layer still does.
    #[test]
    fn focus_reveals_a_row_only_from_its_own_layer() {
        let row = Rect::from_min_size(Pos2::ZERO, vec2(300.0, 60.0));
        // A focused option in a popup layer (an Area) over the row: the row behind stays hidden.
        let popup = egui::Context::default();
        let over = reveals(&popup, row, |ui| {
            egui::Area::new(egui::Id::unique("list"))
                .fixed_pos(row.center())
                .show(ui.ctx(), |ui| {
                    ui.button("option").request_focus();
                });
        });
        assert!(
            !over,
            "a list's option over the row must not reveal the row's hint behind it"
        );
        // A focused control in the row's own layer, over the row: the row's hint shows.
        let same = egui::Context::default();
        let here = reveals(&same, row, |ui| {
            ui.put(
                Rect::from_center_size(row.center(), vec2(40.0, 20.0)),
                egui::Button::new("here"),
            )
            .request_focus();
        });
        assert!(
            here,
            "a control in the row's own layer must reveal the row's hint"
        );
    }
}
