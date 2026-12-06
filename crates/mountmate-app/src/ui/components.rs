//! Shared Apple-grade layout and feedback primitives aligned with the real
//! MountMate backend (`CapacityInfo` soft/hard quotas, `TransferTotals`, and
//! official SAI brand assets).

use iced::widget::{
    Space, button, column, container, progress_bar, row, rule, stack, text, tooltip,
};
use iced::{Border, Center, Color, Element, Fill, Length, Padding, Theme};
use mountmate_core::capacity::{CapacityInfo, CapacitySource, InodeInfo};
use mountmate_core::connection::ConnectionSource;

use super::svg_icons::{Icon, IconTone, icon, sai_mark, sai_mountmate_logo};
use super::theme::{self, ProgressTone, tokens};
use super::transfers::MountTransferOverview;
use super::{FeedbackToast, UiMessage};
use crate::i18n::{Locale, TextKey};
use crate::{
    Message, capacity_soft_limit_help, format_bytes, inode_soft_limit_help, quota_usage_percent,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum StatusTone {
    Connected,
    Busy,
    Idle,
    Error,
}

pub(crate) fn status_dot<'a, M: 'a>(tone: StatusTone) -> Element<'a, M> {
    container(Space::new().width(8).height(8))
        .style(move |theme: &Theme| {
            let t = tokens(theme);
            let color = match tone {
                StatusTone::Connected => t.success,
                StatusTone::Busy => t.warning,
                StatusTone::Idle => t.ink_muted,
                StatusTone::Error => t.danger,
            };
            container::Style::default()
                .background(color)
                .border(Border {
                    color: Color::TRANSPARENT,
                    width: 0.0,
                    radius: 999.0.into(),
                })
        })
        .into()
}

fn corner_status_dot<'a, M: 'a>(tone: StatusTone) -> Element<'a, M> {
    container(Space::new().width(10).height(10))
        .style(move |theme: &Theme| {
            let t = tokens(theme);
            let color = match tone {
                StatusTone::Connected => t.success,
                StatusTone::Busy => t.warning,
                StatusTone::Idle => t.ink_muted,
                StatusTone::Error => t.danger,
            };
            container::Style::default()
                .background(color)
                .border(Border {
                    color: t.surface,
                    width: 2.0,
                    radius: 999.0.into(),
                })
        })
        .into()
}

/// 16px monochrome vector SAI emblem that adapts cleanly to light, dark, and
/// accent foreground colors without a white tile box.
pub(crate) fn sai_micro_badge<'a, M: 'a>() -> Element<'a, M> {
    icon(Icon::SaiMark, 16.0, IconTone::Accent)
}

/// 36x36 rounded squircle drive tile with bottom-right status badge dot.
pub(crate) fn drive_tile_with_dot<'a, M: 'a>(
    is_sai: bool,
    fallback_icon: Icon,
    mounted: bool,
    has_error: bool,
    tone: StatusTone,
    dark: bool,
) -> Element<'a, M> {
    let base_tile = if is_sai && !has_error {
        container(sai_mark(24.0, dark))
            .width(Length::Fixed(36.0))
            .height(Length::Fixed(36.0))
            .center_x(Length::Fixed(36.0))
            .center_y(Length::Fixed(36.0))
            .style(|t| theme::logo_tile(t, 10.0))
    } else {
        let icon_tone = if has_error {
            IconTone::Danger
        } else if mounted {
            IconTone::Accent
        } else {
            IconTone::Secondary
        };
        container(icon(fallback_icon, 18.0, icon_tone))
            .width(Length::Fixed(36.0))
            .height(Length::Fixed(36.0))
            .center_x(Length::Fixed(36.0))
            .center_y(Length::Fixed(36.0))
            .style(move |t| theme::drive_tile(t, mounted, has_error))
    };

    let dot_overlay = column![
        Space::new().height(Fill),
        row![Space::new().width(Fill), corner_status_dot(tone)],
    ]
    .width(Length::Fixed(38.0))
    .height(Length::Fixed(38.0));

    stack![base_tile, dot_overlay]
        .width(Length::Fixed(38.0))
        .height(Length::Fixed(38.0))
        .into()
}

