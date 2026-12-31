#![recursion_limit = "256"]
#![windows_subsystem = "windows"]

use std::{
    any::TypeId,
    fmt::Debug,
    hash::Hash,
    io::{Read, Write},
    sync::Arc,
};

use common::{UI_FONT, set_structure, set_theme};
use deplace_core::{
    APP_HUMAN_NAME, APP_NAME, RestoreResult, SOCKET_NAME, state::ImportantPaths,
    structure::Structure, theme::Theme, try_restore,
};
use iced::{
    Font, Task, advanced::subscription::Recipe, font::Family, futures::stream, widget::Space,
    window,
};
use interprocess::local_socket::{
    GenericNamespaced, Listener, ListenerNonblockingMode, ListenerOptions, prelude::*,
};
use matrix_sdk::Client;
use tracing_subscriber::{EnvFilter, fmt, layer::SubscriberExt, util::SubscriberInitExt};
use tray_icon::{
    MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent,
    menu::{
        Menu, MenuEvent, MenuItem, PredefinedMenuItem,
        accelerator::{Accelerator, Code, Modifiers},
    },
};

use crate::modules::{
    authentification::{
        discovery::DiscoveryMessage, login::LoginMessage, verification::VerificationMessage,
    },
    home::HomeMessage,
    root::Root,
};

pub mod common;
pub mod components;
pub mod helpers;
pub mod modules;

/// The first mark, every other mark is timed against it.
static STARTUP_START: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();

/// Logs how long the start took up to this step, so the log shows where the
/// time between launching and the first screen goes.
pub fn startup_marker(step: &str) {
    let started = STARTUP_START.get_or_init(std::time::Instant::now);
    tracing::info!("Startup: {step} after {:?}", started.elapsed());
}

/// Time since this process was created. Logging only exists once `main` runs,
/// so this is the only way to see the start before that.
fn time_since_process_start() -> Option<std::time::Duration> {
    let pid = sysinfo::Pid::from_u32(std::process::id());
    let mut system = sysinfo::System::new().ok()?;

    system.refresh_processes(sysinfo::ProcessesToUpdate::Some(&[pid]), true);

    let started =
        std::time::UNIX_EPOCH + std::time::Duration::from_secs(system.process(pid)?.start_time());

    started.elapsed().ok()
}

#[derive(Debug, Clone)]
pub enum AppMessage {
    DoNothing,
    KeyboardEvent(iced::keyboard::Event),
    Start(window::Id),
    Discovery(DiscoveryMessage),
    Login(LoginMessage),
    Verification(VerificationMessage),
    Home(Box<HomeMessage>),
    Restored(RestoreResult),
    TabPressed {
        shift: bool,
    },
    GoToLoading,
    GoToLogin(Client),
    WindowClosed(window::Id),
    WindowOpened(window::Id),
    FocusRequest(FocusRequest),
    WindowFocus {
        focused: bool,
    },
    Tray(TrayAction),
    /// All ongoing calls were left, the app may now exit.
    Exit,
}

#[derive(Debug, Clone)]
pub enum TrayAction {
    Open,
    CloseWindow,
    Exit,
}

const TRAY_MENU_OPEN_ID: &str = "deplace-tray-open";
const TRAY_MENU_CLOSE_ID: &str = "deplace-tray-close";
const TRAY_MENU_EXIT_ID: &str = "deplace-tray-exit";

const ICON_PNG: &[u8] = include_bytes!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../assets/deplace_icon.png"
));

const ICON_SPEAKING_PNG: &[u8] = include_bytes!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../assets/deplace_icon_speaking.png"
));

const ICON_UNREAD_PNG: &[u8] = include_bytes!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../assets/deplace_icon_unread.png"
));

const ICON_SPEAKING_UNREAD_PNG: &[u8] = include_bytes!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../assets/deplace_icon_speaking_unread.png"
));

const NOTO_COLOR_EMOJI_FONT: &[u8] = include_bytes!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../assets/fonts/NotoColorEmoji-Regular.ttf"
));

// Bundled as the UI font (see components::UI_FONT) so regular text looks the
// same across platforms instead of falling back to each OS's sans-serif font.
const INTER_REGULAR_FONT: &[u8] = include_bytes!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../assets/fonts/Inter-Regular.ttf"
));
const INTER_BOLD_FONT: &[u8] = include_bytes!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../assets/fonts/Inter-Bold.ttf"
));
const INTER_ITALIC_FONT: &[u8] = include_bytes!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../assets/fonts/Inter-Italic.ttf"
));
const INTER_BOLD_ITALIC_FONT: &[u8] = include_bytes!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../assets/fonts/Inter-BoldItalic.ttf"
));

