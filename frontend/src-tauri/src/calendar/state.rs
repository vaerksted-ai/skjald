use tokio::sync::{Mutex, MutexGuard};

/// Guards against overlapping Google Calendar OAuth connection attempts
/// (e.g. a double-click on "Connect") racing on the same loopback listener.
/// Managed as Tauri state (`.manage()`-d in `lib.rs`).
#[derive(Default)]
pub struct CalendarOAuthState {
    connecting: Mutex<()>,
    /// Signing in to a Skjald account with Google uses its own loopback listener and its own lock, so it never
    /// blocks (or is blocked by) a calendar connection.
    signing_in: Mutex<()>,
}

impl CalendarOAuthState {
    pub fn try_lock(&self) -> Result<MutexGuard<'_, ()>, String> {
        self.connecting
            .try_lock()
            .map_err(|_| "A Google Calendar connection attempt is already in progress".to_string())
    }

    pub fn try_lock_sign_in(&self) -> Result<MutexGuard<'_, ()>, String> {
        self.signing_in
            .try_lock()
            .map_err(|_| "A Google sign-in is already in progress".to_string())
    }
}
