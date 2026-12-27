use super::*;
use gpui_kit::TestSupportExt as _;
use std::cell::RefCell;

use page::PageEvent;

/// A virtualized table of tracks with a per-row action menu.
///
/// The list owns which row's menu is open, and a click landing anywhere else
/// dismisses it. Dismissal that no click drives -- a keyboard route change, a
/// scroll outside the table -- is the workspace's to trigger, via
/// `close_menu`, because the menu outlives the page going off screen.
/// Whether this list's odd rows may be tinted. New never stripes; the stored
/// choices wait for the other looks.
fn stripes_allowed(
    palette: CadencePalette,
    striped_rows: bool,
    striped_lists: bool,
    plain_rows: bool,
) -> bool {
    !palette.new_look() && !palette.apple() && striped_rows && (!plain_rows || striped_lists)
}

pub(super) struct TrackList {
    /// Set by `show`, which always runs before the list is first painted.
    id: Option<ElementId>,
    tracks: Arc<[model::Track]>,
    playlist_tracks: Option<Rc<RefCell<playlist_buffer::PlaylistBuffer>>>,
    shown_playlist_len: usize,
    /// Rows to show as placeholders while the tracks load, when there are none.
    placeholder_rows: usize,
    /// The row whose action menu is open, keyed by source ID and row index so
    /// the same track appearing twice opens only the row that was clicked.
    menu_open: Option<(Rc<str>, usize)>,
    inline_rows: bool,
    queue_mode: bool,
    /// The queue standing in its own card, where the columns are tighter.
    narrow_queue: bool,
    /// The colours of a page that has its own, such as an artist's.
    palette: Option<CadencePalette>,
    /// Liked Songs, playlists and local files stay plain unless the listener
    /// turns on stripes for their own lists.
    plain_rows: bool,
    hide_header: bool,
    /// Where the album column would be, plays are counted instead.
    plays_column: bool,
    plays: model::TrackPlays,
    /// Where the album column would be, the song's tempo, key and energy are
    /// shown instead, once the listener has asked to X-ray the playlist.
    xray_column: bool,
    features: crate::xray::TrackFeatures,
    /// Songs Spotify found by their lyrics.
    lyric_matches: Arc<std::collections::HashSet<String>>,
    playlist_context: Option<(model::Playlist, Option<u32>)>,
    scroll: gpui_kit::UniformListScrollHandle,
    hover: components::HoverHighlight,
    menu_position: Option<gpui_kit::Point<Pixels>>,
    menu_generation: u64,
    /// Whether the "Add to playlist" list is out beside the open menu.
    submenu_open: bool,
    submenu_scroll: gpui_kit::ScrollHandle,
    /// Album already on screen, whose "Go to album" entry would go nowhere.
    current_album_id: Option<String>,
    library: Entity<library::Library>,
    _library_subscription: Subscription,
    player: Entity<player::Player>,
    image_cache: Entity<image_cache::BoundedImageCache>,
}

impl EventEmitter<PageEvent> for TrackList {}

impl TrackList {
    pub(super) fn new(cx: &mut Context<Self>) -> Self {
        let library = services::AppServices::library(cx);
        // A like made from a row (or anywhere else) must repaint every heart.
        let library_subscription = cx.observe(&library, |_, _, cx| cx.notify());
        Self {
            _library_subscription: library_subscription,
            id: None,
            tracks: Arc::default(),
            playlist_tracks: None,
            shown_playlist_len: 0,
            placeholder_rows: 0,
            menu_open: None,
            inline_rows: false,
            queue_mode: false,
            narrow_queue: false,
            palette: None,
            plain_rows: false,
            hide_header: false,
            plays_column: false,
            plays: Arc::default(),
            xray_column: false,
            features: Arc::default(),
            lyric_matches: Arc::default(),
            playlist_context: None,
            scroll: gpui_kit::UniformListScrollHandle::new(),
            hover: components::HoverHighlight::default(),
            menu_position: None,
            menu_generation: 0,
            submenu_open: false,
            submenu_scroll: gpui_kit::ScrollHandle::new(),
            current_album_id: None,
            library,
            player: services::AppServices::player(cx),
            image_cache: services::AppServices::image_cache(cx),
        }
    }

    pub(super) fn for_queue(mut self) -> Self {
        self.queue_mode = true;
        self.hide_header = true;
        self
    }

    fn row_palette(&self, cx: &App) -> CadencePalette {
        self.palette
            .unwrap_or_else(|| appearance::Appearance::palette(cx))
    }

    /// Draws the rows in the page's own colours.
    pub(super) fn set_palette(&mut self, palette: Option<CadencePalette>, cx: &mut Context<Self>) {
        if self.palette != palette {
            self.palette = palette;
            cx.notify();
        }
    }

    /// Follows where the queue is drawn: in its own card, or as the wider
    /// drawer over the page.
    pub(super) fn set_narrow_queue(&mut self, narrow: bool, cx: &mut Context<Self>) {
        if self.narrow_queue != narrow {
            self.narrow_queue = narrow;
            cx.notify();
        }
    }

    /// Artist top tracks are a bounded section inside the page's outer list.
    /// Avoid a nested scroll area so wheel input continues into Discography.
    pub(super) fn with_inline_rows(mut self) -> Self {
        self.inline_rows = true;
        self
    }

    pub(super) fn without_stripes(mut self) -> Self {
        self.plain_rows = true;
        self
    }

