use super::*;
use gpui_kit::TestSupportExt as _;
use std::cell::RefCell;

use page::PageEvent;
use track_list::TrackList;

/// Sends `command` and hands back the reply channel to await.
///
/// Dropping the returned future is what cancels the request: the page holds it
/// in a `Task`, so starting a new request drops the previous one and its answer
/// is discarded rather than overwriting fresher state.
pub(super) fn request<T, C>(
    backend: &BackendHandle,
    command: C,
) -> impl Future<Output = Result<T, SharedString>> + use<T, C>
where
    T: Send + 'static,
    C: FnOnce(Reply<T>) -> BackendCommand,
{
    let (respond, reply) = tokio::sync::oneshot::channel();
    let sent = backend.send(command(respond));
    async move {
        if !sent {
            return Err(SharedString::new_static(BACKEND_UNAVAILABLE));
        }
        match reply.await {
            Ok(Ok(value)) => Ok(value),
            Ok(Err(error)) => Err(format!("{error:#}").into()),
            Err(_) => Err(SharedString::new_static(
                "Sonder backend stopped before answering",
            )),
        }
    }
}

/// Search results for the current query.
/// How long an answered search is shown again, instead of asked again, when
/// the same query is submitted. Typing never searches Spotify; only Return does.
const SEARCH_REUSE_WINDOW: Duration = Duration::from_secs(5 * 60);

/// Which results the search page shows.
#[derive(Clone, Copy, PartialEq, Eq)]
enum SearchFilter {
    All,
    Songs,
    Artists,
    Albums,
}

pub(super) struct SearchPage {
    backend: BackendHandle,
    query: String,
    /// The query the current results answer, keying the result lists so a
    /// new search starts back at the top.
    results_query: SharedString,
    tracks: Arc<[model::Track]>,
    /// Songs Spotify found by their lyrics.
    lyric_matches: Arc<std::collections::HashSet<String>>,
    albums: Arc<[model::Album]>,
    artists: Arc<[model::Artist]>,
    /// What Spotify features first for this listener.
    top: Option<model::SearchTop>,
    loaded: bool,
    searching: bool,
    error: Option<SharedString>,
    request: Option<gpui_kit::Task<()>>,
    /// The last query sent to Spotify and when, for [`SEARCH_REUSE_WINDOW`].
    requested: Option<(String, std::time::Instant)>,
    filter: SearchFilter,
    track_list: Entity<TrackList>,
    scroll: gpui_kit::ScrollHandle,
    content_width: Pixels,
    _list_subscription: Subscription,
}

impl EventEmitter<PageEvent> for SearchPage {}

impl SearchPage {
    pub(super) fn new(backend: BackendHandle, cx: &mut Context<Self>) -> Self {
        let track_list = cx.new(|cx| TrackList::new(cx).with_inline_rows());
        Self {
            backend,
            query: String::new(),
            results_query: SharedString::default(),
            tracks: Arc::default(),
            lyric_matches: Arc::default(),
            albums: Arc::default(),
            artists: Arc::default(),
            top: None,
            loaded: false,
            searching: false,
            error: None,
            request: None,
            requested: None,
            filter: SearchFilter::All,
            scroll: gpui_kit::ScrollHandle::new(),
            content_width: px(800.),
            _list_subscription: page::forward(&track_list, cx),
            track_list,
        }
    }

    pub(super) fn set_query(&mut self, query: String, cx: &mut Context<Self>) {
        self.query = query;
        cx.notify();
    }

    /// Runs the trimmed query, reporting whether there was one to run.
    pub(super) fn submit(&mut self, cx: &mut Context<Self>) -> bool {
        let query = self.query.trim().to_owned();
        if query.is_empty() {
            return false;
        }
        // The same query again, while it is running or its answer is still
        // fresh, shows what is already there rather than asking Spotify twice.
        // This is what keeps a held or repeated Return from spamming requests.
        if self.requested.as_ref().is_some_and(|(asked, at)| {
            asked.eq_ignore_ascii_case(&query)
                && (self.searching
                    || (self.loaded && self.error.is_none() && at.elapsed() < SEARCH_REUSE_WINDOW))
        }) {
            return true;
        }
        self.clear(cx);
        self.requested = Some((query.clone(), std::time::Instant::now()));
        self.searching = true;
        self.error = None;
        let reply = request(&self.backend, {
            let query = query.clone();
            |respond| BackendCommand::SearchCatalog {
                query,
                live: false,
                respond,
            }
        });
        self.request = Some(cx.spawn(async move |this, cx| {
            let result = reply.await;
            let _ = this.update(cx, |page, cx| {
                page.request = None;
                page.searching = false;
                page.loaded = true;
                match result {
                    Ok(mut results) => {
                        results.artists.truncate(model::SEARCH_ARTIST_LIMIT);
                        results.albums.truncate(model::SEARCH_ALBUM_LIMIT);
                        results.tracks.truncate(model::SEARCH_TRACK_LIMIT);
                        page.results_query = query.into();
                        page.tracks = results.tracks.into();
                        page.lyric_matches = Arc::new(results.lyric_matches);
                        page.albums = results.albums.into();
                        page.artists = results.artists.into();
                        page.top = results.top;
                        page.error = None;
                        cx.emit(PageEvent::Loaded);
                    }
                    Err(error) => {
                        page.error = Some(error.clone());
                        cx.emit(PageEvent::Failed(error));
                    }
                }
                cx.notify();
            });
        }));
        cx.notify();
        true
    }

    /// Takes down any open row menu, for a route change no click drove.
    pub(super) fn close_menus(&mut self, cx: &mut Context<Self>) {
        self.track_list.update(cx, |list, cx| list.close_menu(cx));
    }

    pub(super) fn clear(&mut self, cx: &mut Context<Self>) {
        self.request = None;
        self.requested = None;
        self.filter = SearchFilter::All;
        self.results_query = SharedString::default();
        self.track_list.update(cx, |list, cx| list.clear(cx));
        self.scroll.set_offset(point(px(0.), px(0.)));
        self.tracks = Arc::default();
        self.lyric_matches = Arc::default();
        self.albums = Arc::default();
        self.artists = Arc::default();
        self.top = None;
        self.loaded = false;
        self.searching = false;
        self.error = None;
        cx.notify();
    }
}

// One inactive page per kind, plus the visible page. Metadata only; artwork
// stays in the shared bounded image cache. Large pages are deliberately not
// retained, and stale metadata follows the existing catalog freshness policy.
pub(super) const PLAYLIST_SCROLL_SETTLE: Duration = Duration::from_millis(40);

const RETAINED_PAGE_TRACK_LIMIT: usize = 1_024;

const RETAINED_PAGE_BYTES: usize = 2 * 1024 * 1024;

fn can_retain_tracks(tracks: &[model::Track]) -> bool {
    can_retain_iter(tracks.iter())
}

fn can_retain_iter<'a>(tracks: impl Iterator<Item = &'a model::Track>) -> bool {
    let text_bytes = |value: &Option<String>| value.as_ref().map_or(0, String::capacity);
    let mut bytes: usize = 0;
    for (index, track) in tracks.enumerate() {
        if index >= RETAINED_PAGE_TRACK_LIMIT {
            return false;
        }
        bytes = bytes.saturating_add(std::mem::size_of::<model::Track>());
        bytes = bytes
            .saturating_add(track.source_id.capacity())
            .saturating_add(track.title.len())
            .saturating_add(track.artist.len())
            .saturating_add(track.album.len())
            .saturating_add(text_bytes(&track.spotify_uri))
            .saturating_add(text_bytes(&track.isrc))
            .saturating_add(text_bytes(&track.artwork_url))
            .saturating_add(track.artists.capacity() * std::mem::size_of::<model::ArtistRef>());
        for artist in &track.artists {
            bytes = bytes
                .saturating_add(artist.name.len())
                .saturating_add(text_bytes(&artist.source_id))
                .saturating_add(text_bytes(&artist.spotify_uri));
        }
        if let Some(album) = &track.album_ref {
            bytes = bytes
                .saturating_add(album.name.len())
                .saturating_add(text_bytes(&album.source_id))
                .saturating_add(text_bytes(&album.spotify_uri))
                .saturating_add(text_bytes(&album.artwork_url));
        }
        if bytes > RETAINED_PAGE_BYTES {
            return false;
        }
    }
    true
}

struct PlaylistSnapshot {
    playlist: model::Playlist,
    tracks: Rc<RefCell<playlist_buffer::PlaylistBuffer>>,
    next_offset: Option<u32>,
    scroll: gpui_kit::ListOffset,
    loaded_at: SystemTime,
}

struct AlbumSnapshot {
    reference: model::AlbumRef,
    album: Option<model::Album>,
    tracks: Arc<[model::Track]>,
    scroll: gpui_kit::ListOffset,
    loaded_at: SystemTime,
}

/// Songs asked about in one X-ray request.
const XRAY_REQUEST: usize = 200;

/// The tracks of one Spotify playlist.
pub(super) struct PlaylistPage {
    viewport_request: Option<gpui_kit::Task<()>>,
    visible_range: Range<usize>,
    request_offset: Option<u32>,
    play_on_load: bool,
    /// Whether that play is a shuffled one.
    shuffle_on_load: bool,
    previous: Option<PlaylistSnapshot>,
    loaded_at: Option<SystemTime>,
    backend: BackendHandle,
    pub(super) selected: Option<model::Playlist>,
    tracks: Rc<RefCell<playlist_buffer::PlaylistBuffer>>,
    loaded: bool,
    next_offset: Option<u32>,
    error: Option<SharedString>,
    request: Option<gpui_kit::Task<()>>,
    library: Entity<library::Library>,
    player: Entity<player::Player>,
    image_cache: Entity<image_cache::BoundedImageCache>,
    track_list: Entity<TrackList>,
    /// The page's scroll position: the header and songs scroll together.
    rows: track_list::PageRows,
    /// The listener asked for tempo, key and energy beside each song.
    xray: bool,
    features: crate::xray::TrackFeatures,
    /// Songs already asked about, so each is asked once.
    xray_asked: HashSet<String>,
    xray_request: Option<gpui_kit::Task<()>>,
    xray_failed: bool,
    more: MoreMenu,
    _list_subscription: Subscription,
    _list_observer: Subscription,
}

impl EventEmitter<PageEvent> for PlaylistPage {}

impl PlaylistPage {
    pub(super) fn new(backend: BackendHandle, cx: &mut Context<Self>) -> Self {
        let track_list = cx.new(|cx| TrackList::new(cx).without_stripes());
        Self {
            previous: None,
            loaded_at: None,
            viewport_request: None,
            visible_range: 0..0,
            request_offset: None,
            play_on_load: false,
            shuffle_on_load: false,
            backend,
            selected: None,
            tracks: Rc::default(),
            loaded: false,
            next_offset: None,
            error: None,
            request: None,
            library: services::AppServices::library(cx),
            player: services::AppServices::player(cx),
            image_cache: services::AppServices::image_cache(cx),
            xray: false,
            features: Arc::default(),
            xray_asked: HashSet::new(),
            xray_request: None,
            xray_failed: false,
            more: MoreMenu::default(),
            rows: track_list::PageRows::new(cx, |page: &mut Self, cx| {
                // Fetch the songs this part of the playlist has not loaded.
                let songs = page.rows.songs_shown();
                if !songs.is_empty() {
                    page.request_visible(songs, cx);
                }
            }),
            _list_observer: cx.observe(&track_list, |_, _, cx| cx.notify()),
            _list_subscription: page::forward(&track_list, cx),
            track_list,
        }
    }

    /// Takes down any open row menu, for a route change no click drove.
    pub(super) fn close_menus(&mut self, cx: &mut Context<Self>) {
        self.more.close();
        self.track_list.update(cx, |list, cx| list.close_menu(cx));
    }

    /// Starts the page's contents from the top, if there is anything to play.
    pub(super) fn play(
        &mut self,
        _: &Rc<RefCell<playlist_buffer::PlaylistBuffer>>,
        cx: &mut Context<Self>,
    ) {
        self.start(false, cx);
    }

    /// Plays the playlist from its first song, or shuffled from a random one
    /// of those that are loaded.
    fn start(&mut self, shuffled: bool, cx: &mut Context<Self>) {
        let playback = self.tracks.borrow().first_playback();
        if let (Some(playback), Some(playlist)) = (playback, self.selected.clone()) {
            self.start_window(playlist, playback, shuffled, cx);
        } else {
            let missing = self.tracks.borrow().missing_start();
            if let (Some(playlist), Some(offset)) = (self.selected.clone(), missing) {
                self.play_on_load = true;
                self.shuffle_on_load = shuffled;
                self.viewport_request = None;
                self.fetch_page(playlist, offset, cx);
            }
        }
    }

    /// Plays a run of loaded songs, and those that follow it.
    fn start_window(
        &mut self,
        playlist: model::Playlist,
        (mut tracks, mut index, next): (Vec<model::Track>, usize, Option<u32>),
        shuffled: bool,
        cx: &mut Context<Self>,
    ) {
        self.player.update(cx, |player, cx| {
            if shuffled {
                player.shuffle_list(&mut tracks, cx);
                index = 0;
            }
            player.play_playlist(playlist, tracks, index, next, cx)
        });
    }

    /// X-ray is asked for one playlist at a time, so another playlist starts plain.
    fn reset_xray(&mut self, cx: &mut Context<Self>) {
        self.more.close();
        self.xray = false;
        self.xray_failed = false;
        self.xray_request = None;
        self.xray_asked.clear();
        self.features = Arc::default();
        self.track_list.update(cx, |list, cx| {
            list.set_xray(false, cx);
            list.set_features(Arc::default(), cx);
        });
    }

    fn set_xray(&mut self, on: bool, cx: &mut Context<Self>) {
        self.xray = on;
        self.xray_failed = false;
        self.track_list.update(cx, |list, cx| list.set_xray(on, cx));
        if on {
            self.request_xray(cx);
        }
        cx.notify();
    }

    /// Asks Spotify for the tempo, key and energy of the loaded songs not yet
    /// asked about, a batch at a time. More are asked for as more load.
    fn request_xray(&mut self, cx: &mut Context<Self>) {
        if !self.xray || self.xray_request.is_some() {
            return;
        }
        let Some(source_id) = self
            .selected
            .as_ref()
            .map(|playlist| playlist.source_id.clone())
        else {
            return;
        };
        let ids: Vec<String> = self
            .tracks
            .borrow()
            .tracks()
            .filter(|track| !track.is_local() && !self.xray_asked.contains(&track.source_id))
            .map(|track| track.source_id.clone())
            .take(XRAY_REQUEST)
            .collect();
        if ids.is_empty() {
            return;
        }
        self.xray_asked.extend(ids.iter().cloned());
        let asked = ids.clone();
        let reply = request(&self.backend, move |respond| {
            BackendCommand::LoadAudioFeatures {
                track_ids: ids,
                respond,
            }
        });
        self.xray_request = Some(cx.spawn(async move |this, cx| {
            let result = reply.await;
            let _ = this.update(cx, |page, cx| {
                page.xray_request = None;
                if page
                    .selected
                    .as_ref()
                    .is_none_or(|playlist| playlist.source_id != source_id)
                {
                    return;
                }
                match result {
                    Ok(found) => {
                        let mut all = (*page.features).clone();
                        all.extend(found);
                        page.features = Arc::new(all);
                        let features = page.features.clone();
                        page.track_list
                            .update(cx, |list, cx| list.set_features(features, cx));
                        // The songs that arrived while this was answering.
                        page.request_xray(cx);
                    }
                    Err(error) => {
                        log::debug!("x-ray: {error:#}");
                        for id in &asked {
                            page.xray_asked.remove(id);
                        }
                        page.xray_failed = true;
                    }
                }
                cx.notify();
            });
        }));
    }

    pub(super) fn open(&mut self, playlist: model::Playlist, cx: &mut Context<Self>) {
        if self
            .selected
            .as_ref()
            .is_some_and(|old| old.source_id == playlist.source_id)
            && self.error.is_none()
            && (self.request.is_some() || catalog_data_is_fresh(self.loaded_at))
        {
            return;
        }
        self.reset_xray(cx);
        self.viewport_request = None;
        self.request_offset = None;
        self.visible_range = 0..0;
        self.play_on_load = false;
        let previous = self.previous.take();
        self.previous = self
            .selected
            .clone()
            .filter(|_| {
                self.loaded
                    && self.error.is_none()
                    && can_retain_iter(self.tracks.borrow().tracks())
            })
            .zip(self.loaded_at)
            .map(|(playlist, loaded_at)| PlaylistSnapshot {
                playlist,
                tracks: self.tracks.clone(),
                next_offset: self.next_offset,
                scroll: self.rows.offset(),
                loaded_at,
            });
        self.request = None;
        if let Some(saved) = previous.filter(|saved| {
            saved.playlist.source_id == playlist.source_id
                && catalog_data_is_fresh(Some(saved.loaded_at))
        }) {
            self.selected = Some(saved.playlist.clone());
            self.tracks = saved.tracks;
            self.next_offset = saved.next_offset;
            self.loaded_at = Some(saved.loaded_at);
            self.loaded = true;
            self.error = None;
            self.track_list.update(cx, |list, cx| {
                list.show_playlist(
                    (ElementId::from("playlist-tracks"), playlist.source_id),
                    self.tracks.clone(),
                    cx,
                );
                list.set_playlist_context(saved.playlist, self.next_offset, false);
            });
            self.rows.restore(saved.scroll);
            cx.notify();
            return;
        }
        self.loaded_at = None;
        self.selected = Some(playlist.clone());
        self.tracks = Rc::new(RefCell::new(playlist_buffer::PlaylistBuffer::new(
            playlist.track_count as usize,
        )));
        self.track_list.update(cx, |list, cx| list.clear(cx));
        self.loaded = false;
        self.error = None;
        self.request = None;
        self.next_offset = Some(0);
        self.fetch_page(playlist, 0, cx);
        cx.notify();
    }

    /// A song was added to this playlist elsewhere: forget what is held, so
    /// the next time it opens it is read again.
    pub(super) fn stale(&mut self, source_id: &str, _cx: &mut Context<Self>) {
        if self
            .selected
            .as_ref()
            .is_some_and(|selected| selected.source_id == source_id)
        {
            self.loaded_at = None;
        }
        if self
            .previous
            .as_ref()
            .is_some_and(|saved| saved.playlist.source_id == source_id)
        {
            self.previous = None;
        }
    }

