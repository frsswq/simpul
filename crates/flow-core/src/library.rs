//! Local draft persistence and multi-flow document library stored as atomic JSON snapshots.

use std::collections::HashSet;
use std::fs::{self, OpenOptions};
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::model::Flow;
use crate::workbook::Workbook;

#[derive(Debug, Error)]
pub enum LibraryError {
    #[error("invalid draft identifier \"{0}\"")]
    InvalidId(String),
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
    #[error("JSON error: {0}")]
    Json(#[from] serde_json::Error),
    #[error("draft validation error: {0}")]
    Validation(String),
}

/// Summary metadata for one persisted draft in the local library.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DraftMeta {
    pub id: String,
    pub title: String,
    pub updated_secs: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub file_path: Option<String>,
}

/// Complete persisted draft snapshot combining metadata, active `Flow`, and optional multi-sheet `Workbook`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DraftRecord {
    pub meta: DraftMeta,
    pub flow: Flow,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub workbook: Option<Workbook>,
}

impl DraftRecord {
    /// Bring a draft saved by an older version up to the current rules (decisions no longer
    /// span rows or lanes).
    fn migrate(&mut self) {
        crate::edits::clear_disallowed_spans(&mut self.flow);
        if let Some(wb) = self.workbook.as_mut() {
            for sheet in &mut wb.sheets {
                crate::edits::clear_disallowed_spans(&mut sheet.flow);
            }
        }
    }

    /// Return the full persisted [`Workbook`], wrapping single-flow legacy drafts automatically.
    pub fn into_workbook(self) -> Workbook {
        if let Some(wb) = self.workbook
            && wb.check_invariants().is_ok()
        {
            return wb;
        }
        Workbook::from_single_flow(self.flow, None)
    }
}

/// Maximum number of auto-saved local drafts retained by [`DraftStore::prune_excess`].
pub const MAX_DRAFTS: usize = 50;

/// Filesystem-backed local draft library storing one JSON file per draft with atomic writes.
#[derive(Debug, Clone)]
pub struct DraftStore {
    root: PathBuf,
}

