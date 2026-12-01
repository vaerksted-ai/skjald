//! Skjald Cloud: the Tauri-free client.
//!
//! Everything a host needs to talk to the service lives here: the contract types and the
//! "Process on" resolution (`processing`), the HTTP client (`client`), the account (`account`),
//! the outcome rewrite (`outcomes`), storing what comes back (`run`) and the job bookkeeping and
//! runner (`jobs`). The Tauri app and the SwiftUI app wrap these.
//!
//! What only a host can do is injected through `seams`: the background upload transport (the
//! iPhone's URLSession) and the APNs token. The Apple sign-in credential and the StoreKit signed
//! transaction are simply arguments to `account::sign_in_apple` / `account::register_entitlement`.

pub mod account;
pub mod client;
pub mod google_sign_in;
pub mod jobs;
pub mod outcomes;
pub mod processing;
pub mod run;
pub mod speakers;
pub mod store;
pub mod upload;
pub mod waiting;
pub mod seams;
