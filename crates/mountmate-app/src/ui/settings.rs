//! macOS-style Preferences view: 160px left category sidebar + clean right
//! grouped forms, visual theme preview cards, accent swatches, and 3-tier cache presets.

use iced::widget::{
    Space, button, column, container, pick_list, progress_bar, row, scrollable, stack, text,
    text_input, toggler,
};
use iced::{Border, Center, Color, Element, Fill, Length};
use mountmate_core::winfsp;
use mountmate_core::{
    APP_NAME, AccentColor, AppearanceMode, CredentialStorage, FontScale, MountBackend, VERSION,
};

use super::components::{StatusTone, hairline, status_dot, top_bar, vertical_hairline};
use super::svg_icons::{Icon, IconTone, icon, sai_mountmate_logo};
use super::theme::{self, ProgressTone};
use super::{CachePreset, SettingsSection, UiMessage};
use crate::i18n::{LanguagePreference as Language, Locale, TextKey};
use crate::{
    App, CUSTOM_SETTING_FOCUS_SCOPE, CacheMode, Message, SettingKind, SettingsDraft, SettingsField,
    auto_transfer_help, automatic_install_blocked_message, credential_storage_help, custom_units,
    file_manager_settings_visible, format_bytes, localized_choices, mount_backend_help,
    mount_backend_settings_visible, setting_picker, settings_folder_input, settings_help,
    vfs_cache_mode_help,
};

pub(crate) fn view(app: &App) -> Element<'_, Message> {
    let locale = app.locale();
    let Some(draft) = &app.settings_draft else {
        return container(text(locale.text(TextKey::SettingsUnavailable)))
            .padding(24)
            .width(Fill)
            .height(Fill)
            .style(theme::canvas)
            .into();
    };

    let header = top_bar(
        row![
            button(
                row![
                    icon(Icon::ChevronLeft, 15.0, IconTone::Secondary),
                    text(locale.text(TextKey::Cancel))
                        .size(13)
                        .font(theme::font_medium()),
                ]
                .spacing(4)
                .align_y(Center),
            )
            .padding([5, 10])
            .style(theme::button_ghost)
            .on_press_maybe((!app.editor_saving).then_some(Message::CancelEditor)),
            text(match locale {
                Locale::English => "Preferences",
                Locale::Chinese => "偏好设置",
            })
            .size(16)
            .font(theme::font_semibold()),
        ]
        .spacing(8)
        .align_y(Center),
        button(
            text(if app.editor_saving {
                locale.text(TextKey::Saving)
            } else {
                locale.text(TextKey::Save)
            })
            .size(13)
            .font(theme::font_medium()),
        )
        .padding([6, 16])
        .style(theme::button_primary)
        .on_press_maybe((!app.editor_saving).then_some(Message::SaveSettings)),
    );

    if app.editor_saving {
        return container(
            column![
                header,
                container(
                    text(match locale {
                        Locale::English => "Saving preferences…",
                        Locale::Chinese => "正在保存设置…",
                    })
                    .size(14)
                    .style(theme::text_secondary),
                )
                .width(Fill)
                .height(Fill)
                .center_x(Fill)
                .center_y(Fill),
            ]
            .width(Fill)
            .height(Fill),
        )
        .width(Fill)
        .height(Fill)
        .style(theme::canvas)
        .into();
    }

    let sidebar = sidebar_nav(app.ui.settings_section, locale);
    let detail_content = match app.ui.settings_section {
        SettingsSection::General => general_section(app, draft, locale),
        SettingsSection::Appearance => appearance_section(app, draft, locale),
        SettingsSection::TransfersAndCache => transfers_cache_section(app, draft, locale),
        SettingsSection::Advanced => advanced_section(app, draft, locale),
    };

    let split_body = row![
        sidebar,
        vertical_hairline(),
        scrollable(
            container(detail_content)
                .padding([20, 24])
                .width(Fill)
                .max_width(720),
        )
        .width(Fill)
        .height(Fill),
    ]
    .width(Fill)
    .height(Fill);

    let base: Element<'_, Message> =
        container(column![header, split_body].width(Fill).height(Fill))
            .width(Fill)
            .height(Fill)
            .style(theme::canvas)
            .into();

    if let Some(custom) = &app.custom_setting {
        let units = custom_units(custom.kind)
            .iter()
            .map(|unit| (*unit).to_owned())
            .collect::<Vec<_>>();
        let title = match locale {
            Locale::English => "Custom value",
            Locale::Chinese => "自定义参数值",
        };
        let mut custom_value = row![
            text_input(
                if custom.raw_value.is_some() {
                    "value"
                } else {
                    "0"
                },
                &custom.digits,
            )
            .on_input(Message::CustomSettingDigitsChanged)
            .id("custom-setting-value")
            .style(theme::input)
            .width(Length::Fixed(180.0)),
        ]
        .spacing(10);
        if !units.is_empty() && custom.raw_value.is_none() {
            custom_value = custom_value.push(
                pick_list(
                    units,
                    Some(custom.unit.clone()),
                    Message::CustomSettingUnitChanged,
                )
                .style(|t, s| theme::pick_list_style(t, s, false))
                .width(Length::Fixed(110.0)),
            );
        }
        let mut dialog_content = column![
            text(title).size(17).font(theme::font_semibold()),
            custom_value,
        ]
        .spacing(14);
        if custom.raw_value.is_none() {
            dialog_content = dialog_content.push(
                text(match locale {
                    Locale::English => "Enter a non-negative whole number (digits 0–9).",
                    Locale::Chinese => "请输入非负整数（仅含数字 0–9）。",
                })
                .size(12)
                .style(theme::text_secondary),
            );
        }
        let dialog = container(
            dialog_content.push(
                row![
                    Space::new().width(Fill),
                    button(locale.text(TextKey::Cancel))
                        .padding([6, 14])
                        .style(theme::button_secondary)
                        .on_press(Message::CancelCustomSetting),
                    button(locale.text(TextKey::Save))
                        .padding([6, 14])
                        .style(theme::button_primary)
                        .on_press(Message::SaveCustomSetting),
                ]
                .spacing(8),
            ),
        )
        .padding(22)
        .id(CUSTOM_SETTING_FOCUS_SCOPE)
        .width(Length::Fixed(370.0))
        .style(theme::modal_sheet);

        stack![
            base,
            iced::widget::opaque(
                container(dialog)
                    .width(Fill)
                    .height(Fill)
                    .center_x(Fill)
                    .center_y(Fill)
                    .style(theme::modal_backdrop),
            ),
        ]
        .into()
    } else {
        base
    }
}

