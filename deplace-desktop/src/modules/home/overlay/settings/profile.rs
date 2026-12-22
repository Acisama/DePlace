use std::fmt::Debug;

use deplace_core::OwnProfile;
use iced::border::Radius;
use iced::gradient::Linear;
use iced::widget::slider;
use iced::{Alignment, Radians};
use macros::iced_cache;

use crate::components::link::link;
use crate::components::profile::{OpenMediaOverlayExt, OwnProfileRenderExt, render_span};
use crate::components::{CopyTextExt, IcedWidget, color_stops, copy_button};
use crate::helpers::iced_clipboard_write;
use crate::modules::home::EDIT_ICON;
use crate::modules::home::overlay::OverlayMediaType;
use crate::{MONO_FONT, common::*};

const DISPLAYNAME_ID: &str = "displayname_settings";
const BANNER_COLOR_ID: &str = "banner_color_settings";

#[derive(Debug, Clone, Hash, PartialEq, Eq)]
enum FieldStatus {
    NotLoading,
    Loading,
    Success,
    SetError,
    ConvertError(Arc<String>),
}

impl FieldStatus {
    fn is_visible(&self) -> bool {
        !matches!(self, FieldStatus::NotLoading)
    }

    fn render<'a, T: 'a + Clone>(
        &self,
        size: f32,
        structure: Structure,
        theme: Theme,
    ) -> Element<'a, T> {
        let content = match self {
            FieldStatus::NotLoading => return EMPTY_WIDGET.boxed(),
            FieldStatus::Loading => themed_tooltip_text(
                phosphor_icon(phosphor_svgs::icon::check::BOLD)
                    .size(size)
                    .color(theme.colors.success),
                "Profile is being updated...",
                structure,
                theme,
            )
            .boxed(),
            FieldStatus::Success => themed_tooltip_text(
                phosphor_icon(phosphor_svgs::icon::check::BOLD)
                    .size(size)
                    .color(theme.colors.success),
                "Profile updated successfully",
                structure,
                theme,
            )
            .boxed(),
            FieldStatus::SetError => themed_tooltip_text(
                phosphor_icon(phosphor_svgs::icon::x::BOLD)
                    .size(size)
                    .color(theme.colors.error),
                "There was an error trying to update the profile",
                structure,
                theme,
            )
            .boxed(),
            FieldStatus::ConvertError(error) => themed_tooltip_text(
                phosphor_icon(phosphor_svgs::icon::exclamation_mark::BOLD)
                    .size(size)
                    .color(theme.colors.error),
                (**error).clone(),
                structure,
                theme,
            )
            .boxed(),
        };

        w::mouse_area(content)
            .interaction(Interaction::Idle)
            .boxed()
    }
}

type ConvertFn<D, T> = Arc<dyn Fn(&D) -> Result<Option<T>, String> + 'static>;

#[derive(Clone)]
struct ProfileField<T: Clone + PartialEq, D: Clone + PartialEq> {
    status: FieldStatus,
    display: D,
    value: Option<T>,
    changed: bool,
    convert: ConvertFn<D, T>,
}

impl<T: Clone + PartialEq, D: Clone + PartialEq> Debug for ProfileField<T, D> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "ProfileField")
    }
}

impl<T: Clone + PartialEq, D: Clone + PartialEq> ProfileField<T, D> {
    fn new(
        value: Option<T>,
        display: D,
        convert: impl Fn(&D) -> Result<Option<T>, String> + 'static,
    ) -> Self {
        Self {
            status: FieldStatus::NotLoading,
            display,
            value,
            changed: false,
            convert: Arc::new(convert),
        }
    }

    fn update(&mut self, display: D) {
        self.changed = self.display != display;
        self.status = FieldStatus::NotLoading;
        self.display = display.clone();
        match (self.convert)(&display) {
            Ok(new_value) => self.value = new_value,
            Err(err) => self.status = FieldStatus::ConvertError(Arc::new(err)),
        }
    }

