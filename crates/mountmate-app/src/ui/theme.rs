//! Calibrated light and dark Apple-inspired palettes and widget styles.

use iced::widget::{
    button, checkbox, container, pick_list, progress_bar, rule, text, text_input, toggler,
};
use iced::{Background, Border, Color, Font, Shadow, Theme, Vector, font, theme::Palette};
use mountmate_core::{AccentColor, AppearanceMode};

pub(crate) const LIGHT_WINDOW_BG: Color =
    Color::from_rgb(245.0 / 255.0, 245.0 / 255.0, 247.0 / 255.0);
pub(crate) const DARK_WINDOW_BG: Color = Color::from_rgb(20.0 / 255.0, 21.0 / 255.0, 24.0 / 255.0);

const LIGHT_SURFACE: Color = Color::WHITE;
const LIGHT_SUBTLE: Color = Color::from_rgb(239.0 / 255.0, 239.0 / 255.0, 244.0 / 255.0);
const LIGHT_SIDEBAR: Color = Color::from_rgb(236.0 / 255.0, 236.0 / 255.0, 240.0 / 255.0);
const LIGHT_INK_PRIMARY: Color = Color::from_rgb(29.0 / 255.0, 29.0 / 255.0, 31.0 / 255.0);
const LIGHT_INK_SECONDARY: Color = Color::from_rgb(88.0 / 255.0, 88.0 / 255.0, 94.0 / 255.0);
const LIGHT_INK_MUTED: Color = Color::from_rgb(112.0 / 255.0, 112.0 / 255.0, 118.0 / 255.0);

const DARK_SURFACE: Color = Color::from_rgb(28.0 / 255.0, 30.0 / 255.0, 34.0 / 255.0);
const DARK_SUBTLE: Color = Color::from_rgb(38.0 / 255.0, 41.0 / 255.0, 48.0 / 255.0);
const DARK_SIDEBAR: Color = Color::from_rgb(24.0 / 255.0, 26.0 / 255.0, 30.0 / 255.0);
const DARK_INK_PRIMARY: Color = Color::from_rgb(245.0 / 255.0, 245.0 / 255.0, 247.0 / 255.0);
const DARK_INK_SECONDARY: Color = Color::from_rgb(168.0 / 255.0, 168.0 / 255.0, 176.0 / 255.0);
const DARK_INK_MUTED: Color = Color::from_rgb(142.0 / 255.0, 142.0 / 255.0, 150.0 / 255.0);

const LIGHT_SUCCESS: Color = Color::from_rgb(28.0 / 255.0, 128.0 / 255.0, 52.0 / 255.0);
const DARK_SUCCESS: Color = Color::from_rgb(48.0 / 255.0, 209.0 / 255.0, 88.0 / 255.0);
const LIGHT_WARNING: Color = Color::from_rgb(178.0 / 255.0, 80.0 / 255.0, 0.0);
const DARK_WARNING: Color = Color::from_rgb(1.0, 159.0 / 255.0, 10.0 / 255.0);
const LIGHT_DANGER: Color = Color::from_rgb(215.0 / 255.0, 0.0, 21.0 / 255.0);
const DARK_DANGER: Color = Color::from_rgb(1.0, 69.0 / 255.0, 58.0 / 255.0);