fn sidebar_nav<'a>(active: SettingsSection, locale: Locale) -> Element<'a, Message> {
    let mut nav = column![].spacing(4).width(Fill);
    for section in SettingsSection::ALL {
        let selected = section == active;
        let (kind, label) = match (section, locale) {
            (SettingsSection::General, Locale::English) => (Icon::Sliders, "General"),
            (SettingsSection::General, Locale::Chinese) => (Icon::Sliders, "通用"),
            (SettingsSection::Appearance, Locale::English) => (Icon::Palette, "Appearance"),
            (SettingsSection::Appearance, Locale::Chinese) => (Icon::Palette, "外观"),
            (SettingsSection::TransfersAndCache, Locale::English) => {
                (Icon::HardDrive, "Transfers & Cache")
            }
            (SettingsSection::TransfersAndCache, Locale::Chinese) => {
                (Icon::HardDrive, "传输与缓存")
            }
            (SettingsSection::Advanced, Locale::English) => (Icon::Shield, "Advanced"),
            (SettingsSection::Advanced, Locale::Chinese) => (Icon::Shield, "高级与诊断"),
        };
        nav = nav.push(
            button(
                row![
                    icon(
                        kind,
                        15.0,
                        if selected {
                            IconTone::Accent
                        } else {
                            IconTone::Secondary
                        },
                    ),
                    text(label).size(13).font(if selected {
                        theme::font_semibold()
                    } else {
                        theme::font_medium()
                    }),
                ]
                .spacing(9)
                .align_y(Center),
            )
            .padding([8, 10])
            .width(Fill)
            .style(move |t, s| theme::button_sidebar_item(t, s, selected))
            .on_press(Message::Ui(UiMessage::SelectSettingsSection(section))),
        );
    }

    container(nav)
        .padding([14, 10])
        .width(Length::Fixed(168.0))
        .height(Fill)
        .style(theme::sidebar)
        .into()
}

fn group_title<'a>(title: &'a str) -> Element<'a, Message> {
    text(title)
        .size(13)
        .font(theme::font_semibold())
        .style(theme::text_secondary)
        .into()
}

fn setting_row<'a>(
    label: impl Into<Element<'a, Message>>,
    control: impl Into<Element<'a, Message>>,
) -> Element<'a, Message> {
    container(
        row![label.into(), Space::new().width(Fill), control.into()]
            .spacing(12)
            .align_y(Center),
    )
    .padding([12, 16])
    .width(Fill)
    .into()
}

// ---------------------------------------------------------------------------
// 1. General
// ---------------------------------------------------------------------------