    fn start_loading(&mut self) {
        self.status = FieldStatus::Loading;
    }

    fn value_if_changed(&self) -> Option<Option<T>> {
        (self.changed && !self.status.is_visible()).then_some(self.value.clone())
    }

    fn set_success(&mut self, success: bool) {
        self.status = if success {
            FieldStatus::Success
        } else {
            FieldStatus::SetError
        };
    }
}

impl<T: Clone + PartialEq, D: Clone + PartialEq + Hash> Hash for ProfileField<T, D> {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.status.hash(state);
        self.display.hash(state);
        self.changed.hash(state);
    }
}

#[derive(Debug, Clone, Default)]
pub enum ProfileSectionMessage {
    #[default]
    None,
    BannerClicked,
    NameClicked,
    OpenMediaOverlay(OverlayMediaType),

    DisplaynameChanged(String),
    DisplaynameConfirmed(Option<String>),
    DisplayNameResult(bool),

    BannerColorStringChanged(String),
    BannerColorConfirmed(Option<DePlaceColor>),
    BannerColorResult(bool),

    NameColorHueChanged(u32),
    NameColorHueConfirmed(Option<DePlaceColor>),
    NameColorResult(bool),

    CopyText(String),
}

impl OpenMediaOverlayExt for ProfileSectionMessage {
    fn open_media_overlay(media: OverlayMediaType) -> Self {
        Self::OpenMediaOverlay(media)
    }
}

impl CopyTextExt for ProfileSectionMessage {
    fn copy_text(text: String) -> Self {
        Self::CopyText(text)
    }
}

pub enum ProfileSectionAction {
    OpenMediaOverlay(OverlayMediaType),
    Run(Task<()>),
    Perform(Task<ProfileSectionMessage>),
}

#[iced_cache(Clone, Debug)]
pub struct ProfileSection {
    state: AppState,
    #[hash]
    own_profile: OwnProfile,

    #[hash]
    displayname: ProfileField<String, String>,

    #[hash]
    banner_color: ProfileField<DePlaceColor, String>,

    #[hash]
    name_color: ProfileField<DePlaceColor, u32>,

    fallback_banner_color: DePlaceColor,
}

impl ProfileSection {
    pub fn new(state: &AppState) -> Self {
        let own_profile = state.own_profile();

        let displayname = own_profile.real_displayname();
        let banner_color = own_profile.banner_color();
        let name_color = own_profile.name_color();

        Self {
            state: state.clone(),
            displayname: ProfileField::new(
                displayname.clone(),
                displayname.unwrap_or_default(),
                |s| {
                    Ok(if s.is_empty() {
                        None
                    } else {
                        Some(s.to_string())
                    })
                },
            ),

            banner_color: ProfileField::new(
                Some(banner_color),
                banner_color.to_rgb_hex_string(),
                |s| {
                    if s.is_empty() {
                        Ok(None)
                    } else if let Some(color) = DePlaceColor::from_rgb_hex_string(s) {
                        Ok(Some(color))
                    } else {
                        Err("This is not a valid color code".to_string())
                    }
                },
            ),

            name_color: ProfileField::new(
                Some(name_color),
                name_color.to_hsla()[0] as u32,
                |hue| Ok(Some(DePlaceColor::from_hsla(*hue as f32, 1.0, 0.5, 1.0))),
            ),

            fallback_banner_color: banner_color,
            own_profile,
        }
    }
}

