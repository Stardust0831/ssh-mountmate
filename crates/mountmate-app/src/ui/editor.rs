//! Scenario-guided Connection Editor with progressive disclosure.
//!
//! New connections open directly into 3 clear scenarios (HPC High-Speed Storage,
//! Remote Server SSH/SFTP, Import SSH Config) with only 4 core inputs visible
//! first and advanced SSH/mount options cleanly folded until needed.

use iced::widget::{
    Space, button, checkbox, column, container, pick_list, row, scrollable, text, text_input,
    toggler,
};
use iced::{Center, Element, Fill, Length};
use mountmate_core::connection::{
    BatchImportSource, ConnectionDraft, ConnectionSource, ImportAction, ImportStatus,
    PreservedSecretState,
};
use mountmate_core::credential::CredentialKind;
use mountmate_core::{AuthMethod, ConnectionMethod};

use super::UiMessage;
use super::components::{hairline, top_bar};
use super::svg_icons::{Icon, IconTone, icon};
use super::theme;
use crate::connection_editor::{MappingRow, MountpointPreflight, RemotePathChange};
use crate::i18n::{Locale, TextKey};
use crate::sai_setup;
use crate::{
    App, CUSTOM_MOUNTPOINT_PENDING, ConnectionEditorControls, ConnectionField, Message,
    connection_field_label, display_mountpoint, freeze_ssh_config_fields, interactive_auth_help,
    labeled_control, labeled_control_with_help, localized_choices, localized_import_reason,
    mountpoint_choice, mountpoint_help, mountpoint_option_label, mountpoint_option_value,
    mountpoint_options, remote_path_control, settings_help, transport_help,
};

