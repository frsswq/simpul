//! Realistic worst-case UI and export stress workbook (`worst_case_workbook`).
//!
//! Exercises schema-backed boundary conditions without contrived nonsense:
//! - Empty zero-step sheet and collapsed header
//! - Single-item minimal sheet with 1-char name, long code, and extreme-aspect panoramic logo
//! - Typography, XML/HTML escaping, non-ASCII text, long/unbreakable lanes, 2- and 4-lane spans,
//!   4-bullet document callouts, long/multi-line connector labels, crossing hops, manual bends,
//!   and min/max spacing bounds
//! - 32-column multi-page sheet with page breaks and dense off-page connectors (`A`..`H`+)
//! - 12 sheets including 50-char and identical-prefix tab names for tab-bar overflow

use std::collections::BTreeMap;
use std::io::Cursor;

use image::{ImageFormat, Rgba, RgbaImage};

use super::{make_line, make_step};
use crate::logo::import_logo_bytes;
use crate::model::{
    DocumentStyle, Flow, FlowLogo, Lane, LayoutSpacing, Line, MAX_HORIZONTAL_SPACING,
    MAX_LOGO_SCALE_PCT, MAX_MARGIN_SPACING, MAX_VERTICAL_SPACING, MIN_HORIZONTAL_SPACING,
    MIN_LOGO_SCALE_PCT, MIN_MARGIN_SPACING, MIN_VERTICAL_SPACING, Side, Step, StepKind, TextStyle,
    Waypoint,
};
use crate::workbook::{Sheet, Workbook};

/// Generate a crisp, synthetic 400x48 panoramic (8.33:1) brand banner PNG logo in memory.
fn panoramic_test_logo() -> Option<FlowLogo> {
    let w = 400_u32;
    let h = 48_u32;
    let img = RgbaImage::from_fn(w, h, |x, y| {
        let border = x < 2 || x >= w - 2 || y < 2 || y >= h - 2;
        if border {
            Rgba([28, 63, 118, 255])
        } else if x < 48 {
            // Left emblem block
            let diag = (x as i32 - y as i32).abs() < 6;
            if diag {
                Rgba([255, 255, 255, 255])
            } else {
                Rgba([37, 99, 235, 255])
            }
        } else {
            // Subtle horizontal stripe banner
            if (14..=18).contains(&y) || (28..=31).contains(&y) {
                Rgba([30, 58, 138, 255])
            } else {
                Rgba([241, 245, 249, 255])
            }
        }
    });
    let mut png_bytes = Vec::new();
    img.write_to(&mut Cursor::new(&mut png_bytes), ImageFormat::Png)
        .ok()?;
    import_logo_bytes(&png_bytes).ok()
}

fn build_empty_sheet() -> Sheet {
    let mut fields = BTreeMap::new();
    fields.insert("title".to_owned(), String::new());
    fields.insert("code".to_owned(), String::new());
    let flow = Flow {
        id: "sheet-1".to_owned(),
        template: "sop".to_owned(),
        fields,
        logo: None,
        logo_scale_pct: None,
        title_style: TextStyle::default(),
        code_style: TextStyle::default(),
        page_breaks: None,
        spacing: LayoutSpacing {
            left_margin: Some(MIN_MARGIN_SPACING),
            right_margin: Some(MIN_MARGIN_SPACING),
            ..LayoutSpacing::default()
        },
        lanes: vec![Lane {
            id: "l0".to_owned(),
            name: "Operations".to_owned(),
            style: TextStyle::default(),
        }],
        steps: Vec::new(),
        lines: Vec::new(),
    };
    Sheet {
        id: "sheet-1".to_owned(),
        name: "Empty".to_owned(),
        flow,
    }
}

fn build_single_item_sheet(logo: Option<FlowLogo>) -> Sheet {
    let mut fields = BTreeMap::new();
    fields.insert("title".to_owned(), "IT Intake".to_owned());
    fields.insert("code".to_owned(), "OP-07.03.03.02.D-REV-14".to_owned());
    let flow = Flow {
        id: "sheet-2".to_owned(),
        template: "sop".to_owned(),
        fields,
        logo,
        logo_scale_pct: Some(MAX_LOGO_SCALE_PCT),
        title_style: TextStyle::default(),
        code_style: TextStyle::default(),
        page_breaks: None,
        spacing: LayoutSpacing::default(),
        lanes: vec![Lane {
            id: "l0".to_owned(),
            name: "IT".to_owned(),
            style: TextStyle::default(),
        }],
        steps: vec![make_step("s1", "1", StepKind::Process, "OK", 0, 0, 0, None)],
        lines: Vec::new(),
    };
    Sheet {
        id: "sheet-2".to_owned(),
        name: "A".to_owned(),
        flow,
    }
}