impl DraftStore {
    /// Create a draft store rooted at `root`.
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into() }
    }

    /// Resolve the per-user Simpul drafts directory from injected startup environment values.
    pub fn resolve_dir(
        local_app_data: Option<&str>,
        xdg_data_home: Option<&str>,
        home: Option<&str>,
    ) -> Option<PathBuf> {
        #[cfg(target_os = "windows")]
        if let Some(local) = local_app_data.filter(|s| !s.is_empty()) {
            return Some(PathBuf::from(local).join("simpul").join("drafts"));
        }
        #[cfg(not(target_os = "windows"))]
        let _ = local_app_data;

        #[cfg(target_os = "macos")]
        if let Some(h) = home.filter(|s| !s.is_empty()) {
            return Some(
                PathBuf::from(h)
                    .join("Library")
                    .join("Application Support")
                    .join("simpul")
                    .join("drafts"),
            );
        }

        if let Some(xdg) = xdg_data_home.filter(|s| !s.is_empty()) {
            return Some(PathBuf::from(xdg).join("simpul").join("drafts"));
        }
        home.filter(|s| !s.is_empty()).map(|h| {
            PathBuf::from(h)
                .join(".local")
                .join("share")
                .join("simpul")
                .join("drafts")
        })
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Allocate a fresh `"draft-N"` identifier not present in `existing`.
    pub fn next_draft_id(existing: &[DraftMeta]) -> String {
        let taken: HashSet<&str> = existing.iter().map(|d| d.id.as_str()).collect();
        let mut n = 1usize;
        loop {
            let candidate = format!("draft-{n}");
            if !taken.contains(candidate.as_str()) {
                return candidate;
            }
            n += 1;
        }
    }

    /// Persist `flow` under `id` using an atomic write-and-rename so partial writes never corrupt
    /// existing drafts. Wall time `updated_secs` is injected by the caller to keep core code
    /// deterministic.
    pub fn save_draft(
        &self,
        id: &str,
        flow: &Flow,
        file_path: Option<&Path>,
        updated_secs: u64,
    ) -> Result<DraftMeta, LibraryError> {
        validate_draft_id(id)?;
        flow.check_invariants().map_err(LibraryError::Validation)?;
        fs::create_dir_all(&self.root)?;

        let title = derive_draft_title(flow, file_path);
        let meta = DraftMeta {
            id: id.to_owned(),
            title,
            updated_secs,
            file_path: file_path.map(|p| p.to_string_lossy().into_owned()),
        };
        let record = DraftRecord {
            meta: meta.clone(),
            flow: flow.clone(),
            workbook: None,
        };

        let payload = serde_json::to_vec_pretty(&record)?;
        let target = self.draft_path(id);
        write_file_atomic(&target, &payload)?;
        Ok(meta)
    }

    /// Persist a multi-sheet [`Workbook`] draft atomically under `id`.
    pub fn save_workbook_draft(
        &self,
        id: &str,
        workbook: &Workbook,
        file_path: Option<&Path>,
        updated_secs: u64,
    ) -> Result<DraftMeta, LibraryError> {
        validate_draft_id(id)?;
        workbook
            .check_invariants()
            .map_err(LibraryError::Validation)?;
        let Some(active_flow) = workbook.active_flow() else {
            return Err(LibraryError::Validation(
                "workbook has no sheets".to_owned(),
            ));
        };
        fs::create_dir_all(&self.root)?;

        let title = derive_draft_title(active_flow, file_path);
        let meta = DraftMeta {
            id: id.to_owned(),
            title,
            updated_secs,
            file_path: file_path.map(|p| p.to_string_lossy().into_owned()),
        };
        let record = DraftRecord {
            meta: meta.clone(),
            flow: active_flow.clone(),
            workbook: Some(workbook.clone()),
        };

        let payload = serde_json::to_vec_pretty(&record)?;
        let target = self.draft_path(id);
        write_file_atomic(&target, &payload)?;
        Ok(meta)
    }

    /// Load and validate the persisted draft `id`.
    pub fn load_draft(&self, id: &str) -> Result<DraftRecord, LibraryError> {
        validate_draft_id(id)?;
        let bytes = fs::read(self.draft_path(id))?;
        let mut record: DraftRecord = serde_json::from_slice(&bytes)?;
        record.migrate();
        record
            .flow
            .check_invariants()
            .map_err(LibraryError::Validation)?;
        Ok(record)
    }

    /// List all valid persisted drafts sorted newest-first.
    pub fn list_drafts(&self) -> Result<Vec<DraftMeta>, LibraryError> {
        if !self.root.exists() {
            return Ok(Vec::new());
        }
        let mut drafts = Vec::new();
        for entry in fs::read_dir(&self.root)? {
            let Ok(entry) = entry else {
                continue;
            };
            let path = entry.path();
            if path
                .extension()
                .is_none_or(|ext| !ext.eq_ignore_ascii_case("json"))
            {
                continue;
            }
            if path
                .file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n.starts_with('.'))
            {
                continue;
            }
            let Ok(bytes) = fs::read(&path) else {
                continue;
            };
            let Ok(mut record) = serde_json::from_slice::<DraftRecord>(&bytes) else {
                continue;
            };
            record.migrate();
            if validate_draft_id(&record.meta.id).is_ok() && record.flow.check_invariants().is_ok()
            {
                drafts.push(record.meta);
            }
        }
        drafts.sort_by(|a, b| {
            b.updated_secs
                .cmp(&a.updated_secs)
                .then_with(|| a.id.cmp(&b.id))
        });
        Ok(drafts)
    }

    /// Find an existing draft associated with `file_path` so reopening and editing the same
    /// file updates its draft instead of creating duplicates.
    pub fn find_draft_id_for_path(existing: &[DraftMeta], file_path: &Path) -> Option<String> {
        let needle = file_path.to_string_lossy();
        existing
            .iter()
            .find(|meta| meta.file_path.as_deref() == Some(needle.as_ref()))
            .map(|meta| meta.id.clone())
    }

    /// Update or insert `meta` in an in-memory draft list sorted newest-first without
    /// re-reading every draft file from disk.
    pub fn upsert_meta(drafts: &mut Vec<DraftMeta>, meta: DraftMeta) {
        if let Some(slot) = drafts.iter_mut().find(|d| d.id == meta.id) {
            *slot = meta;
        } else {
            drafts.push(meta);
        }
        drafts.sort_by(|a, b| {
            b.updated_secs
                .cmp(&a.updated_secs)
                .then_with(|| a.id.cmp(&b.id))
        });
    }

    /// Remove the oldest drafts beyond `max_drafts`, returning the removed draft IDs.
    pub fn prune_excess(&self, max_drafts: usize) -> Result<Vec<String>, LibraryError> {
        let drafts = self.list_drafts()?;
        if drafts.len() <= max_drafts {
            return Ok(Vec::new());
        }
        let mut removed = Vec::new();
        for stale in drafts.into_iter().skip(max_drafts) {
            if self.delete_draft(&stale.id).is_ok() {
                removed.push(stale.id);
            }
        }
        Ok(removed)
    }

    /// Remove persisted draft `id` if it exists.
    pub fn delete_draft(&self, id: &str) -> Result<(), LibraryError> {
        validate_draft_id(id)?;
        let path = self.draft_path(id);
        if path.exists() {
            fs::remove_file(path)?;
        }
        Ok(())
    }

    fn draft_path(&self, id: &str) -> PathBuf {
        self.root.join(format!("{id}.json"))
    }
}

fn validate_draft_id(id: &str) -> Result<(), LibraryError> {
    let valid = !id.is_empty()
        && id.len() <= 64
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_');
    if valid {
        Ok(())
    } else {
        Err(LibraryError::InvalidId(id.to_owned()))
    }
}

fn derive_draft_title(flow: &Flow, file_path: Option<&Path>) -> String {
    if let Some(title) = flow
        .fields
        .get("title")
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
    {
        return title.to_owned();
    }
    if let Some(stem) = file_path
        .and_then(|p| p.file_stem())
        .and_then(|s| s.to_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        return stem.to_owned();
    }
    "Untitled Flowchart".to_owned()
}

/// Write `bytes` to `path` via a unique sibling temporary file, fsync, and atomic rename so
/// crashes or I/O errors never leave a truncated destination file behind.
pub fn write_file_atomic(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    static NEXT_TEMP_ID: AtomicU64 = AtomicU64::new(1);

    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let stem = path
        .file_name()
        .and_then(|n| n.to_str())
        .filter(|s| !s.is_empty())
        .unwrap_or("simpul");
    let pid = std::process::id();

    let (tmp_path, mut file) = loop {
        let seq = NEXT_TEMP_ID.fetch_add(1, Ordering::Relaxed);
        let candidate = parent.join(format!(".{stem}.simpul-{pid}-{seq}.tmp"));
        match OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&candidate)
        {
            Ok(f) => break (candidate, f),
            Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(err) => return Err(err),
        }
    };

    let write_res = (|| -> std::io::Result<()> {
        file.write_all(bytes)?;
        file.sync_all()?;
        Ok(())
    })();
    drop(file);

    if let Err(err) = write_res {
        let _ = fs::remove_file(&tmp_path);
        return Err(err);
    }

    if let Err(err) = fs::rename(&tmp_path, path) {
        let _ = fs::remove_file(&tmp_path);
        return Err(err);
    }

    Ok(())
}
