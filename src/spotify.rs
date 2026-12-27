use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

use anyhow::{Context as _, Result, anyhow, bail};
use gpui_kit::SharedString;
use keyring::Entry;
use rspotify::{
    AuthCodePkceSpotify, Config, Credentials, OAuth, Token,
    model::{
        AlbumId, AlbumType, ArtistId, FullArtist, FullTrack, Id, Image, LibraryId, Market,
        PlayableId, PlayableItem, PlaylistId, SavedTrack, SearchResult, SearchType,
        SimplifiedAlbum, SimplifiedArtist, SimplifiedPlaylist, SimplifiedTrack, TimeRange, TrackId,
        UserId,
    },
    prelude::{BaseClient, OAuthClient},
    scopes,
};
use tokio::{
    net::TcpListener,
    time::{Duration, timeout},
};

use crate::{
    credential_worker,
    model::{Album, AlbumRef, Artist, ArtistRef, Playlist, Provider, Track, UserProfile},
    oauth_callback::receive_callback,
    oauth_page::{OAuthStep, success_page},
};

const REDIRECT_URI: &str = "http://127.0.0.1:8888/callback";
const KEYCHAIN_SERVICE: &str = "dev.twoducks.cadence";
const KEYCHAIN_ACCOUNT: &str = "oauth-token";
const TOKEN_REQUEST_TIMEOUT: Duration = Duration::from_secs(15);
const LOGGED_OUT_CREDENTIAL: &str = "cadence-logged-out";
/// Spotify's page-size ceiling, used for the head probes.
pub(crate) const HEAD_PAGE_SIZE: u32 = 50;

/// The first page of a collection and what Spotify said about the rest: its
/// total, and how many entries this page held before any were dropped.
pub struct Head<T> {
    pub items: Vec<T>,
    pub total: u32,
    raw: u32,
}
/// Songs asked for in one playlist request: the most Spotify allows, so a
/// playlist fills its screen in one request. The page buffer holds the same.
pub(crate) const PLAYLIST_PAGE_LIMIT: u32 = 50;
/// How many single-track lookups overlap: enough to fit a 30-track radio
/// seed inside its timeout, small enough not to burst the rate limit.
const RESOLVE_CONCURRENCY: usize = 4;
/// For a page someone is waiting on.
const RESOLVE_CONCURRENCY_WIDE: usize = 10;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ClientIdSource {
    Environment,
    Saved,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SpotifyConfiguration {
    pub client_id: String,
    pub source: ClientIdSource,
}

pub fn resolve_configuration(
    environment_client_id: Option<&str>,
    saved_client_id: Option<&str>,
) -> Option<SpotifyConfiguration> {
    environment_client_id
        .and_then(normalized_client_id)
        .map(|client_id| SpotifyConfiguration {
            client_id,
            source: ClientIdSource::Environment,
        })
        .or_else(|| {
            saved_client_id
                .and_then(normalized_client_id)
                .map(|client_id| SpotifyConfiguration {
                    client_id,
                    source: ClientIdSource::Saved,
                })
        })
}

pub fn valid_client_id(client_id: &str) -> bool {
    let client_id = client_id.trim();
    client_id.len() == 32 && client_id.bytes().all(|byte| byte.is_ascii_hexdigit())
}

/// What a failed Spotify request means for the caller, recovered from the
/// error chain before it is flattened into text. rspotify has no rate-limit
/// handling of its own; the 429 status and its Retry-After header only
/// survive inside `HttpError::StatusCode`, so this is the one place that
/// reads them.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ErrorKind {
    /// The app exceeded Spotify's rolling rate-limit window. Retry no
    /// earlier than `retry_after` when Spotify sent one.
    RateLimited { retry_after: Option<Duration> },
    /// The token is missing, rejected, or expired beyond refresh: only a new
    /// sign-in can help.
    AuthExpired,
    /// Network trouble or a Spotify-side failure, worth retrying later.
    Transient,
    /// Everything else: bad request, parse failure, programmer error.
    Other,
}

/// The client has no token at all: the listener has to sign in.
#[derive(Debug)]
pub struct NotAuthorized;

impl std::fmt::Display for NotAuthorized {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Spotify is not authorized")
    }
}

impl std::error::Error for NotAuthorized {}

/// A Web API request of our own (outside rspotify) answered with a failure.
#[derive(Debug)]
struct StatusFailure {
    status: u16,
    retry_after: Option<Duration>,
}

impl std::fmt::Display for StatusFailure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Spotify answered {}", self.status)
    }
}

impl std::error::Error for StatusFailure {}

/// How many albums or artists one page of the library asks for.
const LIBRARY_PAGE: u32 = 50;

#[derive(serde::Deserialize)]
struct LenientSavedAlbums {
    items: Vec<LenientSavedAlbum>,
    next: Option<String>,
}

#[derive(serde::Deserialize)]
struct LenientSavedAlbum {
    album: Option<LenientLibraryAlbum>,
}

#[derive(serde::Deserialize)]
struct LenientLibraryAlbum {
    id: Option<String>,
    name: String,
    #[serde(default)]
    artists: Vec<LenientLibraryCredit>,
    release_date: Option<String>,
    #[serde(default)]
    images: Vec<rspotify::model::Image>,
    total_tracks: Option<u32>,
}

#[derive(serde::Deserialize)]
struct LenientLibraryCredit {
    id: Option<String>,
    name: String,
}

#[derive(serde::Deserialize)]
struct LenientFollowing {
    artists: LenientArtistPage,
}

#[derive(serde::Deserialize)]
struct LenientArtistPage {
    items: Vec<LenientLibraryArtist>,
    next: Option<String>,
    cursors: Option<LenientCursors>,
}

#[derive(serde::Deserialize)]
struct LenientCursors {
    after: Option<String>,
}

#[derive(serde::Deserialize)]
struct LenientLibraryArtist {
    id: Option<String>,
    name: String,
    #[serde(default)]
    images: Vec<rspotify::model::Image>,
}

/// The parts of an album the page reads. Everything else Spotify sends (or
/// stops sending) is ignored.
#[derive(serde::Deserialize)]
struct LenientAlbum {
    id: AlbumId<'static>,
    name: String,
    #[serde(default)]
    artists: Vec<rspotify::model::SimplifiedArtist>,
    #[serde(default)]
    images: Vec<Image>,
    #[serde(default)]
    release_date: String,
    tracks: rspotify::model::Page<rspotify::model::SimplifiedTrack>,
}

/// A request was refused locally because the rate-limit gate is open: an
/// earlier request got a 429 and its cooldown has not passed yet.
#[derive(Debug)]
pub struct RateLimitActive {
    pub retry_after: Duration,
}

impl std::fmt::Display for RateLimitActive {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "Spotify is rate limiting requests; retry in {}s",
            self.retry_after.as_secs().max(1)
        )
    }
}

impl std::error::Error for RateLimitActive {}

/// Fallback cooldown growth per consecutive 429 without a Retry-After
/// answer, and its cap.
const RATE_LIMIT_FALLBACK_BASE: Duration = Duration::from_secs(2);
const RATE_LIMIT_FALLBACK_MAX: Duration = Duration::from_secs(60);
/// Random extra hold-off so clients do not retry in lockstep.
const RATE_LIMIT_MAX_JITTER_MS: u64 = 750;

/// Cooldown shared by every Web API request. A 429 opens it for Spotify's
/// Retry-After answer (or an escalating fallback); while open, every request
/// fails fast with [`RateLimitActive`] instead of going to the network.
#[derive(Default)]
struct RateLimitGate {
    state: std::sync::Mutex<GateState>,
    /// Where a long cooldown is remembered, so restarting the app does not
    /// walk straight back into a limit Spotify has not lifted.
    saved: Option<(std::path::PathBuf, String)>,
}

/// Paces every Web API request this app makes, so no burst of work (a library
/// walk, a Home load, a sweep, fast scrolling) can ever trip Spotify's limit.
/// Spotify throttles per app over a rolling window, so the safe rate is a low
/// steady one with a small burst for interactive taps: opening a page makes a
/// few requests at once and must not wait.
///
/// This is a virtual-scheduling token bucket: each request reserves the next
/// free slot, and callers sleep until their slot, in order. Nothing is
/// dropped, only delayed.
struct Pacer {
    state: std::sync::Mutex<PacerState>,
}

#[derive(Default)]
struct PacerState {
    /// When the bucket would be empty again, if it were refilled at the pace.
    theoretical: Option<std::time::Instant>,
    /// Starts of recent requests, only to report an unusually busy window.
    recent: std::collections::VecDeque<std::time::Instant>,
}

/// One request per interval, sustained: 2 a second, 60 in any 30 seconds.
const PACE_INTERVAL: Duration = Duration::from_millis(500);
/// Requests that may go out back to back before pacing starts.
const PACE_BURST: u32 = 6;
/// A window busier than this is logged, so an incident is visible afterwards.
const PACE_WARN_WINDOW: Duration = Duration::from_secs(30);
const PACE_WARN_COUNT: usize = 50;

impl Pacer {
    fn new() -> Self {
        Self {
            state: std::sync::Mutex::default(),
        }
    }

    /// Reserves the next slot and says how long to wait for it.
    fn reserve_at(&self, now: std::time::Instant) -> Duration {
        let mut state = self.state.lock().expect("pacer lock");
        let theoretical = state.theoretical.map_or(now, |at| at.max(now));
        let tolerance = PACE_INTERVAL * (PACE_BURST - 1);
        let wait = theoretical
            .checked_sub(tolerance)
            .map_or(Duration::ZERO, |earliest| {
                earliest.saturating_duration_since(now)
            });
        state.theoretical = Some(theoretical + PACE_INTERVAL);
        let start = now + wait;
        state.recent.push_back(start);
        while state
            .recent
            .front()
            .is_some_and(|first| start.saturating_duration_since(*first) > PACE_WARN_WINDOW)
        {
            state.recent.pop_front();
        }
        if state.recent.len() == PACE_WARN_COUNT {
            log::warn!(
                "spotify: {PACE_WARN_COUNT} requests in {}s, pacing keeps them under the limit",
                PACE_WARN_WINDOW.as_secs()
            );
        }
        wait
    }

    async fn acquire(&self) {
        let wait = self.reserve_at(std::time::Instant::now());
        if !wait.is_zero() {
            tokio::time::sleep(wait).await;
        }
    }
}

#[derive(Default)]
struct GateState {
    open_until: Option<std::time::Instant>,
    strikes: u32,
    /// The cooldown is also on disk and must be removed once it ends.
    remembered: bool,
    /// The last [`CLEARS`] number this gate has acted on.
    cleared_seen: u32,
}

/// When the Web API's cooldown ends, in Unix seconds, or 0 for none. Kept
/// outside the gate so Settings can show it without asking the backend.
static LIMITED_UNTIL: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
/// Bumped by [`clear_rate_limit`]; each gate forgets its cooldown when it sees
/// a number it has not seen.
static CLEARS: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

/// How much longer Spotify's Web API will be left alone, or `None` when it is
/// not limited. Only long cooldowns count: a few seconds clear on their own.
pub fn rate_limit_remaining() -> Option<Duration> {
    let until = LIMITED_UNTIL.load(std::sync::atomic::Ordering::Relaxed);
    let remaining = until.saturating_sub(unix_now());
    (remaining >= REMEMBERED_COOLDOWN.as_secs()).then(|| Duration::from_secs(remaining))
}

/// Lets requests go to Spotify again at once, whatever cooldown Sonder was
/// keeping. If Spotify is still limiting this app the next answer starts a new
/// one.
pub fn clear_rate_limit() {
    CLEARS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    LIMITED_UNTIL.store(0, std::sync::atomic::Ordering::Relaxed);
    if let Some(dirs) = directories::ProjectDirs::from("dev", "twoducks", "cadence") {
        let _ = std::fs::remove_file(dirs.data_dir().join("spotify-rate-limit"));
    }
}

/// Cooldowns shorter than this are not worth remembering across a restart.
const REMEMBERED_COOLDOWN: Duration = Duration::from_secs(60);

fn unix_now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_secs())
}

impl RateLimitGate {
    /// A gate that restores, and later saves, a long cooldown for this app.
    /// The Client ID is part of the record: Spotify limits per app, so a
    /// different Client ID starts clean.
    fn remembering(client_id: &str) -> Self {
        match directories::ProjectDirs::from("dev", "twoducks", "cadence") {
            Some(dirs) => {
                Self::remembering_at(dirs.data_dir().join("spotify-rate-limit"), client_id)
            }
            None => Self::default(),
        }
    }

