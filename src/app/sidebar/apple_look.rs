//! Apple's sidebar: the mark, Home and Search, then the whole library as a
//! grid or a list, narrowed by chip, order, owner and name. Shrunk, it is a
//! rail of icons and covers.
//!
//! Both layouts are uniform lists, so only the covers near the screen are
//! ever asked for.

use super::*;
use crate::app::apple::library_model::{Chip, Choices, Entry, Item, Sources, Tile, arrange};
use crate::app::library::Collection;
use gpui_kit::component::input::{Input, InputEvent, InputState};

/// The least a sidebar list keeps to ask for its next page, in rows.
const NEAR_END: usize = 4;

/// What was playing when it was started from a page, to mark it in the list.
#[derive(Clone, Debug, PartialEq)]
pub(in crate::app) enum PlayingFrom {
    Playlist(String),
    Tile(Tile),
}

/// What the arranged list was made from, to rebuild it only on a change.
#[derive(Clone)]
struct Inputs {
    playlists: Arc<[model::Playlist]>,
    pinned_playlists: Arc<[model::Playlist]>,
    saved_albums: Arc<[model::Album]>,
    pinned_albums: Arc<[model::Album]>,
    artists: Arc<[model::Artist]>,
    me: Option<SharedString>,
    local_files: bool,
    choices: Choices,
    query: String,
}

impl Inputs {
    fn same(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.playlists, &other.playlists)
            && Arc::ptr_eq(&self.pinned_playlists, &other.pinned_playlists)
            && Arc::ptr_eq(&self.saved_albums, &other.saved_albums)
            && Arc::ptr_eq(&self.pinned_albums, &other.pinned_albums)
            && Arc::ptr_eq(&self.artists, &other.artists)
            && self.me == other.me
            && self.local_files == other.local_files
            && self.choices == other.choices
            && self.query == other.query
    }

    fn arrange(&self) -> Arc<[Entry]> {
        arrange(
            &Sources {
                playlists: &self.playlists,
                pinned_playlists: &self.pinned_playlists,
                saved_albums: &self.saved_albums,
                pinned_albums: &self.pinned_albums,
                artists: &self.artists,
                me: self.me.as_deref(),
                local_files: self.local_files,
            },
            self.choices,
            &self.query,
        )
        .into()
    }
}

/// The sidebar's own state in Apple.
#[derive(Default)]
pub(super) struct State {
    pub(super) choices: Choices,
    /// The library's search field, while it is open.
    find: Option<(Entity<InputState>, Subscription)>,
    arranged: Option<(Inputs, Arc<[Entry]>)>,
    scroll: gpui_kit::UniformListScrollHandle,
    /// The chip whose list has been asked for since it was last chosen.
    asked: Option<Chip>,
}

impl State {
    pub(super) fn new(saved: &str) -> Self {
        Self {
            choices: Choices::read(saved),
            ..Self::default()
        }
    }
}

/// The line under an entry's name.
fn detail(item: &Item, liked: usize) -> SharedString {
    match item {
        Item::Tile(Tile::Liked) => format!("{liked} songs").into(),
        Item::Tile(Tile::Recent) => "What you played lately".into(),
        Item::Tile(Tile::LocalFiles) => "Songs on this PC".into(),
        Item::Playlist(playlist) => playlist.owner.clone(),
        Item::Album(album) => album
            .artists
            .first()
            .map(|artist| artist.name.clone())
            .unwrap_or_else(|| "Album".into()),
        Item::Artist(_) => "Artist".into(),
    }
}

/// A tile's cover: its two colours and white glyph.
pub(in crate::app) fn tile_cover(tile: Tile, side: Rems, radius: Rems) -> Div {
    let (from, to, glyph) = match tile {
        Tile::Liked => (0x4B2BF0, 0xBFE3DF, CadenceIcon::HeartFilled),
        Tile::Recent => (0xFF9A3D, 0xFF3D5A, CadenceIcon::ClockFilled),
        Tile::LocalFiles => (0x54606B, 0x20262C, CadenceIcon::FolderFilled),
    };
    div()
        .flex_none()
        .size(side)
        .rounded(radius)
        .flex()
        .items_center()
        .justify_center()
        .bg(gpui_kit::linear_gradient(
            160.,
            gpui_kit::linear_color_stop(rgb(from), 0.),
            gpui_kit::linear_color_stop(rgb(to), 1.),
        ))
        .child(components::icon(glyph, side * 0.36, 0xFFFFFF))
}

