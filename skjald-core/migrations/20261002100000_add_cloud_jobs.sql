-- Skjald Cloud jobs that were sent and not yet stored, one per meeting. The job id is written as
-- soon as the service returns it, so a locked phone or a closed app can pick the result up later
-- (record_flow::cloud_process::resume_pending). `job_id` is NULL while the audio is still going up.
CREATE TABLE IF NOT EXISTS cloud_jobs (
    meeting_id TEXT PRIMARY KEY REFERENCES meetings(id) ON DELETE CASCADE,
    job_id TEXT,
    audio_path TEXT,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL
);
