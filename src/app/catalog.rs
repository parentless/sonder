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

/// The tracks of one Spotify playlist.
pub(super) struct PlaylistPage {
    viewport_request: Option<gpui_kit::Task<()>>,
    visible_range: Range<usize>,
    request_offset: Option<u32>,
    play_on_load: bool,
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
        self.track_list.update(cx, |list, cx| list.close_menu(cx));
    }

    /// Starts the page's contents from the top, if there is anything to play.
    pub(super) fn play(
        &mut self,
        _: &Rc<RefCell<playlist_buffer::PlaylistBuffer>>,
        cx: &mut Context<Self>,
    ) {
        let playback = self.tracks.borrow().first_playback();
        if let (Some((tracks, index, next)), Some(playlist)) = (playback, self.selected.clone()) {
            self.player.update(cx, |player, cx| {
                player.play_playlist(playlist, tracks, index, next, cx)
            });
        } else {
            let missing = self.tracks.borrow().missing_start();
            if let (Some(playlist), Some(offset)) = (self.selected.clone(), missing) {
                self.play_on_load = true;
                self.viewport_request = None;
                self.fetch_page(playlist, offset, cx);
            }
        }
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
                            if let Some((tracks, index, next)) = playback {
                                page.play_on_load = false;
                                page.player.update(cx, |player, cx| {
                                    player.play_playlist(playlist, tracks, index, next, cx)
                                });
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
    content_layout: Option<(usize, usize, usize, Pixels, bool, bool)>,
    content_columns: usize,
    content_guessed_at: Pixels,
    pending_album_anchor: Option<gpui_kit::ListOffset>,
    pub(super) header_motion: Entity<artist_header::ArtistHeader>,
    loaded: bool,
    error: Option<SharedString>,
    loaded_at: Option<SystemTime>,
    request: Option<gpui_kit::Task<()>>,
    /// How many people listened this month, when Spotify says. Shown under the
    /// artist's name; asked for beside the page itself and left out on failure.
    monthly_listeners: Option<u64>,
    listeners_request: Option<gpui_kit::Task<()>>,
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
            header_motion,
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

    /// Shows the artist's monthly listeners under their name.
    fn set_monthly_listeners(&mut self, listeners: Option<u64>, cx: &mut Context<Self>) {
        self.monthly_listeners = listeners;
        self.header_motion.update(cx, |header, cx| {
            header.listeners = listeners.map(|count| {
                SharedString::from(format!("{} monthly listeners", profile::thousands(count)))
            });
            cx.notify();
        });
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
                match result {
                    Ok(overview) => {
                        page.track_list
                            .update(cx, |list, cx| list.set_plays(overview.plays, cx));
                        page.set_monthly_listeners(overview.monthly_listeners, cx);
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

    fn discography_footer(&self, columns: usize, cx: &mut Context<Self>) -> AnyElement {
        let palette = appearance::Appearance::palette(cx);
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
        if index == 0 {
            let header = self.header(window, cx);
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
            let palette = appearance::Appearance::palette(cx);
            return div()
                .px_8()
                .child(components::list_skeleton_rows(palette, 3))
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
                appearance::Appearance::palette(cx),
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
                .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                .text_color(rgb(appearance::Appearance::palette(cx).text_primary))
                .child(title)
        };
        if index == 1 {
            return div()
                .px_8()
                .w_full()
                .pt_6()
                .pb_3()
                .flex()
                .flex_col()
                .gap_3()
                .child(heading("artist-discography-heading", "Discography"))
                .when(self.albums.is_empty(), |section| {
                    section.child(components::page_detail(
                        appearance::Appearance::palette(cx),
                        "No releases available",
                    ))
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
                album_skeleton_card(appearance::Appearance::palette(cx))
            } else {
                div().w(tokens::ALBUM_CARD_ARTWORK.size + Rems(1.))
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
        let heading = |id, title| {
            div()
                .id(id)
                .test_support()
                .text_xl()
                .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                .text_color(rgb(appearance::Appearance::palette(cx).text_primary))
                .child(title)
        };
        div()
            .px_8()
            .w_full()
            .flex()
            .flex_col()
            .gap_3()
            .child(heading("artist-popular-heading", "Popular"))
            .when(self.tracks.is_empty(), |section| {
                section.child(components::page_detail(
                    appearance::Appearance::palette(cx),
                    "No popular tracks available",
                ))
            })
            .when(!self.tracks.is_empty(), |section| {
                section.child(self.track_list.clone())
            })
            .when(self.tracks.len() > POPULAR_COLLAPSED, |section| {
                let palette = appearance::Appearance::palette(cx);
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
        let palette = appearance::Appearance::palette(cx);
        let year = album
            .release_date
            .as_deref()
            .and_then(|date| date.get(..4))
            .unwrap_or("Release")
            .to_owned();

        let source_id = album.source_id.clone();
        components::button(palette, ("artist-album", index))
            .test_support()
            .w(tokens::ALBUM_CARD_ARTWORK.size + Rems(1.))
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
                    .w(tokens::ALBUM_CARD_ARTWORK.size)
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .items_start()
                    .gap_2p5()
                    .child(components::artwork(
                        palette,
                        &self.image_cache,
                        album.artwork_url.as_deref(),
                        tokens::ALBUM_CARD_ARTWORK,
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
        #[derive(Clone, Copy)]
        enum Top {
            Artist(usize),
            Album(usize),
            Track(usize),
        }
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
                .on_click(cx.listener(move |this, _, _, cx| match top {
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
                }))
                .into_any_element(),
        )
    }

    fn artist_card(&self, index: usize, width: Rems, cx: &mut Context<Self>) -> AnyElement {
        let palette = appearance::Appearance::palette(cx);
        let artist = &self.artists[index];
        let cache = services::AppServices::image_cache(cx);
        components::button(palette, ("search-artist", index))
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
            .child(components::rectangular_artwork(
                palette,
                &cache,
                artist.artwork_url.as_deref(),
                tokens::SEARCH_ARTIST_ARTWORK,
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
                .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                .text_color(rgb(palette.text_primary))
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
            Rems(((available - (columns - 1) as f32) / columns as f32 - 0.75).max(1.))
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
                .child(heading("search-artists-heading", "Top Artists"))
                .when(self.artists.is_empty(), |section| {
                    section.child(components::page_detail(palette, "No artists found"))
                })
                .child(artists);
            let albums_section = div()
                .flex()
                .flex_col()
                .gap_3()
                .child(heading("search-albums-heading", "Top Albums"))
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
                            .child(
                                div()
                                    .w(Rems(20.))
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
            .bg(rgb(palette.surface))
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
                            .pt_3()
                            .pr(px(48.))
                            .w_full()
                            .child(components::page_heading(
                                palette,
                                "Search results",
                                format!(
                                    "Results for {}",
                                    // What was searched, not what is being typed now.
                                    self.requested
                                        .as_ref()
                                        .map_or(self.query.as_str(), |(asked, _)| asked.as_str())
                                ),
                            ))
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
    fn header(&self, cx: &mut Context<Self>) -> Div {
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
        page_header()
            .child(detail_cover(
                palette,
                &self.image_cache,
                artwork_url.as_deref(),
                CadenceIcon::Playlist,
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
                        components::page_title(palette, name)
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
                            .child(
                                components::play_circle(palette, "playlist-play")
                                    .test_support()
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.play(&playback_tracks, cx);
                                    })),
                            )
                            .child(
                                components::icon_button(
                                    palette,
                                    "playlist-pin",
                                    if pinned {
                                        CadenceIcon::PinFilled
                                    } else {
                                        CadenceIcon::Pin
                                    },
                                )
                                .bg(rgb(if pinned {
                                    palette.selection
                                } else {
                                    palette.control
                                }))
                                .on_click(cx.listener(
                                    move |this, _, _, cx| {
                                        if let Some(playlist) = this.selected.clone() {
                                            this.library.update(cx, |library, cx| {
                                                library.set_playlist_pinned(playlist, !pinned, cx)
                                            });
                                        }
                                        cx.notify();
                                    },
                                )),
                            ),
                    ),
            )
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
        let pad = Rems(2.).to_pixels(window.rem_size());
        let songs = self.track_list.read(cx).track_count();
        if index == 0 {
            let wash = cover_tint(&self.image_cache, self.artwork_url().as_deref(), window, cx)
                .map(|colour| components::cover_wash(palette, colour, cx));
            return div()
                .relative()
                .w_full()
                .px_8()
                .pt(DETAIL_HEADER_PADDING + tokens::TOOLBAR_HEIGHT)
                .children(wash)
                .child(self.header(cx))
                .into_any_element();
        }
        if index == 1 {
            return div()
                .w_full()
                .pl(pad)
                .pr(pad + px(16.))
                .child(self.track_list.read(cx).column_titles(palette, window))
                .into_any_element();
        }
        if index < track_list::ROWS_BEFORE + songs {
            let compact = self.track_list.read(cx).is_compact(window);
            let row = self.track_list.update(cx, |list, cx| {
                list.row(index - track_list::ROWS_BEFORE, compact, window, cx)
            });
            return div()
                .w_full()
                .pl(pad)
                .pr(pad + px(16.))
                .child(row)
                .into_any_element();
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
                .map(|colour| components::cover_wash(palette, colour, cx));
            return components::page("playlist-page")
                .relative()
                .bg(rgb(palette.surface))
                .text_color(rgb(palette.text))
                .pt(DETAIL_HEADER_PADDING + tokens::TOOLBAR_HEIGHT)
                .children(wash)
                .child(self.header(cx))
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
            tokens::TRACK_ROW_HEIGHT.to_pixels(window.rem_size()),
            window,
        );
        div()
            .id("playlist-page")
            .relative()
            .size_full()
            .min_h_0()
            .bg(rgb(palette.surface))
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
        .w(tokens::ALBUM_CARD_ARTWORK.size + Rems(1.))
        .flex_none()
        .p_2()
        .flex()
        .flex_col()
        .items_start()
        .gap_2p5()
        .child(
            div()
                .w(tokens::ALBUM_CARD_ARTWORK.size)
                .h(tokens::ALBUM_CARD_ARTWORK.size)
                .rounded(tokens::ALBUM_CARD_ARTWORK.radius)
                .bg(rgb(palette.control)),
        )
        .child(bar(Rems(7.), Rems(0.9)))
        .child(bar(Rems(3.), Rems(0.75)))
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
        let overlay_inset = tokens::TOOLBAR_HEIGHT.to_pixels(window.rem_size());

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
        let palette = appearance::Appearance::palette(cx);
        // Identity is synchronized on navigation/replies, not copied during
        // every page repaint. The overlay owns its finite motion independently.
        let columns = self.content_columns;
        let layout = (
            self.tracks.len(),
            self.albums.len(),
            columns,
            window.rem_size(),
            self.loaded && self.error.is_none(),
            self.next_album_offset.is_some(),
        );
        if self.content_layout != Some(layout) {
            let count = if layout.4 {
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
                if old.0 == layout.0 && old.2 == layout.2 && old.3 == layout.3 && old.1 <= layout.1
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
            .bg(rgb(palette.surface))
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
                                    if self_header.read(cx).is_stale(offset, available) {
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
                                    let stride = (tokens::ALBUM_CARD_ARTWORK.size + Rems(1.5))
                                        .to_pixels(window.rem_size());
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
    }
}

impl AlbumPage {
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
    fn header(&self, cx: &mut Context<Self>) -> Div {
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
        page_header()
            .child(detail_cover(
                palette,
                &self.image_cache,
                artwork_url.as_deref(),
                CadenceIcon::MusicNote,
            ))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .items_start()
                    .gap_2()
                    .child(
                        components::page_title(palette, name)
                            .font_weight(gpui_kit::FontWeight::BOLD),
                    )
                    .child(detail)
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_3()
                            .mt_3()
                            .child(
                                components::play_circle(palette, "album-play")
                                    .test_support()
                                    .on_click({
                                        let tracks = playback_tracks.clone();
                                        cx.listener(move |this, _, _, cx| {
                                            this.play(&tracks, cx);
                                        })
                                    }),
                            )
                            .when(can_queue || can_review, |row| row.child(more)),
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
        let pad = Rems(2.).to_pixels(window.rem_size());
        let songs = self.track_list.read(cx).track_count();
        if index == 0 {
            let wash = cover_tint(&self.image_cache, self.artwork_url().as_deref(), window, cx)
                .map(|colour| components::cover_wash(palette, colour, cx));
            return div()
                .relative()
                .w_full()
                .px_8()
                .pt(DETAIL_HEADER_PADDING + tokens::TOOLBAR_HEIGHT)
                .children(wash)
                .child(self.header(cx))
                .into_any_element();
        }
        if index == 1 {
            return div()
                .w_full()
                .pl(pad)
                .pr(pad + px(16.))
                .child(self.track_list.read(cx).column_titles(palette, window))
                .into_any_element();
        }
        if index < track_list::ROWS_BEFORE + songs {
            let compact = self.track_list.read(cx).is_compact(window);
            let row = self.track_list.update(cx, |list, cx| {
                list.row(index - track_list::ROWS_BEFORE, compact, window, cx)
            });
            return div()
                .w_full()
                .pl(pad)
                .pr(pad + px(16.))
                .child(row)
                .into_any_element();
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
                .map(|colour| components::cover_wash(palette, colour, cx));
            return components::page("album-page")
                .relative()
                .bg(rgb(palette.surface))
                .text_color(rgb(palette.text))
                .pt(DETAIL_HEADER_PADDING + tokens::TOOLBAR_HEIGHT)
                .children(wash)
                .child(self.header(cx))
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
            tokens::TRACK_ROW_HEIGHT.to_pixels(window.rem_size()),
            window,
        );
        div()
            .id("album-page")
            .relative()
            .size_full()
            .min_h_0()
            .bg(rgb(palette.surface))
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
    if !services::AppServices::preferences(cx).cover_gradient {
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
) -> Div {
    let radius = tokens::ALBUM_ARTWORK.radius;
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
    let shadows = vec![
        layer(1., 2., 0x00000040),
        layer(8., 16., 0x00000040),
        layer(24., 48., 0x00000055),
    ];
    div()
        .relative()
        .flex_none()
        .rounded(radius)
        // A tight shadow where the cover meets the page, a mid one for lift
        // and a wide soft one for depth, rather than a single smudge.
        .shadow(shadows)
        .child(components::artwork(
            palette,
            cache,
            url,
            tokens::ALBUM_ARTWORK,
            fallback,
        ))
        .child(components::cover_ring(radius))
}

fn page_header() -> Div {
    div()
        .flex()
        .flex_none()
        .items_center()
        .gap_7()
        .mb(DETAIL_HEADER_PADDING)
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
                page.content_layout = Some((0, 3, 1, px(16.), true, true));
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
