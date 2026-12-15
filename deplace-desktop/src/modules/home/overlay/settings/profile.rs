use deplace_core::OwnProfile;
use iced::border::Radius;
use macros::iced_cache;

use crate::common::*;
use crate::components::profile::{OpenMediaOverlayExt, OwnProfileRenderExt};
use crate::components::{CopyTextExt, IcedWidget, copy_button};
use crate::helpers::iced_clipboard_write;
use crate::modules::home::overlay::OverlayMediaType;

#[derive(Debug, Clone, Default)]
pub enum ProfileSectionMessage {
    #[default]
    None,
    NameHovered(bool),
    AvatarHovered(bool),
    BannerHovered(bool),
    OpenMediaOverlay(OverlayMediaType),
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
    name_hovered: bool,
    #[hash]
    avatar_hovered: bool,
    #[hash]
    banner_hovered: bool,

    #[hash]
    own_profile: OwnProfile,
}

impl ProfileSection {
    pub fn new(state: &AppState) -> Self {
        Self {
            name_hovered: false,
            avatar_hovered: false,
            banner_hovered: false,

            own_profile: state.own_profile(),
        }
    }
}

impl IcedWidget<ProfileSectionMessage, ProfileSectionAction> for ProfileSection {
    fn update(&mut self, message: ProfileSectionMessage) -> Option<ProfileSectionAction> {
        match message {
            ProfileSectionMessage::None => None,
            ProfileSectionMessage::NameHovered(hovered) => {
                self.name_hovered = hovered;
                None
            }
            ProfileSectionMessage::AvatarHovered(hovered) => {
                self.avatar_hovered = hovered;
                None
            }
            ProfileSectionMessage::BannerHovered(hovered) => {
                self.banner_hovered = hovered;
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

        w::container(w::row![
            w::container(
                w::stack![
                    w::column![
                        w::container("")
                            .style(move |_| w::container::Style {
                                background: Some(banner_color.into()),
                                border: border::rounded(
                                    Radius::default().top(structure.inner_border_radius)
                                ),
                                ..Default::default()
                            })
                            .width(Fill)
                            .height(sidebar.banner_height),
                        w::container(w::column![
                            Space::new().height(icon_size / 2.0),
                            self.own_profile.render_name(structure.large_font_size),
                            Space::new().height(structure.small_gap),
                            copy_button(
                                id.clone(),
                                id,
                                theme.text.dim,
                                theme.text.normal,
                                structure.font_size
                            )
                        ])
                        .padding(structure.gap)
                        .width(Fill)
                        .style(move |_| ContainerStyle::default()
                            .background(theme.solid_bg)
                            .border(
                                Border::default().rounded(
                                    Radius::default().bottom(structure.inner_border_radius)
                                )
                            ))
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
            .padding(structure.border_thickness)
        ])
        .padding(structure.small_gap)
        .boxed()
    }
}
