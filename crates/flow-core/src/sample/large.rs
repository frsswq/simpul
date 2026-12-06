//! Dense synthetic multi-lane, multi-page, and multi-sheet SOP fixtures for
//! layout, routing, export, and visual verification.

use std::collections::BTreeMap;

use super::{make_line, make_step};
use crate::model::{
    DocumentStyle, Flow, Lane, LayoutSpacing, Line, Side, Step, StepKind, TextStyle,
};
use crate::workbook::{Sheet, Workbook};

type StepSpec<'a> = (
    &'a str,
    &'a str,
    StepKind,
    &'a str,
    usize,
    u16,
    u16,
    Option<(&'a str, DocumentStyle)>,
);

type LineSpec<'a> = (
    &'a str,
    &'a str,
    Option<Side>,
    &'a str,
    Option<Side>,
    Option<&'a str>,
);

fn build_steps(specs: &[StepSpec<'_>]) -> Vec<Step> {
    specs
        .iter()
        .map(|&(id, num, kind, text, lane, track, col, doc)| {
            let mut step = make_step(id, num, kind, text, lane, track, col, None);
            if let Some((doc_text, doc_style)) = doc {
                step.document = Some(doc_text.to_owned());
                step.document_style = doc_style;
            }
            step
        })
        .collect()
}

fn build_lines(specs: &[LineSpec<'_>]) -> Vec<Line> {
    specs
        .iter()
        .map(|&(id, from, fs, to, ts, label)| make_line(id, from, fs, to, ts, label))
        .collect()
}

fn build_lanes(names: &[&str]) -> Vec<Lane> {
    names
        .iter()
        .enumerate()
        .map(|(idx, &name)| Lane {
            id: format!("l{idx}"),
            name: name.to_owned(),
            style: TextStyle::default(),
        })
        .collect()
}

/// Dense synthetic 6-lane, 32-step SOP fixture spanning 12 columns and stacked tracks,
/// with forward/rework connectors, crossing hops, single/multiple document callouts,
/// long wrapped header title/code, custom header typography, enlarged logo, per-gap
/// spacing overrides, and explicit multi-page print breaks.
pub fn large_sample_flow() -> Flow {
    use DocumentStyle::{Multiple, Single};
    use Side::{Bottom, Left, Right, Top};
    use StepKind::{Decision, End, Process, Start, Subprocess};

    let mut fields = BTreeMap::new();
    fields.insert(
        "title".to_owned(),
        "Enterprise Multi-Department Fulfillment, Quality Assurance, and Exception Settlement Process"
            .to_owned(),
    );
    fields.insert(
        "code".to_owned(),
        "SOP-ENT-OPS-2026-REV04-GLOBAL".to_owned(),
    );
    fields.insert("version".to_owned(), "4.0".to_owned());

    let step_specs: &[StepSpec<'_>] = &[
        // Lane 0: Customer Intake
        ("s1", "", Start, "Start", 0, 0, 0, None),
        (
            "s2",
            "1",
            Process,
            "Receive & log customer order package",
            0,
            0,
            1,
            Some(("Order Intake Form", Single)),
        ),
        (
            "s3",
            "2",
            Decision,
            "Required attachments complete?",
            0,
            0,
            2,
            None,
        ),
        (
            "s4",
            "3",
            Process,
            "Request missing customer details",
            0,
            1,
            2,
            None,
        ),
        (
            "s5",
            "27",
            Process,
            "Send shipment & invoice notice",
            0,
            0,
            10,
            None,
        ),
        ("s6", "", End, "End", 0, 0, 11, None),
        // Lane 1: Order Operations
        (
            "s7",
            "4",
            Process,
            "Validate SKU, contract pricing, and SLA tier",
            1,
            0,
            3,
            Some(("Order Validation Checklist", Multiple)),
        ),
        ("s8", "5", Decision, "Inventory allocated?", 1, 0, 4, None),
        (
            "s9",
            "6",
            Subprocess,
            "Trigger vendor backorder replenishment",
            1,
            1,
            4,
            None,
        ),
        (
            "s10",
            "7",
            Process,
            "Schedule regional dispatch wave",
            1,
            0,
            5,
            None,
        ),
        (
            "s11",
            "18",
            Process,
            "Reconcile exception & update ETA",
            1,
            1,
            7,
            None,
        ),
        (
            "s12",
            "24",
            Process,
            "Confirm delivery receipt & close ticket",
            1,
            0,
            9,
            None,
        ),
        // Lane 2: Warehouse & Logistics
        (
            "s13",
            "8",
            Process,
            "Pick items & scan serial lots",
            2,
            0,
            5,
            Some(("Pick & Pack Slip", Single)),
        ),
        (
            "s14",
            "9",
            Process,
            "Consolidate & apply hazard labels",
            2,
            0,
            6,
            None,
        ),
        (
            "s15",
            "10",
            Process,
            "Stage pallet at outbound dock",
            2,
            1,
            6,
            None,
        ),
        (
            "s16",
            "15",
            Process,
            "Re-pack & replace damaged carton",
            2,
            1,
            8,
            None,
        ),
        (
            "s17",
            "21",
            Subprocess,
            "Hand off freight to carrier & log BOL",
            2,
            0,
            8,
            Some(("Bill of Lading & Customs", Multiple)),
        ),
        (
            "s18",
            "23",
            Process,
            "Track transit milestones to POD",
            2,
            0,
            9,
            None,
        ),
        // Lane 3: Quality & Compliance
        (
            "s19",
            "11",
            Process,
            "Inspect batch seals & export docs",
            3,
            0,
            6,
            Some(("QA Inspection Report", Single)),
        ),
        (
            "s20",
            "12",
            Decision,
            "Passes QA & trade compliance?",
            3,
            0,
            7,
            None,
        ),
        (
            "s21",
            "13",
            Process,
            "Quarantine lot & log non-conformance",
            3,
            1,
            7,
            None,
        ),
        ("s22", "14", Decision, "Rework feasible?", 3, 1, 8, None),
        (
            "s23",
            "20",
            Process,
            "Issue compliance release certificate",
            3,
            0,
            8,
            None,
        ),
        (
            "s24",
            "25",
            Subprocess,
            "Archive batch traceability dossier",
            3,
            0,
            10,
            None,
        ),
        // Lane 4: Finance & Billing
        (
            "s25",
            "16",
            Process,
            "Run automated credit & sanctions check",
            4,
            0,
            3,
            None,
        ),
        (
            "s26",
            "17",
            Decision,
            "Within approved credit limit?",
            4,
            0,
            4,
            None,
        ),
        (
            "s27",
            "22",
            Process,
            "Generate tax invoice & revenue entry",
            4,
            0,
            9,
            Some(("Tax Invoice & Ledger Batch", Multiple)),
        ),
        (
            "s28",
            "26",
            Process,
            "Post settlement & reconcile AR",
            4,
            0,
            10,
            None,
        ),
        (
            "s29",
            "19",
            Process,
            "Record credit hold & notify ops",
            4,
            1,
            5,
            None,
        ),
        // Lane 5: Executive Review
        (
            "s30",
            "28",
            Process,
            "Review high-value override request",
            5,
            0,
            5,
            None,
        ),
        (
            "s31",
            "29",
            Decision,
            "Approve risk exception?",
            5,
            0,
            6,
            None,
        ),
        (
            "s32",
            "30",
            Process,
            "Sign executive waiver & log audit trail",
            5,
            0,
            7,
            Some(("Signed Risk Waiver", Single)),
        ),
    ];

    let line_specs: &[LineSpec<'_>] = &[
        ("e1", "s1", None, "s2", None, None),
        ("e2", "s2", None, "s3", None, None),
        ("e3", "s3", Some(Bottom), "s4", Some(Top), Some("No")),
        ("e4", "s4", Some(Left), "s2", Some(Bottom), Some("Resubmit")),
        ("e5", "s3", Some(Right), "s7", Some(Left), Some("Yes")),
        ("e6", "s7", Some(Bottom), "s25", Some(Top), None),
        ("e7", "s25", None, "s26", None, None),
        ("e8", "s26", Some(Right), "s8", Some(Bottom), Some("Yes")),
        ("e9", "s26", Some(Bottom), "s29", Some(Left), Some("No")),
        (
            "e10",
            "s29",
            Some(Bottom),
            "s30",
            Some(Top),
            Some("Escalate"),
        ),
        ("e11", "s30", None, "s31", None, None),
        ("e12", "s31", Some(Right), "s32", Some(Left), Some("Yes")),
        (
            "e13",
            "s32",
            Some(Top),
            "s10",
            Some(Bottom),
            Some("Cleared"),
        ),
        ("e14", "s31", Some(Top), "s11", Some(Bottom), Some("No")),
        ("e15", "s7", Some(Right), "s8", Some(Left), None),
        ("e16", "s8", Some(Bottom), "s9", Some(Top), Some("No")),
        (
            "e17",
            "s9",
            Some(Right),
            "s10",
            Some(Bottom),
            Some("Restocked"),
        ),
        ("e18", "s8", Some(Right), "s10", Some(Left), Some("Yes")),
        ("e19", "s10", Some(Bottom), "s13", Some(Top), None),
        ("e20", "s13", None, "s14", None, None),
        ("e21", "s14", Some(Bottom), "s15", Some(Top), None),
        ("e22", "s15", Some(Bottom), "s19", Some(Top), None),
        ("e23", "s19", None, "s20", None, None),
        ("e24", "s20", Some(Right), "s23", Some(Left), Some("Yes")),
        ("e25", "s20", Some(Bottom), "s21", Some(Top), Some("No")),
        ("e26", "s21", None, "s22", None, None),
        ("e27", "s22", Some(Top), "s16", Some(Bottom), Some("Yes")),
        ("e28", "s16", Some(Left), "s14", Some(Right), Some("Rework")),
        ("e29", "s22", Some(Left), "s11", Some(Right), Some("No")),
        ("e30", "s11", Some(Top), "s4", Some(Right), Some("Notify")),
        ("e31", "s23", Some(Top), "s17", Some(Bottom), None),
        ("e32", "s17", None, "s18", None, None),
        ("e33", "s18", Some(Top), "s12", Some(Bottom), None),
        ("e34", "s18", Some(Bottom), "s27", Some(Top), None),
        ("e35", "s27", None, "s28", None, None),
        ("e36", "s23", Some(Right), "s24", Some(Left), None),
        ("e37", "s12", Some(Right), "s5", Some(Left), None),
        ("e38", "s28", Some(Top), "s5", Some(Bottom), None),
        ("e39", "s5", None, "s6", None, None),
        ("e40", "s24", Some(Top), "s6", Some(Bottom), None),
    ];

    let mut col_gaps = BTreeMap::new();
    col_gaps.insert(4, 104);
    col_gaps.insert(7, 96);
    let mut row_gaps = BTreeMap::new();
    let mut l2_rows = BTreeMap::new();
    l2_rows.insert(0, 72);
    row_gaps.insert("l2".to_owned(), l2_rows);

    Flow {
        id: "large-sop".to_owned(),
        template: "sop".to_owned(),
        fields,
        logo: None,
        logo_scale_pct: Some(130),
        title_style: TextStyle {
            font: Some("Georgia".to_owned()),
            size: Some(20),
            bold: Some(true),
        },
        code_style: TextStyle {
            font: Some("Segoe UI".to_owned()),
            size: Some(12),
            bold: Some(true),
        },
        page_breaks: Some(vec![4, 8]),
        spacing: LayoutSpacing {
            horizontal: None,
            vertical: None,
            left_margin: None,
            right_margin: None,
            col_gaps,
            row_gaps,
        },
        lanes: build_lanes(&[
            "Customer Intake",
            "Order Operations",
            "Warehouse & Logistics",
            "Quality & Compliance",
            "Finance & Billing",
            "Executive Review",
        ]),
        steps: build_steps(step_specs),
        lines: build_lines(line_specs),
    }
}

/// Multi-sheet complex workbook fixture containing the 32-step primary fulfillment flow
/// plus a secondary 4-lane, 10-step returns & settlement sheet.
pub fn large_sample_workbook() -> Workbook {
    use DocumentStyle::Single;
    use Side::{Bottom, Left, Right, Top};
    use StepKind::{Decision, End, Process, Start};

    let mut fields = BTreeMap::new();
    fields.insert(
        "title".to_owned(),
        "Returns & Exception Settlement".to_owned(),
    );
    fields.insert("code".to_owned(), "SOP-ENT-RET-2026-REV02".to_owned());
    fields.insert("version".to_owned(), "2.0".to_owned());

    let returns_flow = Flow {
        id: "large-returns".to_owned(),
        template: "sop".to_owned(),
        fields,
        logo: None,
        logo_scale_pct: None,
        title_style: TextStyle::default(),
        code_style: TextStyle::default(),
        page_breaks: None,
        spacing: LayoutSpacing::default(),
        lanes: build_lanes(&["Support Desk", "Warehouse", "Quality", "Finance"]),
        steps: build_steps(&[
            ("r1", "", Start, "Start", 0, 0, 0, None),
            (
                "r2",
                "1",
                Process,
                "Issue RMA authorization",
                0,
                0,
                1,
                Some(("RMA Form", Single)),
            ),
            ("r3", "2", Process, "Receive returned parcel", 1, 0, 2, None),
            (
                "r4",
                "3",
                Process,
                "Evaluate defect root cause",
                2,
                0,
                3,
                None,
            ),
            ("r5", "4", Decision, "Eligible for credit?", 2, 0, 4, None),
            ("r6", "5", Process, "Restock or scrap unit", 1, 0, 5, None),
            (
                "r7",
                "6",
                Process,
                "Issue credit memo & refund",
                3,
                0,
                5,
                Some(("Credit Memo", Single)),
            ),
            (
                "r8",
                "7",
                Process,
                "Notify customer of denial",
                0,
                0,
                5,
                None,
            ),
            ("r9", "8", Process, "Close return case", 0, 0, 6, None),
            ("r10", "", End, "End", 0, 0, 7, None),
        ]),
        lines: build_lines(&[
            ("rl1", "r1", None, "r2", None, None),
            ("rl2", "r2", Some(Bottom), "r3", Some(Left), None),
            ("rl3", "r3", Some(Bottom), "r4", Some(Left), None),
            ("rl4", "r4", None, "r5", None, None),
            ("rl5", "r5", Some(Top), "r6", Some(Left), Some("Yes")),
            ("rl6", "r5", Some(Bottom), "r7", Some(Left), Some("Yes")),
            ("rl7", "r5", Some(Right), "r8", Some(Bottom), Some("No")),
            ("rl8", "r6", Some(Right), "r9", Some(Bottom), None),
            ("rl9", "r7", Some(Right), "r9", Some(Bottom), None),
            ("rl10", "r8", None, "r9", None, None),
            ("rl11", "r9", None, "r10", None, None),
        ]),
    };

    Workbook {
        sheets: vec![
            Sheet {
                id: "sheet-1".to_owned(),
                name: "Core Fulfillment".to_owned(),
                flow: large_sample_flow(),
            },
            Sheet {
                id: "sheet-2".to_owned(),
                name: "Returns & Exceptions".to_owned(),
                flow: returns_flow,
            },
        ],
        active_sheet: 0,
    }
}
