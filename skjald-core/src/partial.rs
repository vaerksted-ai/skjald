//! How much of a recording is transcribed, and why not all of it.

use crate::audio_files::find_audio_file;
use serde::Serialize;
use sqlx::SqlitePool;
use std::path::{Path, PathBuf};

/// A transcript that ends more than this long before the audio does is partial.
pub const PARTIAL_GAP_SECONDS: f64 = 10.0;

/// "Transcribe the rest" starts this far before the end of the transcript, so
/// a word cut by the earlier stop is heard whole.
pub const OVERLAP_SECONDS: f64 = 2.0;

/// Shown when the transcript is clearly shorter than the audio but nothing
/// recorded why.
pub const GENERIC_FAILURE_REASON: &str = "The transcription stopped before the end of the recording.";

/// True when the transcript stops clearly short of the audio. Unknown audio
/// length is never partial; no transcript at all counts as covering 0 s.
pub fn is_partial(audio_duration: Option<f64>, transcribed_until: Option<f64>) -> bool {
    match audio_duration {
        Some(audio) if audio.is_finite() => {
            let covered = transcribed_until.filter(|t| t.is_finite()).unwrap_or(0.0);
            audio - covered > PARTIAL_GAP_SECONDS
        }
        _ => false,
    }
}

/// Where transcription resumes: the end of the transcript minus the overlap.
pub fn resume_from_seconds(transcribed_until: Option<f64>) -> f64 {
    (transcribed_until.unwrap_or(0.0) - OVERLAP_SECONDS).max(0.0)
}

/// How far the transcriber has got: the last line's end, or the point a
/// "Transcribe the rest" run reached when the remainder held no speech.
pub fn covered_seconds(last_line_end: Option<f64>, covered_until: Option<f64>) -> Option<f64> {
    match (last_line_end, covered_until) {
        (Some(a), Some(b)) => Some(a.max(b)),
        (a, b) => a.or(b),
    }
}

/// A stretch of speech-free transcript this long inside a meeting whose transcriber reported an error is taken to be
/// audio that was never read, not silence.
pub const INNER_GAP_SECONDS: f64 = 20.0;

/// The stretches of the recording no line covers: between lines (longer than `INNER_GAP_SECONDS`) and the tail
/// (longer than `PARTIAL_GAP_SECONDS`). `lines` are (start, end) in seconds.
pub fn uncovered_ranges(lines: &[(f64, f64)], audio_duration: f64) -> Vec<(f64, f64)> {
    let mut sorted: Vec<(f64, f64)> = lines.iter().copied().filter(|(s, e)| s.is_finite() && e.is_finite()).collect();
    sorted.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut out = Vec::new();
    let mut cursor = 0.0_f64;
    for (start, end) in sorted {
        if start - cursor > INNER_GAP_SECONDS {
            out.push((cursor, start));
        }
        cursor = cursor.max(end);
    }
    if audio_duration - cursor > PARTIAL_GAP_SECONDS {
        out.push((cursor, audio_duration));
    }
    out
}

/// The uncovered stretches of a meeting, but only when its transcriber recorded a failure (and it is not the
/// "wait for the app" deferral): without one, a long gap is silence and only the tail is the rest.
pub async fn failure_gaps(pool: &SqlitePool, meeting_id: &str, audio_duration: f64) -> Vec<(f64, f64)> {
    let stored: Option<String> = sqlx::query_scalar("SELECT transcription_error FROM meetings WHERE id = ?")
        .bind(meeting_id)
        .fetch_optional(pool)
        .await
        .ok()
        .flatten();
    let reason = stored.as_deref().map(str::trim).filter(|r| !r.is_empty());
    if reason.is_none() || is_deferred(reason) {
        return Vec::new();
    }
    let lines: Vec<(f64, f64)> = sqlx::query_as(
        "SELECT audio_start_time, audio_end_time FROM transcripts
         WHERE meeting_id = ? AND audio_start_time IS NOT NULL AND audio_end_time IS NOT NULL",
    )
    .bind(meeting_id)
    .fetch_all(pool)
    .await
    .unwrap_or_default();
    uncovered_ranges(&lines, audio_duration)
}