    fn request_visible(&mut self, range: Range<usize>, cx: &mut Context<Self>) {
        self.visible_range = range.clone();
        if self.play_on_load || self.error.is_some() {
            return;
        }
        let missing = self.tracks.borrow_mut().missing_offset(range);
        self.viewport_request = None;
        let Some(offset) = missing else {
            return;
        };
        if self.request_offset == Some(offset) {
            return;
        }
        self.viewport_request = Some(cx.spawn(async move |page, cx| {
            // Wait for the scroll to settle: a drag through a long playlist
            // must ask Spotify once where it stops, not at every row it passes.
            cx.background_executor().timer(PLAYLIST_SCROLL_SETTLE).await;
            let _ = page.update(cx, |page, cx| {
                page.viewport_request = None;
                if page.error.is_some() || page.play_on_load {
                    return;
                }
                let missing = page
                    .tracks
                    .borrow_mut()
                    .missing_offset(page.visible_range.clone());
                if let (Some(playlist), Some(offset)) = (page.selected.clone(), missing) {
                    page.error = None;
                    page.fetch_page(playlist, offset, cx);
                }
            });
        }));
    }

    fn load_more(&mut self, cx: &mut Context<Self>) {
        let visible = self
            .tracks
            .borrow_mut()
            .missing_offset(self.visible_range.clone());
        let offset = visible.or_else(|| self.tracks.borrow().missing_start());
        if let (Some(playlist), Some(offset)) = (self.selected.clone(), offset) {
            self.viewport_request = None;
            self.error = None;
            self.fetch_page(playlist, offset, cx);
            cx.notify();
        }
    }

    fn fetch_page(&mut self, playlist: model::Playlist, offset: u32, cx: &mut Context<Self>) {
        self.request = None;
        self.request_offset = Some(offset);
        let source_id = playlist.source_id.clone();
        let reply = request(&self.backend, move |respond| BackendCommand::LoadPlaylist {
            playlist,
            offset,
            respond,
        });
        self.request = Some(cx.spawn(async move |this, cx| {
            let result = reply.await;
            let _ = this.update(cx, |page, cx| {
                if page
                    .selected
                    .as_ref()
                    .is_none_or(|playlist| playlist.source_id != source_id)
                {
                    return;
                }
                if page.request_offset != Some(offset) {
                    return;
                }
                page.request = None;
                page.request_offset = None;
                page.loaded = true;
                let mut play_start = None;
                match result {
                    Ok(result) => {
                        if !result.tracks.is_empty() {
                            play_start =
                                Some(result.source_offsets.first().copied().unwrap_or(offset)
                                    as usize);
                        }
                        page.loaded_at = Some(SystemTime::now());
                        page.next_offset = result.next_offset;
                        if let Some(playlist) = page.selected.as_mut() {
                            playlist.track_count = result.total;
                        }
                        page.tracks.borrow_mut().insert(offset, result);
                        page.error = None;
                        page.request_xray(cx);
                        cx.emit(PageEvent::Loaded);
                    }
                    Err(error) => {
                        page.play_on_load = false;
                        page.error = Some(error.clone());
                        cx.emit(PageEvent::Failed(error));
                    }
                }
                if page.error.is_none() {
                    if page.play_on_load {
                        if let (Some(index), Some(playlist)) = (play_start, page.selected.clone()) {
                            let playback = page.tracks.borrow().playback(index);
                            if let Some(playback) = playback {
                                page.play_on_load = false;
                                page.start_window(playlist, playback, page.shuffle_on_load, cx);
                            }
                        } else if let (Some(playlist), Some(next)) =
                            (page.selected.clone(), page.next_offset)
                        {
                            page.fetch_page(playlist, next, cx);
                            cx.notify();
                            return;
                        } else {
                            page.play_on_load = false;
                        }
                    }
                    page.request_visible(page.visible_range.clone(), cx);
                }
                cx.notify();
            });
        }));
        cx.notify();
    }

    pub(super) fn clear(&mut self, cx: &mut Context<Self>) {
        self.reset_xray(cx);
        self.viewport_request = None;
        self.request_offset = None;
        self.play_on_load = false;
        self.visible_range = 0..0;
        self.previous = None;
        self.loaded_at = None;
        self.request = None;
        self.selected = None;
        self.tracks = Rc::default();
        self.track_list.update(cx, |list, cx| list.clear(cx));
        self.loaded = false;
        self.next_offset = None;
        self.error = None;
        cx.notify();
    }
}

/// One artist, their popular tracks and their discography.
/// Equal breathing room above and below detail-page artwork.
const DETAIL_HEADER_PADDING: Rems = Rems(3.5);

/// The margin at each side of a scrolling album or playlist.
fn list_side(palette: CadencePalette) -> Rems {
    if palette.apple() {
        apple::PAGE_SIDE
    } else {
        Rems(2.)
    }
}

/// ISO release dates sort chronologically without allocating or adding a date
/// library. Spotify also returns year-only and month-only precision.
fn album_release_key(album: &model::Album) -> Option<(u16, u8, u8)> {
    let date = album.release_date.as_deref()?;
    let bytes = date.as_bytes();
    if !matches!(bytes.len(), 4 | 7 | 10) {
        return None;
    }
    let digits = |part: &[u8]| {
        part.iter().try_fold(0u16, |value, digit| {
            digit
                .is_ascii_digit()
                .then(|| value * 10 + u16::from(digit - b'0'))
        })
    };
    let year = digits(&bytes[..4])?;
    if year == 0 {
        return None;
    }
    let month = if bytes.len() >= 7 {
        if bytes[4] != b'-' {
            return None;
        }
        u8::try_from(digits(&bytes[5..7])?).ok()?
    } else {
        1
    };
    let day = if bytes.len() == 10 {
        if bytes[7] != b'-' {
            return None;
        }
        u8::try_from(digits(&bytes[8..10])?).ok()?
    } else {
        1
    };
    let days = match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if year.is_multiple_of(4) && (!year.is_multiple_of(100) || year.is_multiple_of(400)) => {
            29
        }
        2 => 28,
        _ => return None,
    };
    (day > 0 && day <= days).then_some((year, month, day))
}

/// Popular songs shown before "Show more".
const POPULAR_COLLAPSED: usize = 5;

/// Which of an artist's release shelves is showing.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(super) enum ReleaseTab {
    #[default]
    Popular,
    Albums,
    Singles,
    Compilations,
}

impl ReleaseTab {
    const ALL: [Self; 4] = [
        Self::Popular,
        Self::Albums,
        Self::Singles,
        Self::Compilations,
    ];

    fn label(self) -> &'static str {
        match self {
            Self::Popular => "Popular releases",
            Self::Albums => "Albums",
            Self::Singles => "Singles and EPs",
            Self::Compilations => "Compilations",
        }
    }

    fn id(self) -> &'static str {
        match self {
            Self::Popular => "artist-tab-popular",
            Self::Albums => "artist-tab-albums",
            Self::Singles => "artist-tab-singles",
            Self::Compilations => "artist-tab-compilations",
        }
    }

    fn shelf(self, shelves: &model::ArtistReleases) -> &[model::Release] {
        match self {
            Self::Popular => &shelves.popular,
            Self::Albums => &shelves.albums,
            Self::Singles => &shelves.singles,
            Self::Compilations => &shelves.compilations,
        }
    }
}

/// An artist's releases the way Spotify's apps list them: a few shelves, and
/// "Show all" for every release, newest first. Present only when Spotify
/// answered the overview; the page keeps its plain release grid otherwise.
#[derive(Default)]
struct ReleaseView {
    shelves: Option<model::ArtistReleases>,
    tab: ReleaseTab,
    show_all: bool,
    all: Vec<model::Release>,
    next_offset: Option<u32>,
    total: u32,
    /// The first page has been asked for.
    started: bool,
    error: Option<SharedString>,
    request: Option<gpui_kit::Task<()>>,
    /// How many rows and whether a footer the "Show all" list holds, so a
    /// change is spliced in instead of resetting the scroll position.
    listed: (usize, bool),
    guessed_at: Pixels,
}

impl ReleaseView {
    /// The first shelf with something on it.
    fn first_tab(shelves: &model::ArtistReleases) -> ReleaseTab {
        ReleaseTab::ALL
            .into_iter()
            .find(|tab| !tab.shelf(shelves).is_empty())
            .unwrap_or_default()
    }

    /// Whether the end of the list has something to show: more on its way, a
    /// page being fetched, or a failure to retry.
    fn has_footer(&self) -> bool {
        self.next_offset.is_some()
            || self.request.is_some()
            || self.error.is_some()
            || !self.started
    }
}

/// A release's one line under its name: "Album · 2024 · 12 songs".
fn release_detail(release: &model::Release) -> String {
    let mut parts = vec![release.label().to_owned()];
    if let Some(year) = release
        .album
        .release_date
        .as_deref()
        .and_then(|date| date.get(..4))
    {
        parts.push(year.to_owned());
    }
    if let Some(count) = release.album.track_count {
        parts.push(if count == 1 {
            "1 song".to_owned()
        } else {
            format!("{count} songs")
        });
    }
    parts.join(" · ")
}

/// The reference a release opens.
fn release_ref(release: &model::Release) -> model::AlbumRef {
    model::AlbumRef {
        name: release.album.name.clone(),
        source_id: Some(release.album.source_id.clone()),
        spotify_uri: release.album.spotify_uri.clone(),
        artwork_url: release.album.artwork_url.clone(),
    }
}

mod artist_hero;
pub(in crate::app) use artist_hero::PictureSight;

pub(super) struct ArtistPage {
    backend: BackendHandle,
    reference: Option<model::ArtistRef>,
    artist: Option<model::Artist>,
    tracks: Arc<[model::Track]>,
    /// The popular rows on screen: the first few until "Show more" is pressed.
    popular_view: Arc<[model::Track]>,
    popular_expanded: bool,
    /// The listener's own songs by this artist and their rank in the charts.
    albums: Vec<model::Album>,
    album_ids: HashSet<String>,
    next_album_offset: Option<u32>,
    album_total: u32,
    auto_load_albums: bool,
    album_error: Option<SharedString>,
    album_request: Option<gpui_kit::Task<()>>,
    content_state: gpui_kit::ListState,
    releases: ReleaseView,
    all_state: gpui_kit::ListState,
    content_layout: Option<(usize, usize, usize, Pixels, bool, bool, bool)>,
    content_columns: usize,
    content_guessed_at: Pixels,
    pending_album_anchor: Option<gpui_kit::ListOffset>,
    pub(super) header_motion: Entity<artist_header::ArtistHeader>,
    /// New's header: the photo, its colour and where it stands.
    hero: artist_hero::Hero,
    loaded: bool,
    error: Option<SharedString>,
    loaded_at: Option<SystemTime>,
    request: Option<gpui_kit::Task<()>>,
    /// How many people listened this month, when Spotify says. Shown under the
    /// artist's name; asked for beside the page itself and left out on failure.
    monthly_listeners: Option<u64>,
    listeners_request: Option<gpui_kit::Task<()>>,
    /// Spotify's wide picture of the artist, which comes with the listeners.
    banner_url: Option<String>,
    image_cache: Entity<image_cache::BoundedImageCache>,
    track_list: Entity<TrackList>,
    _list_subscription: Subscription,
}

impl EventEmitter<PageEvent> for ArtistPage {}

/// How the artist's picture fades into the page at the bottom of the header.
/// Each layer is a full-size gradient from clear at `from` to the page colour
/// at `strength` by `to` (both as a share of the height); stacked, they make
/// a curve that starts gently and gathers, which a single ramp cannot.
struct BackdropFade {
    layers: &'static [(f32, f32, f32)],
    /// How far the picture runs below the header, in rems.
    extra_rems: f32,
    /// The dark wash over the picture, as 0xRRGGBBAA.
    tint: u32,
}

const FADES: [BackdropFade; 5] = [
    BackdropFade {
        layers: &[(0.58, 0.96, 1.)],
        extra_rems: 2.875,
        tint: 0x10101455,
    },
    BackdropFade {
        layers: &[(0.30, 1., 1.)],
        extra_rems: 2.875,
        tint: 0x10101455,
    },
    BackdropFade {
        // Ends above the first Popular row, which paints its own background
        // over the picture and would cut a longer fade off.
        layers: &[(0.18, 1., 0.55), (0.45, 1., 1.)],
        extra_rems: 2.25,
        tint: 0x10101455,
    },
    BackdropFade {
        layers: &[(0.25, 1., 0.55), (0.55, 1., 1.)],
        extra_rems: 6.,
        tint: 0x10101433,
    },
    BackdropFade {
        layers: &[(0.10, 1., 0.45), (0.40, 1., 0.65), (0.68, 1., 1.)],
        extra_rems: 8.,
        tint: 0x10101433,
    },
];

/// Which of `FADES` the page uses: 0 current, 1 longer, 2 eased, 3 eased and
/// lighter, 4 very soft. Change this one number to try another.
const FADE: usize = 2;

#[cfg(not(test))]
fn backdrop_fade() -> &'static BackdropFade {
    &FADES[FADE]
}

/// Previews compare the fades side by side; tests and shipped builds use `FADE`.
#[cfg(test)]
pub(crate) static PREVIEW_FADE: std::sync::atomic::AtomicUsize =
    std::sync::atomic::AtomicUsize::new(FADE);

/// How far the picture runs below the header, for the screenshot checks.
#[cfg(test)]
pub(crate) fn backdrop_extra_rems() -> f32 {
    backdrop_fade().extra_rems
}

#[cfg(test)]
fn backdrop_fade() -> &'static BackdropFade {
    &FADES[PREVIEW_FADE.load(std::sync::atomic::Ordering::Relaxed)]
}

impl ArtistPage {
    /// Which artist the page is showing, as it was asked for.
    pub(super) fn shown(&self) -> Option<model::ArtistRef> {
        self.reference.clone()
    }

    pub(super) fn new(backend: BackendHandle, cx: &mut Context<Self>) -> Self {
        let track_list = cx.new(|cx| TrackList::new(cx).with_inline_rows().with_plays_column());
        let header_motion = cx.new(|cx| artist_header::ArtistHeader::new(cx));
        let content_state = gpui_kit::ListState::new(0, gpui_kit::ListAlignment::Top, px(256.));
        content_state.set_scroll_handler({
            let page = cx.weak_entity();
            move |_, window, cx| {
                let page = page.clone();
                let rem = window.rem_size();
                // Defer until the list releases its internal mutable borrow.
                // A weak page avoids a ListState -> handler -> ListState cycle.
                cx.defer(move |cx| {
                    let _ = page.update(cx, |page, cx| {
                        let look = appearance::Appearance::palette(cx);
                        if look.new_look() || look.apple() {
                            page.update_dock(rem, cx);
                            return;
                        }
                        let offset = -page.content_state.scroll_px_offset_for_scrollbar().y / rem;
                        let available = page.content_state.max_offset_for_scrollbar().y / rem;
                        page.header_motion
                            .update(cx, |header, cx| header.scroll(offset, available, cx));
                    });
                });
            }
        });
        Self {
            backend,
            reference: None,
            artist: None,
            tracks: Arc::default(),
            popular_view: Arc::default(),
            popular_expanded: false,
            albums: Vec::new(),
            album_ids: HashSet::new(),
            next_album_offset: None,
            album_total: 0,
            auto_load_albums: false,
            album_error: None,
            album_request: None,
            content_state,
            releases: ReleaseView::default(),
            all_state: gpui_kit::ListState::new(0, gpui_kit::ListAlignment::Top, px(256.)),
            header_motion,
            hero: artist_hero::Hero::default(),
            content_layout: None,
            content_columns: 1,
            content_guessed_at: px(0.),
            pending_album_anchor: None,
            loaded: false,
            error: None,
            loaded_at: None,
            request: None,
            monthly_listeners: None,
            listeners_request: None,
            banner_url: None,
            image_cache: services::AppServices::image_cache(cx),
            _list_subscription: page::forward(&track_list, cx),
            track_list,
        }
    }

    /// Puts a listener count on the page without asking, for screenshots.
    #[cfg(test)]
    pub(super) fn fixture_monthly_listeners(&mut self, listeners: u64, cx: &mut Context<Self>) {
        self.set_monthly_listeners(Some(listeners), cx);
    }

    /// Puts Spotify's shelves, and optionally the "Show all" list, on the page
    /// without asking, for screenshots.
    #[cfg(test)]
    pub(super) fn fixture_releases(
        &mut self,
        shelves: model::ArtistReleases,
        all: Option<Vec<model::Release>>,
        cx: &mut Context<Self>,
    ) {
        self.set_release_shelves(Some(shelves), cx);
        if let Some(all) = all {
            self.releases.total = 120;
            self.releases.next_offset = Some(all.len() as u32);
            self.releases.all = all;
            self.releases.started = true;
            self.releases.show_all = true;
            cx.notify();
        }
    }

    /// Puts a banner on the page without asking, for screenshots.
    #[cfg(test)]
    pub(super) fn fixture_banner(&mut self, url: &str, cx: &mut Context<Self>) {
        self.banner_url = Some(url.to_owned());
        cx.notify();
    }

    /// Shows the artist's monthly listeners under their name.
    fn set_monthly_listeners(&mut self, listeners: Option<u64>, cx: &mut Context<Self>) {
        self.monthly_listeners = listeners;
        self.header_motion.update(cx, |header, cx| {
            header.listeners = listeners.map(|count| {
                SharedString::from(format!("{} monthly listeners", profile::thousands(count)))
            });
            cx.notify();
        });
        cx.notify();
    }

    /// Asks for the listener count; a failure only leaves the line out.
    fn load_monthly_listeners(&mut self, source_id: String, cx: &mut Context<Self>) {
        let reply = request(&self.backend, |respond| {
            BackendCommand::LoadArtistListeners { source_id, respond }
        });
        self.header_motion.update(cx, |header, cx| {
            header.listeners_loading = true;
            cx.notify();
        });
        self.listeners_request = Some(cx.spawn(async move |this, cx| {
            let result = reply.await;
            let _ = this.update(cx, |page, cx| {
                page.listeners_request = None;
                page.header_motion.update(cx, |header, cx| {
                    header.listeners_loading = false;
                    cx.notify();
                });
                cx.notify();
                match result {
                    Ok(overview) => {
                        page.track_list
                            .update(cx, |list, cx| list.set_plays(overview.plays, cx));
                        page.set_monthly_listeners(overview.monthly_listeners, cx);
                        page.banner_url = overview.banner_url.or(page.banner_url.take());
                        page.set_release_shelves(overview.releases, cx);
                    }
                    Err(error) => log::debug!("artist: no monthly listeners: {error}"),
                }
            });
        }));
    }

