//! The LLM layer, independent of any host: provider clients (Claude, OpenAI, Groq, OpenRouter,
//! Ollama, custom OpenAI-compatible) over HTTP, the built-in model seam, and the configured
//! model lookup. Used by Ask (`crate::ask`) and the outcome writer (`crate::outcome`).

pub mod builtin;
pub mod builtin_models;
pub mod client;
pub mod config;
pub mod language_detection;
pub mod metadata;
pub mod ollama_metadata;
pub mod processor;
pub mod templates;
pub mod text;
pub mod traceable;

pub use builtin::{BuiltinGenerator, InProcessBuiltin, InProcessGenerator};
pub use client::{generate_summary, LLMProvider, LlmCompletion};