pub(crate) fn view(app: &App) -> Element<'_, Message> {
    let locale = app.locale();
    let Some(draft) = &app.editor.draft else {
        return container(text(locale.text(TextKey::ConnectionEditorUnavailable)))
            .padding(24)
            .width(Fill)
            .height(Fill)
            .style(theme::canvas)
            .into();
    };

    let title = if draft.source == ConnectionSource::SshConfigBatch {
        locale.text(TextKey::ImportSshConfig)
    } else if draft.editing_id.is_some() {
        locale.text(TextKey::EditConnection)
    } else {
        locale.text(TextKey::AddConnection)
    };

    let locked = draft
        .editing_id
        .as_deref()
        .is_some_and(|id| !app.can_modify(id));
    let controls = ConnectionEditorControls { locale, locked };
    let requirements = draft.requirements();
    let mountpoint_allows_save = !draft.primary_mount
        || draft
            .editing_id
            .as_ref()
            .is_some_and(|id| !app.mapping_can_modify(id))
        || mountpoint_choice(&draft.mountpoint) != "custom"
        || app.editor.preflight.allows_save();
    let sai_pre_auth = draft.source == ConnectionSource::SaiCluster
        && draft.editing_id.is_none()
        && !sai_setup::State::can_choose_directories(draft);
    let form_ready = match draft.source {
        ConnectionSource::SaiCluster => {
            !sai_pre_auth
                && !draft.name.trim().is_empty()
                && (draft.primary_mount || !draft.mounts.is_empty())
        }
        ConnectionSource::SshConfigBatch => app.editor.import_plan.as_ref().is_some_and(|plan| {
            app.editor
                .import_actions
                .iter()
                .take(plan.items.len())
                .any(|action| *action != ImportAction::Ignore)
        }),
        ConnectionSource::SshConfig => {
            !draft.host_alias.trim().is_empty() && !draft.name.trim().is_empty()
        }
        ConnectionSource::Manual => {
            (!requirements.name || !draft.name.trim().is_empty())
                && (!requirements.host || !draft.host.trim().is_empty())
                && (!requirements.user || !draft.user.trim().is_empty())
                && (!requirements.key_file || !draft.key_file.trim().is_empty())
                && (!requirements.password
                    || !draft.password.is_empty()
                    || draft.preserved_secret_state(CredentialKind::Password)
                        != PreservedSecretState::Absent)
        }
    };
    let can_save =
        !app.editor_saving && !app.editor.sai.in_progress() && mountpoint_allows_save && form_ready;

    let header = top_bar(
        row![
            button(
                row![
                    icon(Icon::ChevronLeft, 15.0, IconTone::Secondary),
                    text(locale.text(TextKey::Back))
                        .size(13)
                        .font(theme::font_medium()),
                ]
                .spacing(4)
                .align_y(Center),
            )
            .padding([5, 10])
            .style(theme::button_ghost)
            .on_press_maybe((!app.editor_saving).then_some(Message::CancelEditor)),
            text(title).size(16).font(theme::font_semibold()),
        ]
        .spacing(8)
        .align_y(Center),
        Space::new().width(0),
    );

    let batch_footer: Element<'_, Message> = row![
        button(
            text(locale.text(TextKey::Cancel))
                .size(13)
                .font(theme::font_medium()),
        )
        .padding([7, 14])
        .style(theme::button_ghost)
        .on_press_maybe((!app.editor_saving).then_some(Message::CancelEditor)),
        Space::new().width(Fill),
        button(
            text(if app.editor_saving {
                locale.text(TextKey::Saving)
            } else {
                locale.text(TextKey::Import)
            })
            .size(13)
            .font(theme::font_medium()),
        )
        .padding([7, 18])
        .style(theme::button_primary)
        .on_press_maybe(can_save.then_some(Message::SaveConnection)),
    ]
    .spacing(10)
    .align_y(Center)
    .into();

    if app.editor_saving {
        return container(
            column![
                header,
                container(
                    text(match locale {
                        Locale::English => "Saving changes…",
                        Locale::Chinese => "正在保存修改…",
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

    // -----------------------------------------------------------------------
    // Scenario selector (new connection) or compact source row (editing)
    // -----------------------------------------------------------------------
    let source_selector: Element<'_, Message> = if draft.editing_id.is_none() {
        scenario_cards(draft.source, locale, locked)
    } else {
        let source_options = localized_choices(
            ConnectionSource::ALL
                .into_iter()
                .filter(|source| *source != ConnectionSource::SshConfigBatch),
            locale,
            Locale::connection_source,
        );
        container(labeled_control(
            locale.text(TextKey::Source),
            pick_list(
                source_options,
                Some(locale.choice(draft.source, locale.connection_source(draft.source))),
                |source| Message::ConnectionSourceChanged(source.value),
            )
            .style(move |t, s| theme::pick_list_style(t, s, locked))
            .width(Fill),
        ))
        .padding([12, 16])
        .width(Fill)
        .style(theme::card)
        .into()
    };

    // -----------------------------------------------------------------------
    // Path C: Batch Import (SSH config or MountMate JSON)
    // -----------------------------------------------------------------------
    if draft.source == ConnectionSource::SshConfigBatch {
        let import_body = batch_import_body(
            app,
            draft,
            &controls,
            requirements.ssh_config_path,
            locked,
            locale,
        );
        let mut import_sections = column![controls.freeze(source_selector)]
            .spacing(14)
            .max_width(820);
        if draft.editing_id.is_none() {
            import_sections = import_sections.push(controls.freeze(ssh_import_mode_switch(
                draft.source,
                locale,
                locked,
            )));
        }
        import_sections = import_sections.push(controls.freeze(import_body));
        return editor_page_shell(header, import_sections, Some(batch_footer));
    }

    // -----------------------------------------------------------------------
    // Path A: HPC High-Speed Storage One-Click Authorization (in progress)
    // -----------------------------------------------------------------------
    if draft.source == ConnectionSource::SaiCluster && app.editor.sai.in_progress() {
        let stepper = sai_wizard_stepper(
            if app.editor.sai.directory_only() || app.editor.sai.has_session() {
                2
            } else {
                1
            },
            locale,
        );
        let sai_configured = sai_setup::State::can_choose_directories(draft);
        let picker = app
            .editor
            .sai
            .view(locale, sai_configured)
            .map(Message::SaiSetup);
        let picker = if app.editor.sai.directory_only() {
            picker
        } else {
            controls.freeze(picker)
        };
        let mut sections = column![].spacing(14).max_width(820);
        if !app.editor.sai.has_session() {
            sections = sections.push(controls.freeze(source_selector));
        }
        sections = sections.push(stepper).push(picker);
        return editor_page_shell(header, sections, None);
    }

    // -----------------------------------------------------------------------
    // Path A / Path B / SSH Config form
    // -----------------------------------------------------------------------
    let source_locked = draft.source == ConnectionSource::SshConfig;
    let mounted_controls = controls;
    let field_locked = locked || source_locked;
    let field_controls = ConnectionEditorControls {
        locale,
        locked: field_locked,
    };

    let sai_configured = sai_setup::State::can_choose_directories(draft);
    let mut page_sections = column![mounted_controls.freeze(source_selector)]
        .spacing(14)
        .max_width(820);

    // SAI 3-step guide + one-click sign-in card
    if draft.source == ConnectionSource::SaiCluster {
        let step = if sai_configured { 3 } else { 1 };
        page_sections = page_sections.push(sai_wizard_stepper(step, locale)).push(
            mounted_controls.freeze(
                app.editor
                    .sai
                    .view(locale, sai_configured)
                    .map(Message::SaiSetup),
            ),
        );
    }

    // SSH Config host picker (plus single-host vs batch mode switch on new connections)
    if draft.source == ConnectionSource::SshConfig {
        if draft.editing_id.is_none() {
            page_sections = page_sections.push(mounted_controls.freeze(ssh_import_mode_switch(
                draft.source,
                locale,
                locked,
            )));
        }
        page_sections = page_sections.push(mounted_controls.freeze(ssh_config_picker_card(
            app,
            draft,
            &mounted_controls,
            requirements.ssh_config_path,
            locked,
            locale,
        )));
    } else if let Some(notice) = &app.editor.notice {
        page_sections = page_sections.push(inline_notice_banner(notice));
    }

    // For a brand-new HPC storage connection before sign-in finishes, keep raw
    // SSH fields and advanced options tucked away so the user focuses solely on
    // the 3-step sign-in guide.
    if !sai_pre_auth {
        // Core 4-field card: Name, Host + User, Auth, Remote directory
        let mut core_card = column![
            section_heading(
                match locale {
                    Locale::English => "Connection",
                    Locale::Chinese => "基本信息",
                },
                None,
            ),
            row![mounted_controls.input(
                locale.text(TextKey::Name),
                &draft.name,
                ConnectionField::Name,
                requirements.name,
            ),],
        ]
        .spacing(12);

        if draft.source != ConnectionSource::SaiCluster {
            let host_user = freeze_ssh_config_fields(
                row![
                    field_controls.input(
                        locale.text(TextKey::IpHost),
                        &draft.host,
                        ConnectionField::Host,
                        requirements.host && !source_locked,
                    ),
                    field_controls.input(
                        locale.text(TextKey::User),
                        &draft.user,
                        ConnectionField::User,
                        requirements.user && !source_locked,
                    ),
                ]
                .spacing(12),
                locale,
                source_locked,
            );
            core_card = core_card.push(host_user);

            // Authentication selector & key/password inputs
            let auth_control = auth_picker_element(draft, locale, field_locked, source_locked);
            core_card = core_card.push(labeled_control(
                locale.text(TextKey::Authentication),
                freeze_ssh_config_fields(auth_control, locale, source_locked),
            ));

            if let Some(auth_inputs) =
                auth_credential_inputs(draft, &field_controls, &requirements, source_locked, locale)
            {
                core_card =
                    core_card.push(freeze_ssh_config_fields(auth_inputs, locale, source_locked));
            }
        }

        page_sections = page_sections.push(
            mounted_controls.freeze(
                container(core_card)
                    .padding([16, 18])
                    .width(Fill)
                    .style(theme::card),
            ),
        );

        // Mount points section
        page_sections = page_sections.push(mount_points_card(app, draft, locale));

        // Collapsible Advanced Options (Port, Alias, Transport/OpenSSH/Interactive, Managed SSH, Tags, Login Startup)
        let show_advanced = app.ui.editor_advanced_open;
        let advanced_toggle = button(
            row![
                icon(
                    if show_advanced {
                        Icon::ChevronDown
                    } else {
                        Icon::ChevronRight
                    },
                    14.0,
                    IconTone::Secondary,
                ),
                text(match locale {
                    Locale::English => "Advanced options",
                    Locale::Chinese => "高级选项",
                })
                .size(13)
                .font(theme::font_medium()),
                Space::new().width(Fill),
                text(match locale {
                    Locale::English => "Port, protocol, tags & startup",
                    Locale::Chinese => "端口、连接方式、标签与自启",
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
        .on_press(Message::Ui(UiMessage::ToggleEditorAdvanced));

        let mut advanced_wrapper = column![advanced_toggle].width(Fill);
        if show_advanced {
            let advanced_body = advanced_options_body(
                app,
                draft,
                &mounted_controls,
                &field_controls,
                &requirements,
                field_locked,
                source_locked,
                locale,
            );
            advanced_wrapper = advanced_wrapper
                .push(hairline())
                .push(container(mounted_controls.freeze(advanced_body)).padding([14, 16]));
        }
        page_sections =
            page_sections.push(container(advanced_wrapper).width(Fill).style(theme::card));
    }

    let editor_footer = if sai_pre_auth {
        None
    } else {
        let offer_save_and_mount = draft.editing_id.is_none() || !locked;
        let mut actions = row![
            button(
                text(locale.text(TextKey::Cancel))
                    .size(13)
                    .font(theme::font_medium()),
            )
            .padding([7, 14])
            .style(theme::button_ghost)
            .on_press_maybe((!app.editor_saving).then_some(Message::CancelEditor)),
            Space::new().width(Fill),
        ]
        .spacing(10)
        .align_y(Center);

        if offer_save_and_mount {
            actions = actions
                .push(
                    button(
                        text(match locale {
                            Locale::English => "Save only",
                            Locale::Chinese => "仅保存",
                        })
                        .size(13)
                        .font(theme::font_medium()),
                    )
                    .padding([7, 14])
                    .style(theme::button_secondary)
                    .on_press_maybe(can_save.then_some(Message::SaveConnection)),
                )
                .push(
                    button(
                        text(match locale {
                            Locale::English => "Save & Mount",
                            Locale::Chinese => "保存并挂载",
                        })
                        .size(13)
                        .font(theme::font_medium()),
                    )
                    .padding([7, 18])
                    .style(theme::button_primary)
                    .on_press_maybe(can_save.then_some(Message::SaveAndMountConnection)),
                );
        } else {
            actions = actions.push(
                button(
                    text(match locale {
                        Locale::English => "Save changes",
                        Locale::Chinese => "保存修改",
                    })
                    .size(13)
                    .font(theme::font_medium()),
                )
                .padding([7, 18])
                .style(theme::button_primary)
                .on_press_maybe(can_save.then_some(Message::SaveConnection)),
            );
        }
        Some(actions.into())
    };

    editor_page_shell(header, page_sections, editor_footer)
}

fn editor_page_shell<'a>(
    header: Element<'a, Message>,
    body: impl Into<Element<'a, Message>>,
    footer: Option<Element<'a, Message>>,
) -> Element<'a, Message> {
    let mut layout = column![
        header,
        scrollable(
            container(body.into())
                .padding([18, 24])
                .width(Fill)
                .center_x(Fill),
        )
        .height(Fill),
    ]
    .width(Fill)
    .height(Fill);
    if let Some(footer) = footer {
        layout = layout.push(hairline()).push(
            container(footer)
                .padding([12, 24])
                .width(Fill)
                .style(theme::top_bar),
        );
    }
    container(layout)
        .width(Fill)
        .height(Fill)
        .style(theme::canvas)
        .into()
}

fn section_heading<'a>(title: &'a str, subtitle: Option<&'a str>) -> Element<'a, Message> {
    let mut col = column![text(title).size(14).font(theme::font_semibold())].spacing(2);
    if let Some(sub) = subtitle {
        col = col.push(text(sub).size(12).style(theme::text_secondary));
    }
    col.into()
}

fn scenario_cards<'a>(
    active: ConnectionSource,
    locale: Locale,
    locked: bool,
) -> Element<'a, Message> {
    let card_btn = |source, leading: Element<'a, Message>, title: &'a str, desc: &'a str| {
        let selected = active == source
            || (source == ConnectionSource::SshConfigBatch
                && active == ConnectionSource::SshConfig);
        button(
            column![
                row![leading, text(title).size(13).font(theme::font_semibold())]
                    .spacing(8)
                    .align_y(Center),
                text(desc).size(12).style(theme::text_secondary),
            ]
            .spacing(5)
            .width(Fill),
        )
        .padding([12, 14])
        .width(Fill)
        .style(move |t, s| theme::button_choice_card(t, s, selected))
        .on_press_maybe((!locked).then_some(Message::ConnectionSourceChanged(source)))
    };

    let sai_selected = active == ConnectionSource::SaiCluster;
    let manual_selected = active == ConnectionSource::Manual;
    let import_selected = matches!(
        active,
        ConnectionSource::SshConfigBatch | ConnectionSource::SshConfig
    );

    let import_card_source = if active == ConnectionSource::SshConfig {
        ConnectionSource::SshConfig
    } else {
        ConnectionSource::SshConfigBatch
    };

    row![
        card_btn(
            ConnectionSource::SaiCluster,
            icon(
                Icon::SaiMark,
                17.0,
                if sai_selected {
                    IconTone::Accent
                } else {
                    IconTone::Secondary
                },
            ),
            match locale {
                Locale::English => "SAI Parallel Storage",
                Locale::Chinese => "SAI 超算存储",
            },
            match locale {
                Locale::English => "One-click SAI sign-in for shared compute storage",
                Locale::Chinese => "浏览器一键登录，直选并行存储目录",
            },
        ),
        card_btn(
            ConnectionSource::Manual,
            icon(
                Icon::ServerStack,
                17.0,
                if manual_selected {
                    IconTone::Accent
                } else {
                    IconTone::Secondary
                },
            ),
            match locale {
                Locale::English => "SSH / SFTP Server",
                Locale::Chinese => "SSH / SFTP 服务器",
            },
            match locale {
                Locale::English => "Mount any Linux server by host & key",
                Locale::Chinese => "填写主机与凭据，挂载任意 Linux 目录",
            },
        ),
        card_btn(
            import_card_source,
            icon(
                Icon::Import,
                17.0,
                if import_selected {
                    IconTone::Accent
                } else {
                    IconTone::Secondary
                },
            ),
            match locale {
                Locale::English => "Import SSH Config",
                Locale::Chinese => "导入 SSH 配置",
            },
            match locale {
                Locale::English => "Link one SSH host or batch import configs",
                Locale::Chinese => "关联单个 SSH Host 或从配置文件批量导入",
            },
        ),
    ]
    .spacing(10)
    .width(Fill)
    .into()
}

fn ssh_import_mode_switch<'a>(
    active: ConnectionSource,
    locale: Locale,
    locked: bool,
) -> Element<'a, Message> {
    let single_selected = active == ConnectionSource::SshConfig;
    let batch_selected = active == ConnectionSource::SshConfigBatch;
    container(
        row![
            text(match locale {
                Locale::English => "Import mode",
                Locale::Chinese => "导入方式",
            })
            .size(12)
            .font(theme::font_medium())
            .style(theme::text_secondary),
            button(
                text(match locale {
                    Locale::English => "Single SSH Host (custom mountpoint)",
                    Locale::Chinese => "关联单个 SSH Host（可配置挂载点）",
                })
                .size(12)
                .font(theme::font_medium()),
            )
            .padding([6, 12])
            .style(move |t, s| theme::button_pill(t, s, single_selected))
            .on_press_maybe((!locked && !single_selected).then_some(
                Message::ConnectionSourceChanged(ConnectionSource::SshConfig)
            ),),
            button(
                text(match locale {
                    Locale::English => "Batch import (SSH config / file)",
                    Locale::Chinese => "批量导入（SSH 配置 / 配置文件）",
                })
                .size(12)
                .font(theme::font_medium()),
            )
            .padding([6, 12])
            .style(move |t, s| theme::button_pill(t, s, batch_selected))
            .on_press_maybe((!locked && !batch_selected).then_some(
                Message::ConnectionSourceChanged(ConnectionSource::SshConfigBatch),
            )),
        ]
        .spacing(8)
        .align_y(Center),
    )
    .padding([10, 14])
    .width(Fill)
    .style(theme::subtle_panel)
    .into()
}

fn inline_notice_banner<'a>(message: &'a str) -> Element<'a, Message> {
    container(
        row![
            icon(Icon::Alert, 15.0, IconTone::Danger),
            text(message).size(13).style(theme::text_danger),
        ]
        .spacing(8)
        .align_y(Center),
    )
    .padding([10, 12])
    .width(Fill)
    .style(theme::error_callout)
    .into()
}

