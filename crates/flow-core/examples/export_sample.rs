//! Export the built-in sample flowchart to `.json`, `.drawio`, and `.vsdx`.

use std::env;
use std::fs;
use std::path::PathBuf;

use flow_core::{sample_flow, write_drawio, write_flow_json, write_vsdx};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let out_dir = env::args()
        .nth(1)
        .map_or_else(|| PathBuf::from("."), PathBuf::from);
    fs::create_dir_all(&out_dir)?;

    let flow = sample_flow();
    let json_path = out_dir.join("sample.json");
    let drawio_path = out_dir.join("sample.drawio");
    let vsdx_path = out_dir.join("sample.vsdx");

    fs::write(&json_path, write_flow_json(&flow)?)?;
    fs::write(&drawio_path, write_drawio(&flow))?;
    fs::write(&vsdx_path, write_vsdx(&flow)?)?;

    println!("Wrote {}", json_path.display());
    println!("Wrote {}", drawio_path.display());
    println!("Wrote {}", vsdx_path.display());
    Ok(())
}
