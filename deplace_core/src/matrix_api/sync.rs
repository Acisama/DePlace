use std::collections::HashSet;
use std::{
    pin::pin,
    sync::Arc,
    sync::atomic::{AtomicBool, AtomicU64, Ordering},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use crate::audio::AudioThread;
use crate::call::play_signature_samples;
use crate::media::ProfileAvatars;
use crate::member::ProfileStore;
use crate::member::user_data::handle_presence_update;
use crate::room::call::{CallMember, CallMembers};
use crate::room::info::OwnRoomState;
use crate::room::notifications::NotificationCounts;
use crate::state::UserDevice;
use crate::synth::SignatureEvent;
use crate::{
    matrix_api::{hierarchy::run_space_hierarchy_update, save_session},
    notifications::on_message,
    state::AppState,
};
use futures_util::StreamExt;
use matrix_sdk::{
    Client,
    config::{SyncSettings, SyncToken},
    ruma::{events::macros::EventContent, presence::PresenceState},
    sync::SyncResponse,
};
use serde::{Deserialize, Serialize};
use tokio::sync::{Notify, mpsc};

use super::account_data::DePlaceAccountData;
use super::matrixrtc::{cleanup_ghost_calls, handle_call_member_change, handle_to_device_messages};
use super::members::handle_member_event;
use super::profiles::spawn_profile_updater;
use super::typing::handle_typing_notice;

pub async fn spawn_sync_runners(client: &Client, state: &AppState, own_device: Arc<UserDevice>) {
    // The last session may have died without withdrawing our call
    // memberships, ghosting us into calls: other members keep seeing
    // and waiting for us long after the app is gone. Whatever is left
    // behind is cleaned up here, before it can mislead anyone else.
    tokio::spawn({
        let client = client.clone();
        async move { cleanup_ghost_calls(&client).await }
    });

    // The stored token can leave the server answering with nothing, which
    // leaves whatever arrived while the app was closed invisible forever.
    SYNC_CATCH_UP.store(true, Ordering::Relaxed);

    tokio::spawn(run_sync_stream(client.clone(), state.clone()));
    tokio::spawn({
        let state = state.clone();
        async move { update_own_profile(&state).await }
    });
    tokio::spawn(run_sync_stall_watchdog());
    tokio::spawn(run_keystore_save_stream(client.clone()));
    spawn_room_sync(client.clone(), state.clone(), own_device.clone());
    run_space_hierarchy_update(client);
    spawn_profile_updater(state.clone()).await;

    client.add_event_handler_context(state.clone());
    client.add_event_handler(handle_member_event);
    client.add_event_handler(handle_presence_update);
    client.add_event_handler(handle_call_member_change);
    client.add_event_handler(handle_typing_notice);
}

/// Which members are in `new` but not `old`, and which are in `old` but
/// not `new` — i.e. who joined and who left the call's Matrix roster.
fn call_members_diff<'a>(
    old: &'a CallMembers,
    new: &'a CallMembers,
) -> (Vec<&'a CallMember>, Vec<&'a CallMember>) {
    let joined = new
        .members
        .iter()
        .filter(|m| !old.members.iter().any(|o| o == *m))
        .collect();
    let left = old
        .members
        .iter()
        .filter(|m| !new.members.iter().any(|n| n == *m))
        .collect();
    (joined, left)
}

/// Plays join/left sounds for whatever actually changed between two
/// `CallMembers` snapshots (including our own join/leave), so they fire in
/// step with what the UI's participant list shows rather than LiveKit's
/// own connection events.
///
/// Gated on the Matrix roster itself (not on whether LiveKit has caught up
/// yet): our own membership state event and our LiveKit connection aren't
/// ordered relative to each other, so waiting for LiveKit to confirm we're
/// in the call could miss our own join/leave entirely.
fn play_call_members_diff_sounds(audio: &AudioThread, old: &CallMembers, new: &CallMembers) {
    if !old.own_user_device_is_in_call() && !new.own_user_device_is_in_call() {
        return;
    }

    let (joined, left) = call_members_diff(old, new);

    for member in joined {
        play_signature_samples(
            audio,
            member.calc_synth_sound(SignatureEvent::Joined),
            SignatureEvent::Joined,
        );
    }
    for member in left {
        play_signature_samples(
            audio,
            member.calc_synth_sound(SignatureEvent::Left),
            SignatureEvent::Left,
        );
    }
}

