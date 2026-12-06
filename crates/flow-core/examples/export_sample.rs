//! Export the built-in sample flowchart to `.json`, `.drawio`, and `.vsdx`
//! and validate all three generated artifacts.

use std::env;
use std::fs;
use std::io::Cursor;
use std::path::PathBuf;

use flow_core::{
    load_flow_bytes_with_info, parse_flow_json, sample_flow, write_drawio, write_flow_json,
    write_pdf, write_png, write_vsdx,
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

fn collect_diagram_files(dir: &std::path::Path, out: &mut Vec<PathBuf>) -> std::io::Result<()> {
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let path = entry.path();
        if path.is_dir() {
            collect_diagram_files(&path, out)?;
        } else if path.extension().and_then(|e| e.to_str()).is_some_and(|e| {
            e.eq_ignore_ascii_case("drawio")
                || e.eq_ignore_ascii_case("vsdx")
                || e.eq_ignore_ascii_case("json")
        }) {
            out.push(path);
        }
    }
    Ok(())
}

fn check_corpus_dir(dir: &std::path::Path) -> Result<(), Box<dyn std::error::Error>> {
    let mut files = Vec::new();
    collect_diagram_files(dir, &mut files)?;
    files.sort();
    let mut ok_count = 0usize;
    let mut warn_count = 0usize;
    let mut vector_pdf_count = 0usize;
    let mut failures: Vec<String> = Vec::new();

    for path in &files {
        let bytes = match fs::read(path) {
            Ok(b) => b,
            Err(e) => {
                failures.push(format!("{}: read error: {e}", path.display()));
                continue;
            }
        };
        let loaded = match load_flow_bytes_with_info(&bytes) {
            Ok(l) => l,
            Err(e) => {
                failures.push(format!("{}: load error: {e}", path.display()));
                continue;
            }
        };
        if let Err(e) = loaded.flow.check_invariants() {
            failures.push(format!("{}: invariant error: {e}", path.display()));
            continue;
        }
        if !loaded.warnings.is_empty() {
            warn_count += 1;
        }
        if let Err(e) = write_vsdx(&loaded.flow) {
            failures.push(format!("{}: write_vsdx error: {e}", path.display()));
            continue;
        }
        let pdf = match write_pdf(&loaded.flow) {
            Ok(p) => p,
            Err(e) => {
                failures.push(format!("{}: write_pdf error: {e}", path.display()));
                continue;
            }
        };
        if String::from_utf8_lossy(&pdf).contains("/BaseFont /Helvetica") {
            vector_pdf_count += 1;
        }
        ok_count += 1;
    }

    println!(
        "Corpus check: total={} ok={} multi_page_warnings={} vector_pdf={} failures={}",
        files.len(),
        ok_count,
        warn_count,
        vector_pdf_count,
        failures.len()
    );
    for fail in &failures {
        eprintln!("  FAIL: {fail}");
    }
    if !failures.is_empty() {
        return Err(format!("{} corpus files failed", failures.len()).into());
    }
    Ok(())
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    if env::args().nth(1).as_deref() == Some("--check-dir") {
        let dir = env::args()
            .nth(2)
            .map(PathBuf::from)
            .ok_or("missing directory after --check-dir")?;
        return check_corpus_dir(&dir);
    }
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
