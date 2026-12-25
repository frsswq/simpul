//! Shared design token system for Simpul, combining shadcn/ui's semantic token architecture
//! (paired surface/foreground roles, single-root radius scale, 4 px spacing rhythm, typeset
//! typography with OpenType kerning and tabular numerals, unified control heights, and layered
//! elevation) with Microsoft Visio's calm desktop workspace aesthetic.

use rune::color::srgb_decode;
use rune::{Color, El, Family, Shadow, TextStyle, el, text};

/// Bundled UI sans-serif font family (`Inter` v4.1, SIL OFL 1.1).
pub(crate) const UI_FONT_FAMILY: &str = "Inter";
pub(crate) const MONO_FONT_FAMILY: &str = "ui-monospace";

const INTER_REGULAR: &[u8] = include_bytes!("../assets/fonts/Inter-Regular.ttf");
const INTER_MEDIUM: &[u8] = include_bytes!("../assets/fonts/Inter-Medium.ttf");
const INTER_SEMIBOLD: &[u8] = include_bytes!("../assets/fonts/Inter-SemiBold.ttf");
const INTER_BOLD: &[u8] = include_bytes!("../assets/fonts/Inter-Bold.ttf");

/// Bundled Inter font weights passed to `rune::AppSpec::fonts`.
pub(crate) const BUNDLED_UI_FONTS: &[&[u8]] =
    &[INTER_REGULAR, INTER_MEDIUM, INTER_SEMIBOLD, INTER_BOLD];

/// Convert a 24-bit sRGB `0xRRGGBB` literal into Rune's linear sRGB [`Color`].
#[inline]
pub(crate) fn rgb(hex: u32) -> Color {
    let r = srgb_decode(((hex >> 16) & 0xFF) as f32 / 255.0);
    let g = srgb_decode(((hex >> 8) & 0xFF) as f32 / 255.0);
    let b = srgb_decode((hex & 0xFF) as f32 / 255.0);
    Color { r, g, b, a: 1.0 }
}

/// Convert a 32-bit sRGB `0xRRGGBBAA` literal into Rune's linear sRGB [`Color`].
#[inline]
pub(crate) fn rgba(hex: u32) -> Color {
    let r = srgb_decode(((hex >> 24) & 0xFF) as f32 / 255.0);
    let g = srgb_decode(((hex >> 16) & 0xFF) as f32 / 255.0);
    let b = srgb_decode(((hex >> 8) & 0xFF) as f32 / 255.0);
    let a = (hex & 0xFF) as f32 / 255.0;
    Color { r, g, b, a }
}

// ============================================================================
// 1. Paired Semantic Color Tokens (shadcn background / foreground convention)
// ============================================================================

/// Default application chrome shell (`--background` / `--foreground`).
pub(crate) const BACKGROUND: u32 = 0xF3F2F1;
pub(crate) const FOREGROUND: u32 = 0x1F1E1D;

/// Elevated content surfaces such as the floating ribbon card and active page tab (`--card`).
pub(crate) const CARD: u32 = 0xFFFFFF;
pub(crate) const CARD_FOREGROUND: u32 = 0x1F1E1D;

/// Slim left stencil rail (`--sidebar`).
pub(crate) const SIDEBAR: u32 = 0xFAFAFA;
pub(crate) const SIDEBAR_FOREGROUND: u32 = 0x1F1E1D;
pub(crate) const SIDEBAR_BORDER: u32 = 0xD2D0CE;

/// Primary brand action surface (`--primary` / `--primary-foreground` / hover).
pub(crate) const PRIMARY: u32 = 0x2B579A;
pub(crate) const PRIMARY_FOREGROUND: u32 = 0xFFFFFF;
pub(crate) const PRIMARY_HOVER: u32 = 0x22467E;

/// Active selection / highlighted control surface (`--accent` / `--accent-foreground`).
pub(crate) const ACCENT: u32 = 0xE6F0FA;
pub(crate) const ACCENT_FOREGROUND: u32 = 0x1D427A;
pub(crate) const ACCENT_BORDER: u32 = 0x9BC3E8;

