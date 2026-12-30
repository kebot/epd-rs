// SPDX-License-Identifier: AGPL-3.0-only
//! Which window is the one in front, and whether the screen is on: one rule for the display and the helper.

/// E-Ink Settings: its pages, and the Quick Panel.
pub const SETTINGS: &str = "com.bookedos.epdsettings";
/// The Quick Panel's page in E-Ink Settings.
pub const PANEL: &str = "QuickPanelActivity";

/// The keyboard is a window over the app, not an app; its settings are an app.
fn keyboard(app: &str, page: &str) -> bool { ["inputmethod", ".ime", "keyboard"].iter().any(|k| app.contains(k)) && !page.contains("Activity") }

/// Does this window come over the app in front without taking its place? The shade and the keyboard do.
pub fn covers(app: &str, page: &str) -> bool { app.starts_with("com.android.systemui") || app == "NotificationShade" || keyboard(app, page) }

/// Windows a mode picked for now in the Quick Panel waits under: more than `covers`, as the Quick Panel itself, the lock
/// screen and Android's dialogs come and go while the owner is still in the app.
pub fn passing(app: &str) -> bool {
    app.is_empty() || [SETTINGS, "com.android.systemui", "NotificationShade", "Keyguard", "android", "com.android.permissioncontroller", "com.android.intentresolver"].contains(&app)
}

/// Is the Quick Panel up?
pub fn is_panel(app: &str, page: &str) -> bool { app == SETTINGS && page.contains(PANEL) }

/// Android's `debug.tracing.screen_state`: is the screen on? None: it does not say.
pub fn screen_on(state: &str) -> Option<bool> { match state { "2" => Some(true), "1" | "3" | "4" => Some(false), _ => None } }

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn what_comes_over_an_app() {
        assert!(covers("com.android.systemui", "FrameLayout") && covers("NotificationShade", ""));
        assert!(covers("com.bookedos.keyboard", "android.inputmethodservice.SoftInputWindow"));
        assert!(!covers("com.bookedos.keyboard", "com.bookedos.keyboard.SettingsActivity"));
        assert!(!covers("org.draw", "org.draw.Main") && covers("com.android.systemui.media", "x"));
        assert!(passing(SETTINGS) && passing("Keyguard") && !passing("org.draw"));
        assert!(is_panel(SETTINGS, "com.bookedos.epdsettings.QuickPanelActivity") && !is_panel(SETTINGS, "com.bookedos.epdsettings.MainActivity"));
    }
    #[test]
    fn the_screen_state() { assert_eq!(["2", "1", "3", "4", "0", ""].map(screen_on), [Some(true), Some(false), Some(false), Some(false), None, None]); }
}
