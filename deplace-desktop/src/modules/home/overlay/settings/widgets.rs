use crate::{common::*, components::PushElement, modules::home::HELP_ICON};
use deplace_core::settings::{EnumSetPresets, EnumVariants, MatrixSettingField};
use enumset::{EnumSet, EnumSetType};
use iced::{Alignment, Length};
use serde::{Serialize, de::DeserializeOwned};
use tokio::sync::watch;

pub trait ToggleCloudExt {
    fn toggle_cloud(field_name: &'static str, uses_cloud: bool) -> Self;
}

pub trait SettingWidget:
    Sized + Clone + PartialEq + std::hash::Hash + Serialize + DeserializeOwned + Send + Sync + 'static
{
    fn render<Message: Clone + ToggleCloudExt + 'static + Default>(
        field: &MatrixSettingField<Self>,
        theme: Theme,
        structure: Structure,
        on_change: impl Fn(Self) -> Message + 'static,
    ) -> Element<'static, Message>;
}

impl SettingWidget for bool {
    fn render<Message: Clone + ToggleCloudExt + 'static + Default>(
        field: &MatrixSettingField<bool>,
        theme: Theme,
        structure: Structure,
        on_change: impl Fn(bool) -> Message + 'static,
    ) -> Element<'static, Message> {
        let checked = field.value();

        let switch = w::mouse_area(
            sweeten::widget::toggler(checked)
                .on_toggle(on_change)
                .size(structure.settings.checkbox_height)
                .style(move |_, status| {
                    let is_toggled = match status {
                        sweeten::widget::toggler::Status::Active { is_toggled }
                        | sweeten::widget::toggler::Status::Hovered { is_toggled }
                        | sweeten::widget::toggler::Status::Disabled { is_toggled } => is_toggled,
                    };

                    sweeten::widget::toggler::Style {
                        background: if is_toggled {
                            theme.colors.success.into()
                        } else {
                            theme.text.muted.into()
                        },
                        background_border_width: structure.border_thickness,
                        background_border_color: theme.border.into(),
                        foreground: theme.solid_bg.into(),
                        foreground_border_width: 0.0,
                        foreground_border_color: Color::TRANSPARENT,
                        text_color: None,
                        border_radius: None,
                        padding_ratio: 0.1,
                    }
                }),
        )
        .interaction(Interaction::Pointer);

        setting_row(field, theme, structure, switch, EMPTY_WIDGET)
    }
}

fn render_dropdown<T, Message>(
    field: &MatrixSettingField<T>,
    theme: Theme,
    structure: Structure,
    on_change: impl Fn(T) -> Message + 'static,
) -> Element<'static, Message>
where
    T: EnumVariants + Clone + PartialEq + Serialize + DeserializeOwned + Send + Sync + 'static,
    Message: Clone + ToggleCloudExt + 'static,
{
    let variants: Vec<(T, &'static str)> = T::all_variants().collect();
    let value = field.value();
    let current = variants
        .iter()
        .find(|(v, _)| v == &value)
        .cloned()
        .unwrap_or((value, ""));

    let dropdown = w::pick_list(Some(current), variants, |(_, label): &(T, &'static str)| {
        (*label).into()
    })
    .on_select(move |(value, _)| on_change(value))
    .width(structure.settings.dropdown_width)
    .text_size(structure.font_size)
    .style(move |_: &iced::Theme, status| w::pick_list::Style {
        text_color: theme.text.normal.into(),
        placeholder_color: theme.text.dim.into(),
        handle_color: theme.text.dim.into(),
        background: theme.solid_bg.into(),
        border: Border {
            color: if matches!(status, w::pick_list::Status::Opened { .. }) {
                theme.accent.into()
            } else {
                theme.border.into()
            },
            width: structure.border_thickness,
            radius: structure.semi_large_border_radius().into(),
        },
    })
    .menu_style(move |_| w::overlay::menu::Style {
        background: theme.solid_bg.into(),
        border: Border {
            color: theme.border.into(),
            width: structure.border_thickness,
            radius: structure.semi_large_border_radius().into(),
        },
        text_color: theme.text.dim.into(),
        selected_text_color: theme.text.normal.into(),
        selected_background: theme.solid_hover_bg.into(),
        shadow: Default::default(),
    });

    setting_row(field, theme, structure, dropdown, EMPTY_WIDGET)
}

macro_rules! impl_dropdown_widget {
    ($($ty:ty),* $(,)?) => {
        $(
            impl SettingWidget for $ty {
                fn render<Message: Clone + ToggleCloudExt + 'static>(
                    field: &MatrixSettingField<$ty>,
                    theme: Theme,
                    structure: Structure,
                    on_change: impl Fn($ty) -> Message + 'static,
                ) -> Element<'static, Message> {
                    render_dropdown(field, theme, structure, on_change)
                }
            }
        )*
    };
}

