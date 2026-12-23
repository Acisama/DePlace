use super::{NumericIdInterner, TimeStamp, system::SystemEvent};
use std::sync::Arc;

use matrix_sdk_ui::timeline::{
    AnyOtherStateEventContentChange, EventTimelineItem, TimelineItem, TimelineItemContent,
    TimelineItemKind, VirtualTimelineItem,
};
use ruma::{RoomId, UserId, events::StateEventType};
use serde::Serialize;
use serde_json::{Value, json};

use crate::{
    get_change,
    helpers::get_current_and_prev,
    state::AppState,
    timeline::event::{
        FailedToParseMessageLike, FailedToParseState,
        message::{Message, reply::get_reply_details},
        read_receipts,
        rtc::RtcNotification,
        system::SystemMessage,
    },
};

use super::SimpleTimelineEvent;

impl SimpleTimelineEvent {
    pub(crate) fn from_sdk(
        item: Arc<TimelineItem>,
        room_id: &RoomId,
        own_user_id: &UserId,
        numeric_ids: &mut NumericIdInterner,
        state: &AppState,
    ) -> Self {
        match item.kind() {
            TimelineItemKind::Virtual(virtual_item) => match virtual_item {
                VirtualTimelineItem::DateDivider(millis) => SimpleTimelineEvent::DateDivider {
                    id: numeric_ids.intern(item.unique_id()),
                    date: TimeStamp::from(*millis),
                },
                VirtualTimelineItem::ReadMarker => SimpleTimelineEvent::ReadMarker,
                VirtualTimelineItem::TimelineStart => SimpleTimelineEvent::TimelineStart,
            },
            TimelineItemKind::Event(event) => {
                let timestamp = event.timestamp().into();

                let get_member = |id: &UserId| state.profile_store_ref().get_member(room_id, id);

                let sender = get_member(event.sender());
                let source = get_raw_json(event, room_id);

                let id = numeric_ids.intern(item.unique_id());
                let event_id = event.event_id().map(|id| Arc::new(id.to_owned()));

                macro_rules! system {
                    ($content:expr) => {
                        SimpleTimelineEvent::System(Arc::new(SystemEvent::new(
                            id,
                            timestamp,
                            sender,
                            event_id,
                            source,
                            read_receipts(event, room_id, state),
                            $content,
                        )))
                    };
                }

                match event.content() {
                    TimelineItemContent::CallInvite => system!(SystemMessage::CallInvite),
                    TimelineItemContent::FailedToParseMessageLike { event_type, error } => {
                        SimpleTimelineEvent::FailedToParseMessageLike(Arc::new(
                            FailedToParseMessageLike {
                                id,
                                event_type: Arc::new(event_type.to_string()),
                                error: Arc::new(error.to_string()),
                            },
                        ))
                    }
                    TimelineItemContent::FailedToParseState {
                        event_type,
                        state_key,
                        error,
                    } => SimpleTimelineEvent::FailedToParseState(Arc::new(FailedToParseState {
                        id,
                        event_type: Arc::new(event_type.to_string()),
                        state_key: Arc::new(state_key.to_string()),
                        error: Arc::new(error.to_string()),
                    })),
                    TimelineItemContent::MembershipChange(c) => {
                        let subject = get_member(c.user_id());
                        system!(SystemMessage::MembershipChange(
                            Box::new(c.clone()),
                            subject
                        ))
                    }
                    TimelineItemContent::OtherState(other) => match other.content() {
                        AnyOtherStateEventContentChange::PolicyRuleRoom(_) => {
                            system!(SystemMessage::PolicyRuleRoom)
                        }
                        AnyOtherStateEventContentChange::PolicyRuleServer(_) => {
                            system!(SystemMessage::PolicyRuleServer)
                        }
                        AnyOtherStateEventContentChange::PolicyRuleUser(_) => {
                            system!(SystemMessage::PolicyRuleUser)
                        }
                        AnyOtherStateEventContentChange::RoomAvatar(change) => {
                            let change = get_change!(change, |c| c.url.clone());
                            let text = Arc::new(change.display_string("the room's avatar"));
                            system!(SystemMessage::RoomAvatar { change, text })
                        }
                        AnyOtherStateEventContentChange::RoomCanonicalAlias(change) => {
                            let change = get_change!(change, |c| c.alias.clone());
                            let text =
                                Arc::new(change.display_string("the room's canonical alias"));
                            system!(SystemMessage::RoomCanonicalAlias { change, text })
                        }
                        AnyOtherStateEventContentChange::RoomCreate(_) => {
                            system!(SystemMessage::RoomCreate)
                        }
                        AnyOtherStateEventContentChange::RoomEncryption(_) => {
                            system!(SystemMessage::RoomEncryption)
                        }
                        AnyOtherStateEventContentChange::RoomGuestAccess(change) => {
                            let change = get_current_and_prev(
                                change,
                                |c| Some(c.guest_access.clone()),
                                |c| c.guest_access.clone(),
                            );
                            let text = Arc::new(change.display_string("the room's guest access"));
                            system!(SystemMessage::RoomGuestAccess { change, text })
                        }
                        AnyOtherStateEventContentChange::RoomHistoryVisibility(change) => {
                            let change =
                                get_change!(change, |c| Some(c.history_visibility.clone()));
                            let text =
                                Arc::new(change.display_string("the room's history visibility"));
                            system!(SystemMessage::RoomHistoryVisibility { change, text })
                        }
                        AnyOtherStateEventContentChange::RoomJoinRules(change) => {
                            let change = get_change!(change, |c| Some(c.join_rule.clone()));
                            let text = Arc::new(change.display_string_with_render_fn(
                                |c| c.as_str().to_string(),
                                "the room's join rules",
                            ));
                            system!(SystemMessage::RoomJoinRules { change, text })
                        }
                        AnyOtherStateEventContentChange::RoomName(change) => {
                            let change = get_current_and_prev(
                                change,
                                |c| Some(c.name.clone()),
                                |c| c.name.clone(),
                            );
                            let text = Arc::new(change.display_string("the room's name"));
                            system!(SystemMessage::RoomName { change, text })
                        }
                        AnyOtherStateEventContentChange::RoomPinnedEvents(_) => {
                            system!(SystemMessage::RoomPinnedEvents)
                        }
                        AnyOtherStateEventContentChange::RoomPowerLevels(_) => {
                            system!(SystemMessage::RoomPowerLevels)
                        }
                        AnyOtherStateEventContentChange::RoomServerAcl(_) => {
                            system!(SystemMessage::RoomServerAcl)
                        }
                        AnyOtherStateEventContentChange::RoomThirdPartyInvite(_) => {
                            system!(SystemMessage::RoomThirdPartyInvite)
                        }
                        AnyOtherStateEventContentChange::RoomTombstone(_) => {
                            system!(SystemMessage::RoomTombstone)
                        }
                        AnyOtherStateEventContentChange::RoomTopic(change) => {
                            let change = get_current_and_prev(
                                change,
                                |c| Some(c.topic.clone()),
                                |c| c.topic.clone(),
                            );
                            let text = Arc::new(change.display_string("the room's topic"));
                            system!(SystemMessage::RoomTopic { change, text })
                        }
                        AnyOtherStateEventContentChange::SpaceChild(_) => {
                            system!(SystemMessage::SpaceChild)
                        }
                        AnyOtherStateEventContentChange::SpaceParent(_) => {
                            system!(SystemMessage::SpaceParent)
                        }
                        other => match other.event_type() {
                            StateEventType::CallMember => {
                                system!(SystemMessage::CallMember)
                            }
                            _ => {
                                system!(SystemMessage::Custom {
                                    event_type: other.event_type().to_string()
                                })
                            }
                        },
                    },
                    TimelineItemContent::ProfileChange(p) => {
                        system!(SystemMessage::ProfileChange(Box::new(p.clone())))
                    }
                    TimelineItemContent::RtcNotification {
                        call_intent,
                        declined_by,
                        active_call_info,
                    } => SimpleTimelineEvent::RtcNotification(Arc::new(RtcNotification::new(
                        id,
                        timestamp,
                        call_intent,
                        declined_by,
                        active_call_info
                            .as_ref()
                            .map(|i| i.active_members.iter().collect::<Vec<_>>()),
                        active_call_info
                            .as_ref()
                            .and_then(|i| i.call_started_ts_millis),
                        own_user_id,
                        get_member,
                    ))),
                    TimelineItemContent::MsgLike(m) => SimpleTimelineEvent::Message {
                        message: Arc::new(Message::from_msglike(
                            id,
                            m,
                            timestamp,
                            source,
                            event,
                            room_id,
                            own_user_id,
                            state,
                            event_id,
                        )),
                        replies_to: m.in_reply_to.as_ref().map(|details| {
                            Arc::new(get_reply_details(
                                details,
                                state.profile_store_ref(),
                                room_id,
                            ))
                        }),
                    },
                }
            }
        }
    }
}

