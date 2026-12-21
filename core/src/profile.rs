//! Game profiles.
//!
//! A profile is a small JSON file that describes one game. The launcher reads
//! every profile, compares `package_name` with the packages installed on the
//! phone, and shows a match in the game library.
//!
//! Profiles never contain code. They name widgets that already exist in the
//! overlay, so a shared profile cannot run anything.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use thiserror::Error;

/// Profile format version this build understands.
pub const PROFILE_SCHEMA_VERSION: u32 = 1;

/// Widgets the overlay can show today.
///
/// A profile lists the ones it wants in `default_widgets`. New widgets are
/// added here; older apps ignore names they do not know.
pub const KNOWN_WIDGETS: &[&str] = &["fps", "stopwatch", "device", "crosshair", "notes"];

/// A game definition from `profiles/*.json`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GameProfile {
    /// Format version. Must be [`PROFILE_SCHEMA_VERSION`].
    pub schema_version: u32,
    /// Stable id, used for settings and file names. For example
    /// `subway_surfers_city`.
    pub id: String,
    /// Android package id, for example `com.sybogames.subway.surfers.game`.
    /// The launcher uses it with `getLaunchIntentForPackage`.
    pub package_name: String,
    /// Name shown on the game card.
    pub display_name: String,
    /// Studio that made the game. Shown as credit.
    #[serde(default)]
    pub developer: Option<String>,
    /// Widgets the overlay opens with this game.
    #[serde(default)]
    pub default_widgets: Vec<String>,
    /// How the overlay looks and behaves for this game.
    #[serde(default)]
    pub overlay: OverlayPreferences,
    /// Free-text fair-play note shown on the game card.
    #[serde(default)]
    pub fair_play_note: Option<String>,
}

/// Overlay settings stored inside a profile.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct OverlayPreferences {
    /// Open the full widget menu instead of the single toggle button.
    #[serde(default)]
    pub start_expanded: bool,
    /// Toggle button opacity, `0.0` to `1.0`.
    #[serde(default = "default_opacity")]
    pub button_opacity: f32,
    /// Size multiplier for the HUD, `0.5` to `2.0`.
    #[serde(default = "default_scale")]
    pub scale: f32,
}

fn default_opacity() -> f32 {
    0.7
}

fn default_scale() -> f32 {
    1.0
}

impl Default for OverlayPreferences {
    fn default() -> Self {
        Self {
            start_expanded: false,
            button_opacity: default_opacity(),
            scale: default_scale(),
        }
    }
}

/// Why a profile could not be used.
#[derive(Debug, Error)]
pub enum ProfileError {
    /// The file could not be read.
    #[error("cannot read {path}: {source}")]
    Io {
        /// File that failed.
        path: PathBuf,
        /// Underlying error.
        source: std::io::Error,
    },

    /// The JSON is malformed.
    #[error("cannot parse {path}: {source}")]
    Json {
        /// File that failed.
        path: PathBuf,
        /// Underlying error.
        source: serde_json::Error,
    },

    /// The JSON is valid but the content is not allowed.
    #[error("invalid profile: {0}")]
    Invalid(String),
}

impl GameProfile {
    /// Check the fields the launcher depends on.
    ///
    /// # Errors
    ///
    /// Returns [`ProfileError::Invalid`] when a field is empty or malformed.
    pub fn validate(&self) -> Result<(), ProfileError> {
        if self.schema_version != PROFILE_SCHEMA_VERSION {
            return Err(ProfileError::Invalid(format!(
                "schema_version {} is not supported, expected {PROFILE_SCHEMA_VERSION}",
                self.schema_version
            )));
        }

        let id_ok = !self.id.is_empty()
            && self
                .id
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-');
        if !id_ok {
            return Err(ProfileError::Invalid(format!(
                "id `{}` must use a-z, 0-9, `_` or `-`",
                self.id
            )));
        }

        if self.display_name.trim().is_empty() {
            return Err(ProfileError::Invalid("display_name is empty".into()));
        }

        if !is_android_package(&self.package_name) {
            return Err(ProfileError::Invalid(format!(
                "package_name `{}` is not a valid Android package",
                self.package_name
            )));
        }

        if let Some(widget) = self
            .default_widgets
            .iter()
            .find(|name| !KNOWN_WIDGETS.contains(&name.as_str()))
        {
            return Err(ProfileError::Invalid(format!(
                "unknown widget `{widget}`, known widgets: {KNOWN_WIDGETS:?}"
            )));
        }

        if !(0.0..=1.0).contains(&self.overlay.button_opacity) {
            return Err(ProfileError::Invalid(
                "overlay.button_opacity must be between 0.0 and 1.0".into(),
            ));
        }
        if !(0.5..=2.0).contains(&self.overlay.scale) {
            return Err(ProfileError::Invalid(
                "overlay.scale must be between 0.5 and 2.0".into(),
            ));
        }

        Ok(())
    }
}

