use crate::{common::*, components::profile::OpenMediaOverlayExt};
use audio::{AudioSection, AudioSectionMessage};
use components::{
    AppearanceSection, AppearanceSectionAction, AppearanceSectionMessage, ChatsSection,
    ChatsSectionAction, ChatsSectionMessage, GeneralSection, GeneralSectionAction,
    GeneralSectionMessage, UpdatesSection, UpdatesSectionAction, UpdatesSectionMessage,
};
use deplace_core::{OwnProfile, settings::SettingsSection};
use iced::{
    Alignment::{self, Center},
    Length,
    widget::{opaque, space},
};
use macros::iced_cache;
use phosphor_svgs::icon as icons;
use profile::{ProfileSection, ProfileSectionAction, ProfileSectionMessage};

use super::OverlayMediaType;

pub const SETTINGS_INPUT_ID: &str = "settings_input";

mod audio;
mod components;
mod profile;
mod widgets;

#[derive(Debug, Clone)]
pub enum SettingsMessage {
    ChangeSection(SettingsSection),
    Profile(ProfileSectionMessage),
    General(GeneralSectionMessage),
    Appearance(AppearanceSectionMessage),
    Audio(AudioSectionMessage),
    Chats(ChatsSectionMessage),
    Updates(UpdatesSectionMessage),
    OpenMediaOverlay(OverlayMediaType),
}

impl OpenMediaOverlayExt for SettingsMessage {
    fn open_media_overlay(media: OverlayMediaType) -> Self {
        SettingsMessage::OpenMediaOverlay(media)
    }
}

pub enum SettingsAction {
    Run(Task<()>),
    OpenMediaOverlay(OverlayMediaType),
}

#[iced_cache(Clone)]
pub struct SettingsView {
    #[hash]
    profile: ProfileSection,
    #[hash]
    general: GeneralSection,
    #[hash]
    appearance: AppearanceSection,
    #[hash]
    audio: AudioSection,
    #[hash]
    chats: ChatsSection,
    #[hash]
    updates: UpdatesSection,

    #[hash]
    active_section: SettingsSection,

    #[hash]
    own_profile: OwnProfile,
}

impl SettingsView {
    pub fn new(state: &AppState) -> Self {
        let settings = state.settings().clone();
        Self {
            profile: ProfileSection::new(state),
            general: GeneralSection::new(settings.clone()),
            appearance: AppearanceSection::new(settings.clone()),
            audio: AudioSection::new(state.audio()),
            chats: ChatsSection::new(settings.clone()),
            updates: UpdatesSection::new(settings.clone()),

            active_section: SettingsSection::default(),

            own_profile: state.own_profile(),
        }
    }

    /// Stops a running microphone test, so closing the settings doesn't
    /// leave it recording.
    pub fn stop_audio_test(&self) {
        self.audio.stop_test();
    }
}

impl IcedWidget<SettingsMessage, SettingsAction> for SettingsView {
    fn update(&mut self, message: SettingsMessage) -> Option<SettingsAction> {
        match message {
            SettingsMessage::ChangeSection(section) => {
                if section != SettingsSection::Audio {
                    self.audio.stop_test();
                }
                self.active_section = section;
                None
            }
            SettingsMessage::General(msg) => match self.general.update(msg)? {
                GeneralSectionAction::Run(task) => Some(SettingsAction::Run(task)),
            },
            SettingsMessage::Appearance(msg) => match self.appearance.update(msg)? {
                AppearanceSectionAction::Run(task) => Some(SettingsAction::Run(task)),
            },
            SettingsMessage::Audio(msg) => match self.audio.update(msg)? {},
            SettingsMessage::Chats(msg) => match self.chats.update(msg)? {
                ChatsSectionAction::Run(task) => Some(SettingsAction::Run(task)),
            },
            SettingsMessage::Updates(msg) => match self.updates.update(msg)? {
                UpdatesSectionAction::Run(task) => Some(SettingsAction::Run(task)),
            },
            SettingsMessage::Profile(msg) => match self.profile.update(msg)? {
                ProfileSectionAction::OpenMediaOverlay(media) => {
                    Some(SettingsAction::OpenMediaOverlay(media))
                }
                ProfileSectionAction::Run(task) => Some(SettingsAction::Run(task)),
            },
            SettingsMessage::OpenMediaOverlay(media) => {
                Some(SettingsAction::OpenMediaOverlay(media))
            }
        }
    }

    fn view(&self) -> iced::Element<'static, SettingsMessage> {
        let theme = theme();
        let structure = structure();

