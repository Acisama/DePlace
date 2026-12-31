use std::path::PathBuf;

use deplace_core::{formatting::format_bytes, settings::DataSizeUnit, state::ImportantPaths};
use iced::{Alignment, futures::StreamExt};
use macros::iced_cache;

use crate::components::IcedWidget;
use crate::{MONO_FONT, common::*};

use deplace_core::storage::{PathSize, path_size_steam};

use super::widgets::render_subsection;

#[derive(Debug, Clone, Default)]
pub enum StorageSectionMessage {
    #[default]
    None,
    ConfigSize(PathSize),
    CacheSize(PathSize),
    DataSize(PathSize),
    LogSize(PathSize),
    ToggleOverview,
    TogglePaths,
    OpenPath(Arc<PathBuf>),
}

pub enum StorageSectionAction {}

#[iced_cache(Clone, Debug)]
pub struct StorageSection {
    #[hash]
    config_size: PathSize,
    #[hash]
    cache_size: PathSize,
    #[hash]
    data_size: PathSize,
    #[hash]
    log_size: PathSize,

    #[hash]
    overview_expanded: bool,
    #[hash]
    paths_expanded: bool,

    important_paths: ImportantPaths,

    data_size_unit: Receiver<DataSizeUnit>,
}

impl ExtraHash for StorageSection {
    fn extra_hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.data_size_unit.borrow().hash(state);
    }
}

impl StorageSection {
    pub fn new(state: &AppState) -> (Self, Task<StorageSectionMessage>) {
        let important_paths = state.important_paths().clone();
        let task = Task::batch([
            Task::stream(
                path_size_steam(important_paths.config_dir.clone())
                    .map(StorageSectionMessage::ConfigSize),
            ),
            Task::stream(
                path_size_steam(important_paths.cache_dir.clone())
                    .map(StorageSectionMessage::CacheSize),
            ),
            Task::stream(
                path_size_steam(important_paths.data_dir.clone())
                    .map(StorageSectionMessage::DataSize),
            ),
            Task::stream(
                path_size_steam(important_paths.log_dir.clone())
                    .map(StorageSectionMessage::LogSize),
            ),
        ]);

        let view = Self {
            config_size: PathSize::default(),
            cache_size: PathSize::default(),
            data_size: PathSize::default(),
            log_size: PathSize::default(),

            overview_expanded: true,
            paths_expanded: true,

            important_paths: state.important_paths().clone(),
            data_size_unit: state.settings().watch_data_size_unit(),
        };
        (view, task)
    }
}

impl IcedWidget<StorageSectionMessage, StorageSectionAction> for StorageSection {
    fn update(&mut self, message: StorageSectionMessage) -> Option<StorageSectionAction> {
        match message {
            StorageSectionMessage::None => None,
            StorageSectionMessage::ConfigSize(size) => {
                self.config_size = size;
                None
            }
            StorageSectionMessage::CacheSize(size) => {
                self.cache_size = size;
                None
            }
            StorageSectionMessage::DataSize(size) => {
                self.data_size = size;
                None
            }
            StorageSectionMessage::LogSize(size) => {
                self.log_size = size;
                None
            }
            StorageSectionMessage::ToggleOverview => {
                self.overview_expanded = !self.overview_expanded;
                None
            }
            StorageSectionMessage::TogglePaths => {
                self.paths_expanded = !self.paths_expanded;
                None
            }
            StorageSectionMessage::OpenPath(path) => {
                if let Err(e) = open::that((*path).clone()) {
                    tracing::error!("Failed to open path: {e}");
                }
                None
            }
        }
    }

    fn view(&self) -> Element<'static, StorageSectionMessage> {
        let structure = structure();
        let theme = theme();

        let unit = *self.data_size_unit.borrow();

        let render_path =
            |name: &'static str, description: &'static str, path: Arc<PathBuf>, size: PathSize| {
                w::row![
                    themed_tooltip_text(
                        w::text(name)
                            .size(structure.font_size)
                            .color(theme.text.normal),
                        description,
                        structure,
                        theme,
                    ),
                    pan(w::text(path.to_string_lossy().to_string())
                        .size(structure.small_font_size)
                        .color(theme.text.dim)),
                    Space::new().width(Fill),
                    render_path_size(size, unit, theme, structure),
                    animated_button(w::text("Open folder").size(structure.font_size))
                        .style(ButtonStyle::from_color(
                            theme.accent,
                            structure.inner_border_radius,
                            theme,
                            structure
                        ))
                        .on_press(StorageSectionMessage::OpenPath(path.clone()))
                        .padding(one_and_half_padding(structure.small_gap))
                ]
                .spacing(structure.small_gap)
                .align_y(Alignment::Center)
            };

        w::container(
            w::column![
                render_subsection(
                    "Overview",
                    self.overview_expanded,
                    StorageSectionMessage::ToggleOverview,
                    theme,
                    structure,
                    w::text("dwa"),
                ),
                render_subsection(
                    "Paths",
                    self.paths_expanded,
                    StorageSectionMessage::TogglePaths,
                    theme,
                    structure,
                    w::column![
                        render_path(
                            "Config",
                            "The configuration directory, containing settings, keybinds and theme",
                            self.important_paths.config_dir.clone(),
                            self.config_size.clone()
                        ),
                        render_path(
                            "Cache",
                            "The cache directory, containing downloaded files and temporary data",
                            self.important_paths.cache_dir.clone(),
                            self.cache_size.clone()
                        ),
                        render_path(
                            "Data",
                            "The data directory, containing user data",
                            self.important_paths.data_dir.clone(),
                            self.data_size.clone()
                        ),
                        render_path(
                            "Logging",
                            "The log directory, containing application logs",
                            self.important_paths.log_dir.clone(),
                            self.log_size.clone()
                        ),
                    ]
                    .spacing(structure.small_gap),
                ),
            ]
            .spacing(structure.gap),
        )
        .padding(structure.small_gap)
        .boxed()
    }
}

fn render_path_size<'a, M: 'a>(
    size: PathSize,
    unit: DataSizeUnit,
    theme: Theme,
    structure: Structure,
) -> Element<'a, M> {
    match size {
        PathSize::Loading => themed_tooltip_text(
            spinner(
                "",
                structure.font_size,
                theme.text.normal,
                structure.border_thickness,
            ),
            "The folder size is still being calculated",
            structure,
            theme,
        )
        .boxed(),
        PathSize::Failed(err) => themed_tooltip_text(
            phosphor_icon(phosphor_svgs::icon::warning::FILL),
            (*err).clone(),
            structure,
            theme,
        )
        .boxed(),
        PathSize::Success(size) => {
            let size = format_bytes(size, unit);
            themed_tooltip_text(
                w::text(size.clone())
                    .size(structure.font_size)
                    .color(theme.text.dim)
                    .font(MONO_FONT),
                format!("This folder has a size of {size}"),
                structure,
                theme,
            )
            .boxed()
        }
    }
}