    fn remembering_at(path: std::path::PathBuf, client_id: &str) -> Self {
        let saved = Some((path, client_id.to_owned()));
        let gate = Self {
            state: std::sync::Mutex::default(),
            saved,
        };
        if let Some((path, client)) = &gate.saved
            && let Ok(text) = std::fs::read_to_string(path)
            && let Some((saved_client, until)) = text.trim().split_once(' ')
            && saved_client == client
            && let Ok(until) = until.parse::<u64>()
            && until > unix_now()
        {
            let mut state = gate.state.lock().expect("rate-limit gate lock");
            state.cleared_seen = CLEARS.load(std::sync::atomic::Ordering::Relaxed);
            state.open_until =
                Some(std::time::Instant::now() + Duration::from_secs(until - unix_now()));
            state.remembered = true;
            LIMITED_UNTIL.store(until, std::sync::atomic::Ordering::Relaxed);
        }
        gate
    }

    fn check(&self) -> Result<()> {
        self.check_at(std::time::Instant::now())
    }

    fn check_at(&self, now: std::time::Instant) -> Result<()> {
        let mut state = self.state.lock().expect("rate-limit gate lock");
        let clears = CLEARS.load(std::sync::atomic::Ordering::Relaxed);
        if state.cleared_seen != clears {
            *state = GateState {
                cleared_seen: clears,
                ..GateState::default()
            };
        }
        match state.open_until {
            Some(until) if until > now => Err(RateLimitActive {
                retry_after: until - now,
            }
            .into()),
            _ => Ok(()),
        }
    }

    fn trip(&self, retry_after: Option<Duration>) {
        self.trip_at(retry_after, std::time::Instant::now(), jitter());
    }

    fn trip_at(&self, retry_after: Option<Duration>, now: std::time::Instant, jitter: Duration) {
        let mut state = self.state.lock().expect("rate-limit gate lock");
        state.strikes = state.strikes.saturating_add(1);
        let wait = retry_after.unwrap_or_else(|| fallback_cooldown(state.strikes));
        state.open_until = Some(now + wait + jitter);
        LIMITED_UNTIL.fetch_max(
            unix_now() + (wait + jitter).as_secs(),
            std::sync::atomic::Ordering::Relaxed,
        );
        if wait >= REMEMBERED_COOLDOWN
            && let Some((path, client)) = &self.saved
        {
            state.remembered = true;
            if let Err(error) =
                std::fs::write(path, format!("{client} {}", unix_now() + wait.as_secs()))
            {
                log::warn!("could not remember the Spotify cooldown: {error}");
            }
        }
    }

    fn reset(&self) {
        self.reset_at(std::time::Instant::now());
    }

    fn reset_at(&self, now: std::time::Instant) {
        let mut state = self.state.lock().expect("rate-limit gate lock");
        // A success that was already in flight when a concurrent 429 opened
        // the cooldown must not clear it, or the strikes it earned.
        let cooling = state.open_until.is_some_and(|until| until > now);
        if !cooling {
            if state.remembered
                && let Some((path, _)) = &self.saved
            {
                let _ = std::fs::remove_file(path);
            }
            *state = GateState {
                cleared_seen: state.cleared_seen,
                ..GateState::default()
            };
            LIMITED_UNTIL.store(0, std::sync::atomic::Ordering::Relaxed);
        }
    }
}

fn fallback_cooldown(strikes: u32) -> Duration {
    let exponent = strikes.saturating_sub(1).min(5);
    (RATE_LIMIT_FALLBACK_BASE * 2u32.pow(exponent)).min(RATE_LIMIT_FALLBACK_MAX)
}

fn jitter() -> Duration {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .subsec_nanos() as u64;
    Duration::from_millis(nanos % (RATE_LIMIT_MAX_JITTER_MS + 1))
}

pub fn classify_error(error: &anyhow::Error) -> ErrorKind {
    for cause in error.chain() {
        if let Some(client_error) = cause.downcast_ref::<rspotify::ClientError>() {
            return classify_client_error(client_error);
        }
        if let Some(cooldown) = cause.downcast_ref::<RateLimitActive>() {
            return ErrorKind::RateLimited {
                retry_after: Some(cooldown.retry_after),
            };
        }
        if cause.downcast_ref::<NotAuthorized>().is_some() {
            return ErrorKind::AuthExpired;
        }
        if let Some(failure) = cause.downcast_ref::<StatusFailure>() {
            return match failure.status {
                429 => ErrorKind::RateLimited {
                    retry_after: failure.retry_after,
                },
                401 => ErrorKind::AuthExpired,
                500..=599 => ErrorKind::Transient,
                _ => ErrorKind::Other,
            };
        }
        if cause
            .downcast_ref::<tokio::time::error::Elapsed>()
            .is_some()
        {
            return ErrorKind::Transient;
        }
    }
    ErrorKind::Other
}

fn classify_client_error(error: &rspotify::ClientError) -> ErrorKind {
    use rspotify::http::HttpError;
    match error {
        rspotify::ClientError::InvalidToken => ErrorKind::AuthExpired,
        rspotify::ClientError::Io(_) => ErrorKind::Transient,
        rspotify::ClientError::Http(http) => match http.as_ref() {
            HttpError::Client(_) => ErrorKind::Transient,
            HttpError::StatusCode(response) => match response.status().as_u16() {
                429 => ErrorKind::RateLimited {
                    retry_after: response
                        .headers()
                        .get("retry-after")
                        .and_then(|value| value.to_str().ok())
                        .and_then(|seconds| seconds.parse().ok())
                        .map(Duration::from_secs),
                },
                401 => ErrorKind::AuthExpired,
                500..=599 => ErrorKind::Transient,
                _ => ErrorKind::Other,
            },
        },
        _ => ErrorKind::Other,
    }
}

fn top_tracks_access_denied(error: &rspotify::ClientError) -> bool {
    matches!(error, rspotify::ClientError::Http(error)
        if matches!(error.as_ref(), rspotify::http::HttpError::StatusCode(response)
            if matches!(response.status().as_u16(), 403 | 404)))
}

fn playlist_request_error(error: rspotify::ClientError) -> anyhow::Error {
    let status = match &error {
        rspotify::ClientError::Http(error) => match error.as_ref() {
            rspotify::http::HttpError::StatusCode(response) => Some(response.status().as_u16()),
            _ => None,
        },
        _ => None,
    };
    let error = anyhow::Error::new(error);
    match status {
        Some(403) => error.context("Spotify denied access to this playlist. Development Mode apps can read tracks only in playlists you own or collaborate on. Save a copy to your library in Spotify, then open that copy here"),
        Some(404) => error.context("Spotify could not find this playlist or it is no longer accessible to your account"),
        _ => error.context("Could not load Spotify playlist tracks"),
    }
}

fn convert_saved_track(saved: SavedTrack) -> Result<Option<Track>> {
    if saved.track.is_local || saved.track.id.is_none() {
        return Ok(None);
    }
    convert_track(saved.track).map(|track| track.is_displayable().then_some(track))
}

fn normalized_client_id(client_id: &str) -> Option<String> {
    let client_id = client_id.trim();
    (!client_id.is_empty()).then(|| client_id.to_owned())
}

#[derive(Clone)]
pub struct Spotify {
    client: AuthCodePkceSpotify,
    refresh_lock: Arc<tokio::sync::Mutex<()>>,
    gate: Arc<RateLimitGate>,
    pacer: Arc<Pacer>,
    /// The listener's top artists, shared by the releases sweep and the
    /// upcoming lookup so they never ask for the same list twice.
    top_artists: Arc<tokio::sync::Mutex<TopArtistsCache>>,
    search_cache: Arc<std::sync::Mutex<SearchCache>>,
    top_tracks_unavailable: Arc<AtomicBool>,
}

/// Recent search answers, so typing in the dropdown and then pressing Enter
/// ask Spotify once for the same words.
type SearchCache = Vec<(
    String,
    std::time::Instant,
    crate::model::CatalogSearchResults,
)>;
const SEARCH_CACHE_ENTRIES: usize = 8;
const SEARCH_CACHE_REUSE: Duration = Duration::from_secs(300);

type TopArtistsCache = Option<(std::time::Instant, Arc<[TopArtist]>)>;

/// A top artist, reduced to what the sweeps need.
#[derive(Clone)]
struct TopArtist {
    id: ArtistId<'static>,
    name: String,
}

/// Followed artists read for the release scan; only a handful are scanned.
const FOLLOWED_ARTISTS_READ: u32 = 30;
/// How long a fetched top-artist list is reused within one run.
/// Artists asked for per range on the Profile page: enough to tell which
/// favourites stay in every chart.
const PROFILE_ARTISTS: u32 = 20;
/// The most plays Spotify will return.
const RECENT_PLAYS: u32 = 50;
const TOP_ARTISTS_REUSE: Duration = Duration::from_secs(30 * 60);

impl Spotify {
    pub async fn from_client_id(client_id: &str, load_saved_token: bool) -> Result<Self> {
        let credentials = Credentials::new_pkce(client_id);
        let oauth = OAuth {
            redirect_uri: REDIRECT_URI.to_owned(),
            scopes: scopes!(
                "streaming",
                "user-library-read",
                "user-library-modify",
                "user-follow-read",
                // Removing a playlist from the library is a follow change.
                "user-follow-modify",
                "playlist-read-private",
                "playlist-read-collaborative",
                "playlist-modify-private",
                "playlist-modify-public",
                "user-read-private",
                "user-top-read",
                "user-read-recently-played"
            ),
            ..Default::default()
        };
        let config = Config {
            token_refreshing: false,
            ..Default::default()
        };
        let client = AuthCodePkceSpotify::with_config(credentials, oauth, config);
        let saved_token = if load_saved_token {
            credential_worker::run(TokenVault::load).await?
        } else {
            None
        };
        if let Some(token) = saved_token {
            *client
                .token
                .lock()
                .await
                .map_err(|_| anyhow!("could not lock Spotify token state"))? = Some(token);
        }
        Ok(Self {
            client,
            refresh_lock: Arc::new(tokio::sync::Mutex::new(())),
            gate: Arc::new(RateLimitGate::remembering(client_id)),
            pacer: Arc::new(Pacer::new()),
            top_artists: Arc::default(),
            search_cache: Arc::default(),
            top_tracks_unavailable: Arc::new(AtomicBool::new(false)),
        })
    }

    pub async fn is_authorized(&self) -> Result<bool> {
        Ok(self
            .client
            .token
            .lock()
            .await
            .map_err(|_| anyhow!("could not lock Spotify token state"))?
            .is_some())
    }

    pub async fn logout(&self) -> Result<()> {
        let _refresh_guard = self.refresh_lock.lock().await;
        *self
            .client
            .token
            .lock()
            .await
            .map_err(|_| anyhow!("could not lock Spotify token state"))? = None;
        credential_worker::run(TokenVault::delete).await
    }

    pub async fn authorize(&mut self, playback_authorization_url: Option<&str>) -> Result<()> {
        if self.is_authorized().await? {
            if let Some(url) = playback_authorization_url {
                let url = url.to_owned();
                tokio::task::spawn_blocking(move || open::that(url))
                    .await
                    .context("browser task failed")?
                    .context("could not open the Spotify playback authorization page")?;
            }
            return Ok(());
        }
        let listener = TcpListener::bind("127.0.0.1:8888")
            .await
            .context("could not listen for the Spotify authorization callback")?;
        let authorize_url = self.client.get_authorize_url(None)?;
        tokio::task::spawn_blocking(move || open::that(authorize_url))
            .await
            .context("browser task failed")?
            .context("could not open the Spotify authorization page")?;

        let mut callback = receive_callback(&listener, "/callback")
            .await
            .context("could not receive the Spotify authorization callback")?;
        let code = self
            .client
            .parse_response_code(callback.url().as_str())
            .context("Spotify did not return an authorization code")?;
        timeout(TOKEN_REQUEST_TIMEOUT, self.client.request_token(&code))
            .await
            .context("Spotify token request timed out")??;
        let token = self
            .client
            .token
            .lock()
            .await
            .map_err(|_| anyhow!("could not lock Spotify token state"))?
            .clone()
            .context("Spotify did not return an access token")?;
        credential_worker::run(move || TokenVault::save(&token)).await?;

        let body = success_page(OAuthStep::Library, playback_authorization_url);
        callback.respond_html(&body).await?;
        Ok(())
    }

    /// A search answered lately, from memory.
    pub fn cached_search(&self, query: &str) -> Option<crate::model::CatalogSearchResults> {
        let key = query.trim().to_lowercase();
        self.search_cache.lock().ok().and_then(|cache| {
            cache
                .iter()
                .find(|(asked, at, _)| *asked == key && at.elapsed() < SEARCH_CACHE_REUSE)
                .map(|(_, _, results)| results.clone())
        })
    }

