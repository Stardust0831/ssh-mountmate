//! Human-readable Transfer Center and 320px floating transfer popup.
//!
//! Translates internal transfer engine details into plain language so users
//! see filenames, sizes, throughput, ETA, and clear recovery actions.

use std::path::Path;

use iced::widget::{
    Space, button, column, container, mouse_area, progress_bar, row, scrollable, text, tooltip,
};
use iced::{Center, Element, Fill, Length, mouse, window};
use mountmate_core::process::MountStatus;
use mountmate_core::transfer::TransferSnapshot;

use super::UiMessage;
use super::components::{hairline, top_bar};
use super::svg_icons::{Icon, IconTone, icon};
use super::theme::{self, ProgressTone};
use crate::i18n::{Locale, TextKey};
use crate::mount_feedback::WritebackState;
use crate::transfer_center::{
    TransferTotals, connection_view as transfer_connection_view, totals as transfer_totals,
};
use crate::{App, Message, format_bytes, popup_transfer_summary};

#[derive(Debug, Default)]
pub(crate) struct MountTransferOverview {
    pub(crate) mounted_count: usize,
    pub(crate) totals: TransferTotals,
    pub(crate) active_count: usize,
    pub(crate) unavailable_count: usize,
    pub(crate) transient_error_count: usize,
    pub(crate) awaiting_confirmation_count: usize,
    pub(crate) checking_count: usize,
    pub(crate) confirmed_synced_count: usize,
    pub(crate) tracked_unconfirmed_count: usize,
    pub(crate) speed_bytes_per_sec: u64,
}

impl MountTransferOverview {
    pub(crate) fn all_confirmed_synced(&self) -> bool {
        self.mounted_count > 0
            && self.unavailable_count == 0
            && self.confirmed_synced_count == self.mounted_count
    }

    pub(crate) fn should_show_capsule(&self) -> bool {
        self.active_count > 0
            || self.unavailable_count > 0
            || self.transient_error_count > 0
            || self.tracked_unconfirmed_count > 0
    }

    pub(crate) fn badge_count(&self) -> usize {
        self.active_count
            + self.unavailable_count
            + self.transient_error_count
            + self.tracked_unconfirmed_count
    }
}

fn is_transfer_overview_target(app: &App, id: &str) -> bool {
    app.mount_status(id) == Some(MountStatus::Mounted) || app.mount_status_unavailable(id)
}

fn effective_writeback_state<'a>(app: &'a App, id: &str) -> WritebackState<'a> {
    if let Some(Err(error)) = app.mount_observations.get(id) {
        WritebackState::Unavailable(error)
    } else {
        app.mount_feedback.writeback_state(id)
    }
}

/// Single source of truth for write-back status across main cards, bottom
/// capsule, Transfer Center, and floating popup. Aligned with backend
/// two-consecutive-idle-poll unmount confirmation (`MountFeedbacks::synced`)
/// and quit guard (`App::pending_transfer_counts`).
pub(crate) fn mount_transfer_overview(app: &App) -> MountTransferOverview {
    let tracked_mounts: Vec<_> = app
        .mount_targets
        .iter()
        .filter(|server| is_transfer_overview_target(app, &server.id))
        .collect();
    let mut overview = MountTransferOverview {
        mounted_count: tracked_mounts.len(),
        totals: transfer_totals(tracked_mounts.iter().map(|server| {
            app.mount_feedback
                .snapshot(&server.id)
                .filter(|_| !app.mount_status_unavailable(&server.id))
        })),
        ..MountTransferOverview::default()
    };

    for server in tracked_mounts {
        let id = &server.id;
        let tracked = app.notification_tracker.observed_active.contains(id)
            || app.pending_unmount_after_sync.contains(id);
        match effective_writeback_state(app, id) {
            WritebackState::Unavailable(_) => overview.unavailable_count += 1,
            WritebackState::Active(snapshot) => {
                overview.active_count += 1;
                overview.speed_bytes_per_sec = overview.speed_bytes_per_sec.saturating_add(
                    snapshot
                        .files
                        .iter()
                        .filter(|file| file.uploading)
                        .map(|file| file.speed.max(0.0) as u64)
                        .sum::<u64>(),
                );
            }
            WritebackState::AwaitingConfirmation => {
                overview.awaiting_confirmation_count += 1;
                if tracked {
                    overview.tracked_unconfirmed_count += 1;
                }
            }
            WritebackState::ConfirmedSynced(_) => overview.confirmed_synced_count += 1,
            WritebackState::Checking => {
                if app.mount_feedback.has_transfer_error(id) {
                    overview.transient_error_count += 1;
                } else {
                    overview.checking_count += 1;
                    if tracked {
                        overview.tracked_unconfirmed_count += 1;
                    }
                }
            }
        }
    }

    overview
}

