//! Flowchart and workbook format detection and loading for `.vsdx` and `.drawio` files.

use thiserror::Error;

use crate::model::Flow;
use crate::workbook::Workbook;

#[derive(Debug, Error)]
pub enum FlowError {
    #[error("validation error: {0}")]
    Validation(String),
}

/// Load a Simpul flowchart from `.vsdx` (default native Visio archive) or `.drawio` XML bytes.
pub fn load_flow_bytes(bytes: &[u8]) -> Result<Flow, FlowError> {
    if bytes.starts_with(b"PK\x03\x04") {
        return crate::export::vsdx::read_vsdx(bytes);
    }
    let text = std::str::from_utf8(bytes).map_err(|_| {
        FlowError::Validation("file is not a valid .vsdx archive or .drawio XML file".to_owned())
    })?;
    let trimmed = text.trim_start();
    if trimmed.starts_with('<') {
        return crate::export::drawio::read_drawio(trimmed);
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
