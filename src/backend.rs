use std::{
    collections::HashSet,
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU64, Ordering},
        mpsc::{self, Sender as StdSender},
    },
    thread,
    time::{Duration, Instant},
};

use anyhow::{Context as _, Result, anyhow};
use librespot::{
    core::{SpotifyId, SpotifyUri},
    playback::player::PlayerEvent,
};
use tokio::sync::mpsc::{Receiver, Sender};

use crate::{
    model::{Album, Artist, CachedLibrary, LibraryFingerprint, Playlist, Track, UserProfile},
    playback::{Playback, PlaybackAuthorization, delete_playback_refresh_token},
    spotify::{
        ClientIdSource, Spotify, SpotifyConfiguration, resolve_configuration, valid_client_id,
    },
    storage::{PlaybackSnapshot, Store},
};

const ARTIST_OVERVIEW_TIMEOUT_SECONDS: u64 = 8;
const CATALOG_TIMEOUT_SECONDS: u64 = 30;
/// How long a saved "new from artists you follow" answer is reused. It is
/// one small request, so Home can look again every half hour.
const NEW_RELEASES_CACHE_SECONDS: u64 = 30 * 60;
/// Top and followed artists move slowly, so the two Web API requests that name
/// them are made about once a day.
const RELEASE_ARTISTS_KEY: &str = "release-artists";
const RELEASE_ARTISTS_SECONDS: u64 = 24 * 60 * 60;
/// Top artists and tracks move slowly, so a launch reuses the last answer.
const HOME_CACHE_SECONDS: u64 = 6 * 60 * 60;
/// How long the Profile page keeps the last plays Spotify reported.
const PROFILE_RECENT_CACHE_SECONDS: u64 = 20 * 60;
const PROFILE_TOP_KEY: &str = "profile-top";
/// Under `cache:`, so signing out clears it with the other saved answers.
const HOME_MIXES_KEY: &str = "home-mixes";
const PROFILE_RECENT_KEY: &str = "profile-recent";
/// Announced releases change daily at most.
const UPCOMING_CACHE_SECONDS: u64 = 24 * 60 * 60;
/// Credits change when a volunteer adds them, which is rare.
const CREDITS_CACHE_SECONDS: u64 = 7 * 24 * 60 * 60;
/// Who sounds like whom changes slowly, and each answer costs a few dozen requests.
const DISCOVER_CACHE_SECONDS: u64 = 3 * 24 * 60 * 60;
/// How many "not for me" answers are remembered.
const DISMISSED_KEPT: usize = 200;
const DISMISSED_KEY: &str = "discover-dismissed";
/// A very large library is a long paced walk, so a reload gets as long as the
/// first load does.
const LIBRARY_TIMEOUT_SECONDS: u64 = 900;
const COMMAND_CAPACITY: usize = 256;
const CONTROL_CAPACITY: usize = 8;
const PLAYED_TRACK_WINDOW: usize = 50;

struct AuthorizationSuccess {
    playback: Option<PlaybackConnectionRequest>,
}

struct PlaybackConnectionRequest {
    load_saved_token: bool,
    authorization: Option<PlaybackAuthorization>,
}

#[derive(Clone)]
struct BlockingStore {
    jobs: std::sync::mpsc::Sender<StoreJob>,
}

type StoreJob = Box<dyn FnOnce(&mut Store) + Send>;
type RadioTask = tokio::task::JoinHandle<(u64, Result<Vec<Track>>)>;

impl BlockingStore {
    async fn open_default() -> Result<Self> {
        let (jobs, receiver) = std::sync::mpsc::channel::<StoreJob>();
        let (initialized, initialization) = tokio::sync::oneshot::channel();
        std::thread::Builder::new()
            .name("cadence-storage".to_owned())
            .spawn(move || {
                let mut store = match Store::open_default() {
                    Ok(store) => store,
                    Err(error) => {
                        let _ = initialized.send(Err(error.to_string()));
                        return;
                    }
                };
                let _ = initialized.send(Ok(()));
                while let Ok(job) = receiver.recv() {
                    job(&mut store);
                }
            })
            .context("could not start storage worker")?;
        initialization
            .await
            .context("storage worker stopped during initialization")?
            .map_err(anyhow::Error::msg)?;
        Ok(Self { jobs })
    }

    #[cfg(test)]
    fn from_store(mut store: Store) -> Self {
        let (jobs, receiver) = std::sync::mpsc::channel::<StoreJob>();
        std::thread::spawn(move || {
            while let Ok(job) = receiver.recv() {
                job(&mut store);
            }
        });
        Self { jobs }
    }

    async fn call<T>(
        &self,
        operation: impl FnOnce(&mut Store) -> Result<T> + Send + 'static,
    ) -> Result<T>
    where
        T: Send + 'static,
    {
        let (sender, receiver) = tokio::sync::oneshot::channel();
        self.jobs
            .send(Box::new(move |store| {
                let result =
                    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| operation(store)))
                        .map_err(|_| anyhow!("storage operation panicked"))
                        .and_then(|result| result);
                let _ = sender.send(result);
            }))
            .map_err(|_| anyhow!("storage worker is unavailable"))?;
        receiver
            .await
            .context("storage operation did not complete")?
    }

    async fn playback_state(&self) -> Result<Option<PlaybackSnapshot>> {
        self.call(|store| store.playback_state()).await
    }

    async fn local_state(&self) -> Result<(Vec<Track>, Vec<Playlist>, Vec<Track>)> {
        self.call(|store| {
            Ok((
                store.favorites()?,
                store.pinned_playlists()?,
                store.recent_tracks(100)?,
            ))
        })
        .await
    }

    async fn cached_json(&self, key: String) -> Result<Option<(u64, String)>> {
        self.call(move |store| store.cached_json(&key)).await
    }

    async fn set_cached_json(&self, key: String, json: String) -> Result<()> {
        self.call(move |store| store.set_cached_json(&key, &json))
            .await
    }

    async fn new_releases_cache(&self) -> Result<Option<(u64, Vec<Album>)>> {
        self.call(|store| store.new_releases_cache()).await
    }

    async fn set_new_releases_cache(&self, albums: Vec<Album>) -> Result<()> {
        self.call(move |store| store.set_new_releases_cache(&albums))
            .await
    }

    async fn cached_library(&self) -> Result<CachedLibrary> {
        self.call(|store| store.cached_library()).await
    }

    async fn favorites(&self) -> Result<Vec<Track>> {
        self.call(|store| store.favorites()).await
    }

    async fn remove_spotify_client_id(&self) -> Result<()> {
        self.call(|store| store.remove_spotify_client_id()).await
    }

    async fn configure_spotify(&self, client_id: String) -> Result<()> {
        self.call(move |store| store.configure_spotify(&client_id))
            .await
    }

    async fn reset_spotify_configuration(&self) -> Result<()> {
        self.call(|store| store.reset_spotify_configuration()).await
    }

    async fn set_oauth_credentials_invalidated(&self, invalidated: bool) -> Result<()> {
        self.call(move |store| store.set_spotify_oauth_credentials_invalidated(invalidated))
            .await
    }

    async fn set_playback_credentials_invalidated(&self, invalidated: bool) -> Result<()> {
        self.call(move |store| store.set_spotify_playback_credentials_invalidated(invalidated))
            .await
    }

    async fn forget_playlist(&self, source_id: String) -> Result<()> {
        self.call(move |store| store.forget_playlist(&source_id))
            .await
    }

    async fn clear_library_cache(&self) -> Result<()> {
        self.call(|store| store.clear_library_cache()).await
    }

    async fn replace_library_cache_if_current(
        &self,
        liked_tracks: Vec<Track>,
        playlists: Vec<Playlist>,
        fingerprint: LibraryFingerprint,
        current_generation: Arc<AtomicU64>,
        generation: u64,
    ) -> Result<Option<(Vec<Track>, Vec<Playlist>)>> {
        self.call(move |store| {
            if current_generation.load(Ordering::Acquire) != generation {
                return Ok(None);
            }
            store.replace_library_cache(&liked_tracks, &playlists, Some(&fingerprint))?;
            Ok(Some((liked_tracks, playlists)))
        })
        .await
    }

    async fn clear_playback_state(&self) -> Result<()> {
        self.call(|store| store.clear_playback_state()).await
    }

    async fn set_playback_state(
        &self,
        tracks: Vec<Track>,
        index: usize,
        position_ms: u32,
        cursor: Option<(Playlist, u32)>,
    ) -> Result<()> {
        self.call(move |store| {
            store.set_playlist_playback_state(&tracks, index, position_ms, &cursor)
        })
        .await
    }

    async fn set_playback_index(
        &self,
        index: usize,
        cursor: Option<(Playlist, u32)>,
    ) -> Result<()> {
        self.call(move |store| store.set_playback_index(index, &cursor))
            .await
    }

    async fn update_playback_position(&self, position_ms: u32) -> Result<()> {
        self.call(move |store| store.update_playback_position(position_ms))
            .await
    }

    async fn set_favorite(&self, track: Track, favorite: bool) -> Result<()> {
        self.call(move |store| store.set_favorite(&track, favorite))
            .await
    }

    async fn set_playlist_pinned(&self, playlist: Playlist, pinned: bool) -> Result<()> {
        self.call(move |store| store.set_playlist_pinned(&playlist, pinned))
            .await
    }

    async fn set_album_pinned(&self, album: Album, pinned: bool) -> Result<()> {
        self.call(move |store| store.set_album_pinned(&album, pinned))
            .await
    }

    async fn pinned_albums(&self) -> Result<Vec<Album>> {
        self.call(|store| store.pinned_albums()).await
    }

    async fn add_history(&self, track: Track) -> Result<()> {
        self.call(move |store| store.add_history(&track)).await
    }
}

/// Where a catalog request sends its answer. Dropping the receiving half
/// cancels the request: the reply simply goes nowhere.
pub type Reply<T> = tokio::sync::oneshot::Sender<Result<T>>;

/// Tracks and playlists, as returned by both search and a library load.
pub type TrackAndPlaylistResults = (Vec<Track>, Vec<Playlist>);

/// A library reload's answer: fresh contents, or proof nothing changed for
/// the price of the two head requests.
#[derive(Debug)]
pub enum LibraryReload {
    Unchanged,
    Fresh(TrackAndPlaylistResults),
}

impl LibraryFingerprint {
    fn new(
        liked: &crate::spotify::Head<Track>,
        playlists: &crate::spotify::Head<(Playlist, String)>,
    ) -> Self {
        Self {
            liked_head: liked
                .items
                .iter()
                .map(|track| track.source_id.clone())
                .collect(),
            liked_total: liked.total,
            playlist_head: playlists
                .items
                .iter()
                .map(|(playlist, snapshot)| {
                    (
                        playlist.source_id.clone(),
                        playlist.name.to_string(),
                        snapshot.clone(),
                    )
                })
                .collect(),
            playlist_total: playlists.total,
        }
    }
}

impl LibraryFingerprint {
    /// The fingerprint Spotify will report after this like or unlike, when it
    /// can be known from what is held. `None` means a full reload is needed.
    /// A wrong answer here can only cause a mismatch, which reloads safely;
    /// it is persisted in the same transaction as the cache edit it describes.
    fn after_like(&self, source_id: &str, liked: bool) -> Option<Self> {
        let page = usize::try_from(crate::spotify::HEAD_PAGE_SIZE).unwrap_or(usize::MAX);
        let in_head = self.liked_head.iter().any(|id| id == source_id);
        let mut next = self.clone();
        if liked {
            // Re-liking something already near the top is ambiguous.
            if in_head {
                return None;
            }
            next.liked_head.insert(0, source_id.to_owned());
            next.liked_head.truncate(page);
            next.liked_total = self.liked_total.checked_add(1)?;
        } else if in_head {
            // Removal from the head needs the next item, unless the head is everything.
            if self.liked_head.len() != usize::try_from(self.liked_total).ok()? {
                return None;
            }
            next.liked_head.retain(|id| id != source_id);
            next.liked_total = self.liked_total.checked_sub(1)?;
        } else {
            next.liked_total = self.liked_total.checked_sub(1)?;
        }
        Some(next)
    }
}

type SharedFingerprint = Arc<std::sync::Mutex<Option<LibraryFingerprint>>>;

fn commit_fingerprint(fingerprint: &SharedFingerprint, value: LibraryFingerprint) {
    set_fingerprint(fingerprint, Some(value));
}

fn set_fingerprint(fingerprint: &SharedFingerprint, value: Option<LibraryFingerprint>) {
    *fingerprint.lock().expect("library fingerprint lock") = value;
}
pub type ArtistDetails = (Artist, Vec<Track>, crate::model::ArtistAlbumPage);
pub type AlbumDetails = (Album, Vec<Track>);

#[derive(Debug)]
pub enum BackendCommand {
    Authenticate {
        generation: u64,
    },
    Logout {
        generation: u64,
    },
    ConfigureSpotify {
        generation: u64,
        client_id: String,
    },
    ResetSpotifyConfiguration {
        generation: u64,
    },
    ReloadLibrary {
        respond: Reply<LibraryReload>,
    },
    LoadHome {
        range: crate::model::HomeRange,
        respond: Reply<crate::model::HomeData>,
    },
    /// The Profile page's Spotify data: top artists, follow count, last plays.
    LoadProfile {
        respond: Reply<crate::model::ProfileData>,
    },
    /// What the last Profile load saved, of any age, without asking Spotify.
    /// Lets the page show something at once while `LoadProfile` refreshes it.
    LoadProfileSaved {
        respond: Reply<Option<crate::model::ProfileData>>,
    },
    LoadNewReleases {
        respond: Reply<Vec<Album>>,
    },
    /// A page of the saved albums, for Apple's library. Only sent once the
    /// listener opens that list.
    LoadSavedAlbums {
        offset: u32,
        respond: Reply<crate::model::SavedAlbumPage>,
    },
    /// A page of the followed artists, likewise.
    LoadFollowedArtists {
        after: Option<String>,
        respond: Reply<crate::model::FollowedArtistPage>,
    },
    LoadUpcoming {
        respond: Reply<Vec<crate::model::UpcomingRelease>>,
    },
    /// Artists that sound like the listener's top ones, minus any they said
    /// were not for them.
    LoadDiscover {
        respond: Reply<Vec<crate::model::ArtistSuggestion>>,
    },
    /// "Not for me": never suggest this artist again.
    DismissSuggestion {
        source_id: String,
    },
    /// Spotify's Made for you and Your top mixes. `force` skips what was
    /// read in the last few minutes.
    LoadMadeForYou {
        force: bool,
        respond: Reply<crate::model::HomeMixes>,
    },
    /// What the last Made for you read saved, of any age, so Home can show
    /// something at once while `LoadMadeForYou` waits for playback to connect.
    LoadMadeForYouSaved {
        respond: Reply<Option<crate::model::HomeMixes>>,
    },
    SearchCatalog {
        query: String,
        /// Still being typed, so the last word may be unfinished.
        live: bool,
        respond: Reply<crate::model::CatalogSearchResults>,
    },
    LoadPlaylist {
        playlist: Playlist,
        offset: u32,
        respond: Reply<crate::model::PlaylistTrackPage>,
    },
    PlayQueueItem {
        offset: usize,
    },
    PlayPlaylistContext {
        playlist: Playlist,
        tracks: Vec<Track>,
        index: usize,
        next_offset: Option<u32>,
    },
    /// How many people listened to the artist this month, when Spotify says.
    LoadArtistListeners {
        source_id: String,
        respond: Reply<crate::model::ArtistOverview>,
    },
    /// One page of every release of an artist, newest first, as Spotify's
    /// own "Show all" lists them.
    LoadArtistReleases {
        source_id: String,
        offset: u32,
        respond: Reply<crate::model::ReleasePage>,
    },
    /// The plays of every song on an album, when Spotify says.
    LoadAlbumPlays {
        source_id: String,
        respond: Reply<crate::model::TrackPlays>,
    },
    LoadArtist {
        source_id: String,
        respond: Reply<ArtistDetails>,
    },
    LoadArtistAlbums {
        source_id: String,
        offset: u32,
        respond: Reply<crate::model::ArtistAlbumPage>,
    },
    LoadAlbum {
        source_id: String,
        respond: Reply<AlbumDetails>,
    },
    /// Looks up a song's lyrics. Only sent while lyrics are open.
    LoadLyrics {
        query: crate::lyrics::Query,
        respond: Reply<crate::lyrics::Lyrics>,
    },
    /// Who made a song: Spotify's own list by track id, else MusicBrainz by
    /// ISRC. Only sent when the credits open.
    LoadCredits {
        track_id: Option<String>,
        isrc: Option<String>,
        respond: Reply<crate::credits::Credits>,
    },
    /// Tempo, key and energy of these songs (by Spotify id), for the X-ray
    /// columns. Answered from what was saved, asking Spotify for the rest.
    LoadAudioFeatures {
        track_ids: Vec<String>,
        respond: Reply<std::collections::HashMap<String, crate::xray::AudioFeatures>>,
    },
    /// What is playing, for Spotify to know: it is what makes the account's
    /// listening visible to Discord and to Spotify's own apps. `None` says
    /// playback ended.
    ReportPlayback(Option<crate::connect_presence::Report>),
    StartRadio {
        request_id: u64,
        seed: Track,
    },
    /// Shared, not copied: starting a song from a long list must not clone
    /// the list on the interface thread.
    PlayContext {
        tracks: Arc<[Track]>,
        index: usize,
    },
    /// Answers with the saved Local Files index; with `rescan`, first walks
    /// `folders` and saves what changed. Dropping the reply stops the walk.
    LoadLocalFiles {
        folders: Vec<std::path::PathBuf>,
        rescan: bool,
        respond: Reply<crate::local_files::LocalLibrary>,
    },
    PlayNext(Track),
    /// Queues several songs, in order, right after the current one.
    PlayNextMany(Vec<Track>),
    /// Queues several songs, in order, after everything already queued by
    /// hand, and before the rest of the list.
    PlayAfterMany(Vec<Track>),
    AppendToQueue(Track),
    /// The track started playing, so it belongs in the listening history.
    MarkPlayed(Track),
    RestorePlayback {
        position_ms: u32,
        playing: bool,
    },
    SetSpotifyLiked {
        track: Track,
        liked: bool,
        respond: Reply<()>,
    },
    SetPlaylistPinned {
        playlist: Playlist,
        pinned: bool,
    },
    SetAlbumPinned {
        album: Album,
        pinned: bool,
    },
    /// Makes an empty private playlist and answers with it.
    CreatePlaylist {
        name: String,
        respond: Reply<Playlist>,
    },
    /// Adds one song to the end of one of the listener's playlists.
    AddToPlaylist {
        playlist_id: String,
        track_id: String,
        respond: Reply<()>,
    },
    /// Deletes one of the listener's playlists, or takes one they follow out
    /// of their library.
    DeletePlaylist {
        playlist_id: String,
        respond: Reply<()>,
    },
    Resume,
    Pause,
    /// Connects playback again with the saved sign-in.
    RetryPlayback,
    /// Forgets the playback sign-in and asks Spotify for a new one in the
    /// browser, keeping the account's library sign-in and queue.
    ResetPlayback,
    /// Starts Spotify's own player (Soloist). With a key it is a fresh setup;
    /// without one it uses the key saved before, or asks for one.
    SetUpSoloist {
        api_key: Option<String>,
    },
    /// Gives up a Soloist setup that is still waiting.
    CancelSoloistSetup,
    /// Plays through Sonder's built-in player again, and stops Soloist.
    UseBuiltInPlayer,
    Next,
    Previous,
    Seek(u32),
    SavePlaybackPosition {
        spotify_uri: String,
        position_ms: u32,
    },
    SetShuffle(bool),
    SetRepeat(crate::model::Repeat),
    /// The playing song reached its end by itself, unlike `Next`, which the
    /// listener pressed.
    TrackEnded,
    SetVolume(f32),
    Shutdown {
        acknowledged: StdSender<()>,
    },
}

#[derive(Debug)]
pub enum BackendEvent {
    SetupRequired,
    SpotifyConfigured {
        generation: u64,
        client_id: String,
        source: ClientIdSource,
    },
    SpotifyConfigurationFailed {
        generation: u64,
        error: String,
    },
    SpotifyConfigurationResetFailed(String),
    AuthorizationRequired,
    LoggedOut,
    CatalogReady {
        generation: u64,
    },
    PlaybackReady,
    PlaybackReconnecting,
    PlaybackReconnected,
    PlaybackRestored {
        position_ms: u32,
        playing: bool,
    },
    PlaybackSettled,
    QueueEnded,
    LibraryLoaded {
        generation: u64,
        liked_tracks: Vec<Track>,
        playlists: Vec<Playlist>,
    },
    ProfileLoaded {
        generation: u64,
        profile: UserProfile,
    },
    /// The library as the last launch left it, served before Spotify answers.
    CachedLibrary {
        generation: u64,
        liked_tracks: Vec<Track>,
        playlists: Vec<Playlist>,
    },
    /// The boot revalidation matched the cached library; nothing to replace.
    LibraryUnchanged {
        generation: u64,
    },
    /// The albums pinned to the sidebar, newest first.
    PinnedAlbumsLoaded {
        albums: Vec<Album>,
    },
    LocalStateLoaded {
        favorites: Vec<Track>,
        pinned_playlists: Vec<Playlist>,
        recently_played: Vec<Track>,
    },
    Playing {
        spotify_uri: String,
    },
    Loading {
        spotify_uri: String,
    },
    Paused {
        spotify_uri: String,
    },
    EndOfTrack {
        spotify_uri: String,
    },
    PositionChanged {
        spotify_uri: String,
        position_ms: u32,
    },
    PlaybackContext {
        current: Track,
        next: Vec<Track>,
    },
    /// The song Previous would go back to, sent with every context. `None`
    /// at the start of the queue, where Previous restarts the song.
    PlaybackPrevious(Option<Track>),
    /// Where Next will go under shuffle, which picks ahead. `None` leaves the
    /// next song in the queue as the one.
    ShuffleNext(Option<Track>),
    PlaybackSnapshotLoaded {
        current: Track,
        next: Vec<Track>,
        position_ms: u32,
    },
    AuthorizationFailed(String),
    CatalogFailed {
        generation: u64,
        error: String,
    },
    PlaybackFailed(String),
    /// Playback could not connect, so nothing can play until it does.
    PlaybackConnectFailed(String),
    /// The playback sign-in page is open in the browser, waiting for approval.
    PlaybackApprovalRequested {
        url: String,
    },
    /// Where setting up Spotify's own player has got to.
    SoloistSetup(crate::soloist::Step),
    /// The account is on the free plan, which cannot stream through Sonder.
    PremiumRequired,
    /// Spotify refuses to unlock songs for this account, whatever the song.
    StreamingRefused,
    TrackFailed {
        spotify_uri: String,
        error: String,
    },
    RadioFailed {
        request_id: u64,
        error: String,
    },
    RadioStarted {
        request_id: u64,
    },
    RadioCancelled {
        request_id: u64,
    },
    FatalError(String),
    Error(String),
}

const EVENT_CAPACITY: usize = 128;
type PositionUpdate = Option<(String, u32)>;

/// Reliable events apply backpressure; clock updates occupy one replaceable slot.
#[derive(Clone)]
pub(crate) struct EventSender {
    reliable: Sender<BackendEvent>,
    position: tokio::sync::watch::Sender<PositionUpdate>,
    shutdown: tokio::sync::watch::Receiver<bool>,
}

/// Bounded backend notifications with coalesced playback clock updates.
pub struct EventReceiver {
    reliable: Receiver<BackendEvent>,
    position: tokio::sync::watch::Receiver<PositionUpdate>,
}

pub(crate) fn event_channel(
    shutdown: tokio::sync::watch::Receiver<bool>,
) -> (EventSender, EventReceiver) {
    let (sender, reliable) = tokio::sync::mpsc::channel(EVENT_CAPACITY);
    let (position_sender, position) = tokio::sync::watch::channel(None);
    (
        EventSender {
            reliable: sender,
            position: position_sender,
            shutdown,
        },
        EventReceiver { reliable, position },
    )
}

