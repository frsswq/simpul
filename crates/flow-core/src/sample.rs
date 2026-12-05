//! Non-confidential sample flowchart matching `web/src/model/sample.ts`.

use std::collections::BTreeMap;

use crate::model::{End, Flow, Lane, Line, Side, Step, StepKind};

const LANE: f64 = 150.0;
const TOP: f64 = 64.0;

fn make_step(
    id: &str,
    kind: StepKind,
    text: &str,
    lane: usize,
    x: f64,
    document: Option<&str>,
) -> Step {
    let (width, height) = kind.default_size();
    Step {
        id: id.to_owned(),
        number: if kind == StepKind::Process {
            id.to_owned()
        } else {
            String::new()
        },
        kind,
        text: text.to_owned(),
        lane: format!("l{lane}"),
        x,
        y: TOP + (lane as f64) * LANE + (LANE - height) / 2.0,
        width,
        height,
        document: document.map(ToOwned::to_owned),
        pinned: false,
    }
}

fn make_line(
    id: &str,
    from_step: &str,
    from_side: Side,
    to_step: &str,
    to_side: Side,
    label: Option<&str>,
) -> Line {
    Line {
        id: id.to_owned(),
        from: End {
            step: from_step.to_owned(),
            side: from_side,
            at: 0.5,
        },
        to: End {
            step: to_step.to_owned(),
            side: to_side,
            at: 0.5,
        },
        label: label.map(ToOwned::to_owned),
        via: Vec::new(),
        pinned: false,
    }
}

/// Request-review sample flowchart with a loop back, two documents, and line labels.
pub fn sample_flow() -> Flow {
    let mut fields = BTreeMap::new();
    fields.insert("title".to_owned(), "Request Review".to_owned());
    fields.insert("code".to_owned(), "SOP-01.02.03".to_owned());
    fields.insert("version".to_owned(), "1.0".to_owned());

    Flow {
        id: "sample".to_owned(),
        template: "sop".to_owned(),
        fields,
        lanes: vec![
            Lane {
                id: "l0".to_owned(),
                name: "Requester".to_owned(),
                height: LANE,
            },
            Lane {
                id: "l1".to_owned(),
                name: "Reviewer".to_owned(),
                height: LANE,
            },
            Lane {
                id: "l2".to_owned(),
                name: "Approver".to_owned(),
                height: LANE,
            },
        ],
        steps: vec![
            make_step("1", StepKind::Start, "Start", 0, 160.0, None),
            make_step(
                "2",
                StepKind::Process,
                "Prepare request",
                0,
                300.0,
                Some("Request form"),
            ),
            make_step("3", StepKind::Process, "Review request", 1, 480.0, None),
            make_step("4", StepKind::Decision, "Complete?", 1, 680.0, None),
            make_step(
                "5",
                StepKind::Process,
                "Approve request",
                2,
                880.0,
                Some("Approval memo"),
            ),
            make_step("6", StepKind::End, "End", 2, 1080.0, None),
        ],
        lines: vec![
            make_line("a", "1", Side::Right, "2", Side::Left, None),
            make_line("b", "2", Side::Bottom, "3", Side::Left, None),
            make_line("c", "3", Side::Right, "4", Side::Left, None),
            make_line("d", "4", Side::Bottom, "5", Side::Left, Some("Yes")),
            make_line("e", "4", Side::Top, "2", Side::Top, Some("No")),
            make_line("f", "5", Side::Right, "6", Side::Left, None),
        ],
    }
}
