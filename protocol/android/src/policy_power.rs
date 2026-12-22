//! JNI bridge for the battery and heat rules of `nightjar_policy::power` in
//! `com.limelight.nvstream.jni.NightjarPolicyJni`; Java reads the device (`PowerMonitor.java`).

use jni::JNIEnv;
use jni::objects::JClass;
use jni::sys::{JNI_FALSE, jboolean, jint, jlong};
use nightjar_policy::power::{Heat, HeatWatch, Meter, Reading};

use crate::policy::{jbool, non_neg_u32, non_neg_u64};
use crate::slab::MutexSlab;

#[derive(Default)]
struct Power {
    meter: Meter,
    heat: HeatWatch,
}

static POWER_SLAB: MutexSlab<Power> = MutexSlab::new();

/// -1 for what is not known.
fn or_unknown(value: Option<u32>) -> jint {
    value
        .and_then(|value| jint::try_from(value).ok())
        .unwrap_or(-1)
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_limelight_nvstream_jni_NightjarPolicyJni_powerCreate(
    _: JNIEnv,
    _: JClass,
) -> jlong {
    POWER_SLAB.insert(Power::default())
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_limelight_nvstream_jni_NightjarPolicyJni_powerDestroy(
    _: JNIEnv,
    _: JClass,
    handle: jlong,
) {
    POWER_SLAB.remove(handle);
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_limelight_nvstream_jni_NightjarPolicyJni_powerAdd(
    _: JNIEnv,
    _: JClass,
    handle: jlong,
    now_ms: jlong,
    on_battery: jboolean,
    draw_mw: jint,
    left_mwh: jint,
) {
    let reading = Reading {
        on_battery: on_battery != JNI_FALSE,
        draw_mw: u32::try_from(draw_mw).ok(),
        left_mwh: u32::try_from(left_mwh).ok(),
        ..Reading::default()
    };
    POWER_SLAB.with(handle, |power| {
        power.meter.add(non_neg_u64(now_ms), reading)
    });
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_limelight_nvstream_jni_NightjarPolicyJni_powerDrawMw(
    _: JNIEnv,
    _: JClass,
    handle: jlong,
) -> jint {
    or_unknown(
        POWER_SLAB
            .with(handle, |power| power.meter.draw_mw())
            .flatten(),
    )
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_limelight_nvstream_jni_NightjarPolicyJni_powerMinutesLeft(
    _: JNIEnv,
    _: JClass,
    handle: jlong,
) -> jint {
    or_unknown(
        POWER_SLAB
            .with(handle, |power| power.meter.minutes_left())
            .flatten(),
    )
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_limelight_nvstream_jni_NightjarPolicyJni_powerHeatNotice(
    _: JNIEnv,
    _: JClass,
    handle: jlong,
    now_ms: jlong,
    thermal_level: jint,
) -> jboolean {
    let heat = Heat::from_level(non_neg_u32(thermal_level));
    jbool(
        POWER_SLAB
            .with(handle, |power| power.heat.tick(non_neg_u64(now_ms), heat))
            .unwrap_or(false),
    )
}
