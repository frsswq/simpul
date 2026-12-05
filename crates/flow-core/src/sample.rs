//! Non-confidential sample flowchart matching `web/src/model/sample.ts`.

use std::collections::BTreeMap;

use crate::edits::LANE_BOTTOM_PADDING;
use crate::geometry::step_visual_bottom;
use crate::model::{End, Flow, Lane, Line, Side, Step, StepKind};
use crate::template::SOP_TEMPLATE;

const LANE: f64 = SOP_TEMPLATE.frame.lane_height;
const TOP: f64 = SOP_TEMPLATE.frame.title_height + SOP_TEMPLATE.frame.gap;

#[allow(clippy::too_many_arguments)]
fn make_step(
    id: &str,
    number: &str,
    kind: StepKind,
    text: &str,
    lane: usize,
    lane_top: f64,
    x: f64,
    document: Option<&str>,
) -> Step {
    let (width, height) = kind.default_size();
    Step {
        id: id.to_owned(),
        number: number.to_owned(),
        kind,
        text: text.to_owned(),
        lane: format!("l{lane}"),
        x,
        y: lane_top + (LANE - height) / 2.0,
        width,
        height,
        document: document.map(ToOwned::to_owned),
        pinned: false,
    }
}

fn lane_height_for(lane_top: f64, steps: &[Step]) -> f64 {
    let mut height = LANE;
    for step in steps {
        let needed = (step_visual_bottom(step) - lane_top + LANE_BOTTOM_PADDING).ceil();
        height = height.max(needed);
    }
    height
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

    let l0_top = TOP;
    let l0_steps = vec![
        make_step("1", "", StepKind::Start, "Start", 0, l0_top, 160.0, None),
        make_step(
            "2",
            "1",
            StepKind::Process,
            "Prepare request",
            0,
            l0_top,
            300.0,
            Some("Request form"),
        ),
    ];
    let l0_height = lane_height_for(l0_top, &l0_steps);

    let l1_top = l0_top + l0_height;
    let l1_steps = vec![
        make_step(
            "3",
            "2",
            StepKind::Process,
            "Review request",
            1,
            l1_top,
            480.0,
            None,
        ),
        make_step(
            "4",
            "3",
            StepKind::Decision,
            "Complete?",
            1,
            l1_top,
            680.0,
            None,
        ),
    ];
    let l1_height = lane_height_for(l1_top, &l1_steps);

    let l2_top = l1_top + l1_height;
    let l2_steps = vec![
        make_step(
            "5",
            "4",
            StepKind::Process,
            "Approve request",
            2,
            l2_top,
            880.0,
            Some("Approval memo"),
        ),
        make_step("6", "", StepKind::End, "End", 2, l2_top, 1080.0, None),
    ];
    let l2_height = lane_height_for(l2_top, &l2_steps);

    let mut steps = Vec::with_capacity(l0_steps.len() + l1_steps.len() + l2_steps.len());
    steps.extend(l0_steps);
    steps.extend(l1_steps);
    steps.extend(l2_steps);

    Flow {
        id: "sample".to_owned(),
        template: "sop".to_owned(),
        fields,
        lanes: vec![
            Lane {
                id: "l0".to_owned(),
                name: "Requester".to_owned(),
                height: l0_height,
            },
            Lane {
                id: "l1".to_owned(),
                name: "Reviewer".to_owned(),
                height: l1_height,
            },
            Lane {
                id: "l2".to_owned(),
                name: "Approver".to_owned(),
                height: l2_height,
            },
        ],
        steps,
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