async fn run_keystore_save_stream(client: Client) {
    save_session(&client);

    let mut updates = client.subscribe_to_session_changes();
    while updates.recv().await.is_ok() {
        save_session(&client);
    }
}

/// Time of the last processed sync response, zero means none arrived yet.
static LAST_SYNC: AtomicU64 = AtomicU64::new(0);

/// Warn when no sync response arrived for this long.
///
/// The HTTP client has already cut a silent connection loose by then, so a
/// warning here means the loop is not fetching at all.
const SYNC_STALL_WARN_AFTER: u64 = 60;

/// How long the stream may go without a response before it is rebuilt.
///
/// One fetch can take a minute on its own, so this waits it out and only
/// catches a stream stuck where the HTTP timeouts cannot see it.
const SYNC_STREAM_STALL_DEADLINE: Duration = Duration::from_secs(90);

/// How long the server is asked to hold one sync request open.
///
/// The HTTP read timeout is built from this, so the two stay in step.
pub(crate) const SYNC_POLL_TIMEOUT: Duration = Duration::from_secs(30);

/// A response arriving later than this means the stream was not just idle.
///
/// An idle poll answers within [`SYNC_POLL_TIMEOUT`], so anything later had
/// messages waiting, and that gets a warning line of its own.
const SYNC_RESPONSE_LATE_AFTER: Duration = Duration::from_secs(35);

/// Handling a response for longer than this is logged, but not interrupted.
const SYNC_HANDLE_SLOW_AFTER: Duration = Duration::from_secs(30);

/// Pause between sync stream rebuilds.
const SYNC_REBUILD_PAUSE: Duration = Duration::from_secs(2);

/// Longest a catch-up fetch may take before it is dropped and the stream starts.
///
/// It runs before the stream exists, so no deadline elsewhere covers it. One
/// poll plus some processing fits in here twice over.
const SYNC_CATCH_UP_DEADLINE: Duration = Duration::from_secs(90);

/// How far wall-clock time may run ahead of the monotonic clock before the
/// machine is taken to have been asleep.
const RESUME_GAP: Duration = Duration::from_secs(30);

/// Poked by the watchdog after the machine wakes up, because the stream is then
/// holding a connection that no longer exists.
static SYNC_RESUMED: Notify = Notify::const_new();

/// Set at startup and after the machine wakes, so the newest messages are
/// fetched from the server instead of being waited for.
static SYNC_CATCH_UP: AtomicBool = AtomicBool::new(false);

/// Marker written to move the server's account data stream along.
/// The app never reads it. See [`catch_up_sync`] for why it is written.
#[derive(Debug, Serialize, Clone, Default, Deserialize, EventContent)]
#[ruma_event(type = "com.deplace.sync_marker", kind = GlobalAccountData)]
struct SyncMarkerContent {
    /// Only there so that every write has different content.
    at: u64,
}

/// Fetches every room's newest messages, ignoring what is already known.
/// The only way back to messages a stale token left behind, since the server
/// never replays them and a local timeline can only page backwards.
async fn catch_up_sync(client: &Client, settings: &SyncSettings) -> Option<SyncResponse> {
    let settings = settings
        .clone()
        .token(SyncToken::NoToken)
        .timeout(SYNC_POLL_TIMEOUT);

    // The first attempt can come back empty even though the server sent the
    // events. The SDK drops a response whose token it already stored, and a
    // quiet account gets exactly the stored token back from a tokenless sync.
    for attempt in 1..=2 {
        match client.sync_once(settings.clone()).await {
            Ok(response) if !response.rooms.joined.is_empty() => {
                let events: usize = response
                    .rooms
                    .joined
                    .values()
                    .map(|room| room.timeline.events.len())
                    .sum();
                tracing::info!(
                    "Catch-up sync returned rooms={} events={} next_batch={}",
                    response.rooms.joined.len(),
                    events,
                    response.next_batch
                );
                #[allow(clippy::useless_conversion)]
                return Some(response.into());
            }
            Ok(response) => {
                tracing::warn!(
                    attempt,
                    "Received empty catch-up sync response with next_batch={}; the SDK drops a \
                     response whose token it already stored",
                    response.next_batch
                );

                // The marker moves a stream position the token is built from.
                // The retry then carries a token we do not have and is accepted.
                // It changes nothing else, so the room timelines stay intact.
                let marker = SyncMarkerContent {
                    at: SystemTime::now()
                        .duration_since(UNIX_EPOCH)
                        .map(|since_epoch| since_epoch.as_secs())
                        .unwrap_or(0),
                };
                DePlaceAccountData::set(&marker, client).await;
            }
            Err(e) => {
                tracing::warn!("Catch-up sync failed: {e:?}");
                return None;
            }
        }
    }

    tracing::warn!("Catch-up sync stayed empty, the stored token still rules");
    None
}

