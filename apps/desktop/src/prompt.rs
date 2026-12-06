//! In-window confirmation dialog for platforms without native prompts (Linux).
//!
//! GPUI's built-in fallback lays the detail text out on one unbounded flex row, so long text is
//! clipped instead of wrapped. This renderer wraps the message and detail inside a fixed-width
//! card that follows `docs/ui-spec.md`, and supports `Enter` (first button) and `Escape` (last
//! button, normally Cancel or OK).

use gpui::prelude::FluentBuilder as _;
use gpui::{
    App, AppContext as _, Context, EventEmitter, FocusHandle, Focusable, FontWeight,
    InteractiveElement as _, IntoElement, KeyDownEvent, ParentElement as _, PromptButton,
    PromptHandle, PromptLevel, PromptResponse, Render, RenderablePromptHandle,
    StatefulInteractiveElement as _, Styled as _, Window, div, px, rgb, rgba,
};

use crate::theme::{
    BORDER, CARD, FOREGROUND, HOVER, MUTED_FOREGROUND, PRIMARY, PRIMARY_FOREGROUND, RADIUS_MD,
    RADIUS_SM, SPACE_2, SPACE_3, TYPE_CONTROL, UI_FONT_FAMILY, shadow_popover,
};

/// Width of the dialog card; message and detail wrap inside it.
const PROMPT_WIDTH: f32 = 360.0;

/// Prompt builder registered with `App::set_prompt_builder`.
pub(crate) fn simpul_prompt_renderer(
    _level: PromptLevel,
    message: &str,
    detail: Option<&str>,
    actions: &[PromptButton],
    handle: PromptHandle,
    window: &mut Window,
    cx: &mut App,
) -> RenderablePromptHandle {
    let view = cx.new(|cx| SimpulPrompt {
        message: message.to_owned(),
        detail: detail.map(ToOwned::to_owned),
        actions: actions.iter().map(|a| a.label().to_string()).collect(),
        focus: cx.focus_handle(),
    });
    handle.with_view(view, window, cx)
}

struct SimpulPrompt {
    message: String,
    detail: Option<String>,
    actions: Vec<String>,
    focus: FocusHandle,
}

impl EventEmitter<PromptResponse> for SimpulPrompt {}

impl Focusable for SimpulPrompt {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for SimpulPrompt {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let last = self.actions.len().saturating_sub(1);
        let buttons = self.actions.iter().enumerate().map(|(ix, label)| {
            let primary = ix == 0;
            div()
                .id(ix)
                .h(px(28.0))
                .px(px(SPACE_3))
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(RADIUS_SM))
                .border_1()
                .border_color(rgb(if primary { PRIMARY } else { BORDER }))
                .bg(rgb(if primary { PRIMARY } else { CARD }))
                .text_color(rgb(if primary {
                    PRIMARY_FOREGROUND
                } else {
                    FOREGROUND
                }))
                .text_size(px(TYPE_CONTROL.size))
                .cursor_pointer()
                .when(!primary, |el| el.hover(|style| style.bg(rgb(HOVER))))
                .child(label.clone())
                .on_click(cx.listener(move |_, _, _, cx| {
                    cx.emit(PromptResponse(ix));
                    cx.stop_propagation();
                }))
        });
        let card = div()
            .id("simpul-prompt")
            .track_focus(&self.focus)
            .on_key_down(cx.listener(move |_, event: &KeyDownEvent, _, cx| {
                match event.keystroke.key.as_str() {
                    "enter" => cx.emit(PromptResponse(0)),
                    "escape" => cx.emit(PromptResponse(last)),
                    _ => return,
                }
                cx.stop_propagation();
            }))
            .font_family(UI_FONT_FAMILY)
            .w(px(PROMPT_WIDTH))
            .p(px(SPACE_3 + 4.0))
            .flex()
            .flex_col()
            .gap(px(SPACE_2))
            .bg(rgb(CARD))
            .border_1()
            .border_color(rgb(BORDER))
            .rounded(px(RADIUS_MD))
            .shadow(shadow_popover())
            .child(
                div()
                    .w_full()
                    .text_size(px(TYPE_CONTROL.size + 1.0))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(rgb(FOREGROUND))
                    .child(self.message.clone()),
            )
            .children(self.detail.clone().map(|detail| {
                div()
                    .w_full()
                    .text_size(px(TYPE_CONTROL.size))
                    .line_height(px(TYPE_CONTROL.size * 1.4))
                    .text_color(rgb(MUTED_FOREGROUND))
                    .child(detail)
            }))
            .child(
                div()
                    .w_full()
                    .mt(px(SPACE_2))
                    .flex()
                    .flex_row()
                    .flex_wrap()
                    .justify_end()
                    .gap(px(SPACE_2))
                    .children(buttons),
            );
        div()
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .bg(rgba(0x0000_0040))
            .child(card)
    }
}
