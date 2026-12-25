use account::{AccountAction, AccountMessage, AccountView};
use channels::{ChannelsAction, ChannelsMessage, ServerChannels};
use deplace_core::{search::RoomSearchParams, settings::SettingsSection, state::ActiveServer};
use macros::iced_cache;
use server_column::{ServerColumn, ServerColumnAction, ServerColumnMessage};

use crate::{
    common::*, components::help_mode::SidebarHelpKey, modules::home::overlay::ContextMenu,
};

use super::overlay::OverlayMediaType;

mod account;
mod channels;
mod pill;
mod server_column;

#[derive(Clone, Debug)]
pub enum SidebarMessage {
    ServerColumn(ServerColumnMessage),
    Channels(ChannelsMessage),
    HelpHover(Option<HelpKey>),
    Account(AccountMessage),
}

impl HelpOverMessage for SidebarMessage {
    fn help_over(help: Option<HelpKey>) -> Self {
        SidebarMessage::HelpHover(help)
    }
}

pub enum SidebarAction {
    ChangeRoom(Option<DePlaceRoom>),
    ChangeServer(ActiveServer),
    SetActiveRoomAndServer(DePlaceRoom),
    HelpHover(Option<HelpKey>),
    OpenSettings(SettingsSection),
    OpenQuickselect,
    OpenRoomSearch(RoomSearchParams),
    ShowProfile { member: Member, bounds: Rectangle },
    JoinCall(DePlaceRoom),
    ParticipantMenu(ContextMenu),
    OpenMediaOverlay(OverlayMediaType),
}

#[iced_cache(Clone)]
pub struct Sidebar {
    #[hash]
    server_column: ServerColumn,
    #[hash]
    channels: ServerChannels,
    #[hash]
    account: AccountView,
}

impl Sidebar {
    pub fn new(state: &AppState) -> Self {
        Self {
            server_column: ServerColumn::new(state),
            channels: ServerChannels::new(state),
            account: AccountView::new(state),
        }
    }
}

impl IcedWidget<SidebarMessage, SidebarAction> for Sidebar {
    fn update(&mut self, message: SidebarMessage) -> Option<SidebarAction> {
        match message {
            SidebarMessage::HelpHover(key) => Some(SidebarAction::HelpHover(key)),
            SidebarMessage::ServerColumn(msg) => match self.server_column.update(msg)? {
                ServerColumnAction::SetActiveServer(server) => {
                    Some(SidebarAction::ChangeServer(server))
                }
                ServerColumnAction::OpenRoomSearch(params) => {
                    Some(SidebarAction::OpenRoomSearch(params))
                }
                ServerColumnAction::OpenMediaOverlay(media) => {
                    Some(SidebarAction::OpenMediaOverlay(media))
                }
                ServerColumnAction::SetActiveDm(room) => {
                    Some(SidebarAction::ChangeRoom(Some(room)))
                }
                ServerColumnAction::HelpHover(key) => Some(SidebarAction::HelpHover(key)),
                ServerColumnAction::OpenQuickselect => Some(SidebarAction::OpenQuickselect),
            },
            SidebarMessage::Channels(msg) => match self.channels.update(msg)? {
                ChannelsAction::JoinCall(room) => Some(SidebarAction::JoinCall(room)),
                ChannelsAction::ParticipantMenu(menu) => Some(SidebarAction::ParticipantMenu(menu)),
                ChannelsAction::SetActiveRoom(room) => Some(SidebarAction::ChangeRoom(Some(room))),
                ChannelsAction::HelpHover(key) => Some(SidebarAction::HelpHover(key)),
                ChannelsAction::ShowProfile { member, bounds } => {
                    Some(SidebarAction::ShowProfile { member, bounds })
                }
                ChannelsAction::OpenMediaOverlay(media) => {
                    Some(SidebarAction::OpenMediaOverlay(media))
                }
                ChannelsAction::SetActiveRoomAndServer(room) => {
                    Some(SidebarAction::SetActiveRoomAndServer(room))
                }
                ChannelsAction::OpenRoomSearch(params) => {
                    Some(SidebarAction::OpenRoomSearch(params))
                }
            },
            SidebarMessage::Account(msg) => match self.account.update(msg)? {
                AccountAction::OpenSettings(section) => Some(SidebarAction::OpenSettings(section)),
                AccountAction::HelpHover(help) => Some(SidebarAction::HelpHover(help)),
                AccountAction::OpenMediaOverlay(media) => {
                    Some(SidebarAction::OpenMediaOverlay(media))
                }
            },
        }
    }

    fn view(&self) -> Element<'static, SidebarMessage> {
        let theme = theme();
        let structure = structure();

        let content = w::row![
            lazy_view(self.server_column.clone(), SidebarMessage::ServerColumn),
            w::column![
                lazy_view(self.channels.clone(), SidebarMessage::Channels),
                lazy_view(self.account.clone(), SidebarMessage::Account),
            ]
            .height(Fill)
            .spacing(structure.small_gap),
        ]
        .spacing(structure.small_gap)
        .height(Fill);

        help(
            help_state(),
            theme,
            HelpKey::Sidebar(SidebarHelpKey::Sidebar),
            "The sidebar, used for room navigation",
            content,
            SidebarMessage::HelpHover,
        )
        .radius(structure.outer_border_radius)
        .boxed()
    }
}

pub fn render_mention_badge<'a, T: 'a>(
    mentions: u64,
    theme: Theme,
    structure: Structure,
) -> Element<'a, T> {
    let diameter = structure.semi_small_font_size() + structure.small_gap / 2.0;

    let text = if mentions < 10 {
        mentions.to_string()
    } else {
        "9+".to_string()
    };

    w::container(
        weighted_text(text, Weight::Bold)
            .size(structure.semi_small_font_size())
            .color(theme.solid_bg)
            .width(Fill)
            .height(Fill)
            .line_height(1.0)
            .center(),
    )
    .width(diameter)
    .height(diameter)
    .center(diameter)
    .style(move |_| ContainerStyle {
        background: Some(theme.accent.into()),
        border: border::rounded(diameter / 2.0),
        ..Default::default()
    })
    .boxed()
}
