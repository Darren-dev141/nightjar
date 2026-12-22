//! JNI bridge for a foldable's screens during a stream (`nightjar_policy::screen_change`), which
//! `GameScreenChange` calls through `NightjarPolicyJni.screen*`.

use jni::JNIEnv;
use jni::objects::{JClass, JIntArray};
use jni::sys::{JNI_FALSE, jboolean, jint, jintArray, jlong};
use nightjar_policy::screen_change::{Action, Follow, Panel, Reason, Sample, Screens, screens};

use crate::bridge::read_ints;
use crate::extras::NO_PANEL;
use crate::policy::{int_array, non_neg_u32, non_neg_u64};
use crate::slab::MutexSlab;

static FOLLOWS: MutexSlab<Follow> = MutexSlab::new();

/// What `GameScreenChange` reads per action: its kind, then sequence, panel, width and height.
const ACTION_INTS: usize = 5;

fn encode(actions: &[Action]) -> Vec<i32> {
    let mut out = Vec::with_capacity(actions.len() * ACTION_INTS);
    for action in actions {
        out.extend_from_slice(&match *action {
            Action::Cancel { sequence } => [1, sequence as i32, NO_PANEL, 0, 0],
            Action::Picture => [2, 0, NO_PANEL, 0, 0],
            Action::Select {
                sequence,
                panel,
                width,
                height,
            } => [
                3,
                sequence as i32,
                panel as i32,
                i32::from(width),
                i32::from(height),
            ],
            Action::Notice => [4, 0, NO_PANEL, 0, 0],
        });
    }
    out
}

fn sample(bounds: (jint, jint), mode: (jint, jint), in_front: jboolean) -> Sample {
    let size = |(width, height)| (non_neg_u32(width), non_neg_u32(height));
    Sample {
        bounds: size(bounds),
        mode: size(mode),
        in_front: in_front != JNI_FALSE,
    }
}

/// The wire's reason as far as the policy tells them apart: only 0 is a success, and only a lost
/// display ends it for the connection.
fn reason(code: jint) -> Reason {
    [Reason::Applied, Reason::RollbackUnverified]
        .into_iter()
        .find(|&reason| reason as jint == code)
        .unwrap_or(Reason::Unknown)
}

fn panel(code: jint) -> Option<Panel> {
    [Panel::A, Panel::B]
        .into_iter()
        .find(|&panel| panel as jint == code)
}

/// The actions of one call, empty for a stream that ended.
fn run(env: &mut JNIEnv, handle: jlong, f: impl FnOnce(&mut Follow) -> Vec<Action>) -> jintArray {
    let actions = FOLLOWS.with(handle, f).unwrap_or_default();
    int_array(env, &encode(&actions))
}

/// `modes` holds width and height of every mode; answers `{width, height}` of the screen in use
/// and of the other one, or null for a device without exactly two certain screens.
#[unsafe(no_mangle)]
#[allow(clippy::too_many_arguments)]
pub extern "system" fn Java_com_limelight_nvstream_jni_NightjarPolicyJni_screenPair(
    mut env: JNIEnv,
    _: JClass,
    modes: JIntArray,
    bounds_width: jint,
    bounds_height: jint,
    mode_width: jint,
    mode_height: jint,
    landscape: jboolean,
) -> jintArray {
    let length = env.get_array_length(&modes).unwrap_or(0);
    let mut sizes = vec![0; usize::try_from(length).unwrap_or(0)];
    if !read_ints(&env, &modes, &mut sizes) {
        return std::ptr::null_mut();
    }
    let sizes: Vec<(u32, u32)> = sizes
        .as_chunks::<2>()
        .0
        .iter()
        .map(|&[width, height]| (non_neg_u32(width), non_neg_u32(height)))
        .collect();
    let now = sample(
        (bounds_width, bounds_height),
        (mode_width, mode_height),
        JNI_FALSE,
    );
    match screens(&sizes, now.bounds, now.mode, landscape != JNI_FALSE) {
        Some(Screens { first, other }) => int_array(
            &mut env,
            &[first.0, first.1, other.0, other.1].map(i32::from),
        ),
        None => std::ptr::null_mut(),
    }
}

