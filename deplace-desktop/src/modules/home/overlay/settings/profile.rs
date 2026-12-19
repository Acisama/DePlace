use deplace_core::OwnProfile;
use iced::Alignment;
use iced::border::Radius;
use macros::iced_cache;

use crate::common::*;
use crate::components::link::link;
use crate::components::profile::{OpenMediaOverlayExt, OwnProfileRenderExt};
use crate::components::{CopyTextExt, IcedWidget, copy_button};
use crate::helpers::iced_clipboard_write;
use crate::modules::home::EDIT_ICON;
use crate::modules::home::overlay::OverlayMediaType;

const DISPLAYNAME_ID: &str = "displayname_settings";

#[derive(Debug, Clone, Default)]
pub enum ProfileSectionMessage {
    #[default]
    None,
    BannerClicked,
    NameClicked,
    OpenMediaOverlay(OverlayMediaType),
    DisplaynameChanged(String),
    BannerColorChanged(String),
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
}

#[iced_cache(Clone, Debug)]
pub struct ProfileSection {
    #[hash]
    own_profile: OwnProfile,

    #[hash]
    displayname: String,
    #[hash]
    banner_color: String,
}

impl ProfileSection {
    pub fn new(state: &AppState) -> Self {
        let own_profile = state.own_profile();
        Self {
            displayname: own_profile.real_displayname().unwrap_or_default(),
            banner_color: own_profile.color().to_rgb_hex_string(),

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
                self.displayname = displayname;
                None
            }
            ProfileSectionMessage::BannerColorChanged(banner_color) => {
                self.banner_color = banner_color;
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

        let banner_color = self.own_profile.color();

        let sidebar = structure.chat.sidebar;

        let icon_size = sidebar.large_icon_size;
        let icon_gap = structure.icon_gap_ratio * icon_size;
        let bg_icon_size = icon_size + icon_gap;

        let id = self.own_profile.user_id().to_string();

        let displayname = if self.displayname.is_empty() {
            self.own_profile.real_displayname().unwrap_or_default()
        } else {
            self.displayname.clone()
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
                                            self.own_profile.render_name(structure.large_font_size),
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
                    w::column![
                        w::text("Displayname")
                            .color(theme.text.dim)
                            .size(structure.font_size),
                        text_input(id, displayname, theme, structure)
                            .on_input(ProfileSectionMessage::DisplaynameChanged)
                            .id(DISPLAYNAME_ID)
                    ]
                    .spacing(structure.small_gap),
                    Space::new().height(Fill),
                    w::column![
                        w::text("Banner color")
                            .color(theme.text.dim)
                            .size(structure.font_size),
                        text_input("#ffffff", self.banner_color.clone(), theme, structure)
                            .on_input(ProfileSectionMessage::BannerColorChanged)
                    ]
                    .spacing(structure.small_gap),
                    Space::new().height(Fill),
                ]
            ]
            .spacing(structure.gap),
        )
        .padding(structure.small_gap)
        .boxed()
    }
}