impl EventSender {
    pub(crate) async fn send(&self, event: BackendEvent) -> Result<(), ()> {
        if *self.shutdown.borrow() {
            return Err(());
        }
        if let BackendEvent::PositionChanged {
            spotify_uri,
            position_ms,
        } = event
        {
            return self
                .position
                .send(Some((spotify_uri, position_ms)))
                .map_err(|_| ());
        }
        self.send_ordered(event).await
    }

    async fn send_ordered(&self, event: BackendEvent) -> Result<(), ()> {
        if *self.shutdown.borrow() {
            return Err(());
        }
        if matches!(&event, BackendEvent::PositionChanged { .. }) {
            // Playing/Paused carry an exact position in the reliable stream.
            // Clear older replaceable ticks so they cannot rewind that anchor.
            let _ = self.position.send(None);
        }
        let mut shutdown = self.shutdown.clone();
        tokio::select! {
            result = self.reliable.send(event) => result.map_err(|_| ()),
            _ = wait_for_shutdown(&mut shutdown) => Err(()),
        }
    }
}

impl EventReceiver {
    fn latest_position(&mut self) -> Option<BackendEvent> {
        self.position
            .borrow_and_update()
            .clone()
            .map(|(spotify_uri, position_ms)| BackendEvent::PositionChanged {
                spotify_uri,
                position_ms,
            })
    }

    pub async fn recv(&mut self) -> Option<BackendEvent> {
        loop {
            if let Ok(event) = self.try_recv() {
                return Some(event);
            }
            tokio::select! {
                biased;
                event = self.reliable.recv() => {
                    if event.is_some() { return event; }
                    return if self.position.changed().await.is_ok() { self.latest_position() } else { None };
                }
                changed = self.position.changed() => {
                    if changed.is_err() { return self.reliable.recv().await; }
                    if let Some(position) = self.latest_position() { return Some(position); }
                }
            }
        }
    }

    pub fn try_recv(&mut self) -> Result<BackendEvent, tokio::sync::mpsc::error::TryRecvError> {
        match self.reliable.try_recv() {
            Ok(event) => Ok(event),
            Err(error) => {
                if self.position.has_changed().unwrap_or(false) {
                    self.latest_position().ok_or(error)
                } else {
                    Err(error)
                }
            }
        }
    }
}

struct Senders {
    commands: Sender<BackendCommand>,
    controls: Sender<BackendCommand>,
    volume: tokio::sync::watch::Sender<f32>,
}

/// The sending half of the backend. Holders keep it for the life of the process:
/// restarting the worker redirects the senders in place, so a handle taken
/// before a restart still reaches the worker running after it.
#[derive(Clone)]
pub struct BackendHandle {
    senders: Arc<std::sync::Mutex<Senders>>,
}

impl BackendHandle {
    pub fn send(&self, command: BackendCommand) -> bool {
        let senders = self
            .senders
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        send_command(
            &senders.commands,
            &senders.controls,
            &senders.volume,
            command,
        )
    }

    fn redirect(&self, senders: Senders) {
        *self
            .senders
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = senders;
    }
}

/// Owns the backend worker thread. Dropping this stops playback, so it is held
/// by a process-wide service rather than by a window.
pub struct Backend {
    handle: BackendHandle,
    /// This worker's own command channel, kept separate from `handle` because a
    /// restart redirects the handle at the replacement worker. Shutting down
    /// through the handle would stop the new worker instead of this one.
    commands: Sender<BackendCommand>,
    shutdown: tokio::sync::watch::Sender<bool>,
    thread: Option<thread::JoinHandle<()>>,
}

impl Backend {
    #[cfg(test)]
    pub(crate) fn isolated() -> (
        Self,
        tokio::sync::mpsc::Receiver<BackendCommand>,
        tokio::sync::watch::Receiver<f32>,
    ) {
        let (commands, receiver) = tokio::sync::mpsc::channel(COMMAND_CAPACITY);
        let (volume, volume_receiver) = tokio::sync::watch::channel(0.72);
        let (shutdown, _) = tokio::sync::watch::channel(false);
        let handle = BackendHandle {
            senders: Arc::new(std::sync::Mutex::new(Senders {
                commands: commands.clone(),
                controls: commands.clone(),
                volume,
            })),
        };
        (
            Self {
                handle,
                commands,
                shutdown,
                thread: None,
            },
            receiver,
            volume_receiver,
        )
    }

    pub fn start() -> (Self, EventReceiver) {
        let (senders, shutdown, thread, events) = Self::spawn_worker();
        let commands = senders.commands.clone();
        (
            Self {
                handle: BackendHandle {
                    senders: Arc::new(std::sync::Mutex::new(senders)),
                },
                commands,
                shutdown,
                thread: Some(thread),
            },
            events,
        )
    }

    /// Starts a replacement worker and points `handle`, and every clone of it
    /// already handed out, at the new one.
    pub fn restart(handle: &BackendHandle) -> (Self, EventReceiver) {
        let (senders, shutdown, thread, events) = Self::spawn_worker();
        let commands = senders.commands.clone();
        handle.redirect(senders);
        (
            Self {
                handle: handle.clone(),
                commands,
                shutdown,
                thread: Some(thread),
            },
            events,
        )
    }

    fn spawn_worker() -> (
        Senders,
        tokio::sync::watch::Sender<bool>,
        thread::JoinHandle<()>,
        EventReceiver,
    ) {
        let (commands, command_receiver) = tokio::sync::mpsc::channel(COMMAND_CAPACITY);
        let (controls, control_receiver) = tokio::sync::mpsc::channel(CONTROL_CAPACITY);
        let (volume, volume_receiver) = tokio::sync::watch::channel(0.72);
        let (shutdown, shutdown_receiver) = tokio::sync::watch::channel(false);
        let (event_sender, events) = event_channel(shutdown_receiver.clone());
        let thread = thread::Builder::new()
            .name("cadence-backend".to_owned())
            .spawn(move || {
                // The backend is a command loop plus a few HTTP requests; a thread per
                // core only adds stacks and scheduler wakeups.
                let runtime = tokio::runtime::Builder::new_multi_thread()
                    .worker_threads(2)
                    .enable_all()
                    .build()
                    .expect("could not start Tokio");
                let acknowledged = runtime.block_on(run(
                    command_receiver,
                    control_receiver,
                    event_sender,
                    volume_receiver,
                    shutdown_receiver,
                ));
                runtime.shutdown_timeout(Duration::from_secs(1));
                if let Some(acknowledged) = acknowledged {
                    let _ = acknowledged.send(());
                }
            })
            .expect("could not start the Sonder backend");
        (
            Senders {
                commands,
                controls,
                volume,
            },
            shutdown,
            thread,
            events,
        )
    }

    pub fn handle(&self) -> BackendHandle {
        self.handle.clone()
    }
}

