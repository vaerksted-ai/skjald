//! The macOS application menu.
//!
//! Tauri's default macOS menu binds ⌘M to Window › Minimize. The app uses ⌘M to
//! mark a moment while recording (design handoff §15), and a menu key equivalent
//! is taken before the webview ever sees the key, so the default menu would
//! minimise the window instead. This is the same standard menu with Minimize
//! kept but without that shortcut.

#[cfg(target_os = "macos")]
pub fn install<R: tauri::Runtime>(app: &tauri::AppHandle<R>) -> tauri::Result<()> {
    use tauri::menu::{AboutMetadata, Menu, MenuItem, PredefinedMenuItem, Submenu};
    use tauri::Manager;

    let name = app.package_info().name.clone();
    let about = AboutMetadata { name: Some(name.clone()), ..Default::default() };
    let check_updates =
        MenuItem::with_id(app, "skjald-check-updates", "Check for Updates…", true, None::<&str>)?;
    let app_menu = Submenu::with_items(
        app,
        &name,
        true,
        &[
            &PredefinedMenuItem::about(app, None, Some(about))?,
            &check_updates,
            &PredefinedMenuItem::separator(app)?,
            &PredefinedMenuItem::services(app, None)?,
            &PredefinedMenuItem::separator(app)?,
            &PredefinedMenuItem::hide(app, None)?,
            &PredefinedMenuItem::hide_others(app, None)?,
            &PredefinedMenuItem::show_all(app, None)?,
            &PredefinedMenuItem::separator(app)?,
            &PredefinedMenuItem::quit(app, None)?,
        ],
    )?;
    let edit = Submenu::with_items(
        app,
        "Edit",
        true,
        &[
            &PredefinedMenuItem::undo(app, None)?,
            &PredefinedMenuItem::redo(app, None)?,
            &PredefinedMenuItem::separator(app)?,
            &PredefinedMenuItem::cut(app, None)?,
            &PredefinedMenuItem::copy(app, None)?,
            &PredefinedMenuItem::paste(app, None)?,
            &PredefinedMenuItem::select_all(app, None)?,
        ],
    )?;
    let minimize = MenuItem::with_id(app, "skjald-minimize", "Minimize", true, None::<&str>)?;
    let window = Submenu::with_items(
        app,
        "Window",
        true,
        &[
            &minimize,
            &PredefinedMenuItem::maximize(app, None)?,
            &PredefinedMenuItem::fullscreen(app, None)?,
            &PredefinedMenuItem::separator(app)?,
            &PredefinedMenuItem::close_window(app, None)?,
        ],
    )?;
    app.set_menu(Menu::with_items(app, &[&app_menu, &edit, &window])?)?;
    app.on_menu_event(|app, event| {
        if event.id() == "skjald-minimize" {
            if let Some(window) = app.get_webview_window("main") {
                let _ = window.minimize();
            }
        } else if event.id() == "skjald-check-updates" {
            // Same event the tray's "Check for Updates" raises; UpdateCheckProvider forces a check.
            if let Some(window) = app.get_webview_window("main") {
                let _ = window.unminimize();
                let _ = window.show();
                let _ = window.set_focus();
                let _ = window.eval(
                    "window.dispatchEvent(new CustomEvent('check-updates-from-tray'))",
                );
            }
        }
    });
    Ok(())
}

#[cfg(not(target_os = "macos"))]
pub fn install<R: tauri::Runtime>(_app: &tauri::AppHandle<R>) -> tauri::Result<()> {
    Ok(())
}
