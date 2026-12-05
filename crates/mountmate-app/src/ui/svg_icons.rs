//! Embedded monochrome 1.5px-stroke SVG icon set and official SAI brand marks.
//!
//! Control icons use original geometric 20x20 SVG paths authored for SSH
//! MountMate under the repository MIT license, with explicit named black
//! strokes/fills so `iced::widget::svg` tinting (`svg::Style { color: Some(...) }`)
//! cleanly recolors icons across light, dark, disabled, and danger states.
//! Brand marks reuse the repository's official SAI MountMate vector artwork.

use iced::widget::svg;
use iced::{Color, ContentFit, Element, Length, Theme};

use super::theme::tokens;

const SAI_MOUNTMATE_LOGO_SVG: &[u8] = include_bytes!("sai-mountmate-logo.svg");
const SAI_MOUNTMATE_LOGO_DARK_SVG: &[u8] = include_bytes!("sai-mountmate-logo-dark.svg");
const SAI_MARK_SVG: &[u8] = include_bytes!("sai-mark.svg");
const SAI_MARK_DARK_SVG: &[u8] = include_bytes!("sai-mark-dark.svg");

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Icon {
    ServerStack,
    FolderOpen,
    Eject,
    Plus,
    MoreHorizontal,
    Search,
    Refresh,
    Settings,
    DirectTransfer,
    Terminal,
    Info,
    Close,
    ChevronUp,
    ChevronDown,
    ChevronLeft,
    ChevronRight,
    Trash,
    Edit,
    Document,
    Check,
    Alert,
    Tag,
    Sliders,
    Palette,
    HardDrive,
    Shield,
    Import,
    SaiMark,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum IconTone {
    Primary,
    Secondary,
    Muted,
    Disabled,
    Accent,
    OnAccent,
    OnDark,
    Danger,
    Success,
    Warning,
}

impl Icon {
    #[cfg(test)]
    const ALL: [Self; 28] = [
        Self::ServerStack,
        Self::FolderOpen,
        Self::Eject,
        Self::Plus,
        Self::MoreHorizontal,
        Self::Search,
        Self::Refresh,
        Self::Settings,
        Self::DirectTransfer,
        Self::Terminal,
        Self::Info,
        Self::Close,
        Self::ChevronUp,
        Self::ChevronDown,
        Self::ChevronLeft,
        Self::ChevronRight,
        Self::Trash,
        Self::Edit,
        Self::Document,
        Self::Check,
        Self::Alert,
        Self::Tag,
        Self::Sliders,
        Self::Palette,
        Self::HardDrive,
        Self::Shield,
        Self::Import,
        Self::SaiMark,
    ];

    const fn svg_bytes(self) -> &'static [u8] {
        match self {
            Self::ServerStack => br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20" fill="none" stroke="black" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><rect x="3" y="3.5" width="14" height="5" rx="1.5"/><rect x="3" y="11.5" width="14" height="5" rx="1.5"/><circle cx="6" cy="6" r="0.85" fill="black" stroke="none"/><circle cx="6" cy="14" r="0.85" fill="black" stroke="none"/></svg>"#,
            Self::FolderOpen => br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20" fill="none" stroke="black" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><path d="M3 6.5A1.5 1.5 0 0 1 4.5 5h3.3l1.7 1.7h6A1.5 1.5 0 0 1 17 8.2v6.3A1.5 1.5 0 0 1 15.5 16h-11A1.5 1.5 0 0 1 3 14.5v-8Z"/></svg>"#,
            Self::Eject => br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20" fill="none" stroke="black" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><path d="M10 4.5 4.8 11h10.4L10 4.5Z"/><path d="M4.8 14.5h10.4"/></svg>"#,
            Self::Plus => br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20" fill="none" stroke="black" stroke-width="1.6" stroke-linecap="round"><path d="M10 4.2v11.6M4.2 10h11.6"/></svg>"#,
            Self::MoreHorizontal => br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20" fill="black"><circle cx="4.5" cy="10" r="1.35"/><circle cx="10" cy="10" r="1.35"/><circle cx="15.5" cy="10" r="1.35"/></svg>"#,
            Self::Search => br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20" fill="none" stroke="black" stroke-width="1.5" stroke-linecap="round"><circle cx="8.8" cy="8.8" r="5.3"/><path d="m13 13 3.6 3.6"/></svg>"#,
            Self::Refresh => br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20" fill="none" stroke="black" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><path d="M16.2 10a6.2 6.2 0 1 1-1.6-4.2"/><path d="M16.2 3.8v3.1h-3.1"/></svg>"#,
            Self::Settings => br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20" fill="none" stroke="black" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><circle cx="10" cy="10" r="2.6"/><path d="M10 3.2v1.6M10 15.2v1.6M3.2 10h1.6M15.2 10h1.6M5.2 5.2l1.1 1.1M13.7 13.7l1.1 1.1M14.8 5.2l-1.1 1.1M6.3 13.7l-1.1 1.1"/></svg>"#,
            Self::DirectTransfer => br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20" fill="none" stroke="black" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><path d="M7.2 15.5v-11m0 0-2.7 2.7M7.2 4.5l2.7 2.7"/><path d="M12.8 4.5v11m0 0-2.7-2.7M12.8 15.5l2.7-2.7"/></svg>"#,
            Self::Terminal => br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20" fill="none" stroke="black" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><rect x="2.8" y="4" width="14.4" height="12" rx="2"/><path d="m6.2 8 2.4 2-2.4 2M10.5 12.2h3.2"/></svg>"#,
            Self::Info => br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20" fill="none" stroke="black" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><circle cx="10" cy="10" r="6.8"/><path d="M10 9.4v3.9"/><circle cx="10" cy="6.8" r="0.85" fill="black" stroke="none"/></svg>"#,
            Self::Close => br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20" fill="none" stroke="black" stroke-width="1.6" stroke-linecap="round"><path d="m5.5 5.5 9 9m0-9-9 9"/></svg>"#,
            Self::ChevronUp => br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20" fill="none" stroke="black" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round"><path d="m5.5 12.2 4.5-4.4 4.5 4.4"/></svg>"#,
            Self::ChevronDown => br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20" fill="none" stroke="black" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round"><path d="m5.5 7.8 4.5 4.4 4.5-4.4"/></svg>"#,
            Self::ChevronLeft => br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20" fill="none" stroke="black" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round"><path d="m12.2 5.5-4.4 4.5 4.4 4.5"/></svg>"#,
            Self::ChevronRight => br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20" fill="none" stroke="black" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round"><path d="m7.8 5.5 4.4 4.5-4.4 4.5"/></svg>"#,
            Self::Trash => br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20" fill="none" stroke="black" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><path d="M4.2 6h11.6M7.5 6V4.5A1.2 1.2 0 0 1 8.7 3.3h2.6a1.2 1.2 0 0 1 1.2 1.2V6m-6.7 0 .7 9.4a1.5 1.5 0 0 0 1.5 1.4h4a1.5 1.5 0 0 0 1.5-1.4L14.2 6"/></svg>"#,
            Self::Edit => br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20" fill="none" stroke="black" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><path d="M13.5 3.8a1.9 1.9 0 0 1 2.7 2.7l-8.4 8.4-3.6.9.9-3.6 8.4-8.4Z"/></svg>"#,
            Self::Document => br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20" fill="none" stroke="black" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><path d="M5.5 3.2h6.2l3.3 3.3v10.3a1.2 1.2 0 0 1-1.2 1.2H5.5a1.2 1.2 0 0 1-1.2-1.2V4.4a1.2 1.2 0 0 1 1.2-1.2Z"/><path d="M7.3 10h5.4M7.3 13.2h3.6"/></svg>"#,
            Self::Check => br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20" fill="none" stroke="black" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="m4.5 10.4 3.6 3.6 7.4-7.8"/></svg>"#,
            Self::Alert => br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20" fill="none" stroke="black" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><path d="M10 3.3 2.8 15.8h14.4L10 3.3Z"/><path d="M10 8.2v3.6"/><circle cx="10" cy="14" r="0.85" fill="black" stroke="none"/></svg>"#,
            Self::Tag => br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20" fill="none" stroke="black" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><path d="M3.5 10.2V4.5a1 1 0 0 1 1-1h5.7l6.3 6.3a1.4 1.4 0 0 1 0 2l-4.7 4.7a1.4 1.4 0 0 1-2 0l-6.3-6.3Z"/><circle cx="7.2" cy="7.2" r="1"/></svg>"#,
            Self::Sliders => br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20" fill="none" stroke="black" stroke-width="1.5" stroke-linecap="round"><path d="M3.5 6h4M11.5 6h5M3.5 14h8M15.5 14h1"/><circle cx="9.5" cy="6" r="1.8"/><circle cx="13.5" cy="14" r="1.8"/></svg>"#,
            Self::Palette => br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20" fill="none" stroke="black" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><path d="M10 3.2a6.8 6.8 0 1 0 0 13.6h1.2a1.6 1.6 0 0 0 1.2-2.6 1.4 1.4 0 0 1 1.1-2.3h1.3a2 2 0 0 0 2-2A6.8 6.8 0 0 0 10 3.2Z"/><circle cx="7" cy="8.5" r=".7" fill="black" stroke="none"/><circle cx="10" cy="6.8" r=".7" fill="black" stroke="none"/><circle cx="13" cy="8.5" r=".7" fill="black" stroke="none"/></svg>"#,
            Self::HardDrive => br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20" fill="none" stroke="black" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><path d="M3.5 12h13v3.5a1.5 1.5 0 0 1-1.5 1.5H5a1.5 1.5 0 0 1-1.5-1.5V12Z"/><path d="M3.5 12 5.4 4.8A1.5 1.5 0 0 1 6.85 3.7h6.3a1.5 1.5 0 0 1 1.45 1.1L16.5 12"/><circle cx="13.5" cy="14.5" r="0.85" fill="black" stroke="none"/></svg>"#,
            Self::Shield => br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20" fill="none" stroke="black" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><path d="M10 3 4.2 5.4v4.3c0 3.6 2.5 6.4 5.8 7.3 3.3-.9 5.8-3.7 5.8-7.3V5.4L10 3Z"/></svg>"#,
            Self::Import => br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20" fill="none" stroke="black" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><path d="M10 3.5v8.8m0 0-2.8-2.8M10 12.3l2.8-2.8"/><path d="M3.8 13.5v2a1.5 1.5 0 0 0 1.5 1.5h9.4a1.5 1.5 0 0 0 1.5-1.5v-2"/></svg>"#,
            Self::SaiMark => br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20" fill="none" stroke="black" stroke-width="1.4" stroke-linecap="round" stroke-linejoin="round"><ellipse cx="10" cy="10" rx="7.2" ry="3.1"/><ellipse cx="10" cy="10" rx="7.2" ry="3.1" transform="rotate(60 10 10)"/><ellipse cx="10" cy="10" rx="7.2" ry="3.1" transform="rotate(-60 10 10)"/><circle cx="10" cy="10" r="1.45" fill="black" stroke="none"/></svg>"#,
        }
    }
}