fn build_typography_stress_sheet(logo: Option<FlowLogo>) -> Sheet {
    use DocumentStyle::{Multiple, Single};
    use Side::{Bottom, Left, Right, Top};
    use StepKind::{Decision, End, Process, Start, Subprocess};

    let mut fields = BTreeMap::new();
    fields.insert(
        "title".to_owned(),
        "Global Procurement, Treasury & Vendor Risk Settlement (< Rp 12.500.000 & > Tier-2) - Wiśniewska's \"Audit\" Review SOP"
            .to_owned(),
    );
    fields.insert(
        "code".to_owned(),
        "SOP-FIN-TREASURY-2026-REV14-APAC".to_owned(),
    );
    fields.insert("version".to_owned(), "14.2".to_owned());

    let lanes = vec![
        Lane {
            id: "l0".to_owned(),
            name: "Governance, Risk Management, Internal Audit & Compliance Department".to_owned(),
            style: TextStyle {
                font: Some("Bahnschrift SemiBold SemiCondensed".to_owned()),
                size: Some(11),
                bold: Some(true),
            },
        },
        Lane {
            id: "l1".to_owned(),
            name: "Benachrichtigungseinstellungen".to_owned(),
            style: TextStyle::default(),
        },
        Lane {
            id: "l2".to_owned(),
            name: "IT".to_owned(),
            style: TextStyle::default(),
        },
        Lane {
            id: "l3".to_owned(),
            name: "Treasury & Settlement Operations".to_owned(),
            style: TextStyle::default(),
        },
        Lane {
            id: "l4".to_owned(),
            name: "Tax".to_owned(),
            style: TextStyle::default(),
        },
        Lane {
            id: "l5".to_owned(),
            name: "Legal".to_owned(),
            style: TextStyle::default(),
        },
    ];

    let mut s1 = make_step("s1", "", Start, "Start (< Rp 12.500.000)", 0, 0, 0, None);
    s1.style = TextStyle {
        font: Some("Bahnschrift SemiBold SemiCondensed".to_owned()),
        size: Some(8),
        bold: Some(false),
    };

    let mut s2 = make_step(
        "s2",
        "1",
        Process,
        "Verify vendor onboarding package, tax ID, beneficial ownership register & sanctions screening results submitted by A. Wiśniewska for thresholds < Rp 12.500.000 & > Tier-2",
        0,
        0,
        1,
        Some(
            "• Vendor Risk Questionnaire\n• Tax Clearance Certificate\n• Board Resolution (< Rp 12.500.000)\n• Signed KYC & AML Attestation",
        ),
    );
    s2.document_style = Multiple;

    // 2-lane spanning step (l0..=l1)
    let mut s3 = make_step(
        "s3",
        "2",
        Subprocess,
        "Joint Governance & Benachrichtigungseinstellungen Escalation Workflow: synchronize policy alert thresholds, approval matrix & audit trail across ERP & Treasury",
        0,
        0,
        2,
        Some("Consolidated Quarterly Intercompany Settlement & Reconciliation Ledger"),
    );
    s3.end_lane = Some("l1".to_owned());
    s3.document_style = Single;

    // Extreme 36px typography on a decision step
    let mut s4 = make_step(
        "s4",
        "3",
        Decision,
        "Exposure < Rp 12.500.000 & Compliant?",
        2,
        0,
        3,
        None,
    );
    s4.style = TextStyle {
        font: Some("Bahnschrift SemiBold SemiCondensed".to_owned()),
        size: Some(36),
        bold: Some(true),
    };

    // Stacked second track in lane 0 to exercise row_gaps and crossing rework loop
    let s5 = make_step(
        "s5",
        "4",
        Process,
        "Issue structured deficiency notice & request revised supplier quotation, withholding tax form & signed commercial addendum from procurement lead",
        0,
        1,
        3,
        Some("Deficiency Notice & Revision Tracker"),
    );

    // 4-lane spanning step (l2..=l5)
    let mut s6 = make_step(
        "s6",
        "5",
        Process,
        "Execute cross-functional IT, Treasury, Tax & Legal pre-settlement sign-off: validate SWIFT payment rails, VAT/WHT treaty codes, contract indemnity & SLA compliance",
        2,
        0,
        4,
        Some(
            "• IT Security Sign-Off\n• Treasury Liquidity Check\n• Tax WHT Calculation\n• Legal Contract Clearance",
        ),
    );
    s6.end_lane = Some("l5".to_owned());
    s6.document_style = Multiple;

    let mut s7 = make_step(
        "s7",
        "6",
        Decision,
        "Treasury & Legal Final Release Approved (< Rp 12.500.000)?",
        3,
        0,
        5,
        None,
    );
    s7.style = TextStyle {
        font: None,
        size: Some(8),
        bold: Some(true),
    };

    let s8 = make_step(
        "s8",
        "7",
        Subprocess,
        "Trigger emergency Legal & Compliance exception review committee for disputed indemnity clauses & cross-border currency controls",
        5,
        0,
        5,
        Some("Exception Committee Charter & Minutes"),
    );

    let s9 = make_step(
        "s9",
        "8",
        Process,
        "Release bank payment instruction, post general ledger settlement journal & distribute remittance advice to A. Wiśniewska & vendor finance contact",
        3,
        0,
        6,
        Some("Remittance Advice & GL Voucher"),
    );

    let s10 = make_step("s10", "", End, "End", 0, 0, 7, None);

    let mut l_bend = make_line(
        "e5",
        "s4",
        Some(Top),
        "s5",
        Some(Bottom),
        Some("Unfavorable to Org - Revision Required"),
    );
    l_bend.via = vec![Waypoint::new(620, 310)];

    let lines = vec![
        make_line("e1", "s1", None, "s2", None, None),
        make_line("e2", "s2", None, "s3", None, Some("Risk > Tier-1 & < Cap")),
        make_line("e3", "s3", Some(Right), "s4", Some(Left), None),
        make_line(
            "e4",
            "s4",
            Some(Right),
            "s6",
            Some(Left),
            Some("Approved (< Rp 12.500.000)\nProceed to Settlement"),
        ),
        l_bend,
        make_line("e6", "s5", Some(Left), "s2", Some(Bottom), Some("Resubmit")),
        make_line("e7", "s6", Some(Right), "s7", Some(Left), None),
        make_line(
            "e8",
            "s7",
            Some(Bottom),
            "s8",
            Some(Top),
            Some("Unfavorable to Org - Revision Required"),
        ),
        make_line(
            "e9",
            "s8",
            Some(Left),
            "s2",
            Some(Left),
            Some("Return to Governance"),
        ),
        make_line(
            "e10",
            "s7",
            Some(Right),
            "s9",
            Some(Left),
            Some("Approved\nRelease"),
        ),
        make_line("e11", "s9", Some(Right), "s10", Some(Bottom), None),
        // Additional cross-lane connector to guarantee crossing hops
        make_line(
            "e12",
            "s3",
            Some(Bottom),
            "s8",
            Some(Left),
            Some("Audit Copy"),
        ),
    ];

    let mut col_gaps = BTreeMap::new();
    col_gaps.insert(2, MAX_HORIZONTAL_SPACING);
    col_gaps.insert(4, MIN_HORIZONTAL_SPACING);
    let mut l0_row_gaps = BTreeMap::new();
    l0_row_gaps.insert(0, MAX_VERTICAL_SPACING);
    let mut row_gaps = BTreeMap::new();
    row_gaps.insert("l0".to_owned(), l0_row_gaps);

    let flow = Flow {
        id: "sheet-3".to_owned(),
        template: "sop".to_owned(),
        fields,
        logo,
        logo_scale_pct: Some(MIN_LOGO_SCALE_PCT),
        title_style: TextStyle {
            font: Some("Bahnschrift SemiBold SemiCondensed".to_owned()),
            size: Some(20),
            bold: Some(true),
        },
        code_style: TextStyle {
            font: Some("Bahnschrift SemiBold SemiCondensed".to_owned()),
            size: Some(14),
            bold: Some(true),
        },
        page_breaks: None,
        spacing: LayoutSpacing {
            horizontal: Some(48),
            vertical: Some(MIN_VERTICAL_SPACING),
            left_margin: Some(MIN_MARGIN_SPACING),
            right_margin: Some(MAX_MARGIN_SPACING),
            col_gaps,
            row_gaps,
        },
        lanes,
        steps: vec![s1, s2, s3, s4, s5, s6, s7, s8, s9, s10],
        lines,
    };

    Sheet {
        id: "sheet-3".to_owned(),
        name: "Typography & Overflow Stress".to_owned(),
        flow,
    }
}

