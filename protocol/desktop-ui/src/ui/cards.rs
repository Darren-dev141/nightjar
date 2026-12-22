//! PC cards and lines of games: their painting, state lines and menus, and rows drawn only on screen.

use super::design_tokens as t;
use super::*;
use egui::Shape;

/// The narrowest a PC or continue card gets; cards share a row's width up to [`CARD_MAX_W`].
pub(super) const CARD_W: f32 = 300.0;
pub(super) const CARD_MAX_W: f32 = 420.0;
/// The gap between cards.
pub(super) const CARD_GAP: f32 = 16.0;
/// Home's cards: a game to continue, or a PC with one line of state.
pub(super) const COMPACT_CARD_H: f32 = 84.0;
/// The card's inner margin left and right of its status and detail lines.
pub(super) const CARD_PAD: f32 = 20.0;
/// WCAG relative luminance of an opaque colour.
pub(super) fn tile_luminance(color: Color32) -> f32 {
    let linear = |c: u8| {
        let v = f32::from(c) / 255.0;
        if v <= 0.04045 {
            v / 12.92
        } else {
            ((v + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * linear(color.r()) + 0.7152 * linear(color.g()) + 0.0722 * linear(color.b())
}

/// How many cards fit a row `width` wide and how wide each is: at least [`CARD_W`], sharing the
/// row up to [`CARD_MAX_W`].
pub(super) fn card_grid(width: f32, gap: f32) -> (usize, f32) {
    let columns = ((width + gap) / (CARD_W + gap)).floor().max(1.0);
    (
        columns as usize,
        ((width - gap * (columns - 1.0)) / columns)
            .floor()
            .clamp(CARD_W.min(width), CARD_MAX_W),
    )
}

/// [`card_grid`] for `ui`'s row. On iPhone Duo a card that has the row to itself takes all of it: its
/// screens are narrow enough, and a card that stops short leaves a gap beside it.
pub(super) fn card_grid_on(ui: &Ui, gap: f32) -> (usize, f32) {
    let width = ui.available_width();
    match card_grid(width, gap) {
        (1, _) if super::safe_area::duo(ui.ctx()).is_some() => (1, width.floor()),
        grid => grid,
    }
}

/// Where a menu asked for on a card opens, if one was: under its ⋮ when that was clicked, at the
/// pointer for a right-click, beside the card for F2, Shift+F10 or the controller's Y or X.
pub(super) fn menu_request(ui: &Ui, card: &Response, dots: Option<&Response>) -> Option<Anchor> {
    menu_request_going(ui, card, dots, en("Open"))
}

/// [`menu_request`] for a control that does `go` rather than open something: the hints name that.
pub(super) fn menu_request_going(
    ui: &Ui,
    card: &Response,
    dots: Option<&Response>,
    go: &'static str,
) -> Option<Anchor> {
    if let Some(dots) = dots.filter(|d| d.clicked()) {
        return Some(Anchor::Below(dots.rect));
    }
    if card.secondary_clicked() || dots.is_some_and(Response::secondary_clicked) {
        let at = ui
            .input(|i| i.pointer.interact_pos())
            .unwrap_or(card.rect.center());
        return Some(Anchor::Point(at));
    }
    let focused = card.has_focus() || dots.is_some_and(Response::has_focus);
    if focused {
        hint_here(ui.ctx(), go);
    }
    let keys = focused
        && ui.input(|i| {
            crate::shortcuts_ui::pressed(i, crate::shortcuts::Action::Options, false)
                && !(i.modifiers.ctrl || i.modifiers.alt || i.modifiers.command)
        });
    keys.then_some(Anchor::Beside(card.rect))
}

/// What has focus has options, and Go does `go`: the button hints speak of it this pass.
pub(super) fn hint_here(ctx: &egui::Context, go: &'static str) {
    let pass = ctx.cumulative_pass_nr();
    ctx.data_mut(|d| d.insert_temp(Id::unique("hint-focus"), (pass, go)));
}

/// What [`hint_here`] said this pass.
pub(super) fn hint_said(ctx: &egui::Context) -> Option<&'static str> {
    let pass = ctx.cumulative_pass_nr();
    ctx.data(|d| d.get_temp::<(u64, &'static str)>(Id::unique("hint-focus")))
        .filter(|said| said.0 == pass)
        .map(|said| said.1)
}

/// A PC's card on Home: as compact as Home's game cards, its state and what it knows of the games on
/// one line, plus an explicit trailing quick-action affordance (`Resume`, `Work`, or `Pair`).
pub(super) fn host_card(ui: &mut Ui, host: &Host, line: &str, width: f32) -> Response {
    let checking = pcs::card_checking(host);
    let sense = if checking {
        Sense::focusable_noninteractive()
    } else {
        Sense::click()
    };
    let (rect, response) = ui.allocate_exact_size(vec2(width, COMPACT_CARD_H), sense);
    let painter = ui.painter_at(rect.expand(6.0));
    card_fill(&painter, rect, &response);
    let (status, color, ring) = host_status(host);
    let action_pill = host_quick_action(host);
    response.widget_info(|| {
        let accessible = match &action_pill {
            Some((label, _, _)) => format!("{}, {status}, {label}", host.display_name()),
            None => format!("{}, {status}", host.display_name()),
        };
        egui::WidgetInfo::labeled(egui::Role::Button, !checking, accessible)
    });
    // The status dot: full and green when the PC is up and paired, a ring otherwise. Amber stays the
    // action's colour, so it never stands for a state.
    let top = 28.0;
    let dot = Pos2::new(rect.left() + 26.0, rect.top() + top);
    if host.reach == Reach::Online && host.paired() {
        painter.circle_filled(dot, 7.0, OK);
    } else {
        painter.circle_stroke(dot, 6.0, Stroke::new(2.0, ring));
    }
    let trailing_reserve = if let Some((label, pill_fill, pill_ink)) = action_pill {
        let galley = painter.layout_no_wrap(label, semibold(text::CAPTION), pill_ink);
        let pill_w = (galley.size().x + 18.0).min((rect.width() * 0.42).max(52.0));
        let pill_h = 24.0;
        let pill_rect = Rect::from_min_size(
            Pos2::new(
                rect.right() - CARD_PAD - pill_w,
                rect.top() + top - pill_h / 2.0,
            ),
            vec2(pill_w, pill_h),
        );
        let (fill, ink, stroke) = if high_contrast() {
            (*SURFACE_LOWEST, *ON_SURFACE, Stroke::new(1.5, *ON_SURFACE))
        } else {
            (
                pill_fill,
                pill_ink,
                Stroke::new(1.0, pill_ink.gamma_multiply(0.35)),
            )
        };
        painter.rect_filled(pill_rect, pill_h / 2.0, fill);
        painter.rect_stroke(pill_rect, pill_h / 2.0, stroke, egui::StrokeKind::Inside);
        painter.galley(pill_rect.center() - galley.size() / 2.0, galley, ink);
        pill_w + 10.0 + CARD_PAD
    } else {
        46.0
    };
    // A long name ends in "\u{2026}" before the trailing quick-action pill or edge.
    let mut name = egui::text::LayoutJob::simple_singleline(
        host.display_name().to_owned(),
        semibold(text::CARD_TITLE),
        *ON_SURFACE,
    );
    name.wrap = egui::text::TextWrapping::truncate_at_width(
        (rect.width() - 44.0 - trailing_reserve).max(24.0),
    );
    let name = painter.layout_job(name);
    painter.galley(
        Pos2::new(rect.left() + 44.0, rect.top() + top - name.size().y / 2.0),
        name,
        *ON_SURFACE,
    );
    // "Offline" twice said nothing more.
    let both = if line.is_empty() {
        status.clone()
    } else if line.starts_with(&status[..]) {
        line.to_owned()
    } else {
        format!("{status}  \u{b7}  {line}")
    };
    let cut = card_line(&painter, rect, 58.0, &both, regular(text::LABEL), *color);
    if response.has_focus() {
        // Past the scroll area's edge when the card sits at it, as every focused thing does.
        let mut halo = Vec::new();
        glass::focus(&mut halo, ui.ctx(), rect, f32::from(radius::PANEL), false);
        glass::defer_focused(ui, halo);
    }
    if cut {
        response.on_hover_text(both)
    } else {
        response
    }
}

/// Optional trailing quick-action affordance shown on a PC's Home card.
fn host_quick_action(host: &Host) -> Option<(String, Color32, Color32)> {
    if host.reach != Reach::Online {
        return None;
    }
    if !host.paired() {
        return Some((tr("Pair").to_owned(), *SURFACE_HIGH, *ON_SURFACE));
    }
    if host.running_app().is_some() {
        return Some((
            format!("{} \u{25b8}", tr("Resume")),
            *MOON_CONTAINER,
            *ON_MOON_CONTAINER,
        ));
    }
    if host.work_available() {
        let (fill, ink) = if look() == Look::Day {
            (
                Color32::from_rgb(0xDF, 0xF5, 0xF2),
                Color32::from_rgb(0x0D, 0x5C, 0x56),
            )
        } else {
            (
                crate::theme::obsidian_ruby::AGENT_ACTIVE_FILL,
                crate::theme::obsidian_ruby::AGENT_ACTIVE_INK,
            )
        };
        return Some((tr("Work").to_owned(), fill, ink));
    }
    None
}

/// A card's surface: one step lighter while pointed at or focused, two while pressed, the outline
/// high contrast gives every control.
pub(super) fn card_fill(painter: &egui::Painter, rect: Rect, response: &Response) {
    let ctx = painter.ctx();
    let r = f32::from(radius::PANEL);
    let mut shapes = Vec::new();
    glass::group(&mut shapes, ctx, rect, r, group_fill());
    lift_shapes(
        &mut shapes,
        ctx,
        rect,
        r,
        response.hovered(),
        response.is_pointer_button_down_on(),
    );
    painter.extend(shapes);
}

/// One line of a card at `y` from its top, cut with "…" at the card's padding. True when it was cut.
pub(super) fn card_line(
    painter: &egui::Painter,
    card: Rect,
    y: f32,
    text: &str,
    font: egui::FontId,
    color: Color32,
) -> bool {
    let mut job = egui::text::LayoutJob::simple_singleline(text.to_owned(), font, color);
    job.wrap = egui::text::TextWrapping::truncate_at_width(card.width() - 2.0 * CARD_PAD);
    let galley = painter.layout_job(job);
    let cut = galley.elided;
    painter.galley(
        Pos2::new(
            card.left() + CARD_PAD,
            card.top() + y - galley.size().y / 2.0,
        ),
        galley,
        color,
    );
    cut
}

/// What a PC's card says of it: the words, their colour, and the colour of the dot's ring. The words
/// are the PCs page's own ([`super::pcs::pc_line_of`]), so a PC reads the same on Home, with
/// explicit `Waiting to pair` and `Work active` labels where applicable.
pub(super) fn host_status(host: &Host) -> (String, Role, Role) {
    let words = if host.reach == Reach::Online
        && !host.paired()
        && !host.native.pairing_requests.is_empty()
    {
        tr("Waiting to pair").to_owned()
    } else if host.reach == Reach::Online
        && host.paired()
        && host.running_app().is_none()
        && host
            .native
            .work
            .as_ref()
            .is_some_and(|w| w.phase == crate::ui::work::WorkSessionPhase::Active)
    {
        tr("Work active").to_owned()
    } else {
        super::pcs::pc_line_of(host).words().to_owned()
    };
    match (host.reach, host.paired()) {
        (Reach::Offline, _) => (words, OUTLINE, OUTLINE),
        (Reach::Unknown, _) => (words, ON_SURFACE_VARIANT, ON_SURFACE_VARIANT),
        (Reach::Online, false) => (words, ON_SURFACE_VARIANT, ON_SURFACE_VARIANT),
        (Reach::Online, true) => (words, OK, OK),
    }
}

/// Delete takes the star off the focused favourite.
pub(super) fn unstar_pressed(ui: &Ui) -> bool {
    ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Delete))
}

/// The last tile of a Home row with more games than fit: how many there are, and the way to see
/// them all.
pub(super) fn all_tile(ui: &mut Ui, count: usize, said: &str, width: f32) -> Response {
    let height = cover_height(width);
    let (rect, _) = ui.allocate_exact_size(vec2(width, height), Sense::hover());
    let response = ui.interact(rect, ui.scope_id().with("all-tile"), Sense::click());
    let label = trf("All {}", &[&count]);
    // "All 12" on the tile; a screen reader hears whose games: "All Steam games, 12".
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, said));
    let ctx = ui.ctx().clone();
    let feel = glass::feel(&ctx, &response, t::FOCUS_SCALE_COVER, t::HOVER_SCALE_COVER);
    let tile = glass::scaled_rect(
        Rect::from_min_size(rect.min, vec2(width, height)),
        feel.scale,
    );
    let mut shapes = Vec::new();
    glass::group(
        &mut shapes,
        &ctx,
        tile,
        t::RADIUS_COVER,
        shade::TINT_GROUP_FILL.get(),
    );
    paint_lift(&mut shapes, &ctx, tile, t::RADIUS_COVER, feel.lift);
    let ink = if feel.hovered || feel.focused {
        *ON_SURFACE
    } else {
        *ON_SURFACE_VARIANT
    };
    let words = ui
        .painter()
        .layout_no_wrap(label, semibold(text::BODY), ink);
    let total = 28.0 + space::S + words.size().y;
    let top = tile.center().y - total / 2.0;
    shapes.extend(icons::shapes(
        Icon::Grid,
        Rect::from_center_size(pos2(tile.center().x, top + 14.0), Vec2::splat(28.0)),
        ink,
    ));
    shapes.push(Shape::galley(
        pos2(
            tile.center().x - words.size().x / 2.0,
            top + 28.0 + space::S,
        ),
        words,
        ink,
    ));
    if let Some(bounds) = focus_bounds(&ctx, tile, &response) {
        glass::focus(&mut shapes, &ctx, bounds, t::RADIUS_COVER, false);
    }
    if feel.focused {
        glass::defer_focused(ui, shapes);
    } else if (feel.scale - 1.0).abs() > 0.001 {
        glass::defer(ui, shapes);
    } else {
        ui.painter().extend(shapes);
    }
    response
}

/// A card's title and subtitle: centred in `rect`, or flush left under it.
/// Draws only the rows whose vertical band intersects `ui.clip_rect()` (plus a one-row buffer and
/// sorted `pinned` row indices such as row 0 or a focused/restored off-screen row), advancing the
/// cursor accurately across skipped blocks so total height and scrollbar metrics never shift.
pub(super) fn draw_culled_rows(
    ui: &mut Ui,
    total: usize,
    row_h: f32,
    pinned: &[usize],
    mut draw: impl FnMut(&mut Ui, usize),
) {
    if total == 0 {
        return;
    }
    let gap = ui.spacing().item_spacing.y;
    let stride = (row_h + gap).max(1.0);
    let top_y = ui.cursor().top();
    let clip = ui.clip_rect().expand2(vec2(0.0, stride + LIFT));
    let first_vis = (((clip.top() - top_y) / stride).floor().max(0.0) as usize).min(total);
    let end_vis = (((clip.bottom() - top_y) / stride).ceil().max(0.0) as usize).min(total);

    let skip_rows = |ui: &mut Ui, count: usize| {
        if count > 0 {
            let height = (count as f32 * stride - gap).max(0.0);
            ui.allocate_space(vec2(1.0, height));
        }
    };

    let mut cursor = 0usize;
    for &p in pinned {
        if p < first_vis && p >= cursor && p < total {
            skip_rows(ui, p - cursor);
            ui.push_id(p, |ui| draw(ui, p));
            cursor = p + 1;
        }
    }
    if first_vis > cursor {
        skip_rows(ui, first_vis - cursor);
        cursor = first_vis;
    }
    for row in cursor..end_vis {
        ui.push_id(row, |ui| draw(ui, row));
    }
    cursor = end_vis;
    for &p in pinned {
        if p >= cursor && p < total {
            skip_rows(ui, p - cursor);
            ui.push_id(p, |ui| draw(ui, p));
            cursor = p + 1;
        }
    }
    skip_rows(ui, total.saturating_sub(cursor));
}

/// Inserts `row` into a tiny sorted pinned-row list without heap allocation.
pub(super) fn push_pinned_row(pinned: &mut Vec<usize>, row: Option<usize>) {
    let Some(row) = row else { return };
    if let Err(pos) = pinned.binary_search(&row) {
        pinned.insert(pos, row);
    }
}

/// The height of a line of Home's List layout.
pub(super) const LIST_ROW_H: f32 = 88.0;

/// A game as a line of Home's List layout: a small cover, the title, and under it `line` (its store and
/// when it was last played) or how it stands on its PC. Lines that follow each other share one surface.
pub(super) fn list_row(
    ui: &mut Ui,
    cover_id: Id,
    name: &str,
    line: &str,
    art: Option<&Art>,
    badge: Badge,
) -> Response {
    const PAD: f32 = 12.0;
    const DOT: f32 = 8.0;
    let cover = {
        let height = LIST_ROW_H - 2.0 * PAD;
        vec2((height * t::COVER_ASPECT).round(), height)
    };
    let left = PAD + cover.x + space::L;
    let rect = surface_row(ui, LIST_ROW_H, left);
    let id = ui.scope_id().with(("list-slot", cover_id));
    let response = ui
        .interact(rect, id, Sense::click())
        .on_hover_cursor(egui::CursorIcon::PointingHand);
    let said = format!("{}, {line}", badge.said(name));
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, said.clone()));
    if !ui.is_rect_visible(rect) {
        return response;
    }
    let ctx = ui.ctx().clone();
    let feel = glass::feel(&ctx, &response, 1.0, 1.0);
    let r = f32::from(radius::CONTROL);
    let inner = rect.shrink(4.0);
    let mut out = Vec::new();
    paint_lift(&mut out, &ctx, inner, r, feel.lift);
    ui.painter().extend(out);
    let image = Rect::from_min_size(rect.min + Vec2::splat(PAD), cover);
    paint_cover(ui, image, cover_id, name, art, false);
    if badge == Badge::NotInstalled {
        let mut veil = Vec::new();
        let r = t::RADIUS_COVER.min(image.width() / 5.0);
        glass::solid(&mut veil, &ctx, image, r, NIGHT.gamma_multiply(0.55));
        ui.painter().extend(veil);
    }
    let end = rect.right() - PAD;
    let left = rect.left() + left;
    let set = |words: String, font: egui::FontId, ink: Color32, room: f32| {
        let mut job = egui::text::LayoutJob::simple_singleline(words, font, ink);
        job.wrap = egui::text::TextWrapping::truncate_at_width(room.max(24.0));
        ui.painter().layout_job(job)
    };
    let upper = set(
        name.to_owned(),
        semibold(text::BODY),
        *ON_SURFACE,
        end - left,
    );
    let dot = badge.dot();
    let below = match badge.words() {
        Some(word) => format!("{word} \u{b7} {line}"),
        None => line.to_owned(),
    };
    let indent = if dot.is_some() { DOT + 6.0 } else { 0.0 };
    let quiet = *ON_SURFACE_VARIANT;
    let lower = set(below, regular(text::LABEL), quiet, end - left - indent);
    let top = rect.center().y - (t::TYPE_BODY_LINE + t::TYPE_SUB_LINE) / 2.0;
    let line = top + t::TYPE_BODY_LINE;
    if let Some(dot) = dot {
        let center = pos2(left + DOT / 2.0, line + t::TYPE_SUB_LINE / 2.0);
        ui.painter().circle_filled(center, DOT / 2.0, dot);
    }
    let y = |at: f32, height: f32, line: f32| at + (line - height) / 2.0;
    let at = pos2(left, y(top, upper.size().y, t::TYPE_BODY_LINE));
    ui.painter().galley(at, upper, *ON_SURFACE);
    let at = pos2(left + indent, y(line, lower.size().y, t::TYPE_SUB_LINE));
    ui.painter().galley(at, lower, quiet);
    if let Some(bounds) = focus_bounds(&ctx, inner, &response) {
        let mut ring = Vec::new();
        glass::focus(&mut ring, &ctx, bounds, r, false);
        glass::defer_focused(ui, ring);
    }
    response
}