    /// Takes down any open row menu, for a route change no click drove.
    pub(super) fn close_menus(&mut self, cx: &mut Context<Self>) {
        self.track_list.update(cx, |list, cx| list.close_menu(cx));
    }

    /// Shows `artist`, refetching unless the cached copy is still fresh.
    /// Reports whether this is a different artist than the one already shown.
    pub(super) fn open(&mut self, artist: model::ArtistRef, cx: &mut Context<Self>) -> bool {
        let Some(source_id) = artist.source_id.clone() else {
            return false;
        };
        let same_artist = self
            .reference
            .as_ref()
            .and_then(|artist| artist.source_id.as_deref())
            == Some(source_id.as_str());
        let retrying_failure = same_artist && self.error.is_some();
        // Opening an artist shows their page, not a list left open before.
        self.releases.show_all = false;
        let loading = self.request.is_some();
        let should_refresh = !same_artist || (!loading && !catalog_data_is_fresh(self.loaded_at));
        self.reference = Some(artist);
        self.error = None;
        if !same_artist {
            let view = cx.entity_id();
            self.image_cache
                .update(cx, |cache, _| cache.forget_view(view));
            self.artist = None;
            self.tracks = Arc::default();
            self.popular_view = Arc::default();
            self.popular_expanded = false;
            self.albums = Vec::new();
            self.album_ids = HashSet::new();
            self.next_album_offset = None;
            self.album_total = 0;
            self.auto_load_albums = false;
            self.album_error = None;
            self.album_request = None;
            self.loaded = false;
            self.loaded_at = None;
            self.content_layout = None;
            self.pending_album_anchor = None;
            self.header_motion.update(cx, |header, cx| {
                header.name = self
                    .reference
                    .as_ref()
                    .expect("artist reference was set above")
                    .name
                    .clone();
                header.artwork = None;
                header.listeners = None;
                header.listeners_loading = false;
                header.reset(cx);
            });
            self.monthly_listeners = None;
            self.listeners_request = None;
            self.banner_url = None;
            // Never the last artist's photo or colour.
            self.hero.reset();
            self.track_list
                .update(cx, |list, cx| list.set_palette(None, cx));
            self.releases = ReleaseView::default();
            self.all_state.reset(0);
        } else if retrying_failure {
            self.loaded = false;
        }
        if should_refresh {
            self.album_request = None;
            self.album_error = None;
            self.next_album_offset = None;
            let listeners_of = source_id.clone();
            let reply = request(&self.backend, |respond| BackendCommand::LoadArtist {
                source_id,
                respond,
            });
            self.load_monthly_listeners(listeners_of, cx);
            self.request = Some(cx.spawn(async move |this, cx| {
                let result = reply.await;
                let _ = this.update(cx, |page, cx| {
                    page.request = None;
                    match result {
                        Ok((artist, tracks, albums)) => {
                            page.header_motion.update(cx, |header, cx| {
                                header.name = artist.name.clone();
                                header.artwork = artist.artwork_url.clone();
                                cx.notify();
                            });
                            page.artist = Some(artist);
                            page.tracks = tracks.into();
                            page.refresh_popular_view();
                            page.albums = Vec::new();
                            page.album_ids = HashSet::new();
                            page.append_album_page(albums);
                            page.loaded = true;
                            page.error = None;
                            page.loaded_at = Some(SystemTime::now());
                            cx.emit(PageEvent::Loaded);
                        }
                        Err(error) => {
                            if !page.loaded {
                                page.loaded = true;
                                page.error = Some(error.clone());
                            }
                            cx.emit(PageEvent::Failed(error));
                        }
                    }
                    cx.notify();
                });
            }));
        }
        cx.notify();
        !same_artist
    }

    pub(super) fn clear(&mut self, cx: &mut Context<Self>) {
        let view = cx.entity_id();
        self.image_cache
            .update(cx, |cache, _| cache.forget_view(view));
        self.request = None;
        self.track_list.update(cx, |list, cx| list.clear(cx));
        self.content_layout = None;
        self.content_state.reset(0);
        self.pending_album_anchor = None;
        self.releases = ReleaseView::default();
        self.all_state.reset(0);
        self.reference = None;
        self.artist = None;
        self.tracks = Arc::default();
        self.popular_view = Arc::default();
        self.popular_expanded = false;
        self.albums = Vec::new();
        self.album_ids = HashSet::new();
        self.next_album_offset = None;
        self.album_total = 0;
        self.auto_load_albums = false;
        self.album_error = None;
        self.album_request = None;
        self.loaded = false;
        self.error = None;
        self.loaded_at = None;
        cx.notify();
    }

    fn append_album_page(&mut self, result: model::ArtistAlbumPage) {
        let before = self.albums.len();
        let anchor = self.content_state.logical_scroll_top();
        let columns = self
            .content_layout
            .map_or(self.content_columns, |layout| layout.2);
        let mut anchored_album = anchor
            .item_ix
            .checked_sub(2)
            .and_then(|row| row.checked_mul(columns))
            .filter(|index| *index < before);
        let original_anchor = anchored_album;
        for album in result.albums {
            if !self.album_ids.insert(album.source_id.clone()) {
                continue;
            }
            let key = album_release_key(&album);
            // The normal newest-first response appends in O(1). Only an
            // out-of-order release needs a binary search and an in-place move.
            let index = if self
                .albums
                .last()
                .is_none_or(|last| album_release_key(last) >= key)
            {
                self.albums.len()
            } else {
                self.albums
                    .partition_point(|existing| album_release_key(existing) >= key)
            };
            if let Some(anchored) = anchored_album.as_mut()
                && index <= *anchored
            {
                *anchored += 1;
            }
            self.albums.insert(index, album);
        }
        if anchored_album != original_anchor {
            self.pending_album_anchor = anchored_album.map(|index| gpui_kit::ListOffset {
                item_ix: 2 + index / columns,
                offset_in_item: anchor.offset_in_item,
            });
        }
        self.next_album_offset = result.next_offset;
        self.album_total = result.total;
        // A page with no new usable IDs must not automatically drain the
        // catalog. Leave an explicit continuation button for that case.
        self.auto_load_albums = self.albums.len() > before;
    }

    fn load_more_albums(&mut self, cx: &mut Context<Self>) {
        if !self.loaded
            || self.error.is_some()
            || self.album_request.is_some()
            || self.request.is_some()
        {
            return;
        }
        let Some(offset) = self.next_album_offset else {
            return;
        };
        let Some(source_id) = self
            .reference
            .as_ref()
            .and_then(|artist| artist.source_id.clone())
        else {
            return;
        };
        self.album_error = None;
        let reply = request(&self.backend, {
            let source_id = source_id.clone();
            move |respond| BackendCommand::LoadArtistAlbums {
                source_id,
                offset,
                respond,
            }
        });
        self.album_request = Some(cx.spawn(async move |this, cx| {
            let result = reply.await;
            let _ = this.update(cx, |page, cx| {
                if page
                    .reference
                    .as_ref()
                    .and_then(|artist| artist.source_id.as_deref())
                    != Some(source_id.as_str())
                    || page.next_album_offset != Some(offset)
                {
                    return;
                }
                page.album_request = None;
                match result {
                    Ok(result) => page.append_album_page(result),
                    Err(error) => page.album_error = Some(error),
                }
                cx.notify();
            });
        }));
        cx.notify();
    }

    /// Takes in the shelves Spotify listed for the artist, or goes back to the
    /// plain release grid when it listed none.
    fn set_release_shelves(
        &mut self,
        shelves: Option<model::ArtistReleases>,
        cx: &mut Context<Self>,
    ) {
        if self.releases.shelves == shelves {
            return;
        }
        if let Some(shelves) = &shelves {
            // Keep a shelf the listener chose while it still has releases.
            if self.releases.shelves.is_none()
                || ReleaseView::first_tab(shelves) != self.releases.tab
                    && self.releases.tab.shelf(shelves).is_empty()
            {
                self.releases.tab = ReleaseView::first_tab(shelves);
            }
        } else {
            self.releases.show_all = false;
        }
        self.releases.shelves = shelves;
        cx.notify();
    }

    fn select_release_tab(&mut self, tab: ReleaseTab, cx: &mut Context<Self>) {
        if self.releases.tab != tab {
            self.releases.tab = tab;
            cx.notify();
        }
    }

    fn open_all_releases(&mut self, cx: &mut Context<Self>) {
        self.releases.show_all = true;
        // From the top, measured afresh.
        self.releases.listed = (0, false);
        self.releases.guessed_at = px(0.);
        self.all_state.reset(0);
        if !self.releases.started {
            self.load_more_releases(cx);
        }
        cx.notify();
    }

    fn close_all_releases(&mut self, cx: &mut Context<Self>) {
        self.releases.show_all = false;
        cx.notify();
    }

    /// Asks for the next page of "Show all", one at a time. A failure keeps
    /// what is listed and offers a retry.
    fn load_more_releases(&mut self, cx: &mut Context<Self>) {
        let Some(source_id) = self
            .reference
            .as_ref()
            .and_then(|artist| artist.source_id.clone())
        else {
            return;
        };
        if self.releases.request.is_some()
            || (self.releases.started
                && self.releases.next_offset.is_none()
                && self.releases.error.is_none())
        {
            return;
        }
        let offset = self.releases.next_offset.unwrap_or(0);
        self.releases.started = true;
        self.releases.error = None;
        let reply = request(&self.backend, {
            let source_id = source_id.clone();
            move |respond| BackendCommand::LoadArtistReleases {
                source_id,
                offset,
                respond,
            }
        });
        self.releases.request = Some(cx.spawn(async move |this, cx| {
            let result = reply.await;
            let _ = this.update(cx, |page, cx| {
                if page
                    .reference
                    .as_ref()
                    .and_then(|artist| artist.source_id.as_deref())
                    != Some(source_id.as_str())
                {
                    return;
                }
                page.releases.request = None;
                match result {
                    Ok(next) => {
                        page.releases.all.extend(next.releases);
                        page.releases.next_offset = next.next_offset;
                        page.releases.total = next.total;
                    }
                    Err(error) => page.releases.error = Some(error),
                }
                cx.notify();
            });
        }));
        cx.notify();
    }

    /// One release as a card, for a shelf.
    fn release_card(
        &self,
        release: &model::Release,
        index: usize,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let palette = self.page_palette(cx);
        let target = release_ref(release);
        let year = release
            .album
            .release_date
            .as_deref()
            .and_then(|date| date.get(..4))
            .map_or_else(
                || release.label().to_owned(),
                |year| format!("{year} · {}", release.label()),
            );
        components::button(palette, ("artist-release", index))
            .test_support()
            .w(release_art(palette).size + Rems(1.))
            .flex_none()
            .min_w_0()
            .h(tokens::ALBUM_CARD_HEIGHT)
            .p_2()
            .flex_col()
            .items_center()
            .justify_start()
            .rounded_2xl()
            .hover(|style| style.bg(rgb(palette.surface_hover)))
            .child(
                div()
                    .w(release_art(palette).size)
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .items_start()
                    .gap_2p5()
                    .child(components::artwork(
                        palette,
                        &self.image_cache,
                        release.album.artwork_url.as_deref(),
                        release_art(palette),
                        CadenceIcon::MusicNote,
                    ))
                    .child(
                        div()
                            .w_full()
                            .truncate()
                            .text_sm()
                            .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                            .text_color(rgb(palette.text_primary))
                            .child(release.album.name.clone()),
                    )
                    .child(
                        div()
                            .w_full()
                            .truncate()
                            .text_xs()
                            .text_color(rgb(palette.text_muted))
                            .child(year),
                    ),
            )
            .on_click(cx.listener(move |_, _, _, cx| {
                cx.emit(PageEvent::OpenAlbum(target.clone()));
            }))
            .into_any_element()
    }