/// Plain-language per-mount remote write-back summary.
/// Never claims remote write-back is safely confirmed unless `confirmed_synced`
/// (two consecutive successful idle polls) is true.
pub(crate) fn human_transfer_summary(
    locale: Locale,
    snapshot: &TransferSnapshot,
    confirmed_synced: bool,
) -> String {
    if snapshot.out_of_space {
        match locale {
            Locale::English => "Local cache space is full".into(),
            Locale::Chinese => "本地缓存空间不足".into(),
        }
    } else if snapshot.errors > 0 {
        match locale {
            Locale::English => format!("{} write-back issue(s)", snapshot.errors),
            Locale::Chinese => format!("{} 个文件写回失败", snapshot.errors),
        }
    } else if snapshot.uploading > 0 {
        if snapshot.files.is_empty() {
            match locale {
                Locale::English => format!("Writing back {} file(s)…", snapshot.uploading),
                Locale::Chinese => format!("正在写回 {} 个文件…", snapshot.uploading),
            }
        } else {
            match locale {
                Locale::English => format!(
                    "Writing back {} file(s) · {:.0}%",
                    snapshot.uploading, snapshot.percentage
                ),
                Locale::Chinese => format!(
                    "正在写回 {} 个文件 · {:.0}%",
                    snapshot.uploading, snapshot.percentage
                ),
            }
        }
    } else if snapshot.queued > 0 {
        match locale {
            Locale::English => format!(
                "{} file(s) queued for write-back · {}",
                snapshot.queued,
                format_bytes(snapshot.queued_bytes)
            ),
            Locale::Chinese => format!(
                "{} 个文件等待写回 · {}",
                snapshot.queued,
                format_bytes(snapshot.queued_bytes)
            ),
        }
    } else if confirmed_synced {
        locale.text(TextKey::CloudSynced).into()
    } else if snapshot.synced {
        locale.text(TextKey::WaitingRemoteConfirmation).into()
    } else {
        locale.text(TextKey::CheckingCloudState).into()
    }
}

pub(crate) fn center_overview_summary(overview: &MountTransferOverview, locale: Locale) -> String {
    let totals = &overview.totals;
    let unavailable = overview.unavailable_count;
    if overview.mounted_count == 0 {
        locale.text(TextKey::NoMountedConnections).to_owned()
    } else if totals.out_of_space {
        match locale {
            Locale::English => {
                "Local cache is full. Free disk space to resume remote write-back.".into()
            }
            Locale::Chinese => "本地缓存空间不足，请清理磁盘空间后继续写回远端。".into(),
        }
    } else if totals.errors > 0 {
        match locale {
            Locale::English => format!(
                "{} file(s) need attention across {} mounted target(s)",
                totals.errors, overview.mounted_count
            ),
            Locale::Chinese => format!(
                "{} 个文件写回异常，涉及 {} 个已挂载目录",
                totals.errors, overview.mounted_count
            ),
        }
    } else if unavailable > 0 && totals.pending_files > 0 {
        match locale {
            Locale::English => format!(
                "Writing back {} file(s) · status unavailable for {} target(s)",
                totals.pending_files, unavailable
            ),
            Locale::Chinese => format!(
                "正在写回 {} 个文件 · {} 个挂载目录暂无法读取状态",
                totals.pending_files, unavailable
            ),
        }
    } else if unavailable > 0 {
        match locale {
            Locale::English => format!("Write-back status unavailable for {unavailable} target(s)"),
            Locale::Chinese => format!("{unavailable} 个挂载目录暂无法读取写回状态"),
        }
    } else if totals.pending_files > 0 && totals.progress_available {
        match locale {
            Locale::English => format!(
                "Writing back {} file(s) · {} of {}",
                totals.pending_files,
                format_bytes(totals.transferred_bytes),
                format_bytes(totals.total_bytes)
            ),
            Locale::Chinese => format!(
                "正在写回 {} 个文件 · 已传 {} / {}",
                totals.pending_files,
                format_bytes(totals.transferred_bytes),
                format_bytes(totals.total_bytes)
            ),
        }
    } else if totals.pending_files > 0 {
        match locale {
            Locale::English => format!(
                "Writing back {} file(s) in the background…",
                totals.pending_files
            ),
            Locale::Chinese => format!("正在后台写回 {} 个文件…", totals.pending_files),
        }
    } else if overview.transient_error_count > 0 {
        match locale {
            Locale::English => format!(
                "Rechecking write-back status for {} mounted target(s)…",
                overview.transient_error_count
            ),
            Locale::Chinese => format!(
                "正在重试读取 {} 个挂载目录的写回状态…",
                overview.transient_error_count
            ),
        }
    } else if overview.checking_count > 0 {
        match locale {
            Locale::English => format!("Checking {} mounted target(s)…", overview.checking_count),
            Locale::Chinese => format!("正在检查 {} 个已挂载目录…", overview.checking_count),
        }
    } else if overview.awaiting_confirmation_count > 0 {
        match locale {
            Locale::English => format!(
                "Waiting for remote confirmation on {} target(s)…",
                overview.awaiting_confirmation_count
            ),
            Locale::Chinese => format!(
                "等待 {} 个已挂载目录完成远端写回确认…",
                overview.awaiting_confirmation_count
            ),
        }
    } else if overview.all_confirmed_synced() {
        locale.text(TextKey::AllCloudSynced).to_owned()
    } else {
        locale.text(TextKey::TransferStateUnavailable).to_owned()
    }
}

