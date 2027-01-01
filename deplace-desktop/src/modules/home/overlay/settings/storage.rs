use std::path::PathBuf;

use deplace_core::paths::PathType;
use deplace_core::{formatting::format_bytes, settings::DataSizeUnit};
use iced::{Alignment, futures::StreamExt};
use macros::iced_cache;

use crate::components::IcedWidget;
use crate::components::pie_chart::pie_chart;
use crate::{MONO_FONT, common::*};

use deplace_core::storage::{PathSize, path_size_steam};

#[derive(Debug, Clone, Default)]
pub enum StorageSectionMessage {
    #[default]
    None,

    ConfigSize(PathSize),
    CacheSize(PathSize),
    DataSize(PathSize),
    LogSize(PathSize),

    ConfigHovered(bool),
    CacheHovered(bool),
    DataHovered(bool),
    LogHovered(bool),

    OpenPath(Arc<PathBuf>),
}

pub enum StorageSectionAction {}

#[iced_cache(Clone, Debug)]
pub struct StorageSection {
    #[hash]
    config_size: PieChartPath,
    #[hash]
    cache_size: PieChartPath,
    #[hash]
    data_size: PieChartPath,
    #[hash]
    log_size: PieChartPath,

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
            config_size: PieChartPath::new(important_paths.config_dir.clone(), PathType::Config),
            cache_size: PieChartPath::new(important_paths.cache_dir.clone(), PathType::Cache),
            data_size: PieChartPath::new(important_paths.data_dir.clone(), PathType::Data),
            log_size: PieChartPath::new(important_paths.log_dir.clone(), PathType::Log),

            data_size_unit: state.settings().watch_data_size_unit(),
        };
        (view, task)
    }

    fn paths(&self, theme: Theme) -> [(Color, PieChartPath); 4] {
        [
            (theme.colors.purple.into(), self.config_size.clone()),
            (theme.colors.yellow.into(), self.cache_size.clone()),
            (theme.colors.red.into(), self.data_size.clone()),
            (theme.colors.green.into(), self.log_size.clone()),
        ]
    }
}

#[derive(Clone, Debug)]
struct PieChartPath {
    path: Arc<PathBuf>,
    size: PathSize,
    hovered: bool,
    kind: PathType,
}

impl Hash for PieChartPath {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.size.hash(state);
        self.path.hash(state);
        self.hovered.hash(state);
    }
}

impl PieChartPath {
    fn new(path: Arc<PathBuf>, kind: PathType) -> Self {
        Self {
            path,
            size: PathSize::default(),
            hovered: false,
            kind,
        }
    }

    fn size(&self) -> f32 {
        match self.size {
            PathSize::Loading | PathSize::Failed(_) => 0.0,
            PathSize::Success(size) => size as f32,
        }
    }

    fn press_message(&self) -> StorageSectionMessage {
        StorageSectionMessage::OpenPath(self.path.clone())
    }

    fn name(&self) -> String {
        self.kind.name().to_string()
    }

    fn hover_enter_message(&self) -> StorageSectionMessage {
        match self.kind {
            PathType::Config => StorageSectionMessage::ConfigHovered(true),
            PathType::Cache => StorageSectionMessage::CacheHovered(true),
            PathType::Data => StorageSectionMessage::DataHovered(true),
            _ => StorageSectionMessage::LogHovered(true),
        }
    }

    fn hover_exit_message(&self) -> StorageSectionMessage {
        match self.kind {
            PathType::Config => StorageSectionMessage::ConfigHovered(false),
            PathType::Cache => StorageSectionMessage::CacheHovered(false),
            PathType::Data => StorageSectionMessage::DataHovered(false),
            _ => StorageSectionMessage::LogHovered(false),
        }
    }

    fn render(
        &self,
        unit: DataSizeUnit,
        theme: Theme,
        structure: Structure,
        color: Color,
    ) -> Element<'static, StorageSectionMessage> {
        let is_hovered = self.hovered;
        w::container(
            w::row![
                themed_tooltip_text(
                    w::text(self.name()).size(structure.font_size).color(color),
                    self.kind.description(),
                    structure,
                    theme,
                ),
                pan(w::text(self.path.to_string_lossy().to_string())
                    .size(structure.small_font_size)
                    .color(theme.text.dim)),
                Space::new().width(Fill),
                render_path_size(self.size.clone(), unit, theme, structure),
                animated_button(w::text("Open folder").size(structure.font_size))
                    .style(ButtonStyle::from_color(
                        theme.accent,
                        structure.semi_small_border_radius(),
                        theme,
                        structure
                    ))
                    .on_press(StorageSectionMessage::OpenPath(self.path.clone()))
                    .padding(one_and_half_padding(structure.small_gap))
            ]
            .spacing(structure.small_gap)
            .align_y(Alignment::Center),
        )
        .style(move |_| {
            ContainerStyle::default().border(
                border::rounded(structure.inner_border_radius)
                    .width(structure.border_thickness)
                    .color(if is_hovered {
                        color
                    } else {
                        Color::TRANSPARENT
                    }),
            )
        })
        .padding(structure.small_gap / 2.0)
        .boxed()
    }
}

impl IcedWidget<StorageSectionMessage, StorageSectionAction> for StorageSection {
    fn update(&mut self, message: StorageSectionMessage) -> Option<StorageSectionAction> {
        match message {
            StorageSectionMessage::None => None,
            StorageSectionMessage::ConfigSize(size) => {
                self.config_size.size = size;
                None
            }
            StorageSectionMessage::CacheSize(size) => {
                self.cache_size.size = size;
                None
            }
            StorageSectionMessage::DataSize(size) => {
                self.data_size.size = size;
                None
            }
            StorageSectionMessage::LogSize(size) => {
                self.log_size.size = size;
                None
            }
            StorageSectionMessage::ConfigHovered(hovered) => {
                self.config_size.hovered = hovered;
                None
            }
            StorageSectionMessage::CacheHovered(hovered) => {
                self.cache_size.hovered = hovered;
                None
            }
            StorageSectionMessage::DataHovered(hovered) => {
                self.data_size.hovered = hovered;
                None
            }
            StorageSectionMessage::LogHovered(hovered) => {
                self.log_size.hovered = hovered;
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

        let paths = self.paths(theme);

        w::container(
            w::column![
                Element::from(
                    pie_chart(paths.to_vec())
                        .text_size(structure.font_size)
                        .hover_border_width(structure.divider_width)
                        .gap(structure.border_thickness)
                        .hover_color(theme.accent)
                        .amount(|(_, p)| p.size())
                        .color(|(c, _)| *c)
                        .name(|(_, p)| p.name())
                        .on_press(|(_, p)| p.press_message())
                        .on_hover(|(_, p)| p.hover_enter_message())
                        .on_exit(|(_, p)| p.hover_exit_message())
                        .height(200.0),
                ),
                w::Column::with_children(
                    paths
                        .iter()
                        .map(|(color, p)| p.render(unit, theme, structure, *color))
                )
                .spacing(structure.divider_width)
            ]
            .spacing(structure.gap),
        )
        .padding(structure.gap)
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