    /// Keeps an answer so the same search is free for a while.
    pub fn remember_search(&self, query: &str, results: &crate::model::CatalogSearchResults) {
        let key = query.trim().to_lowercase();
        if let Ok(mut cache) = self.search_cache.lock() {
            cache.retain(|(asked, _, _)| *asked != key);
            cache.push((key, std::time::Instant::now(), results.clone()));
            if cache.len() > SEARCH_CACHE_ENTRIES {
                cache.remove(0);
            }
        }
    }

    /// The Web API's answer, which is not tuned to the listener.
    pub async fn search_catalog(&self, query: &str) -> Result<crate::model::CatalogSearchResults> {
        if let Some(results) = self.cached_search(query) {
            return Ok(results);
        }
        let results = self.fetch_search(query).await?;
        self.remember_search(query, &results);
        Ok(results)
    }

    async fn fetch_search(&self, query: &str) -> Result<crate::model::CatalogSearchResults> {
        let mut found = self
            .gated(async {
                let results = self
                    .client
                    .search_multiple(
                        query,
                        [SearchType::Artist, SearchType::Track, SearchType::Album],
                        None,
                        None,
                        // Room to put the listener's artists first before the
                        // page keeps its few.
                        Some(10),
                        None,
                    )
                    .await?;
                Ok(crate::model::CatalogSearchResults {
                    artists: results
                        .artists
                        .into_iter()
                        .flat_map(|page| page.items)
                        .map(convert_artist)
                        .collect(),
                    tracks: results
                        .tracks
                        .into_iter()
                        .flat_map(|page| page.items)
                        .filter(|track| !track.is_local && track.id.is_some())
                        .filter_map(|track| convert_track(track).ok())
                        .filter(Track::is_displayable)
                        .collect(),
                    albums: results
                        .albums
                        .into_iter()
                        .flat_map(|page| page.items)
                        .filter_map(convert_simplified_album)
                        .collect(),
                    top: None,
                    lyric_matches: Default::default(),
                })
            })
            .await?;
        // The Web API ranks for everyone. What is already known of this
        // listener's taste puts their artists first, as Spotify's own answer does.
        let known: std::collections::HashSet<String> = self
            .top_artists
            .lock()
            .await
            .as_ref()
            .map(|(_, artists)| {
                artists
                    .iter()
                    .map(|artist| artist.id.id().to_owned())
                    .collect()
            })
            .unwrap_or_default();
        favour_known_artists(&mut found, &known);
        found.artists.truncate(crate::model::SEARCH_ARTIST_LIMIT);
        found.tracks.truncate(crate::model::SEARCH_TRACK_LIMIT);
        found.albums.truncate(crate::model::SEARCH_ALBUM_LIMIT);
        Ok(found)
    }

    /// The listener's most played artists over `range`: one request.
    pub async fn home(&self, range: crate::model::HomeRange) -> Result<crate::model::HomeData> {
        use crate::model::HomeRange;
        let range = match range {
            HomeRange::Weeks => TimeRange::ShortTerm,
            HomeRange::Months => TimeRange::MediumTerm,
            HomeRange::AllTime => TimeRange::LongTerm,
        };
        self.gated(async {
            self.require_top_read().await?;
            let artists = self
                .client
                .current_user_top_artists_manual(
                    Some(range),
                    Some(crate::model::HOME_ARTIST_LIMIT as u32),
                    Some(0),
                )
                .await?;
            Ok(crate::model::HomeData {
                artists: artists.items.into_iter().map(convert_artist).collect(),
            })
        })
        .await
    }

    /// Whether the saved sign-in carries `scope`.
    async fn has_scope(&self, scope: &str) -> Result<bool> {
        Ok(self
            .client
            .token
            .lock()
            .await
            .map_err(|_| anyhow!("could not lock Spotify token state"))?
            .as_ref()
            .is_some_and(|token| token.scopes.contains(scope)))
    }

    /// Whether the last plays can be read: older sign-ins predate the permission.
    pub async fn can_read_recent_plays(&self) -> bool {
        self.has_scope("user-read-recently-played")
            .await
            .unwrap_or(false)
    }

    /// The Profile page's slow-moving part: the top artists of all three
    /// ranges and the count of followed artists. Four small requests, made in
    /// one go and kept on disk by the caller for hours.
    pub async fn profile_top(&self) -> Result<crate::model::ProfileTop> {
        self.gated(async {
            self.require_top_read().await?;
            let follows = self.has_scope("user-follow-read").await?;
            // Each extra request takes its own slot.
            for _ in 0..3 {
                self.pace().await;
            }
            let ranges = [
                TimeRange::ShortTerm,
                TimeRange::MediumTerm,
                TimeRange::LongTerm,
            ];
            let top = |range| {
                self.client.current_user_top_artists_manual(
                    Some(range),
                    Some(PROFILE_ARTISTS),
                    Some(0),
                )
            };
            let followed = async {
                if !follows {
                    return None;
                }
                // One artist is enough: the page only wants the total.
                match self
                    .client
                    .current_user_followed_artists(None, Some(1))
                    .await
                {
                    Ok(page) => page.total,
                    Err(error) => {
                        log::debug!("could not count followed artists: {error:#}");
                        None
                    }
                }
            };
            let (weeks, months, year, followed) =
                futures::join!(top(ranges[0]), top(ranges[1]), top(ranges[2]), followed);
            let convert = |page: rspotify::model::Page<FullArtist>| {
                page.items
                    .into_iter()
                    .map(convert_artist)
                    .collect::<Vec<_>>()
            };
            Ok(crate::model::ProfileTop {
                ranges: [convert(weeks?), convert(months?), convert(year?)],
                followed,
            })
        })
        .await
    }

    /// The local hour of each of the last plays Spotify remembers (it keeps
    /// 50 at most), newest first. One request.
    pub async fn recent_play_hours(&self) -> Result<Vec<u8>> {
        use chrono::Timelike as _;
        self.gated(async {
            let page = self
                .client
                .current_user_recently_played(Some(RECENT_PLAYS), None)
                .await?;
            Ok(page
                .items
                .iter()
                .map(|play| {
                    play.played_at
                        .with_timezone(&chrono::Local)
                        .hour()
                        .try_into()
                        .unwrap_or_default()
                })
                .collect())
        })
        .await
    }

    async fn require_top_read(&self) -> Result<()> {
        let authorized = self
            .client
            .token
            .lock()
            .await
            .map_err(|_| anyhow!("could not lock Spotify token state"))?
            .as_ref()
            .is_some_and(|token| token.scopes.contains("user-top-read"));
        if authorized {
            Ok(())
        } else {
            Err(crate::model::HomePermissionMissing.into())
        }
    }

    /// The artists new releases are looked up for: the listener's top ones,
    /// then followed ones they do not play much. Two Web API requests, asked
    /// together; the release read itself goes through the playback session.
    pub async fn release_artist_ids(&self) -> Result<Vec<String>> {
        self.gated(async {
            self.require_top_read().await?;
            let (top, followed) = tokio::join!(self.top_artists(), self.followed_artists());
            let top = top?;
            let mut artists: Vec<TopArtist> = top
                .iter()
                .take(crate::model::NEW_RELEASE_ARTISTS)
                .cloned()
                .collect();
            // Artists followed but not played much still put out music.
            for artist in followed? {
                if artists.len()
                    >= crate::model::NEW_RELEASE_ARTISTS + crate::model::NEW_RELEASE_FOLLOWED
                {
                    break;
                }
                if !artists.iter().any(|known| known.id == artist.id) {
                    artists.push(artist);
                }
            }
            Ok(artists
                .iter()
                .map(|artist| artist.id.id().to_owned())
                .collect())
        })
        .await
    }

    /// The first artists the listener follows. Sessions from before this
    /// permission existed have none to give, and a refusal is not an error:
    /// the releases just come from the top artists alone.
    async fn followed_artists(&self) -> Result<Vec<TopArtist>> {
        let authorized = self
            .client
            .token
            .lock()
            .await
            .map_err(|_| anyhow!("could not lock Spotify token state"))?
            .as_ref()
            .is_some_and(|token| token.scopes.contains("user-follow-read"));
        if !authorized {
            return Ok(Vec::new());
        }
        self.pace().await;
        match self
            .client
            .current_user_followed_artists(None, Some(FOLLOWED_ARTISTS_READ))
            .await
        {
            Ok(page) => Ok(page
                .items
                .into_iter()
                .map(|artist| TopArtist {
                    id: artist.id,
                    name: artist.name,
                })
                .collect()),
            Err(error) => {
                let error = anyhow::Error::from(error).context("could not load followed artists");
                if matches!(classify_error(&error), ErrorKind::RateLimited { .. }) {
                    return Err(error);
                }
                log::debug!("{error:#}");
                Ok(Vec::new())
            }
        }
    }

    /// The listener's top artists over the medium term, fetched at most once
    /// per half hour however many features ask. Call inside a `gated` request.
    async fn top_artists(&self) -> Result<Arc<[TopArtist]>> {
        let mut saved = self.top_artists.lock().await;
        if let Some((fetched, artists)) = saved.as_ref()
            && fetched.elapsed() < TOP_ARTISTS_REUSE
        {
            return Ok(artists.clone());
        }
        self.pace().await;
        let limit = crate::model::NEW_RELEASE_ARTISTS.max(crate::model::UPCOMING_ARTISTS);
        let page = self
            .client
            .current_user_top_artists_manual(
                Some(TimeRange::MediumTerm),
                Some(limit as u32),
                Some(0),
            )
            .await
            .context("could not load Spotify top artists")?;
        let artists: Arc<[TopArtist]> = page
            .items
            .into_iter()
            .map(|artist| TopArtist {
                id: artist.id,
                name: artist.name,
            })
            .collect();
        *saved = Some((std::time::Instant::now(), artists.clone()));
        Ok(artists)
    }

    /// Announced releases from the artists the listener plays most. The dates
    /// come from MusicBrainz because Spotify only lists what is already out.
    pub async fn upcoming_from_top_artists(&self) -> Result<Vec<crate::model::UpcomingRelease>> {
        let names: Vec<String> = self
            .gated(async {
                self.require_top_read().await?;
                let artists = self.top_artists().await?;
                Ok(artists
                    .iter()
                    .take(crate::model::UPCOMING_ARTISTS)
                    .map(|artist| artist.name.clone())
                    .collect())
            })
            .await?;
        let mut upcoming = crate::musicbrainz::upcoming(&names, &release_cutoff(0)).await?;
        upcoming.truncate(crate::model::UPCOMING_LIMIT);
        Ok(upcoming)
    }

    /// Artists that sound like the listener's top ones and that they do not
    /// already play, found on Spotify so they can be opened and played.
    pub async fn discover_from_top_artists(&self) -> Result<Vec<crate::model::ArtistSuggestion>> {
        let top: Vec<String> = self
            .gated(async {
                self.require_top_read().await?;
                let artists = self.top_artists().await?;
                Ok(artists.iter().map(|artist| artist.name.clone()).collect())
            })
            .await?;
        let seeds: Vec<String> = top
            .iter()
            .take(crate::model::DISCOVER_SEEDS)
            .cloned()
            .collect();
        let known: std::collections::HashSet<String> = top
            .iter()
            .map(|name| crate::similar::normalise(name))
            .collect();
        let similar = crate::similar::like(&seeds).await?;
        let mut found = Vec::new();
        // A few more candidates than are shown: some will not be on Spotify.
        for candidate in similar
            .into_iter()
            .filter(|candidate| !known.contains(&crate::similar::normalise(&candidate.name)))
            .take(crate::model::DISCOVER_LIMIT * 2)
        {
            if found.len() >= crate::model::DISCOVER_LIMIT {
                break;
            }
            let wanted = crate::similar::normalise(&candidate.name);
            let Ok(results) = self.search_catalog(&candidate.name).await else {
                continue;
            };
            let Some(artist) = results
                .artists
                .into_iter()
                .find(|artist| crate::similar::normalise(&artist.name) == wanted)
            else {
                continue;
            };
            if found.iter().any(|seen: &crate::model::ArtistSuggestion| {
                seen.artist.source_id == artist.source_id
            }) {
                continue;
            }
            found.push(crate::model::ArtistSuggestion {
                artist,
                match_percent: candidate.match_percent,
                because: candidate.because,
            });
        }
        Ok(found)
    }

    pub async fn search_tracks(&self, query: &str) -> Result<Vec<Track>> {
        if query.trim().is_empty() {
            return Ok(Vec::new());
        }
        self.gated(async {
            let result = self
                .client
                .search(query, SearchType::Track, None, None, Some(10), None)
                .await?;
            match result {
                SearchResult::Tracks(page) => page
                    .items
                    .into_iter()
                    .filter(|track| !track.is_local && track.id.is_some())
                    .map(convert_track)
                    .filter(|track| track.as_ref().is_ok_and(Track::is_displayable))
                    .collect::<Result<Vec<_>>>(),
                _ => bail!("Spotify returned an unexpected search result"),
            }
        })
        .await
    }