fn general_section<'a>(
    app: &'a App,
    draft: &'a SettingsDraft,
    locale: Locale,
) -> Element<'a, Message> {
    let mut main_group = column![
        setting_row(
            text(locale.text(TextKey::Language)).size(14),
            pick_list(
                localized_choices(Language::ALL, locale, Locale::language),
                Some(locale.choice(draft.language, locale.language(draft.language))),
                |language| Message::LanguageChanged(language.value),
            )
            .style(|t, s| theme::pick_list_style(t, s, false))
            .width(Length::Fixed(180.0)),
        ),
        hairline(),
        setting_row(
            row![
                text(locale.text(TextKey::ShowTransferPopup)).size(14),
                settings_help(auto_transfer_help(locale)),
            ]
            .spacing(6)
            .align_y(Center),
            toggler(draft.auto_show_transfers)
                .on_toggle(Message::AutoTransfersChanged)
                .style(theme::toggler_style),
        ),
        hairline(),
        setting_row(
            text(locale.text(TextKey::CheckUpdatesAutomatically)).size(14),
            toggler(draft.auto_check_updates)
                .on_toggle(Message::AutoUpdatesChanged)
                .style(theme::toggler_style),
        ),
    ]
    .width(Fill);

    if let Some(error) = &app.tray_error {
        main_group = main_group.push(hairline()).push(
            container(
                text(locale.tray_unavailable(error))
                    .size(12)
                    .style(theme::text_danger),
            )
            .padding([10, 16]),
        );
    }

    // Login auto-mount card
    let mut startup_card = column![setting_row(
        column![
            text(match locale {
                Locale::English => "Mount at login",
                Locale::Chinese => "登录时自动挂载",
            })
            .size(14),
            text(match locale {
                Locale::English => {
                    "Choose which storage directories and servers mount automatically on sign-in."
                }
                Locale::Chinese => "选择登录桌面后自动挂载的存储目录与服务器。",
            })
            .size(12)
            .style(theme::text_secondary),
        ]
        .spacing(2),
        row![
            button(
                text(match (locale, draft.connection_preferences_expanded) {
                    (Locale::English, false) => "Configure",
                    (Locale::English, true) => "Collapse",
                    (Locale::Chinese, false) => "展开配置",
                    (Locale::Chinese, true) => "收起",
                })
                .size(13),
            )
            .padding([6, 12])
            .style(theme::button_secondary)
            .on_press(Message::ToggleSettingsConnectionPreferences),
            button(
                text(match locale {
                    Locale::English => "Batch manage",
                    Locale::Chinese => "批量管理",
                })
                .size(13),
            )
            .padding([6, 12])
            .style(theme::button_ghost)
            .on_press_maybe((!app.editor_saving).then_some(Message::OpenBatchManagement)),
        ]
        .spacing(6),
    )]
    .width(Fill);

    if draft.connection_preferences_expanded {
        for pref in &draft.connection_preferences {
            let startup_id = pref.id.clone();
            let toggle_ctrl: Element<'_, Message> = if pref.startup_available {
                toggler(pref.auto_mount_at_login)
                    .on_toggle(move |value| {
                        Message::SettingsConnectionStartupChanged(startup_id.clone(), value)
                    })
                    .style(theme::toggler_style)
                    .into()
            } else {
                text(match locale {
                    Locale::English => "Interactive SSH",
                    Locale::Chinese => "交互式登录",
                })
                .size(12)
                .style(theme::text_muted)
                .into()
            };
            let name_col: Element<'_, Message> = if pref.tags.is_empty() {
                text(&pref.name).size(13).into()
            } else {
                column![
                    text(&pref.name).size(13),
                    text(pref.tags.join(" · "))
                        .size(11)
                        .style(theme::text_muted),
                ]
                .spacing(2)
                .into()
            };
            startup_card = startup_card
                .push(hairline())
                .push(setting_row(name_col, toggle_ctrl));
        }
    }

    // Brand attribution + software updates card
    let brand_logo = container(sai_mountmate_logo(34.0, app.is_dark_theme()))
        .width(Length::Fixed(42.0))
        .height(Length::Fixed(42.0))
        .center_x(Length::Fixed(42.0))
        .center_y(Length::Fixed(42.0))
        .style(|t| theme::logo_tile(t, 10.0));

    let mut update_col = column![
        row![
            brand_logo,
            column![
                row![
                    text(APP_NAME).size(14).font(theme::font_semibold()),
                    text(format!("v{VERSION}"))
                        .size(12)
                        .style(theme::text_muted),
                ]
                .spacing(6)
                .align_y(Center),
                text(match locale {
                    Locale::English => {
                        "Open-source by SAI (MIT) · SSH/SFTP & parallel storage mounting"
                    }
                    Locale::Chinese =>
                        "由 SAI 开源维护 · MIT 许可 · SSH/SFTP 与超算并行存储挂载工具",
                })
                .size(12)
                .style(theme::text_secondary),
            ]
            .spacing(2)
            .width(Fill),
            button(
                text(match locale {
                    Locale::English => "Check updates",
                    Locale::Chinese => "检查更新",
                })
                .size(13),
            )
            .padding([6, 12])
            .style(theme::button_secondary)
            .on_press_maybe(
                (!app.update_checking && !app.update_downloading)
                    .then_some(Message::CheckForUpdates),
            ),
        ]
        .spacing(12)
        .align_y(Center),
    ]
    .spacing(8);

    if app.update_checking {
        update_col = update_col.push(
            text(match locale {
                Locale::English => "Checking for updates…",
                Locale::Chinese => "正在检查更新…",
            })
            .size(12)
            .style(theme::text_secondary),
        );
    } else if let Some(info) = &app.update_info {
        let mut avail = row![
            text(match locale {
                Locale::English => format!("{} is available", info.latest_version),
                Locale::Chinese => format!("可更新至 {}", info.latest_version),
            })
            .size(13)
            .style(theme::text_accent),
            Space::new().width(Fill),
        ]
        .spacing(8)
        .align_y(Center);
        if info.asset.is_some() {
            avail = avail.push(
                button(
                    text(match locale {
                        Locale::English => "Download & install",
                        Locale::Chinese => "下载并安装",
                    })
                    .size(13),
                )
                .padding([6, 12])
                .style(theme::button_primary)
                .on_press_maybe(
                    (!app.update_downloading && !app.update_cleanup_pending)
                        .then_some(Message::DownloadUpdate),
                ),
            );
        }
        update_col = update_col.push(avail);
        if info.asset.is_none() {
            update_col = update_col.push(
                text(info.trust_error.as_ref().map_or_else(
                    || match locale {
                        Locale::English => {
                            "A verified package is not available for this platform.".into()
                        }
                        Locale::Chinese => "当前平台暂无已验证安装包。".into(),
                    },
                    |error| automatic_install_blocked_message(locale, error),
                ))
                .size(12)
                .style(theme::text_secondary),
            );
        }
    }
    if app.update_downloading {
        let progress = app.update_progress.lock().map(|p| *p).unwrap_or_default();
        let pct = if progress.total == 0 {
            0.0
        } else {
            progress.received as f32 * 100.0 / progress.total as f32
        };
        update_col = update_col
            .push(
                progress_bar(0.0..=100.0, pct.clamp(0.0, 100.0))
                    .girth(Length::Fixed(3.0))
                    .style(|t| theme::progress_thin(t, ProgressTone::Normal)),
            )
            .push(
                text(match locale {
                    Locale::English => format!(
                        "Downloaded {} of {}",
                        format_bytes(progress.received),
                        if progress.total == 0 {
                            "unknown".into()
                        } else {
                            format_bytes(progress.total)
                        }
                    ),
                    Locale::Chinese => format!(
                        "已下载 {} / {}",
                        format_bytes(progress.received),
                        if progress.total == 0 {
                            "未知".into()
                        } else {
                            format_bytes(progress.total)
                        }
                    ),
                })
                .size(12)
                .style(theme::text_secondary),
            );
    }
    if let Some(error) = &app.update_error {
        update_col = update_col.push(text(error).size(12).style(theme::text_danger));
    }

    let mut sections = column![
        group_title(match locale {
            Locale::English => "General",
            Locale::Chinese => "通用",
        }),
        container(update_col)
            .padding([14, 16])
            .width(Fill)
            .style(theme::card),
        container(main_group).width(Fill).style(theme::card),
        container(startup_card).width(Fill).style(theme::card),
    ]
    .spacing(12);

    if file_manager_settings_visible(std::env::consts::OS) {
        let mut title_row = row![text(locale.text(TextKey::FileManagerIntegration)).size(14)]
            .spacing(8)
            .align_y(Center);
        if app.ui.file_manager_menu_busy {
            title_row = title_row.push(
                container(
                    text(match locale {
                        Locale::English => "Working…",
                        Locale::Chinese => "处理中…",
                    })
                    .size(11),
                )
                .padding([2, 7])
                .style(theme::pill_badge),
            );
        } else if let Some(registered) = app.ui.file_manager_menu_state {
            let (label, pill_style): (&str, fn(&iced::Theme) -> container::Style) = if registered {
                (
                    match locale {
                        Locale::English => "Registered",
                        Locale::Chinese => "已注册",
                    },
                    theme::status_pill_success,
                )
            } else {
                (
                    match locale {
                        Locale::English => "Removed",
                        Locale::Chinese => "已移除",
                    },
                    theme::pill_badge,
                )
            };
            title_row = title_row.push(
                container(text(label).size(11).font(theme::font_medium()))
                    .padding([2, 7])
                    .style(pill_style),
            );
        }
        sections = sections.push(
            container(
                row![
                    column![
                        title_row,
                        text(locale.text(TextKey::FileManagerIntegrationHelp))
                            .size(12)
                            .style(theme::text_secondary),
                    ]
                    .spacing(2)
                    .width(Fill),
                    button(text(locale.text(TextKey::RegisterFileManagerMenu)).size(13))
                        .padding([6, 12])
                        .style(theme::button_secondary)
                        .on_press_maybe(
                            (!app.ui.file_manager_menu_busy)
                                .then_some(Message::RegisterFileManagerMenu),
                        ),
                    button(text(locale.text(TextKey::RemoveFileManagerMenu)).size(13))
                        .padding([6, 12])
                        .style(theme::button_ghost)
                        .on_press_maybe(
                            (!app.ui.file_manager_menu_busy)
                                .then_some(Message::UnregisterFileManagerMenu),
                        ),
                ]
                .spacing(8)
                .align_y(Center),
            )
            .padding([12, 16])
            .width(Fill)
            .style(theme::card),
        );
    }

    sections.into()
}