pub(crate) fn center_view(app: &App) -> Element<'_, Message> {
    let locale = app.locale();
    let mounted: Vec<_> = app
        .mount_targets
        .iter()
        .filter(|server| is_transfer_overview_target(app, &server.id))
        .collect();
    let has_mounted = !mounted.is_empty();
    let overview = mount_transfer_overview(app);
    let totals = &overview.totals;
    let summary = center_overview_summary(&overview, locale);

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
            .on_press(Message::CloseTransfers),
            text(locale.text(TextKey::TransferCenter))
                .size(16)
                .font(theme::font_semibold()),
        ]
        .spacing(8)
        .align_y(Center),
        tooltip(
            button(icon(Icon::Refresh, 15.0, IconTone::Secondary))
                .padding([7, 8])
                .style(theme::button_ghost)
                .on_press(Message::TransferTick),
            container(text(locale.text(TextKey::RefreshNow)).size(12))
                .padding([6, 8])
                .style(theme::tooltip_card),
            tooltip::Position::Bottom,
        ),
    );

    let overall_tone = if totals.errors > 0 || totals.out_of_space || overview.unavailable_count > 0
    {
        ProgressTone::Danger
    } else if overview.transient_error_count > 0 {
        ProgressTone::Warning
    } else {
        ProgressTone::Normal
    };
    let (overview_icon, overview_icon_tone) =
        if totals.errors > 0 || totals.out_of_space || overview.unavailable_count > 0 {
            (Icon::Alert, IconTone::Danger)
        } else if overview.transient_error_count > 0 {
            (Icon::Alert, IconTone::Warning)
        } else if totals.pending_files > 0 {
            (Icon::DirectTransfer, IconTone::Accent)
        } else if overview.all_confirmed_synced() {
            (Icon::Check, IconTone::Success)
        } else {
            (Icon::DirectTransfer, IconTone::Secondary)
        };
    let mut overview_col = column![
        row![
            icon(overview_icon, 18.0, overview_icon_tone),
            text(summary).size(15).font(theme::font_semibold()),
        ]
        .spacing(8)
        .align_y(Center),
    ]
    .spacing(8);

    if totals.pending_files > 0 || totals.errors > 0 || totals.out_of_space {
        let bar_percent = if totals.progress_available {
            totals.percentage as f32
        } else {
            0.0
        };
        overview_col = overview_col
            .push(
                progress_bar(0.0..=100.0, bar_percent)
                    .girth(Length::Fixed(3.0))
                    .style(move |t| theme::progress_thin(t, overall_tone)),
            )
            .push(
                text(match locale {
                    Locale::English => format!(
                        "{} writing back · {} queued · {} failed",
                        totals.uploading, totals.queued, totals.errors
                    ),
                    Locale::Chinese => format!(
                        "写回中 {} · 排队 {} · 异常 {}（全部写回完成后可安全卸载）",
                        totals.uploading, totals.queued, totals.errors
                    ),
                })
                .size(12)
                .style(theme::text_secondary),
            );
    }

    let overview_card = container(overview_col)
        .padding([14, 16])
        .width(Fill)
        .style(theme::card);

    let mut connections = column![].spacing(10).width(Fill);
    for server in mounted {
        connections = connections.push(transfer_connection_view(
            server,
            effective_writeback_state(app, &server.id),
            locale,
        ));
    }
    if !has_mounted {
        connections = connections.push(
            container(
                column![
                    icon(Icon::DirectTransfer, 28.0, IconTone::Muted),
                    text(locale.text(TextKey::MountConnectionForTransfers))
                        .size(14)
                        .style(theme::text_secondary),
                ]
                .spacing(10)
                .align_x(Center),
            )
            .padding(44)
            .width(Fill)
            .center_x(Fill),
        );
    }

    container(
        column![
            header,
            container(
                column![overview_card, scrollable(connections).height(Fill)]
                    .spacing(14)
                    .width(Fill)
                    .height(Fill),
            )
            .padding([16, 20])
            .width(Fill)
            .height(Fill),
        ]
        .width(Fill)
        .height(Fill),
    )
    .width(Fill)
    .height(Fill)
    .style(theme::canvas)
    .into()
}

