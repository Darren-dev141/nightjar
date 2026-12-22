//! JNI bridge for `NightjarPinJni.gate*` (`PinGate` pure and stateful policy).

use jni::JNIEnv;
use jni::objects::{JClass, JString};
use jni::sys::{JNI_FALSE, JNI_TRUE, jboolean, jlong};
use nightjar_core::pin_lock::{PinGate, contains};

use super::{PIN_GATE, STORE_SLAB, jbool, parse_pcs, read_string};
use crate::slab::lock;

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_limelight_nvstream_jni_NightjarPinJni_gateContains(
    mut env: JNIEnv,
    _: JClass,
    pcs_json: JString,
    uuid: JString,
) -> jboolean {
    let pcs = read_string(&mut env, &pcs_json)
        .map(|s| parse_pcs(&s))
        .unwrap_or_default();
    let Some(uuid) = read_string(&mut env, &uuid) else {
        return JNI_FALSE;
    };
    jbool(contains(&pcs, &uuid))
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_limelight_nvstream_jni_NightjarPinJni_gateInstall(
    _: JNIEnv,
    _: JClass,
    store_handle: jlong,
    elapsed: jlong,
    boot: jlong,
) {
    let Some(entry) = STORE_SLAB.get(store_handle) else {
        return;
    };
    entry.clock.update(elapsed, boot);
    let installed = PinGate::new(&entry.store);
    *lock(&PIN_GATE) = installed;
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_limelight_nvstream_jni_NightjarPinJni_gateNeedsPinForApp(
    _: JNIEnv,
    _: JClass,
    store_handle: jlong,
) -> jboolean {
    let Some(entry) = STORE_SLAB.get(store_handle) else {
        return JNI_FALSE;
    };
    jbool(lock(&PIN_GATE).needs_pin_for_app(&entry.store))
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_limelight_nvstream_jni_NightjarPinJni_gateNeedsPinForStream(
    mut env: JNIEnv,
    _: JClass,
    store_handle: jlong,
    uuid: JString,
    elapsed: jlong,
) -> jboolean {
    let Some(entry) = STORE_SLAB.get(store_handle) else {
        return JNI_FALSE;
    };
    entry.clock.update_elapsed(elapsed);
    let key = read_string(&mut env, &uuid).unwrap_or_default();
    jbool(lock(&PIN_GATE).needs_pin_for_stream(&entry.store, &key))
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_limelight_nvstream_jni_NightjarPinJni_gateStreamLocked(
    mut env: JNIEnv,
    _: JClass,
    store_handle: jlong,
    uuid: JString,
    elapsed: jlong,
) -> jboolean {
    let Some(entry) = STORE_SLAB.get(store_handle) else {
        return JNI_FALSE;
    };
    entry.clock.update_elapsed(elapsed);
    let key = read_string(&mut env, &uuid).unwrap_or_default();
    jbool(lock(&PIN_GATE).locks_stream(&entry.store, &key))
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_limelight_nvstream_jni_NightjarPinJni_gateGrant(
    mut env: JNIEnv,
    _: JClass,
    uuid: JString,
    elapsed: jlong,
) {
    let Some(key) = read_string(&mut env, &uuid) else {
        return;
    };
    lock(&PIN_GATE).grant_at(&key, elapsed);
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_limelight_nvstream_jni_NightjarPinJni_gateForgetGrant(
    _: JNIEnv,
    _: JClass,
) {
    lock(&PIN_GATE).forget_grant();
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_limelight_nvstream_jni_NightjarPinJni_gateUnlockApp(
    _: JNIEnv,
    _: JClass,
) {
    lock(&PIN_GATE).unlock_app();
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_limelight_nvstream_jni_NightjarPinJni_gateFollowFirstScreen(
    _: JNIEnv,
    _: JClass,
) {
    lock(&PIN_GATE).hand_over();
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_limelight_nvstream_jni_NightjarPinJni_gateLeft(
    _: JNIEnv,
    _: JClass,
    store_handle: jlong,
    elapsed: jlong,
    boot: jlong,
) {
    let Some(entry) = STORE_SLAB.get(store_handle) else {
        return;
    };
    entry.clock.update(elapsed, boot);
    lock(&PIN_GATE).left(&entry.store);
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_limelight_nvstream_jni_NightjarPinJni_gateReturned(
    _: JNIEnv,
    _: JClass,
    store_handle: jlong,
    elapsed: jlong,
) {
    let Some(entry) = STORE_SLAB.get(store_handle) else {
        return;
    };
    entry.clock.update_elapsed(elapsed);
    lock(&PIN_GATE).returned(&entry.store);
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_limelight_nvstream_jni_NightjarPinJni_gateResetForTests(
    _: JNIEnv,
    _: JClass,
) {
    *lock(&PIN_GATE) = PinGate::empty();
}
