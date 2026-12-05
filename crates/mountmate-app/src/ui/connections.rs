//! Main connections workspace: single-row 52px header, grouped HPC high-speed
//! storage and remote server rows, floating overflow menus, and direct-transfer capsule.

use iced::widget::{
    Space, button, checkbox, column, container, mouse_area, pick_list, progress_bar, responsive,
    row, scrollable, stack, text, text_input, tooltip,
};
use iced::{Center, Element, Fill, Length, Padding};
use mountmate_core::app_command::AppCommand;
use mountmate_core::connection::ConnectionSource;
use mountmate_core::process::MountStatus;
use mountmate_core::{APP_NAME, ConnectionMethod, ServerConfig};

use super::UiMessage;
use super::components::{
    StatusTone, capacity_strip, drive_tile_with_dot, empty_state, hairline, mount_pill,
    sai_micro_badge, status_dot, top_bar, transfer_capsule,
};
use super::svg_icons::{Icon, IconTone, icon, sai_mountmate_logo};
use super::theme::{self, ProgressTone};
use super::transfers::{human_transfer_summary, mount_transfer_overview};
use crate::i18n::{Locale, TextKey};
use crate::mount_feedback::WritebackState;
use crate::{
    App, ConnectionListMode, ConnectionOperationError, ConnectionSort, ConnectionSortMenuAction,
    Message, MountErrorAction, MountOperation, can_move_connection, connection_status_label,
    connection_tags, display_mountpoint, mount_button_action, mount_error_message,
    mount_error_summary, visible_connections,
};

pub(crate) fn view(app: &App) -> Element<'_, Message> {
    let locale = app.locale();
    let reordering = app.connection_list_mode == ConnectionListMode::Reorder;
    let can_add = !reordering && !app.connection_list_saving;

    let mounted_total = app
        .mount_targets
        .iter()
        .filter(|target| {
            app.mount_status(&target.id) == Some(MountStatus::Mounted)
                && !app.mount_status_unavailable(&target.id)
        })
        .count();

    let transfer_overview = mount_transfer_overview(app);
    let transfer_badge_count = transfer_overview.badge_count();

    // -----------------------------------------------------------------------
    // 52px single-row header bar (hard cap: <= 3 visible right actions)
    // -----------------------------------------------------------------------
    let dark = app.is_dark_theme();
    let brand_logo = container(sai_mountmate_logo(22.0, dark))
        .width(Length::Fixed(28.0))
        .height(Length::Fixed(28.0))
        .center_x(Length::Fixed(28.0))
        .center_y(Length::Fixed(28.0))
        .style(|t| theme::logo_tile(t, 7.0));

    let mut left_header = row![
        brand_logo,
        text(APP_NAME).size(15).font(theme::font_semibold()),
        text("by SAI").size(12).style(theme::text_muted),
    ]
    .spacing(8)
    .align_y(Center);

    if mounted_total > 0 {
        let count_text = match locale {
            Locale::English => format!("{mounted_total} mounted"),
            Locale::Chinese => format!("{mounted_total} 个已挂载"),
        };
        left_header = left_header.push(
            container(text(count_text).size(12).style(theme::text_secondary))
                .padding([2, 8])
                .style(theme::pill_badge),
        );
    }

    let show_search_input = !reordering
        && (app.servers.len() >= 4 || app.ui.search_expanded || !app.connection_search.is_empty());

    let search_control: Element<'_, Message> = if reordering || app.servers.is_empty() {
        Space::new().width(0).into()
    } else if show_search_input {
        let mut box_row = row![
            icon(Icon::Search, 14.0, IconTone::Muted),
            text_input(
                locale.text(TextKey::SearchConnections),
                &app.connection_search,
            )
            .on_input(Message::ConnectionSearchChanged)
            .size(13)
            .padding([5, 6])
            .style(theme::search_input)
            .width(Length::Fixed(164.0)),
        ]
        .spacing(4)
        .align_y(Center);

        if !app.connection_search.is_empty() {
            box_row = box_row.push(
                button(icon(Icon::Close, 13.0, IconTone::Secondary))
                    .padding([4, 4])
                    .style(theme::button_ghost)
                    .on_press(Message::ConnectionSearchChanged(String::new())),
            );
        } else if app.servers.len() < 4 {
            box_row = box_row.push(
                button(icon(Icon::Close, 13.0, IconTone::Secondary))
                    .padding([4, 4])
                    .style(theme::button_ghost)
                    .on_press(Message::Ui(UiMessage::ToggleSearch)),
            );
        }
        box_row.into()
    } else {
        tooltip(
            button(icon(Icon::Search, 16.0, IconTone::Secondary))
                .padding([7, 8])
                .style(theme::button_ghost)
                .on_press(Message::Ui(UiMessage::ToggleSearch)),
            container(text(locale.text(TextKey::SearchConnections)).size(12))
                .padding([6, 8])
                .style(theme::tooltip_card),
            tooltip::Position::Bottom,
        )
        .into()
    };

    let add_label = match locale {
        Locale::English => "New",
        Locale::Chinese => "新建",
    };
    let add_button = button(
        row![
            icon(
                Icon::Plus,
                15.0,
                if can_add {
                    IconTone::OnAccent
                } else {
                    IconTone::Disabled
                },
            ),
            text(add_label).size(13).font(theme::font_medium()),
        ]
        .spacing(5)
        .align_y(Center),
    )
    .padding([6, 12])
    .style(theme::button_primary)
    .on_press_maybe(can_add.then_some(Message::AddConnection));

    let more_button = button(icon(
        Icon::MoreHorizontal,
        16.0,
        if app.ui.top_menu_open {
            IconTone::Accent
        } else {
            IconTone::Secondary
        },
    ))
    .padding([7, 8])
    .style(if app.ui.top_menu_open {
        theme::button_secondary
    } else {
        theme::button_ghost
    })
    .on_press(Message::Ui(UiMessage::ToggleTopMenu));

    let right_header = row![search_control, add_button, more_button]
        .spacing(8)
        .align_y(Center);

    let header = top_bar(left_header, right_header);

    // -----------------------------------------------------------------------
    // Optional contextual strip: ONLY when in Batch/Tags/Reorder OR tags exist
    // -----------------------------------------------------------------------
    let mut workspace = column![].spacing(12).width(Fill);

    if let Some(mode_bar) = mode_banner(app, locale) {
        workspace = workspace.push(mode_bar);
    }

    let all_tags = connection_tags(&app.servers);
    if !reordering && !all_tags.is_empty() {
        workspace = workspace.push(tag_filter_bar(app, &all_tags, locale));
    }

    // -----------------------------------------------------------------------
    // Main drive list or first-run empty state
    // -----------------------------------------------------------------------
    let list_body: Element<'_, Message> = if app.servers.is_empty() {
        empty_state(locale, can_add, dark)
    } else {
        let visible = visible_connections(
            &app.servers,
            &app.connection_search,
            app.connection_tag_filter.as_deref(),
            app.connection_sort,
        );
        if visible.is_empty() {
            container(
                column![
                    icon(Icon::Search, 24.0, IconTone::Muted),
                    text(locale.text(TextKey::NoMatchingConnections))
                        .size(14)
                        .style(theme::text_secondary),
                    button(match locale {
                        Locale::English => "Clear filters",
                        Locale::Chinese => "清除筛选",
                    })
                    .padding([6, 12])
                    .style(theme::button_secondary)
                    .on_press(Message::Ui(UiMessage::ClearConnectionFilters)),
                ]
                .spacing(10)
                .align_x(Center),
            )
            .padding(44)
            .width(Fill)
            .center_x(Fill)
            .into()
        } else if reordering {
            let mut items = column![].spacing(10).width(Fill);
            for server in visible {
                items = items.push(connection_item(app, server, locale));
            }
            items.into()
        } else {
            let (sai_storage, ssh_servers): (Vec<_>, Vec<_>) = visible
                .into_iter()
                .partition(|server| is_sai_storage(server));
            let mut items = column![].spacing(10).width(Fill);
            if !sai_storage.is_empty() {
                items = items.push(storage_section_header(
                    true,
                    match locale {
                        Locale::English => "SAI Parallel Storage",
                        Locale::Chinese => "SAI 超算存储",
                    },
                    sai_storage.len(),
                ));
                for server in &sai_storage {
                    items = items.push(connection_item(app, server, locale));
                }
            }
            if !ssh_servers.is_empty() {
                if !sai_storage.is_empty() {
                    items = items.push(Space::new().height(4));
                }
                items = items.push(storage_section_header(
                    false,
                    match locale {
                        Locale::English => "SSH Servers",
                        Locale::Chinese => "SSH 服务器",
                    },
                    ssh_servers.len(),
                ));
                for server in &ssh_servers {
                    items = items.push(connection_item(app, server, locale));
                }
            }
            items.into()
        }
    };

    workspace = workspace.push(
        scrollable(container(list_body).padding(Padding {
            top: 2.0,
            right: 4.0,
            bottom: 12.0,
            left: 0.0,
        }))
        .height(Fill),
    );

    // -----------------------------------------------------------------------
    // Floating 44px bottom write-back capsule (ZERO height when confirmed idle)
    // -----------------------------------------------------------------------
    if transfer_overview.should_show_capsule() {
        workspace = workspace.push(transfer_capsule(&transfer_overview, locale));
    }

    let main_surface = container(
        column![
            header,
            container(workspace)
                .padding([14, 20])
                .width(Fill)
                .height(Fill),
        ]
        .width(Fill)
        .height(Fill),
    )
    .width(Fill)
    .height(Fill)
    .style(theme::canvas);

    let active_row_menu_server = app.ui.expanded_row_menu.as_deref().and_then(|id| {
        if app.pending_delete.as_deref() == Some(id)
            || app.connection_list_mode != ConnectionListMode::Browse
        {
            None
        } else {
            app.servers.iter().find(|server| server.id == id)
        }
    });

    if app.ui.top_menu_open {
        let popover = top_overflow_popover(app, mounted_total, transfer_badge_count, locale);
        overlay_popover(main_surface.into(), popover, 54.0, 16.0)
    } else if let Some(server) = active_row_menu_server {
        // Render per-row overflow menu in the top-level stack anchored to the clicked
        // trigger button so bottom rows are never clipped and never jump to the top.
        let popover = row_overflow_popover(app, server, locale);
        let top = row_overflow_menu_top(
            app.ui.row_menu_anchor_y,
            app.ui.main_window_height,
            row_overflow_menu_height(app, server),
        );
        overlay_popover(main_surface.into(), popover, top, 32.0)
    } else {
        main_surface.into()
    }
}