    /// "Discography", its shelves' names and "Show all".
    fn shelf_heading(&self, shelves: &model::ArtistReleases, cx: &mut Context<Self>) -> AnyElement {
        let palette = self.page_palette(cx);
        let selected = self.releases.tab;
        let chips = ReleaseTab::ALL
            .into_iter()
            .filter(|tab| !tab.shelf(shelves).is_empty())
            .map(|tab| {
                components::pill(palette, tab.id(), tab.label(), tab == selected)
                    .test_support()
                    .aria_selected(tab == selected)
                    .on_click(cx.listener(move |this, _, _, cx| this.select_release_tab(tab, cx)))
            });
        div()
            .px_8()
            .when(palette.apple(), |d| d.px(apple::PAGE_SIDE))
            .w_full()
            .pt_6()
            .pb_3()
            .flex()
            .flex_col()
            .gap_3()
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .id("artist-discography-heading")
                            .test_support()
                            .text_xl()
                            .when(palette.apple(), |title| title.text_size(apple::rems(15.5)))
                            .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                            .text_color(rgb(palette.text_primary))
                            .map(|heading| components::heading_face(heading, palette))
                            .child("Discography"),
                    )
                    .child(
                        components::button(palette, "artist-show-all")
                            .test_support()
                            .h_8()
                            .px_3()
                            .rounded_lg()
                            .text_sm()
                            .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                            .text_color(rgb(palette.text_muted))
                            .map(|chip| {
                                if palette.y2k() {
                                    y2k::button(chip, palette, false)
                                        .rounded_full()
                                        .text_color(rgb(palette.text))
                                } else if palette.new_look() {
                                    new_look::button(chip, palette, false)
                                        .rounded_full()
                                        .px_3p5()
                                        .text_color(rgb(palette.text_primary))
                                } else {
                                    chip.hover(|style| {
                                        style
                                            .bg(rgb(palette.surface_hover))
                                            .text_color(rgb(palette.text_primary))
                                    })
                                }
                            })
                            .child("Show all")
                            .on_click(cx.listener(|this, _, _, cx| this.open_all_releases(cx))),
                    ),
            )
            .child(div().flex().flex_wrap().gap_2().children(chips))
            .into_any_element()
    }

    /// The row of cards under the shelf's name: as many as fit.
    fn shelf_row(
        &self,
        shelves: &model::ArtistReleases,
        columns: usize,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let mut cards = div()
            .px_8()
            .when(appearance::Appearance::palette(cx).apple(), |d| {
                d.px(apple::PAGE_SIDE - Rems(0.5))
            })
            .h(tokens::ALBUM_CARD_HEIGHT + Rems(0.5))
            .w_full()
            .flex()
            .items_start()
            .gap_2();
        for (index, release) in self
            .releases
            .tab
            .shelf(shelves)
            .iter()
            .take(columns)
            .enumerate()
        {
            cards = cards.child(self.release_card(release, index, cx));
        }
        cards.into_any_element()
    }

    /// The "Show all" page: every release, newest first, one to a row.
    fn all_header(&self, cx: &mut Context<Self>) -> AnyElement {
        let palette = self.page_palette(cx);
        {
            let name = self.reference.as_ref().map_or_else(
                || SharedString::from("Artist"),
                |artist| artist.name.clone(),
            );
            let detail = if self.releases.total > 0 {
                format!(
                    "{} releases · newest first",
                    profile::thousands(u64::from(self.releases.total))
                )
            } else {
                "Newest first".to_owned()
            };
            div()
                .w_full()
                .px_8()
                .when(palette.apple(), |d| d.px(apple::PAGE_SIDE))
                .pt(components::toolbar_overlap(palette) + Rems(1.))
                .pb_4()
                .flex()
                .flex_col()
                .items_start()
                .gap_2()
                .child(
                    components::button(palette, "artist-releases-back")
                        .test_support()
                        .h_8()
                        .pl_1()
                        .pr_3()
                        .gap_1()
                        .rounded_lg()
                        .text_sm()
                        .text_color(rgb(palette.text_muted))
                        .hover(|style| {
                            style
                                .bg(rgb(palette.surface_hover))
                                .text_color(rgb(palette.text_primary))
                        })
                        .child(components::icon(
                            CadenceIcon::ChevronLeft,
                            Rems(1.),
                            palette.text_muted,
                        ))
                        .child(name)
                        .on_click(cx.listener(|this, _, _, cx| this.close_all_releases(cx))),
                )
                .child(
                    components::page_title(palette, "Discography")
                        .font_weight(gpui_kit::FontWeight::BOLD),
                )
                .child(components::page_detail(palette, detail))
                .into_any_element()
        }
    }

    fn all_item(&mut self, index: usize, cx: &mut Context<Self>) -> AnyElement {
        let palette = self.page_palette(cx);
        if let Some(release) = self.releases.all.get(index).cloned() {
            let target = release_ref(&release);
            return div()
                .w_full()
                .px_8()
                .when(palette.apple(), |d| d.px(apple::PAGE_SIDE))
                .h(tokens::RELEASE_ROW_HEIGHT)
                .child(
                    components::button(palette, ("release-row", index))
                        .test_support()
                        .size_full()
                        .px_3()
                        .gap_3()
                        .justify_start()
                        .rounded_xl()
                        .hover(|style| style.bg(rgb(palette.surface_hover)))
                        .child(components::artwork(
                            palette,
                            &self.image_cache,
                            release
                                .thumb_url
                                .as_deref()
                                .or(release.album.artwork_url.as_deref()),
                            tokens::RELEASE_ROW_ARTWORK,
                            CadenceIcon::MusicNote,
                        ))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .flex()
                                .flex_col()
                                .items_start()
                                .gap_0p5()
                                .child(
                                    div()
                                        .w_full()
                                        .truncate()
                                        .text_sm()
                                        .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                                        .text_color(rgb(palette.text_primary))
                                        .child(release.album.name.clone()),
                                )
                                .child(
                                    div()
                                        .w_full()
                                        .truncate()
                                        .text_xs()
                                        .text_color(rgb(palette.text_muted))
                                        .child(release_detail(&release)),
                                ),
                        )
                        .on_click(cx.listener(move |_, _, _, cx| {
                            cx.emit(PageEvent::OpenAlbum(target.clone()));
                        })),
                )
                .into_any_element();
        }
        self.releases_footer(cx)
    }

    /// The end of "Show all": a loading line, a failure with Retry, or the
    /// trigger that asks for the next page as it scrolls into view.
    fn releases_footer(&self, cx: &mut Context<Self>) -> AnyElement {
        let palette = self.page_palette(cx);
        let error = self.releases.error.clone();
        let loading =
            self.releases.request.is_some() || (!self.releases.started && error.is_none());
        div()
            .id("artist-releases-footer")
            .test_support()
            .relative()
            .w_full()
            .h(tokens::RELEASE_ROW_HEIGHT * 2.)
            .px_8()
            .when(palette.apple(), |d| d.px(apple::PAGE_SIDE))
            .flex()
            .items_center()
            .gap_3()
            .when(loading, |footer| {
                footer.child(components::page_detail(palette, "Loading releases…"))
            })
            .when(error.is_some() && !loading, |footer| {
                footer
                    .child(components::page_detail(
                        palette,
                        "Couldn't load the releases",
                    ))
                    .child(
                        components::button(palette, "artist-releases-retry")
                            .test_support()
                            .h_10()
                            .px_3()
                            .rounded_lg()
                            .text_color(rgb(palette.text_primary))
                            .hover(|style| style.bg(rgb(palette.surface_hover)))
                            .child("Retry")
                            .on_click(cx.listener(|this, _, _, cx| this.load_more_releases(cx))),
                    )
            })
            .child(
                gpui_kit::canvas(
                    {
                        let page = cx.weak_entity();
                        move |bounds, window, cx| {
                            // Only a footer actually in view asks for the next page.
                            if !bounds.intersects(&window.content_mask().bounds) {
                                return;
                            }
                            let ready = page
                                .read_with(cx, |page, _| {
                                    page.releases.show_all
                                        && page.releases.request.is_none()
                                        && page.releases.error.is_none()
                                        && (page.releases.next_offset.is_some()
                                            || !page.releases.started)
                                })
                                .unwrap_or(false);
                            if ready {
                                let page = page.clone();
                                cx.defer(move |cx| {
                                    let _ = page.update(cx, |page, cx| {
                                        if page.releases.show_all {
                                            page.load_more_releases(cx);
                                        }
                                    });
                                });
                            }
                        }
                    },
                    |_, _, _, _| {},
                )
                .absolute()
                .inset_0()
                .size_full(),
            )
            .into_any_element()
    }

    /// Keeps the "Show all" list's item count in step with what is loaded.
    fn sync_all_state(&mut self, window: &Window) {
        let rows = self.releases.all.len();
        let footer = self.releases.has_footer();
        let (old_rows, old_footer) = self.releases.listed;
        let count = rows + usize::from(footer);
        if self.all_state.item_count() == 0 {
            self.all_state.reset(count);
        } else if (old_rows, old_footer) != (rows, footer) {
            let previous = old_rows + usize::from(old_footer);
            self.all_state.splice(old_rows..previous, count - old_rows);
        }
        self.releases.listed = (rows, footer);
        let width = self.all_state.viewport_bounds().size.width;
        if width > px(0.) && width != self.releases.guessed_at {
            let _ = self
                .all_state
                .clone()
                .with_uniform_item_height(tokens::RELEASE_ROW_HEIGHT.to_pixels(window.rem_size()));
            self.releases.guessed_at = width;
        }
    }

    fn discography_footer(&self, columns: usize, cx: &mut Context<Self>) -> AnyElement {
        let palette = self.page_palette(cx);
        let error = self.album_error.clone();
        let loading = self.album_request.is_some();
        let label = if error.is_some() {
            "Retry"
        } else if loading {
            "Loading releases…"
        } else {
            "Load more releases"
        };
        // Constant height, so the list never re-measures when a page starts
        // or finishes loading; the releases on their way fill the same space.
        div()
            .id("artist-discography-footer")
            .test_support()
            .relative()
            .w_full()
            .h(tokens::ALBUM_CARD_HEIGHT + Rems(0.5))
            .px_8()
            .flex()
            .flex_col()
            .when(loading, |footer| {
                footer.child(album_skeleton_row(palette, columns))
            })
            .when(!loading, |footer| {
                footer.child(
                    div()
                        .h_16()
                        .flex()
                        .items_center()
                        .gap_3()
                        .when(error.is_some(), |row| {
                            row.child(components::page_detail(
                                palette,
                                "Couldn't load more releases",
                            ))
                        })
                        .child(
                            components::button(palette, "artist-load-more")
                                .test_support()
                                .h_10()
                                .px_3()
                                .rounded_lg()
                                .text_color(rgb(palette.text_primary))
                                .when(!loading, |button| {
                                    button.hover(|style| style.bg(rgb(palette.surface_hover)))
                                })
                                .child(label)
                                .when_some(error, |button, error| {
                                    button.tooltip(move |window, cx| {
                                        gpui_kit::component::tooltip::Tooltip::new(error.clone())
                                            .build(window, cx)
                                    })
                                })
                                .on_click(cx.listener(|this, _, _, cx| this.load_more_albums(cx))),
                        ),
                )
            })
            .child(
                gpui_kit::canvas(
                    {
                        let page = cx.weak_entity();
                        move |bounds, window, cx| {
                            // Layout/overscan can construct a footer before it is on
                            // screen. Only its actually clipped viewport triggers work.
                            if !bounds.intersects(&window.content_mask().bounds) {
                                return;
                            }
                            let candidate = page
                                .read_with(cx, |page, _| {
                                    (page.auto_load_albums
                                        && page.album_request.is_none()
                                        && page.request.is_none()
                                        && page.album_error.is_none())
                                    .then(|| {
                                        page.reference
                                            .as_ref()
                                            .and_then(|artist| artist.source_id.clone())
                                            .zip(page.next_album_offset)
                                    })
                                    .flatten()
                                })
                                .ok()
                                .flatten();
                            if let Some((id, offset)) = candidate {
                                let page = page.clone();
                                cx.defer(move |cx| {
                                    let _ = page.update(cx, |page, cx| {
                                        if page
                                            .reference
                                            .as_ref()
                                            .and_then(|artist| artist.source_id.as_deref())
                                            == Some(id.as_str())
                                            && page.next_album_offset == Some(offset)
                                            && page.album_error.is_none()
                                        {
                                            page.load_more_albums(cx);
                                        }
                                    });
                                });
                            }
                        }
                    },
                    |_, _, _, _| {},
                )
                .absolute()
                .inset_0()
                .size_full(),
            )
            .into_any_element()
    }

    /// Popular tracks form one small, naturally sized block. Release rows are
    /// virtualized in the same scroll area, so a large discography stays cheap.
    fn content_item(
        &mut self,
        index: usize,
        columns: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let palette = self.page_palette(cx);
        if index == 0 {
            let look = appearance::Appearance::palette(cx);
            let header = if look.new_look() || look.apple() {
                self.hero(window, cx)
            } else {
                self.header(window, cx)
            };
            return if self.loaded && self.error.is_none() {
                div()
                    .relative()
                    .w_full()
                    .flex()
                    .flex_col()
                    .child(header)
                    .child(self.popular(cx))
                    .into_any_element()
            } else {
                header
            };
        }
        if !self.loaded {
            let rows = components::list_skeleton_rows(palette, 3);
            return div()
                .px_8()
                .when(palette.apple(), |d| d.px(apple::PAGE_SIDE))
                // New keeps the heading's place, so nothing moves when the
                // songs arrive.
                .map(|page| {
                    let look = appearance::Appearance::palette(cx);
                    if look.new_look() || look.apple() {
                        page.child(
                            div()
                                .flex()
                                .flex_col()
                                .gap_3()
                                .child(popular_heading(palette))
                                .child(rows),
                        )
                    } else {
                        page.child(rows)
                    }
                })
                .child(
                    div()
                        .mt_6()
                        .mb_3()
                        .h_5()
                        .w(Rems(8.))
                        .rounded_md()
                        .bg(rgb(palette.control)),
                )
                .child(album_skeleton_row(palette, columns))
                .into_any_element();
        }
        if let Some(error) = &self.error {
            return components::empty_state(
                palette,
                CadenceIcon::Person,
                "Couldn’t open this artist",
                Some(error.to_string().into()),
            )
            .into_any_element();
        }
        let heading = |id, title| {
            div()
                .id(id)
                .test_support()
                .text_xl()
                .when(palette.apple(), |title| title.text_size(apple::rems(15.5)))
                .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                .text_color(rgb(palette.text_primary))
                .map(|heading| components::heading_face(heading, palette))
                .child(title)
        };
        if let Some(shelves) = self.releases.shelves.take() {
            let element = if index == 1 {
                self.shelf_heading(&shelves, cx)
            } else {
                self.shelf_row(&shelves, columns, cx)
            };
            self.releases.shelves = Some(shelves);
            return element;
        }
        if index == 1 {
            return div()
                .px_8()
                .when(palette.apple(), |d| d.px(apple::PAGE_SIDE))
                .w_full()
                .pt_6()
                .pb_3()
                .flex()
                .flex_col()
                .gap_3()
                .child(heading("artist-discography-heading", "Discography"))
                .when(self.albums.is_empty(), |section| {
                    section.child(components::page_detail(palette, "No releases available"))
                })
                .into_any_element();
        }
        if index == 2 + self.albums.len().div_ceil(columns) {
            return self.discography_footer(columns, cx);
        }
        let start = (index - 2) * columns;
        let end = (start + columns).min(self.albums.len());
        let mut cards = div()
            .px_8()
            .when(palette.apple(), |d| d.px(apple::PAGE_SIDE))
            .h(tokens::ALBUM_CARD_HEIGHT + Rems(0.5))
            .w_full()
            .flex()
            .items_start()
            .gap_2();
        for album_index in start..end {
            cards = cards.child(self.album_card(&self.albums[album_index], album_index, cx));
        }
        // The last row's empty slots are where the next releases will land:
        // while they load, those slots show placeholders too.
        let loading_more = self.album_request.is_some();
        for _ in end..start + columns {
            cards = cards.child(if loading_more {
                album_skeleton_card(palette)
            } else {
                div().w(release_art(palette).size + Rems(1.))
            });
        }
        cards.into_any_element()
    }

    /// Rebuilds the rows on screen. Runs when tracks arrive or the toggle is
    /// pressed, never per frame, so the list sees one stable `Arc`.
    fn refresh_popular_view(&mut self) {
        let shown = self.tracks.clone();
        self.popular_view = if self.popular_expanded || shown.len() <= POPULAR_COLLAPSED {
            shown
        } else {
            shown[..POPULAR_COLLAPSED].into()
        };
    }

    fn popular(&self, cx: &mut Context<Self>) -> AnyElement {
        let palette = self.page_palette(cx);
        div()
            .px_8()
            .when(palette.apple(), |d| d.px(apple::PAGE_SIDE))
            .w_full()
            .flex()
            .flex_col()
            .gap_3()
            .child(popular_heading(palette))
            .when(self.tracks.is_empty(), |section| {
                section.child(components::page_detail(
                    palette,
                    "No popular tracks available",
                ))
            })
            .when(!self.tracks.is_empty(), |section| {
                section.child(self.track_list.clone())
            })
            .when(self.tracks.len() > POPULAR_COLLAPSED, |section| {
                let expanded = self.popular_expanded;
                let hidden = self.tracks.len() - POPULAR_COLLAPSED;
                section.child(
                    components::bare_button("artist-popular-toggle")
                        .test_support()
                        .self_start()
                        .ml_3()
                        .px_2()
                        .py_1p5()
                        .gap_1p5()
                        .rounded_lg()
                        .text_size(tokens::BODY_TEXT)
                        .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                        .text_color(rgb(palette.text_primary))
                        .hover(|style| style.bg(rgb(palette.surface_hover)))
                        .child(if expanded {
                            "Show fewer".to_owned()
                        } else {
                            format!("Show {hidden} more")
                        })
                        .child(components::icon(
                            if expanded {
                                CadenceIcon::ChevronUp
                            } else {
                                CadenceIcon::ChevronDown
                            },
                            tokens::INLINE_ICON,
                            palette.text_primary,
                        ))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.popular_expanded = !this.popular_expanded;
                            this.refresh_popular_view();
                            // Item 0 holds the popular rows, so re-measure only it.
                            this.content_state.splice(0..1, 1);
                            cx.notify();
                        })),
                )
            })
            .into_any_element()
    }

    fn album_card(&self, album: &model::Album, index: usize, cx: &mut Context<Self>) -> AnyElement {
        let palette = self.page_palette(cx);
        let year = album
            .release_date
            .as_deref()
            .and_then(|date| date.get(..4))
            .unwrap_or("Release")
            .to_owned();

        let source_id = album.source_id.clone();
        components::button(palette, ("artist-album", index))
            .test_support()
            .w(release_art(palette).size + Rems(1.))
            .flex_none()
            .min_w_0()
            .h(tokens::ALBUM_CARD_HEIGHT)
            .p_2()
            .flex_col()
            .items_center()
            .justify_start()
            .rounded_2xl()
            .hover(|style| style.bg(rgb(palette.surface_hover)))
            .child(
                div()
                    .w(release_art(palette).size)
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .items_start()
                    .gap_2p5()
                    .child(components::artwork(
                        palette,
                        &self.image_cache,
                        album.artwork_url.as_deref(),
                        release_art(palette),
                        CadenceIcon::MusicNote,
                    ))
                    .child(
                        div()
                            .w_full()
                            .truncate()
                            .text_sm()
                            .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                            .text_color(rgb(palette.text_primary))
                            .child(album.name.clone()),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(rgb(palette.text_muted))
                            .child(year),
                    ),
            )
            .on_click(cx.listener(move |this, _, _, cx| {
                if let Some(album) = this
                    .albums
                    .get(index)
                    .filter(|album| album.source_id == source_id)
                    .or_else(|| {
                        this.albums
                            .iter()
                            .find(|album| album.source_id == source_id)
                    })
                {
                    cx.emit(PageEvent::OpenAlbum(model::AlbumRef {
                        name: album.name.clone(),
                        source_id: Some(album.source_id.clone()),
                        spotify_uri: album.spotify_uri.clone(),
                        artwork_url: album.artwork_url.clone(),
                    }));
                }
            }))
            .into_any_element()
    }
}

/// One album and its tracks.
pub(super) struct AlbumPage {
    previous: Option<AlbumSnapshot>,
    backend: BackendHandle,
    reference: Option<model::AlbumRef>,
    album: Option<model::Album>,
    tracks: Arc<[model::Track]>,
    loaded: bool,
    error: Option<SharedString>,
    loaded_at: Option<SystemTime>,
    request: Option<gpui_kit::Task<()>>,
    /// Asked for beside the songs, and left out when Spotify does not say.
    plays_request: Option<gpui_kit::Task<()>>,
    player: Entity<player::Player>,
    library: Entity<library::Library>,
    image_cache: Entity<image_cache::BoundedImageCache>,
    track_list: Entity<TrackList>,
    /// The page's scroll position: the header and songs scroll together.
    rows: track_list::PageRows,
    more: MoreMenu,
    /// Only present while a review is open, so it costs nothing at rest.
    review: Option<Entity<review::ReviewList>>,
    review_subscriptions: Vec<Subscription>,
    _list_subscription: Subscription,
    _list_observer: Subscription,
}

impl EventEmitter<PageEvent> for AlbumPage {}

impl AlbumPage {
    /// Which album the page is showing, as it was asked for.
    pub(super) fn shown(&self) -> Option<model::AlbumRef> {
        self.reference.clone()
    }

    pub(super) fn cover_url(&self) -> Option<String> {
        self.album
            .as_ref()
            .and_then(|album| album.artwork_url.clone())
            .or_else(|| self.reference.as_ref()?.artwork_url.clone())
    }

    pub(super) fn new(backend: BackendHandle, cx: &mut Context<Self>) -> Self {
        let track_list = cx.new(|cx| TrackList::new(cx).with_plays_column());
        Self {
            previous: None,
            backend,
            reference: None,
            album: None,
            tracks: Arc::default(),
            loaded: false,
            error: None,
            loaded_at: None,
            request: None,
            plays_request: None,
            player: services::AppServices::player(cx),
            library: services::AppServices::library(cx),
            image_cache: services::AppServices::image_cache(cx),
            more: MoreMenu::default(),
            review: None,
            review_subscriptions: Vec::new(),
            rows: track_list::PageRows::new(cx, |_, _| {}),
            // The list is drawn by this page, so a change to it redraws this.
            _list_observer: cx.observe(&track_list, |_, _, cx| cx.notify()),
            _list_subscription: page::forward(&track_list, cx),
            track_list,
        }
    }

    /// Takes down any open row menu, for a route change no click drove.
    pub(super) fn close_menus(&mut self, cx: &mut Context<Self>) {
        self.more.close();
        self.track_list.update(cx, |list, cx| list.close_menu(cx));
    }

    fn end_review(&mut self) {
        self.review = None;
        self.review_subscriptions.clear();
    }

    /// Opens review mode, resuming any saved progress, or closes it. Progress
    /// is saved as each rating is locked in, so closing loses nothing.
    fn toggle_review(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.review.is_some() {
            self.end_review();
            cx.notify();
            return;
        }
        let Some(source_id) = self
            .reference
            .as_ref()
            .and_then(|reference| reference.source_id.clone())
        else {
            return;
        };
        let Some(album) = self.album.as_ref() else {
            return;
        };
        if self.tracks.is_empty() {
            return;
        }
        let artist = album
            .artists
            .iter()
            .map(|artist| artist.name.as_ref())
            .collect::<Vec<_>>()
            .join(", ");
        let saved = services::AppServices::load_album_review(&source_id, cx);
        let (title, tracks) = (album.name.clone(), self.tracks.clone());
        let year = album
            .release_date
            .as_deref()
            .and_then(|date| date.get(..4))
            .map(str::to_owned);
        let artwork_url = album.artwork_url.clone().map(|url| url.to_string());
        let details = review::ReviewAlbum {
            id: source_id,
            title,
            artist: artist.into(),
            year,
            artwork_url,
        };
        let review = cx.new(|cx| review::ReviewList::new(details, tracks, saved, window, cx));
        self.review_subscriptions = vec![
            cx.observe(&review, |_, _, cx| cx.notify()),
            cx.subscribe(&review, |this, _, event: &review::ReviewEvent, cx| {
                let review::ReviewEvent::Play(index) = event;
                if *index < this.tracks.len() {
                    let tracks = this.tracks.to_vec();
                    this.player
                        .update(cx, |player, cx| player.play_context(tracks, *index, cx));
                }
            }),
        ];
        // Start playing at the first unrated track, unless the review is done.
        let (cursor, complete) = {
            let review = review.read(cx);
            (review.cursor(), review.complete())
        };
        if !complete {
            let tracks = self.tracks.to_vec();
            self.player
                .update(cx, |player, cx| player.play_context(tracks, cursor, cx));
        }
        review.update(cx, |review, cx| review.focus(window, cx));
        self.review = Some(review);
        cx.notify();
    }

