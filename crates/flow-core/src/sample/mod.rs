//! Non-confidential sample flowcharts using the strict swimlane-column grid model.

mod large;
mod worst_case;

use std::collections::BTreeMap;

pub use self::large::{large_sample_flow, large_sample_workbook};
pub use self::worst_case::worst_case_workbook;
use crate::model::{
    DocumentStyle, End, Flow, Lane, LayoutSpacing, Line, Side, Step, StepKind, TextStyle,
};

pub(super) fn make_step(
    id: &str,
    number: &str,
    kind: StepKind,
    text: &str,
    lane: usize,
    track: u16,
    col: u16,
    document: Option<&str>,
) -> Step {
    Step {
        id: id.to_owned(),
        number: number.to_owned(),
        kind,
        text: text.to_owned(),
        lane: format!("l{lane}"),
        end_lane: None,
        track,
        end_track: None,
        col,
        document: document.map(ToOwned::to_owned),
        document_style: DocumentStyle::Single,
        style: TextStyle::default(),
    }
}

pub(super) fn make_line(
    id: &str,
    from_step: &str,
    from_side: Option<Side>,
    to_step: &str,
    to_side: Option<Side>,
    label: Option<&str>,
) -> Line {
    Line {
        id: id.to_owned(),
        from: End {
            step: from_step.to_owned(),
            side: from_side,
            anchor: None,
        },
        to: End {
            step: to_step.to_owned(),
            side: to_side,
            anchor: None,
        },
        label: label.map(ToOwned::to_owned),
        label_offset: None,
        via: Vec::new(),
        style: TextStyle::default(),
    }
}

/// Request-review sample flowchart with a rework loop, two documents, and line labels.
pub fn sample_flow() -> Flow {
    let mut fields = BTreeMap::new();
    fields.insert("title".to_owned(), "Request Review".to_owned());
    fields.insert("code".to_owned(), "SOP-01.02.03".to_owned());
    fields.insert("version".to_owned(), "1.0".to_owned());

    let steps = vec![
        make_step("1", "", StepKind::Start, "Start", 0, 0, 0, None),
        make_step(
            "2",
            "1",
            StepKind::Process,
            "Prepare request",
            0,
            0,
            1,
            Some("Request form"),
        ),
        make_step("3", "2", StepKind::Process, "Review request", 1, 0, 2, None),
        make_step("4", "3", StepKind::Decision, "Complete?", 1, 0, 3, None),
        make_step(
            "5",
            "4",
            StepKind::Process,
            "Approve request",
            2,
            0,
            4,
            Some("Approval memo"),
        ),
        make_step("6", "", StepKind::End, "End", 2, 0, 5, None),
    ];

    Flow {
        id: "sample".to_owned(),
        template: "sop".to_owned(),
        fields,
        logo: None,
        logo_scale_pct: None,
        title_style: TextStyle::default(),
        code_style: TextStyle::default(),
        page_breaks: None,
        spacing: LayoutSpacing::default(),
        lanes: vec![
            Lane {
                id: "l0".to_owned(),
                name: "Requester".to_owned(),
                style: TextStyle::default(),
            },
            Lane {
                id: "l1".to_owned(),
                name: "Reviewer".to_owned(),
                style: TextStyle::default(),
            },
            Lane {
                id: "l2".to_owned(),
                name: "Approver".to_owned(),
                style: TextStyle::default(),
            },
        ],
        steps,
        lines: vec![
            make_line("a", "1", None, "2", None, None),
            make_line("b", "2", None, "3", None, None),
            make_line("c", "3", None, "4", None, None),
            make_line(
                "d",
                "4",
                Some(Side::Bottom),
                "5",
                Some(Side::Left),
                Some("Yes"),
            ),
            make_line("e", "4", Some(Side::Top), "2", Some(Side::Top), Some("No")),
            make_line("f", "5", None, "6", None, None),
        ],
    }
}
