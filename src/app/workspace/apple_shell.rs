//! Apple's window: the library down the left, the page under one row, a panel
//! to its right when one is open and the player along the whole bottom.

use super::*;
use crate::app::apple::history::{Shown, Visit};
use crate::app::apple::library_model::Tile;
use crate::app::chrome::apple_row;
use crate::app::sidebar::apple_look::PlayingFrom;

/// What the frame's other layers decided before the window is put together.
pub(super) struct Layers {
    pub(super) lyrics_view: Option<LyricsView>,
    pub(super) queue_shown: bool,
}

impl Workspace {
    /// A list was just started: when it was started from a playlist or a
    /// collection's page, that is what the library marks as playing.
    pub(super) fn note_playing_from(&mut self, cx: &mut Context<Self>) {
        let from = match self.router.route() {
            Route::Playlist => self
                .playlist
                .read(cx)
                .selected
                .as_ref()
                .map(|playlist| PlayingFrom::Playlist(playlist.source_id.clone())),
            Route::LikedSongs => Some(PlayingFrom::Tile(Tile::Liked)),
            Route::Recent => Some(PlayingFrom::Tile(Tile::Recent)),
            Route::LocalFiles => Some(PlayingFrom::Tile(Tile::LocalFiles)),
            _ => None,
        };
        self.sidebar
            .update(cx, |sidebar, cx| sidebar.set_playing_from(from, cx));
    }

    /// Records the place on screen in the history the arrows walk.
    pub(in crate::app) fn record_visit(&mut self, cx: &App) {
        if self.walking_history {
            return;
        }
        let route = self.router.route();
        let shown = match route {
            Route::Playlist => self.playlist.read(cx).selected.clone().map(Shown::Playlist),
            Route::Artist => self.artist.read(cx).shown().map(Shown::Artist),
            Route::Album => self.album.read(cx).shown().map(Shown::Album),
            _ => None,
        }
        .unwrap_or(Shown::Nothing);
        self.history.visit(Visit { route, shown });
    }

    /// Takes the listener to a place from the history, without recording it
    /// as a new one.
    pub(in crate::app) fn walk_to(&mut self, visit: Option<Visit>, cx: &mut Context<Self>) {
        let Some(visit) = visit else {
            return;
        };
        self.walking_history = true;
        let origin = self.router.route();
        match visit.shown {
            Shown::Playlist(playlist) => {
                self.load_playlist(playlist, cx);
                self.open_playlist(origin, cx);
            }
            Shown::Artist(artist) => self.open_artist(artist, origin, cx),
            Shown::Album(album) => self.open_album(album, origin, cx),
            Shown::Nothing if visit.route == Route::Settings => self.open_settings(cx),
            Shown::Nothing => self.navigate(visit.route, cx),
        }
        self.walking_history = false;
    }

    /// The cover the top of the page takes its colour from: the playlist's or
    /// album's own, else the playing song's. The artist's page has its picture.
    /// Whether Apple's row has an artist's picture behind it right now.
    pub(in crate::app) fn apple_on_photo(&self, cx: &App) -> bool {
        let bar = self.player_bar.read(cx);
        let now_playing = bar.lyrics_open()
            && (bar.now_playing_view()
                || services::AppServices::preferences(cx).lyrics_view == LyricsView::Page);
        self.router.route() == Route::Artist
            && !now_playing
            && self.artist.read(cx).has_picture()
            && self.artist.read(cx).header_motion.read(cx).docked() < 0.5
    }