    #[cfg(test)]
    pub(super) fn hear_review_track(&mut self, cx: &mut Context<Self>) {
        if let Some(review) = &self.review {
            review.update(cx, |review, cx| review.hear_open_track(cx));
        }
    }

    /// Starts the page's contents from the top, if there is anything to play.
    pub(super) fn play(&mut self, tracks: &Arc<[model::Track]>, cx: &mut Context<Self>) {
        if tracks.is_empty() {
            return;
        }
        let tracks = tracks.to_vec();
        self.player
            .update(cx, |player, cx| player.play_context(tracks, 0, cx));
    }

    fn play_shuffled(&mut self, tracks: &Arc<[model::Track]>, cx: &mut Context<Self>) {
        if tracks.is_empty() {
            return;
        }
        let mut tracks = tracks.to_vec();
        self.player.update(cx, |player, cx| {
            player.shuffle_list(&mut tracks, cx);
            player.play_context(tracks, 0, cx)
        });
    }

    /// Queues the whole album right after the current song.
    fn queue(&mut self, tracks: &Arc<[model::Track]>, cx: &mut Context<Self>) {
        let tracks = tracks.to_vec();
        self.player
            .update(cx, |player, cx| player.queue_tracks(tracks, cx));
    }

    /// Queues the whole album behind the songs already queued by hand.
    fn queue_after(&mut self, tracks: &Arc<[model::Track]>, cx: &mut Context<Self>) {
        let tracks = tracks.to_vec();
        self.player
            .update(cx, |player, cx| player.queue_tracks_after(tracks, cx));
    }

    /// Shows `album`, refetching unless the cached copy is still fresh.
    /// Reports whether this is a different album than the one already shown.
    pub(super) fn open(&mut self, album: model::AlbumRef, cx: &mut Context<Self>) -> bool {
        let Some(source_id) = album.source_id.clone() else {
            return false;
        };
        let same_album = self
            .reference
            .as_ref()
            .and_then(|album| album.source_id.as_deref())
            == Some(source_id.as_str());
        if !same_album {
            self.end_review();
            let previous = self.previous.take();
            self.previous = self
                .reference
                .clone()
                .filter(|_| self.loaded && self.error.is_none() && can_retain_tracks(&self.tracks))
                .zip(self.loaded_at)
                .map(|(reference, loaded_at)| AlbumSnapshot {
                    reference,
                    album: self.album.clone(),
                    tracks: self.tracks.clone(),
                    scroll: self.rows.offset(),
                    loaded_at,
                });
            self.request = None;
            if let Some(saved) = previous.filter(|saved| {
                saved.reference.source_id == album.source_id
                    && catalog_data_is_fresh(Some(saved.loaded_at))
            }) {
                self.reference = Some(album);
                self.album = saved.album;
                self.tracks = saved.tracks;
                self.loaded_at = Some(saved.loaded_at);
                self.loaded = true;
                self.error = None;
                self.track_list.update(cx, |list, cx| {
                    list.show(
                        (ElementId::from("album-tracks"), source_id.clone()),
                        self.tracks.clone(),
                        cx,
                    );
                    list.set_current_album_id(Some(source_id.clone()), cx);
                });
                self.rows.restore(saved.scroll);
                self.load_plays(source_id.clone(), cx);
                cx.notify();
                return true;
            }
        }
        let retrying_failure = same_album && self.error.is_some();
        let loading = self.request.is_some();
        let should_refresh = !same_album || (!loading && !catalog_data_is_fresh(self.loaded_at));
        self.reference = Some(album);
        self.error = None;
        self.track_list.update(cx, |list, cx| {
            list.set_current_album_id(Some(source_id.clone()), cx)
        });
        if !same_album {
            self.track_list.update(cx, |list, cx| list.clear(cx));
            self.album = None;
            self.tracks = Arc::default();
            self.loaded = false;
            self.loaded_at = None;
        } else if retrying_failure {
            self.loaded = false;
        }
        if should_refresh {
            self.load_plays(source_id.clone(), cx);
            let reply = request(&self.backend, |respond| BackendCommand::LoadAlbum {
                source_id,
                respond,
            });
            self.request = Some(cx.spawn(async move |this, cx| {
                let result = reply.await;
                let _ = this.update(cx, |page, cx| {
                    page.request = None;
                    match result {
                        Ok((album, tracks)) => {
                            page.album = Some(album);
                            page.tracks = tracks.into();
                            page.loaded = true;
                            page.error = None;
                            page.loaded_at = Some(SystemTime::now());
                            cx.emit(PageEvent::Loaded);
                        }
                        Err(error) => {
                            if !page.loaded {
                                page.loaded = true;
                                page.error = Some(error.clone());
                            }
                            cx.emit(PageEvent::Failed(error));
                        }
                    }
                    cx.notify();
                });
            }));
        }
        cx.notify();
        !same_album
    }

    /// Asks for the plays of the album's songs; a failure leaves them out.
    fn load_plays(&mut self, source_id: String, cx: &mut Context<Self>) {
        let reply = request(&self.backend, |respond| BackendCommand::LoadAlbumPlays {
            source_id,
            respond,
        });
        self.plays_request = Some(cx.spawn(async move |this, cx| {
            let result = reply.await;
            let _ = this.update(cx, |page, cx| {
                page.plays_request = None;
                match result {
                    Ok(plays) => page
                        .track_list
                        .update(cx, |list, cx| list.set_plays(plays, cx)),
                    Err(error) => log::debug!("album: no plays: {error}"),
                }
            });
        }));
    }

    pub(super) fn clear(&mut self, cx: &mut Context<Self>) {
        self.previous = None;
        self.plays_request = None;
        self.end_review();
        self.track_list.update(cx, |list, cx| list.clear(cx));
        self.request = None;
        self.reference = None;
        self.album = None;
        self.tracks = Arc::default();
        self.loaded = false;
        self.error = None;
        self.loaded_at = None;
        self.track_list
            .update(cx, |list, cx| list.set_current_album_id(None, cx));
        cx.notify();
    }
}

/// The best match of a search, by where it stands in its list.
#[derive(Clone, Copy)]
enum Top {
    Artist(usize),
    Album(usize),
    Track(usize),
}

impl SearchPage {
    fn filter_chips(&self, palette: CadencePalette, cx: &mut Context<Self>) -> impl IntoElement {
        let chips = [
            (SearchFilter::All, "All"),
            (SearchFilter::Songs, "Songs"),
            (SearchFilter::Artists, "Artists"),
            (SearchFilter::Albums, "Albums"),
        ];
        div()
            .id("search-filters")
            .flex()
            .flex_wrap()
            .gap_2()
            .children(
                chips
                    .into_iter()
                    .enumerate()
                    .map(|(index, (filter, label))| {
                        components::pill(
                            palette,
                            ("search-filter", index),
                            label,
                            self.filter == filter,
                        )
                        // Apple's chips are as small as the sidebar's.
                        .when(palette.apple(), |chip| {
                            chip.h(apple::rems(26.))
                                .px(apple::rems(11.))
                                .text_size(apple::rems(11.5))
                        })
                        .test_support()
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if this.filter != filter {
                                this.filter = filter;
                                this.scroll.set_offset(point(px(0.), px(0.)));
                                cx.notify();
                            }
                        }))
                    }),
            )
    }

    /// The single best match to feature: the one Spotify names for this
    /// listener, else an artist or album named exactly like the query, else
    /// the first artist, else the first album.
    fn top_result(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let query = self.results_query.trim().to_lowercase();
        let named = self.top.as_ref().and_then(|top| match top {
            model::SearchTop::Artist(id) => self
                .artists
                .iter()
                .position(|artist| artist.source_id == *id)
                .map(Top::Artist),
            model::SearchTop::Album(id) => self
                .albums
                .iter()
                .position(|album| album.source_id == *id)
                .map(Top::Album),
            model::SearchTop::Track(id) => self
                .tracks
                .iter()
                .position(|track| track.source_id == *id)
                .map(Top::Track),
        });
        let top = named
            .or_else(|| {
                self.artists
                    .iter()
                    .position(|artist| artist.name.to_lowercase() == query)
                    .map(Top::Artist)
            })
            .or_else(|| {
                self.albums
                    .iter()
                    .position(|album| album.name.to_lowercase() == query)
                    .map(Top::Album)
            })
            .or_else(|| (!self.artists.is_empty()).then_some(Top::Artist(0)))
            .or_else(|| (!self.albums.is_empty()).then_some(Top::Album(0)))?;
        let palette = appearance::Appearance::palette(cx);
        let cache = services::AppServices::image_cache(cx);
        let (name, detail, artwork_url, icon, radius) = match top {
            Top::Artist(index) => {
                let artist = &self.artists[index];
                (
                    artist.name.clone(),
                    "Artist".to_owned(),
                    artist.artwork_url.clone(),
                    CadenceIcon::Person,
                    Rems(3.),
                )
            }
            Top::Track(index) => {
                let track = &self.tracks[index];
                (
                    track.title.clone(),
                    format!("Song · {}", track.artist),
                    track.artwork_url.clone(),
                    CadenceIcon::MusicNote,
                    Rems(0.75),
                )
            }
            Top::Album(index) => {
                let album = &self.albums[index];
                let artists = album
                    .artists
                    .iter()
                    .map(|artist| artist.name.as_str())
                    .collect::<Vec<_>>()
                    .join(", ");
                (
                    album.name.clone(),
                    if artists.is_empty() {
                        "Album".to_owned()
                    } else {
                        format!("Album · {artists}")
                    },
                    album.artwork_url.clone(),
                    CadenceIcon::MusicNote,
                    Rems(0.75),
                )
            }
        };
        if palette.apple() {
            let radius = match top {
                Top::Artist(_) => apple::rems(48.),
                _ => apple::rems(5.),
            };
            return Some(
                components::row_button(palette, "search-top-result")
                    .test_support()
                    .w_full()
                    .p(apple::rems(18.))
                    .flex_col()
                    .items_start()
                    .justify_start()
                    .gap(apple::rems(4.))
                    .rounded(apple::rems(8.))
                    .bg(rgb(palette.card))
                    .hover(|style| style.bg(rgb(palette.card_hover)))
                    .child(div().mb(apple::rems(14.)).child(components::artwork(
                        palette,
                        &cache,
                        artwork_url.as_deref(),
                        tokens::ArtworkSize {
                            size: apple::rems(96.),
                            radius,
                        },
                        icon,
                    )))
                    .child(
                        div()
                            .w_full()
                            .truncate()
                            .text_size(apple::rems(22.))
                            .font_weight(gpui_kit::FontWeight::BOLD)
                            .text_color(rgb(palette.text_primary))
                            .child(name),
                    )
                    .child(
                        div()
                            .w_full()
                            .truncate()
                            .text_size(apple::rems(11.5))
                            .text_color(rgb(palette.text_muted))
                            .child(detail),
                    )
                    .on_click(cx.listener(move |this, _, _, cx| this.open_top(top, cx)))
                    .into_any_element(),
            );
        }
        Some(
            components::button(palette, "search-top-result")
                .test_support()
                .w_full()
                .p_5()
                .flex_col()
                .items_start()
                .justify_start()
                .gap_3()
                .rounded_2xl()
                .bg(rgb(palette.surface_raised))
                .map(|card| components::card_material(card, palette))
                .hover(|style| style.bg(rgb(palette.surface_hover)))
                .child(components::artwork(
                    palette,
                    &cache,
                    artwork_url.as_deref(),
                    tokens::ArtworkSize {
                        size: Rems(6.),
                        radius,
                    },
                    icon,
                ))
                .child(
                    div()
                        .w_full()
                        .truncate()
                        .text_2xl()
                        .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                        .text_color(rgb(palette.text_primary))
                        .child(name),
                )
                .child(components::page_detail(palette, detail).w_full().truncate())
                .on_click(cx.listener(move |this, _, _, cx| this.open_top(top, cx)))
                .into_any_element(),
        )
    }

    /// Opens the featured match, or plays it when it is a song.
    fn open_top(&mut self, top: Top, cx: &mut Context<Self>) {
        let this = self;
        match top {
            Top::Artist(index) => {
                if let Some(artist) = this.artists.get(index) {
                    cx.emit(PageEvent::OpenArtist(model::ArtistRef {
                        name: artist.name.clone(),
                        source_id: Some(artist.source_id.clone()),
                        spotify_uri: artist.spotify_uri.clone(),
                    }));
                }
            }
            Top::Track(index) => {
                let tracks = this.tracks.clone();
                services::AppServices::player(cx).update(cx, |player, cx| {
                    player.play_context(tracks, index, cx);
                });
            }
            Top::Album(index) => {
                if let Some(album) = this.albums.get(index) {
                    cx.emit(PageEvent::OpenAlbum(model::AlbumRef {
                        name: album.name.clone(),
                        source_id: Some(album.source_id.clone()),
                        spotify_uri: album.spotify_uri.clone(),
                        artwork_url: album.artwork_url.clone(),
                    }));
                }
            }
        }
    }

    fn artist_card(&self, index: usize, width: Rems, cx: &mut Context<Self>) -> AnyElement {
        let palette = appearance::Appearance::palette(cx);
        let artist = &self.artists[index];
        let cache = services::AppServices::image_cache(cx);
        // Apple's artists are round.
        let picture = if palette.apple() {
            tokens::ArtworkSize {
                size: width,
                radius: width * 0.5,
            }
        } else {
            tokens::SEARCH_ARTIST_ARTWORK
        };
        components::button(palette, ("search-artist", index))
            .test_support()
            .w(width + Rems(0.75))
            .min_w_0()
            .p_1p5()
            .flex_col()
            .items_start()
            .justify_start()
            .gap_2()
            .when(palette.apple(), |card| card.gap_0p5())
            .rounded_xl()
            .hover(|style| style.bg(rgb(palette.surface_hover)))
            .child(components::rectangular_artwork(
                palette,
                &cache,
                artist.artwork_url.as_deref(),
                picture,
                width,
                CadenceIcon::Person,
            ))
            .child(
                div()
                    .w_full()
                    .truncate()
                    .font_weight(gpui_kit::FontWeight::MEDIUM)
                    .child(artist.name.clone()),
            )
            .child(components::page_detail(palette, "Artist"))
            // Capture just the index, resolving the current metadata on activation.
            .on_click(cx.listener(move |this, _, _, cx| {
                if let Some(artist) = this.artists.get(index) {
                    cx.emit(PageEvent::OpenArtist(model::ArtistRef {
                        name: artist.name.clone(),
                        source_id: Some(artist.source_id.clone()),
                        spotify_uri: artist.spotify_uri.clone(),
                    }));
                }
            }))
            .into_any_element()
    }

    fn album_card(&self, index: usize, width: Rems, cx: &mut Context<Self>) -> AnyElement {
        let palette = appearance::Appearance::palette(cx);
        let album = &self.albums[index];
        let cache = services::AppServices::image_cache(cx);
        let mut detail = album
            .artists
            .iter()
            .map(|a| a.name.as_str())
            .collect::<Vec<_>>()
            .join(", ");
        if let Some(year) = album.release_date.as_deref().and_then(|date| date.get(..4)) {
            if !detail.is_empty() {
                detail.push_str(" · ");
            }
            detail.push_str(year);
        }
        components::button(palette, ("search-album", index))
            .test_support()
            .w(width + Rems(0.75))
            .min_w_0()
            .p_1p5()
            .flex_col()
            .items_start()
            .justify_start()
            .gap_2()
            .rounded_xl()
            .hover(|style| style.bg(rgb(palette.surface_hover)))
            .child(components::artwork(
                palette,
                &cache,
                album.artwork_url.as_deref(),
                tokens::ArtworkSize {
                    size: width,
                    radius: Rems(0.625),
                },
                CadenceIcon::MusicNote,
            ))
            .child(
                div()
                    .w_full()
                    .truncate()
                    .font_weight(gpui_kit::FontWeight::MEDIUM)
                    .child(album.name.clone()),
            )
            .child(components::page_detail(palette, detail).w_full().truncate())
            .on_click(cx.listener(move |this, _, _, cx| {
                if let Some(album) = this.albums.get(index) {
                    cx.emit(PageEvent::OpenAlbum(model::AlbumRef {
                        name: album.name.clone(),
                        source_id: Some(album.source_id.clone()),
                        spotify_uri: album.spotify_uri.clone(),
                        artwork_url: album.artwork_url.clone(),
                    }));
                }
            }))
            .into_any_element()
    }
}

