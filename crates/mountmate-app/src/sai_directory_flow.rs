use crate::{i18n::Locale, sai_directory_open, sai_setup};
use iced::widget::{button, column, container, row, text};
use iced::{Element, Fill, Task};
use mountmate_core::{paths::AppPaths, sai_directory::SaiDirectory};
use mountmate_sai::{Client, Error, Login, Session};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

#[derive(Debug, Clone)]
pub(super) enum Message {
    LoginStarted(u64, Result<Box<(Client, Login)>, Error>),
    Authorized(u64, Result<Arc<Session>, Error>),
    BrowserOpened(u64, bool),
    Opened(u64, Result<(), sai_directory_open::OpenError>),
    Browser(u64),
    Cancel(u64),
    SignOut(u64),
    Dismiss(u64),
}

enum Phase {
    EditorLogin(u64),
    Starting,
    Authorizing(Box<Login>),
    Opening,
}

struct Request {
    directory: SaiDirectory,
    active: Arc<AtomicBool>,
    phase: Phase,
    signed_in: bool,
}

#[derive(Default)]
pub(super) struct State {
    generation: u64,
    session: Option<Arc<Session>>,
    request: Option<Request>,
    authorization: Option<iced::task::Handle>,
    browser_failed: bool,
    notice: Option<Result<(), String>>,
    workers: usize,
    exiting: bool,
}

impl State {
    pub(super) fn begin(
        &mut self,
        directory: SaiDirectory,
        paths: &AppPaths,
        editor_login: Option<u64>,
    ) -> Task<Message> {
        if self.exiting
            || self
                .request
                .as_ref()
                .is_some_and(|r| r.directory == directory)
        {
            return Task::none();
        }
        self.clear_request();
        self.request = Some(Request {
            directory,
            active: Arc::new(AtomicBool::new(true)),
            phase: editor_login.map_or(Phase::Starting, Phase::EditorLogin),
            signed_in: editor_login.is_some(),
        });
        if editor_login.is_some() {
            Task::none()
        } else if self.session.is_some() {
            self.open(paths)
        } else {
            self.sign_in()
        }
    }

    pub(super) fn remember(&mut self, session: Arc<Session>) {
        self.session = Some(session);
    }

    pub(super) fn editor_login(&self) -> Option<u64> {
        match self.request.as_ref().map(|request| &request.phase) {
            Some(Phase::EditorLogin(id)) => Some(*id),
            _ => None,
        }
    }

    pub(super) fn follow_editor(
        &mut self,
        editor: &sai_setup::State,
        paths: &AppPaths,
    ) -> Task<Message> {
        if let Some(id) = self.editor_login()
            && editor.pending_login() != Some(id)
        {
            if let Some(session) = editor.authorized_session(id) {
                self.remember(session);
                return self.open(paths);
            }
            // The original sign-in ended or was replaced; leave its feedback visible.
            self.clear_request();
        }
        Task::none()
    }

    pub(super) fn signing_out(&self, message: &Message) -> bool {
        matches!(message, Message::SignOut(id) if *id == self.generation)
    }

    pub(super) fn forget(&mut self) {
        self.clear_request();
        self.session = None;
    }

    fn clear_request(&mut self) {
        if let Some(request) = self.request.take() {
            request.active.store(false, Ordering::SeqCst);
        }
        if let Some(handle) = self.authorization.take() {
            handle.abort();
        }
        self.generation = self.generation.wrapping_add(1);
        self.browser_failed = false;
        self.notice = None;
    }

    pub(super) fn request_exit(&mut self) -> bool {
        self.forget();
        self.exiting = true;
        self.ready_to_exit()
    }

    pub(super) fn ready_to_exit(&self) -> bool {
        self.exiting && self.workers == 0
    }

    pub(super) fn cleanup_failed(message: &Message) -> bool {
        matches!(
            message,
            Message::Opened(_, Err(sai_directory_open::OpenError::Cleanup))
        )
    }

    fn sign_in(&mut self) -> Task<Message> {
        let Some(request) = self.request.as_mut() else {
            return Task::none();
        };
        request.signed_in = true;
        request.phase = Phase::Starting;
        self.session = None;
        let generation = self.generation;
        let (task, handle) = Task::perform(sai_setup::start_device_login(true), move |result| {
            Message::LoginStarted(generation, result)
        })
        .abortable();
        self.authorization = Some(handle.abort_on_drop());
        task
    }

    fn open(&mut self, paths: &AppPaths) -> Task<Message> {
        let (Some(request), Some(session)) = (self.request.as_mut(), self.session.clone()) else {
            return Task::none();
        };
        request.phase = Phase::Opening;
        // A superseded operation may still own a mount it must remove.
        if self.workers != 0 {
            return Task::none();
        }
        let generation = self.generation;
        self.workers += 1;
        Task::perform(
            sai_directory_open::open(
                session,
                request.directory.clone(),
                paths.clone(),
                crate::application_root(),
                request.active.clone(),
            ),
            move |result| Message::Opened(generation, result),
        )
    }

