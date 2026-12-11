use deplace_core::timeline::{
    Timeline,
    event::{TimelineEvent, TimelineEventId},
};
use enumset::{EnumSet, EnumSetType};
use macros::iced_cache;
use matrix_sdk_ui::eyeball_im::VectorDiff;
use member_list::{MemberList, MemberListAction, MemberListMessage};
use profilecard::{ProfileCard, ProfileCardAction, ProfileCardMessage};
use sweeten::widget::list;

use crate::{
    common::*, components::help_mode::ChatSidebarHelpKey, modules::home::overlay::OverlayMediaType,
};

mod member_list;
mod profilecard;

pub use member_list::render_member_numbers;

#[derive(Debug, EnumSetType, Hash)]
pub enum SidebarState {
    Member,
    MemberList,
    Pins,
    Search,
}

#[derive(Debug, Clone)]
pub enum SidebarMessage {
    DmProfileCard(ProfileCardMessage),
    PinnedDiffs(Vec<VectorDiff<Arc<TimelineEvent>>>),
    MemberList(MemberListMessage),
    HelpHover(Option<HelpKey>),
}

pub enum SidebarAction {
    Run(Task<()>),
    ShowProfile { member: Member, bounds: Rectangle },
    HelpHover(Option<HelpKey>),
    OpenMediaOverlay(OverlayMediaType),
}

#[iced_cache(Clone, Debug)]
pub struct Sidebar {
    #[hash]
    visual_state: EnumSet<SidebarState>,
    #[hash]
    currently_visible: Option<SidebarState>,

    dm_profile_card: ProfileCard,
    member_list: MemberList,

    room: DePlaceRoom,

    pinned_timeline: Option<Timeline>,
    content: list::Content<TimelineEventId, Arc<TimelineEvent>>,
    #[hash]
    pinned_messages_version: u64,
}

impl ExtraHash for Sidebar {
    fn extra_hash<H: std::hash::Hasher>(&self, state: &mut H) {
        if let Some(vis_state) = &self.currently_visible {
            match vis_state {
                SidebarState::Member => self.dm_profile_card.hash(state),
                SidebarState::MemberList => self.member_list.hash(state),
                SidebarState::Pins => {}
                SidebarState::Search => {}
            }
        }
    }
}

impl Sidebar {
    pub fn new(room: &DePlaceRoom) -> Self {
        let mut visual_state = EnumSet::new();

        if !room.is_dm() {
            visual_state.insert(SidebarState::MemberList);
        }

        Self {
            visual_state,
            currently_visible: if !room.is_dm() {
                Some(SidebarState::MemberList)
            } else {
                None
            },

            room: room.clone(),

            pinned_timeline: None,
            content: list::Content::new(),
            pinned_messages_version: 0,

            dm_profile_card: ProfileCard::new(None),
            member_list: MemberList::new(room),
        }
    }

    fn get_width(&self, structure: &Structure) -> f32 {
        let Some(state) = self.currently_visible else {
            return 0.0;
        };

        let width = structure.chat.sidebar.width;

        match state {
            SidebarState::Member => width.member,
            SidebarState::MemberList => {
                if self.room.is_dm() {
                    width.member
                } else {
                    width.member_list
                }
            }
            SidebarState::Pins => width.pinned,
            SidebarState::Search => width.search,
        }
    }

    pub fn toggle_member_list(&mut self) {
        if self.visual_state.contains(SidebarState::MemberList) {
            self.visual_state.remove(SidebarState::MemberList);
        } else {
            self.visual_state.insert(SidebarState::MemberList);
        }
        self.calculate_currently_visible();
    }

    pub fn is_visible(&self) -> bool {
        !self.visual_state.is_empty()
    }

    pub fn toggle_pins(&mut self) {
        if self.visual_state.contains(SidebarState::Pins) {
            self.visual_state.remove(SidebarState::Pins);
        } else {
            self.visual_state.insert(SidebarState::Pins);
        }
        self.calculate_currently_visible();
    }

    pub fn toggle_search(&mut self) {
        if self.visual_state.contains(SidebarState::Search) {
            self.visual_state.remove(SidebarState::Search);
        } else {
            self.visual_state.insert(SidebarState::Search);
        }
        self.calculate_currently_visible();
    }

    fn calculate_currently_visible(&mut self) {
        if self.room.is_dm() {
            self.dm_profile_card.set_member(self.room.other_dm_member());
        }

        self.currently_visible = [
            SidebarState::Member,
            SidebarState::Search,
            SidebarState::Pins,
            SidebarState::MemberList,
        ]
        .into_iter()
        .find(|&state| self.visual_state.contains(state));
    }

    pub fn load_timeline(&mut self, pinned_timeline: Timeline) {
        self.pinned_timeline = Some(pinned_timeline);
    }
}