#[cfg(test)]
thread_local! {
    /// Set by a test that wants to see the artist page's listener request.
    pub(crate) static KEEP_LISTENER_REQUESTS: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

fn send_command(
    commands: &Sender<BackendCommand>,
    controls: &Sender<BackendCommand>,
    volume_sender: &tokio::sync::watch::Sender<f32>,
    command: BackendCommand,
) -> bool {
    if matches!(
        &command,
        BackendCommand::Authenticate { .. } | BackendCommand::Logout { .. }
    ) {
        return controls.try_send(command).is_ok();
    }
    // Most page tests are about what a page asks for itself; the extra
    // listener-count request is kept out of their way unless a test opts in.
    #[cfg(test)]
    if matches!(
        &command,
        BackendCommand::LoadArtistListeners { .. } | BackendCommand::LoadAlbumPlays { .. }
    ) && !KEEP_LISTENER_REQUESTS.with(std::cell::Cell::get)
    {
        return true;
    }
    // Playback reports go to Spotify, not to a page, so tests never see them.
    #[cfg(test)]
    if matches!(&command, BackendCommand::ReportPlayback(_)) {
        return true;
    }
    match command {
        BackendCommand::SetVolume(volume) => volume_sender.send(volume).is_ok(),
        command => commands.try_send(command).is_ok(),
    }
}

impl Drop for Backend {
    fn drop(&mut self) {
        if self.thread.is_none() {
            return;
        }
        let (acknowledged, acknowledgment) = mpsc::channel();
        let _ = self.shutdown.send(true);
        let deadline = Instant::now() + Duration::from_secs(2);
        let mut command = BackendCommand::Shutdown { acknowledged };
        let sent = loop {
            match self.commands.try_send(command) {
                Ok(()) => break true,
                Err(tokio::sync::mpsc::error::TrySendError::Full(returned))
                    if Instant::now() < deadline =>
                {
                    command = returned;
                    thread::sleep(Duration::from_millis(1));
                }
                Err(_) => break false,
            }
        };
        let remaining = deadline.saturating_duration_since(Instant::now());
        let stopped = sent && acknowledgment.recv_timeout(remaining).is_ok();
        if stopped && let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// Everything `run` needs once Spotify is usable.
struct Startup {
    store: BlockingStore,
    spotify: Spotify,
    configuration: Option<SpotifyConfiguration>,
    playback_snapshot: Option<PlaybackSnapshot>,
    playlist_cursor: Option<(Playlist, u32)>,
    playback_credentials_invalidated: bool,
}

/// The error carries the shutdown acknowledgment when the app quit before
/// setup finished, so the caller can hand it back to whoever asked to stop.
async fn start(
    commands: &mut Receiver<BackendCommand>,
    events: &EventSender,
    shutdown: &mut tokio::sync::watch::Receiver<bool>,
) -> Result<Startup, Option<StdSender<()>>> {
    let store = match BlockingStore::open_default().await {
        Ok(store) => store,
        Err(error) => {
            send_fatal_error(events, error).await;
            return Err(None);
        }
    };
    log::info!("startup: store opened");
    let playlist_cursor = store
        .call(|store| store.playback_playlist_cursor())
        .await
        .unwrap_or_else(|error| {
            log::warn!("could not restore playlist continuation: {error}");
            None
        });
    send_local_state(&store, events).await;
    let playback_snapshot = match store.playback_state().await {
        Ok(snapshot) => snapshot,
        Err(error) => {
            send_error(events, error).await;
            None
        }
    };
    if let Some(snapshot) = &playback_snapshot
        && let Some(current) = snapshot.tracks.get(snapshot.index)
    {
        let _ = events
            .send(BackendEvent::PlaybackSnapshotLoaded {
                current: current.clone(),
                next: snapshot
                    .tracks
                    .get(snapshot.index + 1..)
                    .unwrap_or_default()
                    .to_vec(),
                position_ms: snapshot.position_ms,
            })
            .await;
        let _ = events
            .send(BackendEvent::PlaybackPrevious(
                snapshot
                    .index
                    .checked_sub(1)
                    .and_then(|before| snapshot.tracks.get(before))
                    .cloned(),
            ))
            .await;
    }
    let environment_client_id = std::env::var("SPOTIFY_CLIENT_ID").ok();
    let saved_client_id = match store.call(|store| store.spotify_client_id()).await {
        Ok(client_id) => client_id,
        Err(error) => {
            send_fatal_error(events, error).await;
            return Err(None);
        }
    };
    let oauth_credentials_invalidated = match store
        .call(|store| store.spotify_oauth_credentials_invalidated())
        .await
    {
        Ok(invalidated) => invalidated,
        Err(error) => {
            send_fatal_error(events, error).await;
            return Err(None);
        }
    };
    let mut playback_credentials_invalidated = match store
        .call(|store| store.spotify_playback_credentials_invalidated())
        .await
    {
        Ok(invalidated) => invalidated,
        Err(error) => {
            send_fatal_error(events, error).await;
            return Err(None);
        }
    };
    let mut configuration =
        resolve_configuration(environment_client_id.as_deref(), saved_client_id.as_deref());
    let mut configuration_generation = 0;
    if let Some(configured) = configuration.clone()
        && !valid_client_id(&configured.client_id)
    {
        if configured.source == ClientIdSource::Environment {
            let _ = events
                .send(BackendEvent::SpotifyConfigured {
                    generation: 0,
                    client_id: configured.client_id,
                    source: ClientIdSource::Environment,
                })
                .await;
            let _ = events
                .send(BackendEvent::SpotifyConfigurationFailed {
                    generation: 0,
                    error: "SPOTIFY_CLIENT_ID must contain 32 hexadecimal characters".to_owned(),
                })
                .await;
            while let Some(command) = commands.recv().await {
                if let BackendCommand::Shutdown { acknowledged } = command {
                    return Err(Some(acknowledged));
                }
            }
            return Err(None);
        }
        if let Err(error) = store.call(|store| store.remove_spotify_client_id()).await {
            send_fatal_error(events, error).await;
            return Err(None);
        }
        configuration = None;
    }
    let spotify = loop {
        if let Some(configured) = &configuration {
            let spotify = tokio::select! {
                result = Spotify::from_client_id(
                    &configured.client_id,
                    !oauth_credentials_invalidated,
                ) => result,
                _ = wait_for_shutdown(shutdown) => return Err(receive_shutdown_acknowledgment(commands).await),
            };
            match spotify {
                Ok(spotify) => {
                    log::info!("startup: Spotify client configured");
                    break spotify;
                }
                Err(error) => {
                    let _ = events
                        .send(BackendEvent::SpotifyConfigurationFailed {
                            generation: configuration_generation,
                            error: error.to_string(),
                        })
                        .await;
                    if configured.source == ClientIdSource::Saved {
                        let _ = store.remove_spotify_client_id().await;
                        configuration = None;
                        continue;
                    }
                    return Err(None);
                }
            }
        }

        let _ = events.send(BackendEvent::SetupRequired).await;
        let command = tokio::select! {
            command = commands.recv() => command.ok_or(None)?,
            _ = wait_for_shutdown(shutdown) => return Err(receive_shutdown_acknowledgment(commands).await),
        };
        match command {
            BackendCommand::ConfigureSpotify {
                generation,
                client_id,
            } if valid_client_id(&client_id) => {
                let client_id = client_id.trim().to_owned();
                let candidate = tokio::select! {
                    result = Spotify::from_client_id(&client_id, false) => result,
                    _ = wait_for_shutdown(shutdown) => return Err(receive_shutdown_acknowledgment(commands).await),
                };
                let candidate = match candidate {
                    Ok(candidate) => candidate,
                    Err(error) => {
                        let _ = events
                            .send(BackendEvent::SpotifyConfigurationFailed {
                                generation,
                                error: error.to_string(),
                            })
                            .await;
                        continue;
                    }
                };
                if let Err(error) = store.configure_spotify(client_id.clone()).await {
                    let _ = events
                        .send(BackendEvent::SpotifyConfigurationFailed {
                            generation,
                            error: error.to_string(),
                        })
                        .await;
                    continue;
                }
                configuration = Some(SpotifyConfiguration {
                    client_id,
                    source: ClientIdSource::Saved,
                });
                configuration_generation = generation;
                playback_credentials_invalidated = true;
                break candidate;
            }
            BackendCommand::ConfigureSpotify { generation, .. } => {
                let _ = events
                    .send(BackendEvent::SpotifyConfigurationFailed {
                        generation,
                        error: "Spotify Client ID must contain 32 hexadecimal characters"
                            .to_owned(),
                    })
                    .await;
            }
            BackendCommand::Shutdown { acknowledged } => return Err(Some(acknowledged)),
            _ => {}
        }
    };
    let configured = configuration
        .as_ref()
        .expect("Spotify configuration must exist after setup");
    let _ = events
        .send(BackendEvent::SpotifyConfigured {
            generation: configuration_generation,
            client_id: configured.client_id.clone(),
            source: configured.source,
        })
        .await;
    Ok(Startup {
        store,
        spotify,
        configuration,
        playback_snapshot,
        playlist_cursor,
        playback_credentials_invalidated,
    })
}

async fn run(
    mut commands: Receiver<BackendCommand>,
    mut controls: Receiver<BackendCommand>,
    events: EventSender,
    mut volume: tokio::sync::watch::Receiver<f32>,
    mut shutdown: tokio::sync::watch::Receiver<bool>,
) -> Option<StdSender<()>> {
    let startup = match start(&mut commands, &events, &mut shutdown).await {
        Ok(startup) => startup,
        Err(acknowledged) => return acknowledged,
    };
    let mut worker = Worker::new(startup, events);
    if let Err(acknowledged) = worker.boot(&mut commands, &mut shutdown).await {
        return acknowledged;
    }
    let mut playback_health = tokio::time::interval(std::time::Duration::from_secs(5));
    playback_health.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    loop {
        let command = tokio::select! {
            command = controls.recv() => command?,
            command = commands.recv() => command?,
            _ = wait_for_shutdown(&mut shutdown) => {
                worker.session.finish_pending_logout().await;
                return receive_shutdown_acknowledgment(&mut commands).await;
            }
            changed = volume.changed() => {
                if changed.is_ok() && let Some(player) = &worker.connection.player {
                    player.set_volume(*volume.borrow_and_update());
                }
                continue;
            }
            _ = playback_health.tick() => {
                worker.connection.reconnect_if_dead(&worker.events).await;
                continue;
            }
            reconnected = finished(&mut worker.connection.reconnect) => {
                worker.connection.finish_reconnect(reconnected, &worker.events).await;
                if let Some((tracks, index)) = worker.connection.pending_play.take()
                    && let Err(error) = worker.play_context(tracks, index).await
                {
                    send_error(&worker.events, error).await;
                }
                continue;
            }
            connected = finished(&mut worker.connection.connect) => {
                worker.finish_connect(connected).await;
                continue;
            }
            refreshed = finished(&mut worker.favorites.task) => {
                worker.finish_favorite_refresh(refreshed).await;
                continue;
            }
            page = finished(&mut worker.playlist_prefetch) => {
                worker.finish_playlist_page(page).await;
                continue;
            }
            extended = finished(&mut worker.autoplay.task) => {
                worker.finish_autoplay(extended).await;
                continue;
            }
            radio = finished(&mut worker.radio.task) => {
                worker.finish_radio(radio).await;
                continue;
            }
            authorization = finished(&mut worker.session.authorization) => {
                worker.finish_authorization(authorization).await;
                continue;
            }
            logout = finished(&mut worker.session.logout) => {
                worker.finish_logout(logout).await;
                continue;
            }
        };
        if let Some(acknowledged) = worker.handle_command(command, &mut shutdown).await {
            return Some(acknowledged);
        }
    }
}

/// What a polled task slot produced: `None` when the slot was empty, otherwise
/// the task's output or its cancellation/panic error.
type Finished<T> = Option<Result<T, tokio::task::JoinError>>;

/// The running backend once Spotify is configured: the session state plus the
/// services that own the in-flight work.
struct Worker {
    events: EventSender,
    store: BlockingStore,
    spotify: Spotify,
    configuration: Option<SpotifyConfiguration>,
    playback_credentials_invalidated: bool,
    account_generation: u64,
    catalog_generation: Arc<AtomicU64>,
    queue: PlayQueue,
    shuffle: bool,
    /// Where shuffle will go next, as (current index, queue index), chosen
    /// ahead so the player bar can name the song and Next then plays it.
    next_pick: Option<(usize, usize)>,
    repeat: crate::model::Repeat,
    /// Where the list started, kept only while repeating all, so it can begin
    /// again after the played songs have been dropped from the queue.
    repeat_origin: Option<RepeatOrigin>,
    priority_next: usize,
    history_end: usize,
    connection: PlaybackConnection,
    catalog: CatalogFetches,
    favorites: FavoriteRefresh,
    radio: Radio,
    autoplay: Autoplay,
    playlist_cursor: Option<(Playlist, u32)>,
    /// What the stored queue holds, so a skip within it saves only the index.
    persisted_queue: PersistedQueue,
    pending_playlist_cursor: Option<Option<(Playlist, u32)>>,
    playlist_prefetch: Option<tokio::task::JoinHandle<Result<crate::model::PlaylistTrackPage>>>,
    session: SessionTasks,
    /// Registers the playback session with Spotify as a device, once a song
    /// plays, so Spotify can say what the account is listening to.
    presence: Option<crate::connect_presence::ConnectPresence>,
}

impl Drop for Worker {
    fn drop(&mut self) {
        abort_task(&mut self.playlist_prefetch);
    }
}

impl Worker {
    /// The Spotify session behind playback, for reads only it can make.
    fn playback_session(&self) -> Option<librespot::core::session::Session> {
        self.connection.player.as_ref()?.session().cloned()
    }

    /// Tells Spotify what is playing. The device is registered the first time
    /// something plays, and again if the session was replaced.
    fn report_playback(&mut self, report: Option<crate::connect_presence::Report>) {
        let Some(session) = self
            .playback_session()
            .filter(|session| !session.is_invalid())
        else {
            self.presence = None;
            return;
        };
        if !self
            .presence
            .as_ref()
            .is_some_and(|presence| presence.is_for(&session))
        {
            if report.is_none() {
                return;
            }
            match crate::connect_presence::ConnectPresence::start(session) {
                Ok(presence) => self.presence = Some(presence),
                Err(error) => {
                    log::warn!("connect state: {error:#}");
                    return;
                }
            }
        }
        if let Some(presence) = &self.presence {
            presence.report(report);
        }
    }

    fn new(startup: Startup, events: EventSender) -> Self {
        let queue = PlayQueue::from_snapshot(startup.playback_snapshot);
        let history_end = queue.index.unwrap_or(0);
        Self {
            events,
            store: startup.store,
            spotify: startup.spotify,
            configuration: startup.configuration,
            playback_credentials_invalidated: startup.playback_credentials_invalidated,
            account_generation: 0,
            catalog_generation: Arc::new(AtomicU64::new(0)),
            queue,
            history_end,
            shuffle: false,
            next_pick: None,
            repeat: crate::model::Repeat::Off,
            repeat_origin: None,
            priority_next: 0,
            connection: PlaybackConnection::default(),
            catalog: CatalogFetches::default(),
            favorites: FavoriteRefresh::default(),
            radio: Radio::default(),
            autoplay: Autoplay::default(),
            playlist_cursor: startup.playlist_cursor,
            persisted_queue: PersistedQueue::default(),
            pending_playlist_cursor: None,
            playlist_prefetch: None,
            session: SessionTasks::default(),
            presence: None,
        }
    }

    /// Kicks off the signed-in account's loads and the playback connection.
    /// The error carries the shutdown acknowledgment when the app quit first.
    async fn boot(
        &mut self,
        commands: &mut Receiver<BackendCommand>,
        shutdown: &mut tokio::sync::watch::Receiver<bool>,
    ) -> Result<(), Option<StdSender<()>>> {
        let is_authorized = tokio::select! {
            authorized = self.spotify.is_authorized() => match authorized {
                Ok(authorized) => authorized,
                Err(error) => {
                    send_fatal_error(&self.events, error).await;
                    return Err(None);
                }
            },
            _ = wait_for_shutdown(shutdown) => {
                return Err(receive_shutdown_acknowledgment(commands).await);
            }
        };
        if !is_authorized {
            let _ = self.events.send(BackendEvent::AuthorizationRequired).await;
            return Ok(());
        }
        log::info!("startup: account authorized");
        self.serve_cached_library().await;
        self.start_account_loads().await;
        self.connection.begin_connect(PlaybackConnectionRequest {
            load_saved_token: true,
            authorization: None,
        });
        Ok(())
    }

    /// Makes the session usable from the last launch's library before any
    /// request goes out. The fingerprint persisted beside it lets the boot
    /// revalidation answer Unchanged from the head probes alone; without a
    /// cache the load must deliver contents, so the fingerprint is forgotten.
    async fn serve_cached_library(&mut self) {
        let cached = match self.store.cached_library().await {
            Ok(cached) => cached,
            Err(error) => {
                send_error(&self.events, error).await;
                CachedLibrary::default()
            }
        };
        if cached.is_empty() {
            self.catalog.seed_fingerprint(None);
            return;
        }
        log::info!(
            "startup: serving {} liked tracks and {} playlists from the cache",
            cached.liked_tracks.len(),
            cached.playlists.len()
        );
        self.catalog.seed_fingerprint(cached.fingerprint);
        let generation = self.account_generation;
        let _ = self
            .events
            .send(BackendEvent::CachedLibrary {
                generation,
                liked_tracks: cached.liked_tracks,
                playlists: cached.playlists,
            })
            .await;
        let _ = self
            .events
            .send(BackendEvent::CatalogReady { generation })
            .await;
    }

    /// Returns the shutdown acknowledgment once a `Shutdown` command arrives;
    /// every other command is handled in place.
    async fn handle_command(
        &mut self,
        command: BackendCommand,
        shutdown: &mut tokio::sync::watch::Receiver<bool>,
    ) -> Option<StdSender<()>> {
        if self.session.logout.is_some()
            && !matches!(
                &command,
                BackendCommand::Logout { .. } | BackendCommand::Shutdown { .. }
            )
        {
            send_error(&self.events, "Spotify logout is still finishing").await;
            return None;
        }
        let result = match command {
            BackendCommand::ResetSpotifyConfiguration { generation } => {
                self.reset_spotify_configuration(generation).await
            }
            BackendCommand::ConfigureSpotify {
                generation,
                client_id,
            } => {
                self.configure_spotify(generation, client_id, shutdown)
                    .await
            }
            BackendCommand::Authenticate { generation } => {
                self.authenticate(generation).await;
                Ok(())
            }
            BackendCommand::Logout { generation } => {
                self.logout(generation).await;
                Ok(())
            }
            BackendCommand::ReloadLibrary { respond } => {
                self.reload_library(respond);
                Ok(())
            }
            BackendCommand::LoadHome { range, respond } => {
                self.catalog
                    .home(self.spotify.clone(), self.store.clone(), range, respond);
                Ok(())
            }
            BackendCommand::LoadProfile { respond } => {
                self.catalog
                    .profile(self.spotify.clone(), self.store.clone(), respond);
                Ok(())
            }
            BackendCommand::LoadProfileSaved { respond } => {
                self.catalog.profile_saved(self.store.clone(), respond);
                Ok(())
            }
            BackendCommand::LoadNewReleases { respond } => {
                self.catalog.new_releases(
                    self.spotify.clone(),
                    self.playback_session(),
                    self.store.clone(),
                    respond,
                );
                Ok(())
            }
            BackendCommand::LoadSavedAlbums { offset, respond } => {
                self.catalog
                    .saved_albums(self.spotify.clone(), offset, respond);
                Ok(())
            }
            BackendCommand::LoadFollowedArtists { after, respond } => {
                self.catalog
                    .followed_artists(self.spotify.clone(), after, respond);
                Ok(())
            }
            BackendCommand::LoadUpcoming { respond } => {
                self.catalog
                    .upcoming(self.spotify.clone(), self.store.clone(), respond);
                Ok(())
            }
            BackendCommand::LoadDiscover { respond } => {
                self.catalog
                    .discover(self.spotify.clone(), self.store.clone(), respond);
                Ok(())
            }
            BackendCommand::DismissSuggestion { source_id } => {
                dismiss_suggestion(&self.store, source_id).await;
                Ok(())
            }
            BackendCommand::SearchCatalog {
                query,
                live,
                respond,
            } => {
                let session = self.playback_session();
                self.catalog
                    .search(self.spotify.clone(), session, query, live, respond);
                Ok(())
            }
            BackendCommand::LoadMadeForYou { force, respond } => {
                let session = self.playback_session();
                self.catalog.made_for_you(
                    self.spotify.clone(),
                    self.store.clone(),
                    session,
                    force,
                    respond,
                );
                Ok(())
            }
            BackendCommand::LoadMadeForYouSaved { respond } => {
                self.catalog.made_for_you_saved(self.store.clone(), respond);
                Ok(())
            }
            BackendCommand::LoadPlaylist {
                playlist,
                offset,
                respond,
            } => {
                let session = self.playback_session();
                self.catalog
                    .playlist(self.spotify.clone(), session, playlist, offset, respond);
                Ok(())
            }
            BackendCommand::LoadArtistListeners { source_id, respond } => {
                let session = self.playback_session();
                self.catalog.artist_listeners(session, source_id, respond);
                Ok(())
            }
            BackendCommand::LoadAlbumPlays { source_id, respond } => {
                let session = self.playback_session();
                self.catalog.album_plays(session, source_id, respond);
                Ok(())
            }
            BackendCommand::LoadArtistReleases {
                source_id,
                offset,
                respond,
            } => {
                let session = self.playback_session();
                self.catalog
                    .artist_releases(session, source_id, offset, respond);
                Ok(())
            }
            BackendCommand::LoadArtist { source_id, respond } => {
                let session = self.playback_session();
                self.catalog
                    .artist(self.spotify.clone(), session, source_id, respond);
                Ok(())
            }
            BackendCommand::LoadArtistAlbums {
                source_id,
                offset,
                respond,
            } => {
                self.catalog
                    .artist_albums(self.spotify.clone(), source_id, offset, respond);
                Ok(())
            }
            BackendCommand::LoadAlbum { source_id, respond } => {
                let session = self.playback_session();
                self.catalog
                    .album(self.spotify.clone(), session, source_id, respond);
                Ok(())
            }
            BackendCommand::LoadLyrics { query, mut respond } => {
                let session = self.playback_session();
                let store = self.store.clone();
                // Skipping on drops the receiver, which ends the request.
                tokio::spawn(async move {
                    tokio::select! {
                        result = lyrics_for(&query, session, &store) => {
                            let _ = respond.send(result);
                        }
                        () = respond.closed() => {}
                    }
                });
                Ok(())
            }
            BackendCommand::LoadAudioFeatures {
                track_ids,
                mut respond,
            } => {
                let store = self.store.clone();
                let session = self.playback_session();
                // Leaving the page drops the receiver, which ends the request.
                tokio::spawn(async move {
                    tokio::select! {
                        biased;
                        () = respond.closed() => {}
                        result = run_with_timeout(
                            60,
                            "song details",
                            audio_features(&store, session, track_ids),
                        ) => {
                            let _ = respond.send(result);
                        }
                    }
                });
                Ok(())
            }
            BackendCommand::ReportPlayback(report) => {
                self.report_playback(report);
                Ok(())
            }
            BackendCommand::LoadCredits {
                track_id,
                isrc,
                mut respond,
            } => {
                let store = self.store.clone();
                let session = self.playback_session();
                // Spotify's list is only asked for with a session, and is kept
                // apart from MusicBrainz's, so an answer from the fallback made
                // while offline is not kept as if it were Spotify's.
                let key = match (&session, &track_id) {
                    (Some(_), Some(id)) => format!("credits:spotify:{id}"),
                    _ => format!(
                        "credits:{}",
                        isrc.as_deref().unwrap_or_default().trim().to_uppercase()
                    ),
                };
                // Closing the dialog drops the receiver, which ends the request.
                tokio::spawn(async move {
                    tokio::select! {
                        biased;
                        () = respond.closed() => {}
                        result = run_with_timeout(30, "credits", saved_or_fetch(
                            &store,
                            key,
                            CREDITS_CACHE_SECONDS,
                            crate::credits::fetch_best(
                                session.as_ref(),
                                track_id.as_deref(),
                                isrc.as_deref(),
                            ),
                        )) => {
                            let _ = respond.send(result);
                        }
                    }
                });
                Ok(())
            }
            BackendCommand::StartRadio { request_id, seed } if seed.is_local() => {
                let _ = self
                    .events
                    .send(BackendEvent::RadioFailed {
                        request_id,
                        error: "Track radio needs a song from Spotify".to_owned(),
                    })
                    .await;
                Ok(())
            }
            BackendCommand::StartRadio { request_id, seed } => {
                self.radio
                    .start(
                        request_id,
                        seed,
                        self.connection.player.clone(),
                        self.spotify.clone(),
                        &self.events,
                    )
                    .await;
                Ok(())
            }
            BackendCommand::PlayContext { tracks, index } => {
                self.prepare_playlist_context(None);
                self.play_context(tracks.to_vec(), index).await
            }
            BackendCommand::PlayQueueItem { offset } => {
                let index = self.queue.index.and_then(|index| index.checked_add(offset));
                if let Some(index) = index.filter(|index| *index < self.queue.tracks.len()) {
                    self.load_queue_track(index).await
                } else {
                    Ok(())
                }
            }
            BackendCommand::PlayPlaylistContext {
                playlist,
                tracks,
                index,
                next_offset,
            } => {
                self.prepare_playlist_context(next_offset.map(|offset| (playlist, offset)));
                self.play_context(tracks, index).await
            }
            BackendCommand::LoadLocalFiles {
                folders,
                rescan,
                respond,
            } => {
                tokio::spawn(load_local_files(
                    self.store.clone(),
                    folders,
                    rescan,
                    respond,
                ));
                Ok(())
            }
            BackendCommand::PlayNext(track) => self.play_next(track).await,
            BackendCommand::PlayNextMany(tracks) => self.play_next_many(tracks).await,
            BackendCommand::PlayAfterMany(tracks) => self.play_after_many(tracks).await,
            BackendCommand::AppendToQueue(track) => self.append_to_queue(track).await,
            BackendCommand::RestorePlayback {
                position_ms,
                playing,
            } => self.restore_playback(position_ms, playing).await,
            BackendCommand::SetSpotifyLiked {
                track,
                liked,
                respond,
            } => {
                let spotify = self.spotify.clone();
                let store = self.store.clone();
                let fingerprint = self.catalog.library_fingerprint.clone();
                let current_generation = self.catalog_generation.clone();
                let generation = self.account_generation;
                if self
                    .catalog
                    .library_write
                    .as_ref()
                    .is_some_and(|task| !task.is_finished())
                {
                    let _ = respond.send(Err(anyhow!(
                        "Another Spotify library update is still running"
                    )));
                    return None;
                }
                CatalogFetches::start(
                    &mut self.catalog.library_write,
                    respond,
                    "Spotify library update",
                    async move {
                        spotify.set_track_liked(&track.source_id, liked).await?;
                        // Forget the fingerprint until the cache edit lands, then
                        // restore the updated one so the next probe can still say
                        // "unchanged" instead of re-walking the whole library.
                        let previous = fingerprint.lock().expect("library fingerprint lock").take();
                        let next = previous
                            .as_ref()
                            .and_then(|known| known.after_like(&track.source_id, liked));
                        let persisted = next.clone();
                        match store
                            .call(move |store| {
                                if current_generation.load(Ordering::Acquire) == generation {
                                    store.set_cached_track_liked(
                                        &track,
                                        liked,
                                        persisted.as_ref(),
                                    )?;
                                    return Ok(true);
                                }
                                Ok(false)
                            })
                            .await
                        {
                            Ok(true) => {
                                if let Some(next) = next {
                                    commit_fingerprint(&fingerprint, next);
                                }
                            }
                            Ok(false) => {}
                            Err(error) => log::warn!(
                                "library: Spotify saved the change but cache update failed: {error:#}"
                            ),
                        }
                        Ok(())
                    },
                );
                Ok(())
            }
            BackendCommand::SetAlbumPinned { album, pinned } => {
                self.set_album_pinned(album, pinned).await
            }
            BackendCommand::SetPlaylistPinned { playlist, pinned } => {
                self.set_playlist_pinned(playlist, pinned).await
            }
            BackendCommand::CreatePlaylist { name, respond } => {
                let spotify = self.spotify.clone();
                // A write: it finishes even if the dialog is closed meanwhile,
                // rather than being cancelled half way and maybe made twice.
                tokio::spawn(async move {
                    let result = run_with_timeout(
                        CATALOG_TIMEOUT_SECONDS,
                        "Spotify playlist creation",
                        spotify.create_playlist(&name),
                    )
                    .await;
                    let _ = respond.send(result);
                });
                Ok(())
            }
            BackendCommand::AddToPlaylist {
                playlist_id,
                track_id,
                respond,
            } => {
                let spotify = self.spotify.clone();
                // A write, like creating one: it finishes even if the page
                // moves on, so the song is never added twice by a retry.
                tokio::spawn(async move {
                    let result = run_with_timeout(
                        CATALOG_TIMEOUT_SECONDS,
                        "Adding to the Spotify playlist",
                        spotify.add_to_playlist(&playlist_id, &track_id),
                    )
                    .await;
                    let _ = respond.send(result);
                });
                Ok(())
            }
            BackendCommand::DeletePlaylist {
                playlist_id,
                respond,
            } => {
                let spotify = self.spotify.clone();
                let store = self.store.clone();
                // A write: it finishes even if the dialog is closed meanwhile.
                tokio::spawn(async move {
                    let result = run_with_timeout(
                        CATALOG_TIMEOUT_SECONDS,
                        "Deleting the Spotify playlist",
                        spotify.delete_playlist(&playlist_id),
                    )
                    .await;
                    if result.is_ok() {
                        // The saved library still lists it, and would bring it
                        // back at the next start until Spotify is asked again.
                        // Only that one playlist leaves the cache.
                        let _ = store.forget_playlist(playlist_id.clone()).await;
                    }
                    let _ = respond.send(result);
                });
                Ok(())
            }
            BackendCommand::Resume => self.resume().await,
            BackendCommand::Pause => self.pause().await,
            BackendCommand::RetryPlayback => {
                self.retry_playback();
                Ok(())
            }
            BackendCommand::ResetPlayback => {
                self.reset_playback().await;
                Ok(())
            }
            BackendCommand::SetUpSoloist { api_key } => {
                self.set_up_soloist(api_key).await;
                Ok(())
            }
            BackendCommand::CancelSoloistSetup => {
                self.cancel_soloist_setup();
                Ok(())
            }
            BackendCommand::UseBuiltInPlayer => {
                self.use_built_in_player();
                Ok(())
            }
            BackendCommand::MarkPlayed(track) => self.mark_played(track).await,
            BackendCommand::SetShuffle(enabled) => {
                self.shuffle = enabled;
                self.next_pick = None;
                self.announce_next().await;
                Ok(())
            }
            BackendCommand::SetRepeat(repeat) => {
                self.repeat = repeat;
                if repeat != crate::model::Repeat::All {
                    self.repeat_origin = None;
                }
                Ok(())
            }
            BackendCommand::TrackEnded => {
                match self
                    .queue
                    .index
                    .filter(|_| self.repeat == crate::model::Repeat::One)
                {
                    Some(index) => self.load_queue_track(index).await,
                    None => self.next_track().await,
                }
            }
            BackendCommand::Next => self.next_track().await,
            BackendCommand::Previous => self.previous_track().await,
            BackendCommand::Seek(position_ms) => self.seek(position_ms).await,
            BackendCommand::SavePlaybackPosition {
                spotify_uri,
                position_ms,
            } => self.save_playback_position(spotify_uri, position_ms).await,
            // Unreachable in practice: send_command diverts SetVolume into the
            // volume watch, which the select loop applies directly.
            BackendCommand::SetVolume(volume) => self
                .connected_player()
                .map(|player| player.set_volume(volume)),
            BackendCommand::Shutdown { acknowledged } => {
                self.shutdown().await;
                return Some(acknowledged);
            }
        };
        if let Err(error) = result {
            send_error(&self.events, error).await;
        }
        None
    }

    async fn reset_spotify_configuration(&mut self, generation: u64) -> Result<()> {
        abort_task(&mut self.session.authorization);
        abort_task(&mut self.connection.connect);
        self.catalog_generation.store(generation, Ordering::Release);
        if self.configuration_is_from_environment() {
            let _ = self.events.send(BackendEvent::SpotifyConfigurationResetFailed(
                "SPOTIFY_CLIENT_ID is configured by the environment and cannot be changed in Sonder".to_owned(),
            )).await;
            return Ok(());
        }
        if let Err(error) = self.store.reset_spotify_configuration().await {
            let _ = self
                .events
                .send(BackendEvent::SpotifyConfigurationResetFailed(
                    error.to_string(),
                ))
                .await;
            return Ok(());
        }
        self.abort_account_work().await;
        self.stop_playback_session().await;
        self.playback_credentials_invalidated = true;
        self.configuration = None;
        if let Err(error) = self.spotify.logout().await {
            send_error(&self.events, error).await;
        }
        if let Err(error) = delete_playback_refresh_token().await {
            send_error(&self.events, error).await;
        }
        if let Err(error) = self.store.clear_library_cache().await {
            send_error(&self.events, error).await;
        }
        if let Err(error) = self.store.clear_playback_state().await {
            send_error(&self.events, error).await;
        }
        let _ = self.events.send(BackendEvent::LoggedOut).await;
        let _ = self.events.send(BackendEvent::SetupRequired).await;
        Ok(())
    }

    async fn configure_spotify(
        &mut self,
        generation: u64,
        client_id: String,
        shutdown: &mut tokio::sync::watch::Receiver<bool>,
    ) -> Result<()> {
        abort_task(&mut self.session.authorization);
        abort_task(&mut self.connection.connect);
        if self.configuration_is_from_environment() {
            self.send_configuration_failed(
                generation,
                "SPOTIFY_CLIENT_ID is configured by the environment and cannot be changed in Sonder",
            ).await;
            return Ok(());
        }
        if self.configuration.is_some() {
            self.send_configuration_failed(
                generation,
                "Remove the current Spotify configuration before replacing it.",
            )
            .await;
            return Ok(());
        }
        if !valid_client_id(&client_id) {
            self.send_configuration_failed(
                generation,
                "Spotify Client ID must contain 32 hexadecimal characters",
            )
            .await;
            return Ok(());
        }
        let client_id = client_id.trim().to_owned();
        let candidate = tokio::select! {
            result = Spotify::from_client_id(&client_id, false) => result,
            _ = wait_for_shutdown(shutdown) => return Ok(()),
        };
        let candidate = match candidate {
            Ok(candidate) => candidate,
            Err(error) => {
                self.send_configuration_failed(generation, error).await;
                return Ok(());
            }
        };
        if let Err(error) = self.store.configure_spotify(client_id.clone()).await {
            self.send_configuration_failed(generation, error).await;
            return Ok(());
        }
        self.spotify = candidate;
        self.playback_credentials_invalidated = true;
        self.configuration = Some(SpotifyConfiguration {
            client_id: client_id.clone(),
            source: ClientIdSource::Saved,
        });
        let _ = self
            .events
            .send(BackendEvent::SpotifyConfigured {
                generation,
                client_id,
                source: ClientIdSource::Saved,
            })
            .await;
        let _ = self.events.send(BackendEvent::AuthorizationRequired).await;
        Ok(())
    }

    async fn authenticate(&mut self, generation: u64) {
        abort_task(&mut self.connection.connect);
        let needs_playback = self
            .connection
            .player
            .as_ref()
            .is_none_or(|player| !player.is_connected());
        self.session.begin_authorization(
            generation,
            self.spotify.clone(),
            needs_playback,
            self.playback_credentials_invalidated,
        );
    }

    async fn logout(&mut self, generation: u64) {
        abort_task(&mut self.session.authorization);
        abort_task(&mut self.connection.connect);
        self.catalog_generation.store(generation, Ordering::Release);
        self.abort_account_work().await;
        self.stop_playback_session().await;
        self.playback_credentials_invalidated = true;
        self.session
            .begin_logout(self.store.clone(), self.spotify.clone());
    }

    fn reload_library(&mut self, respond: Reply<LibraryReload>) {
        // The boot load owns the first fetch; racing it would walk the whole
        // library twice. Answering Unchanged leaves the boot result standing.
        if self
            .catalog
            .library
            .as_ref()
            .is_some_and(|boot| !boot.is_finished())
        {
            let _ = respond.send(Ok(LibraryReload::Unchanged));
            return;
        }
        let spotify = self.spotify.clone();
        let store = self.store.clone();
        let generation = self.account_generation;
        let current_generation = self.catalog_generation.clone();
        let fingerprint = self.catalog.library_fingerprint.clone();
        abort_task(&mut self.catalog.reload);
        self.catalog.reload = Some(tokio::spawn(async move {
            let loaded =
                run_with_timeout(LIBRARY_TIMEOUT_SECONDS, "Spotify library request", async {
                    probe_and_load_library(&spotify, &store, &fingerprint).await
                })
                .await;
            // Keep the on-disk copy in step so the next launch paints
            // the refreshed list before the network answers.
            let loaded = match loaded {
                Ok(ProbedLibrary::Unchanged) => Ok(LibraryReload::Unchanged),
                Ok(ProbedLibrary::Changed {
                    contents: (liked_tracks, playlists),
                    fingerprint: probed,
                }) => match persist_library_cache(
                    &store,
                    liked_tracks,
                    playlists,
                    probed.clone(),
                    current_generation,
                    generation,
                )
                .await
                {
                    Ok(Some(contents)) => {
                        commit_fingerprint(&fingerprint, probed);
                        Ok(LibraryReload::Fresh(contents))
                    }
                    Ok(None) => Err(anyhow!("Spotify account changed while loading")),
                    Err(error) => Err(error),
                },
                Err(error) => Err(error),
            };
            let _ = respond.send(loaded);
        }));
    }

    async fn play_context(&mut self, tracks: Vec<Track>, index: usize) -> Result<()> {
        self.radio.cancel(&self.events).await;
        if self.connection.is_connecting() {
            self.connection.hold_play(tracks, index);
            return Ok(());
        }
        let spotify_uri = tracks
            .get(index)
            .and_then(|track| track.spotify_uri.clone())
            .unwrap_or_default();
        match load_context_track(&self.connection.player, &tracks, index, &self.events).await {
            Ok(()) => {
                if let Some(cursor) = self.pending_playlist_cursor.take() {
                    self.playlist_cursor = cursor;
                }
                self.queue.tracks = tracks;
                self.priority_next = 0;
                self.history_end = index;
                if self.repeat == crate::model::Repeat::All {
                    self.repeat_origin = Some((
                        Arc::from(self.queue.tracks.as_slice()),
                        self.playlist_cursor.clone(),
                    ));
                }
                self.commit_loaded_queue(index).await;
            }
            Err(error) => {
                self.pending_playlist_cursor = None;
                let _ = self
                    .events
                    .send(BackendEvent::TrackFailed {
                        spotify_uri,
                        error: error.to_string(),
                    })
                    .await;
                let _ = self.events.send(BackendEvent::PlaybackSettled).await;
            }
        }
        Ok(())
    }

    async fn play_next(&mut self, track: Track) -> Result<()> {
        self.play_next_many(vec![track]).await
    }

    async fn play_next_many(&mut self, tracks: Vec<Track>) -> Result<()> {
        self.insert_queued(tracks, false).await
    }

    /// Like `play_next_many`, but behind the songs already queued by hand.
    async fn play_after_many(&mut self, tracks: Vec<Track>) -> Result<()> {
        self.insert_queued(tracks, true).await
    }

    async fn insert_queued(&mut self, tracks: Vec<Track>, after_queued: bool) -> Result<()> {
        let index = self.queue.index.context("Nothing is currently playing")?;
        if tracks.is_empty() {
            return Ok(());
        }
        let added = tracks.len();
        let mut updated_tracks = self.queue.tracks.clone();
        // Songs queued by hand sit right after the current one, so "after"
        // lands behind them. Songs from before an earlier edit do not count.
        let queued = if after_queued && self.queue.index.unwrap_or(0) >= self.history_end {
            self.priority_next
        } else {
            0
        };
        let at = (index + 1 + queued).min(updated_tracks.len());
        updated_tracks.splice(at..at, tracks);
        self.replace_queue(updated_tracks, index).await?;
        if self.queue.index.unwrap_or(0) < self.history_end {
            // Editing from an earlier track establishes a new upcoming queue.
            self.history_end = self.queue.index.unwrap_or(0);
            self.priority_next = 0;
        }
        self.priority_next += added;
        // Queued songs now come first, so shuffle no longer picks.
        self.announce_next().await;
        Ok(())
    }

    async fn append_to_queue(&mut self, track: Track) -> Result<()> {
        self.play_next(track).await
    }

    async fn replace_queue(&mut self, mut tracks: Vec<Track>, index: usize) -> Result<()> {
        let prune = index.saturating_sub(PLAYED_TRACK_WINDOW);
        tracks.drain(..prune);
        let index = index - prune;
        self.store
            .set_playback_state(
                tracks.clone(),
                index,
                self.queue.position_ms,
                self.playlist_cursor.clone(),
            )
            .await?;
        self.history_end = self.history_end.saturating_sub(prune);
        self.persisted_queue = PersistedQueue::new(&tracks, &self.playlist_cursor);
        self.queue.tracks = tracks;
        self.queue.index = Some(index);
        self.next_pick = None;
        send_playback_context(&self.queue.tracks, index, &self.events).await;
        self.announce_next().await;
        Ok(())
    }

    async fn restore_playback(&mut self, position_ms: u32, playing: bool) -> Result<()> {
        let result = restore_context_track(
            &self.connection.player,
            &self.queue.tracks,
            self.queue.index,
            position_ms,
            playing,
            &self.events,
        )
        .await;
        if result.is_err() {
            let _ = self.events.send(BackendEvent::PlaybackSettled).await;
            return result;
        }
        let _ = self
            .events
            .send(BackendEvent::PlaybackRestored {
                position_ms,
                playing,
            })
            .await;
        // The restore performed a fresh load; the ended special-casing must
        // not survive it, or seeks would be swallowed against a live player.
        self.queue.ended = false;
        self.queue.position_ms = position_ms;
        if let Err(error) = self.store.update_playback_position(position_ms).await {
            send_error(&self.events, error).await;
        }
        if playing {
            self.maybe_prefetch_autoplay();
        }
        result
    }

    async fn mark_played(&mut self, track: Track) -> Result<()> {
        self.store.add_history(track).await?;
        send_local_state(&self.store, &self.events).await;
        Ok(())
    }

    async fn set_playlist_pinned(&mut self, playlist: Playlist, pinned: bool) -> Result<()> {
        self.store.set_playlist_pinned(playlist, pinned).await?;
        send_local_state(&self.store, &self.events).await;
        Ok(())
    }

    async fn set_album_pinned(&mut self, album: Album, pinned: bool) -> Result<()> {
        self.store.set_album_pinned(album, pinned).await?;
        send_local_state(&self.store, &self.events).await;
        Ok(())
    }

    async fn resume(&mut self) -> Result<()> {
        if self.queue.ended {
            // play() is a no-op in librespot's EndOfTrack state: reload the
            // current track at the seeker's position instead.
            let result = restore_context_track(
                &self.connection.player,
                &self.queue.tracks,
                self.queue.index,
                self.queue.position_ms,
                true,
                &self.events,
            )
            .await;
            match &result {
                Ok(()) => {
                    self.queue.ended = false;
                    // Replaying the still-last track re-arms the prefetch a
                    // failed earlier fetch may have left unarmed.
                    self.maybe_prefetch_autoplay();
                }
                Err(_) => {
                    let _ = self.events.send(BackendEvent::PlaybackSettled).await;
                }
            }
            return result;
        }
        let result = self.connected_player().map(|player| player.play());
        if result.is_err() {
            let _ = self.events.send(BackendEvent::PlaybackSettled).await;
        } else {
            self.maybe_prefetch_autoplay();
        }
        result
    }

    async fn pause(&self) -> Result<()> {
        let result = self.connected_player().map(|player| player.pause());
        if result.is_err() {
            let _ = self.events.send(BackendEvent::PlaybackSettled).await;
        }
        result
    }

    async fn next_track(&mut self) -> Result<()> {
        self.radio.cancel(&self.events).await;
        let Some(current) = self.queue.index else {
            let _ = self.events.send(BackendEvent::QueueEnded).await;
            return Ok(());
        };
        let next = current
            .checked_add(1)
            .filter(|index| *index < self.queue.tracks.len());
        let Some(index) = next else {
            // Repeating all starts the list again, unless more of it is still
            // to be fetched (the fetch continues into it on arrival).
            if self.repeat == crate::model::Repeat::All && self.playlist_cursor.is_none() {
                return self.restart_context().await;
            }
            // Nothing left to play: keep the last track current, but rewind
            // the seeker so Play visibly means "from the start". Skipping
            // forward mid-song lands here too, so silence the player rather
            // than showing a stopped UI over audio that keeps going.
            if let Ok(player) = self.connected_player() {
                player.stop();
            }
            self.queue.ended = true;
            self.queue.position_ms = 0;
            if let Err(error) = self.store.update_playback_position(0).await {
                send_error(&self.events, error).await;
            }
            let _ = self.events.send(BackendEvent::QueueEnded).await;
            // Late fallback: if the song outran the autoplay prefetch (or
            // none ran), this fetch resumes playback on arrival.
            self.maybe_prefetch_autoplay();
            return Ok(());
        };
        // Shuffle only the loaded lookahead: no playlist-wide fetch, duplicate
        // metadata, audio callback work, or changes to already-played history.
        // Explicit Add to Queue / Play Next entries retain their priority.
        let chosen = self.pick_next(current, index);
        self.next_pick = None;
        self.queue.tracks[index..=chosen].rotate_right(1);
        let result = self.load_queue_track(index).await;
        if result.is_err() {
            self.queue.tracks[index..=chosen].rotate_left(1);
        }
        result
    }

    /// Whether Next picks at random from the loaded lookahead: shuffle is on
    /// and no song was queued by hand.
    fn shuffle_applies(&self, current: usize) -> bool {
        self.shuffle && self.priority_next == 0 && current >= self.history_end
    }

    /// The queue index Next goes to from `current`, whose own successor is
    /// `index`. Under shuffle the choice is made once and remembered, so what
    /// the player bar shows is what plays.
    fn pick_next(&mut self, current: usize, index: usize) -> usize {
        if !self.shuffle_applies(current) {
            return index;
        }
        let len = self.queue.tracks.len();
        if let Some((from, chosen)) = self.next_pick
            && from == current
            && (index..len).contains(&chosen)
        {
            return chosen;
        }
        let chosen = fastrand::usize(index..len);
        self.next_pick = Some((current, chosen));
        chosen
    }

    /// Tells the player the song Next will go to when shuffle picks it. `None`
    /// means no override: the next song in the queue is the one.
    async fn announce_next(&mut self) {
        let next = match self.queue.index {
            Some(current)
                if self.shuffle_applies(current) && current + 1 < self.queue.tracks.len() =>
            {
                let chosen = self.pick_next(current, current + 1);
                self.queue.tracks.get(chosen).cloned()
            }
            _ => None,
        };
        let _ = self.events.send(BackendEvent::ShuffleNext(next)).await;
    }

    /// Begins the list again from its first song.
    async fn restart_context(&mut self) -> Result<()> {
        let (tracks, cursor) = match self.repeat_origin.clone() {
            Some((tracks, cursor)) => (tracks.to_vec(), cursor),
            // Not started under repeat: the songs still in the queue.
            None => (self.queue.tracks.clone(), None),
        };
        if tracks.is_empty() {
            return Ok(());
        }
        self.pending_playlist_cursor = Some(cursor);
        self.play_context(tracks, 0).await
    }

    async fn previous_track(&mut self) -> Result<()> {
        self.radio.cancel(&self.events).await;
        if let Some(index) = self.queue.index.and_then(|index| index.checked_sub(1)) {
            return self.load_queue_track(index).await;
        }
        let result = self.connected_player().map(|player| player.seek(0));
        let _ = self.events.send(BackendEvent::PlaybackSettled).await;
        if result.is_ok() {
            self.queue.position_ms = 0;
            if let Err(error) = self.store.update_playback_position(0).await {
                send_error(&self.events, error).await;
            }
        }
        result
    }

    /// Loads the queue entry at `index` and persists it as the playing track.
    async fn load_queue_track(&mut self, index: usize) -> Result<()> {
        let result = load_context_track(
            &self.connection.player,
            &self.queue.tracks,
            index,
            &self.events,
        )
        .await;
        if result.is_err() {
            let _ = self.events.send(BackendEvent::PlaybackSettled).await;
            return result;
        }
        self.priority_next = self
            .priority_next
            .saturating_sub(index.saturating_sub(self.history_end));
        self.commit_loaded_queue(index).await;
        result
    }

    /// The invariant after any successful queue-track load: current index,
    /// rewound position, a live (not ended) queue, a persisted snapshot,
    /// and an armed autoplay prefetch when the track is the queue's last.
    async fn commit_loaded_queue(&mut self, index: usize) {
        self.queue.index = Some(index);
        self.queue.position_ms = 0;
        self.queue.ended = false;
        let prune = index.saturating_sub(PLAYED_TRACK_WINDOW);
        self.history_end = self.history_end.max(index).saturating_sub(prune);
        self.queue.prune(prune);
        let saved = match self
            .persisted_queue
            .offset_of(&self.queue.tracks, &self.playlist_cursor)
        {
            // Same queue as stored: only the position in it moved.
            Some(offset) => {
                self.store
                    .set_playback_index(offset + index - prune, self.playlist_cursor.clone())
                    .await
            }
            None => {
                self.persisted_queue =
                    PersistedQueue::new(&self.queue.tracks, &self.playlist_cursor);
                self.store
                    .set_playback_state(
                        self.queue.tracks.clone(),
                        index - prune,
                        0,
                        self.playlist_cursor.clone(),
                    )
                    .await
            }
        };
        if let Err(error) = saved {
            self.persisted_queue = PersistedQueue::default();
            send_error(&self.events, error).await;
        }
        self.next_pick = None;
        self.announce_next().await;
        self.maybe_prefetch_autoplay();
    }

    async fn seek(&mut self, position_ms: u32) -> Result<()> {
        // While ended, seek() would be a no-op too; remember the position for
        // the reload that Resume performs.
        if !self.queue.ended {
            self.connected_player()
                .map(|player| player.seek(position_ms))?;
        }
        self.queue.position_ms = position_ms;
        if let Err(error) = self.store.update_playback_position(position_ms).await {
            send_error(&self.events, error).await;
        }
        Ok(())
    }

    async fn save_playback_position(
        &mut self,
        spotify_uri: String,
        position_ms: u32,
    ) -> Result<()> {
        let current_uri = self
            .queue
            .index
            .and_then(|index| self.queue.tracks.get(index))
            .and_then(|track| track.spotify_uri.as_deref());
        if current_uri != Some(spotify_uri.as_str()) {
            return Ok(());
        }
        self.queue.position_ms = position_ms;
        self.store.update_playback_position(position_ms).await
    }

    async fn shutdown(&mut self) {
        self.abort_account_work().await;
        abort_task(&mut self.session.authorization);
        abort_task(&mut self.connection.connect);
        if let Some(task) = self.session.logout.take()
            && let Err(error) = task.await
        {
            send_error(&self.events, error).await;
        }
        self.connection.abort_attempts();
        if let Some(presence) = self.presence.take() {
            presence.shutdown().await;
        }
        self.connection.disconnect();
    }

    /// Connects playback again with what is saved, as on launch.
    fn retry_playback(&mut self) {
        self.connection.pending_play = None;
        self.connection.begin_connect(PlaybackConnectionRequest {
            load_saved_token: !self.playback_credentials_invalidated,
            authorization: None,
        });
    }

    /// Drops the playback sign-in and starts a fresh one. The library sign-in,
    /// queue and settings stay; only the player's own approval is redone.
    async fn reset_playback(&mut self) {
        self.connection.abort_attempts();
        self.connection.disconnect();
        self.connection.pending_play = None;
        self.playback_credentials_invalidated = true;
        if let Err(error) = self.store.set_playback_credentials_invalidated(true).await {
            send_error(&self.events, error).await;
        }
        if let Err(error) = delete_playback_refresh_token().await {
            send_error(&self.events, error).await;
        }
        let authorization = match Playback::prepare_authorization().await {
            Ok(authorization) => authorization,
            Err(error) => {
                let _ = self
                    .events
                    .send(BackendEvent::PlaybackConnectFailed(format!("{error:#}")))
                    .await;
                return;
            }
        };
        let url = authorization.url().to_owned();
        log::info!("playback: asking for a new playback sign-in");
        let _ = self
            .events
            .send(BackendEvent::PlaybackApprovalRequested { url: url.clone() })
            .await;
        // The window offers to open the page again if this one doesn't show.
        tokio::task::spawn_blocking(move || {
            if let Err(error) = open::that(url) {
                log::warn!("playback: could not open the sign-in page: {error}");
            }
        });
        self.connection.begin_connect(PlaybackConnectionRequest {
            load_saved_token: false,
            authorization: Some(authorization),
        });
    }

    /// Starts Spotify's own player. A working player stays until the new one
    /// is ready, so a setup that fails costs nothing.
    async fn set_up_soloist(&mut self, api_key: Option<String>) {
        let given = api_key
            .map(|key| key.trim().to_owned())
            .filter(|key| !key.is_empty());
        let step = |step| BackendEvent::SoloistSetup(step);
        if !crate::soloist::supported() {
            let _ = self
                .events
                .send(step(crate::soloist::Step::Failed(
                    "Spotify doesn’t make its player for this computer yet.".to_owned(),
                )))
                .await;
            return;
        }
        let key = match given {
            Some(key) => key,
            None => match crate::soloist::saved_key().await {
                Ok(Some(key)) => key,
                Ok(None) => {
                    let _ = self.events.send(step(crate::soloist::Step::NeedKey)).await;
                    return;
                }
                Err(error) => {
                    let _ = self
                        .events
                        .send(step(crate::soloist::Step::Failed(format!("{error:#}"))))
                        .await;
                    return;
                }
            },
        };
        self.connection.begin_soloist_setup(key, &self.events);
    }

    /// With no Spotify player to be had, local files can still play: they
    /// need nothing from Spotify. A Spotify song fails as it would anyway.
    fn adopt_local_player(&mut self) {
        if self.connection.player.is_some() {
            return;
        }
        match crate::playback::BuiltIn::offline() {
            Ok(local) => self
                .connection
                .adopt(Playback::BuiltIn(local), &self.events),
            Err(error) => log::warn!("playback: no player for local files: {error:#}"),
        }
    }

    fn cancel_soloist_setup(&mut self) {
        if self.connection.setup {
            log::info!("soloist: setup cancelled");
            abort_task(&mut self.connection.connect);
            self.connection.setup = false;
        }
    }

    fn use_built_in_player(&mut self) {
        self.cancel_soloist_setup();
        crate::playback::set_engine(crate::playback::Engine::BuiltIn);
        self.retry_playback();
    }

    async fn finish_connect(&mut self, connected: Finished<Result<Playback>>) {
        self.connection.connect = None;
        let setup = std::mem::take(&mut self.connection.setup);
        match connected {
            Some(Ok(Ok(player))) => {
                log::info!("playback: connected");
                if matches!(player, Playback::Soloist { .. }) {
                    crate::playback::set_engine(crate::playback::Engine::Soloist);
                }
                self.connection.adopt(player, &self.events);
                if setup {
                    let _ = self
                        .events
                        .send(BackendEvent::SoloistSetup(crate::soloist::Step::Done))
                        .await;
                }
                self.playback_credentials_invalidated = false;
                if let Err(error) = self.store.set_playback_credentials_invalidated(false).await {
                    send_error(&self.events, error).await;
                }
                let _ = self.events.send(BackendEvent::PlaybackReady).await;
                if let Some((tracks, index)) = self.connection.pending_play.take() {
                    if let Err(error) = self.play_context(tracks, index).await {
                        send_error(&self.events, error).await;
                    }
                } else if self.connection.connect_restoring {
                    let _ = self.events.send(BackendEvent::PlaybackReconnected).await;
                } else if let Err(error) = restore_saved_playback(
                    &self.connection.player,
                    &self.queue.tracks,
                    self.queue.index,
                    self.queue.position_ms,
                    &self.events,
                )
                .await
                {
                    send_error(&self.events, error).await;
                }
            }
            Some(Ok(Err(error))) => {
                self.connection
                    .fail_pending_play(&error, &self.events)
                    .await;
                self.pending_playlist_cursor = None;
                self.adopt_local_player();
                if setup {
                    log::warn!("soloist: setup failed: {error:#}");
                    let message = match error.downcast_ref::<crate::soloist::SetupError>() {
                        Some(error) => error.to_string(),
                        None => format!("{error:#}"),
                    };
                    let _ = self
                        .events
                        .send(BackendEvent::SoloistSetup(crate::soloist::Step::Failed(
                            message,
                        )))
                        .await;
                } else if error
                    .downcast_ref::<crate::playback::PremiumRequired>()
                    .is_some()
                {
                    let _ = self.events.send(BackendEvent::PremiumRequired).await;
                } else {
                    log::warn!("playback: could not connect: {error:#}");
                    let _ = self
                        .events
                        .send(BackendEvent::PlaybackConnectFailed(format!("{error:#}")))
                        .await;
                }
            }
            Some(Err(error)) => {
                self.connection
                    .fail_pending_play(&error, &self.events)
                    .await;
                self.pending_playlist_cursor = None;
                send_error(&self.events, error).await;
            }
            None => {}
        }
        self.connection.connect_restoring = false;
    }

    async fn finish_favorite_refresh(&mut self, refreshed: Finished<Result<Vec<Track>>>) {
        self.favorites.task = None;
        match refreshed {
            Some(Ok(Ok(tracks))) => {
                let mut changed = false;
                for track in tracks {
                    match self.store.set_favorite(track, true).await {
                        Ok(()) => changed = true,
                        Err(error) => send_error(&self.events, error).await,
                    }
                }
                if changed {
                    send_local_state(&self.store, &self.events).await;
                }
            }
            Some(Ok(Err(error))) => send_error(&self.events, error).await,
            Some(Err(error)) => send_error(&self.events, error).await,
            None => {}
        }
    }

    async fn finish_radio(&mut self, radio: Finished<(u64, Result<Vec<Track>>)>) {
        self.radio.task = None;
        self.radio.request_id = None;
        match radio {
            Some(Ok((request_id, Ok(tracks)))) => {
                match load_context_track(&self.connection.player, &tracks, 0, &self.events).await {
                    Ok(()) => {
                        self.cancel_playlist_continuation();
                        self.queue.tracks = tracks;
                        self.commit_loaded_queue(0).await;
                        let _ = self
                            .events
                            .send(BackendEvent::RadioStarted { request_id })
                            .await;
                    }
                    Err(error) => {
                        let _ = self
                            .events
                            .send(BackendEvent::RadioFailed {
                                request_id,
                                error: error.to_string(),
                            })
                            .await;
                        let _ = self.events.send(BackendEvent::PlaybackSettled).await;
                    }
                }
            }
            Some(Ok((request_id, Err(error)))) => {
                let _ = self
                    .events
                    .send(BackendEvent::RadioFailed {
                        request_id,
                        error: error.to_string(),
                    })
                    .await;
                let _ = self.events.send(BackendEvent::PlaybackSettled).await;
            }
            Some(Err(error)) => send_error(&self.events, error).await,
            None => {}
        }
    }

    async fn finish_authorization(
        &mut self,
        authorization: Finished<(u64, Result<AuthorizationSuccess>)>,
    ) {
        self.session.authorization = None;
        match authorization {
            Some(Ok((generation, Ok(success)))) => {
                if let Err(error) = self.store.set_oauth_credentials_invalidated(false).await {
                    send_error(&self.events, error).await;
                }
                self.account_generation = generation;
                self.catalog_generation.store(generation, Ordering::Release);
                self.abort_account_work().await;
                self.catalog.seed_fingerprint(None);
                self.start_account_loads().await;
                if let Some(request) = success.playback {
                    self.connection.begin_connect(request);
                }
            }
            Some(Ok((_, Err(error)))) => {
                let _ = self
                    .events
                    .send(BackendEvent::AuthorizationFailed(error.to_string()))
                    .await;
            }
            Some(Err(error)) => send_error(&self.events, error).await,
            None => {}
        }
    }

    async fn finish_logout(&mut self, logout: Finished<Result<()>>) {
        self.session.logout = None;
        match logout {
            Some(Ok(Ok(()))) => {
                let _ = self.events.send(BackendEvent::LoggedOut).await;
            }
            Some(Ok(Err(error))) => {
                let _ = self.events.send(BackendEvent::LoggedOut).await;
                send_error(&self.events, error).await;
            }
            Some(Err(error)) => send_error(&self.events, error).await,
            None => {}
        }
    }

    /// Starts the library load and favorite refresh for the signed-in account.
    async fn start_account_loads(&mut self) {
        self.catalog.load_library(
            self.spotify.clone(),
            self.store.clone(),
            self.account_generation,
            self.catalog_generation.clone(),
            self.events.clone(),
        );
        self.favorites
            .start(&self.store, self.spotify.clone(), &self.events)
            .await;
    }

    /// Stops every task tied to the signed-in account: catalog loads, the
    /// favorite refresh, and radio.
    async fn abort_account_work(&mut self) {
        self.cancel_playlist_continuation();
        self.catalog.abort_all();
        self.favorites.abort();
        self.radio.cancel(&self.events).await;
        abort_task(&mut self.autoplay.task);
    }

    /// Drops the live playback session and forgets the queue.
    async fn stop_playback_session(&mut self) {
        self.connection.pending_play = None;
        if let Some(presence) = self.presence.take() {
            presence.shutdown().await;
        }
        self.connection.disconnect();
        abort_task(&mut self.connection.reconnect);
        self.connection.reconnect_pending = false;
        self.queue.tracks.clear();
        self.queue.index = None;
        // A fresh session must not inherit the ended special-casing.
        self.queue.ended = false;
    }

    /// Starts a radio prefetch when the playing track is the queue's last,
    /// so autoplay can extend the queue before it runs out. The preference
    /// is read inside the task and re-checked when the result lands, so a
    /// toggle takes effect without replumbing.
    fn prepare_playlist_context(&mut self, cursor: Option<(Playlist, u32)>) {
        abort_task(&mut self.playlist_prefetch);
        abort_task(&mut self.autoplay.task);
        // Commit only after the new track opens. A failed play must leave the
        // previous playlist's continuation attached to its existing queue.
        self.pending_playlist_cursor = Some(cursor);
    }

    fn cancel_playlist_continuation(&mut self) {
        abort_task(&mut self.playlist_prefetch);
        self.playlist_cursor = None;
        self.pending_playlist_cursor = None;
        abort_task(&mut self.autoplay.task);
    }

    /// Keep only a small lookahead in memory. This belongs to the process so
    /// closing/navigating away from the playlist never cuts playback short.
    fn prefetch_playlist(&mut self) {
        if self.playlist_prefetch.is_some() {
            return;
        }
        let Some((playlist, offset)) = self.playlist_cursor.as_ref() else {
            return;
        };
        let spotify = self.spotify.clone();
        let session = self.playback_session();
        let playlist = playlist.clone();
        let offset = *offset;
        self.playlist_prefetch = Some(tokio::spawn(async move {
            run_with_timeout(
                CATALOG_TIMEOUT_SECONDS,
                "Spotify playlist playback page",
                playlist_page(&spotify, session, &playlist, offset),
            )
            .await
        }));
    }

    async fn finish_playlist_page(
        &mut self,
        result: Finished<Result<crate::model::PlaylistTrackPage>>,
    ) {
        self.playlist_prefetch = None;
        let page = match result {
            Some(Ok(Ok(page))) => page,
            Some(Ok(Err(error))) => {
                send_error(&self.events, error).await;
                return;
            }
            _ => return,
        };
        let old_cursor = self.playlist_cursor.clone();
        let Some((playlist, _)) = self.playlist_cursor.take() else {
            return;
        };
        self.playlist_cursor = page.next_offset.map(|offset| (playlist, offset));
        let Some(index) = self.queue.index else {
            return;
        };
        let old_len = self.queue.tracks.len();
        let ended = self.queue.ended;
        let mut tracks = self.queue.tracks.clone();
        tracks.extend(page.tracks);
        if let Err(error) = self.replace_queue(tracks, index).await {
            self.playlist_cursor = old_cursor;
            send_error(&self.events, error).await;
            return;
        }
        if ended && self.queue.tracks.len() > old_len {
            if let Err(error) = self.next_track().await {
                send_error(&self.events, error).await;
            }
        } else {
            self.maybe_prefetch_autoplay();
        }
    }

    fn maybe_prefetch_autoplay(&mut self) {
        if self.pending_playlist_cursor.is_some() {
            return;
        }
        if self.playlist_cursor.is_some() {
            if self
                .queue
                .index
                .is_some_and(|index| self.queue.tracks.len().saturating_sub(index + 1) <= 5)
            {
                self.prefetch_playlist();
            }
            return;
        }
        let Some(index) = self.queue.index else {
            return;
        };
        if index + 1 < self.queue.tracks.len() {
            return;
        }
        let Some(seed) = self.queue.tracks.get(index).cloned() else {
            return;
        };
        // Spotify radio is seeded by a Spotify track; a local file has no
        // place in its catalog, so the queue simply ends.
        if seed.is_local() {
            return;
        }
        if self.autoplay.fruitless_seed.as_deref() == Some(seed.source_id.as_str()) {
            return;
        }
        if self.autoplay.task.is_some()
            && self.autoplay.seed_id.as_deref() == Some(seed.source_id.as_str())
        {
            return;
        }
        // Any pending fetch at this point is seeded on music the listener
        // has moved away from; its result must never touch this queue.
        abort_task(&mut self.autoplay.task);
        self.autoplay.seed_id = Some(seed.source_id.clone());
        let player = self.connection.player.clone();
        let spotify = self.spotify.clone();
        let store = self.store.clone();
        self.autoplay.task = Some(tokio::spawn(async move {
            if !store.call(|store| store.preferences()).await?.autoplay {
                return Ok(None);
            }
            run_with_timeout(60, "Spotify autoplay radio", async {
                let player = player.context("Spotify playback is not connected")?;
                let seed_uri = seed
                    .spotify_uri
                    .as_deref()
                    .context("autoplay seed has no Spotify track URI")?;
                let uris = player.radio_track_uris(seed_uri).await?;
                resolve_radio_tracks(&player, &spotify, &uris)
                    .await
                    .map(Some)
            })
            .await
        }));
    }

    /// Extends the queue with a finished autoplay prefetch, and picks the
    /// music back up when the song outran the fetch.
    async fn finish_autoplay(&mut self, extended: Finished<Result<Option<Vec<Track>>>>) {
        self.autoplay.task = None;
        let seed_id = self.autoplay.seed_id.take();
        let tracks = match extended {
            Some(Ok(Ok(Some(tracks)))) => tracks,
            // The preference was off when the task looked: not a dry seed.
            Some(Ok(Ok(None))) => return,
            Some(Ok(Err(error))) => {
                log::warn!("autoplay: radio prefetch failed: {error:#}");
                self.autoplay.fruitless_seed = seed_id;
                return;
            }
            Some(Err(error)) => {
                send_error(&self.events, error).await;
                return;
            }
            None => return,
        };
        // The queue may have moved on while the prefetch ran; a result for
        // any other seed than the still-playing last track is stale.
        let Some(index) = self.queue.index else {
            return;
        };
        if index + 1 < self.queue.tracks.len() {
            return;
        }
        let current_seed = self
            .queue
            .tracks
            .get(index)
            .map(|track| track.source_id.as_str());
        if seed_id.as_deref() != current_seed {
            return;
        }
        // The listener may have switched autoplay off while this ran.
        match self.store.call(|store| store.preferences()).await {
            Ok(preferences) if !preferences.autoplay => return,
            Ok(_) => {}
            Err(error) => {
                send_error(&self.events, error).await;
                return;
            }
        }
        let additions: Vec<Track> = {
            let mut known: HashSet<String> = self
                .queue
                .tracks
                .iter()
                .map(|track| track.source_id.clone())
                .collect();
            tracks
                .into_iter()
                .filter(|track| known.insert(track.source_id.clone()))
                .collect()
        };
        if additions.is_empty() {
            // Radio had nothing new for this seed; autoplay rests here the
            // way Spotify's does when its well runs dry.
            self.autoplay.fruitless_seed = seed_id;
            return;
        }
        let mut updated = self.queue.tracks.clone();
        updated.extend(additions);
        let ended = self.queue.ended;
        if let Err(error) = self.replace_queue(updated, index).await {
            send_error(&self.events, error).await;
            return;
        }
        if ended {
            // The song outran the fetch: continue into the extension rather
            // than leaving playback parked on the ended state.
            if let Err(error) = self.next_track().await {
                send_error(&self.events, error).await;
            }
        }
    }

    fn connected_player(&self) -> Result<&Playback> {
        self.connection
            .player
            .as_ref()
            .context("Spotify playback is not connected")
    }

    fn configuration_is_from_environment(&self) -> bool {
        self.configuration
            .as_ref()
            .is_some_and(|configuration| configuration.source == ClientIdSource::Environment)
    }

    async fn send_configuration_failed(&self, generation: u64, error: impl std::fmt::Display) {
        let _ = self
            .events
            .send(BackendEvent::SpotifyConfigurationFailed {
                generation,
                error: error.to_string(),
            })
            .await;
    }
}

/// The queue as last handed to the player and saved to disk.
/// The list repeat-all starts again, and where its remaining pages continue.
type RepeatOrigin = (Arc<[Track]>, Option<(Playlist, u32)>);

#[derive(Default)]
struct PlayQueue {
    tracks: Vec<Track>,
    index: Option<usize>,
    position_ms: u32,
    /// The last track finished with nothing after it. librespot sits in
    /// EndOfTrack, where play() and seek() are no-ops; only a fresh load
    /// leaves it, so Resume and Seek take different paths while this is set.
    ended: bool,
}

/// A cheap fingerprint of the queue last written to the store: one hash per
/// song, plus the playlist cursor saved with it.
#[derive(Default)]
struct PersistedQueue {
    hashes: Vec<u64>,
    cursor: Option<(Playlist, u32)>,
}

impl PersistedQueue {
    fn new(tracks: &[Track], cursor: &Option<(Playlist, u32)>) -> Self {
        Self {
            hashes: track_hashes(tracks),
            cursor: cursor.clone(),
        }
    }

    /// Where `tracks` starts inside the stored queue, when they are exactly its
    /// tail (the played songs in front having been pruned).
    fn offset_of(&self, tracks: &[Track], cursor: &Option<(Playlist, u32)>) -> Option<usize> {
        let offset = self.hashes.len().checked_sub(tracks.len())?;
        (!tracks.is_empty()
            && self.cursor == *cursor
            && self.hashes[offset..] == track_hashes(tracks))
        .then_some(offset)
    }
}

fn track_hashes(tracks: &[Track]) -> Vec<u64> {
    use std::hash::{Hash, Hasher};
    tracks
        .iter()
        .map(|track| {
            let mut hasher = std::collections::hash_map::DefaultHasher::new();
            track.source_id.hash(&mut hasher);
            track.spotify_uri.hash(&mut hasher);
            track.title.hash(&mut hasher);
            track.duration_ms.hash(&mut hasher);
            hasher.finish()
        })
        .collect()
}

impl PlayQueue {
    fn prune(&mut self, count: usize) {
        if count == 0 {
            return;
        }
        self.tracks.drain(..count);
        self.index = self.index.map(|index| index - count);
        // Vec::drain retains capacity; release a formerly huge played playlist.
        if self.tracks.capacity() > self.tracks.len().saturating_mul(2) {
            self.tracks.shrink_to_fit();
        }
    }

    fn from_snapshot(snapshot: Option<PlaybackSnapshot>) -> Self {
        match snapshot {
            Some(snapshot) => {
                let mut queue = Self {
                    tracks: snapshot.tracks,
                    index: Some(snapshot.index),
                    position_ms: snapshot.position_ms,
                    ended: false,
                };
                queue.prune(snapshot.index.saturating_sub(PLAYED_TRACK_WINDOW));
                queue
            }
            None => Self::default(),
        }
    }
}

/// The sign-in and sign-out flows, at most one of each in flight.
#[derive(Default)]
struct SessionTasks {
    authorization: Option<tokio::task::JoinHandle<(u64, Result<AuthorizationSuccess>)>>,
    logout: Option<tokio::task::JoinHandle<Result<()>>>,
}

impl SessionTasks {
    fn begin_authorization(
        &mut self,
        generation: u64,
        spotify: Spotify,
        needs_playback: bool,
        playback_credentials_invalidated: bool,
    ) {
        abort_task(&mut self.authorization);
        self.authorization = Some(tokio::spawn(async move {
            let result =
                authorize_account(spotify, needs_playback, playback_credentials_invalidated).await;
            (generation, result)
        }));
    }

    fn begin_logout(&mut self, store: BlockingStore, spotify: Spotify) {
        abort_task(&mut self.logout);
        self.logout = Some(tokio::spawn(logout_account(store, spotify)));
    }

    async fn finish_pending_logout(&mut self) {
        if let Some(task) = self.logout.take() {
            let _ = task.await;
        }
    }
}

/// Favorites saved before tracks carried full catalog references get their
/// missing artist and album ids re-resolved once per sign-in.
#[derive(Default)]
struct FavoriteRefresh {
    task: Option<tokio::task::JoinHandle<Result<Vec<Track>>>>,
}

impl FavoriteRefresh {
    async fn start(&mut self, store: &BlockingStore, spotify: Spotify, events: &EventSender) {
        self.abort();
        let favorites = match store.favorites().await {
            Ok(favorites) => favorites,
            Err(error) => {
                send_error(events, error).await;
                return;
            }
        };
        let uris = favorites
            .into_iter()
            .filter(favorite_needs_catalog_refresh)
            .map(|track| {
                track
                    .spotify_uri
                    .unwrap_or_else(|| format!("spotify:track:{}", track.source_id))
            })
            .collect::<Vec<_>>();
        if uris.is_empty() {
            return;
        }
        self.task = Some(tokio::spawn(async move {
            tokio::time::timeout(Duration::from_secs(60), spotify.resolve_track_uris(&uris))
                .await
                .context("Spotify favorite refresh timed out")?
        }));
    }

    fn abort(&mut self) {
        abort_task(&mut self.task);
    }
}

/// The in-flight track-radio request. Starting another cancels the previous.
#[derive(Default)]
struct Radio {
    task: Option<RadioTask>,
    request_id: Option<u64>,
}

/// Prefetches a radio continuation while the queue's last track plays, so
/// autoplay can extend the queue before it runs out.
#[derive(Default)]
struct Autoplay {
    /// Resolves to None when the preference is off, so an opt-out fetch is
    /// never mistaken for a dry radio.
    task: Option<tokio::task::JoinHandle<Result<Option<Vec<Track>>>>>,
    /// The source id the in-flight (or last) fetch was seeded with.
    seed_id: Option<String>,
    /// A seed whose fetch came back dry or failed; skipped until the queue
    /// moves to a different last track, so pause/play cannot spam radio.
    fruitless_seed: Option<String>,
}

/// Whether Spotify's Web API is refusing requests for now.
fn rate_limited(error: &anyhow::Error) -> bool {
    matches!(
        crate::spotify::classify_error(error),
        crate::spotify::ErrorKind::RateLimited { .. }
    )
}

/// Most radio songs looked up one by one when the playback session cannot
/// answer: enough to start the queue without a burst of requests. The rest
/// of a radio is fetched again when the queue runs low.
const RADIO_FALLBACK_LOOKUPS: usize = 5;

/// Details for a radio's songs in one metadata request over the playback
/// session, as Spotify's own apps ask. The Web API has no batch lookup, so
/// resolving 30 songs there is 30 requests, and a few voice plays or
/// autoplay refills in a row could exhaust its rate limit.
async fn resolve_radio_tracks(
    player: &Playback,
    spotify: &Spotify,
    uris: &[String],
) -> Result<Vec<Track>> {
    if let Some(session) = player.session() {
        match crate::made_for_you::session_tracks(session, uris).await {
            Ok(tracks) if !tracks.is_empty() || uris.is_empty() => return Ok(tracks),
            Ok(_) => log::info!("radio: the playback session knew none of the songs"),
            Err(error) => log::info!("radio: session track details failed: {error:#}"),
        }
    }
    let few = &uris[..uris.len().min(RADIO_FALLBACK_LOOKUPS)];
    spotify.resolve_playable_track_uris(few).await
}

impl Radio {
    async fn start(
        &mut self,
        request_id: u64,
        seed: Track,
        player: Option<Playback>,
        spotify: Spotify,
        events: &EventSender,
    ) {
        self.cancel(events).await;
        self.request_id = Some(request_id);
        self.task = Some(tokio::spawn(async move {
            let result = tokio::time::timeout(Duration::from_secs(20), async {
                let player = player.context("Spotify playback is not connected")?;
                let seed_uri = seed
                    .spotify_uri
                    .as_deref()
                    .context("radio seed has no Spotify track URI")?;
                let uris = player.radio_track_uris(seed_uri).await?;
                let recommendations = resolve_radio_tracks(&player, &spotify, &uris).await?;
                build_radio_context(seed, recommendations)
            })
            .await
            .unwrap_or_else(|_| Err(anyhow!("Spotify track radio timed out")));
            (request_id, result)
        }));
    }

    async fn cancel(&mut self, events: &EventSender) {
        abort_task(&mut self.task);
        if let Some(request_id) = self.request_id.take() {
            let _ = events
                .send(BackendEvent::RadioCancelled { request_id })
                .await;
        }
    }
}
async fn wait_for_shutdown(shutdown: &mut tokio::sync::watch::Receiver<bool>) {
    if *shutdown.borrow() {
        return;
    }
    let _ = shutdown.wait_for(|shutdown| *shutdown).await;
}

/// The last few pages opened, kept for a while so going Back to one costs no
/// request. Pages change slowly; a listener's own edits (likes, playlist
/// changes) are drawn over them from the library.
struct RecentPages<T>(std::sync::Mutex<Vec<(String, std::time::Instant, T)>>);

impl<T> Default for RecentPages<T> {
    fn default() -> Self {
        Self(std::sync::Mutex::default())
    }
}

impl<T: Clone> RecentPages<T> {
    const KEEP: usize = 24;
    const FRESH: Duration = Duration::from_secs(10 * 60);

    fn get(&self, key: &str) -> Option<T> {
        let pages = self.0.lock().unwrap_or_else(|lock| lock.into_inner());
        pages
            .iter()
            .find(|(saved, at, _)| saved == key && at.elapsed() < Self::FRESH)
            .map(|(_, _, page)| page.clone())
    }

    fn put(&self, key: &str, page: &T) {
        let mut pages = self.0.lock().unwrap_or_else(|lock| lock.into_inner());
        pages.retain(|(saved, ..)| saved != key);
        pages.push((key.to_owned(), std::time::Instant::now(), page.clone()));
        if pages.len() > Self::KEEP {
            pages.remove(0);
        }
    }

    fn clear(&self) {
        self.0
            .lock()
            .unwrap_or_else(|lock| lock.into_inner())
            .clear();
    }
}

type SearchFlights = Arc<
    std::sync::Mutex<
        std::collections::HashMap<String, Vec<Reply<crate::model::CatalogSearchResults>>>,
    >,
>;

/// The in-flight catalog work. Each kind keeps only its newest request:
/// starting another aborts the previous.
#[derive(Default)]
struct CatalogFetches {
    library_write: Option<tokio::task::JoinHandle<()>>,
    library: Option<tokio::task::JoinHandle<()>>,
    reload: Option<tokio::task::JoinHandle<()>>,
    /// Searches run side by side, one per distinct query: a newer query does
    /// not abort an older one, and asking again for a query already on its
    /// way shares that answer instead of starting over.
    search_tasks: Vec<tokio::task::JoinHandle<()>>,
    search_flights: SearchFlights,
    artist_pages: Arc<RecentPages<ArtistDetails>>,
    album_pages: Arc<RecentPages<AlbumDetails>>,
    home: Option<tokio::task::JoinHandle<()>>,
    profile: Option<tokio::task::JoinHandle<()>>,
    profile_saved: Option<tokio::task::JoinHandle<()>>,
    new_releases: Option<tokio::task::JoinHandle<()>>,
    upcoming: Option<tokio::task::JoinHandle<()>>,
    saved_albums: Option<tokio::task::JoinHandle<()>>,
    followed_artists: Option<tokio::task::JoinHandle<()>>,
    discover: Option<tokio::task::JoinHandle<()>>,
    made_for_you: Option<tokio::task::JoinHandle<()>>,
    made_for_you_saved: Option<tokio::task::JoinHandle<()>>,
    playlist: Option<tokio::task::JoinHandle<()>>,
    artist: Option<tokio::task::JoinHandle<()>>,
    artist_listeners: Option<tokio::task::JoinHandle<()>>,
    artist_releases: Option<tokio::task::JoinHandle<()>>,
    album_plays: Option<tokio::task::JoinHandle<()>>,
    artist_albums: Option<tokio::task::JoinHandle<()>>,
    album: Option<tokio::task::JoinHandle<()>>,
    /// Seeded by the first full reload; lets later reloads answer Unchanged
    /// from the head probes alone.
    library_fingerprint: SharedFingerprint,
}

impl CatalogFetches {
    /// Sets what the next probe compares against: the persisted fingerprint
    /// when the cache is being served, `None` when a load must deliver contents.
    fn seed_fingerprint(&mut self, fingerprint: Option<LibraryFingerprint>) {
        set_fingerprint(&self.library_fingerprint, fingerprint);
    }

    fn load_library(
        &mut self,
        spotify: Spotify,
        store: BlockingStore,
        generation: u64,
        current_generation: Arc<AtomicU64>,
        events: EventSender,
    ) {
        abort_task(&mut self.library);
        self.library = Some(spawn_library_load(
            spotify,
            store,
            generation,
            current_generation,
            events,
            self.library_fingerprint.clone(),
        ));
    }

    fn home(
        &mut self,
        spotify: Spotify,
        store: BlockingStore,
        range: crate::model::HomeRange,
        respond: Reply<crate::model::HomeData>,
    ) {
        use crate::model::HomeRange;
        let key = format!(
            "home-{}",
            match range {
                HomeRange::Weeks => "weeks",
                HomeRange::Months => "months",
                HomeRange::AllTime => "all-time",
            }
        );
        Self::start(&mut self.home, respond, "Spotify top items", async move {
            saved_or_fetch(&store, key, HOME_CACHE_SECONDS, spotify.home(range)).await
        });
    }

    fn profile(
        &mut self,
        spotify: Spotify,
        store: BlockingStore,
        respond: Reply<crate::model::ProfileData>,
    ) {
        Self::start(&mut self.profile, respond, "Spotify profile", async move {
            // Top artists move slowly, so they keep for hours. The last plays
            // move fast, so they keep only briefly. The two never wait on each
            // other: the page is ready when the slower one is.
            let top = saved_or_fetch(
                &store,
                PROFILE_TOP_KEY.to_owned(),
                HOME_CACHE_SECONDS,
                spotify.profile_top(),
            );
            let recent = async {
                // A sign-in from before the permission has nothing to read,
                // and that must not be saved as an answer.
                if !spotify.can_read_recent_plays().await {
                    return None;
                }
                match saved_or_fetch(
                    &store,
                    PROFILE_RECENT_KEY.to_owned(),
                    PROFILE_RECENT_CACHE_SECONDS,
                    spotify.recent_play_hours(),
                )
                .await
                {
                    Ok(hours) => Some(hours),
                    Err(error) => {
                        log::warn!("could not read recent plays: {error:#}");
                        Some(Vec::new())
                    }
                }
            };
            let (top, recent_hours) = futures::join!(top, recent);
            Ok(crate::model::ProfileData {
                top: top?,
                recent_hours,
            })
        });
    }

    /// The last saved Profile answer, however old. Reads the disk only.
    fn profile_saved(
        &mut self,
        store: BlockingStore,
        respond: Reply<Option<crate::model::ProfileData>>,
    ) {
        Self::start(
            &mut self.profile_saved,
            respond,
            "saved Spotify profile",
            async move {
                let top = saved_json::<crate::model::ProfileTop>(&store, PROFILE_TOP_KEY).await;
                let recent = saved_json::<Vec<u8>>(&store, PROFILE_RECENT_KEY).await;
                // Without the last plays there is no way to tell "none yet"
                // from "permission missing", so wait for the real answer.
                Ok(top
                    .zip(recent)
                    .map(|(top, hours)| crate::model::ProfileData {
                        top,
                        recent_hours: Some(hours),
                    }))
            },
        );
    }

    fn new_releases(
        &mut self,
        spotify: Spotify,
        session: Option<librespot::core::session::Session>,
        store: BlockingStore,
        respond: Reply<Vec<Album>>,
    ) {
        Self::start(
            &mut self.new_releases,
            respond,
            "Spotify new releases",
            async move {
                // A fresh read still takes a few requests, so launches, Home visits and
                // the release watch all share the saved answer for a while.
                let saved = store.new_releases_cache().await.ok().flatten();
                let now = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map_or(0, |elapsed| elapsed.as_secs());
                if let Some((fetched_at, albums)) = &saved
                    && now.saturating_sub(*fetched_at) < NEW_RELEASES_CACHE_SECONDS
                {
                    return Ok(albums.clone());
                }
                match fresh_new_releases(&spotify, session, &store).await {
                    Ok(albums) => {
                        if let Err(error) = store.set_new_releases_cache(albums.clone()).await {
                            log::warn!("could not save new releases: {error:#}");
                        }
                        Ok(albums)
                    }
                    Err(error) => releases_after_failure(error, saved),
                }
            },
        );
    }

    fn saved_albums(
        &mut self,
        spotify: Spotify,
        offset: u32,
        respond: Reply<crate::model::SavedAlbumPage>,
    ) {
        Self::start(
            &mut self.saved_albums,
            respond,
            "Spotify saved albums",
            async move { spotify.saved_albums(offset).await },
        );
    }

    fn followed_artists(
        &mut self,
        spotify: Spotify,
        after: Option<String>,
        respond: Reply<crate::model::FollowedArtistPage>,
    ) {
        Self::start(
            &mut self.followed_artists,
            respond,
            "Spotify followed artists",
            async move { spotify.followed_artist_page(after).await },
        );
    }

    fn upcoming(
        &mut self,
        spotify: Spotify,
        store: BlockingStore,
        respond: Reply<Vec<crate::model::UpcomingRelease>>,
    ) {
        // MusicBrainz allows one request a second, so a sweep outlasts the
        // catalog timeout; it keeps partial results and bounds itself instead.
        abort_task(&mut self.upcoming);
        let mut respond = respond;
        self.upcoming = Some(tokio::spawn(async move {
            tokio::select! {
                biased;
                _ = respond.closed() => {}
                result = run_with_timeout(90, "announced releases", async move {
                    saved_or_fetch(
                        &store,
                        "upcoming".to_owned(),
                        UPCOMING_CACHE_SECONDS,
                        spotify.upcoming_from_top_artists(),
                    )
                    .await
                }) => {
                    let _ = respond.send(result);
                }
            }
        }));
    }

    fn discover(
        &mut self,
        spotify: Spotify,
        store: BlockingStore,
        respond: Reply<Vec<crate::model::ArtistSuggestion>>,
    ) {
        // Several polite requests to MusicBrainz and a Spotify search each, so
        // like the announced-releases sweep it outlasts the catalog timeout.
        abort_task(&mut self.discover);
        let mut respond = respond;
        self.discover = Some(tokio::spawn(async move {
            tokio::select! {
                biased;
                _ = respond.closed() => {}
                result = run_with_timeout(90, "artists to discover", async move {
                    let mut found = saved_or_fetch(
                        &store,
                        "discover".to_owned(),
                        DISCOVER_CACHE_SECONDS,
                        spotify.discover_from_top_artists(),
                    )
                    .await?;
                    let dismissed = dismissed_suggestions(&store).await;
                    found.retain(|suggestion| !dismissed.contains(&suggestion.artist.source_id));
                    Ok(found)
                }) => {
                    let _ = respond.send(result);
                }
            }
        }));
    }

    fn search(
        &mut self,
        spotify: Spotify,
        session: Option<librespot::core::session::Session>,
        query: String,
        live: bool,
        respond: Reply<crate::model::CatalogSearchResults>,
    ) {
        let key = query.trim().to_lowercase();
        {
            let mut flights = self
                .search_flights
                .lock()
                .unwrap_or_else(|lock| lock.into_inner());
            // The same query is already on its way: share its answer.
            if let Some(waiting) = flights.get_mut(&key) {
                waiting.push(respond);
                return;
            }
            flights.insert(key.clone(), vec![respond]);
        }
        let flights = self.search_flights.clone();
        self.search_tasks.retain(|task| !task.is_finished());
        self.search_tasks.push(tokio::spawn(async move {
            let result = run_with_timeout(CATALOG_TIMEOUT_SECONDS, "Spotify search", async {
                if let Some(results) = spotify.cached_search(&query) {
                    return Ok(results);
                }
                // Spotify's own clients search through the playback session,
                // and that answer is ranked for this listener (the artists
                // they play come first, and it names a top result). It is also
                // one request that needs no Web API slot. The Web API only
                // answers when the session cannot.
                if let Some(session) = session {
                    match crate::private_search::search(&session, &query, live).await {
                        Ok(results) => {
                            spotify.remember_search(&query, &results);
                            return Ok(results);
                        }
                        Err(error) => {
                            log::warn!("search: the playback session could not answer: {error:#}")
                        }
                    }
                }
                spotify.search_catalog(&query).await
            })
            .await;
            let waiting = flights
                .lock()
                .unwrap_or_else(|lock| lock.into_inner())
                .remove(&key)
                .unwrap_or_default();
            deliver_search(waiting, result);
        }));
    }

    fn playlist(
        &mut self,
        spotify: Spotify,
        session: Option<librespot::core::session::Session>,
        playlist: Playlist,
        offset: u32,
        respond: Reply<crate::model::PlaylistTrackPage>,
    ) {
        Self::start(
            &mut self.playlist,
            respond,
            "Spotify playlist request",
            async move { playlist_page(&spotify, session, &playlist, offset).await },
        );
    }

    fn made_for_you(
        &mut self,
        spotify: Spotify,
        store: BlockingStore,
        session: Option<librespot::core::session::Session>,
        force: bool,
        respond: Reply<crate::model::HomeMixes>,
    ) {
        Self::start(
            &mut self.made_for_you,
            respond,
            "Made for you request",
            async move {
                let session = session.ok_or(crate::made_for_you::PlaybackNotConnected)?;
                let token = spotify.access_token().await?;
                let mixes = crate::made_for_you::load(&session, token, force).await?;
                // Kept so the next launch can show these at once.
                if let Ok(json) = serde_json::to_string(&mixes)
                    && let Err(error) = store.set_cached_json(HOME_MIXES_KEY.to_owned(), json).await
                {
                    log::warn!("could not save Made for you: {error:#}");
                }
                Ok(mixes)
            },
        );
    }

    fn made_for_you_saved(
        &mut self,
        store: BlockingStore,
        respond: Reply<Option<crate::model::HomeMixes>>,
    ) {
        Self::start(
            &mut self.made_for_you_saved,
            respond,
            "saved Made for you",
            async move { Ok(saved_json::<crate::model::HomeMixes>(&store, HOME_MIXES_KEY).await) },
        );
    }

    fn artist(
        &mut self,
        spotify: Spotify,
        session: Option<librespot::core::session::Session>,
        source_id: String,
        respond: Reply<ArtistDetails>,
    ) {
        let pages = self.artist_pages.clone();
        Self::start(
            &mut self.artist,
            respond,
            "Spotify artist request",
            async move {
                if let Some(details) = pages.get(&source_id) {
                    return Ok(details);
                }
                let result = Self::artist_details(spotify, session, &source_id).await;
                if let Ok(details) = &result {
                    pages.put(&source_id, details);
                }
                result
            },
        );
    }

    async fn artist_details(
        spotify: Spotify,
        session: Option<librespot::core::session::Session>,
        source_id: &str,
    ) -> Result<ArtistDetails> {
        // The playback session answers the whole page in two batched requests
        // (the profile and ranking, then the songs and releases together) and
        // knows the ranking Spotify's own apps show. The Web API takes over
        // when it is not connected, does not answer in time, or the
        // discography is too long for one read to hold.
        let mut partial = None;
        if let Some(session) = &session {
            match tokio::time::timeout(
                Duration::from_secs(6),
                crate::made_for_you::session_artist(session, source_id),
            )
            .await
            {
                Ok(Ok((artist, tracks, page, true))) => return Ok((artist, tracks, page)),
                Ok(Ok(answer)) => partial = Some(answer),
                Ok(Err(error)) => {
                    log::info!("artist: the playback session did not answer: {error:#}");
                }
                Err(_) => log::info!("artist: the playback session was too slow"),
            }
        }
        let ranked = partial
            .as_ref()
            .map(|(_, tracks, ..)| tracks.clone())
            .filter(|tracks| !tracks.is_empty());
        match spotify.artist(source_id, ranked).await {
            Err(error) if rate_limited(&error) => match partial {
                // The Web API is limited, but playback is not.
                Some((artist, tracks, page, _)) => {
                    log::info!("artist: answered through the playback session");
                    Ok((artist, tracks, page))
                }
                None => Err(error),
            },
            result => result,
        }
    }

    fn artist_listeners(
        &mut self,
        session: Option<librespot::core::session::Session>,
        source_id: String,
        respond: Reply<crate::model::ArtistOverview>,
    ) {
        Self::start(
            &mut self.artist_listeners,
            respond,
            "artist listeners request",
            async move {
                let session = session.ok_or(crate::made_for_you::PlaybackNotConnected)?;
                // New's artist page holds its picture back for this answer.
                run_with_timeout(
                    ARTIST_OVERVIEW_TIMEOUT_SECONDS,
                    "artist overview",
                    crate::artist_listeners::overview(&session, &source_id),
                )
                .await
            },
        );
    }

    fn artist_releases(
        &mut self,
        session: Option<librespot::core::session::Session>,
        source_id: String,
        offset: u32,
        respond: Reply<crate::model::ReleasePage>,
    ) {
        // A newer page replaces one still on its way: the page asks for one at
        // a time, and leaving the artist drops the reply.
        Self::start(
            &mut self.artist_releases,
            respond,
            "artist releases request",
            async move {
                let session = session.ok_or(crate::made_for_you::PlaybackNotConnected)?;
                crate::discography::all(&session, &source_id, offset).await
            },
        );
    }

    fn album_plays(
        &mut self,
        session: Option<librespot::core::session::Session>,
        source_id: String,
        respond: Reply<crate::model::TrackPlays>,
    ) {
        Self::start(
            &mut self.album_plays,
            respond,
            "album plays request",
            async move {
                let session = session.ok_or(crate::made_for_you::PlaybackNotConnected)?;
                crate::artist_listeners::album_plays(&session, &source_id).await
            },
        );
    }

    fn artist_albums(
        &mut self,
        spotify: Spotify,
        source_id: String,
        offset: u32,
        respond: Reply<crate::model::ArtistAlbumPage>,
    ) {
        Self::start(
            &mut self.artist_albums,
            respond,
            "Spotify discography request",
            async move { spotify.artist_albums_page(&source_id, offset).await },
        );
    }

    fn album(
        &mut self,
        spotify: Spotify,
        session: Option<librespot::core::session::Session>,
        source_id: String,
        respond: Reply<AlbumDetails>,
    ) {
        let pages = self.album_pages.clone();
        Self::start(
            &mut self.album,
            respond,
            "Spotify album request",
            async move {
                if let Some(details) = pages.get(&source_id) {
                    return Ok(details);
                }
                let result = spotify.album(&source_id).await;
                let result = match (result, session) {
                    (Err(error), Some(session)) if rate_limited(&error) => {
                        // The Web API is limited, but playback is not.
                        match crate::made_for_you::session_album(&session, &source_id).await {
                            Ok(details) => {
                                log::info!("album: answered through the playback session");
                                Ok(details)
                            }
                            Err(private) => {
                                log::warn!(
                                    "album: the playback session could not answer: {private:#}"
                                );
                                Err(error)
                            }
                        }
                    }
                    (result, _) => result,
                };
                if let Ok(details) = &result {
                    pages.put(&source_id, details);
                }
                result
            },
        );
    }

    fn start<T: Send + 'static>(
        slot: &mut Option<tokio::task::JoinHandle<()>>,
        mut respond: Reply<T>,
        operation: &'static str,
        request: impl Future<Output = Result<T>> + Send + 'static,
    ) {
        abort_task(slot);
        *slot = Some(tokio::spawn(async move {
            // These are read-only catalog fetches. A page dropping its reply
            // receiver cancels the HTTP future, including a rate-limit wait.
            // Writes use separate workers and must finish even without a view.
            tokio::select! {
                biased;
                _ = respond.closed() => {}
                result = run_with_timeout(CATALOG_TIMEOUT_SECONDS, operation, request) => {
                    let _ = respond.send(result);
                }
            }
        }));
    }

    fn abort_all(&mut self) {
        abort_task(&mut self.library_write);
        abort_task(&mut self.library);
        abort_task(&mut self.reload);
        self.artist_pages.clear();
        self.album_pages.clear();
        for task in self.search_tasks.drain(..) {
            task.abort();
        }
        self.search_flights
            .lock()
            .unwrap_or_else(|lock| lock.into_inner())
            .clear();
        abort_task(&mut self.home);
        abort_task(&mut self.profile);
        abort_task(&mut self.profile_saved);
        abort_task(&mut self.new_releases);
        abort_task(&mut self.upcoming);
        abort_task(&mut self.saved_albums);
        abort_task(&mut self.followed_artists);
        abort_task(&mut self.made_for_you);
        abort_task(&mut self.made_for_you_saved);
        abort_task(&mut self.discover);
        abort_task(&mut self.playlist);
        abort_task(&mut self.artist);
        abort_task(&mut self.artist_listeners);
        abort_task(&mut self.artist_releases);
        abort_task(&mut self.album_plays);
        abort_task(&mut self.artist_albums);
        abort_task(&mut self.album);
        // The next account's library must not compare equal to this one's.
        self.seed_fingerprint(None);
    }
}

/// A playlist page from the Web API, or, when Spotify refuses it, as the
/// playback session lists it: Spotify's own algorithmic playlists answer only
/// the second way.
async fn playlist_page(
    spotify: &Spotify,
    session: Option<librespot::core::session::Session>,
    playlist: &Playlist,
    offset: u32,
) -> Result<crate::model::PlaylistTrackPage> {
    let source_id = playlist.source_id.as_str();
    // Spotify's own playlists (Discover Weekly, mixes, radio) are refused to
    // apps like this one by the Web API, so asking it first only costs a
    // round trip that fails. The session lists their songs directly.
    if let Some(session) = &session
        && (is_spotify_curated(playlist) || web_api_refused(source_id))
    {
        match crate::made_for_you::session_playlist_page(session, spotify, source_id, offset).await
        {
            Ok(page) if !page.tracks.is_empty() => return Ok(page),
            Ok(_) => {}
            Err(error) => log::info!("playlist: the session read failed: {error:#}"),
        }
    }
    let error = match spotify.playlist_tracks_page(source_id, offset).await {
        Ok(page) => return Ok(page),
        Err(error) => error,
    };
    if is_refusal(&error) {
        note_web_api_refused(source_id);
    }
    let Some(session) = session else {
        return Err(error);
    };
    match crate::made_for_you::session_playlist_page(&session, spotify, source_id, offset).await {
        Ok(page) if !page.tracks.is_empty() => Ok(page),
        Ok(_) => Err(error),
        Err(fallback) => {
            log::info!("playlist: the session read failed too: {fallback:#}");
            Err(error)
        }
    }
}

/// Playlists Spotify makes itself carry its name as the owner, and the
/// algorithmic ones share an id prefix.
fn is_spotify_curated(playlist: &Playlist) -> bool {
    playlist.owner.as_ref() == "Spotify" || playlist.source_id.starts_with("37i9dQZ")
}

/// Playlists the Web API has already refused this run, so their later pages
/// go straight to the session.
fn refused_playlists() -> &'static std::sync::Mutex<std::collections::HashSet<String>> {
    static REFUSED: std::sync::OnceLock<std::sync::Mutex<std::collections::HashSet<String>>> =
        std::sync::OnceLock::new();
    REFUSED.get_or_init(Default::default)
}

fn web_api_refused(source_id: &str) -> bool {
    refused_playlists()
        .lock()
        .unwrap_or_else(|lock| lock.into_inner())
        .contains(source_id)
}

fn note_web_api_refused(source_id: &str) {
    refused_playlists()
        .lock()
        .unwrap_or_else(|lock| lock.into_inner())
        .insert(source_id.to_owned());
}

/// A 403 or 404, not a rate limit or a dropped connection.
fn is_refusal(error: &anyhow::Error) -> bool {
    let text = format!("{error:#}");
    text.contains("403") || text.contains("404") || text.to_lowercase().contains("forbidden")
}

/// The live Spotify playback session and the tasks that keep it alive.
#[derive(Default)]
struct PlaybackConnection {
    player: Option<Playback>,
    observer: Option<tokio::task::JoinHandle<()>>,
    reconnect: Option<tokio::task::JoinHandle<Result<Playback>>>,
    connect: Option<tokio::task::JoinHandle<Result<Playback>>>,
    reconnect_pending: bool,
    /// The connect in flight is replacing a dropped session rather than starting
    /// a fresh one, so playback must not be restored on top of it.
    connect_restoring: bool,
    /// The connect in flight is a Soloist setup the listener is watching.
    setup: bool,
    /// A play requested while the session was still connecting, started as
    /// soon as it is up so the first click after launch is not lost.
    pending_play: Option<(Vec<Track>, usize)>,
}

impl PlaybackConnection {
    fn disconnect(&mut self) {
        if let Some(player) = self.player.take() {
            player.stop();
        }
        abort_task(&mut self.observer);
    }

    fn is_connecting(&self) -> bool {
        self.player.is_none() && (self.connect.is_some() || self.reconnect.is_some())
    }

    /// Holds a play until the in-flight connection finishes, replacing any
    /// play held before it.
    fn hold_play(&mut self, tracks: Vec<Track>, index: usize) {
        log::info!("playback: holding play until the session connects");
        self.pending_play = Some((tracks, index));
    }

    /// Reports a held play as failed once the connection it waited on did.
    async fn fail_pending_play(&mut self, error: &dyn std::fmt::Display, events: &EventSender) {
        let Some((tracks, index)) = self.pending_play.take() else {
            return;
        };
        let spotify_uri = tracks
            .get(index)
            .and_then(|track| track.spotify_uri.clone())
            .unwrap_or_default();
        let _ = events
            .send(BackendEvent::TrackFailed {
                spotify_uri,
                error: format!("Spotify playback is not connected: {error}"),
            })
            .await;
        let _ = events.send(BackendEvent::PlaybackSettled).await;
    }

    fn adopt(&mut self, player: Playback, events: &EventSender) {
        // A player being replaced stops with its own observer.
        self.disconnect();
        self.observer = Some(observe_playback(&player, events));
        self.player = Some(player);
    }

    fn abort_attempts(&mut self) {
        abort_task(&mut self.reconnect);
        abort_task(&mut self.connect);
    }

    /// Replaces the current session with a fresh connection attempt.
    fn begin_connect(&mut self, request: PlaybackConnectionRequest) {
        self.connect_restoring = self.reconnect_pending;
        self.abort_attempts();
        self.reconnect_pending = false;
        self.disconnect();
        self.connect = Some(tokio::spawn(Playback::connect(
            request.load_saved_token,
            request.authorization,
        )));
    }

    /// Starts Spotify's own player alongside whatever plays now, reporting each
    /// step as it goes.
    fn begin_soloist_setup(&mut self, key: String, events: &EventSender) {
        self.abort_attempts();
        self.reconnect_pending = false;
        self.setup = true;
        let events = events.clone();
        self.connect = Some(tokio::spawn(async move {
            let (steps, mut reports) = tokio::sync::mpsc::unbounded_channel();
            let forward = tokio::spawn({
                let events = events.clone();
                async move {
                    while let Some(step) = reports.recv().await {
                        let _ = events.send(BackendEvent::SoloistSetup(step)).await;
                    }
                }
            });
            let player = Playback::connect_soloist(Some(key), true, move |step| {
                let _ = steps.send(step);
            })
            .await;
            // Every step is out before the result is.
            let _ = forward.await;
            player
        }));
    }

    /// Starts a reconnect attempt when the session dropped, unless one is
    /// already in flight.
    async fn reconnect_if_dead(&mut self, events: &EventSender) {
        let session_dropped = self.reconnect_pending
            || self
                .player
                .as_ref()
                .is_some_and(|player| !player.is_connected());
        if !session_dropped {
            return;
        }
        self.reconnect_pending = true;
        if self.reconnect.is_none() {
            log::info!("playback: connection lost, reconnecting");
            self.disconnect();
            let _ = events.send(BackendEvent::PlaybackReconnecting).await;
            self.reconnect = Some(tokio::spawn(async {
                tokio::time::timeout(Duration::from_secs(15), Playback::reconnect())
                    .await
                    .context("Spotify playback reconnection timed out")?
            }));
        }
    }

    async fn finish_reconnect(
        &mut self,
        reconnected: Finished<Result<Playback>>,
        events: &EventSender,
    ) {
        self.reconnect = None;
        match reconnected {
            Some(Ok(Ok(player))) => {
                log::info!("playback: reconnected");
                self.adopt(player, events);
                self.reconnect_pending = false;
                let _ = events.send(BackendEvent::PlaybackReconnected).await;
            }
            Some(Ok(Err(error))) => {
                log::warn!("playback: reconnect attempt failed: {error}");
                self.fail_pending_play(&error, events).await;
                let _ = events
                    .send(BackendEvent::PlaybackFailed(format!(
                        "Spotify playback disconnected; reconnecting: {error}"
                    )))
                    .await;
            }
            Some(Err(error)) => send_error(events, error).await,
            None => {}
        }
    }
}

/// Never resolves when the slot is empty, so a `select!` arm can wait on a
/// task that may not exist.
async fn finished<T>(
    task: &mut Option<tokio::task::JoinHandle<T>>,
) -> Option<Result<T, tokio::task::JoinError>> {
    match task.as_mut() {
        Some(task) => Some(task.await),
        None => std::future::pending().await,
    }
}

/// Runs `request`, turning a timeout into an error the caller can show.
async fn run_with_timeout<T>(
    seconds: u64,
    operation: &str,
    request: impl Future<Output = Result<T>>,
) -> Result<T> {
    match tokio::time::timeout(Duration::from_secs(seconds), request).await {
        Ok(result) => result,
        // Keep `Elapsed` in the chain so the error classifies as transient.
        Err(elapsed) => Err(anyhow::Error::new(elapsed).context(format!("{operation} timed out"))),
    }
}

fn abort_task<T>(task: &mut Option<tokio::task::JoinHandle<T>>) {
    if let Some(task) = task.take() {
        task.abort();
    }
}

async fn receive_shutdown_acknowledgment(
    commands: &mut Receiver<BackendCommand>,
) -> Option<StdSender<()>> {
    while let Some(command) = commands.recv().await {
        if let BackendCommand::Shutdown { acknowledged } = command {
            return Some(acknowledged);
        }
    }
    None
}

/// Answers from the saved copy while it is fresh, otherwise asks and saves.
/// When asking fails (rate limited, offline) an older saved copy still beats an
/// error, except a missing permission, which the page must be told about.
/// The artists the listener said were not for them.
async fn dismissed_suggestions(store: &BlockingStore) -> Vec<String> {
    store
        .cached_json(DISMISSED_KEY.to_owned())
        .await
        .ok()
        .flatten()
        .and_then(|(_, json)| serde_json::from_str(&json).ok())
        .unwrap_or_default()
}

async fn dismiss_suggestion(store: &BlockingStore, source_id: String) {
    let mut dismissed = dismissed_suggestions(store).await;
    if dismissed.contains(&source_id) {
        return;
    }
    dismissed.push(source_id);
    if dismissed.len() > DISMISSED_KEPT {
        dismissed.drain(..dismissed.len() - DISMISSED_KEPT);
    }
    if let Ok(json) = serde_json::to_string(&dismissed)
        && let Err(error) = store.set_cached_json(DISMISSED_KEY.to_owned(), json).await
    {
        log::warn!("could not remember a dismissed suggestion: {error:#}");
    }
}

/// Recent releases from the listener's top and followed artists. The artists
/// come from a day-old saved list, and the releases from two batched reads
/// through the playback session: one for every artist, one for every album.
/// What Home gets when a fresh read of new releases failed. Playback still
/// connecting, as at launch, is not a failure: Home asks again in seconds, and
/// the old list would pass for current for the next half hour. Rate limited or
/// offline, an old answer beats an error.
fn releases_after_failure(
    error: anyhow::Error,
    saved: Option<(u64, Vec<Album>)>,
) -> Result<Vec<Album>> {
    if error
        .downcast_ref::<crate::made_for_you::PlaybackNotConnected>()
        .is_some()
    {
        return Err(error);
    }
    match saved {
        Some((_, albums)) => {
            log::warn!("using saved new releases: {error:#}");
            Ok(albums)
        }
        None => Err(error),
    }
}

async fn fresh_new_releases(
    spotify: &Spotify,
    session: Option<librespot::core::session::Session>,
    store: &BlockingStore,
) -> Result<Vec<Album>> {
    // No per-artist Web API sweep stands in for a missing session: it costs a
    // dozen paced requests. The page asks again once playback has connected.
    let session = session.ok_or(crate::made_for_you::PlaybackNotConnected)?;
    let cutoff = crate::spotify::release_cutoff(crate::model::NEW_RELEASE_DAYS);
    // Spotify's own What's New feed: one request, every artist the listener
    // follows, there when Spotify publishes. The sweep below only stands in
    // when the feed fails or has nothing, as for an account that follows no one.
    match crate::release_feed::load(&session, &cutoff, crate::model::NEW_RELEASE_LIMIT).await {
        Ok(albums) if !albums.is_empty() => return Ok(albums),
        Ok(_) => log::debug!("new releases: the What's New feed was empty"),
        Err(error) => log::warn!("new releases: the What's New feed failed: {error:#}"),
    }
    let artists = saved_or_fetch(
        store,
        RELEASE_ARTISTS_KEY.to_owned(),
        RELEASE_ARTISTS_SECONDS,
        spotify.release_artist_ids(),
    )
    .await?;
    crate::made_for_you::session_new_releases(&session, &artists, &cutoff).await
}

/// Found lyrics are kept this long; a song's words do not change.
const LYRICS_CACHE_SECONDS: u64 = 30 * 24 * 60 * 60;

fn unix_now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_secs())
}

