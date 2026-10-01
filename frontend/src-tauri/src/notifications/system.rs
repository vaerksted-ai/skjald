use crate::notifications::types::{Notification, NotificationPriority, NotificationTimeout};
use anyhow::{Result, anyhow};
use log::{info as log_info, error as log_error};
use tauri::{AppHandle, Runtime};
use tauri_plugin_notification::{NotificationExt, PermissionState};
use std::time::Duration;

/// Cross-platform system notification handler
pub struct SystemNotificationHandler<R: Runtime> {
    app_handle: AppHandle<R>,
}

impl<R: Runtime> SystemNotificationHandler<R> {
    pub fn new(app_handle: AppHandle<R>) -> Self {
        Self {
            app_handle,
        }
    }

    /// Show a notification using Tauri's notification plugin
    pub async fn show_notification(&self, notification: Notification) -> Result<()> {
        log_info!("Attempting to show notification: {}", notification.title);

        // Check if DND is active and respect user settings
        if self.is_dnd_active().await && self.should_respect_dnd(&notification) {
            log_info!("DND is active, skipping notification: {}", notification.title);
            return Ok(());
        }

        // Use Tauri notification for all platforms
        log_info!("Showing Tauri notification: {}", notification.title);

        let mut builder = self.app_handle.notification().builder()
            .title(&notification.title);

        #[cfg(target_os = "ios")]
        {
            builder = builder.body(&notification.body);
            if let Some(subtitle) = &notification.subtitle {
                builder = builder.subtitle(subtitle);
            }
        }
        #[cfg(not(target_os = "ios"))]
        {
            builder = match &notification.subtitle {
                Some(subtitle) => builder.body(format!("{}\n{}", subtitle, notification.body)),
                None => builder.body(&notification.body),
            };
        }

        if let Some(action_type_id) = &notification.action_type_id {
            builder = builder.action_type_id(action_type_id);
        }
        for (key, value) in &notification.extra {
            builder = builder.extra(key, value);
        }

        match builder.show() {
            Ok(_) => {
                log_info!("Successfully showed Tauri notification: {}", notification.title);
                Ok(())
            }
            Err(e) => {
                log_error!("Failed to show Tauri notification: {}", e);
                Err(anyhow!("Failed to show notification: {}", e))
            }
        }
    }

    /// Check if Do Not Disturb is currently active
    /// Note: DND is managed through app settings, not system-level checks
    pub async fn is_dnd_active(&self) -> bool {
        // App manages DND through its own notification settings
        // No need to check system-level DND status
        false
    }

    /// Get the actual system DND status
    /// Note: DND is managed through app settings, not system-level checks
    pub async fn get_system_dnd_status(&self) -> bool {
        // App manages DND through its own notification settings
        // No need to check system-level DND status
        false
    }

    /// Request notification permission from the system.
    ///
    /// Actually asks the OS via `tauri-plugin-notification` (uniformly on desktop and
    /// mobile - both back-ends expose the same `permission_state`/`request_permission` API,
    /// see `tauri-plugin-notification`'s `desktop.rs`/`mobile.rs`). This matters most on
    /// iOS, where scheduled local notifications (calendar reminders) never surface without a
    /// real `UNUserNotificationCenter` grant - a previous version of this function always
    /// returned `Ok(true)` without ever calling the plugin, which happened not to matter on
    /// desktop (where notifications generally work unprompted) but would have silently
    /// broken iOS notifications.
    pub async fn request_permission(&self) -> Result<bool> {
        log_info!("Requesting notification permission");

        let current = self
            .app_handle
            .notification()
            .permission_state()
            .map_err(|e| anyhow!("Failed to check notification permission state: {}", e))?;

        let granted = match current {
            PermissionState::Granted => true,
            PermissionState::Denied => false,
            PermissionState::Prompt | PermissionState::PromptWithRationale => {
                let requested = self
                    .app_handle
                    .notification()
                    .request_permission()
                    .map_err(|e| anyhow!("Failed to request notification permission: {}", e))?;
                matches!(requested, PermissionState::Granted)
            }
        };

        log_info!("Notification permission state: granted={}", granted);
        Ok(granted)
    }

    /// Show a test notification to verify the system is working
    #[allow(dead_code)] // Used by show_test_notification command for manual testing
    async fn show_test_notification(&self) -> Result<()> {
        let test_notification = Notification::test_notification();
        self.show_notification(test_notification).await
    }

    /// Determine if we should respect DND for this notification
    fn should_respect_dnd(&self, notification: &Notification) -> bool {
        match notification.priority {
            NotificationPriority::Critical => false, // Always show critical notifications
            _ => true, // Respect DND for all other priorities
        }
    }

    /// Clear all notifications (platform-specific)
    pub async fn clear_notifications(&self) -> Result<()> {
        log_info!("Clearing all notifications");

        // This is platform-specific and complex to implement
        // For now, we'll just log that we attempted to clear
        // Future enhancement can add platform-specific clearing

        Ok(())
    }
}

/// Convert notification timeout to duration
impl From<&NotificationTimeout> for Option<Duration> {
    fn from(timeout: &NotificationTimeout) -> Self {
        match timeout {
            NotificationTimeout::Never => None,
            NotificationTimeout::Seconds(secs) => Some(Duration::from_secs(*secs)),
            NotificationTimeout::Default => Some(Duration::from_secs(5)),
        }
    }
}