impl IcedWidget<SidebarMessage, SidebarAction> for Sidebar {
    fn update(&mut self, message: SidebarMessage) -> Option<SidebarAction> {
        match message {
            SidebarMessage::HelpHover(key) => Some(SidebarAction::HelpHover(key)),
            SidebarMessage::MemberList(message) => match self.member_list.update(message)? {
                MemberListAction::ShowProfile { member, bounds } => {
                    Some(SidebarAction::ShowProfile { member, bounds })
                }
                MemberListAction::HelpHover(key) => Some(SidebarAction::HelpHover(key)),
                MemberListAction::OpenMediaOverlay(media) => {
                    Some(SidebarAction::OpenMediaOverlay(media))
                }
            },
            SidebarMessage::DmProfileCard(message) => {
                match self.dm_profile_card.update(message)? {
                    ProfileCardAction::Run(task) => Some(SidebarAction::Run(task)),
                    ProfileCardAction::OpenMediaOverlay(media) => {
                        Some(SidebarAction::OpenMediaOverlay(media))
                    }
                }
            }
            SidebarMessage::PinnedDiffs(diffs) => {
                let room_id = self.room.room_id().to_owned();

                tracing::debug!(
                    "Sidebar for room {} applying {} diff(s), {} messages before",
                    room_id,
                    diffs.len(),
                    self.content.len()
                );

                for diff in diffs {
                    match diff {
                        VectorDiff::Append { values } => {
                            for value in values {
                                self.content.push(value.key(), value);
                            }
                        }
                        VectorDiff::Clear => self.content = list::Content::new(),
                        VectorDiff::Insert { index, value } => {
                            self.content.insert(index, value.key(), value);
                        }
                        VectorDiff::PopBack => {
                            if !self.content.is_empty() {
                                self.content.remove(self.content.len() - 1);
                            }
                        }
                        VectorDiff::PopFront => {
                            if !self.content.is_empty() {
                                self.content.remove(0);
                            }
                        }
                        VectorDiff::PushBack { value } => {
                            self.content.push(value.key(), value);
                        }
                        VectorDiff::PushFront { value } => {
                            self.content.insert(0, value.key(), value);
                        }
                        VectorDiff::Remove { index } => {
                            self.content.remove(index);
                        }
                        VectorDiff::Reset { values } => {
                            self.content = list::Content::with_items(
                                values
                                    .into_iter()
                                    .map(|event| (event.key(), event))
                                    .collect(),
                            );
                        }
                        VectorDiff::Set { index, value } => {
                            if let Some(slot) = self.content.get_index_mut(index) {
                                *slot = value;
                            }
                        }
                        VectorDiff::Truncate { length } => {
                            while self.content.len() > length {
                                self.content.remove(self.content.len() - 1);
                            }
                        }
                    }
                }

                self.pinned_messages_version += 1;
                None
            }
        }
    }

    fn view(&self) -> iced::Element<'static, SidebarMessage> {
        let Some(state) = self.currently_visible else {
            return EMPTY_WIDGET.boxed();
        };

        let theme = theme();
        let structure = structure();

        let content: Element<'static, SidebarMessage> = match state {
            SidebarState::Member => {
                lazy_view(self.dm_profile_card.clone(), SidebarMessage::DmProfileCard)
            }
            SidebarState::MemberList => {
                if self.room.is_dm() {
                    lazy_view(self.dm_profile_card.clone(), SidebarMessage::DmProfileCard)
                } else {
                    lazy_view(self.member_list.clone(), SidebarMessage::MemberList)
                }
            }
            // TODO: Implement
            SidebarState::Pins => w::container(
                w::text("Pinned messages are not implemented yet")
                    .size(structure.font_size)
                    .color(theme.colors.warning),
            )
            .padding(structure.small_gap)
            .boxed(),
            // TODO: Implement
            SidebarState::Search => w::container(
                w::text("Search results are not implemented yet")
                    .size(structure.font_size)
                    .color(theme.colors.warning),
            )
            .padding(structure.small_gap)
            .boxed(),
        };

        help(
            help_state(),
            theme,
            HelpKey::ChatSidebar(ChatSidebarHelpKey::ChatSidebar),
            format!(
                "The chat sidebar, currently showing {}",
                match state {
                    SidebarState::Member => "a specific member",
                    SidebarState::MemberList if self.room.is_dm() => "the other member",
                    SidebarState::MemberList => "the member list",
                    SidebarState::Pins => "pinned messages",
                    SidebarState::Search => "search results",
                }
            ),
            floating_tile(theme, structure, content)
                .height(Fill)
                .width(self.get_width(&structure)),
            SidebarMessage::HelpHover,
        )
        .radius(structure.outer_border_radius)
        .boxed()
    }
}