fn sai_wizard_stepper<'a>(active_step: u8, locale: Locale) -> Element<'a, Message> {
    let steps = [
        (
            1u8,
            match locale {
                Locale::English => "1. Sign in to SAI",
                Locale::Chinese => "1. 登录 SAI 账号",
            },
        ),
        (
            2u8,
            match locale {
                Locale::English => "2. Choose authorized directories",
                Locale::Chinese => "2. 勾选授权并行存储目录",
            },
        ),
        (
            3u8,
            match locale {
                Locale::English => "3. Save & mount",
                Locale::Chinese => "3. 完成挂载",
            },
        ),
    ];
    let mut strip = row![].spacing(10).align_y(Center).width(Fill);
    for (index, (step, label)) in steps.into_iter().enumerate() {
        let done = active_step > step;
        let current = active_step == step;
        let badge: Element<'a, Message> = if done {
            icon(Icon::Check, 13.0, IconTone::Success)
        } else {
            Space::new().width(0).into()
        };
        strip = strip.push(
            container(
                row![
                    badge,
                    text(label)
                        .size(12)
                        .font(if current {
                            theme::font_semibold()
                        } else {
                            theme::font_medium()
                        })
                        .style(if current {
                            theme::text_accent
                        } else {
                            theme::text_secondary
                        }),
                ]
                .spacing(5)
                .align_y(Center),
            )
            .padding([6, 12])
            .style(if current {
                theme::accent_badge
            } else {
                theme::pill_badge
            }),
        );
        if index < 2 {
            strip = strip.push(icon(Icon::ChevronRight, 13.0, IconTone::Muted));
        }
    }
    container(strip)
        .padding([10, 14])
        .width(Fill)
        .style(theme::subtle_panel)
        .into()
}

