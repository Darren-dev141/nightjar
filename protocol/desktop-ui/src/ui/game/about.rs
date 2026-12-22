//! What a game is: its synopsis, how it is rated as two rings, and its facts in a small grid. All of it is
//! IGDB's, which the heading says.

use std::f32::consts::{FRAC_PI_2, TAU};

use nightjar_policy::game_info::cache::Facts;

use super::*;

/// A rating's ring, and how thick its line is.
const RING: f32 = 48.0;
const RING_LINE: f32 = 4.0;
/// The widest running text gets: about sixty characters.
const TEXT_MOST: f32 = 560.0;

fn filled(text: Option<&String>) -> Option<&str> {
    text.map(|s| s.trim()).filter(|s| !s.is_empty())
}

/// Whether there is anything to say about the game.
pub(super) fn says_something(facts: &Facts) -> bool {
    filled(facts.summary.as_ref()).is_some()
        || facts.rating.is_some()
        || facts.aggregated_rating.is_some()
        || !grid(facts, false).is_empty()
}

/// The facts as names and values. A TV leaves out the genres: its stage says them, and its screen is low.
fn grid(facts: &Facts, tv: bool) -> Vec<(&'static str, String)> {
    use nightjar_policy::game_info::library::hours;
    let list = |values: &[String]| {
        let named: Vec<&str> = values
            .iter()
            .map(|v| v.trim())
            .filter(|v| !v.is_empty())
            .collect();
        (!named.is_empty()).then(|| named.join(", "))
    };
    let time = |label: &'static str, seconds: Option<u64>| {
        let hours = hours(seconds)?;
        Some(format!("{} {}", tr(label), trf("{} h", &[&hours])))
    };
    let times: Vec<String> = [
        time(en("Story"), facts.hastily),
        time(en("Story + extras"), facts.normally),
        time(en("Everything"), facts.completely),
    ]
    .into_iter()
    .flatten()
    .collect();
    [
        (
            tr("Publisher"),
            filled(facts.publisher.as_ref()).map(str::to_owned),
        ),
        (
            tr("Released"),
            facts.release_year.map(|year| year.to_string()),
        ),
        (tr("Genres"), list(&facts.genres).filter(|_| !tv)),
        (tr("Themes"), list(&facts.themes).filter(|_| !tv)),
        (
            tr("Time to beat"),
            (!times.is_empty()).then(|| times.join("\n")),
        ),
    ]
    .into_iter()
    .filter_map(|(name, value)| Some((name, value?)))
    .collect()
}

/// A count in few characters: 394200 is "394k", 12500 is "12.5k".
fn short_count(count: u32) -> String {
    if count >= 1_000_000 {
        let millions = f64::from(count) / 1_000_000.0;
        if millions >= 10.0 {
            format!("{millions:.0}M")
        } else {
            format!("{millions:.1}M")
        }
    } else if count >= 100_000 {
        format!("{}k", (count + 500) / 1_000)
    } else if count >= 1_000 {
        let rounded = (f64::from(count) / 100.0).round() / 10.0;
        if (rounded - rounded.round()).abs() < 0.05 {
            format!("{rounded:.0}k")
        } else {
            format!("{rounded:.1}k")
        }
    } else {
        count.to_string()
    }
}

/// The colour of a score out of 100.
fn score_color(score: u8) -> Color32 {
    if high_contrast() {
        return *ON_SURFACE;
    }
    let (night, day) = match score {
        75.. => (t::RATING_GOOD, t::DAY_RATING_GOOD),
        50..=74 => (t::RATING_MID, t::DAY_RATING_MID),
        _ => (t::RATING_LOW, t::DAY_RATING_LOW),
    };
    if look() == Look::Day { day } else { night }
}

