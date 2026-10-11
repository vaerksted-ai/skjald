//! Intelligence: the on-device model seam, writing the outcome, transcribing the rest.
//!
//! The built-in model runs llama.cpp in this process. Swift implements `LlmGenerator` (a port
//! of the sidecar's generate loop: `SkjaldLlamaGenerator`) and registers it with
//! `set_llm_generator`; the core calls it for the built-in provider. Cloud providers are plain
//! HTTP inside the core and need nothing from Swift.

use crate::{SkjaldCore, SkjaldError};
use skjald_core::llm::builtin::{BuiltinGenerator, InProcessBuiltin, InProcessGenerator};
use skjald_core::outcome::{NoHooks, OutcomeEnv, OutcomeHooks, RestTranscriber};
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
static HOOKS: RwLock<Option<Arc<dyn OutcomeHooks>>> = RwLock::new(None);
static REST: RwLock<Option<Arc<dyn RestTranscriber>>> = RwLock::new(None);

/// Rust-side registration for the work that follows a written outcome (tag-rule auto-send, the
/// "outcome ready" notification, the markdown export). Nothing is registered by default.
pub fn set_outcome_hooks(hooks: Option<Arc<dyn OutcomeHooks>>) {
    if let Ok(mut slot) = HOOKS.write() {
        *slot = hooks;
    }
}

/// Rust-side registration for "Transcribe the rest", which needs the speech engines (the
/// recording workstream's). Without one, `transcribe_rest` fails with a plain message.
pub fn set_rest_transcriber(transcriber: Option<Arc<dyn RestTranscriber>>) {
    if let Ok(mut slot) = REST.write() {
        *slot = transcriber;
    }
}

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

pub(crate) fn outcome_env(core: &SkjaldCore) -> OutcomeEnv {
    let hooks: Arc<dyn OutcomeHooks> = HOOKS
        .read()
        .ok()
        .and_then(|slot| slot.clone())
        .unwrap_or_else(|| Arc::new(NoHooks));
    OutcomeEnv {
        host: core.host.clone(),
        builtin: builtin_for(core).map(|b| Arc::new(b) as Arc<dyn BuiltinGenerator>),
        // After the host's hooks: "Delete audio after the outcome" (lifecycle).
        hooks: crate::lifecycle::with_retention(core, Some(hooks)),
    }
}

#[uniffi::export(async_runtime = "tokio")]
impl SkjaldCore {
    /// Registers (or, with `None`, removes) the Swift generator for the built-in model. Without
    /// one, asking or writing with the built-in provider fails with "On-device generation is not
    /// available in this build".
    pub fn set_llm_generator(&self, generator: Option<Arc<dyn LlmGenerator>>) {
        if let Ok(mut slot) = GENERATOR.write() {
            *slot = generator;
        }
    }

    /// Writes (or rewrites) the session's outcome with the model configured for outcomes. Returns
    /// once the write has started; it finishes in the background with an `outcome-written` event
    /// (`{"meetingId"}`) or `outcome-failed` (`{"meetingId","error"}`), and the session's summary
    /// status moves pending -> completed / failed meanwhile. `language` is the meeting's summary
    /// language (its override, else the detected transcript language) as a BCP-47 code; `None`
    /// lets the model follow the transcript. Fails at once when there is no transcript or no model.
    pub async fn write_outcome(&self, meeting_id: String, language: Option<String>) -> Result<(), SkjaldError> {
        skjald_core::outcome::write_outcome(outcome_env(self), self.pool.clone(), meeting_id, language)
            .await
            .map(|_| ())
            .map_err(|message| SkjaldError::Failed { message })
    }

    /// "Transcribe the rest": appends only the audio the transcript is missing. Progress and the
    /// end are `retranscription-progress`, `retranscription-complete` and `retranscription-error`
    /// events. Needs the speech engines, so it fails with a plain message until the host has
    /// registered them (`set_rest_transcriber`).
    pub async fn transcribe_rest(&self, meeting_id: String) -> Result<(), SkjaldError> {
        // Skjald Cloud (chosen and connected): the job runs again from the start of the recording
        // (the service has no partial resume); lines the transcript already has are not duplicated.
        if skjald_core::cloud::run::processor_for_meeting(&self.pool, &meeting_id).await.is_some() {
            let coverage = skjald_core::partial::load_coverage(&self.pool, &meeting_id)
                .await
                .map_err(|message| SkjaldError::Failed { message })?;
            if coverage.folder.is_some() && coverage.partial {
                let env = skjald_core::cloud::jobs::JobEnv::new(outcome_env(self));
                return skjald_core::cloud::jobs::start_job(&env, &self.pool, &meeting_id, None, None)
                    .await
                    .map(|_| ())
                    .map_err(|message| SkjaldError::Failed { message });
            }
        }
        let transcriber = REST.read().ok().and_then(|slot| slot.clone());
        let Some(transcriber) = transcriber else {
            let message = "Transcribing the rest isn't available in this build".to_string();
            skjald_core::host::Host::emit(
                self.host.as_ref(),
                skjald_core::outcome::RETRANSCRIPTION_ERROR,
                serde_json::json!({ "meeting_id": meeting_id, "meetingId": meeting_id, "error": message }),
            );
            return Err(SkjaldError::Failed { message });
        };
        transcriber
            .transcribe_rest(&self.pool, self.host.as_ref(), &meeting_id)
            .await
            .map_err(|message| SkjaldError::Failed { message })
    }
}
