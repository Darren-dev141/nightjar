//! Unit tests for the small copies made beside a picture: the soft picture behind a stage, plain
//! margins, and what is kept for which texture.

use super::*;

/// A cover in two colours, `top` over `bottom`.
fn halves(size: [usize; 2], top: Color32, bottom: Color32) -> ColorImage {
    let mut image = ColorImage::filled(size, top);
    image.pixels[size[0] * (size[1] / 2)..].fill(bottom);
    image
}

#[test]
fn the_soft_copy_shows_the_whole_picture_squashed_not_a_crop() {
    let (red, blue) = (Color32::from_rgb(90, 0, 0), Color32::from_rgb(0, 0, 90));
    for (prepared, size) in [
        (
            PreparedCover::from_cover(&halves([200, 300], red, blue)),
            COVER_SIZE,
        ),
        (
            PreparedCover::from_wide(&halves([1280, 720], red, blue)),
            WIDE_SIZE,
        ),
    ] {
        let soft = prepared.soft();
        assert_eq!(soft.size, [size[0] / 2, size[1] / 2]);
        let (top, bottom) = (soft.pixels[0], soft.pixels[soft.pixels.len() - 1]);
        assert!(top.r() > 80 && top.b() < 10, "{top:?}");
        assert!(bottom.b() > 80 && bottom.r() < 10, "{bottom:?}");
    }
}

#[test]
fn tiny_pictures_leave_no_gaps() {
    let tiny = ColorImage::filled([2, 3], Color32::from_rgb(10, 60, 90));
    for prepared in [
        PreparedCover::from_cover(&tiny),
        PreparedCover::from_wide(&tiny),
    ] {
        assert!(
            prepared.soft().pixels.iter().all(|p| p.b() > 80),
            "no empty cell stays black"
        );
    }
}

/// Textures of two contexts share their ids, and a library of hundreds of covers keeps them all.
#[test]
fn every_picture_finds_its_own_copy_in_a_large_library() {
    let (ctx, other) = (Context::default(), Context::default());
    let (first, last) = (TextureId::Managed(900), TextureId::Managed(901));
    let (red, blue) = (Color32::from_rgb(220, 0, 0), Color32::from_rgb(0, 0, 220));
    let (red, blue) = (
        PreparedCover::from_cover(&ColorImage::filled([24, 36], red)),
        PreparedCover::from_cover(&ColorImage::filled([24, 36], blue)),
    );
    register_prepared(&ctx, first, red.clone());
    for n in 0..300 {
        let grey = Color32::from_gray((n % 200) as u8);
        register_cover(
            &ctx,
            TextureId::User(n),
            &ColorImage::filled([24, 36], grey),
        );
    }
    register_prepared(&ctx, last, blue.clone());
    let kept = |ctx: &Context, id| {
        let cache = cover_cache(ctx);
        let guard = cache.lock().expect("the copies");
        guard.by_art.get(&id).map(|copy| (**copy).clone())
    };
    assert_eq!(kept(&ctx, first), Some(red.clone()));
    assert_eq!(kept(&ctx, last), Some(blue));
    assert_eq!(kept(&other, first), None, "another window's pictures");

    // A sharper picture in the place of the first takes its copy over, and what is gone lets go.
    let sharper = TextureId::Managed(902);
    assert!(rebind_art(&ctx, first, sharper));
    assert!(!rebind_art(&ctx, TextureId::Managed(999), sharper));
    retain_covers(&ctx, |id| id == sharper);
    assert_eq!(kept(&ctx, sharper), Some(red));
    assert_eq!(kept(&ctx, first), None);
    assert_eq!(kept(&ctx, last), None);
}

#[test]
fn a_smaller_grid_keeps_block_averages() {
    let source = [0., 2., 4., 6., 2., 4., 6., 8.].map(|v| [v; 3]);
    let small = downsample(&source, [4, 2], 2);
    assert_eq!(small, [[2.; 3], [6.; 3]]);
}
