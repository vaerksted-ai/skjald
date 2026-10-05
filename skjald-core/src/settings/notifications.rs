//! Notification settings: what the app may notify about, and how long before a meeting it reminds.
//!
//! The data lives in one JSON file (`notifications.json`); the Tauri app keeps it in the user's config
//! directory (`notifications/settings.rs`), a native host in the app data directory (`load`/`save`).

use std::path::Path;

use serde::{Deserialize, Serialize};

pub const NOTIFICATIONS_FILE: &str = "notifications.json";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NotificationSettings {
    /// Enable recording lifecycle notifications (start/stop/pause/resume)
    pub recording_notifications: bool,

    /// Enable time-based meeting reminders
    pub time_based_reminders: bool,

    /// Enable meeting reminders based on calendar events
    pub meeting_reminders: bool,

    /// Respect system Do Not Disturb settings
    pub respect_do_not_disturb: bool,

    /// Enable notification sounds
    pub notification_sound: bool,

    /// System notification permission has been granted
    pub system_permission_granted: bool,

    /// User has completed the initial notification setup
    pub consent_given: bool,

    /// Manual DND mode (user-controlled)
    pub manual_dnd_mode: bool,

    /// Notification preferences for different types
    pub notification_preferences: NotificationPreferences,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NotificationPreferences {
    /// Show recording paused notifications
    pub show_recording_paused: bool,

    /// Show recording resumed notifications
    pub show_recording_resumed: bool,

    /// Show transcription complete notifications
    pub show_transcription_complete: bool,

    /// Show meeting reminder notifications
    pub show_meeting_reminders: bool,

    /// Show system error notifications
    pub show_system_errors: bool,

    /// Minutes before meeting to show reminder (0 = disabled)
    pub meeting_reminder_minutes: Vec<u64>,

    /// Show "<name> is written up" style notification when an import finishes while the
    /// app is not in front (Settings > Notifications > Import finished).
    #[serde(default = "default_true")]
    pub show_import_finished: bool,

    /// Desktop: keep firing calendar reminders while the main window is closed (the menu
    /// bar icon keeps the app alive). Off: reminders only while the window is showing.
    #[serde(default = "default_true")]
    pub show_reminders_when_window_closed: bool,
}

fn default_true() -> bool {
    true
}

/// The lead times Settings offers: Off, 5, 10 or 15 minutes.
pub const REMINDER_LEAD_OPTIONS: [u64; 3] = [5, 10, 15];

/// Minutes before a meeting to remind, or `None` when meeting reminders are off. Settings
/// stores exactly one lead time; older files that stored several (`[15, 5]`) resolve to the
/// shortest that is an offered option, so the choice the UI shows is the one that fires.
pub fn reminder_lead_minutes(prefs: &NotificationPreferences) -> Option<u64> {
    if !prefs.show_meeting_reminders {
        return None;
    }
    prefs
        .meeting_reminder_minutes
        .iter()
        .copied()
        .filter(|m| REMINDER_LEAD_OPTIONS.contains(m))
        .min()
        .or(Some(REMINDER_LEAD_OPTIONS[0]))
}

impl Default for NotificationSettings {
    fn default() -> Self {
        Self {
            recording_notifications: true,
            time_based_reminders: true,
            meeting_reminders: true,
            respect_do_not_disturb: true,
            notification_sound: true,
            system_permission_granted: false,
            consent_given: false,
            manual_dnd_mode: false,
            notification_preferences: NotificationPreferences::default(),
        }
    }
}

impl Default for NotificationPreferences {
    fn default() -> Self {
        Self {
            show_recording_paused: true,
            show_recording_resumed: true,
            show_transcription_complete: true,
            show_meeting_reminders: true,
            show_system_errors: true,
            meeting_reminder_minutes: vec![5],
            show_import_finished: true,
            show_reminders_when_window_closed: true,
        }
    }
}

/// The settings in `dir/notifications.json`, or the defaults when there is no (readable) file.
pub fn load(dir: &Path) -> NotificationSettings {
    std::fs::read_to_string(dir.join(NOTIFICATIONS_FILE))
        .ok()
        .and_then(|raw| serde_json::from_str(&raw).ok())
        .unwrap_or_default()
}

pub fn save(dir: &Path, settings: &NotificationSettings) -> Result<(), String> {
    std::fs::create_dir_all(dir).map_err(|e| format!("Could not save the notification settings: {e}"))?;
    let body = serde_json::to_string_pretty(settings).map_err(|e| e.to_string())?;
    std::fs::write(dir.join(NOTIFICATIONS_FILE), body)
        .map_err(|e| format!("Could not save the notification settings: {e}"))
}

/// The reminder choice as Settings shows it: `"off"`, `"5"`, `"10"` or `"15"`.
pub fn reminder_choice(prefs: &NotificationPreferences) -> &'static str {
    match reminder_lead_minutes(prefs) {
        None => "off",
        Some(10) => "10",
        Some(15) => "15",
        Some(_) => "5",
    }
}

