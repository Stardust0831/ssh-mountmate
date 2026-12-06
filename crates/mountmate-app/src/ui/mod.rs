//! Modular Apple-inspired desktop UI layer for SSH MountMate.
//!
//! Keeps styling tokens, monochrome SVG iconography, reusable primitives, and
//! page layouts cleanly separated from core state transitions and tests.

pub(crate) mod components;
pub(crate) mod connections;
pub(crate) mod editor;
pub(crate) mod settings;
pub(crate) mod svg_icons;
pub(crate) mod theme;
pub(crate) mod transfers;

use iced::window;
use mountmate_core::connection::ConnectionSource;

use crate::{CacheMode, SettingsDraft};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) enum SettingsSection {
    #[default]
    General,
    Appearance,
    TransfersAndCache,
    Advanced,
}

impl SettingsSection {
    pub(crate) const ALL: [Self; 4] = [
        Self::General,
        Self::Appearance,
        Self::TransfersAndCache,
        Self::Advanced,
    ];
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum CachePreset {
    Balanced,
    HighThroughput,
    LowSpace,
}

impl CachePreset {
    pub(crate) const ALL: [Self; 3] = [Self::Balanced, Self::HighThroughput, Self::LowSpace];

    pub(crate) fn apply(self, draft: &mut SettingsDraft) {
        match self {
            Self::Balanced => {
                draft.cache_mode = CacheMode::Full;
                draft.max_size = "50G".into();
                draft.max_age = "1h".into();
                draft.min_free_space = "10G".into();
                draft.write_back = "5s".into();
                draft.dir_cache_time = "5m".into();
                draft.buffer_size = "16Mi".into();
                draft.upload_transfers = "8".into();
            }
            Self::HighThroughput => {
                draft.cache_mode = CacheMode::Full;
                draft.max_size = "100G".into();
                draft.max_age = "6h".into();
                draft.min_free_space = "10G".into();
                draft.write_back = "5s".into();
                draft.dir_cache_time = "15m".into();
                draft.buffer_size = "64Mi".into();
                draft.upload_transfers = "12".into();
            }
            Self::LowSpace => {
                draft.cache_mode = CacheMode::Writes;
                draft.max_size = "10G".into();
                draft.max_age = "30m".into();
                draft.min_free_space = "20G".into();
                draft.write_back = "1s".into();
                draft.dir_cache_time = "5m".into();
                draft.buffer_size = "0".into();
                draft.upload_transfers = "4".into();
            }
        }
    }

    pub(crate) fn detect(draft: &SettingsDraft) -> Option<Self> {
        let matches = |preset: Self| {
            let mut probe = draft.clone();
            preset.apply(&mut probe);
            probe.cache_mode == draft.cache_mode
                && probe.max_size == draft.max_size
                && probe.max_age == draft.max_age
                && probe.min_free_space == draft.min_free_space
                && probe.write_back == draft.write_back
                && probe.dir_cache_time == draft.dir_cache_time
                && probe.buffer_size == draft.buffer_size
                && probe.upload_transfers == draft.upload_transfers
        };
        Self::ALL.into_iter().find(|preset| matches(*preset))
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct FeedbackToast {
    pub(crate) id: u64,
    pub(crate) level: crate::program_log::Level,
    pub(crate) message: String,
}

#[derive(Debug, Clone)]
pub(crate) enum UiMessage {
    ToggleTopMenu,
    CloseMenus,
    ToggleSearch,
    ClearConnectionFilters,
    ToggleRowMenu(String),
    MainCursorMoved { window: window::Id, y: f32 },
    MainWindowResized { window: window::Id, height: f32 },
    DragTransferPopup(window::Id),
    ToggleEditorAdvanced,
    SelectSettingsSection(SettingsSection),
    ToggleSettingsCustomCache,
    ApplyCachePreset(CachePreset),
    AddConnectionWithSource(ConnectionSource),
    ToggleDiagnosticLog,
    DismissToast(u64),
}

#[derive(Debug)]
pub(crate) struct UiState {
    pub(crate) top_menu_open: bool,
    pub(crate) search_expanded: bool,
    pub(crate) expanded_row_menu: Option<String>,
    pub(crate) last_cursor_y: Option<f32>,
    pub(crate) row_menu_anchor_y: Option<f32>,
    pub(crate) main_window_height: f32,
    pub(crate) editor_advanced_open: bool,
    pub(crate) settings_section: SettingsSection,
    pub(crate) settings_custom_cache_open: bool,
    pub(crate) active_toast: Option<FeedbackToast>,
    pub(crate) file_manager_menu_busy: bool,
    pub(crate) file_manager_menu_state: Option<bool>,
}

impl Default for UiState {
    fn default() -> Self {
        Self {
            top_menu_open: false,
            search_expanded: false,
            expanded_row_menu: None,
            last_cursor_y: None,
            row_menu_anchor_y: None,
            main_window_height: 680.0,
            editor_advanced_open: false,
            settings_section: SettingsSection::default(),
            settings_custom_cache_open: false,
            active_toast: None,
            file_manager_menu_busy: false,
            file_manager_menu_state: None,
        }
    }
}

impl UiState {
    pub(crate) fn close_overlays(&mut self) {
        self.top_menu_open = false;
        self.expanded_row_menu = None;
        self.row_menu_anchor_y = None;
    }
}
