//! Pure Rust strict-grid swimlane flowchart model, deterministic layout, orthogonal routing,
//! crossing hops, undo/redo history, and `.json`/`.drawio`/`.vsdx`/`.svg`/`.pdf`/`.png` I/O.

pub mod edits;
pub mod export;
pub mod geometry;
pub mod header_layout;
pub mod history;
pub mod hops;
pub mod library;
pub mod logo;
pub mod metrics;
pub mod model;
pub mod pagination;
pub mod parse;
pub mod quantize;
pub mod route;
pub mod sample;
pub mod style;
pub mod svg_path;
pub mod template;
pub mod workbook;

pub use edits::{
    FlowClipboard, TextStylePatch, add_lane, add_line, apply_text_style_to_code,
    apply_text_style_to_items, apply_text_style_to_lane, apply_text_style_to_title,
    best_sides_between, chain_step, chain_step_same_lane, compact_grid, compact_lane_tracks,
    connect_toward, delete_column, drag_path_segment, duplicate_steps, enable_auto_page_breaks,
    expand_step_lane_span, extract_clipboard, has_manual_routing, has_side_override, insert_column,
    insert_lane_at, lane_at, move_lane, move_page_break, move_step_to_new_column,
    move_step_to_new_track, move_step_to_slot, move_steps_by_delta, new_flow, next_step_id,
    paste_clipboard, place_step, place_step_in_new_column, place_step_in_new_track, reconnect_line,
    remove_items, remove_lane, rename_lane, renumber, reorder_lane, reset_layout_spacing,
    reset_line_routing, reset_line_sides, reset_line_via, reset_page_breaks,
    resolve_all_line_sides, set_column_gap, set_document, set_document_style, set_field, set_label,
    set_lanes, set_layout_spacing, set_left_margin, set_line_sides, set_line_via, set_logo,
    set_logo_scale_pct, set_page_breaks, set_right_margin, set_row_gap, set_step_end_lane,
    set_step_lane_span, step_at_slot, step_toward, toggle_page_break, toggle_step_number,
    update_step_kind, update_step_number, update_step_text, update_steps_kind,
};
pub use export::drawio::{
    read_drawio, read_drawio_with_info, read_workbook_drawio, write_drawio, write_workbook_drawio,
};
pub use export::render::{
    RenderError, write_pdf, write_pdf_paginated, write_png, write_svg, write_svg_page,
    write_svg_pages, write_workbook_pdf,
};
pub use export::vsdx::{
    STARTER_VSDX, VsdxError, read_vsdx, read_vsdx_with_info, read_workbook_vsdx, write_vsdx,
    write_vsdx_with_starter, write_workbook_vsdx,
};
pub use geometry::{
    BODY_PAD_LEFT, CELL_HEIGHT, CELL_WIDTH, COL_GAP, COL_GAP_WITH_DOC, ColumnBand, ComputedLayout,
    DOC_HEIGHT, DOC_STACK_DX, DOC_STACK_DY, DOC_WIDTH, Frame, LANE_PAD_BOTTOM,
    LANE_PAD_BOTTOM_WITH_DOC, LANE_PAD_TOP, LaneBox, LaneLayout, TRACK_GAP, TRACK_GAP_WITH_DOC,
    document_box_rect, document_stack_back_rect, end_point_rect, frame_of, layout_flow,
    layout_flow_with_metrics, line_label_point, line_path_in_layout, logo_fit_rect, logo_place,
    nearest_side_rect, number_box_rect, route_all_lines, shows_number, step_by_id,
    step_visual_bottom_rect, step_visual_right_rect,
};
pub use header_layout::{
    HeaderLayoutMetrics, compute_header_metrics, estimate_header_text_width,
    format_header_code_display, logo_fit_rect_scaled, logo_place_scaled, wrap_text_to_width,
};
pub use history::{DEFAULT_COALESCE_WINDOW, History};
pub use hops::{HOP_RADIUS, Hop, line_hops, line_hops_with_metrics, svg_path_with_hops};
pub use library::{
    DraftMeta, DraftRecord, DraftStore, LibraryError, MAX_DRAFTS, write_file_atomic,
};
pub use logo::{
    Logo, LogoError, BRAND_LOGO, decode_logo_png_base64, import_logo_bytes, logo_svg, png_dimensions,
};
pub use metrics::{HopsMetrics, LayoutMetrics, RouteMetrics};
pub use model::{
    DEFAULT_HORIZONTAL_SPACING, DEFAULT_LOGO_SCALE_PCT, DEFAULT_VERTICAL_SPACING, DocumentStyle,
    End, FONT_PRESETS, FONT_SIZE_PRESETS, Flow, FlowLogo, GridSlot, LOGO_SCALE_STEP_PCT, Lane,
    LayoutSpacing, Line, MAX_FONT_SIZE, MAX_HORIZONTAL_SPACING, MAX_LINE_WAYPOINTS,
    MAX_LOGO_SCALE_PCT, MAX_MARGIN_SPACING, MAX_VERTICAL_SPACING, MIN_FONT_SIZE,
    MIN_HORIZONTAL_SPACING, MIN_LOGO_SCALE_PCT, MIN_MARGIN_SPACING, MIN_VERTICAL_SPACING, Point,
    Rect, Side, Step, StepKind, TextStyle, Waypoint,
};
pub use pagination::{
    DEFAULT_MAX_COLS_PER_PAGE, FlowPage, OPC_BADGE_HEIGHT, OPC_BADGE_TIP, OPC_BADGE_WIDTH,
    OffPageConnector, OffPageDirection, OpcBadgeLayout, auto_page_break_columns,
    compute_opc_layouts, is_opc_on_right, off_page_tag, opc_gutters, page_break_columns,
    split_flow_pages,
};
pub use parse::{
    FlowError, LoadedFlow, load_flow_bytes, load_flow_bytes_with_info, load_workbook_bytes,
    parse_flow_json, write_flow_json,
};
pub use quantize::{RawPlacedStep, quantize_steps_to_grid};
pub use route::{
    OccupiedSegment, STUB, orthogonal_path, path_through, route_orthogonal_avoiding,
    route_orthogonal_avoiding_with_metrics, simplify,
};
pub use sample::{large_sample_flow, large_sample_workbook, sample_flow};
pub use template::{FrameSpec, SOP_TEMPLATE, Template, TemplateField, template_for};
pub use workbook::{Sheet, Workbook, parse_workbook_json, write_workbook_json};