fn build_dense_multipage_sheet() -> Sheet {
    use Side::{Bottom, Left, Right, Top};
    use StepKind::{Decision, End, Process, Start, Subprocess};

    let mut fields = BTreeMap::new();
    fields.insert(
        "title".to_owned(),
        "End-to-End Regional Supply Chain, Customs & Financial Close Procedure".to_owned(),
    );
    fields.insert("code".to_owned(), "SOP-SCM-CLOSE-32COL".to_owned());
    fields.insert("version".to_owned(), "3.0".to_owned());

    let lane_names = [
        "Customer Intake",
        "Order Operations",
        "Warehouse & Customs",
        "Quality & Compliance",
        "Finance & Treasury",
        "Executive Sign-Off",
    ];
    let lanes: Vec<Lane> = lane_names
        .iter()
        .enumerate()
        .map(|(i, &name)| Lane {
            id: format!("l{i}"),
            name: name.to_owned(),
            style: TextStyle::default(),
        })
        .collect();

    // 32 columns (0..=31): primary spine across 6 lanes + parallel exception steps to generate
    // multiple forward and return page-crossing connectors (OPC badges A..H+).
    let mut steps: Vec<Step> = Vec::with_capacity(42);
    let mut lines: Vec<Line> = Vec::with_capacity(50);

    let mut step_num = 1_u32;
    let mut line_num = 1_u32;
    let mut prev_main_id = String::new();

    for col in 0_u16..32 {
        let id = format!("m{col}");
        let lane = (usize::from(col) * 5 / 32).min(5);
        let (kind, num, text, doc) = if col == 0 {
            (Start, String::new(), "Start".to_owned(), None)
        } else if col == 31 {
            (End, String::new(), "End".to_owned(), None)
        } else if col % 5 == 0 {
            let n = step_num.to_string();
            step_num += 1;
            (Decision, n, format!("Gate {col}: Controls Verified?"), None)
        } else if col % 7 == 0 {
            let n = step_num.to_string();
            step_num += 1;
            (
                Subprocess,
                n,
                format!("Run Sub-Ledger Batch {col}"),
                Some("Batch Control Log"),
            )
        } else {
            let n = step_num.to_string();
            step_num += 1;
            (
                Process,
                n,
                format!("Process Stage {col} Controls"),
                if col % 6 == 2 {
                    Some("Stage Verification Sheet")
                } else {
                    None
                },
            )
        };
        steps.push(make_step(&id, &num, kind, &text, lane, 0, col, doc));
        if !prev_main_id.is_empty() {
            let lid = format!("ml{line_num}");
            line_num += 1;
            let lbl = if col % 5 == 1 && col > 1 {
                Some("Yes")
            } else {
                None
            };
            lines.push(make_line(&lid, &prev_main_id, None, &id, None, lbl));
        }
        prev_main_id = id;
    }

    // Add parallel compliance/audit steps on alternate lanes near each page break (6, 12, 18, 24)
    // and cross-page forward + return connectors to exercise OPC badges A..H+ across 5 pages.
    let cross_pairs: &[(u16, usize, u16, usize, &str)] = &[
        (4, 3, 7, 3, "Audit Feed"),
        (5, 4, 8, 4, "Ledger Sync"),
        (10, 4, 13, 4, "Customs Hold"),
        (11, 5, 14, 5, "Exec Notice"),
        (16, 0, 19, 0, "Client Update"),
        (17, 4, 20, 4, "FX Hedge"),
        (22, 1, 25, 1, "Dispatch OK"),
        (23, 5, 26, 5, "Final Audit"),
    ];

    for (idx, &(c1, l1, c2, l2, lbl)) in cross_pairs.iter().enumerate() {
        let a_id = format!("x{idx}a");
        let b_id = format!("x{idx}b");
        let na = step_num.to_string();
        step_num += 1;
        let nb = step_num.to_string();
        step_num += 1;
        steps.push(make_step(
            &a_id,
            &na,
            Process,
            &format!("Prepare {lbl}"),
            l1,
            0,
            c1,
            None,
        ));
        steps.push(make_step(
            &b_id,
            &nb,
            Process,
            &format!("Reconcile {lbl}"),
            l2,
            0,
            c2,
            None,
        ));
        let main_src = format!("m{c1}");
        let main_dst = format!("m{c2}");
        lines.push(make_line(
            &format!("xl{line_num}"),
            &main_src,
            Some(Bottom),
            &a_id,
            Some(Top),
            None,
        ));
        line_num += 1;
        lines.push(make_line(
            &format!("xl{line_num}"),
            &a_id,
            Some(Right),
            &b_id,
            Some(Left),
            Some(lbl),
        ));
        line_num += 1;
        lines.push(make_line(
            &format!("xl{line_num}"),
            &b_id,
            Some(Top),
            &main_dst,
            Some(Bottom),
            None,
        ));
        line_num += 1;
    }

    // Add two return-flow edges crossing page breaks backward (right-to-left OPCs).
    lines.push(make_line(
        &format!("rl{line_num}"),
        "m10",
        Some(Top),
        "m4",
        Some(Top),
        Some("Rework"),
    ));
    line_num += 1;
    lines.push(make_line(
        &format!("rl{line_num}"),
        "m20",
        Some(Top),
        "m14",
        Some(Top),
        Some("Retry"),
    ));

    let flow = Flow {
        id: "sheet-4".to_owned(),
        template: "sop".to_owned(),
        fields,
        logo: None,
        logo_scale_pct: None,
        title_style: TextStyle::default(),
        code_style: TextStyle::default(),
        page_breaks: Some(vec![6, 12, 18, 24]),
        spacing: LayoutSpacing::default(),
        lanes,
        steps,
        lines,
    };

    Sheet {
        id: "sheet-4".to_owned(),
        name: "Dense Multi-Page Operations".to_owned(),
        flow,
    }
}