fn row_overflow_menu_height(app: &App, server: &ServerConfig) -> f32 {
    let has_endpoint = (!server.user.is_empty() && !server.host.is_empty())
        || !server.host_alias.is_empty()
        || !server.host.is_empty();
    let header_height = if has_endpoint { 54.0 } else { 36.0 };
    let extra_rows = usize::from(app.interactive_terminals.contains_key(&server.id))
        + usize::from(server.mounts.is_empty());
    header_height + 96.0 + (extra_rows as f32) * 34.0
}

fn row_overflow_menu_top(
    anchor_y: Option<f32>,
    window_height: f32,
    estimated_menu_height: f32,
) -> f32 {
    let Some(click_y) = anchor_y else {
        return 72.0;
    };
    let min_top = 56.0_f32;
    let max_top = (window_height - estimated_menu_height - 12.0).max(min_top);
    let below = click_y + 18.0;
    if below <= max_top {
        below.max(min_top)
    } else {
        (click_y - estimated_menu_height - 16.0).clamp(min_top, max_top)
    }
}

fn overlay_popover<'a>(
    base: Element<'a, Message>,
    popover: Element<'a, Message>,
    top: f32,
    right: f32,
) -> Element<'a, Message> {
    // Use a 3-layer stack so outside clicks hit the backdrop mouse_area while
    // clicks inside the opaque popover reach menu buttons without dismissing first.
    stack![
        base,
        mouse_area(container(Space::new()).width(Fill).height(Fill))
            .on_press(Message::Ui(UiMessage::CloseMenus)),
        container(
            column![
                Space::new().height(Length::Fixed(top)),
                row![Space::new().width(Fill), popover]
                    .padding(Padding {
                        top: 0.0,
                        right,
                        bottom: 0.0,
                        left: 16.0,
                    })
                    .width(Fill),
            ]
            .width(Fill)
            .height(Fill),
        )
        .width(Fill)
        .height(Fill),
    ]
    .width(Fill)
    .height(Fill)
    .into()
}

fn is_sai_storage(server: &ServerConfig) -> bool {
    server.source == ConnectionSource::SaiCluster.as_str()
}

fn storage_section_header<'a>(is_sai: bool, title: &'a str, count: usize) -> Element<'a, Message> {
    let mut header = row![].spacing(7).align_y(Center);
    if is_sai {
        header = header.push(sai_micro_badge());
    }
    header
        .push(
            text(title)
                .size(12)
                .font(theme::font_semibold())
                .style(theme::text_secondary),
        )
        .push(text(format!("{count}")).size(11).style(theme::text_muted))
        .into()
}

fn directory_display_parts(remote_path: &str, locale: Locale) -> (String, Option<String>) {
    let trimmed = remote_path.trim();
    if trimmed.is_empty() || trimmed == "~" {
        return ("~".to_owned(), None);
    }
    let clean = trimmed.trim_end_matches('/');
    if clean.is_empty() {
        return ("/".to_owned(), None);
    }
    let segments: Vec<&str> = clean.split('/').filter(|part| !part.is_empty()).collect();
    if segments.len() == 2 && segments[0] == "home" {
        let title = match locale {
            Locale::English => "Personal".to_owned(),
            Locale::Chinese => "个人目录".to_owned(),
        };
        return (title, Some(trimmed.to_owned()));
    }
    if segments.len() == 3 && segments[0] == "org" {
        let org = segments[1];
        let leaf = segments[2];
        let title = if leaf == "share" {
            match locale {
                Locale::English => format!("{org} · Shared"),
                Locale::Chinese => format!("{org} · 共享目录"),
            }
        } else {
            format!("{org} / {leaf}")
        };
        return (title, Some(trimmed.to_owned()));
    }
    if let Some((_, last)) = clean.rsplit_once('/')
        && !last.is_empty()
    {
        return (last.to_owned(), Some(trimmed.to_owned()));
    }
    (trimmed.to_owned(), None)
}