/// Parse and validate one profile from JSON text.
///
/// # Errors
///
/// Returns [`ProfileError::Json`] for bad JSON and [`ProfileError::Invalid`]
/// for bad content.
pub fn load_profile(json: &str) -> Result<GameProfile, ProfileError> {
    let profile: GameProfile = serde_json::from_str(json).map_err(|source| ProfileError::Json {
        path: PathBuf::from("<memory>"),
        source,
    })?;
    profile.validate()?;
    Ok(profile)
}

/// Load every `*.json` profile in a folder.
///
/// Bad files are reported in the returned error list, good files are still
/// returned. The order is stable by file name.
///
/// # Errors
///
/// Returns [`ProfileError::Io`] when the folder itself cannot be read.
pub fn load_profile_dir(dir: &Path) -> Result<(Vec<GameProfile>, Vec<ProfileError>), ProfileError> {
    let mut paths: Vec<PathBuf> = std::fs::read_dir(dir)
        .map_err(|source| ProfileError::Io {
            path: dir.to_path_buf(),
            source,
        })?
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|ext| ext == "json"))
        .collect();
    paths.sort();

    let mut profiles = Vec::new();
    let mut errors = Vec::new();

    for path in paths {
        match std::fs::read_to_string(&path) {
            Ok(text) => match serde_json::from_str::<GameProfile>(&text) {
                Ok(profile) => match profile.validate() {
                    Ok(()) => profiles.push(profile),
                    Err(error) => errors.push(error),
                },
                Err(source) => errors.push(ProfileError::Json { path, source }),
            },
            Err(source) => errors.push(ProfileError::Io { path, source }),
        }
    }

    Ok((profiles, errors))
}

/// Android package ids look like `com.example.game`: at least two segments,
/// each starting with a letter, made of letters, digits and underscores.
fn is_android_package(name: &str) -> bool {
    let segments: Vec<&str> = name.split('.').collect();
    if segments.len() < 2 {
        return false;
    }
    segments.iter().all(|segment| {
        let mut chars = segment.chars();
        chars
            .next()
            .is_some_and(|first| first.is_ascii_alphabetic())
            && chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = include_str!("../../profiles/subway_surfers_city.json");

    #[test]
    fn sample_profile_is_valid() {
        let profile = load_profile(SAMPLE).expect("sample profile loads");
        assert_eq!(profile.package_name, "com.sybogames.subway.surfers.game");
        assert!(profile.default_widgets.contains(&"stopwatch".to_string()));
    }

    #[test]
    fn rejects_unknown_widgets_and_bad_packages() {
        let mut profile = load_profile(SAMPLE).expect("sample profile loads");
        profile.default_widgets.push("aim_bot".into());
        assert!(profile.validate().is_err());

        let mut profile = load_profile(SAMPLE).expect("sample profile loads");
        profile.package_name = "no dots".into();
        assert!(profile.validate().is_err());
    }

    #[test]
    fn rejects_wrong_schema_version() {
        let mut profile = load_profile(SAMPLE).expect("sample profile loads");
        profile.schema_version = 99;
        assert!(profile.validate().is_err());
    }

    #[test]
    fn accepts_dotted_package_names() {
        assert!(is_android_package("com.kiloo.subwaysurf"));
        assert!(!is_android_package("com..game"));
        assert!(!is_android_package("1com.game"));
    }
}
