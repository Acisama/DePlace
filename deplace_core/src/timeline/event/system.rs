use std::{
    hash::{Hash, Hasher},
    sync::Arc,
};

use enumset::EnumSet;
use matrix_sdk_ui::timeline::{MemberProfileChange, RoomMembershipChange};
use ruma::{
    OwnedEventId, OwnedMxcUri, OwnedRoomAliasId,
    events::room::{guest_access::GuestAccess, history_visibility::HistoryVisibility},
    room::JoinRule,
};

use crate::{
    Member, colors::DePlaceColor, helpers::EventChange, settings::SystemMessageType, theme::Theme,
};

use super::TimeStamp;

#[derive(Debug)]
pub struct SystemEvent {
    pub(crate) id: u64,
    timestamp: TimeStamp,

    sender: Member,
    event_id: Option<Arc<OwnedEventId>>,

    source: Option<Arc<String>>,
    message: SystemMessage,

    // This row shows no receipts, so the timeline moves them to the last
    // message above.
    read_by: Vec<(Member, Arc<String>)>,
}

impl SystemEvent {
    pub(crate) fn new(
        id: u64,
        timestamp: TimeStamp,
        sender: Member,
        event_id: Option<Arc<OwnedEventId>>,
        source: Option<Arc<String>>,
        read_by: Vec<(Member, Arc<String>)>,
        message: SystemMessage,
    ) -> Self {
        Self {
            id,
            timestamp,
            sender,
            event_id,
            source,
            message,
            read_by,
        }
    }

    pub fn read_by(&self) -> &[(Member, Arc<String>)] {
        &self.read_by
    }

    pub fn id(&self) -> u64 {
        self.id
    }

    pub fn timestamp(&self) -> TimeStamp {
        self.timestamp
    }

    pub fn sender(&self) -> &Member {
        &self.sender
    }

    pub fn source(&self) -> Option<Arc<String>> {
        self.source.clone()
    }

    pub fn message(&self) -> &SystemMessage {
        &self.message
    }

    pub fn event_id_ref(&self) -> Option<&Arc<OwnedEventId>> {
        self.event_id.as_ref()
    }

    pub fn event_id(&self) -> Option<Arc<OwnedEventId>> {
        self.event_id.clone()
    }

    // TODO: Implement this
    pub fn copyable_text(&self) -> Option<Arc<String>> {
        None
    }

    pub(crate) fn should_show(&self, system_messages_to_show: EnumSet<SystemMessageType>) -> bool {
        system_messages_to_show.contains(self.message().into())
    }
}

// `message` is deliberately not hashed: a system event (membership change,
// room name change, ...) describes something that already happened and is
// never mutated in place for the same `id`, unlike a `Message`. That also
// sidesteps `RoomMembershipChange`/`MemberProfileChange` (matrix-sdk-ui) and
// `GuestAccess`/`HistoryVisibility`/`JoinRule` (ruma) not implementing `Hash`.
impl Hash for SystemEvent {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.id.hash(state);
        self.source.hash(state);
        // Live, so a display name/color change still invalidates the render cache.
        self.sender.hash_selective(state, false, true, true);
    }
}

#[derive(Debug)]
pub enum SystemMessage {
    MembershipChange(Box<RoomMembershipChange>, Member),
    ProfileChange(Box<MemberProfileChange>),
    CallInvite,
    CallMember,
    Custom {
        event_type: String,
    },

    PolicyRuleRoom,
    PolicyRuleServer,
    PolicyRuleUser,
    RoomAvatar {
        change: EventChange<OwnedMxcUri>,
        text: Arc<String>,
    },
    RoomCanonicalAlias {
        change: EventChange<OwnedRoomAliasId>,
        text: Arc<String>,
    },
    RoomCreate,
    RoomEncryption,
    RoomGuestAccess {
        change: EventChange<GuestAccess>,
        text: Arc<String>,
    },
    RoomHistoryVisibility {
        change: EventChange<HistoryVisibility>,
        text: Arc<String>,
    },
    RoomJoinRules {
        change: EventChange<JoinRule>,
        text: Arc<String>,
    },
    RoomName {
        change: EventChange<String>,
        text: Arc<String>,
    },
    RoomPinnedEvents,
    RoomPowerLevels,
    RoomServerAcl,
    RoomThirdPartyInvite,
    RoomTombstone,
    RoomTopic {
        change: EventChange<String>,
        text: Arc<String>,
    },
    SpaceChild,
    SpaceParent,
}