    /// For lists whose songs are already known by album or artist, such as an
    /// album's own songs or an artist's popular ones: the album column counts
    /// plays instead.
    pub(super) fn with_plays_column(mut self) -> Self {
        self.plays_column = true;
        self
    }

    /// The plays to show, by song id; empty until Spotify has said.
    pub(super) fn set_plays(&mut self, plays: model::TrackPlays, cx: &mut Context<Self>) {
        if !Arc::ptr_eq(&self.plays, &plays) {
            self.plays = plays;
            cx.notify();
        }
    }

    /// Turns the X-ray columns on or off.
    pub(super) fn set_xray(&mut self, on: bool, cx: &mut Context<Self>) {
        if self.xray_column != on {
            self.xray_column = on;
            cx.notify();
        }
    }

    /// The song details to show, by song id; songs not in it stay blank.
    pub(super) fn set_features(
        &mut self,
        features: crate::xray::TrackFeatures,
        cx: &mut Context<Self>,
    ) {
        if !Arc::ptr_eq(&self.features, &features) {
            self.features = features;
            cx.notify();
        }
    }

    /// The songs to label "Lyrics match", by song id.
    pub(super) fn set_lyric_matches(
        &mut self,
        matches: Arc<std::collections::HashSet<String>>,
        cx: &mut Context<Self>,
    ) {
        if !Arc::ptr_eq(&self.lyric_matches, &matches) {
            self.lyric_matches = matches;
            cx.notify();
        }
    }

    pub(super) fn without_header(mut self) -> Self {
        self.hide_header = true;
        self
    }

    /// Shows `tracks` under `id`, which pages vary per playlist or album so
    /// that opening a different one starts back at the top of the list.
    ///
    /// Pages call this from `render`, so the early return below is what keeps
    /// the notify cycle finite: callers must pass a stored `Arc` clone, not a
    /// slice rebuilt every frame, or every render schedules another one.
    pub(super) fn show(
        &mut self,
        id: impl Into<ElementId>,
        tracks: Arc<[model::Track]>,
        cx: &mut Context<Self>,
    ) {
        let id = Some(id.into());
        if self.playlist_tracks.is_none() && self.id == id && Arc::ptr_eq(&self.tracks, &tracks) {
            return;
        }
        if self.id != id {
            self.scroll = gpui_kit::UniformListScrollHandle::new();
        }
        self.id = id;
        self.playlist_tracks = None;
        self.placeholder_rows = 0;
        self.tracks = tracks;
        self.menu_open = None;
        cx.notify();
    }

    /// Shows `count` placeholder rows, shaped like the rows that will replace
    /// them, while the tracks are still loading.
    pub(super) fn show_placeholder(
        &mut self,
        id: impl Into<ElementId>,
        count: usize,
        cx: &mut Context<Self>,
    ) {
        let id = Some(id.into());
        if self.id == id && self.placeholder_rows == count && self.tracks.is_empty() {
            return;
        }
        if self.id != id {
            self.scroll = gpui_kit::UniformListScrollHandle::new();
        }
        self.id = id;
        self.playlist_tracks = None;
        self.tracks = Arc::default();
        self.placeholder_rows = count;
        self.menu_open = None;
        cx.notify();
    }

    /// Playlist pagination appends to one UI-thread buffer. The list reads only
    /// visible rows, avoiding a full metadata copy for each fifteen-entry page.
    pub(super) fn show_playlist(
        &mut self,
        id: impl Into<ElementId>,
        tracks: Rc<RefCell<playlist_buffer::PlaylistBuffer>>,
        cx: &mut Context<Self>,
    ) {
        let id = Some(id.into());
        let len = tracks.borrow().revision;
        if self.id == id
            && self
                .playlist_tracks
                .as_ref()
                .is_some_and(|old| Rc::ptr_eq(old, &tracks))
            && self.shown_playlist_len == len
        {
            return;
        }
        if self.id != id {
            self.scroll = gpui_kit::UniformListScrollHandle::new();
        }
        self.id = id;
        self.tracks = Arc::default();
        self.placeholder_rows = 0;
        self.playlist_tracks = Some(tracks);
        self.shown_playlist_len = len;
        self.menu_open = None;
        cx.notify();
    }

    /// Whether rows use the narrow layout, which drops the album column.
    pub(super) fn is_compact(&self, window: &Window, cx: &App) -> bool {
        // Apple's albums carry no Album column, unless it holds something
        // else.
        let bare_album = appearance::Appearance::palette(cx).apple()
            && self.current_album_id.is_some()
            && !self.plays_column
            && !self.xray_column;
        bare_album
            || self.bare_rows(cx)
            || self.queue_mode
            || new_look::is_compact_song_list(window, cx)
    }

    /// Apple's short lists of songs, the queue and the ones beside a search's
    /// best match, carry neither numbers nor albums.
    fn bare_rows(&self, cx: &App) -> bool {
        (self.queue_mode || (self.inline_rows && !self.plays_column))
            && appearance::Appearance::palette(cx).apple()
    }

    /// The titles above the rows, for pages that scroll the list with
    /// everything else.
    pub(super) fn column_titles(
        &self,
        palette: CadencePalette,
        window: &Window,
        cx: &App,
    ) -> AnyElement {
        // Apple heads every table the same way, Liked Songs included.
        if self.hide_header && !palette.apple() {
            return div().into_any_element();
        }
        track_row::track_list_header(
            palette,
            self.is_compact(window, cx),
            self.plays_column,
            self.xray_column,
        )
        .into_any_element()
    }