    pub async fn search_playlists(&self, query: &str) -> Result<Vec<Playlist>> {
        if query.trim().is_empty() {
            return Ok(Vec::new());
        }
        self.gated(async {
            let result = self
                .client
                .search(query, SearchType::Playlist, None, None, Some(10), None)
                .await?;
            match result {
                SearchResult::Playlists(page) => {
                    Ok(page.items.into_iter().map(convert_playlist).collect())
                }
                _ => bail!("Spotify returned an unexpected playlist search result"),
            }
        })
        .await
    }

    /// Makes an empty private playlist for the listener. Older sessions were
    /// signed in before this permission was asked for and need consent again.
    pub async fn create_playlist(&self, name: &str) -> Result<Playlist> {
        self.gated(async {
            let authorized = self
                .client
                .token
                .lock()
                .await
                .map_err(|_| anyhow!("could not lock Spotify token state"))?
                .as_ref()
                .is_some_and(|token| token.scopes.contains("playlist-modify-private"));
            if !authorized {
                bail!(
                    "To create playlists, sign out of Sonder and sign in again to grant playlist editing permission"
                );
            }
            // Spotify no longer reads the user id; rspotify still asks for one.
            let created = self
                .client
                .user_playlist_create(UserId::from_id("me")?, name, Some(false), None, None)
                .await
                .context("could not create the Spotify playlist")?;
            Ok(Playlist {
                provider: Provider::Spotify,
                source_id: created.id.id().to_owned(),
                name: created.name.into(),
                owner: created
                    .owner
                    .display_name
                    .map_or_else(|| SharedString::new_static("You"), SharedString::from),
                track_count: 0,
                artwork_url: artwork_url(&created.images),
            })
        })
        .await
    }

    /// Puts one song at the end of one of the listener's playlists. Spotify
    /// wants the permission that matches the playlist's visibility, so either
    /// one will do here and Spotify refuses the wrong one.
    pub async fn add_to_playlist(&self, playlist_id: &str, track_id: &str) -> Result<()> {
        let playlist = PlaylistId::from_id(playlist_id)?;
        let track = TrackId::from_id(track_id)?;
        self.gated(async {
            let authorized = self
                .client
                .token
                .lock()
                .await
                .map_err(|_| anyhow!("could not lock Spotify token state"))?
                .as_ref()
                .is_some_and(|token| {
                    token.scopes.contains("playlist-modify-private")
                        || token.scopes.contains("playlist-modify-public")
                });
            if !authorized {
                bail!(
                    "To add songs to playlists, sign out of Sonder and sign in again to grant playlist editing permission"
                );
            }
            self.client
                .playlist_add_items(playlist, [PlayableId::Track(track)], None)
                .await
                .context("could not add the song to the playlist")?;
            Ok(())
        })
        .await
    }

    /// Takes a playlist out of the listener's library. Spotify has no other
    /// delete: for a playlist the listener made, this is what its own apps call
    /// Delete, and for one they only follow it is Remove from library. Either
    /// modify permission will do; Spotify refuses the wrong one.
    pub async fn delete_playlist(&self, playlist_id: &str) -> Result<()> {
        let playlist = PlaylistId::from_id(playlist_id)?;
        self.gated(async {
            let authorized = self
                .client
                .token
                .lock()
                .await
                .map_err(|_| anyhow!("could not lock Spotify token state"))?
                .as_ref()
                .is_some_and(|token| {
                    token.scopes.contains("user-library-modify")
                        && token.scopes.contains("user-follow-modify")
                        && (token.scopes.contains("playlist-modify-private")
                            || token.scopes.contains("playlist-modify-public"))
                });
            if !authorized {
                bail!(
                    "To delete playlists, sign out of Sonder and sign in again to grant playlist editing permission"
                );
            }
            self.client
                .library_remove([LibraryId::Playlist(playlist)])
                .await
                .context("could not delete the playlist")?;
            Ok(())
        })
        .await
    }

    /// A click-driven, idempotent library write behind the existing token and
    /// rate-limit gate. Older sessions need consent for this additional scope.
    pub async fn set_track_liked(&self, source_id: &str, liked: bool) -> Result<()> {
        let id = TrackId::from_id(source_id)?;
        self.gated(async {
            let authorized = self.client.token.lock().await
                .map_err(|_| anyhow!("could not lock Spotify token state"))?
                .as_ref().is_some_and(|token| token.scopes.contains("user-library-modify"));
            if !authorized {
                bail!("To change Spotify Liked Songs, sign out of Sonder and sign in again to grant library editing permission");
            }
            if liked {
                self.client.library_add([LibraryId::Track(id)]).await?;
            } else {
                self.client.library_remove([LibraryId::Track(id)]).await?;
            }
            Ok(())
        }).await
    }

    /// The rest of the liked collection after its first page, one page at a
    /// time. Each page takes a paced slot, so even a very large library is a
    /// slow trickle, not a burst. The first page is the one already read to
    /// probe for changes, so it is not asked for twice.
    pub async fn liked_tracks_rest(&self, head: Head<Track>) -> Result<Vec<Track>> {
        let mut tracks = head.items;
        let mut offset = head.raw;
        if offset >= head.total {
            return Ok(tracks);
        }
        self.gated(async {
            loop {
                self.pace().await;
                let page = self
                    .client
                    .current_user_saved_tracks_manual(None, Some(HEAD_PAGE_SIZE), Some(offset))
                    .await?;
                let count = u32::try_from(page.items.len()).unwrap_or(u32::MAX);
                for saved in page.items {
                    if let Some(track) = convert_saved_track(saved)? {
                        tracks.push(track);
                    }
                }
                if page.next.is_none() || count == 0 {
                    return Ok(tracks);
                }
                offset = offset.saturating_add(count);
            }
        })
        .await
    }

    /// First page of the liked collection plus Spotify's total, for change
    /// detection before committing to a full walk.
    pub async fn liked_tracks_head(&self) -> Result<Head<Track>> {
        self.gated(async {
            let page = self
                .client
                .current_user_saved_tracks_manual(None, Some(HEAD_PAGE_SIZE), Some(0))
                .await?;
            let total = page.total;
            let raw = u32::try_from(page.items.len()).unwrap_or(u32::MAX);
            let items = page
                .items
                .into_iter()
                .filter_map(|saved| convert_saved_track(saved).transpose())
                .collect::<Result<Vec<_>>>()?;
            Ok(Head { items, total, raw })
        })
        .await
    }

    pub async fn profile(&self) -> Result<UserProfile> {
        self.gated(async {
            let profile = self.client.current_user().await?;
            Ok(UserProfile {
                display_name: profile
                    .display_name
                    .unwrap_or_else(|| profile.id.id().to_owned())
                    .into(),
                artwork_url: profile
                    .images
                    .and_then(|images| images.into_iter().next())
                    .map(|image| image.url),
                id: profile.id.id().to_owned(),
            })
        })
        .await
    }

    /// The rest of the playlist list after its first page, which was already
    /// read to probe for changes.
    pub async fn playlists_rest(&self, head: Head<(Playlist, String)>) -> Result<Vec<Playlist>> {
        let mut playlists: Vec<Playlist> = head
            .items
            .into_iter()
            .map(|(playlist, _)| playlist)
            .collect();
        let mut offset = head.raw;
        if offset >= head.total {
            return Ok(playlists);
        }
        self.gated(async {
            loop {
                self.pace().await;
                let page = self
                    .client
                    .current_user_playlists_manual(Some(HEAD_PAGE_SIZE), Some(offset))
                    .await?;
                let count = u32::try_from(page.items.len()).unwrap_or(u32::MAX);
                playlists.extend(page.items.into_iter().map(convert_playlist));
                if page.next.is_none() || count == 0 {
                    return Ok(playlists);
                }
                offset = offset.saturating_add(count);
            }
        })
        .await
    }

    /// First page of the playlist list plus Spotify's total, for change
    /// detection before committing to a full walk. Each playlist comes with
    /// its snapshot_id, which Spotify changes on every playlist edit, so
    /// in-playlist changes are visible without fetching any tracks.
    pub async fn playlists_head(&self) -> Result<Head<(Playlist, String)>> {
        self.gated(async {
            let page = self
                .client
                .current_user_playlists_manual(Some(HEAD_PAGE_SIZE), Some(0))
                .await?;
            let total = page.total;
            let raw = u32::try_from(page.items.len()).unwrap_or(u32::MAX);
            let items = page
                .items
                .into_iter()
                .map(|playlist| {
                    let snapshot = playlist.snapshot_id.clone();
                    (convert_playlist(playlist), snapshot)
                })
                .collect();
            Ok(Head { items, total, raw })
        })
        .await
    }

    pub async fn playlist_tracks_page(
        &self,
        source_id: &str,
        offset: u32,
    ) -> Result<crate::model::PlaylistTrackPage> {
        let playlist_id = PlaylistId::from_id(source_id)?;
        self.gated(async {
            let page = self
                .client
                .playlist_items_manual(
                    playlist_id,
                    None,
                    None,
                    Some(PLAYLIST_PAGE_LIMIT),
                    Some(offset),
                )
                .await
                .map_err(playlist_request_error)?;
            let next_offset = page
                .next
                .as_ref()
                .map(|_| page.offset.saturating_add(page.items.len() as u32));
            let total = page.total;
            let mut tracks = Vec::with_capacity(page.items.len());
            let mut source_offsets = Vec::with_capacity(page.items.len());
            for (index, item) in page.items.into_iter().enumerate() {
                if item.is_local {
                    continue;
                }
                if let Some(PlayableItem::Track(track)) = item.item
                    && track.id.is_some()
                {
                    let track = convert_track(track)?;
                    if track.is_displayable() {
                        source_offsets.push(offset.saturating_add(index as u32));
                        tracks.push(track);
                    }
                }
            }
            Ok(crate::model::PlaylistTrackPage {
                tracks,
                source_offsets,
                next_offset: next_offset.filter(|next| *next > offset),
                total,
            })
        })
        .await
    }

    /// `ranked` is the artist's popular songs when the playback session
    /// already supplied them in Spotify's own order; without it the Web API
    /// and then a search are the fallbacks, and neither matches what
    /// Spotify's apps show.
    pub async fn artist(
        &self,
        source_id: &str,
        ranked: Option<Vec<Track>>,
    ) -> Result<(Artist, Vec<Track>, crate::model::ArtistAlbumPage)> {
        self.gated(self.artist_request(source_id, ranked)).await
    }

    async fn artist_request(
        &self,
        source_id: &str,
        ranked: Option<Vec<Track>>,
    ) -> Result<(Artist, Vec<Track>, crate::model::ArtistAlbumPage)> {
        let artist_id = ArtistId::from_id(source_id)?;
        // Two independent requests, asked together.
        let (artist, albums) = futures::try_join!(
            async {
                self.client
                    .artist(artist_id.as_ref())
                    .await
                    .context("could not load Spotify artist metadata")
            },
            self.artist_albums_request(artist_id.as_ref(), 0),
        )?;
        let picture_url = largest_artwork_url(&artist.images);
        let mut artist = convert_artist(artist);
        artist.picture_url = picture_url;
        if artist.artwork_url.is_none() {
            artist.artwork_url = albums
                .albums
                .iter()
                .find_map(|album| album.artwork_url.clone());
        }
        if let Some(tracks) = ranked.filter(|tracks| !tracks.is_empty()) {
            return Ok((artist, tracks, albums));
        }
        let tracks = self.artist_popular_tracks(artist_id, &artist).await?;
        Ok((artist, tracks, albums))
    }

    pub async fn artist_albums_page(
        &self,
        source_id: &str,
        offset: u32,
    ) -> Result<crate::model::ArtistAlbumPage> {
        let id = ArtistId::from_id(source_id)?;
        self.gated(self.artist_albums_request(id, offset)).await
    }

    async fn artist_albums_request(
        &self,
        id: ArtistId<'_>,
        offset: u32,
    ) -> Result<crate::model::ArtistAlbumPage> {
        let page = self
            .client
            .artist_albums_manual(
                id,
                [AlbumType::Album, AlbumType::Single, AlbumType::Compilation],
                None,
                Some(10),
                Some(offset),
            )
            .await
            .context("could not load Spotify artist albums")?;
        anyhow::ensure!(
            page.offset == offset,
            "Spotify returned an unexpected artist-album offset"
        );
        let next_offset = if page.next.is_some() {
            let count = u32::try_from(page.items.len())?;
            let next = offset
                .checked_add(count)
                .context("artist-album offset overflow")?;
            anyhow::ensure!(
                next > offset,
                "Spotify returned a non-advancing artist-album page"
            );
            Some(next)
        } else {
            None
        };
        Ok(crate::model::ArtistAlbumPage {
            albums: page
                .items
                .into_iter()
                .filter_map(convert_simplified_album)
                .collect(),
            next_offset,
            total: page.total,
        })
    }