/// Crisp monospace drive-letter / mountpoint pill placed beside the row title.
pub(crate) fn mount_pill<'a, M: 'a>(label: String) -> Element<'a, M> {
    container(
        text(label)
            .size(11)
            .font(theme::font_mono_semibold())
            .style(theme::text_secondary),
    )
    .padding([2, 6])
    .style(theme::mount_pill)
    .into()
}

pub(crate) fn hairline<'a, M: 'a>() -> Element<'a, M> {
    rule::horizontal(1).style(theme::hairline_rule).into()
}

pub(crate) fn vertical_hairline<'a, M: 'a>() -> Element<'a, M> {
    rule::vertical(1).style(theme::hairline_rule).into()
}

/// Minimal 52px single-row header bar with subtle hairline divider.
pub(crate) fn top_bar<'a>(
    left: impl Into<Element<'a, Message>>,
    right: impl Into<Element<'a, Message>>,
) -> Element<'a, Message> {
    column![
        container(
            row![left.into(), Space::new().width(Fill), right.into()]
                .spacing(12)
                .align_y(Center),
        )
        .padding([0, 20])
        .width(Fill)
        .height(Length::Fixed(52.0))
        .center_y(Length::Fixed(52.0))
        .style(theme::top_bar),
        hairline(),
    ]
    .width(Fill)
    .into()
}

/// Compact inline 96px capacity bar with optional Lustre soft-limit tick.
fn quota_bar_with_soft_limit<'a>(
    percentage: f32,
    soft_percent: Option<f32>,
    tone: ProgressTone,
) -> Element<'a, Message> {
    let percentage = percentage.clamp(0.0, 100.0);
    let soft_marker = soft_percent
        .map(|percent| percent.clamp(0.0, 100.0))
        .filter(|percent| *percent < 100.0)
        .map(|percent| {
            let left = (percent * 100.0).round() as u16;
            let right = 10_000u16.saturating_sub(left);
            row![
                Space::new().width(Length::FillPortion(left.max(1))),
                rule::vertical(1).style(theme::soft_limit_tick),
                Space::new().width(Length::FillPortion(right.max(1))),
            ]
            .width(Length::Fixed(96.0))
            .height(Length::Fixed(10.0))
        });

    stack![
        container(
            progress_bar(0.0..=100.0, percentage)
                .girth(Length::Fixed(4.0))
                .length(Length::Fixed(96.0))
                .style(move |theme| theme::progress_thin(theme, tone)),
        )
        .width(Length::Fixed(96.0))
        .height(Length::Fixed(10.0))
        .center_y(Length::Fixed(10.0)),
        soft_marker,
    ]
    .width(Length::Fixed(96.0))
    .height(Length::Fixed(10.0))
    .into()
}

