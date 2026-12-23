//! `NightjarConsoleJni` exports for the pictures people chose for their PCs' apps
//! (`nightjar_core::console::pictures`).

use std::path::Path;

use jni::JNIEnv;
use jni::objects::{JByteArray, JClass, JString};
use jni::sys::{JNI_FALSE, JNI_TRUE, jboolean, jint, jstring};
use nightjar_core::console::pictures::{Choice, ChosenPictures, PcApp};

use crate::http::new_jstring;

use super::jni::jstr;

/// The app Android names by these.
fn app(
    env: &mut JNIEnv,
    host_id: &JString,
    install_id: &JString,
    app_uuid: &JString,
    app_id: jint,
    title: &JString,
) -> PcApp {
    PcApp {
        host: jstr(env, host_id).unwrap_or_default(),
        install_id: jstr(env, install_id).unwrap_or_default(),
        app_uuid: jstr(env, app_uuid).unwrap_or_default(),
        app_id: u32::try_from(app_id).unwrap_or(0),
        title: jstr(env, title).unwrap_or_default(),
    }
}

/// The picture's name, empty for Nightjar's own tile.
fn name(choice: Choice) -> String {
    match choice {
        Choice::OwnTile => String::new(),
        Choice::Picture(name) => name,
    }
}

/// What was chosen for the app: a picture's name, empty for Nightjar's own tile, null for neither.
#[allow(clippy::too_many_arguments)]
#[unsafe(no_mangle)]
pub extern "system" fn Java_com_limelight_nvstream_jni_NightjarConsoleJni_pictureOf(
    mut env: JNIEnv,
    _: JClass,
    base_dir: JString,
    host_id: JString,
    install_id: JString,
    app_uuid: JString,
    app_id: jint,
    title: JString,
) -> jstring {
    let Some(dir) = jstr(&mut env, &base_dir) else {
        return std::ptr::null_mut();
    };
    let app = app(&mut env, &host_id, &install_id, &app_uuid, app_id, &title);
    match ChosenPictures::open(Path::new(&dir)).of(&app) {
        Some(choice) => new_jstring(&env, &name(choice)),
        None => std::ptr::null_mut(),
    }
}

/// Keeps `picture`, an image's bytes, for the app, or Nightjar's own tile when it is null. The name
/// as in `pictureOf`, or null when it could not be kept.
#[allow(clippy::too_many_arguments)]
#[unsafe(no_mangle)]
pub extern "system" fn Java_com_limelight_nvstream_jni_NightjarConsoleJni_pictureChoose(
    mut env: JNIEnv,
    _: JClass,
    base_dir: JString,
    host_id: JString,
    install_id: JString,
    app_uuid: JString,
    app_id: jint,
    title: JString,
    picture: JByteArray,
) -> jstring {
    let Some(dir) = jstr(&mut env, &base_dir) else {
        return std::ptr::null_mut();
    };
    let app = app(&mut env, &host_id, &install_id, &app_uuid, app_id, &title);
    let bytes = if picture.is_null() {
        None
    } else {
        // An array that cannot be read is no wish for Nightjar's own tile.
        Some(crate::bridge::byte_array_vec(&env, &picture).unwrap_or_default())
    };
    match ChosenPictures::open(Path::new(&dir)).choose(app, bytes.as_deref()) {
        Ok(choice) => new_jstring(&env, &name(choice)),
        Err(error) => {
            crate::platform::error(&format!("pictureChoose failed: {error}"));
            std::ptr::null_mut()
        }
    }
}

/// Leaves the app's picture to the PC and the lookup again.
#[allow(clippy::too_many_arguments)]
#[unsafe(no_mangle)]
pub extern "system" fn Java_com_limelight_nvstream_jni_NightjarConsoleJni_pictureAutomatic(
    mut env: JNIEnv,
    _: JClass,
    base_dir: JString,
    host_id: JString,
    install_id: JString,
    app_uuid: JString,
    app_id: jint,
    title: JString,
) -> jboolean {
    let Some(dir) = jstr(&mut env, &base_dir) else {
        return JNI_FALSE;
    };
    let app = app(&mut env, &host_id, &install_id, &app_uuid, app_id, &title);
    match ChosenPictures::open(Path::new(&dir)).automatic(&app) {
        Ok(()) => JNI_TRUE,
        Err(error) => {
            crate::platform::error(&format!("pictureAutomatic failed: {error}"));
            JNI_FALSE
        }
    }
}