    async fn artist_popular_tracks(&self, id: ArtistId<'_>, artist: &Artist) -> Result<Vec<Track>> {
        if !self.top_tracks_unavailable.load(Ordering::Relaxed) {
            // Still available to eligible older/extended-quota applications.
            // New Development Mode applications receive 403/404: probe once
            // per session, then reuse the existing search fallback without
            // repeatedly spending requests on a forbidden endpoint.
            #[allow(deprecated)]
            let result = self.client.artist_top_tracks(id.as_ref(), None).await;
            match result {
                Ok(tracks) => {
                    return tracks
                        .into_iter()
                        .map(convert_track)
                        .filter_map(|track| match track {
                            Ok(track) if track.is_displayable() => Some(Ok(track)),
                            Ok(_) => None,
                            Err(error) => Some(Err(error)),
                        })
                        .collect();
                }
                Err(error) if top_tracks_access_denied(&error) => {
                    self.top_tracks_unavailable.store(true, Ordering::Relaxed);
                    log::info!(
                        "Spotify top tracks unavailable for this application; using artist search"
                    );
                }
                Err(error) => return Err(error).context("could not load Spotify popular tracks"),
            }
        }
        let query = format!("artist:\"{}\"", artist.name.replace('"', ""));
        Ok(self
            .search_tracks(&query)
            .await?
            .into_iter()
            .filter(|track| {
                track
                    .artists
                    .iter()
                    .any(|candidate| candidate.source_id.as_deref() == Some(id.id()))
            })
            .collect())
    }

    pub async fn album(&self, source_id: &str) -> Result<(Album, Vec<Track>)> {
        let album_id = AlbumId::from_id(source_id)?;
        self.gated(self.album_request(album_id)).await
    }

    /// One page of the albums saved to the library, newest first.
    pub async fn saved_albums(&self, offset: u32) -> Result<crate::model::SavedAlbumPage> {
        if !self.has_scope("user-library-read").await? {
            return Ok(crate::model::SavedAlbumPage {
                permission_missing: true,
                ..Default::default()
            });
        }
        self.gated(async {
            let page: LenientSavedAlbums = self
                .lenient_get(
                    &format!("me/albums?limit={LIBRARY_PAGE}&offset={offset}"),
                    "could not load the saved albums",
                )
                .await?;
            let read = page.items.len() as u32;
            Ok(crate::model::SavedAlbumPage {
                next_offset: page.next.filter(|_| read > 0).map(|_| offset + read),
                albums: page
                    .items
                    .into_iter()
                    .filter_map(|item| convert_saved_album(item.album?))
                    .collect(),
                permission_missing: false,
            })
        })
        .await
    }

    /// One page of followed artists, starting after the artist `after`.
    pub async fn followed_artist_page(
        &self,
        after: Option<String>,
    ) -> Result<crate::model::FollowedArtistPage> {
        if !self.has_scope("user-follow-read").await? {
            return Ok(crate::model::FollowedArtistPage {
                permission_missing: true,
                ..Default::default()
            });
        }
        let mut path = format!("me/following?type=artist&limit={LIBRARY_PAGE}");
        if let Some(after) = &after {
            // Checked, so it cannot add to the address.
            path.push_str("&after=");
            path.push_str(ArtistId::from_id(after.as_str())?.id());
        }
        self.gated(async {
            let page: LenientFollowing = self
                .lenient_get(&path, "could not load followed artists")
                .await?;
            let next_after = page
                .artists
                .next
                .and_then(|_| page.artists.cursors.and_then(|cursors| cursors.after));
            Ok(crate::model::FollowedArtistPage {
                artists: page
                    .artists
                    .items
                    .into_iter()
                    .filter_map(convert_followed_artist)
                    .collect(),
                next_after,
                permission_missing: false,
            })
        })
        .await
    }

    /// A Web API read into a shape that asks only for what Sonder uses, so a
    /// field Spotify drops does not fail the page. Call inside `gated`.
    async fn lenient_get<T: serde::de::DeserializeOwned>(
        &self,
        path: &str,
        operation: &'static str,
    ) -> Result<T> {
        let token = self
            .client
            .token
            .lock()
            .await
            .map_err(|_| anyhow!("could not lock Spotify token state"))?
            .as_ref()
            .map(|token| token.access_token.clone())
            .ok_or(NotAuthorized)?;
        let response = reqwest::Client::new()
            .get(format!("{}{path}", self.client.config.api_base_url))
            .bearer_auth(token)
            .send()
            .await
            .context(operation)?;
        let status = response.status().as_u16();
        if status != 200 {
            let retry_after = response
                .headers()
                .get("retry-after")
                .and_then(|value| value.to_str().ok())
                .and_then(|seconds| seconds.parse().ok())
                .map(Duration::from_secs);
            return Err(StatusFailure {
                status,
                retry_after,
            }
            .into());
        }
        let body = response.bytes().await?;
        serde_json::from_slice(&body).context(operation)
    }

    /// The album as Spotify sends it today. rspotify's `FullAlbum` insists on
    /// fields Spotify has dropped (`genres`, `copyrights`, `external_ids`), so
    /// one missing key failed the whole page; this reads only what the page uses.
    async fn lenient_album(&self, album_id: AlbumId<'_>) -> Result<LenientAlbum> {
        let token = self
            .client
            .token
            .lock()
            .await
            .map_err(|_| anyhow!("could not lock Spotify token state"))?
            .as_ref()
            .map(|token| token.access_token.clone())
            .ok_or(NotAuthorized)?;
        let url = format!(
            "{}albums/{}",
            self.client.config.api_base_url,
            album_id.id()
        );
        let response = reqwest::Client::new()
            .get(url)
            .bearer_auth(token)
            .send()
            .await
            .context("could not load the Spotify album")?;
        let status = response.status().as_u16();
        if status != 200 {
            let retry_after = response
                .headers()
                .get("retry-after")
                .and_then(|value| value.to_str().ok())
                .and_then(|seconds| seconds.parse().ok())
                .map(Duration::from_secs);
            return Err(StatusFailure {
                status,
                retry_after,
            }
            .into());
        }
        let body = response.bytes().await?;
        Ok(serde_json::from_slice(&body)?)
    }

    async fn album_request(&self, album_id: AlbumId<'_>) -> Result<(Album, Vec<Track>)> {
        let album = self.lenient_album(album_id.as_ref()).await?;
        let album_model = convert_full_album(&album);
        let album_ref = album_ref_from_full(&album);
        // The album already carries its first tracks; only the rest are asked
        // for, from where they stop.
        let total = album.tracks.total as usize;
        let mut tracks = album.tracks.items;
        while tracks.len() < total {
            self.pace().await;
            let offset = u32::try_from(tracks.len()).unwrap_or(u32::MAX);
            let page = self
                .client
                .album_track_manual(album_id.as_ref(), None, Some(50), Some(offset))
                .await?;
            if page.items.is_empty() {
                break;
            }
            tracks.extend(page.items);
        }
        let tracks = tracks
            .into_iter()
            .map(|track| convert_simplified_track(track, album_ref.clone()))
            .filter(|track| track.as_ref().is_ok_and(Track::is_displayable))
            .collect::<Result<Vec<_>>>()?;
        Ok((album_model, tracks))
    }

    /// Resolves URIs one track at a time; Spotify removed the batch tracks
    /// endpoint in March 2026. Lookups overlap a few at a time and a missing
    /// track is skipped. A 429 trips the gate and returns what
    /// resolved so far: a radio that starts with 29 of 30 tracks beats none,
    /// and the favorites repair keeps its partial progress. Auth failure is
    /// fatal: nothing later can succeed.
    pub async fn resolve_track_uris(&self, uris: &[String]) -> Result<Vec<Track>> {
        self.resolve_tracks(uris, None, RESOLVE_CONCURRENCY).await
    }

    /// Like [`Self::resolve_track_uris`], but asks Spotify for the listener's own
    /// market so tracks that cannot play there are skipped. Spotify only
    /// reports playability when a market is given.
    pub async fn resolve_playable_track_uris(&self, uris: &[String]) -> Result<Vec<Track>> {
        self.resolve_tracks(uris, Some(Market::FromToken), RESOLVE_CONCURRENCY)
            .await
    }

    /// The same, with more lookups in flight at once: for a page the listener
    /// is waiting on, such as a playlist opened from the session.
    pub async fn resolve_playable_track_uris_wide(&self, uris: &[String]) -> Result<Vec<Track>> {
        self.resolve_tracks(uris, Some(Market::FromToken), RESOLVE_CONCURRENCY_WIDE)
            .await
    }

    async fn resolve_tracks(
        &self,
        uris: &[String],
        market: Option<Market>,
        concurrency: usize,
    ) -> Result<Vec<Track>> {
        self.gated(self.resolve_tracks_ungated(uris, market, concurrency))
            .await
    }

    async fn resolve_tracks_ungated(
        &self,
        uris: &[String],
        market: Option<Market>,
        concurrency: usize,
    ) -> Result<Vec<Track>> {
        let ids: Vec<TrackId<'static>> = uris
            .iter()
            .filter_map(|uri| TrackId::from_uri(uri).ok())
            .map(TrackId::into_static)
            .collect();
        let mut tracks = Vec::with_capacity(ids.len());
        'batches: for batch in ids.chunks(concurrency) {
            let lookups = batch.iter().map(|id| self.client.track(id.clone(), market));
            for result in futures::future::join_all(lookups).await {
                let track = match result {
                    Ok(track) => track,
                    Err(error) => {
                        let error = anyhow::Error::from(error);
                        match classify_error(&error) {
                            ErrorKind::RateLimited { retry_after } => {
                                self.gate.trip(retry_after);
                                break 'batches;
                            }
                            ErrorKind::AuthExpired => return Err(error),
                            _ => continue,
                        }
                    }
                };
                if track.is_local || track.is_playable == Some(false) || track.id.is_none() {
                    continue;
                }
                let track = convert_track(track)?;
                if track.is_displayable() {
                    tracks.push(track);
                }
            }
        }
        Ok(tracks)
    }

    /// Runs one Web API request behind the rate-limit gate: fail fast while
    /// a cooldown is open, trip it on a fresh 429, clear it on success. The
    /// token refresh runs inside the match, so its 429s trip the gate too.
    async fn gated<T>(&self, request: impl std::future::Future<Output = Result<T>>) -> Result<T> {
        self.gate.check()?;
        self.pacer.acquire().await;
        let result = match self.refresh_if_needed().await {
            Ok(()) => request.await,
            Err(error) => Err(error),
        };
        match &result {
            Ok(_) => self.gate.reset(),
            Err(error) => {
                if let ErrorKind::RateLimited { retry_after } = classify_error(error) {
                    self.gate.trip(retry_after);
                }
            }
        }
        result
    }

    /// Waits for a slot before an extra request inside one `gated` call; the
    /// call's own first request is already paced.
    async fn pace(&self) {
        self.pacer.acquire().await;
    }

    /// A current Web API access token, for the one private read that carries
    /// it alongside the playback session's own.
    pub async fn access_token(&self) -> Result<String> {
        // A live token costs nothing, so it must not wait for a pacer slot or
        // fail because the Web API is cooling down: the private reads that
        // carry it do not use the Web API's limit.
        if let Some(token) = self.live_access_token().await {
            return Ok(token);
        }
        self.gated(async {
            self.client
                .token
                .lock()
                .await
                .map_err(|_| anyhow!("could not lock Spotify token state"))?
                .as_ref()
                .map(|token| token.access_token.clone())
                .ok_or_else(|| NotAuthorized.into())
        })
        .await
    }

    /// The access token when it is still good, read without touching the
    /// network, the pacer or the rate-limit gate.
    async fn live_access_token(&self) -> Option<String> {
        self.client
            .token
            .lock()
            .await
            .ok()?
            .as_ref()
            .filter(|token| !token.is_expired())
            .map(|token| token.access_token.clone())
    }

    async fn refresh_if_needed(&self) -> Result<()> {
        // Almost every call finds a live token: no need to queue for the lock.
        if self.live_access_token().await.is_some() {
            return Ok(());
        }
        let _refresh_guard = self.refresh_lock.lock().await;
        let previous = self
            .client
            .token
            .lock()
            .await
            .map_err(|_| anyhow!("could not lock Spotify token state"))?
            .clone();
        let Some(previous) = previous else {
            return Err(NotAuthorized.into());
        };
        if !previous.is_expired() {
            return Ok(());
        }

        let mut refreshed = timeout(TOKEN_REQUEST_TIMEOUT, self.client.refetch_token())
            .await
            .context("Spotify token refresh timed out")??
            .context("Spotify did not return a refreshed token")?;
        if refreshed.refresh_token.is_none() {
            refreshed.refresh_token = previous.refresh_token;
        }
        if refreshed.scopes.is_empty() {
            refreshed.scopes = previous.scopes;
        }
        let token_to_save = refreshed.clone();
        credential_worker::run(move || TokenVault::save(&token_to_save)).await?;
        *self
            .client
            .token
            .lock()
            .await
            .map_err(|_| anyhow!("could not lock Spotify token state"))? = Some(refreshed);
        Ok(())
    }
}

