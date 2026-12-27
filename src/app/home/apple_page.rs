//! Apple's Home: the greeting, a block of small tiles back into the library,
//! the pins as a shelf, then everything Home lists, as plain cards on the page
//! with no boxes round them.

use super::*;
use crate::app::apple;
use crate::app::library::Library;
use crate::app::sidebar::apple_look::tile_cover;

/// Sizes in pixels at 100% zoom.
const CARD: f32 = 130.;
const CARD_GAP: f32 = 27.;
const TILE: f32 = 53.;
/// The most shortcut tiles.
const TILES: usize = 8;
/// Narrower than this the tiles stand in two columns, not three.
const THREE_COLUMNS: f32 = 560.;

/// One card on a shelf.
struct Card {
    url: Option<String>,
    icon: CadenceIcon,
    name: SharedString,
    detail: SharedString,
    event: PageEvent,
    /// The album a play button on the cover would start.
    play: Option<String>,
}

fn album_ref(album: &model::Album) -> model::AlbumRef {
    model::AlbumRef {
        name: album.name.clone(),
        source_id: Some(album.source_id.clone()),
        spotify_uri: album.spotify_uri.clone(),
        artwork_url: album.artwork_url.clone(),
    }
}

fn artists_of(album: &model::Album) -> String {
    album
        .artists
        .iter()
        .map(|artist| artist.name.as_str())
        .collect::<Vec<_>>()
        .join(", ")
}

/// The pinned playlists, then the pinned albums.
fn pinned_cards(library: &Library) -> Vec<Card> {
    let playlists = library.pinned_playlists().iter().map(|playlist| Card {
        url: playlist.artwork_url.clone(),
        icon: CadenceIcon::Playlist,
        name: playlist.name.clone(),
        detail: "Playlist".into(),
        event: PageEvent::OpenPlaylist(playlist.clone()),
        play: None,
    });
    let albums = library.pinned_albums().iter().map(|album| Card {
        url: album.artwork_url.clone(),
        icon: CadenceIcon::MusicNote,
        name: album.name.clone(),
        detail: format!("Album · {}", artists_of(album)).into(),
        event: PageEvent::OpenAlbum(album_ref(album)),
        play: None,
    });
    playlists.chain(albums).collect()
}

fn heading(palette: CadencePalette, id: String, title: &'static str) -> impl IntoElement {
    div()
        .id(id)
        .test_support()
        .text_size(apple::rems(15.5))
        .line_height(apple::rems(20.))
        .font_weight(gpui_kit::FontWeight::SEMIBOLD)
        .text_color(rgb(palette.text_primary))
        .child(title)
}

impl HomePage {
    /// Today's shortcuts, filled out to eight with more of the pins.
    fn apple_shortcuts(&self, cx: &App) -> Vec<Shortcut> {
        let mut tiles = self.shortcuts(cx);
        let library = services::AppServices::library(cx);
        for card in pinned_cards(library.read(cx)) {
            if tiles.len() >= TILES {
                break;
            }
            if tiles.iter().any(|tile| tile.title == card.name) {
                continue;
            }
            tiles.push(Shortcut {
                url: card.url,
                icon: card.icon,
                tint: None,
                round: false,
                title: card.name,
                detail: String::new(),
                play: None,
                event: card.event,
            });
        }
        tiles.truncate(TILES);
        tiles
    }

