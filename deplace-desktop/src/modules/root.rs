use deplace_core::paths::ImportantPaths;
use deplace_core::{RestoreResult, state::AppState};
use iced::{advanced::subscription, widget::Shader, window};
use interprocess::local_socket::Listener;
use tray_icon::{Icon, TrayIcon};

use crate::{SocketListener, TrayAction, TrayIconClickListener, TrayMenuListener, common::*};

use crate::components::{MapElementExt, animation_clock, shader};
use crate::{
    AppMessage,
    modules::{
        authentification::{
            discovery::{Discovery, DiscoveryAction, DiscoveryMessage},
            login::{Login, LoginAction, LoginMessage},
            verification::{Verification, VerificationAction, VerificationMessage},
        },
        home::{Home, HomeAction, HomeMessage},
    },
};

/// Asks KWin to raise the window, as only KDE Wayland ignores a focus request.
#[cfg(target_os = "linux")]
fn raise_window() -> Task<AppMessage> {
    Task::perform(windowing::focus_window(), |()| AppMessage::DoNothing)
}

/// Other platforms focus the window through iced alone.
#[cfg(not(target_os = "linux"))]
fn raise_window() -> Task<AppMessage> {
    Task::none()
}

/// Whether any room has unread messages, which the icons show as a dot.
fn has_unread_rooms(state: &AppState) -> bool {
    state
        .room_store()
        .get_all_rooms()
        .iter()
        .any(|room| room.live().notification_counts().has_notifications())
}

/// Same as [`raise_window`], for a window that is still being created.
#[cfg(target_os = "linux")]
fn raise_window_after_open() -> Task<AppMessage> {
    Task::perform(windowing::focus_window_after_open(), |()| {
        AppMessage::DoNothing
    })
}

#[cfg(not(target_os = "linux"))]
fn raise_window_after_open() -> Task<AppMessage> {
    Task::none()
}

/// A window that comes back to the front should be ready to type in.
fn focus_chat_input() -> Task<AppMessage> {
    Task::done(AppMessage::Home(Box::new(HomeMessage::FocusInput)))
}

#[derive(Default, Hash)]
enum Screen {
    #[default]
    Loading,
    Discovery(Box<Discovery>),
    Login(Box<Login>),
    Verification(Box<Verification>),
    Home(Box<Home>),
}

impl Screen {
    /// Index fed to the loading shader's `u_state`/`u_prev_state` uniforms.
    fn state_index(&self) -> f32 {
        match self {
            Screen::Loading => 0.0,
            Screen::Discovery(_) => 1.0,
            Screen::Login(_) => 2.0,
            Screen::Verification(_) => 3.0,
            Screen::Home(_) => 4.0,
        }
    }

    fn view(&self) -> Element<'static, AppMessage> {
        match self {
            Screen::Loading => Space::new().boxed(),
            Screen::Discovery(discovery) => discovery.view().map_el(AppMessage::Discovery),
            Screen::Login(login) => login.view().map_el(AppMessage::Login),
            Screen::Verification(verification) => {
                verification.view().map_el(AppMessage::Verification)
            }
            Screen::Home(home) => home.view().map_el(|m| AppMessage::Home(Box::new(m))),
        }
    }
}

pub struct Root {
    paths: ImportantPaths,
    screen: Screen,
    loading: shader::LoadingIndicator,

    id: Option<window::Id>,
    /// Whether a window is being opened right now. Creating one takes a
    /// moment, and a second request during that time would open another.
    opening: bool,
    listener: Arc<Listener>,

    tray: TrayIcon,
    tray_icon_normal: Icon,
    tray_icon_mic_active: Icon,
    tray_icon_unread: Icon,
    tray_icon_mic_active_unread: Icon,
    /// Window icon without and with the unread dot.
    window_icon: window::Icon,
    window_icon_unread: window::Icon,
    /// Whether the tray icon is currently showing the mic-active badge, so
    /// we only call `set_icon` on actual transitions.
    tray_mic_active: bool,
    /// Whether the tray icon and the window icon are currently showing the
    /// unread dot.
    tray_unread: bool,
}

