//! The stage: a game's art from edge to edge, up behind the bar, with the words that name the game at its
//! start side and what can be done with it right under them. Home and a game's page stand under the same one.

use super::design_tokens as t;
use super::frame::{self, Form};
use super::glass;
use super::*;

mod art;
use art::Fade;
pub(super) use art::{Picture, Sharp};

/// Between a stage's buttons.
pub(super) const ACTION_GAP: f32 = 8.0;
/// The widest the words get beside the art, and their share of the page.
const WORDS_MOST: f32 = 600.0;
const WORDS_SHARE: f32 = 0.4;
/// How far an upright stage's actions stand under its art's end.
const UPRIGHT_FOOT: f32 = 74.0;
/// An upright stage's cover at the end side, and the air over it.
const UPRIGHT_COVER: f32 = 148.0;

/// One line of a stage's words.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Line {
    pub dot: Option<Color32>,
    pub words: String,
    pub ink: Color32,
    /// How many rows it may take: the state and the facts keep to one, what the player has to know is whole.
    pub rows: usize,
}

impl Line {
    pub(super) fn new(words: impl Into<String>, ink: Color32) -> Self {
        Self {
            dot: None,
            words: words.into(),
            ink,
            rows: 1,
        }
    }

    pub(super) fn dot(mut self, dot: Color32) -> Self {
        self.dot = Some(dot);
        self
    }

    pub(super) fn rows(mut self, rows: usize) -> Self {
        self.rows = rows;
        self
    }
}

/// What a stage shows.
pub(super) struct Stage<'a> {
    /// Home's stage or one game's page: each fades for itself.
    pub id: Id,
    /// The game it is about.
    pub game: Id,
    pub picture: Picture,
    /// Over the title: where it runs, or where it is from and how long it was played.
    pub status: Option<Line>,
    pub title: &'a str,
    /// Under the title: its facts, then what the player has to know.
    pub lines: Vec<Line>,
    /// What a page keeps free over the words, under the bar: its way back.
    pub over: f32,
}

/// Where a stage put its parts.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Placed {
    /// Everything it covers, from the window's top to where the page goes on.
    pub stage: Rect,
    /// The title as drawn.
    pub title: Rect,
    /// The room of the actions: from the start side to as far as they may go.
    pub actions: Rect,
    /// The sharp cover.
    pub cover: Option<Rect>,
    /// The words are over the art's foot and the primary action takes the width that is left.
    pub upright: bool,
}

/// The sizes of a stage on one screen, in points from the window's top.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Plan {
    upright: bool,
    /// How far down the art goes, and where the actions end.
    art: f32,
    actions: f32,
    /// Where the page goes on.
    end: f32,
    /// Title size, line and track.
    title: (f32, f32, f32),
    /// Over the title, the facts and the actions.
    gaps: (f32, f32, f32),
}

/// Whether words fit beside the art: a phone and a tablet held upright have them over its foot.
pub(super) fn is_upright(ctx: &egui::Context) -> bool {
    let size = ctx.content_rect().size();
    match Form::of(ctx) {
        Form::Phone => true,
        Form::Handheld => size.x < 1.15 * size.y,
        Form::Desktop | Form::Tv => false,
    }
}

fn plan(ctx: &egui::Context) -> Plan {
    let height = ctx.content_rect().height();
    let safe = safe_area::safe_area(ctx).top;
    let form = Form::of(ctx);
    let display = (
        t::TYPE_DISPLAY_SIZE,
        t::TYPE_DISPLAY_LINE,
        t::TYPE_DISPLAY_TRACK,
    );
    if is_upright(ctx) {
        // The half of an iPhone Duo that stands up is the stage, down to the fold.
        if let Some(fold) = safe_area::duo_fold_across(ctx) {
            let top = ctx.content_rect().top();
            return Plan {
                upright: true,
                art: fold.top() - top,
                actions: fold.top() - top - 16.0,
                end: fold.bottom() - top,
                title: (t::TYPE_HERO_SIZE, t::TYPE_HERO_LINE, t::TYPE_HERO_TRACK),
                gaps: (2.0, 4.0, 16.0),
            };
        }
        let art = (height * 0.45).clamp(300.0, 520.0) + (safe - 44.0).max(0.0);
        let phone = form == Form::Phone;
        return Plan {
            upright: true,
            art,
            actions: art + UPRIGHT_FOOT,
            end: art + UPRIGHT_FOOT,
            title: if phone {
                (t::TYPE_HERO_SIZE, t::TYPE_HERO_LINE, t::TYPE_HERO_TRACK)
            } else {
                (40.0, 44.0, t::TYPE_DISPLAY_TRACK)
            },
            gaps: (2.0, 4.0, 16.0),
        };
    }
    let (end, foot, title, gaps) = match form {
        Form::Desktop | Form::Phone => (
            (height * 0.56).clamp(400.0, 760.0),
            24.0,
            display,
            (6.0, 8.0, 24.0),
        ),
        Form::Tv => (height * 0.511, 12.0, display, (2.0, 4.0, 16.0)),
        Form::Handheld => (
            (height * 0.504).clamp(230.0, 420.0),
            12.0,
            (40.0, 44.0, t::TYPE_DISPLAY_TRACK),
            (2.0, 4.0, 16.0),
        ),
    };
    let end = end + safe;
    Plan {
        upright: false,
        art: end + 64.0,
        actions: end - foot,
        end,
        title,
        gaps,
    }
}

