//! Explicit state machine for the collapsible, resizable right outline sidebar.
//!
//! Stored in [`simpul_kernel::StateSlots`] via [`OUTLINE_SIDEBAR_SLOT`] so visibility,
//! width, active inline editor / picker, and scroll-sync tracking stay decoupled from
//! flat fields on `FlowchartEditor`.

use flow_core::Flow;
use simpul_kernel::Slot;

/// Minimum resizable width of the right outline sidebar (in logical pixels).
pub(in crate::editor) const OUTLINE_MIN_WIDTH: f32 = 280.0;
/// Default width of the right outline sidebar when opened (in logical pixels).
pub(in crate::editor) const OUTLINE_DEFAULT_WIDTH: f32 = 380.0;
/// Maximum resizable width of the right outline sidebar (in logical pixels).
pub(in crate::editor) const OUTLINE_MAX_WIDTH: f32 = 600.0;

/// Slot storing the right outline sidebar state.
pub(in crate::editor) static OUTLINE_SIDEBAR_SLOT: Slot<OutlineSidebarState> = Slot::new();

/// Whether the right outline sidebar is collapsed or expanded.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(in crate::editor) enum OutlineVisibility {
    #[default]
    Closed,
    Open,
}

/// Active inline edit or inline picker inside the outline sidebar.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
#[allow(dead_code)]
pub(in crate::editor) enum OutlineInteraction {
    #[default]
    None,
    /// Inline editing a step's `#` number field.
    EditingNumber { step_id: String },
    /// Inline editing a step's `Activity` text.
    EditingActivity { step_id: String },
    /// Inline editing a step's `Documents` label.
    EditingDocument { step_id: String },
    /// Inline editing a connector's branch label (`Yes` / `No` / custom).
    EditingBranchLabel { line_id: String },
    /// Inline lane (`Role`) picker for a step.
    PickingRole { step_id: String },
    /// Inline shape (`Type`) picker for a step.
    PickingType { step_id: String },
    /// Inline target step picker to add an outgoing `Next` connection.
    AddingConnection { from_step_id: String },
}

impl OutlineInteraction {
    /// True when the sidebar's text input widget owns keyboard focus.
    pub(in crate::editor) const fn is_editing_text(&self) -> bool {
        matches!(
            self,
            Self::EditingNumber { .. }
                | Self::EditingActivity { .. }
                | Self::EditingDocument { .. }
                | Self::EditingBranchLabel { .. }
        )
    }

    pub(in crate::editor) const fn is_active(&self) -> bool {
        !matches!(self, Self::None)
    }

    /// Reconcile active sidebar interaction against the live flow after any edit, undo/redo,
    /// or sheet switch so stale step/line targets are never left open.
    pub(in crate::editor) fn reconcile(&mut self, flow: &Flow) {
        let valid = match self {
            Self::None => true,
            Self::EditingNumber { step_id } | Self::EditingDocument { step_id } => flow
                .steps
                .iter()
                .any(|s| s.id == *step_id && s.kind.allows_document()),
            Self::EditingActivity { step_id }
            | Self::PickingRole { step_id }
            | Self::PickingType { step_id }
            | Self::AddingConnection {
                from_step_id: step_id,
            } => flow.steps.iter().any(|s| s.id == *step_id),
            Self::EditingBranchLabel { line_id } => flow.lines.iter().any(|l| l.id == *line_id),
        };
        if !valid {
            *self = Self::None;
        }
    }
}

/// Complete decoupled state for the right outline sidebar.
#[derive(Debug, Clone, PartialEq)]
pub(in crate::editor) struct OutlineSidebarState {
    pub visibility: OutlineVisibility,
    pub width: f32,
    pub interaction: OutlineInteraction,
    /// Last step ID scrolled into view in the sidebar so canvas selection auto-scrolls once
    /// without fighting manual user scrolling.
    pub last_scrolled_step: Option<String>,
}

impl Default for OutlineSidebarState {
    fn default() -> Self {
        Self {
            visibility: OutlineVisibility::Closed,
            width: OUTLINE_DEFAULT_WIDTH,
            interaction: OutlineInteraction::None,
            last_scrolled_step: None,
        }
    }
}

impl OutlineSidebarState {
    pub(in crate::editor) const fn is_open(&self) -> bool {
        matches!(self.visibility, OutlineVisibility::Open)
    }

    pub(in crate::editor) fn toggle(&mut self) {
        match self.visibility {
            OutlineVisibility::Closed => {
                self.visibility = OutlineVisibility::Open;
                self.last_scrolled_step = None;
            }
            OutlineVisibility::Open => {
                self.visibility = OutlineVisibility::Closed;
                self.interaction = OutlineInteraction::None;
            }
        }
    }

    pub(in crate::editor) fn open(&mut self) {
        if self.visibility == OutlineVisibility::Closed {
            self.visibility = OutlineVisibility::Open;
            self.last_scrolled_step = None;
        }
    }

    pub(in crate::editor) fn close(&mut self) {
        self.visibility = OutlineVisibility::Closed;
        self.interaction = OutlineInteraction::None;
    }

    pub(in crate::editor) fn set_width(&mut self, raw_width: f32) {
        if raw_width.is_finite() {
            self.width = raw_width.clamp(OUTLINE_MIN_WIDTH, OUTLINE_MAX_WIDTH);
        }
    }

    pub(in crate::editor) fn clear_interaction(&mut self) {
        self.interaction = OutlineInteraction::None;
    }

    pub(in crate::editor) fn reconcile(&mut self, flow: &Flow) {
        self.interaction.reconcile(flow);
        if let Some(ref sid) = self.last_scrolled_step
            && !flow.steps.iter().any(|s| s.id == *sid)
        {
            self.last_scrolled_step = None;
        }
    }
}
