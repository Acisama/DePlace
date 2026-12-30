use std::{hash::Hash, sync::Arc, time::Duration};

use futures::{Stream, stream::poll_fn};
use matrix_sdk::{Client, Result};
use ruma::{
    OwnedRoomAliasId, OwnedRoomId, OwnedServerName, OwnedUserId,
    api::client::{
        directory::get_public_rooms_filtered::v3::Request as PublicRoomsFilterRequest,
        user_directory::search_users::v3::{Request as SearchUsersRequest, User as SearchedUser},
    },
    directory::{Filter, PublicRoomsChunk, RoomTypeFilter},
    room::{JoinRuleKind, RoomType},
};
use tokio::{
    sync::mpsc::{UnboundedSender, unbounded_channel},
    task::JoinHandle,
};

use crate::{
    AnyProfile, ProfileLike,
    colors::DePlaceColor,
    media::{ProfileAvatars, cache::ImageCache},
    polyicon::PolyIcon,
    state::AppState,
};

#[derive(Clone, Debug, PartialEq)]
pub struct RoomPreview {
    pub room_id: OwnedRoomId,
    pub display_name: String,
    pub topic: Option<String>,
    pub alias: Option<OwnedRoomAliasId>,
    pub join_rule: JoinRuleKind,
    pub is_space: bool,
    pub joined_members: u64,

    pub color: DePlaceColor,
    pub avatars: Option<ProfileAvatars>,
}

impl Hash for RoomPreview {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.room_id.hash(state);
        self.display_name.hash(state);
        self.avatars.hash(state);
    }
}

impl RoomPreview {
    fn from_chunk(chunk: PublicRoomsChunk, cache: &ImageCache) -> Self {
        let is_space = matches!(chunk.room_type, Some(RoomType::Space));
        let display_name = chunk
            .name
            .clone()
            .unwrap_or_else(|| chunk.room_id.to_string());
        let color = DePlaceColor::from(chunk.room_id.as_str());
        let avatars = chunk
            .avatar_url
            .clone()
            .map(|url| ProfileAvatars::get(cache, url, chunk.room_id.as_str()));

        Self {
            is_space,
            display_name,
            color,
            avatars,
            room_id: chunk.room_id,
            topic: chunk.topic,
            alias: chunk.canonical_alias,
            join_rule: chunk.join_rule,
            joined_members: chunk.num_joined_members.into(),
        }
    }
}

impl ProfileLike for RoomPreview {
    fn icon_border_radius_ratio(&self) -> f32 {
        0.25
    }

    fn displayname(&self) -> String {
        self.display_name.clone()
    }

    fn avatars(&self) -> Option<ProfileAvatars> {
        self.avatars.clone()
    }

    fn initial(&self) -> String {
        self.display_name
            .chars()
            .next()
            .and_then(|c| c.to_uppercase().next())
            .unwrap_or('?')
            .to_string()
    }

    fn icon(&self) -> PolyIcon {
        PolyIcon::from(self.room_id.as_str())
    }

    fn name_color(&self) -> DePlaceColor {
        self.color
    }

    fn banner_color(&self) -> DePlaceColor {
        self.color
    }
}

#[derive(Clone, Debug, PartialEq, Hash)]
pub struct UserPreview {
    pub user_id: OwnedUserId,
    pub display_name: String,

    pub color: DePlaceColor,
    pub avatars: Option<ProfileAvatars>,
}

impl UserPreview {
    fn from_user(user: SearchedUser, cache: &ImageCache) -> Self {
        let display_name = user
            .display_name
            .clone()
            .unwrap_or_else(|| user.user_id.to_string());
        let color = DePlaceColor::from(user.user_id.as_str());
        let avatars = user
            .avatar_url
            .clone()
            .map(|url| ProfileAvatars::get(cache, url, user.user_id.as_str()));

        Self {
            user_id: user.user_id,
            display_name,
            color,
            avatars,
        }
    }
}

impl ProfileLike for UserPreview {
    fn icon_border_radius_ratio(&self) -> f32 {
        0.5
    }

    fn displayname(&self) -> String {
        self.display_name.clone()
    }

    fn avatars(&self) -> Option<ProfileAvatars> {
        self.avatars.clone()
    }

    fn initial(&self) -> String {
        self.display_name
            .chars()
            .next()
            .and_then(|c| c.to_uppercase().next())
            .unwrap_or('?')
            .to_string()
    }

    fn icon(&self) -> PolyIcon {
        PolyIcon::from(self.user_id.as_str())
    }

    fn name_color(&self) -> DePlaceColor {
        self.color
    }