fn convert_track(track: FullTrack) -> Result<Track> {
    let id = track.id.context("Spotify track has no ID")?;
    let source_id = id.id().to_owned();
    let duration_ms = u32::try_from(track.duration.num_milliseconds())
        .context("Spotify returned an invalid track duration")?;
    let artists = track
        .artists
        .into_iter()
        .map(convert_artist_ref)
        .collect::<Vec<_>>();
    let album_ref = AlbumRef {
        name: track.album.name.into(),
        source_id: track.album.id.as_ref().map(|id| id.id().to_owned()),
        spotify_uri: track.album.id.as_ref().map(Id::uri),
        artwork_url: artwork_url(&track.album.images),
    };
    Ok(Track {
        provider: Provider::Spotify,
        source_id,
        spotify_uri: Some(id.uri()),
        isrc: track.external_ids.get("isrc").cloned(),
        title: track.name.into(),
        artist: joined_artist_names(&artists),
        artists,
        album: album_ref.name.clone(),
        album_ref: Some(album_ref),
        duration_ms,
        artwork_url: artwork_url(&track.album.images),
    })
}

fn convert_simplified_track(track: SimplifiedTrack, album: AlbumRef) -> Result<Track> {
    let id = track.id.context("Spotify track has no ID")?;
    let duration_ms = u32::try_from(track.duration.num_milliseconds())
        .context("Spotify returned an invalid track duration")?;
    let artists = track
        .artists
        .into_iter()
        .map(convert_artist_ref)
        .collect::<Vec<_>>();
    Ok(Track {
        provider: Provider::Spotify,
        source_id: id.id().to_owned(),
        spotify_uri: Some(id.uri()),
        isrc: None,
        title: track.name.into(),
        artist: joined_artist_names(&artists),
        artists,
        album: album.name.clone(),
        album_ref: Some(album.clone()),
        duration_ms,
        artwork_url: album.artwork_url,
    })
}

fn joined_artist_names(artists: &[ArtistRef]) -> SharedString {
    artists
        .iter()
        .map(|artist| artist.name.as_str())
        .collect::<Vec<_>>()
        .join(", ")
        .into()
}

/// Moves results by artists the listener plays most ahead of the rest, keeping
/// each group in Spotify's order.
fn favour_known_artists(
    results: &mut crate::model::CatalogSearchResults,
    known: &std::collections::HashSet<String>,
) {
    if known.is_empty() {
        return;
    }
    let is_known = |artists: &[ArtistRef]| {
        artists.iter().any(|artist| {
            artist
                .source_id
                .as_ref()
                .is_some_and(|id| known.contains(id))
        })
    };
    results
        .artists
        .sort_by_key(|artist| !known.contains(&artist.source_id));
    results
        .tracks
        .sort_by_key(|track| !is_known(&track.artists));
    results
        .albums
        .sort_by_key(|album| !is_known(&album.artists));
}

/// The date `days` ago as `YYYY-MM-DD` (UTC), for comparing with release dates.
pub(crate) fn release_cutoff(days: u64) -> String {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_secs());
    civil_date(now / 86_400 - days.min(now / 86_400))
}

/// Days since 1970-01-01 as `YYYY-MM-DD` (Howard Hinnant's civil-from-days).
fn civil_date(days: u64) -> String {
    let z = days as i64 + 719_468;
    let era = z.div_euclid(146_097);
    let day_of_era = z.rem_euclid(146_097);
    let year_of_era =
        (day_of_era - day_of_era / 1_460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_index = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * month_index + 2) / 5 + 1;
    let month = if month_index < 10 {
        month_index + 3
    } else {
        month_index - 9
    };
    let year = year_of_era + era * 400 + i64::from(month <= 2);
    format!("{year:04}-{month:02}-{day:02}")
}

fn convert_artist_ref(artist: SimplifiedArtist) -> ArtistRef {
    let (source_id, spotify_uri) = artist.id.map_or((None, None), |id| {
        (Some(id.id().to_owned()), Some(id.uri()))
    });
    ArtistRef {
        name: artist.name.into(),
        source_id,
        spotify_uri,
    }
}

fn convert_artist(artist: FullArtist) -> Artist {
    Artist {
        provider: Provider::Spotify,
        source_id: artist.id.id().to_owned(),
        spotify_uri: Some(artist.id.uri()),
        name: artist.name.into(),
        artwork_url: artwork_url(&artist.images),
        picture_url: None,
        // Spotify may stop sending genres; the page hides the chips when empty.
        #[allow(deprecated)]
        genres: artist.genres,
    }
}

fn convert_saved_album(album: LenientLibraryAlbum) -> Option<Album> {
    let id = album.id.filter(|id| !id.is_empty())?;
    Some(Album {
        provider: Provider::Spotify,
        spotify_uri: Some(format!("spotify:album:{id}")),
        source_id: id,
        name: album.name.into(),
        artists: album
            .artists
            .into_iter()
            .map(|artist| ArtistRef {
                name: artist.name.into(),
                spotify_uri: artist.id.as_ref().map(|id| format!("spotify:artist:{id}")),
                source_id: artist.id,
            })
            .collect(),
        release_date: album.release_date,
        artwork_url: artwork_url(&album.images),
        track_count: album.total_tracks,
    })
}

fn convert_followed_artist(artist: LenientLibraryArtist) -> Option<Artist> {
    let id = artist.id.filter(|id| !id.is_empty())?;
    Some(Artist {
        provider: Provider::Spotify,
        spotify_uri: Some(format!("spotify:artist:{id}")),
        source_id: id,
        name: artist.name.into(),
        artwork_url: artwork_url(&artist.images),
        picture_url: None,
        genres: Vec::new(),
    })
}

fn convert_simplified_album(album: SimplifiedAlbum) -> Option<Album> {
    let id = album.id?;
    Some(Album {
        provider: Provider::Spotify,
        source_id: id.id().to_owned(),
        spotify_uri: Some(id.uri()),
        name: album.name.into(),
        artists: album.artists.into_iter().map(convert_artist_ref).collect(),
        release_date: album.release_date,
        artwork_url: artwork_url(&album.images),
        track_count: None,
    })
}

fn convert_full_album(album: &LenientAlbum) -> Album {
    Album {
        provider: Provider::Spotify,
        source_id: album.id.id().to_owned(),
        spotify_uri: Some(album.id.uri()),
        name: SharedString::from(&album.name),
        artists: album
            .artists
            .iter()
            .cloned()
            .map(convert_artist_ref)
            .collect(),
        release_date: Some(album.release_date.clone()),
        artwork_url: artwork_url(&album.images),
        track_count: Some(album.tracks.total),
    }
}

fn album_ref_from_full(album: &LenientAlbum) -> AlbumRef {
    AlbumRef {
        name: SharedString::from(&album.name),
        source_id: Some(album.id.id().to_owned()),
        spotify_uri: Some(album.id.uri()),
        artwork_url: artwork_url(&album.images),
    }
}

fn artwork_url(images: &[Image]) -> Option<String> {
    const TARGET_ARTWORK_SIZE: u32 = 300;

    let image_size = |image: &Image| image.width.or(image.height);
    images
        .iter()
        .filter_map(|image| image_size(image).map(|size| (image, size)))
        .filter(|(_, size)| *size >= TARGET_ARTWORK_SIZE)
        .min_by_key(|(_, size)| *size)
        .map(|(image, _)| image)
        .or_else(|| {
            images
                .iter()
                .filter_map(|image| image_size(image).map(|size| (image, size)))
                .max_by_key(|(_, size)| *size)
                .map(|(image, _)| image)
        })
        .or_else(|| images.iter().find(|image| image_size(image).is_none()))
        .map(|image| image.url.clone())
}

/// The biggest of `images`, where [`artwork_url`] picks one sized for a list.
fn largest_artwork_url(images: &[Image]) -> Option<String> {
    images
        .iter()
        .max_by_key(|image| image.width.or(image.height))
        .map(|image| image.url.clone())
}

fn convert_playlist(playlist: SimplifiedPlaylist) -> Playlist {
    Playlist {
        provider: Provider::Spotify,
        source_id: playlist.id.id().to_owned(),
        name: playlist.name.into(),
        owner: playlist
            .owner
            .display_name
            .map_or_else(|| SharedString::new_static("Spotify"), SharedString::from),
        track_count: playlist.items.total,
        artwork_url: artwork_url(&playlist.images),
    }
}

struct TokenVault;

impl TokenVault {
    fn entry() -> Result<Entry> {
        Entry::new(KEYCHAIN_SERVICE, KEYCHAIN_ACCOUNT).map_err(Into::into)
    }

    fn load() -> Result<Option<Token>> {
        match Self::entry()?.get_password() {
            Ok(json) if json == LOGGED_OUT_CREDENTIAL => Ok(None),
            Ok(json) => Ok(Some(serde_json::from_str(&json)?)),
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(error) => Err(anyhow!(error)),
        }
    }

    fn save(token: &Token) -> Result<()> {
        let mut token = token.clone();
        if token.refresh_token.is_none() {
            token.refresh_token = Self::load()?.and_then(|token| token.refresh_token);
        }
        Self::entry()?
            .set_password(&serde_json::to_string(&token)?)
            .map_err(Into::into)
    }