fn ssh_config_picker_card<'a>(
    app: &'a App,
    draft: &'a ConnectionDraft,
    controls: &ConnectionEditorControls,
    path_required: bool,
    locked: bool,
    locale: Locale,
) -> Element<'a, Message> {
    let mut col = column![
        row![
            controls.input(
                locale.text(TextKey::SshConfigFile),
                &draft.ssh_config_path,
                ConnectionField::SshConfigPath,
                path_required,
            ),
            button(text(locale.text(TextKey::Browse)).size(13))
                .padding([7, 12])
                .style(theme::button_secondary)
                .on_press_maybe((!locked).then_some(Message::BrowseSshConfig)),
            button(
                text(if app.editor.import_loading {
                    locale.text(TextKey::Loading)
                } else {
                    locale.text(TextKey::Load)
                })
                .size(13),
            )
            .padding([7, 12])
            .style(theme::button_secondary)
            .on_press_maybe(
                (!locked && !app.editor.import_loading && !app.editor_saving)
                    .then_some(Message::LoadSshConfig),
            ),
        ]
        .spacing(10)
        .align_y(iced::Alignment::End),
    ]
    .spacing(10);

    if let Some(notice) = &app.editor.notice {
        col = col.push(inline_notice_banner(notice));
    }

    let hosts: Vec<_> = app
        .editor
        .import_plan
        .as_ref()
        .into_iter()
        .flat_map(|plan| &plan.items)
        .filter_map(|item| item.server.as_ref())
        .map(|server| server.host_alias.clone())
        .collect();
    if !hosts.is_empty() {
        col = col.push(labeled_control(
            locale.text(TextKey::SshHost),
            pick_list(
                hosts,
                Some(draft.host_alias.clone()),
                Message::SshHostSelected,
            )
            .style(move |t, s| theme::pick_list_style(t, s, locked))
            .width(Fill),
        ));
    }
    col = col.push(
        text(match locale {
            Locale::English => {
                "Host and credentials come from SSH config. Edit the source file and reload to update."
            }
            Locale::Chinese => "主机与认证字段来自 SSH 配置，如需修改请编辑源文件后重新加载。",
        })
        .size(12)
        .style(theme::text_secondary),
    );
    container(col)
        .padding([14, 16])
        .width(Fill)
        .style(theme::card)
        .into()
}

