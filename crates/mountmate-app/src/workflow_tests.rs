//! Exercise user workflows through the real reducer with temporary profiles and unexecuted tasks.
use super::*;

const ID: &str = "audit-mount";

fn fixture() -> (App, tempfile::TempDir) {
    let temp = tempfile::tempdir().unwrap();
    let paths = AppPaths {
        config_dir: temp.path().join("config"),
        cache_dir: temp.path().join("cache"),
        state_dir: temp.path().join("state"),
        data_dir: temp.path().join("data"),
    };
    let settings = Settings {
        cache_root: paths.cache_dir.clone(),
        auto_check_updates: false,
        auto_show_transfers: false,
        ..Settings::default()
    };
    let server = ServerConfig {
        id: ID.into(),
        name: "Saved connection".into(),
        host: "audit.invalid".into(),
        user: "audit".into(),
        ..ServerConfig::default()
    };
    storage::save_settings(&paths, &settings).unwrap();
    storage::save_servers(&paths, &[server]).unwrap();
    let instance_lock = Arc::new(InstanceLock::try_acquire(&paths.app_instance_lock()).unwrap());
    let command_server =
        Arc::new(AppCommandServer::start(paths.app_command_state(), &Platform, |_| {}).unwrap());
    let (_sender, receiver) = async_channel::unbounded();
    let (mut app, tasks) = App::new(Bootstrap {
        paths,
        instance_lock,
        command_server,
        command_receiver: CommandSubscription(receiver),
        initial_command: AppCommand::ShowMain,
        update_health: None,
    });
    drop(tasks);
    app.mount_observations
        .insert(ID.into(), Ok((MountStatus::Mounted, None)));
    (app, temp)
}

fn snapshot(synced: bool) -> TransferSnapshot {
    TransferSnapshot {
        files: vec![],
        queued: usize::from(!synced),
        uploading: 0,
        queued_bytes: u64::from(!synced),
        transferred_bytes: 0,
        percentage: if synced { 100.0 } else { 0.0 },
        errors: 0,
        out_of_space: false,
        synced,
    }
}

fn observe_target(app: &mut App, id: &str, result: Result<TransferSnapshot, String>) {
    let request = app.mount_feedback.start_read(id);
    drop(app.update(Message::TransfersLoaded(vec![(request, result)])));
}

fn observe(app: &mut App, result: Result<TransferSnapshot, String>) {
    observe_target(app, ID, result);
}

fn synced_twice(app: &mut App) {
    observe(app, Ok(snapshot(true)));
    observe(app, Ok(snapshot(true)));
    assert!(app.mount_feedback.synced(ID));
}

