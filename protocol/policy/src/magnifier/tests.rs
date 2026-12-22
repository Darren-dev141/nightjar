//! The lens on phones, tablets and windows: placement, zoom, size and whose pointer is whose.

use super::*;

const FULL: Rect = Rect::new(0.0, 0.0, 2400.0, 1080.0);

fn view(picture: Rect, screen: Rect) -> View {
    View {
        picture,
        screen,
        density: 2.0,
    }
}

fn open_with(saved: Saved, view: View) -> Magnifier {
    let mut lens = Magnifier::new(saved);
    lens.set_view(view);
    lens.set_open(true);
    lens
}

fn open_at(spot: (f32, f32)) -> Magnifier {
    open_with(
        Saved {
            spot,
            ..Saved::default()
        },
        view(FULL, FULL),
    )
}

fn near(a: f32, b: f32) -> bool {
    (a - b).abs() < 0.05
}

fn assert_near(a: Rect, b: Rect) {
    assert!(
        near(a.x, b.x) && near(a.y, b.y) && near(a.w, b.w) && near(a.h, b.h),
        "{a:?} is not {b:?}"
    );
}

fn assert_inside(inner: Rect, outer: Rect) {
    assert!(
        inner.x >= outer.x - 0.05
            && inner.y >= outer.y - 0.05
            && inner.right() <= outer.right() + 0.05
            && inner.bottom() <= outer.bottom() + 0.05,
        "{inner:?} is not inside {outer:?}"
    );
}

fn middle(rect: Rect) -> (f32, f32) {
    (rect.x + rect.w / 2.0, rect.y + rect.h / 2.0)
}

/// A place on the lens that is neither the close button nor the handle.
fn body(lens: &Magnifier) -> (f32, f32) {
    let lens = lens.placement().unwrap().lens;
    (lens.x + 20.0, lens.y + lens.h / 2.0)
}

#[test]
fn it_starts_closed_and_opens_only_when_asked() {
    let mut lens = Magnifier::new(Saved::default());
    lens.set_view(view(FULL, FULL));
    assert!(!lens.is_open());
    assert_eq!(lens.placement(), None);
    assert!(!lens.down(1, (2000.0, 200.0)));
    lens.set_open(true);
    assert!(lens.placement().is_some());
}

#[test]
fn every_spot_keeps_the_lens_and_what_it_shows_inside_the_picture() {
    for x in 0..=10 {
        for y in 0..=10 {
            for zoom in [MIN_ZOOM, 2.0, MAX_ZOOM] {
                let lens = open_with(
                    Saved {
                        spot: (x as f32 / 10.0, y as f32 / 10.0),
                        zoom,
                        ..Saved::default()
                    },
                    view(FULL, FULL),
                );
                let placement = lens.placement().unwrap();
                assert_inside(placement.lens, FULL);
                assert_inside(placement.source(), FULL);
                assert_inside(placement.source(), placement.lens);
                assert!(near(placement.source().w * zoom, placement.lens.w));
            }
        }
    }
}

#[test]
fn a_lens_in_a_corner_shows_that_corner() {
    let placement = open_at((0.0, 0.0)).placement().unwrap();
    assert_eq!((placement.lens.x, placement.lens.y), (0.0, 0.0));
    assert_eq!((placement.source().x, placement.source().y), (0.0, 0.0));

    let placement = open_at((1.0, 1.0)).placement().unwrap();
    assert!(near(placement.source().right(), 2400.0));
    assert!(near(placement.source().bottom(), 1080.0));

    let placement = open_at((0.5, 0.5)).placement().unwrap();
    assert!(near(middle(placement.source()).0, middle(placement.lens).0));
}

#[test]
fn it_stays_off_the_black_bars() {
    let picture = Rect::new(240.0, 0.0, 1920.0, 1080.0);
    for spot in [(0.0, 0.0), (1.0, 1.0), (0.3, 0.9)] {
        let lens = open_with(
            Saved {
                spot,
                ..Saved::default()
            },
            view(picture, FULL),
        );
        assert_inside(lens.placement().unwrap().lens, picture);
    }
}

#[test]
fn a_picture_larger_than_the_screen_keeps_the_lens_on_the_screen() {
    let picture = Rect::new(0.0, -135.0, 2400.0, 1350.0);
    for y in [0.0, 0.05, 0.5, 1.0] {
        let lens = open_with(
            Saved {
                spot: (0.5, y),
                ..Saved::default()
            },
            view(picture, FULL),
        );
        let placement = lens.placement().unwrap();
        assert_inside(placement.lens, FULL);
        assert_inside(placement.source(), FULL);
    }
}