/// Capacity metadata with a fixed-width bar separated cleanly from the path so
/// narrow windows never crush the progress bar or clip tooltip triggers.
pub(crate) fn capacity_strip<'a>(
    prefix: Option<String>,
    capacity: Option<&CapacityInfo>,
    checking: bool,
    locale: Locale,
) -> Element<'a, Message> {
    let (percentage, soft_percent, usage_label, info_tip) = if let Some(cap) = capacity {
        let pct = quota_usage_percent(cap.used, cap.total);
        let soft_pct = cap.soft_limit_percent();
        let label = match locale {
            Locale::English => format!(
                "{} / {} ({}%)",
                format_bytes(cap.used),
                format_bytes(cap.total),
                cap.percent
            ),
            Locale::Chinese => format!(
                "已用 {} / {}（{}%）",
                format_bytes(cap.used),
                format_bytes(cap.total),
                cap.percent
            ),
        };
        let mut tips = Vec::new();
        if let Some(soft) = capacity_soft_limit_help(Some(cap), locale) {
            tips.push(soft);
        }
        if cap.source == CapacitySource::LustreProjectQuota {
            tips.push(
                match locale {
                    Locale::English => {
                        "Quota snapshot; the server decides whether writes are allowed."
                    }
                    Locale::Chinese => "配额快照仅供参考，能否写入由服务器判定。",
                }
                .to_owned(),
            );
        }
        let tip = (!tips.is_empty()).then(|| tips.join("\n"));
        (Some(pct), soft_pct, label, tip)
    } else if checking {
        (
            None,
            None,
            match locale {
                Locale::English => "Checking space…".into(),
                Locale::Chinese => "正在查询容量…".into(),
            },
            None,
        )
    } else {
        (None, None, String::new(), None)
    };

    let mut content = column![].spacing(4).width(Fill);
    if let Some(prefix) = prefix
        && !prefix.is_empty()
    {
        content = content.push(text(prefix).size(12).style(theme::text_muted));
    }

    if let Some(pct) = percentage {
        let tone =
            progress_tone_for_percent(pct, capacity.is_some_and(CapacityInfo::soft_limit_exceeded));
        let meter_row = row![
            quota_bar_with_soft_limit(pct, soft_percent, tone),
            text(usage_label).size(12).style(theme::text_secondary),
        ]
        .spacing(10)
        .align_y(Center);
        let meter: Element<'_, Message> = if let Some(tip) = info_tip {
            tooltip(
                meter_row,
                container(text(tip).size(12))
                    .padding([8, 10])
                    .max_width(280)
                    .style(theme::tooltip_card),
                tooltip::Position::Top,
            )
            .into()
        } else {
            meter_row.into()
        };
        content = content.push(meter);
    } else if !usage_label.is_empty() {
        content = content.push(text(usage_label).size(12).style(theme::text_muted));
    }

    if let Some(inode) = capacity.and_then(|cap| cap.inode.as_ref())
        && (inode.percent >= 80 || inode.soft_limit_exceeded())
    {
        content = content.push(inode_warning_strip(inode, locale));
    }
    content.into()
}

fn format_grouped_u64(value: u64) -> String {
    let digits = value.to_string();
    let len = digits.len();
    let mut out = String::with_capacity(len + len / 3);
    for (idx, ch) in digits.chars().enumerate() {
        if idx > 0 && (len - idx).is_multiple_of(3) {
            out.push(',');
        }
        out.push(ch);
    }
    out
}

fn format_inode_count(count: u64, locale: Locale) -> String {
    match locale {
        Locale::Chinese => {
            if count >= 100_000_000 {
                format!("{:.1} 亿", count as f64 / 100_000_000.0)
            } else if count >= 10_000 {
                format!("{:.1} 万", count as f64 / 10_000.0)
            } else {
                format_grouped_u64(count)
            }
        }
        Locale::English => {
            if count >= 1_000_000 {
                format!("{:.1}M", count as f64 / 1_000_000.0)
            } else if count >= 1_000 {
                format!("{:.1}K", count as f64 / 1_000.0)
            } else {
                count.to_string()
            }
        }
    }
}