fn batch_import_body<'a>(
    app: &'a App,
    draft: &'a ConnectionDraft,
    controls: &ConnectionEditorControls,
    path_required: bool,
    locked: bool,
    locale: Locale,
) -> Element<'a, Message> {
    let import_source = labeled_control(
        match locale {
            Locale::English => "Import from",
            Locale::Chinese => "导入来源",
        },
        pick_list(
            localized_choices(BatchImportSource::ALL, locale, Locale::batch_import_source),
            Some(locale.choice(
                draft.batch_import_source,
                locale.batch_import_source(draft.batch_import_source),
            )),
            |source| Message::BatchImportSourceChanged(source.value),
        )
        .style(|t, s| theme::pick_list_style(t, s, false))
        .width(Fill),
    );

    let file_row = row![
        controls.input(
            if draft.batch_import_source == BatchImportSource::SshMountMateConfig {
                match locale {
                    Locale::English => "SSH MountMate config file",
                    Locale::Chinese => "SSH MountMate 配置文件",
                }
            } else {
                locale.text(TextKey::SshConfigFile)
            },
            &draft.ssh_config_path,
            ConnectionField::SshConfigPath,
            path_required,
        ),
        button(text(locale.text(TextKey::Browse)).size(13))
            .padding([7, 12])
            .style(theme::button_secondary)
            .on_press_maybe((!locked).then_some(Message::BrowseBatchImport)),
        button(
            text(if app.editor.import_loading {
                locale.text(TextKey::Loading)
            } else {
                locale.text(TextKey::Load)
            })
            .size(13),
        )
        .padding([7, 12])
        .style(theme::button_secondary)
        .on_press_maybe(
            (!locked && !app.editor.import_loading && !app.editor_saving)
                .then_some(Message::LoadSshConfig),
        ),
    ]
    .spacing(10)
    .align_y(iced::Alignment::End);

    let mut import_card_col = column![import_source, file_row].spacing(12);
    if let Some(notice) = &app.editor.notice {
        import_card_col = import_card_col.push(inline_notice_banner(notice));
    }

    let mut body = column![
        container(import_card_col)
            .padding([16, 18])
            .width(Fill)
            .style(theme::card),
    ]
    .spacing(12);

    if let Some(plan) = &app.editor.import_plan {
        let mut rows = column![].width(Fill);
        for (index, item) in plan.items.iter().enumerate() {
            if index > 0 {
                rows = rows.push(hairline());
            }
            let allowed_values = if item.status == ImportStatus::New {
                vec![ImportAction::Import, ImportAction::Ignore]
            } else if item.can_overwrite {
                vec![ImportAction::Ignore, ImportAction::Overwrite]
            } else {
                vec![ImportAction::Ignore]
            };
            let action = app
                .editor
                .import_actions
                .get(index)
                .copied()
                .unwrap_or(ImportAction::Ignore);
            let allowed = localized_choices(allowed_values, locale, Locale::import_action);
            let selected_action = locale.choice(action, locale.import_action(action));
            let reason = localized_import_reason(
                locale,
                item.status,
                item.overwrite_protected,
                &item.reason,
            );
            let target = item
                .server
                .as_ref()
                .map(|server| format!("{}@{}:{}", server.user, server.host, server.port))
                .unwrap_or_else(|| reason.clone());
            let mut details = column![
                row![
                    text(
                        item.server
                            .as_ref()
                            .map_or(item.host_alias.as_str(), |server| server.display_name()),
                    )
                    .size(14)
                    .font(theme::font_semibold()),
                    container(
                        text(locale.import_status(item.status))
                            .size(11)
                            .style(theme::text_secondary),
                    )
                    .padding([1, 7])
                    .style(theme::pill_badge),
                ]
                .spacing(8)
                .align_y(Center),
                text(target).size(12).style(theme::text_secondary),
            ]
            .spacing(3)
            .width(Fill);

            if let Some(server) = &item.server {
                for mount_target in server.mount_targets() {
                    details = details.push(
                        text(format!(
                            "{}  ·  {}",
                            if mount_target.remote_path.is_empty() {
                                "~"
                            } else {
                                &mount_target.remote_path
                            },
                            display_mountpoint(&mount_target, None, locale)
                        ))
                        .size(11)
                        .style(theme::text_muted),
                    );
                }
            }
            if !reason.is_empty() {
                details = details.push(text(reason).size(11).style(theme::text_secondary));
            }
            rows = rows.push(
                container(
                    row![
                        details,
                        pick_list(allowed, Some(selected_action), move |action| {
                            Message::SshImportActionChanged(index, action.value)
                        })
                        .style(|t, s| theme::pick_list_style(t, s, false))
                        .width(Length::Fixed(132.0)),
                    ]
                    .spacing(12)
                    .align_y(Center),
                )
                .padding([11, 16])
                .width(Fill),
            );
        }
        body = body.push(container(rows).width(Fill).style(theme::card));
    }

    body.into()
}