fn top_overflow_popover<'a>(
    app: &'a App,
    mounted_total: usize,
    active_transfers: usize,
    locale: Locale,
) -> Element<'a, Message> {
    let reordering = app.connection_list_mode == ConnectionListMode::Reorder;
    let busy_saving = app.connection_list_saving;

    let menu_btn = |kind: Icon, label: String, msg: Option<Message>, danger: bool| {
        let tone = if msg.is_none() {
            IconTone::Disabled
        } else if danger {
            IconTone::Danger
        } else {
            IconTone::Secondary
        };
        let style: fn(&iced::Theme, button::Status) -> button::Style = if danger {
            theme::button_destructive
        } else {
            theme::button_menu_item
        };
        button(
            row![icon(kind, 15.0, tone), text(label).size(13)]
                .spacing(10)
                .align_y(Center),
        )
        .padding([7, 10])
        .width(Fill)
        .style(style)
        .on_press_maybe(msg)
    };

    let transfers_label = if active_transfers == 0 {
        locale.text(TextKey::Transfers).to_owned()
    } else {
        format!("{} ({active_transfers})", locale.text(TextKey::Transfers))
    };

    let sort_header = locale.text(TextKey::SortConnections);

    let mut sort_pills = row![].spacing(4).align_y(Center);
    for sort in ConnectionSort::ALL {
        let selected = app.connection_sort == sort;
        sort_pills = sort_pills.push(
            button(text(locale.connection_sort(sort)).size(11))
                .padding([4, 8])
                .style(move |t, s| theme::button_pill(t, s, selected))
                .on_press_maybe((!reordering).then_some(Message::ConnectionSortMenuChanged(
                    ConnectionSortMenuAction::Sort(sort),
                ))),
        );
    }

    let mut menu = column![
        menu_btn(
            Icon::Refresh,
            locale.text(TextKey::Refresh).to_owned(),
            (!reordering).then_some(Message::Refresh),
            false,
        ),
        menu_btn(
            Icon::DirectTransfer,
            transfers_label,
            (!reordering).then_some(Message::OpenTransfers),
            false,
        ),
        hairline(),
        container(
            column![
                text(sort_header).size(11).style(theme::text_muted),
                sort_pills,
            ]
            .spacing(6),
        )
        .padding([4, 8]),
        hairline(),
        menu_btn(
            Icon::Sliders,
            match locale {
                Locale::English => "Batch management",
                Locale::Chinese => "批量管理",
            }
            .into(),
            (!busy_saving && !reordering).then_some(Message::ConnectionListModeChanged(
                ConnectionListMode::Batch,
            )),
            false,
        ),
        menu_btn(
            Icon::Tag,
            match locale {
                Locale::English => "Manage tags",
                Locale::Chinese => "标签管理",
            }
            .into(),
            (!busy_saving && !reordering)
                .then_some(Message::ConnectionListModeChanged(ConnectionListMode::Tags)),
            false,
        ),
        menu_btn(
            Icon::ChevronUp,
            match locale {
                Locale::English => "Adjust order",
                Locale::Chinese => "调整顺序",
            }
            .into(),
            (!busy_saving && !reordering && app.servers.len() > 1).then_some(
                Message::ConnectionSortMenuChanged(ConnectionSortMenuAction::AdjustSavedOrder),
            ),
            false,
        ),
    ]
    .spacing(2);

    if mounted_total > 0 {
        menu = menu.push(hairline()).push(menu_btn(
            Icon::Eject,
            locale.text(TextKey::UnmountAll).to_owned(),
            Some(Message::AppCommand(AppCommand::UnmountAll)),
            false,
        ));
    }

    let log_label = match (locale, app.program_log.collapsed) {
        (Locale::English, true) => "Diagnostic logs",
        (Locale::English, false) => "Hide diagnostic logs",
        (Locale::Chinese, true) => "诊断日志",
        (Locale::Chinese, false) => "隐藏诊断日志",
    };

    menu = menu
        .push(hairline())
        .push(menu_btn(
            Icon::Document,
            log_label.into(),
            Some(Message::Ui(UiMessage::ToggleDiagnosticLog)),
            false,
        ))
        .push(menu_btn(
            Icon::Settings,
            match locale {
                Locale::English => "Preferences",
                Locale::Chinese => "偏好设置",
            }
            .into(),
            (!reordering && !busy_saving).then_some(Message::OpenSettings),
            false,
        ));

    // Wrap with opaque so clicks inside the popover do not dismiss prematurely
    // before buttons handle them.
    iced::widget::opaque(
        container(menu)
            .padding(6)
            .width(Length::Fixed(236.0))
            .style(theme::popover_menu),
    )
}

fn mode_banner<'a>(app: &'a App, locale: Locale) -> Option<Element<'a, Message>> {
    if app.connection_list_mode == ConnectionListMode::Browse {
        return None;
    }
    let selected_count = app.selected_connections.len();
    let selected_any = selected_count > 0;
    let visible_ids = visible_connections(
        &app.servers,
        &app.connection_search,
        app.connection_tag_filter.as_deref(),
        app.connection_sort,
    )
    .into_iter()
    .map(|server| server.id.as_str())
    .collect::<Vec<_>>();
    let all_selected = !visible_ids.is_empty()
        && visible_ids
            .iter()
            .all(|id| app.selected_connections.contains(*id));
    let selected_can_delete =
        selected_any && app.selected_connections.iter().all(|id| app.can_modify(id));

    let body: Element<'_, Message> = match app.connection_list_mode {
        ConnectionListMode::Browse => return None,
        ConnectionListMode::Batch => responsive(move |size| {
            let selection = row![
                checkbox(all_selected)
                    .label(match locale {
                        Locale::English => "Select all",
                        Locale::Chinese => "全选",
                    })
                    .on_toggle(Message::BatchSelectAllChanged)
                    .style(theme::checkbox_style),
                text(match locale {
                    Locale::English => format!("{selected_count} selected"),
                    Locale::Chinese => format!("已选 {selected_count} 项"),
                })
                .size(13)
                .style(theme::text_secondary),
                button(locale.text(TextKey::Mount))
                    .padding([5, 11])
                    .style(theme::button_primary)
                    .on_press_maybe(
                        (selected_any && !app.connection_list_saving)
                            .then_some(Message::BatchMountSelected),
                    ),
                button(locale.text(TextKey::Unmount))
                    .padding([5, 11])
                    .style(theme::button_secondary)
                    .on_press_maybe(
                        (selected_any && !app.connection_list_saving)
                            .then_some(Message::BatchUnmountSelected),
                    ),
            ]
            .spacing(10)
            .align_y(Center);

            let completion = row![
                button(match locale {
                    Locale::English => "Delete",
                    Locale::Chinese => "删除",
                })
                .padding([5, 10])
                .style(theme::button_destructive)
                .on_press_maybe(
                    (selected_can_delete && !app.connection_list_saving)
                        .then_some(Message::BatchDeleteSelected),
                ),
                button(match locale {
                    Locale::English => "Done",
                    Locale::Chinese => "完成",
                })
                .padding([5, 12])
                .style(theme::button_secondary)
                .on_press_maybe((!app.connection_list_saving).then_some(
                    Message::ConnectionListModeChanged(ConnectionListMode::Browse),
                )),
            ]
            .spacing(8)
            .align_y(Center);

            if size.width < 740.0 {
                column![selection, completion].spacing(8).into()
            } else {
                row![selection, Space::new().width(Fill), completion]
                    .spacing(10)
                    .align_y(Center)
                    .into()
            }
        })
        .height(Length::Shrink)
        .into(),
        ConnectionListMode::Tags => responsive(move |size| {
            let selection = row![
                checkbox(all_selected)
                    .label(match locale {
                        Locale::English => "Select all",
                        Locale::Chinese => "全选",
                    })
                    .on_toggle(Message::BatchSelectAllChanged)
                    .style(theme::checkbox_style),
                text(match locale {
                    Locale::English => format!("{selected_count} selected"),
                    Locale::Chinese => format!("已选 {selected_count} 项"),
                })
                .size(13)
                .style(theme::text_secondary),
            ]
            .spacing(10)
            .align_y(Center);

            let existing_tags = connection_tags(&app.servers);
            let tagging = row![
                pick_list(
                    existing_tags,
                    app.batch_existing_tag.clone(),
                    Message::BatchExistingTagChanged,
                )
                .placeholder(match locale {
                    Locale::English => "Existing tag",
                    Locale::Chinese => "选择标签",
                })
                .style(|t, s| theme::pick_list_style(t, s, false))
                .width(Length::Fixed(140.0)),
                text_input(
                    match locale {
                        Locale::English => "New tag name",
                        Locale::Chinese => "或新建标签",
                    },
                    &app.batch_tag_input,
                )
                .on_input(Message::BatchTagInputChanged)
                .style(theme::input)
                .width(Length::Fixed(156.0)),
                button(match locale {
                    Locale::English => "Add tag",
                    Locale::Chinese => "添加标签",
                })
                .padding([6, 12])
                .style(theme::button_primary)
                .on_press_maybe(
                    (selected_any
                        && !app.connection_list_saving
                        && (app.batch_existing_tag.is_some()
                            || !app.batch_tag_input.trim().is_empty()))
                    .then_some(Message::BatchAddTag),
                ),
            ]
            .spacing(8)
            .align_y(Center);

            let completion = button(match locale {
                Locale::English => "Done",
                Locale::Chinese => "完成",
            })
            .padding([6, 12])
            .style(theme::button_secondary)
            .on_press_maybe((!app.connection_list_saving).then_some(
                Message::ConnectionListModeChanged(ConnectionListMode::Browse),
            ));

            if size.width < 760.0 {
                column![selection, tagging, completion].spacing(8).into()
            } else {
                row![
                    column![selection, tagging].spacing(8),
                    Space::new().width(Fill),
                    completion
                ]
                .spacing(10)
                .align_y(Center)
                .into()
            }
        })
        .height(Length::Shrink)
        .into(),
        ConnectionListMode::Reorder => row![
            text(match locale {
                Locale::English => "Adjust display order",
                Locale::Chinese => "调整连接顺序",
            })
            .size(13)
            .font(theme::font_medium()),
            Space::new().width(Fill),
            button(locale.text(TextKey::Cancel))
                .padding([5, 11])
                .style(theme::button_secondary)
                .on_press_maybe(
                    (!app.connection_list_saving).then_some(Message::CancelConnectionOrder),
                ),
            button(match locale {
                Locale::English => "Save order",
                Locale::Chinese => "保存顺序",
            })
            .padding([5, 12])
            .style(theme::button_primary)
            .on_press_maybe((!app.connection_list_saving).then_some(Message::SaveConnectionOrder),),
        ]
        .spacing(8)
        .align_y(Center)
        .into(),
    };

    Some(
        container(body)
            .padding([10, 14])
            .width(Fill)
            .style(theme::subtle_panel)
            .into(),
    )
}