fn inode_warning_strip<'a>(inode: &InodeInfo, locale: Locale) -> Element<'a, Message> {
    let pct = quota_usage_percent(inode.used, inode.total);
    let danger = inode.used >= inode.total || pct >= 95.0;
    let used_short = format_inode_count(inode.used, locale);
    let total_short = format_inode_count(inode.total, locale);
    let label = if inode.used > inode.total {
        match locale {
            Locale::English => format!("Files {used_short} / {total_short} · Over limit"),
            Locale::Chinese => format!("文件数 {used_short} / {total_short} · 已超上限"),
        }
    } else if inode.used == inode.total {
        match locale {
            Locale::English => format!("Files {used_short} / {total_short} · Full"),
            Locale::Chinese => format!("文件数 {used_short} / {total_short} · 已满"),
        }
    } else if inode.soft_limit_exceeded() {
        match locale {
            Locale::English => format!("Files {used_short} / {total_short} · Soft limit"),
            Locale::Chinese => format!("文件数 {used_short} / {total_short} · 超软上限"),
        }
    } else {
        match locale {
            Locale::English => format!("Files {used_short} / {total_short} ({}%)", inode.percent),
            Locale::Chinese => format!("文件数 {used_short} / {total_short}（{}%）", inode.percent),
        }
    };

    let exact_detail = match locale {
        Locale::English => format!(
            "Exact file count: {} / {}",
            format_grouped_u64(inode.used),
            format_grouped_u64(inode.total)
        ),
        Locale::Chinese => format!(
            "当前文件数：{} / {}",
            format_grouped_u64(inode.used),
            format_grouped_u64(inode.total)
        ),
    };
    let tip = match inode_soft_limit_help(inode, locale) {
        Some(extra) => format!("{exact_detail}\n{extra}"),
        None => exact_detail,
    };

    let pill = container(
        row![
            icon(
                Icon::Alert,
                12.0,
                if danger {
                    IconTone::Danger
                } else {
                    IconTone::Warning
                },
            ),
            text(label).size(11).font(theme::font_medium()),
        ]
        .spacing(5)
        .align_y(Center),
    )
    .padding([2, 8])
    .style(move |t| theme::status_pill(t, danger));

    tooltip(
        pill,
        container(text(tip).size(12))
            .padding([8, 10])
            .max_width(280)
            .style(theme::tooltip_card),
        tooltip::Position::Top,
    )
    .into()
}

pub(crate) fn progress_tone_for_percent(percent: f32, soft_exceeded: bool) -> ProgressTone {
    if percent >= 95.0 {
        ProgressTone::Danger
    } else if percent >= 80.0 || soft_exceeded {
        ProgressTone::Warning
    } else {
        ProgressTone::Normal
    }
}

/// Floating 44px bottom write-back capsule. Driven by the shared backend
/// write-back overview so read failures and single-poll unconfirmed states
/// never vanish or display as completed.
pub(crate) fn transfer_capsule<'a>(
    overview: &MountTransferOverview,
    locale: Locale,
) -> Element<'a, Message> {
    let totals = &overview.totals;
    let tone = if totals.errors > 0 || totals.out_of_space || overview.unavailable_count > 0 {
        ProgressTone::Danger
    } else if overview.transient_error_count > 0 {
        ProgressTone::Warning
    } else {
        ProgressTone::Normal
    };
    let status_text = if totals.out_of_space {
        match locale {
            Locale::English => "Write-back paused · Local cache full".into(),
            Locale::Chinese => "写回暂停 · 本地缓存空间不足".into(),
        }
    } else if totals.errors > 0 {
        match locale {
            Locale::English => format!("Write-back issue · {} file(s) failed", totals.errors),
            Locale::Chinese => format!("写回异常 · {} 个文件未完成", totals.errors),
        }
    } else if overview.unavailable_count > 0 && overview.active_count == 0 {
        match locale {
            Locale::English => format!(
                "Write-back status unavailable · {} target(s)",
                overview.unavailable_count
            ),
            Locale::Chinese => {
                format!("写回状态暂无法读取 · {} 个目录", overview.unavailable_count)
            }
        }
    } else if overview.active_count > 0 {
        let pending_count = totals.pending_files.max(1);
        if overview.speed_bytes_per_sec > 0 {
            match locale {
                Locale::English => format!(
                    "Writing back · {pending_count} file(s) · {}/s",
                    format_bytes(overview.speed_bytes_per_sec)
                ),
                Locale::Chinese => format!(
                    "正在写回远端 · {pending_count} 个文件 · {}/s",
                    format_bytes(overview.speed_bytes_per_sec)
                ),
            }
        } else {
            match locale {
                Locale::English => format!("Writing back · {pending_count} file(s)"),
                Locale::Chinese => format!("正在写回远端 · {pending_count} 个文件"),
            }
        }
    } else if overview.transient_error_count > 0 {
        match locale {
            Locale::English => "Rechecking remote write-back status…".into(),
            Locale::Chinese => "写回状态读取异常，正在重试确认…".into(),
        }
    } else {
        locale.text(TextKey::WaitingRemoteConfirmation).into()
    };

    let bar_percent = if overview.active_count > 0 && totals.progress_available {
        totals.percentage as f32
    } else {
        0.0
    };
    let progress = progress_bar(0.0..=100.0, bar_percent)
        .girth(Length::Fixed(4.0))
        .length(Length::Fixed(96.0))
        .style(move |theme| theme::progress_thin(theme, tone));

    let expand_label = match locale {
        Locale::English => "Progress",
        Locale::Chinese => "查看进度",
    };

    let (lead_icon, icon_tone) = match tone {
        ProgressTone::Danger => (Icon::Alert, IconTone::Danger),
        ProgressTone::Warning => (Icon::Alert, IconTone::Warning),
        ProgressTone::Normal => (Icon::DirectTransfer, IconTone::Accent),
    };

    container(
        row![
            icon(lead_icon, 16.0, icon_tone),
            text(status_text).size(13).font(theme::font_medium()),
            Space::new().width(Fill),
            progress,
            button(
                row![
                    text(expand_label).size(12).font(theme::font_medium()),
                    icon(Icon::ChevronRight, 13.0, IconTone::Secondary),
                ]
                .spacing(4)
                .align_y(Center),
            )
            .padding([5, 10])
            .style(theme::button_secondary)
            .on_press(Message::OpenTransfers),
        ]
        .spacing(12)
        .align_y(Center),
    )
    .padding([0, 14])
    .width(Fill)
    .height(Length::Fixed(44.0))
    .center_y(Length::Fixed(44.0))
    .style(theme::transfer_capsule)
    .into()
}