    fn apple_tint(
        &self,
        palette: CadencePalette,
        now_playing: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<u32> {
        if !services::AppServices::preferences(cx).cover_gradient {
            return None;
        }
        let playing = || {
            self.player
                .read(cx)
                .now_playing()
                .and_then(|track| track.artwork_url.clone())
        };
        let (url, side) = match self.router.route() {
            _ if now_playing => (playing(), 49.),
            // Seen only when the artist has no picture to show.
            Route::Artist => (self.artist.read(cx).portrait_url(), 49.),
            Route::Playlist => (
                self.playlist
                    .read(cx)
                    .selected
                    .as_ref()
                    .and_then(|playlist| playlist.artwork_url.clone()),
                184.,
            ),
            Route::Album => (self.album.read(cx).cover_url(), 184.),
            _ => (playing(), 49.),
        };
        let url = url?;
        let side =
            f32::from(apple::rems(side).to_pixels(window.rem_size())) * window.scale_factor();
        let cache = services::AppServices::image_cache(cx);
        cache
            .update(cx, |cache, cx| {
                cache.cover_colour(&url, side.ceil() as u32, window, cx)
            })
            .map(|cover| apple::tint(cover, palette.dark))
    }

    pub(super) fn apple_window(
        &mut self,
        root: gpui_kit::Stateful<Div>,
        palette: CadencePalette,
        layers: Layers,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> gpui_kit::Stateful<Div> {
        let Layers {
            lyrics_view,
            queue_shown,
        } = layers;
        let route = self.router.route();
        let viewport = window.viewport_size().width;
        let rem = window.rem_size();
        let sidebar = self.sidebar.read(cx).target_width();
        let side_lyrics = lyrics_view == Some(LyricsView::Panel);
        let panel_open = queue_shown || side_lyrics;
        let beside = panel_open && apple::panel_fits(viewport, rem, sidebar);
        let panel_width = if beside { apple::PANEL_WIDTH } else { Rems(0.) };
        // The pages lay themselves out by what is left to them.
        new_look::set_queue_room(
            Some(new_look::PageRoom {
                taken: panel_width,
                card: viewport - (sidebar + panel_width).to_pixels(rem),
            }),
            cx,
        );
        self.queue_drawer
            .update(cx, |drawer, _| drawer.beside = beside);

        let now_playing = lyrics_view == Some(LyricsView::Page);
        let artist = route == Route::Artist && !now_playing;
        let target = self.apple_tint(palette, now_playing, window, cx);
        let reduce_motion = cx.reduce_motion();
        let (tint, fading) = self.tint.step(
            target,
            palette.surface,
            reduce_motion,
            std::time::Instant::now(),
        );
        if fading {
            window.request_animation_frame();
        }

        let row_state = apple_row::AppleRow {
            can_back: self.history.can_go_back(),
            can_forward: self.history.can_go_forward(),
            taken: sidebar + panel_width,
            over_photo: artist && self.artist.read(cx).has_picture(),
        };
        self.toolbar
            .update(cx, |toolbar, cx| toolbar.set_apple_row(row_state, cx));

        let title = match route {
            Route::Settings => Some("Settings"),
            Route::WhatsNew => Some("What’s new"),
            _ => None,
        };
        let pictured = row_state.over_photo;
        self.apple_photo_ink = self.apple_on_photo(cx);
        let content = div().flex_1().min_h_0().overflow_hidden().map(|content| {
            if now_playing {
                content.child(self.lyrics.clone())
            } else {
                content.child(self.page())
            }
        });
        let main = div()
            .relative()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .flex()
            .flex_col()
            .bg(rgb(palette.surface))
            // Now playing is tinted from top to bottom, every other page only
            // at its head. An artist's picture needs no tint.
            .when_some(tint.filter(|_| !pictured), |main, colour| {
                if now_playing {
                    let bottom = artist_art::mix(
                        palette.surface,
                        colour,
                        if palette.dark { 0.4 } else { 0.58 },
                    );
                    main.bg(gpui_kit::linear_gradient(
                        180.,
                        gpui_kit::linear_color_stop(rgb(colour), 0.),
                        gpui_kit::linear_color_stop(rgb(bottom), 1.),
                    ))
                } else {
                    main.child(apple::wash(colour))
                }
            })
            .map(|main| {
                if artist {
                    // The picture reaches the window's top edge, under the row.
                    main.child(content).child(
                        div()
                            .absolute()
                            .top_0()
                            .left_0()
                            .right_0()
                            .child(self.toolbar.clone()),
                    )
                } else {
                    main.child(self.toolbar.clone())
                        .children(title.map(|title| {
                            div()
                                .flex_none()
                                .px(apple::PAGE_SIDE)
                                .pt(apple::PAGE_TOP)
                                .text_size(apple::rems(27.5))
                                .line_height(apple::rems(34.))
                                .font_weight(gpui_kit::FontWeight::BOLD)
                                .text_color(rgb(palette.text_primary))
                                .child(title)
                        }))
                        .child(content)
                }
            });

        let panel = panel_open.then(|| {
            div()
                .flex_none()
                .w(apple::PANEL_WIDTH)
                .overflow_hidden()
                .border_l_1()
                .border_color(rgb(palette.border))
                .bg(rgb(palette.canvas))
                .map(|panel| {
                    if beside {
                        panel.relative().min_h_0()
                    } else {
                        // Over the page, under the row.
                        panel
                            .absolute()
                            .top(apple::TOP_ROW_HEIGHT)
                            .bottom_0()
                            .right_0()
                            .occlude()
                            .shadow_lg()
                    }
                })
                .when(queue_shown, |panel| panel.child(self.queue_drawer.clone()))
                .when(side_lyrics, |panel| panel.child(self.lyrics.clone()))
        });
        let strip = (lyrics_view == Some(LyricsView::Strip)).then(|| self.lyrics.clone());
        root.child(
            div()
                .relative()
                .flex_1()
                .min_h_0()
                .flex()
                .child(self.sidebar.clone())
                .child(main)
                .children(panel),
        )
        .children(strip)
        .child(self.player_bar.clone())
    }
}