    fn finish(&mut self, result: Result<(), String>) {
        self.clear_request();
        self.notice = Some(result);
    }

    fn browser(&self, login: &Login) -> Task<Message> {
        let generation = self.generation;
        Task::perform(
            sai_setup::open_login_page(login.verification_url().into()),
            move |ok| Message::BrowserOpened(generation, ok),
        )
    }

    pub(super) fn update(
        &mut self,
        message: Message,
        paths: &AppPaths,
        locale: Locale,
    ) -> Task<Message> {
        match message {
            Message::LoginStarted(id, result) if id == self.generation => match result {
                Ok(started) => {
                    let (client, login) = *started;
                    let browser = self.browser(&login);
                    let Some(request) = self.request.as_mut() else {
                        return Task::none();
                    };
                    request.phase = Phase::Authorizing(Box::new(login.clone()));
                    let (poll, handle) = Task::perform(
                        sai_setup::finish_device_login(client, login),
                        move |result| Message::Authorized(id, result),
                    )
                    .abortable();
                    self.authorization = Some(handle.abort_on_drop());
                    return Task::batch([browser, poll]);
                }
                Err(error) => self.finish(Err(sai_setup::error_text(error, locale))),
            },
            Message::Authorized(id, result) if id == self.generation => {
                self.authorization = None;
                match result {
                    Ok(session) => {
                        self.remember(session);
                        return self.open(paths);
                    }
                    Err(error) => self.finish(Err(sai_setup::error_text(error, locale))),
                }
            }
            Message::Opened(id, result) => {
                self.workers -= 1;
                if id != self.generation {
                    if self
                        .request
                        .as_ref()
                        .is_some_and(|r| matches!(r.phase, Phase::Opening))
                    {
                        return self.open(paths);
                    }
                    return Task::none();
                }
                if matches!(result, Err(sai_directory_open::OpenError::SignedOut)) {
                    self.session = None;
                    if self.request.as_ref().is_some_and(|r| !r.signed_in) {
                        return self.sign_in();
                    }
                }
                self.finish(result.map_err(|error| error.message(locale)));
            }
            Message::Browser(id) if id == self.generation => {
                if let Some(Request {
                    phase: Phase::Authorizing(login),
                    ..
                }) = &self.request
                {
                    return self.browser(login);
                }
            }
            Message::BrowserOpened(id, ok) if id == self.generation => self.browser_failed = !ok,
            Message::Cancel(id) if id == self.generation => self.clear_request(),
            Message::SignOut(id) if id == self.generation => self.forget(),
            Message::Dismiss(id) if id == self.generation => self.notice = None,
            _ => {}
        }
        Task::none()
    }