impl Root {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        paths: ImportantPaths,
        listener: Arc<Listener>,
        tray: TrayIcon,
        tray_icon_normal: Icon,
        tray_icon_mic_active: Icon,
        tray_icon_unread: Icon,
        tray_icon_mic_active_unread: Icon,
        window_icon: window::Icon,
        window_icon_unread: window::Icon,
    ) -> Self {
        Self {
            listener,
            id: None,
            opening: false,
            screen: Screen::default(),
            loading: shader::LoadingIndicator::default(),
            paths,
            tray,
            tray_icon_normal,
            tray_icon_mic_active,
            tray_icon_unread,
            tray_icon_mic_active_unread,
            window_icon,
            window_icon_unread,
            tray_mic_active: false,
            tray_unread: false,
        }
    }

    pub fn update(&mut self, message: AppMessage) -> Task<AppMessage> {
        self.loading.transition_to(self.screen.state_index());

        if let AppMessage::TabPressed { shift } = message {
            return if shift {
                w::operation::focus_previous()
            } else {
                w::operation::focus_next()
            };
        }

        if let AppMessage::FocusRequest(_) | AppMessage::Tray(TrayAction::Open) = message {
            tracing::debug!("Received focus request.");
            if let Some(id) = self.id {
                tracing::debug!("Window is open. Focusing Window.");
                return Task::batch([window::gain_focus(id), raise_window(), focus_chat_input()]);
            } else if self.opening {
                tracing::debug!("Window is still opening.");
                return Task::none();
            } else {
                tracing::debug!("Window is closed. Opening Window.");
                self.opening = true;
                return Task::batch([
                    window::open(window::Settings {
                        #[cfg(target_os = "linux")]
                        platform_specific: window::settings::PlatformSpecific {
                            application_id: APP_NAME.to_string(),
                            ..Default::default()
                        },
                        #[cfg(not(target_os = "linux"))]
                        platform_specific: Default::default(),
                        ..Default::default()
                    })
                    .1
                    .map(|_| AppMessage::DoNothing),
                    raise_window_after_open(),
                ]);
            }
        }

        if let AppMessage::Tray(TrayAction::CloseWindow) = message {
            tracing::debug!("Received tray close request.");
            if let Some(id) = self.id {
                return window::close(id);
            }
        }

        if let AppMessage::Tray(TrayAction::Exit) = message {
            tracing::debug!("Received tray exit request.");
            return self.quit();
        }

        if let AppMessage::Exit = message {
            return iced::exit();
        }

        if let AppMessage::WindowOpened(id) = message {
            tracing::debug!("Window opened.");
            self.opening = false;

            if self.id.is_none() {
                tracing::debug!("No window was open.");
                crate::startup_marker("window opened");
                self.id = Some(id)
            }

            // A window that just came back, from the tray or another launch,
            // should be ready to type in right away.
            return self
                .update_screen(AppMessage::Home(Box::new(HomeMessage::FocusInput)))
                .unwrap_or(Task::none());
        }

        if let AppMessage::Start(id) = message {
            self.id = Some(id)
        }

        if let AppMessage::WindowClosed(id) = message
            && self.id.is_some_and(|i| i == id)
        {
            tracing::info!("Closing window");
            self.id = None;

            // Closing the window only hides the app while it minimizes to the
            // tray, with that turned off the app ends here.
            if !self.minimizes_to_tray() {
                return self.quit();
            }

            // Nothing is on screen anymore, so a message in the open chat is
            // unseen and has to notify. iced sends no unfocus event for a
            // closed window, so without this it still counted as focused.
            if let Screen::Home(home) = &mut self.screen {
                home.set_frontend_focused(false);
            }
        }

        let task = self.update_screen(message).unwrap_or(Task::none());

        if let Screen::Home(home) = &self.screen {
            animation_clock::set_background(home.state().settings().background_shader.value());
        }

        task
    }

    /// Whether closing the window keeps the app running in the tray, which is
    /// what the setting says. Before the account is loaded it does.
    fn minimizes_to_tray(&self) -> bool {
        match &self.screen {
            Screen::Home(home) => home.state().settings().minimize_to_tray.value(),
            _ => true,
        }
    }

    /// Ends the app, which also leaves every ongoing call first, else our call
    /// memberships stay behind in the rooms and ghost us into calls.
    fn quit(&self) -> Task<AppMessage> {
        if let Screen::Home(home) = &self.screen {
            let state = home.state().clone();
            return Task::future(async move {
                state.call_registry().leave_all().await;
            })
            .map(|()| AppMessage::Exit);
        }
        iced::exit()
    }

    fn update_screen(&mut self, message: AppMessage) -> Option<Task<AppMessage>> {
        match message {
            AppMessage::WindowFocus { focused } if let Screen::Home(home) = &mut self.screen => {
                home.set_frontend_focused(focused);
                if focused {
                    // Let the open chat re-check whether it counts as read
                    // now that the window is focused and it will then set
                    // read markers based on this
                    self.update_screen(AppMessage::Home(Box::new(HomeMessage::WindowFocused)))
                } else {
                    None
                }
            }
            AppMessage::Home(msg) if let Screen::Home(home) = &mut self.screen => {
                // Reading, syncing and calls are the only things that change
                // what the icons have to show
                let icons_relevant = matches!(
                    *msg,
                    HomeMessage::CallTick | HomeMessage::SyncTick | HomeMessage::Chat { .. }
                );
                let action = home.update(*msg);
                let mut icon_task = None;

                if icons_relevant {
                    let unread = has_unread_rooms(home.state());
                    let speaking = home.state().call_registry().any_own_speaking();

                    if speaking != self.tray_mic_active || unread != self.tray_unread {
                        self.tray_mic_active = speaking;
                        self.tray_unread = unread;

                        let icon = match (speaking, unread) {
                            (true, true) => self.tray_icon_mic_active_unread.clone(),
                            (true, false) => self.tray_icon_mic_active.clone(),
                            (false, true) => self.tray_icon_unread.clone(),
                            (false, false) => self.tray_icon_normal.clone(),
                        };
                        if let Err(e) = self.tray.set_icon(Some(icon)) {
                            tracing::warn!("Failed to update tray icon: {e}");
                        }

                        if let Some(id) = self.id {
                            let icon = if unread {
                                self.window_icon_unread.clone()
                            } else {
                                self.window_icon.clone()
                            };
                            icon_task = Some(window::set_icon(id, icon));
                        }
                    }
                }

                let action_task = match action? {
                    HomeAction::Run(task) => Some(task.map(|_| AppMessage::DoNothing)),
                    HomeAction::Perform(task) => Some(task.map(|m| AppMessage::Home(Box::new(m)))),
                    HomeAction::LoadTimeline(task) => Some(task.map(|(room_id, message)| {
                        AppMessage::Home(Box::new(HomeMessage::Chat { room_id, message }))
                    })),
                    HomeAction::TimelineScroll {
                        room_id,
                        direction,
                        task,
                    } => Some(task.map(move |finished| {
                        let room_id = room_id.clone();
                        AppMessage::Home(Box::new(HomeMessage::TimelineScrollFinished {
                            room_id,
                            direction,
                            finished,
                        }))
                    })),
                    HomeAction::SetFullscreen(fullscreen) => self.id.map(|id| {
                        window::set_mode(
                            id,
                            if fullscreen {
                                window::Mode::Fullscreen
                            } else {
                                window::Mode::Windowed
                            },
                        )
                    }),
                };

                match (action_task, icon_task) {
                    (Some(action), Some(icon)) => Some(Task::batch([action, icon])),
                    (action, icon) => action.or(icon),
                }
            }
            AppMessage::Discovery(msg) if let Screen::Discovery(discovery) = &mut self.screen => {
                match discovery.update(msg)? {
                    DiscoveryAction::Run(task) => {
                        Some(task.map(|res| AppMessage::Discovery(DiscoveryMessage::from(res))))
                    }
                    DiscoveryAction::ClientSelected(client) => {
                        let (login, task) = Login::new(client, self.paths.clone());
                        self.screen = Screen::Login(Box::new(login));
                        Some(task.map(AppMessage::Login))
                    }
                }
            }
            AppMessage::Login(msg) if let Screen::Login(login) = &mut self.screen => {
                match login.update(msg)? {
                    LoginAction::Run(task) => {
                        Some(task.map(|res| AppMessage::Login(LoginMessage::from(res))))
                    }
                    LoginAction::BackToDiscovery(client) => {
                        let (discovery, task) = Discovery::from_client(client);
                        self.screen = Screen::Discovery(Box::new(discovery));
                        Some(task.map(AppMessage::Discovery))
                    }
                    LoginAction::LoginSuccess(state) => {
                        self.screen = Screen::Verification(Box::new(Verification::new(state)));
                        None
                    }
                }
            }
            AppMessage::Verification(msg)
                if let Screen::Verification(verification) = &mut self.screen =>
            {
                match verification.update(msg)? {
                    VerificationAction::Run(task) => Some(
                        task.map(|res| AppMessage::Verification(VerificationMessage::from(res))),
                    ),
                    VerificationAction::Success(state) => {
                        let (home, task) = Home::new(state);
                        self.screen = Screen::Home(Box::new(home));
                        Some(task.map(|m| AppMessage::Home(Box::new(m))))
                    }
                }
            }
            AppMessage::GoToLoading => {
                self.screen = Screen::Loading;
                None
            }
            AppMessage::GoToLogin(client) => {
                let (login, task) = Login::new(client, self.paths.clone());
                self.screen = Screen::Login(Box::new(login));
                Some(task.map(AppMessage::Login))
            }
            AppMessage::Restored(result) => {
                crate::startup_marker("restore result arrived");

                let task = match result {
                    RestoreResult::NeedsLogin(client) => {
                        let (login, task) = Login::new(client, self.paths.clone());
                        self.screen = Screen::Login(Box::new(login));
                        Some(task.map(AppMessage::Login))
                    }
                    RestoreResult::NoSession => {
                        let (discovery, task) = Discovery::new();
                        self.screen = Screen::Discovery(Box::new(discovery));
                        Some(task.map(|res| AppMessage::Discovery(DiscoveryMessage::from(res))))
                    }
                    RestoreResult::Success(state) => {
                        let (home, task) = Home::new(*state);
                        self.screen = Screen::Home(Box::new(home));
                        Some(task.map(|m| AppMessage::Home(Box::new(m))))
                    }
                };

                crate::startup_marker("first screen ready");
                task
            }
            AppMessage::KeyboardEvent(event) => {
                if let Screen::Home(home) = &mut self.screen {
                    match home.update(HomeMessage::KeyboardEvent(event))? {
                        HomeAction::Run(task) => Some(task.map(|_| AppMessage::DoNothing)),
                        HomeAction::Perform(task) => {
                            Some(task.map(|m| AppMessage::Home(Box::new(m))))
                        }
                        HomeAction::LoadTimeline(task) => Some(task.map(|(room_id, message)| {
                            AppMessage::Home(Box::new(HomeMessage::Chat { room_id, message }))
                        })),
                        HomeAction::TimelineScroll {
                            room_id,
                            direction,
                            task,
                        } => Some(task.map(move |finished| {
                            let room_id = room_id.clone();
                            AppMessage::Home(Box::new(HomeMessage::TimelineScrollFinished {
                                room_id,
                                direction,
                                finished,
                            }))
                        })),
                        HomeAction::SetFullscreen(fullscreen) => self.id.map(|id| {
                            window::set_mode(
                                id,
                                if fullscreen {
                                    window::Mode::Fullscreen
                                } else {
                                    window::Mode::Windowed
                                },
                            )
                        }),
                    }
                } else {
                    None
                }
            }
            _ => None,
        }
    }

    pub fn title(&self, _: window::Id) -> String {
        if let Screen::Home(home) = &self.screen {
            return home.title();
        }
        "DePlace".to_string()
    }

    pub fn subscription(&self) -> Subscription<AppMessage> {
        Subscription::batch([
            iced::keyboard::listen().filter_map(|event| {
                if matches!(event, iced::keyboard::Event::KeyPressed { .. }) {
                    Some(AppMessage::KeyboardEvent(event))
                } else {
                    None
                }
            }),
            iced::event::listen_with(|event, _, _| match event {
                iced::Event::Window(event) => match event {
                    iced::window::Event::Focused => Some(AppMessage::WindowFocus { focused: true }),
                    iced::window::Event::Unfocused => {
                        Some(AppMessage::WindowFocus { focused: false })
                    }
                    iced::window::Event::FileHovered(path) => {
                        Some(AppMessage::Home(Box::new(HomeMessage::FileHovered(path))))
                    }
                    iced::window::Event::FileDropped(path) => {
                        Some(AppMessage::Home(Box::new(HomeMessage::FileDropped(path))))
                    }
                    iced::window::Event::FilesHoveredLeft => {
                        Some(AppMessage::Home(Box::new(HomeMessage::FileHoverLeft)))
                    }
                    _ => None,
                },
                _ => None,
            }),
            iced::keyboard::listen().filter_map(|event| match event {
                iced::keyboard::Event::KeyPressed {
                    key: iced::keyboard::Key::Named(iced::keyboard::key::Named::Tab),
                    modifiers,
                    ..
                } => Some(AppMessage::TabPressed {
                    shift: modifiers.shift(),
                }),
                _ => None,
            }),
            window::close_events().map(AppMessage::WindowClosed),
            window::open_events().map(AppMessage::WindowOpened),
            subscription::from_recipe(SocketListener {
                listener: self.listener.clone(),
            })
            .map(AppMessage::FocusRequest),
            subscription::from_recipe(TrayMenuListener).map(AppMessage::Tray),
            subscription::from_recipe(TrayIconClickListener).map(AppMessage::Tray),
        ])
    }

    pub fn view(&self, _window: window::Id) -> Element<'_, AppMessage> {
        let background = Shader::new(self.loading).width(Fill).height(Fill);

        w::stack![background, lazy(&self.screen, |screen| screen.view()),].boxed()
    }
}
