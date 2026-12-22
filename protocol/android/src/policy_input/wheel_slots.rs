//! JNI for what sits in the 8 places of the Hold Start wheel (`nightjar_policy::wheel_slots`).

use jni::JNIEnv;
use jni::objects::{JClass, JString};
use jni::sys::jstring;
use nightjar_policy::wheel_slots::json;

use super::new_jstring;
use crate::string;

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_limelight_nvstream_jni_NightjarInputJni_wheelCall(
    mut env: JNIEnv,
    _: JClass,
    request: JString,
) -> jstring {
    let request = string(&mut env, &request).unwrap_or_default();
    new_jstring(&mut env, &json::call(&request))
}