fn build_overflow_tab_sheet(id: &str, name: &str, code: &str, lane: &str) -> Sheet {
    let mut fields = BTreeMap::new();
    fields.insert("title".to_owned(), name.to_owned());
    fields.insert("code".to_owned(), code.to_owned());
    let flow = Flow {
        id: id.to_owned(),
        template: "sop".to_owned(),
        fields,
        logo: None,
        logo_scale_pct: None,
        title_style: TextStyle::default(),
        code_style: TextStyle::default(),
        page_breaks: None,
        spacing: LayoutSpacing::default(),
        lanes: vec![Lane {
            id: "l0".to_owned(),
            name: lane.to_owned(),
            style: TextStyle::default(),
        }],
        steps: vec![
            make_step("s1", "", StepKind::Start, "Start", 0, 0, 0, None),
            make_step(
                "s2",
                "1",
                StepKind::Process,
                &format!("Execute {name}"),
                0,
                0,
                1,
                None,
            ),
            make_step("s3", "", StepKind::End, "End", 0, 0, 2, None),
        ],
        lines: vec![
            make_line("e1", "s1", None, "s2", None, None),
            make_line("e2", "s2", None, "s3", None, None),
        ],
    };
    Sheet {
        id: id.to_owned(),
        name: name.to_owned(),
        flow,
    }
}