/// A song's lyrics: from the saved copy, else Spotify's own through the
/// playback session (one small request), else the open LRCLIB service. Only
/// lyrics that were found are saved, so a song gains them when a service adds
/// them.
async fn lyrics_for(
    query: &crate::lyrics::Query,
    session: Option<librespot::core::session::Session>,
    store: &BlockingStore,
) -> Result<crate::lyrics::Lyrics> {
    let key = query.spotify_id.as_ref().map(|id| format!("lyrics:{id}"));
    if let Some(key) = &key
        && let Some((saved_at, json)) = store.cached_json(key.clone()).await.ok().flatten()
        && unix_now().saturating_sub(saved_at) < LYRICS_CACHE_SECONDS
        && let Ok(found) = serde_json::from_str::<crate::lyrics::Lyrics>(&json)
        && !found.is_empty()
    {
        return Ok(found);
    }
    let mut found = crate::lyrics::Lyrics::default();
    if let (Some(session), Some(id)) = (&session, &query.spotify_id) {
        match tokio::time::timeout(
            Duration::from_secs(5),
            crate::lyrics::fetch_spotify(session, id),
        )
        .await
        {
            Ok(Ok(lyrics)) => found = lyrics,
            Ok(Err(error)) => log::debug!("lyrics: Spotify had none: {error:#}"),
            Err(_) => log::debug!("lyrics: Spotify was too slow"),
        }
    }
    if found.is_empty() {
        found = crate::lyrics::fetch(query).await?;
    }
    if let Some(key) = key
        && !found.is_empty()
        && let Ok(json) = serde_json::to_string(&found)
        && let Err(error) = store.set_cached_json(key, json).await
    {
        log::warn!("could not save lyrics: {error:#}");
    }
    Ok(found)
}

