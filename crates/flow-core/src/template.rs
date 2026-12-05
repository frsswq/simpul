//! Flowchart template definitions (title bar, logo box, code box, default lanes).

use crate::logo::{Logo, BRAND_LOGO};

#[derive(Debug, Clone, Copy)]
pub struct TemplateField {
    pub key: &'static str,
    pub label: &'static str,
}

#[derive(Debug, Clone, Copy)]
pub struct FrameSpec {
    pub title_height: f64,
    pub logo_width: f64,
    pub code_width: f64,
    /// Space between the title bar and the first lane.
    pub gap: f64,
    pub lane_header_width: f64,
    pub lane_height: f64,
    /// Space to the right of the rightmost step or line.
    pub margin: f64,
}

#[derive(Debug, Clone, Copy)]
pub struct Template {
    pub id: &'static str,
    pub name: &'static str,
    pub fields: &'static [TemplateField],
    pub title_field: &'static str,
    pub code_field: &'static str,
    pub default_lanes: &'static [&'static str],
    pub logo: Logo,
    pub frame: FrameSpec,
}

pub const SOP_TEMPLATE: Template = Template {
    id: "sop",
    name: "SOP flowchart",
    fields: &[
        TemplateField {
            key: "title",
            label: "Title",
        },
        TemplateField {
            key: "code",
            label: "Code",
        },
        TemplateField {
            key: "version",
            label: "Version",
        },
    ],
    title_field: "title",
    code_field: "code",
    default_lanes: &["Requester", "Reviewer", "Approver"],
    logo: BRAND_LOGO,
    frame: FrameSpec {
        title_height: 52.0,
        logo_width: 128.0,
        code_width: 160.0,
        gap: 12.0,
        lane_header_width: 128.0,
        lane_height: 150.0,
        margin: 60.0,
    },
};

pub fn template_for(_id: &str) -> &'static Template {
    &SOP_TEMPLATE
}