/// First-run empty state featuring the official SAI MountMate brand mark and
/// balanced entry points for both SAI parallel storage and open-source SSH use.
pub(crate) fn empty_state<'a>(locale: Locale, can_add: bool, dark: bool) -> Element<'a, Message> {
    let headline = match locale {
        Locale::English => "Mount SAI parallel storage and SSH servers as local drives",
        Locale::Chinese => "把 SAI 超算存储与 SSH 服务器，直接变成你的本地磁盘",
    };
    let subtitle = match locale {
        Locale::English => {
            "One-click access to SAI parallel storage workspaces alongside any Linux or SSH server."
        }
        Locale::Chinese => {
            "一键挂载 SAI 并行存储工作区，与计算节点共享算例数据，同时支持任意 Linux / SSH 服务器。"
        }
    };
    let empty_note = locale.text(TextKey::NoSavedConnections);
    let sai_cta = match locale {
        Locale::English => "Connect SAI Storage (One-Click)",
        Locale::Chinese => "连接 SAI 超算存储（一键登录）",
    };
    let custom_cta = match locale {
        Locale::English => "Add SSH Server",
        Locale::Chinese => "添加 SSH 服务器",
    };
    let import_cta = match locale {
        Locale::English => "Import from ~/.ssh/config",
        Locale::Chinese => "从 ~/.ssh/config 批量导入",
    };
    let foot_note = match locale {
        Locale::English => "Open-source by SAI (MIT) · Mount any SSH server without an account",
        Locale::Chinese => "由 SAI 开源维护（MIT）· 无需 SAI 账号即可挂载任意 SSH 服务器",
    };

    let emblem = container(sai_mountmate_logo(56.0, dark))
        .width(Length::Fixed(68.0))
        .height(Length::Fixed(68.0))
        .center_x(Length::Fixed(68.0))
        .center_y(Length::Fixed(68.0))
        .style(|t| theme::logo_tile(t, 16.0));

    container(
        column![
            emblem,
            Space::new().height(6),
            text(headline)
                .size(20)
                .font(theme::font_semibold())
                .align_x(Center),
            text(subtitle)
                .size(13)
                .style(theme::text_secondary)
                .align_x(Center),
            Space::new().height(10),
            row![
                button(
                    row![
                        icon(
                            Icon::SaiMark,
                            16.0,
                            if can_add {
                                IconTone::OnAccent
                            } else {
                                IconTone::Disabled
                            },
                        ),
                        text(sai_cta).size(13).font(theme::font_medium()),
                    ]
                    .spacing(8)
                    .align_y(Center),
                )
                .padding([10, 18])
                .style(theme::button_primary)
                .on_press_maybe(can_add.then_some(Message::Ui(
                    UiMessage::AddConnectionWithSource(ConnectionSource::SaiCluster)
                ))),
                button(
                    row![
                        icon(
                            Icon::Plus,
                            15.0,
                            if can_add {
                                IconTone::Primary
                            } else {
                                IconTone::Disabled
                            },
                        ),
                        text(custom_cta).size(13).font(theme::font_medium()),
                    ]
                    .spacing(7)
                    .align_y(Center),
                )
                .padding([10, 16])
                .style(theme::button_secondary)
                .on_press_maybe(can_add.then_some(Message::Ui(
                    UiMessage::AddConnectionWithSource(ConnectionSource::Manual)
                ))),
            ]
            .spacing(12)
            .align_y(Center),
            button(
                row![
                    icon(
                        Icon::Import,
                        14.0,
                        if can_add {
                            IconTone::Secondary
                        } else {
                            IconTone::Disabled
                        },
                    ),
                    text(import_cta).size(13),
                ]
                .spacing(6)
                .align_y(Center),
            )
            .padding([6, 12])
            .style(theme::button_ghost)
            .on_press_maybe(can_add.then_some(Message::Ui(
                UiMessage::AddConnectionWithSource(ConnectionSource::SshConfigBatch)
            ))),
            Space::new().height(6),
            text(format!("{empty_note} · {foot_note}"))
                .size(12)
                .style(theme::text_muted)
                .align_x(Center),
        ]
        .spacing(10)
        .align_x(Center)
        .max_width(620),
    )
    .padding([42, 24])
    .width(Fill)
    .center_x(Fill)
    .into()
}