// ---------------------------------------------------------------------------
// 2. Appearance (3 visual preview cards + accent dots + font scale pills)
// ---------------------------------------------------------------------------

fn appearance_section<'a>(
    app: &'a App,
    draft: &'a SettingsDraft,
    locale: Locale,
) -> Element<'a, Message> {
    let dark_preview = match draft.appearance_mode {
        AppearanceMode::System => app.system_theme_dark,
        AppearanceMode::Light => false,
        AppearanceMode::Dark => true,
    };

    let mode_cards = row![
        theme_preview_card(
            AppearanceMode::Light,
            draft.appearance_mode == AppearanceMode::Light,
            locale.appearance_mode(AppearanceMode::Light),
        ),
        theme_preview_card(
            AppearanceMode::Dark,
            draft.appearance_mode == AppearanceMode::Dark,
            locale.appearance_mode(AppearanceMode::Dark),
        ),
        theme_preview_card(
            AppearanceMode::System,
            draft.appearance_mode == AppearanceMode::System,
            locale.appearance_mode(AppearanceMode::System),
        ),
    ]
    .spacing(12)
    .width(Fill);

    // Accent color circular swatches
    let mut swatches = row![].spacing(10).align_y(Center);
    for accent in [
        AccentColor::Blue,
        AccentColor::Green,
        AccentColor::Amber,
        AccentColor::Purple,
    ] {
        let selected = draft.accent_color == accent;
        let swatch_color = theme::accent_swatch_color(accent, dark_preview);
        swatches = swatches.push(
            button(
                container(if selected {
                    icon(Icon::Check, 13.0, IconTone::OnAccent)
                } else {
                    Space::new().width(13).height(13).into()
                })
                .width(Length::Fixed(26.0))
                .height(Length::Fixed(26.0))
                .center_x(Length::Fixed(26.0))
                .center_y(Length::Fixed(26.0)),
            )
            .padding(0)
            .style(move |t, s| theme::button_accent_dot(t, s, swatch_color, selected))
            .on_press(Message::AccentColorChanged(accent)),
        );
    }

    let custom_selected = draft.accent_color == AccentColor::Custom;
    swatches = swatches.push(
        button(text(locale.accent_color(AccentColor::Custom)).size(12))
            .padding([5, 11])
            .style(move |t, s| theme::button_pill(t, s, custom_selected))
            .on_press(Message::AccentColorChanged(AccentColor::Custom)),
    );

    let mut accent_col = column![
        row![
            text(match locale {
                Locale::English => "Accent color",
                Locale::Chinese => "强调色",
            })
            .size(14),
            Space::new().width(Fill),
            swatches,
        ]
        .spacing(10)
        .align_y(Center),
    ]
    .spacing(10);

    if custom_selected {
        accent_col = accent_col.push(
            text_input("#RRGGBB", &draft.custom_accent_color)
                .id("settings-custom-accent")
                .on_input(Message::CustomAccentColorChanged)
                .style(theme::input)
                .width(Length::Fixed(180.0)),
        );
    }

    // Font scale segmented pills
    let mut font_pills = row![].spacing(6).align_y(Center);
    for scale in FontScale::ALL {
        let selected = draft.font_scale == scale;
        font_pills = font_pills.push(
            button(text(locale.font_scale(scale)).size(12))
                .padding([5, 12])
                .style(move |t, s| theme::button_pill(t, s, selected))
                .on_press(Message::FontScaleChanged(scale)),
        );
    }

    column![
        group_title(match locale {
            Locale::English => "Appearance",
            Locale::Chinese => "外观",
        }),
        container(
            column![
                text(match locale {
                    Locale::English => "Theme",
                    Locale::Chinese => "主题",
                })
                .size(14),
                mode_cards,
            ]
            .spacing(12),
        )
        .padding([16, 16])
        .width(Fill)
        .style(theme::card),
        container(
            column![
                container(accent_col).padding([12, 16]).width(Fill),
                hairline(),
                setting_row(
                    text(match locale {
                        Locale::English => "Text size",
                        Locale::Chinese => "字号",
                    })
                    .size(14),
                    font_pills,
                ),
            ]
            .width(Fill),
        )
        .width(Fill)
        .style(theme::card),
    ]
    .spacing(12)
    .into()
}