impl_dropdown_widget!(
    deplace_core::settings::BackgroundShader,
    deplace_core::settings::HourFormat,
    deplace_core::settings::DateFormat,
    deplace_core::settings::DayOfWeek,
    deplace_core::settings::DataSizeUnit,
    deplace_core::settings::NameDecoration,
    chrono_tz::Tz,
);

impl<T> SettingWidget for EnumSet<T>
where
    T: EnumSetType + EnumVariants + EnumSetPresets + 'static,
    EnumSet<T>: Clone + PartialEq + Serialize + DeserializeOwned + Send + Sync + 'static,
{
    fn render<Message: Clone + ToggleCloudExt + 'static>(
        field: &MatrixSettingField<EnumSet<T>>,
        theme: Theme,
        structure: Structure,
        on_change: impl Fn(EnumSet<T>) -> Message + 'static,
    ) -> Element<'static, Message> {
        let mut variants: Vec<(T, &'static str)> = T::all_variants().collect();
        variants.sort_by_key(|(_, label)| *label);
        let active_value = field.value();

        let bg_color = move |is_active| {
            if is_active {
                theme.colors.success.set_alpha(0.1)
            } else {
                theme.background
            }
        };

        let row_content = w::Row::with_children(T::SECTIONS.iter().map(|(name, desc, val)| {
            let is_active = val == &active_value;

            themed_tooltip_text(
                animated_button(
                    w::text::<iced::Theme>(*name)
                        .size(structure.small_font_size)
                        .center(),
                )
                .style(
                    ButtonStyle::default()
                        .text_colors(
                            if is_active {
                                theme.colors.success
                            } else {
                                theme.text.dim
                            },
                            theme.text.normal,
                        )
                        .both_backgrounds(Some(bg_color(is_active)))
                        .normal_border_on_hover(
                            border::width(structure.border_thickness)
                                .rounded(structure.semi_large_border_radius())
                                .color(if is_active {
                                    theme.colors.success
                                } else {
                                    theme.border
                                }),
                            |border| border.color(theme.accent),
                        ),
                )
                .on_press(on_change(*val))
                .padding(one_and_half_padding(structure.small_gap)),
                *desc,
                structure,
                theme,
            )
        }))
        .width(Fill)
        .spacing(structure.small_gap);

        let chips = variants.into_iter().map(|(variant, label)| {
            let is_active = active_value.contains(variant);
            let mut new_value = active_value;
            if is_active {
                new_value.remove(variant);
            } else {
                new_value.insert(variant);
            }

            animated_button(
                w::text::<iced::Theme>(label)
                    .size(structure.font_size)
                    .center(),
            )
            .padding(structure.small_gap)
            .on_press(on_change(new_value))
            .style(
                ButtonStyle::default()
                    .text_colors(
                        if is_active {
                            theme.colors.success
                        } else {
                            theme.text.dim
                        },
                        theme.text.normal,
                    )
                    .both_backgrounds(Some(bg_color(is_active)))
                    .normal_border_on_hover(
                        border::width(structure.border_thickness)
                            .rounded(structure.semi_large_border_radius())
                            .color(if is_active {
                                theme.colors.success
                            } else {
                                theme.border
                            }),
                        |border| border.color(theme.accent),
                    ),
            )
        });

        let grid = w::grid(chips)
            .spacing(structure.small_gap)
            .columns(5)
            .height(Length::Shrink);

        setting_row(field, theme, structure, row_content, Some(grid))
    }
}

