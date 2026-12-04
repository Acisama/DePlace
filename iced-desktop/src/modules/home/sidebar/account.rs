use deplace_core::OwnProfile;
use iced::Alignment;
use macros::{iced_cache, iced_icon};

use crate::{
    common::*,
    components::{
        animated_rotate,
        help_mode::SidebarHelpKey,
        profile::{OpenMediaOverlayExt, OwnProfileRenderExt},
    },
    modules::home::overlay::OverlayMediaType,
};

#[derive(Debug, Clone)]
pub enum AccountMessage {
    OpenSettings,
    HelpHover(Option<HelpKey>),
    OpenMediaOverlay(OverlayMediaType),
}

impl HelpOverMessage for AccountMessage {
    fn help_over(help: Option<HelpKey>) -> Self {
        AccountMessage::HelpHover(help)
    }
}

impl OpenMediaOverlayExt for AccountMessage {
    fn open_media_overlay(media: OverlayMediaType) -> Self {
        AccountMessage::OpenMediaOverlay(media)
    }
}

pub enum AccountAction {
    OpenSettings,
    HelpHover(Option<HelpKey>),
    OpenMediaOverlay(OverlayMediaType),
}

#[iced_cache(Clone, Debug)]
pub struct AccountView {
    #[hash]
    own_profile: OwnProfile,
}

impl AccountView {
    pub fn new(state: &AppState) -> Self {
        Self {
            own_profile: state.own_profile(),
        }
    }
}

impl IcedWidget<AccountMessage, AccountAction> for AccountView {
    fn update(&mut self, message: AccountMessage) -> Option<AccountAction> {
        match message {
            AccountMessage::OpenSettings => Some(AccountAction::OpenSettings),
            AccountMessage::HelpHover(key) => Some(AccountAction::HelpHover(key)),
            AccountMessage::OpenMediaOverlay(media) => Some(AccountAction::OpenMediaOverlay(media)),
        }
    }

    fn view(&self) -> iced::Element<'static, AccountMessage> {
        let theme = theme();
        let structure = structure();

        let help_view = HelpView::new(theme);

        let header_height = structure.header.height;
        let button_size = structure.header.button_size;

        let content = floating_tile(
            theme,
            structure,
            w::container(
                w::row![
                    self.own_profile.render_icon_with_presence(
                        button_size,
                        theme,
                        structure,
                        theme.solid_bg
                    ),
                    w::column![
                        self.own_profile.render_name(structure.font_size),
                        w::text(self.own_profile.presence().display_string())
                            .color(theme.text.dim)
                            .size(structure.small_font_size)
                    ]
                    .spacing(structure.small_gap / 4.0),
                    Space::new().width(Fill),
                    help_view.call(
                        HelpKey::Sidebar(SidebarHelpKey::SettingsButton),
                        "Settings button, press to open settings",
                        animated_button(animated_rotate(iced_icon!(gear, regular, button_size)))
                            .style(move |hovered| ButtonStyle {
                                background: None,
                                text_color: if hovered {
                                    theme.text.normal.into()
                                } else {
                                    theme.text.dim.into()
                                },
                                border: border::rounded(structure.inner_border_radius),
                                ..Default::default()
                            })
                            .padding(0.0)
                            .on_press(AccountMessage::OpenSettings)
                    )
                ]
                .align_y(Alignment::Center)
                .spacing(structure.small_gap),
            )
            .width(structure.sidebar.width)
            .height(structure.header.height)
            .padding((header_height - button_size) / 2.0),
        );

        help_view
            .call(
                HelpKey::Sidebar(SidebarHelpKey::Account),
                "Your account",
                content,
            )
            .radius(structure.outer_border_radius)
            .boxed()
    }
}
