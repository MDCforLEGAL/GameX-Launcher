//! # GameX Core
//!
//! Shared launcher logic that does not touch Android by itself:
//!
//! * [`profile`] loads game profiles (`profiles/*.json`). A profile tells the
//!   launcher which package to look for and which HUD widgets to load.
//! * [`jni_bridge`] exports the two functions the Android app calls.
//!
//! The Android side (PackageManager scan, game launch `Intent`, foreground
//! service) builds on this crate through JNI in a later step.

pub mod jni_bridge;
pub mod profile;

pub use profile::{
    load_profile, load_profile_dir, GameProfile, OverlayPreferences, ProfileError, KNOWN_WIDGETS,
    PROFILE_SCHEMA_VERSION,
};

/// Folder name, next to the app assets, that holds profile JSON files.
pub const PROFILES_DIR: &str = "profiles";