impl Render for SearchPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let palette = appearance::Appearance::palette(cx);
        let heading = |id, text| {
            div()
                .id(id)
                .test_support()
                .text_xl()
                .when(palette.apple(), |heading| {
                    heading.text_size(apple::rems(17.))
                })
                .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                .text_color(rgb(palette.text_primary))
                .map(|heading| components::heading_face(heading, palette))
                .child(text)
        };
        let available = (self.content_width / window.rem_size()).max(1.);
        let artist_columns = if available < 26. {
            1
        } else {
            model::SEARCH_ARTIST_LIMIT
        };
        let album_columns = if available < 26. {
            2
        } else {
            model::SEARCH_ALBUM_LIMIT
        };
        let card_width = |columns: usize| {
            let width = ((available - (columns - 1) as f32) / columns as f32 - 0.75).max(1.);
            // Apple's cards stay small however wide the page is.
            Rems(if palette.apple() {
                width.min(apple::rems(130.).0)
            } else {
                width
            })
        };
        let mut content = div().flex().flex_col().w_full().gap_6();
        if self.searching {
            content = content.child(components::list_skeleton(palette));
        } else if self.error.is_some() {
            content = content.child(components::empty_state(
                palette,
                CadenceIcon::Search,
                "Couldn’t search Spotify",
                Some("Check your connection and try again.".into()),
            ));
        } else if !self.loaded {
            content = content.child(components::empty_state(
                palette,
                CadenceIcon::Search,
                "Search Spotify",
                Some("Press Return to search.".into()),
            ));
        } else if self.artists.is_empty() && self.albums.is_empty() && self.tracks.is_empty() {
            let asked = self
                .requested
                .as_ref()
                .map_or(self.query.as_str(), |(asked, _)| asked.as_str());
            content = content.child(components::empty_state(
                palette,
                CadenceIcon::Search,
                format!("No results for “{asked}”"),
                Some("Check the spelling, or try fewer words.".into()),
            ));
        } else {
            let mut artists = div().flex().flex_wrap().gap_4();
            for index in 0..self.artists.len() {
                artists = artists.child(self.artist_card(index, card_width(artist_columns), cx));
            }
            let mut albums = div().flex().flex_wrap().gap_4();
            for index in 0..self.albums.len() {
                albums = albums.child(self.album_card(index, card_width(album_columns), cx));
            }
            self.track_list.update(cx, |list, cx| {
                list.set_lyric_matches(self.lyric_matches.clone(), cx);
                list.show(
                    (ElementId::from("search-tracks"), self.results_query.clone()),
                    self.tracks.clone(),
                    cx,
                );
            });
            let artists_section = div()
                .flex()
                .flex_col()
                .gap_3()
                .child(heading(
                    "search-artists-heading",
                    if palette.apple() {
                        "Artists"
                    } else {
                        "Top Artists"
                    },
                ))
                .when(self.artists.is_empty(), |section| {
                    section.child(components::page_detail(palette, "No artists found"))
                })
                .child(artists);
            let albums_section = div()
                .flex()
                .flex_col()
                .gap_3()
                .child(heading(
                    "search-albums-heading",
                    if palette.apple() {
                        "Albums"
                    } else {
                        "Top Albums"
                    },
                ))
                .when(self.albums.is_empty(), |section| {
                    section.child(components::page_detail(palette, "No albums found"))
                })
                .child(albums);
            let songs_section = div()
                .flex()
                .flex_col()
                .gap_3()
                .child(heading("search-songs-heading", "Songs"))
                .when(self.tracks.is_empty(), |section| {
                    section.child(components::page_detail(palette, "No songs found"))
                })
                .when(!self.tracks.is_empty(), |section| {
                    section.child(self.track_list.clone())
                });
            content = content.child(self.filter_chips(palette, cx));
            content = match self.filter {
                SearchFilter::Songs => content.child(songs_section),
                SearchFilter::Artists => content.child(artists_section),
                SearchFilter::Albums => content.child(albums_section),
                SearchFilter::All => {
                    // The best match beside the songs, then the rest below.
                    let lead = match self.top_result(cx) {
                        Some(top) => div()
                            .flex()
                            .items_start()
                            .gap_6()
                            // A narrow page stacks the two.
                            .when(palette.apple() && available < 34., |row| {
                                row.flex_col().items_stretch()
                            })
                            .child(
                                div()
                                    .w(if !palette.apple() {
                                        Rems(20.)
                                    } else if available < 34. {
                                        Rems(available)
                                    } else {
                                        apple::rems(274.)
                                    })
                                    .flex_none()
                                    .flex()
                                    .flex_col()
                                    .gap_3()
                                    .child(heading("search-top-heading", "Top result"))
                                    .child(top),
                            )
                            .child(songs_section.flex_1().min_w_0())
                            .into_any_element(),
                        None => songs_section.into_any_element(),
                    };
                    content
                        .child(lead)
                        .child(artists_section)
                        .child(albums_section)
                }
            };
        }
        // All bounded sections share one scroll recipient. No per-card tasks,
        // nested scrolling, or discography/album-track prefetch is needed.
        div()
            .id("search-page")
            .size_full()
            .min_h_0()
            .relative()
            .bg(palette.page_fill())
            .text_color(rgb(palette.text))
            .child(
                div()
                    .id("search-scroll")
                    .test_support()
                    .size_full()
                    .overflow_y_scroll()
                    .track_scroll(&self.scroll)
                    .child(
                        div()
                            .p_8()
                            .map(|page| components::title_inset(page, palette))
                            .pr(px(48.))
                            .w_full()
                            // Apple's search field already says what was asked.
                            .when(palette.apple(), |page| {
                                page.px(apple::PAGE_SIDE).pt(apple::PAGE_TOP)
                            })
                            .when(!palette.apple(), |page| {
                                page.child(components::page_heading(
                                    palette,
                                    "Search results",
                                    format!(
                                        "Results for {}",
                                        // What was searched, not what is being typed now.
                                        self.requested
                                            .as_ref()
                                            .map_or(self.query.as_str(), |(asked, _)| asked
                                                .as_str())
                                    ),
                                ))
                            })
                            .child(
                                content.relative().child(
                                    gpui_kit::canvas(
                                        {
                                            let page = cx.weak_entity();
                                            move |bounds, _, cx| {
                                                let width = bounds.size.width;
                                                if page
                                                    .read_with(cx, |page, _| {
                                                        page.content_width != width
                                                    })
                                                    .unwrap_or(false)
                                                {
                                                    let page = page.clone();
                                                    cx.defer(move |cx| {
                                                        let _ = page.update(cx, |page, cx| {
                                                            if page.content_width != width {
                                                                page.content_width = width;
                                                                cx.notify();
                                                            }
                                                        });
                                                    });
                                                }
                                            }
                                        },
                                        |_, _, _, _| {},
                                    )
                                    .absolute()
                                    .inset_0()
                                    .size_full(),
                                ),
                            ),
                    ),
            )
            .child(components::scrollbar(&self.scroll))
    }
}

impl PlaylistPage {
    fn artwork_url(&self) -> Option<String> {
        self.selected
            .as_ref()
            .and_then(|playlist| playlist.artwork_url.clone())
    }

    /// The cover, title and buttons the page opens with.
    fn header(&self, window: &Window, cx: &mut Context<Self>) -> Div {
        let pinned = self
            .selected
            .as_ref()
            .is_some_and(|playlist| self.library.read(cx).is_playlist_pinned(playlist));
        let (name, detail) = self.selected.as_ref().map_or_else(
            || {
                (
                    SharedString::new_static("Playlist"),
                    "Spotify playlist".to_owned(),
                )
            },
            |playlist| {
                (
                    playlist.name.clone(),
                    format!("Spotify playlist · {} tracks", playlist.track_count),
                )
            },
        );
        let artwork_url = self.artwork_url();
        let palette = appearance::Appearance::palette(cx);
        let playback_tracks = self.tracks.clone();
        let xray = self.xray;
        let items = vec![
            components::page_menu_item(
                palette,
                "playlist-pin",
                if pinned {
                    CadenceIcon::PinFilled
                } else {
                    CadenceIcon::Pin
                },
                if pinned { "Unpin" } else { "Pin" },
            )
            .test_support()
            .on_click(cx.listener(move |this, _, _, cx| {
                this.more.close();
                if let Some(playlist) = this.selected.clone() {
                    this.library.update(cx, |library, cx| {
                        library.set_playlist_pinned(playlist, !pinned, cx)
                    });
                }
                cx.notify();
            }))
            .into_any_element(),
            components::page_menu_item(
                palette,
                "playlist-xray",
                CadenceIcon::Sparkle,
                if xray { "Turn off X-ray" } else { "X-ray" },
            )
            .test_support()
            .when(xray, |item| item.text_color(rgb(palette.link)))
            .on_click(cx.listener(|this, _, _, cx| {
                this.more.close();
                this.set_xray(!this.xray, cx);
            }))
            .into_any_element(),
        ];
        let more = more_dropdown(
            palette,
            "playlist-more",
            &self.more,
            items,
            cx.listener(|this, _, _, cx| {
                this.more.toggle();
                cx.notify();
            }),
            cx.listener(|this, _, _, cx| {
                this.more.dismiss();
                cx.notify();
            }),
            cx,
        );
        if palette.apple() {
            let play = components::play_circle(palette, "playlist-play")
                .test_support()
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.play(&playback_tracks, cx);
                }));
            let failed = self.xray_failed.then(|| {
                div()
                    .text_size(tokens::CAPTION_TEXT)
                    .text_color(rgb(palette.text_muted))
                    .child("Spotify would not share song details. Try again.")
            });
            return apple::page_header::header(
                palette,
                apple_cover(
                    palette,
                    &self.image_cache,
                    artwork_url.as_deref(),
                    CadenceIcon::Playlist,
                    window,
                    cx,
                ),
                "Playlist",
                name,
                div().child(self.apple_detail(cx)),
                div()
                    .flex()
                    .items_center()
                    .gap(apple::rems(12.))
                    .child(play)
                    .child(more)
                    .children(failed),
            );
        }
        page_header(palette)
            .child(detail_cover(
                palette,
                &self.image_cache,
                artwork_url.as_deref(),
                CadenceIcon::Playlist,
                window,
            ))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .items_start()
                    .gap_2()
                    .child(
                        components::hero_title(palette, name, window)
                            .w_full()
                            .text_ellipsis()
                            .line_clamp(2),
                    )
                    .child(components::page_detail(palette, detail))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_3()
                            .mt_2()
                            .map(|row| {
                                if palette.no_frame() {
                                    return row.children(components::play_and_shuffle(
                                        palette,
                                        ("playlist-play", "Play playlist"),
                                        ("playlist-shuffle", "Shuffle playlist"),
                                        false,
                                        cx.listener(|this, _, _, cx| this.start(false, cx)),
                                        cx.listener(|this, _, _, cx| this.start(true, cx)),
                                    ));
                                }
                                row.child(
                                    components::play_circle(palette, "playlist-play")
                                        .test_support()
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.play(&playback_tracks, cx);
                                        })),
                                )
                            })
                            .child(more)
                            .when(self.xray_failed, |row| {
                                row.child(
                                    div()
                                        .text_size(tokens::CAPTION_TEXT)
                                        .text_color(rgb(palette.text_muted))
                                        .child("Spotify would not share song details. Try again."),
                                )
                            }),
                    ),
            )
    }

    /// Who made it, how many songs, and how long once all of them are here.
    fn apple_detail(&self, cx: &App) -> String {
        let Some(playlist) = self.selected.as_ref() else {
            return "Spotify playlist".to_owned();
        };
        let me = services::AppServices::session(cx)
            .read(cx)
            .profile()
            .is_some_and(|profile| playlist.owner == profile.display_name);
        let owner = if me || playlist.owner == "You" {
            "By you".to_owned()
        } else if playlist.owner.is_empty() {
            String::new()
        } else {
            format!("By {}", playlist.owner)
        };
        let count = playlist.track_count as usize;
        let tracks = self.tracks.borrow();
        let (known, ms) = tracks.tracks().fold((0usize, 0u64), |(known, ms), track| {
            (known + 1, ms + u64::from(track.duration_ms))
        });
        apple::page_header::detail_line(&[
            owner,
            apple::page_header::songs_line(count, (known == count).then_some(ms)),
        ])
    }

    /// The way to try again after a failed load.
    fn retry_button(&self, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        let error = self.error.clone()?;
        let palette = appearance::Appearance::palette(cx);
        let has_tracks = self.tracks.borrow().tracks().next().is_some();
        Some(
            components::button(palette, "playlist-retry-page")
                .test_support()
                .h_10()
                .child(if has_tracks {
                    "Retry loading tracks"
                } else {
                    "Try again"
                })
                .tooltip(move |window, cx| {
                    gpui_kit::component::tooltip::Tooltip::new(error.clone()).build(window, cx)
                })
                .on_click(cx.listener(|this, _, _, cx| {
                    this.load_more(cx);
                })),
        )
    }

    /// One item of the scrolling page: the header, the column titles, a song,
    /// or the foot.
    fn list_item(
        &mut self,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let palette = appearance::Appearance::palette(cx);
        let pad = list_side(palette).to_pixels(window.rem_size());
        // The other looks leave room for their scrollbar at the right.
        let end = if palette.apple() { pad } else { pad + px(16.) };
        let songs = self.track_list.read(cx).track_count();
        if index == 0 && palette.apple() {
            return div()
                .w_full()
                .px(pad)
                .pt(apple::PAGE_TOP)
                .child(self.header(window, cx))
                .into_any_element();
        }
        if index == 0 {
            let wash = cover_tint(&self.image_cache, self.artwork_url().as_deref(), window, cx)
                .map(|colour| components::cover_wash(palette, colour, cx));
            return div()
                .relative()
                .w_full()
                .px_8()
                .pt(DETAIL_HEADER_PADDING + components::toolbar_overlap(palette))
                .children(wash)
                .child(self.header(window, cx))
                .into_any_element();
        }
        if index == 1 {
            return div()
                .w_full()
                .pl(pad)
                .pr(end)
                .child(self.track_list.read(cx).column_titles(palette, window, cx))
                .into_any_element();
        }
        if index < track_list::ROWS_BEFORE + songs {
            let compact = self.track_list.read(cx).is_compact(window, cx);
            let row = self.track_list.update(cx, |list, cx| {
                list.row(index - track_list::ROWS_BEFORE, compact, window, cx)
            });
            return div().w_full().pl(pad).pr(end).child(row).into_any_element();
        }
        div().w_full().h(pad).into_any_element()
    }
}

impl Render for PlaylistPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let tracks = self.tracks.clone();
        let loaded = self.loaded;
        let empty = tracks.borrow().is_empty();
        let has_tracks = tracks.borrow().tracks().next().is_some();
        let artwork_url = self.artwork_url();
        let palette = appearance::Appearance::palette(cx);
        // Songs scroll with the page. Anything else (a failure, nothing
        // selected, an empty playlist, a placeholder) is short and sits under
        // the header.
        let content = if let Some(error) = self.error.as_deref().filter(|_| !has_tracks) {
            let denied = error.contains("denied");
            Some(
                components::empty_state(
                    palette,
                    if denied {
                        CadenceIcon::Lock
                    } else {
                        CadenceIcon::Playlist
                    },
                    "Couldn’t open this playlist",
                    Some(error.to_owned().into()),
                )
                .into_any_element(),
            )
        } else if let Some(playlist) = self.selected.as_ref().filter(|_| !empty) {
            let list_id = (
                ElementId::from("playlist-tracks"),
                playlist.source_id.clone(),
            );
            self.track_list.update(cx, |list, cx| {
                list.set_playlist_context(
                    playlist.clone(),
                    self.next_offset,
                    self.request.is_some() || self.error.is_some(),
                );
                list.show_playlist(list_id, tracks.clone(), cx);
            });
            None
        } else if self.selected.is_none() {
            Some(
                components::empty_state(
                    palette,
                    CadenceIcon::Playlist,
                    "No playlist selected",
                    None,
                )
                .into_any_element(),
            )
        } else if loaded && self.next_offset.is_none() {
            Some(
                components::empty_state(
                    palette,
                    CadenceIcon::Playlist,
                    "This playlist is empty",
                    Some("Add songs in Spotify and they will show up here.".into()),
                )
                .into_any_element(),
            )
        } else {
            Some(components::list_skeleton(palette).into_any_element())
        };
        if let Some(content) = content {
            let wash = cover_tint(&self.image_cache, artwork_url.as_deref(), window, cx)
                .filter(|_| !palette.apple())
                .map(|colour| components::cover_wash(palette, colour, cx));
            return components::page("playlist-page")
                .relative()
                .bg(palette.page_fill())
                .text_color(rgb(palette.text))
                .pt(DETAIL_HEADER_PADDING + components::toolbar_overlap(palette))
                .when(palette.apple(), |page| {
                    page.px(apple::PAGE_SIDE).pt(apple::PAGE_TOP)
                })
                .children(wash)
                .child(self.header(window, cx))
                .child(
                    div()
                        .flex_1()
                        .min_h_0()
                        .flex()
                        .flex_col()
                        .child(content)
                        .children(self.retry_button(cx)),
                )
                .into_any_element();
        }
        let songs = self.track_list.read(cx).track_count();
        let key = self
            .selected
            .as_ref()
            .map(|playlist| playlist.source_id.clone())
            .unwrap_or_default();
        self.rows.sync(
            &format!("playlist:{key}"),
            songs + track_list::ROWS_BEFORE + track_list::ROWS_AFTER,
            apple::row_slot(palette).to_pixels(window.rem_size()),
            window,
        );
        div()
            .id("playlist-page")
            .relative()
            .size_full()
            .min_h_0()
            .bg(palette.page_fill())
            .text_color(rgb(palette.text))
            .child(self.rows.list(cx, |page, index, window, cx| {
                page.list_item(index, window, cx)
            }))
            .child(components::toolbar_scrim(
                palette,
                self.rows.scrolled(),
                window,
            ))
            .child(self.rows.scrollbar())
            // Not part of the scrolling list, so it can always be reached.
            .children(self.retry_button(cx).map(|retry| {
                div()
                    .absolute()
                    .left_8()
                    .bottom_4()
                    .rounded_lg()
                    .bg(rgb(palette.surface))
                    .child(retry)
            }))
            .into_any_element()
    }
}

/// A placeholder with the footprint of `album_card`, so a release replaces it
/// without moving anything. Static: no animation to run while loading.
fn album_skeleton_card(palette: CadencePalette) -> Div {
    let bar = |width: Rems, height: Rems| {
        div()
            .w(width)
            .h(height)
            .rounded_md()
            .bg(rgb(palette.control))
    };
    div()
        .w(release_art(palette).size + Rems(1.))
        .flex_none()
        .p_2()
        .flex()
        .flex_col()
        .items_start()
        .gap_2p5()
        .child(
            div()
                .w(release_art(palette).size)
                .h(release_art(palette).size)
                .rounded(release_art(palette).radius)
                .bg(rgb(palette.control)),
        )
        .child(bar(Rems(7.), Rems(0.9)))
        .child(bar(Rems(3.), Rems(0.75)))
}

/// A release's cover on an artist's page.
fn release_art(palette: CadencePalette) -> tokens::ArtworkSize {
    if palette.apple() {
        tokens::ArtworkSize {
            size: apple::rems(130.),
            radius: apple::rems(5.),
        }
    } else {
        tokens::ALBUM_CARD_ARTWORK
    }
}

fn popular_heading(palette: CadencePalette) -> impl IntoElement {
    div()
        .id("artist-popular-heading")
        .test_support()
        .text_xl()
        .when(palette.apple(), |title| title.text_size(apple::rems(15.5)))
        .font_weight(gpui_kit::FontWeight::SEMIBOLD)
        .text_color(rgb(palette.text_primary))
        .map(|heading| components::heading_face(heading, palette))
        .child("Popular")
}

/// A full row of placeholders for the releases still to come.
fn album_skeleton_row(palette: CadencePalette, columns: usize) -> impl IntoElement {
    let mut row = div().w_full().flex().items_start().gap_2();
    for _ in 0..columns.max(1) {
        row = row.child(album_skeleton_card(palette));
    }
    row
}