// Bundled as the monospace font (see MONO_FONT) so code blocks look the same
// across platforms instead of falling back to each OS's monospace font.
const JETBRAINS_MONO_REGULAR_FONT: &[u8] = include_bytes!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../assets/fonts/JetBrainsMono-Regular.ttf"
));
const JETBRAINS_MONO_BOLD_FONT: &[u8] = include_bytes!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../assets/fonts/JetBrainsMono-Bold.ttf"
));
const JETBRAINS_MONO_ITALIC_FONT: &[u8] = include_bytes!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../assets/fonts/JetBrainsMono-Italic.ttf"
));
const JETBRAINS_MONO_BOLD_ITALIC_FONT: &[u8] = include_bytes!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../assets/fonts/JetBrainsMono-BoldItalic.ttf"
));

/// Font used to render emoji, bundled so they look the same across platforms
/// instead of falling back to whatever color emoji font the OS ships (or none).
/// The font also carries plain glyphs for digits/space/#/* (keycap emoji
/// components); their advance widths were patched in the ttf asset to match
/// ordinary text metrics so this font can be used as a whole-span/default
/// font (e.g. the chat input) without distorting ordinary text.
const EMOJI_FONT: Font = Font {
    // Named distinctly from the upstream "Noto Color Emoji" family so this
    // bundled (and width-patched, see the ttf asset) copy can't lose a
    // fontdb family-name tie to an unpatched system-installed copy of the
    // same font (e.g. the `noto-fonts-emoji` package on Linux).
    family: Family::Name("DePlace Noto Color Emoji"),
    ..Font::DEFAULT
};

/// Monospace font used for code blocks/spans, bundled so they look the same
/// across platforms instead of falling back to each OS's monospace font.
const MONO_FONT: Font = Font {
    family: Family::Name("JetBrains Mono"),
    ..Font::MONOSPACE
};

pub const EMPTY_WIDGET: Option<Space> = None;

fn tray_icon_image(bytes: &[u8]) -> Result<image::RgbaImage, iced::Error> {
    let image = image::load_from_memory_with_format(bytes, image::ImageFormat::Png)
        .map_err(|e| iced::Error::WindowCreationFailed(Box::new(e)))?
        .resize(64, 64, image::imageops::FilterType::Lanczos3)
        .into_rgba8();

    Ok(image)
}

fn load_tray_icon(bytes: &[u8]) -> Result<tray_icon::Icon, iced::Error> {
    let image = tray_icon_image(bytes)?;
    let (w, h) = image.dimensions();
    tray_icon::Icon::from_rgba(image.into_raw(), w, h)
        .map_err(|e| iced::Error::WindowCreationFailed(Box::new(e)))
}

fn load_window_icon(bytes: &[u8]) -> Result<window::Icon, iced::Error> {
    iced::window::icon::from_file_data(bytes, Some(image::ImageFormat::Png))
        .map_err(|e| iced::Error::WindowCreationFailed(Box::new(e)))
}