#[derive(Serialize)]
struct OrderedEvent {
    #[serde(rename = "type")]
    event_type: Value,
    sender: Value,
    content: Value,
    origin_server_ts: Value,
    #[serde(skip_serializing_if = "Option::is_none")]
    unsigned: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    event_id: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    room_id: Option<String>,
    #[serde(flatten)]
    extra: serde_json::Map<String, Value>,
}

fn get_raw_json(event: &EventTimelineItem, room_id: &RoomId) -> Option<Arc<String>> {
    let raw_str = event.original_json()?.json().get();

    let mut raw_map = serde_json::from_str::<Value>(raw_str)
        .ok()
        .and_then(|v| v.as_object().cloned())
        .unwrap_or_default();

    let event_type = raw_map.remove("type").unwrap_or(json!("m.room.message"));
    let content = raw_map.remove("content").unwrap_or(json!({}));
    let unsigned = raw_map.remove("unsigned");
    let sender = raw_map.remove("sender").unwrap_or(json!(event.sender()));
    let event_id = raw_map.remove("event_id");

    let ordered_event = OrderedEvent {
        event_type,
        sender,
        content,
        origin_server_ts: json!(event.timestamp().as_secs()),
        unsigned,
        event_id,
        room_id: Some(room_id.to_string()),
        extra: raw_map,
    };

    let display_string = serde_json::to_string_pretty(&ordered_event).ok()?;
    Some(Arc::new(display_string))
}
