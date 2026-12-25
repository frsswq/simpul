//! Flowchart and workbook format detection and loading for `.vsdx`, `.drawio`, and `jalur` `.json` files.

use thiserror::Error;

use crate::model::Flow;
use crate::template::SOP_TEMPLATE;
use crate::workbook::Workbook;

#[derive(Debug, Error)]
pub enum FlowError {
    #[error("validation error: {0}")]
    Validation(String),
}

/// Load a Simpul flowchart from `.vsdx` (default native Visio archive), `.drawio` XML, or `jalur` `.json` bytes.
pub fn load_flow_bytes(bytes: &[u8]) -> Result<Flow, FlowError> {
    if bytes.starts_with(b"PK\x03\x04") {
        return crate::export::vsdx::read_vsdx(bytes);
    }
    let text = std::str::from_utf8(bytes).map_err(|_| {
        FlowError::Validation(
            "file is not a valid .vsdx archive, .drawio XML, or jalur .json file".to_owned(),
        )
    })?;
    let trimmed = text.trim_start();
    if trimmed.starts_with('<') {
        return crate::export::drawio::read_drawio(trimmed);
    }
    if trimmed.starts_with('{') {
        return crate::export::jalur::read_jalur_json(trimmed);
    }
    Err(FlowError::Validation(
        "unsupported flowchart format; expected a .vsdx, .drawio, or jalur .json file".to_owned(),
    ))
}

/// Load a multi-sheet Simpul [`Workbook`] from `.vsdx`, `.drawio`, or `jalur` `.json` bytes.
pub fn load_workbook_bytes(bytes: &[u8]) -> Result<Workbook, FlowError> {
    if bytes.starts_with(b"PK\x03\x04") {
        return crate::export::vsdx::read_workbook_vsdx(bytes);
    }
    let text = std::str::from_utf8(bytes).map_err(|_| {
        FlowError::Validation(
            "file is not a valid .vsdx archive, .drawio XML, or jalur .json file".to_owned(),
        )
    })?;
    let trimmed = text.trim_start();
    if trimmed.starts_with('<') {
        return crate::export::drawio::read_workbook_drawio(trimmed);
    }
    if trimmed.starts_with('{') {
        let flow = crate::export::jalur::read_jalur_json(trimmed)?;
        let title = flow
            .fields
            .get(SOP_TEMPLATE.title_field)
            .map(|s| s.trim())
            .filter(|s| !s.is_empty())
            .map(ToOwned::to_owned);
        return Ok(Workbook::from_single_flow(flow, title));
    }
    Err(FlowError::Validation(
        "unsupported flowchart format; expected a .vsdx, .drawio, or jalur .json file".to_owned(),
    ))
}