    pub(super) fn clear(&mut self, cx: &mut Context<Self>) {
        self.plays = Arc::default();
        self.lyric_matches = Arc::default();
        self.playlist_tracks = None;
        self.tracks = Arc::default();
        self.placeholder_rows = 0;
        self.id = None;
        self.menu_open = None;
        self.playlist_context = None;
        self.hover = components::HoverHighlight::default();
        cx.notify();
    }

    pub(super) fn track_count(&self) -> usize {
        self.playlist_tracks
            .as_ref()
            .map_or(self.tracks.len().max(self.placeholder_rows), |tracks| {
                tracks.borrow().len()
            })
    }

    /// Suppresses the "Go to album" entry for the album the page is showing.
    pub(super) fn set_current_album_id(
        &mut self,
        source_id: Option<String>,
        cx: &mut Context<Self>,
    ) {
        if self.current_album_id != source_id {
            self.current_album_id = source_id;
            cx.notify();
        }
    }

    pub(super) fn close_menu(&mut self, cx: &mut Context<Self>) {
        self.submenu_open = false;
        if self.menu_open.take().is_some() {
            cx.notify();
        }
    }

    pub(super) fn row(
        &mut self,
        index: usize,
        compact: bool,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let track = if let Some(tracks) = &self.playlist_tracks {
            tracks.borrow().get(index).cloned()
        } else {
            self.tracks.get(index).cloned()
        };
        let Some(track) = track else {
            let palette = self.row_palette(cx);
            let unavailable = self
                .playlist_tracks
                .as_ref()
                .is_some_and(|tracks| tracks.borrow().contains(index));
            if !unavailable {
                return track_row::track_skeleton_row(
                    palette,
                    index,
                    compact,
                    self.inline_rows,
                    // Album rows carry no cover, and neither do their placeholders.
                    self.current_album_id.is_none() && self.placeholder_rows == 0,
                )
                .into_any_element();
            }
            return div()
                .h_16()
                .w_full()
                .px_3()
                .flex()
                .items_center()
                .text_color(rgb(palette.text_muted))
                .child(format!("{}   Unavailable track", index + 1))
                .into_any_element();
        };
        let palette = self.row_palette(cx);
        let is_current_track = self.player.read(cx).is_current_track(&track);
        let menu_open = self
            .menu_open
            .as_ref()
            .is_some_and(|(id, row)| id.as_ref() == track.source_id && *row == index);
        let menu = menu_open
            .then(|| self.action_menu(&track, index, is_current_track, window, cx))
            .map(IntoElement::into_any_element);
        // Share one small identity across callbacks, rather than a full Track.
        // Input from a stale frame must never act on a different replacement row.
        let source_id: Rc<str> = Rc::from(track.source_id.as_str());
        let menu_source_id = source_id.clone();
        let provider = track.provider;
        let can_navigate = track
            .artists
            .iter()
            .any(|artist| artist.source_id.is_some())
            || track
                .album_ref
                .as_ref()
                .is_some_and(|album| album.source_id.is_some());
        // Apple's narrow queue leaves the heart to the row's menu.
        let like_shown = !(self.queue_mode && palette.apple());
        let like = (provider == model::Provider::Spotify && like_shown).then(|| {
            let library = self.library.read(cx);
            (
                library.is_spotify_liked(&track),
                library.spotify_like_busy(),
            )
        });
        let like_track = track.clone();
        let plays_key = track.source_id.clone();
        let lyrics = self.lyric_matches.contains(&plays_key);
        let striped = !self.queue_mode && index % 2 == 1 && {
            let preferences = services::AppServices::preferences(cx);
            stripes_allowed(
                palette,
                preferences.striped_rows,
                preferences.striped_lists,
                self.plain_rows,
            )
        };
        track_row::TrackRow::new(index, track, palette, self.image_cache.clone())
            .compact(compact)
            .narrow(self.narrow_queue)
            .striped(striped)
            .when_some(like, |row, (liked, busy)| {
                row.like(
                    liked,
                    busy,
                    cx.listener(move |this, _, _, cx| {
                        this.library.update(cx, |library, cx| {
                            // Read afresh: the heart on screen may be a frame old.
                            let liked = library.is_spotify_liked(&like_track);
                            library.set_spotify_liked(like_track.clone(), !liked, cx)
                        });
                    }),
                )
            })
            .dense(self.inline_rows)
            .hide_artwork(self.current_album_id.is_some())
            .unnumbered(self.bare_rows(cx))
            .lyrics(lyrics)
            .plays(
                self.plays_column
                    .then(|| self.plays.get(&plays_key).copied()),
            )
            .xray(
                self.xray_column
                    .then(|| self.features.get(&plays_key).copied()),
            )
            .when(can_navigate, |row| {
                let source_id = source_id.clone();
                row.navigation(cx.listener(
                    move |this, target: &track_row::TrackNavigation, _, cx| {
                        this.navigate_row(index, provider, &source_id, *target, cx);
                    },
                ))
            })
            .current(is_current_track)
            .playback_control(
                self.player.read(cx).playing(),
                cx.listener(|this, _, _, cx| {
                    this.player.update(cx, |player, cx| player.toggle(cx));
                }),
            )
            .hover_transition(
                self.hover.transition(index, cx.background_executor().now()),
                cx.listener(move |this, hovered: &bool, _, cx| {
                    this.hover
                        .set(index, *hovered, cx.background_executor().now());
                    cx.notify();
                }),
            )
            .menu(menu)
            .on_play(cx.listener(move |this, _, _, cx| this.play_from(index, cx)))
            .on_restart(cx.listener(|this, _, _, cx| {
                this.player.update(cx, |player, cx| player.restart(cx));
            }))
            .context_menu(
                self.menu_position,
                cx.listener(move |this, event: &gpui_kit::MouseDownEvent, _, cx| {
                    this.menu_generation = this.menu_generation.wrapping_add(1);
                    this.submenu_open = false;
                    this.menu_open = Some((menu_source_id.clone(), index));
                    this.menu_position = Some(event.position);
                    cx.notify();
                }),
            )
            .into_any_element()
    }