fn toast_summary(message: &str) -> String {
    const MAX_CHARS: usize = 64;
    let line = message
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .unwrap_or_default();
    let mut chars = line.chars();
    let prefix: String = chars.by_ref().take(MAX_CHARS).collect();
    if chars.next().is_some() {
        format!("{prefix}…")
    } else {
        prefix
    }
}

/// Centered single-line Apple-style floating feedback capsule anchored in the
/// bottom safe area so non-error actions confirm visibly without a thick footer.
pub(crate) fn feedback_toast_overlay<'a>(
    toast: &'a FeedbackToast,
    bottom_offset: f32,
) -> Element<'a, Message> {
    let level = toast.level;
    let dot = container(Space::new().width(7).height(7)).style(move |_theme: &Theme| {
        container::Style::default()
            .background(theme::toast_dot_color(level))
            .border(Border {
                color: Color::TRANSPARENT,
                width: 0.0,
                radius: 999.0.into(),
            })
    });
    let dismiss = button(icon(Icon::Close, 12.0, IconTone::OnDark))
        .padding([4, 4])
        .style(theme::toast_dismiss_button)
        .on_press(Message::Ui(UiMessage::DismissToast(toast.id)));
    let summary = toast_summary(&toast.message);
    let pill = iced::widget::opaque(
        container(
            row![
                dot,
                text(summary)
                    .size(13)
                    .font(theme::font_medium())
                    .wrapping(text::Wrapping::None),
                dismiss,
            ]
            .spacing(8)
            .align_y(Center),
        )
        .padding(Padding {
            top: 7.0,
            right: 8.0,
            bottom: 7.0,
            left: 13.0,
        })
        .max_width(520.0)
        .style(theme::toast_capsule),
    );
    column![
        Space::new().height(Fill),
        row![Space::new().width(Fill), pill, Space::new().width(Fill)]
            .padding(Padding {
                top: 0.0,
                right: 20.0,
                bottom: bottom_offset,
                left: 20.0,
            })
            .width(Fill),
    ]
    .width(Fill)
    .height(Fill)
    .into()
}