    fn delete() -> Result<()> {
        match Self::entry()?.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(delete_error) => Self::entry()?
                .set_password(LOGGED_OUT_CREDENTIAL)
                .with_context(|| format!("could not invalidate credential after {delete_error}")),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{
        ClientIdSource, Duration, ErrorKind, NotAuthorized, PACE_BURST, PACE_INTERVAL, Pacer,
        RateLimitGate, anyhow, artwork_url, classify_error, resolve_configuration, valid_client_id,
    };
    use rspotify::model::Image;

    #[tokio::test]
    async fn likes_use_the_current_library_api_and_old_scopes_make_no_write() {
        use super::*;
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let client = AuthCodePkceSpotify::with_config(
            Credentials::new_pkce("test"),
            OAuth::default(),
            Config {
                api_base_url: format!("http://{address}/v1/"),
                token_refreshing: false,
                ..Default::default()
            },
        );
        *client.token.lock().await.unwrap() = Some(Token {
            access_token: "test-token".into(),
            expires_at: Some("2050-01-01T00:00:00Z".parse().unwrap()),
            scopes: scopes!("user-library-read"),
            ..Default::default()
        });
        let spotify = Spotify {
            client,
            refresh_lock: Arc::new(tokio::sync::Mutex::new(())),
            gate: Arc::new(RateLimitGate::default()),
            pacer: Arc::new(Pacer::new()),
            top_artists: Arc::default(),
            search_cache: Arc::default(),
            top_tracks_unavailable: Arc::new(AtomicBool::new(false)),
        };
        let id = "7a3LWj5xSFhFRYmztS8wgK";
        let error = spotify.set_track_liked(id, true).await.unwrap_err();
        assert!(error.to_string().contains("sign out"));
        assert!(
            timeout(Duration::from_millis(20), listener.accept())
                .await
                .is_err()
        );
        spotify
            .client
            .token
            .lock()
            .await
            .unwrap()
            .as_mut()
            .unwrap()
            .scopes
            .insert("user-library-modify".into());
        let server = tokio::spawn(async move {
            for method in ["PUT", "DELETE"] {
                let (mut socket, _) = listener.accept().await.unwrap();
                let mut bytes = vec![0; 4096];
                let count = socket.read(&mut bytes).await.unwrap();
                let request = String::from_utf8_lossy(&bytes[..count]);
                assert!(request.starts_with(&format!(
                    "{method} /v1/me/library?uris=spotify%3Atrack%3A{id}"
                )));
                socket
                    .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
                    .await
                    .unwrap();
            }
        });
        timeout(Duration::from_secs(5), async {
            spotify.set_track_liked(id, true).await.unwrap();
            spotify.set_track_liked(id, false).await.unwrap();
            server.await.unwrap();
        })
        .await
        .unwrap();
    }

    async fn test_client(address: std::net::SocketAddr) -> super::Spotify {
        use super::*;
        let client = AuthCodePkceSpotify::with_config(
            Credentials::new_pkce("test"),
            OAuth::default(),
            Config {
                api_base_url: format!("http://{address}/v1/"),
                token_refreshing: false,
                ..Default::default()
            },
        );
        *client.token.lock().await.unwrap() = Some(Token {
            access_token: "test-token".into(),
            expires_at: Some("2050-01-01T00:00:00Z".parse().unwrap()),
            ..Default::default()
        });
        Spotify {
            client,
            refresh_lock: Arc::default(),
            gate: Arc::default(),
            pacer: Arc::new(Pacer::new()),
            top_artists: Arc::default(),
            search_cache: Arc::default(),
            top_tracks_unavailable: Arc::default(),
        }
    }

    /// Serves each `(request start, body)` in turn, returning every full
    /// request it saw (headers and body).
    async fn serve_once_each(
        listener: tokio::net::TcpListener,
        answers: Vec<(&'static str, String)>,
    ) -> Vec<String> {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let mut seen = Vec::new();
        for (expected, body) in answers {
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut bytes = Vec::new();
            let mut chunk = [0; 8192];
            let (head_end, length) = loop {
                let count = socket.read(&mut chunk).await.unwrap();
                bytes.extend_from_slice(&chunk[..count]);
                let text = String::from_utf8_lossy(&bytes).into_owned();
                if let Some(end) = text.find("\r\n\r\n") {
                    let length = text[..end]
                        .lines()
                        .find_map(|line| {
                            line.to_ascii_lowercase()
                                .strip_prefix("content-length:")
                                .and_then(|value| value.trim().parse::<usize>().ok())
                        })
                        .unwrap_or(0);
                    break (end + 4, length);
                }
            };
            while bytes.len() < head_end + length {
                let count = socket.read(&mut chunk).await.unwrap();
                bytes.extend_from_slice(&chunk[..count]);
            }
            let request = String::from_utf8_lossy(&bytes).into_owned();
            assert!(request.starts_with(expected), "{request}");
            socket
                .write_all(
                    format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                        body.len()
                    )
                    .as_bytes(),
                )
                .await
                .unwrap();
            seen.push(request);
        }
        seen
    }

    #[tokio::test]
    async fn followed_artists_are_read_only_with_their_permission_and_a_refusal_is_quiet() {
        use super::*;
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let spotify = test_client(listener.local_addr().unwrap()).await;
        // Without the permission nothing is asked.
        assert!(spotify.followed_artists().await.unwrap().is_empty());
        assert!(
            timeout(Duration::from_millis(20), listener.accept())
                .await
                .is_err()
        );
        spotify
            .client
            .token
            .lock()
            .await
            .unwrap()
            .as_mut()
            .unwrap()
            .scopes
            .insert("user-follow-read".into());
        let artist = serde_json::json!({
            "external_urls": {}, "href": "", "id": "4Z8W4fKeB5YxbusRsdQVPb",
            "images": [], "name": "Radiohead", "type": "artist", "uri": "spotify:artist:4Z8W4fKeB5YxbusRsdQVPb"
        });
        let body = serde_json::json!({"artists": {
            "href": "", "items": [artist], "limit": 30, "next": null,
            "cursors": null, "total": 1
        }})
        .to_string();
        let server = tokio::spawn(serve_once_each(
            listener,
            vec![("GET /v1/me/following?", body)],
        ));
        let followed = spotify.followed_artists().await.unwrap();
        assert_eq!(followed.len(), 1);
        assert_eq!(followed[0].name, "Radiohead");
        let seen = server.await.unwrap();
        assert!(seen[0].contains("type=artist") && seen[0].contains("limit=30"));
    }

    #[tokio::test]
    async fn an_album_without_genres_copyrights_or_ids_still_loads() {
        use super::*;
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let spotify = test_client(listener.local_addr().unwrap()).await;
        let track = serde_json::json!({
            "artists": [{"external_urls": {}, "href": "", "id": "4Z8W4fKeB5YxbusRsdQVPb",
                         "name": "Artist", "type": "artist"}],
            "disc_number": 1, "duration_ms": 1000, "explicit": false,
            "external_urls": {}, "id": "4uLU6hMCjMI75M1A2tKUQC", "is_local": false,
            "name": "Song", "preview_url": null, "track_number": 1
        });
        let body = serde_json::json!({
            "album_type": "album", "id": "4aawyAB9vmqN3uQ7FjRGTy", "name": "Global",
            "artists": [], "images": [], "release_date": "2026-01-01",
            "tracks": {"href": "", "items": [track], "limit": 50, "next": null,
                       "offset": 0, "previous": null, "total": 1}
        })
        .to_string();
        let server = tokio::spawn(serve_once_each(
            listener,
            vec![("GET /v1/albums/4aawyAB9vmqN3uQ7FjRGTy", body)],
        ));
        let (album, tracks) = spotify.album("4aawyAB9vmqN3uQ7FjRGTy").await.unwrap();
        assert_eq!(album.name, "Global");
        assert_eq!(tracks.len(), 1);
        let seen = server.await.unwrap();
        assert!(
            seen[0]
                .to_lowercase()
                .contains("authorization: bearer test-token")
        );
    }

    fn discography_album_json(index: usize) -> serde_json::Value {
        serde_json::json!({"album_type":"album", "artists":[], "external_urls":{}, "id":format!("album{index}"), "images":[], "name":format!("Release {index}"), "release_date":"2026"})
    }

    #[tokio::test]
    async fn artist_album_pages_keep_raw_cursors_order_and_small_requests_without_fetching_the_catalog_upfront()
     {
        use super::*;
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let spotify = test_client(listener.local_addr().unwrap()).await;
        let calls = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let observed = calls.clone();
        let server = tokio::spawn(async move {
            for (offset, range, next) in [
                (0, 0..10, Some("https://api.spotify.com/next")),
                (10, 10..13, None),
            ] {
                let (mut socket, _) = listener.accept().await.unwrap();
                let mut bytes = [0; 4096];
                let count = socket.read(&mut bytes).await.unwrap();
                let request = String::from_utf8_lossy(&bytes[..count]);
                assert!(
                    request.starts_with("GET /v1/artists/drake/albums?"),
                    "{request}"
                );
                assert!(request.contains("limit=10"));
                assert!(request.contains(&format!("offset={offset}")));
                assert!(
                    request.contains("include_groups=album%2Csingle%2Ccompilation"),
                    "{request}"
                );
                observed.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                let items = range
                    .map(|index| {
                        let mut album = discography_album_json(index);
                        if index == 3 {
                            album["id"] = serde_json::Value::Null;
                        }
                        album
                    })
                    .collect::<Vec<_>>();
                let body = serde_json::json!({"href":"", "items":items, "limit":10,"next":next,"offset":offset,"previous":null,"total":13}).to_string();
                socket.write_all(format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).as_bytes()).await.unwrap();
            }
        });
        let first = timeout(
            Duration::from_secs(3),
            spotify.artist_albums_page("drake", 0),
        )
        .await
        .unwrap()
        .unwrap();
        assert_eq!(calls.load(std::sync::atomic::Ordering::SeqCst), 1);
        assert_eq!(first.total, 13);
        assert_eq!(first.albums.len(), 9);
        assert_eq!(first.next_offset, Some(10));
        assert_eq!(first.albums[3].source_id, "album4");
        let last = timeout(
            Duration::from_secs(3),
            spotify.artist_albums_page("drake", first.next_offset.unwrap()),
        )
        .await
        .unwrap()
        .unwrap();
        assert_eq!(
            last.albums
                .iter()
                .map(|a| a.source_id.as_str())
                .collect::<Vec<_>>(),
            ["album10", "album11", "album12"]
        );
        assert_eq!(last.next_offset, None);
        server.await.unwrap();
    }

