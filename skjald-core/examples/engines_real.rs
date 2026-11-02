//! Runs the ONNX engines for real, on this machine, against models that are already downloaded.
//!
//!   scripts/test-engines-real.sh <audio file> [app data dir with models/]
//!
//! (which is `cargo run -p skjald-core --example engines_real --features parakeet,diarization`.)
//! One ONNX Runtime must serve both engines: `ort` (Parakeet) and sherpa-onnx (diarization) each
//! ship one, and on the Mac they must be the SAME library or the second one to load aborts with
//! "The requested API version [27] is not available". The script points `ORT_LIB_LOCATION` at
//! sherpa's bundled copy (the newer one; ONNX Runtime's C API is backward compatible), exactly
//! what the iOS staging does.
//!
//! * Parakeet: loads the model, transcribes the file through the importer's `ImportEngine`
//!   (decode, segment, transcribe), prints the lines and the timings.
//! * Diarization: imports the file as a session (database and meeting folder in a temp dir; the
//!   app data dir is only READ for models), waits for the background diarization the importer
//!   starts, and prints who spoke when.
//! * Voice prints: names one voice, enrols it, imports the file again and checks the name comes
//!   back by itself.
//!
//! Not part of the app; it exists so the engines can be tried without a phone.

use skjald_core::database::open_database;
use skjald_core::host::Host;
use skjald_core::importing::{self, ImportContext, ImportEngine, ImportRequest, TranscribeRequest};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Instant;

struct ExampleHost {
    data_dir: PathBuf,
}

impl Host for ExampleHost {
    fn emit(&self, event: &str, payload: serde_json::Value) {
        if event.starts_with("diarization-") || event == "import-complete" || event == "import-error" {
            println!("  event {event}: {payload}");
        }
    }
    fn app_data_dir(&self) -> PathBuf {
        self.data_dir.clone()
    }
}

async fn speakers_report(pool: &sqlx::SqlitePool, meeting_id: &str) {
    let rows: Vec<(f64, f64, String, Option<String>)> = sqlx::query_as(
        "SELECT t.audio_start_time, t.audio_end_time, t.transcript, s.display_name
           FROM transcripts t LEFT JOIN speakers s ON s.id = t.speaker_id
          WHERE t.meeting_id = ? ORDER BY t.audio_start_time",
    )
    .bind(meeting_id)
    .fetch_all(pool)
    .await
    .unwrap();
    for (start, end, text, name) in &rows {
        let shown: String = text.chars().take(70).collect();
        println!("  {:>6.1}s-{:>6.1}s  {:<10} {}", start, end, name.clone().unwrap_or("-".into()), shown);
    }
}

async fn wait_for_diarization(pool: &sqlx::SqlitePool, meeting_id: &str) -> (String, f64) {
    let started = Instant::now();
    loop {
        let status: String = sqlx::query_scalar("SELECT diarization_status FROM meetings WHERE id = ?").bind(meeting_id).fetch_one(pool).await.unwrap();
        // The job starts in the background after the import returns: 'pending' first.
        if status != "pending" && status != "running" {
            return (status, started.elapsed().as_secs_f64());
        }
        if started.elapsed().as_secs() > 1500 {
            return (format!("timeout ({status})"), started.elapsed().as_secs_f64());
        }
        tokio::time::sleep(std::time::Duration::from_millis(250)).await;
    }
}