pub(crate) fn popup_view(app: &App, window: window::Id) -> Element<'_, Message> {
    let locale = app.locale();
    if app.transfer_popup != Some(window) {
        return container(
            row![
                mouse_area(
                    container(
                        row![
                            icon(Icon::Check, 16.0, IconTone::Success),
                            text(locale.text(TextKey::TransferCompleted))
                                .size(13)
                                .font(theme::font_medium()),
                        ]
                        .spacing(8)
                        .align_y(Center),
                    )
                    .width(Fill),
                )
                .on_press(Message::Ui(UiMessage::DragTransferPopup(window)))
                .interaction(mouse::Interaction::Grab),
                button(icon(Icon::Close, 13.0, IconTone::Secondary))
                    .padding([4, 6])
                    .style(theme::button_ghost)
                    .on_press(Message::CloseRequested(window)),
            ]
            .spacing(8)
            .align_y(Center),
        )
        .padding([12, 14])
        .width(Fill)
        .height(Fill)
        .style(theme::popup_window_frame)
        .into();
    }

    let active: Vec<_> = app
        .mount_targets
        .iter()
        .filter(|server| {
            let state = effective_writeback_state(app, &server.id);
            app.mount_status(&server.id) == Some(MountStatus::Mounted)
                && matches!(state, WritebackState::Active(_))
        })
        .collect();
    let tracked: Vec<_> = app
        .mount_targets
        .iter()
        .filter(|server| {
            let id = &server.id;
            let state = effective_writeback_state(app, id);
            let tracked_state = matches!(
                state,
                WritebackState::Active(_) | WritebackState::Unavailable(_)
            );
            is_transfer_overview_target(app, id)
                && !matches!(state, WritebackState::ConfirmedSynced(_))
                && (tracked_state
                    || app.mount_feedback.has_transfer_error(id)
                    || app.notification_tracker.observed_active.contains(id)
                    || app.pending_unmount_after_sync.contains(id))
        })
        .collect();
    let has_read_error = tracked.iter().any(|server| {
        let state = effective_writeback_state(app, &server.id);
        matches!(state, WritebackState::Unavailable(_))
            || app.mount_feedback.has_transfer_error(&server.id)
    });
    let totals = transfer_totals(
        active
            .iter()
            .map(|server| app.mount_feedback.snapshot(&server.id)),
    );
    let has_byte_progress = !active.is_empty()
        && !totals.out_of_space
        && totals.errors == 0
        && totals.progress_available
        && totals.total_bytes > 0;
    let summary = if totals.out_of_space {
        match locale {
            Locale::English => "Local cache space is full".into(),
            Locale::Chinese => "本地缓存空间不足".into(),
        }
    } else if active.is_empty() && has_read_error {
        locale.text(TextKey::TransferStateUnavailable).into()
    } else if has_byte_progress {
        match locale {
            Locale::English => format!("Writing back {} file(s)", totals.pending_files),
            Locale::Chinese => format!("正在写回 {} 个文件", totals.pending_files),
        }
    } else {
        popup_transfer_summary(locale, &totals, active.len())
    };
    let bar_percent = if !active.is_empty() && totals.progress_available {
        totals.percentage as f32
    } else {
        0.0
    };

    let current_file = active
        .iter()
        .find_map(|server| {
            app.mount_feedback
                .snapshot(&server.id)
                .and_then(|snapshot| {
                    snapshot
                        .files
                        .iter()
                        .find(|file| file.uploading)
                        .map(|file| {
                            let filename = Path::new(&file.name)
                                .file_name()
                                .unwrap_or_default()
                                .to_string_lossy();
                            format!(
                                "{} · {}/s",
                                compact_filename(&filename, 26),
                                format_bytes(file.speed.max(0.0) as u64)
                            )
                        })
                })
        })
        .unwrap_or_else(|| {
            if active.is_empty() && has_read_error {
                match locale {
                    Locale::English => "Rechecking remote write-back status…".into(),
                    Locale::Chinese => "写回状态读取异常，正在重试确认…".into(),
                }
            } else if active.iter().any(|server| {
                app.mount_feedback
                    .snapshot(&server.id)
                    .is_some_and(|snapshot| snapshot.queued > 0 && snapshot.uploading == 0)
            }) {
                match locale {
                    Locale::English => "Waiting to write back…".into(),
                    Locale::Chinese => "排队等待写回…".into(),
                }
            } else {
                locale.text(TextKey::WaitingRemoteConfirmation).into()
            }
        });

    let tone = if totals.errors > 0 || totals.out_of_space || (active.is_empty() && has_read_error)
    {
        ProgressTone::Danger
    } else {
        ProgressTone::Normal
    };

    let drag_title = mouse_area(
        container(
            row![
                icon(
                    Icon::DirectTransfer,
                    15.0,
                    if tone == ProgressTone::Danger {
                        IconTone::Danger
                    } else {
                        IconTone::Accent
                    },
                ),
                text(summary).size(13).font(theme::font_semibold()),
            ]
            .spacing(8)
            .align_y(Center),
        )
        .width(Fill),
    )
    .on_press(Message::Ui(UiMessage::DragTransferPopup(window)))
    .interaction(mouse::Interaction::Grab);

    let header = row![
        drag_title,
        button(
            row![
                text(if app.transfer_popup_expanded {
                    locale.text(TextKey::HideDetails)
                } else {
                    locale.text(TextKey::ShowDetails)
                })
                .size(12),
                icon(
                    if app.transfer_popup_expanded {
                        Icon::ChevronUp
                    } else {
                        Icon::ChevronDown
                    },
                    13.0,
                    IconTone::Secondary,
                ),
            ]
            .spacing(4)
            .align_y(Center),
        )
        .padding([4, 8])
        .style(theme::button_ghost)
        .on_press(Message::TogglePopupDetails),
        button(icon(Icon::Close, 13.0, IconTone::Secondary))
            .padding([4, 6])
            .style(theme::button_ghost)
            .on_press(Message::CloseRequested(window)),
    ]
    .spacing(4)
    .align_y(Center);

    let mut content = column![header].spacing(6);
    if has_byte_progress {
        let byte_summary = format!(
            "{} / {}",
            format_bytes(totals.transferred_bytes),
            format_bytes(totals.total_bytes)
        );
        let percent_label = format!("{}%", totals.percentage.round() as u8);
        content = content.push(
            row![
                text(byte_summary).size(12).style(theme::text_secondary),
                Space::new().width(Fill),
                text(percent_label).size(12).style(theme::text_muted),
            ]
            .align_y(Center),
        );
    }
    content = content
        .push(
            progress_bar(0.0..=100.0, bar_percent)
                .girth(Length::Fixed(4.0))
                .style(move |t| theme::progress_thin(t, tone)),
        )
        .push(text(current_file).size(12).style(theme::text_muted));

    if app.transfer_popup_expanded {
        let mut details = column![].spacing(8);
        for server in tracked {
            details = details.push(transfer_connection_view(
                server,
                effective_writeback_state(app, &server.id),
                locale,
            ));
        }
        content = content
            .push(hairline())
            .push(scrollable(details).height(Fill));
    }

    container(content)
        .padding([12, 14])
        .width(Fill)
        .height(Fill)
        .style(theme::popup_window_frame)
        .into()
}

fn compact_filename(name: &str, max_chars: usize) -> String {
    let chars: Vec<char> = name.chars().collect();
    if chars.len() <= max_chars || max_chars < 10 {
        return name.to_owned();
    }
    let tail = (max_chars / 3).max(6);
    let head = max_chars.saturating_sub(tail + 1);
    let prefix: String = chars[..head].iter().collect();
    let suffix: String = chars[chars.len() - tail..].iter().collect();
    format!("{prefix}…{suffix}")
}

#[cfg(test)]
mod tests {
    use super::compact_filename;

    #[test]
    fn compact_filename_keeps_short_names_and_ellipsizes_long_ones() {
        assert_eq!(
            compact_filename("spectrum-series.bin", 26),
            "spectrum-series.bin"
        );
        let long = "generated-ec4d041e-8d7f-404c-a87a-b1ea81b90c58.png";
        let compact = compact_filename(long, 26);
        assert_eq!(compact.chars().count(), 26);
        assert!(compact.starts_with("generated-ec4d0"));
        assert!(compact.ends_with("0c58.png"));
    }
}