fn main() -> iced::Result {
    rustls::crypto::ring::default_provider()
        .install_default()
        .expect("Could not install the rustls crypto provider");

    // Gstreamer's own diagnostics name the element that breaks a pipeline;
    // without this it only ever logs hard errors to stderr, which the log
    // file doesn't capture.
    if std::env::var("GST_DEBUG").is_err() {
        // SAFETY: single-threaded process start, before gstreamer spawns
        // anything that could read this variable.
        unsafe { std::env::set_var("GST_DEBUG", "2") };
    }

    let paths = match ImportantPaths::new() {
        Ok(p) => p,
        Err(e) => {
            eprintln!("Failed to create important paths: {e}");
            return Err(iced::Error::WindowCreationFailed(e.into()));
        }
    };

    if let Some(theme) = Theme::check_file(paths.theme_file.to_path_buf()) {
        set_theme(theme);
    }
    if let Some(structure) = Structure::check_file(paths.structure_file.to_path_buf()) {
        set_structure(structure);
    }

    let file_appender = tracing_appender::rolling::never(
        paths.log_dir.to_path_buf(),
        format!("{}.log", chrono::Local::now().format("%Y-%m-%d_%H-%M-%S")),
    );
    let (non_blocking_file, _guard) = tracing_appender::non_blocking(file_appender);

    let stdout_layer = fmt::layer()
        .with_writer(std::io::stdout)
        .with_ansi(true)
        .with_target(true)
        .with_file(true)
        .with_line_number(true);

    let file_layer = fmt::layer()
        .with_writer(non_blocking_file)
        .with_ansi(false)
        .with_target(true)
        .with_file(true)
        .with_line_number(true);

    let env_filter = EnvFilter::try_from_default_env().unwrap_or_else(|_| {
        EnvFilter::new(
            "warn,deplace_desktop=trace,deplace_core=trace,matrix_sdk::http_client=off,zbus=error",
        )
    });

    tracing_subscriber::registry()
        .with(env_filter)
        .with(stdout_layer)
        .with(file_layer)
        .init();

    startup_marker("process started");

    if let Some(age) = time_since_process_start() {
        tracing::info!(
            "Startup: {:.0} ms since this process was created",
            age.as_secs_f64() * 1000.0
        );
    }

    let default_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let payload = info.payload();
        let message = payload
            .downcast_ref::<&str>()
            .copied()
            .or_else(|| payload.downcast_ref::<String>().map(String::as_str))
            .unwrap_or("no panic message");
        let location = info.location().map_or_else(
            || "unknown location".to_string(),
            |location| format!("{}:{}", location.file(), location.line()),
        );

        tracing::error!("Panic at {location}: {message}");
        default_hook(info);
    }));

    // Convert socket identifier for interprocess
    let socket_name = match SOCKET_NAME.to_ns_name::<GenericNamespaced>() {
        Ok(name) => name,
        Err(e) => {
            tracing::error!("Failed to create socket name: {e}");
            return Err(iced::Error::WindowCreationFailed(Box::new(e)));
        }
    };

    // Try connecting to an existing instance
    if let Ok(mut stream) = LocalSocketStream::connect(socket_name.clone()) {
        tracing::info!("Another instance is already running. Sending focus signal.");
        if let Err(e) = stream.write_all(b"focus") {
            tracing::error!("Failed to send focus signal: {e}");
        }
        if let Err(e) = stream.flush() {
            tracing::error!("Failed to flush focus signal: {e}");
        }
        // Exit this secondary instance immediately
        return Ok(());
    }
    let listener = match ListenerOptions::new().name(socket_name).create_sync() {
        Ok(l) => Arc::new(l),
        Err(e) => {
            tracing::error!("Failed to bind local socket: {e}");
            return Err(iced::Error::WindowCreationFailed(Box::new(e)));
        }
    };
    if let Err(e) = listener.set_nonblocking(ListenerNonblockingMode::Accept) {
        tracing::warn!("Failed to set local socket listener non-blocking: {e}");
    }

    let icon = load_window_icon(ICON_PNG)?;

    // Swapped in while there are unread messages, so the window shows the dot
    let icon_unread = load_window_icon(ICON_UNREAD_PNG)?;

    let open = MenuItem::with_id(
        TRAY_MENU_OPEN_ID,
        "Open DePlace",
        true,
        Some(Accelerator::new(Modifiers::empty(), Code::KeyO)),
    );
    let close = MenuItem::with_id(
        TRAY_MENU_CLOSE_ID,
        "Close DePlace",
        true,
        Some(Accelerator::new(Modifiers::empty(), Code::KeyC)),
    );
    let exit = MenuItem::with_id(
        TRAY_MENU_EXIT_ID,
        "Exit DePlace",
        true,
        Some(Accelerator::new(Modifiers::empty(), Code::KeyQ)),
    );
    let menu = match Menu::with_items(&[&open, &close, &PredefinedMenuItem::separator(), &exit]) {
        Ok(menu) => menu,
        Err(e) => {
            tracing::error!("Failed to create system try menu: {e}");
            return Err(iced::Error::WindowCreationFailed(Box::new(e)));
        }
    };

    let tray_icon_normal = load_tray_icon(ICON_PNG)?;
    let tray_icon_mic_active = load_tray_icon(ICON_SPEAKING_PNG)?;
    let tray_icon_unread = load_tray_icon(ICON_UNREAD_PNG)?;
    let tray_icon_mic_active_unread = load_tray_icon(ICON_SPEAKING_UNREAD_PNG)?;

    let builder = TrayIconBuilder::new()
        .with_id(APP_NAME)
        .with_menu(Box::new(menu))
        .with_menu_on_left_click(true)
        .with_title(APP_HUMAN_NAME)
        .with_tooltip(APP_HUMAN_NAME)
        .with_icon(tray_icon_normal.clone());

    let tray = match builder.build() {
        Ok(tray) => tray,
        Err(e) => {
            tracing::warn!("Failed to build tray icon: {e}");
            return Err(iced::Error::WindowCreationFailed(Box::new(e)));
        }
    };

    startup_marker("iced starting");

    iced::daemon(
        move || {
            startup_marker("iced booted");

            let (_id, open_task) = window::open(window::Settings {
                maximized: true,
                icon: Some(icon.clone()),
                #[cfg(target_os = "linux")]
                platform_specific: window::settings::PlatformSpecific {
                    application_id: APP_NAME.to_string(),
                    ..Default::default()
                },
                #[cfg(not(target_os = "linux"))]
                platform_specific: Default::default(),
                ..Default::default()
            });

            let tasks = Task::batch([
                open_task.map(AppMessage::Start),
                Task::perform(try_restore(paths.clone()), AppMessage::Restored),
            ]);

            (
                Root::new(
                    paths.clone(),
                    listener.clone(),
                    tray.clone(),
                    tray_icon_normal.clone(),
                    tray_icon_mic_active.clone(),
                    tray_icon_unread.clone(),
                    tray_icon_mic_active_unread.clone(),
                    icon.clone(),
                    icon_unread.clone(),
                ),
                tasks,
            )
        },
        Root::update,
        Root::view,
    )
    .title(Root::title)
    .subscription(Root::subscription)
    .fonts([
        INTER_REGULAR_FONT,
        INTER_BOLD_FONT,
        INTER_ITALIC_FONT,
        INTER_BOLD_ITALIC_FONT,
        JETBRAINS_MONO_REGULAR_FONT,
        JETBRAINS_MONO_BOLD_FONT,
        JETBRAINS_MONO_ITALIC_FONT,
        JETBRAINS_MONO_BOLD_ITALIC_FONT,
        // Loaded, but intentionally not set as the default font: it only
        // carries emoji/digits/symbols, not general Latin text, so using it
        // as the default would just add a pointless fallback hop for
        // ordinary UI text.
        NOTO_COLOR_EMOJI_FONT,
    ])
    .default_font(UI_FONT)
    .run()
}

