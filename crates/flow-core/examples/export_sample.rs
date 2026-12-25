//! Export the built-in sample flowchart to `.drawio`, `.vsdx`, `.png`, and `.pdf`
//! and validate the generated artifacts.

use std::env;
use std::fs;
use std::io::Cursor;
use std::path::PathBuf;
use std::time::Instant;

use flow_core::{
    layout_flow, line_hops, load_flow_bytes, load_workbook_bytes, sample_flow, write_drawio,
    write_jalur_json, write_pdf, write_png, write_vsdx, write_workbook_drawio, write_workbook_pdf,
    write_workbook_vsdx,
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
        } else if path
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case("drawio") || e.eq_ignore_ascii_case("vsdx"))
        {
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
    let mut multi_sheet_files = 0usize;
    let mut total_sheets = 0usize;
    let mut vector_pdf_count = 0usize;
    let mut max_steps = 0usize;
    let mut max_lines = 0usize;
    let mut max_layout_ms = 0.0_f64;
    let mut max_hops_ms = 0.0_f64;
    let mut sheet_timings: Vec<(f64, f64, usize, usize, usize)> = Vec::new();
    let mut failures: Vec<String> = Vec::new();

    for path in &files {
        let bytes = match fs::read(path) {
            Ok(b) => b,
            Err(e) => {
                failures.push(format!("{}: read error: {e}", path.display()));
                continue;
            }
        };
        let wb = match load_workbook_bytes(&bytes) {
            Ok(w) => w,
            Err(e) => {
                failures.push(format!(
                    "{}: load_workbook_bytes error: {e}",
                    path.display()
                ));
                continue;
            }
        };
        if let Err(e) = wb.check_invariants() {
            failures.push(format!("{}: workbook invariant error: {e}", path.display()));
            continue;
        }
        if wb.sheets.len() > 1 {
            multi_sheet_files += 1;
        }
        total_sheets += wb.sheets.len();

        for sheet in &wb.sheets {
            let t0 = Instant::now();
            let layout = layout_flow(&sheet.flow);
            let layout_ms = t0.elapsed().as_secs_f64() * 1000.0;
            let t1 = Instant::now();
            let _hops = line_hops(&layout.line_paths);
            let hops_ms = t1.elapsed().as_secs_f64() * 1000.0;
            max_steps = max_steps.max(sheet.flow.steps.len());
            max_lines = max_lines.max(sheet.flow.lines.len());
            max_layout_ms = max_layout_ms.max(layout_ms);
            max_hops_ms = max_hops_ms.max(hops_ms);
            sheet_timings.push((
                layout_ms,
                hops_ms,
                sheet.flow.lanes.len(),
                sheet.flow.steps.len(),
                sheet.flow.lines.len(),
            ));
        }

        let vsdx = match write_workbook_vsdx(&wb) {
            Ok(v) => v,
            Err(e) => {
                failures.push(format!(
                    "{}: write_workbook_vsdx error: {e}",
                    path.display()
                ));
                continue;
            }
        };
        match load_workbook_bytes(&vsdx) {
            Ok(round) => {
                if round.sheets.len() != wb.sheets.len() {
                    failures.push(format!(
                        "{}: .vsdx round-trip sheet count {} != {}",
                        path.display(),
                        round.sheets.len(),
                        wb.sheets.len()
                    ));
                    continue;
                }
                if let Err(e) = round.check_invariants() {
                    failures.push(format!(
                        "{}: .vsdx round-trip invariant error: {e}",
                        path.display()
                    ));
                    continue;
                }
            }
            Err(e) => {
                failures.push(format!(
                    "{}: .vsdx round-trip load error: {e}",
                    path.display()
                ));
                continue;
            }
        }

        let drawio = write_workbook_drawio(&wb);
        if let Err(e) = verify_xml_well_formed("drawio", &drawio) {
            failures.push(format!(
                "{}: write_workbook_drawio XML error: {e}",
                path.display()
            ));
            continue;
        }
        match load_workbook_bytes(drawio.as_bytes()) {
            Ok(round) if round.sheets.len() == wb.sheets.len() => {}
            Ok(round) => {
                failures.push(format!(
                    "{}: .drawio round-trip sheet count {} != {}",
                    path.display(),
                    round.sheets.len(),
                    wb.sheets.len()
                ));
                continue;
            }
            Err(e) => {
                failures.push(format!(
                    "{}: .drawio round-trip load error: {e}",
                    path.display()
                ));
                continue;
            }
        }

        let pdf = match write_workbook_pdf(&wb) {
            Ok(p) => p,
            Err(e) => {
                failures.push(format!("{}: write_workbook_pdf error: {e}", path.display()));
                continue;
            }
        };
        if String::from_utf8_lossy(&pdf).contains("/BaseFont /Helvetica") {
            vector_pdf_count += 1;
        }
        ok_count += 1;
    }

    sheet_timings.sort_by(|a, b| b.0.total_cmp(&a.0));
    println!(
        "Corpus check: total={} ok={} multi_sheet_files={} total_sheets={} vector_pdf={} failures={} max_steps={} max_lines={} max_layout_ms={:.2} max_hops_ms={:.2}",
        files.len(),
        ok_count,
        multi_sheet_files,
        total_sheets,
        vector_pdf_count,
        failures.len(),
        max_steps,
        max_lines,
        max_layout_ms,
        max_hops_ms,
    );
    for (idx, (lms, hms, lanes, steps, lines)) in sheet_timings.iter().take(5).enumerate() {
        println!(
            "  slowest[{idx}]: layout={lms:.2}ms hops={hms:.2}ms ({lanes} lanes, {steps} steps, {lines} lines)"
        );
    }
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
    if env::args().nth(1).as_deref() == Some("--export-file") {
        let in_path = env::args()
            .nth(2)
            .map(PathBuf::from)
            .ok_or("missing input file after --export-file")?;
        let out_dir = env::args()
            .nth(3)
            .map(PathBuf::from)
            .ok_or("missing output dir after --export-file <in>")?;
        let bytes = fs::read(&in_path)?;
        let wb = load_workbook_bytes(&bytes)?;
        wb.check_invariants()?;
        fs::create_dir_all(&out_dir)?;
        let vsdx = write_workbook_vsdx(&wb)?;
        let drawio = write_workbook_drawio(&wb);
        let pdf = write_workbook_pdf(&wb)?;
        fs::write(out_dir.join("export.vsdx"), &vsdx)?;
        fs::write(out_dir.join("export.drawio"), &drawio)?;
        fs::write(out_dir.join("export.pdf"), &pdf)?;
        println!(
            "Exported workbook: sheets={} vsdx_bytes={} pdf_bytes={}",
            wb.sheets.len(),
            vsdx.len(),
            pdf.len()
        );
        return Ok(());
    }
    let out_dir = env::args()
        .nth(1)
        .map_or_else(|| PathBuf::from("."), PathBuf::from);
    fs::create_dir_all(&out_dir)?;

    let flow = sample_flow();
    flow.check_invariants()?;

    let drawio = write_drawio(&flow);
    let jalur_json = write_jalur_json(&flow)?;
    let vsdx = write_vsdx(&flow)?;
    let png = write_png(&flow)?;
    let pdf = write_pdf(&flow)?;

    verify_xml_well_formed("sample.drawio", &drawio)?;
    verify_vsdx_bytes(&vsdx, flow.lines.len() * 2)?;
    if load_flow_bytes(drawio.as_bytes())? != flow {
        return Err("sample.drawio round-trip mismatch".into());
    }
    if load_flow_bytes(&vsdx)? != flow {
        return Err("sample.vsdx round-trip mismatch".into());
    }
    load_flow_bytes(jalur_json.as_bytes())?.check_invariants()?;

    let drawio_path = out_dir.join("sample.drawio");
    let jalur_path = out_dir.join("sample.json");
    let vsdx_path = out_dir.join("sample.vsdx");
    let png_path = out_dir.join("sample.png");
    let pdf_path = out_dir.join("sample.pdf");

    fs::write(&drawio_path, &drawio)?;
    fs::write(&jalur_path, &jalur_json)?;
    fs::write(&vsdx_path, &vsdx)?;
    fs::write(&png_path, &png)?;
    fs::write(&pdf_path, &pdf)?;

    println!("Wrote and verified {}", drawio_path.display());
    println!("Wrote and verified {}", jalur_path.display());
    println!("Wrote and verified {}", vsdx_path.display());
    println!("Wrote and verified {}", png_path.display());
    println!("Wrote and verified {}", pdf_path.display());
    Ok(())
}