/// Hands one answer to everyone who asked for the same search.
fn deliver_search(
    waiting: Vec<Reply<crate::model::CatalogSearchResults>>,
    result: Result<crate::model::CatalogSearchResults>,
) {
    let mut waiting = waiting.into_iter();
    let Some(last) = waiting.next_back() else {
        return;
    };
    for respond in waiting {
        let _ = respond.send(match &result {
            Ok(results) => Ok(results.clone()),
            Err(error) => Err(anyhow!("{error:#}")),
        });
    }
    let _ = last.send(result);
}

/// A saved answer of any age, or nothing when there is none or it cannot be read.
async fn saved_json<T: serde::de::DeserializeOwned>(store: &BlockingStore, key: &str) -> Option<T> {
    let (_, json) = store.cached_json(key.to_owned()).await.ok().flatten()?;
    serde_json::from_str(&json).ok()
}

/// Song details never change, so what was saved is used as it is, and only the
/// songs not seen before are asked about.
async fn audio_features(
    store: &BlockingStore,
    session: Option<librespot::core::session::Session>,
    track_ids: Vec<String>,
) -> Result<std::collections::HashMap<String, crate::xray::AudioFeatures>> {
    let mut found = std::collections::HashMap::new();
    let mut missing = Vec::new();
    for id in track_ids {
        let saved = store
            .cached_json(format!("features:{id}"))
            .await
            .ok()
            .flatten()
            .and_then(|(_, json)| serde_json::from_str::<crate::xray::AudioFeatures>(&json).ok());
        match saved {
            Some(features) => {
                found.insert(id, features);
            }
            None => missing.push(id),
        }
    }
    if !missing.is_empty() {
        let session = session.ok_or(crate::made_for_you::PlaybackNotConnected)?;
        let fetched = crate::xray::fetch(&session, &missing).await?;
        for (id, features) in &fetched {
            if let Ok(json) = serde_json::to_string(features)
                && let Err(error) = store.set_cached_json(format!("features:{id}"), json).await
            {
                log::debug!("song details: could not save: {error:#}");
            }
        }
        found.extend(fetched);
    }
    Ok(found)
}

