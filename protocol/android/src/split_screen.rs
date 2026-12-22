//! Split screen's shared rules for the app's `com.limelight.SplitScreen`: the same sizes, bitrates,
//! pairs and assignments desktop Nightjar uses (`nightjar_policy::split_screen`). One JSON request
//! in, one JSON answer out (`split_screen::json::call`).

use jni::JNIEnv;
use jni::objects::{JClass, JString};
use jni::sys::jstring;

use crate::native_api;

pub fn call(request: Option<&str>) -> String {
    match request {
        Some(request) => nightjar_policy::split_screen::json::call(request),
        None => serde_json::json!({"error": "invalid", "detail": "the request is not a string"})
            .to_string(),
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_limelight_nvstream_jni_NightjarPolicyJni_splitScreen(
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

    /// A request as `SplitScreen.sideRects` writes it, and the answer it reads.
    #[test]
    fn answers_the_requests_split_screen_sends() {
        let rects = call(Some(
            r#"{"op":"rects","window":[2400,1080],"layout":"side_by_side"}"#,
        ));
        assert_eq!(rects, r#"{"rects":[[0,0,1198,1080],[1202,0,1198,1080]]}"#);
        let answer: serde_json::Value = serde_json::from_str(&call(None)).unwrap();
        assert_eq!(answer["error"], "invalid");
    }
}