    /// Resolve references only on activation. Painting links captures small
    /// indices, rather than cloning artist/album metadata on every hover frame.
    fn navigate_row(
        &mut self,
        index: usize,
        provider: model::Provider,
        source_id: &str,
        target: track_row::TrackNavigation,
        cx: &mut Context<Self>,
    ) {
        let event_for = |track: &model::Track| {
            if track.provider != provider || track.source_id != source_id {
                return None;
            }
            match target {
                track_row::TrackNavigation::Artist(index) => track
                    .artists
                    .get(index)
                    .filter(|artist| artist.source_id.is_some())
                    .cloned()
                    .map(PageEvent::OpenArtist),
                track_row::TrackNavigation::Album => track
                    .album_ref
                    .as_ref()
                    .filter(|album| album.source_id.is_some())
                    .cloned()
                    .map(PageEvent::OpenAlbum),
            }
        };
        let event = if let Some(buffer) = &self.playlist_tracks {
            buffer.borrow().get(index).and_then(event_for)
        } else {
            self.tracks.get(index).and_then(event_for)
        };
        if let Some(event) = event {
            self.menu_open = None;
            cx.emit(event);
        }
    }

    pub(super) fn set_playlist_context(
        &mut self,
        playlist: model::Playlist,
        next_offset: Option<u32>,
        loading: bool,
    ) {
        self.playlist_context = Some((playlist, next_offset));
        let _ = loading;
    }

    /// Deletes a local song. One that is playing is skipped past first, so its
    /// file is not still being read when it goes.
    fn delete_local(&mut self, track: &model::Track, cx: &mut Context<Self>) {
        let playing_it = self.player.read(cx).is_current_track(track);
        if playing_it {
            self.player.update(cx, |player, cx| {
                if player.context().len() > 1 {
                    player.next(cx);
                } else if player.playing() {
                    player.toggle(cx);
                }
            });
        }
        self.library
            .update(cx, |library, cx| library.delete_local_track(track, cx));
    }

    fn play_from(&mut self, index: usize, cx: &mut Context<Self>) {
        if self.queue_mode {
            self.player
                .update(cx, |player, cx| player.play_queue_item(index, cx));
            return;
        }
        if let (Some(buffer), Some((playlist, _))) = (&self.playlist_tracks, &self.playlist_context)
        {
            if let Some((tracks, index, next)) = buffer.borrow().playback(index) {
                self.player.update(cx, |player, cx| {
                    player.play_playlist(playlist.clone(), tracks, index, next, cx)
                });
            }
        } else {
            let tracks = self.tracks.clone();
            self.player
                .update(cx, |player, cx| player.play_context(tracks, index, cx));
        }
    }