/// Realistic 12-sheet worst-case stress workbook for UI visual inspection and export guardrails.
pub fn worst_case_workbook() -> Workbook {
    let logo = panoramic_test_logo();
    let sheets = vec![
        build_empty_sheet(),
        build_single_item_sheet(logo.clone()),
        build_typography_stress_sheet(logo),
        build_dense_multipage_sheet(),
        build_overflow_tab_sheet(
            "sheet-5",
            "Enterprise Procurement Governance & Audit Controls",
            "OP-07.03.00",
            "Governance",
        ),
        build_overflow_tab_sheet(
            "sheet-6",
            "OP-07.03 Procurement - Intake",
            "OP-07.03.01",
            "Procurement",
        ),
        build_overflow_tab_sheet(
            "sheet-7",
            "OP-07.03 Procurement - Validation",
            "OP-07.03.02",
            "Procurement",
        ),
        build_overflow_tab_sheet(
            "sheet-8",
            "OP-07.03 Procurement - Approval",
            "OP-07.03.03",
            "Finance",
        ),
        build_overflow_tab_sheet(
            "sheet-9",
            "OP-07.03 Procurement - Settlement",
            "OP-07.03.04",
            "Treasury",
        ),
        build_overflow_tab_sheet(
            "sheet-10",
            "OP-07.03 Procurement - Archiving",
            "OP-07.03.05",
            "Compliance",
        ),
        build_overflow_tab_sheet(
            "sheet-11",
            "Treasury Exception Escalation",
            "OP-07.04.01",
            "Treasury",
        ),
        build_overflow_tab_sheet(
            "sheet-12",
            "Appendix B - Control Matrix",
            "OP-07.09.00",
            "Internal Audit",
        ),
    ];
    Workbook {
        sheets,
        active_sheet: 2,
    }
}