/// A title in at most two rows `width` wide: a long one gets smaller before it is cut, and a word is never
/// broken in two.
fn title_galley(
    ui: &Ui,
    title: &str,
    (size, line, track): (f32, f32, f32),
    width: f32,
) -> std::sync::Arc<egui::Galley> {
    let set = |scale: f32| {
        let size = (size * scale).round();
        let format = egui::TextFormat {
            font_id: bold(size),
            color: *ON_SURFACE,
            extra_letter_spacing: track * scale,
            line_height: Some((line * scale).round()),
            ..Default::default()
        };
        let mut job = egui::text::LayoutJob::single_section(title.to_owned(), format);
        job.wrap = egui::text::TextWrapping {
            max_width: width,
            max_rows: 2,
            break_anywhere: false,
            overflow_character: Some('\u{2026}'),
        };
        ui.painter().layout_job(job)
    };
    let longest = title
        .split_whitespace()
        .map(|word| chrome::measure(ui, word, bold(size)))
        .fold(0.0, f32::max);
    for scale in [1.0, 0.84] {
        let galley = set(scale);
        if !galley.elided && longest * scale <= width {
            return galley;
        }
    }
    set(0.7)
}

const DOT: f32 = 8.0;
const DOT_GAP: f32 = 8.0;

fn line_galley(ui: &Ui, line: &Line, width: f32) -> std::sync::Arc<egui::Galley> {
    let format = egui::TextFormat {
        font_id: regular(text::BODY),
        color: line.ink,
        line_height: Some(t::TYPE_BODY_LINE),
        ..Default::default()
    };
    let indent = if line.dot.is_some() {
        DOT + DOT_GAP
    } else {
        0.0
    };
    let mut job = egui::text::LayoutJob::single_section(line.words.clone(), format);
    job.wrap = egui::text::TextWrapping {
        max_width: (width - indent).max(1.0),
        max_rows: line.rows,
        break_anywhere: line.rows == 1,
        overflow_character: Some('\u{2026}'),
    };
    ui.painter().layout_job(job)
}

fn paint_line(ui: &Ui, at: Pos2, line: &Line, galley: std::sync::Arc<egui::Galley>) {
    let mut left = at.x;
    if let Some(dot) = line.dot {
        let center = pos2(left + DOT / 2.0, at.y + t::TYPE_BODY_LINE / 2.0);
        ui.painter().circle_filled(center, DOT / 2.0, dot);
        left += DOT + DOT_GAP;
    }
    ui.painter().galley(pos2(left, at.y), galley, line.ink);
}

impl Stage<'_> {
    /// Paints the stage at the top of a page that starts at the window's top, and leaves the page where it
    /// goes on. The caller puts the actions in their room.
    pub(super) fn show(self, ui: &mut Ui) -> Placed {
        let ctx = ui.ctx().clone();
        let screen = ctx.content_rect();
        let safe = safe_area::safe_area(&ctx).top;
        let page = ui.available_rect_before_wrap();
        let top = page.top();
        let mut plan = plan(&ctx);
        let width = if plan.upright {
            page.width().min(WORDS_MOST)
        } else {
            (page.width() * WORDS_SHARE).min(WORDS_MOST)
        };

        let status = self
            .status
            .as_ref()
            .map(|line| line_galley(ui, line, width));
        let title = title_galley(ui, self.title, plan.title, width);
        let lines: Vec<_> = self
            .lines
            .iter()
            .map(|line| line_galley(ui, line, width))
            .collect();
        let (over_title, over_facts, over_actions) = plan.gaps;
        let mut height = title.size().y + over_actions + Size::STAGE.height;
        if let Some(status) = &status {
            height += status.size().y + over_title;
        }
        for line in &lines {
            height += line.size().y + over_facts;
        }
        // Words that need more than the stage has make it taller, not shorter of breath.
        let least = if plan.upright {
            frame::bar_band(&ctx).max + 12.0
        } else {
            frame::bar_end(&ctx) + self.over.max(4.0)
        };
        let short = (least - (plan.actions - height)).max(0.0);
        plan.art += short;
        plan.actions += short;
        plan.end += short;

        let mut y = top + plan.actions - height;
        let words_top = y;
        let art = Rect::from_min_max(
            pos2(screen.left(), top),
            pos2(screen.right(), top + plan.art),
        );
        let fade = Fade::step(&ctx, self.id, self.game, self.picture);
        let painted = !matches!((&fade.now, &fade.was), (Picture::Plain, None));
        if painted && ui.is_rect_visible(art) {
            fade.paint(ui, art, plan.upright);
            if plan.upright {
                let bar = Form::of(&ctx) != Form::Phone;
                art::paint_scrim_upright(ui, art, safe, bar, words_top);
            } else {
                art::paint_scrim(ui, art, safe);
            }
        }
        let cover = place_cover(&ctx, &plan, page, top);
        paint_covers(ui, &fade, cover);

        if let (Some(line), Some(galley)) = (&self.status, status) {
            let h = galley.size().y;
            paint_line(ui, pos2(page.left(), y), line, galley);
            y += h + over_title;
        }
        let title_rect = Rect::from_min_size(pos2(page.left(), y), title.size());
        ui.painter().galley(title_rect.min, title, *ON_SURFACE);
        y = title_rect.bottom();
        for (line, galley) in self.lines.iter().zip(lines) {
            y += over_facts;
            let h = galley.size().y;
            paint_line(ui, pos2(page.left(), y), line, galley);
            y += h;
        }
        let row = top + plan.actions - Size::STAGE.height;
        let end = match cover.filter(|_| fade.now.sharp().is_some() && !plan.upright) {
            Some(cover) => cover.left() - 24.0,
            None => page.right(),
        };
        let actions =
            Rect::from_min_max(pos2(page.left(), row), pos2(end, row + Size::STAGE.height));
        let stage = Rect::from_min_max(
            pos2(screen.left(), top),
            pos2(screen.right(), top + plan.end),
        );
        ui.advance_cursor_after_rect(Rect::from_min_max(
            page.min,
            pos2(page.right(), stage.bottom()),
        ));
        Placed {
            stage,
            title: title_rect,
            actions,
            cover: fade.now.sharp().map(|_| cover),
            upright: plan.upright,
        }
    }
}