/// The reason to show: only for a partial transcript, the stored one, else the
/// generic sentence.
pub fn failure_reason(stored: Option<&str>, partial: bool) -> Option<String> {
    if !partial {
        return None;
    }
    match stored.map(str::trim).filter(|s| !s.is_empty()) {
        Some(reason) => Some(reason.to_string()),
        None => Some(GENERIC_FAILURE_REASON.to_string()),
    }
}

/// Stored when a Stop came while the app was in the background (iOS refuses GPU work then): the audio
/// is kept and transcribing waits for the app to be opened. Not a failure; the Processing screen
/// recognises it (`is_deferred`) and transcribes the rest by itself.
pub const DEFERRED_REASON: &str =
    "The recording ended while the app was in the background, so transcribing waits until the app is open.";

pub fn is_deferred(reason: Option<&str>) -> bool {
    reason.map(str::trim) == Some(DEFERRED_REASON)
}

/// Stored when the transcriber stopped answering while a recording ended, so the rest was skipped to
/// save the session.
pub fn drain_stalled_reason() -> String {
    "The transcriber stopped responding when the recording ended, so the rest was skipped to save the session."
        .to_string()
}

/// True for a reason that is not a fault in the transcriber: work put off, a take recovered
/// without its live lines, or audio that simply was not reached before the app was stopped.
/// The Processing screen transcribes the rest of these by itself instead of reporting a
/// failure. An engine error is deliberately not included, so a broken engine is not retried
/// silently forever.
pub fn is_resumable(reason: Option<&str>) -> bool {
    let reason = reason.map(str::trim).filter(|r| !r.is_empty());
    match reason {
        None => true,
        Some(r) => {
            r == DEFERRED_REASON
                || r == GENERIC_FAILURE_REASON
                || r == drain_stalled_reason()
                || r.ends_with("were still waiting to be transcribed when the recording ended.")
                || r.starts_with("Some of the audio was still waiting")
        }
    }
}

/// Length of an audio file from its container header (no decoding), for
/// formats symphonia reads.
pub fn probe_audio_duration(path: &Path) -> Option<f64> {
    use symphonia::core::codecs::CODEC_TYPE_NULL;
    use symphonia::core::formats::FormatOptions;
    use symphonia::core::io::MediaSourceStream;
    use symphonia::core::meta::MetadataOptions;
    use symphonia::core::probe::Hint;

    let ext = path.extension()?.to_str()?.to_lowercase();
    if matches!(ext.as_str(), "mkv" | "webm" | "wma") {
        return None;
    }
    let file = std::fs::File::open(path).ok()?;
    let mss = MediaSourceStream::new(Box::new(file), Default::default());
    let mut hint = Hint::new();
    hint.with_extension(&ext);
    let probed = symphonia::default::get_probe()
        .format(&hint, mss, &FormatOptions::default(), &MetadataOptions::default())
        .ok()?;
    let track = probed
        .format
        .tracks()
        .iter()
        .find(|t| t.codec_params.codec != CODEC_TYPE_NULL)?;
    let frames = track.codec_params.n_frames?;
    let rate = track.codec_params.sample_rate?;
    (rate > 0).then(|| frames as f64 / rate as f64)
}

/// `duration_seconds` from the recording folder's metadata.json.
fn metadata_duration(folder: &Path) -> Option<f64> {
    let raw = std::fs::read_to_string(folder.join("metadata.json")).ok()?;
    let value: serde_json::Value = serde_json::from_str(&raw).ok()?;
    value.get("duration_seconds")?.as_f64().filter(|d| *d > 0.0)
}

/// Seconds of the saved audio file in `folder`; None if there is no audio or
/// its length cannot be told.
pub fn audio_duration_for_folder(folder: &Path) -> Option<f64> {
    let audio = find_audio_file(folder).ok()?;
    probe_audio_duration(&audio)
        .filter(|d| *d > 0.0)
        .or_else(|| metadata_duration(folder))
}

