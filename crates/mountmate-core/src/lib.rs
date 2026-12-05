pub mod app_command;
pub mod application_data;
pub mod capacity;
pub mod config_transfer;
pub mod connection;
pub mod credential;
pub mod data_migration;
pub mod dependency;
pub mod host_key;
pub mod interactive_ssh;
pub mod model;
pub mod mounted_directory;
pub mod mountpoint;
pub mod paths;
pub mod plink_binary;
pub mod process;
pub mod rc;
pub mod rclone;
pub mod rclone_binary;
pub mod runtime;
pub mod sai_directory;
pub mod service;
pub mod ssh;
pub mod storage;
pub mod transfer;
pub mod update;
pub mod update_cleanup;
pub mod update_helper;
pub mod update_install;
pub mod update_manifest;
pub mod update_workflow;
pub mod winfsp;

pub use model::{
    AccentColor, AppearanceMode, AuthMethod, ConnectionMethod, CredentialStorage, FontScale,
    MountBackend, MountPhase, MountState, ServerConfig, Settings,
};

pub const APP_NAME: &str = "SSH MountMate";
pub const APP_ID: &str = "ssh-mountmate";
pub const LEGACY_APP_ID: &str = "rsshmount";
pub const VERSION: &str = env!("CARGO_PKG_VERSION");