pub struct TrayMenuListener;

impl Recipe for TrayMenuListener {
    type Output = TrayAction;

    fn hash(&self, state: &mut iced::advanced::subscription::Hasher) {
        TypeId::of::<Self>().hash(state);
    }

    fn stream(
        self: Box<Self>,
        _input: iced::advanced::subscription::EventStream,
    ) -> iced::advanced::graphics::futures::BoxStream<Self::Output> {
        Box::pin(stream::unfold((), |_| async move {
            loop {
                let action = tokio::task::spawn_blocking(|| {
                    MenuEvent::receiver()
                        .recv_timeout(std::time::Duration::from_millis(250))
                        .ok()
                        .and_then(|event| match event.id().as_ref() {
                            TRAY_MENU_OPEN_ID => Some(TrayAction::Open),
                            TRAY_MENU_CLOSE_ID => Some(TrayAction::CloseWindow),
                            TRAY_MENU_EXIT_ID => Some(TrayAction::Exit),
                            _ => None,
                        })
                })
                .await
                .ok()?;

                if let Some(action) = action {
                    return Some((action, ()));
                }
            }
        }))
    }
}

pub struct TrayIconClickListener;

impl Recipe for TrayIconClickListener {
    type Output = TrayAction;

    fn hash(&self, state: &mut iced::advanced::subscription::Hasher) {
        TypeId::of::<Self>().hash(state);
    }

    fn stream(
        self: Box<Self>,
        _input: iced::advanced::subscription::EventStream,
    ) -> iced::advanced::graphics::futures::BoxStream<Self::Output> {
        Box::pin(stream::unfold((), |_| async move {
            loop {
                let action = tokio::task::spawn_blocking(|| {
                    TrayIconEvent::receiver()
                        .recv_timeout(std::time::Duration::from_millis(250))
                        .ok()
                        .and_then(|event| match event {
                            TrayIconEvent::Click {
                                button: MouseButton::Left,
                                button_state: MouseButtonState::Up,
                                ..
                            } => Some(TrayAction::Open),
                            _ => None,
                        })
                })
                .await
                .ok()?;

                if let Some(action) = action {
                    return Some((action, ()));
                }
            }
        }))
    }
}

struct SocketListener {
    listener: Arc<Listener>,
}

#[derive(Debug, Clone)]
pub struct FocusRequest;

impl Recipe for SocketListener {
    type Output = FocusRequest;

    fn hash(&self, state: &mut iced::advanced::subscription::Hasher) {
        TypeId::of::<Self>().hash(state);
    }

    fn stream(
        self: Box<Self>,
        _input: iced::advanced::subscription::EventStream,
    ) -> iced::advanced::graphics::futures::BoxStream<Self::Output> {
        Box::pin(stream::unfold(self.listener, |listener| async move {
            loop {
                let listener_clone = listener.clone();

                let (msg, returned_listener) = tokio::task::spawn_blocking(move || {
                    let msg = match listener_clone.incoming().next() {
                        Some(Ok(mut stream)) => {
                            let mut buf = [0u8; 5];
                            if stream.read_exact(&mut buf).is_ok() && &buf == b"focus" {
                                Some(FocusRequest)
                            } else {
                                None
                            }
                        }
                        Some(Err(e)) if e.kind() == std::io::ErrorKind::WouldBlock => {
                            std::thread::sleep(std::time::Duration::from_millis(100));
                            None
                        }
                        _ => None,
                    };

                    (msg, listener_clone)
                })
                .await
                .ok()?;

                if let Some(focus_request) = msg {
                    return Some((focus_request, returned_listener));
                }
            }
        }))
    }
}
