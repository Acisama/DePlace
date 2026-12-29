use deplace_core::state::ImportantPaths;
use iced::futures::StreamExt;
use macros::iced_cache;

use crate::common::*;
use crate::components::IcedWidget;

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

    important_paths: ImportantPaths,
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
            overview_expanded: false,
            important_paths: state.important_paths().clone(),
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
        }
    }

    fn view(&self) -> Element<'static, StorageSectionMessage> {
        let structure = structure();
        let theme = theme();

        w::container(render_subsection(
            "Overview",
            self.overview_expanded,
            StorageSectionMessage::ToggleOverview,
            theme,
            structure,
            w::text("dwa"),
        ))
        .padding(structure.gap)
        .boxed()
    }
}