async fn saved_or_fetch<T>(
    store: &BlockingStore,
    key: String,
    max_age_seconds: u64,
    fetch: impl std::future::Future<Output = Result<T>>,
) -> Result<T>
where
    T: serde::Serialize + serde::de::DeserializeOwned,
{
    let saved = store.cached_json(key.clone()).await.ok().flatten();
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_secs());
    let saved: Option<(u64, T)> =
        saved.and_then(|(saved_at, json)| Some((saved_at, serde_json::from_str(&json).ok()?)));
    if saved
        .as_ref()
        .is_some_and(|(saved_at, _)| now.saturating_sub(*saved_at) < max_age_seconds)
        && let Some((_, value)) = saved
    {
        return Ok(value);
    }
    match fetch.await {
        Ok(value) => {
            if let Ok(json) = serde_json::to_string(&value)
                && let Err(error) = store.set_cached_json(key, json).await
            {
                log::warn!("could not save an answer: {error:#}");
            }
            Ok(value)
        }
        Err(error)
            if error
                .downcast_ref::<crate::model::HomePermissionMissing>()
                .is_some() =>
        {
            Err(error)
        }
        Err(error) => match saved {
            Some((_, value)) => {
                log::warn!("using a saved answer: {error:#}");
                Ok(value)
            }
            None => Err(error),
        },
    }
}