impl IcedWidget<ProfileSectionMessage, ProfileSectionAction> for ProfileSection {
    fn update(&mut self, message: ProfileSectionMessage) -> Option<ProfileSectionAction> {
        match message {
            ProfileSectionMessage::None => None,
            ProfileSectionMessage::BannerClicked => Some(ProfileSectionAction::Run(
                w::operation::focus(BANNER_COLOR_ID),
            )),
            ProfileSectionMessage::NameClicked => Some(ProfileSectionAction::Run(
                w::operation::focus(DISPLAYNAME_ID),
            )),
            ProfileSectionMessage::DisplaynameChanged(displayname) => {
                self.displayname.update(displayname);
                None
            }
            ProfileSectionMessage::DisplaynameConfirmed(name) => {
                let state = self.state.clone();
                self.displayname.start_loading();
                Some(ProfileSectionAction::Perform(
                    Task::future(async move { state.set_own_display_name(name).await })
                        .map(ProfileSectionMessage::DisplayNameResult),
                ))
            }
            ProfileSectionMessage::DisplayNameResult(success) => {
                self.displayname.set_success(success);
                None
            }

            ProfileSectionMessage::BannerColorStringChanged(banner_color) => {
                self.banner_color.update(banner_color);
                None
            }
            ProfileSectionMessage::BannerColorConfirmed(color) => {
                let state = self.state.clone();
                self.banner_color.start_loading();
                Some(ProfileSectionAction::Perform(
                    Task::future(async move { state.set_own_banner_color(color).await })
                        .map(ProfileSectionMessage::BannerColorResult),
                ))
            }
            ProfileSectionMessage::BannerColorResult(success) => {
                self.banner_color.set_success(success);
                None
            }

            ProfileSectionMessage::NameColorHueChanged(hue) => {
                self.name_color.update(hue);
                None
            }
            ProfileSectionMessage::NameColorHueConfirmed(color) => {
                let state = self.state.clone();
                self.name_color.start_loading();
                Some(ProfileSectionAction::Perform(
                    Task::future(async move { state.set_own_name_color(color).await })
                        .map(ProfileSectionMessage::NameColorResult),
                ))
            }
            ProfileSectionMessage::NameColorResult(success) => {
                self.name_color.set_success(success);
                None
            }

            ProfileSectionMessage::OpenMediaOverlay(media) => {
                Some(ProfileSectionAction::OpenMediaOverlay(media))
            }
            ProfileSectionMessage::CopyText(text) => {
                Some(ProfileSectionAction::Run(iced_clipboard_write(text)))
            }
        }
    }

    fn view(&self) -> Element<'static, ProfileSectionMessage> {
        let theme = theme();
        let structure = structure();

        let banner_color = if self.banner_color.changed
            && let Some(value) = self.banner_color.value
        {
            value
        } else {
            self.own_profile.banner_color()
        };
        let name_color = if self.name_color.changed
            && let Some(value) = self.name_color.value
        {
            value
        } else {
            self.own_profile.name_color()
        };

        let sidebar = structure.chat.sidebar;

        let icon_size = sidebar.large_icon_size;
        let icon_gap = structure.icon_gap_ratio * icon_size;
        let bg_icon_size = icon_size + icon_gap;

        let banner_color_swatch_size = structure.font_size + structure.small_gap;

        let id = self.own_profile.user_id().to_string();

        let displayname = if self.displayname.changed {
            self.displayname.value.clone().unwrap_or_default()
        } else {
            self.own_profile.real_displayname().unwrap_or_default()
        };

        let banner_color_text = if self.banner_color.changed {
            self.banner_color.display.clone()
        } else {
            banner_color.to_rgb_hex_string()
        };

        let button_style =
            move |color, radius| ButtonStyle::from_color(color, radius, theme, structure);

        let setting = move |name, content, on_change_maybe| {
            w::column![
                w::text(name)
                    .color(theme.text.dim)
                    .size(structure.font_size),
                w::row![
                    content,
                    animated_button("Save")
                        .style(button_style(
                            theme.accent,
                            structure.semi_small_border_radius()
                        ))
                        .disabled_style(button_style(
                            theme.text.muted,
                            structure.semi_small_border_radius()
                        ))
                        .on_press_maybe(on_change_maybe)
                        .padding(one_and_half_padding(structure.small_gap))
                ]
                .spacing(structure.small_gap)
                .align_y(Alignment::Center)
            ]
            .spacing(structure.small_gap)
        };

