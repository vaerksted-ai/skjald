//! In-house, iOS-only Tauri plugin: StoreKit 2 for the Skjald Cloud subscription.
//! Compiled in only as an iOS-target dependency of the app crate, like
//! `tauri-plugin-recording-session`.
//!
//! Commands are called from the app's Rust code (`run_mobile_plugin`), never
//! from the webview, so there is no capability entry to maintain. Each one
//! blocks the calling thread until StoreKit answers (a purchase waits for the
//! person at the payment sheet), so the app calls them off the main thread.
//! - `products`: the store's localized name and price for product ids.
//! - `purchase`: buys one product, optionally bound to an account with `appAccountToken`. Only a
//!   StoreKit-verified transaction counts.
//! - `restore`: `AppStore.sync()`, then the entitlements.
//! - `entitlements`: the verified, currently active subscriptions.
//! - `manage_subscriptions`: the system's subscription management sheet.
//! - `next_event`: blocks until entitlements may have changed (`Transaction.updates`:
//!   a purchase finished outside the app, a renewal, a refund, family sharing).
//!   The app polls it from a dedicated thread and re-emits each event.
//!
//! Verification is StoreKit 2's on-device JWS check only; there is no server.

use serde::{Deserialize, Serialize};
use tauri::{
    plugin::{mobile::PluginInvokeError, Builder, PluginHandle, TauriPlugin},
    Manager, Runtime,
};

tauri::ios_plugin_binding!(init_plugin_storekit);

pub struct StoreKit<R: Runtime>(PluginHandle<R>);

/// One product as the store describes it. `display_price` is the store's own
/// localized string ("49,00 kr.") and is what the UI must show; `price` is the
/// decimal amount ("39") for logic only.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Product {
    pub id: String,
    pub display_name: String,
    pub display_price: String,
    pub price: String,
    pub currency_code: String,
    /// `day` | `week` | `month` | `year`; absent for a product that is not a subscription.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub period_unit: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub period_value: Option<u32>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Products {
    pub products: Vec<Product>,
}

/// `state`: `success` (a verified transaction, already finished) | `pending`
/// (Ask to Buy or similar; the outcome arrives later as an `entitlement_changed`
/// event) | `cancelled` | `unverified` (StoreKit could not verify the transaction;
/// not entitled).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct PurchaseOutcome {
    pub state: String,
    pub product_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub transaction_id: Option<String>,
    /// ISO 8601, UTC.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expires_at: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Entitlement {
    pub product_id: String,
    /// ISO 8601, UTC; absent for a purchase that does not expire.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expires_at: Option<String>,
    pub will_renew: bool,
    pub is_in_trial: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Entitlements {
    pub active: Vec<Entitlement>,
}

/// A native event. `kind` is `entitlement_changed`: re-read `entitlements`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StoreEvent {
    pub kind: String,
}

#[derive(Serialize)]
struct ProductsArgs {
    ids: Vec<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct PurchaseArgs {
    id: String,
    /// The signed-in account's UUID; StoreKit puts it in the signed transaction so Apple's
    /// notifications can be tied to the account. The plugin rejects a string that is not a UUID.
    #[serde(skip_serializing_if = "Option::is_none")]
    app_account_token: Option<String>,
}

#[derive(Deserialize)]
struct Empty {}

impl<R: Runtime> StoreKit<R> {
    /// Blocks the calling thread until the next native event.
    pub fn next_event(&self) -> Result<StoreEvent, PluginInvokeError> {
        self.0.run_mobile_plugin::<StoreEvent>("nextEvent", ())
    }

    pub fn products(&self, ids: Vec<String>) -> Result<Products, PluginInvokeError> {
        self.0.run_mobile_plugin::<Products>("products", ProductsArgs { ids })
    }

    /// Buys `id`. With `app_account_token` (a UUID string) the purchase is bound to that account
    /// (`Product.PurchaseOption.appAccountToken`).
    pub fn purchase(&self, id: String, app_account_token: Option<String>) -> Result<PurchaseOutcome, PluginInvokeError> {
        self.0.run_mobile_plugin::<PurchaseOutcome>("purchase", PurchaseArgs { id, app_account_token })
    }

    pub fn restore(&self) -> Result<Entitlements, PluginInvokeError> {
        self.0.run_mobile_plugin::<Entitlements>("restore", ())
    }

    pub fn entitlements(&self) -> Result<Entitlements, PluginInvokeError> {
        self.0.run_mobile_plugin::<Entitlements>("entitlements", ())
    }

    pub fn manage_subscriptions(&self) -> Result<(), PluginInvokeError> {
        self.0.run_mobile_plugin::<Empty>("manageSubscriptions", ()).map(|_| ())
    }
}

pub trait StoreKitExt<R: Runtime> {
    fn storekit(&self) -> &StoreKit<R>;
}

impl<R: Runtime, T: Manager<R>> StoreKitExt<R> for T {
    fn storekit(&self) -> &StoreKit<R> {
        self.state::<StoreKit<R>>().inner()
    }
}

pub fn init<R: Runtime>() -> TauriPlugin<R> {
    Builder::new("storekit")
        .setup(|app, api| {
            let handle = api.register_ios_plugin(init_plugin_storekit)?;
            app.manage(StoreKit(handle));
            Ok(())
        })
        .build()
}