    /// "Add to playlist", with the listener's own playlists out to the side. It
    /// opens on hover or click, and turns away from a window edge that would
    /// cut it off.
    fn add_to_playlist_entry(
        &self,
        track: &model::Track,
        index: usize,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let palette = appearance::Appearance::palette(cx);
        let me = services::AppServices::session(cx)
            .read(cx)
            .profile()
            .map(|profile| profile.display_name.clone());
        // Spotify only lets people add to what they made.
        let targets = self
            .library
            .read(cx)
            .playlists()
            .iter()
            .filter(|playlist| {
                playlist.provider == model::Provider::Spotify
                    && me
                        .as_ref()
                        .is_none_or(|me| playlist.owner == *me || playlist.owner == "You")
            })
            .cloned()
            .collect::<Vec<_>>();
        let id = ("track-menu-playlist", index);
        if targets.is_empty() {
            return components::disabled_text_menu_item(palette, id, "Add to playlist")
                .test_support()
                .into_any_element();
        }
        let rem = window.rem_size();
        let viewport = window.viewport_size();
        let width = Rems(15.5).to_pixels(rem);
        let height = Rems(20.).to_pixels(rem);
        let (flip_left, flip_up) = self.menu_position.map_or((true, false), |position| {
            (
                position.x + width * 2. + Rems(1.).to_pixels(rem) > viewport.width,
                position.y + height + Rems(8.).to_pixels(rem) > viewport.height,
            )
        });
        let entry = components::text_menu_item(palette, id, "Add to playlist")
            .test_support()
            .child(div().flex_1())
            .child(components::icon(
                CadenceIcon::ChevronRight,
                tokens::MENU_ICON,
                palette.text_muted,
            ))
            .on_hover(cx.listener(|this, hovered: &bool, _, cx| {
                if *hovered && !this.submenu_open {
                    this.submenu_scroll
                        .set_offset(gpui_kit::point(px(0.), px(0.)));
                    this.submenu_open = true;
                    cx.notify();
                }
            }))
            .on_click(cx.listener(|this, _, _, cx| {
                if !this.submenu_open {
                    this.submenu_scroll
                        .set_offset(gpui_kit::point(px(0.), px(0.)));
                }
                this.submenu_open = true;
                cx.notify();
            }));
        let flyout = self.submenu_open.then(|| {
            components::solid_menu_surface(palette)
                .id(("track-menu-playlists", index))
                .test_support()
                .absolute()
                .when(flip_left, |flyout| flyout.right(relative(1.)).mr_1())
                .when(!flip_left, |flyout| flyout.left(relative(1.)).ml_1())
                .when(flip_up, |flyout| flyout.bottom(px(-6.)))
                .when(!flip_up, |flyout| flyout.top(px(-6.)))
                .child(
                    div()
                        .relative()
                        .w_full()
                        .child(
                            div()
                                .id(("track-menu-playlists-scroll", index))
                                .flex()
                                .flex_col()
                                .max_h(Rems(20.))
                                .overflow_y_scroll()
                                .track_scroll(&self.submenu_scroll)
                                .children(targets.into_iter().enumerate().map(
                                    |(position, playlist)| {
                                        let chosen = playlist.clone();
                                        let track = track.clone();
                                        components::button(
                                            palette,
                                            ("track-menu-playlist-item", position),
                                        )
                                        .test_support()
                                        .w_full()
                                        .h(Rems(2.75))
                                        .flex_none()
                                        .px_2()
                                        .justify_start()
                                        .gap_2p5()
                                        .rounded_lg()
                                        .hover(|style| style.bg(rgb(palette.control_hover)))
                                        .child(components::artwork(
                                            palette,
                                            &self.image_cache,
                                            playlist.artwork_url.as_deref(),
                                            tokens::ArtworkSize {
                                                size: Rems(1.75),
                                                radius: Rems(0.25),
                                            },
                                            CadenceIcon::Playlist,
                                        ))
                                        .child(
                                            div()
                                                .flex_1()
                                                .min_w_0()
                                                .truncate()
                                                .text_size(tokens::BODY_TEXT)
                                                .child(playlist.name.clone()),
                                        )
                                        .on_click(
                                            cx.listener(move |this, _, _, cx| {
                                                this.menu_open = None;
                                                this.submenu_open = false;
                                                cx.emit(PageEvent::AddToPlaylist {
                                                    playlist: chosen.clone(),
                                                    track: track.clone(),
                                                });
                                                cx.notify();
                                            }),
                                        )
                                    },
                                )),
                        )
                        .child(components::scrollbar(&self.submenu_scroll)),
                )
        });
        div()
            .relative()
            .w_full()
            .child(entry)
            .children(flyout)
            .into_any_element()
    }