/// What a probed load found. `Changed` hands the caller the fingerprint to
/// commit, which must only happen once the contents are safely persisted: a
/// committed fingerprint over unpersisted contents would answer Unchanged
/// over stale data forever after.
enum ProbedLibrary {
    Unchanged,
    Changed {
        contents: (Vec<Track>, Vec<Playlist>),
        fingerprint: LibraryFingerprint,
    },
}

/// Probes the first pages first: when they and the totals match the last
/// reload, the answer is two requests instead of a full paginated walk.
async fn probe_and_load_library(
    spotify: &Spotify,
    store: &BlockingStore,
    fingerprint: &SharedFingerprint,
) -> Result<ProbedLibrary> {
    let (liked, playlists) =
        tokio::try_join!(spotify.liked_tracks_head(), spotify.playlists_head())?;
    let current = LibraryFingerprint::new(&liked, &playlists);
    let prior = fingerprint
        .lock()
        .expect("library fingerprint lock")
        .clone();
    if prior.as_ref() == Some(&current) {
        return Ok(ProbedLibrary::Unchanged);
    }
    // Only the collection that changed is walked again; the other one is what
    // was saved, which the prior fingerprint says is still current.
    let saved = match &prior {
        Some(_) => store.cached_library().await.ok(),
        None => None,
    };
    let liked_same = prior.as_ref().is_some_and(|prior| {
        prior.liked_head == current.liked_head && prior.liked_total == current.liked_total
    });
    let playlists_same = prior.as_ref().is_some_and(|prior| {
        prior.playlist_head == current.playlist_head
            && prior.playlist_total == current.playlist_total
    });
    let kept_liked = saved
        .as_ref()
        .filter(|saved| liked_same && saved.liked_tracks.len() >= liked.items.len())
        .map(|saved| saved.liked_tracks.clone());
    let kept_playlists = saved
        .as_ref()
        .filter(|saved| playlists_same && saved.playlists.len() >= playlists.items.len())
        .map(|saved| saved.playlists.clone());
    let (liked_tracks, playlists) = tokio::try_join!(
        async {
            match kept_liked {
                Some(tracks) => Ok(tracks),
                None => spotify.liked_tracks_rest(liked).await,
            }
        },
        async {
            match kept_playlists {
                Some(playlists) => Ok(playlists),
                None => spotify.playlists_rest(playlists).await,
            }
        }
    )?;
    Ok(ProbedLibrary::Changed {
        contents: (liked_tracks, playlists),
        fingerprint: current,
    })
}

fn spawn_library_load(
    spotify: Spotify,
    store: BlockingStore,
    generation: u64,
    current_generation: Arc<AtomicU64>,
    events: EventSender,
    fingerprint: SharedFingerprint,
) -> tokio::task::JoinHandle<()> {
    tokio::spawn(async move {
        let profile_load = async {
            let Ok(Ok(profile)) =
                tokio::time::timeout(Duration::from_secs(30), spotify.profile()).await
            else {
                return;
            };
            if current_generation.load(Ordering::Acquire) == generation {
                let _ = events
                    .send(BackendEvent::ProfileLoaded {
                        generation,
                        profile,
                    })
                    .await;
            }
        };
        let library_load = async {
            let library = tokio::time::timeout(
                // Paced at a few requests a second, a very large library takes
                // minutes; the walk must not be cut short and started again.
                Duration::from_secs(900),
                probe_and_load_library(&spotify, &store, &fingerprint),
            )
            .await;
            if current_generation.load(Ordering::Acquire) != generation {
                return;
            }
            match library {
                // Only reachable with a persisted fingerprint seeded from the
                // cache that is already on screen.
                Ok(Ok(ProbedLibrary::Unchanged)) => {
                    log::info!("library: cache matches Spotify");
                    let _ = events
                        .send(BackendEvent::LibraryUnchanged { generation })
                        .await;
                }
                Ok(Ok(ProbedLibrary::Changed {
                    contents: (liked_tracks, playlists),
                    fingerprint: probed,
                })) => {
                    match persist_library_cache(
                        &store,
                        liked_tracks,
                        playlists,
                        probed.clone(),
                        current_generation.clone(),
                        generation,
                    )
                    .await
                    {
                        Ok(Some((liked_tracks, playlists))) => {
                            log::info!(
                                "library: loaded {} liked tracks and {} playlists from Spotify",
                                liked_tracks.len(),
                                playlists.len()
                            );
                            commit_fingerprint(&fingerprint, probed);
                            let _ = events
                                .send(BackendEvent::LibraryLoaded {
                                    generation,
                                    liked_tracks,
                                    playlists,
                                })
                                .await;
                            let _ = events.send(BackendEvent::CatalogReady { generation }).await;
                        }
                        Ok(None) => {}
                        Err(error) => {
                            let _ = events
                                .send(BackendEvent::CatalogFailed {
                                    generation,
                                    error: error.to_string(),
                                })
                                .await;
                        }
                    }
                }
                Ok(Err(error)) => {
                    let _ = events
                        .send(BackendEvent::CatalogFailed {
                            generation,
                            error: error.to_string(),
                        })
                        .await;
                }
                Err(_) => {
                    let _ = events
                        .send(BackendEvent::CatalogFailed {
                            generation,
                            error: "Spotify library request timed out".to_owned(),
                        })
                        .await;
                }
            }
        };
        tokio::join!(profile_load, library_load);
    })
}

async fn persist_library_cache(
    store: &BlockingStore,
    liked_tracks: Vec<Track>,
    playlists: Vec<Playlist>,
    fingerprint: LibraryFingerprint,
    current_generation: Arc<AtomicU64>,
    generation: u64,
) -> Result<Option<(Vec<Track>, Vec<Playlist>)>> {
    store
        .replace_library_cache_if_current(
            liked_tracks,
            playlists,
            fingerprint,
            current_generation,
            generation,
        )
        .await
}

async fn authorize_account(
    mut spotify: Spotify,
    needs_playback: bool,
    playback_credentials_invalidated: bool,
) -> Result<AuthorizationSuccess> {
    let playback_authorization = if needs_playback && playback_credentials_invalidated {
        Some(Playback::prepare_authorization().await?)
    } else {
        None
    };
    let playback_authorization_url = playback_authorization
        .as_ref()
        .map(|authorization| authorization.url().to_owned());
    spotify
        .authorize(playback_authorization_url.as_deref())
        .await?;
    let playback = if needs_playback {
        Some(PlaybackConnectionRequest {
            load_saved_token: !playback_credentials_invalidated,
            authorization: playback_authorization,
        })
    } else {
        None
    };
    Ok(AuthorizationSuccess { playback })
}

async fn logout_account(store: BlockingStore, spotify: Spotify) -> Result<()> {
    let mut errors = Vec::new();
    for result in [
        store.set_oauth_credentials_invalidated(true).await,
        store.set_playback_credentials_invalidated(true).await,
        spotify.logout().await,
        delete_playback_refresh_token().await,
        store.clear_library_cache().await,
        store.clear_playback_state().await,
    ] {
        if let Err(error) = result {
            errors.push(error.to_string());
        }
    }
    if errors.is_empty() {
        Ok(())
    } else {
        Err(anyhow!("logout cleanup failed: {}", errors.join("; ")))
    }
}

/// Shown when Spotify wouldn't hand over a song's decryption key.
const SONG_REFUSED: &str = "Spotify wouldn’t unlock this song";

fn observe_playback(player: &Playback, events: &EventSender) -> tokio::task::JoinHandle<()> {
    match player {
        Playback::BuiltIn(player) => tokio::spawn(observe_built_in(player, events)),
        Playback::Soloist { player, local, .. } => {
            // Spotify's player and the one for local files both report here.
            let soloist = observe_soloist(player, events);
            let local = observe_built_in(local, events);
            tokio::spawn(async move {
                tokio::join!(soloist, local);
            })
        }
    }
}

/// Passes on what Spotify's own player reports. It tells each song's story
/// itself, so there is no key to read and nothing to decode here.
fn observe_soloist(
    player: &crate::soloist::Player,
    events: &EventSender,
) -> impl std::future::Future<Output = ()> + Send + 'static {
    use crate::soloist::Signal;
    let mut signals = player.signals();
    let event_sender = events.clone();
    async move {
        loop {
            let signal = match signals.recv().await {
                Ok(signal) => signal,
                Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => continue,
                Err(tokio::sync::broadcast::error::RecvError::Closed) => break,
            };
            let event = match signal {
                Signal::Loading { uri } => BackendEvent::Loading { spotify_uri: uri },
                Signal::Playing { uri, position_ms } => {
                    let _ = event_sender
                        .send_ordered(BackendEvent::PositionChanged {
                            spotify_uri: uri.clone(),
                            position_ms,
                        })
                        .await;
                    BackendEvent::Playing { spotify_uri: uri }
                }
                Signal::Paused { uri, position_ms } => {
                    let _ = event_sender
                        .send_ordered(BackendEvent::PositionChanged {
                            spotify_uri: uri.clone(),
                            position_ms,
                        })
                        .await;
                    BackendEvent::Paused { spotify_uri: uri }
                }
                Signal::Position { uri, position_ms } => BackendEvent::PositionChanged {
                    spotify_uri: uri,
                    position_ms,
                },
                Signal::EndOfTrack { uri } => BackendEvent::EndOfTrack { spotify_uri: uri },
                Signal::Unavailable { uri, reason } => BackendEvent::TrackFailed {
                    spotify_uri: uri,
                    error: reason.to_owned(),
                },
            };
            let _ = event_sender.send(event).await;
        }
    }
}

fn observe_built_in(
    player: &crate::playback::BuiltIn,
    events: &EventSender,
) -> impl std::future::Future<Output = ()> + Send + 'static {
    let mut player_events = player.events();
    let mut key_outcomes = Some(player.key_outcomes());
    let event_sender = events.clone();
    async move {
        let mut keys = crate::playback::KeyRefusals::default();
        // The song being opened, and those already reported as failed, so the
        // player's own late "unavailable" for them is not reported twice.
        let mut loading: Option<SpotifyUri> = None;
        let mut reported: Vec<SpotifyId> = Vec::new();
        loop {
            let event = tokio::select! {
                event = player_events.recv() => match event {
                    Some(event) => event,
                    None => break,
                },
                outcome = async {
                    match key_outcomes.as_mut() {
                        Some(outcomes) => outcomes.recv().await,
                        None => std::future::pending().await,
                    }
                } => {
                    let outcome = match outcome {
                        Ok(outcome) => outcome,
                        Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => continue,
                        Err(tokio::sync::broadcast::error::RecvError::Closed) => {
                            key_outcomes = None;
                            continue;
                        }
                    };
                    let verdict = keys.record(outcome);
                    if let Some(code) = outcome.refused {
                        log::warn!("playback: Spotify refused a song key ({code:#06x}): {verdict:?}");
                    }
                    let current = loading
                        .as_ref()
                        .filter(|uri| SpotifyId::try_from(*uri).ok() == Some(outcome.track));
                    let event = match (verdict, current) {
                        (crate::playback::KeyVerdict::Unlocked, _) => None,
                        (crate::playback::KeyVerdict::AccountRefused, _) => {
                            Some(BackendEvent::StreamingRefused)
                        }
                        // Without its key the player would spend seconds
                        // decoding noise before giving up; say so now.
                        (crate::playback::KeyVerdict::SongRefused, Some(uri)) => {
                            Some(BackendEvent::TrackFailed {
                                spotify_uri: uri.to_string(),
                                error: SONG_REFUSED.to_owned(),
                            })
                        }
                        // A song fetched ahead of time; it is reported when it
                        // is reached.
                        (crate::playback::KeyVerdict::SongRefused, None) => None,
                    };
                    if let Some(event) = event {
                        if outcome.refused.is_some() && current.is_some() {
                            remember_reported(&mut reported, outcome.track);
                        }
                        let _ = event_sender.send(event).await;
                    }
                    continue;
                }
            };
            let event = match event {
                PlayerEvent::Loading { track_id, .. } => {
                    let spotify_uri = track_id.to_string();
                    loading = Some(track_id);
                    Some(BackendEvent::Loading { spotify_uri })
                }
                PlayerEvent::Playing {
                    track_id,
                    position_ms,
                    ..
                } => {
                    let _ = event_sender
                        .send_ordered(BackendEvent::PositionChanged {
                            spotify_uri: track_id.to_string(),
                            position_ms,
                        })
                        .await;
                    Some(BackendEvent::Playing {
                        spotify_uri: track_id.to_string(),
                    })
                }
                PlayerEvent::Paused {
                    track_id,
                    position_ms,
                    ..
                } => {
                    let _ = event_sender
                        .send_ordered(BackendEvent::PositionChanged {
                            spotify_uri: track_id.to_string(),
                            position_ms,
                        })
                        .await;
                    Some(BackendEvent::Paused {
                        spotify_uri: track_id.to_string(),
                    })
                }
                PlayerEvent::EndOfTrack { track_id, .. } => Some(BackendEvent::EndOfTrack {
                    spotify_uri: track_id.to_string(),
                }),
                PlayerEvent::Unavailable { track_id, .. } => {
                    let id = SpotifyId::try_from(&track_id).ok();
                    if id.is_some_and(|id| reported.contains(&id)) {
                        None
                    } else {
                        let refused = id.is_some_and(|id| keys.refused(&id));
                        Some(BackendEvent::TrackFailed {
                            spotify_uri: track_id.to_string(),
                            error: if refused {
                                SONG_REFUSED
                            } else {
                                "Spotify cannot play this track"
                            }
                            .to_owned(),
                        })
                    }
                }
                PlayerEvent::PositionChanged {
                    track_id,
                    position_ms,
                    ..
                }
                | PlayerEvent::PositionCorrection {
                    track_id,
                    position_ms,
                    ..
                }
                | PlayerEvent::Seeked {
                    track_id,
                    position_ms,
                    ..
                } => Some(BackendEvent::PositionChanged {
                    spotify_uri: track_id.to_string(),
                    position_ms,
                }),
                _ => None,
            };
            if let Some(event) = event {
                let _ = event_sender.send(event).await;
            }
        }
    }
}

/// Serves the Local Files index, walking the folders first when asked. The
/// walk runs on the blocking pool: it is file I/O, and an unchanged file costs
/// one `stat`. It stops as soon as nobody waits for the answer.
async fn load_local_files(
    store: BlockingStore,
    folders: Vec<std::path::PathBuf>,
    rescan: bool,
    mut respond: Reply<crate::local_files::LocalLibrary>,
) {
    use crate::local_files::{LocalLibrary, scan};
    let saved = match store.call(|store| store.local_index()).await {
        Ok(saved) => saved,
        Err(error) => {
            let _ = respond.send(Err(error));
            return;
        }
    };
    if !rescan {
        let _ = respond.send(Ok(LocalLibrary::from_index(saved)));
        return;
    }
    let cancelled = Arc::new(AtomicBool::new(false));
    let walk = tokio::task::spawn_blocking({
        let cancelled = cancelled.clone();
        let previous = saved.clone();
        move || scan(&folders, previous, &|| cancelled.load(Ordering::Relaxed))
    });
    let entries = tokio::select! {
        entries = walk => entries,
        () = respond.closed() => {
            cancelled.store(true, Ordering::Relaxed);
            return;
        }
    };
    let entries = match entries {
        Ok(Some(entries)) => entries,
        Ok(None) => return,
        Err(error) => {
            let _ = respond.send(Err(anyhow!("local files scan stopped: {error}")));
            return;
        }
    };
    if entries != saved {
        let saved_entries = entries.clone();
        if let Err(error) = store
            .call(move |store| store.replace_local_index(&saved_entries))
            .await
        {
            log::warn!("local files: could not save the index: {error:#}");
        }
    }
    let _ = respond.send(Ok(LocalLibrary::from_index(entries)));
}

/// Keeps the last few songs already reported as failed.
fn remember_reported(reported: &mut Vec<SpotifyId>, track: SpotifyId) {
    if reported.contains(&track) {
        return;
    }
    if reported.len() == 8 {
        reported.remove(0);
    }
    reported.push(track);
}

async fn load_context_track(
    playback: &Option<Playback>,
    tracks: &[Track],
    index: usize,
    events: &EventSender,
) -> Result<()> {
    let track = tracks
        .get(index)
        .context("playback track index is out of bounds")?;
    let uri = crate::playback::playback_uri(track)?;
    let player = playback
        .as_ref()
        .context("Spotify playback is not connected")?;
    send_playback_context(tracks, index, events).await;
    player.load_track(track, uri, true, 0);
    Ok(())
}

async fn restore_context_track(
    playback: &Option<Playback>,
    tracks: &[Track],
    index: Option<usize>,
    position_ms: u32,
    playing: bool,
    events: &EventSender,
) -> Result<()> {
    let index = index.context("playback context is not available")?;
    let track = tracks
        .get(index)
        .context("playback track index is out of bounds")?;
    let uri = crate::playback::playback_uri(track)?;
    let player = playback
        .as_ref()
        .context("Spotify playback is not connected")?;
    send_playback_context(tracks, index, events).await;
    player.load_track(track, uri, playing, position_ms);
    Ok(())
}

async fn restore_saved_playback(
    playback: &Option<Playback>,
    tracks: &[Track],
    index: Option<usize>,
    position_ms: u32,
    events: &EventSender,
) -> Result<()> {
    if index.is_none() {
        return Ok(());
    }
    restore_context_track(playback, tracks, index, position_ms, false, events).await
}

async fn send_playback_context(tracks: &[Track], index: usize, events: &EventSender) {
    if let Some(current) = tracks.get(index) {
        let _ = events
            .send(BackendEvent::PlaybackContext {
                current: current.clone(),
                next: tracks.get(index + 1..).unwrap_or_default().to_vec(),
            })
            .await;
        let _ = events
            .send(BackendEvent::PlaybackPrevious(
                index
                    .checked_sub(1)
                    .and_then(|before| tracks.get(before))
                    .cloned(),
            ))
            .await;
    }
}

async fn send_error(events: &EventSender, error: impl std::fmt::Display) {
    let _ = events.send(BackendEvent::Error(error.to_string())).await;
}

async fn send_fatal_error(events: &EventSender, error: impl std::fmt::Display) {
    let _ = events
        .send(BackendEvent::FatalError(error.to_string()))
        .await;
}

fn favorite_needs_catalog_refresh(track: &Track) -> bool {
    track.provider == crate::model::Provider::Spotify
        && (!track
            .artists
            .iter()
            .any(|artist| artist.source_id.is_some())
            || track
                .album_ref
                .as_ref()
                .and_then(|album| album.source_id.as_ref())
                .is_none())
}

fn build_radio_context(seed: Track, recommendations: Vec<Track>) -> Result<Vec<Track>> {
    let mut seen = HashSet::from([seed.source_id.clone()]);
    let recommendations = recommendations
        .into_iter()
        .filter(|track| {
            track.spotify_uri.as_deref() != seed.spotify_uri.as_deref()
                && track.is_displayable()
                && seen.insert(track.source_id.clone())
        })
        .collect::<Vec<_>>();
    if recommendations.is_empty() {
        return Err(anyhow!("Spotify track radio returned no playable tracks"));
    }
    let mut tracks = Vec::with_capacity(recommendations.len() + 1);
    tracks.push(seed);
    tracks.extend(recommendations);
    Ok(tracks)
}

async fn send_local_state(store: &BlockingStore, events: &EventSender) {
    match store.local_state().await {
        Ok((favorites, pinned_playlists, recently_played)) => {
            let _ = events
                .send(BackendEvent::LocalStateLoaded {
                    favorites,
                    pinned_playlists,
                    recently_played,
                })
                .await;
        }
        Err(error) => send_error(events, error).await,
    }
    match store.pinned_albums().await {
        Ok(albums) => {
            let _ = events
                .send(BackendEvent::PinnedAlbumsLoaded { albums })
                .await;
        }
        Err(error) => send_error(events, error).await,
    }
}

