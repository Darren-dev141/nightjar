//! Which games show outside the app, for the app's `com.limelight.outside.OutsideRules`: the same
//! rules as on iPhone (`nightjar_policy::games_outside`).

use jni::JNIEnv;
use jni::objects::{JClass, JString};
use jni::sys::jstring;

use crate::native_api;

/// A request that is no text shows nothing.
pub fn call(request: Option<&str>) -> String {
    nightjar_policy::games_outside::json::call(request.unwrap_or_default())
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_limelight_nvstream_jni_NightjarJni_nativeGamesOutsideCall(
    mut env: JNIEnv,
    _: JClass,
    request: JString,
) -> jstring {
    let request = native_api::string(&mut env, &request);
    match env.new_string(call(request.as_deref())) {
        Ok(answer) => answer.into_raw(),
        Err(_) => std::ptr::null_mut(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_cannot_be_read_shows_nothing() {
        assert_eq!(call(None), r#"{"ok":null}"#);
        assert_eq!(
            call(Some(r#"{"op":"allowed","wanted":true,"pin_lock":false}"#)),
            r#"{"ok":true}"#
        );
    }
}