fn theme_preview_card<'a>(
    mode: AppearanceMode,
    selected: bool,
    label: &'a str,
) -> Element<'a, Message> {
    let preview_swatch = |bg: Color, card_bg: Color, bar_bg: Color| {
        container(
            column![
                container(Space::new().height(6).width(Fill))
                    .style(move |_| { container::Style::default().background(bar_bg) }),
                container(
                    column![
                        container(Space::new().height(10).width(Fill)).style(move |_| {
                            container::Style::default()
                                .background(card_bg)
                                .border(Border {
                                    color: Color::from_rgba(0.5, 0.5, 0.5, 0.18),
                                    width: 1.0,
                                    radius: 3.0.into(),
                                })
                        }),
                        container(Space::new().height(10).width(Fill)).style(move |_| {
                            container::Style::default()
                                .background(card_bg)
                                .border(Border {
                                    color: Color::from_rgba(0.5, 0.5, 0.5, 0.18),
                                    width: 1.0,
                                    radius: 3.0.into(),
                                })
                        }),
                    ]
                    .spacing(4),
                )
                .padding(6)
                .width(Fill),
            ]
            .width(Fill),
        )
        .width(Fill)
        .height(Length::Fixed(50.0))
        .style(move |_| {
            container::Style::default().background(bg).border(Border {
                color: Color::from_rgba(0.5, 0.5, 0.5, 0.22),
                width: 1.0,
                radius: 6.0.into(),
            })
        })
    };

    let light_mini = preview_swatch(
        Color::from_rgb8(245, 245, 247),
        Color::WHITE,
        Color::from_rgb8(232, 232, 237),
    );
    let dark_mini = preview_swatch(
        Color::from_rgb8(20, 21, 24),
        Color::from_rgb8(34, 37, 43),
        Color::from_rgb8(28, 30, 35),
    );

    let graphic: Element<'a, Message> = match mode {
        AppearanceMode::Light => light_mini.into(),
        AppearanceMode::Dark => dark_mini.into(),
        AppearanceMode::System => row![light_mini, dark_mini].spacing(2).width(Fill).into(),
    };

    button(
        column![
            graphic,
            text(label).size(12).font(if selected {
                theme::font_semibold()
            } else {
                theme::font_medium()
            }),
        ]
        .spacing(8)
        .align_x(Center)
        .width(Fill),
    )
    .padding(10)
    .width(Fill)
    .style(move |t, s| theme::button_choice_card(t, s, selected))
    .on_press(Message::AppearanceModeChanged(mode))
    .into()
}

