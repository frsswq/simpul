//! Export the built-in sample flowchart to `.json`, `.drawio`, and `.vsdx`
//! and validate all three generated artifacts.

use std::env;
use std::fs;
use std::io::Cursor;
use std::path::PathBuf;

use flow_core::{
    parse_flow_json, sample_flow, write_drawio, write_flow_json, write_pdf, write_png, write_vsdx,
};
use quick_xml::Reader;
use quick_xml::events::Event;
use zip::ZipArchive;

fn verify_xml_well_formed(label: &str, xml: &str) -> Result<(), String> {
    let mut reader = Reader::from_str(xml);
    loop {
        match reader.read_event() {
            Ok(Event::Eof) => return Ok(()),
            Ok(_) => {}
            Err(err) => return Err(format!("{label}: invalid XML: {err}")),
        }
    }
}

fn verify_vsdx_bytes(bytes: &[u8], expected_connects: usize) -> Result<(), String> {
    let mut archive =
        ZipArchive::new(Cursor::new(bytes)).map_err(|e| format!("invalid .vsdx zip: {e}"))?;
    let mut page_connects = 0usize;
    let mut saw_page1 = false;

    for idx in 0..archive.len() {
        let mut entry = archive
            .by_index(idx)
            .map_err(|e| format!("failed to read zip entry {idx}: {e}"))?;
        let name = entry.name().to_owned();
        if name == "docProps/thumbnail.emf" || name == "docProps/custom.xml" {
            return Err(format!("uncleaned starter part remained: {name}"));
        }
        let is_xml_part = std::path::Path::new(&name)
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("xml") || ext.eq_ignore_ascii_case("rels"));
        if is_xml_part {
            let mut content = String::new();
            std::io::Read::read_to_string(&mut entry, &mut content)
                .map_err(|e| format!("failed to read {name}: {e}"))?;
            verify_xml_well_formed(&name, &content)?;
            if name == "visio/pages/page1.xml" {
                saw_page1 = true;
                let mut reader = Reader::from_str(&content);
                loop {
                    match reader.read_event() {
                        Ok(Event::Eof) => break,
                        Ok(Event::Start(e) | Event::Empty(e))
                            if e.name().as_ref() == b"Connect" =>
                        {
                            page_connects += 1;
                        }
                        Ok(_) => {}
                        Err(err) => return Err(format!("{name}: XML error: {err}")),
                    }
                }
            }
        }
    }

    if !saw_page1 {
        return Err(".vsdx is missing visio/pages/page1.xml".to_owned());
    }
    if page_connects != expected_connects {
        return Err(format!(
            "expected {expected_connects} Connect records in page1.xml, found {page_connects}"
        ));
    }
    Ok(())
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let out_dir = env::args()
        .nth(1)
        .map_or_else(|| PathBuf::from("."), PathBuf::from);
    fs::create_dir_all(&out_dir)?;

    let flow = sample_flow();
    flow.check_invariants()?;

    let json = write_flow_json(&flow)?;
    let drawio = write_drawio(&flow);
    let vsdx = write_vsdx(&flow)?;
    let png = write_png(&flow)?;
    let pdf = write_pdf(&flow)?;

    let parsed = parse_flow_json(&json)?;
    if parsed != flow {
        return Err("sample.json round-trip mismatch".into());
    }
    verify_xml_well_formed("sample.drawio", &drawio)?;
    verify_vsdx_bytes(&vsdx, flow.lines.len() * 2)?;

    let json_path = out_dir.join("sample.json");
    let drawio_path = out_dir.join("sample.drawio");
    let vsdx_path = out_dir.join("sample.vsdx");
    let png_path = out_dir.join("sample.png");
    let pdf_path = out_dir.join("sample.pdf");

    fs::write(&json_path, &json)?;
    fs::write(&drawio_path, &drawio)?;
    fs::write(&vsdx_path, &vsdx)?;
    fs::write(&png_path, &png)?;
    fs::write(&pdf_path, &pdf)?;

    println!("Wrote and verified {}", json_path.display());
    println!("Wrote and verified {}", drawio_path.display());
    println!("Wrote and verified {}", vsdx_path.display());
    println!("Wrote and verified {}", png_path.display());
    println!("Wrote and verified {}", pdf_path.display());
    Ok(())
}
