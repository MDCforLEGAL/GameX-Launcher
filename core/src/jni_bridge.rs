//! JNI entry points for the Android app.
//!
//! Kotlin calls these functions from `com.gamex.launcher.NativeBridge`. They
//! are the only link between the app and the Rust code. They load profile
//! files and return text; they never touch the game process.
//!
//! Function names follow the JNI convention
//! `Java_<package>_<class>_<method>`, with dots replaced by underscores.

use std::path::Path;

use jni::objects::{JClass, JString};
use jni::sys::jstring;
use jni::JNIEnv;

use crate::profile::load_profile_dir;

/// Return a short build string, for example `GameX core 0.1.0`.
#[no_mangle]
pub extern "system" fn Java_com_gamex_launcher_NativeBridge_nativeVersion<'local>(
    env: JNIEnv<'local>,
    _class: JClass<'local>,
) -> jstring {
    let text = format!("GameX core {}", env!("CARGO_PKG_VERSION"));
    env.new_string(text)
        .map_or(std::ptr::null_mut(), jni::objects::JString::into_raw)
}

/// Load every profile in `directory` and return a JSON array.
///
/// On failure the result is a JSON object with an `error` field, so Kotlin can
/// show the reason without a second native call.
#[no_mangle]
pub extern "system" fn Java_com_gamex_launcher_NativeBridge_nativeProfilesJson<'local>(
    mut env: JNIEnv<'local>,
    _class: JClass<'local>,
    directory: JString<'local>,
) -> jstring {
    let path: String = match env.get_string(&directory) {
        Ok(value) => value.into(),
        Err(_) => return to_jstring(&mut env, error_json("bad path from Java")),
    };

    let json = match load_profile_dir(Path::new(&path)) {
        Ok((profiles, errors)) => match serde_json::to_string(&profiles) {
            Ok(body) if errors.is_empty() => body,
            Ok(body) => format!(
                "{{\"profiles\":{body},\"errors\":{}}}",
                serde_json::to_string(&errors_to_text(&errors))
                    .unwrap_or_else(|_| "[]".to_string())
            ),
            Err(error) => error_json(&error.to_string()),
        },
        Err(error) => error_json(&error.to_string()),
    };

    to_jstring(&mut env, json)
}

fn error_json(message: &str) -> String {
    let escaped = serde_json::to_string(message).unwrap_or_else(|_| "\"error\"".to_string());
    format!("{{\"error\":{escaped}}}")
}

fn errors_to_text(errors: &[crate::ProfileError]) -> Vec<String> {
    errors.iter().map(ToString::to_string).collect()
}

fn to_jstring(env: &mut JNIEnv<'_>, value: String) -> jstring {
    env.new_string(value)
        .map_or(std::ptr::null_mut(), jni::objects::JString::into_raw)
}