/// Keeps one sync stream running, and rebuilds it only when it is dead.
///
/// Responses go to [`spawn_sync_handler`] in arrival order, so a slow handler
/// never holds up the next fetch, and no response is dropped on the way.
async fn run_sync_stream(client: Client, state: AppState) {
    let sync_settings = SyncSettings::default()
        .ignore_timeout_on_first_sync(true)
        .set_presence(PresenceState::Online)
        .timeout(SYNC_POLL_TIMEOUT);

    let mut responses = 0u64;
    let mut restarts = 0u64;
    let mut handler_attached = false;
    let mut last_response: Option<Instant> = None;

    // Unbounded on purpose. A response that has been handed over must be
    // applied in full, and a full queue must never stop the stream fetching.
    let (handle_tx, handle_rx) = mpsc::unbounded_channel::<SyncResponse>();
    spawn_sync_handler(state.clone(), handle_rx);

    // Rebuild the stream when it is dead, so reception recovers by itself.
    loop {
        tracing::debug!(restarts, responses, "Starting the sync stream");

        // The stored token tells the server what we already know. Across a
        // long gap it answers with nothing and those messages never arrive.
        // Asking without a token sends every room's newest messages instead.
        if SYNC_CATCH_UP.swap(false, Ordering::Relaxed) {
            tracing::debug!("Catching up before the stream starts, asking without a token");

            let (caught_up_tx, caught_up_rx) = tokio::sync::oneshot::channel();
            let catch_up_client = client.clone();
            let catch_up_settings = sync_settings.clone();
            tokio::spawn(async move {
                let caught_up = catch_up_sync(&catch_up_client, &catch_up_settings).await;
                caught_up_tx.send(caught_up).ok();
            });

            let caught_up = tokio::time::timeout(SYNC_CATCH_UP_DEADLINE, caught_up_rx).await;

            let caught_up = match caught_up {
                Ok(Ok(caught_up)) => caught_up,
                Ok(Err(_closed)) => None,
                Err(_elapsed) => {
                    tracing::warn!(
                        "Catch-up sync did not return within {SYNC_CATCH_UP_DEADLINE:?}, starting the stream without it so messages flow again"
                    );
                    None
                }
            };

            if let Some(response) = caught_up
                && handle_tx.send(response).is_err()
            {
                tracing::error!("Sync handler is gone, rebuilding the stream");
                break;
            }
        }

        // The stream runs on its own task. If a poll wedges inside the SDK, only
        // that task stalls, and this loop can still fire its deadline.
        let (response_tx, mut response_rx) = mpsc::channel::<matrix_sdk::Result<SyncResponse>>(1);
        // The stream borrows its `Client`, so the task gets a clone it owns. The
        // handle is kept to abort a stream that never yields again.
        let puller_client = client.clone();
        let puller_settings = sync_settings.clone();
        let puller = tokio::spawn(async move {
            let sync_stream = puller_client.sync_stream(puller_settings).await;
            let mut sync_stream = pin!(sync_stream);
            while let Some(result) = sync_stream.next().await {
                #[allow(clippy::useless_conversion)]
                if response_tx.send(result.into()).await.is_err() {
                    // The loop dropped the receiver and moved on to a
                    // fresh stream; stop pulling this one.
                    break;
                }
            }
        });

        loop {
            // Waits for the next response, and gives up on the stream when it is
            // provably dead or when the machine just woke up.
            let fetched = tokio::select! {
                fetched = tokio::time::timeout(
                    SYNC_STREAM_STALL_DEADLINE,
                    response_rx.recv(),
                ) => Some(fetched),
                () = SYNC_RESUMED.notified() => None,
            };

            let Some(fetched) = fetched else {
                tracing::info!(
                    responses,
                    "Machine resumed, rebuilding the sync stream on a fresh connection"
                );
                break;
            };

            let result = match fetched {
                Ok(Some(result)) => result,
                Ok(None) => {
                    tracing::error!(
                        responses,
                        restarts = restarts + 1,
                        "Sync stream ended after {responses} responses; it is rebuilt so messages keep flowing"
                    );
                    break;
                }
                Err(_elapsed) => {
                    tracing::error!(
                        responses,
                        restarts = restarts + 1,
                        "No sync response for {SYNC_STREAM_STALL_DEADLINE:?}, far longer than one \
                         fetch may take; rebuilding the dead stream"
                    );
                    break;
                }
            };

            responses += 1;

            // Noted on arrival, not once handling finished: the watchdog
            // reports the stream's health, and a slow handler is not a stall.
            note_sync_received();

            // How long the messages in this response were invisible, so how late
            // they reach the app. Anything past an idle poll gets a warning.
            let quiet = last_response.map(|previous| previous.elapsed());
            last_response = Some(Instant::now());
            if let Some(quiet) = quiet.filter(|quiet| *quiet >= SYNC_RESPONSE_LATE_AFTER) {
                tracing::warn!(
                    responses,
                    "Sync was silent for {quiet:?}, longer than the {SYNC_POLL_TIMEOUT:?} a poll is \
                     held: whatever happened meanwhile was only delivered now"
                );
            }

            match result {
                Ok(response) => {
                    // Handled on its own task, so a blocked handler cannot hold
                    // up the next fetch.
                    if handle_tx.send(response).is_err() {
                        tracing::error!("Sync handler is gone, rebuilding the stream");
                        break;
                    }
                }
                // The SDK's stream does not end on an error. A failed attempt is
                // followed by the next one, so there is nothing to tear down.
                Err(e) => {
                    tracing::warn!("Sync attempt failed, the stream retries on its own: {e:?}");
                }
            }

            if !handler_attached {
                client.add_event_handler(on_message);
                handler_attached = true;
                tracing::debug!("First sync response processed, message handler attached");
            }
        }

        // A dead stream never yields again, so it is aborted. Dropping the
        // receiver alone would leave the rebuild waiting behind it forever.
        puller.abort();

        restarts += 1;
        tokio::time::sleep(SYNC_REBUILD_PAUSE).await;
    }
}