/// Subdued bands, group captions, ruler labels, and secondary metadata (`--muted`).
pub(crate) const MUTED_FOREGROUND: u32 = 0x605E5C;
pub(crate) const DISABLED_FOREGROUND: u32 = 0xA19F9D;

/// Subtle hover wash on interactive ghost surfaces.
pub(crate) const HOVER: u32 = 0xEBE9E7;

/// Structural hairlines, separators, and focus ring (`--border` / `--ring`).
pub(crate) const BORDER: u32 = 0xD2D0CE;
pub(crate) const BORDER_SUBTLE: u32 = 0xE4E2E0;
pub(crate) const RING: u32 = 0x2B579A;

/// Translucent modal scrim backdrop (`rgba`).
pub(crate) const OVERLAY_BACKDROP: u32 = 0x0F17_2A33;

/// Destructive / error, warning, and success semantic status tokens.
pub(crate) const DESTRUCTIVE: u32 = 0xC42B1C;
pub(crate) const DESTRUCTIVE_BG: u32 = 0xFDE7E9;
pub(crate) const WARNING: u32 = 0x9D5D00;
pub(crate) const WARNING_BG: u32 = 0xFFF4CE;
pub(crate) const SUCCESS: u32 = 0x0F7B0F;
pub(crate) const SUCCESS_BG: u32 = 0xDFF6DD;

/// Canvas pasteboard, elevated page sheet, and grid slot outlines.
pub(crate) const PASTEBOARD: u32 = 0xE6E6E6;
pub(crate) const PAGE_BORDER: u32 = 0xC8C6C4;
pub(crate) const GRID_MAJOR: u32 = 0xE8E8E8;
pub(crate) const SLIDER_TRACK: u32 = 0xB3B0AD;

/// Visio-style swimlane ownership, selection, and insertion feedback tokens.
pub(crate) const CONTAINER_ACTIVE: u32 = 0x70AD47;
pub(crate) const LANE_SELECTED: u32 = 0x605E5C;
pub(crate) const LANE_INSERT: u32 = 0xD83B01;

// ============================================================================
// 2. Single-Root Derived Radius Scale (shadcn `--radius` convention)
// ============================================================================

/// Root corner radius (`--radius`). All control and container radii derive from this value.
pub(crate) const RADIUS_BASE: f32 = 6.0;
pub(crate) const RADIUS_XS: f32 = RADIUS_BASE * 0.5; // 3 px
pub(crate) const RADIUS_SM: f32 = RADIUS_BASE * 0.67; // 4 px
pub(crate) const RADIUS_MD: f32 = RADIUS_BASE; // 6 px

// ============================================================================
// 3. 4 px Spacing Rhythm Ladder (shadcn / Tailwind spacing scale)
// ============================================================================

pub(crate) const SPACE_0_5: f32 = 2.0;
pub(crate) const SPACE_1: f32 = 4.0;
pub(crate) const SPACE_1_5: f32 = 6.0;
pub(crate) const SPACE_2: f32 = 8.0;
pub(crate) const SPACE_2_5: f32 = 10.0;
pub(crate) const SPACE_3: f32 = 12.0;

// ============================================================================
// 4. Unified Control Heights, Icon Scale, and Shell Dimensions
// ============================================================================

pub(crate) const CTRL_XS: f32 = 20.0;
pub(crate) const TOOLBAR_BTN_SIZE: f32 = 28.0;
pub(crate) const CTRL_MD: f32 = 34.0;

pub(crate) const ICON_SM: f32 = 13.0;
pub(crate) const ICON_MD: f32 = 15.0;
pub(crate) const ICON_APP: f32 = 22.0;
pub(crate) const ICON_STENCIL: f32 = 22.0;

pub(crate) const TOOLBAR_HEIGHT: f32 = 40.0;
pub(crate) const FORMAT_BAR_HEIGHT: f32 = 38.0;
pub(crate) const SHAPES_RAIL_WIDTH: f32 = 48.0;
pub(crate) const PAGE_TAB_HEIGHT: f32 = 26.0;
pub(crate) const STATUS_BAR_HEIGHT: f32 = 24.0;

// ============================================================================
// 5. Typeset Typography Scale (size, line-height, weight, OpenType kerning)
// ============================================================================

