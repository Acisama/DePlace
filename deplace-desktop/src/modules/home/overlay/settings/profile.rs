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

#[derive(Debug, Clone, Default)]
pub enum ProfileSectionMessage {
    #[default]
    None,
    BannerClicked,
    NameClicked,
    OpenMediaOverlay(OverlayMediaType),
    DisplaynameChanged(String),
    DisplaynameConfirmed,
    BannerColorChanged(String),
    BannerColorConfirmed(DePlaceColor),
    CopyText(String),
    NameColorHueChanged(u32),
    NameColorHueConfirmed(DePlaceColor),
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
}

#[iced_cache(Clone, Debug)]
pub struct ProfileSection {
    state: AppState,
    #[hash]
    own_profile: OwnProfile,

    #[hash]
    displayname: String,
    displayname_changed: bool,

    #[hash]
    banner_color_string: String,
    banner_color: Option<DePlaceColor>,
    banner_color_changed: bool,

    #[hash]
    name_color_hue: u32,
    name_color: Option<DePlaceColor>,
    name_color_changed: bool,

    fallback_banner_color: DePlaceColor,
}

impl ProfileSection {
    pub fn new(state: &AppState) -> Self {
        let own_profile = state.own_profile();
        let banner_color = own_profile.color();
        let name_color = own_profile.color();

        Self {
            state: state.clone(),
            displayname: own_profile.real_displayname().unwrap_or_default(),
            displayname_changed: false,

            banner_color_string: own_profile.color().to_rgb_hex_string(),
            banner_color: Some(banner_color),
            banner_color_changed: false,

            name_color_hue: name_color.to_hsla()[0] as u32,
            name_color: Some(name_color),
            name_color_changed: false,

            fallback_banner_color: banner_color,
            own_profile,
        }
    }
}

impl IcedWidget<ProfileSectionMessage, ProfileSectionAction> for ProfileSection {
    fn update(&mut self, message: ProfileSectionMessage) -> Option<ProfileSectionAction> {
        match message {
            ProfileSectionMessage::None => None,
            ProfileSectionMessage::BannerClicked => None,
            ProfileSectionMessage::NameClicked => Some(ProfileSectionAction::Run(
                w::operation::focus(DISPLAYNAME_ID),
            )),
            ProfileSectionMessage::DisplaynameChanged(displayname) => {
                self.displayname_changed = (!displayname.is_empty()).then_some(&displayname)
                    != self.own_profile.real_displayname().as_ref();
                self.displayname = displayname;
                None
            }
            ProfileSectionMessage::DisplaynameConfirmed => {
                let state = self.state.clone();
                let name = if self.displayname.is_empty() {
                    None
                } else {
                    Some(self.displayname.clone())
                };
                Some(ProfileSectionAction::Run(
                    Task::future(async move { state.set_own_display_name(name).await }).discard(),
                ))
            }
            ProfileSectionMessage::BannerColorChanged(banner_color) => {
                let new_color = DePlaceColor::from_rgb_hex_string(&banner_color);
                self.banner_color_string = banner_color;
                self.banner_color = new_color;
                self.banner_color_changed = true;
                None
            }
            ProfileSectionMessage::BannerColorConfirmed(color) => {
                self.banner_color = Some(color);
                None
            }
            ProfileSectionMessage::OpenMediaOverlay(media) => {
                Some(ProfileSectionAction::OpenMediaOverlay(media))
            }
            ProfileSectionMessage::CopyText(text) => {
                Some(ProfileSectionAction::Run(iced_clipboard_write(text)))
            }
            ProfileSectionMessage::NameColorHueChanged(hue) => {
                self.name_color_hue = hue;
                self.name_color = Some(DePlaceColor::from_hsla(hue as f32, 1.0, 0.5, 1.0));
                self.name_color_changed = true;
                None
            }
            ProfileSectionMessage::NameColorHueConfirmed(color) => {
                self.own_profile.set_name_color(color);
                None
            }
        }
    }

    fn view(&self) -> Element<'static, ProfileSectionMessage> {
        let theme = theme();
        let structure = structure();

        let banner_color = self.banner_color.unwrap_or(self.own_profile.color());
        let name_color = self.name_color.unwrap_or(self.own_profile.color());

        let sidebar = structure.chat.sidebar;

        let icon_size = sidebar.large_icon_size;
        let icon_gap = structure.icon_gap_ratio * icon_size;
        let bg_icon_size = icon_size + icon_gap;

        let banner_color_swatch_size = structure.font_size + structure.small_gap;

        let id = self.own_profile.user_id().to_string();

        let displayname = if self.displayname.is_empty() {
            self.own_profile.real_displayname().unwrap_or_default()
        } else {
            self.displayname.clone()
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
                                            render_span(
                                                self.own_profile.name_span().color(name_color),
                                                structure.large_font_size
                                            ),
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
                        text_input(id.clone(), displayname, theme, structure)
                            .on_input(ProfileSectionMessage::DisplaynameChanged)
                            .id(DISPLAYNAME_ID)
                            .boxed(),
                        self.displayname_changed
                            .then_some(ProfileSectionMessage::DisplaynameConfirmed)
                    ),
                    Space::new().height(Fill),
                    setting(
                        "Banner color",
                        w::row![
                            w::container("")
                                .colored_rounded_with_border(
                                    self.banner_color.unwrap_or(theme.solid_bg),
                                    banner_color_swatch_size / 2.0,
                                    structure.border_thickness,
                                    theme.border
                                )
                                .width(banner_color_swatch_size)
                                .height(banner_color_swatch_size),
                            text_input(
                                self.fallback_banner_color.to_rgb_hex_string(),
                                self.banner_color_string.clone(),
                                theme,
                                structure
                            )
                            .font(MONO_FONT)
                            .on_input(ProfileSectionMessage::BannerColorChanged)
                        ]
                        .spacing(structure.gap)
                        .align_y(Alignment::Center)
                        .boxed(),
                        if let Some(color) = self.banner_color
                            && self.banner_color_changed
                        {
                            Some(ProfileSectionMessage::BannerColorConfirmed(color))
                        } else {
                            None
                        }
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
                        if let Some(color) = self.name_color
                            && self.name_color_changed
                        {
                            Some(ProfileSectionMessage::NameColorHueConfirmed(color))
                        } else {
                            None
                        }
                    ),
                ]
            ]
            .spacing(structure.gap),
        )
        .padding(structure.small_gap)
        .boxed()
    }
}
