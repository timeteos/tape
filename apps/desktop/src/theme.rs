use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering};

use gpui::{Pixels, Rgba, WindowAppearance, px, rgb, rgba};
use tape_app::{RowDensity, TextSize, ThemeChoice};

pub(crate) const BASE_REM_SIZE: Pixels = px(16.);

pub(crate) fn text_scale(size: TextSize) -> f32 {
    match size {
        TextSize::Small => 0.9,
        TextSize::Default => 1.,
        TextSize::Large => 1.15,
    }
}

pub(crate) fn track_row_height(density: RowDensity, size: TextSize) -> Pixels {
    let base = match density {
        RowDensity::Comfortable => 36.,
        RowDensity::Compact => 28.,
    };
    px((base * text_scale(size)).round())
}

/// Semantic design tokens for the Tape UI.
///
/// Every color and reused layout size lives here so that component files never
/// contain raw hex literals.  To access the current theme call [`theme()`].
pub(crate) struct Theme {
    // -- Backgrounds (layered from deepest to most elevated) --
    pub bg_base: Rgba,
    pub bg_header: Rgba,
    pub bg_panel: Rgba,
    pub bg_surface: Rgba,
    pub bg_input: Rgba,
    pub bg_muted: Rgba,
    pub bg_active: Rgba,
    pub bg_overlay: Rgba,
    pub bg_title_bar: Rgba,

    // -- Ghost (transparent) interactive element states --
    pub ghost_hover: Rgba,
    pub ghost_selected: Rgba,

    // -- Icons --
    pub icon: Rgba,
    pub icon_muted: Rgba,
    pub icon_disabled: Rgba,

    // -- Track row states --
    pub track_bg: Rgba,
    pub track_bg_hover: Rgba,

    // -- Borders --
    pub border: Rgba,
    pub border_modal: Rgba,
    pub border_input: Rgba,
    /// A focused input's border.
    pub border_focus: Rgba,
    /// Very light rule between sections inside a panel.
    pub divider: Rgba,

    // -- Text --
    pub text_primary: Rgba,
    pub text_secondary: Rgba,
    pub text_muted: Rgba,
    pub text_faint: Rgba,
    pub text_error: Rgba,
    /// Tint behind an error box.
    pub error_bg: Rgba,
    /// A problem that is not an error: a file gone missing.
    pub warning: Rgba,
    /// Tint behind a warning box.
    pub warning_bg: Rgba,

    // -- Destructive actions (built around `text_error`) --
    /// Label of the idle button.
    pub danger_text: Rgba,
    pub danger_border: Rgba,
    /// Tint under the idle button on hover.
    pub danger_hover: Rgba,
    /// Fill of the armed button, and its hover.
    pub danger: Rgba,
    pub danger_fill_hover: Rgba,
    /// Label on `danger`.
    pub danger_on_fill: Rgba,

    // -- Accent & decorative --
    pub accent: Rgba,
    /// A primary (accent-filled) button on hover.
    pub accent_hover: Rgba,
    /// Label on `accent`.
    pub accent_on_fill: Rgba,
    /// Selected text in an input.
    pub selection: Rgba,
    /// Something done well: "Saved", a "Same file" badge.
    pub success: Rgba,
    /// The bar beside a field the user changed.
    pub field_dirty: Rgba,
    pub artwork_fallback_bg: Rgba,
    pub artwork_fallback_text: Rgba,

    // -- QR code: dark on light in both themes, for scanners --
    pub qr_dark: Rgba,
    pub qr_light: Rgba,

    // -- Scrollbar --
    pub scrollbar_track: Rgba,
    pub scrollbar_thumb: Rgba,
    pub scrollbar_thumb_hover: Rgba,
    pub scrollbar_thumb_active: Rgba,
    pub scrollbar_width: Pixels,

    // -- Reused layout sizes --
    pub panel_width: Pixels,
    pub title_bar_height: Pixels,
    pub duration_column_width: Pixels,
}

static DARK: OnceLock<Theme> = OnceLock::new();
static LIGHT: OnceLock<Theme> = OnceLock::new();
static USE_LIGHT: AtomicBool = AtomicBool::new(false);

fn is_light(choice: ThemeChoice, appearance: WindowAppearance) -> bool {
    match choice {
        ThemeChoice::System => matches!(
            appearance,
            WindowAppearance::Light | WindowAppearance::VibrantLight
        ),
        ThemeChoice::Dark => false,
        ThemeChoice::Light => true,
    }
}

pub(crate) fn set_theme(choice: ThemeChoice, appearance: WindowAppearance) {
    USE_LIGHT.store(is_light(choice, appearance), Ordering::Relaxed);
}

/// Returns a `&'static` reference to the active theme.
pub(crate) fn theme() -> &'static Theme {
    if USE_LIGHT.load(Ordering::Relaxed) {
        LIGHT.get_or_init(Theme::light)
    } else {
        DARK.get_or_init(Theme::dark)
    }
}

