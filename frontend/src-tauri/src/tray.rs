// No system tray on iOS -- recording is controlled entirely from the in-app UI,
// so the real implementation below is desktop-only and iOS gets no-op stubs
// with the same public signatures (see bottom of file) so call sites elsewhere
// don't need per-platform gating.
#[cfg(not(target_os = "ios"))]
mod desktop {
    use std::sync::Mutex;
    use tauri::{
        menu::{MenuBuilder, MenuItemBuilder, PredefinedMenuItem},
        tray::TrayIconBuilder,
        AppHandle, Emitter, Listener, Manager, Runtime,
    };

    /// Display-only tray label. **Not** a source of truth for lifecycle
    /// state — arch spec §6 retires the previous `RecordingState` enum;
    /// the meeting row (via `session-transition`) is now authoritative.
    /// This enum's variants are pure label choices derived from the
    /// projected lifecycle state + finalizing_stage; nothing in the tray
    /// stores it as durable state.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub enum TrayDisplayLabel {
        Stopped,
        Starting,
        Recording,
        Pausing,
        Paused,
        Resuming,
        Stopping,
    }

    /// In-process cache populated by the `session-transition` listener
    /// registered in `create_tray`. Read by `derive_tray_label` when
    /// building the menu.
    static PROJECTED_LABEL: Mutex<TrayDisplayLabel> = Mutex::new(TrayDisplayLabel::Stopped);

    fn set_projected(label: TrayDisplayLabel) {
        if let Ok(mut g) = PROJECTED_LABEL.lock() {
            *g = label;
        }
    }

    fn projected() -> TrayDisplayLabel {
        PROJECTED_LABEL.lock().map(|g| *g).unwrap_or(TrayDisplayLabel::Stopped)
    }

    pub fn create_tray<R: Runtime>(app: &AppHandle<R>) -> tauri::Result<()> {
        // Start with default menu, will update with actual state after initialization
        // Pass can_record=true initially, will be updated by update_tray_menu immediately
        let menu = build_menu(app, TrayDisplayLabel::Stopped, true)?;

        TrayIconBuilder::with_id("main-tray")
            .menu(&menu)
            .tooltip("Skjald")
            .icon(app.default_window_icon().unwrap().clone())
            .on_menu_event(|app, event| handle_menu_event(app, event.id.as_ref()))
            .build(app)?;

        // Session-recording lifecycle: subscribe to `session-transition` (T2)
        // and project the payload onto the tray's display label. This is the
        // only source that mutates PROJECTED_LABEL — the tray does not
        // originate lifecycle state (arch spec §6 boundary).
        let app_for_listener = app.clone();
        app.listen("session-transition", move |event| {
            #[derive(serde::Deserialize)]
            #[serde(rename_all = "camelCase")]
            struct Payload {
                state: String,
                finalizing_stage: Option<String>,
            }
            if let Ok(p) = serde_json::from_str::<Payload>(event.payload()) {
                let label = match (p.state.as_str(), p.finalizing_stage.as_deref()) {
                    ("intended", _) => TrayDisplayLabel::Starting,
                    ("capturing", _) => TrayDisplayLabel::Recording,
                    ("finalizing", Some("stopping")) | ("finalizing", None) => {
                        TrayDisplayLabel::Stopping
                    }
                    ("finalizing", Some(_)) => TrayDisplayLabel::Stopping,
                    ("saved", _) | ("failed", _) | ("stopped", _) => TrayDisplayLabel::Stopped,
                    _ => TrayDisplayLabel::Stopped,
                };
                set_projected(label);
                update_tray_menu(&app_for_listener);
            }
        });

        // Update tray menu with actual recording state after creation
        update_tray_menu(app);

        Ok(())
    }

    fn handle_menu_event<R: Runtime>(app: &AppHandle<R>, item_id: &str) {
        match item_id {
            "toggle_recording" => toggle_recording_handler(app),
            "pause_recording" => pause_recording_handler(app),
            "resume_recording" => resume_recording_handler(app),
            "stop_recording" => stop_recording_handler(app),
            "open_window" => focus_main_window(app),
            "settings" => {
                focus_main_window(app);
                if let Some(window) = app.get_webview_window("main") {
                    let _ = window.eval("window.location.assign('/settings')");
                }
            }
            "check_updates" => check_updates_handler(app),
            "quit" => app.exit(0),
            _ => {}
        }
    }
    fn toggle_recording_handler<R: Runtime>(app: &AppHandle<R>) {
        focus_main_window(app);
        let app_clone = app.clone();
        tauri::async_runtime::spawn(async move {
            if crate::is_recording().await {
                // Immediately show stopping state
                set_tray_state(&app_clone, TrayDisplayLabel::Stopping);

                log::info!("Tray toggle: Stopping recording...");

                // Generate save path (same as RecordingControls.tsx)
                let data_dir = match app_clone.path().app_data_dir() {
                    Ok(dir) => dir,
                    Err(e) => {
                        log::error!("Failed to get app data dir: {}", e);
                        update_tray_menu_async(&app_clone).await;
                        return;
                    }
                };

                let timestamp = chrono::Local::now().format("%Y-%m-%dT%H-%M-%S").to_string();
                let save_path = data_dir.join(format!("recording-{}.wav", timestamp));

                // Call Rust stop_recording command (like pause/resume pattern)
                let stop_result = crate::audio::recording_commands::stop_recording(
                    app_clone.clone(),
                    crate::audio::recording_commands::RecordingArgs {
                        save_path: save_path.to_string_lossy().to_string(),
                    },
                )
                .await;

                // Handle result
                match stop_result {
                    Ok(_) => {
                        log::info!("Tray toggle: Recording stopped successfully");

                        // Trigger frontend post-processing via event (works from any page)
                        // (SQLite save, navigation, analytics)
                        if let Err(e) = app_clone.emit("recording-stop-complete", true) {
                            log::error!("Tray toggle: Failed to emit recording-stop-complete event: {}", e);
                        }
                    }
                    Err(e) => {
                        log::error!("Tray toggle: Failed to stop recording: {}", e);
                        // Revert tray state on error
                        update_tray_menu_async(&app_clone).await;
                    }
                }
            } else {
                // Immediately show starting state
                set_tray_state(&app_clone, TrayDisplayLabel::Starting);

                log::info!("Emitting start recording event from tray");
                if let Some(window) = app_clone.get_webview_window("main") {
                    let _ = window.eval("sessionStorage.setItem('autoStartRecording', 'true')"); // Set the flag to start recording automatically
                    let _ = window.eval("window.location.assign('/')");
                }
            }
        });
    }

    fn pause_recording_handler<R: Runtime>(app: &AppHandle<R>) {
        // Immediately show pausing state
        set_tray_state(app, TrayDisplayLabel::Pausing);

        let app_clone = app.clone();
        tauri::async_runtime::spawn(async move {
            if let Err(e) = crate::audio::recording_commands::pause_recording(app_clone.clone()).await {
                log::error!("Failed to pause recording from tray: {}", e);
                // Revert to current state on error
                update_tray_menu_async(&app_clone).await;
            } else {
                log::info!("Recording paused from tray");
                // The pause_recording function will call update_tray_menu, so no need to call it here
            }
        });
    }

    fn resume_recording_handler<R: Runtime>(app: &AppHandle<R>) {
        // Immediately show resuming state
        set_tray_state(app, TrayDisplayLabel::Resuming);

        let app_clone = app.clone();
        tauri::async_runtime::spawn(async move {
            if let Err(e) = crate::audio::recording_commands::resume_recording(app_clone.clone()).await
            {
                log::error!("Failed to resume recording from tray: {}", e);
                // Revert to current state on error
                update_tray_menu_async(&app_clone).await;
            } else {
                log::info!("Recording resumed from tray");
                // The resume_recording function will call update_tray_menu, so no need to call it here
            }
        });
    }

    fn stop_recording_handler<R: Runtime>(app: &AppHandle<R>) {
        // Immediately show stopping state
        set_tray_state(app, TrayDisplayLabel::Stopping);

        focus_main_window(app);
        let app_clone = app.clone();
        tauri::async_runtime::spawn(async move {
            log::info!("Tray: Stopping recording...");

            // Generate save path (same as RecordingControls.tsx)
            let data_dir = match app_clone.path().app_data_dir() {
                Ok(dir) => dir,
                Err(e) => {
                    log::error!("Failed to get app data dir: {}", e);
                    update_tray_menu_async(&app_clone).await;
                    return;
                }
            };

            let timestamp = chrono::Local::now().format("%Y-%m-%dT%H-%M-%S").to_string();
            let save_path = data_dir.join(format!("recording-{}.wav", timestamp));

            // Call Rust stop_recording command (like pause/resume pattern)
            let stop_result = crate::audio::recording_commands::stop_recording(
                app_clone.clone(),
                crate::audio::recording_commands::RecordingArgs {
                    save_path: save_path.to_string_lossy().to_string(),
                },
            )
            .await;

            // Handle result
            match stop_result {
                Ok(_) => {
                    log::info!("Tray: Recording stopped successfully");

                    // Trigger frontend post-processing via event (works from any page)
                    // (SQLite save, navigation, analytics)
                    if let Err(e) = app_clone.emit("recording-stop-complete", true) {
                        log::error!("Tray: Failed to emit recording-stop-complete event: {}", e);
                    }
                }
                Err(e) => {
                    log::error!("Tray: Failed to stop recording: {}", e);
                    // Revert tray state on error
                    update_tray_menu_async(&app_clone).await;
                }
            }
        });
    }

    fn check_updates_handler<R: Runtime>(app: &AppHandle<R>) {
        focus_main_window(app);
        if let Some(window) = app.get_webview_window("main") {
            let _ = window.eval(
                "window.dispatchEvent(new CustomEvent('check-updates-from-tray'))"
            );
        }
    }

    pub fn update_tray_menu<R: Runtime>(app: &AppHandle<R>) {
        // For sync update, spawn async task to get current state
        let app_clone = app.clone();
        tauri::async_runtime::spawn(async move {
            // Small delay to ensure recording state has been updated
            tokio::time::sleep(tokio::time::Duration::from_millis(100)).await;
            update_tray_menu_async(&app_clone).await;
        });
    }

    pub fn set_tray_state<R: Runtime>(app: &AppHandle<R>, state: TrayDisplayLabel) {
        log::info!("Tray: Setting intermediate state: {:?}", state);
        // During recording state transitions, we assume recording is allowed (we're already recording)
        if let Ok(menu) = build_menu(app, state, true) {
            if let Some(tray) = app.tray_by_id("main-tray") {
                let result = tray.set_menu(Some(menu));
                log::info!("Tray: Intermediate state menu update result: {:?}", result);
            } else {
                log::warn!("Tray: Could not find tray with id 'main-tray'");
            }
        } else {
            log::error!("Tray: Failed to build menu for intermediate state");
        }
    }

    /// Derive the tray display label from the projected `session-transition`
    /// cache. Falls back to the legacy `is_recording()`/`is_recording_paused()`
    /// booleans only if the projection hasn't emitted yet (pre-first-transition
    /// startup window). Pause is not part of the arch spec §1 lifecycle enum,
    /// so it's still read from the legacy path.
    async fn derive_tray_label() -> TrayDisplayLabel {
        let projected = projected();
        // Pause is orthogonal — check legacy pause state and override.
        if matches!(projected, TrayDisplayLabel::Recording) {
            let is_paused = crate::audio::recording_commands::is_recording_paused().await;
            if is_paused {
                return TrayDisplayLabel::Paused;
            }
        }
        if projected == TrayDisplayLabel::Stopped {
            // No projection yet — fall back to the legacy boolean so the very
            // first render before any session-transition has fired is correct.
            let is_recording = crate::audio::recording_commands::is_recording().await;
            if is_recording {
                let is_paused = crate::audio::recording_commands::is_recording_paused().await;
                return if is_paused {
                    TrayDisplayLabel::Paused
                } else {
                    TrayDisplayLabel::Recording
                };
            }
        }
        projected
    }

    /// Check if recording is allowed based on onboarding status and transcription model availability
    /// Returns true if:
    /// - Onboarding is complete (user may prefer Whisper later), OR
    /// - Parakeet transcription model is ready (downloaded)
    async fn check_can_record<R: Runtime>(app: &AppHandle<R>) -> bool {
        // First check if onboarding is complete
        let onboarding_complete = match crate::onboarding::load_onboarding_status(app).await {
            Ok(status) => status.completed,
            Err(e) => {
                log::warn!("Tray: Failed to load onboarding status: {}, assuming complete", e);
                true // Assume complete if we can't check (safe default)
            }
        };

        // If onboarding is complete, always allow recording
        // (user may prefer Whisper or have their own transcription setup)
        if onboarding_complete {
            return true;
        }

        // During onboarding, check if Parakeet transcription model is ready
        match crate::parakeet_engine::commands::parakeet_has_available_models().await {
            Ok(has_models) => has_models,
            Err(e) => {
                log::warn!("Tray: Failed to check Parakeet models: {}, assuming not ready", e);
                false
            }
        }
    }

    pub async fn update_tray_menu_async<R: Runtime>(app: &AppHandle<R>) {
        log::info!("Tray: update_tray_menu_async called");
        // Get the current recording state
        let recording_state = derive_tray_label().await;
        log::info!("Tray: Current recording state: {:?}", recording_state);

        // Determine if recording should be allowed
        // Only block recording during incomplete onboarding when no transcription model is ready
        let can_record = check_can_record(app).await;
        log::info!("Tray: can_record: {}", can_record);

        if let Ok(menu) = build_menu(app, recording_state, can_record) {
            if let Some(tray) = app.tray_by_id("main-tray") {
                let result = tray.set_menu(Some(menu));
                log::info!("Tray: Menu update result: {:?}", result);
            } else {
                log::warn!("Tray: Could not find tray with id 'main-tray'");
            }
        } else {
            log::error!("Tray: Failed to build menu");
        }
    }

    fn build_menu<R: Runtime>(
        app: &AppHandle<R>,
        state: TrayDisplayLabel,
        can_record: bool, // True if recording is allowed (onboarding complete OR transcription model ready)
    ) -> tauri::Result<tauri::menu::Menu<R>> {
        let mut builder = MenuBuilder::new(app);

        // If recording is not allowed (during onboarding, no transcription model), show disabled message
        if !can_record {
            builder = builder.item(
                &MenuItemBuilder::new("⏳ Downloading transcription model...")
                    .enabled(false)
                    .build(app)?,
            );
        } else {
            match state {
                TrayDisplayLabel::Stopped => {
                    builder = builder
                        .item(&MenuItemBuilder::with_id("toggle_recording", "Start Recording").build(app)?);
                }
                TrayDisplayLabel::Starting => {
                    builder = builder.item(
                        &MenuItemBuilder::new("🔄 Starting Recording...")
                            .enabled(false)
                            .build(app)?,
                    );
                }
                TrayDisplayLabel::Recording => {
                    builder = builder
                        .item(&MenuItemBuilder::with_id("pause_recording", "⏸ Pause Recording").build(app)?)
                        .item(&MenuItemBuilder::with_id("stop_recording", "⏹ Stop Recording").build(app)?);
                }
                TrayDisplayLabel::Pausing => {
                    builder = builder
                        .item(
                            &MenuItemBuilder::new("⏸ Pausing...")
                                .enabled(false)
                                .build(app)?,
                        )
                        .item(&MenuItemBuilder::with_id("stop_recording", "⏹ Stop Recording").build(app)?);
                }
                TrayDisplayLabel::Paused => {
                    builder = builder
                        .item(
                            &MenuItemBuilder::with_id("resume_recording", "▶ Resume Recording")
                                .build(app)?,
                        )
                        .item(&MenuItemBuilder::with_id("stop_recording", "⏹ Stop Recording").build(app)?);
                }
                TrayDisplayLabel::Resuming => {
                    builder = builder
                        .item(
                            &MenuItemBuilder::new("▶ Resuming...")
                                .enabled(false)
                                .build(app)?,
                        )
                        .item(&MenuItemBuilder::with_id("stop_recording", "⏹ Stop Recording").build(app)?);
                }
                TrayDisplayLabel::Stopping => {
                    builder = builder.item(
                        &MenuItemBuilder::new("⏹ Stopping...")
                            .enabled(false)
                            .build(app)?,
                    );
                }
            }
        }

        builder
            .item(&PredefinedMenuItem::separator(app)?)
            .item(&MenuItemBuilder::with_id("open_window", "Open Main Window").build(app)?)
            .item(&MenuItemBuilder::with_id("settings", "Settings").build(app)?)
            .item(&MenuItemBuilder::with_id("check_updates", "Check for Updates").build(app)?)
            .item(&PredefinedMenuItem::separator(app)?)
            .item(&MenuItemBuilder::with_id("quit", "Quit").build(app)?)
            .build()
    }

    pub(crate) fn focus_main_window<R: Runtime>(app: &AppHandle<R>) {
        if let Some(window) = app.get_webview_window("main") {
            if let Err(e) = window.unminimize() {
                log::error!("Failed to unminimize main window: {}", e);
            }

            if let Err(e) = window.show() {
                log::error!("Failed to show main window: {}", e);
            }

            if let Err(e) = window.set_focus() {
                log::error!("Failed to focus main window: {}", e);
            }

            if let Err(e) = window.eval("window.focus()") {
                log::error!("Failed to focus main webview: {}", e);
            }
        } else {
            log::warn!("Could not find main window");
        }
    }
}

#[cfg(not(target_os = "ios"))]
pub use desktop::{create_tray, update_tray_menu};

#[cfg(not(target_os = "ios"))]
pub(crate) use desktop::focus_main_window;

#[cfg(target_os = "ios")]
pub fn create_tray<R: tauri::Runtime>(_app: &tauri::AppHandle<R>) -> tauri::Result<()> {
    Ok(())
}

#[cfg(target_os = "ios")]
pub fn update_tray_menu<R: tauri::Runtime>(_app: &tauri::AppHandle<R>) {}

#[cfg(target_os = "ios")]
pub(crate) fn focus_main_window<R: tauri::Runtime>(_app: &tauri::AppHandle<R>) {}