/// Applies sync responses one at a time, in arrival order.
///
/// It runs off the stream loop, so a slow handler delays only the responses
/// queued behind it. Every response is handled to the end, never abandoned.
fn spawn_sync_handler(state: AppState, mut responses: mpsc::UnboundedReceiver<SyncResponse>) {
    tokio::spawn(async move {
        while let Some(response) = responses.recv().await {
            let state = state.clone();
            let started = tokio::time::Instant::now();
            let handler = tokio::spawn(async move { handle_sync_result(response, &state).await });

            match handler.await {
                Ok(()) => {}
                Err(join_error) => {
                    tracing::error!(
                        "Handling a sync response panicked \
                         ({join_error:?}); the sync stream itself stays alive"
                    );
                }
            }

            // Reported, never acted on. The response has been applied, and the
            // ones behind it are handled in turn either way.
            let took = started.elapsed();
            if took >= SYNC_HANDLE_SLOW_AFTER {
                tracing::warn!(
                    "Handling a sync response took {took:?}; the responses behind it waited that long"
                );
            }
        }
    });
}

/// Reports sync outages, and notices when the machine was asleep.
///
/// The stream loop already rebuilds a dead stream. A resume is the one case this
/// acts on, because the connection left over from sleep never times out.
async fn run_sync_stall_watchdog() {
    let mut last_wall = SystemTime::now();
    let mut last_monotonic = Instant::now();

    loop {
        tokio::time::sleep(Duration::from_secs(30)).await;

        let wall = SystemTime::now();
        let monotonic = Instant::now();
        let wall_elapsed = wall.duration_since(last_wall).unwrap_or_default();
        let monotonic_elapsed = monotonic.duration_since(last_monotonic);
        last_wall = wall;
        last_monotonic = monotonic;

        // Wall-clock time ran further than the monotonic clock, so the machine
        // was asleep in between.
        if was_suspended(wall_elapsed, monotonic_elapsed) {
            tracing::info!(
                "The machine was suspended for about {wall_elapsed:?}; the sync stream is rebuilt on the \
                 connection that exists now"
            );
            // The sleep may have outrun what the old token still covers.
            SYNC_CATCH_UP.store(true, Ordering::Relaxed);
            // This is not an outage, so it must not read as one.
            note_sync_received();
            SYNC_RESUMED.notify_one();
            continue;
        }

        let last = LAST_SYNC.load(Ordering::Relaxed);
        if last == 0 {
            continue;
        }

        let now = wall
            .duration_since(UNIX_EPOCH)
            .map(|since_epoch| since_epoch.as_secs())
            .unwrap_or(0);
        let quiet = now.saturating_sub(last);
        if quiet >= SYNC_STALL_WARN_AFTER {
            tracing::warn!("No sync response for {quiet}s, message reception looks stalled");
        }
    }
}

