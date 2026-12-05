use iced::widget::{Space, column, container, progress_bar, row, text};
use iced::{Center, Element, Fill, Length};
use mountmate_core::ServerConfig;
use mountmate_core::connection::ConnectionSource;
use mountmate_core::transfer::{TransferFile, TransferSnapshot};

use super::i18n::{Locale, TextKey};
use super::mount_feedback::WritebackState;
use super::ui::components::{hairline, sai_micro_badge};
use super::ui::svg_icons::{Icon, IconTone, icon};
use super::ui::theme::{self, ProgressTone};
use super::{Message, format_bytes, transfer_label};

#[derive(Debug, Default, PartialEq)]
pub(crate) struct TransferTotals {
    pub(crate) pending_files: usize,
    pub(crate) uploading: usize,
    pub(crate) queued: usize,
    pub(crate) errors: usize,
    pub(crate) out_of_space: bool,
    pub(crate) total_bytes: u64,
    pub(crate) transferred_bytes: u64,
    pub(crate) unknown_connections: usize,
    pub(crate) percentage: f64,
    pub(crate) progress_available: bool,
}

pub(crate) fn totals<'a>(
    snapshots: impl IntoIterator<Item = Option<&'a TransferSnapshot>>,
) -> TransferTotals {
    let mut totals = TransferTotals::default();
    let mut has_unknown_work = false;
    for snapshot in snapshots {
        let Some(snapshot) = snapshot else {
            totals.unknown_connections += 1;
            has_unknown_work = true;
            continue;
        };
        totals.pending_files += snapshot.queued.max(snapshot.uploading);
        totals.uploading += snapshot.uploading;
        totals.queued += snapshot.queued.saturating_sub(snapshot.uploading);
        totals.errors += snapshot.errors;
        totals.out_of_space |= snapshot.out_of_space;
        totals.total_bytes = totals.total_bytes.saturating_add(snapshot.queued_bytes);
        totals.transferred_bytes = totals
            .transferred_bytes
            .saturating_add(snapshot.transferred_bytes.min(snapshot.queued_bytes));
        if (snapshot.queued > 0 || snapshot.uploading > 0)
            && (snapshot.files.is_empty() || snapshot.queued_bytes == 0)
        {
            has_unknown_work = true;
        }
    }
    totals.progress_available = !totals.out_of_space
        && totals.unknown_connections == 0
        && !has_unknown_work
        && (totals.pending_files == 0 || totals.total_bytes > 0);
    totals.percentage = if totals.pending_files == 0
        && totals.errors == 0
        && totals.unknown_connections == 0
        && !totals.out_of_space
    {
        100.0
    } else if totals.progress_available && totals.total_bytes > 0 {
        (totals.transferred_bytes as f64 * 100.0 / totals.total_bytes as f64).clamp(0.0, 100.0)
    } else {
        0.0
    };
    totals
}

