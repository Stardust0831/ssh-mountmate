//! Bounded, in-memory application feedback. Only explicit user-facing messages
//! enter this log; never record Debug output of commands, forms, or SAI responses.
use std::collections::VecDeque;

use iced::widget::{
    Space, button, checkbox, column, container, pane_grid, row, text, text_editor, text_input,
};
use iced::{Center, Element, Fill, Task, Theme, clipboard};

use crate::i18n::Locale;
use crate::ui::components::hairline;
use crate::ui::svg_icons::{Icon, IconTone, icon};
use crate::ui::theme;

const MAX_ENTRIES: usize = 500;
const MAX_MESSAGE_CHARS: usize = 4096;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Level {
    Info,
    Warning,
    Error,
}

impl Level {
    fn label(self, locale: Locale) -> &'static str {
        match (self, locale) {
            (Self::Info, Locale::English) => "INFO",
            (Self::Warning, Locale::English) => "WARNING",
            (Self::Error, Locale::English) => "ERROR",
            (Self::Info, Locale::Chinese) => "信息",
            (Self::Warning, Locale::Chinese) => "注意",
            (Self::Error, Locale::Chinese) => "错误",
        }
    }

    pub fn style(self, theme: &Theme) -> container::Style {
        let palette = theme.extended_palette();
        let pair = match self {
            Self::Info => palette.primary.weak,
            Self::Warning => palette.warning.weak,
            Self::Error => palette.danger.weak,
        };
        container::Style::default()
            .background(pair.color)
            .color(pair.text)
            .border(iced::Border::default().rounded(5))
    }
}

struct Entry {
    time: String,
    level: Level,
    message: String,
}

#[derive(Debug, Clone)]
pub enum Message {
    Resize(pane_grid::ResizeEvent),
    Toggle,
    Filter(String),
    Follow(bool),
    Copy,
    Clear,
    Action(text_editor::Action),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Publication {
    pub id: u64,
    pub level: Level,
    pub message: String,
}

pub struct ProgramLog {
    /// false = application screen; true = program log.
    pub panes: pane_grid::State<bool>,
    pub collapsed: bool,
    entries: VecDeque<Entry>,
    content: text_editor::Content,
    filter: String,
    follow: bool,
    pending: usize,
    locale: Locale,
    next_publication_id: u64,
    latest_publication: Option<Publication>,
}

impl ProgramLog {
    pub fn new(locale: Locale) -> Self {
        Self {
            panes: pane_grid::State::with_configuration(pane_grid::Configuration::Split {
                axis: pane_grid::Axis::Horizontal,
                ratio: 0.70,
                a: Box::new(pane_grid::Configuration::Pane(false)),
                b: Box::new(pane_grid::Configuration::Pane(true)),
            }),
            collapsed: true,
            entries: VecDeque::new(),
            content: text_editor::Content::new(),
            filter: String::new(),
            follow: true,
            pending: 0,
            locale,
            next_publication_id: 1,
            latest_publication: None,
        }
    }

    pub fn latest_publication(&self) -> Option<&Publication> {
        self.latest_publication.as_ref()
    }

    pub fn info(&mut self, message: String) -> String {
        self.publish(Level::Info, message)
    }

    pub fn warning(&mut self, message: String) -> String {
        self.publish(Level::Warning, message)
    }

    pub fn error(&mut self, message: String) -> String {
        self.publish(Level::Error, message)
    }

    /// Return the original status for existing UI/refresh guards. History is
    /// bounded independently, including messages supplied by external tools.
    pub fn publish(&mut self, level: Level, message: String) -> String {
        if message.trim().is_empty() {
            return message;
        }
        let mut bounded: String = message.chars().take(MAX_MESSAGE_CHARS).collect();
        if bounded.len() < message.len() {
            bounded.push('…');
        }
        if level == Level::Error {
            self.collapsed = false;
        }
        let id = self.next_publication_id;
        self.next_publication_id = self.next_publication_id.saturating_add(1);
        self.latest_publication = Some(Publication {
            id,
            level,
            message: bounded.clone(),
        });
        if self
            .entries
            .back()
            .is_some_and(|last| last.level == level && last.message == bounded)
        {
            return message;
        }
        self.entries.push_back(Entry {
            time: chrono::Local::now().format("%H:%M:%S").to_string(),
            level,
            message: bounded,
        });
        while self.entries.len() > MAX_ENTRIES {
            self.entries.pop_front();
        }
        if self.follow {
            self.refresh();
        } else {
            self.pending = self.pending.saturating_add(1);
        }
        message
    }