    #[tokio::test]
    async fn artist_album_paging_rejects_nonadvancing_mismatched_and_overflowing_offsets() {
        use super::*;
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let spotify = test_client(listener.local_addr().unwrap()).await;
        let server = tokio::spawn(async move {
            for (offset, items) in [
                (20, vec![]),
                (0, vec![discography_album_json(1)]),
                (u32::MAX, vec![discography_album_json(1)]),
            ] {
                let (mut socket, _) = listener.accept().await.unwrap();
                let mut bytes = [0; 4096];
                assert!(socket.read(&mut bytes).await.unwrap() > 0);
                let body = serde_json::json!({"href":"", "items":items, "limit":10,"next":"https://api.spotify.com/next","offset":offset,"previous":null,"total":100}).to_string();
                socket.write_all(format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).as_bytes()).await.unwrap();
            }
        });
        for (offset, message) in [
            (20, "non-advancing"),
            (20, "unexpected"),
            (u32::MAX, "overflow"),
        ] {
            let error = timeout(
                Duration::from_secs(3),
                spotify.artist_albums_page("drake", offset),
            )
            .await
            .unwrap()
            .unwrap_err();
            assert!(format!("{error:#}").contains(message), "{error:#}");
        }
        server.await.unwrap();
    }

    #[tokio::test]
    async fn gallery_search_uses_one_combined_request_without_playlists_and_bounds_each_section() {
        use super::*;
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let spotify = test_client(listener.local_addr().unwrap()).await;
        let server = tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut request = [0; 4096];
            let count = socket.read(&mut request).await.unwrap();
            let request = String::from_utf8_lossy(&request[..count]);
            assert!(request.starts_with("GET /v1/search?"));
            assert!(request.contains("type=artist%2Ctrack%2Calbum"), "{request}");
            assert!(!request.contains("playlist"));
            assert!(request.contains("limit=10"));
            let artist = serde_json::json!({"external_urls":{}, "href":"", "id":"artist", "images":[], "name":"Artist"});
            let album = serde_json::json!({"album_type":"album", "artists":[artist.clone()], "external_urls":{}, "id":"album", "images":[], "name":"Album", "release_date":"2026"});
            let track = serde_json::json!({
                "album":album.clone(), "artists":[artist.clone()], "disc_number":1, "duration_ms":120000,
                "explicit":false, "external_ids":{}, "external_urls":{}, "id":"track", "is_local":false,
                "name":"Song", "track_number":1, "type":"track"
            });
            let page = |value| serde_json::json!({"href":"", "items":vec![value;10], "limit":10, "next":null,"offset":0,"previous":null,"total":10});
            let body = serde_json::json!({"artists":page(artist),"albums":page(album),"tracks":page(track)}).to_string();
            socket.write_all(format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).as_bytes()).await.unwrap();
            assert!(
                timeout(Duration::from_millis(30), listener.accept())
                    .await
                    .is_err(),
                "search prefetched a detail page"
            );
        });
        let results = timeout(Duration::from_secs(3), spotify.search_catalog("gla"))
            .await
            .unwrap()
            .unwrap();
        assert_eq!(results.artists.len(), crate::model::SEARCH_ARTIST_LIMIT);
        assert_eq!(results.albums.len(), crate::model::SEARCH_ALBUM_LIMIT);
        assert_eq!(results.tracks.len(), crate::model::SEARCH_TRACK_LIMIT);
        assert_eq!(
            results.albums[0].artists[0].source_id.as_deref(),
            Some("artist")
        );
        server.await.unwrap();
        // The server answered one request and is gone: the same words, however
        // they are cased or padded, come from the saved answer.
        let again = timeout(Duration::from_secs(3), spotify.search_catalog(" GLA "))
            .await
            .unwrap()
            .unwrap();
        assert_eq!(again.tracks.len(), results.tracks.len());
    }

    #[tokio::test]
    async fn popular_uses_spotify_ranking_and_does_not_search_when_available() {
        use super::*;
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let spotify = test_client(listener.local_addr().unwrap()).await;
        let server = tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut request = [0; 4096];
            let count = socket.read(&mut request).await.unwrap();
            assert!(
                String::from_utf8_lossy(&request[..count])
                    .starts_with("GET /v1/artists/artist/top-tracks")
            );
            let track = |id: &str| {
                serde_json::json!({
                    "album": {"album_type":"album", "artists":[], "external_urls":{}, "href":null,
                        "id":"album", "images":[], "name":"Album", "release_date":"2026", "release_date_precision":"year", "type":"album"},
                    "artists":[{"external_urls":{}, "href":null, "id":"artist", "name":"Artist", "type":"artist"}], "disc_number":1, "duration_ms":120000, "explicit":false,
                    "external_ids":{}, "external_urls":{}, "href":null, "id":id, "is_local":false,
                    "name":id, "preview_url":null, "track_number":1, "type":"track"
                })
            };
            let body =
                serde_json::json!({"tracks":[track("0000000000000000000002"), track("0000000000000000000001")]})
                    .to_string();
            socket.write_all(format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).as_bytes()).await.unwrap();
        });
        let artist = Artist {
            picture_url: None,
            genres: Vec::new(),
            provider: Provider::Spotify,
            source_id: "artist".into(),
            name: "Artist".into(),
            spotify_uri: None,
            artwork_url: None,
        };
        let tracks = timeout(
            Duration::from_secs(3),
            spotify.artist_popular_tracks(ArtistId::from_id("artist").unwrap(), &artist),
        )
        .await
        .unwrap()
        .unwrap();
        assert_eq!(
            tracks
                .iter()
                .map(|track| track.source_id.as_str())
                .collect::<Vec<_>>(),
            ["0000000000000000000002", "0000000000000000000001"]
        );
        server.await.unwrap();
    }

    #[tokio::test]
    async fn forbidden_popular_endpoint_is_probed_once_across_clones() {
        use super::*;
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let spotify = test_client(listener.local_addr().unwrap()).await;
        let server = tokio::spawn(async move {
            for index in 0..3 {
                let (mut socket, _) = listener.accept().await.unwrap();
                let mut request = [0; 4096];
                let count = socket.read(&mut request).await.unwrap();
                let request = String::from_utf8_lossy(&request[..count]);
                let (status, body) = if index == 0 {
                    assert!(request.starts_with("GET /v1/artists/artist/top-tracks"));
                    ("403 Forbidden", "{}")
                } else {
                    assert!(request.starts_with("GET /v1/search?"));
                    (
                        "200 OK",
                        r#"{"tracks":{"href":"","items":[],"limit":10,"next":null,"offset":0,"previous":null,"total":0}}"#,
                    )
                };
                socket.write_all(format!("HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).as_bytes()).await.unwrap();
            }
        });
        let artist = Artist {
            picture_url: None,
            genres: Vec::new(),
            provider: Provider::Spotify,
            source_id: "artist".into(),
            name: "Artist".into(),
            spotify_uri: None,
            artwork_url: None,
        };
        timeout(Duration::from_secs(3), async {
            for client in [spotify.clone(), spotify] {
                assert!(
                    client
                        .artist_popular_tracks(ArtistId::from_id("artist").unwrap(), &artist)
                        .await
                        .unwrap()
                        .is_empty()
                );
            }
            server.await.unwrap();
        })
        .await
        .unwrap();
    }

    #[test]
    fn popular_fallback_does_not_hide_auth_throttling_or_server_errors() {
        for status in [401, 403, 404, 429, 503] {
            let error = status_error(status, None);
            assert_eq!(
                super::top_tracks_access_denied(error.downcast_ref().unwrap()),
                matches!(status, 403 | 404)
            );
        }
    }

    fn status_error(status: u16, retry_after: Option<&str>) -> anyhow::Error {
        let mut builder = gpui_kit::http_client::http::Response::builder().status(status);
        if let Some(seconds) = retry_after {
            builder = builder.header("retry-after", seconds);
        }
        let response = oauth2_reqwest::Response::from(builder.body("").unwrap());
        anyhow::Error::from(rspotify::ClientError::Http(Box::new(
            rspotify::http::HttpError::StatusCode(response),
        )))
    }

    #[test]
    fn playlist_access_explanation_preserves_status_and_throttling() {
        for status in [401, 403, 404, 429, 503] {
            let original = status_error(status, Some("7"));
            let expected = classify_error(&original);
            let error = super::playlist_request_error(
                original.downcast::<rspotify::ClientError>().unwrap(),
            );
            assert_eq!(classify_error(&error), expected);
            if status == 403 {
                assert!(error.to_string().contains("own or collaborate"));
            }
            if status == 404 {
                assert!(error.to_string().contains("no longer accessible"));
            }
        }
    }

    #[test]
    fn rate_limited_carries_retry_after() {
        assert_eq!(
            classify_error(&status_error(429, Some("7"))),
            ErrorKind::RateLimited {
                retry_after: Some(Duration::from_secs(7))
            }
        );
        assert_eq!(
            classify_error(&status_error(429, None)),
            ErrorKind::RateLimited { retry_after: None }
        );
    }

    #[test]
    fn auth_failures_classify_as_auth_expired() {
        assert_eq!(
            classify_error(&status_error(401, None)),
            ErrorKind::AuthExpired
        );
        assert_eq!(
            classify_error(&anyhow::Error::from(rspotify::ClientError::InvalidToken)),
            ErrorKind::AuthExpired
        );
        // Context wrapping must not hide the classification.
        assert_eq!(
            classify_error(&anyhow::Error::new(NotAuthorized).context("loading library")),
            ErrorKind::AuthExpired
        );
    }

    #[test]
    fn server_failures_classify_as_transient() {
        assert_eq!(
            classify_error(&status_error(503, None)),
            ErrorKind::Transient
        );
    }

    #[tokio::test]
    async fn timeouts_classify_as_transient() {
        let elapsed = tokio::time::timeout(Duration::from_millis(1), std::future::pending::<()>())
            .await
            .unwrap_err();
        assert_eq!(
            classify_error(&anyhow::Error::new(elapsed).context("request timed out")),
            ErrorKind::Transient
        );
    }

    #[test]
    fn everything_else_classifies_as_other() {
        assert_eq!(classify_error(&anyhow!("boom")), ErrorKind::Other);
        assert_eq!(classify_error(&status_error(404, None)), ErrorKind::Other);
    }

    #[test]
    fn gate_holds_requests_for_the_cooldown() {
        let gate = RateLimitGate::default();
        let now = std::time::Instant::now();
        assert!(gate.check_at(now).is_ok());

        gate.trip_at(Some(Duration::from_secs(5)), now, Duration::ZERO);
        let held = gate.check_at(now + Duration::from_secs(4)).unwrap_err();
        assert!(matches!(
            classify_error(&held),
            ErrorKind::RateLimited {
                retry_after: Some(_)
            }
        ));
        assert!(gate.check_at(now + Duration::from_secs(6)).is_ok());
    }

    #[test]
    fn a_cleared_limit_lets_requests_through_at_once() {
        let gate = RateLimitGate::default();
        let now = std::time::Instant::now();
        gate.trip_at(Some(Duration::from_secs(40_000)), now, Duration::ZERO);
        assert!(gate.check_at(now + Duration::from_secs(10)).is_err());
        // What `clear_rate_limit` does, without touching the other tests' gates.
        gate.state.lock().unwrap().cleared_seen = super::CLEARS
            .load(std::sync::atomic::Ordering::Relaxed)
            .wrapping_sub(1);
        assert!(gate.check_at(now + Duration::from_secs(10)).is_ok());
        assert_eq!(gate.state.lock().unwrap().strikes, 0);
    }

    #[test]
    fn gate_fallback_escalates_and_resets() {
        let gate = RateLimitGate::default();
        let now = std::time::Instant::now();
        gate.trip_at(None, now, Duration::ZERO);
        assert!(gate.check_at(now + Duration::from_secs(3)).is_ok());

        gate.trip_at(None, now, Duration::ZERO);
        assert!(gate.check_at(now + Duration::from_secs(3)).is_err());
        assert!(gate.check_at(now + Duration::from_secs(5)).is_ok());

        // A success after the cooldown has passed clears the strikes.
        gate.reset_at(now + Duration::from_secs(10));
        gate.trip_at(None, now, Duration::ZERO);
        assert!(gate.check_at(now + Duration::from_secs(3)).is_ok());
    }

    #[test]
    fn gate_success_during_cooldown_does_not_clear_it() {
        let gate = RateLimitGate::default();
        let now = std::time::Instant::now();
        gate.trip_at(Some(Duration::from_secs(30)), now, Duration::ZERO);
        // An in-flight request finishing Ok must not wipe the cooldown a
        // concurrent 429 just opened.
        gate.reset_at(now + Duration::from_secs(1));
        assert!(gate.check_at(now + Duration::from_secs(2)).is_err());
        assert!(gate.check_at(now + Duration::from_secs(31)).is_ok());
    }

    #[test]
    fn gate_fallback_is_capped() {
        assert_eq!(super::fallback_cooldown(1), Duration::from_secs(2));
        assert_eq!(super::fallback_cooldown(3), Duration::from_secs(8));
        assert_eq!(super::fallback_cooldown(100), Duration::from_secs(60));
    }

    fn image(size: Option<u32>, url: &str) -> Image {
        Image {
            height: size,
            width: size,
            url: url.to_owned(),
        }
    }

    #[test]
    fn environment_configuration_takes_precedence_over_saved_configuration() {
        let configuration = resolve_configuration(
            Some(" 0123456789abcdef0123456789abcdef "),
            Some("fedcba9876543210fedcba9876543210"),
        )
        .unwrap();

        assert_eq!(configuration.source, ClientIdSource::Environment);
        assert_eq!(configuration.client_id, "0123456789abcdef0123456789abcdef");
    }

    #[test]
    fn saved_configuration_is_used_when_environment_is_blank() {
        let configuration =
            resolve_configuration(Some("   "), Some("fedcba9876543210fedcba9876543210")).unwrap();

        assert_eq!(configuration.source, ClientIdSource::Saved);
    }

    #[test]
    fn client_id_validation_requires_32_hexadecimal_characters() {
        assert!(valid_client_id("0123456789abcdef0123456789ABCDEF"));
        assert!(valid_client_id(" 0123456789abcdef0123456789abcdef "));
        assert!(!valid_client_id("0527571"));
        assert!(!valid_client_id("z123456789abcdef0123456789abcdef"));
    }

    #[test]
    fn chooses_artwork_closest_to_display_size() {
        let images = [
            image(Some(640), "large"),
            image(Some(64), "small"),
            image(Some(300), "target"),
        ];

        assert_eq!(artwork_url(&images).as_deref(), Some("target"));
    }

    #[test]
    fn falls_back_to_unknown_size_artwork() {
        assert_eq!(
            artwork_url(&[image(None, "unknown")]).as_deref(),
            Some("unknown")
        );
        assert_eq!(artwork_url(&[]), None);
    }

    #[test]
    fn prefers_the_largest_artwork_when_none_reaches_display_size() {
        let images = [image(Some(64), "small"), image(Some(200), "medium")];

        assert_eq!(artwork_url(&images).as_deref(), Some("medium"));
    }

    #[test]
    fn the_pacer_allows_a_small_burst_then_one_request_per_interval() {
        let pacer = Pacer::new();
        let start = std::time::Instant::now();
        // The burst goes out at once.
        for _ in 0..PACE_BURST {
            assert_eq!(pacer.reserve_at(start), Duration::ZERO);
        }
        // Then each request waits one more interval than the one before.
        assert_eq!(pacer.reserve_at(start), PACE_INTERVAL);
        assert_eq!(pacer.reserve_at(start), PACE_INTERVAL * 2);
        // A long quiet spell refills the burst.
        let later = start + Duration::from_secs(60);
        assert_eq!(pacer.reserve_at(later), Duration::ZERO);
    }

    #[test]
    fn the_pacer_holds_a_sustained_flood_to_the_paced_rate() {
        let pacer = Pacer::new();
        let start = std::time::Instant::now();
        let total = 100u32;
        let last_wait = (0..total).map(|_| pacer.reserve_at(start)).last().unwrap();
        // 100 requests issued in the same instant finish no faster than the
        // sustained rate, after the initial burst.
        assert_eq!(last_wait, PACE_INTERVAL * (total - PACE_BURST));
    }

    #[test]
    fn a_long_cooldown_survives_a_restart_for_the_same_app_only() {
        let path = std::env::temp_dir().join(format!("sonder-gate-{}", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let gate = super::RateLimitGate::remembering_at(path.clone(), "client-a");
        gate.trip(Some(std::time::Duration::from_secs(3600)));
        // A restart reads the saved cooldown back.
        let restarted = super::RateLimitGate::remembering_at(path.clone(), "client-a");
        assert!(restarted.check().is_err());
        // Another Client ID is a different app with its own limit.
        let other = super::RateLimitGate::remembering_at(path.clone(), "client-b");
        assert!(other.check().is_ok());
        // Short cooldowns are not written down.
        let _ = std::fs::remove_file(&path);
        super::RateLimitGate::remembering_at(path.clone(), "client-a")
            .trip(Some(std::time::Duration::from_secs(5)));
        assert!(!path.exists());
        let _ = std::fs::remove_file(&path);
    }
}

#[cfg(test)]
mod release_date_tests {
    use super::civil_date;

    #[test]
    fn civil_dates_match_known_days() {
        assert_eq!(civil_date(0), "1970-01-01");
        assert_eq!(civil_date(10_957), "2000-01-01");
        assert_eq!(civil_date(19_782), "2024-02-29");
        assert_eq!(civil_date(20_400), "2025-11-08");
    }
}
