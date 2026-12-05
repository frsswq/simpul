//! Pure Rust swimlane flowchart model, layout, orthogonal routing, crossing hops,
//! undo/redo history, and `.json`/`.drawio`/`.vsdx` import/export.

pub mod edits;
pub mod export;
pub mod geometry;
pub mod history;
pub mod hops;
pub mod logo;
pub mod model;
pub mod parse;
pub mod route;
pub mod sample;
pub mod style;
pub mod svg_path;
pub mod template;

pub use edits::{
    add_lane, add_line, add_step, best_sides_between, connect_toward, insert_lane_at, lane_at,
    min_lane_height, move_lane, move_step, move_steps, new_flow, next_step_id, quick_add,
    reconnect_line, remove_items, remove_lane, rename_lane, renumber, reorder_lane,
    reorient_unpinned_lines, resize_lane, resize_step, set_bends, set_document, set_field,
    set_label, set_lanes, step_toward, toggle_step_number, unpin, update_step_kind,
    update_step_number, update_step_text,
};
pub use export::drawio::{read_drawio, write_drawio};
pub use export::render::{RenderError, write_pdf, write_png, write_svg};
pub use export::vsdx::{STARTER_VSDX, VsdxError, read_vsdx, write_vsdx, write_vsdx_with_starter};
pub use geometry::{
    Frame, LaneBox, document_box, end_point, frame_of, line_label_point, line_path, logo_place,
    nearest_side, number_box, route_all_lines, shows_number, step_by_id, step_visual_bottom,
};
pub use history::{DEFAULT_COALESCE_WINDOW, History};
pub use hops::{HOP_RADIUS, Hop, line_hops, svg_path_with_hops};
pub use logo::{Logo, BRAND_LOGO, logo_svg};
pub use model::{End, Flow, Lane, Line, Point, Rect, Side, Step, StepKind};
pub use parse::{FlowError, load_flow_bytes, parse_flow_json, write_flow_json};
pub use route::{
    OccupiedSegment, STUB, orthogonal_path, path_through, route_orthogonal_avoiding, simplify,
};
pub use sample::sample_flow;
pub use template::{FrameSpec, SOP_TEMPLATE, Template, TemplateField, template_for};