#[derive(Debug, Clone, Copy)]
pub(crate) struct SurfaceTokens {
    pub(crate) dark: bool,
    pub(crate) window_bg: Color,
    pub(crate) surface: Color,
    pub(crate) subtle: Color,
    pub(crate) sidebar: Color,
    pub(crate) hover_tint: Color,
    pub(crate) pressed_tint: Color,
    pub(crate) divider: Color,
    pub(crate) border_strong: Color,
    pub(crate) ink_primary: Color,
    pub(crate) ink_secondary: Color,
    pub(crate) ink_muted: Color,
    pub(crate) accent: Color,
    pub(crate) accent_fill: Color,
    pub(crate) accent_ink: Color,
    pub(crate) accent_soft: Color,
    pub(crate) success: Color,
    pub(crate) warning: Color,
    pub(crate) danger: Color,
    pub(crate) danger_soft: Color,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ProgressTone {
    Normal,
    Warning,
    Danger,
}

/// Platform-native UI font that covers both Latin and Simplified Chinese
/// cleanly so `cosmic-text` never cascades into mismatched fallback faces.
pub(crate) fn ui_font() -> Font {
    #[cfg(target_os = "windows")]
    {
        Font::with_name("Microsoft YaHei UI")
    }
    #[cfg(target_os = "macos")]
    {
        Font::with_name("PingFang SC")
    }
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    {
        Font::DEFAULT
    }
}

pub(crate) fn font_semibold() -> Font {
    Font {
        // Microsoft YaHei UI ships Regular (400) and Bold (700); requesting 600
        // causes cosmic-text on Windows to skip YaHei and fall back to Yu Gothic.
        #[cfg(target_os = "windows")]
        weight: font::Weight::Bold,
        #[cfg(not(target_os = "windows"))]
        weight: font::Weight::Semibold,
        ..ui_font()
    }
}

pub(crate) fn font_medium() -> Font {
    Font {
        #[cfg(target_os = "windows")]
        weight: font::Weight::Normal,
        #[cfg(not(target_os = "windows"))]
        weight: font::Weight::Medium,
        ..ui_font()
    }
}

pub(crate) fn font_mono_semibold() -> Font {
    Font {
        #[cfg(target_os = "windows")]
        weight: font::Weight::Bold,
        #[cfg(not(target_os = "windows"))]
        weight: font::Weight::Semibold,
        ..Font::MONOSPACE
    }
}

pub(crate) fn accent_swatch_color(accent: AccentColor, dark: bool) -> Color {
    match (accent, dark) {
        (AccentColor::Blue | AccentColor::Custom, false) => Color::from_rgb8(0, 102, 204),
        (AccentColor::Blue | AccentColor::Custom, true) => Color::from_rgb8(41, 151, 255),
        (AccentColor::Green, false) => Color::from_rgb8(28, 128, 52),
        (AccentColor::Green, true) => Color::from_rgb8(48, 209, 88),
        (AccentColor::Amber, false) => Color::from_rgb8(178, 80, 0),
        (AccentColor::Amber, true) => Color::from_rgb8(255, 159, 10),
        (AccentColor::Purple, false) => Color::from_rgb8(137, 68, 171),
        (AccentColor::Purple, true) => Color::from_rgb8(191, 90, 242),
    }
}

pub(crate) fn light_palette(accent: AccentColor) -> Palette {
    Palette {
        background: LIGHT_WINDOW_BG,
        text: LIGHT_INK_PRIMARY,
        primary: accent_swatch_color(accent, false),
        success: LIGHT_SUCCESS,
        warning: LIGHT_WARNING,
        danger: LIGHT_DANGER,
    }
}

pub(crate) fn dark_palette(accent: AccentColor) -> Palette {
    Palette {
        background: DARK_WINDOW_BG,
        text: DARK_INK_PRIMARY,
        primary: accent_swatch_color(accent, true),
        success: DARK_SUCCESS,
        warning: DARK_WARNING,
        danger: DARK_DANGER,
    }
}

pub(crate) fn application_theme(
    mode: AppearanceMode,
    accent: AccentColor,
    system_dark: bool,
) -> Theme {
    let dark = match mode {
        AppearanceMode::System => system_dark,
        AppearanceMode::Light => false,
        AppearanceMode::Dark => true,
    };
    let palette = if dark {
        dark_palette(accent)
    } else {
        light_palette(accent)
    };
    Theme::custom("SSH MountMate", palette)
}

pub(crate) fn tokens(theme: &Theme) -> SurfaceTokens {
    let palette = theme.palette();
    let dark = palette.background.relative_luminance() < 0.5;
    let accent = palette.primary;
    let accent_fill = primary_fill_color(accent, dark);
    let accent_ink = contrasting_ink(accent_fill);
    if dark {
        SurfaceTokens {
            dark: true,
            window_bg: DARK_WINDOW_BG,
            surface: DARK_SURFACE,
            subtle: DARK_SUBTLE,
            sidebar: DARK_SIDEBAR,
            hover_tint: Color::from_rgba(1.0, 1.0, 1.0, 0.07),
            pressed_tint: Color::from_rgba(1.0, 1.0, 1.0, 0.12),
            divider: Color::from_rgba(1.0, 1.0, 1.0, 0.08),
            border_strong: Color::from_rgba(1.0, 1.0, 1.0, 0.16),
            ink_primary: DARK_INK_PRIMARY,
            ink_secondary: DARK_INK_SECONDARY,
            ink_muted: DARK_INK_MUTED,
            accent,
            accent_fill,
            accent_ink,
            accent_soft: with_alpha(accent, 0.18),
            success: DARK_SUCCESS,
            warning: DARK_WARNING,
            danger: DARK_DANGER,
            danger_soft: with_alpha(DARK_DANGER, 0.16),
        }
    } else {
        SurfaceTokens {
            dark: false,
            window_bg: LIGHT_WINDOW_BG,
            surface: LIGHT_SURFACE,
            subtle: LIGHT_SUBTLE,
            sidebar: LIGHT_SIDEBAR,
            hover_tint: Color::from_rgba(0.0, 0.0, 0.0, 0.05),
            pressed_tint: Color::from_rgba(0.0, 0.0, 0.0, 0.09),
            divider: Color::from_rgba(0.0, 0.0, 0.0, 0.08),
            border_strong: Color::from_rgba(0.0, 0.0, 0.0, 0.15),
            ink_primary: LIGHT_INK_PRIMARY,
            ink_secondary: LIGHT_INK_SECONDARY,
            ink_muted: LIGHT_INK_MUTED,
            accent,
            accent_fill,
            accent_ink,
            accent_soft: with_alpha(accent, 0.12),
            success: LIGHT_SUCCESS,
            warning: LIGHT_WARNING,
            danger: LIGHT_DANGER,
            danger_soft: with_alpha(LIGHT_DANGER, 0.10),
        }
    }
}

fn primary_fill_color(accent: Color, dark: bool) -> Color {
    if !dark {
        return accent;
    }
    let dark_blue = accent_swatch_color(AccentColor::Blue, true);
    let is_dark_blue = (accent.r - dark_blue.r).abs() < 0.01
        && (accent.g - dark_blue.g).abs() < 0.01
        && (accent.b - dark_blue.b).abs() < 0.01;
    if is_dark_blue {
        Color::from_rgb8(0, 113, 227)
    } else {
        accent
    }
}

pub(crate) fn contrasting_ink(bg: Color) -> Color {
    let white_contrast = contrast_ratio(bg, Color::WHITE);
    let dark_contrast = contrast_ratio(bg, DARK_WINDOW_BG);
    if white_contrast >= dark_contrast {
        Color::WHITE
    } else {
        DARK_WINDOW_BG
    }
}

fn contrast_ratio(first: Color, second: Color) -> f32 {
    let a = first.relative_luminance();
    let b = second.relative_luminance();
    let lighter = a.max(b);
    let darker = a.min(b);
    (lighter + 0.05) / (darker + 0.05)
}

fn with_alpha(color: Color, a: f32) -> Color {
    Color { a, ..color }
}

fn shift_color(color: Color, delta: f32) -> Color {
    Color {
        r: (color.r + delta).clamp(0.0, 1.0),
        g: (color.g + delta).clamp(0.0, 1.0),
        b: (color.b + delta).clamp(0.0, 1.0),
        a: color.a,
    }
}

// ---------------------------------------------------------------------------
// 4-tier button system: Primary, Secondary, Ghost, Destructive
// ---------------------------------------------------------------------------

pub(crate) fn button_primary(theme: &Theme, status: button::Status) -> button::Style {
    let t = tokens(theme);
    let (bg, fg) = match status {
        button::Status::Active => (t.accent_fill, t.accent_ink),
        button::Status::Hovered => (
            shift_color(t.accent_fill, if t.dark { 0.06 } else { -0.05 }),
            t.accent_ink,
        ),
        button::Status::Pressed => (
            shift_color(t.accent_fill, if t.dark { -0.06 } else { -0.10 }),
            t.accent_ink,
        ),
        button::Status::Disabled => (
            with_alpha(t.accent_fill, 0.35),
            with_alpha(t.accent_ink, 0.7),
        ),
    };
    button::Style {
        background: Some(Background::Color(bg)),
        text_color: fg,
        border: Border {
            color: Color::TRANSPARENT,
            width: 0.0,
            radius: 8.0.into(),
        },
        shadow: Shadow::default(),
        snap: true,
    }
}

pub(crate) fn button_secondary(theme: &Theme, status: button::Status) -> button::Style {
    let t = tokens(theme);
    let (bg, fg, border_color) = match status {
        button::Status::Active => (t.subtle, t.ink_primary, t.divider),
        button::Status::Hovered => (
            shift_color(t.subtle, if t.dark { 0.05 } else { -0.04 }),
            t.ink_primary,
            t.border_strong,
        ),
        button::Status::Pressed => (
            shift_color(t.subtle, if t.dark { 0.09 } else { -0.08 }),
            t.ink_primary,
            t.border_strong,
        ),
        button::Status::Disabled => (
            with_alpha(t.subtle, 0.55),
            with_alpha(t.ink_secondary, 0.5),
            with_alpha(t.divider, 0.5),
        ),
    };
    button::Style {
        background: Some(Background::Color(bg)),
        text_color: fg,
        border: Border {
            color: border_color,
            width: 1.0,
            radius: 8.0.into(),
        },
        shadow: Shadow::default(),
        snap: true,
    }
}

pub(crate) fn button_ghost(theme: &Theme, status: button::Status) -> button::Style {
    let t = tokens(theme);
    let (bg, fg) = match status {
        button::Status::Active => (None, t.ink_secondary),
        button::Status::Hovered => (Some(Background::Color(t.hover_tint)), t.ink_primary),
        button::Status::Pressed => (Some(Background::Color(t.pressed_tint)), t.ink_primary),
        button::Status::Disabled => (None, with_alpha(t.ink_muted, 0.62)),
    };
    button::Style {
        background: bg,
        text_color: fg,
        border: Border {
            color: Color::TRANSPARENT,
            width: 0.0,
            radius: 8.0.into(),
        },
        shadow: Shadow::default(),
        snap: true,
    }
}

pub(crate) fn button_menu_item(theme: &Theme, status: button::Status) -> button::Style {
    let t = tokens(theme);
    let (bg, fg) = match status {
        button::Status::Active => (None, t.ink_primary),
        button::Status::Hovered => (Some(Background::Color(t.hover_tint)), t.ink_primary),
        button::Status::Pressed => (Some(Background::Color(t.pressed_tint)), t.ink_primary),
        button::Status::Disabled => (None, with_alpha(t.ink_muted, 0.62)),
    };
    button::Style {
        background: bg,
        text_color: fg,
        border: Border {
            color: Color::TRANSPARENT,
            width: 0.0,
            radius: 6.0.into(),
        },
        shadow: Shadow::default(),
        snap: true,
    }
}

pub(crate) fn button_destructive(theme: &Theme, status: button::Status) -> button::Style {
    let t = tokens(theme);
    let (bg, fg) = match status {
        button::Status::Active => (None, t.danger),
        button::Status::Hovered => (Some(Background::Color(t.danger_soft)), t.danger),
        button::Status::Pressed => (
            Some(Background::Color(with_alpha(t.danger, 0.22))),
            t.danger,
        ),
        button::Status::Disabled => (None, with_alpha(t.ink_muted, 0.62)),
    };
    button::Style {
        background: bg,
        text_color: fg,
        border: Border {
            color: Color::TRANSPARENT,
            width: 0.0,
            radius: 8.0.into(),
        },
        shadow: Shadow::default(),
        snap: true,
    }
}

pub(crate) fn button_destructive_solid(theme: &Theme, status: button::Status) -> button::Style {
    let t = tokens(theme);
    let ink = contrasting_ink(t.danger);
    let bg = match status {
        button::Status::Active => t.danger,
        button::Status::Hovered => shift_color(t.danger, if t.dark { 0.06 } else { -0.06 }),
        button::Status::Pressed => shift_color(t.danger, -0.10),
        button::Status::Disabled => with_alpha(t.danger, 0.4),
    };
    button::Style {
        background: Some(Background::Color(bg)),
        text_color: ink,
        border: Border {
            color: Color::TRANSPARENT,
            width: 0.0,
            radius: 8.0.into(),
        },
        shadow: Shadow::default(),
        snap: true,
    }
}

pub(crate) fn button_pill(theme: &Theme, status: button::Status, selected: bool) -> button::Style {
    let t = tokens(theme);
    if selected {
        let bg = match status {
            button::Status::Hovered => with_alpha(t.accent, if t.dark { 0.24 } else { 0.16 }),
            button::Status::Pressed => with_alpha(t.accent, if t.dark { 0.30 } else { 0.22 }),
            _ => t.accent_soft,
        };
        return button::Style {
            background: Some(Background::Color(bg)),
            text_color: t.accent,
            border: Border {
                color: with_alpha(t.accent, 0.35),
                width: 1.0,
                radius: 999.0.into(),
            },
            shadow: Shadow::default(),
            snap: true,
        };
    }
    let (bg, fg) = match status {
        button::Status::Active => (t.subtle, t.ink_secondary),
        button::Status::Hovered => (t.hover_tint, t.ink_primary),
        button::Status::Pressed => (t.pressed_tint, t.ink_primary),
        button::Status::Disabled => (with_alpha(t.subtle, 0.5), with_alpha(t.ink_muted, 0.5)),
    };
    button::Style {
        background: Some(Background::Color(bg)),
        text_color: fg,
        border: Border {
            color: t.divider,
            width: 1.0,
            radius: 999.0.into(),
        },
        shadow: Shadow::default(),
        snap: true,
    }
}

pub(crate) fn button_segment(
    theme: &Theme,
    status: button::Status,
    selected: bool,
) -> button::Style {
    let t = tokens(theme);
    if selected {
        let bg = if t.dark { t.subtle } else { Color::WHITE };
        return button::Style {
            background: Some(Background::Color(bg)),
            text_color: t.ink_primary,
            border: Border {
                color: t.border_strong,
                width: 1.0,
                radius: 8.0.into(),
            },
            shadow: Shadow::default(),
            snap: true,
        };
    }
    let (bg, fg) = match status {
        button::Status::Active => (None, t.ink_secondary),
        button::Status::Hovered => (Some(Background::Color(t.hover_tint)), t.ink_primary),
        button::Status::Pressed => (Some(Background::Color(t.pressed_tint)), t.ink_primary),
        button::Status::Disabled => (None, with_alpha(t.ink_muted, 0.62)),
    };
    button::Style {
        background: bg,
        text_color: fg,
        border: Border {
            color: Color::TRANSPARENT,
            width: 0.0,
            radius: 8.0.into(),
        },
        shadow: Shadow::default(),
        snap: true,
    }
}

pub(crate) fn button_directory_row(
    theme: &Theme,
    status: button::Status,
    selected: bool,
) -> button::Style {
    let t = tokens(theme);
    let (bg, border_color) = if selected {
        let base_alpha = if t.dark { 0.14 } else { 0.08 };
        let alpha = match status {
            button::Status::Hovered => base_alpha + 0.05,
            button::Status::Pressed => base_alpha + 0.09,
            _ => base_alpha,
        };
        (
            Some(Background::Color(with_alpha(t.accent, alpha))),
            with_alpha(t.accent, 0.30),
        )
    } else {
        let bg = match status {
            button::Status::Active => None,
            button::Status::Hovered => Some(Background::Color(t.hover_tint)),
            button::Status::Pressed => Some(Background::Color(t.pressed_tint)),
            button::Status::Disabled => None,
        };
        (bg, Color::TRANSPARENT)
    };
    button::Style {
        background: bg,
        text_color: t.ink_primary,
        border: Border {
            color: border_color,
            width: if selected { 1.0 } else { 0.0 },
            radius: 9.0.into(),
        },
        shadow: Shadow::default(),
        snap: true,
    }
}

pub(crate) fn button_sidebar_item(
    theme: &Theme,
    status: button::Status,
    selected: bool,
) -> button::Style {
    let t = tokens(theme);
    let (bg, fg) = if selected {
        (Some(Background::Color(t.accent_soft)), t.accent)
    } else {
        match status {
            button::Status::Active => (None, t.ink_primary),
            button::Status::Hovered => (Some(Background::Color(t.hover_tint)), t.ink_primary),
            button::Status::Pressed => (Some(Background::Color(t.pressed_tint)), t.ink_primary),
            button::Status::Disabled => (None, with_alpha(t.ink_muted, 0.62)),
        }
    };
    button::Style {
        background: bg,
        text_color: fg,
        border: Border {
            color: Color::TRANSPARENT,
            width: 0.0,
            radius: 8.0.into(),
        },
        shadow: Shadow::default(),
        snap: true,
    }
}

pub(crate) fn button_choice_card(
    theme: &Theme,
    status: button::Status,
    selected: bool,
) -> button::Style {
    let t = tokens(theme);
    let (bg, border_color, border_width) = if selected {
        (t.surface, t.accent, 1.5)
    } else {
        match status {
            button::Status::Hovered => (
                shift_color(t.surface, if t.dark { 0.03 } else { -0.01 }),
                t.border_strong,
                1.0,
            ),
            button::Status::Pressed => (t.subtle, t.border_strong, 1.0),
            _ => (t.surface, t.divider, 1.0),
        }
    };
    button::Style {
        background: Some(Background::Color(bg)),
        text_color: t.ink_primary,
        border: Border {
            color: border_color,
            width: border_width,
            radius: 10.0.into(),
        },
        shadow: Shadow::default(),
        snap: true,
    }
}

pub(crate) fn button_accent_dot(
    theme: &Theme,
    _status: button::Status,
    swatch: Color,
    selected: bool,
) -> button::Style {
    let t = tokens(theme);
    button::Style {
        background: Some(Background::Color(swatch)),
        text_color: contrasting_ink(swatch),
        border: Border {
            color: if selected { t.ink_primary } else { t.divider },
            width: if selected { 2.0 } else { 1.0 },
            radius: 999.0.into(),
        },
        shadow: Shadow::default(),
        snap: true,
    }
}

// ---------------------------------------------------------------------------
// Surface & Container Styles
// ---------------------------------------------------------------------------

pub(crate) fn canvas(theme: &Theme) -> container::Style {
    let t = tokens(theme);
    container::Style::default()
        .background(t.window_bg)
        .color(t.ink_primary)
}

pub(crate) fn top_bar(theme: &Theme) -> container::Style {
    let t = tokens(theme);
    container::Style::default()
        .background(t.window_bg)
        .color(t.ink_primary)
}

pub(crate) fn card(theme: &Theme) -> container::Style {
    let t = tokens(theme);
    container::Style::default()
        .background(t.surface)
        .color(t.ink_primary)
        .border(Border {
            color: t.divider,
            width: 1.0,
            radius: 12.0.into(),
        })
}

pub(crate) fn subtle_panel(theme: &Theme) -> container::Style {
    let t = tokens(theme);
    container::Style::default()
        .background(t.subtle)
        .color(t.ink_primary)
        .border(Border {
            color: t.divider,
            width: 1.0,
            radius: 10.0.into(),
        })
}

pub(crate) fn sidebar(theme: &Theme) -> container::Style {
    let t = tokens(theme);
    container::Style::default()
        .background(t.sidebar)
        .color(t.ink_primary)
}

pub(crate) fn popup_window_frame(theme: &Theme) -> container::Style {
    let t = tokens(theme);
    container::Style {
        background: Some(Background::Color(t.surface)),
        text_color: Some(t.ink_primary),
        border: Border {
            color: t.border_strong,
            width: 1.0,
            radius: 0.0.into(),
        },
        shadow: Shadow::default(),
        snap: true,
    }
}

pub(crate) fn popover_menu(theme: &Theme) -> container::Style {
    let t = tokens(theme);
    container::Style {
        text_color: Some(t.ink_primary),
        background: Some(Background::Color(t.surface)),
        border: Border {
            color: t.border_strong,
            width: 1.0,
            radius: 10.0.into(),
        },
        shadow: Shadow {
            color: Color::from_rgba(0.0, 0.0, 0.0, if t.dark { 0.35 } else { 0.12 }),
            offset: Vector::new(0.0, 4.0),
            blur_radius: 8.0,
        },
        snap: true,
    }
}

pub(crate) fn transfer_capsule(theme: &Theme) -> container::Style {
    let t = tokens(theme);
    container::Style {
        text_color: Some(t.ink_primary),
        background: Some(Background::Color(t.surface)),
        border: Border {
            color: t.border_strong,
            width: 1.0,
            radius: 12.0.into(),
        },
        shadow: Shadow {
            color: Color::from_rgba(0.0, 0.0, 0.0, if t.dark { 0.30 } else { 0.08 }),
            offset: Vector::new(0.0, 2.0),
            blur_radius: 6.0,
        },
        snap: true,
    }
}

pub(crate) fn error_callout(theme: &Theme) -> container::Style {
    let t = tokens(theme);
    container::Style::default()
        .background(t.danger_soft)
        .color(t.danger)
        .border(Border {
            color: with_alpha(t.danger, 0.28),
            width: 1.0,
            radius: 8.0.into(),
        })
}

pub(crate) fn modal_backdrop(_theme: &Theme) -> container::Style {
    container::Style::default().background(Color::from_rgba(0.0, 0.0, 0.0, 0.42))
}

pub(crate) fn modal_sheet(theme: &Theme) -> container::Style {
    let t = tokens(theme);
    container::Style {
        text_color: Some(t.ink_primary),
        background: Some(Background::Color(t.surface)),
        border: Border {
            color: t.border_strong,
            width: 1.0,
            radius: 14.0.into(),
        },
        shadow: Shadow {
            color: Color::from_rgba(0.0, 0.0, 0.0, if t.dark { 0.45 } else { 0.16 }),
            offset: Vector::new(0.0, 6.0),
            blur_radius: 8.0,
        },
        snap: true,
    }
}

pub(crate) fn tooltip_card(theme: &Theme) -> container::Style {
    let t = tokens(theme);
    container::Style::default()
        .background(t.surface)
        .color(t.ink_primary)
        .border(Border {
            color: t.border_strong,
            width: 1.0,
            radius: 8.0.into(),
        })
}

pub(crate) fn pill_badge(theme: &Theme) -> container::Style {
    let t = tokens(theme);
    container::Style::default()
        .background(t.subtle)
        .color(t.ink_secondary)
        .border(Border {
            color: t.divider,
            width: 1.0,
            radius: 999.0.into(),
        })
}

pub(crate) fn status_pill_success(theme: &Theme) -> container::Style {
    let t = tokens(theme);
    container::Style::default()
        .background(with_alpha(t.success, if t.dark { 0.18 } else { 0.11 }))
        .color(t.success)
        .border(Border {
            color: with_alpha(t.success, if t.dark { 0.34 } else { 0.24 }),
            width: 1.0,
            radius: 999.0.into(),
        })
}

pub(crate) fn toast_capsule(theme: &Theme) -> container::Style {
    let t = tokens(theme);
    let (bg, border_alpha, shadow_alpha) = if t.dark {
        (Color::from_rgb8(44, 46, 53), 0.16, 0.45)
    } else {
        (Color::from_rgb8(29, 29, 31), 0.12, 0.18)
    };
    container::Style {
        text_color: Some(DARK_INK_PRIMARY),
        background: Some(Background::Color(bg)),
        border: Border {
            color: Color::from_rgba(1.0, 1.0, 1.0, border_alpha),
            width: 1.0,
            radius: 999.0.into(),
        },
        shadow: Shadow {
            color: Color::from_rgba(0.0, 0.0, 0.0, shadow_alpha),
            offset: Vector::new(0.0, 6.0),
            blur_radius: 16.0,
        },
        snap: true,
    }
}

pub(crate) fn toast_dismiss_button(_theme: &Theme, status: button::Status) -> button::Style {
    let bg = match status {
        button::Status::Hovered => Some(Color::from_rgba(1.0, 1.0, 1.0, 0.12)),
        button::Status::Pressed => Some(Color::from_rgba(1.0, 1.0, 1.0, 0.20)),
        button::Status::Active | button::Status::Disabled => None,
    }
    .map(Background::Color);
    button::Style {
        background: bg,
        text_color: DARK_INK_SECONDARY,
        border: Border {
            color: Color::TRANSPARENT,
            width: 0.0,
            radius: 999.0.into(),
        },
        shadow: Shadow::default(),
        snap: true,
    }
}

pub(crate) fn toast_dot_color(level: crate::program_log::Level) -> Color {
    match level {
        crate::program_log::Level::Info => DARK_SUCCESS,
        crate::program_log::Level::Warning => DARK_WARNING,
        crate::program_log::Level::Error => DARK_DANGER,
    }
}

pub(crate) fn status_pill(theme: &Theme, danger: bool) -> container::Style {
    let t = tokens(theme);
    let (bg, fg, border_color) = if danger {
        (t.danger_soft, t.danger, with_alpha(t.danger, 0.28))
    } else {
        (
            with_alpha(t.warning, if t.dark { 0.16 } else { 0.12 }),
            t.warning,
            with_alpha(t.warning, 0.30),
        )
    };
    container::Style::default()
        .background(bg)
        .color(fg)
        .border(Border {
            color: border_color,
            width: 1.0,
            radius: 999.0.into(),
        })
}

pub(crate) fn accent_badge(theme: &Theme) -> container::Style {
    let t = tokens(theme);
    container::Style::default()
        .background(t.accent_soft)
        .color(t.accent)
        .border(Border {
            color: Color::TRANSPARENT,
            width: 0.0,
            radius: 999.0.into(),
        })
}

pub(crate) fn logo_tile(theme: &Theme, radius: f32) -> container::Style {
    let t = tokens(theme);
    let (bg, border_color) = if t.dark {
        (
            Color::from_rgb8(29, 38, 54),
            Color::from_rgba(124.0 / 255.0, 192.0 / 255.0, 1.0, 0.22),
        )
    } else {
        (Color::WHITE, t.divider)
    };
    container::Style::default().background(bg).border(Border {
        color: border_color,
        width: 1.0,
        radius: radius.into(),
    })
}

pub(crate) fn drive_tile(theme: &Theme, mounted: bool, has_error: bool) -> container::Style {
    let t = tokens(theme);
    let bg = if has_error {
        t.danger_soft
    } else if mounted {
        t.accent_soft
    } else {
        t.subtle
    };
    container::Style::default().background(bg).border(Border {
        color: Color::TRANSPARENT,
        width: 0.0,
        radius: 10.0.into(),
    })
}

pub(crate) fn check_indicator(theme: &Theme, checked: bool, disabled: bool) -> container::Style {
    let t = tokens(theme);
    let (bg, border_color) = if checked {
        let fill = if disabled {
            with_alpha(t.accent_fill, 0.42)
        } else {
            t.accent_fill
        };
        (fill, fill)
    } else if disabled {
        (with_alpha(t.subtle, 0.55), with_alpha(t.divider, 0.75))
    } else {
        (t.surface, t.border_strong)
    };
    container::Style::default().background(bg).border(Border {
        color: border_color,
        width: 1.0,
        radius: 5.0.into(),
    })
}

pub(crate) fn mount_pill(theme: &Theme) -> container::Style {
    let t = tokens(theme);
    container::Style::default()
        .background(t.subtle)
        .color(t.ink_secondary)
        .border(Border {
            color: t.divider,
            width: 1.0,
            radius: 5.0.into(),
        })
}

pub(crate) fn soft_limit_tick(theme: &Theme) -> rule::Style {
    let t = tokens(theme);
    let color = if t.dark {
        Color::from_rgba(245.0 / 255.0, 245.0 / 255.0, 247.0 / 255.0, 0.60)
    } else {
        Color::from_rgba(29.0 / 255.0, 29.0 / 255.0, 31.0 / 255.0, 0.48)
    };
    rule::Style {
        color,
        radius: 1.0.into(),
        fill_mode: rule::FillMode::Full,
        snap: true,
    }
}

// ---------------------------------------------------------------------------
// Input, PickList, Rule, Progress Bar & Text Styles
// ---------------------------------------------------------------------------

pub(crate) fn input(theme: &Theme, status: text_input::Status) -> text_input::Style {
    let t = tokens(theme);
    let (bg, border_color, border_width) = match status {
        text_input::Status::Active => (t.surface, t.border_strong, 1.0),
        text_input::Status::Hovered => (t.surface, with_alpha(t.ink_secondary, 0.5), 1.0),
        text_input::Status::Focused { .. } => (t.surface, t.accent, 1.5),
        text_input::Status::Disabled => (t.subtle, t.divider, 1.0),
    };
    text_input::Style {
        background: Background::Color(bg),
        border: Border {
            color: border_color,
            width: border_width,
            radius: 8.0.into(),
        },
        icon: t.ink_secondary,
        placeholder: if matches!(status, text_input::Status::Disabled) {
            with_alpha(t.ink_muted, 0.65)
        } else {
            t.ink_secondary
        },
        value: if matches!(status, text_input::Status::Disabled) {
            t.ink_muted
        } else {
            t.ink_primary
        },
        selection: t.accent_soft,
    }
}

pub(crate) fn search_input(theme: &Theme, status: text_input::Status) -> text_input::Style {
    let t = tokens(theme);
    let (bg, border_color, border_width) = match status {
        text_input::Status::Focused { .. } => (t.surface, t.accent, 1.5),
        text_input::Status::Hovered => (t.subtle, t.border_strong, 1.0),
        _ => (t.subtle, t.divider, 1.0),
    };
    text_input::Style {
        background: Background::Color(bg),
        border: Border {
            color: border_color,
            width: border_width,
            radius: 8.0.into(),
        },
        icon: t.ink_secondary,
        placeholder: t.ink_secondary,
        value: t.ink_primary,
        selection: t.accent_soft,
    }
}

pub(crate) fn pick_list_style(
    theme: &Theme,
    status: pick_list::Status,
    locked: bool,
) -> pick_list::Style {
    let t = tokens(theme);
    let mut style = pick_list::default(theme, status);
    if locked {
        style.background = Background::Color(t.subtle);
        style.text_color = t.ink_muted;
        style.placeholder_color = t.ink_muted;
        style.handle_color = t.ink_muted;
        style.border = Border {
            color: t.divider,
            width: 1.0,
            radius: 8.0.into(),
        };
        return style;
    }
    let border_color = match status {
        pick_list::Status::Opened { .. } => t.accent,
        pick_list::Status::Hovered => with_alpha(t.ink_secondary, 0.5),
        _ => t.border_strong,
    };
    style.background = Background::Color(t.surface);
    style.text_color = t.ink_primary;
    style.placeholder_color = t.ink_secondary;
    style.handle_color = t.ink_secondary;
    style.border = Border {
        color: border_color,
        width: 1.0,
        radius: 8.0.into(),
    };
    style
}

pub(crate) fn hairline_rule(theme: &Theme) -> rule::Style {
    let t = tokens(theme);
    rule::Style {
        color: t.divider,
        radius: 0.0.into(),
        fill_mode: rule::FillMode::Full,
        snap: true,
    }
}

pub(crate) fn progress_thin(theme: &Theme, tone: ProgressTone) -> progress_bar::Style {
    let t = tokens(theme);
    let fill = match tone {
        ProgressTone::Normal => t.accent,
        ProgressTone::Warning => t.warning,
        ProgressTone::Danger => t.danger,
    };
    let track = if t.dark {
        t.subtle
    } else {
        Color::from_rgb8(220, 223, 230)
    };
    progress_bar::Style {
        background: Background::Color(track),
        bar: Background::Color(fill),
        border: Border {
            color: Color::TRANSPARENT,
            width: 0.0,
            radius: 999.0.into(),
        },
    }
}

pub(crate) fn checkbox_style(theme: &Theme, status: checkbox::Status) -> checkbox::Style {
    let t = tokens(theme);
    let (bg, icon_color, border_color) = match status {
        checkbox::Status::Active { is_checked: true } => {
            (t.accent_fill, Color::WHITE, t.accent_fill)
        }
        checkbox::Status::Hovered { is_checked: true } => {
            let hover = shift_color(t.accent_fill, if t.dark { 0.06 } else { -0.05 });
            (hover, Color::WHITE, hover)
        }
        checkbox::Status::Disabled { is_checked: true } => (
            with_alpha(t.accent_fill, 0.42),
            with_alpha(Color::WHITE, 0.78),
            Color::TRANSPARENT,
        ),
        checkbox::Status::Active { is_checked: false } => {
            (t.surface, t.ink_primary, t.border_strong)
        }
        checkbox::Status::Hovered { is_checked: false } => (t.subtle, t.ink_primary, t.accent),
        checkbox::Status::Disabled { is_checked: false } => (
            with_alpha(t.subtle, 0.55),
            t.ink_muted,
            with_alpha(t.divider, 0.75),
        ),
    };
    checkbox::Style {
        background: Background::Color(bg),
        icon_color,
        border: Border {
            color: border_color,
            width: 1.0,
            radius: 5.0.into(),
        },
        text_color: Some(t.ink_primary),
    }
}

pub(crate) fn toggler_style(theme: &Theme, status: toggler::Status) -> toggler::Style {
    let t = tokens(theme);
    let (track, knob, track_border) = match status {
        toggler::Status::Active { is_toggled: true } => {
            (t.accent_fill, Color::WHITE, Color::TRANSPARENT)
        }
        toggler::Status::Hovered { is_toggled: true } => (
            shift_color(t.accent_fill, if t.dark { 0.06 } else { -0.05 }),
            Color::WHITE,
            Color::TRANSPARENT,
        ),
        toggler::Status::Disabled { is_toggled: true } => (
            with_alpha(t.accent_fill, 0.38),
            with_alpha(Color::WHITE, 0.72),
            Color::TRANSPARENT,
        ),
        toggler::Status::Active { is_toggled: false } => (
            if t.dark {
                Color::from_rgb8(62, 66, 76)
            } else {
                Color::from_rgb8(210, 212, 218)
            },
            if t.dark {
                Color::from_rgb8(232, 234, 240)
            } else {
                Color::WHITE
            },
            t.divider,
        ),
        toggler::Status::Hovered { is_toggled: false } => (
            if t.dark {
                Color::from_rgb8(76, 80, 92)
            } else {
                Color::from_rgb8(194, 196, 204)
            },
            Color::WHITE,
            t.border_strong,
        ),
        toggler::Status::Disabled { is_toggled: false } => (
            with_alpha(t.subtle, 0.7),
            with_alpha(t.ink_muted, 0.6),
            t.divider,
        ),
    };
    toggler::Style {
        background: Background::Color(track),
        background_border_width: if track_border.a > 0.0 { 1.0 } else { 0.0 },
        background_border_color: track_border,
        foreground: Background::Color(knob),
        foreground_border_width: 0.0,
        foreground_border_color: Color::TRANSPARENT,
        text_color: Some(t.ink_primary),
        border_radius: None,
        padding_ratio: 0.12,
    }
}

pub(crate) fn text_primary(theme: &Theme) -> text::Style {
    text::Style {
        color: Some(tokens(theme).ink_primary),
    }
}

pub(crate) fn text_secondary(theme: &Theme) -> text::Style {
    text::Style {
        color: Some(tokens(theme).ink_secondary),
    }
}

pub(crate) fn text_muted(theme: &Theme) -> text::Style {
    text::Style {
        color: Some(tokens(theme).ink_muted),
    }
}

pub(crate) fn text_accent(theme: &Theme) -> text::Style {
    text::Style {
        color: Some(tokens(theme).accent),
    }
}

pub(crate) fn text_warning(theme: &Theme) -> text::Style {
    text::Style {
        color: Some(tokens(theme).warning),
    }
}

pub(crate) fn text_danger(theme: &Theme) -> text::Style {
    text::Style {
        color: Some(tokens(theme).danger),
    }
}