// ---------------------------------------------------------------------------
// 3. Transfers & Cache (3 intuitive presets + collapsible custom tuning knobs)
// ---------------------------------------------------------------------------

fn transfers_cache_section<'a>(
    app: &'a App,
    draft: &'a SettingsDraft,
    locale: Locale,
) -> Element<'a, Message> {
    let active_preset = CachePreset::detect(draft);
    let preset_card = |preset: CachePreset, title: &'a str, desc: &'a str| {
        let selected = active_preset == Some(preset);
        button(
            column![
                text(title)
                    .size(13)
                    .font(theme::font_semibold())
                    .style(if selected {
                        theme::text_accent
                    } else {
                        theme::text_primary
                    }),
                text(desc).size(11).style(theme::text_secondary),
            ]
            .spacing(4)
            .width(Fill),
        )
        .padding([11, 12])
        .width(Fill)
        .style(move |t, s| theme::button_choice_card(t, s, selected))
        .on_press(Message::Ui(UiMessage::ApplyCachePreset(preset)))
    };

    let presets = row![
        preset_card(
            CachePreset::Balanced,
            match locale {
                Locale::English => "Balanced",
                Locale::Chinese => "平衡（推荐）",
            },
            match locale {
                Locale::English => "50G cache · 8 concurrent",
                Locale::Chinese => "50G 缓存 · 8 并发",
            },
        ),
        preset_card(
            CachePreset::HighThroughput,
            match locale {
                Locale::English => "Large files",
                Locale::Chinese => "高速大文件",
            },
            match locale {
                Locale::English => "100G cache · 12 concurrent",
                Locale::Chinese => "100G 缓存 · 12 并发",
            },
        ),
        preset_card(
            CachePreset::LowSpace,
            match locale {
                Locale::English => "Save disk space",
                Locale::Chinese => "省空间",
            },
            match locale {
                Locale::English => "10G cache · writes only",
                Locale::Chinese => "10G 缓存 · 仅缓存写入",
            },
        ),
    ]
    .spacing(10)
    .width(Fill);

    let custom_open = app.ui.settings_custom_cache_open;
    let custom_toggle = button(
        row![
            icon(
                if custom_open {
                    Icon::ChevronDown
                } else {
                    Icon::ChevronRight
                },
                14.0,
                IconTone::Secondary,
            ),
            text(match locale {
                Locale::English => "Custom cache parameters",
                Locale::Chinese => "自定义底层参数",
            })
            .size(13)
            .font(theme::font_medium()),
            Space::new().width(Fill),
            text(if active_preset.is_none() {
                match locale {
                    Locale::English => "Custom active",
                    Locale::Chinese => "当前为自定义",
                }
            } else {
                match locale {
                    Locale::English => "Cache mode, write-back & buffer",
                    Locale::Chinese => "缓存模式、写回与缓冲",
                }
            })
            .size(12)
            .style(theme::text_muted),
        ]
        .spacing(8)
        .align_y(Center),
    )
    .padding([11, 16])
    .width(Fill)
    .style(theme::button_menu_item)
    .on_press(Message::Ui(UiMessage::ToggleSettingsCustomCache));

    let mut custom_card = column![custom_toggle].width(Fill);
    if custom_open {
        let mode_picker = column![
            row![
                text(locale.text(TextKey::VfsCacheMode)).size(13),
                settings_help(vfs_cache_mode_help(locale)),
            ]
            .spacing(5),
            pick_list(
                localized_choices(CacheMode::ALL, locale, Locale::cache_mode),
                Some(locale.choice(draft.cache_mode, locale.cache_mode(draft.cache_mode))),
                |mode| Message::CacheModeChanged(mode.value),
            )
            .style(|t, s| theme::pick_list_style(t, s, false))
            .width(Fill),
        ]
        .spacing(5)
        .width(Fill);

        let limits = row![
            setting_picker(
                SettingKind::MaxSize,
                locale.text(TextKey::MaximumSize),
                &draft.max_size,
                locale,
            ),
            setting_picker(
                SettingKind::MaxAge,
                locale.text(TextKey::MaximumAge),
                &draft.max_age,
                locale,
            ),
            setting_picker(
                SettingKind::MinFreeSpace,
                locale.text(TextKey::MinimumFreeSpace),
                &draft.min_free_space,
                locale,
            ),
        ]
        .spacing(12);

        let timing = row![
            setting_picker(
                SettingKind::WriteBack,
                locale.text(TextKey::WriteBackDelay),
                &draft.write_back,
                locale,
            ),
            setting_picker(
                SettingKind::DirCacheTime,
                locale.text(TextKey::DirectoryCacheTime),
                &draft.dir_cache_time,
                locale,
            ),
            setting_picker(
                SettingKind::BufferSize,
                locale.text(TextKey::BufferSize),
                &draft.buffer_size,
                locale,
            ),
        ]
        .spacing(12);

        custom_card = custom_card.push(hairline()).push(
            container(column![mode_picker, limits, timing].spacing(12))
                .padding([14, 16])
                .width(Fill),
        );
    }

    column![
        group_title(match locale {
            Locale::English => "Transfers & Cache",
            Locale::Chinese => "传输与缓存",
        }),
        container(
            column![
                settings_folder_input(
                    locale.text(TextKey::CacheRoot),
                    &draft.cache_root,
                    SettingsField::CacheRoot,
                    Message::BrowseCacheRoot,
                    locale.text(TextKey::Browse),
                ),
                setting_picker(
                    SettingKind::Transfers,
                    locale.text(TextKey::UploadConcurrency),
                    &draft.upload_transfers,
                    locale,
                ),
            ]
            .spacing(12),
        )
        .padding([14, 16])
        .width(Fill)
        .style(theme::card),
        container(
            column![
                text(match locale {
                    Locale::English => "Cache preset",
                    Locale::Chinese => "缓存策略预设",
                })
                .size(14),
                presets,
            ]
            .spacing(10),
        )
        .padding([14, 16])
        .width(Fill)
        .style(theme::card),
        container(custom_card).width(Fill).style(theme::card),
    ]
    .spacing(12)
    .into()
}