fn tone_color(theme: &Theme, tone: IconTone) -> Color {
    let t = tokens(theme);
    match tone {
        IconTone::Primary => t.ink_primary,
        IconTone::Secondary => t.ink_secondary,
        IconTone::Muted => t.ink_muted,
        IconTone::Disabled => Color {
            a: 0.38,
            ..t.ink_muted
        },
        IconTone::Accent => t.accent,
        IconTone::OnAccent => t.accent_ink,
        IconTone::OnDark => Color::from_rgb8(186, 186, 194),
        IconTone::Danger => t.danger,
        IconTone::Success => t.success,
        IconTone::Warning => t.warning,
    }
}

pub(crate) fn icon<'a, M: 'a>(kind: Icon, size: f32, tone: IconTone) -> Element<'a, M> {
    let disabled = matches!(tone, IconTone::Disabled);
    let widget = svg(svg::Handle::from_memory(kind.svg_bytes()))
        .width(Length::Fixed(size))
        .height(Length::Fixed(size))
        .content_fit(ContentFit::Contain)
        .style(move |theme, _status| {
            let mut color = tone_color(theme, tone);
            if disabled {
                color.a = 1.0;
            }
            svg::Style { color: Some(color) }
        });
    if disabled {
        widget.opacity(0.62_f32).into()
    } else {
        widget.into()
    }
}