fn auth_picker_element<'a>(
    draft: &'a ConnectionDraft,
    locale: Locale,
    locked: bool,
    source_locked: bool,
) -> Element<'a, Message> {
    if source_locked {
        let label = match locale {
            Locale::English => "From SSH config",
            Locale::Chinese => "由 SSH 配置决定",
        };
        return pick_list(vec![label], Some(label), |_| {
            Message::ConnectionAuthChanged(AuthMethod::Key)
        })
        .style(|t, s| theme::pick_list_style(t, s, true))
        .width(Fill)
        .into();
    }
    if draft.connection_method != ConnectionMethod::Native {
        let label = if draft.connection_method == ConnectionMethod::Interactive {
            interactive_auth_help(locale)
        } else {
            locale.text(TextKey::ManagedByOpenSsh)
        };
        return container(text(label).size(13).style(theme::text_secondary))
            .padding([8, 12])
            .width(Fill)
            .style(theme::subtle_panel)
            .into();
    }
    pick_list(
        localized_choices(AuthMethod::ALL, locale, Locale::auth_method),
        Some(locale.choice(draft.auth, locale.auth_method(draft.auth))),
        |auth| Message::ConnectionAuthChanged(auth.value),
    )
    .style(move |t, s| theme::pick_list_style(t, s, locked))
    .width(Fill)
    .into()
}

fn auth_credential_inputs<'a>(
    draft: &'a ConnectionDraft,
    controls: &ConnectionEditorControls,
    requirements: &mountmate_core::connection::ConnectionRequirements,
    source_locked: bool,
    locale: Locale,
) -> Option<Element<'a, Message>> {
    if draft.connection_method == ConnectionMethod::Native || source_locked {
        match draft.auth {
            AuthMethod::Password => Some(
                controls
                    .secret(
                        locale.text(TextKey::Password),
                        locale.text(if requirements.password && !source_locked {
                            TextKey::PasswordRequired
                        } else {
                            TextKey::Optional
                        }),
                        &draft.password,
                        draft.preserved_secret_state(CredentialKind::Password),
                        CredentialKind::Password,
                        requirements.password && !source_locked,
                    )
                    .into(),
            ),
            AuthMethod::Key => Some(
                row![
                    controls.file(
                        locale.text(TextKey::PrivateKeyFile),
                        &draft.key_file,
                        ConnectionField::KeyFile,
                        Message::BrowsePrivateKey,
                        locale.text(TextKey::Browse),
                        requirements.key_file && !source_locked,
                    ),
                    controls.secret(
                        locale.text(TextKey::KeyPassphrase),
                        locale.text(TextKey::Optional),
                        &draft.key_passphrase,
                        draft.preserved_secret_state(CredentialKind::KeyPassphrase),
                        CredentialKind::KeyPassphrase,
                        false,
                    ),
                ]
                .spacing(12)
                .into(),
            ),
        }
    } else if draft.connection_method == ConnectionMethod::Openssh {
        Some(
            column![
                controls.file(
                    locale.text(TextKey::PrivateKeyFile),
                    &draft.key_file,
                    ConnectionField::KeyFile,
                    Message::BrowsePrivateKey,
                    locale.text(TextKey::Browse),
                    requirements.key_file,
                ),
                text(locale.text(TextKey::OpenSshKeyHelp))
                    .size(12)
                    .style(theme::text_secondary),
            ]
            .spacing(8)
            .into(),
        )
    } else {
        None
    }
}