#[cfg(test)]
mod tests {
    use super::{
        BackendCommand, BackendEvent, BlockingStore, PlaybackConnection, build_radio_context,
        favorite_needs_catalog_refresh, send_command,
    };
    use crate::model::{AlbumRef, ArtistRef, Provider, Track};
    use crate::storage::Store;

    fn fingerprint(head: &[&str], total: u32) -> crate::model::LibraryFingerprint {
        crate::model::LibraryFingerprint {
            liked_head: head.iter().map(|id| (*id).to_owned()).collect(),
            liked_total: total,
            playlist_head: Vec::new(),
            playlist_total: 0,
        }
    }

    #[test]
    fn liking_prepends_and_keeps_the_head_page_size() {
        let full: Vec<String> = (0..50).map(|n| n.to_string()).collect();
        let refs: Vec<&str> = full.iter().map(String::as_str).collect();
        let next = fingerprint(&refs, 400).after_like("new", true).unwrap();
        assert_eq!(next.liked_total, 401);
        assert_eq!(next.liked_head.len(), 50);
        assert_eq!(next.liked_head[0], "new");
        assert_eq!(next.liked_head[49], "48");
    }

    #[test]
    fn unliking_outside_the_head_only_lowers_the_total() {
        let next = fingerprint(&["a", "b"], 400)
            .after_like("far", false)
            .unwrap();
        assert_eq!(next, fingerprint(&["a", "b"], 399));
    }

    #[test]
    fn unliking_inside_a_partial_head_needs_a_reload() {
        assert!(
            fingerprint(&["a", "b"], 400)
                .after_like("a", false)
                .is_none()
        );
    }

    #[test]
    fn unliking_inside_a_complete_head_is_exact() {
        let next = fingerprint(&["a", "b", "c"], 3)
            .after_like("b", false)
            .unwrap();
        assert_eq!(next, fingerprint(&["a", "c"], 2));
    }

    #[test]
    fn re_liking_something_already_in_the_head_needs_a_reload() {
        assert!(fingerprint(&["a", "b"], 2).after_like("a", true).is_none());
    }

    #[tokio::test]
    async fn abandoning_catalog_reply_cancels_the_request_future() {
        let (reply, receiver) = tokio::sync::oneshot::channel::<anyhow::Result<()>>();
        let (started, started_rx) = tokio::sync::oneshot::channel();
        let (dropped, dropped_rx) = tokio::sync::oneshot::channel();
        struct DropSignal(Option<tokio::sync::oneshot::Sender<()>>);
        impl Drop for DropSignal {
            fn drop(&mut self) {
                let _ = self.0.take().unwrap().send(());
            }
        }
        let mut slot = None;
        super::CatalogFetches::start(&mut slot, reply, "test", async move {
            let _guard = DropSignal(Some(dropped));
            started.send(()).unwrap();
            std::future::pending::<anyhow::Result<()>>().await
        });
        started_rx.await.unwrap();
        drop(receiver);
        tokio::time::timeout(std::time::Duration::from_secs(1), dropped_rx)
            .await
            .unwrap()
            .unwrap();
        slot.take().unwrap().await.unwrap();
    }

    #[test]
    fn a_launch_before_playback_connects_is_not_answered_with_old_releases() {
        let album = crate::model::Album {
            provider: crate::model::Provider::Spotify,
            source_id: "old".into(),
            spotify_uri: None,
            name: "Old".into(),
            artists: Vec::new(),
            release_date: None,
            artwork_url: None,
            track_count: None,
        };
        let saved = Some((0, vec![album]));
        use anyhow::anyhow;
        let error = anyhow!(crate::made_for_you::PlaybackNotConnected);
        assert!(super::releases_after_failure(error, saved.clone()).is_err());
        // Any other failure keeps the old list, and without one there is none.
        assert_eq!(
            super::releases_after_failure(anyhow!("offline"), saved)
                .unwrap()
                .len(),
            1
        );
        assert!(super::releases_after_failure(anyhow!("offline"), None).is_err());
    }

    #[test]
    fn a_skip_within_the_stored_queue_is_recognised_but_any_change_is_not() {
        let numbered = |count: usize| -> Vec<Track> {
            (0..count)
                .map(|n| Track {
                    source_id: n.to_string(),
                    ..favorite()
                })
                .collect()
        };
        let all = numbered(10);
        let stored = super::PersistedQueue::new(&all, &None);
        assert_eq!(stored.offset_of(&all, &None), Some(0));
        // Played songs pruned from the front: the rest is the stored tail.
        assert_eq!(stored.offset_of(&all[3..], &None), Some(3));
        // Autoplay added songs, one was inserted, or the order changed.
        assert_eq!(stored.offset_of(&numbered(11), &None), None);
        let mut inserted = all.clone();
        inserted.insert(5, favorite());
        assert_eq!(stored.offset_of(&inserted[2..], &None), None);
        let mut shuffled = all.clone();
        shuffled[4..8].rotate_left(1);
        assert_eq!(stored.offset_of(&shuffled, &None), None);
        assert_eq!(
            super::PersistedQueue::default().offset_of(&all, &None),
            None
        );
    }

    fn favorite() -> Track {
        Track {
            provider: Provider::Spotify,
            source_id: "track-id".to_owned(),
            spotify_uri: Some("spotify:track:track-id".to_owned()),
            isrc: None,
            title: "Track".into(),
            artist: "Artist".into(),
            artists: Vec::new(),
            album: "Album".into(),
            album_ref: None,
            duration_ms: 180_000,
            artwork_url: None,
        }
    }

    #[tokio::test]
    async fn event_bridge_coalesces_ticks_and_preserves_pause_position() {
        let (_shutdown, shutdown_receiver) = tokio::sync::watch::channel(false);
        let (sender, mut events) = super::event_channel(shutdown_receiver);
        for position_ms in 0..100_000 {
            sender
                .send(BackendEvent::PositionChanged {
                    spotify_uri: "track".into(),
                    position_ms,
                })
                .await
                .unwrap();
        }
        assert_eq!(sender.reliable.capacity(), super::EVENT_CAPACITY);
        assert!(matches!(
            events.recv().await,
            Some(BackendEvent::PositionChanged {
                position_ms: 99_999,
                ..
            })
        ));
        assert!(events.try_recv().is_err());
        sender
            .send(BackendEvent::PositionChanged {
                spotify_uri: "track".into(),
                position_ms: 100_000,
            })
            .await
            .unwrap();
        sender
            .send_ordered(BackendEvent::PositionChanged {
                spotify_uri: "track".into(),
                position_ms: 100_001,
            })
            .await
            .unwrap();
        sender
            .send(BackendEvent::Paused {
                spotify_uri: "track".into(),
            })
            .await
            .unwrap();
        assert!(matches!(
            events.recv().await,
            Some(BackendEvent::PositionChanged {
                position_ms: 100_001,
                ..
            })
        ));
        assert!(matches!(
            events.recv().await,
            Some(BackendEvent::Paused { .. })
        ));
        assert!(events.try_recv().is_err());
        // Even after its sender closes, the final tick must remain available.
        sender
            .send(BackendEvent::PositionChanged {
                spotify_uri: "track".into(),
                position_ms: 100_002,
            })
            .await
            .unwrap();
        drop(sender);
        assert!(matches!(
            events.recv().await,
            Some(BackendEvent::PositionChanged {
                position_ms: 100_002,
                ..
            })
        ));
        assert!(events.recv().await.is_none());
    }

    #[tokio::test]
    async fn full_event_bridge_waits_without_dropping_events_and_shutdown_cancels_wait() {
        let (shutdown, shutdown_receiver) = tokio::sync::watch::channel(false);
        let (sender, mut events) = super::event_channel(shutdown_receiver);
        for _ in 0..super::EVENT_CAPACITY {
            sender.send(BackendEvent::SetupRequired).await.unwrap();
        }
        let send = sender.send(BackendEvent::QueueEnded);
        tokio::pin!(send);
        assert!(
            tokio::time::timeout(std::time::Duration::from_millis(5), &mut send)
                .await
                .is_err()
        );
        assert!(matches!(
            events.recv().await,
            Some(BackendEvent::SetupRequired)
        ));
        send.await.unwrap();
        for _ in 1..super::EVENT_CAPACITY {
            assert!(matches!(
                events.recv().await,
                Some(BackendEvent::SetupRequired)
            ));
        }
        assert!(matches!(
            events.recv().await,
            Some(BackendEvent::QueueEnded)
        ));
        for _ in 0..super::EVENT_CAPACITY {
            sender.send(BackendEvent::SetupRequired).await.unwrap();
        }
        let send = sender.send(BackendEvent::QueueEnded);
        tokio::pin!(send);
        assert!(
            tokio::time::timeout(std::time::Duration::from_millis(5), &mut send)
                .await
                .is_err()
        );
        shutdown.send(true).unwrap();
        assert!(send.await.is_err());
    }

    #[test]
    fn autoplay_keeps_only_fifty_played_tracks_over_a_long_session() {
        let mut queue = super::PlayQueue::default();
        for id in 0..10_000 {
            let mut track = favorite();
            track.source_id = id.to_string();
            queue.tracks.push(track);
            let index = queue.tracks.len() - 1;
            queue.index = Some(index);
            queue.prune(index.saturating_sub(super::PLAYED_TRACK_WINDOW));
            assert!(queue.tracks.len() <= 51); // 50 previous entries + current.
        }
        assert_eq!(queue.index, Some(50));
        assert_eq!(queue.tracks.first().unwrap().source_id, "9949");
        assert_eq!(queue.tracks.last().unwrap().source_id, "9999");
    }

    #[test]
    fn restoring_a_large_old_queue_trims_only_played_tracks() {
        let tracks: Vec<_> = (0..500)
            .map(|id| {
                let mut track = favorite();
                track.source_id = id.to_string();
                track
            })
            .collect();
        let queue = super::PlayQueue::from_snapshot(Some(crate::storage::PlaybackSnapshot {
            tracks: tracks.clone(),
            index: 400,
            position_ms: 12_345,
        }));
        assert_eq!(queue.index, Some(50));
        assert_eq!(queue.position_ms, 12_345);
        assert_eq!(queue.tracks, tracks[350..]);
        assert_eq!(queue.tracks[50].source_id, "400");
        let store = Store::in_memory().unwrap();
        store
            .set_playback_state(&queue.tracks, 50, queue.position_ms)
            .unwrap();
        let restored = super::PlayQueue::from_snapshot(store.playback_state().unwrap());
        assert_eq!(restored.tracks, queue.tracks);
        assert_eq!(restored.index, queue.index);
    }

    #[test]
    fn command_ingress_is_bounded_and_volume_is_coalesced() {
        let (commands, mut command_receiver) = tokio::sync::mpsc::channel(1);
        let (controls, mut control_receiver) = tokio::sync::mpsc::channel(1);
        let (volume, mut volume_receiver) = tokio::sync::watch::channel(0.5);

        assert!(send_command(
            &commands,
            &controls,
            &volume,
            BackendCommand::SetVolume(0.2)
        ));
        assert!(send_command(
            &commands,
            &controls,
            &volume,
            BackendCommand::SetVolume(0.8)
        ));
        assert_eq!(*volume_receiver.borrow_and_update(), 0.8);
        assert!(command_receiver.try_recv().is_err());

        assert!(send_command(
            &commands,
            &controls,
            &volume,
            BackendCommand::Pause
        ));
        assert!(!send_command(
            &commands,
            &controls,
            &volume,
            BackendCommand::Resume
        ));
        assert!(matches!(
            command_receiver.try_recv(),
            Ok(BackendCommand::Pause)
        ));

        assert!(send_command(
            &commands,
            &controls,
            &volume,
            BackendCommand::Logout { generation: 1 }
        ));
        assert!(matches!(
            control_receiver.try_recv(),
            Ok(BackendCommand::Logout { generation: 1 })
        ));
    }

    #[tokio::test]
    async fn queueing_several_songs_keeps_their_order_after_the_current_one() {
        let (_, shutdown) = tokio::sync::watch::channel(false);
        let (events, _receiver) = super::event_channel(shutdown);
        let mut worker = super::Worker::new(
            super::Startup {
                store: BlockingStore::from_store(Store::in_memory().unwrap()),
                spotify: crate::spotify::Spotify::from_client_id(
                    "00000000000000000000000000000000",
                    false,
                )
                .await
                .unwrap(),
                configuration: None,
                playback_snapshot: None,
                playback_credentials_invalidated: false,
                playlist_cursor: None,
            },
            events,
        );
        let named = |id: &str| {
            let mut track = favorite();
            track.source_id = id.into();
            track
        };
        worker.queue.tracks = vec![named("current"), named("later")];
        worker.queue.index = Some(0);
        worker
            .play_next_many(vec![named("a"), named("b"), named("c")])
            .await
            .unwrap();
        let ids: Vec<_> = worker
            .queue
            .tracks
            .iter()
            .map(|track| track.source_id.to_string())
            .collect();
        assert_eq!(ids, ["current", "a", "b", "c", "later"]);
        assert_eq!(worker.priority_next, 3);
        worker.play_next_many(Vec::new()).await.unwrap();
        assert_eq!(worker.queue.tracks.len(), 5);
        // "Play after" goes behind what was queued by hand, not in front of it.
        worker
            .play_after_many(vec![named("x"), named("y")])
            .await
            .unwrap();
        let ids: Vec<_> = worker
            .queue
            .tracks
            .iter()
            .map(|track| track.source_id.to_string())
            .collect();
        assert_eq!(ids, ["current", "a", "b", "c", "x", "y", "later"]);
        assert_eq!(worker.priority_next, 5);
    }

    #[tokio::test]
    async fn shuffle_picks_next_ahead_and_keeps_the_pick_until_it_plays() {
        // Kept alive: a dropped sender reads as shutdown and drops events.
        let (_running, shutdown) = tokio::sync::watch::channel(false);
        let (events, mut receiver) = super::event_channel(shutdown);
        let store = BlockingStore::from_store(Store::in_memory().unwrap());
        let mut worker = super::Worker::new(
            super::Startup {
                store,
                spotify: crate::spotify::Spotify::from_client_id(
                    "00000000000000000000000000000000",
                    false,
                )
                .await
                .unwrap(),
                configuration: None,
                playback_snapshot: None,
                playback_credentials_invalidated: false,
                playlist_cursor: None,
            },
            events,
        );
        worker.queue.tracks = (0..8)
            .map(|index| {
                let mut track = favorite();
                track.source_id = format!("t{index}");
                track
            })
            .collect();
        worker.queue.index = Some(0);
        worker.history_end = 0;
        worker.shuffle = true;
        // The same pick comes back until something changes the queue.
        let first = worker.pick_next(0, 1);
        assert!((1..8).contains(&first));
        for _ in 0..20 {
            assert_eq!(worker.pick_next(0, 1), first);
        }
        // What the player bar is told is that pick.
        worker.announce_next().await;
        let mut told = None;
        while let Ok(event) = receiver.try_recv() {
            if let BackendEvent::ShuffleNext(next) = event {
                told = next;
            }
        }
        assert_eq!(
            told.unwrap().source_id,
            worker.queue.tracks[first].source_id
        );
        // Songs queued by hand come first and shuffle stands aside.
        worker.priority_next = 1;
        assert_eq!(worker.pick_next(0, 1), 1);
        worker.announce_next().await;
        while let Ok(event) = receiver.try_recv() {
            if let BackendEvent::ShuffleNext(next) = event {
                assert!(next.is_none());
            }
        }
    }

    #[tokio::test]
    async fn adding_to_queue_inserts_next_without_replacing_playlist_cursor() {
        let (_, shutdown) = tokio::sync::watch::channel(false);
        let (events, _receiver) = super::event_channel(shutdown);
        let store = BlockingStore::from_store(Store::in_memory().unwrap());
        let playlist = crate::model::Playlist {
            provider: Provider::Spotify,
            source_id: "playlist".into(),
            name: "Playlist".into(),
            owner: "Owner".into(),
            track_count: 100,
            artwork_url: None,
        };
        let mut worker = super::Worker::new(
            super::Startup {
                store: store.clone(),
                spotify: crate::spotify::Spotify::from_client_id(
                    "00000000000000000000000000000000",
                    false,
                )
                .await
                .unwrap(),
                configuration: None,
                playback_snapshot: None,
                playback_credentials_invalidated: false,
                playlist_cursor: Some((playlist.clone(), 15)),
            },
            events,
        );
        let mut first = favorite();
        first.source_id = "current".into();
        let mut upcoming = favorite();
        upcoming.source_id = "upcoming".into();
        let mut added = favorite();
        added.source_id = "added".into();
        worker.queue.tracks = vec![first.clone(), upcoming.clone()];
        worker.queue.index = Some(0);
        worker.queue.position_ms = 4321;
        worker.shuffle = true;
        worker.append_to_queue(added.clone()).await.unwrap();
        assert_eq!(worker.queue.tracks, vec![first, added, upcoming]);
        assert_eq!(worker.priority_next, 1);
        let before_failure = worker.queue.tracks.clone();
        assert!(worker.next_track().await.is_err()); // no audio connection
        assert_eq!(worker.queue.tracks, before_failure);
        assert_eq!(worker.priority_next, 1);
        worker.priority_next = 0;
        for _ in 0..20 {
            assert!(worker.next_track().await.is_err());
            assert_eq!(worker.queue.tracks, before_failure); // random rotation undone
        }
        assert_eq!(worker.queue.index, Some(0));
        assert_eq!(worker.queue.position_ms, 4321);
        assert_eq!(worker.playlist_cursor, Some((playlist.clone(), 15)));
        assert_eq!(
            store.playback_state().await.unwrap().unwrap().tracks,
            worker.queue.tracks
        );
        assert_eq!(
            store
                .call(|store| store.playback_playlist_cursor())
                .await
                .unwrap(),
            Some((playlist, 15))
        );
    }

    #[tokio::test]
    async fn playlist_continuation_preserves_order_duplicates_cursor_and_cancels_pending_work() {
        let (_, shutdown) = tokio::sync::watch::channel(false);
        let (events, _receiver) = super::event_channel(shutdown);
        let store = BlockingStore::from_store(Store::in_memory().unwrap());
        let playlist = crate::model::Playlist {
            provider: Provider::Spotify,
            source_id: "playlist".into(),
            name: "Playlist".into(),
            owner: "Owner".into(),
            track_count: 100,
            artwork_url: None,
        };
        let mut worker = super::Worker::new(
            super::Startup {
                store: store.clone(),
                spotify: crate::spotify::Spotify::from_client_id(
                    "00000000000000000000000000000000",
                    false,
                )
                .await
                .unwrap(),
                configuration: None,
                playback_snapshot: None,
                playback_credentials_invalidated: false,
                playlist_cursor: Some((playlist.clone(), 15)),
            },
            events,
        );
        worker.queue.tracks = vec![favorite(); 15];
        worker.queue.index = Some(0);
        worker
            .finish_playlist_page(Some(Ok(Err(anyhow::anyhow!("offline")))))
            .await;
        assert_eq!(worker.playlist_cursor, Some((playlist.clone(), 15)));
        assert_eq!(worker.queue.tracks.len(), 15);
        assert!(worker.playlist_prefetch.is_none());
        worker.prepare_playlist_context(None);
        worker.play_context(vec![favorite()], 0).await.unwrap(); // no connected player
        assert_eq!(worker.playlist_cursor, Some((playlist.clone(), 15)));
        assert!(worker.pending_playlist_cursor.is_none());
        worker
            .finish_playlist_page(Some(Ok(Ok(crate::model::PlaylistTrackPage {
                source_offsets: vec![],
                tracks: vec![favorite(); 15],
                next_offset: Some(30),
                total: 100,
            }))))
            .await;
        assert_eq!(worker.queue.tracks.len(), 30); // repeated songs are legitimate playlist entries
        assert_eq!(worker.playlist_cursor, Some((playlist.clone(), 30)));
        assert_eq!(
            store
                .call(|store| store.playback_playlist_cursor())
                .await
                .unwrap(),
            Some((playlist, 30))
        );
        assert_eq!(
            store.playback_state().await.unwrap().unwrap().tracks.len(),
            30
        );
        let task = tokio::spawn(std::future::pending());
        let handle = task.abort_handle();
        worker.playlist_prefetch = Some(task);
        worker.cancel_playlist_continuation();
        tokio::task::yield_now().await;
        assert!(handle.is_finished());
        assert!(worker.playlist_cursor.is_none());
    }

    #[tokio::test]
    async fn blocking_store_runs_operations_off_the_async_thread() {
        let caller = std::thread::current().id();
        let store = BlockingStore::from_store(Store::in_memory().unwrap());

        let worker = store
            .call(|_| Ok(std::thread::current().id()))
            .await
            .unwrap();

        assert_ne!(worker, caller);
    }

    #[tokio::test]
    async fn cancelling_a_store_call_does_not_lose_or_reorder_the_store() {
        let store = BlockingStore::from_store(Store::in_memory().unwrap());
        let first_store = store.clone();
        let first = tokio::spawn(async move {
            first_store
                .call(|store| {
                    std::thread::sleep(std::time::Duration::from_millis(10));
                    store.set_spotify_client_id("first")
                })
                .await
        });
        tokio::task::yield_now().await;
        first.abort();

        store
            .call(|store| store.set_spotify_client_id("second"))
            .await
            .unwrap();
        let client_id = store.call(|store| store.spotify_client_id()).await.unwrap();

        assert_eq!(client_id.as_deref(), Some("second"));
    }

    #[test]
    fn only_incomplete_spotify_favorites_need_catalog_refresh() {
        let legacy = favorite();
        assert!(favorite_needs_catalog_refresh(&legacy));

        let mut complete = legacy.clone();
        complete.artists.push(ArtistRef {
            name: "Artist".into(),
            source_id: Some("artist-id".to_owned()),
            spotify_uri: Some("spotify:artist:artist-id".to_owned()),
        });
        complete.album_ref = Some(AlbumRef {
            name: "Album".into(),
            source_id: Some("album-id".to_owned()),
            spotify_uri: Some("spotify:album:album-id".to_owned()),
            artwork_url: None,
        });
        assert!(!favorite_needs_catalog_refresh(&complete));

        let mut non_spotify = legacy;
        non_spotify.provider = Provider::Tidal;
        assert!(!favorite_needs_catalog_refresh(&non_spotify));
    }

    #[test]
    fn radio_context_starts_with_seed_and_deduplicates_recommendations() {
        let seed = favorite();
        let mut recommendation = favorite();
        recommendation.source_id = "recommendation".to_owned();
        recommendation.spotify_uri = Some("spotify:track:recommendation".to_owned());
        recommendation.title = "Recommendation".into();

        let tracks = build_radio_context(
            seed.clone(),
            vec![seed.clone(), recommendation.clone(), recommendation.clone()],
        )
        .unwrap();

        assert_eq!(tracks, vec![seed, recommendation]);
    }

    #[test]
    fn radio_context_rejects_an_empty_recommendation_set() {
        let seed = favorite();

        assert!(build_radio_context(seed.clone(), vec![seed]).is_err());
    }

    #[tokio::test]
    async fn play_is_held_only_while_the_session_is_connecting() {
        let mut connection = PlaybackConnection::default();
        assert!(!connection.is_connecting());

        connection.connect = Some(tokio::spawn(std::future::pending()));
        assert!(connection.is_connecting());
        connection.hold_play(vec![favorite()], 0);
        assert!(connection.pending_play.is_some());

        let (_shutdown, shutdown_receiver) = tokio::sync::watch::channel(false);
        let (events, mut received) = super::event_channel(shutdown_receiver);
        connection.fail_pending_play(&"no network", &events).await;
        assert!(connection.pending_play.is_none());
        assert!(matches!(
            received.try_recv(),
            Ok(BackendEvent::TrackFailed { spotify_uri, .. }) if spotify_uri == "spotify:track:track-id"
        ));
        assert!(matches!(
            received.try_recv(),
            Ok(BackendEvent::PlaybackSettled)
        ));
        connection.abort_attempts();
    }
}
