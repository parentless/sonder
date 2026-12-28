//! No frame's window: whose colour it takes, and what is painted behind
//! everything in it. The rest of it is New's.

use super::*;
use crate::app::catalog::PictureSight;
use crate::app::no_frame::{self, Scene, Sight};
use std::time::Instant;

impl Workspace {
    /// Whether the lyrics fill the page.
    fn lyrics_page_open(&self, cx: &App) -> bool {
        let bar = self.player_bar.read(cx);
        bar.lyrics_open()
            && (bar.now_playing_view()
                || services::AppServices::preferences(cx).lyrics_view == LyricsView::Page)
    }

    /// Takes the window's colour a step towards the page's and hands it to the
    /// palette every view draws from.
    pub(super) fn colour_window(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let palette = appearance::Appearance::palette(cx);
        if !palette.no_frame() {
            return;
        }
        let target = self.scene(palette.dark, window, cx);
        let now = Instant::now();
        if self
            .window_colour
            .step(target, palette.dark, cx.reduce_motion(), now)
        {
            window.request_animation_frame();
        }
        appearance::Appearance::set_ground(self.window_colour.ground(now), cx);
    }

    /// What the page wants the window to look like: its own picture's colour,
    /// or the playing song's. `None` while the picture is on its way.
    fn scene(&mut self, dark: bool, window: &mut Window, cx: &mut Context<Self>) -> Option<Scene> {
        let route = self.router.route();
        let lyrics = self.lyrics_page_open(cx);
        if route == Route::Artist && !lyrics {
            let sight = self
                .artist
                .update(cx, |artist, cx| artist.window_sight(window, cx));
            match sight {
                PictureSight::Coming => return None,
                PictureSight::Shown(colour) => return Some(Scene::artist(colour, dark)),
                PictureSight::Missing => {}
            }
        }
        if !services::AppServices::preferences(cx).cover_gradient {
            return Some(Scene::plain(dark));
        }
        let own = match route {
            _ if lyrics => None,
            Route::Playlist => self
                .playlist
                .read(cx)
                .selected
                .as_ref()
                .and_then(|playlist| playlist.artwork_url.clone()),
            Route::Album => self.album.read(cx).cover_url(),
            _ => None,
        };
        let (cover, glow) = match own {
            Some(own) => (Some(own), no_frame::COVER_GLOW),
            None => {
                let playing = self
                    .player
                    .read(cx)
                    .now_playing()
                    .and_then(|track| track.artwork_url.clone());
                // Settings and the notes are read, not looked at.
                let quiet = !lyrics && matches!(route, Route::Settings | Route::WhatsNew);
                (playing, if quiet { 0. } else { no_frame::SONG_GLOW })
            }
        };
        match cover.map(|url| no_frame::look(&url, dark, window, cx)) {
            Some(Sight::Coming) => None,
            Some(Sight::Seen(look)) => Some(Scene::cover(look, glow, dark)),
            Some(Sight::Missing) | None => Some(Scene::plain(dark)),
        }
    }

    /// The colour, glow and picture behind the window. The artist's picture is
    /// here and not on the page, so that it runs on under the sidebar and the
    /// toolbar; it still scrolls with the page.
    pub(super) fn window_backdrop(
        &self,
        palette: CadencePalette,
        window: &Window,
        cx: &App,
    ) -> Option<Div> {
        if !palette.no_frame() {
            return None;
        }
        let picture = (self.router.route() == Route::Artist && !self.lyrics_page_open(cx))
            .then(|| {
                let lead = self.sidebar.read(cx).shown_width().get();
                self.artist.read(cx).window_picture(
                    palette,
                    lead.to_pixels(window.rem_size()),
                    window,
                    cx,
                )
            })
            .flatten();
        // The picture ends in the page's own tone, so the window keeps it at
        // least that far down.
        let split = picture.as_ref().map_or(0., |picture| {
            picture.bottom / window.viewport_size().height * picture.fade
        });
        Some(
            self.window_colour
                .backdrop(split, window, Instant::now())
                .children(picture.map(|picture| picture.layer)),
        )
    }
}
