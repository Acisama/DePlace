use std::collections::HashMap;

use matrix_sdk::{Client, ruma::OwnedRoomId};
use ruma::events::{GlobalAccountDataEventContent, StaticEventContent};
use serde::{Deserialize, Serialize, de::DeserializeOwned};

use matrix_sdk::ruma::events::macros::EventContent;

#[derive(Debug, Serialize, Clone, Default, Deserialize, EventContent)]
#[ruma_event(type = "com.deplace.breadcrumbs", kind = GlobalAccountData)]
pub struct BreadcrumbsContent {
    #[serde(default)]
    pub(crate) recent_rooms: Vec<OwnedRoomId>,
    #[serde(default)]
    pub(crate) last_space_ids: HashMap<OwnedRoomId, OwnedRoomId>,
    #[serde(default)]
    pub(crate) last_dm_id: Option<OwnedRoomId>,
    #[serde(default)]
    pub(crate) last_single_id: Option<OwnedRoomId>,
    #[serde(default)]
    pub(crate) dms_last: bool,
}

impl BreadcrumbsContent {
    pub fn recent_rooms(&self) -> &Vec<OwnedRoomId> {
        &self.recent_rooms
    }
    pub fn last_space_ids(&self) -> &HashMap<OwnedRoomId, OwnedRoomId> {
        &self.last_space_ids
    }
    pub fn last_dm_id(&self) -> &Option<OwnedRoomId> {
        &self.last_dm_id
    }
}

#[derive(Debug, Serialize, Clone, Default, Deserialize, EventContent)]
#[ruma_event(type = "com.deplace.server_order", kind = GlobalAccountData)]
pub struct ServerOrderContent {
    #[serde(default)]
    pub servers: Vec<OwnedRoomId>,
}

pub trait DePlaceAccountData
where
    Self: StaticEventContent<IsPrefix = ruma::events::False>
        + GlobalAccountDataEventContent
        + Default
        + DeserializeOwned
        + Clone,
{
    fn fetch(client: &Client) -> impl Future<Output = Self>;
    fn set(&self, client: &Client) -> impl Future<Output = bool>;
    fn unset(client: &Client) -> impl Future<Output = bool>;
    #[allow(async_fn_in_trait)]
    async fn set_or_unset(client: &Client, value: Option<Self>) -> bool {
        match value {
            Some(value) => value.set(client).await,
            None => Self::unset(client).await,
        }
    }
}

impl<T> DePlaceAccountData for T
where
    T: StaticEventContent<IsPrefix = ruma::events::False>
        + GlobalAccountDataEventContent
        + Default
        + DeserializeOwned
        + Clone,
{
    async fn fetch(client: &Client) -> Self {
        tracing::debug!("Getting account data of type \"{}\"", T::TYPE);

        let res = client
            .account()
            .account_data::<T>()
            .await
            .map_err(|e| {
                tracing::error!("Failed to get account data for {}: {}", T::TYPE, e);
                e
            })
            .ok()
            .flatten();

        if let Some(raw) = res {
            raw.deserialize()
                .map_err(|e| {
                    tracing::error!("Failed to deserialize {}: {}", T::TYPE, e);
                    e
                })
                .unwrap_or_default()
        } else {
            tracing::debug!("No account data found for {}, using default", T::TYPE);
            T::default()
        }
    }

    async fn set(&self, client: &Client) -> bool {
        tracing::debug!("Setting acccount data of type \"{}\"", T::TYPE);
        client
            .account()
            .set_account_data(self.clone())
            .await
            .map_err(|e| tracing::error!("Failed to set account data: {}", e))
            .is_ok()
    }

    async fn unset(client: &Client) -> bool {
        tracing::debug!("Unsetting account data of type \"{}\"", T::TYPE);
        T::default().set(client).await
    }
}
