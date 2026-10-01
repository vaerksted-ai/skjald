//! Intelligence: the on-device model seam, writing the outcome, transcribing the rest.
//!
//! The built-in model runs llama.cpp in this process. Swift implements `LlmGenerator` (a port
//! of the sidecar's generate loop: `SkjaldLlamaGenerator`) and registers it with
//! `set_llm_generator`; the core calls it for the built-in provider. Cloud providers are plain
//! HTTP inside the core and need nothing from Swift.

use crate::{SkjaldCore, SkjaldError};
use skjald_core::llm::builtin::{BuiltinGenerator, InProcessBuiltin, InProcessGenerator};
use std::sync::{Arc, RwLock};

/// Implemented in Swift. Both calls arrive on a Rust blocking thread.
#[uniffi::export(with_foreign)]
pub trait LlmGenerator: Send + Sync {
    /// The llama-helper `generate` request (JSON) and a request id in; the sidecar's JSON
    /// response out (`{"type":"response","text":...,"error":null}`). Blocks until done.
    fn generate(&self, request_json: String, request_id: String) -> Result<String, SkjaldError>;
    /// Stops the `generate` with that id at its next token, or before it starts. Safe to call
    /// for an id that has not started yet, or has finished.
    fn cancel(&self, request_id: String);
}

static GENERATOR: RwLock<Option<Arc<dyn LlmGenerator>>> = RwLock::new(None);

struct Foreign(Arc<dyn LlmGenerator>);

impl InProcessGenerator for Foreign {
    fn generate(&self, request_json: String, request_id: String) -> Result<String, String> {
        self.0.generate(request_json, request_id).map_err(|e| e.to_string())
    }

    fn cancel(&self, request_id: String) {
        self.0.cancel(request_id);
    }
}

/// The built-in model for this process, when Swift registered a generator.
pub(crate) fn builtin_for(core: &SkjaldCore) -> Option<InProcessBuiltin> {
    let generator = GENERATOR.read().ok()?.clone()?;
    Some(InProcessBuiltin {
        generator: Arc::new(Foreign(generator)),
        app_data_dir: skjald_core::host::Host::app_data_dir(core.host.as_ref()),
    })
}

pub(crate) fn as_builtin(b: &Option<InProcessBuiltin>) -> Option<&dyn BuiltinGenerator> {
    b.as_ref().map(|b| b as &dyn BuiltinGenerator)
}

#[uniffi::export]
impl SkjaldCore {
    /// Registers (or, with `None`, removes) the Swift generator for the built-in model. Without
    /// one, asking or writing with the built-in provider fails with "On-device generation is not
    /// available in this build".
    pub fn set_llm_generator(&self, generator: Option<Arc<dyn LlmGenerator>>) {
        if let Ok(mut slot) = GENERATOR.write() {
            *slot = generator;
        }
    }
}
