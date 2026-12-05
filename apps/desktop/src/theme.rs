//! Shared design token system for Simpul, combining shadcn/ui's semantic token architecture
//! (paired surface/foreground roles, single-root radius scale, 4 px spacing rhythm, typeset
//! typography with OpenType kerning and tabular numerals, unified control heights, and layered
//! elevation) with Microsoft Visio's calm desktop workspace aesthetic.

use std::borrow::Cow;
use std::sync::{Arc, OnceLock};

use gpui::{
    App, BoxShadow, FontFeatures, FontWeight, IntoElement, ParentElement as _, Styled as _, div,
    point, px, rgb, rgba,
};

/// Bundled UI sans-serif font family (`Inter` v4.1, SIL OFL 1.1).
pub const UI_FONT_FAMILY: &str = "Inter";

const INTER_REGULAR: &[u8] = include_bytes!("../assets/fonts/Inter-Regular.ttf");
const INTER_MEDIUM: &[u8] = include_bytes!("../assets/fonts/Inter-Medium.ttf");
const INTER_SEMIBOLD: &[u8] = include_bytes!("../assets/fonts/Inter-SemiBold.ttf");
const INTER_BOLD: &[u8] = include_bytes!("../assets/fonts/Inter-Bold.ttf");

/// Register bundled Inter weights in GPUI and set `Inter` as the `gpui-component` UI font.
pub fn register_ui_fonts(cx: &mut App) {
    let fonts = vec![
        Cow::Borrowed(INTER_REGULAR),
        Cow::Borrowed(INTER_MEDIUM),
        Cow::Borrowed(INTER_SEMIBOLD),
        Cow::Borrowed(INTER_BOLD),
    ];
    if let Err(err) = cx.text_system().add_fonts(fonts) {
        eprintln!("Failed to load bundled Inter UI fonts: {err}");
    }
    gpui_component::Theme::global_mut(cx).font_family = UI_FONT_FAMILY.into();
}

// ============================================================================
// 1. Paired Semantic Color Tokens (shadcn background / foreground convention)
// ============================================================================

/// Default application chrome shell (`--background` / `--foreground`).
pub const BACKGROUND: u32 = 0xF3F2F1;
pub const FOREGROUND: u32 = 0x1F1E1D;

/// Elevated content surfaces such as the floating ribbon card and active page tab (`--card`).
pub const CARD: u32 = 0xFFFFFF;
pub const CARD_FOREGROUND: u32 = 0x1F1E1D;

/// Collapsible side panes (`Shapes` and `Properties`, mirroring `--sidebar`).
pub const SIDEBAR: u32 = 0xFAFAFA;
pub const SIDEBAR_FOREGROUND: u32 = 0x1F1E1D;
pub const SIDEBAR_HEADER: u32 = 0xF3F2F1;
pub const SIDEBAR_BORDER: u32 = 0xD2D0CE;

/// Primary brand action surface (`--primary` / `--primary-foreground` / hover).
pub const PRIMARY: u32 = 0x2B579A;
#[allow(dead_code)]
pub const PRIMARY_FOREGROUND: u32 = 0xFFFFFF;
#[allow(dead_code)]
pub const PRIMARY_HOVER: u32 = 0x22467E;

/// Active selection / highlighted control surface (`--accent` / `--accent-foreground`).
pub const ACCENT: u32 = 0xE6F0FA;
pub const ACCENT_FOREGROUND: u32 = 0x1D427A;
pub const ACCENT_BORDER: u32 = 0x9BC3E8;

/// Subdued bands, group captions, ruler labels, and secondary metadata (`--muted`).
#[allow(dead_code)]
pub const MUTED: u32 = 0xF3F2F1;
pub const MUTED_FOREGROUND: u32 = 0x605E5C;
pub const DISABLED_FOREGROUND: u32 = 0xA19F9D;

/// Subtle hover wash on interactive ghost surfaces.
pub const HOVER: u32 = 0xEBE9E7;

/// Structural hairlines, separators, and focus ring (`--border` / `--input` / `--ring`).
pub const BORDER: u32 = 0xD2D0CE;
pub const BORDER_SUBTLE: u32 = 0xE4E2E0;
#[allow(dead_code)]
pub const INPUT_BORDER: u32 = 0xC8C6C4;
pub const RING: u32 = 0x2B579A;

/// Destructive / error accent (`--destructive`).
pub const DESTRUCTIVE: u32 = 0xC42B1C;

/// brand brand mark navy (`logo.svg`).
pub const BRAND_NAVY: u32 = 0x1D3863;

/// Canvas pasteboard, elevated page sheet, gridlines, and inch rulers.
pub const PASTEBOARD: u32 = 0xE6E6E6;
pub const PAGE_BORDER: u32 = 0xC8C6C4;
pub const GRID_MAJOR: u32 = 0xE8E8E8;
pub const GRID_MINOR: u32 = 0xF3F3F3;
pub const RULER_BG: u32 = 0xFAFAFA;
pub const RULER_TICK: u32 = 0x8A8886;
pub const SLIDER_TRACK: u32 = 0xB3B0AD;