fn mount_points_card<'a>(
    app: &'a App,
    draft: &'a ConnectionDraft,
    locale: Locale,
) -> Element<'a, Message> {
    let path_locked = draft
        .editing_id
        .as_ref()
        .is_some_and(|id| !app.mapping_can_modify(id));
    let primary_controls = ConnectionEditorControls {
        locale,
        locked: path_locked,
    };

    let mut paths = column![section_heading(
        match locale {
            Locale::English => "Mount directories",
            Locale::Chinese => "挂载目录",
        },
        None,
    )]
    .spacing(12);

    if draft.primary_mount {
        let remote_path = remote_path_control(
            &draft.remote_path,
            locale,
            path_locked,
            "connection-remote-path".into(),
            |base| Message::RemotePathChanged(MappingRow::Primary, RemotePathChange::Base(base)),
            |suffix| {
                Message::RemotePathChanged(MappingRow::Primary, RemotePathChange::Suffix(suffix))
            },
        );
        let primary_choice = mountpoint_choice(&draft.mountpoint);
        let custom_mountpoint = primary_choice == "custom";
        let mut mountpoint = column![
            row![
                connection_field_label(locale.text(TextKey::Mountpoint), custom_mountpoint),
                settings_help(mountpoint_help(locale)),
            ]
            .spacing(5),
            pick_list(
                mountpoint_options(locale, &app.editor.drives, &draft.mountpoint),
                Some(mountpoint_option_label(&primary_choice, locale)),
                move |label| {
                    Message::MountpointChoiceChanged(mountpoint_option_value(&label, locale))
                },
            )
            .style(move |t, s| theme::pick_list_style(t, s, path_locked))
            .width(Fill),
        ]
        .spacing(5)
        .width(Fill);

        if custom_mountpoint {
            let custom_value = if draft.mountpoint == CUSTOM_MOUNTPOINT_PENDING {
                &app.editor.custom_mountpoint
            } else {
                &draft.mountpoint
            };
            mountpoint = mountpoint.push(
                row![
                    text_input(locale.text(TextKey::Mountpoint), custom_value)
                        .id("connection-mountpoint")
                        .on_input_maybe((!path_locked).then_some(Message::CustomMountpointChanged))
                        .style(theme::input)
                        .width(Fill),
                    button(locale.text(TextKey::Browse))
                        .padding([7, 11])
                        .style(theme::button_secondary)
                        .on_press_maybe((!path_locked).then_some(Message::BrowseMountpoint)),
                ]
                .spacing(8),
            );
            let preflight_text = match &app.editor.preflight {
                MountpointPreflight::Checking(_) => Some((
                    match locale {
                        Locale::English => "Checking mountpoint availability…",
                        Locale::Chinese => "正在检查挂载点可用性…",
                    }
                    .to_owned(),
                    false,
                )),
                MountpointPreflight::Valid(_) => Some((
                    match locale {
                        Locale::English => "Mountpoint is available",
                        Locale::Chinese => "挂载点可用",
                    }
                    .to_owned(),
                    false,
                )),
                MountpointPreflight::Invalid { error, .. } => Some((
                    match locale {
                        Locale::English => format!("Mountpoint unavailable: {error}"),
                        Locale::Chinese => format!("挂载点不可用：{error}"),
                    },
                    true,
                )),
                MountpointPreflight::NotRequired => None,
            };
            if let Some((message, is_error)) = preflight_text {
                mountpoint = mountpoint.push(text(message).size(12).style(if is_error {
                    theme::text_danger
                } else {
                    theme::text_secondary
                }));
            }
        }

        let mut primary_row = row![remote_path, mountpoint].spacing(12);
        if !draft.mounts.is_empty() {
            primary_row = primary_row.push(
                button(icon(Icon::Trash, 15.0, IconTone::Danger))
                    .padding([8, 9])
                    .style(theme::button_destructive)
                    .on_press_maybe((!path_locked).then_some(Message::RemovePrimaryMapping)),
            );
        }
        paths = paths.push(primary_controls.freeze(primary_row));
    }

    for (index, mapping) in draft.mounts.iter().enumerate() {
        let frozen = draft
            .editing_id
            .as_ref()
            .is_some_and(|id| !app.mapping_can_modify(&format!("{id}--mount-{}", mapping.id)));
        let row_controls = ConnectionEditorControls {
            locale,
            locked: frozen,
        };
        let choice = mountpoint_choice(&mapping.mountpoint);
        let mut local = column![
            text(locale.text(TextKey::Mountpoint))
                .size(12)
                .style(theme::text_secondary),
            pick_list(
                mountpoint_options(locale, &app.editor.drives, &mapping.mountpoint),
                Some(mountpoint_option_label(&choice, locale)),
                move |value| {
                    Message::MappingLocalChoice(index, mountpoint_option_value(&value, locale))
                },
            )
            .style(move |t, s| theme::pick_list_style(t, s, frozen))
            .width(Fill),
        ]
        .spacing(5)
        .width(Fill);

        if choice == "custom" {
            local = local.push(
                row![
                    text_input(
                        locale.text(TextKey::Mountpoint),
                        if mapping.mountpoint == CUSTOM_MOUNTPOINT_PENDING {
                            ""
                        } else {
                            &mapping.mountpoint
                        },
                    )
                    .on_input_maybe(
                        (!frozen)
                            .then_some(move |value| Message::MappingLocalChanged(index, value)),
                    )
                    .style(theme::input)
                    .width(Fill),
                    button(locale.text(TextKey::Browse))
                        .padding([7, 11])
                        .style(theme::button_secondary)
                        .on_press_maybe((!frozen).then_some(Message::MappingBrowse(index))),
                ]
                .spacing(8),
            );
        }

        let remote = remote_path_control(
            &mapping.remote_path,
            locale,
            frozen,
            format!("mapping-{}-remote-path", mapping.id),
            move |base| {
                Message::RemotePathChanged(
                    MappingRow::Additional(index),
                    RemotePathChange::Base(base),
                )
            },
            move |suffix| {
                Message::RemotePathChanged(
                    MappingRow::Additional(index),
                    RemotePathChange::Suffix(suffix),
                )
            },
        );

        paths = paths.push(hairline()).push(
            row_controls.freeze(
                row![
                    remote,
                    local,
                    button(icon(Icon::Trash, 15.0, IconTone::Danger))
                        .padding([8, 9])
                        .style(theme::button_destructive)
                        .on_press_maybe(
                            (!frozen && (draft.primary_mount || draft.mounts.len() > 1))
                                .then_some(Message::RemoveMountMapping(index)),
                        ),
                ]
                .spacing(12),
            ),
        );
    }

    let mut add_paths = row![].spacing(8);
    if draft.source == ConnectionSource::SaiCluster {
        add_paths = add_paths.push(
            button(
                row![
                    icon(Icon::Plus, 14.0, IconTone::Primary),
                    text(match locale {
                        Locale::English => "Choose authorized directories",
                        Locale::Chinese => "选择授权目录",
                    })
                    .size(12)
                    .font(theme::font_medium()),
                ]
                .spacing(5)
                .align_y(Center),
            )
            .padding([6, 12])
            .style(theme::button_secondary)
            .on_press_maybe(
                (sai_setup::State::can_choose_directories(draft)
                    && draft.mounts.len() + usize::from(draft.primary_mount) < 64)
                    .then_some(Message::SaiSetup(sai_setup::Message::ChooseDirectories)),
            ),
        );
    }
    add_paths = add_paths.push(
        button(
            row![
                icon(Icon::Plus, 14.0, IconTone::Secondary),
                text(
                    match (locale, draft.source == ConnectionSource::SaiCluster) {
                        (Locale::English, true) => "Add directory manually",
                        (Locale::Chinese, true) => "手动添加目录",
                        (Locale::English, false) => "Add directory",
                        (Locale::Chinese, false) => "添加目录",
                    }
                )
                .size(12),
            ]
            .spacing(5)
            .align_y(Center),
        )
        .padding([6, 12])
        .style(theme::button_ghost)
        .on_press_maybe(
            (draft.mounts.len() + usize::from(draft.primary_mount) < 64)
                .then_some(Message::AddMountMapping),
        ),
    );
    paths = paths.push(add_paths);

    container(paths)
        .padding([16, 18])
        .width(Fill)
        .style(theme::card)
        .into()
}