#[cfg(test)]
mod host_card_tests {
    use super::*;

    #[test]
    fn host_quick_action_and_status_reflect_running_work_and_pairing() {
        let mut host = crate::hosts::Host::new(
            1,
            crate::config::HostRecord {
                name: "Desk".into(),
                unique_id: "desk-1".into(),
                address: "192.0.2.10".into(),
                http_port: 47989,
                ..Default::default()
            },
        );
        host.reach = Reach::Online;
        assert_eq!(host_status(&host).0, tr("Not paired"));
        assert_eq!(
            host_quick_action(&host).map(|a| a.0),
            Some(tr("Pair").to_owned())
        );

        host.native
            .pairing_requests
            .push(nightjar_policy::http::PairingRequest {
                id: "req-1".into(),
                name: "Deck".into(),
                address: "192.0.2.20".into(),
                age_seconds: 1,
            });
        assert_eq!(host_status(&host).0, tr("Waiting to pair"));

        host.native.pairing_requests.clear();
        host.record.server_certificate = Some("cert".into());
        let native: nightjar_policy::http::NativeCapabilities = serde_json::from_str(
            r#"{"api_version":1,"host":{"name":"Desk","version":"8","unique_id":"desk-1"},"features":["workstation.control.v1"],"permissions":{"list":true,"view":true,"launch":true,"host_control":true}}"#,
        )
        .unwrap();
        let xml =
            include_str!("../../../../app/src/test/resources/protocol/rubylight-30-serverinfo.xml");
        let mut info = nightjar_policy::http::ServerInfo::parse(xml, 47989).unwrap();
        info.capabilities = nightjar_policy::http::HostCapabilities::from_server_info_xml(xml)
            .unwrap()
            .with_native(&native);
        host.info = Some(info);
        host.native.work_offered = true;
        host.native.capabilities = Some(native);
        let mut work = crate::ui::work::WorkHostState::default();
        work.phase = crate::ui::work::WorkSessionPhase::Active;
        host.native.work = Some(work);
        assert_eq!(host_status(&host).0, tr("Work active"));
        assert_eq!(
            host_quick_action(&host).map(|a| a.0),
            Some(tr("Work").to_owned())
        );
    }
}
