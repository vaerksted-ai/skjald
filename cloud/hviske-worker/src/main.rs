//! The hviske Danish speech model as a small worker process for Skjald Cloud's Node service.
//!
//! LICENCE: design partners only. The weights are CC BY-NC 4.0; syv.ai cleared them for named design partners, NOT for
//! general subscribers. The Node service only sends this worker the chunks of allow-listed partner accounts. Nothing starts this worker unless the service runs with
//! `HVISKE_CLOUD_ENABLED=1` (default off everywhere). The weights are never in the repository or the image: they are read
//! from the folder named by `HVISKE_WEIGHTS_DIR`, mounted by the operator.
//!
//! One implementation: this is `skjald_core::engines::hviske::HviskeModel`, the model the apps run on-device, behind a
//! line protocol, so the Node service does not carry a second port of the log-mel frontend and the decoder loop.
//!
//! Protocol (one JSON object per line):
//!   stdout, once loaded:  {"ready":true,"model":"..."}
//!   stdin:                {"id":1,"path":"/data/<job>/chunks/c0.mp3"}      a chunk of at most ~30 s
//!   stdout:               {"id":1,"text":"...","audioSeconds":28.0,"ms":812}   or   {"id":1,"error":"..."}
//! Requests are answered in order, one at a time (one ONNX session; the Node side runs several workers for parallelism).
//! The transcribed text is never logged. stderr carries only timing and error messages. EOF on stdin ends the process.

use anyhow::{Context, Result};
use serde::Deserialize;
use serde_json::json;
use skjald_core::engines::audio16k::{decode_16k_mono, TARGET_RATE};
use skjald_core::engines::hviske::HviskeModel;
use std::io::{BufRead, Write};
use std::path::{Path, PathBuf};
use std::time::Instant;

#[derive(Deserialize)]
struct Request {
    id: u64,
    path: PathBuf,
}

fn transcribe(model: &mut HviskeModel, path: &Path) -> Result<(String, f64)> {
    let samples = decode_16k_mono(path).with_context(|| "decoding the chunk")?;
    let seconds = samples.len() as f64 / TARGET_RATE as f64;
    // The model only speaks Danish; "da" is what it is asked for.
    let text = model.transcribe(&samples, "da")?;
    Ok((text.trim().to_string(), seconds))
}

fn main() -> Result<()> {
    let dir = std::env::var("HVISKE_WEIGHTS_DIR").context("HVISKE_WEIGHTS_DIR is not set")?;
    let started = Instant::now();
    let mut model = HviskeModel::load(Path::new(&dir)).with_context(|| format!("loading the model from {dir}"))?;
    eprintln!("hviske-worker: loaded in {:.1}s", started.elapsed().as_secs_f32());

    let mut out = std::io::stdout().lock();
    writeln!(out, "{}", json!({ "ready": true, "model": "hviske-v5-tiny" }))?;
    out.flush()?;

    for line in std::io::stdin().lock().lines() {
        let line = line?;
        if line.trim().is_empty() {
            continue;
        }
        let req: Request = match serde_json::from_str(&line) {
            Ok(r) => r,
            Err(e) => {
                writeln!(out, "{}", json!({ "id": 0, "error": format!("bad request: {e}") }))?;
                out.flush()?;
                continue;
            }
        };
        let t0 = Instant::now();
        // A panic in the model must not take the process down silently: it becomes this request's error, and the Node side
        // restarts the worker if it exits.
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| transcribe(&mut model, &req.path)));
        let ms = t0.elapsed().as_millis() as u64;
        let reply = match result {
            Ok(Ok((text, seconds))) => json!({ "id": req.id, "text": text, "audioSeconds": seconds, "ms": ms }),
            Ok(Err(e)) => json!({ "id": req.id, "error": format!("{e:#}") }),
            Err(_) => json!({ "id": req.id, "error": "the model panicked" }),
        };
        writeln!(out, "{reply}")?;
        out.flush()?;
    }
    Ok(())
}