fn tag_filter_bar<'a>(app: &'a App, tags: &[String], locale: Locale) -> Element<'a, Message> {
    let all_selected = app.connection_tag_filter.is_none();
    let mut pills = row![
        button(
            text(match locale {
                Locale::English => "All",
                Locale::Chinese => "全部",
            })
            .size(12)
        )
        .padding([4, 11])
        .style(move |t, s| theme::button_pill(t, s, all_selected))
        .on_press(Message::ConnectionTagFilterChanged(None)),
    ]
    .spacing(6)
    .align_y(Center);

    for tag in tags {
        if app.connection_list_mode == ConnectionListMode::Batch {
            let tag_selected = app
                .servers
                .iter()
                .filter(|server| server.tags.iter().any(|candidate| candidate == tag))
                .all(|server| app.selected_connections.contains(&server.id));
            let select_tag = tag.clone();
            pills = pills.push(
                checkbox(tag_selected)
                    .on_toggle(move |selected| {
                        Message::BatchTagSelectionChanged(select_tag.clone(), selected)
                    })
                    .style(theme::checkbox_style),
            );
        }
        let filter_tag = tag.clone();
        let selected = app.connection_tag_filter.as_deref() == Some(tag.as_str());
        pills = pills.push(
            button(text(tag.clone()).size(12))
                .padding([4, 11])
                .style(move |t, s| theme::button_pill(t, s, selected))
                .on_press(Message::ConnectionTagFilterChanged(Some(filter_tag))),
        );
        if app.connection_list_mode == ConnectionListMode::Tags {
            pills = pills.push(
                button(icon(Icon::Close, 11.0, IconTone::Secondary))
                    .padding([4, 5])
                    .style(theme::button_ghost)
                    .on_press_maybe(
                        (!app.connection_list_saving)
                            .then_some(Message::RemoveTagEverywhere(tag.clone())),
                    ),
            );
        }
    }

    scrollable(pills)
        .direction(iced::widget::scrollable::Direction::Horizontal(
            iced::widget::scrollable::Scrollbar::new()
                .width(4)
                .scroller_width(4),
        ))
        .height(Length::Shrink)
        .into()
}

fn connection_item<'a>(
    app: &'a App,
    server: &'a ServerConfig,
    locale: Locale,
) -> Element<'a, Message> {
    if server.mounts.is_empty() {
        single_mount_card(app, server, locale)
    } else {
        cluster_group_card(app, server, locale)
    }
}

fn status_tone(status: MountStatus, unavailable: bool, has_error: bool) -> StatusTone {
    if has_error || unavailable || status == MountStatus::Stale {
        StatusTone::Error
    } else {
        match status {
            MountStatus::Mounted => StatusTone::Connected,
            MountStatus::Starting => StatusTone::Busy,
            MountStatus::Unmounted => StatusTone::Idle,
            MountStatus::Stale => StatusTone::Error,
        }
    }
}

fn compact_remote_summary(path: &str, locale: Locale) -> String {
    let trimmed = path.trim();
    if trimmed.is_empty() {
        match locale {
            Locale::English => "Home directory (~)".into(),
            Locale::Chinese => "用户主目录 (~)".into(),
        }
    } else {
        trimmed.to_owned()
    }
}