/// Applies a reminder choice (`"off"`, `"5"`, `"10"`, `"15"`): the same change the web's
/// `withReminderChoice` makes. Off keeps the stored lead time.
pub fn with_reminder_choice(prefs: &mut NotificationPreferences, choice: &str) -> Result<(), String> {
    match choice {
        "off" => prefs.show_meeting_reminders = false,
        other => {
            let minutes: u64 = other.parse().map_err(|_| format!("Unknown reminder choice: {other}"))?;
            if !REMINDER_LEAD_OPTIONS.contains(&minutes) {
                return Err(format!("Unknown reminder choice: {other}"));
            }
            prefs.show_meeting_reminders = true;
            prefs.meeting_reminder_minutes = vec![minutes];
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_lead_time_is_resolved_from_the_stored_list() {
        let mut p = NotificationPreferences::default();
        assert_eq!(reminder_lead_minutes(&p), Some(5));
        p.meeting_reminder_minutes = vec![15, 5];
        assert_eq!(reminder_lead_minutes(&p), Some(5));
        p.meeting_reminder_minutes = vec![10];
        assert_eq!(reminder_lead_minutes(&p), Some(10));
        p.meeting_reminder_minutes = vec![];
        assert_eq!(reminder_lead_minutes(&p), Some(5));
        p.show_meeting_reminders = false;
        assert_eq!(reminder_lead_minutes(&p), None);
    }

    #[test]
    fn old_settings_files_load_with_the_new_switches_on() {
        let json = r#"{"show_recording_paused":true,"show_recording_resumed":true,"show_transcription_complete":true,"show_meeting_reminders":true,"show_system_errors":true,"meeting_reminder_minutes":[15,5]}"#;
        let p: NotificationPreferences = serde_json::from_str(json).unwrap();
        assert!(p.show_import_finished && p.show_reminders_when_window_closed);
    }

    #[test]
    fn the_reminder_choice_round_trips() {
        let mut p = NotificationPreferences::default();
        assert_eq!(reminder_choice(&p), "5");
        with_reminder_choice(&mut p, "15").unwrap();
        assert_eq!(reminder_choice(&p), "15");
        with_reminder_choice(&mut p, "off").unwrap();
        assert_eq!(reminder_choice(&p), "off");
        assert_eq!(p.meeting_reminder_minutes, vec![15], "Off keeps the lead time");
        with_reminder_choice(&mut p, "10").unwrap();
        assert_eq!(reminder_choice(&p), "10");
        assert!(with_reminder_choice(&mut p, "7").is_err());
        assert!(with_reminder_choice(&mut p, "soon").is_err());
    }

    #[test]
    fn settings_are_saved_and_loaded() {
        let dir = std::env::temp_dir().join(format!("skjald-notif-{}", uuid::Uuid::new_v4()));
        assert!(load(&dir).notification_preferences.show_import_finished);
        let mut s = NotificationSettings::default();
        s.notification_preferences.show_import_finished = false;
        save(&dir, &s).unwrap();
        assert!(!load(&dir).notification_preferences.show_import_finished);
    }
}
