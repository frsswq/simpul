//! Pure Rust strict-grid swimlane flowchart model, deterministic layout, orthogonal routing,
//! crossing hops, undo/redo history, and `.vsdx`/`.drawio`/`.svg`/`.pdf`/`.png` I/O.

mod anchors;
mod audit;
mod edits;
mod export;
mod geometry;
mod header_layout;
mod history;
mod hops;
mod library;
mod line_label;
mod logo;
mod metrics;
mod model;
mod opc_layout;
mod outline;
mod pagination;
mod parse;
mod quantize;
mod route;
mod sample;
mod style;
mod template;
mod workbook;

pub use anchors::{
    ConnectionPort, anchor_permille_to_frac, end_point_step_at, nearest_multi_lane_edge_anchor,
    resolve_end_anchor_frac, step_connection_ports,
};
pub use audit::{AuditSeverity, FlowAudit, FlowDiagnostic, audit_flow};
pub use edits::{
    FlowClipboard, PastePlacement, TextStylePatch, add_lane, add_line, apply_text_style_to_code,
    apply_text_style_to_items, apply_text_style_to_lane, apply_text_style_to_title, chain_step,
    chain_step_same_lane, compact_grid, connect_toward, delete_column, drag_path_segment,
    duplicate_steps, enable_auto_page_breaks, expand_step_lane_span, expand_step_row_span,
    extract_clipboard, has_manual_routing, has_side_override, insert_column, insert_lane_at,
    move_page_break, move_step_to_lane, move_step_to_new_column, move_step_to_new_track,
    move_step_to_slot, move_steps_by_delta, new_flow, ordered_flow_rows, paste_clipboard,
    paste_clipboard_at, place_step, place_step_in_new_column, place_step_in_new_track,
    preview_line_sides, reconnect_line, remove_items, remove_lane, rename_lane, renumber,
    reorder_lane, reset_layout_spacing, reset_line_routing, reset_line_sides, reset_line_via,
    reset_page_breaks, resolve_all_line_sides, set_column_gap, set_document, set_document_style,
    set_field, set_label, set_lanes, set_layout_spacing, set_left_margin, set_line_anchors,
    set_line_label_offset, set_line_sides, set_line_via, set_logo, set_logo_scale_pct,
    set_page_breaks, set_right_margin, set_row_gap, set_step_end_lane, set_step_lane_span,
    set_step_row_span, step_at_slot, step_toward, swap_steps, toggle_page_break,
    toggle_step_number, update_step_kind, update_step_number, update_step_text, update_steps_kind,
};
pub use export::drawio::{read_drawio, write_drawio, write_workbook_drawio};
pub use export::jalur::write_jalur_json;
pub use export::render::{
    RenderError, write_pdf, write_pdf_paginated, write_png, write_svg, write_svg_pages,
    write_workbook_pdf,
};
pub use export::vsdx::{VsdxError, read_vsdx, write_vsdx, write_workbook_vsdx};
pub use geometry::{
    CELL_HEIGHT, CELL_WIDTH, ColumnBand, ComputedLayout, Frame, LaneBox, LaneLayout,
    document_box_rect, document_stack_back_rect, end_point_rect, frame_of, layout_flow,
    layout_flow_with_metrics, nearest_side_rect, number_box_rect, shows_number, step_by_id,
    step_visual_bottom_rect, step_visual_right_rect,
};
pub use header_layout::{
    HeaderLayoutMetrics, compute_header_metrics, fit_lane_header_lines, logo_fit_rect_scaled,
    wrap_connector_label,
};
pub use history::{DEFAULT_COALESCE_WINDOW, History};
pub use hops::{HOP_RADIUS, Hop, line_hops, line_hops_with_metrics, svg_path_with_hops};
pub use library::{
    DraftMeta, DraftRecord, DraftStore, LibraryError, MAX_DRAFTS, write_file_atomic,
};
pub use line_label::{estimate_line_label_box, label_overlaps_path, line_label_center_with_offset};
pub use logo::{LogoError, decode_logo_png_base64, import_logo_bytes};
pub use metrics::{HopsMetrics, LayoutMetrics, RouteMetrics};
pub use model::{
    DEFAULT_LOGO_SCALE_PCT, DocumentStyle, End, FONT_PRESETS, FONT_SIZE_PRESETS, Flow, FlowLogo,
    GridSlot, LOGO_SCALE_STEP_PCT, Lane, LayoutSpacing, Line, MAX_FONT_SIZE,
    MAX_HORIZONTAL_SPACING, MAX_LABEL_OFFSET_PX, MAX_LOGO_SCALE_PCT, MAX_MARGIN_SPACING,
    MAX_VERTICAL_SPACING, MIN_FONT_SIZE, MIN_HORIZONTAL_SPACING, MIN_LOGO_SCALE_PCT,
    MIN_MARGIN_SPACING, MIN_VERTICAL_SPACING, Point, Rect, Side, Step, StepKind, TextStyle,
    Waypoint,
};
pub use outline::{FlowOutline, OutlineNext, OutlineRow, project_flow_outline};
pub use pagination::{
    DEFAULT_MAX_COLS_PER_PAGE, FlowPage, OffPageConnector, OffPageDirection, OpcBadgeLayout,
    auto_page_break_columns, compute_opc_layouts, off_page_tag, opc_gutters, page_break_columns,
    split_flow_pages,
};
pub use parse::{FlowError, load_flow_bytes, load_workbook_bytes};
pub use quantize::{RawPlacedStep, quantize_steps_to_grid};
pub use route::{
    OccupiedSegment, orthogonal_path, path_through, route_orthogonal_avoiding, simplify,
};
pub use sample::{large_sample_flow, large_sample_workbook, sample_flow, worst_case_workbook};
pub use style::{
    ARROW_SIZE, DOCUMENT_FONT_SIZE, FONT, FRAME_STROKE, LANE_FONT, LANE_FONT_SIZE, LINE_FONT_SIZE,
    NUMBER_FONT_SIZE, STROKE, SUBPROCESS_BAR, TEXT_SPACING,
};
pub use template::{FrameSpec, SOP_TEMPLATE, Template};
pub use workbook::{Sheet, Workbook};
