//! Native draw.io (`.drawio`) XML export and import.

mod edge;
mod parse;
mod read;
mod split;
mod write;

pub use read::read_drawio;
pub(crate) use read::read_workbook_drawio;
pub use write::{write_drawio, write_workbook_drawio};