    fn action_menu(
        &self,
        track: &model::Track,
        index: usize,
        is_current_track: bool,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let palette = appearance::Appearance::palette(cx);
        let has_playback_context = self.player.read(cx).now_playing().is_some();
        let next_track = track.clone();
        let queue_track = track.clone();
        let radio_track = track.clone();
        let credits_track = track.clone();
        let has_credits = track
            .isrc
            .as_deref()
            .is_some_and(|isrc| !isrc.trim().is_empty());
        let spotify_track = track.clone();
        let spotify_liked = self.library.read(cx).is_spotify_liked(track);
        let spotify_like_busy = self.library.read(cx).spotify_like_busy();
        let artist = track
            .artists
            .iter()
            .find(|artist| artist.source_id.is_some())
            .cloned();
        let album = track
            .album_ref
            .clone()
            .filter(|album| album.source_id.is_some())
            .filter(|album| album.source_id != self.current_album_id);
        let track_url = format!("https://open.spotify.com/track/{}", track.source_id);
        let local = track.is_local();
        let play_id = ("track-menu-play", index);
        let next_id = ("track-menu-next", index);
        let queue_id = ("track-menu-queue", index);
        let separator = || {
            div()
                .mx_1()
                .my_1()
                .border_t_1()
                .border_color(rgb(palette.border))
        };

        let add_to_playlist =
            (!local).then(|| self.add_to_playlist_entry(track, index, window, cx));

        let menu = components::solid_menu_surface(palette)
            .w(Rems(15.5))
            .shadow(vec![
                gpui_kit::BoxShadow::new(px(0.), px(12.), gpui_kit::rgba(0x00000044).into())
                    .blur_radius(px(28.)),
            ])
            .child(
                div()
                    .id(("track-menu-heading", index))
                    .test_support()
                    .px_2()
                    .pt_2()
                    .pb_3()
                    .flex()
                    .items_center()
                    .gap_2p5()
                    .child(components::artwork(
                        palette,
                        &self.image_cache,
                        track.artwork_url.as_deref(),
                        tokens::ArtworkSize {
                            size: Rems(2.25),
                            radius: Rems(0.375),
                        },
                        CadenceIcon::MusicNote,
                    ))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .child(
                                div()
                                    .truncate()
                                    .text_sm()
                                    .font_weight(gpui_kit::FontWeight::MEDIUM)
                                    .child(track.title.clone()),
                            )
                            .child(
                                div()
                                    .truncate()
                                    .text_xs()
                                    .text_color(rgb(palette.text_muted))
                                    .child(track.artist.clone()),
                            ),
                    ),
            )
            .child(separator())
            .on_mouse_up_out(
                gpui_kit::MouseButton::Left,
                cx.listener(|this, _, _, cx| this.close_menu(cx)),
            )
            .child(
                if is_current_track {
                    components::disabled_text_menu_item(palette, play_id, "Play now")
                        .closes_submenu(cx)
                } else {
                    components::text_menu_item(palette, play_id, "Play now")
                        .closes_submenu(cx)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.menu_open = None;
                            this.play_from(index, cx);
                        }))
                }
                .test_support(),
            )
            .child(
                if has_playback_context {
                    components::text_menu_item(palette, next_id, "Play next")
                        .closes_submenu(cx)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.menu_open = None;
                            this.player
                                .update(cx, |player, cx| player.play_next(next_track.clone(), cx));
                            cx.notify();
                        }))
                } else {
                    components::disabled_text_menu_item(palette, next_id, "Play next")
                        .closes_submenu(cx)
                }
                .test_support(),
            )
            .child(if has_playback_context {
                components::text_menu_item(palette, queue_id, "Add to queue")
                    .closes_submenu(cx)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.menu_open = None;
                        this.player.update(cx, |player, cx| {
                            player.append_to_queue(queue_track.clone(), cx)
                        });
                        cx.notify();
                    }))
            } else {
                components::disabled_text_menu_item(palette, queue_id, "Add to queue")
                    .closes_submenu(cx)
            })
            .children(add_to_playlist)
            .when(!local, |menu| {
                menu.child(
                    components::text_menu_item(
                        palette,
                        ("track-menu-radio", index),
                        "Start track radio",
                    )
                    .closes_submenu(cx)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.menu_open = None;
                        cx.emit(PageEvent::StartRadio(radio_track.clone()));
                        cx.notify();
                    })),
                )
            })
            .when(has_credits, |menu| {
                menu.child(
                    components::text_menu_item(palette, ("track-menu-credits", index), "Credits")
                        .closes_submenu(cx)
                        .test_support()
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.menu_open = None;
                            cx.emit(PageEvent::ShowCredits(credits_track.clone()));
                            cx.notify();
                        })),
                )
            })
            .child(separator())
            .when(local, |menu| {
                let path = std::path::PathBuf::from(&track.source_id);
                let doomed = track.clone();
                menu.child(
                    components::text_menu_item(
                        palette,
                        ("track-menu-reveal", index),
                        SHOW_IN_FOLDER,
                    )
                    .closes_submenu(cx)
                    .test_support()
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.menu_open = None;
                        cx.reveal_path(&path);
                        cx.notify();
                    })),
                )
                .child(
                    components::text_menu_item(palette, ("track-menu-delete", index), MOVE_TO_BIN)
                        .closes_submenu(cx)
                        .test_support()
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.menu_open = None;
                            this.delete_local(&doomed, cx);
                        })),
                )
            })
            .when(track.provider == model::Provider::Spotify, |menu| {
                let label = if spotify_like_busy {
                    "Updating Spotify library…"
                } else if spotify_liked {
                    "Remove from Liked Songs"
                } else {
                    "Add to Liked Songs"
                };
                if spotify_like_busy {
                    menu.child(
                        components::disabled_text_menu_item(
                            palette,
                            ("track-menu-spotify-like", index),
                            label,
                        )
                        .closes_submenu(cx),
                    )
                } else {
                    menu.child(
                        components::text_menu_item(
                            palette,
                            ("track-menu-spotify-like", index),
                            label,
                        )
                        .closes_submenu(cx)
                        .test_support()
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.menu_open = None;
                            this.library.update(cx, |library, cx| {
                                library.set_spotify_liked(spotify_track.clone(), !spotify_liked, cx)
                            });
                            cx.notify();
                        })),
                    )
                }
            })
            .when(!local, |menu| menu.child(separator()))
            .when_some(artist, |menu, artist| {
                menu.child(
                    components::text_menu_item(
                        palette,
                        ("track-menu-artist", index),
                        "Go to artist",
                    )
                    .closes_submenu(cx)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.menu_open = None;
                        cx.emit(PageEvent::OpenArtist(artist.clone()));
                    })),
                )
            })
            .when_some(album, |menu, album| {
                menu.child(
                    components::text_menu_item(palette, ("track-menu-album", index), "Go to album")
                        .closes_submenu(cx)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.menu_open = None;
                            cx.emit(PageEvent::OpenAlbum(album.clone()));
                        })),
                )
            })
            .when(!local, |menu| {
                menu.child(
                    components::text_menu_item(
                        palette,
                        ("track-menu-copy-link", index),
                        "Copy Spotify link",
                    )
                    .closes_submenu(cx)
                    .test_support()
                    .on_click(cx.listener({
                        let url = track_url.clone();
                        move |this, _, _, cx| {
                            this.menu_open = None;
                            cx.write_to_clipboard(super::ClipboardItem::new_string(url.clone()));
                            cx.notify();
                        }
                    })),
                )
                .child(
                    components::text_menu_item(
                        palette,
                        ("track-menu-spotify", index),
                        "Open track in Spotify",
                    )
                    .closes_submenu(cx)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.menu_open = None;
                        cx.open_url(&track_url);
                        cx.notify();
                    })),
                )
            });
        if cx.reduce_motion() {
            menu.into_any_element()
        } else {
            menu.with_animation(
                ("track-menu-entry", self.menu_generation as usize),
                Animation::new(Duration::from_millis(150))
                    .with_easing(ease_out_quint())
                    .with_max_fps(60.),
                |menu, progress| menu.opacity(progress),
            )
            .into_any_element()
        }
    }
}

