//! # GameX Overlay
//!
//! This crate hosts the floating HUD. It draws the commands that
//! [`gamex_scripting`] returns each frame (`hud.draw_text`, `hud.draw_rect`)
//! on a `SYSTEM_ALERT_WINDOW` surface, on top of the running game.
//!
//! Nothing in this crate reads game memory or injects input. It only draws
//! pixels that sit above the game window.
//!
//! Status: placeholder for step 1 of the project. The renderer and the
//! foreground service land in a later step.

/// Android permission needed to draw on top of other apps.
/// The user must grant it in Settings, or the overlay cannot start.
pub const OVERLAY_PERMISSION: &str = "android.permission.SYSTEM_ALERT_WINDOW";

/// Notification channel used by the overlay foreground service.
pub const SERVICE_CHANNEL_ID: &str = "gamex.overlay";
