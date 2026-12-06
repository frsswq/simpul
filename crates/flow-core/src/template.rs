//! SOP swimlane flowchart template definition (title bar, logo box, code box, default lanes).

#[derive(Debug, Clone, Copy)]
pub struct FrameSpec {
    pub title_height: f64,
    pub logo_width: f64,
    pub code_width: f64,
    /// Space between the title bar and the first lane.
    pub gap: f64,
    pub lane_header_width: f64,
    pub lane_height: f64,
}

#[derive(Debug, Clone, Copy)]
pub struct Template {
    pub id: &'static str,
    pub name: &'static str,
    pub title_field: &'static str,
    pub code_field: &'static str,
    pub default_lanes: &'static [&'static str],
    pub frame: FrameSpec,
}

pub const SOP_TEMPLATE: Template = Template {
    id: "sop",
    name: "SOP flowchart",
    title_field: "title",
    code_field: "code",
    default_lanes: &["Requester", "Reviewer", "Approver"],
    frame: FrameSpec {
        title_height: 52.0,
        logo_width: 128.0,
        code_width: 160.0,
        gap: 12.0,
        lane_header_width: 128.0,
        lane_height: 150.0,
    },
};