#[allow(clippy::too_many_arguments)]
fn advanced_options_body<'a>(
    app: &'a App,
    draft: &'a ConnectionDraft,
    mounted_controls: &ConnectionEditorControls,
    field_controls: &ConnectionEditorControls,
    requirements: &mountmate_core::connection::ConnectionRequirements,
    field_locked: bool,
    source_locked: bool,
    locale: Locale,
) -> Element<'a, Message> {
    let port_alias = freeze_ssh_config_fields(
        row![
            field_controls.input(
                locale.text(TextKey::Port),
                &draft.port,
                ConnectionField::Port,
                requirements.port,
            ),
            field_controls.input(
                locale.text(TextKey::SshHostAlias),
                &draft.host_alias,
                ConnectionField::HostAlias,
                requirements.host_alias,
            ),
        ]
        .spacing(12),
        locale,
        source_locked,
    );

    let mounted_locked = mounted_controls.locked;
    let transport = labeled_control_with_help(
        locale.text(TextKey::Transport),
        pick_list(
            localized_choices(ConnectionMethod::ALL, locale, Locale::connection_method),
            Some(locale.choice(
                draft.connection_method,
                locale.connection_method(draft.connection_method),
            )),
            |method| Message::ConnectionMethodChanged(method.value),
        )
        .style(move |t, s| theme::pick_list_style(t, s, mounted_locked))
        .width(Fill),
        transport_help(locale),
    );

    let mut managed_fields = column![].spacing(8);
    if matches!(
        draft.source,
        ConnectionSource::Manual | ConnectionSource::SaiCluster
    ) {
        managed_fields = managed_fields.push(
            checkbox(draft.ssh_config_managed)
                .label(locale.text(TextKey::WriteManagedProfile))
                .on_toggle_maybe((!field_locked).then_some(Message::ManagedSshChanged))
                .style(theme::checkbox_style),
        );
        if draft.ssh_config_managed
            && draft.connection_method == ConnectionMethod::Native
            && draft.auth == AuthMethod::Key
        {
            managed_fields = managed_fields.push(
                checkbox(draft.copy_key_to_ssh_dir)
                    .label(locale.text(TextKey::CopyPrivateKey))
                    .on_toggle_maybe((!field_locked).then_some(Message::CopyKeyChanged))
                    .style(theme::checkbox_style),
            );
        }
    }

    let startup_control: Element<'_, Message> =
        if draft.connection_method == ConnectionMethod::Interactive {
            text(match locale {
                Locale::English => "Unavailable for interactive SSH",
                Locale::Chinese => "交互式 SSH 不支持登录自启",
            })
            .size(12)
            .style(theme::text_muted)
            .into()
        } else {
            toggler(draft.auto_mount_at_login)
                .label(match locale {
                    Locale::English => "Mount automatically at login",
                    Locale::Chinese => "登录时自动挂载",
                })
                .on_toggle_maybe((!field_locked).then_some(Message::ConnectionStartupChanged))
                .style(theme::toggler_style)
                .into()
        };

    let org_row = row![
        labeled_control(
            match locale {
                Locale::English => "Tags",
                Locale::Chinese => "标签",
            },
            text_input(
                match locale {
                    Locale::English => "Comma-separated tags",
                    Locale::Chinese => "用逗号分隔多个标签",
                },
                &app.editor.tags_input,
            )
            .id("connection-tags")
            .on_input_maybe((!field_locked).then_some(Message::ConnectionTagsChanged))
            .style(theme::input)
            .width(Fill),
        ),
        labeled_control(
            match locale {
                Locale::English => "Login startup",
                Locale::Chinese => "登录自启",
            },
            container(startup_control).padding([6, 0]),
        ),
    ]
    .spacing(12);

    let mut body = column![port_alias, transport].spacing(12);

    if draft.source == ConnectionSource::SaiCluster {
        // Expose host/user/key fields inside Advanced for inspection when needed
        body = body.push(
            row![
                field_controls.input(
                    locale.text(TextKey::IpHost),
                    &draft.host,
                    ConnectionField::Host,
                    requirements.host,
                ),
                field_controls.input(
                    locale.text(TextKey::User),
                    &draft.user,
                    ConnectionField::User,
                    requirements.user,
                ),
            ]
            .spacing(12),
        );
        if let Some(auth_inputs) =
            auth_credential_inputs(draft, field_controls, requirements, source_locked, locale)
        {
            body = body.push(auth_inputs);
        }
    }

    body.push(freeze_ssh_config_fields(
        column![managed_fields, org_row].spacing(12),
        locale,
        source_locked,
    ))
    .into()
}