/// What the Processing screen and "Transcribe the rest" need to know.
#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Coverage {
    pub transcribed_until: Option<f64>,
    pub audio_duration: Option<f64>,
    pub failure_reason: Option<String>,
    pub partial: bool,
    #[serde(skip)]
    pub folder: Option<PathBuf>,
}

pub fn build_coverage(
    folder: Option<PathBuf>,
    audio_duration: Option<f64>,
    last_line_end: Option<f64>,
    covered_until: Option<f64>,
    stored_error: Option<&str>,
) -> Coverage {
    let transcribed_until = covered_seconds(last_line_end, covered_until);
    let partial = is_partial(audio_duration, transcribed_until);
    Coverage {
        transcribed_until,
        audio_duration,
        failure_reason: failure_reason(stored_error, partial),
        partial,
        folder,
    }
}

pub async fn load_coverage(pool: &SqlitePool, meeting_id: &str) -> Result<Coverage, String> {
    let row: Option<(Option<String>, Option<String>, Option<f64>, Option<f64>)> = sqlx::query_as(
        "SELECT m.folder_path, m.transcription_error, m.transcription_covered_until,
                (SELECT MAX(t.audio_end_time) FROM transcripts t WHERE t.meeting_id = m.id)
         FROM meetings m WHERE m.id = ?",
    )
    .bind(meeting_id)
    .fetch_optional(pool)
    .await
    .map_err(|e| format!("Failed to load the transcript coverage: {}", e))?;
    let (folder_path, stored_error, covered_until, last_line_end) =
        row.ok_or_else(|| "Session not found".to_string())?;

    let folder = folder_path.filter(|p| !p.trim().is_empty()).map(PathBuf::from);
    let audio_duration = match folder.clone() {
        Some(folder) => tokio::task::spawn_blocking(move || audio_duration_for_folder(&folder))
            .await
            .unwrap_or(None),
        None => None,
    };
    let mut coverage = build_coverage(folder, audio_duration, last_line_end, covered_until, stored_error.as_deref());
    // A hole in the middle (the transcriber failed and later recovered) is as partial as a missing tail.
    // Only a meeting with a stored failure can have one, so the extra queries are skipped for the usual clean one.
    if !coverage.partial && stored_error.as_deref().is_some_and(|r| !r.trim().is_empty()) {
        if let Some(audio) = audio_duration {
            if !failure_gaps(pool, meeting_id, audio).await.is_empty() {
                coverage.partial = true;
                coverage.failure_reason = failure_reason(stored_error.as_deref(), true);
            }
        }
    }
    Ok(coverage)
}

/// A transcript line as (text, start ms, end ms).
pub type Line = (String, f64, f64);

/// Lines whose end is within this of the covered edge may repeat what the
/// earlier run already wrote.
const TAIL_WINDOW_MS: f64 = 2.5 * 1000.0;
/// A line ending this close after the covered edge adds nothing new.
const EDGE_TOLERANCE_MS: f64 = 500.0;

fn normalise(text: &str) -> String {
    text.chars()
        .filter(|c| c.is_alphanumeric() || c.is_whitespace())
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}