/// Whether wall-clock time ran further than the monotonic clock, which only
/// happens when the machine is suspended between two readings.
fn was_suspended(wall_elapsed: Duration, monotonic_elapsed: Duration) -> bool {
    wall_elapsed.saturating_sub(monotonic_elapsed) >= RESUME_GAP
}

fn note_sync_received() {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|since_epoch| since_epoch.as_secs())
        .unwrap_or(0);
    LAST_SYNC.store(now, Ordering::Relaxed);
}

pub async fn update_own_profile(state: &AppState) {
    let account = state.client().account();

    match account.get_display_name().await {
        Ok(name) => {
            state
                .inner
                .own_profile
                .own_data
                .change_if_modified(move |data| data.displayname = name.clone());
        }
        Err(e) => {
            tracing::error!("Failed to get own display name: {}", e);
        }
    }

    match account.get_avatar_url().await {
        Ok(original) => {
            let url = original.clone().map(Arc::new);
            let changed = state
                .inner
                .own_profile
                .own_data
                .read()
                .avatars
                .as_ref()
                .map(|avatars| &avatars.avatar_url)
                != url.as_ref();

            if changed {
                state.set_own_avatar(original.map(|u| {
                    ProfileAvatars::get(
                        state.image_cache(),
                        u,
                        state.own_device_ref().user_id.as_str(),
                    )
                }));
            }
        }
        Err(e) => {
            tracing::error!("Failed to get own avatar url: {}", e);
        }
    }
}

async fn handle_sync_result(result: SyncResponse, state: &AppState) {
    let timeline_events: usize = result
        .rooms
        .joined
        .values()
        .map(|room| room.timeline.events.len())
        .sum();
    tracing::trace!(
        "Sync response: next_batch={} joined_updates={} timeline_events={} to_device_events={}",
        result.next_batch,
        result.rooms.joined.len(),
        timeline_events,
        result.to_device.len(),
    );

    // Call encryption keys arrive as decrypted to-device events
    handle_to_device_messages(result.to_device, state.livekit_room_manager()).await;

    // The SDK switches a room send queue off on a network error and never back
    // on. A sync response means we are online, so resume the switched off ones.
    for room in state.inner.client.joined_rooms() {
        let queue = room.send_queue();
        if !queue.is_enabled() {
            tracing::info!("Send queue for {} was off, resuming it", room.room_id());
            queue.set_enabled(true);
        }
    }

    if state.inner.client.joined_rooms().is_empty() {
        update_own_profile(state).await;
    }

    state.bump_sync_tick();
}