fn cloud_button<Message: 'static + Clone + ToggleCloudExt>(
    field_name: &'static str,
    uses_cloud: &Option<watch::Sender<bool>>,
    theme: Theme,
    structure: Structure,
) -> Element<'static, Message> {
    let current = uses_cloud.as_ref().map(|b| *b.borrow());

    let (icon, color, hover_color, tooltip) = match current {
        Some(true) => (
            phosphor_svgs::icon::cloud::REGULAR,
            theme.accent,
            Some(theme.text.normal),
            "This setting is synced across all devices",
        ),
        Some(false) => (
            phosphor_svgs::icon::cloud_slash::REGULAR,
            theme.text.dim,
            Some(theme.text.normal),
            "This setting is not synced across all devices",
        ),
        None => (
            phosphor_svgs::icon::cloud_slash::REGULAR,
            theme.text.muted,
            Some(theme.text.muted),
            "This setting cannot be synced across all devices",
        ),
    };

    themed_tooltip_text(
        animated_button(phosphor_icon(icon).size(structure.font_size * 1.2))
            .style(ButtonStyle::default().text_colors(color, hover_color.unwrap_or(color)))
            .on_press_maybe(current.map(|is_synced| Message::toggle_cloud(field_name, !is_synced))),
        tooltip,
        structure,
        theme,
    )
    .boxed()
}

fn setting_row<T, Message, RowContent, ExtraContent>(
    field: &MatrixSettingField<T>,
    theme: Theme,
    structure: Structure,
    row_content: RowContent,
    extra_content: Option<ExtraContent>,
) -> Element<'static, Message>
where
    Message: 'static + Clone + ToggleCloudExt,
    RowContent: DePlaceWidget<Message> + 'static,
    ExtraContent: DePlaceWidget<Message> + 'static,
{
    let cloud_button = cloud_button(field.local_name, &field.uses_cloud, theme, structure);
    let text = themed_tooltip_text(
        w::row![
            w::text(field.human_readable)
                .color(theme.text.normal)
                .size(structure.font_size),
            phosphor_icon(HELP_ICON)
                .size(structure.font_size)
                .color(theme.text.dim)
        ]
        .spacing(structure.small_gap / 2.0)
        .align_y(Alignment::Center),
        field.description,
        structure,
        theme,
    );

    let row = w::row![text, Space::new().width(Fill), row_content, cloud_button]
        .align_y(Alignment::Center)
        .spacing(structure.small_gap);

    let content: Element<'static, Message> = if let Some(extra_content) = extra_content {
        w::column![row, extra_content]
            .spacing(structure.small_gap)
            .boxed()
    } else {
        row.boxed()
    };

    w::container(content)
        .width(Fill)
        .padding(padding::vertical(structure.small_gap / 2.0))
        .boxed()
}

pub fn render_subsection<Message: Clone + 'static>(
    title: &'static str,
    expanded: bool,
    toggle: Message,
    theme: Theme,
    structure: Structure,
    content: impl DePlaceWidget<Message> + 'static,
) -> Element<'static, Message> {
    let header = animated_button(
        w::row![
            weighted_text(title, Weight::Bold)
                .size(structure.font_size * 1.1)
                .color(theme.text.normal),
            w::container("")
                .width(Fill)
                .height(structure.divider_width)
                .style(move |_| ContainerStyle {
                    background: Some(theme.border.into()),
                    border: border::rounded(structure.divider_width / 2.0),
                    ..Default::default()
                }),
            phosphor_icon(if expanded {
                phosphor_svgs::icon::caret_down::BOLD
            } else {
                phosphor_svgs::icon::caret_right::BOLD
            },)
            .size(structure.font_size * 1.2),
        ]
        .align_y(Alignment::Center)
        .spacing(structure.small_gap),
    )
    .on_press(toggle)
    .padding(structure.small_gap / 2.0)
    .width(Fill)
    .style(ButtonStyle::default().standard_text_color(theme));

    let mut column = w::column![header]
        .spacing(structure.small_gap)
        .width(Fill)
        .padding(padding::bottom(structure.small_gap));

    if expanded {
        let indent = structure.small_gap * 2.0;

        column = column.push_element(w::stack![
            w::container(content).padding(padding::left(indent)),
            w::container(
                w::container("")
                    .width(structure.divider_width)
                    .height(Fill)
                    .colored_rounded(theme.border, structure.divider_width / 2.0)
            )
            .width(indent)
            .center_x(indent),
        ]);
    }

    column.boxed()
}

pub fn render_spacer<Message: Clone + 'static>(structure: Structure) -> Element<'static, Message> {
    w::space().height(structure.gap).boxed()
}
