use std::hash::{Hash, Hasher};

use ruma::{
    MilliSecondsSinceUnixEpoch, OwnedUserId, UserId, events::rtc::notification::CallIntent,
};

use crate::Member;

use super::TimeStamp;

#[derive(Debug)]
pub struct RtcNotification {
    id: u64,
    timestamp: TimeStamp,
    call_intent: Option<CallIntent>,
    call_started: Option<TimeStamp>,
    active_members: Option<Vec<Member>>,
    declined_by_user: bool,
    user_is_in_call: bool,
}

impl RtcNotification {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        id: u64,
        timestamp: TimeStamp,
        call_intent: &Option<CallIntent>,
        declined_by: &[OwnedUserId],
        active_members: Option<Vec<&OwnedUserId>>,
        call_started_at: Option<MilliSecondsSinceUnixEpoch>,
        own_user_id: &UserId,
        get_member: impl Fn(&UserId) -> Member,
    ) -> Self {
        let mut user_is_in_call = false;
        let active_members = active_members.as_ref().map(|members| {
            members
                .iter()
                .map(|m| {
                    if *m == own_user_id {
                        user_is_in_call = true;
                    }
                    get_member(m)
                })
                .collect()
        });

        Self {
            id,
            timestamp,
            call_intent: call_intent.clone(),
            call_started: call_started_at.map(|t| t.into()),
            active_members,
            declined_by_user: declined_by.iter().any(|m| m == own_user_id),
            user_is_in_call,
        }
    }

    pub fn id(&self) -> u64 {
        self.id
    }

    pub fn call_intent(&self) -> &Option<CallIntent> {
        &self.call_intent
    }

    pub fn call_started(&self) -> &Option<TimeStamp> {
        &self.call_started
    }

    pub fn active_members(&self) -> &Option<Vec<Member>> {
        &self.active_members
    }

    pub fn declined_by_user(&self) -> bool {
        self.declined_by_user
    }

    pub fn user_is_in_call(&self) -> bool {
        self.user_is_in_call
    }

    pub fn call_is_ongoing(&self) -> bool {
        self.call_started.is_some()
    }

    pub fn timestamp(&self) -> TimeStamp {
        self.timestamp
    }
}

// `CallIntent` (ruma) is a string enum that doesn't implement `Hash`, so this
// is hashed by hand instead of derived.
impl Hash for RtcNotification {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.id.hash(state);
        self.call_intent
            .as_ref()
            .map(CallIntent::as_str)
            .hash(state);
        self.call_started.hash(state);
        self.active_members.hash(state);
        self.declined_by_user.hash(state);
        self.user_is_in_call.hash(state);
    }
}
