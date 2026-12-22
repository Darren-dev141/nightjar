//! Stateless JNI exports of `nightjar_policy::spatial_sound` for `SpatialSound.java`. The
//! device's answer comes as bits and the plan goes back as bits, named the same there.

use jni::JNIEnv;
use jni::objects::{JClass, JString};
use jni::sys::{JNI_FALSE, jboolean, jint};
use nightjar_policy::spatial_sound::{
    By, Device, Output, Pc, Plan, Surround, follow, plan, put_back, state,
};

const OUTPUT_MASK: i32 = 3;
const SPEAKERS: i32 = 1;
const HEADPHONES: i32 = 2;
const RENDERS: i32 = 4;
const HEIGHT: i32 = 8;
const HEAD_TRACKING: i32 = 16;
/// A plan: who does it, the channels to ask for (0 keeps the player's), and the PC's choice.
const CHANNELS_SHIFT: i32 = 4;
const PC_CHOSEN: i32 = 0x100;
const PC_ON: i32 = 0x200;

fn output(bits: i32) -> Output {
    match bits & OUTPUT_MASK {
        SPEAKERS => Output::Speakers,
        HEADPHONES => Output::Headphones,
        _ => Output::Unknown,
    }
}

fn device(bits: i32) -> Device {
    Device {
        output: output(bits),
        renders: bits & RENDERS != 0,
        height: bits & HEIGHT != 0,
        head_tracking: bits & HEAD_TRACKING != 0,
    }
}

fn pc(headphone_surround: jboolean, layout_714: jboolean) -> Pc {
    Pc {
        headphone_surround: headphone_surround != JNI_FALSE,
        layout_714: layout_714 != JNI_FALSE,
    }
}

fn by_code(by: By) -> i32 {
    match by {
        By::Nobody => 0,
        By::Device => 1,
        By::Pc => 2,
    }
}

fn pack(plan: Plan) -> i32 {
    by_code(plan.by)
        | i32::from(plan.channels.unwrap_or(0)) << CHANNELS_SHIFT
        | match plan.headphone_surround {
            None => 0,
            Some(false) => PC_CHOSEN,
            Some(true) => PC_CHOSEN | PC_ON,
        }
}

/// What the stream starts with.
#[unsafe(no_mangle)]
pub extern "system" fn Java_com_limelight_nvstream_jni_NightjarPolicyJni_spatialSoundPlan(
    _: JNIEnv,
    _: JClass,
    on: jboolean,
    device_bits: jint,
    pc_surround: jboolean,
    pc_714: jboolean,
) -> jint {
    pack(plan(
        on != JNI_FALSE,
        device(device_bits),
        pc(pc_surround, pc_714),
    ))
}

/// What the player reads now: `State::code`. `reason` is why the PC doesn't apply its headphone
/// surround, null for none.
#[unsafe(no_mangle)]
pub extern "system" fn Java_com_limelight_nvstream_jni_NightjarPolicyJni_spatialSoundState(
    mut env: JNIEnv,
    _: JClass,
    on: jboolean,
    channels: jint,
    device_bits: jint,
    pc_surround: jboolean,
    pc_714: jboolean,
    pc_on: jboolean,
    reason: JString,
) -> jint {
    let reason: Option<String> = (!reason.is_null()).then(|| {
        env.get_string(&reason)
            .map_or_else(|_| String::new(), Into::into)
    });
    state(
        on != JNI_FALSE,
        u8::try_from(channels).unwrap_or(0),
        device(device_bits),
        pc(pc_surround, pc_714),
        Surround::of(pc_on != JNI_FALSE, reason.as_deref()),
    )
    .code()
}

/// The PC's headphone surround to write after the output went from `was_bits` to `device_bits`:
/// 1 on, 0 off, -1 leave it.
#[unsafe(no_mangle)]
pub extern "system" fn Java_com_limelight_nvstream_jni_NightjarPolicyJni_spatialSoundFollow(
    _: JNIEnv,
    _: JClass,
    by: jint,
    was_bits: jint,
    device_bits: jint,
    pc_on: jboolean,
) -> jint {
    let by = [By::Nobody, By::Device, By::Pc]
        .into_iter()
        .find(|b| by_code(*b) == by)
        .unwrap_or_default();
    follow(
        by,
        device(was_bits),
        device(device_bits),
        pc_on != JNI_FALSE,
    )
    .map_or(-1, i32::from)
}

/// The PC's headphone surround to write as the stream ends: 1 on, 0 off, -1 leave it. `chosen`:
/// the player's own switch in this stream, in the same numbers.
#[unsafe(no_mangle)]
pub extern "system" fn Java_com_limelight_nvstream_jni_NightjarPolicyJni_spatialSoundPutBack(
    _: JNIEnv,
    _: JClass,
    followed: jboolean,
    chosen: jint,
) -> jint {
    let chosen = (chosen >= 0).then_some(chosen == 1);
    put_back(followed != JNI_FALSE, chosen).map_or(-1, i32::from)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_bits_carry_the_devices_answer_and_the_plan() {
        assert_eq!(
            device(HEADPHONES | RENDERS | HEAD_TRACKING),
            Device {
                output: Output::Headphones,
                renders: true,
                height: false,
                head_tracking: true,
            }
        );
        assert_eq!(device(0), Device::default());
        assert_eq!(output(SPEAKERS), Output::Speakers);
        assert_eq!(pack(Plan::default()), 0);
        assert_eq!(
            pack(Plan {
                by: By::Device,
                channels: Some(12),
                headphone_surround: Some(false),
            }),
            0x1C1
        );
        assert_eq!(
            pack(Plan {
                by: By::Pc,
                channels: Some(2),
                headphone_surround: Some(true),
            }),
            0x322
        );
    }
}