pub(crate) fn connection_view<'a>(
    server: &'a ServerConfig,
    state: WritebackState<'a>,
    locale: Locale,
) -> Element<'a, Message> {
    let leading_mark: Element<'a, Message> =
        if server.source == ConnectionSource::SaiCluster.as_str() {
            sai_micro_badge()
        } else {
            icon(Icon::ServerStack, 16.0, IconTone::Accent)
        };
    let mut content = column![
        row![
            leading_mark,
            text(server.display_name())
                .size(15)
                .font(theme::font_semibold()),
        ]
        .spacing(8)
        .align_y(Center),
    ]
    .spacing(8);
    match state {
        WritebackState::Unavailable(error) => {
            content = content
                .push(
                    text(locale.text(TextKey::TransferStateUnavailable))
                        .size(13)
                        .style(theme::text_danger),
                )
                .push(text(error).size(12).style(theme::text_secondary));
        }
        WritebackState::Active(snapshot) => {
            let tone = if snapshot.errors > 0 || snapshot.out_of_space {
                ProgressTone::Danger
            } else {
                ProgressTone::Normal
            };
            content = content.push(
                text(transfer_label(locale, snapshot, false))
                    .size(13)
                    .style(if tone == ProgressTone::Danger {
                        theme::text_danger
                    } else {
                        theme::text_secondary
                    }),
            );
            if snapshot.files.is_empty() && snapshot.queued_bytes > 0 {
                content = content.push(
                    progress_bar(0.0..=100.0, snapshot.percentage as f32)
                        .girth(Length::Fixed(3.0))
                        .style(move |t| theme::progress_thin(t, tone)),
                );
            }
            if snapshot.out_of_space {
                content = content.push(
                    text(match locale {
                        Locale::English => {
                            "Local cache is full. Free disk space to continue writing back."
                        }
                        Locale::Chinese => "本地缓存空间不足，请清理磁盘空间后继续写回远端。",
                    })
                    .size(12)
                    .style(theme::text_danger),
                );
            }
            if snapshot.files.is_empty() {
                content = content.push(
                    text(match locale {
                        Locale::English => "Writing file changes back to remote in the background…",
                        Locale::Chinese => "正在后台将文件更改写回远端…",
                    })
                    .size(12)
                    .style(theme::text_secondary),
                );
            }
            for file in &snapshot.files {
                content = content.push(hairline()).push(file_view(file, locale));
            }
        }
        WritebackState::ConfirmedSynced(snapshot) => {
            content = content.push(
                text(transfer_label(locale, snapshot, true))
                    .size(13)
                    .style(theme::text_secondary),
            );
        }
        WritebackState::AwaitingConfirmation => {
            content = content.push(
                text(locale.text(TextKey::WaitingRemoteConfirmation))
                    .size(13)
                    .style(theme::text_secondary),
            );
        }
        WritebackState::Checking => {
            content = content.push(
                text(locale.text(TextKey::CheckingTransferState))
                    .size(13)
                    .style(theme::text_secondary),
            );
        }
    }
    container(content)
        .padding([13, 16])
        .width(Fill)
        .style(theme::card)
        .into()
}

fn file_view(file: &TransferFile, locale: Locale) -> Element<'_, Message> {
    let state = if file.uploading {
        match locale {
            Locale::English => "Writing back",
            Locale::Chinese => "写回中",
        }
    } else if file.tries > 0 {
        match locale {
            Locale::English => "Retrying soon",
            Locale::Chinese => "等待重试",
        }
    } else {
        match locale {
            Locale::English => "Queued",
            Locale::Chinese => "排队中",
        }
    };
    let amount = if file.size == 0 {
        match locale {
            Locale::English => format!("{} uploaded", format_bytes(file.bytes)),
            Locale::Chinese => format!("已写回 {}", format_bytes(file.bytes)),
        }
    } else {
        format!("{} / {}", format_bytes(file.bytes), format_bytes(file.size))
    };
    let activity = if file.uploading {
        let eta = file
            .eta
            .map(|eta| format_eta(locale, eta))
            .unwrap_or_else(|| format_eta(locale, f64::NAN));
        format!("{}/s · {eta}", format_bytes(file.speed.max(0.0) as u64))
    } else {
        match locale {
            Locale::English => "Waiting for upload slot…".into(),
            Locale::Chinese => "等待上传槽位…".into(),
        }
    };
    let retries = if file.tries > 0 {
        match locale {
            Locale::English => format!(" · retry {}", file.tries),
            Locale::Chinese => format!(" · 已重试 {} 次", file.tries),
        }
    } else {
        String::new()
    };
    let mut details = column![
        row![
            icon(Icon::Document, 14.0, IconTone::Muted),
            text(&file.name)
                .size(13)
                .font(theme::font_medium())
                .width(Fill),
            text(format!("{state}{retries}"))
                .size(12)
                .style(if file.tries > 0 {
                    theme::text_warning
                } else {
                    theme::text_secondary
                }),
        ]
        .spacing(8)
        .align_y(Center),
    ]
    .spacing(5);
    if file.size > 0 {
        details = details.push(
            progress_bar(0.0..=100.0, file.percentage as f32)
                .girth(Length::Fixed(3.0))
                .style(|t| theme::progress_thin(t, ProgressTone::Normal)),
        );
    }
    details = details.push(row![
        text(amount).size(12).style(theme::text_secondary),
        Space::new().width(Fill),
        text(activity).size(12).style(theme::text_secondary),
    ]);
    container(details).padding([6, 0]).into()
}