#[tokio::main]
async fn main() {
    let mut args = std::env::args().skip(1);
    let audio = PathBuf::from(args.next().expect("audio file"));
    let data_dir = PathBuf::from(args.next().expect("app data dir (with models/)"));
    let models_dir = data_dir.join("models");
    let host: Arc<dyn Host> = Arc::new(ExampleHost { data_dir: data_dir.clone() });

    // ---- Parakeet ----------------------------------------------------------------------------
    println!("== Parakeet");
    let t = Instant::now();
    let engine = skjald_core::engines::parakeet::ParakeetEngine::load(&models_dir, "parakeet-tdt-0.6b-v3-int8").expect("load Parakeet");
    println!("  model load: {:.2}s", t.elapsed().as_secs_f64());

    let t = Instant::now();
    let samples = skjald_core::engines::audio16k::decode_16k_mono(&audio).expect("decode");
    let audio_seconds = samples.len() as f64 / 16000.0;
    println!("  decode + resample to 16 kHz: {:.2}s for {:.1}s of audio", t.elapsed().as_secs_f64(), audio_seconds);

    let t = Instant::now();
    let progress = |_: &str, _: u32, _: &str| true;
    let out = ImportEngine::transcribe(engine.as_ref(), &audio, &TranscribeRequest::default(), &progress).expect("transcribe");
    let took = t.elapsed().as_secs_f64();
    println!("  transcribe (decode, segment, Parakeet): {:.2}s ({:.1}x real time), {} lines", took, audio_seconds / took, out.lines.len());
    for l in &out.lines {
        println!("  {:>6.1}s-{:>6.1}s  conf={:<5} {}", l.start_ms / 1000.0, l.end_ms / 1000.0, l.confidence.map_or("-".to_string(), |c| format!("{c:.2}")), l.text);
    }

    // ---- Import + diarization ----------------------------------------------------------------
    println!("== Import and who-spoke");
    let tmp = tempfile::tempdir().unwrap();
    let pool = open_database(&tmp.path().join("meeting_minutes.sqlite")).await.expect("open database");
    importing::set_engine(Some(engine.clone()));
    let ctx = ImportContext {
        host: host.clone(),
        pool: pool.clone(),
        recordings_dir: tmp.path().join("recordings"),
        engine: importing::engine(),
    };

    let import = |title: &str| ImportRequest { source_path: audio.to_string_lossy().into_owned(), title: title.to_string(), ..Default::default() };

    let t = Instant::now();
    let first = importing::start_import(&ctx, import("First meeting"), None).await.expect("import");
    println!("  import (copy, decode, Parakeet, save): {:.2}s, {} lines", t.elapsed().as_secs_f64(), first.segments_count);
    let (status, waited) = wait_for_diarization(&pool, &first.meeting_id).await;
    println!("  diarization_status = {status} (diarization took {waited:.2}s after the import returned)");
    speakers_report(&pool, &first.meeting_id).await;
    let speakers: Vec<(String, String)> = sqlx::query_as(
        "SELECT DISTINCT s.id, s.display_name FROM speakers s JOIN transcripts t ON t.speaker_id = s.id WHERE t.meeting_id = ? ORDER BY s.display_name",
    )
    .bind(&first.meeting_id)
    .fetch_all(&pool)
    .await
    .unwrap();
    println!("  distinct speakers: {}", speakers.len());

    // ---- Voice prints ------------------------------------------------------------------------
    println!("== Voice prints");
    if speakers.len() >= 2 {
        for (i, (id, _)) in speakers.iter().enumerate() {
            let name = if i == 0 { "Mette" } else { "Jonas" };
            sqlx::query("UPDATE speakers SET display_name = ? WHERE id = ?").bind(name).bind(id).execute(&pool).await.unwrap();
            let t = Instant::now();
            skjald_core::engines::voiceprint::enroll_speaker(host.as_ref(), &pool, &first.meeting_id, id).await.expect("enrol");
            println!("  named {id} '{name}' and enrolled the voice in {:.2}s", t.elapsed().as_secs_f64());
        }
        let (prints,): (i64,) = sqlx::query_as("SELECT COUNT(*) FROM speakers WHERE voiceprint IS NOT NULL").fetch_one(&pool).await.unwrap();
        println!("  speakers with a voice print: {prints}");

        let second = importing::start_import(&ctx, import("Second meeting"), None).await.expect("second import");
        let (status, waited) = wait_for_diarization(&pool, &second.meeting_id).await;
        println!("  second meeting: diarization_status = {status} ({waited:.2}s)");
        speakers_report(&pool, &second.meeting_id).await;
    } else {
        println!("  (skipped: fewer than two voices were found)");
    }
    let _ = Path::new("");
}