    fn apple_tile(
        &self,
        index: usize,
        shortcut: Shortcut,
        palette: CadencePalette,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let side = apple::rems(TILE);
        let collection = match &shortcut.event {
            PageEvent::Navigate(Route::LikedSongs) => Some(Tile::Liked),
            PageEvent::Navigate(Route::Recent) => Some(Tile::Recent),
            PageEvent::Navigate(Route::LocalFiles) => Some(Tile::LocalFiles),
            _ => None,
        };
        let cover: AnyElement = match collection {
            Some(tile) => tile_cover(tile, side, apple::rems(5.)).into_any_element(),
            None => components::artwork(
                palette,
                &services::AppServices::image_cache(cx),
                shortcut.url.as_deref(),
                tokens::ArtworkSize {
                    size: side,
                    radius: if shortcut.round {
                        side * 0.5
                    } else {
                        apple::rems(5.)
                    },
                },
                shortcut.icon,
            ),
        };
        let group = format!("home-tile-{index}");
        let playable = shortcut.play.is_some();
        let play = shortcut.play.map(|tracks| {
            let player = services::AppServices::player(cx);
            components::button(palette, ("home-shortcut-play", index))
                .absolute()
                .right(apple::rems(10.))
                .top(apple::rems((TILE - 30.) / 2.))
                .size(apple::rems(30.))
                .rounded_full()
                .bg(rgb(palette.accent))
                .invisible()
                .group_hover(group.clone(), |style| style.visible())
                .child(components::icon(
                    CadenceIcon::Play,
                    apple::rems(12.),
                    palette.accent_glyph,
                ))
                .on_click(cx.listener(move |_, _, _, cx| {
                    cx.stop_propagation();
                    let tracks = tracks.clone();
                    player.update(cx, |player, cx| {
                        player.play_context(tracks, 0, cx);
                    });
                }))
                .test_support()
        });
        let event = shortcut.event;
        components::button(palette, ("home-shortcut", index))
            .group(group)
            .relative()
            .w_full()
            .min_w_0()
            .h(side)
            .justify_start()
            .overflow_hidden()
            .gap(apple::rems(11.))
            .rounded(apple::rems(5.))
            .bg(rgb(palette.control))
            .hover(move |style| style.bg(rgb(palette.control_hover)))
            .child(div().size(side).flex_none().child(cover))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .pr(apple::rems(if playable { 48. } else { 12. }))
                    .text_size(apple::rems(12.5))
                    .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                    .text_color(rgb(palette.text_primary))
                    .child(shortcut.title),
            )
            .children(play)
            .on_click(cx.listener(move |_, _, _, cx| cx.emit(event.clone())))
            .test_support()
            .into_any_element()
    }

    fn apple_card(
        &self,
        id: &'static str,
        index: usize,
        card: Card,
        palette: CadencePalette,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let side = apple::rems(CARD);
        let group = format!("{id}-{index}");
        let event = card.event;
        let play = card.play.map(|source_id| {
            components::button(palette, (id, index + 10_000))
                .absolute()
                .right(apple::rems(8.))
                .top(apple::rems(CARD - 40.))
                .size(apple::rems(32.))
                .rounded_full()
                .bg(rgb(palette.accent))
                .invisible()
                .group_hover(group.clone(), |style| style.visible())
                .child(components::icon(
                    CadenceIcon::Play,
                    apple::rems(12.),
                    palette.accent_glyph,
                ))
                .on_click(cx.listener(move |this, _, _, cx| {
                    cx.stop_propagation();
                    this.play_release(source_id.clone(), cx);
                }))
        });
        components::button(palette, (id, index))
            .group(group)
            .relative()
            .flex_none()
            .w(side)
            .flex_col()
            .items_start()
            .justify_start()
            .child(components::artwork(
                palette,
                &services::AppServices::image_cache(cx),
                card.url.as_deref(),
                tokens::ArtworkSize {
                    size: side,
                    radius: apple::rems(5.),
                },
                card.icon,
            ))
            .child(
                div()
                    .w_full()
                    .mt(apple::rems(8.))
                    .truncate()
                    .text_size(apple::rems(12.5))
                    .line_height(apple::rems(17.))
                    .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                    .text_color(rgb(palette.text_primary))
                    .child(card.name),
            )
            .child(
                div()
                    .w_full()
                    .truncate()
                    .text_size(apple::rems(11.5))
                    .line_height(apple::rems(15.))
                    .text_color(rgb(palette.text_muted))
                    .child(card.detail),
            )
            .children(play)
            .on_click(cx.listener(move |_, _, _, cx| cx.emit(event.clone())))
            .test_support()
            .into_any_element()
    }

    /// A titled row of cards, as many as fit; "Show all" wraps the rest under.
    /// With no cards yet, grey squares hold its place.
    #[allow(clippy::too_many_arguments)]
    fn apple_shelf(
        &self,
        id: &'static str,
        show_all: &'static str,
        title: &'static str,
        shelf: Option<Shelf>,
        cards: Vec<Card>,
        loading: bool,
        fit: usize,
        palette: CadencePalette,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if cards.is_empty() && !loading {
            return None;
        }
        let expanded = shelf.is_some_and(|shelf| self.is_expanded(shelf));
        let more = shelf.is_some() && cards.len() > fit;
        // The pins are few and all theirs: they wrap instead of hiding.
        let shown = if expanded || shelf.is_none() {
            cards.len()
        } else {
            fit
        };
        let waiting = cards.is_empty();
        let cards = cards
            .into_iter()
            .take(shown)
            .enumerate()
            .map(|(index, card)| self.apple_card(id, index, card, palette, cx))
            .collect::<Vec<_>>();
        let link = shelf.filter(|_| more).map(|shelf| {
            div()
                .id(show_all)
                .cursor_pointer()
                .text_size(apple::rems(12.))
                .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                .text_color(rgb(palette.text_muted))
                .hover(move |style| style.text_color(rgb(palette.text_primary)))
                .child(if expanded { "Show less" } else { "Show all" })
                .on_click(cx.listener(move |this, _, _, cx| this.toggle_expanded(shelf, cx)))
                .test_support()
        });
        Some(
            div()
                .flex()
                .flex_col()
                .child(
                    div()
                        .flex()
                        .items_baseline()
                        .justify_between()
                        .mt(apple::rems(27.))
                        .mb(apple::rems(13.))
                        .child(heading(palette, format!("{id}-heading"), title))
                        .children(link),
                )
                .child(
                    div()
                        .id(format!("{id}-row"))
                        .test_support()
                        .flex()
                        .flex_wrap()
                        .gap_x(apple::rems(CARD_GAP))
                        .gap_y(apple::rems(18.))
                        .children(cards)
                        .when(waiting, |row| {
                            row.children((0..fit).map(|_| {
                                div()
                                    .size(apple::rems(CARD))
                                    .rounded(apple::rems(5.))
                                    .bg(rgb(palette.control))
                            }))
                        }),
                )
                .into_any_element(),
        )
    }

    pub(super) fn apple_page(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let palette = appearance::Appearance::palette(cx);
        // The page's room in the pixels it comes to at 100% zoom.
        let page = new_look::page_card(cx).unwrap_or_else(|| window.viewport_size().width);
        let room = page / window.rem_size() * 16. - 2. * 21.;
        let fit = (((room + CARD_GAP) / (CARD + CARD_GAP)).floor() as usize).max(1);
        let tiles = self
            .apple_shortcuts(cx)
            .into_iter()
            .enumerate()
            .map(|(index, shortcut)| self.apple_tile(index, shortcut, palette, cx))
            .collect::<Vec<_>>();
        let pins = pinned_cards(services::AppServices::library(cx).read(cx));
        let (made, top, mixes_loading) = match self.mixes.as_ref() {
            Some(mixes) => (
                mixes.shelves.made_for_you.clone(),
                mixes.shelves.top_mixes.clone(),
                false,
            ),
            None => (Vec::new(), Vec::new(), self.mixes_loading),
        };
        let friday = self.friday_drops(&made, palette, cx);
        let mix_cards = |mixes: &[model::HomeMix]| {
            mixes
                .iter()
                .map(|mix| Card {
                    url: mix.playlist.artwork_url.clone(),
                    icon: CadenceIcon::Playlist,
                    name: mix.playlist.name.clone(),
                    detail: mix.description.clone().unwrap_or_default().into(),
                    event: PageEvent::OpenPlaylist(mix.playlist.clone()),
                    play: None,
                })
                .collect::<Vec<_>>()
        };
        let releases = self.releases.as_ref().map_or_else(Vec::new, |releases| {
            releases
                .albums
                .iter()
                .map(|album| {
                    let mut detail = artists_of(album);
                    if let Some(date) = album.release_date.as_deref().and_then(release_label) {
                        detail = format!("{detail} · {date}");
                    }
                    if release_watch::is_new(&album.source_id, cx) {
                        detail = format!("New · {detail}");
                    }
                    Card {
                        url: album.artwork_url.clone(),
                        icon: CadenceIcon::MusicNote,
                        name: album.name.clone(),
                        detail: detail.into(),
                        event: PageEvent::OpenAlbum(album_ref(album)),
                        play: Some(album.source_id.clone()),
                    }
                })
                .collect()
        });
        let releases_loading = self.releases.is_none() && self.releases_loading;
        let pinned = self.apple_shelf(
            "home-pinned",
            "home-pinned-show-all",
            "Pinned",
            None,
            pins,
            false,
            fit,
            palette,
            cx,
        );
        let made = self.apple_shelf(
            "home-made",
            "home-made-show-all",
            "Made for you",
            Some(Shelf::MadeForYou),
            mix_cards(&made),
            mixes_loading,
            fit,
            palette,
            cx,
        );
        let top = self.apple_shelf(
            "home-top",
            "home-top-show-all",
            "Your top mixes",
            Some(Shelf::TopMixes),
            mix_cards(&top),
            mixes_loading,
            fit,
            palette,
            cx,
        );
        let releases = self.apple_shelf(
            "home-releases",
            "home-releases-show-all",
            "New releases for you",
            Some(Shelf::Releases),
            releases,
            releases_loading,
            fit,
            palette,
            cx,
        );
        let permission = self
            .top
            .read(cx)
            .permission_missing()
            .then(|| self.permission_prompt(palette, cx));

        div()
            .id("home-page")
            .size_full()
            .relative()
            .min_h_0()
            .text_color(rgb(palette.text))
            .child(
                div()
                    .id("home-scroll")
                    .test_support()
                    .size_full()
                    .overflow_y_scroll()
                    .track_scroll(&self.scroll)
                    .child(
                        div()
                            .w_full()
                            .px(apple::PAGE_SIDE)
                            .pt(apple::PAGE_TOP)
                            .pb(apple::rems(34.))
                            .child(
                                div()
                                    .mb(apple::rems(17.))
                                    .text_size(apple::rems(27.5))
                                    .line_height(apple::rems(34.))
                                    .font_weight(gpui_kit::FontWeight::BOLD)
                                    .text_color(rgb(palette.text_primary))
                                    .child(greeting()),
                            )
                            .child(
                                div()
                                    .id("home-shortcuts")
                                    .test_support()
                                    .grid()
                                    .grid_cols(if room < THREE_COLUMNS { 2 } else { 3 })
                                    .gap_x(apple::rems(9.))
                                    .gap_y(apple::rems(6.))
                                    .children(tiles),
                            )
                            .children(friday.map(|banner| div().mt(apple::rems(18.)).child(banner)))
                            .children(pinned)
                            .children(made)
                            .children(top)
                            .children(releases)
                            .children(permission.map(|prompt| div().mt_6().child(prompt))),
                    ),
            )
            .child(components::scrollbar(&self.scroll))
            .into_any_element()
    }
}