/// Filters freshly transcribed lines (absolute ms in the recording) down to
/// what may be appended after `covered_until_ms`:
///
/// * a line that ends at (or 0.5 s past) the covered edge is a repeat: dropped;
/// * a line mostly inside the covered stretch is a repeat: dropped;
/// * a line with the same words as one of the existing tail lines is a repeat:
///   dropped;
/// * a line straddling the edge (up to half of it covered) is kept but its
///   start is moved to the edge, so lines never overlap in time.
///
/// `existing_tail` are the stored lines ending near the edge, in ms.
pub fn dedupe_appended(existing_tail: &[Line], new_lines: Vec<Line>, covered_until_ms: f64) -> Vec<Line> {
    let tail_texts: Vec<String> = existing_tail
        .iter()
        .filter(|(_, _, end)| *end > covered_until_ms - TAIL_WINDOW_MS)
        .map(|(text, _, _)| normalise(text))
        .collect();

    let mut kept: Vec<Line> = Vec::new();
    for (text, start, end) in new_lines {
        let words = normalise(&text);
        if words.is_empty() || end <= covered_until_ms + EDGE_TOLERANCE_MS {
            continue;
        }
        let length = (end - start).max(1.0);
        let covered = (covered_until_ms.min(end) - start).max(0.0);
        if covered / length > 0.5 {
            continue;
        }
        if tail_texts.iter().any(|t| *t == words) {
            continue;
        }
        let start = start.max(covered_until_ms);
        // Lines from one run are ordered; still never start before the previous one ends.
        let start = kept.last().map(|(_, _, prev_end)| start.max(*prev_end)).unwrap_or(start);
        if end <= start {
            continue;
        }
        kept.push((text, start, end));
    }
    kept
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::test_pool;

    #[test]
    fn uncovered_ranges_find_the_hole_between_lines_and_the_tail() {
        let lines = [(0.3, 13.0), (2824.0, 2843.0)];
        assert_eq!(uncovered_ranges(&lines, 3400.0), vec![(13.0, 2824.0), (2843.0, 3400.0)]);
        assert_eq!(uncovered_ranges(&[(0.0, 50.0), (60.0, 100.0)], 105.0), Vec::<(f64, f64)>::new(), "pauses are not holes");
        assert_eq!(uncovered_ranges(&[], 300.0), vec![(0.0, 300.0)]);
    }

    #[test]
    fn partial_needs_a_gap_over_ten_seconds() {
        assert!(is_partial(Some(52.0 * 60.0), Some(31.0 * 60.0 + 4.0)));
        assert!(!is_partial(Some(100.0), Some(90.0)), "exactly 10 s is not partial");
        assert!(is_partial(Some(100.0), Some(89.9)));
        assert!(!is_partial(Some(100.0), Some(100.0)));
        assert!(!is_partial(Some(100.0), Some(120.0)), "transcript past the audio");
    }

    #[test]
    fn partial_without_audio_is_false_and_without_transcript_counts_zero() {
        assert!(!is_partial(None, Some(10.0)));
        assert!(!is_partial(None, None));
        assert!(is_partial(Some(300.0), None));
        assert!(!is_partial(Some(5.0), None));
        assert!(!is_partial(Some(f64::NAN), Some(1.0)));
    }

    #[test]
    fn resume_starts_two_seconds_early_but_never_before_zero() {
        assert_eq!(resume_from_seconds(Some(1864.0)), 1862.0);
        assert_eq!(resume_from_seconds(Some(1.0)), 0.0);
        assert_eq!(resume_from_seconds(None), 0.0);
    }

    #[test]
    fn coverage_is_the_furthest_of_last_line_and_silent_run() {
        assert_eq!(covered_seconds(None, None), None);
        assert_eq!(covered_seconds(Some(10.0), None), Some(10.0));
        assert_eq!(covered_seconds(None, Some(20.0)), Some(20.0));
        assert_eq!(covered_seconds(Some(10.0), Some(20.0)), Some(20.0));
        assert_eq!(covered_seconds(Some(30.0), Some(20.0)), Some(30.0));
    }

    #[test]
    fn failure_reason_is_stored_generic_or_absent() {
        assert_eq!(failure_reason(Some("It ran out of memory"), true).as_deref(), Some("It ran out of memory"));
        assert_eq!(failure_reason(None, true).as_deref(), Some(GENERIC_FAILURE_REASON));
        assert_eq!(failure_reason(Some("  "), true).as_deref(), Some(GENERIC_FAILURE_REASON));
        assert_eq!(failure_reason(Some("stale"), false), None);
    }

    #[test]
    fn coverage_serialises_camel_case_with_nulls() {
        let c = build_coverage(None, None, None, None, None);
        let v = serde_json::to_value(&c).unwrap();
        assert!(v["transcribedUntil"].is_null());
        assert!(v["audioDuration"].is_null());
        assert!(v["failureReason"].is_null());
        assert_eq!(v["partial"], false);
        assert!(v.get("folder").is_none());
    }

    fn line(text: &str, start_s: f64, end_s: f64) -> Line {
        (text.to_string(), start_s * 1000.0, end_s * 1000.0)
    }

    #[test]
    fn dedupe_drops_lines_entirely_inside_the_covered_part() {
        let out = dedupe_appended(&[], vec![line("hello there", 60.0, 61.5), line("new words", 62.0, 65.0)], 61.5 * 1000.0 + 0.0);
        assert_eq!(out, vec![line("new words", 62.0, 65.0)]);
    }

    #[test]
    fn dedupe_drops_a_line_that_is_mostly_overlap() {
        // Covered up to 100 s; the line runs 98-101.5 (2 of 3.5 s covered).
        let out = dedupe_appended(&[], vec![line("the same sentence again", 98.0, 101.5)], 100_000.0);
        assert!(out.is_empty());
    }

    #[test]
    fn dedupe_keeps_a_straddling_line_and_moves_its_start_to_the_edge() {
        // 98-110: only 2 of 12 s covered.
        let out = dedupe_appended(&[], vec![line("carrying on from before", 98.0, 110.0)], 100_000.0);
        assert_eq!(out, vec![("carrying on from before".to_string(), 100_000.0, 110_000.0)]);
    }

    #[test]
    fn dedupe_drops_a_repeat_of_an_existing_tail_line_however_punctuated() {
        let tail = vec![("Vi ses på torsdag.".to_string(), 95_000.0, 100_000.0)];
        let out = dedupe_appended(&tail, vec![line("vi ses på torsdag", 100.2, 104.0), line("Tak for i dag", 104.5, 106.0)], 100_000.0);
        assert_eq!(out, vec![line("Tak for i dag", 104.5, 106.0)]);
    }

    #[test]
    fn dedupe_ignores_old_lines_with_the_same_words() {
        // "ja" said far earlier must not swallow a new "ja".
        let tail = vec![("Ja".to_string(), 10_000.0, 11_000.0)];
        let out = dedupe_appended(&tail, vec![line("Ja", 130.0, 131.0)], 100_000.0);
        assert_eq!(out.len(), 1);
    }

    #[test]
    fn dedupe_drops_empty_and_keeps_new_lines_ordered_without_overlap() {
        let out = dedupe_appended(
            &[],
            vec![line("  ", 105.0, 106.0), line("first", 105.0, 110.0), line("second", 109.0, 112.0)],
            100_000.0,
        );
        assert_eq!(out[0], line("first", 105.0, 110.0));
        assert_eq!(out[1], ("second".to_string(), 110_000.0, 112_000.0));
        assert_eq!(out.len(), 2);
    }

    #[test]
    fn audio_duration_falls_back_to_metadata_json() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(audio_duration_for_folder(dir.path()), None, "no audio file");
        std::fs::write(dir.path().join("audio.mp4"), b"not really audio").unwrap();
        assert_eq!(audio_duration_for_folder(dir.path()), None, "unreadable and no metadata");
        std::fs::write(dir.path().join("metadata.json"), r#"{"duration_seconds": 3124.5}"#).unwrap();
        assert_eq!(audio_duration_for_folder(dir.path()), Some(3124.5));
    }

    #[tokio::test]
    async fn load_coverage_reads_lines_marker_and_stored_reason() {
        let pool = test_pool().await;
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("audio.mp4"), b"x").unwrap();
        std::fs::write(dir.path().join("metadata.json"), r#"{"duration_seconds": 3120.0}"#).unwrap();
        sqlx::query("INSERT INTO meetings (id, title, created_at, updated_at, folder_path, transcription_error) VALUES ('m1', 'T', '2026-09-30T10:00:00Z', '2026-09-30T10:00:00Z', ?, 'The Mac went to sleep.')")
            .bind(dir.path().to_string_lossy().to_string())
            .execute(&pool)
            .await
            .unwrap();
        for (id, end) in [("t1", 900.0), ("t2", 1864.0)] {
            sqlx::query("INSERT INTO transcripts (id, meeting_id, transcript, timestamp, audio_start_time, audio_end_time, duration) VALUES (?, 'm1', 'x', '2026-09-30T10:00:00Z', ?, ?, 5.0)")
                .bind(id)
                .bind(end - 5.0)
                .bind(end)
                .execute(&pool)
                .await
                .unwrap();
        }
        let c = load_coverage(&pool, "m1").await.unwrap();
        assert_eq!(c.transcribed_until, Some(1864.0));
        assert_eq!(c.audio_duration, Some(3120.0));
        assert!(c.partial);
        assert_eq!(c.failure_reason.as_deref(), Some("The Mac went to sleep."));

        // A silent remainder that was listened to counts as covered.
        sqlx::query("UPDATE meetings SET transcription_covered_until = 3120.0, transcription_error = NULL WHERE id = 'm1'")
            .execute(&pool)
            .await
            .unwrap();
        let c = load_coverage(&pool, "m1").await.unwrap();
        assert_eq!(c.transcribed_until, Some(3120.0));
        assert!(!c.partial);
        assert_eq!(c.failure_reason, None);

        assert!(load_coverage(&pool, "missing").await.is_err());
    }

    #[tokio::test]
    async fn a_hole_in_the_middle_is_partial_only_after_a_recorded_failure() {
        let pool = test_pool().await;
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("audio.mp4"), b"x").unwrap();
        std::fs::write(dir.path().join("metadata.json"), r#"{"duration_seconds": 3000.0}"#).unwrap();
        sqlx::query("INSERT INTO meetings (id, title, created_at, updated_at, folder_path) VALUES ('m3', 'T', '2026-09-30T10:00:00Z', '2026-09-30T10:00:00Z', ?)")
            .bind(dir.path().to_string_lossy().to_string())
            .execute(&pool)
            .await
            .unwrap();
        for (id, start, end) in [("a", 0.0, 13.0), ("b", 2000.0, 2990.0)] {
            sqlx::query("INSERT INTO transcripts (id, meeting_id, transcript, timestamp, audio_start_time, audio_end_time, duration) VALUES (?, 'm3', 'x', '2026-09-30T10:00:00Z', ?, ?, 5.0)")
                .bind(id)
                .bind(start)
                .bind(end)
                .execute(&pool)
                .await
                .unwrap();
        }
        // No failure recorded: a long quiet stretch is silence.
        assert!(!load_coverage(&pool, "m3").await.unwrap().partial);
        assert!(failure_gaps(&pool, "m3", 3000.0).await.is_empty());

        sqlx::query("UPDATE meetings SET transcription_error = 'The transcriber stopped with an error: boom' WHERE id = 'm3'")
            .execute(&pool)
            .await
            .unwrap();
        let c = load_coverage(&pool, "m3").await.unwrap();
        assert!(c.partial);
        assert_eq!(c.failure_reason.as_deref(), Some("The transcriber stopped with an error: boom"));
        assert_eq!(failure_gaps(&pool, "m3", 3000.0).await, vec![(13.0, 2000.0)]);
    }

    #[tokio::test]
    async fn load_coverage_without_audio_or_transcript_is_null_and_not_partial() {
        let pool = test_pool().await;
        sqlx::query("INSERT INTO meetings (id, title, created_at, updated_at) VALUES ('m2', 'T', '2026-09-30T10:00:00Z', '2026-09-30T10:00:00Z')")
            .execute(&pool)
            .await
            .unwrap();
        let c = load_coverage(&pool, "m2").await.unwrap();
        assert_eq!(c.transcribed_until, None);
        assert_eq!(c.audio_duration, None);
        assert!(!c.partial);
    }
}