/// Visio-style swimlane ownership, selection, and insertion feedback tokens.
pub const CONTAINER_ACTIVE: u32 = 0x70AD47;
pub const LANE_SELECTED: u32 = 0x605E5C;
pub const LANE_INSERT: u32 = 0xD83B01;

// ============================================================================
// 2. Single-Root Derived Radius Scale (shadcn `--radius` convention)
// ============================================================================

/// Root corner radius (`--radius`). All control and container radii derive from this value.
pub const RADIUS_BASE: f32 = 6.0;
#[allow(dead_code)]
pub const RADIUS_NONE: f32 = 0.0;
pub const RADIUS_XS: f32 = RADIUS_BASE * 0.5; // 3 px: small ribbon buttons, stencil rows, status icons
pub const RADIUS_SM: f32 = RADIUS_BASE * 0.67; // 4 px: QAT buttons, header pills, large ribbon buttons
pub const RADIUS_MD: f32 = RADIUS_BASE; // 6 px: ribbon command card, floating overlays
#[allow(dead_code)]
pub const RADIUS_LG: f32 = RADIUS_BASE * 1.33; // 8 px: modal/popover containers

// ============================================================================
// 3. 4 px Spacing Rhythm Ladder (shadcn / Tailwind spacing scale)
// ============================================================================

pub const SPACE_0_5: f32 = 2.0; // micro stack gap (stacked ribbon buttons, stencil list gap)
pub const SPACE_1: f32 = 4.0; // tight sibling gap (QAT icons, tabs, chip sets)
pub const SPACE_1_5: f32 = 6.0; // icon-to-label gap, compact button horizontal padding
pub const SPACE_2: f32 = 8.0; // card gutter, pane inner inset, field stack gap
pub const SPACE_2_5: f32 = 10.0; // standard button horizontal padding, stencil row padding
pub const SPACE_3: f32 = 12.0; // pane header inset, bar horizontal padding, section rhythm
pub const SPACE_3_5: f32 = 14.0; // inspector section stack rhythm

// ============================================================================
// 4. Unified Control Heights, Icon Scale, and Shell Dimensions
// ============================================================================

/// Control heights (compact desktop density analogous to shadcn `mira` / `nova`).
pub const CTRL_XS: f32 = 20.0; // status bar icon buttons and zoom +/-
pub const CTRL_SM: f32 = 24.0; // QAT buttons, header pills, pane close/collapse buttons
pub const CTRL_RIBBON_SM: f32 = 22.0; // stacked 2-row ribbon command buttons
pub const CTRL_MD: f32 = 34.0; // stencil rows and standard list items
pub const CTRL_RIBBON_LG: f32 = 48.0; // vertical large ribbon command buttons

/// Closed icon scale.
pub const ICON_SM: f32 = 13.0; // status bar, header pills, small ribbon actions
pub const ICON_MD: f32 = 14.0; // QAT buttons, pane chevrons, rail button
pub const ICON_LG: f32 = 18.0; // large vertical ribbon actions
pub const ICON_APP: f32 = 22.0; // top-left quick-access app icon
pub const ICON_STENCIL: f32 = 22.0; // stencil shape thumbnails

/// Fixed workspace shell dimensions.
pub const QAT_HEIGHT: f32 = 36.0;
pub const TAB_BAR_HEIGHT: f32 = 28.0;
pub const RIBBON_CARD_HEIGHT: f32 = 76.0;
pub const SHAPES_PANE_WIDTH: f32 = 216.0;
pub const SHAPES_RAIL_WIDTH: f32 = 48.0;
pub const PROPERTIES_PANE_WIDTH: f32 = 276.0;
pub const PANE_HEADER_HEIGHT: f32 = 36.0;
pub const STENCIL_BANNER_HEIGHT: f32 = 26.0;
pub const PAGE_TAB_HEIGHT: f32 = 26.0;
pub const STATUS_BAR_HEIGHT: f32 = 24.0;
pub const RULER_THICKNESS: f32 = 20.0;

// ============================================================================
// 5. Typeset Typography Scale (size, line-height, weight, OpenType kerning)
// ============================================================================

/// Structured text style mirroring shadcn `type-*` and `shadcn/typeset` rhythm controls.
#[derive(Debug, Clone, Copy)]
pub struct TypeStyle {
    pub size: f32,
    pub line_height: f32,
    pub weight: FontWeight,
    pub color: u32,
    pub tabular_nums: bool,
}

pub const TYPE_PANE_TITLE: TypeStyle = TypeStyle {
    size: 15.0,
    line_height: 20.0,
    weight: FontWeight::SEMIBOLD,
    color: PRIMARY,
    tabular_nums: false,
};

