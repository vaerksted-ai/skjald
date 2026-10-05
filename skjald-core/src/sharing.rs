//! Share / export: send an outcome to a destination, PDF / Word / Markdown / mail export.
//!
//! Owned by the "sharing" feature. Moved out of the Tauri crate (`webhooks/*`, `export.rs`,
//! `meeting_markdown.rs`); the Tauri commands are thin wrappers over this.

pub mod delivery_worker;
pub mod destinations;
pub mod export;
pub mod markdown;
pub mod outcome;
pub mod read;
pub mod signing;

#[cfg(test)]
mod test_receiver;