pub(crate) fn sai_mountmate_logo<'a, M: 'a>(size: f32, dark: bool) -> Element<'a, M> {
    let bytes = if dark {
        SAI_MOUNTMATE_LOGO_DARK_SVG
    } else {
        SAI_MOUNTMATE_LOGO_SVG
    };
    svg(svg::Handle::from_memory(bytes))
        .width(Length::Fixed(size))
        .height(Length::Fixed(size))
        .content_fit(ContentFit::Contain)
        .into()
}

pub(crate) fn sai_mark<'a, M: 'a>(size: f32, dark: bool) -> Element<'a, M> {
    let bytes = if dark {
        SAI_MARK_DARK_SVG
    } else {
        SAI_MARK_SVG
    };
    svg(svg::Handle::from_memory(bytes))
        .width(Length::Fixed(size))
        .height(Length::Fixed(size))
        .content_fit(ContentFit::Contain)
        .into()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::theme::application_theme;
    use mountmate_core::{AccentColor, AppearanceMode};

    #[test]
    fn single_source_svgs_tint_across_light_dark_disabled_and_danger() {
        let light = application_theme(AppearanceMode::Light, AccentColor::Blue, false);
        let dark = application_theme(AppearanceMode::Dark, AccentColor::Blue, true);

        for kind in Icon::ALL {
            let svg_str = std::str::from_utf8(kind.svg_bytes()).expect("valid utf-8 svg");
            assert!(svg_str.starts_with("<svg "));
            assert!(svg_str.ends_with("</svg>"));
            assert!(!svg_str.contains('#'), "use named black for dynamic tint");
        }

        assert_ne!(
            tone_color(&light, IconTone::Primary),
            tone_color(&dark, IconTone::Primary)
        );
        assert!(tone_color(&light, IconTone::Disabled).a < 0.5);
        assert!(tone_color(&dark, IconTone::Disabled).a < 0.5);
        assert_ne!(
            tone_color(&light, IconTone::Danger),
            tone_color(&light, IconTone::Primary)
        );
    }

    #[test]
    fn brand_svgs_are_self_contained_vectors() {
        for bytes in [
            SAI_MOUNTMATE_LOGO_SVG,
            SAI_MOUNTMATE_LOGO_DARK_SVG,
            SAI_MARK_SVG,
            SAI_MARK_DARK_SVG,
        ] {
            let svg_str = std::str::from_utf8(bytes).expect("valid utf-8 brand svg");
            assert!(svg_str.starts_with("<svg "));
            assert!(svg_str.ends_with("</svg>"));
            assert!(!svg_str.contains("<image"));
            assert!(!svg_str.contains("data:"));
        }
    }
}
