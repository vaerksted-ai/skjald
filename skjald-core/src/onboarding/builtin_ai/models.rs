//! The built-in model catalog lives in `crate::llm::builtin_models` (the LLM layer needs it too);
//! re-exported so `onboarding::builtin_ai::models::...` keeps working.
pub use crate::llm::builtin_models::*;