    fn banner_color(&self) -> DePlaceColor {
        self.color
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum SearchUpdate {
    Clear,
    Append(Vec<(Arc<String>, AnyProfile)>),
    Reset(Vec<(Arc<String>, AnyProfile)>),
}

/// What a [`RoomSearch`] should look for.
#[derive(Clone, Debug, Copy, PartialEq, Eq, Hash, Default)]
pub enum RoomSearchParams {
    #[default]
    Users,
    RoomsAndSpaces {
        rooms: bool,
        spaces: bool,
    },
}

impl RoomSearchParams {
    fn room_types(self) -> Vec<RoomTypeFilter> {
        match self {
            Self::Users => vec![],
            Self::RoomsAndSpaces { rooms, spaces } => {
                let mut room_types = Vec::new();
                if rooms {
                    room_types.push(RoomTypeFilter::Default);
                }
                if spaces {
                    room_types.push(RoomTypeFilter::Space);
                }
                room_types
            }
        }
    }

    pub fn is_users(self) -> bool {
        matches!(self, Self::Users)
    }

    pub fn users() -> Self {
        Self::Users
    }

    pub fn spaces() -> Self {
        Self::RoomsAndSpaces {
            rooms: false,
            spaces: true,
        }
    }

    pub fn rooms() -> Self {
        Self::RoomsAndSpaces {
            rooms: true,
            spaces: false,
        }
    }

    pub fn rooms_and_spaces(rooms: bool, spaces: bool) -> Self {
        if !rooms && !spaces {
            return Self::Users;
        }
        Self::RoomsAndSpaces { rooms, spaces }
    }

    pub fn toggle_rooms(&mut self) {
        *self = match self {
            Self::Users => Self::rooms(),
            Self::RoomsAndSpaces { rooms, spaces } => Self::rooms_and_spaces(!*rooms, *spaces),
        };
    }

    pub fn toggle_spaces(&mut self) {
        *self = match self {
            Self::Users => Self::spaces(),
            Self::RoomsAndSpaces { rooms, spaces } => Self::rooms_and_spaces(*rooms, !*spaces),
        };
    }

    pub fn toggle_users(&mut self) {
        *self = match self {
            Self::Users => Self::rooms_and_spaces(true, true),
            Self::RoomsAndSpaces { .. } => Self::Users,
        };
    }

    pub fn search_placeholder(&self) -> &'static str {
        match self {
            Self::Users => "Search users...",
            Self::RoomsAndSpaces {
                rooms: false,
                spaces: true,
            } => "Search spaces...",
            Self::RoomsAndSpaces { .. } => "Search rooms...",
        }
    }

    pub fn is_rooms(&self) -> bool {
        matches!(self, Self::RoomsAndSpaces { rooms: true, .. })
    }

    pub fn is_spaces(&self) -> bool {
        matches!(self, Self::RoomsAndSpaces { spaces: true, .. })
    }
}

#[derive(Default, Debug)]
enum RoomDirectoryState {
    /// The search has more pages and contains the next token to be used in
    /// the next page request.
    Next(String),
    /// The search has reached the end.
    End,
    /// The search is in a starting state, and has yet to fetch the first
    /// page.
    #[default]
    Start,
}

impl RoomDirectoryState {
    fn next_token(&self) -> Option<&str> {
        if let Self::Next(next_token) = &self {
            Some(next_token)
        } else {
            None
        }
    }

    fn is_at_end(&self) -> bool {
        matches!(self, Self::End)
    }
}

/// There's no pagination token for the user directory.
#[derive(Default, Debug)]
enum UserSearchState {
    /// Yet to fetch the first page.
    #[default]
    Start,
    /// The last response was truncated by the limit, so there's more to
    /// find by asking again with a bigger one.
    More,
    /// The last response wasn't truncated; nothing more to find.
    End,
}

impl UserSearchState {
    fn is_at_end(&self) -> bool {
        matches!(self, Self::End)
    }
}

/// Searches either the public room directory (optionally restricted to
/// spaces, non-space rooms, or both) or the user directory. Results are
/// pushed incrementally to `sender` as [`SearchUpdate`]s rather than
/// returned.
#[derive(Clone)]
pub struct RoomSearch {
    handle: tokio::runtime::Handle,
    client: Client,
    sender: UnboundedSender<SearchUpdate>,

    server: Option<OwnedServerName>,
    batch_size: u32,

    room_directory_state: Arc<RoomDirectoryState>,

    user_search_state: Arc<UserSearchState>,
    user_limit: u32,

