use matrix_sdk::Room;

use crate::Member;

use super::notifications::NotificationCounts;

#[derive(Clone, Debug, PartialEq)]
pub struct RoomLive {
    pub(crate) notification_counts: NotificationCounts,
    pub(crate) typing_users: Vec<Member>,
}

impl RoomLive {
    pub fn new(room: &Room) -> Self {
        Self {
            notification_counts: room.unread_notification_counts().into(),
            typing_users: Vec::new(),
        }
    }

    pub fn notification_counts(&self) -> NotificationCounts {
        self.notification_counts
    }
}