fn single_mount_card<'a>(
    app: &'a App,
    server: &'a ServerConfig,
    locale: Locale,
) -> Element<'a, Message> {
    let id = &server.id;
    let status = app.mount_status(id).unwrap_or(MountStatus::Unmounted);
    let unavailable = app.mount_status_unavailable(id);
    let busy = app.busy.contains(id);
    let waiting = app.pending_unmount_after_sync.contains(id);
    let error = app.operation_errors.get(id);
    let mounted = status == MountStatus::Mounted && !unavailable;
    let tone = status_tone(status, unavailable, error.is_some());

    let auto_mount_at_login = (app.settings.startup_all || server.auto_mount_at_login)
        && server.connection_method != ConnectionMethod::Interactive;
    let login_startup_available = server.connection_method != ConnectionMethod::Interactive;
    let list_mode = app.connection_list_mode;

    let is_sai = is_sai_storage(server);
    let tile = drive_tile_with_dot(
        is_sai,
        Icon::ServerStack,
        mounted,
        error.is_some() || unavailable,
        tone,
        app.is_dark_theme(),
    );

    let mut title_row = row![
        text(server.display_name())
            .size(14)
            .font(theme::font_semibold()),
    ]
    .spacing(7)
    .align_y(Center);

    if mounted {
        let mountpoint_label = display_mountpoint(server, app.observed_mountpoint(id), locale);
        if !mountpoint_label.is_empty() {
            title_row = title_row.push(mount_pill(mountpoint_label));
        }
    }

    if auto_mount_at_login && list_mode == ConnectionListMode::Browse {
        title_row = title_row.push(
            container(
                text(match locale {
                    Locale::English => "Auto",
                    Locale::Chinese => "自启",
                })
                .size(11)
                .style(theme::text_muted),
            )
            .padding([1, 6])
            .style(theme::pill_badge),
        );
    }

    if list_mode == ConnectionListMode::Tags && !server.tags.is_empty() {
        for tag in &server.tags {
            title_row =
                title_row.push(
                    container(
                        row![
                            text(tag).size(11).style(theme::text_secondary),
                            button(icon(Icon::Close, 10.0, IconTone::Secondary))
                                .padding([1, 3])
                                .style(theme::button_ghost)
                                .on_press_maybe((!app.connection_list_saving).then_some(
                                    Message::RemoveConnectionTag(id.clone(), tag.clone()),
                                )),
                        ]
                        .spacing(3)
                        .align_y(Center),
                    )
                    .padding([1, 6])
                    .style(theme::pill_badge),
                );
        }
    }

    let mut details = column![title_row].spacing(5).width(Fill);

    if mounted {
        let capacity = app.mount_feedback.capacity(id);
        let checking = app.capacity_refreshing
            && capacity.is_none()
            && !app.mount_feedback.capacity_failed(id);
        details = details.push(capacity_strip(None, capacity, checking, locale));

        let tracked = app.notification_tracker.observed_active.contains(id)
            || app.pending_unmount_after_sync.contains(id);
        match app.mount_feedback.writeback_state(id) {
            WritebackState::Unavailable(_) => {
                details = details.push(
                    text(locale.text(TextKey::TransferStateUnavailable))
                        .size(12)
                        .style(theme::text_danger),
                );
            }
            WritebackState::Active(snapshot) => {
                let sync_tone = if snapshot.errors > 0 || snapshot.out_of_space {
                    ProgressTone::Danger
                } else {
                    ProgressTone::Normal
                };
                details = details.push(
                    column![
                        text(human_transfer_summary(locale, snapshot, false))
                            .size(12)
                            .style(if sync_tone == ProgressTone::Danger {
                                theme::text_danger
                            } else {
                                theme::text_accent
                            }),
                        progress_bar(0.0..=100.0, snapshot.percentage as f32)
                            .girth(Length::Fixed(3.0))
                            .style(move |t| theme::progress_thin(t, sync_tone)),
                    ]
                    .spacing(4),
                );
            }
            WritebackState::AwaitingConfirmation if tracked => {
                details = details.push(
                    text(locale.text(TextKey::WaitingRemoteConfirmation))
                        .size(12)
                        .style(theme::text_secondary),
                );
            }
            WritebackState::Checking if app.mount_feedback.has_transfer_error(id) => {
                details = details.push(
                    text(match locale {
                        Locale::English => "Rechecking remote write-back status…",
                        Locale::Chinese => "写回状态读取异常，正在重试确认…",
                    })
                    .size(12)
                    .style(theme::text_danger),
                );
            }
            WritebackState::Checking if tracked => {
                details = details.push(
                    text(locale.text(TextKey::CheckingCloudState))
                        .size(12)
                        .style(theme::text_secondary),
                );
            }
            WritebackState::AwaitingConfirmation
            | WritebackState::Checking
            | WritebackState::ConfirmedSynced(_) => {}
        }
    } else {
        let subtitle = if busy {
            match locale {
                Locale::English => "Connecting…".into(),
                Locale::Chinese => "正在连接…".into(),
            }
        } else if status == MountStatus::Starting || unavailable || status == MountStatus::Stale {
            connection_status_label(locale, status, None, unavailable)
        } else {
            compact_remote_summary(&server.remote_path, locale)
        };
        details = details.push(text(subtitle).size(12).style(if tone == StatusTone::Error {
            theme::text_danger
        } else {
            theme::text_secondary
        }));
    }

    if let Some(op_error) = error {
        details = details.push(operation_error_banner(id, op_error, locale));
    }

    // Batch / Tags / Reorder modes
    if list_mode == ConnectionListMode::Tags {
        let selection_id = id.clone();
        return container(
            row![
                checkbox(app.selected_connections.contains(id))
                    .on_toggle(move |selected| {
                        Message::BatchSelectionChanged(selection_id.clone(), selected)
                    })
                    .style(theme::checkbox_style),
                tile,
                details,
            ]
            .spacing(12)
            .align_y(Center),
        )
        .padding([12, 16])
        .width(Fill)
        .style(theme::card)
        .into();
    }

    if list_mode == ConnectionListMode::Batch {
        let selection_id = id.clone();
        let startup_id = id.clone();
        let startup_control: Element<'_, Message> = if login_startup_available
            && !app.connection_list_saving
        {
            checkbox(auto_mount_at_login)
                .label(match locale {
                    Locale::English => "At login",
                    Locale::Chinese => "登录自启",
                })
                .on_toggle(move |enabled| Message::BatchStartupChanged(startup_id.clone(), enabled))
                .style(theme::checkbox_style)
                .into()
        } else if login_startup_available {
            checkbox(auto_mount_at_login)
                .label(match locale {
                    Locale::English => "At login",
                    Locale::Chinese => "登录自启",
                })
                .style(theme::checkbox_style)
                .into()
        } else {
            text(match locale {
                Locale::English => "Interactive",
                Locale::Chinese => "交互登录",
            })
            .size(12)
            .style(theme::text_muted)
            .into()
        };

        return container(
            row![
                checkbox(app.selected_connections.contains(id))
                    .on_toggle(move |selected| {
                        Message::BatchSelectionChanged(selection_id.clone(), selected)
                    })
                    .style(theme::checkbox_style),
                tile,
                details,
                startup_control,
            ]
            .spacing(12)
            .align_y(Center),
        )
        .padding([12, 16])
        .width(Fill)
        .style(theme::card)
        .into();
    }

    if list_mode == ConnectionListMode::Reorder {
        let can_up = can_move_connection(&app.servers, id, -1) && !app.connection_list_saving;
        let can_down = can_move_connection(&app.servers, id, 1) && !app.connection_list_saving;
        return container(
            row![
                tile,
                details,
                button(icon(
                    Icon::ChevronUp,
                    15.0,
                    if can_up {
                        IconTone::Secondary
                    } else {
                        IconTone::Disabled
                    },
                ))
                .padding([6, 8])
                .style(theme::button_secondary)
                .on_press_maybe(can_up.then_some(Message::MoveConnection(id.clone(), -1))),
                button(icon(
                    Icon::ChevronDown,
                    15.0,
                    if can_down {
                        IconTone::Secondary
                    } else {
                        IconTone::Disabled
                    },
                ))
                .padding([6, 8])
                .style(theme::button_secondary)
                .on_press_maybe(can_down.then_some(Message::MoveConnection(id.clone(), 1))),
            ]
            .spacing(6)
            .align_y(Center),
        )
        .padding([12, 16])
        .width(Fill)
        .style(theme::card)
        .into();
    }

    // Browse mode right-side actions: STRICTLY <= 1 Primary button
    let confirming_remove = app.pending_delete.as_deref() == Some(id.as_str());
    let menu_expanded = app.ui.expanded_row_menu.as_deref() == Some(id.as_str());

    let right_controls: Element<'_, Message> = if confirming_remove {
        row![
            button(locale.text(TextKey::Cancel))
                .padding([6, 12])
                .style(theme::button_secondary)
                .on_press(Message::CancelRemove),
            button(locale.text(TextKey::ConfirmRemove))
                .padding([6, 12])
                .style(theme::button_destructive_solid)
                .on_press(Message::ConfirmRemove),
        ]
        .spacing(8)
        .align_y(Center)
        .into()
    } else {
        let (op_label, op_msg) = mount_button_action(id, status, waiting, unavailable, locale);
        let mut actions = row![].spacing(6).align_y(Center);

        if mounted {
            actions = actions
                .push(
                    button(
                        row![
                            icon(
                                Icon::FolderOpen,
                                14.0,
                                if busy {
                                    IconTone::Disabled
                                } else {
                                    IconTone::OnAccent
                                },
                            ),
                            text(locale.text(TextKey::Open))
                                .size(13)
                                .font(theme::font_medium()),
                        ]
                        .spacing(6)
                        .align_y(Center),
                    )
                    .padding([6, 13])
                    .style(theme::button_primary)
                    .on_press_maybe((!busy).then_some(Message::Open(id.clone()))),
                )
                .push(tooltip(
                    button(icon(
                        Icon::Eject,
                        15.0,
                        if busy {
                            IconTone::Disabled
                        } else {
                            IconTone::Secondary
                        },
                    ))
                    .padding([7, 8])
                    .style(theme::button_ghost)
                    .on_press_maybe((!busy).then_some(op_msg)),
                    container(text(op_label).size(12))
                        .padding([5, 8])
                        .style(theme::tooltip_card),
                    tooltip::Position::Top,
                ));
        } else if status == MountStatus::Unmounted && !unavailable && !waiting {
            actions = actions.push(
                button(
                    text(if busy {
                        match locale {
                            Locale::English => "Mounting…".to_owned(),
                            Locale::Chinese => "挂载中…".to_owned(),
                        }
                    } else {
                        op_label
                    })
                    .size(13)
                    .font(theme::font_medium()),
                )
                .padding([6, 14])
                .style(theme::button_secondary)
                .on_press_maybe((!busy).then_some(op_msg)),
            );
        } else {
            actions = actions.push(
                button(text(op_label).size(13).font(theme::font_medium()))
                    .padding([6, 12])
                    .style(theme::button_secondary)
                    .on_press_maybe((!busy).then_some(op_msg)),
            );
        }

        actions
            .push(
                button(icon(
                    Icon::MoreHorizontal,
                    16.0,
                    if menu_expanded {
                        IconTone::Accent
                    } else {
                        IconTone::Secondary
                    },
                ))
                .padding([7, 7])
                .style(if menu_expanded {
                    theme::button_secondary
                } else {
                    theme::button_ghost
                })
                .on_press(Message::Ui(UiMessage::ToggleRowMenu(id.clone()))),
            )
            .into()
    };

    container(
        row![tile, details, right_controls]
            .spacing(12)
            .align_y(Center),
    )
    .padding([13, 16])
    .width(Fill)
    .style(theme::card)
    .into()
}