fn format_eta(locale: Locale, seconds: f64) -> String {
    if !seconds.is_finite() || seconds < 0.0 {
        return match locale {
            Locale::English => "ETA unknown".into(),
            Locale::Chinese => "剩余时间未知".into(),
        };
    }
    let seconds = seconds.round() as u64;
    let hours = seconds / 3600;
    let minutes = seconds % 3600 / 60;
    let seconds = seconds % 60;
    if hours > 0 {
        match locale {
            Locale::English => format!("ETA {hours}h {minutes}m"),
            Locale::Chinese => format!("预计剩余 {hours} 小时 {minutes} 分钟"),
        }
    } else if minutes > 0 {
        match locale {
            Locale::English => format!("ETA {minutes}m {seconds}s"),
            Locale::Chinese => format!("预计剩余 {minutes} 分 {seconds} 秒"),
        }
    } else {
        match locale {
            Locale::English => format!("ETA {seconds}s"),
            Locale::Chinese => format!("预计剩余 {seconds} 秒"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn snapshot(size: u64, uploaded: u64) -> TransferSnapshot {
        TransferSnapshot {
            files: vec![TransferFile {
                id: Default::default(),
                name: "file.bin".into(),
                size,
                bytes: uploaded,
                percentage: uploaded as f64 * 100.0 / size as f64,
                speed: 10.0,
                eta: Some(6.0),
                uploading: true,
                tries: 0,
            }],
            queued: 1,
            uploading: 1,
            queued_bytes: size,
            transferred_bytes: uploaded,
            percentage: uploaded as f64 * 100.0 / size as f64,
            errors: 0,
            out_of_space: false,
            synced: false,
        }
    }

    #[test]
    fn totals_use_real_uploaded_bytes() {
        let first = snapshot(100, 25);
        let second = snapshot(300, 75);
        let totals = totals([Some(&first), Some(&second)]);

        assert_eq!(totals.pending_files, 2);
        assert_eq!(totals.uploading, 2);
        assert_eq!(totals.total_bytes, 400);
        assert_eq!(totals.transferred_bytes, 100);
        assert_eq!(totals.percentage, 25.0);
        assert!(totals.progress_available);
    }

    #[test]
    fn unknown_connection_prevents_false_overall_progress() {
        let known = snapshot(100, 100);
        let totals = totals([Some(&known), None]);

        assert_eq!(totals.unknown_connections, 1);
        assert_eq!(totals.percentage, 0.0);
        assert!(!totals.progress_available);
    }

    #[test]
    fn unknown_file_size_prevents_false_overall_progress() {
        let mut unknown = snapshot(1, 0);
        unknown.files[0].size = 0;
        unknown.queued_bytes = 0;
        let totals = totals([Some(&unknown)]);

        assert_eq!(totals.percentage, 0.0);
        assert!(!totals.progress_available);
    }

    #[test]
    fn empty_confirmed_snapshots_are_fully_synced() {
        let synced = TransferSnapshot {
            files: Vec::new(),
            queued: 0,
            uploading: 0,
            queued_bytes: 0,
            transferred_bytes: 0,
            percentage: 100.0,
            errors: 0,
            out_of_space: false,
            synced: true,
        };
        let totals = totals([Some(&synced)]);

        assert_eq!(totals.percentage, 100.0);
        assert!(totals.progress_available);
    }

    #[test]
    fn exhausted_cache_is_preserved_in_aggregate_state() {
        let exhausted = TransferSnapshot {
            files: Vec::new(),
            queued: 0,
            uploading: 0,
            queued_bytes: 0,
            transferred_bytes: 0,
            percentage: 0.0,
            errors: 0,
            out_of_space: true,
            synced: false,
        };
        let totals = totals([Some(&exhausted)]);

        assert!(totals.out_of_space);
        assert_eq!(totals.percentage, 0.0);
        assert!(!totals.progress_available);
    }

    #[test]
    fn eta_format_is_compact_and_stable() {
        assert_eq!(format_eta(Locale::English, 42.0), "ETA 42s");
        assert_eq!(format_eta(Locale::English, 125.0), "ETA 2m 5s");
        assert_eq!(format_eta(Locale::English, 3_661.0), "ETA 1h 1m");
        assert_eq!(format_eta(Locale::English, f64::NAN), "ETA unknown");
        assert_eq!(format_eta(Locale::Chinese, 42.0), "预计剩余 42 秒");
    }
}