/// A score as a part of a ring, from the top clockwise.
fn ring_shapes(center: Pos2, score: u8) -> Vec<Shape> {
    let radius = (RING - RING_LINE) / 2.0;
    let track = Stroke::new(RING_LINE, shade::TINT_TRACK_FILL.get());
    let mut out = vec![Shape::circle_stroke(center, radius, track)];
    let score = score.min(100);
    if score > 0 {
        let sweep = f32::from(score) / 100.0 * TAU;
        let steps = ((sweep / TAU * 72.0).ceil() as usize).max(8);
        let line = (0..=steps)
            .map(|n| {
                let a = -FRAC_PI_2 + sweep * n as f32 / steps as f32;
                center + radius * vec2(a.cos(), a.sin())
            })
            .collect();
        out.push(Shape::line(
            line,
            Stroke::new(RING_LINE, score_color(score)),
        ));
    }
    out
}

fn words(
    text: &str,
    font: egui::FontId,
    line: f32,
    ink: Color32,
    room: f32,
) -> egui::text::LayoutJob {
    let format = egui::TextFormat {
        font_id: font,
        color: ink,
        line_height: Some(line),
        ..Default::default()
    };
    let mut job = egui::text::LayoutJob::single_section(text.to_owned(), format);
    job.wrap.max_width = room;
    job
}

/// A rating: its ring with the score inside, who rated and how many.
fn rating(ui: &mut Ui, score: u8, who: &str, count: Option<String>) {
    const GAP: f32 = 12.0;
    let who_said = who.to_owned();
    let who = ui
        .painter()
        .layout_no_wrap(who.to_owned(), semibold(t::TYPE_BODY_SIZE), *ON_SURFACE);
    let count = count.map(|count| {
        ui.painter()
            .layout_no_wrap(count, regular(t::TYPE_SUB_SIZE), *ON_SURFACE_VARIANT)
    });
    let text_w = who.size().x.max(count.as_ref().map_or(0.0, |c| c.size().x));
    let size = vec2(RING + GAP + text_w, RING);
    let (rect, response) = ui.allocate_exact_size(size, Sense::hover());
    let said = match &count {
        Some(count) => format!("{who_said}: {score}, {}", count.text()),
        None => format!("{who_said}: {score}"),
    };
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, said.clone()));
    let center = pos2(rect.left() + RING / 2.0, rect.center().y);
    ui.painter().extend(ring_shapes(center, score));
    let number =
        ui.painter()
            .layout_no_wrap(score.to_string(), bold(t::TYPE_BODY_SIZE), *ON_SURFACE);
    let at = crate::glyphs::centred_on_ink(&number, center);
    ui.painter().galley(at, number, *ON_SURFACE);
    let left = rect.left() + RING + GAP;
    let height = who.size().y + count.as_ref().map_or(0.0, |c| c.size().y);
    let top = rect.center().y - height / 2.0;
    let below = top + who.size().y;
    ui.painter().galley(pos2(left, top), who, *ON_SURFACE);
    if let Some(count) = count {
        ui.painter()
            .galley(pos2(left, below), count, *ON_SURFACE_VARIANT);
    }
}