#[tokio::test(flavor = "multi_thread")]
async fn control_fresh_synced_state_allows_unmount_and_unknown_blocks_it() {
    let (mut app, _temp) = fixture();
    drop(app.start_mount_operation(ID.into(), MountOperation::Unmount));
    assert!(
        !app.busy.contains(ID),
        "No observations should prompt before unmount"
    );
    synced_twice(&mut app);
    drop(app.start_mount_operation(ID.into(), MountOperation::Unmount));
    assert!(
        app.busy.contains(ID),
        "Fresh synchronized observations allow unmount"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn first_transfer_error_must_block_unconfirmed_unmount() {
    let (mut app, _temp) = fixture();
    synced_twice(&mut app);
    observe(&mut app, Err("synthetic RC timeout".into()));
    drop(app.start_mount_operation(ID.into(), MountOperation::Unmount));
    assert!(
        !app.busy.contains(ID),
        "Current transfer status is unknown; unmount must prompt instead of starting immediately"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn sync_confirmation_must_be_consecutive_across_errors() {
    let (mut app, _temp) = fixture();
    observe(&mut app, Ok(snapshot(true)));
    observe(&mut app, Err("synthetic RC timeout".into()));
    observe(&mut app, Ok(snapshot(true)));
    assert!(
        !app.mount_feedback.synced(ID),
        "An error breaks consecutive synchronization evidence"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn late_transfer_reply_must_not_warn_after_successful_unmount() {
    let (mut app, _temp) = fixture();
    observe(&mut app, Ok(snapshot(false)));
    let old_request = app.mount_feedback.start_read(ID);
    drop(app.update(Message::MountFinished {
        id: ID.into(),
        operation: MountOperation::Unmount,
        result: Ok(Some("Synthetic unmount complete".into())),
    }));
    assert_eq!(app.mount_status(ID), Some(MountStatus::Unmounted));
    assert!(app.mount_feedback.snapshot(ID).is_none());
    // A poll that started before unmount finishes afterwards.
    drop(app.update(Message::TransfersLoaded(vec![(
        old_request,
        Ok(snapshot(false)),
    )])));
    assert!(app.mount_feedback.snapshot(ID).is_none());
    drop(app.request_exit());
    assert!(
        !app.exit_confirmation_open,
        "An obsolete poll must not cause an upload warning for an already unmounted mapping"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn transfer_center_round_trip_must_preserve_editor_draft() {
    let (mut app, _temp) = fixture();
    app.mount_observations
        .insert(ID.into(), Ok((MountStatus::Unmounted, None)));
    drop(app.update(Message::Edit(ID.into())));
    assert_eq!(app.navigation.current(), Screen::ConnectionEditor);
    drop(app.update(Message::ConnectionFieldChanged(
        ConnectionField::Name,
        "Unsaved user input".into(),
    )));
    assert_eq!(
        app.editor.draft.as_ref().unwrap().name,
        "Unsaved user input"
    );
    drop(app.update(Message::TrayAction(TrayAction::ShowTransfers)));
    assert_eq!(app.navigation.current(), Screen::TransferCenter);
    drop(app.update(Message::CloseTransfers));
    assert_eq!(app.navigation.current(), Screen::ConnectionEditor);
    assert_eq!(
        app.editor.draft.as_ref().unwrap().name,
        "Unsaved user input",
        "Visiting transfers must restore the editor or explicitly confirm discarding its draft"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn old_mount_replies_cannot_contaminate_a_new_mount_or_another_mapping() {
    let (mut app, _temp) = fixture();
    synced_twice(&mut app);
    let old = app.mount_feedback.start_read(ID);
    let sibling = app.mount_feedback.start_read("sibling");
    drop(app.start_mount_operation(ID.into(), MountOperation::Unmount));
    drop(app.update(Message::MountFinished {
        id: ID.into(),
        operation: MountOperation::Unmount,
        result: Ok(Some("Unmounted".into())),
    }));
    // A new successful mount may occur before the old polling worker returns.
    drop(app.update(Message::MountFinished {
        id: ID.into(),
        operation: MountOperation::Mount,
        result: Ok(Some("Mounted".into())),
    }));
    let new = app.mount_feedback.start_read(ID);
    drop(app.update(Message::TransfersLoaded(vec![
        (old.clone(), Ok(snapshot(true))),
        (sibling, Ok(snapshot(false))),
    ])));
    assert!(app.mount_feedback.snapshot(ID).is_none());
    assert!(app.mount_feedback.snapshot("sibling").is_some());
    drop(app.update(Message::CapacitiesLoaded(vec![(
        old,
        Err("obsolete".into()),
    )])));
    assert!(!app.mount_feedback.capacity_failed(ID));
    drop(app.update(Message::TransfersLoaded(vec![(new, Ok(snapshot(false)))])));
    assert_eq!(app.mount_feedback.snapshot(ID).unwrap().queued, 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn removed_mapping_rejects_its_outstanding_polls() {
    let (mut app, _temp) = fixture();
    let old = app.mount_feedback.start_read(ID);
    app.servers.clear();
    app.refresh_mount_targets();
    drop(app.update(Message::TransfersLoaded(vec![(
        old.clone(),
        Ok(snapshot(false)),
    )])));
    drop(app.update(Message::CapacitiesLoaded(vec![(
        old,
        Err("obsolete".into()),
    )])));
    assert!(app.mount_feedback.snapshot(ID).is_none());
    assert!(!app.mount_feedback.capacity_failed(ID));
    assert_eq!(app.pending_transfer_counts(), (0, 0));
}

#[tokio::test(flavor = "multi_thread")]
async fn waiting_unmount_needs_two_new_synced_observations_after_an_error() {
    let (mut app, _temp) = fixture();
    observe(&mut app, Ok(snapshot(false)));
    drop(app.update(Message::UnmountWaitDecision {
        ids: vec![ID.into()],
        choice: UnmountChoice::Wait,
    }));
    observe(&mut app, Ok(snapshot(true)));
    observe(&mut app, Err("timeout".into()));
    assert_eq!(app.pending_transfer_counts(), (0, 1));
    observe(&mut app, Ok(snapshot(true)));
    assert!(app.pending_unmount_after_sync.contains(ID));
    assert!(!app.busy.contains(ID));
    observe(&mut app, Ok(snapshot(true)));
    assert!(!app.pending_unmount_after_sync.contains(ID));
    assert!(app.busy.contains(ID));
}

#[tokio::test(flavor = "multi_thread")]
async fn cancelling_unmount_does_not_schedule_work() {
    let (mut app, _temp) = fixture();
    drop(app.update(Message::UnmountWaitDecision {
        ids: vec![ID.into()],
        choice: UnmountChoice::Cancel,
    }));
    assert!(!app.pending_unmount_after_sync.contains(ID));
    assert!(!app.confirmed_unmounts.contains(ID));
    assert!(!app.busy.contains(ID));
    assert_eq!(app.mount_status(ID), Some(MountStatus::Mounted));
}

#[tokio::test(flavor = "multi_thread")]
async fn transfers_preserve_sai_authorization_and_process_its_callbacks() {
    let (mut app, _temp) = fixture();
    drop(app.update(Message::AddConnection));
    drop(app.update(Message::ConnectionSourceChanged(
        ConnectionSource::SaiCluster,
    )));
    drop(app.update(Message::SaiSetup(sai_setup::Message::Start)));
    assert!(app.editor.sai.in_progress());
    drop(app.update(Message::OpenTransfers));
    drop(app.update(Message::AppCommand(AppCommand::ShowTransfers)));
    assert!(app.editor.sai.in_progress());
    assert_eq!(app.navigation.context(), Screen::ConnectionEditor);
    // Cancel while the editor is covered: the callback still belongs to its workflow.
    drop(app.update(Message::SaiSetup(sai_setup::Message::Cancel)));
    assert!(!app.editor.sai.in_progress());
    drop(app.update(Message::CloseTransfers));
    assert_eq!(app.navigation.current(), Screen::ConnectionEditor);
    assert!(app.editor.draft.is_some());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_save_completing_behind_transfers_updates_the_return_page() {
    let (mut app, _temp) = fixture();
    app.mount_observations
        .insert(ID.into(), Ok((MountStatus::Unmounted, None)));
    drop(app.update(Message::Edit(ID.into())));
    app.editor_saving = true;
    drop(app.update(Message::OpenTransfers));
    drop(app.update(Message::ConnectionSaved(Ok(ServerMutation {
        servers: app.servers.clone(),
        warning: None,
    }))));
    assert_eq!(app.navigation.current(), Screen::TransferCenter);
    drop(app.update(Message::CloseTransfers));
    assert_eq!(app.navigation.current(), Screen::Connections);
    assert!(app.editor.draft.is_none());
}

#[tokio::test(flavor = "multi_thread")]
async fn batch_and_command_unmounts_use_the_same_current_transfer_evidence() {
    for message in [
        Message::MountConnection(ID.into(), MountOperation::Unmount),
        Message::AppCommand(AppCommand::UnmountAll),
        Message::BatchUnmountSelected,
    ] {
        let (mut app, _temp) = fixture();
        app.selected_connections.insert(ID.into());
        synced_twice(&mut app);
        observe(&mut app, Err("timeout".into()));
        drop(app.update(message));
        assert!(!app.busy.contains(ID));
        assert_eq!(app.mount_status(ID), Some(MountStatus::Mounted));
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn unavailable_mount_status_does_not_count_as_a_finished_transfer() {
    let (mut app, _temp) = fixture();
    synced_twice(&mut app);
    app.mount_observations
        .insert(ID.into(), Err("process query failed".into()));
    assert_eq!(app.pending_transfer_counts(), (0, 1));
    drop(app.request_exit());
    assert!(app.exit_confirmation_open);
}

#[tokio::test(flavor = "multi_thread")]
async fn shared_path_editing_preserves_names_and_only_locks_the_active_mapping() {
    let (mut app, _temp) = fixture();
    app.servers[0].remote_path = "/active".into();
    app.servers[0]
        .mounts
        .push(mountmate_core::model::MountMapping {
            id: "extra".into(),
            remote_path: "/idle".into(),
            mountpoint: String::new(),
        });
    app.refresh_mount_targets();
    drop(app.update(Message::Edit(ID.into())));
    drop(app.update(Message::RemotePathChanged(
        MappingRow::Primary,
        RemotePathChange::Suffix("blocked".into()),
    )));
    let suffix = "组织/报告\\literal ";
    drop(app.update(Message::RemotePathChanged(
        MappingRow::Additional(0),
        RemotePathChange::Suffix(suffix.into()),
    )));
    let draft = app.editor.draft.as_ref().unwrap();
    assert_eq!(draft.remote_path, "/active");
    assert_eq!(draft.mounts[0].remote_path, format!("/{suffix}"));
}

#[tokio::test(flavor = "multi_thread")]
async fn writeback_confirmation_aligns_with_two_poll_unmount_safety() {
    let (mut app, _temp) = fixture();
    let locale = app.locale();

    observe(&mut app, Ok(snapshot(false)));
    let active = ui::transfers::mount_transfer_overview(&app);
    assert_eq!(active.active_count, 1);
    assert!(active.should_show_capsule());
    assert!(!active.all_confirmed_synced());

    // A single empty idle poll must stay in awaiting-confirmation state, never synced.
    observe(&mut app, Ok(snapshot(true)));
    assert_eq!(
        app.mount_feedback.writeback_state(ID),
        mount_feedback::WritebackState::AwaitingConfirmation
    );
    let after_one = ui::transfers::mount_transfer_overview(&app);
    assert!(!after_one.all_confirmed_synced());
    assert_eq!(after_one.awaiting_confirmation_count, 1);
    assert!(after_one.should_show_capsule());
    assert_ne!(
        ui::transfers::center_overview_summary(&after_one, locale),
        locale.text(TextKey::AllCloudSynced)
    );
    assert_eq!(
        ui::transfers::human_transfer_summary(locale, &snapshot(true), false),
        locale.text(TextKey::WaitingRemoteConfirmation)
    );

    // A transient read failure breaks consecutive evidence and keeps capsule visible.
    observe(&mut app, Err("synthetic timeout".into()));
    assert_eq!(
        app.mount_feedback.writeback_state(ID),
        mount_feedback::WritebackState::Checking
    );
    assert!(app.mount_feedback.has_transfer_error(ID));
    let transient = ui::transfers::mount_transfer_overview(&app);
    assert_eq!(transient.transient_error_count, 1);
    assert!(transient.should_show_capsule());
    assert!(!transient.all_confirmed_synced());
    assert_ne!(
        ui::transfers::center_overview_summary(&transient, locale),
        locale.text(TextKey::AllCloudSynced)
    );

    // Three consecutive read failures transition into persistent Unavailable state.
    observe(&mut app, Err("synthetic timeout".into()));
    observe(&mut app, Err("synthetic timeout".into()));
    assert!(matches!(
        app.mount_feedback.writeback_state(ID),
        mount_feedback::WritebackState::Unavailable(_)
    ));
    let unavailable = ui::transfers::mount_transfer_overview(&app);
    assert_eq!(unavailable.unavailable_count, 1);
    assert!(unavailable.should_show_capsule());
    assert!(!unavailable.all_confirmed_synced());

    // Recovery still requires two consecutive successful idle polls.
    observe(&mut app, Ok(snapshot(true)));
    assert_eq!(
        app.mount_feedback.writeback_state(ID),
        mount_feedback::WritebackState::AwaitingConfirmation
    );
    assert!(!ui::transfers::mount_transfer_overview(&app).all_confirmed_synced());

    observe(&mut app, Ok(snapshot(true)));
    assert!(matches!(
        app.mount_feedback.writeback_state(ID),
        mount_feedback::WritebackState::ConfirmedSynced(_)
    ));
    let confirmed = ui::transfers::mount_transfer_overview(&app);
    assert!(confirmed.all_confirmed_synced());
    assert!(!confirmed.should_show_capsule());
    assert_eq!(
        ui::transfers::center_overview_summary(&confirmed, locale),
        locale.text(TextKey::AllCloudSynced)
    );
    assert_eq!(
        ui::transfers::human_transfer_summary(locale, &snapshot(true), true),
        locale.text(TextKey::CloudSynced)
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn new_connection_can_switch_between_batch_and_single_ssh_host_modes() {
    let (mut app, _temp) = fixture();
    drop(app.update(Message::AddConnection));
    drop(app.update(Message::ConnectionSourceChanged(
        ConnectionSource::SshConfigBatch,
    )));
    assert_eq!(
        app.editor.draft.as_ref().map(|draft| draft.source),
        Some(ConnectionSource::SshConfigBatch)
    );

    drop(app.update(Message::ConnectionSourceChanged(
        ConnectionSource::SshConfig,
    )));
    let draft = app.editor.draft.as_ref().unwrap();
    assert!(draft.editing_id.is_none());
    assert_eq!(draft.source, ConnectionSource::SshConfig);
    assert_eq!(draft.batch_import_source, BatchImportSource::SshConfig);
    assert_eq!(draft.connection_method, ConnectionMethod::Openssh);
    assert!(!draft.ssh_config_path.trim().is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn ssh_import_validation_warnings_appear_inline_while_log_stays_collapsed() {
    let (mut app, _temp) = fixture();
    let locale = app.locale();
    assert!(app.program_log.collapsed);

    drop(app.update(Message::AddConnection));
    drop(app.update(Message::ConnectionSourceChanged(
        ConnectionSource::SshConfigBatch,
    )));
    app.editor.import_loading = false;
    drop(app.update(Message::ConnectionFieldChanged(
        ConnectionField::SshConfigPath,
        String::new(),
    )));
    drop(app.update(Message::LoadSshConfig));
    assert!(app.program_log.collapsed);
    assert_eq!(
        app.editor.notice.as_deref(),
        Some(locale.text(TextKey::SshConfigPathRequired))
    );

    drop(app.update(Message::SaveConnection));
    assert!(app.program_log.collapsed);
    assert_eq!(
        app.editor.notice.as_deref(),
        Some(locale.text(TextKey::LoadSshBeforeImport))
    );

    drop(app.update(Message::ConnectionFieldChanged(
        ConnectionField::SshConfigPath,
        "/tmp/demo-ssh-config".into(),
    )));
    assert!(app.editor.notice.is_none());
}

#[tokio::test(flavor = "multi_thread")]
async fn reorder_preserves_original_order_on_reentry_and_mode_switch() {
    let (mut app, _temp) = fixture();
    app.servers = ["a", "b", "c"]
        .into_iter()
        .map(|id| ServerConfig {
            id: id.into(),
            name: id.into(),
            host: format!("{id}.invalid"),
            user: "audit".into(),
            ..ServerConfig::default()
        })
        .collect();
    app.refresh_mount_targets();

    let order =
        |app: &App| -> Vec<String> { app.servers.iter().map(|server| server.id.clone()).collect() };

    drop(app.update(Message::ConnectionSortMenuChanged(
        ConnectionSortMenuAction::AdjustSavedOrder,
    )));
    assert_eq!(app.connection_list_mode, ConnectionListMode::Reorder);
    drop(app.update(Message::MoveConnection("c".into(), -1)));
    assert_eq!(order(&app), ["a", "c", "b"]);

    // Clicking "Adjust order" again must not overwrite the pre-reorder snapshot.
    drop(app.update(Message::ConnectionSortMenuChanged(
        ConnectionSortMenuAction::AdjustSavedOrder,
    )));
    assert_eq!(order(&app), ["a", "c", "b"]);
    assert_eq!(
        app.reorder_original.as_deref(),
        Some(&["a".to_owned(), "b".to_owned(), "c".to_owned()][..])
    );
    drop(app.update(Message::CancelConnectionOrder));
    assert_eq!(app.connection_list_mode, ConnectionListMode::Browse);
    assert_eq!(order(&app), ["a", "b", "c"]);

    // Switching directly to Batch or Tags restores the unsaved order cleanly.
    drop(app.update(Message::ConnectionListModeChanged(
        ConnectionListMode::Reorder,
    )));
    drop(app.update(Message::MoveConnection("c".into(), -1)));
    assert_eq!(order(&app), ["a", "c", "b"]);
    drop(app.update(Message::ConnectionListModeChanged(
        ConnectionListMode::Batch,
    )));
    assert_eq!(app.connection_list_mode, ConnectionListMode::Batch);
    assert_eq!(order(&app), ["a", "b", "c"]);
    assert!(app.reorder_original.is_none());
}

fn deliver_mount_observation(app: &mut App, id: &str, observation: MountObservation) {
    let request = begin_mount_read(id, &mut app.next_status_read, &mut app.status_reads);
    drop(app.update(Message::StatusesLoaded {
        policy: StatusPublishPolicy::Silent,
        generation: None,
        expected_status: None,
        results: vec![(id.to_owned(), request, observation)],
    }));
}

#[tokio::test(flavor = "multi_thread")]
async fn transfer_overview_never_reports_all_synced_when_another_mount_status_is_unreadable() {
    const SECOND_ID: &str = "unreadable-mount";

    let (mut app, _temp) = fixture();
    let locale = app.locale();
    app.servers.push(ServerConfig {
        id: SECOND_ID.into(),
        name: "Second connection".into(),
        host: "second.invalid".into(),
        user: "audit".into(),
        ..ServerConfig::default()
    });
    app.refresh_mount_targets();

    // Target A is confirmed synced after two consecutive idle polls.
    synced_twice(&mut app);

    // Target B was actively writing back, then its mount status probe failed.
    deliver_mount_observation(&mut app, SECOND_ID, Ok((MountStatus::Mounted, None)));
    observe_target(&mut app, SECOND_ID, Ok(snapshot(false)));
    deliver_mount_observation(&mut app, SECOND_ID, Err("probe failed".into()));

    assert_eq!(app.pending_transfer_counts(), (0, 1));
    let overview = ui::transfers::mount_transfer_overview(&app);
    assert_eq!(overview.mounted_count, 2);
    assert_eq!(overview.confirmed_synced_count, 1);
    assert_eq!(overview.unavailable_count, 1);
    assert!(!overview.all_confirmed_synced());
    assert!(overview.should_show_capsule());
    assert_eq!(overview.badge_count(), 1);
    assert_ne!(
        ui::transfers::center_overview_summary(&overview, locale),
        locale.text(TextKey::AllCloudSynced)
    );

    // Even if Target B previously confirmed synced, entering unreadable status invalidates
    // prior sync confirmation and rejects late in-flight replies from the old generation.
    deliver_mount_observation(&mut app, SECOND_ID, Ok((MountStatus::Mounted, None)));
    observe_target(&mut app, SECOND_ID, Ok(snapshot(true)));
    observe_target(&mut app, SECOND_ID, Ok(snapshot(true)));
    assert!(ui::transfers::mount_transfer_overview(&app).all_confirmed_synced());
    assert!(app.mount_feedback.synced(SECOND_ID));

    let stale_in_flight = app.mount_feedback.start_read(SECOND_ID);
    deliver_mount_observation(&mut app, SECOND_ID, Err("probe failed".into()));

    assert!(!app.mount_feedback.synced(SECOND_ID));
    let stale_unreadable = ui::transfers::mount_transfer_overview(&app);
    assert_eq!(stale_unreadable.unavailable_count, 1);
    assert!(!stale_unreadable.all_confirmed_synced());
    assert_ne!(
        ui::transfers::center_overview_summary(&stale_unreadable, locale),
        locale.text(TextKey::AllCloudSynced)
    );

    // A late reply from before the unreadable period must not restore sync while unreadable.
    drop(app.update(Message::TransfersLoaded(vec![(
        stale_in_flight.clone(),
        Ok(snapshot(true)),
    )])));
    assert!(!app.mount_feedback.synced(SECOND_ID));
    assert!(!ui::transfers::mount_transfer_overview(&app).all_confirmed_synced());

    // Recovering to Mounted must stay unconfirmed until two fresh consecutive idle polls pass,
    // and must keep rejecting the old in-flight reply even after a new poll generation starts.
    deliver_mount_observation(&mut app, SECOND_ID, Ok((MountStatus::Mounted, None)));
    assert!(!app.mount_feedback.synced(SECOND_ID));
    let just_recovered = ui::transfers::mount_transfer_overview(&app);
    assert_eq!(just_recovered.checking_count, 1);
    assert!(!just_recovered.all_confirmed_synced());
    assert_ne!(
        ui::transfers::center_overview_summary(&just_recovered, locale),
        locale.text(TextKey::AllCloudSynced)
    );

    drop(app.start_mount_operation(SECOND_ID.into(), MountOperation::Unmount));
    assert!(
        !app.busy.contains(SECOND_ID),
        "Recovery without fresh idle polls must prompt before unmount"
    );

    drop(app.update(Message::TransfersLoaded(vec![(
        stale_in_flight,
        Ok(snapshot(true)),
    )])));
    assert!(!app.mount_feedback.synced(SECOND_ID));
    assert!(!ui::transfers::mount_transfer_overview(&app).all_confirmed_synced());

    // First fresh idle poll after recovery still awaits confirmation.
    observe_target(&mut app, SECOND_ID, Ok(snapshot(true)));
    assert!(!app.mount_feedback.synced(SECOND_ID));
    let after_one_fresh = ui::transfers::mount_transfer_overview(&app);
    assert_eq!(after_one_fresh.awaiting_confirmation_count, 1);
    assert!(!after_one_fresh.all_confirmed_synced());
    assert_ne!(
        ui::transfers::center_overview_summary(&after_one_fresh, locale),
        locale.text(TextKey::AllCloudSynced)
    );

    // Second consecutive fresh idle poll rebuilds confirmed all-synced state.
    observe_target(&mut app, SECOND_ID, Ok(snapshot(true)));
    assert!(app.mount_feedback.synced(SECOND_ID));
    let recovered = ui::transfers::mount_transfer_overview(&app);
    assert!(recovered.all_confirmed_synced());
    assert!(!recovered.should_show_capsule());
    assert_eq!(
        ui::transfers::center_overview_summary(&recovered, locale),
        locale.text(TextKey::AllCloudSynced)
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn collapsed_program_log_surfaces_user_action_toasts_and_file_manager_status() {
    let (mut app, _temp) = fixture();
    let locale = app.locale();
    assert!(app.program_log.collapsed);
    assert!(app.ui.active_toast.is_none());

    // Initial background status load stays silent so app launch never flashes a toast.
    let request = begin_mount_read(ID, &mut app.next_status_read, &mut app.status_reads);
    drop(app.update(Message::StatusesLoaded {
        policy: StatusPublishPolicy::Initial,
        generation: None,
        expected_status: None,
        results: vec![(ID.into(), request, Ok((MountStatus::Unmounted, None)))],
    }));
    assert!(app.ui.active_toast.is_none());

    // Registering file-manager commands marks the card busy without flashing a transient toast,
    // then shows both the short registered state and a bottom floating toast upon completion.
    drop(app.update(Message::OpenSettings));
    drop(app.update(Message::RegisterFileManagerMenu));
    assert!(app.ui.file_manager_menu_busy);
    assert!(app.ui.active_toast.is_none());

    drop(app.update(Message::FileManagerMenuFinished(Ok(true))));
    assert!(!app.ui.file_manager_menu_busy);
    assert_eq!(app.ui.file_manager_menu_state, Some(true));
    let first_toast = app
        .ui
        .active_toast
        .clone()
        .expect("registration should show feedback toast");
    assert_eq!(first_toast.level, LogLevel::Info);
    assert_eq!(
        first_toast.message,
        locale.text(TextKey::FileManagerMenuRegistered)
    );
    drop(app.view(app.main_window));

    // Clicking again still advances toast id so repeated clicks stay responsive,
    // and stale dismiss timers cannot close a newer toast.
    drop(app.update(Message::FileManagerMenuFinished(Ok(true))));
    let second_toast = app
        .ui
        .active_toast
        .clone()
        .expect("repeat registration should refresh toast");
    assert!(second_toast.id > first_toast.id);
    drop(app.update(Message::Ui(ui::UiMessage::DismissToast(first_toast.id))));
    assert_eq!(app.ui.active_toast.as_ref(), Some(&second_toast));
    drop(app.update(Message::Ui(ui::UiMessage::DismissToast(second_toast.id))));
    assert!(app.ui.active_toast.is_none());

    // Removing commands flips inline status to removed and confirms via toast.
    drop(app.update(Message::FileManagerMenuFinished(Ok(false))));
    assert_eq!(app.ui.file_manager_menu_state, Some(false));
    let removed_toast = app
        .ui
        .active_toast
        .clone()
        .expect("removal should show feedback toast");
    assert_eq!(
        removed_toast.message,
        locale.text(TextKey::FileManagerMenuRemoved)
    );

    // Silent background update check does not override or flash a toast; manual up-to-date check does.
    drop(app.update(Message::Ui(ui::UiMessage::DismissToast(removed_toast.id))));
    let up_to_date = UpdateInfo {
        current_version: VERSION.into(),
        latest_version: VERSION.into(),
        release_name: String::new(),
        release_url: String::new(),
        body: String::new(),
        is_newer: false,
        expected_asset: String::new(),
        asset: None,
        trust_error: None,
    };
    drop(app.update(Message::UpdateChecked {
        manual: false,
        result: Ok(up_to_date.clone()),
    }));
    assert!(app.ui.active_toast.is_none());
    drop(app.update(Message::UpdateChecked {
        manual: true,
        result: Ok(up_to_date),
    }));
    assert!(
        app.ui
            .active_toast
            .as_ref()
            .is_some_and(|toast| toast.message.contains(VERSION))
    );

    // Opening the diagnostic log drawer clears the floating toast to avoid duplicate chrome.
    drop(app.update(Message::Ui(ui::UiMessage::ToggleDiagnosticLog)));
    assert!(!app.program_log.collapsed);
    assert!(app.ui.active_toast.is_none());
}

#[tokio::test(flavor = "multi_thread")]
async fn switching_new_connection_scenarios_resets_stale_fields_without_faking_sai_auth() {
    let (mut app, _temp) = fixture();
    drop(app.update(Message::AddConnection));
    drop(app.update(Message::ConnectionSourceChanged(
        ConnectionSource::SshConfig,
    )));
    let imported = ServerConfig {
        name: "imported-host".into(),
        host_alias: "imported-host".into(),
        host: "example.invalid".into(),
        user: "researcher".into(),
        port: "2222".into(),
        auth: AuthMethod::Key,
        key_file: "/tmp/demo-key".into(),
        connection_method: ConnectionMethod::Openssh,
        ssh_config_path: "/tmp/demo-ssh-config".into(),
        ..ServerConfig::default()
    };
    app.editor
        .draft
        .as_mut()
        .expect("draft")
        .apply_imported_server(&imported);

    // Switching from an imported SSH host to SAI must not inherit stale host/user fields
    // or jump straight to an authorized Step 3 state.
    drop(app.update(Message::ConnectionSourceChanged(
        ConnectionSource::SaiCluster,
    )));
    let draft = app.editor.draft.as_ref().expect("sai draft");
    assert_eq!(draft.source, ConnectionSource::SaiCluster);
    assert!(draft.user.is_empty());
    assert!(draft.name.is_empty());
    assert!(draft.host_alias.is_empty());
    assert!(draft.key_file.is_empty());
    assert!(!sai_setup::State::can_choose_directories(draft));
    drop(app.view(app.main_window));

    // Switching from SAI to Manual must start clean without leaking SAI host/port defaults.
    drop(app.update(Message::ConnectionSourceChanged(ConnectionSource::Manual)));
    let draft = app.editor.draft.as_ref().expect("manual draft");
    assert_eq!(draft.source, ConnectionSource::Manual);
    assert!(draft.host.is_empty());
    assert_eq!(draft.port, "22");

    // Re-selecting the active scenario preserves typed inputs.
    drop(app.update(Message::ConnectionFieldChanged(
        ConnectionField::Host,
        "manual.invalid".into(),
    )));
    drop(app.update(Message::ConnectionSourceChanged(ConnectionSource::Manual)));
    assert_eq!(
        app.editor.draft.as_ref().map(|d| d.host.as_str()),
        Some("manual.invalid")
    );

    // Editing an existing saved connection preserves its fields across source changes.
    drop(app.update(Message::CancelEditor));
    drop(app.update(Message::Edit(ID.into())));
    drop(app.update(Message::ConnectionSourceChanged(
        ConnectionSource::SaiCluster,
    )));
    let edited = app.editor.draft.as_ref().expect("edited draft");
    assert_eq!(edited.editing_id.as_deref(), Some(ID));
    assert_eq!(edited.user, "audit");
}