pub const TYPE_DOC_TITLE: TypeStyle = TypeStyle {
    size: 12.0,
    line_height: 16.0,
    weight: FontWeight::MEDIUM,
    color: FOREGROUND,
    tabular_nums: false,
};

pub const TYPE_SECTION: TypeStyle = TypeStyle {
    size: 11.5,
    line_height: 16.0,
    weight: FontWeight::SEMIBOLD,
    color: FOREGROUND,
    tabular_nums: false,
};

pub const TYPE_LABEL: TypeStyle = TypeStyle {
    size: 11.0,
    line_height: 15.0,
    weight: FontWeight::NORMAL,
    color: MUTED_FOREGROUND,
    tabular_nums: false,
};

pub const TYPE_CONTROL: TypeStyle = TypeStyle {
    size: 12.0,
    line_height: 16.0,
    weight: FontWeight::NORMAL,
    color: FOREGROUND,
    tabular_nums: false,
};

pub const TYPE_RIBBON_ITEM: TypeStyle = TypeStyle {
    size: 11.0,
    line_height: 14.0,
    weight: FontWeight::NORMAL,
    color: FOREGROUND,
    tabular_nums: false,
};

pub const TYPE_CAPTION: TypeStyle = TypeStyle {
    size: 10.0,
    line_height: 13.0,
    weight: FontWeight::NORMAL,
    color: MUTED_FOREGROUND,
    tabular_nums: false,
};

pub const TYPE_NUMERIC: TypeStyle = TypeStyle {
    size: 11.0,
    line_height: 14.0,
    weight: FontWeight::NORMAL,
    color: MUTED_FOREGROUND,
    tabular_nums: true,
};

pub const TYPE_RULER_SIZE: f32 = 9.0;
pub const TYPE_RULER_LEADING: f32 = 11.0;

/// Cached OpenType kerning + standard ligatures for crisp UI typography.
pub fn font_features_ui() -> FontFeatures {
    static FEATURES: OnceLock<FontFeatures> = OnceLock::new();
    FEATURES
        .get_or_init(|| {
            FontFeatures(Arc::new(vec![
                ("kern".to_owned(), 1),
                ("liga".to_owned(), 1),
            ]))
        })
        .clone()
}

/// Cached OpenType kerning + tabular lining numerals so zoom %, counts, and rulers never jitter.
pub fn font_features_tabular() -> FontFeatures {
    static FEATURES: OnceLock<FontFeatures> = OnceLock::new();
    FEATURES
        .get_or_init(|| {
            FontFeatures(Arc::new(vec![
                ("kern".to_owned(), 1),
                ("tnum".to_owned(), 1),
            ]))
        })
        .clone()
}

/// Render a styled text node using a named `TypeStyle` token.
pub fn typeset(style: TypeStyle, text: impl Into<gpui::SharedString>) -> impl IntoElement {
    let features = if style.tabular_nums {
        font_features_tabular()
    } else {
        font_features_ui()
    };
    div()
        .text_size(px(style.size))
        .line_height(px(style.line_height))
        .font_weight(style.weight)
        .font_features(features)
        .text_color(rgb(style.color))
        .child(text.into())
}

// ============================================================================
// 6. Layered Elevation Shadows (shadcn `@theme` shadow tiers)
// ============================================================================

/// Subtle multi-layer elevation for the floating ribbon command card.
pub fn shadow_ribbon_card() -> Vec<BoxShadow> {
    vec![
        BoxShadow {
            color: rgba(0x0000_000A).into(),
            offset: point(px(0.0), px(1.0)),
            blur_radius: px(2.0),
            spread_radius: px(0.0),
            inset: false,
        },
        BoxShadow {
            color: rgba(0x0000_0006).into(),
            offset: point(px(0.0), px(2.0)),
            blur_radius: px(6.0),
            spread_radius: px(0.0),
            inset: false,
        },
    ]
}

/// Elevation for floating overlays (inline editor, popovers).
pub fn shadow_popover() -> Vec<BoxShadow> {
    vec![BoxShadow {
        color: rgba(0x0000_0016).into(),
        offset: point(px(0.0), px(2.0)),
        blur_radius: px(8.0),
        spread_radius: px(0.0),
        inset: false,
    }]
}

// ============================================================================
// 7. Shared UI Primitives
// ============================================================================

pub fn section_heading(title: &str) -> impl IntoElement {
    typeset(TYPE_SECTION, title.to_owned())
}

pub fn field_label(label: &str) -> impl IntoElement {
    typeset(TYPE_LABEL, label.to_owned())
}

pub fn ribbon_divider() -> impl IntoElement {
    div()
        .w(px(1.0))
        .my(px(SPACE_1))
        .bg(rgb(BORDER_SUBTLE))
        .flex_shrink_0()
}