    pub fn set_locale(&mut self, locale: Locale) {
        if self.locale != locale {
            self.locale = locale;
            self.refresh();
        }
    }

    fn refresh(&mut self) {
        let query = self.filter.to_lowercase();
        let lines = self
            .entries
            .iter()
            .filter_map(|entry| {
                let line = format!(
                    "[{}] [{}] {}",
                    entry.time,
                    entry.level.label(self.locale),
                    entry.message
                );
                line.to_lowercase().contains(&query).then_some(line)
            })
            .collect::<Vec<_>>()
            .join("\n");
        // Reuse the editor's font and viewport. Creating Content::with_text
        // here shapes the entire history synchronously before layout, at its
        // default metrics, on every message (including mount progress).
        self.content.perform(text_editor::Action::SelectAll);
        self.content
            .perform(text_editor::Action::Edit(text_editor::Edit::Paste(
                lines.into(),
            )));
        if !self.follow {
            self.content.perform(text_editor::Action::Move(
                text_editor::Motion::DocumentStart,
            ));
        }
        self.pending = 0;
    }

    pub fn update(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::Resize(event) => {
                self.panes
                    .resize(event.split, event.ratio.clamp(0.35, 0.80));
                if self.follow {
                    self.content
                        .perform(text_editor::Action::Move(text_editor::Motion::DocumentEnd));
                }
            }
            Message::Toggle => self.collapsed = !self.collapsed,
            Message::Filter(value) => {
                self.filter = value;
                self.refresh();
            }
            Message::Follow(follow) => {
                self.follow = follow;
                if follow {
                    self.refresh();
                }
            }
            Message::Copy => {
                return clipboard::write(
                    self.content
                        .selection()
                        .filter(|selection| !selection.is_empty())
                        .unwrap_or_else(|| self.content.text()),
                );
            }
            Message::Clear => {
                self.entries.clear();
                self.refresh();
            }
            Message::Action(action) if !action.is_edit() => {
                // Keep scroll position and selection stable while reading history.
                self.follow = false;
                self.content.perform(action);
            }
            Message::Action(_) => {}
        }
        Task::none()
    }

    pub fn view(&self, locale: Locale) -> Element<'_, Message> {
        let tr = |en, zh| if locale == Locale::English { en } else { zh };
        let title = row![
            icon(Icon::Document, 14.0, IconTone::Secondary),
            text(format!(
                "{} ({}/{MAX_ENTRIES})",
                tr("Diagnostic log", "诊断日志"),
                self.entries.len()
            ))
            .size(13)
            .font(theme::font_semibold()),
        ]
        .spacing(6)
        .align_y(Center);
        let toggle = button(icon(
            if self.collapsed {
                Icon::ChevronUp
            } else {
                Icon::Close
            },
            14.0,
            IconTone::Secondary,
        ))
        .padding([5, 6])
        .style(theme::button_ghost)
        .on_press(Message::Toggle);
        let mut header = row![title].spacing(10).align_y(Center);
        if !self.collapsed {
            header = header
                .push(
                    text_input(tr("Filter messages", "筛选日志"), &self.filter)
                        .on_input(Message::Filter)
                        .style(theme::search_input)
                        .width(180)
                        .size(13),
                )
                .push(
                    checkbox(self.follow)
                        .label(tr("Follow", "实时滚动"))
                        .on_toggle(Message::Follow)
                        .style(theme::checkbox_style)
                        .size(15)
                        .text_size(13),
                )
                .push(
                    button(text(tr("Copy", "复制")).size(12))
                        .padding([5, 10])
                        .style(theme::button_secondary)
                        .on_press(Message::Copy),
                )
                .push(
                    button(text(tr("Clear", "清空")).size(12))
                        .padding([5, 10])
                        .style(theme::button_ghost)
                        .on_press(Message::Clear),
                );
            if self.pending > 0 {
                header = header.push(
                    text(format!("+{}", self.pending))
                        .size(12)
                        .style(theme::text_accent),
                );
            }
        }
        header = header.push(Space::new().width(Fill)).push(toggle);
        let mut body = column![hairline(), container(header).padding([8, 16])].spacing(0);
        if let Some(entry) = self.entries.back() {
            // The latest feedback stays visible even when history is filtered,
            // paused, or collapsed. Full text remains copyable in the log.
            let summary: String = entry
                .message
                .lines()
                .next()
                .unwrap_or_default()
                .chars()
                .take(180)
                .collect();
            body = body.push(
                container(
                    container(
                        text(format!(
                            "[{}] [{}] {}",
                            entry.time,
                            entry.level.label(locale),
                            summary
                        ))
                        .size(13),
                    )
                    .padding([6, 10])
                    .width(Fill)
                    .style(move |theme| entry.level.style(theme)),
                )
                .padding([0, 16]),
            );
        }
        if !self.collapsed {
            body = body.push(
                container(
                    text_editor(&self.content)
                        .placeholder(tr(
                            "Application messages appear here",
                            "程序运行消息会显示在这里",
                        ))
                        .on_action(Message::Action)
                        .size(13)
                        .height(Fill),
                )
                .padding([8, 16])
                .width(Fill)
                .height(Fill),
            );
        }
        container(body)
            .width(Fill)
            .height(Fill)
            .style(theme::canvas)
            .into()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn starts_collapsed_and_warnings_keep_drawer_closed() {
        let mut log = ProgramLog::new(Locale::Chinese);
        assert!(log.collapsed);
        log.info("Ready".into());
        assert!(log.collapsed);
        log.warning("Recovered settings".into());
        assert!(log.collapsed);
    }