#[test]
fn a_rotation_keeps_the_spot_and_stays_on_the_screen() {
    let mut lens = open_at((0.9, 0.1));
    let before = lens.saved();
    let screen = Rect::new(0.0, 0.0, 1080.0, 2400.0);
    let picture = Rect::new(0.0, 896.25, 1080.0, 607.5);
    lens.set_view(view(picture, screen));
    let placement = lens.placement().unwrap();
    assert_inside(placement.lens, picture);
    assert_eq!(lens.saved(), before);
    assert!(near(placement.spot.0, 972.0));
    lens.set_view(view(FULL, FULL));
    assert_eq!(lens.placement(), open_at((0.9, 0.1)).placement());
}

#[test]
fn panning_the_picture_away_does_not_lose_the_spot() {
    let mut lens = open_at((0.1, 0.5));
    lens.set_view(view(Rect::new(-2400.0, -540.0, 4800.0, 2160.0), FULL));
    assert_eq!(lens.placement().unwrap().lens.x, 0.0);
    assert_eq!(lens.saved().spot, (0.1, 0.5));
}

#[test]
fn too_little_room_means_no_lens_until_there_is_some() {
    let mut lens = open_at((0.5, 0.5));
    let small = Rect::new(0.0, 0.0, 600.0, 300.0);
    lens.set_view(view(small, small));
    assert_eq!(lens.placement(), None);
    assert!(lens.is_open());
    assert!(!lens.down(1, (300.0, 150.0)));
    lens.set_view(view(FULL, FULL));
    assert!(lens.placement().is_some());
    // Nothing on the screen at all, and a view that says nothing.
    lens.set_view(view(Rect::new(5000.0, 0.0, 100.0, 100.0), FULL));
    assert_eq!(lens.placement(), None);
    lens.set_view(view(Rect::new(f32::NAN, 0.0, 100.0, 100.0), FULL));
    assert_eq!(lens.placement(), None);
    lens.set_view(View {
        density: 0.0,
        ..view(FULL, FULL)
    });
    assert_eq!(lens.placement(), None);
}

#[test]
fn saved_values_from_anywhere_are_brought_into_range() {
    let broken = Saved {
        spot: (f32::NAN, 7.0),
        size: (f32::INFINITY, -1.0),
        zoom: 1000.0,
    };
    let checked = Magnifier::new(broken).saved();
    assert_eq!(checked.spot, (Saved::default().spot.0, 1.0));
    assert_eq!(checked.size, (Saved::default().size.0, 0.05));
    assert_eq!(checked.zoom, MAX_ZOOM);
    let placement = open_with(broken, view(FULL, FULL)).placement().unwrap();
    assert!(placement.lens.h >= MIN_SIDE_DP * 2.0);
    assert_eq!(Saved::default().checked(), Saved::default());
}

#[test]
fn the_close_button_and_the_handle_are_full_targets_inside_the_smallest_lens() {
    let lens = open_with(
        Saved {
            size: (0.05, 0.05),
            ..Saved::default()
        },
        view(FULL, FULL),
    );
    let placement = lens.placement().unwrap();
    assert_eq!(placement.lens.w, MIN_SIDE_DP * 2.0);
    for target in [placement.close, placement.handle] {
        assert_eq!((target.w, target.h), (TARGET_DP * 2.0, TARGET_DP * 2.0));
        assert_inside(target, placement.lens);
    }
    assert_eq!(placement.close.intersection(&placement.handle), None);
}

#[test]
fn a_finger_drags_the_lens_and_it_follows_exactly() {
    let mut lens = open_at((0.5, 0.5));
    let before = lens.placement().unwrap().lens;
    let from = body(&lens);
    assert!(lens.down(7, from));
    assert!(lens.moved(7, (from.0 + 150.0, from.1 - 90.0)));
    let after = lens.placement().unwrap().lens;
    assert_near(
        after,
        Rect::new(before.x + 150.0, before.y - 90.0, before.w, before.h),
    );
    // Past the edge and back: the finger finds the lens where it left it.
    assert!(lens.moved(7, (from.0 + 9000.0, from.1)));
    assert!(near(lens.placement().unwrap().lens.right(), 2400.0));
    assert!(lens.moved(7, from));
    assert_near(lens.placement().unwrap().lens, before);
    assert_eq!(lens.up(7, from), Lift::Own);
    assert!(lens.is_open());
}

#[test]
fn a_drag_follows_the_finger_with_a_picture_larger_than_the_screen() {
    let mut lens = open_with(
        Saved {
            spot: (0.5, 0.5),
            ..Saved::default()
        },
        view(Rect::new(-600.0, -270.0, 4800.0, 2160.0), FULL),
    );
    let before = lens.placement().unwrap().lens;
    let from = body(&lens);
    lens.down(1, from);
    lens.moved(1, (from.0 - 80.0, from.1 + 40.0));
    let after = lens.placement().unwrap().lens;
    assert!(near(after.x, before.x - 80.0) && near(after.y, before.y + 40.0));
}