        w::container(
            w::row![
                w::container(
                    w::stack![
                        w::column![
                            animated_button(
                                phosphor_icon(phosphor_svgs::icon::paint_brush::BOLD)
                                    .size(structure.font_size * 2.0)
                            )
                            .style(
                                ButtonStyle::default()
                                    .backgrounds(
                                        Some(banner_color),
                                        Some(banner_color.blend(theme.backdrop, 0.4))
                                    )
                                    .text_colors(theme.text.dim, theme.text.normal)
                                    .both_borders(border::rounded(
                                        Radius::default().top(structure.inner_border_radius)
                                    ))
                            )
                            .on_press(ProfileSectionMessage::BannerClicked)
                            .center_x(Fill)
                            .center_y(sidebar.banner_height),
                            w::container(w::column![
                                Space::new().height(icon_size / 2.0),
                                animated_button(
                                    w::row![
                                        link(
                                            pan(render_span(
                                                self.own_profile.name_span().color(name_color),
                                                structure.large_font_size
                                            )),
                                            self.own_profile.name_color()
                                        ),
                                        phosphor_icon(EDIT_ICON).size(structure.font_size)
                                    ]
                                    .spacing(structure.small_gap)
                                    .align_y(Alignment::Center)
                                )
                                .style(
                                    ButtonStyle::default()
                                        .text_colors(theme.text.dim, theme.text.normal)
                                )
                                .on_press(ProfileSectionMessage::NameClicked),
                                Space::new().height(structure.small_gap),
                                copy_button(
                                    id.clone(),
                                    id.clone(),
                                    theme.text.dim,
                                    theme.text.normal,
                                    structure.font_size
                                )
                            ])
                            .padding(structure.gap)
                            .width(Fill)
                            .style(move |_| ContainerStyle::default()
                                .background(theme.solid_bg)
                                .border(Border::default().rounded(
                                    Radius::default().bottom(structure.inner_border_radius)
                                )))
                        ],
                        w::column![
                            Space::new().height(sidebar.banner_height - 2.0 / 3.0 * bg_icon_size),
                            w::stack![
                                w::container(
                                    w::container("")
                                        .width(bg_icon_size)
                                        .height(bg_icon_size)
                                        .style(move |_| w::container::Style {
                                            background: Some(theme.solid_bg.into()),
                                            border: border::rounded(bg_icon_size / 2.0),
                                            ..Default::default()
                                        })
                                ),
                                w::row![
                                    Space::new().width(icon_gap / 2.0),
                                    w::column![
                                        Space::new().height(icon_gap / 2.0),
                                        self.own_profile.render_icon_with_presence(
                                            icon_size,
                                            theme,
                                            structure,
                                            theme.solid_bg
                                        )
                                    ]
                                ]
                            ]
                            .width(Fill)
                        ]
                        .padding(padding::left(structure.small_gap * 2.0 - icon_gap / 2.0))
                        .width(Fill)
                    ]
                    .width(sidebar.width.member)
                )
                .style(move |_| {
                    ContainerStyle::default().border(
                        border::rounded(structure.inner_border_radius)
                            .width(structure.border_thickness * 3.0)
                            .color(theme.border),
                    )
                })
                .padding(structure.border_thickness),
                w::column![
                    setting(
                        "Displayname",
                        w::stack![
                            text_input(id.clone(), displayname, theme, structure)
                                .on_input(ProfileSectionMessage::DisplaynameChanged)
                                .id(DISPLAYNAME_ID)
                                .on_submit_maybe(
                                    self.displayname
                                        .value_if_changed()
                                        .map(ProfileSectionMessage::DisplaynameConfirmed)
                                )
                                .padding(padding::all(structure.small_gap).right(
                                    if self.displayname.status.is_visible() {
                                        structure.small_gap * 2.0 + structure.font_size * 1.3
                                    } else {
                                        structure.small_gap
                                    }
                                )),
                            w::container(self.displayname.status.render(
                                structure.font_size * 1.3,
                                structure,
                                theme
                            ))
                            .align_right(Fill)
                            .center_y(Fill)
                            .padding(padding::right(structure.small_gap))
                        ]
                        .boxed(),
                        self.displayname
                            .value_if_changed()
                            .map(ProfileSectionMessage::DisplaynameConfirmed)
                    ),
                    Space::new().height(Fill),
                    setting(
                        "Banner color",
                        w::row![
                            w::container("")
                                .colored_rounded_with_border(
                                    banner_color,
                                    banner_color_swatch_size / 2.0,
                                    structure.border_thickness,
                                    theme.border
                                )
                                .width(banner_color_swatch_size)
                                .height(banner_color_swatch_size),
                            w::stack![
                                text_input(
                                    self.fallback_banner_color.to_rgb_hex_string(),
                                    banner_color_text,
                                    theme,
                                    structure
                                )
                                .font(MONO_FONT)
                                .on_input(ProfileSectionMessage::BannerColorStringChanged)
                                .id(BANNER_COLOR_ID)
                                .padding(
                                    padding::all(structure.small_gap).right(
                                        if self.banner_color.status.is_visible() {
                                            structure.small_gap * 2.0 + structure.font_size * 1.3
                                        } else {
                                            structure.small_gap
                                        }
                                    )
                                ),
                                w::container(self.banner_color.status.render(
                                    structure.font_size * 1.3,
                                    structure,
                                    theme
                                ))
                                .align_right(Fill)
                                .center_y(Fill)
                                .padding(padding::right(structure.small_gap))
                            ]
                        ]
                        .spacing(structure.gap)
                        .align_y(Alignment::Center)
                        .boxed(),
                        self.banner_color
                            .value_if_changed()
                            .map(ProfileSectionMessage::BannerColorConfirmed)
                    ),
                    Space::new().height(Fill),
                    setting(
                        "Name color",
                        w::stack![
                            w::container("")
                                .height(banner_color_swatch_size)
                                .width(Fill)
                                .colored_rounded(
                                    Linear::new(Radians::PI / 2.0).add_stops(color_stops(
                                        (0..=6).map(|i| {
                                            let offset = i as f32 / 6.0;
                                            (
                                                offset,
                                                DePlaceColor::from_hsla(
                                                    offset * 360.0,
                                                    1.0,
                                                    0.5,
                                                    1.0,
                                                )
                                                .to_iced(),
                                            )
                                        })
                                    )),
                                    banner_color_swatch_size / 2.0
                                ),
                            slider(
                                0..=359,
                                name_color.to_hsla()[0] as u32,
                                ProfileSectionMessage::NameColorHueChanged
                            )
                            .style(move |_, _| w::slider::Style {
                                handle: w::slider::Handle {
                                    shape: slider::HandleShape::Circle {
                                        radius: banner_color_swatch_size * 2.0 / 3.0,
                                    },
                                    background: name_color.into(),
                                    border_color: theme.border.into(),
                                    border_width: structure.divider_width * 2.0,
                                },
                                rail: w::slider::Rail {
                                    backgrounds: (
                                        Color::TRANSPARENT.into(),
                                        Color::TRANSPARENT.into()
                                    ),
                                    border: Border::default(),
                                    width: 0.0,
                                }
                            })
                            .height(banner_color_swatch_size)
                        ]
                        .boxed(),
                        self.name_color
                            .value_if_changed()
                            .map(ProfileSectionMessage::NameColorHueConfirmed)
                    ),
                ]
            ]
            .spacing(structure.gap),
        )
        .padding(structure.small_gap)
        .boxed()
    }
}