impl SystemMessage {
    pub fn icon(&self) -> &'static str {
        match self {
            SystemMessage::CallInvite => phosphor_svgs::icon::phone_call::FILL,
            SystemMessage::CallMember => phosphor_svgs::icon::phone_call::FILL,
            SystemMessage::MembershipChange(..) => phosphor_svgs::icon::users::FILL,
            SystemMessage::ProfileChange(_) => phosphor_svgs::icon::user_circle::FILL,
            SystemMessage::Custom { .. } => phosphor_svgs::icon::code::FILL,
            SystemMessage::PolicyRuleRoom => phosphor_svgs::icon::scales::FILL,
            SystemMessage::PolicyRuleServer => phosphor_svgs::icon::database::FILL,
            SystemMessage::PolicyRuleUser => phosphor_svgs::icon::shield_check::FILL,
            SystemMessage::RoomAvatar { .. } => phosphor_svgs::icon::image::FILL,
            SystemMessage::RoomCanonicalAlias { .. } => phosphor_svgs::icon::at::FILL,
            SystemMessage::RoomCreate => phosphor_svgs::icon::plus_circle::FILL,
            SystemMessage::RoomEncryption => phosphor_svgs::icon::lock_key::FILL,
            SystemMessage::RoomGuestAccess { change, .. } => match change.current() {
                Some(GuestAccess::CanJoin) => phosphor_svgs::icon::door_open::FILL,
                _ => phosphor_svgs::icon::door::FILL,
            },
            SystemMessage::RoomHistoryVisibility { change, .. } => match change.current() {
                Some(HistoryVisibility::Invited) => phosphor_svgs::icon::eye::FILL,
                Some(HistoryVisibility::Shared) => phosphor_svgs::icon::eye_slash::FILL,
                _ => phosphor_svgs::icon::eye_closed::FILL,
            },
            SystemMessage::RoomJoinRules { change, .. } => match change.current() {
                Some(JoinRule::Public) => phosphor_svgs::icon::shield::FILL,
                Some(JoinRule::Private) => phosphor_svgs::icon::shield_slash::FILL,
                Some(JoinRule::Knock) => phosphor_svgs::icon::shield_checkered::FILL,
                Some(JoinRule::Restricted(_)) | Some(JoinRule::KnockRestricted(_)) => {
                    phosphor_svgs::icon::shield_warning::FILL
                }
                _ => phosphor_svgs::icon::shield_slash::FILL,
            },
            SystemMessage::RoomName { .. } => phosphor_svgs::icon::tag::FILL,
            SystemMessage::RoomPinnedEvents => phosphor_svgs::icon::push_pin::FILL,
            SystemMessage::RoomPowerLevels => phosphor_svgs::icon::lightning::FILL,
            SystemMessage::RoomServerAcl => phosphor_svgs::icon::prohibit::FILL,
            SystemMessage::RoomThirdPartyInvite => phosphor_svgs::icon::ticket::FILL,
            SystemMessage::RoomTombstone => phosphor_svgs::icon::skull::FILL,
            SystemMessage::RoomTopic { .. } => phosphor_svgs::icon::chats::FILL,
            SystemMessage::SpaceChild => phosphor_svgs::icon::git_commit::FILL,
            SystemMessage::SpaceParent => phosphor_svgs::icon::tree_structure::FILL,
        }
    }

    pub fn icon_color(&self, theme: Theme) -> DePlaceColor {
        match self {
            SystemMessage::CallInvite => theme.text.dim,
            SystemMessage::CallMember => theme.text.dim,
            SystemMessage::MembershipChange(..) => theme.text.dim,
            SystemMessage::ProfileChange(_) => theme.text.dim,
            SystemMessage::Custom { .. } => theme.colors.warning,
            SystemMessage::PolicyRuleRoom => theme.text.dim,
            SystemMessage::PolicyRuleServer => theme.text.dim,
            SystemMessage::PolicyRuleUser => theme.text.dim,
            SystemMessage::RoomAvatar { .. } => theme.text.dim,
            SystemMessage::RoomCanonicalAlias { .. } => theme.text.dim,
            SystemMessage::RoomCreate => theme.text.dim,
            SystemMessage::RoomEncryption => theme.text.dim,
            SystemMessage::RoomGuestAccess { .. } => theme.text.dim,
            SystemMessage::RoomHistoryVisibility { .. } => theme.text.dim,
            SystemMessage::RoomJoinRules { .. } => theme.text.dim,
            SystemMessage::RoomName { .. } => theme.text.dim,
            SystemMessage::RoomPinnedEvents => theme.text.dim,
            SystemMessage::RoomPowerLevels => theme.text.dim,
            SystemMessage::RoomServerAcl => theme.text.dim,
            SystemMessage::RoomThirdPartyInvite => theme.text.dim,
            SystemMessage::RoomTombstone => theme.text.dim,
            SystemMessage::RoomTopic { .. } => theme.text.dim,
            SystemMessage::SpaceChild => theme.text.dim,
            SystemMessage::SpaceParent => theme.text.dim,
        }
    }
}