#[test]
fn a_finger_that_starts_in_the_game_stays_the_games() {
    let mut lens = open_at((0.9, 0.1));
    let on_lens = body(&lens);
    assert!(!lens.down(1, (100.0, 900.0)));
    assert!(!lens.moved(1, on_lens));
    assert_eq!(lens.up(1, on_lens), Lift::Elsewhere);
    assert!(lens.is_open());
}

#[test]
fn a_finger_that_leaves_the_lens_stays_the_lenss() {
    let mut lens = open_at((0.0, 0.0));
    let from = body(&lens);
    assert!(lens.down(1, from));
    // The lens stops at the picture's edge, the finger does not.
    assert!(lens.moved(1, (from.0 - 400.0, from.1 - 400.0)));
    assert!(
        !lens
            .placement()
            .unwrap()
            .lens
            .contains((from.0 - 400.0, from.1 - 400.0))
    );
    assert!(lens.holds_pointers());
    assert_eq!(lens.up(1, (-300.0, -300.0)), Lift::Own);
    assert!(!lens.holds_pointers());
}

#[test]
fn a_finger_in_the_game_and_one_on_the_lens_do_not_meet() {
    let mut lens = open_at((0.9, 0.1));
    let zoom = lens.saved().zoom;
    let on_lens = body(&lens);
    assert!(!lens.down(1, (100.0, 900.0)));
    assert!(lens.down(2, on_lens));
    assert!(!lens.moved(1, (400.0, 500.0)));
    assert!(lens.moved(2, (on_lens.0 - 50.0, on_lens.1)));
    // One finger on the lens moves it; it takes two for a pinch.
    assert_eq!(lens.saved().zoom, zoom);
    assert_eq!(lens.up(1, (400.0, 500.0)), Lift::Elsewhere);
    assert_eq!(lens.up(2, on_lens), Lift::Own);
}

#[test]
fn the_close_button_closes_on_the_lift() {
    let mut lens = open_at((0.5, 0.5));
    let close = middle(lens.placement().unwrap().close);
    assert!(lens.down(1, close));
    assert!(lens.is_open());
    assert_eq!(lens.up(1, close), Lift::Closed);
    assert!(!lens.is_open());
    assert_eq!(lens.up(1, close), Lift::Elsewhere);
}

#[test]
fn leaving_the_close_button_or_a_second_finger_closes_nothing() {
    let mut lens = open_at((0.5, 0.5));
    let before = lens.placement();
    let close = middle(before.unwrap().close);
    lens.down(1, close);
    lens.moved(1, (close.0, close.1 + 300.0));
    assert_eq!(lens.up(1, (close.0, close.1 + 300.0)), Lift::Own);
    assert_eq!(lens.placement(), before);

    lens.down(1, close);
    lens.down(2, body(&lens));
    assert_eq!(lens.up(1, close), Lift::Own);
    assert_eq!(lens.up(2, body(&lens)), Lift::Own);
    assert!(lens.is_open());
}

#[test]
fn fingers_still_down_when_it_closes_never_reach_the_game() {
    let mut lens = open_at((0.5, 0.5));
    let on_lens = body(&lens);
    lens.down(1, on_lens);
    lens.set_open(false);
    assert!(lens.holds_pointers());
    assert!(lens.moved(1, (10.0, 10.0)));
    assert!(!lens.down(2, on_lens));
    assert_eq!(lens.up(1, (10.0, 10.0)), Lift::Own);
    assert!(!lens.holds_pointers());
    assert!(!lens.down(3, on_lens));
}

#[test]
fn a_pinch_zooms_within_its_range_and_moves_nothing() {
    let mut lens = open_at((0.5, 0.5));
    let before = lens.placement().unwrap();
    let at = middle(before.lens);
    lens.down(1, (at.0 - 60.0, at.1));
    lens.down(2, (at.0 + 60.0, at.1));
    lens.moved(2, (at.0 + 120.0, at.1));
    let after = lens.placement().unwrap();
    assert!(near(after.zoom, before.zoom * 1.5));
    assert_eq!(after.lens, before.lens);
    lens.moved(2, (at.0 + 5000.0, at.1));
    assert_eq!(lens.saved().zoom, MAX_ZOOM);
    // It turns round at once, not after the way past the limit.
    lens.moved(2, (at.0 + 2470.0, at.1));
    assert!(near(lens.saved().zoom, MAX_ZOOM / 2.0));
    lens.moved(2, (at.0 - 60.0, at.1));
    assert_eq!(lens.saved().zoom, MIN_ZOOM);
    assert!(lens.saved().zoom.is_finite());
}