fn cluster_group_card<'a>(
    app: &'a App,
    server: &'a ServerConfig,
    locale: Locale,
) -> Element<'a, Message> {
    let id = &server.id;
    let targets: Vec<_> = app
        .mount_targets
        .iter()
        .filter(|target| target.connection_id() == *id)
        .collect();
    let total = targets.len();
    let mounted = targets
        .iter()
        .filter(|target| {
            app.mount_status(&target.id) == Some(MountStatus::Mounted)
                && !app.mount_status_unavailable(&target.id)
        })
        .count();
    let any_starting = targets
        .iter()
        .any(|target| app.mount_status(&target.id) == Some(MountStatus::Starting));
    let any_error = targets.iter().any(|target| {
        app.mount_status_unavailable(&target.id) || app.operation_errors.contains_key(&target.id)
    });
    let group_tone = if any_error {
        StatusTone::Error
    } else if any_starting {
        StatusTone::Busy
    } else if mounted > 0 {
        StatusTone::Connected
    } else {
        StatusTone::Idle
    };

    let list_mode = app.connection_list_mode;
    let confirming_remove = app.pending_delete.as_deref() == Some(id.as_str());
    let menu_expanded = app.ui.expanded_row_menu.as_deref() == Some(id.as_str());

    let count_badge = match locale {
        Locale::English => format!("{mounted}/{total} mounted"),
        Locale::Chinese => format!("已挂载 {mounted}/{total}"),
    };

    let is_sai = is_sai_storage(server);
    let group_mark: Element<'_, Message> = if is_sai {
        sai_micro_badge()
    } else {
        icon(
            Icon::ServerStack,
            17.0,
            if mounted > 0 {
                IconTone::Accent
            } else {
                IconTone::Secondary
            },
        )
    };

    let mut group_title = row![
        status_dot(group_tone),
        group_mark,
        text(server.display_name())
            .size(14)
            .font(theme::font_semibold()),
        container(text(count_badge).size(11).style(theme::text_secondary))
            .padding([2, 8])
            .style(theme::pill_badge),
    ]
    .spacing(8)
    .align_y(Center);

    if list_mode == ConnectionListMode::Tags {
        for tag in &server.tags {
            group_title =
                group_title.push(
                    container(
                        row![
                            text(tag).size(11).style(theme::text_secondary),
                            button(icon(Icon::Close, 10.0, IconTone::Secondary))
                                .padding([1, 3])
                                .style(theme::button_ghost)
                                .on_press_maybe((!app.connection_list_saving).then_some(
                                    Message::RemoveConnectionTag(id.clone(), tag.clone()),
                                )),
                        ]
                        .spacing(3)
                        .align_y(Center),
                    )
                    .padding([1, 6])
                    .style(theme::pill_badge),
                );
        }
    }

    let group_header: Element<'_, Message> = match list_mode {
        ConnectionListMode::Batch => {
            let selection_id = id.clone();
            let startup_id = id.clone();
            let auto_mount = (app.settings.startup_all || server.auto_mount_at_login)
                && server.connection_method != ConnectionMethod::Interactive;
            let startup_control: Element<'_, Message> = if server.connection_method
                != ConnectionMethod::Interactive
                && !app.connection_list_saving
            {
                checkbox(auto_mount)
                    .label(match locale {
                        Locale::English => "At login",
                        Locale::Chinese => "登录自启",
                    })
                    .on_toggle(move |enabled| {
                        Message::BatchStartupChanged(startup_id.clone(), enabled)
                    })
                    .style(theme::checkbox_style)
                    .into()
            } else {
                Space::new().width(0).into()
            };
            row![
                checkbox(app.selected_connections.contains(id))
                    .on_toggle(move |selected| {
                        Message::BatchSelectionChanged(selection_id.clone(), selected)
                    })
                    .style(theme::checkbox_style),
                group_title,
                Space::new().width(Fill),
                startup_control,
            ]
            .spacing(10)
            .align_y(Center)
            .into()
        }
        ConnectionListMode::Tags => {
            let selection_id = id.clone();
            row![
                checkbox(app.selected_connections.contains(id))
                    .on_toggle(move |selected| {
                        Message::BatchSelectionChanged(selection_id.clone(), selected)
                    })
                    .style(theme::checkbox_style),
                group_title,
            ]
            .spacing(10)
            .align_y(Center)
            .into()
        }
        ConnectionListMode::Reorder => {
            let can_up = can_move_connection(&app.servers, id, -1) && !app.connection_list_saving;
            let can_down = can_move_connection(&app.servers, id, 1) && !app.connection_list_saving;
            row![
                group_title,
                Space::new().width(Fill),
                button(icon(
                    Icon::ChevronUp,
                    15.0,
                    if can_up {
                        IconTone::Secondary
                    } else {
                        IconTone::Disabled
                    },
                ))
                .padding([6, 8])
                .style(theme::button_secondary)
                .on_press_maybe(can_up.then_some(Message::MoveConnection(id.clone(), -1))),
                button(icon(
                    Icon::ChevronDown,
                    15.0,
                    if can_down {
                        IconTone::Secondary
                    } else {
                        IconTone::Disabled
                    },
                ))
                .padding([6, 8])
                .style(theme::button_secondary)
                .on_press_maybe(can_down.then_some(Message::MoveConnection(id.clone(), 1))),
            ]
            .spacing(6)
            .align_y(Center)
            .into()
        }
        ConnectionListMode::Browse => {
            let right: Element<'_, Message> = if confirming_remove {
                row![
                    button(locale.text(TextKey::Cancel))
                        .padding([5, 11])
                        .style(theme::button_secondary)
                        .on_press(Message::CancelRemove),
                    button(locale.text(TextKey::ConfirmRemove))
                        .padding([5, 11])
                        .style(theme::button_destructive_solid)
                        .on_press(Message::ConfirmRemove),
                ]
                .spacing(6)
                .into()
            } else {
                let mut group_actions = row![].spacing(4).align_y(Center);
                let can_mount_any = targets
                    .iter()
                    .any(|target| app.mapping_can_modify(&target.id));
                if can_mount_any {
                    group_actions = group_actions.push(
                        button(text(locale.text(TextKey::MountAll)).size(12))
                            .padding([5, 9])
                            .style(theme::button_ghost)
                            .on_press(Message::MountConnection(id.clone(), MountOperation::Mount)),
                    );
                }
                if mounted > 0 {
                    group_actions = group_actions.push(
                        button(text(locale.text(TextKey::UnmountAll)).size(12))
                            .padding([5, 9])
                            .style(theme::button_ghost)
                            .on_press(Message::MountConnection(
                                id.clone(),
                                MountOperation::Unmount,
                            )),
                    );
                }
                group_actions
                    .push(
                        button(icon(
                            Icon::MoreHorizontal,
                            16.0,
                            if menu_expanded {
                                IconTone::Accent
                            } else {
                                IconTone::Secondary
                            },
                        ))
                        .padding([6, 7])
                        .style(if menu_expanded {
                            theme::button_secondary
                        } else {
                            theme::button_ghost
                        })
                        .on_press(Message::Ui(UiMessage::ToggleRowMenu(id.clone()))),
                    )
                    .into()
            };
            row![group_title, Space::new().width(Fill), right]
                .spacing(10)
                .align_y(Center)
                .into()
        }
    };

    let mut card_col = column![container(group_header).padding([12, 16])].width(Fill);

    if list_mode == ConnectionListMode::Browse {
        for target in targets {
            card_col = card_col
                .push(hairline())
                .push(cluster_directory_row(app, target, locale));
        }
    }

    container(card_col).width(Fill).style(theme::card).into()
}

