//! Flowchart and workbook format detection and loading for `.vsdx` and `.drawio` files.

use thiserror::Error;

use crate::model::Flow;
use crate::workbook::Workbook;

#[derive(Debug, Error)]
pub enum FlowError {
    #[error("validation error: {0}")]
    Validation(String),
}

/// Validated `Flow` loaded from `.vsdx` or `.drawio`, along with source page metadata
/// and any non-fatal import warnings (such as multi-page files where only page 1 was imported).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LoadedFlow {
    pub flow: Flow,
    pub source_pages: usize,
    pub warnings: Vec<String>,
}

impl LoadedFlow {
    pub fn from_pages(flow: Flow, source_pages: usize) -> Self {
        let pages = source_pages.max(1);
        let mut warnings = Vec::new();
        if pages > 1 {
            warnings.push(format!(
                "Opened page 1 of {pages}; additional pages were not imported."
            ));
        }
        Self {
            flow,
            source_pages: pages,
            warnings,
        }
    }
}

/// Load a Simpul flowchart from `.vsdx` (default native Visio archive) or `.drawio` XML bytes.
pub fn load_flow_bytes(bytes: &[u8]) -> Result<Flow, FlowError> {
    load_flow_bytes_with_info(bytes).map(|loaded| loaded.flow)
}

/// Load a Simpul flowchart from `.vsdx` or `.drawio` bytes along with source page count
/// and any non-fatal import warnings.
pub fn load_flow_bytes_with_info(bytes: &[u8]) -> Result<LoadedFlow, FlowError> {
    if bytes.starts_with(b"PK\x03\x04") {
        return crate::export::vsdx::read_vsdx_with_info(bytes);
    }
    let text = std::str::from_utf8(bytes).map_err(|_| {
        FlowError::Validation("file is not a valid .vsdx archive or .drawio XML file".to_owned())
    })?;
    let trimmed = text.trim_start();
    if trimmed.starts_with('<') {
        return crate::export::drawio::read_drawio_with_info(trimmed);
    }
    Err(FlowError::Validation(
        "unsupported flowchart format; expected a .vsdx or .drawio file".to_owned(),
    ))
}

/// Load a multi-sheet Simpul [`Workbook`] from `.vsdx` or `.drawio` bytes.
pub fn load_workbook_bytes(bytes: &[u8]) -> Result<Workbook, FlowError> {
    if bytes.starts_with(b"PK\x03\x04") {
        return crate::export::vsdx::read_workbook_vsdx(bytes);
    }
    let text = std::str::from_utf8(bytes).map_err(|_| {
        FlowError::Validation("file is not a valid .vsdx archive or .drawio XML file".to_owned())
    })?;
    let trimmed = text.trim_start();
    if trimmed.starts_with('<') {
        return crate::export::drawio::read_workbook_drawio(trimmed);
    }
    Err(FlowError::Validation(
        "unsupported flowchart format; expected a .vsdx or .drawio file".to_owned(),
    ))
}