impl ArtistPage {
    fn header(&self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let palette = appearance::Appearance::palette(cx);
        let artwork_url = self
            .artist
            .as_ref()
            .and_then(|artist| artist.artwork_url.clone());
        let overlay_inset = components::toolbar_overlap(palette).to_pixels(window.rem_size());

        let backdrop = artwork_url.clone().map(|url| {
            let cache = self.image_cache.clone();
            img(move |window: &mut Window, cx: &mut App| {
                cache.update(cx, |cache, cx| cache.artist_backdrop(&url, window, cx))
            })
            .absolute()
            .inset_0()
            .size_full()
            .aspect_ratio(1.)
            .flex_none()
            .object_fit(gpui_kit::ObjectFit::Cover)
            .id("artist-backdrop-image")
            .test_support()
        });
        let header_height = (tokens::ARTIST_ARTWORK.size + DETAIL_HEADER_PADDING * 2.)
            .to_pixels(window.rem_size())
            + overlay_inset;
        let fade = backdrop_fade();
        let backdrop_height = header_height + Rems(fade.extra_rems).to_pixels(window.rem_size());
        // One full-size gradient avoids joins between separately rasterized
        // bands at fractional Windows DPI/zoom. Finish early on page colour;
        // the borderless end fill below handles renderer colour rounding.
        let background = div()
            .id("artist-backdrop")
            .test_support()
            .absolute()
            .top_0()
            .left_0()
            .right_0()
            .h(backdrop_height)
            .overflow_hidden()
            .children(backdrop.map(|image| div().absolute().inset_0().size_full().child(image)))
            .child(div().absolute().inset_0().bg(gpui_kit::rgba(fade.tint)))
            .children(fade.layers.iter().map(|&(from, to, strength)| {
                div().absolute().inset_0().bg(gpui_kit::linear_gradient(
                    180.,
                    gpui_kit::linear_color_stop(rgb(palette.surface).opacity(0.), from),
                    gpui_kit::linear_color_stop(rgb(palette.surface).opacity(strength), to),
                ))
            }))
            // Keep both fills unrounded and borderless: Windows can use its
            // hard-edged quad path instead of antialiasing over the image.
            // This fill starts after the fade is already opaque.
            .child(
                div()
                    .absolute()
                    .left_0()
                    .right_0()
                    .bottom_0()
                    .h(px(2.))
                    .bg(rgb(palette.surface)),
            );
        let header = div()
            .id("artist-header")
            .test_support()
            .relative()
            .w_full()
            .h(header_height)
            .flex_none()
            .child(background);
        header.into_any_element()
    }
}

impl Render for ArtistPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let look = appearance::Appearance::palette(cx);
        if look.new_look() || look.apple() {
            self.prepare_hero(window, cx);
            self.update_dock(window.rem_size(), cx);
        }
        let palette = self.page_palette(cx);
        // Identity is synchronized on navigation/replies, not copied during
        // every page repaint. The overlay owns its finite motion independently.
        let columns = self.content_columns;
        // With Spotify's shelves the page is its header, a heading with chips
        // and one row of cards; the release grid and its paging are not used.
        let shelved = self.releases.shelves.is_some();
        let layout = (
            self.tracks.len(),
            if shelved { 0 } else { self.albums.len() },
            columns,
            window.rem_size(),
            self.loaded && self.error.is_none(),
            !shelved && self.next_album_offset.is_some(),
            shelved,
        );
        if self.content_layout != Some(layout) {
            let count = if layout.4 && shelved {
                3
            } else if layout.4 {
                2 + self.albums.len().div_ceil(columns) + usize::from(layout.5)
            } else {
                2
            };
            if let Some(old) = self.content_layout.filter(|old| old.4 && layout.4) {
                // Resizing, zooming or refreshing a loaded page must not reset
                // to its header. Anchor the same release when columns change.
                let mut anchor = self
                    .pending_album_anchor
                    .take()
                    .unwrap_or_else(|| self.content_state.logical_scroll_top());
                if anchor.item_ix >= 2 {
                    anchor.item_ix = 2 + (anchor.item_ix - 2) * old.2 / columns;
                }
                anchor.item_ix = anchor.item_ix.min(count.saturating_sub(1));
                anchor.offset_in_item = anchor.offset_in_item / old.3 * layout.3;
                let previous_count = self.content_state.item_count();
                if old.6 != layout.6 || layout.6 {
                    if previous_count != count {
                        self.content_state.splice(2..previous_count, count - 2);
                    }
                    self.content_state.remeasure();
                } else if old.0 == layout.0
                    && old.2 == layout.2
                    && old.3 == layout.3
                    && old.1 <= layout.1
                {
                    // Appending pages preserves measured album rows. Only the
                    // old footer becomes new rows/a new footer; no full-grid walk.
                    let tail = 2 + old.1.div_ceil(columns);
                    self.content_state
                        .splice(tail..previous_count, count - tail);
                } else {
                    if previous_count != count {
                        self.content_state.splice(2..previous_count, count - 2);
                    }
                    self.content_state.remeasure();
                }
                self.content_state.scroll_to(anchor);
            } else {
                self.content_state.reset(count);
                self.header_motion.update(cx, |header, cx| header.reset(cx));
            }
            self.content_guessed_at = px(0.);
            self.content_layout = Some(layout);
        }
        // Give unmeasured discography rows an album-row height guess once the
        // viewport width is known so the scrollbar thumb reflects the full page.
        let width = self.content_state.viewport_bounds().size.width;
        if width > px(0.) {
            if width != self.content_guessed_at {
                let row_height =
                    (tokens::ALBUM_CARD_HEIGHT + Rems(0.5)).to_pixels(window.rem_size());
                let _ = self
                    .content_state
                    .clone()
                    .with_uniform_item_height(row_height);
                self.content_guessed_at = width;
            }
        } else {
            let view = window.current_view();
            window.on_next_frame(move |_, cx| cx.notify(view));
        }
        let source_id = self
            .reference
            .as_ref()
            .and_then(|a| a.source_id.clone())
            .unwrap_or_default();
        self.track_list.update(cx, |list, cx| {
            list.show(
                (ElementId::from("artist-popular"), source_id),
                self.popular_view.clone(),
                cx,
            )
        });
        if self.releases.show_all && shelved {
            self.sync_all_state(window);
            let list = gpui_kit::list(
                self.all_state.clone(),
                cx.processor(|this, index, _, cx| this.all_item(index, cx)),
            )
            .flex_1()
            .min_h_0();
            return div()
                .id("artist-all-releases")
                .test_support()
                .relative()
                .size_full()
                .min_h_0()
                .flex()
                .flex_col()
                .when(!palette.no_frame(), |page| page.bg(rgb(palette.surface)))
                .text_color(rgb(palette.text))
                // Apple's row lies over the artist page for its picture's
                // sake; the list of releases starts under it.
                .when(palette.apple(), |d| d.pt(apple::TOP_ROW_HEIGHT))
                .child(self.all_header(cx))
                .child(list)
                .child(components::scrollbar(&self.all_state))
                .into_any_element();
        }
        let content = gpui_kit::list(
            self.content_state.clone(),
            cx.processor(move |this, index, window, cx| {
                this.content_item(index, columns, window, cx)
            }),
        )
        .flex_1()
        .min_h_0();
        div()
            .id("artist-page")
            .test_support()
            .relative()
            .size_full()
            .min_h_0()
            .flex()
            .flex_col()
            // No frame's picture lies behind the page.
            .when(!palette.no_frame(), |page| page.bg(rgb(palette.surface)))
            .text_color(rgb(palette.text))
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .relative()
                    .flex()
                    .flex_col()
                    .child(content)
                    // Measure the actual content width, including sidebar animation
                    // and zoom. Only a column-count change schedules another layout.
                    .child(
                        gpui_kit::canvas(
                            {
                                let page = cx.weak_entity();
                                let self_header = self.header_motion.clone();
                                let content_state = self.content_state.clone();
                                move |bounds, window, cx| {
                                    // The list has laid out by now. If it moved the page
                                    // itself, as when a taller or shorter popular list pulls
                                    // it to a new offset, no scroll event told the header.
                                    let rem = window.rem_size();
                                    let offset =
                                        -content_state.scroll_px_offset_for_scrollbar().y / rem;
                                    let available =
                                        content_state.max_offset_for_scrollbar().y / rem;
                                    let look = appearance::Appearance::palette(cx);
                                    let framed = look.new_look() || look.apple();
                                    if framed {
                                        // The header's height goes by the card's width.
                                        let width = bounds.size.width;
                                        let page = page.clone();
                                        cx.defer(move |cx| {
                                            let _ = page.update(cx, |page, cx| {
                                                if page.hero.card_width != width {
                                                    page.hero.card_width = width;
                                                    cx.notify();
                                                }
                                                page.update_dock(rem, cx);
                                            });
                                        });
                                    } else if self_header.read(cx).is_stale(offset, available) {
                                        let header = self_header.clone();
                                        cx.defer(move |cx| {
                                            header.update(cx, |header, cx| {
                                                header.scroll(offset, available, cx)
                                            });
                                        });
                                    }
                                    let origin = bounds.origin;
                                    let width = bounds.size.width;
                                    let geometry_changed = {
                                        let header = self_header.read(cx);
                                        header.origin != origin || header.viewport_width != width
                                    };
                                    if geometry_changed {
                                        let header = self_header.clone();
                                        cx.defer(move |cx| {
                                            header.update(cx, |header, cx| {
                                                if header.origin != origin
                                                    || header.viewport_width != width
                                                {
                                                    header.origin = origin;
                                                    header.viewport_width = width;
                                                    cx.notify();
                                                }
                                            });
                                        });
                                    }
                                    let gap = Rems(0.5).to_pixels(window.rem_size());
                                    let art = release_art(appearance::Appearance::palette(cx));
                                    let stride =
                                        (art.size + Rems(1.5)).to_pixels(window.rem_size());
                                    let available =
                                        bounds.size.width - Rems(4.).to_pixels(window.rem_size());
                                    let fits =
                                        ((available + gap) / stride).floor().max(1.) as usize;
                                    if fits != columns {
                                        let page = page.clone();
                                        cx.defer(move |cx| {
                                            let _ = page.update(cx, |page, cx| {
                                                if page.content_columns != fits {
                                                    page.content_columns = fits;
                                                    cx.notify();
                                                }
                                            });
                                        });
                                    }
                                }
                            },
                            |_, _, _, _| {},
                        )
                        .absolute()
                        .inset_0()
                        .size_full(),
                    ),
            )
            .child(self.header_motion.clone())
            .child(components::scrollbar(&self.content_state))
            .into_any_element()
    }
}

impl AlbumPage {
    /// The album on show, for the sidebar to highlight its pin.
    pub(super) fn source_id(&self) -> Option<String> {
        self.reference
            .as_ref()
            .and_then(|album| album.source_id.clone())
    }

    fn artwork_url(&self) -> Option<String> {
        self.album
            .as_ref()
            .and_then(|album| album.artwork_url.clone())
            .or_else(|| {
                self.reference
                    .as_ref()
                    .and_then(|album| album.artwork_url.clone())
            })
    }

    /// The cover, title and buttons the page opens with.
    fn header(&self, window: &Window, cx: &mut Context<Self>) -> Div {
        let name = self
            .album
            .as_ref()
            .map(|album| album.name.clone())
            .or_else(|| self.reference.as_ref().map(|album| album.name.clone()))
            .unwrap_or_else(|| SharedString::new_static("Album"));
        let artwork_url = self.artwork_url();
        let palette = appearance::Appearance::palette(cx);
        let mut detail = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_1()
            .text_size(tokens::BODY_TEXT)
            .text_color(rgb(palette.text_muted));
        if let Some(album) = &self.album {
            let last = album.artists.len().saturating_sub(1);
            for (index, artist) in album.artists.iter().enumerate() {
                let credit = if artist.source_id.is_some() {
                    components::button(palette, ("album-artist", index))
                        .test_support()
                        .min_w_0()
                        .hover(|style| style.underline().text_color(rgb(palette.text_primary)))
                        .child(artist.name.clone())
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if let Some(artist) = this
                                .album
                                .as_ref()
                                .and_then(|album| album.artists.get(index))
                            {
                                cx.emit(PageEvent::OpenArtist(artist.clone()));
                            }
                        }))
                        .into_any_element()
                } else {
                    div().child(artist.name.clone()).into_any_element()
                };
                // The comma belongs to the name before it, so the row's gap
                // never opens a space in front of it.
                detail = detail.child(if index < last {
                    div()
                        .flex()
                        .items_center()
                        .child(credit)
                        .child(",")
                        .into_any_element()
                } else {
                    credit
                });
            }
            if let Some(year) = album.release_date.as_deref().and_then(|date| date.get(..4)) {
                if !album.artists.is_empty() {
                    detail = detail.child("·");
                }
                detail = detail.child(year.to_owned());
            }
            if let Some(count) = album.track_count {
                if !album.artists.is_empty() || album.release_date.is_some() {
                    detail = detail.child("·");
                }
                detail = detail.child(format!("{count} tracks"));
            }
        } else {
            detail = detail.child("Spotify album");
        }
        let tracks = self.tracks.clone();
        let can_review = self.album.is_some() && !tracks.is_empty();
        let review_label: SharedString = match self.review.as_ref() {
            Some(review) => {
                let review = review.read(cx);
                format!("Reviewing · {}/{}", review.cursor(), review.track_count()).into()
            }
            None => "Review album".into(),
        };
        let reviewing = self.review.is_some();
        // Queueing goes after the current song, so it needs one.
        let can_queue = !tracks.is_empty() && self.player.read(cx).now_playing().is_some();
        let playback_tracks = tracks;
        let mut items = Vec::new();
        if let Some(album) = self.album.clone() {
            let pinned = self.library.read(cx).is_album_pinned(&album.source_id);
            items.push(
                components::page_menu_item(
                    palette,
                    "album-pin",
                    if pinned {
                        CadenceIcon::PinFilled
                    } else {
                        CadenceIcon::Pin
                    },
                    if pinned { "Unpin" } else { "Pin" },
                )
                .test_support()
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.more.close();
                    this.library.update(cx, |library, cx| {
                        library.set_album_pinned(album.clone(), !pinned, cx)
                    });
                    cx.notify();
                }))
                .into_any_element(),
            );
        }
        if can_queue {
            let tracks = playback_tracks.clone();
            items.push(
                components::page_menu_item(
                    palette,
                    "album-queue",
                    CadenceIcon::SkipForward,
                    "Play next",
                )
                .test_support()
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.more.close();
                    this.queue(&tracks, cx);
                    cx.notify();
                }))
                .into_any_element(),
            );
            let tracks = playback_tracks.clone();
            items.push(
                components::page_menu_item(
                    palette,
                    "album-queue-after",
                    CadenceIcon::Queue,
                    "Play after",
                )
                .test_support()
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.more.close();
                    this.queue_after(&tracks, cx);
                    cx.notify();
                }))
                .into_any_element(),
            );
        }
        if can_review {
            items.push(
                components::page_menu_item(
                    palette,
                    "album-review",
                    CadenceIcon::Star,
                    review_label,
                )
                .test_support()
                .when(reviewing, |item| item.text_color(rgb(palette.link)))
                .on_click(cx.listener(|this, _, window, cx| {
                    this.more.close();
                    this.toggle_review(window, cx);
                    cx.notify();
                }))
                .into_any_element(),
            );
        }
        let items_empty = items.is_empty();
        let more = more_dropdown(
            palette,
            "album-more",
            &self.more,
            items,
            cx.listener(|this, _, _, cx| {
                this.more.toggle();
                cx.notify();
            }),
            cx.listener(|this, _, _, cx| {
                this.more.dismiss();
                cx.notify();
            }),
            cx,
        );
        if palette.apple() {
            let play = components::play_circle(palette, "album-play")
                .test_support()
                .on_click({
                    let tracks = playback_tracks.clone();
                    cx.listener(move |this, _, _, cx| {
                        this.play(&tracks, cx);
                    })
                });
            return apple::page_header::header(
                palette,
                apple_cover(
                    palette,
                    &self.image_cache,
                    artwork_url.as_deref(),
                    CadenceIcon::MusicNote,
                    window,
                    cx,
                ),
                "Album",
                name,
                detail
                    .text_size(apple::rems(13.))
                    .text_color(rgb(palette.text)),
                div()
                    .flex()
                    .items_center()
                    .gap(apple::rems(12.))
                    .child(play)
                    .when(!items_empty, |row| row.child(more)),
            );
        }
        page_header(palette)
            .child(detail_cover(
                palette,
                &self.image_cache,
                artwork_url.as_deref(),
                CadenceIcon::MusicNote,
                window,
            ))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .items_start()
                    .gap_2()
                    // Y2K's wide cut and No frame's large type run out of a
                    // narrow column, so there the name wraps onto a second line
                    // instead.
                    .when(palette.y2k() || palette.no_frame(), |column| {
                        column.flex_1().min_w_0()
                    })
                    .child(
                        components::hero_title(palette, name, window)
                            .font_weight(gpui_kit::FontWeight::BOLD)
                            .when(palette.y2k() || palette.no_frame(), |title| {
                                title.w_full().text_ellipsis().line_clamp(2)
                            }),
                    )
                    .child(detail)
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_3()
                            .mt_3()
                            .map(|row| {
                                let tracks = playback_tracks.clone();
                                if palette.no_frame() {
                                    let shuffled = playback_tracks.clone();
                                    return row.children(components::play_and_shuffle(
                                        palette,
                                        ("album-play", "Play album"),
                                        ("album-shuffle", "Shuffle album"),
                                        tracks.is_empty(),
                                        cx.listener(move |this, _, _, cx| {
                                            this.play(&tracks, cx);
                                        }),
                                        cx.listener(move |this, _, _, cx| {
                                            this.play_shuffled(&shuffled, cx);
                                        }),
                                    ));
                                }
                                row.child(
                                    components::play_circle(palette, "album-play")
                                        .test_support()
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.play(&tracks, cx);
                                        })),
                                )
                            })
                            .when(!items_empty, |row| row.child(more)),
                    ),
            )
    }

    /// One item of the scrolling page: the header, the column titles, a song,
    /// or the space at the foot.
    fn list_item(
        &mut self,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let palette = appearance::Appearance::palette(cx);
        let pad = list_side(palette).to_pixels(window.rem_size());
        // The other looks leave room for their scrollbar at the right.
        let end = if palette.apple() { pad } else { pad + px(16.) };
        let songs = self.track_list.read(cx).track_count();
        if index == 0 && palette.apple() {
            return div()
                .w_full()
                .px(pad)
                .pt(apple::PAGE_TOP)
                .child(self.header(window, cx))
                .into_any_element();
        }
        if index == 0 {
            let wash = cover_tint(&self.image_cache, self.artwork_url().as_deref(), window, cx)
                .map(|colour| components::cover_wash(palette, colour, cx));
            return div()
                .relative()
                .w_full()
                .px_8()
                .pt(DETAIL_HEADER_PADDING + components::toolbar_overlap(palette))
                .children(wash)
                .child(self.header(window, cx))
                .into_any_element();
        }
        if index == 1 {
            return div()
                .w_full()
                .pl(pad)
                .pr(end)
                .child(self.track_list.read(cx).column_titles(palette, window, cx))
                .into_any_element();
        }
        if index < track_list::ROWS_BEFORE + songs {
            let compact = self.track_list.read(cx).is_compact(window, cx);
            let row = self.track_list.update(cx, |list, cx| {
                list.row(index - track_list::ROWS_BEFORE, compact, window, cx)
            });
            return div().w_full().pl(pad).pr(end).child(row).into_any_element();
        }
        div().w_full().h(pad).into_any_element()
    }
}