fn cluster_directory_row<'a>(
    app: &'a App,
    target: &'a ServerConfig,
    locale: Locale,
) -> Element<'a, Message> {
    let id = &target.id;
    let status = app.mount_status(id).unwrap_or(MountStatus::Unmounted);
    let unavailable = app.mount_status_unavailable(id);
    let busy = app.busy.contains(id);
    let waiting = app.pending_unmount_after_sync.contains(id);
    let error = app.operation_errors.get(id);
    let mounted = status == MountStatus::Mounted && !unavailable;
    let tone = status_tone(status, unavailable, error.is_some());

    let (dir_title, full_path_note) = directory_display_parts(&target.remote_path, locale);
    let tile = drive_tile_with_dot(
        false,
        Icon::FolderOpen,
        mounted,
        error.is_some() || unavailable,
        tone,
        app.is_dark_theme(),
    );

    let mut title_row = row![text(dir_title).size(14).font(theme::font_semibold())]
        .spacing(7)
        .align_y(Center);
    if mounted {
        let mountpoint_label = display_mountpoint(target, app.observed_mountpoint(id), locale);
        if !mountpoint_label.is_empty() {
            title_row = title_row.push(mount_pill(mountpoint_label));
        }
    }

    let mut details = column![title_row].spacing(4).width(Fill);

    if mounted {
        let capacity = app.mount_feedback.capacity(id);
        let checking = app.capacity_refreshing
            && capacity.is_none()
            && !app.mount_feedback.capacity_failed(id);
        details = details.push(capacity_strip(full_path_note, capacity, checking, locale));
        let tracked = app.notification_tracker.observed_active.contains(id)
            || app.pending_unmount_after_sync.contains(id);
        match app.mount_feedback.writeback_state(id) {
            WritebackState::Unavailable(_) => {
                details = details.push(
                    text(locale.text(TextKey::TransferStateUnavailable))
                        .size(12)
                        .style(theme::text_danger),
                );
            }
            WritebackState::Active(snapshot) => {
                details = details.push(
                    text(human_transfer_summary(locale, snapshot, false))
                        .size(12)
                        .style(if snapshot.errors > 0 || snapshot.out_of_space {
                            theme::text_danger
                        } else {
                            theme::text_accent
                        }),
                );
            }
            WritebackState::AwaitingConfirmation if tracked => {
                details = details.push(
                    text(locale.text(TextKey::WaitingRemoteConfirmation))
                        .size(12)
                        .style(theme::text_secondary),
                );
            }
            WritebackState::Checking if app.mount_feedback.has_transfer_error(id) => {
                details = details.push(
                    text(match locale {
                        Locale::English => "Rechecking remote write-back status…",
                        Locale::Chinese => "写回状态读取异常，正在重试确认…",
                    })
                    .size(12)
                    .style(theme::text_danger),
                );
            }
            WritebackState::Checking if tracked => {
                details = details.push(
                    text(locale.text(TextKey::CheckingCloudState))
                        .size(12)
                        .style(theme::text_secondary),
                );
            }
            WritebackState::AwaitingConfirmation
            | WritebackState::Checking
            | WritebackState::ConfirmedSynced(_) => {}
        }
    } else {
        let state_label = if busy {
            match locale {
                Locale::English => "Mounting…".into(),
                Locale::Chinese => "挂载中…".into(),
            }
        } else if status != MountStatus::Unmounted || unavailable {
            connection_status_label(locale, status, None, unavailable)
        } else if let Some(full_path) = full_path_note {
            match locale {
                Locale::English => format!("{full_path} · Unmounted"),
                Locale::Chinese => format!("{full_path} · 未挂载"),
            }
        } else {
            display_mountpoint(target, None, locale)
        };
        details = details.push(
            text(state_label)
                .size(12)
                .style(if tone == StatusTone::Error {
                    theme::text_danger
                } else {
                    theme::text_secondary
                }),
        );
    }

    if let Some(op_error) = error {
        details = details.push(operation_error_banner(id, op_error, locale));
    }

    let (op_label, op_msg) = mount_button_action(id, status, waiting, unavailable, locale);
    let mut actions = row![].spacing(6).align_y(Center);

    if mounted {
        actions = actions
            .push(
                button(
                    row![
                        icon(
                            Icon::FolderOpen,
                            14.0,
                            if busy {
                                IconTone::Disabled
                            } else {
                                IconTone::OnAccent
                            },
                        ),
                        text(locale.text(TextKey::Open))
                            .size(12)
                            .font(theme::font_medium()),
                    ]
                    .spacing(5)
                    .align_y(Center),
                )
                .padding([5, 11])
                .style(theme::button_primary)
                .on_press_maybe((!busy).then_some(Message::Open(id.clone()))),
            )
            .push(tooltip(
                button(icon(
                    Icon::Eject,
                    14.0,
                    if busy {
                        IconTone::Disabled
                    } else {
                        IconTone::Secondary
                    },
                ))
                .padding([6, 7])
                .style(theme::button_ghost)
                .on_press_maybe((!busy).then_some(op_msg)),
                container(text(op_label).size(12))
                    .padding([5, 8])
                    .style(theme::tooltip_card),
                tooltip::Position::Top,
            ));
    } else if status == MountStatus::Unmounted && !unavailable && !waiting {
        actions = actions.push(
            button(
                text(if busy {
                    match locale {
                        Locale::English => "Mounting…".to_owned(),
                        Locale::Chinese => "挂载中…".to_owned(),
                    }
                } else {
                    op_label
                })
                .size(12)
                .font(theme::font_medium()),
            )
            .padding([5, 12])
            .style(theme::button_secondary)
            .on_press_maybe((!busy).then_some(op_msg)),
        );
    } else {
        actions = actions.push(
            button(text(op_label).size(12).font(theme::font_medium()))
                .padding([5, 11])
                .style(theme::button_secondary)
                .on_press_maybe((!busy).then_some(op_msg)),
        );
    }

    actions = actions.push(tooltip(
        button(icon(Icon::Document, 14.0, IconTone::Muted))
            .padding([6, 7])
            .style(theme::button_ghost)
            .on_press(Message::OpenOperationLog(id.clone())),
        container(text(locale.text(TextKey::ViewLog)).size(12))
            .padding([5, 8])
            .style(theme::tooltip_card),
        tooltip::Position::Top,
    ));

    container(row![tile, details, actions].spacing(12).align_y(Center))
        .padding([11, 16])
        .width(Fill)
        .into()
}