pub(crate) const WEIGHT_NORMAL: f32 = 400.0;
pub(crate) const WEIGHT_MEDIUM: f32 = 500.0;
pub(crate) const WEIGHT_SEMIBOLD: f32 = 600.0;
pub(crate) const WEIGHT_BOLD: f32 = 700.0;

/// Structured text style mirroring shadcn `type-*` and `shadcn/typeset` rhythm controls.
#[derive(Debug, Clone, Copy)]
pub(crate) struct TypeStyle {
    pub size: f32,
    pub line_height: f32,
    pub weight: f32,
    pub color: u32,
    pub tabular_nums: bool,
}

impl TypeStyle {
    pub(crate) const fn to_rune(self) -> TextStyle {
        let mut style = TextStyle::new(self.size, self.weight);
        style.family = Family::Sans;
        style.line_height = self.line_height;
        style.features = if self.tabular_nums {
            "'kern' 1, 'tnum' 1"
        } else {
            "'kern' 1, 'liga' 1"
        };
        style
    }
}

pub(crate) const TYPE_LABEL: TypeStyle = TypeStyle {
    size: 11.0,
    line_height: 15.0,
    weight: WEIGHT_NORMAL,
    color: MUTED_FOREGROUND,
    tabular_nums: false,
};

pub(crate) const TYPE_CONTROL: TypeStyle = TypeStyle {
    size: 12.0,
    line_height: 16.0,
    weight: WEIGHT_NORMAL,
    color: FOREGROUND,
    tabular_nums: false,
};

pub(crate) const TYPE_RIBBON_ITEM: TypeStyle = TypeStyle {
    size: 11.0,
    line_height: 14.0,
    weight: WEIGHT_NORMAL,
    color: FOREGROUND,
    tabular_nums: false,
};

pub(crate) const TYPE_CAPTION: TypeStyle = TypeStyle {
    size: 10.0,
    line_height: 13.0,
    weight: WEIGHT_NORMAL,
    color: MUTED_FOREGROUND,
    tabular_nums: false,
};

pub(crate) const TYPE_NUMERIC: TypeStyle = TypeStyle {
    size: 11.0,
    line_height: 14.0,
    weight: WEIGHT_NORMAL,
    color: MUTED_FOREGROUND,
    tabular_nums: true,
};

/// Build a Rune `TextStyle` for diagram text (honoring custom font families and bold weight).
pub(crate) fn diagram_text_style(
    family: &str,
    size: f32,
    weight: f32,
    line_height: f32,
) -> TextStyle {
    let mut style = TextStyle::new(size.max(5.0), weight);
    style.family = if family.eq_ignore_ascii_case(UI_FONT_FAMILY) {
        Family::Sans
    } else {
        Family::intern(family)
    };
    style.line_height = line_height.max(size);
    style
}

/// Render a styled text node using a named `TypeStyle` token.
pub(crate) fn typeset(style: TypeStyle, content: impl Into<String>) -> El {
    text(content.into())
        .font(style.to_rune())
        .color(rgb(style.color))
}

/// Render a styled text node with a custom weight and color override.
pub(crate) fn typeset_with(
    style: TypeStyle,
    weight: f32,
    color: u32,
    content: impl Into<String>,
) -> El {
    let mut ts = style.to_rune();
    ts.weight = weight;
    text(content.into()).font(ts).color(rgb(color))
}

// ============================================================================
// 6. Layered Elevation Shadows
// ============================================================================

/// Elevation shadow for floating overlays (inline editor, dropdown menus, popovers).
pub(crate) fn shadow_popover() -> Shadow {
    Shadow {
        x: 0.0,
        y: 2.0,
        blur: 8.0,
        spread: 0.0,
        color: rgba(0x0000_0016),
        inset: false,
    }
}

// ============================================================================
// 7. Shared UI Primitives
// ============================================================================

pub(crate) fn field_label(label: &str) -> El {
    typeset(TYPE_LABEL, label)
}

pub(crate) fn toolbar_divider() -> El {
    el().w(1.0).h(18.0).mx(SPACE_1).fill(rgb(BORDER))
}
