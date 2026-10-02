//! In-App Purchase for the Skjald Cloud subscription.
//!
//! On iOS, `tauri-plugin-storekit` talks to StoreKit 2. These commands wrap it
//! for the webview, and a dedicated thread long-polls the plugin and re-emits
//! each event as `storekit-event` (`{ kind: "entitlement_changed" }`), which the
//! plan page answers by re-reading the entitlements.
//!
//! Every command exists on every platform so the frontend can call it
//! unconditionally: off iOS each one answers `{ "supported": false }` and does
//! nothing. On iOS the answer is the plugin's, plus `"supported": true`. Only
//! verified StoreKit transactions ever count; there is no server-side check.
//!
//! The plugin's commands block until StoreKit answers (a purchase waits for the
//! person at the payment sheet), and a sync command runs on the main thread,
//! which the payment and management sheets need. So the commands here are async
//! and hand the blocking call to a worker thread.

use serde::Serialize;
use serde_json::{json, Value};
use tauri::{AppHandle, Runtime};

/// Event name the webview listens for.
pub const EVENT: &str = "storekit-event";

/// The webview's copy of a native event; the only `kind` is `entitlement_changed`.
#[derive(Debug, Clone, Serialize)]
pub struct StoreKitEvent {
    pub kind: String,
}

/// What every command answers off iOS.
pub fn unsupported() -> Value {
    json!({ "supported": false })
}

/// The plugin's answer with `"supported": true` added.
pub fn supported<T: Serialize>(answer: &T) -> Result<Value, String> {
    let mut value = serde_json::to_value(answer).map_err(|e| e.to_string())?;
    match value.as_object_mut() {
        Some(fields) => {
            fields.insert("supported".into(), Value::Bool(true));
            Ok(value)
        }
        None => Err("the StoreKit plugin answered with something that is not an object".into()),
    }
}

/// Starts relaying entitlement changes. Call once, after the plugin is registered.
#[cfg(target_os = "ios")]
pub fn start_event_relay<R: Runtime>(app: &AppHandle<R>) {
    use tauri::Emitter;
    use tauri_plugin_storekit::StoreKitExt;

    let app = app.clone();
    std::thread::Builder::new()
        .name("storekit-events".into())
        .spawn(move || loop {
            match app.storekit().next_event() {
                Ok(event) => {
                    let event = StoreKitEvent { kind: event.kind };
                    if let Err(e) = app.emit(EVENT, &event) {
                        log::error!("storekit: failed to emit {:?}: {}", event, e);
                    }
                }
                Err(e) => {
                    // The plugin never rejects nextEvent; if it somehow does, back off
                    // rather than spinning.
                    log::error!("storekit: nextEvent failed: {}", e);
                    std::thread::sleep(std::time::Duration::from_secs(5));
                }
            }
        })
        .expect("spawn storekit event thread");
}

#[cfg(not(target_os = "ios"))]
pub fn start_event_relay<R: Runtime>(_app: &AppHandle<R>) {}

/// The store's name and localized price for each product id:
/// `{ supported, products: [{ id, displayName, displayPrice, price, currencyCode, periodUnit?, periodValue? }] }`.
#[tauri::command]
pub async fn storekit_products<R: Runtime>(app: AppHandle<R>, ids: Vec<String>) -> Result<Value, String> {
    #[cfg(target_os = "ios")]
    {
        use tauri_plugin_storekit::StoreKitExt;
        let answer = tauri::async_runtime::spawn_blocking(move || app.storekit().products(ids))
            .await
            .map_err(|e| e.to_string())?
            .map_err(|e| e.to_string())?;
        return supported(&answer);
    }
    #[cfg(not(target_os = "ios"))]
    {
        let _ = (app, ids);
        Ok(unsupported())
    }
}

/// Buys a product: `{ supported, state: "success" | "pending" | "cancelled" | "unverified",
/// productId, transactionId?, expiresAt?, signedTransaction? }`. `app_account_token` (JS:
/// `appAccountToken`) is the signed-in Skjald Cloud account's UUID; StoreKit then carries it in the
/// signed transaction (`Product.PurchaseOption.appAccountToken`), which ties Apple's transactions
/// and server notifications to the account. A string that is not a UUID is rejected before the
/// payment sheet opens.
#[tauri::command]
pub async fn storekit_purchase<R: Runtime>(
    app: AppHandle<R>,
    id: String,
    app_account_token: Option<String>,
) -> Result<Value, String> {
    let app_account_token = normalize_account_token(app_account_token)?;
    #[cfg(target_os = "ios")]
    {
        use tauri_plugin_storekit::StoreKitExt;
        let answer = tauri::async_runtime::spawn_blocking(move || app.storekit().purchase(id, app_account_token))
            .await
            .map_err(|e| e.to_string())?
            .map_err(|e| e.to_string())?;
        return supported(&answer);
    }
    #[cfg(not(target_os = "ios"))]
    {
        let _ = (app, id, app_account_token);
        Ok(unsupported())
    }
}