#[test]
fn what_is_left_of_a_pinch_does_not_drag() {
    let mut lens = open_at((0.5, 0.5));
    let at = middle(lens.placement().unwrap().lens);
    lens.down(1, (at.0 - 60.0, at.1));
    lens.down(2, (at.0 + 60.0, at.1));
    lens.down(3, at);
    assert_eq!(lens.up(1, (at.0 - 60.0, at.1)), Lift::Own);
    let before = lens.placement();
    assert!(lens.moved(2, (at.0 + 300.0, at.1 + 300.0)));
    assert_eq!(lens.placement(), before);
}

#[test]
fn the_handle_resizes_about_the_opposite_corner() {
    let mut lens = open_at((0.4, 0.4));
    let before = lens.placement().unwrap().lens;
    let handle = middle(lens.placement().unwrap().handle);
    lens.down(1, handle);
    lens.moved(1, (handle.0 + 100.0, handle.1 + 60.0));
    assert_near(
        lens.placement().unwrap().lens,
        Rect::new(before.x, before.y, before.w + 100.0, before.h + 60.0),
    );
    // Neither past the smallest and largest size nor past the picture.
    lens.moved(1, (handle.0 - 5000.0, handle.1 - 5000.0));
    let least = MIN_SIDE_DP * 2.0;
    assert_near(
        lens.placement().unwrap().lens,
        Rect::new(before.x, before.y, least, least),
    );
    lens.moved(1, (handle.0 + 5000.0, handle.1 + 5000.0));
    let largest = lens.placement().unwrap().lens;
    assert_inside(largest, FULL);
    assert!(near(largest.x, before.x) && near(largest.y, before.y));
    assert!(largest.w <= 2400.0 * MAX_COVER + 0.05);
}

#[test]
fn a_size_survives_a_smaller_screen() {
    let mut lens = open_with(
        Saved {
            size: (1.4, 0.6),
            ..Saved::default()
        },
        view(FULL, FULL),
    );
    let before = lens.placement();
    let small = Rect::new(0.0, 0.0, 800.0, 450.0);
    lens.set_view(view(small, small));
    assert!(lens.placement().unwrap().lens.w <= 800.0 * MAX_COVER + 0.05);
    lens.set_view(view(FULL, FULL));
    assert_eq!(lens.placement(), before);
}

#[test]
fn the_wheel_zooms_over_the_lens_only() {
    let mut lens = open_at((0.5, 0.5));
    let zoom = lens.saved().zoom;
    let at = body(&lens);
    assert!(lens.wheel(at, 1.0));
    assert!(near(lens.saved().zoom, zoom * WHEEL_STEP));
    assert!(lens.wheel(at, -1.0));
    assert!(near(lens.saved().zoom, zoom));
    assert!(!lens.wheel((5.0, 5.0), 1.0));
    assert!(near(lens.saved().zoom, zoom));
    assert!(lens.wheel(at, f32::NAN));
    assert!(near(lens.saved().zoom, zoom));
    lens.set_open(false);
    assert!(!lens.wheel(at, 1.0));
}

#[test]
fn a_view_change_or_a_cancel_ends_the_gesture_where_it_is() {
    let mut lens = open_at((0.5, 0.5));
    let from = body(&lens);
    lens.down(1, from);
    lens.set_view(view(FULL, FULL));
    lens.moved(1, (from.0 + 40.0, from.1));
    let moved = lens.placement();
    assert_ne!(moved, open_at((0.5, 0.5)).placement());
    lens.set_view(View {
        density: 2.5,
        ..view(FULL, FULL)
    });
    let placed = lens.placement();
    assert!(lens.moved(1, (from.0 + 400.0, from.1)));
    assert_eq!(lens.placement(), placed);

    lens.cancel();
    assert!(!lens.holds_pointers());
    assert!(!lens.moved(1, from));
    assert_eq!(lens.placement(), placed);
}

#[test]
fn a_press_without_its_lift_starts_over() {
    let mut lens = open_at((0.5, 0.5));
    let zoom = lens.saved().zoom;
    let at = body(&lens);
    lens.down(1, at);
    lens.down(1, at);
    lens.moved(1, (at.0 + 30.0, at.1));
    assert_eq!(lens.saved().zoom, zoom);
    assert_eq!(lens.up(1, at), Lift::Own);
    assert!(!lens.holds_pointers());
}

#[test]
fn a_renderer_gets_fractions_of_its_own_output() {
    let placement = open_at((1.0, 0.0)).placement().unwrap();
    // A surface with decoder padding at the right, twice as large through pinch zoom.
    let surface = Rect::new(-100.0, 0.0, 5000.0, 2160.0);
    let draw = placement.draw(surface).unwrap();
    assert!(near(draw.lens.x * surface.w + surface.x, placement.lens.x));
    assert!(near(draw.lens.h * surface.h, placement.lens.h));
    assert!(near(draw.spot.0 * surface.w + surface.x, 2400.0));
    assert_eq!(draw.zoom, placement.zoom);
    assert_eq!(placement.draw(Rect::default()), None);
}