// ---------------------------------------------------------------------------
// 4. Advanced & Diagnostics
// ---------------------------------------------------------------------------

fn advanced_section<'a>(
    app: &'a App,
    draft: &'a SettingsDraft,
    locale: Locale,
) -> Element<'a, Message> {
    let mut engine_group = column![].width(Fill);

    if mount_backend_settings_visible(std::env::consts::OS) {
        engine_group = engine_group
            .push(
                container(
                    column![
                        text(match locale {
                            Locale::English => "Mount engine",
                            Locale::Chinese => "挂载引擎",
                        })
                        .size(14),
                        pick_list(
                            localized_choices(MountBackend::ALL, locale, Locale::mount_backend),
                            Some(locale.choice(
                                draft.mount_backend,
                                locale.mount_backend(draft.mount_backend),
                            )),
                            |backend| Message::MountBackendChanged(backend.value),
                        )
                        .style(|t, s| theme::pick_list_style(t, s, false))
                        .width(Fill),
                        text(mount_backend_help(locale))
                            .size(12)
                            .style(theme::text_secondary),
                    ]
                    .spacing(8),
                )
                .padding([14, 16])
                .width(Fill),
            )
            .push(hairline());
    }

    engine_group = engine_group.push(
        container(
            column![
                text(match locale {
                    Locale::English => "Credential storage",
                    Locale::Chinese => "凭据存储方式",
                })
                .size(14),
                pick_list(
                    localized_choices(CredentialStorage::ALL, locale, Locale::credential_storage,),
                    Some(locale.choice(
                        draft.credential_storage,
                        locale.credential_storage(draft.credential_storage),
                    )),
                    |storage| Message::CredentialStorageChanged(storage.value),
                )
                .style(|t, s| theme::pick_list_style(t, s, false))
                .width(Fill),
                text(credential_storage_help(locale))
                    .size(12)
                    .style(theme::text_secondary),
            ]
            .spacing(8),
        )
        .padding([14, 16])
        .width(Fill),
    );

    // Dependencies card
    let mut deps_col = column![
        row![
            text(match locale {
                Locale::English => "System dependencies",
                Locale::Chinese => "挂载依赖状态",
            })
            .size(14)
            .font(theme::font_medium()),
            Space::new().width(Fill),
            button(match locale {
                Locale::English => "Check again",
                Locale::Chinese => "重新检查",
            })
            .padding([5, 11])
            .style(theme::button_secondary)
            .on_press_maybe((!app.dependency_checking).then_some(Message::CheckDependencies)),
        ]
        .align_y(Center),
    ]
    .spacing(8);

    if app.dependency_checking {
        deps_col = deps_col.push(
            text(match locale {
                Locale::English => "Checking dependencies…",
                Locale::Chinese => "正在检查依赖…",
            })
            .size(12)
            .style(theme::text_secondary),
        );
    } else if let Some(deps) = &app.dependency_status {
        let dep_row = |name: String, ok: bool| {
            let status_text = match (locale, ok) {
                (Locale::English, true) => "Ready",
                (Locale::English, false) => "Missing",
                (Locale::Chinese, true) => "已就绪",
                (Locale::Chinese, false) => "缺失",
            };
            row![
                status_dot(if ok {
                    StatusTone::Connected
                } else {
                    StatusTone::Error
                }),
                text(name).size(13),
                Space::new().width(Fill),
                text(status_text).size(12).style(if ok {
                    theme::text_secondary
                } else {
                    theme::text_danger
                }),
            ]
            .spacing(8)
            .align_y(Center)
        };
        deps_col = deps_col
            .push(dep_row("rclone".into(), deps.rclone.is_some()))
            .push(dep_row(
                deps.mount_dependency.to_owned(),
                deps.mount_dependency_installed,
            ))
            .push(dep_row("OpenSSH".into(), deps.openssh.is_some()));
        if cfg!(windows) {
            deps_col = deps_col
                .push(dep_row("Plink (optional)".into(), deps.plink.is_some()))
                .push(
                    text(format!(
                        "{} · WinFsp {}",
                        winfsp::ATTRIBUTION,
                        winfsp::VERSION
                    ))
                    .size(11)
                    .style(theme::text_muted),
                );
        }
    }

    // Diagnostics & Config Backup
    let diag_card = column![
        setting_row(
            column![
                text(match locale {
                    Locale::English => "Diagnostic logs",
                    Locale::Chinese => "诊断与挂载日志",
                })
                .size(14),
                text(locale.text(TextKey::LogsHelp))
                    .size(12)
                    .style(theme::text_secondary),
            ]
            .spacing(2)
            .width(Fill),
            row![
                button(match locale {
                    Locale::English => "App log",
                    Locale::Chinese => "程序日志",
                })
                .padding([5, 11])
                .style(theme::button_secondary)
                .on_press(Message::Ui(UiMessage::ToggleDiagnosticLog)),
                button(locale.text(TextKey::ViewLog))
                    .padding([5, 11])
                    .style(theme::button_secondary)
                    .on_press(Message::OpenLogChooser),
            ]
            .spacing(8),
        ),
        hairline(),
        setting_row(
            column![
                text(match locale {
                    Locale::English => "Configuration backup",
                    Locale::Chinese => "导入与导出配置",
                })
                .size(14),
                text(match locale {
                    Locale::English => {
                        "Export connections as JSON without passwords or private keys."
                    }
                    Locale::Chinese => "以 JSON 导出连接配置，不包含密码与私钥内容。",
                })
                .size(12)
                .style(theme::text_secondary),
            ]
            .spacing(2)
            .width(Fill),
            row![
                button(match locale {
                    Locale::English => "Export",
                    Locale::Chinese => "导出",
                })
                .padding([5, 11])
                .style(theme::button_secondary)
                .on_press(Message::ExportConnections),
                button(match locale {
                    Locale::English => "Import",
                    Locale::Chinese => "导入",
                })
                .padding([5, 11])
                .style(theme::button_secondary)
                .on_press(Message::ImportConnections),
            ]
            .spacing(8),
        ),
    ]
    .width(Fill);

    column![
        group_title(match locale {
            Locale::English => "Advanced & Diagnostics",
            Locale::Chinese => "高级与诊断",
        }),
        container(engine_group).width(Fill).style(theme::card),
        container(deps_col)
            .padding([14, 16])
            .width(Fill)
            .style(theme::card),
        container(diag_card).width(Fill).style(theme::card),
    ]
    .spacing(12)
    .into()
}
