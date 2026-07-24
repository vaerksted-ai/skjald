use tokio::sync::{Mutex, MutexGuard};

/// Guards against overlapping Microsoft Calendar OAuth connection attempts
/// (e.g. a double-click on "Connect") racing on the same loopback listener.
/// Independent of `CalendarOAuthState` -- a Google connect in flight must not
/// block a simultaneous Microsoft connect attempt, since they use
/// independent ports/tables. Managed as Tauri state (`.manage()`-d in
/// `lib.rs`).
#[derive(Default)]
pub struct MicrosoftCalendarOAuthState {
    connecting: Mutex<()>,
}

impl MicrosoftCalendarOAuthState {
    pub fn try_lock(&self) -> Result<MutexGuard<'_, ()>, String> {
        self.connecting.try_lock().map_err(|_| {
            "A Microsoft Calendar connection attempt is already in progress".to_string()
        })
    }
}