fn spawn_room_sync(client: Client, state: AppState, own_device: Arc<UserDevice>) {
    let mut receiver = client.room_info_notable_update_receiver();

    tokio::spawn(async move {
        let profile_store = state.profile_store_ref();

        loop {
            let update = match receiver.recv().await {
                Ok(update) => update,
                Err(tokio::sync::broadcast::error::RecvError::Lagged(n)) => {
                    tracing::warn!("Room update receiver lagged, skipped {n} updates");
                    continue;
                }
                Err(tokio::sync::broadcast::error::RecvError::Closed) => {
                    tracing::error!("Sync stream closed");
                    break;
                }
            };

            let room_id = update.room_id;

            let Some((dp_room, created)) =
                state.room_store_ref().get_room_with_if_created(&room_id)
            else {
                continue;
            };

            // Room was just created by the lookup above, which already loads
            // it fresh - nothing to sync yet. But if it is a DM it has to
            // enter the list right away
            if created {
                let belongs_in_dm_list = client
                    .get_room(&room_id)
                    .is_some_and(|room| state.room_store_ref().belongs_in_home_list(&room));
                if belongs_in_dm_list {
                    state.room_store_ref().recompute_home();
                }
                continue;
            }

            let Some(room) = client.get_room(&room_id) else {
                continue;
            };

            let display_name = room.cached_display_name().map(|n| n.to_string());
            let avatar_url = room.avatar_url();

            let displayname_changed =
                dp_room.info.data.load().display_name.as_ref() != display_name.as_ref();
            let avatar_url_changed =
                dp_room.info.data.load().avatar_url.as_ref() != avatar_url.as_ref();

            // Only overwritten on an actual state transition (Invited ->
            // Joined/Left etc), never while staying Invited, so a
            // concurrently resolved inviter (see `set_inviter`) isn't
            // clobbered back to `None`.
            let new_room_state = OwnRoomState::from(&room);
            let room_state_changed = std::mem::discriminant(&dp_room.info.data.load().room_state)
                != std::mem::discriminant(&new_room_state);

            if displayname_changed || avatar_url_changed || room_state_changed {
                dp_room.update_info(|info| {
                    if displayname_changed {
                        info.display_name = display_name.clone();
                        info.calculate_strings();
                    }
                    if avatar_url_changed {
                        info.update_avatar(avatar_url.clone(), state.image_cache());
                    }
                    if room_state_changed {
                        info.room_state = new_room_state.clone();
                    }
                });
            }

            // RECENCYSTAMP is presumably only set by the new sliding sync
            // which we don't use yet, so until then we have to stay with
            // our old logic
            // Also recompute if it's currently listed but no longer belongs,
            // e.g. an accepted invite to a room inside a space.
            if state.room_store_ref().belongs_in_home_list(&room)
                || state.room_store_ref().is_in_home_list(&room_id)
            {
                state.room_store_ref().recompute_home();
            }

            let notifications: NotificationCounts = room.unread_notification_counts().into();

            // The open chat marks messages read as soon as they render, and the
            // server keeps reporting counts until it has caught up with our
            // receipt, so those must not pop a badge up in the meantime.
            // Only while the chat is scrolled down to the newest message, with
            // older messages on screen the new one is not visible yet.
            let watching = state.window_focused()
                && state.is_active_room(&room_id)
                && state.room_at_bottom(&room_id);
            let already_seen = room.latest_event().event_id().is_some_and(|newest| {
                state
                    .room_seen_marker(&room_id)
                    .is_some_and(|seen| seen.as_ref() == &newest)
            });

            let notifications = if watching || already_seen {
                NotificationCounts::default()
            } else {
                notifications
            };

            dp_room.update_live_if_modified(|live| {
                live.notification_counts = notifications;
            });

            let old_members = dp_room.call.members.get();
            let new_members =
                CallMembers::new(&room, profile_store, &dp_room.call, &own_device).await;
            if let Some(audio) = state.audio() {
                play_call_members_diff_sounds(&audio, &old_members, &new_members);
            }
            dp_room.call.members.set_if_modified(new_members);
        }
    });
}

pub(crate) fn spawn_initial_load(
    profile_store: Arc<ProfileStore>,
    client: Client,
    room_store: Arc<crate::room::store::RoomStore>,
    own_device: Arc<UserDevice>,
) {
    tokio::spawn(async move {
        let mut user_ids = HashSet::new();

        for room in client.rooms() {
            user_ids.extend(profile_store.load_room_members(&room).await);

            if !room.has_active_room_call() {
                continue;
            }

            let Some(dp_room) = room_store.get_room_by_id(room.room_id()) else {
                continue;
            };

            dp_room.call.members.set_if_modified(
                CallMembers::new(&room, &profile_store, &dp_room.call, &own_device).await,
            );
        }

        let user_ids: Vec<_> = user_ids.into_iter().collect();

        if let Ok(presences) = client
            .state_store()
            .get_presence_events(&user_ids)
            .await
            .map_err(|e| tracing::error!("Failed to get initial event states: {e}"))
        {
            for (id, content) in presences.iter().filter_map(|raw_ev| {
                let ev = match raw_ev.deserialize() {
                    Ok(ev) => ev,
                    Err(_) => return None,
                };
                Some((ev.sender.clone(), ev.content.clone()))
            }) {
                let (_, cell) = profile_store.user_cell(&id);
                cell.change(|data| {
                    data.update_from_content(content.clone());
                });
            }
        }

        profile_store.recalculate_all_rooms();
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn suspension_is_detected_from_the_clock_skew() {
        // An ordinary tick, both clocks moved together.
        assert!(!was_suspended(
            Duration::from_secs(30),
            Duration::from_secs(30)
        ));

        // A slow tick or an NTP correction. Wall-clock time on its own is no
        // reason to tear the stream down.
        assert!(!was_suspended(
            Duration::from_secs(45),
            Duration::from_secs(30)
        ));

        // Ten minutes of wall-clock time in a 30 s tick, so the machine slept
        // and the clock the timeouts run on did not advance.
        assert!(was_suspended(
            Duration::from_secs(600),
            Duration::from_secs(30)
        ));
    }
}