/// Where a cover stands on a stage: at the end side, on a wide one from under the bar to the actions' foot.
fn place_cover(ctx: &egui::Context, plan: &Plan, page: Rect, top: f32) -> Rect {
    if plan.upright {
        let at = top + frame::bar_band(ctx).max + 12.0;
        let size = vec2(UPRIGHT_COVER, cover_height(UPRIGHT_COVER));
        return Rect::from_min_size(pos2(page.right() - size.x, at), size);
    }
    let bottom = top + plan.actions;
    let height = bottom - (top + frame::bar_end(ctx) + 8.0);
    let width = (height * t::COVER_ASPECT).round();
    Rect::from_min_max(
        pos2(page.right() - width, bottom - height),
        pos2(page.right(), bottom),
    )
}

/// The sharp cover, fading from the one before it in the same place.
fn paint_covers(ui: &Ui, fade: &Fade, rect: Rect) {
    let paint = |sharp: &Sharp, alpha: f32| {
        if alpha <= 0.0 {
            return;
        }
        let mut shapes = Vec::new();
        let (r, art) = (t::RADIUS_COVER, sharp.art.as_ref());
        let width = rect.width();
        cover_art(
            ui,
            &mut shapes,
            rect,
            width,
            r,
            sharp.id,
            &sharp.title,
            art,
            true,
        );
        let mut painter = ui.painter().clone();
        painter.multiply_opacity(alpha);
        painter.extend(shapes);
    };
    let now = fade.now.sharp();
    if let Some(was) = fade.was.as_ref().and_then(Picture::sharp) {
        let stays = if now.is_some() { 1.0 } else { fade.leaving() };
        paint(was, stays);
    }
    if let Some(now) = now {
        paint(now, fade.along);
    }
}

/// A play time in the words the launcher uses for one: "45 min", "2.5 h", "42 h".
pub(super) fn format_playtime(minutes: u64) -> Option<String> {
    if minutes == 0 {
        return None;
    }
    if minutes < 60 {
        return Some(trf("{} min", &[&minutes.to_string()]));
    }
    let hours = if minutes >= 600 || minutes.is_multiple_of(60) {
        ((minutes + 30) / 60).to_string()
    } else {
        let rounded = ((minutes as f64 / 60.0) * 10.0).round() / 10.0;
        if (rounded - rounded.round()).abs() < 0.05 {
            (rounded.round() as u64).to_string()
        } else {
            format!("{rounded:.1}")
        }
    };
    Some(trf("{} h", &[&hours]))
}

/// Whether `minutes` of play are worth a line, and that line: "24 h played".
pub(super) fn played_words(minutes: Option<u64>) -> Option<String> {
    minutes
        .and_then(format_playtime)
        .map(|time| trf("{} played", &[&time]))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn format_playtime_covers_minutes_tenths_and_whole_hours() {
        assert_eq!(format_playtime(0), None);
        assert_eq!(format_playtime(45).as_deref(), Some("45 min"));
        assert_eq!(format_playtime(60).as_deref(), Some("1 h"));
        assert_eq!(format_playtime(90).as_deref(), Some("1.5 h"));
        assert_eq!(format_playtime(150).as_deref(), Some("2.5 h"));
        assert_eq!(format_playtime(600).as_deref(), Some("10 h"));
        assert_eq!(format_playtime(2520).as_deref(), Some("42 h"));
    }
}