impl Render for AlbumPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let artwork_url = self.artwork_url();
        let palette = appearance::Appearance::palette(cx);
        let tracks = self.tracks.clone();
        let loaded = self.loaded;
        // Songs, or their placeholders, scroll with the page. Anything else
        // (a failure, no songs, a review) is short and sits under the header.
        let content = if let Some(error) = self.error.as_ref() {
            Some(
                components::empty_state(
                    palette,
                    CadenceIcon::MusicNote,
                    "Couldn’t open this album",
                    Some(error.to_string().into()),
                )
                .into_any_element(),
            )
        } else if let Some(review) = self.review.as_ref().filter(|_| !tracks.is_empty()) {
            Some(review.clone().into_any_element())
        } else if !tracks.is_empty() {
            let source_id = self
                .reference
                .as_ref()
                .and_then(|album| album.source_id.clone())
                .expect("open only loads albums that have a source id");
            let list_id = (ElementId::from("album-tracks"), source_id);
            self.track_list
                .update(cx, |list, cx| list.show(list_id, tracks.clone(), cx));
            None
        } else if loaded {
            Some(
                components::empty_state(
                    palette,
                    CadenceIcon::MusicNote,
                    "No playable songs",
                    Some("Spotify returned no songs for this album.".into()),
                )
                .into_any_element(),
            )
        } else {
            // Placeholder rows shaped like the real ones, so the header,
            // columns and spacing are the real ones. The album's own track
            // count when it is known, so nothing jumps when the tracks arrive.
            let count = self
                .album
                .as_ref()
                .and_then(|album| album.track_count)
                .map_or(12, |count| count.clamp(1, 40) as usize);
            self.track_list.update(cx, |list, cx| {
                list.show_placeholder(ElementId::from("album-tracks-loading"), count, cx)
            });
            None
        };
        if let Some(content) = content {
            let wash = cover_tint(&self.image_cache, artwork_url.as_deref(), window, cx)
                .filter(|_| !palette.apple())
                .map(|colour| components::cover_wash(palette, colour, cx));
            return components::page("album-page")
                .relative()
                .bg(palette.page_fill())
                .text_color(rgb(palette.text))
                .pt(DETAIL_HEADER_PADDING + components::toolbar_overlap(palette))
                .when(palette.apple(), |page| {
                    page.px(apple::PAGE_SIDE).pt(apple::PAGE_TOP)
                })
                .children(wash)
                .child(self.header(window, cx))
                .child(content)
                .into_any_element();
        }
        let songs = self.track_list.read(cx).track_count();
        let key = self
            .reference
            .as_ref()
            .and_then(|album| album.source_id.clone())
            .unwrap_or_default();
        self.rows.sync(
            &format!("album:{key}"),
            songs + track_list::ROWS_BEFORE + track_list::ROWS_AFTER,
            apple::row_slot(palette).to_pixels(window.rem_size()),
            window,
        );
        div()
            .id("album-page")
            .relative()
            .size_full()
            .min_h_0()
            .bg(palette.page_fill())
            .text_color(rgb(palette.text))
            .child(self.rows.list(cx, |page, index, window, cx| {
                page.list_item(index, window, cx)
            }))
            .child(components::toolbar_scrim(
                palette,
                self.rows.scrolled(),
                window,
            ))
            .child(self.rows.scrollbar())
            .into_any_element()
    }
}

/// The artwork-and-title band a detail page opens with.
/// The colour an album or playlist cover is mostly made of, once it has loaded.
fn cover_tint(
    cache: &Entity<image_cache::BoundedImageCache>,
    url: Option<&str>,
    window: &mut Window,
    cx: &mut App,
) -> Option<u32> {
    // No frame's whole window has the cover's colour.
    if !services::AppServices::preferences(cx).cover_gradient
        || appearance::Appearance::palette(cx).no_frame()
    {
        return None;
    }
    let side =
        f32::from(tokens::ALBUM_ARTWORK.size.to_pixels(window.rem_size())) * window.scale_factor();
    cache.update(cx, |cache, cx| {
        cache.cover_colour(url?, side.ceil() as u32, window, cx)
    })
}

/// Whether a page's "…" menu is open.
#[derive(Default)]
struct MoreMenu {
    open: bool,
    /// Counts openings, so each one animates in afresh.
    opened: usize,
    /// When a press outside the menu last closed it. The button's own click
    /// lands just after, and must not open the menu again.
    dismissed_at: Option<std::time::Instant>,
}

impl MoreMenu {
    fn toggle(&mut self) {
        let just_dismissed = self
            .dismissed_at
            .take()
            .is_some_and(|at| at.elapsed() < Duration::from_millis(300));
        if self.open {
            self.open = false;
        } else if !just_dismissed {
            self.open = true;
            self.opened = self.opened.wrapping_add(1);
        }
    }

    fn dismiss(&mut self) {
        if self.open {
            self.dismissed_at = Some(std::time::Instant::now());
            self.open = false;
        }
    }

    fn close(&mut self) {
        self.open = false;
    }
}

/// The "…" button with its menu hanging from the button's left edge. The menu
/// is deferred so the rows below never paint over it.
fn more_dropdown(
    palette: CadencePalette,
    id: &'static str,
    state: &MoreMenu,
    items: Vec<AnyElement>,
    on_toggle: impl Fn(&gpui_kit::ClickEvent, &mut Window, &mut App) + 'static,
    on_dismiss: impl Fn(&gpui_kit::MouseDownEvent, &mut Window, &mut App) + 'static,
    cx: &App,
) -> Div {
    // The button is 48px tall; the menu clears it by 6px.
    const BELOW_BUTTON: f32 = 54.;
    let wrapper = div().relative().flex_none().child(
        components::more_button(palette, id, state.open)
            .test_support()
            .on_click(on_toggle),
    );
    if !state.open {
        return wrapper;
    }
    let menu = components::solid_menu_surface(palette)
        .id(SharedString::from(format!("{id}-menu")))
        .test_support()
        .absolute()
        .left_0()
        .top(px(BELOW_BUTTON))
        .gap_0p5()
        .on_mouse_down_out(on_dismiss)
        .children(items);
    // Fades in and settles down from 4px above, so it reads as coming from
    // the button.
    let menu = if cx.reduce_motion() {
        menu.into_any_element()
    } else {
        menu.with_animation(
            (id, state.opened),
            Animation::new(Duration::from_millis(160)).with_easing(ease_out_quint()),
            |menu, progress| {
                menu.opacity(progress)
                    .top(px(BELOW_BUTTON - 4. * (1. - progress)))
            },
        )
        .into_any_element()
    };
    wrapper.child(deferred(menu).with_priority(1))
}

/// The cover at the head of an album or playlist page, lifted off the page by
/// a soft shadow.
fn detail_cover(
    palette: CadencePalette,
    cache: &Entity<image_cache::BoundedImageCache>,
    url: Option<&str>,
    fallback: CadenceIcon,
    window: &Window,
) -> Div {
    let art = match palette.no_frame() {
        true if no_frame::is_tight(window) => tokens::ArtworkSize {
            size: Rems(9.5),
            radius: Rems(1.),
        },
        true => tokens::ArtworkSize {
            radius: Rems(1.25),
            ..tokens::ALBUM_ARTWORK
        },
        false => tokens::ALBUM_ARTWORK,
    };
    let radius = art.radius;
    // Black reads far heavier on a light page, so it is eased there.
    let dark = {
        let surface = palette.surface;
        ((surface >> 16) & 0xff) + ((surface >> 8) & 0xff) + (surface & 0xff) < 384
    };
    let layer = |y: f32, blur: f32, alpha: u32| {
        let alpha = if dark { alpha } else { alpha * 2 / 5 };
        gpui_kit::BoxShadow::new(px(0.), px(y), gpui_kit::rgba(alpha).into()).blur_radius(px(blur))
    };
    // No pale glow behind the cover: spread this wide and this faint, a screen
    // has too few brightness steps to draw it, and it shows as rings.
    let (mid, wide) = if palette.no_frame() {
        // The page is cut off where its card would be, and with no card there
        // the cut shows as a line. A shadow reaches nearly three times its
        // blur, so these end inside the page's margin.
        (layer(6., 9., 0x00000040), layer(12., 12., 0x00000055))
    } else {
        (layer(8., 16., 0x00000040), layer(24., 48., 0x00000055))
    };
    let shadows = vec![layer(1., 2., 0x00000040), mid, wide];
    div()
        .relative()
        .flex_none()
        .rounded(radius)
        // A tight shadow where the cover meets the page, a mid one for lift
        // and a wide soft one for depth, rather than a single smudge.
        .shadow(shadows)
        .child(components::artwork(palette, cache, url, art, fallback))
        .child(components::cover_ring(palette, radius))
}

/// Apple's cover at the head of an album or playlist page.
fn apple_cover(
    palette: CadencePalette,
    cache: &Entity<image_cache::BoundedImageCache>,
    url: Option<&str>,
    fallback: CadenceIcon,
    window: &Window,
    cx: &App,
) -> Div {
    apple::page_header::cover(components::artwork(
        palette,
        cache,
        url,
        tokens::ArtworkSize {
            size: apple::page_header::cover_size(window, cx),
            radius: apple::rems(8.),
        },
        fallback,
    ))
}

fn page_header(palette: CadencePalette) -> Div {
    div()
        .flex()
        .flex_none()
        .items_center()
        .gap_7()
        .mb(DETAIL_HEADER_PADDING)
        // The buttons stand on the cover's foot.
        .when(palette.no_frame(), |header| header.items_end())
}

#[cfg(test)]
mod retained_page_tests {
    use super::*;
    fn dated_album(id: usize, date: Option<&str>) -> model::Album {
        let mut album = crate::app::test_support::gallery_results().albums.remove(0);
        album.source_id = format!("date-{id}");
        album.release_date = date.map(str::to_owned);
        album
    }

    #[test]
    fn release_dates_accept_spotify_precision_and_reject_invalid_dates() {
        for (date, expected) in [
            (Some("2026"), Some((2026, 1, 1))),
            (Some("2026-11"), Some((2026, 11, 1))),
            (Some("2024-02-29"), Some((2024, 2, 29))),
            (Some("2025-02-29"), None),
            (Some("2026-04-31"), None),
            (Some("2026-00-01"), None),
            (Some("2026-12-00"), None),
            (Some("0000"), None),
            (Some("20x6"), None),
            (Some("2026-1"), None),
            (None, None),
        ] {
            assert_eq!(
                album_release_key(&dated_album(0, date)),
                expected,
                "{date:?}"
            );
        }
    }

    #[test]
    fn later_pages_merge_newest_first_keep_equal_dates_stable_and_anchor_visible_releases() {
        let mut cx = gpui_kit::HeadlessAppContext::with_asset_source(
            Arc::new(gpui_kit::NoopTextSystem),
            Arc::new(assets::CadenceAssets),
        );
        cx.update(|cx| {
            let _probe = crate::app::test_support::initialize(cx, ThemePreference::Dark);
            let page = cx.new(|cx| ArtistPage::new(services::AppServices::backend(cx), cx));
            page.update(cx, |page, _| {
                page.append_album_page(model::ArtistAlbumPage {
                    albums: vec![
                        dated_album(0, None),
                        dated_album(1, Some("2024")),
                        dated_album(2, Some("2026-02")),
                    ],
                    next_offset: Some(3),
                    total: 7,
                });
                assert_eq!(
                    page.albums
                        .iter()
                        .map(|a| a.source_id.as_str())
                        .collect::<Vec<_>>(),
                    ["date-2", "date-1", "date-0"]
                );
                page.content_layout = Some((0, 3, 1, px(16.), true, true, false));
                page.content_state.reset(6);
                page.content_state.scroll_to(gpui_kit::ListOffset {
                    item_ix: 3,
                    offset_in_item: px(12.),
                });
                page.append_album_page(model::ArtistAlbumPage {
                    albums: vec![
                        dated_album(3, Some("2026-11-09")),
                        dated_album(4, Some("2026-02-01")),
                        dated_album(5, Some("2025-12-31")),
                        dated_album(1, Some("2024")),
                    ],
                    next_offset: None,
                    total: 7,
                });
                assert_eq!(
                    page.albums
                        .iter()
                        .map(|a| a.source_id.as_str())
                        .collect::<Vec<_>>(),
                    ["date-3", "date-2", "date-4", "date-5", "date-1", "date-0"]
                );
                let anchor = page.pending_album_anchor.unwrap();
                assert_eq!(anchor.item_ix, 6);
                assert_eq!(anchor.offset_in_item, px(12.));
                assert_eq!(page.album_ids.len(), 6);
            });
        });
    }

    #[test]
    fn clearing_artist_releases_discography_allocations_and_popular_tracks() {
        let mut cx = gpui_kit::HeadlessAppContext::with_asset_source(
            Arc::new(gpui_kit::NoopTextSystem),
            Arc::new(assets::CadenceAssets),
        );
        cx.update(|cx| {
            let _probe = crate::app::test_support::initialize(cx, ThemePreference::Dark);
            let page = cx.new(|cx| ArtistPage::new(services::AppServices::backend(cx), cx));
            let tracks: Arc<[model::Track]> = vec![crate::app::test_support::track(0)].into();
            let weak = Arc::downgrade(&tracks);
            page.update(cx, |page, cx| {
                page.tracks = tracks;
                page.track_list
                    .update(cx, |list, cx| list.show("artist", page.tracks.clone(), cx));
                page.append_album_page(crate::app::test_support::gallery_results().albums.into());
                assert!(!page.albums.is_empty());
                assert!(!page.album_ids.is_empty());
                page.clear(cx);
                assert_eq!(page.albums.capacity(), 0);
                assert_eq!(page.album_ids.capacity(), 0);
                assert_eq!(page.content_state.item_count(), 0);
                assert!(page.next_album_offset.is_none());
            });
            assert!(
                weak.upgrade().is_none(),
                "cleared artist retained its hidden popular rows"
            );
        });
    }

    #[test]
    fn clearing_or_replacing_search_releases_the_hidden_track_list_and_all_result_arrays() {
        let mut cx = gpui_kit::HeadlessAppContext::with_asset_source(
            Arc::new(gpui_kit::NoopTextSystem),
            Arc::new(assets::CadenceAssets),
        );
        cx.update(|cx| {
            let _probe = crate::app::test_support::initialize(cx, ThemePreference::Dark);
            let page = cx.new(|cx| SearchPage::new(services::AppServices::backend(cx), cx));
            for replacing in [false, true] {
                let tracks: Arc<[model::Track]> = vec![crate::app::test_support::track(0)].into();
                let weak = Arc::downgrade(&tracks);
                let results = crate::app::test_support::gallery_results();
                let artists: Arc<[model::Artist]> = results.artists.into();
                let albums: Arc<[model::Album]> = results.albums.into();
                let weak_artists = Arc::downgrade(&artists);
                let weak_albums = Arc::downgrade(&albums);
                page.update(cx, |page, cx| {
                    page.artists = artists;
                    page.albums = albums;
                    page.tracks = tracks;
                    page.track_list
                        .update(cx, |list, cx| list.show("search", page.tracks.clone(), cx));
                    if replacing {
                        page.set_query("next".into(), cx);
                        assert!(page.submit(cx));
                    } else {
                        page.clear(cx);
                    }
                });
                assert!(
                    weak.upgrade().is_none(),
                    "hidden track list retained a cleared search"
                );
                assert!(weak_artists.upgrade().is_none());
                assert!(weak_albums.upgrade().is_none());
            }
        });
    }

    #[test]
    fn navigating_away_releases_oversized_album_metadata_even_before_the_next_reply() {
        let mut cx = gpui_kit::HeadlessAppContext::with_asset_source(
            Arc::new(gpui_kit::NoopTextSystem),
            Arc::new(assets::CadenceAssets),
        );
        cx.update(|cx| {
            let _probe = crate::app::test_support::initialize(cx, ThemePreference::Dark);
            let page = cx.new(|cx| AlbumPage::new(services::AppServices::backend(cx), cx));
            let tracks: Arc<[model::Track]> =
                vec![crate::app::test_support::track(0); RETAINED_PAGE_TRACK_LIMIT + 1].into();
            let weak = Arc::downgrade(&tracks);
            page.update(cx, |page, cx| {
                page.reference = Some(model::AlbumRef {
                    source_id: Some("old".into()),
                    ..Default::default()
                });
                page.loaded = true;
                page.loaded_at = Some(SystemTime::now());
                page.tracks = tracks;
                page.track_list
                    .update(cx, |list, cx| list.show("old", page.tracks.clone(), cx));
                page.open(
                    model::AlbumRef {
                        source_id: Some("new".into()),
                        ..Default::default()
                    },
                    cx,
                );
                assert!(page.previous.is_none());
            });
            assert!(
                weak.upgrade().is_none(),
                "hidden list must not retain an evicted album"
            );
        });
    }

    #[test]
    fn inactive_pages_are_bounded_by_track_count_and_metadata_bytes() {
        let mut track = crate::app::test_support::track(0);
        assert!(can_retain_tracks(std::slice::from_ref(&track)));
        track.source_id = "x".repeat(RETAINED_PAGE_BYTES);
        assert!(!can_retain_tracks(std::slice::from_ref(&track)));
        let tracks = vec![crate::app::test_support::track(0); RETAINED_PAGE_TRACK_LIMIT + 1];
        assert!(!can_retain_tracks(&tracks));
    }
}