/// A stream that started on the first screen; 0 for sizes that are none.
#[unsafe(no_mangle)]
pub extern "system" fn Java_com_limelight_nvstream_jni_NightjarPolicyJni_screenFollowCreate(
    _: JNIEnv,
    _: JClass,
    first_width: jint,
    first_height: jint,
    other_width: jint,
    other_height: jint,
) -> jlong {
    let size = |width: jint, height: jint| {
        Some((u16::try_from(width).ok()?, u16::try_from(height).ok()?))
            .filter(|&(width, height)| width > 0 && height > 0)
    };
    match (
        size(first_width, first_height),
        size(other_width, other_height),
    ) {
        (Some(first), Some(other)) => FOLLOWS.insert(Follow::new(Screens { first, other })),
        _ => 0,
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_limelight_nvstream_jni_NightjarPolicyJni_screenFollowDestroy(
    _: JNIEnv,
    _: JClass,
    handle: jlong,
) {
    FOLLOWS.remove(handle);
}

#[unsafe(no_mangle)]
#[allow(clippy::too_many_arguments)]
pub extern "system" fn Java_com_limelight_nvstream_jni_NightjarPolicyJni_screenFollowSample(
    mut env: JNIEnv,
    _: JClass,
    handle: jlong,
    now_ms: jlong,
    bounds_width: jint,
    bounds_height: jint,
    mode_width: jint,
    mode_height: jint,
    in_front: jboolean,
) -> jintArray {
    let sample = sample(
        (bounds_width, bounds_height),
        (mode_width, mode_height),
        in_front,
    );
    run(&mut env, handle, |follow| {
        follow.sample(non_neg_u64(now_ms), sample)
    })
}

/// As `screenFollowSample`, with the size of a frame that was shown.
#[unsafe(no_mangle)]
#[allow(clippy::too_many_arguments)]
pub extern "system" fn Java_com_limelight_nvstream_jni_NightjarPolicyJni_screenFollowShown(
    mut env: JNIEnv,
    _: JClass,
    handle: jlong,
    now_ms: jlong,
    bounds_width: jint,
    bounds_height: jint,
    mode_width: jint,
    mode_height: jint,
    in_front: jboolean,
    width: jint,
    height: jint,
) -> jintArray {
    let sample = sample(
        (bounds_width, bounds_height),
        (mode_width, mode_height),
        in_front,
    );
    run(&mut env, handle, |follow| {
        follow.shown(non_neg_u64(now_ms), sample, width, height)
    })
}

/// The values of `bridgeClScreenChange`.
#[unsafe(no_mangle)]
pub extern "system" fn Java_com_limelight_nvstream_jni_NightjarPolicyJni_screenFollowResult(
    mut env: JNIEnv,
    _: JClass,
    handle: jlong,
    sequence: jint,
    reason_code: jint,
    display: jint,
) -> jintArray {
    run(&mut env, handle, |follow| {
        follow.result(sequence as u32, reason(reason_code), panel(display))
    })
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_limelight_nvstream_jni_NightjarPolicyJni_screenFollowNotSent(
    mut env: JNIEnv,
    _: JClass,
    handle: jlong,
) -> jintArray {
    run(&mut env, handle, Follow::not_sent)
}

/// How long a picture request must wait for a certain screen, 0 for not at all.
#[unsafe(no_mangle)]
pub extern "system" fn Java_com_limelight_nvstream_jni_NightjarPolicyJni_screenFollowHeldMs(
    _: JNIEnv,
    _: JClass,
    handle: jlong,
    now_ms: jlong,
) -> jlong {
    FOLLOWS
        .with(handle, |follow| follow.held_ms(non_neg_u64(now_ms)))
        .map_or(0, |ms| ms as jlong)
}

/// When to sample again without a callback, -1 for not at all.
#[unsafe(no_mangle)]
pub extern "system" fn Java_com_limelight_nvstream_jni_NightjarPolicyJni_screenFollowWaitMs(
    _: JNIEnv,
    _: JClass,
    handle: jlong,
    now_ms: jlong,
) -> jlong {
    FOLLOWS
        .with(handle, |follow| follow.wait_ms(non_neg_u64(now_ms)))
        .flatten()
        .map_or(-1, |ms| ms as jlong)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn java_reads_five_values_per_action() {
        let select = Action::Select {
            sequence: 3,
            panel: Panel::B,
            width: 2448,
            height: 1848,
        };
        let cancel = Action::Cancel { sequence: u32::MAX };
        assert_eq!(
            encode(&[cancel, Action::Picture, select, Action::Notice]),
            [
                [1, -1, 255, 0, 0],
                [2, 0, 255, 0, 0],
                [3, 3, 1, 2448, 1848],
                [4, 0, 255, 0, 0],
            ]
            .concat()
        );
        assert!(encode(&[]).is_empty());
    }

    #[test]
    fn an_answer_keeps_what_the_policy_tells_apart() {
        assert_eq!(reason(0), Reason::Applied);
        assert_eq!(reason(12), Reason::RollbackUnverified);
        for other in [-1, 1, 5, 13, 255] {
            assert_eq!(reason(other), Reason::Unknown);
        }
        assert_eq!((panel(0), panel(1)), (Some(Panel::A), Some(Panel::B)));
        assert_eq!((panel(NO_PANEL), panel(-1)), (None, None));
    }
}