fn row_overflow_popover<'a>(
    app: &'a App,
    server: &'a ServerConfig,
    locale: Locale,
) -> Element<'a, Message> {
    let id = &server.id;
    let can_modify = app.can_modify(id);
    let has_terminal = app.interactive_terminals.contains_key(id);
    let show_mount_log = server.mounts.is_empty();
    let header_mark: Element<'_, Message> = if is_sai_storage(server) {
        sai_micro_badge()
    } else {
        icon(Icon::ServerStack, 15.0, IconTone::Accent)
    };
    let endpoint = if !server.user.is_empty() && !server.host.is_empty() {
        format!("{}@{}:{}", server.user, server.host, server.port)
    } else if !server.host_alias.is_empty() {
        server.host_alias.clone()
    } else {
        server.host.clone()
    };

    let mut header_text = column![
        text(server.display_name())
            .size(13)
            .font(theme::font_semibold()),
    ]
    .spacing(2)
    .width(Fill);
    if !endpoint.is_empty() {
        header_text = header_text.push(text(endpoint).size(11).style(theme::text_muted));
    }

    let mut menu = column![
        container(row![header_mark, header_text].spacing(8).align_y(Center)).padding([6, 10]),
        hairline(),
        button(
            row![
                icon(
                    Icon::Edit,
                    15.0,
                    if app.connection_list_saving {
                        IconTone::Disabled
                    } else {
                        IconTone::Secondary
                    },
                ),
                text(locale.text(TextKey::Edit)).size(13),
            ]
            .spacing(10)
            .align_y(Center),
        )
        .padding([7, 10])
        .width(Fill)
        .style(theme::button_menu_item)
        .on_press_maybe((!app.connection_list_saving).then_some(Message::Edit(id.clone()))),
    ]
    .spacing(2);

    if has_terminal {
        menu = menu.push(
            button(
                row![
                    icon(Icon::Terminal, 15.0, IconTone::Secondary),
                    text(locale.text(TextKey::OpenInteractiveTerminal)).size(13),
                ]
                .spacing(10)
                .align_y(Center),
            )
            .padding([7, 10])
            .width(Fill)
            .style(theme::button_menu_item)
            .on_press(Message::OpenInteractiveTerminal(id.clone())),
        );
    }

    if show_mount_log {
        menu = menu.push(
            button(
                row![
                    icon(Icon::Document, 15.0, IconTone::Secondary),
                    text(locale.text(TextKey::ViewLog)).size(13),
                ]
                .spacing(10)
                .align_y(Center),
            )
            .padding([7, 10])
            .width(Fill)
            .style(theme::button_menu_item)
            .on_press(Message::OpenOperationLog(id.clone())),
        );
    }

    menu = menu.push(hairline()).push(
        button(
            row![
                icon(
                    Icon::Trash,
                    15.0,
                    if can_modify {
                        IconTone::Danger
                    } else {
                        IconTone::Disabled
                    },
                ),
                text(locale.text(TextKey::Remove)).size(13),
            ]
            .spacing(10)
            .align_y(Center),
        )
        .padding([7, 10])
        .width(Fill)
        .style(theme::button_destructive)
        .on_press_maybe(can_modify.then_some(Message::Remove(id.clone()))),
    );

    iced::widget::opaque(
        container(menu)
            .padding(6)
            .width(Length::Fixed(236.0))
            .style(theme::popover_menu),
    )
}

fn operation_error_banner<'a>(
    id: &str,
    error: &'a ConnectionOperationError,
    locale: Locale,
) -> Element<'a, Message> {
    let id = id.to_owned();
    let operation = error.operation;
    container(
        column![
            row![
                icon(Icon::Alert, 14.0, IconTone::Danger),
                text(mount_error_summary(locale, &error.cause))
                    .size(12)
                    .style(theme::text_danger),
            ]
            .spacing(6)
            .align_y(Center),
            row![
                button(match locale {
                    Locale::English => "Retry",
                    Locale::Chinese => "重试",
                })
                .padding([4, 10])
                .style(theme::button_secondary)
                .on_press(mount_error_message(
                    id.clone(),
                    operation,
                    MountErrorAction::Retry,
                )),
                button(match locale {
                    Locale::English => "View details",
                    Locale::Chinese => "查看详情",
                })
                .padding([4, 10])
                .style(theme::button_ghost)
                .on_press(mount_error_message(
                    id.clone(),
                    operation,
                    MountErrorAction::ViewLog,
                )),
                button(match locale {
                    Locale::English => "Dismiss",
                    Locale::Chinese => "忽略",
                })
                .padding([4, 10])
                .style(theme::button_ghost)
                .on_press(mount_error_message(
                    id,
                    operation,
                    MountErrorAction::Dismiss,
                )),
            ]
            .spacing(6),
        ]
        .spacing(8),
    )
    .padding([9, 12])
    .width(Fill)
    .style(theme::error_callout)
    .into()
}

#[cfg(test)]
mod tests {
    use super::row_overflow_menu_top;

    #[test]
    fn row_overflow_menu_anchors_below_or_flips_above_trigger() {
        assert_eq!(row_overflow_menu_top(None, 680.0, 184.0), 72.0);
        assert_eq!(row_overflow_menu_top(Some(440.0), 680.0, 184.0), 458.0);
        assert_eq!(row_overflow_menu_top(Some(580.0), 680.0, 184.0), 380.0);
        assert_eq!(row_overflow_menu_top(Some(10.0), 680.0, 184.0), 56.0);
    }
}