/// Pulls the "Add to playlist" list back in when the pointer moves on to any
/// other entry of the menu.
trait ClosesSubmenu {
    fn closes_submenu(self, cx: &mut Context<TrackList>) -> Self;
}

impl ClosesSubmenu for Stateful<Div> {
    fn closes_submenu(self, cx: &mut Context<TrackList>) -> Self {
        self.on_hover(cx.listener(|this, hovered: &bool, _, cx| {
            if *hovered && this.submenu_open {
                this.submenu_open = false;
                cx.notify();
            }
        }))
    }
}

/// Moves a local track's file to the system's bin.
#[cfg(target_os = "macos")]
const MOVE_TO_BIN: &str = "Move to Trash";
#[cfg(not(target_os = "macos"))]
const MOVE_TO_BIN: &str = "Move to Recycle Bin";

/// Opens the system file browser at a local track's file.
#[cfg(target_os = "macos")]
const SHOW_IN_FOLDER: &str = "Show in Finder";
#[cfg(not(target_os = "macos"))]
const SHOW_IN_FOLDER: &str = "Show in folder";

impl Render for TrackList {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let palette = appearance::Appearance::palette(cx);
        let compact = self.is_compact(window, cx);
        if self.inline_rows {
            let rows = (0..self.track_count())
                .map(|index| self.row(index, compact, window, cx))
                .collect::<Vec<_>>();
            return div()
                .id("track-list")
                .w_full()
                .flex_none()
                .flex()
                .flex_col()
                .children(rows);
        }
        div()
            .id("track-list")
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .overflow_hidden()
            .relative()
            .child(
                div()
                    .id("track-scroll-viewport")
                    .test_support()
                    .relative()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_h_0()
                    .child(
                        uniform_list(
                            self.id
                                .clone()
                                .expect("show sets the id before first paint"),
                            self.track_count(),
                            cx.processor(move |this, range: Range<usize>, window, cx| {
                                range
                                    .map(|index| {
                                        if index < this.track_count() {
                                            this.row(index, compact, window, cx)
                                        } else {
                                            div()
                                                .h_16()
                                                .w_full()
                                                .child(components::list_skeleton_rows(palette, 1))
                                                .into_any_element()
                                        }
                                    })
                                    .collect()
                            }),
                        )
                        .track_scroll(&self.scroll)
                        .flex_1()
                        .min_h_0()
                        .mr(px(16.)),
                    )
                    .child(components::scrollbar(&self.scroll)),
            )
    }
}

/// The scroll state of a page whose song list scrolls with the page, not in a
/// box of its own. The page is one virtualized list: its header, the column
/// titles, one item per song, then a footer.
pub(super) struct PageRows {
    pub(super) state: gpui_kit::ListState,
    /// What the items stand for. A new key starts the page back at the top.
    key: Option<String>,
    /// Where to start when the key next changes, for a page coming back.
    restore: Option<gpui_kit::ListOffset>,
    /// How tall a song row is, for working out how many the page shows.
    row_height: Pixels,
    /// The list width the unmeasured items were given a height guess for. The
    /// list forgets its guesses when its width changes, so this lets them be
    /// made again.
    guessed_at: Pixels,
}

/// Items before the first song: the header and the column titles.
pub(super) const ROWS_BEFORE: usize = 2;
/// Items after the last song: the footer.
pub(super) const ROWS_AFTER: usize = 1;

