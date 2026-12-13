//! Import: bring an audio file or transcript in, with progress.
//!
//! Owned by the "import" feature. Thin wrappers over `skjald_core::importing`. Progress comes
//! as the same events the Tauri app emits (`import-progress`, `import-complete`, `import-error`,
//! `import-warning`); Swift reads them from the core event stream.

use crate::{SkjaldCore, SkjaldError};
use skjald_core::host::Host;
use skjald_core::importing::{self, inbox, ImportContext, ImportRequest};
use std::path::{Path, PathBuf};

/// What `import_validate` found: shown on the sheet as name, "12 min · 4 MB" and the title field.
#[derive(Debug, Clone, uniffi::Record)]
pub struct ImportFileInfo {
    pub path: String,
    /// File name without extension.
    pub filename: String,
    pub duration_seconds: f64,
    pub size_bytes: u64,
    /// Upper-case extension ("M4A", "TXT").
    pub format: String,
    pub is_transcript: bool,
}

/// What the person chose on the sheet.
#[derive(Debug, Clone, uniffi::Record)]
pub struct ImportStart {
    pub source_path: String,
    pub title: String,
    /// `None` is automatic.
    pub language: Option<String>,
    pub model: Option<String>,
    pub provider: Option<String>,
    pub tag: Option<String>,
    /// `YYYY-MM-DD` or RFC 3339; `None` is now.
    pub date: Option<String>,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct ImportDone {
    pub meeting_id: String,
    pub title: String,
    pub segments_count: u64,
    pub duration_seconds: f64,
}

/// Where files sent to Skjald wait: `<app data>/import-inbox` (swept at launch).
fn inbox_root(core: &SkjaldCore) -> PathBuf {
    core.host.app_data_dir().join("import-inbox")
}

#[uniffi::export(async_runtime = "tokio")]
impl SkjaldCore {
    /// Checks a file the person picked (audio, video or .txt/.srt/.vtt transcript).
    pub async fn import_validate(&self, path: String) -> Result<ImportFileInfo, SkjaldError> {
        tokio::task::spawn_blocking(move || importing::validate_import_file(Path::new(&path), None))
            .await
            .map_err(SkjaldError::from_display)?
            .and_then(|i| {
                if !i.is_transcript() {
                    importing::validate::check_phone_length(i.duration_seconds)?;
                }
                Ok(i)
            })
            .map(|i| ImportFileInfo {
                is_transcript: i.is_transcript(),
                path: i.path,
                filename: i.filename,
                duration_seconds: i.duration_seconds,
                size_bytes: i.size_bytes,
                format: i.format,
            })
            .map_err(SkjaldError::from_display)
    }

    /// Runs the import to the end. Emits `import-progress` while it runs and `import-complete`
    /// or `import-error` at the end. One at a time; a second call fails with
    /// "Import already in progress". Audio needs an engine registered with
    /// `skjald_core::importing::set_engine`; without one it fails with a plain message.
    pub async fn import_start(&self, request: ImportStart) -> Result<ImportDone, SkjaldError> {
        let created_at = importing::parse_meeting_date(request.date.as_deref()).map_err(SkjaldError::from_display)?;
        let ctx = ImportContext {
            host: self.host.clone(),
            pool: self.pool.clone(),
            recordings_dir: importing::default_recordings_dir(&self.host.app_data_dir()),
            engine: importing::engine(),
        };
        let root = inbox_root(self);
        let source = request.source_path.clone();
        // The sheet checks the length when the file is picked; check again here, so a file that
        // reaches the import another way is refused before anything is copied or decoded.
        let too_long = {
            let path = PathBuf::from(&source);
            let ext = importing::validate::extension_of(&path);
            if importing::transcript::is_transcript_extension(&ext) {
                Ok(())
            } else {
                match importing::validate::audio_duration(&path) {
                    Ok(seconds) => importing::validate::check_phone_length(seconds),
                    Err(_) => Ok(()), // the import itself reports an unreadable file
                }
            }
        };
        if let Err(e) = too_long {
            inbox::discard_if_inbox(&root, &source);
            return Err(SkjaldError::from_display(e));
        }
        let req = ImportRequest {
            source_path: request.source_path,
            title: request.title,
            language: request.language,
            model: request.model,
            provider: request.provider,
            tag: request.tag,
            created_at,
        };
        let result = importing::start_import(&ctx, req, None).await;
        // The inbox copy has served its purpose, whatever happened.
        inbox::discard_if_inbox(&root, &source);
        result
            .map(|r| ImportDone {
                meeting_id: r.meeting_id,
                title: r.title,
                segments_count: r.segments_count as u64,
                duration_seconds: r.duration_seconds,
            })
            .map_err(SkjaldError::from_display)
    }

    pub fn import_cancel(&self) -> Result<(), SkjaldError> {
        if !importing::is_import_in_progress() {
            return Err(SkjaldError::Failed { message: "No import in progress".into() });
        }
        importing::cancel_import();
        Ok(())
    }

    pub fn import_is_running(&self) -> bool {
        importing::is_import_in_progress()
    }

    /// Existing tag names, for the sheet's tag chips.
    pub async fn import_tag_names(&self) -> Result<Vec<String>, SkjaldError> {
        skjald_core::database::repositories::tag::TagsRepository::list(&self.pool)
            .await
            .map(|tags| tags.into_iter().map(|t| t.name).collect())
            .map_err(SkjaldError::from_display)
    }

    /// A file arrived from another app (Open in / Share). Copies it into the import inbox,
    /// remembers it as pending and returns its path. The error is a message for the person.
    pub fn import_accept_opened_file(&self, path: String) -> Result<String, SkjaldError> {
        inbox::accept_opened_file(&inbox_root(self), Path::new(&path)).map_err(|message| SkjaldError::Failed { message })
    }

    /// Copies a file the person picked in the document picker into the import inbox and returns
    /// the copy's path (the picker's URL is security-scoped and short-lived; the copy is ours).
    /// Unlike `import_accept_opened_file` it does not become the pending file.
    pub fn import_bring_in(&self, path: String) -> Result<String, SkjaldError> {
        inbox::bring_in(&inbox_root(self), Path::new(&path))
            .map(|p| p.to_string_lossy().to_string())
            .map_err(|message| SkjaldError::Failed { message })
    }

    /// The pending opened file, once.
    pub fn import_take_pending_file(&self) -> Option<String> {
        inbox::take_pending()
    }

    /// Removes an inbox copy (the sheet closed unused). Anything outside the inbox is untouched.
    pub fn import_discard_inbox_file(&self, path: String) {
        inbox::discard_if_inbox(&inbox_root(self), &path);
    }

    /// Launch sweep of leftover inbox copies. Call before anything is opened.
    pub fn import_sweep_inbox(&self) {
        inbox::sweep(&inbox_root(self));
    }
}