impl Sidebar {
    /// Takes down the library's search: the words first, then the field.
    /// Reports whether there was anything to take down.
    pub(in crate::app) fn escape_library_search(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some((input, _)) = &self.apple.find else {
            return false;
        };
        if input.read(cx).value().is_empty() {
            self.apple.find = None;
        } else {
            input.update(cx, |input, cx| input.set_value("", window, cx));
        }
        cx.notify();
        true
    }

    pub(in crate::app) fn set_playing_from(
        &mut self,
        from: Option<PlayingFrom>,
        cx: &mut Context<Self>,
    ) {
        if self.playing_from != from {
            self.playing_from = from;
            cx.notify();
        }
    }

    fn set_choices(&mut self, choices: Choices, cx: &mut Context<Self>) {
        if self.apple.choices == choices {
            return;
        }
        self.apple.choices = choices;
        self.apple.scroll = gpui_kit::UniformListScrollHandle::new();
        if let Some(result) = services::AppServices::set_apple_library(&choices.saved(), cx)
            && let Some(error) = services::preference_save_error("library view", result)
        {
            cx.emit(SidebarEvent::Failed(error));
        }
        cx.notify();
    }

    /// A view of the library, set without clicking through to it.
    #[cfg(test)]
    pub(in crate::app) fn fixture_view(
        &mut self,
        choices: Choices,
        find: Option<&str>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.apple.choices = choices;
        if let Some(words) = find {
            self.toggle_library_search(window, cx);
            if let Some((input, _)) = &self.apple.find {
                input.update(cx, |input, cx| input.set_value(words, window, cx));
            }
        }
        cx.notify();
    }

