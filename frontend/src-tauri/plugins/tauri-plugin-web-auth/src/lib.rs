//! In-house, iOS-only Tauri plugin. Only ever compiled in as an
//! iOS-target dependency (see the app crate's Cargo.toml) so there is no
//! desktop/Android branch here at all -- unlike a publishable plugin, this
//! one has exactly one consumer and one platform.
//!
//! Exposes two commands to the app's Rust code (not JS-invokable -- there's
//! no `invoke_handler`/capability entry, since nothing calls these from the
//! webview):
//! - `open_url`: `UIApplication.shared.open`, replacing the subprocess-based
//!   `open`/`xdg-open`/`rundll32` dispatch `open_external_url` uses on desktop
//!   (iOS forbids spawning subprocesses entirely).
//! - `authenticate`: runs an OAuth authorization URL through
//!   `ASWebAuthenticationSession` and returns the final redirect URL. Used
//!   instead of desktop's "open system browser + wait on a loopback HTTP
//!   listener" flow, which relies on the app continuing to run while
//!   backgrounded -- iOS suspends that almost immediately.

use serde::{Deserialize, Serialize};
use tauri::{
    plugin::{mobile::PluginInvokeError, Builder, PluginHandle, TauriPlugin},
    Manager, Runtime,
};

tauri::ios_plugin_binding!(init_plugin_web_auth);

pub struct WebAuth<R: Runtime>(PluginHandle<R>);

#[derive(Serialize)]
struct OpenUrlArgs {
    url: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct AuthenticateArgs {
    url: String,
    callback_url_scheme: String,
}

#[derive(Deserialize)]
struct AuthenticateResponse {
    url: String,
}

// The Swift side always resolves with an object (never a bare `resolve()`),
// so a fixed empty-object response deserializes reliably here.
#[derive(Deserialize)]
struct Empty {}

impl<R: Runtime> WebAuth<R> {
    /// Opens `url` in Safari via `UIApplication.shared.open`.
    pub fn open_url(&self, url: String) -> Result<(), PluginInvokeError> {
        self.0
            .run_mobile_plugin::<Empty>("openUrl", OpenUrlArgs { url })
            .map(|_| ())
    }

    /// Runs `url` through `ASWebAuthenticationSession`, watching for a
    /// redirect to `callback_url_scheme`, and returns the final redirect URL
    /// (including its query string) as a string. Blocks the calling thread
    /// until the user finishes or cancels -- callers should run this off the
    /// async executor (e.g. `tauri::async_runtime::spawn_blocking`).
    pub fn authenticate(
        &self,
        url: String,
        callback_url_scheme: String,
    ) -> Result<String, PluginInvokeError> {
        self.0
            .run_mobile_plugin::<AuthenticateResponse>(
                "authenticate",
                AuthenticateArgs {
                    url,
                    callback_url_scheme,
                },
            )
            .map(|r| r.url)
    }
}

pub trait WebAuthExt<R: Runtime> {
    fn web_auth(&self) -> &WebAuth<R>;
}

impl<R: Runtime, T: Manager<R>> WebAuthExt<R> for T {
    fn web_auth(&self) -> &WebAuth<R> {
        self.state::<WebAuth<R>>().inner()
    }
}

pub fn init<R: Runtime>() -> TauriPlugin<R> {
    Builder::new("web-auth")
        .setup(|app, api| {
            let handle = api.register_ios_plugin(init_plugin_web_auth)?;
            app.manage(WebAuth(handle));
            Ok(())
        })
        .build()
}
