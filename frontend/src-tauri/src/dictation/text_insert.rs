use anyhow::Result;

#[cfg(not(target_os = "ios"))]
mod desktop {
    use anyhow::{anyhow, Result};
    use arboard::Clipboard;
    use enigo::{Direction::Click, Direction::Press, Direction::Release, Enigo, Key, Keyboard, Settings};
    use log::{info, warn};

    #[cfg(target_os = "macos")]
    mod macos_permissions {
        use anyhow::{anyhow, Result};

        #[link(name = "ApplicationServices", kind = "framework")]
        extern "C" {
            fn AXIsProcessTrusted() -> bool;
        }

        pub fn ensure_trusted() -> Result<()> {
            if unsafe { AXIsProcessTrusted() } {
                Ok(())
            } else {
                Err(anyhow!(
                    "Skjald needs Accessibility permission to type dictated text. Enable it in \
                     System Settings -> Privacy & Security -> Accessibility, then try dictation again."
                ))
            }
        }
    }

    /// Save the current clipboard contents, place `text` on the clipboard, simulate a
    /// paste keystroke at the focused cursor, then restore the previous clipboard contents.
    ///
    /// Runs on the calling thread and blocks briefly (clipboard settle + paste-delivery
    /// delays) - call this from a blocking context (e.g. `spawn_blocking`), not directly
    /// on an async executor thread.
    pub fn insert_text_at_cursor(text: &str) -> Result<()> {
        #[cfg(target_os = "macos")]
        macos_permissions::ensure_trusted()?;

        if text.is_empty() {
            return Ok(());
        }

        let mut clipboard =
            Clipboard::new().map_err(|e| anyhow!("Failed to access clipboard: {:?}", e))?;
        let previous = clipboard.get_text().ok();

        clipboard
            .set_text(text.to_string())
            .map_err(|e| anyhow!("Failed to set clipboard text: {:?}", e))?;

        // Give the OS clipboard a brief moment to settle before the paste keystroke.
        std::thread::sleep(std::time::Duration::from_millis(50));

        let paste_result = simulate_paste();

        // Give the paste keystroke time to land in the target application before
        // restoring the clipboard out from under it.
        std::thread::sleep(std::time::Duration::from_millis(100));
        if let Some(previous) = previous {
            if let Err(e) = clipboard.set_text(previous) {
                warn!(
                    "Dictation: failed to restore previous clipboard contents: {:?}",
                    e
                );
            }
        }

        paste_result?;
        info!(
            "Dictation: inserted {} chars at cursor via paste",
            text.chars().count()
        );
        Ok(())
    }

    fn simulate_paste() -> Result<()> {
        let mut enigo = Enigo::new(&Settings::default())
            .map_err(|e| anyhow!("Failed to initialize input simulator: {:?}", e))?;

        #[cfg(target_os = "macos")]
        let modifier = Key::Meta;
        #[cfg(not(target_os = "macos"))]
        let modifier = Key::Control;

        enigo
            .key(modifier, Press)
            .map_err(|e| anyhow!("Failed to press modifier key: {:?}", e))?;
        enigo
            .key(Key::Unicode('v'), Click)
            .map_err(|e| anyhow!("Failed to send 'v' key: {:?}", e))?;
        enigo
            .key(modifier, Release)
            .map_err(|e| anyhow!("Failed to release modifier key: {:?}", e))?;

        Ok(())
    }
}

#[cfg(not(target_os = "ios"))]
pub use desktop::insert_text_at_cursor;

/// iOS: no accessibility API or global paste target exists in the sandboxed,
/// single-foreground-app model - there's no "other app" to insert text into.
#[cfg(target_os = "ios")]
pub fn insert_text_at_cursor(_text: &str) -> Result<()> {
    Err(anyhow::anyhow!(
        "Text insertion into external apps is not supported on iOS"
    ))
}
