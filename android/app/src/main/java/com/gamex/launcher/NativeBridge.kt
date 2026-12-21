package com.gamex.launcher

/**
 * Handles to the Rust library. The shared library is built by the release
 * workflow with `cargo ndk` and copied into `jniLibs`.
 *
 * Each function has a matching `Java_com_gamex_launcher_NativeBridge_*`
 * function in `core/src/jni_bridge.rs`.
 */
class NativeBridge {
    companion object {
        init {
            System.loadLibrary("gamex_core")
        }

        /** Short build string from the Rust crate. */
        @JvmStatic
        external fun nativeVersion(): String

        /**
         * Read every `*.json` profile in [directory].
         *
         * Returns a JSON array of profiles, or an object with an `error` field.
         */
        @JvmStatic
        external fun nativeProfilesJson(directory: String): String
    }
}