        let content: iced::Element<'static, SettingsMessage> = match self.active_section {
            SettingsSection::General => self.general.view().map_el(SettingsMessage::General),
            SettingsSection::Appearance => {
                self.appearance.view().map_el(SettingsMessage::Appearance)
            }
            SettingsSection::Audio => self.audio.view().map_el(SettingsMessage::Audio),
            SettingsSection::Chats => self.chats.view().map_el(SettingsMessage::Chats),
            SettingsSection::Updates => self.updates.view().map_el(SettingsMessage::Updates),
            SettingsSection::Profile => self.profile.view().map_el(SettingsMessage::Profile),
        };

        w::column![
            space().height(Length::FillPortion(1)),
            w::row![
                space().width(Length::FillPortion(1)),
                opaque(
                    w::row![
                        floating_tile(
                            theme,
                            structure,
                            w::column![
                                render_profile_section(
                                    theme,
                                    structure,
                                    self.active_section,
                                    &self.own_profile,
                                ),
                                w::container("")
                                    .width(Length::Fill)
                                    .height(structure.divider_width)
                                    .style(move |_| ContainerStyle {
                                        background: Some(theme.border.into()),
                                        border: border::rounded(structure.divider_width / 2.0),
                                        ..Default::default()
                                    }),
                                render_section(
                                    theme,
                                    structure,
                                    SettingsSection::General,
                                    icons::sliders::FILL,
                                    self.active_section
                                ),
                                render_section(
                                    theme,
                                    structure,
                                    SettingsSection::Appearance,
                                    icons::palette::REGULAR,
                                    self.active_section
                                ),
                                render_section(
                                    theme,
                                    structure,
                                    SettingsSection::Audio,
                                    icons::headphones::FILL,
                                    self.active_section
                                ),
                                render_section(
                                    theme,
                                    structure,
                                    SettingsSection::Chats,
                                    icons::chat::FILL,
                                    self.active_section
                                ),
                                w::container("")
                                    .width(Length::Fill)
                                    .height(structure.divider_width)
                                    .style(move |_| ContainerStyle {
                                        background: Some(theme.border.into()),
                                        border: border::rounded(structure.divider_width / 2.0),
                                        ..Default::default()
                                    }),
                                render_section(
                                    theme,
                                    structure,
                                    SettingsSection::Updates,
                                    icons::arrows_clockwise::FILL,
                                    self.active_section
                                ),
                            ]
                            .width(structure.settings.section_column_width)
                            .height(Length::Fill)
                            .padding(structure.small_gap)
                            .spacing(structure.small_gap),
                        ),
                        w::column![
                            floating_tile(
                                theme,
                                structure,
                                weighted_text(self.active_section.display_name(), Weight::Bold)
                                    .color(theme.text.normal)
                                    .width(Fill)
                                    .height(structure.header.height)
                                    .align_y(Center)
                                    .size(structure.large_font_size)
                            )
                            .padding(padding::left(
                                (structure.header.height - structure.large_font_size) / 2.0
                            )),
                            floating_tile(
                                theme,
                                structure,
                                themed_scrollable(content, theme, structure)
                                    .height(Length::Fill)
                                    .width(Length::Fill)
                            )
                        ]
                        .width(Length::Fill)
                        .height(Length::Fill)
                        .spacing(structure.small_gap)
                    ]
                    .spacing(structure.small_gap)
                    .width(Length::FillPortion(3)),
                ),
                space().width(Length::FillPortion(1)),
            ]
            .height(Length::FillPortion(4)),
            space().height(Length::FillPortion(1)),
        ]
        .width(Length::Fill)
        .height(Length::Fill)
        .boxed()
    }
}

fn render_section(
    theme: Theme,
    structure: Structure,
    section: SettingsSection,
    icon: &'static str,
    active_section: SettingsSection,
) -> Element<'static, SettingsMessage> {
    let is_selected = active_section == section;

    animated_button(
        w::row![
            phosphor_icon(icon).size(structure.font_size * 1.2),
            w::text(section.display_name())
        ]
        .spacing(structure.small_gap)
        .align_y(Alignment::Center),
    )
    .on_press_maybe(if !is_selected {
        Some(SettingsMessage::ChangeSection(section))
    } else {
        None
    })
    .padding(structure.small_gap)
    .style(
        ButtonStyle::default()
            .text_colors(
                if is_selected {
                    theme.text.normal
                } else {
                    theme.text.dim
                },
                theme.text.normal,
            )
            .backgrounds(is_selected.then_some(theme.solid_hover_bg), None::<Color>)
            .normal_border_on_hover(
                border::width(structure.border_thickness)
                    .rounded(structure.inner_border_radius)
                    .color(if is_selected {
                        theme.border.into()
                    } else {
                        Color::TRANSPARENT
                    }),
                |border| border.color(theme.border),
            ),
    )
    .animation_scale(0.0)
    .width(Length::Fill)
    .boxed()
}

fn render_profile_section(
    theme: Theme,
    structure: Structure,
    active_section: SettingsSection,
    own_profile: &OwnProfile,
) -> Element<'static, SettingsMessage> {
    let is_selected = active_section == SettingsSection::Profile;

    animated_button(
        w::row![
            own_profile.render_icon(structure.server_column.icon_size),
            w::column![
                own_profile.render_name(structure.font_size),
                w::text("Edit Profile").size(structure.small_font_size),
            ]
            .spacing(structure.small_gap / 2.0)
        ]
        .spacing(structure.small_gap)
        .align_y(Alignment::Center),
    )
    .on_press_maybe(if !is_selected {
        Some(SettingsMessage::ChangeSection(SettingsSection::Profile))
    } else {
        None
    })
    .padding(structure.small_gap)
    .style(
        ButtonStyle::default()
            .text_colors(
                if is_selected {
                    theme.text.normal
                } else {
                    theme.text.dim
                },
                theme.text.normal,
            )
            .both_backgrounds(is_selected.then_some(theme.solid_hover_bg))
            .normal_border_on_hover(
                border::width(structure.border_thickness)
                    .rounded(structure.inner_border_radius)
                    .color(if is_selected {
                        theme.border.into()
                    } else {
                        Color::TRANSPARENT
                    }),
                |border| border.color(theme.border),
            ),
    )
    .width(Length::Fill)
    .boxed()
}