    fn toggle_library_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.apple.find.take().is_none() {
            let input = cx.new(|cx| InputState::new(window, cx).placeholder("Search your library"));
            let changes = cx.subscribe(&input, |_, _, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    cx.notify();
                }
            });
            window.focus(&input.read(cx).focus_handle(cx), cx);
            self.apple.find = Some((input, changes));
        }
        cx.notify();
    }

    /// Asks for the open chip's list the first time it is shown.
    fn ask_for_chip(&mut self, cx: &mut Context<Self>) {
        if !self.library.read(cx).loaded() {
            self.apple.asked = None;
            return;
        }
        let chip = self.apple.choices.chip;
        if self.apple.asked == Some(chip) {
            return;
        }
        self.apple.asked = Some(chip);
        let library = self.library.clone();
        cx.defer(move |cx| {
            library.update(cx, |library, cx| match chip {
                Chip::Albums => library.open_saved_albums(cx),
                Chip::Artists => library.open_followed_artists(cx),
                Chip::Playlists => {}
            })
        });
    }

    /// What the chosen chip lists, rebuilt only when something in it changed.
    fn entries(&mut self, cx: &mut Context<Self>) -> Arc<[Entry]> {
        let query = self
            .apple
            .find
            .as_ref()
            .map_or_else(String::new, |(input, _)| input.read(cx).value().to_string());
        let me = services::AppServices::session(cx)
            .read(cx)
            .profile()
            .map(|profile| profile.display_name.clone());
        let library = self.library.read(cx);
        let inputs = Inputs {
            playlists: library.playlists().clone(),
            pinned_playlists: library.pinned_playlists().clone(),
            saved_albums: library.saved_albums().items().clone(),
            pinned_albums: library.pinned_albums().clone(),
            artists: library.followed_artists().items().clone(),
            me,
            local_files: library.has_local_files(),
            choices: self.apple.choices,
            query,
        };
        if let Some((from, entries)) = &self.apple.arranged
            && from.same(&inputs)
        {
            return entries.clone();
        }
        let entries = inputs.arrange();
        self.apple.arranged = Some((inputs, entries.clone()));
        entries
    }

    fn is_open(&self, item: &Item) -> bool {
        match item {
            Item::Tile(tile) => self.route == tile.route(),
            Item::Playlist(playlist) => {
                self.route == Route::Playlist
                    && self.active_playlist.as_deref() == Some(playlist.source_id.as_str())
            }
            Item::Album(album) => {
                self.route == Route::Album
                    && self.active_album.as_deref() == Some(album.source_id.as_str())
            }
            Item::Artist(artist) => {
                self.route == Route::Artist
                    && self.active_artist.as_deref() == Some(artist.source_id.as_str())
            }
        }
    }

    /// Whether the playing song came from this entry.
    fn is_playing(&self, item: &Item, cx: &App) -> bool {
        let player = self.player.read(cx);
        let Some(track) = player.now_playing().filter(|_| player.playing()) else {
            return false;
        };
        match item {
            Item::Tile(tile) => self.playing_from == Some(PlayingFrom::Tile(*tile)),
            Item::Playlist(playlist) => {
                matches!(&self.playing_from, Some(PlayingFrom::Playlist(id)) if *id == playlist.source_id)
            }
            Item::Album(album) => {
                track
                    .album_ref
                    .as_ref()
                    .and_then(|album| album.source_id.as_deref())
                    == Some(album.source_id.as_str())
            }
            Item::Artist(artist) => track
                .artists
                .first()
                .is_some_and(|by| by.source_id.as_deref() == Some(artist.source_id.as_str())),
        }
    }

    fn cover(&self, palette: CadencePalette, item: &Item, side: Rems) -> AnyElement {
        let radius = apple::rems(5.);
        let (url, icon, radius) = match item {
            Item::Tile(tile) => return tile_cover(*tile, side, radius).into_any_element(),
            Item::Playlist(playlist) => (
                playlist.artwork_url.as_deref(),
                CadenceIcon::Playlist,
                radius,
            ),
            Item::Album(album) => (album.artwork_url.as_deref(), CadenceIcon::MusicNote, radius),
            Item::Artist(artist) => (
                artist.artwork_url.as_deref(),
                CadenceIcon::Person,
                side * 0.5,
            ),
        };
        components::artwork(
            palette,
            &self.image_cache,
            url,
            tokens::ArtworkSize { size: side, radius },
            icon,
        )
    }

    /// A button for one entry, with its click and its right-click menu.
    fn entry_button(
        &self,
        palette: CadencePalette,
        index: usize,
        entry: &Entry,
        cx: &mut Context<Self>,
    ) -> gpui_kit::Stateful<Div> {
        let item = entry.item.clone();
        let origin = self.pinned_origin;
        let menu = match &entry.item {
            Item::Playlist(playlist) if playlist.provider == model::Provider::Spotify => {
                Some(playlist.clone())
            }
            _ => None,
        };
        let name = item.name();
        components::row_button(palette, ("apple-library-entry", index))
            .aria_label(name)
            .aria_selected(self.is_open(&entry.item))
            .when_some(menu, |button, playlist| {
                button.on_mouse_down(
                    gpui_kit::MouseButton::Right,
                    cx.listener(move |this, event: &gpui_kit::MouseDownEvent, _, cx| {
                        cx.stop_propagation();
                        this.playlist_menu = Some((playlist.clone(), event.position));
                        cx.notify();
                    }),
                )
            })
            .on_click(cx.listener(move |_, _, _, cx| {
                cx.emit(match &item {
                    Item::Tile(tile) => SidebarEvent::Navigate(tile.route()),
                    Item::Playlist(playlist) => SidebarEvent::OpenPlaylist {
                        playlist: playlist.clone(),
                        origin,
                    },
                    Item::Album(album) => SidebarEvent::OpenAlbum {
                        album: model::AlbumRef {
                            name: album.name.clone(),
                            source_id: Some(album.source_id.clone()),
                            spotify_uri: album.spotify_uri.clone(),
                            artwork_url: album.artwork_url.clone(),
                        },
                        origin,
                    },
                    Item::Artist(artist) => SidebarEvent::OpenArtist {
                        artist: model::ArtistRef {
                            name: artist.name.clone(),
                            source_id: Some(artist.source_id.clone()),
                            spotify_uri: artist.spotify_uri.clone(),
                        },
                        origin,
                    },
                })
            }))
    }

    fn name_line(&self, palette: CadencePalette, item: &Item, cx: &App) -> Div {
        div()
            .flex()
            .items_center()
            .gap(apple::rems(4.))
            .min_w_0()
            .text_size(apple::rems(12.5))
            .line_height(apple::rems(17.))
            .font_weight(gpui_kit::FontWeight::MEDIUM)
            .text_color(rgb(if self.is_open(item) {
                palette.accent_text
            } else {
                palette.text_primary
            }))
            .child(div().min_w_0().truncate().child(item.name()))
            .when(self.is_playing(item, cx), |line| {
                line.child(components::icon(
                    CadenceIcon::Waveform,
                    apple::rems(12.),
                    palette.accent_text,
                ))
            })
    }

    fn detail_line(palette: CadencePalette, text: SharedString) -> Div {
        div()
            .truncate()
            .text_size(apple::rems(11.5))
            .line_height(apple::rems(15.))
            .text_color(rgb(palette.text_muted))
            .child(text)
    }

    /// One cell of the grid.
    fn grid_cell(
        &self,
        palette: CadencePalette,
        index: usize,
        entry: &Entry,
        width: Rems,
        liked: usize,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let cover = width - apple::rems(10.);
        let hover = apple::veil(palette);
        self.entry_button(palette, index, entry, cx)
            .flex_col()
            .items_start()
            .justify_start()
            .flex_none()
            .w(width)
            .h(cover + apple::rems(47.))
            .p(apple::rems(5.))
            .rounded(apple::rems(9.))
            .hover(move |style| style.bg(hover))
            .child(
                div()
                    .relative()
                    .flex_none()
                    .mb(apple::rems(5.))
                    .child(self.cover(palette, &entry.item, cover))
                    .when(entry.pinned, |frame| {
                        frame.child(
                            div()
                                .absolute()
                                .top(apple::rems(3.))
                                .left(apple::rems(3.))
                                .size(apple::rems(18.))
                                .rounded_full()
                                .flex()
                                .items_center()
                                .justify_center()
                                .bg(gpui_kit::rgba(0x2B2E33B8))
                                .child(components::icon(
                                    CadenceIcon::PinFilled,
                                    apple::rems(11.),
                                    0xFFFFFF,
                                )),
                        )
                    }),
            )
            .child(self.name_line(palette, &entry.item, cx).w_full())
            .child(Self::detail_line(palette, detail(&entry.item, liked)).w_full())
            .test_support()
            .into_any_element()
    }

    /// One row of the list.
    fn list_row(
        &self,
        palette: CadencePalette,
        index: usize,
        entry: &Entry,
        liked: usize,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let hover = apple::veil(palette);
        self.entry_button(palette, index, entry, cx)
            .w_full()
            .h(apple::rems(50.))
            .justify_start()
            .items_center()
            .gap(apple::rems(11.))
            .px(apple::rems(6.))
            .rounded(apple::rems(8.))
            .hover(move |style| style.bg(hover))
            .child(self.cover(palette, &entry.item, apple::rems(40.)))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(self.name_line(palette, &entry.item, cx))
                    .child(Self::detail_line(palette, detail(&entry.item, liked))),
            )
            .when(entry.pinned, |row| {
                row.child(components::icon(
                    CadenceIcon::PinFilled,
                    apple::rems(11.),
                    palette.text_muted,
                ))
            })
            .test_support()
            .into_any_element()
    }

    /// A cover in the rail.
    fn rail_cell(
        &self,
        palette: CadencePalette,
        index: usize,
        entry: &Entry,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let hover = apple::veil(palette);
        let button = self
            .entry_button(palette, index, entry, cx)
            .w_full()
            .h(apple::rems(48.))
            .justify_center()
            .items_center()
            .hover(move |style| style.bg(hover))
            .child(self.cover(palette, &entry.item, apple::rems(40.)));
        rail_tooltip(button, entry.item.name(), self.tooltip_anchor.clone()).into_any_element()
    }

    /// The grid, list or rail itself.
    fn library_list(
        &mut self,
        palette: CadencePalette,
        entries: Arc<[Entry]>,
        rail: bool,
        width: Rems,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let grid = !rail && !self.apple.choices.list;
        let per_row = if grid { 2 } else { 1 };
        let rows = entries.len().div_ceil(per_row);
        let cell = (width - apple::rems(26.)) * 0.5;
        let liked = self.library.read(cx).liked_tracks().len();
        let chip = self.apple.choices.chip;
        gpui_kit::uniform_list(
            if rail {
                "apple-rail"
            } else if grid {
                "apple-grid"
            } else {
                "apple-list"
            },
            rows,
            cx.processor(move |this, range: Range<usize>, _, cx| {
                if range.end + NEAR_END >= rows {
                    let library = this.library.clone();
                    cx.defer(move |cx| {
                        library.update(cx, |library, cx| match chip {
                            Chip::Albums => library.more_saved_albums(cx),
                            Chip::Artists => library.more_followed_artists(cx),
                            Chip::Playlists => {}
                        })
                    });
                }
                range
                    .map(|row| {
                        if rail {
                            return this.rail_cell(palette, row, &entries[row], cx);
                        }
                        if !grid {
                            return this.list_row(palette, row, &entries[row], liked, cx);
                        }
                        let first = row * 2;
                        let cells = entries
                            .iter()
                            .enumerate()
                            .skip(first)
                            .take(2)
                            .map(|(index, entry)| {
                                this.grid_cell(palette, index, entry, cell, liked, cx)
                            })
                            .collect::<Vec<_>>();
                        div()
                            .flex()
                            .gap(apple::rems(4.))
                            .pb(apple::rems(4.))
                            .children(cells)
                            .into_any_element()
                    })
                    .collect()
            }),
        )
        .track_scroll(&self.apple.scroll)
        .size_full()
        .into_any_element()
    }

    /// What stands in for, or under, a list: loading, a failure, a missing
    /// permission or nothing to show.
    fn library_note(
        &self,
        palette: CadencePalette,
        empty: bool,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        fn state<T: Clone, C: Clone>(list: &Collection<T, C>) -> (bool, bool, bool, bool) {
            (
                list.loading() && !list.loaded(),
                list.error().is_some(),
                list.permission_missing(),
                list.loaded(),
            )
        }
        let library = self.library.read(cx);
        let chip = self.apple.choices.chip;
        let searching = self
            .apple
            .find
            .as_ref()
            .is_some_and(|(input, _)| !input.read(cx).value().trim().is_empty());
        let (waiting, failed, denied, loaded) = match chip {
            Chip::Playlists => (!library.loaded(), false, false, library.loaded()),
            Chip::Albums => state(library.saved_albums()),
            Chip::Artists => state(library.followed_artists()),
        };
        let none_of_its_own = match chip {
            Chip::Playlists => {
                library.playlists().is_empty() && library.pinned_playlists().is_empty()
            }
            _ => empty,
        };
        let note = |text: &'static str| {
            div()
                .flex_none()
                .px(apple::rems(14.))
                .py(apple::rems(8.))
                .text_size(apple::rems(12.))
                .text_color(rgb(palette.text_muted))
                .child(text)
        };
        let action = |id: &'static str, label: &'static str| {
            components::pill(palette, id, label, false)
                .test_support()
                .mx(apple::rems(14.))
        };
        if failed {
            return Some(
                div()
                    .flex_none()
                    .child(note("Couldn’t load from Spotify."))
                    .child(
                        action("apple-library-retry", "Try again").on_click(cx.listener(
                            move |this, _, _, cx| {
                                this.library.update(cx, |library, cx| match chip {
                                    Chip::Albums => library.retry_saved_albums(cx),
                                    Chip::Artists => library.retry_followed_artists(cx),
                                    Chip::Playlists => {}
                                })
                            },
                        )),
                    )
                    .into_any_element(),
            );
        }
        if denied {
            return Some(
                div()
                    .flex_none()
                    .child(note(
                        "Sonder needs one more permission for this list. Sign in again to allow it.",
                    ))
                    .child(action("apple-library-sign-in", "Sign in again").on_click(
                        cx.listener(|_, _, _, cx| {
                            services::AppServices::session(cx)
                                .update(cx, |session, cx| session.logout(cx));
                        }),
                    ))
                    .into_any_element(),
            );
        }
        if waiting {
            return Some(
                div()
                    .id("apple-library-loading")
                    .test_support()
                    .flex_none()
                    .px(apple::rems(12.))
                    .flex()
                    .flex_col()
                    .gap(apple::rems(10.))
                    .children((0..4).map(|_| {
                        div()
                            .flex()
                            .items_center()
                            .gap(apple::rems(11.))
                            .child(
                                div()
                                    .size(apple::rems(40.))
                                    .rounded(apple::rems(5.))
                                    .bg(rgb(palette.control)),
                            )
                            .child(
                                div()
                                    .w(apple::rems(110.))
                                    .h(apple::rems(9.))
                                    .rounded_full()
                                    .bg(rgb(palette.control)),
                            )
                    }))
                    .into_any_element(),
            );
        }
        let text = if searching && empty {
            "Nothing found"
        } else if !searching && loaded && none_of_its_own {
            match chip {
                Chip::Playlists => "No playlists yet. Press + to make one.",
                Chip::Albums => "No saved albums yet.",
                Chip::Artists => "You don’t follow any artists yet.",
            }
        } else {
            return None;
        };
        Some(note(text).into_any_element())
    }

    /// A Home or Search row.
    fn apple_nav(
        &self,
        palette: CadencePalette,
        id: &'static str,
        label: &'static str,
        glyph: CadenceIcon,
        current: bool,
        labels: f32,
    ) -> gpui_kit::Stateful<Div> {
        let hover = apple::veil(palette);
        let own_controls = title_bar::own_window_controls(palette.style);
        components::row_button(palette, id)
            .aria_label(label)
            .aria_selected(current)
            .w_full()
            .h(apple::rems(40.))
            .flex_none()
            .justify_start()
            .items_center()
            .gap(apple::rems(13.))
            .pl(apple::rems(14.))
            .rounded(apple::rems(8.))
            .text_size(apple::rems(13.5))
            .font_weight(gpui_kit::FontWeight::SEMIBOLD)
            .text_color(rgb(if current {
                palette.text_primary
            } else {
                palette.text_muted
            }))
            .hover(move |style| style.bg(hover))
            // The top of the window drags it; the rows do not.
            .when(own_controls, |row| row.occlude())
            .child(components::icon(
                glyph,
                apple::rems(19.),
                if current {
                    palette.text_primary
                } else {
                    apple::icon_ink(palette)
                },
            ))
            .when(labels > 0.001, |row| {
                row.child(div().whitespace_nowrap().opacity(labels).child(label))
            })
    }

    /// One of the library header's small buttons.
    fn header_button(
        palette: CadencePalette,
        id: &'static str,
        label: &'static str,
        glyph: CadenceIcon,
    ) -> gpui_kit::Stateful<Div> {
        components::control(palette, div().id(id))
            .aria_label(label)
            .flex_none()
            .size(apple::rems(26.))
            .flex()
            .items_center()
            .justify_center()
            .rounded(apple::rems(6.))
            .hover(move |style| style.bg(apple::veil(palette)))
            .tooltip(move |window, cx| {
                gpui_kit::component::tooltip::Tooltip::new(label).build(window, cx)
            })
            .child(components::icon(
                glyph,
                apple::rems(16.),
                apple::icon_ink(palette),
            ))
    }

    fn chip(
        palette: CadencePalette,
        id: &'static str,
        label: &'static str,
        on: bool,
    ) -> gpui_kit::Stateful<Div> {
        components::row_button(palette, id)
            .aria_selected(on)
            .flex_none()
            .h(apple::rems(26.))
            .px(apple::rems(11.))
            .items_center()
            .gap(apple::rems(5.))
            .rounded_full()
            .text_size(apple::rems(12.))
            .font_weight(gpui_kit::FontWeight::MEDIUM)
            .bg(rgb(if on { palette.accent } else { palette.control }))
            .text_color(rgb(if on {
                palette.accent_glyph
            } else {
                palette.text_primary
            }))
            .hover(move |style| style.opacity(0.85))
            .child(label)
    }

    /// The library's heading, chips, order and search field.
    fn library_head(&self, palette: CadencePalette, cx: &mut Context<Self>) -> Div {
        let choices = self.apple.choices;
        let header = div()
            .flex_none()
            .h(apple::rems(40.))
            .pl(apple::rems(17.))
            .pr(apple::rems(9.))
            .flex()
            .items_center()
            .child(components::icon(
                CadenceIcon::Library,
                apple::rems(17.),
                apple::icon_ink(palette),
            ))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .ml(apple::rems(10.))
                    .truncate()
                    .text_size(apple::rems(13.5))
                    .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                    .text_color(rgb(palette.text_primary))
                    .child("Library"),
            )
            .child(
                Self::header_button(
                    palette,
                    "apple-library-find",
                    "Search your library",
                    CadenceIcon::Search,
                )
                .on_click(cx.listener(|this, _, window, cx| this.toggle_library_search(window, cx)))
                .test_support(),
            )
            .child(
                Self::header_button(
                    palette,
                    "sidebar-create-playlist",
                    "Create playlist",
                    CadenceIcon::Plus,
                )
                .on_click(cx.listener(|_, _, _, cx| cx.emit(SidebarEvent::CreatePlaylist)))
                .test_support(),
            )
            .child(
                Self::header_button(
                    palette,
                    "apple-library-layout",
                    if choices.list {
                        "Show as a grid"
                    } else {
                        "Show as a list"
                    },
                    if choices.list {
                        CadenceIcon::GridView
                    } else {
                        CadenceIcon::ListView
                    },
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    let choices = this.apple.choices;
                    this.set_choices(
                        Choices {
                            list: !choices.list,
                            ..choices
                        },
                        cx,
                    );
                }))
                .test_support(),
            )
            .child(
                Self::header_button(
                    palette,
                    "sidebar-toggle",
                    "Collapse sidebar",
                    CadenceIcon::Panel,
                )
                .on_click(cx.listener(|this, _, _, cx| this.set_collapsed(true, cx)))
                .test_support(),
            );
        let chips = div()
            .flex_none()
            .flex()
            .gap(apple::rems(6.))
            .px(apple::rems(11.))
            .mb(apple::rems(8.))
            .children(Chip::ALL.into_iter().map(|chip| {
                let id = match chip {
                    Chip::Playlists => "apple-chip-playlists",
                    Chip::Albums => "apple-chip-albums",
                    Chip::Artists => "apple-chip-artists",
                };
                Self::chip(palette, id, chip.name(), choices.chip == chip)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.apple.asked = None;
                        let choices = this.apple.choices;
                        this.set_choices(Choices { chip, ..choices }, cx);
                        cx.notify();
                    }))
                    .test_support()
            }));
        let order = div()
            .flex_none()
            .flex()
            .gap(apple::rems(6.))
            .px(apple::rems(11.))
            .mb(apple::rems(8.))
            .child(
                Self::chip(
                    palette,
                    "apple-library-sort",
                    if choices.recent { "Recent" } else { "Name" },
                    false,
                )
                .flex_row_reverse()
                .child(components::icon(
                    CadenceIcon::ChevronDown,
                    apple::rems(11.),
                    apple::icon_ink(palette),
                ))
                .on_click(cx.listener(|this, _, _, cx| {
                    let choices = this.apple.choices;
                    this.set_choices(
                        Choices {
                            recent: !choices.recent,
                            ..choices
                        },
                        cx,
                    );
                }))
                .test_support(),
            )
            .when(choices.chip == Chip::Playlists, |row| {
                row.child(
                    Self::chip(palette, "apple-library-by-you", "By You", choices.by_you)
                        .on_click(cx.listener(|this, _, _, cx| {
                            let choices = this.apple.choices;
                            this.set_choices(
                                Choices {
                                    by_you: !choices.by_you,
                                    ..choices
                                },
                                cx,
                            );
                        }))
                        .test_support(),
                )
            });
        let find = self.apple.find.as_ref().map(|(input, _)| {
            div()
                .id("apple-library-field")
                .test_support()
                .flex_none()
                .mx(apple::rems(11.))
                .mb(apple::rems(8.))
                .h(apple::rems(28.))
                .px(apple::rems(9.))
                .flex()
                .items_center()
                .gap(apple::rems(7.))
                .rounded(apple::rems(8.))
                .bg(rgb(palette.control))
                .text_size(apple::rems(12.))
                .child(components::icon(
                    CadenceIcon::Search,
                    apple::rems(12.),
                    palette.text_muted,
                ))
                .child(
                    Input::new(input)
                        .appearance(false)
                        .bordered(false)
                        .focus_bordered(false)
                        .text_color(rgb(palette.text_primary))
                        .flex_1()
                        .min_w_0()
                        .h_full(),
                )
        });
        div()
            .flex_none()
            .flex()
            .flex_col()
            .child(header)
            .child(chips)
            .child(order)
            .children(find)
    }

    pub(super) fn apple_panel(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let palette = appearance::Appearance::palette(cx);
        let collapsed = self.collapsed;
        let expanded_width = self.expanded_width();
        let frame = self.progress.frame(
            if collapsed { 0. } else { 1. },
            crate::app::motion::sidebar_spring(),
            window,
            cx,
        );
        let progress = (frame.value() as f32).clamp(0., 1.);
        let shown_width = apple::RAIL_WIDTH + (expanded_width - apple::RAIL_WIDTH) * progress;
        self.visual_width = shown_width;
        self.shown_width.set(shown_width);
        // The rail's layout takes over once the sidebar has all but closed.
        let rail = collapsed && progress < 0.35;
        let labels = if rail { 0. } else { progress };
        self.ask_for_chip(cx);
        let entries = self.entries(cx);
        let note = (!rail).then(|| self.library_note(palette, entries.is_empty(), cx));
        // The content keeps its full width while the edge slides over it.
        let content_width = if rail {
            apple::RAIL_WIDTH
        } else {
            expanded_width
        };
        let own_controls = title_bar::own_window_controls(palette.style);

        let mark = div()
            .flex_none()
            .h(apple::rems(42.))
            .pt(apple::rems(8.))
            .flex()
            .items_center()
            .gap(apple::rems(7.))
            .map(|row| {
                if rail {
                    row.justify_center()
                } else {
                    row.pl(apple::rems(18.))
                }
            })
            .child(
                img(self.brand_mark.clone())
                    .size(apple::rems(17.))
                    .flex_none()
                    .rounded(apple::rems(4.)),
            )
            .when(!rail, |row| {
                row.child(
                    div()
                        .text_size(apple::rems(12.))
                        .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                        .text_color(rgb(palette.text_muted))
                        .child("Sonder"),
                )
            });
        let nav = div()
            .flex_none()
            .flex()
            .flex_col()
            .px(apple::rems(6.))
            .child(
                self.apple_nav(
                    palette,
                    "nav-home",
                    "Home",
                    CadenceIcon::Home,
                    self.route == Route::Home,
                    labels,
                )
                .when(rail, |row| row.justify_center().pl_0())
                .on_click(cx.listener(|_, _, _, cx| cx.emit(SidebarEvent::Navigate(Route::Home))))
                .test_support(),
            )
            .child(
                self.apple_nav(
                    palette,
                    "nav-search",
                    "Search",
                    CadenceIcon::Search,
                    self.route == Route::Search,
                    labels,
                )
                .when(rail, |row| row.justify_center().pl_0())
                // Opens the page and puts the cursor in the field.
                .on_click(|_, window, cx| window.dispatch_action(Box::new(OpenSearch), cx))
                .test_support(),
            );
        let line = div()
            .flex_none()
            .h(px(1.))
            .mt(apple::rems(9.))
            .mb(apple::rems(10.))
            .ml(apple::rems(14.))
            .mr(apple::rems(if rail { 14. } else { 10. }))
            .bg(rgb(palette.border));
        let transition = RowTransition {
            progress,
            row_width: expanded_width - SIDEBAR_CONTENT_PAD * 2.,
        };
        let update = self
            .update_card(
                palette,
                collapsed && progress <= 0.001,
                !cx.reduce_motion(),
                &transition,
            )
            .map(|card| div().flex_none().p(apple::rems(10.)).child(card));
        let list = self.library_list(palette, entries, rail, expanded_width, cx);
        let menu = self.playlist_menu_layer(palette, cx);

        div()
            .id("apple-sidebar")
            .test_support()
            .w(shown_width)
            .h_full()
            .flex_none()
            .overflow_hidden()
            .bg(rgb(palette.canvas))
            .child(
                div()
                    .w(content_width)
                    .h_full()
                    .flex()
                    .flex_col()
                    .child(mark)
                    .child(nav)
                    .child(line)
                    .map(|column| {
                        if rail {
                            column.child(
                                div()
                                    .flex_none()
                                    .flex()
                                    .justify_center()
                                    .mb(apple::rems(8.))
                                    .child(
                                        Self::header_button(
                                            palette,
                                            "sidebar-toggle",
                                            "Expand sidebar",
                                            CadenceIcon::Panel,
                                        )
                                        .when(own_controls, |button| button.occlude())
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.set_collapsed(false, cx)
                                        }))
                                        .test_support(),
                                    ),
                            )
                        } else {
                            column.child(self.library_head(palette, cx))
                        }
                    })
                    .children(note.flatten())
                    .child(
                        div()
                            .flex_1()
                            .min_h_0()
                            .map(|area| {
                                if rail {
                                    area.px(apple::rems(6.))
                                } else {
                                    area.pl(apple::rems(10.)).pr(apple::rems(12.))
                                }
                            })
                            .child(list),
                    )
                    .children(update),
            )
            .children(menu)
            .into_any_element()
    }
}