impl PageRows {
    pub(super) fn new<P: 'static>(
        cx: &mut Context<P>,
        on_scroll: impl Fn(&mut P, &mut Context<P>) + 'static,
    ) -> Self {
        let state = gpui_kit::ListState::new(0, gpui_kit::ListAlignment::Top, px(256.));
        let on_scroll = Rc::new(on_scroll);
        state.set_scroll_handler({
            let page = cx.weak_entity();
            move |_, _, cx| {
                let page = page.clone();
                let on_scroll = on_scroll.clone();
                // Wait for the list to let go of its own borrow. The range the
                // event carries is from before the scroll, so it is not used.
                cx.defer(move |cx| {
                    let _ = page.update(cx, |page, cx| {
                        on_scroll(page, cx);
                        cx.notify();
                    });
                });
            }
        });
        Self {
            state,
            key: None,
            restore: None,
            row_height: px(64.),
            guessed_at: px(0.),
        }
    }

    /// Makes the list `count` items long for `key`, keeping the scroll
    /// position while the same thing is shown and starting at the top for
    /// something new.
    pub(super) fn sync(
        &mut self,
        key: &str,
        count: usize,
        row_height: Pixels,
        window: &mut Window,
    ) {
        self.row_height = row_height;
        if self.key.as_deref() != Some(key) {
            self.key = Some(key.to_owned());
            self.state.reset(count);
            self.guessed_at = px(0.);
            if let Some(offset) = self.restore.take() {
                self.state.scroll_to(offset);
            }
        } else {
            let have = self.state.item_count();
            if count > have {
                self.state.splice(have..have, count - have);
                self.guessed_at = px(0.);
            } else if count < have {
                self.state.splice(count..have, 0);
            }
        }
        // Until songs are measured, the list needs a guess at how tall they
        // are, or a long playlist would claim to be short and could not be
        // scrolled to its end. The width is only known after the first paint.
        let width = self.state.viewport_bounds().size.width;
        if width > px(0.) {
            if width != self.guessed_at {
                let _ = self.state.clone().with_uniform_item_height(row_height);
                self.guessed_at = width;
            }
        } else {
            let view = window.current_view();
            window.on_next_frame(move |_, cx| cx.notify(view));
        }
    }

    /// Where the page is scrolled to, to come back to later.
    pub(super) fn offset(&self) -> gpui_kit::ListOffset {
        self.state.logical_scroll_top()
    }

    /// Comes back to `offset` the next time the page is shown.
    pub(super) fn restore(&mut self, offset: gpui_kit::ListOffset) {
        self.key = None;
        self.restore = Some(offset);
    }

    /// How far the page has scrolled, for things that appear once it has.
    pub(super) fn scrolled(&self) -> Pixels {
        let top = self.state.logical_scroll_top();
        if top.item_ix > 0 {
            px(10_000.)
        } else {
            top.offset_in_item
        }
    }

    /// The songs the page shows, a few more than fit when the header is still
    /// in view. Read from the scroll position, which is where the page is now.
    pub(super) fn songs_shown(&self) -> Range<usize> {
        let top = self.state.logical_scroll_top();
        let height = self.state.viewport_bounds().size.height;
        let rows = ((height + top.offset_in_item) / self.row_height).ceil() as usize + 1;
        top.item_ix.saturating_sub(ROWS_BEFORE)..(top.item_ix + rows).saturating_sub(ROWS_BEFORE)
    }

    /// The scrolling list without its scrollbar, for pages that layer a top
    /// scrim between the rows and the scrollbar.
    pub(super) fn list<P: 'static>(
        &self,
        cx: &mut Context<P>,
        item: impl Fn(&mut P, usize, &mut Window, &mut Context<P>) -> AnyElement + 'static,
    ) -> impl IntoElement + gpui_kit::ParentElement {
        div()
            .id("track-scroll-viewport")
            .test_support()
            .relative()
            .size_full()
            .min_h_0()
            .child(
                gpui_kit::list(
                    self.state.clone(),
                    cx.processor(move |page, index, window, cx| item(page, index, window, cx)),
                )
                .size_full(),
            )
    }

    /// The scrollbar overlay for [`Self::list`].
    pub(super) fn scrollbar(&self) -> Div {
        components::scrollbar(&self.state)
    }

    /// The scrolling list, with its scrollbar in the column on the right.
    pub(super) fn view<P: 'static>(
        &self,
        cx: &mut Context<P>,
        item: impl Fn(&mut P, usize, &mut Window, &mut Context<P>) -> AnyElement + 'static,
    ) -> impl IntoElement {
        self.list(cx, item).child(self.scrollbar())
    }
}

/// A virtualized table of playlists.
pub(super) struct PlaylistList {
    /// Set by `show`, which always runs before the list is first painted.
    id: Option<ElementId>,
    playlists: Arc<[model::Playlist]>,
    scroll: gpui_kit::UniformListScrollHandle,
    image_cache: Entity<image_cache::BoundedImageCache>,
}

impl EventEmitter<PageEvent> for PlaylistList {}

impl PlaylistList {
    pub(super) fn new(cx: &mut App) -> Self {
        Self {
            id: None,
            playlists: Arc::default(),
            scroll: gpui_kit::UniformListScrollHandle::new(),
            image_cache: services::AppServices::image_cache(cx),
        }
    }

    /// Shows `playlists` under `id`, which pages vary per content so that a
    /// new set starts back at the top. Same render-time contract as
    /// [`TrackList::show`]: pass a stored `Arc` clone, not a fresh slice.
    pub(super) fn show(
        &mut self,
        id: impl Into<ElementId>,
        playlists: Arc<[model::Playlist]>,
        cx: &mut Context<Self>,
    ) {
        let id = Some(id.into());
        if self.id == id && Arc::ptr_eq(&self.playlists, &playlists) {
            return;
        }
        if self.id != id {
            self.scroll = gpui_kit::UniformListScrollHandle::new();
        }
        self.id = id;
        self.playlists = playlists;
        cx.notify();
    }
}

impl Render for PlaylistList {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let palette = appearance::Appearance::palette(cx);
        div()
            .id("playlist-scroll-viewport")
            .test_support()
            .relative()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .overflow_hidden()
            .child(
                uniform_list(
                    self.id
                        .clone()
                        .expect("show sets the id before first paint"),
                    self.playlists.len(),
                    cx.processor(move |this, range: Range<usize>, _, cx| {
                        let playlists = this.playlists.clone();
                        range
                            .filter_map(|index| {
                                playlists.get(index).cloned().map(|playlist| {
                                    let selected = playlist.clone();
                                    track_row::PlaylistRow::new(
                                        index,
                                        playlist,
                                        palette,
                                        this.image_cache.clone(),
                                    )
                                    .on_open(cx.listener(move |_, _, _, cx| {
                                        cx.emit(PageEvent::OpenPlaylist(selected.clone()));
                                    }))
                                    .into_any_element()
                                })
                            })
                            .collect()
                    }),
                )
                .track_scroll(&self.scroll)
                .flex_1()
                .min_h_0()
                .mr(px(16.)),
            )
            .child(components::scrollbar(&self.scroll))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{app::appearance::palette_for, storage::ThemeStyle};

    #[test]
    fn new_never_stripes_rows() {
        let new = palette_for(ThemeStyle::New, true);
        let classic = palette_for(ThemeStyle::Classic, true);
        assert!(stripes_allowed(classic, true, true, true));
        assert!(!stripes_allowed(new, true, true, true));
        assert!(!stripes_allowed(new, true, false, false));
    }
}
