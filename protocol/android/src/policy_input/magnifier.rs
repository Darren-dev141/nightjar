//! The magnifier for Android (`NightjarInputJni.magnifier*`): the shared
//! `nightjar_policy::magnifier::Magnifier`, held by handle and driven from the UI thread with
//! primitive arguments only, like `cursor_mode`. Lengths are pixels of the stream's parent view.

use jni::JNIEnv;
use jni::objects::{JClass, JFloatArray};
use jni::sys::{jboolean, jfloat, jint, jlong};
use nightjar_policy::magnifier::{Lift, Magnifier, Placement, Rect, Saved, View};

use super::{jbool, write_floats};
use crate::slab::MutexSlab;

static MAGNIFIER_SLAB: MutexSlab<Magnifier> = MutexSlab::new();

/// What `magnifierPlacement` writes: the lens, the close button and the corner handle in pixels,
/// four floats each, then the lens and the spot as fractions of the surface, and the zoom.
const PLACEMENT_FLOATS: usize = 19;

fn flatten(placement: &Placement, surface: Rect) -> Option<[f32; PLACEMENT_FLOATS]> {
    let draw = placement.draw(surface)?;
    let mut out = [0.0; PLACEMENT_FLOATS];
    for (at, rect) in [placement.lens, placement.close, placement.handle, draw.lens]
        .into_iter()
        .enumerate()
    {
        out[at * 4..at * 4 + 4].copy_from_slice(&[rect.x, rect.y, rect.w, rect.h]);
    }
    out[16..].copy_from_slice(&[draw.spot.0, draw.spot.1, draw.zoom]);
    Some(out)
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_limelight_nvstream_jni_NightjarInputJni_magnifierCreate(
    _: JNIEnv,
    _: JClass,
    spot_x: jfloat,
    spot_y: jfloat,
    width: jfloat,
    height: jfloat,
    zoom: jfloat,
) -> jlong {
    MAGNIFIER_SLAB.insert(Magnifier::new(Saved {
        spot: (spot_x, spot_y),
        size: (width, height),
        zoom,
    }))
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_limelight_nvstream_jni_NightjarInputJni_magnifierDestroy(
    _: JNIEnv,
    _: JClass,
    handle: jlong,
) {
    let _ = MAGNIFIER_SLAB.remove(handle);
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_limelight_nvstream_jni_NightjarInputJni_magnifierSetOpen(
    _: JNIEnv,
    _: JClass,
    handle: jlong,
    open: jboolean,
) {
    MAGNIFIER_SLAB.with(handle, |m| m.set_open(open != 0));
}

#[unsafe(no_mangle)]
#[allow(clippy::too_many_arguments)] // Two rectangles as primitives.
pub extern "system" fn Java_com_limelight_nvstream_jni_NightjarInputJni_magnifierSetView(
    _: JNIEnv,
    _: JClass,
    handle: jlong,
    picture_x: jfloat,
    picture_y: jfloat,
    picture_width: jfloat,
    picture_height: jfloat,
    screen_x: jfloat,
    screen_y: jfloat,
    screen_width: jfloat,
    screen_height: jfloat,
    density: jfloat,
) {
    MAGNIFIER_SLAB.with(handle, |m| {
        m.set_view(View {
            picture: Rect::new(picture_x, picture_y, picture_width, picture_height),
            screen: Rect::new(screen_x, screen_y, screen_width, screen_height),
            density,
        });
    });
}

/// Where the lens is, for a renderer whose output covers the given surface; false for no lens.
#[unsafe(no_mangle)]
pub extern "system" fn Java_com_limelight_nvstream_jni_NightjarInputJni_magnifierPlacement(
    mut env: JNIEnv,
    _: JClass,
    handle: jlong,
    surface_x: jfloat,
    surface_y: jfloat,
    surface_width: jfloat,
    surface_height: jfloat,
    out: JFloatArray,
) -> jboolean {
    let surface = Rect::new(surface_x, surface_y, surface_width, surface_height);
    let values = MAGNIFIER_SLAB
        .with(handle, |m| m.placement())
        .flatten()
        .and_then(|placement| flatten(&placement, surface));
    if let Some(values) = &values {
        write_floats(&mut env, &out, values);
    }
    jbool(values.is_some())
}

/// A pointer went down: whether it is the lens's until it lifts.
#[unsafe(no_mangle)]
pub extern "system" fn Java_com_limelight_nvstream_jni_NightjarInputJni_magnifierDown(
    _: JNIEnv,
    _: JClass,
    handle: jlong,
    id: jint,
    x: jfloat,
    y: jfloat,
) -> jboolean {
    jbool(
        MAGNIFIER_SLAB
            .with(handle, |m| m.down(i64::from(id), (x, y)))
            .unwrap_or(false),
    )
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_limelight_nvstream_jni_NightjarInputJni_magnifierMoved(
    _: JNIEnv,
    _: JClass,
    handle: jlong,
    id: jint,
    x: jfloat,
    y: jfloat,
) -> jboolean {
    jbool(
        MAGNIFIER_SLAB
            .with(handle, |m| m.moved(i64::from(id), (x, y)))
            .unwrap_or(false),
    )
}

/// A pointer lifted: 0 for one that was not the lens's, 1 for one that was, 2 when it closed it.
#[unsafe(no_mangle)]
pub extern "system" fn Java_com_limelight_nvstream_jni_NightjarInputJni_magnifierUp(
    _: JNIEnv,
    _: JClass,
    handle: jlong,
    id: jint,
    x: jfloat,
    y: jfloat,
) -> jint {
    match MAGNIFIER_SLAB.with(handle, |m| m.up(i64::from(id), (x, y))) {
        None | Some(Lift::Elsewhere) => 0,
        Some(Lift::Own) => 1,
        Some(Lift::Closed) => 2,
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_limelight_nvstream_jni_NightjarInputJni_magnifierCancel(
    _: JNIEnv,
    _: JClass,
    handle: jlong,
) {
    MAGNIFIER_SLAB.with(handle, Magnifier::cancel);
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_limelight_nvstream_jni_NightjarInputJni_magnifierHoldsPointers(
    _: JNIEnv,
    _: JClass,
    handle: jlong,
) -> jboolean {
    jbool(
        MAGNIFIER_SLAB
            .with(handle, |m| m.holds_pointers())
            .unwrap_or(false),
    )
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_limelight_nvstream_jni_NightjarInputJni_magnifierWheel(
    _: JNIEnv,
    _: JClass,
    handle: jlong,
    x: jfloat,
    y: jfloat,
    steps: jfloat,
) -> jboolean {
    jbool(
        MAGNIFIER_SLAB
            .with(handle, |m| m.wheel((x, y), steps))
            .unwrap_or(false),
    )
}

/// What to keep for the next stream: the spot, the size and the zoom, as `magnifierCreate` takes
/// them.
#[unsafe(no_mangle)]
pub extern "system" fn Java_com_limelight_nvstream_jni_NightjarInputJni_magnifierSaved(
    mut env: JNIEnv,
    _: JClass,
    handle: jlong,
    out: JFloatArray,
) {
    if let Some(saved) = MAGNIFIER_SLAB.with(handle, |m| m.saved()) {
        write_floats(
            &mut env,
            &out,
            &[
                saved.spot.0,
                saved.spot.1,
                saved.size.0,
                saved.size.1,
                saved.zoom,
            ],
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_placement_is_written_in_the_order_java_reads_it() {
        let mut lens = Magnifier::new(Saved {
            spot: (0.0, 0.0),
            ..Saved::default()
        });
        let screen = Rect::new(0.0, 0.0, 2000.0, 1000.0);
        lens.set_view(View {
            picture: screen,
            screen,
            density: 1.0,
        });
        lens.set_open(true);
        let placement = lens.placement().unwrap();
        let out = flatten(&placement, screen).unwrap();
        assert_eq!(out[..4], [0.0, 0.0, 450.0, 400.0]);
        assert_eq!(out[4..8], [402.0, 0.0, 48.0, 48.0]);
        assert_eq!(out[8..12], [402.0, 352.0, 48.0, 48.0]);
        assert_eq!(out[12..16], [0.0, 0.0, 0.225, 0.4]);
        assert_eq!(out[16..], [0.0, 0.0, 2.0]);
        assert_eq!(flatten(&placement, Rect::default()), None);
    }
}