    image_cache: Arc<ImageCache>,
}

impl RoomSearch {
    pub fn new(state: &AppState) -> (Self, impl Stream<Item = SearchUpdate> + use<>) {
        let (sender, mut receiver) = unbounded_channel();
        let search = Self {
            handle: state.inner.tokio_handle.clone(),
            client: state.client(),
            image_cache: state.clone_image_cache(),

            sender,

            server: None,
            batch_size: 0,

            room_directory_state: Arc::new(RoomDirectoryState::default()),

            user_search_state: Arc::new(UserSearchState::default()),
            user_limit: 0,
        };

        let stream = poll_fn(move |cx| receiver.poll_recv(cx));

        (search, stream)
    }

    pub fn clear(&mut self) {
        self.sender.send(SearchUpdate::Clear).ok();
        self.room_directory_state = Arc::new(RoomDirectoryState::default());
        self.user_search_state = Arc::new(UserSearchState::default());
    }

    pub fn spawn_search(
        &mut self,
        params: RoomSearchParams,
        search_term: String,
        batch_size: u32,
        via_server: Option<OwnedServerName>,
    ) -> JoinHandle<()> {
        let mut clone = self.clone();
        self.handle.spawn(async move {
            if let Err(e) = clone
                .search(params, search_term, batch_size, via_server)
                .await
            {
                tracing::error!("Search failed: {:?}", e);
            }
        })
    }

    pub async fn search(
        &mut self,
        params: RoomSearchParams,
        search_term: String,
        batch_size: u32,
        via_server: Option<OwnedServerName>,
    ) -> Result<()> {
        self.batch_size = batch_size;
        self.server = via_server;

        self.room_directory_state = Arc::new(RoomDirectoryState::default());
        self.user_search_state = Arc::new(UserSearchState::default());
        self.user_limit = batch_size;

        let sender = self.sender.clone();
        let next_page = self.next_page(params, search_term);
        tokio::pin!(next_page);

        tokio::select! {
            result = &mut next_page => return result,
            _ = tokio::time::sleep(Duration::from_millis(50)) => {
                sender.send(SearchUpdate::Clear).ok();
            }
        }

        next_page.await
    }

    pub async fn next_page(&mut self, params: RoomSearchParams, search_term: String) -> Result<()> {
        if params.is_users() {
            self.next_user_page(search_term).await
        } else {
            self.next_room_page(params, search_term).await
        }
    }

    async fn next_room_page(
        &mut self,
        params: RoomSearchParams,
        search_term: String,
    ) -> Result<()> {
        if self.room_directory_state.is_at_end() {
            return Ok(());
        }

        let mut filter = Filter::new();
        if !search_term.is_empty() {
            filter.generic_search_term = Some(search_term.clone());
        }
        filter.room_types = params.room_types();

        let mut request = PublicRoomsFilterRequest::new();
        request.filter = filter;
        request.server = self.server.clone();
        request.limit = Some(self.batch_size.into());
        request.since = self
            .room_directory_state
            .next_token()
            .map(ToOwned::to_owned);

        let response = self.client.public_rooms_filtered(request).await?;

        self.room_directory_state = match response.next_batch {
            Some(next_token) => Arc::new(RoomDirectoryState::Next(next_token)),
            None => Arc::new(RoomDirectoryState::End),
        };

        let rooms = response
            .chunk
            .into_iter()
            .map(|chunk| {
                let preview = RoomPreview::from_chunk(chunk, &self.image_cache);
                let key = Arc::new(preview.room_id.to_string());
                (key, AnyProfile::RoomPreview(preview))
            })
            .collect();

        self.sender.send(SearchUpdate::Append(rooms)).ok();

        Ok(())
    }

    async fn next_user_page(&mut self, search_term: String) -> Result<()> {
        if self.user_search_state.is_at_end() {
            return Ok(());
        }
        if matches!(self.user_search_state.as_ref(), UserSearchState::More) {
            self.user_limit = self.user_limit.saturating_mul(2);
        }

        let mut request = SearchUsersRequest::new(search_term.clone());
        request.limit = self.user_limit.into();

        let response = self.client.send(request).await?;

        self.user_search_state = if response.limited {
            Arc::new(UserSearchState::More)
        } else {
            Arc::new(UserSearchState::End)
        };

        let users = response
            .results
            .into_iter()
            .map(|user| {
                let preview = UserPreview::from_user(user, &self.image_cache);
                let key = Arc::new(preview.user_id.to_string());
                (key, AnyProfile::UserPreview(preview))
            })
            .collect();

        // A bigger limit isn't guaranteed to return the previous results
        // as a prefix, so resync the frontend instead of appending.
        self.sender.send(SearchUpdate::Reset(users)).ok();

        Ok(())
    }

    /// Get whether the search is at the last page.
    pub fn is_at_last_page(&self, params: RoomSearchParams) -> bool {
        if params.is_users() {
            self.user_search_state.is_at_end()
        } else {
            self.room_directory_state.is_at_end()
        }
    }
}