    pub(super) fn view(&self, locale: Locale) -> Option<Element<'_, Message>> {
        let tr = |en, zh| if locale == Locale::English { en } else { zh };
        let mut content =
            column![text(tr("Open SAI directory", "打开 SAI 目录")).size(22)].spacing(14);
        let id = self.generation;
        if let Some(notice) = &self.notice {
            let detail = match notice {
                Ok(()) => tr("Directory opened.", "已打开目录。"),
                Err(error) => error.as_str(),
            };
            let mut actions =
                row![button(tr("Close", "关闭")).on_press(Message::Dismiss(id))].spacing(8);
            if self.session.is_some() {
                actions = actions.push(
                    button(tr("Sign out of SAI", "退出 SAI 登录")).on_press(Message::SignOut(id)),
                );
            }
            content = content.push(text(detail)).push(actions);
        } else {
            match &self.request.as_ref()?.phase {
                Phase::EditorLogin(_) => {
                    return Some(
                        row![
                            text(tr(
                                "Directory will open after sign-in.",
                                "登录后将打开目录。"
                            )),
                            button(tr("Cancel directory open", "取消打开"))
                                .on_press(Message::Cancel(id)),
                        ]
                        .spacing(12)
                        .padding(10)
                        .align_y(iced::Center)
                        .into(),
                    );
                }
                Phase::Starting => {
                    content = content.push(text(tr("Starting sign-in…", "正在发起登录…")))
                }
                Phase::Opening => {
                    content = content.push(text(tr("Opening directory…", "正在打开目录…")))
                }
                Phase::Authorizing(login) => {
                    content = content.push(text(tr(
                        "Sign in to SAI in your browser.",
                        "请在浏览器登录 SAI。",
                    )));
                    if self.browser_failed || !login.has_complete_verification_url() {
                        content = content
                            .push(text(login.manual_verification_url()))
                            .push(text(login.user_code()).size(22));
                    }
                    content = content.push(
                        button(tr("Open sign-in page", "打开登录页"))
                            .on_press(Message::Browser(id)),
                    );
                }
            }
            content = content.push(button(tr("Cancel", "取消")).on_press(Message::Cancel(id)));
        }
        Some(
            container(content.max_width(560))
                .padding(24)
                .center_x(Fill)
                .center_y(Fill)
                .into(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn directory(name: &str) -> SaiDirectory {
        SaiDirectory::from_uri(&format!(
            "ssh-mountmate://open?site=example&root={}&subpath={name}",
            "a".repeat(64)
        ))
        .unwrap()
    }

    #[test]
    fn replacement_cancels_old_authorization_and_ignores_stale_ui_messages() {
        let paths = AppPaths::discover();
        let mut flow = State::default();
        let first = directory("first");
        let _ = flow.begin(first.clone(), &paths, None);
        let old = flow.generation;
        let fence = flow.request.as_ref().unwrap().active.clone();
        let _ = flow.begin(first, &paths, None);
        assert_eq!(flow.generation, old);
        let _ = flow.begin(directory("second"), &paths, None);
        assert!(!fence.load(Ordering::SeqCst));
        let _ = flow.update(Message::Cancel(old), &paths, Locale::English);
        let _ = flow.update(
            Message::Authorized(old, Err(Error::Denied)),
            &paths,
            Locale::English,
        );
        assert_eq!(
            flow.request.as_ref().unwrap().directory,
            directory("second")
        );
        assert!(flow.authorization.is_some());
        let _ = flow.update(Message::Cancel(flow.generation), &paths, Locale::English);
        assert!(flow.request.is_none() && flow.authorization.is_none() && flow.session.is_none());
    }

    #[test]
    fn directory_waits_for_the_original_editor_sign_in() {
        let paths = AppPaths::discover();
        let draft = mountmate_core::connection::ConnectionDraft::default();
        let mut editor = sai_setup::State::default();
        let _ = editor.update(
            sai_setup::Message::Start,
            &paths.data_dir,
            Locale::English,
            &draft,
        );
        let attempt = editor.pending_login().unwrap();
        let mut flow = State::default();
        let _ = flow.begin(directory("one"), &paths, Some(attempt));
        let _ = flow.begin(directory("two"), &paths, Some(attempt));
        let _ = flow.follow_editor(&editor, &paths);
        assert_eq!(flow.editor_login(), Some(attempt));
        assert_eq!(flow.request.as_ref().unwrap().directory, directory("two"));
        assert!(flow.authorization.is_none());
        let _ = flow.update(Message::Cancel(flow.generation), &paths, Locale::English);
        assert!(flow.request.is_none());
        assert_eq!(editor.pending_login(), Some(attempt));

        let _ = flow.begin(directory("three"), &paths, editor.pending_login());
        editor.reset();
        let _ = editor.update(
            sai_setup::Message::Start,
            &paths.data_dir,
            Locale::English,
            &draft,
        );
        let _ = flow.follow_editor(&editor, &paths);
        assert!(editor.pending_login().is_some_and(|id| id != attempt));
        assert!(flow.request.is_none());
    }

    #[test]
    fn an_expired_cached_session_prompts_only_once_for_this_request() {
        let paths = AppPaths::discover();
        let mut flow = State {
            request: Some(Request {
                directory: directory("expired"),
                active: Arc::new(AtomicBool::new(true)),
                phase: Phase::Opening,
                signed_in: false,
            }),
            workers: 1,
            ..Default::default()
        };
        let id = flow.generation;
        let expired = || Message::Opened(id, Err(sai_directory_open::OpenError::SignedOut));
        let _ = flow.update(expired(), &paths, Locale::English);
        assert!(
            flow.request
                .as_ref()
                .is_some_and(|request| request.signed_in)
        );
        assert!(flow.authorization.is_some());

        // A failure after the resumed attempt must end the original request.
        flow.workers = 1;
        let _ = flow.update(expired(), &paths, Locale::English);
        assert!(flow.request.is_none() && flow.authorization.is_none());
        assert!(matches!(flow.notice, Some(Err(_))));
    }

    #[test]
    fn exit_waits_for_started_directory_work_to_return() {
        let paths = AppPaths::discover();
        let mut flow = State::default();
        let _ = flow.begin(directory("one"), &paths, None);
        let id = flow.generation;
        let active = flow.request.as_ref().unwrap().active.clone();
        flow.workers = 1;
        assert!(!flow.request_exit());
        assert!(!active.load(Ordering::SeqCst));
        let _ = flow.begin(directory("two"), &paths, None);
        assert!(flow.request.is_none());
        let _ = flow.update(
            Message::Opened(id, Err(sai_directory_open::OpenError::Cancelled)),
            &paths,
            Locale::English,
        );
        assert!(flow.ready_to_exit());
    }
}