/// An absent or blank token is "none"; anything else must be a UUID (checked here so the person
/// never reaches the payment sheet with a purchase that cannot be tied to the account).
pub(crate) fn normalize_account_token(token: Option<String>) -> Result<Option<String>, String> {
    match token.as_deref().map(str::trim) {
        None | Some("") => Ok(None),
        Some(t) if is_uuid(t) => Ok(Some(t.to_string())),
        Some(_) => Err("The account token is not a valid UUID".to_string()),
    }
}

fn is_uuid(s: &str) -> bool {
    let groups: Vec<&str> = s.split('-').collect();
    groups.len() == 5
        && [8, 4, 4, 4, 12].iter().zip(&groups).all(|(n, g)| g.len() == *n && g.bytes().all(|b| b.is_ascii_hexdigit()))
}

/// Asks the App Store to resend this Apple ID's purchases, then answers like
/// `storekit_entitlements`.
#[tauri::command]
pub async fn storekit_restore<R: Runtime>(app: AppHandle<R>) -> Result<Value, String> {
    #[cfg(target_os = "ios")]
    {
        use tauri_plugin_storekit::StoreKitExt;
        let answer = tauri::async_runtime::spawn_blocking(move || app.storekit().restore())
            .await
            .map_err(|e| e.to_string())?
            .map_err(|e| e.to_string())?;
        return supported(&answer);
    }
    #[cfg(not(target_os = "ios"))]
    {
        let _ = app;
        Ok(unsupported())
    }
}

/// The verified, active subscriptions:
/// `{ supported, active: [{ productId, expiresAt?, willRenew, isInTrial, signedTransaction? }] }`.
#[tauri::command]
pub async fn storekit_entitlements<R: Runtime>(app: AppHandle<R>) -> Result<Value, String> {
    #[cfg(target_os = "ios")]
    {
        use tauri_plugin_storekit::StoreKitExt;
        let answer = tauri::async_runtime::spawn_blocking(move || app.storekit().entitlements())
            .await
            .map_err(|e| e.to_string())?
            .map_err(|e| e.to_string())?;
        return supported(&answer);
    }
    #[cfg(not(target_os = "ios"))]
    {
        let _ = app;
        Ok(unsupported())
    }
}

/// Opens the system's subscription management (cancel, change, see the renewal
/// date). An in-app cancel is not possible with In-App Purchase. Answers
/// `{ supported }` once the sheet is dismissed.
#[tauri::command]
pub async fn storekit_manage_subscriptions<R: Runtime>(app: AppHandle<R>) -> Result<Value, String> {
    #[cfg(target_os = "ios")]
    {
        use tauri_plugin_storekit::StoreKitExt;
        tauri::async_runtime::spawn_blocking(move || app.storekit().manage_subscriptions())
            .await
            .map_err(|e| e.to_string())?
            .map_err(|e| e.to_string())?;
        return Ok(json!({ "supported": true }));
    }
    #[cfg(not(target_os = "ios"))]
    {
        let _ = app;
        Ok(unsupported())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn off_ios_every_command_says_it_is_not_supported() {
        assert_eq!(unsupported(), json!({ "supported": false }));
    }

    #[test]
    fn a_native_answer_gets_supported_true_and_keeps_its_fields() {
        #[derive(Serialize)]
        #[serde(rename_all = "camelCase")]
        struct Answer {
            product_id: String,
        }
        let value = supported(&Answer { product_id: "p".into() }).unwrap();
        assert_eq!(value, json!({ "productId": "p", "supported": true }));
    }

    #[test]
    fn an_answer_that_is_not_an_object_is_an_error() {
        assert!(supported(&vec![1, 2]).is_err());
    }

    #[test]
    fn the_account_token_must_be_a_uuid_or_absent() {
        assert_eq!(normalize_account_token(None), Ok(None));
        assert_eq!(normalize_account_token(Some("  ".into())), Ok(None));
        let u = "0f8fad5b-d9cb-469f-a165-70867728950e";
        assert_eq!(normalize_account_token(Some(u.into())), Ok(Some(u.into())));
        assert!(normalize_account_token(Some("not-a-uuid".into())).is_err());
        assert!(normalize_account_token(Some("0f8fad5bd9cb469fa16570867728950e".into())).is_err());
    }

    #[test]
    fn the_event_reaches_the_webview_as_kind() {
        let event = StoreKitEvent { kind: "entitlement_changed".into() };
        assert_eq!(serde_json::to_value(event).unwrap(), json!({ "kind": "entitlement_changed" }));
    }
}