pub(super) fn show(ui: &mut Ui, facts: &Facts, tv: bool) {
    let heading = column_heading(ui, tr("About"));
    let quiet = *ON_SURFACE_VARIANT;
    let font = regular(t::TYPE_CAPTION_SIZE);
    let source = ui
        .painter()
        .layout_no_wrap("IGDB.com".to_owned(), font, quiet);
    let at = pos2(
        heading.right() - source.size().x,
        heading.center().y - source.size().y / 2.0,
    );
    ui.painter().galley(at, source, quiet);
    let room = ui.available_width();
    let mut between = 0.0;
    if let Some(summary) = filled(facts.summary.as_ref()) {
        let ink = *ON_SURFACE;
        let font = regular(t::TYPE_BODY_SIZE);
        let mut job = words(summary, font, t::TYPE_BODY_LINE, ink, room.min(TEXT_MOST));
        // A TV keeps the facts in sight under it.
        job.wrap.max_rows = if tv { 2 } else { 8 };
        job.wrap.overflow_character = Some('\u{2026}');
        let galley = cut_after_a_word(ui, job);
        let cut = galley.text() != summary;
        let (rect, response) = ui.allocate_exact_size(galley.size(), Sense::hover());
        response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, summary));
        ui.painter().galley(rect.min, galley, ink);
        if cut {
            response.on_hover_text(summary);
        }
        between = space::L;
    }
    let ratings = [
        (
            facts.rating,
            tr("Member rating"),
            facts
                .rating_count
                .filter(|&n| n > 0)
                .map(|n| trf("{} ratings", &[&short_count(n)])),
        ),
        (
            facts.aggregated_rating,
            tr("Critic rating"),
            facts
                .aggregated_rating_count
                .filter(|&n| n > 0)
                .map(|n| trf("{} reviews", &[&short_count(n)])),
        ),
    ];
    if ratings.iter().any(|(score, ..)| score.is_some()) {
        ui.add_space(between);
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(space::XXL, space::M);
            for (score, who, count) in ratings {
                if let Some(score) = score {
                    rating(ui, score, who, count);
                }
            }
        });
        between = space::L;
    }
    let facts = grid(facts, tv);
    if facts.is_empty() {
        return;
    }
    ui.add_space(between);
    let columns = if tv { facts.len() } else { 2 };
    let gap = vec2(space::XL, space::M);
    let width = if tv {
        // As wide as they need: three short facts in one line.
        None
    } else {
        Some(((room - gap.x) / 2.0).max(1.0))
    };
    for line in facts.chunks(columns) {
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = gap.x;
            for (name, value) in line {
                fact(ui, name, value, width);
            }
        });
        ui.add_space(gap.y);
    }
}

/// A fact's name over its value.
fn fact(ui: &mut Ui, name: &str, value: &str, width: Option<f32>) {
    let room = width.unwrap_or(f32::INFINITY);
    let quiet = *ON_SURFACE_VARIANT;
    let name_font = regular(t::TYPE_SUB_SIZE);
    let key = words(name, name_font, t::TYPE_SUB_LINE, quiet, room);
    let value_font = semibold(t::TYPE_BODY_SIZE);
    let text = words(value, value_font, t::TYPE_BODY_LINE, *ON_SURFACE, room);
    let (key, text) = (ui.painter().layout_job(key), ui.painter().layout_job(text));
    let size = vec2(
        width.unwrap_or_else(|| key.size().x.max(text.size().x)),
        key.size().y + text.size().y,
    );
    let (rect, response) = ui.allocate_exact_size(size, Sense::hover());
    let said = format!("{name}: {}", value.replace('\n', ", "));
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, said.clone()));
    let below = rect.top() + key.size().y;
    ui.painter().galley(rect.min, key, quiet);
    ui.painter()
        .galley(pos2(rect.left(), below), text, *ON_SURFACE);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts_are_said_in_few_characters() {
        for (count, said) in [
            (42, "42"),
            (999, "999"),
            (1_000, "1k"),
            (12_500, "12.5k"),
            (394_200, "394k"),
            (1_450_000, "1.4M"),
        ] {
            assert_eq!(short_count(count), said);
        }
    }

    #[test]
    fn a_score_has_the_colour_of_its_third() {
        crate::theme::own_palette();
        assert_eq!(score_color(92), t::RATING_GOOD);
        assert_eq!(score_color(75), t::RATING_GOOD);
        assert_eq!(score_color(64), t::RATING_MID);
        assert_eq!(score_color(38), t::RATING_LOW);
    }

    #[test]
    fn a_ring_stays_in_its_place() {
        crate::theme::own_palette();
        let center = pos2(120.0, 120.0);
        let place = Rect::from_center_size(center, Vec2::splat(RING)).expand(1.0);
        for shape in ring_shapes(center, 88) {
            let bounds = shape.visual_bounding_rect();
            assert!(place.contains_rect(bounds), "{bounds:?}");
        }
    }

    #[test]
    fn there_is_an_about_only_with_something_in_it() {
        let mut facts = Facts::default();
        assert!(!says_something(&facts));
        facts.publisher = Some("   ".into());
        assert!(!says_something(&facts));
        facts.summary = Some("One lamp and a sea nobody has charted.".into());
        assert!(says_something(&facts));
        facts.summary = None;
        facts.rating = Some(91);
        assert!(says_something(&facts));
    }
}