    #[test]
    fn paused_history_retains_new_errors_without_losing_selection() {
        let mut log = ProgramLog::new(Locale::English);
        log.info("Mounted".into());
        let _ = log.update(Message::Action(text_editor::Action::SelectAll));
        let selection = log.content.selection();
        log.collapsed = true;
        log.error("Upload failed".into());
        assert!(!log.collapsed);
        assert_eq!(log.content.selection(), selection);
        assert_eq!(log.pending, 1);
        let _ = log.update(Message::Follow(true));
        assert!(log.content.text().contains("Upload failed"));
        assert_eq!(log.pending, 0);
        log.collapsed = true;
        log.error("Upload failed".into());
        assert!(!log.collapsed);
        assert_eq!(log.entries.len(), 2);
    }

    #[test]
    fn filtering_is_reversible_and_clear_removes_all_history() {
        let mut log = ProgramLog::new(Locale::English);
        log.info("Mounted".into());
        log.error("SAI unavailable".into());
        let _ = log.update(Message::Filter("sai".into()));
        assert!(!log.content.text().contains("Mounted"));
        assert!(log.content.text().contains("SAI unavailable"));
        let _ = log.update(Message::Filter(String::new()));
        assert!(log.content.text().contains("Mounted"));
        let _ = log.update(Message::Clear);
        let _ = log.update(Message::Filter("SAI".into()));
        assert!(log.content.is_empty());
        assert!(log.entries.is_empty());
    }

    #[test]
    fn history_is_bounded_and_read_only() {
        let mut log = ProgramLog::new(Locale::Chinese);
        log.info("Read-only log".into());
        for i in 0..MAX_ENTRIES + 10 {
            log.info(format!("消息 {i}"));
        }
        assert_eq!(log.entries.len(), MAX_ENTRIES);
        assert_eq!(log.entries.front().unwrap().message, "消息 10");
        assert!(!log.content.text().contains("] 消息 9\n"));
        assert!(log.content.text().contains("] 消息 509"));
        let full = "字".repeat(MAX_MESSAGE_CHARS + 100);
        assert_eq!(log.error(full.clone()), full);
        assert_eq!(
            log.entries.back().unwrap().message.chars().count(),
            MAX_MESSAGE_CHARS + 1
        );
        let cursor = log.content.cursor();
        let last_line = log.content.line_count() - 1;
        assert_eq!(cursor.position.line, last_line);
        assert_eq!(
            cursor.position.column,
            log.content.line(last_line).unwrap().text.len()
        );
        assert!(cursor.selection.is_none());
        let original = log.content.text();
        let _ = log.update(Message::Action(text_editor::Action::Edit(
            text_editor::Edit::Insert('X'),
        )));
        assert_eq!(log.content.text(), original);
    }

    #[test]
    fn duplicate_publications_still_advance_feedback_id() {
        let mut log = ProgramLog::new(Locale::Chinese);
        log.info("文件管理器命令已注册".into());
        let first = log.latest_publication().expect("first publication").id;
        log.info("文件管理器命令已注册".into());
        let second = log.latest_publication().expect("second publication").id;
        assert!(second > first);
        assert_eq!(log.entries.len(), 1);
    }
}