impl From<&SystemMessage> for SystemMessageType {
    fn from(value: &SystemMessage) -> Self {
        match value {
            SystemMessage::MembershipChange(_, _) => SystemMessageType::MembershipChange,
            SystemMessage::ProfileChange(_) => SystemMessageType::ProfileChange,
            SystemMessage::CallInvite => SystemMessageType::CallInvite,
            SystemMessage::CallMember => SystemMessageType::CallMember,
            SystemMessage::Custom { .. } => SystemMessageType::Custom,
            SystemMessage::PolicyRuleRoom => SystemMessageType::PolicyRuleRoom,
            SystemMessage::PolicyRuleServer => SystemMessageType::PolicyRuleServer,
            SystemMessage::PolicyRuleUser => SystemMessageType::PolicyRuleUser,
            SystemMessage::RoomAvatar { .. } => SystemMessageType::RoomAvatar,
            SystemMessage::RoomCanonicalAlias { .. } => SystemMessageType::RoomCanonicalAlias,
            SystemMessage::RoomCreate => SystemMessageType::RoomCreate,
            SystemMessage::RoomEncryption => SystemMessageType::RoomEncryption,
            SystemMessage::RoomGuestAccess { .. } => SystemMessageType::RoomGuestAccess,
            SystemMessage::RoomHistoryVisibility { .. } => SystemMessageType::RoomHistoryVisibility,
            SystemMessage::RoomJoinRules { .. } => SystemMessageType::RoomJoinRules,
            SystemMessage::RoomName { .. } => SystemMessageType::RoomName,
            SystemMessage::RoomPinnedEvents => SystemMessageType::RoomPinnedEvents,
            SystemMessage::RoomPowerLevels => SystemMessageType::RoomPowerLevels,
            SystemMessage::RoomServerAcl => SystemMessageType::RoomServerAcl,
            SystemMessage::RoomThirdPartyInvite => SystemMessageType::RoomThirdPartyInvite,
            SystemMessage::RoomTombstone => SystemMessageType::RoomTombstone,
            SystemMessage::RoomTopic { .. } => SystemMessageType::RoomTopic,
            SystemMessage::SpaceChild => SystemMessageType::SpaceChild,
            SystemMessage::SpaceParent => SystemMessageType::SpaceParent,
        }
    }
}