impl Theme {
    fn light() -> Self {
        Self {
            bg_base: rgb(0xf6f3ee),
            bg_header: rgb(0xefebe4),
            bg_panel: rgb(0xf1ede6),
            bg_surface: rgb(0xfbf9f5),
            bg_input: rgb(0xffffff),
            bg_muted: rgb(0xe7e2d9),
            bg_active: rgb(0xddd6ca),
            bg_overlay: rgba(0x1a14104d),
            bg_title_bar: rgb(0xefebe4),
            ghost_hover: rgb(0xe7e2d9),
            ghost_selected: rgb(0xddd6ca),
            icon: rgb(0x5b5348),
            icon_muted: rgb(0x6f675b),
            icon_disabled: rgba(0x6f675b66),
            track_bg: rgb(0xf9f6f1),
            track_bg_hover: rgb(0xebe5db),
            border: rgb(0xe2dcd2),
            border_modal: rgb(0xcfc6b8),
            border_input: rgb(0xb9ae9d),
            border_focus: rgb(0xa6583b),
            divider: rgba(0x0000000f),
            text_primary: rgb(0x231f1a),
            text_secondary: rgb(0x4f483e),
            text_muted: rgb(0x6f675b),
            text_faint: rgb(0x8a8174),
            text_error: rgb(0xb23a2e),
            error_bg: rgba(0xb23a2e14),
            warning: rgb(0xa86a0c),
            warning_bg: rgba(0xd9921c1f),
            danger_text: rgb(0xb23a2e),
            danger_border: rgba(0xb23a2e66),
            danger_hover: rgba(0xb23a2e14),
            danger: rgb(0xb5473c),
            danger_fill_hover: rgb(0xa23e33),
            danger_on_fill: rgb(0xfff4f1),
            accent: rgb(0xa6583b),
            accent_hover: rgb(0x944c31),
            accent_on_fill: rgb(0xfff4f1),
            selection: rgba(0xa6583b40),
            success: rgb(0x3f7d4a),
            field_dirty: rgb(0xa6583b),
            artwork_fallback_bg: rgb(0xd5ccbe),
            artwork_fallback_text: rgb(0x4f483e),
            scrollbar_track: rgba(0x00000000),
            scrollbar_thumb: rgba(0x00000026),
            scrollbar_thumb_hover: rgba(0x00000040),
            scrollbar_thumb_active: rgba(0x00000059),
            ..*DARK.get_or_init(Self::dark)
        }
    }

    fn dark() -> Self {
        Self {
            // Backgrounds
            bg_base: rgb(0x15120e),
            bg_header: rgb(0x100e0b),
            bg_panel: rgb(0x191612),
            bg_surface: rgb(0x1d1915),
            bg_input: rgb(0x110f0c),
            bg_muted: rgb(0x29241d),
            bg_active: rgb(0x352e25),
            bg_overlay: rgba(0x00000099),
            bg_title_bar: rgb(0x100e0b),

            // Ghost states
            ghost_hover: rgb(0x29241d),
            ghost_selected: rgb(0x352e25),

            // Icons
            icon: rgb(0xc2b7a1),
            icon_muted: rgb(0xb2a892),
            icon_disabled: rgba(0xb2a89266),

            // Track row states
            track_bg: rgb(0x17140f),
            track_bg_hover: rgb(0x2a251e),

            // Borders
            border: rgb(0x2a251e),
            border_modal: rgb(0x3d352a),
            border_input: rgb(0x524838),
            border_focus: rgb(0xa6583b),
            divider: rgba(0xffffff0f),

            // Text
            text_primary: rgb(0xede8dd),
            text_secondary: rgb(0xc2b7a1),
            text_muted: rgb(0xb2a892),
            text_faint: rgb(0x8f8573),
            text_error: rgb(0xe67b6f),
            error_bg: rgba(0xe67b6f1f),
            warning: rgb(0xe8b35c),
            warning_bg: rgba(0xe8b35c1f),

            // Destructive actions
            danger_text: rgb(0xe67b6f),
            danger_border: rgba(0xe67b6f66),
            danger_hover: rgba(0xe67b6f1f),
            danger: rgb(0xb5473c),
            danger_fill_hover: rgb(0xc4503f),
            danger_on_fill: rgb(0xfff4f1),

            // Accent & decorative
            accent: rgb(0xa6583b),
            accent_hover: rgb(0xb8653f),
            accent_on_fill: rgb(0xfff4f1),
            selection: rgba(0xa6583b59),
            success: rgb(0x8bba92),
            field_dirty: rgb(0xa6583b),
            artwork_fallback_bg: rgb(0x3d352a),
            artwork_fallback_text: rgb(0xe7e2d7),

            // QR code
            qr_dark: rgb(0x000000),
            qr_light: rgb(0xffffff),

            // Scrollbar
            scrollbar_track: rgba(0x00000000),
            scrollbar_thumb: rgba(0xffffff26),
            scrollbar_thumb_hover: rgba(0xffffff40),
            scrollbar_thumb_active: rgba(0xffffff59),
            scrollbar_width: px(14.),

            // Reused layout sizes
            panel_width: px(320.),
            title_bar_height: px(34.),
            duration_column_width: px(88.),
        }
    }
}

#[cfg(test)]
mod tests;
