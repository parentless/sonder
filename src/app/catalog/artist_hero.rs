//! The head of New's artist page: the picture across the top of the card, the
//! name, listeners and buttons on it, and the page in the picture's colour.
//! The picture is Spotify's wide banner; an artist without one has their square
//! photo at the right, carried on to the left.
//!
//! It is ordinary content of the page's first list item, so it scrolls away
//! with the page. Classic and Y2K keep their own header.

use super::*;
use gpui_kit::{ImageSource, ObjectFit, RenderImage};

/// The header's height in the page, in rems, and how tall a wide window may
/// make it, so a face is not cropped away.
const HEIGHT: f32 = 28.25;
const TALLEST: f32 = 37.5;
/// A card this wide, in design pixels, starts to make the header taller.
const GROWS_FROM: f32 = 1376. / 452.;
/// How far the photo runs on under the Popular heading.
const RUNS_ON: f32 = 4.25;
/// Apple's picture: one height, to the window's top edge.
const APPLE_HEIGHT: f32 = 390. / 16.;
/// The words' place in the header's bottom left corner, in rems.
const INSET: f32 = 2.;
const BOTTOM: f32 = 2.5;
const ACTIONS: f32 = components::PLAY_ACTION_SIZE.0;
const ACTIONS_GAP: f32 = 1.375;
const LISTENERS: f32 = 1.125;
const LISTENERS_GAP: f32 = 0.75;
/// The widest a name's line may be.
const NAME_WIDEST: f32 = 26.875;
/// How long the photo and colour take to fade in, once both are ready.
const FADE_IN: Duration = Duration::from_millis(200);

/// The picture the header shows.
#[derive(Clone)]
struct Picture {
    url: String,
    /// Spotify's wide banner, which covers the header by itself.
    banner: bool,
}

/// What the header knows about the artist's photo, and where it last stood.
#[derive(Default)]
pub(super) struct Hero {
    /// The page card's width, measured.
    pub card_width: Pixels,
    height: Pixels,
    /// When the photo and its colour came in, for the one fade.
    ready_at: Option<std::time::Instant>,
    /// What is drawn, once it is in.
    picture: Option<Picture>,
    /// The picture's height over its width, its padding left out.
    aspect: f32,
    /// The padding at each side of the picture, as a share of its width.
    pad: f32,
    /// A banner that would swallow the words under the usual wash.
    heavy: bool,
    /// How much of the picture's top would swallow what No frame has there.
    top_against: f32,
    /// The photo's main colour, unless the listener turned cover colours off.
    colour: Option<u32>,
    wash: Option<(u32, Arc<RenderImage>)>,
    /// The picture cannot be had.
    failed: bool,
}

/// What No frame's window can take from the artist's picture.
pub(in crate::app) enum PictureSight {
    Coming,
    Missing,
    /// It is in, with its main colour unless the listener wants none.
    Shown(Option<u32>),
}

/// Where the picture is drawn. New's lies in its page card; No frame's fills
/// the window's width and runs behind everything that stands at its top.
struct Place {
    /// The whole picture, and the part of its height that is the header.
    width: Pixels,
    height: Pixels,
    header: Pixels,
    /// The page's left edge and width inside it.
    lead: Pixels,
    page: Pixels,
}

impl Place {
    /// A picture that is as wide as the page it heads.
    fn page(width: Pixels, height: Pixels, header: Pixels) -> Self {
        Self {
            width,
            height,
            header,
            lead: px(0.),
            page: width,
        }
    }
}

/// No frame's picture, for the workspace to paint behind the window.
pub(in crate::app) struct WindowPicture {
    pub layer: AnyElement,
    /// Its foot, from the window's top, and how far it has faded in.
    pub bottom: Pixels,
    pub fade: f32,
}

impl Hero {
    /// Forgets the last artist's photo and colour.
    pub(super) fn reset(&mut self) {
        self.ready_at = None;
        self.picture = None;
        self.colour = None;
        self.aspect = 0.;
        self.pad = 0.;
        self.heavy = false;
        self.top_against = 0.;
        self.failed = false;
    }

    fn fade(&self, cx: &App) -> f32 {
        self.ready_at.map_or(0., |at| {
            if cx.reduce_motion() {
                1.
            } else {
                (at.elapsed().as_secs_f32() / FADE_IN.as_secs_f32()).min(1.)
            }
        })
    }
}

/// The name's size in pixels at 100% zoom, and its one or two lines.
///
/// Short names are set largest. A longer one steps down until no word has to be
/// broken and it fits two lines; past that the second line is cut short.
fn fit_name(name: &str, width_at: impl Fn(&str, f32) -> f32, widest: f32) -> (f32, Vec<String>) {
    let words: Vec<&str> = name.split_whitespace().collect();
    let sizes: &[f32] = if name.chars().count() <= 10 {
        &[96., 72., 56.]
    } else {
        &[72., 56.]
    };
    let wrap = |size: f32| {
        let mut lines: Vec<String> = Vec::new();
        for word in &words {
            match lines.last_mut() {
                Some(line) if width_at(&format!("{line} {word}"), size) <= widest => {
                    line.push(' ');
                    line.push_str(word);
                }
                _ => lines.push((*word).to_owned()),
            }
        }
        lines
    };
    for &size in sizes {
        let lines = wrap(size);
        let most = if size > 72. { 1 } else { 2 };
        if lines.len() <= most && words.iter().all(|word| width_at(word, size) <= widest) {
            return (size, lines);
        }
    }
    let mut lines = wrap(56.);
    if lines.len() > 2 {
        let rest = lines.split_off(1).join(" ");
        lines.push(rest);
    }
    (56., lines)
}

impl ArtistPage {
    /// Whether the picture is in and drawn, so what lies over it is over a
    /// photo and not the page.
    pub(in crate::app) fn has_picture(&self) -> bool {
        // "Show all" has no picture behind the row.
        self.hero.ready_at.is_some() && !self.releases.show_all
    }

    /// The artist's small square photo, for its colour.
    pub(in crate::app) fn portrait_url(&self) -> Option<String> {
        self.artist.as_ref()?.artwork_url.clone()
    }

    fn picture_url(&self) -> Option<String> {
        let artist = self.artist.as_ref()?;
        artist
            .picture_url
            .clone()
            .or_else(|| artist.artwork_url.clone())
    }

    /// What the header should show: nothing until Spotify has said whether the
    /// artist has a banner, so that the square photo does not flash up first.
    fn wanted_picture(&self) -> Option<Picture> {
        if let Some(url) = self.banner_url.clone() {
            return Some(Picture { url, banner: true });
        }
        if self.listeners_request.is_some() {
            return None;
        }
        self.picture_url().map(|url| Picture { url, banner: false })
    }

    /// The palette the page's content is drawn in: in New, taken towards the
    /// artist's colour once the photo is in.
    pub(in crate::app) fn page_palette(&self, cx: &App) -> CadencePalette {
        let palette = appearance::Appearance::palette(cx);
        match self.hero.colour {
            // No frame's whole window has the colour already.
            Some(colour) if palette.new_look() && !palette.no_frame() => {
                artist_art::tinted_palette(
                    palette,
                    artist_art::tint(colour, palette.dark),
                    self.hero.fade(cx),
                )
            }
            _ => palette,
        }
    }

    /// Asks for the photo, learns its colour and sizes the header. Called while
    /// the page renders, so it holds when the header is scrolled out of view.
    pub(super) fn prepare_hero(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let rem = window.rem_size();
        let unit = |value: f32| Rems(value).to_pixels(rem);
        let width = self.hero_width(window);
        let apple = appearance::Appearance::palette(cx).apple();
        let tallest = unit(TALLEST).min(unit(HEIGHT).max(window.viewport_size().height * 0.62));
        let height = if apple {
            unit(APPLE_HEIGHT)
        } else {
            (width / GROWS_FROM).max(unit(HEIGHT)).min(tallest)
        };
        if self.hero.height != height {
            self.hero.height = height;
            self.content_state.remeasure_items(0..1);
        }

        let colours = services::AppServices::preferences(cx).cover_gradient;
        // A banner that will not load leaves the page to the square photo.
        if let Some(url) = self.banner_url.clone() {
            let banner = self
                .image_cache
                .update(cx, |cache, cx| cache.artist_picture(&url, window, cx));
            if matches!(banner, Some(Err(_))) {
                self.banner_url = None;
            }
        }
        let wanted = self.wanted_picture();
        let mut failed = false;
        let mut arrived = |art: Option<Result<_, gpui_kit::ImageCacheError>>| {
            failed = matches!(art, Some(Err(_)));
            art?.ok()
        };
        let size = wanted.as_ref().and_then(|picture| {
            self.image_cache.update(cx, |cache, cx| {
                if picture.banner {
                    let banner = cache.artist_picture(&picture.url, window, cx)?.ok()?;
                    // Apple's words are white on a dark wash in both
                    // appearances.
                    let palette = appearance::Appearance::palette(cx);
                    let dark = palette.dark || palette.apple();
                    let heavy = artist_art::words_need_more_wash(&banner, dark);
                    let top = artist_art::top_against_words(&banner, dark);
                    Some((banner.size(0), 0, heavy, top))
                } else {
                    let art = arrived(cache.artist_hero(&picture.url, window, cx))?;
                    let dark = appearance::Appearance::palette(cx).dark;
                    let top = artist_art::top_against_words(&art.photo, dark);
                    Some((art.photo.size(0), artist_art::PHOTO_PAD, false, top))
                }
            })
        });
        self.hero.failed = failed;
        match (wanted, size) {
            (Some(picture), Some((size, pad, heavy, top_against))) => {
                self.hero.heavy = heavy;
                self.hero.top_against = top_against;
                let width = (size.width.0 - 2 * pad as i32).max(1) as f32;
                self.hero.aspect = size.height.0 as f32 / width;
                self.hero.pad = pad as f32 / width;
                self.hero.colour = colours
                    .then(|| {
                        self.image_cache.update(cx, |cache, cx| {
                            cache.cover_colour(
                                &picture.url,
                                image_cache::ARTIST_HERO_SIDE,
                                window,
                                cx,
                            )
                        })
                    })
                    .flatten();
                self.hero.picture = Some(picture);
                self.hero
                    .ready_at
                    .get_or_insert_with(std::time::Instant::now);
            }
            // A picture pushed out of the cache is on its way back, or Spotify
            // is being asked again: the page keeps what it has meanwhile.
            _ if self.hero.ready_at.is_some() => {}
            _ => {
                self.hero.reset();
                self.hero.failed = failed;
            }
        }
        if self.hero.ready_at.is_some() && self.hero.fade(cx) < 1. {
            window.request_animation_frame();
        }

        let palette = appearance::Appearance::palette(cx);
        let wash = if palette.apple() {
            self.hero
                .colour
                .map_or(0x17181B, |colour| artist_art::mix(0x000000, colour, 0.34))
        } else {
            self.hero.colour.map_or(palette.surface_raised, |colour| {
                artist_art::tint(colour, palette.dark).wash
            })
        };
        if self
            .hero
            .wash
            .as_ref()
            .is_none_or(|(colour, _)| *colour != wash)
            && let Some((_, old)) = self.hero.wash.replace((wash, artist_art::wash(wash)))
        {
            cx.drop_image(old, Some(window));
        }
        let palette = self.page_palette(cx);
        // In No frame the songs have the window's palette, as everything has.
        let palette = (!palette.no_frame()).then_some(palette);
        self.track_list
            .update(cx, |list, cx| list.set_palette(palette, cx));
    }

    fn hero_width(&self, window: &Window) -> Pixels {
        if self.hero.card_width > px(0.) {
            self.hero.card_width
        } else {
            // Before the first measure.
            (window.viewport_size().width - Rems(16.).to_pixels(window.rem_size())).max(px(320.))
        }
    }

    /// Tells the toolbar whether the big name has left the view, which is when
    /// it shows the small one.
    pub(super) fn update_dock(&self, rem: Pixels, cx: &mut Context<Self>) {
        let palette = appearance::Appearance::palette(cx);
        if !palette.new_look() && !palette.apple() {
            return;
        }
        let top = self.content_state.logical_scroll_top();
        // Apple's row turns solid a little before the name goes under it.
        let name_bottom = if palette.apple() {
            apple::rems(230.).to_pixels(rem)
        } else {
            self.hero.height
                - Rems(BOTTOM + ACTIONS + ACTIONS_GAP + LISTENERS + LISTENERS_GAP).to_pixels(rem)
        };
        let gone = (self.releases.show_all && self.releases.shelves.is_some())
            || top.item_ix > 0
            || (self.hero.height > px(0.) && top.offset_in_item >= name_bottom);
        self.header_motion
            .update(cx, |header, cx| header.set_name_gone(gone, cx));
    }

    /// Apple's head: the picture to the window's top edge with the name in
    /// white over it, or the plain page when the artist has none.
    fn apple_hero(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let palette = self.page_palette(cx);
        let rem = window.rem_size();
        let width = self.hero_width(window);
        let height = apple::rems(390.).to_pixels(rem);
        let place = Place::page(width, height, height);
        let picture = self.hero_picture(palette, place, rem, cx);
        // White only once there is a picture to read it on.
        let (ink, soft) = if picture.is_some() {
            (0xFFFFFF, 0xFFFFFF)
        } else {
            (palette.text_primary, palette.text_muted)
        };
        let motion = self.header_motion.read(cx);
        let name = motion.name.clone();
        let listeners = motion.listeners.clone();
        let size = if name.chars().count() > 18 { 40. } else { 56. };
        let loading = self.tracks.is_empty() && !self.loaded;
        let playable = loading || !self.tracks.is_empty();
        let play = components::play_circle(palette, "artist-play")
            .aria_label(if loading {
                "Play popular songs, unavailable"
            } else {
                "Play popular songs"
            })
            .when(!loading, |button| {
                button.on_click(cx.listener(|this, _, _, cx| this.play_popular(false, cx)))
            })
            .test_support();
        let shuffle = components::row_button(palette, "artist-shuffle")
            .aria_label(if loading {
                "Shuffle popular songs, unavailable"
            } else {
                "Shuffle popular songs"
            })
            .size(apple::rems(34.))
            .flex_none()
            .rounded_full()
            .hover(|style| style.bg(apple::veil(palette)))
            .child(components::icon(
                CadenceIcon::Shuffle,
                apple::rems(19.),
                apple::icon_ink(palette),
            ))
            .when(!loading, |button| {
                button.on_click(cx.listener(|this, _, _, cx| this.play_popular(true, cx)))
            })
            .test_support();
        div()
            .id("artist-header")
            .relative()
            .w_full()
            .h(height)
            .flex_none()
            .children(picture)
            .child(
                div()
                    .absolute()
                    .left(apple::PAGE_SIDE.to_pixels(rem))
                    .right(apple::PAGE_SIDE.to_pixels(rem))
                    .bottom(apple::rems(12.).to_pixels(rem))
                    .flex()
                    .flex_col()
                    .items_start()
                    .child(
                        div()
                            .id("artist-name")
                            .w_full()
                            .text_size(apple::rems(size))
                            .line_height(apple::rems(size * 1.16))
                            .font_weight(gpui_kit::FontWeight::BOLD)
                            .text_color(rgb(ink))
                            .text_ellipsis()
                            .line_clamp(2)
                            .child(name)
                            .test_support(),
                    )
                    .child(
                        div()
                            .id("artist-listeners")
                            .h(apple::rems(18.))
                            .text_size(apple::rems(13.))
                            .line_height(apple::rems(18.))
                            .text_color(rgb(soft))
                            .children(listeners)
                            .test_support(),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(apple::rems(12.))
                            .mt(apple::rems(14.))
                            .h(apple::rems(46.))
                            .when(loading, |row| row.opacity(0.45))
                            .when(playable, |row| row.child(play).child(shuffle)),
                    ),
            )
            .test_support()
            .into_any_element()
    }

    pub(super) fn hero(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        if appearance::Appearance::palette(cx).apple() {
            return self.apple_hero(window, cx);
        }
        let palette = self.page_palette(cx);
        let rem = window.rem_size();
        let unit = |value: f32| Rems(value).to_pixels(rem);
        let zoom = rem / px(16.);
        let width = self.hero_width(window);
        let height = self.hero.height.max(unit(HEIGHT));
        // No frame's picture is the window's, not the page's.
        let picture = (!palette.no_frame()).then(|| {
            let place = Place::page(width, height + unit(RUNS_ON), height);
            self.hero_picture(palette, place, rem, cx)
        });
        let header = div()
            .id("artist-header")
            .test_support()
            .relative()
            .w_full()
            .h(height)
            .flex_none()
            .children(picture.flatten());

        let motion = self.header_motion.read(cx);
        let name = motion.name.clone();
        let listeners = motion.listeners.clone();
        let listeners_loading = motion.listeners_loading;
        let ink = if palette.dark {
            0xFFFFFF
        } else {
            palette.text_primary
        };

        let widest = unit(NAME_WIDEST).min(width - unit(INSET * 2.));
        let mut font = window.text_style().font();
        font.weight = artist_header::name_weight();
        let text_system = window.text_system().clone();
        let width_at = |text: &str, size: f32| {
            let run = gpui_kit::TextRun {
                len: text.len(),
                font: font.clone(),
                color: gpui_kit::black(),
                background_color: None,
                underline: None,
                strikethrough: None,
            };
            f32::from(
                text_system
                    .shape_line(
                        SharedString::from(text.to_owned()),
                        px(size) * zoom,
                        &[run],
                        None,
                    )
                    .width,
            )
        };
        let (size, lines) = fit_name(&name, width_at, f32::from(widest));
        let size = px(size) * zoom;
        // Lines sit one size apart, in boxes tall enough that a descender is
        // not cut off where a long line is.
        let lead = size * 0.125;
        let name = div()
            .id("artist-name")
            .test_support()
            .flex()
            .flex_col()
            .items_start()
            .max_w(widest)
            .py(lead)
            .text_size(size)
            .line_height(size * 1.25)
            .font_weight(artist_header::name_weight())
            .text_color(rgb(ink))
            .children(
                lines
                    .into_iter()
                    .map(|line| div().max_w(widest).truncate().my(-lead).child(line)),
            );

        let listeners = div()
            .id("artist-listeners")
            .test_support()
            .mt(unit(LISTENERS_GAP))
            .h(unit(LISTENERS))
            .text_size(px(15.) * zoom)
            .line_height(unit(LISTENERS))
            .text_color(rgb(ink))
            .children(listeners.clone())
            .when(listeners.is_none() && listeners_loading, |row| {
                row.child(
                    div()
                        .mt(unit(0.15))
                        .h(unit(0.8))
                        .w(unit(11.))
                        .rounded_md()
                        .bg(rgb(palette.control)),
                )
            });

        header
            .child(
                div()
                    .absolute()
                    .left(unit(INSET))
                    .bottom(unit(BOTTOM))
                    .flex()
                    .flex_col()
                    .items_start()
                    .child(name)
                    .child(listeners)
                    .child(
                        div()
                            .mt(unit(ACTIONS_GAP))
                            .h(unit(ACTIONS))
                            .children(self.play_actions(palette, cx)),
                    ),
            )
            .into_any_element()
    }

    /// The photo, the blurred strip that carries it to the left edge, the wash
    /// the words stand on and the fade into the page, all as one layer.
    fn hero_picture(
        &self,
        palette: CadencePalette,
        place: Place,
        rem: Pixels,
        cx: &App,
    ) -> Option<AnyElement> {
        let Place {
            width,
            height,
            header,
            lead,
            page,
        } = place;
        // Under the sidebar and the toolbar too.
        let behind = palette.no_frame();
        let Picture { url, banner } = self.hero.picture.clone()?;
        let fade = self.hero.fade(cx);
        if fade <= 0. {
            return None;
        }
        let aspect = self.hero.aspect.max(0.1);
        let pad = self.hero.pad;
        // Pictures are drawn a little past the card's edge, so that a
        // stretched one's outermost pixels do not show as a line.
        let bleed = px(6.);
        // A banner covers the card, cropped evenly at the sides and mostly from
        // the bottom, where the page fades in over it. A square photo stands at
        // the right. Either always fills the layer, past its top edge.
        let widest = if banner {
            width + bleed * 2.
        } else {
            // A queue beside the page stands over the photo as well.
            (page * 0.66).min(header * 1.75) + (width - lead - page)
        };
        let photo_width = widest.max((height + bleed) / aspect);
        let photo_height = photo_width * aspect;
        let spare = width - photo_width;
        // Wider than the card, it is cropped evenly; else it stands at the right.
        let left = if spare < px(0.) {
            // Evenly about the page, as far as it still covers the window.
            (spare / 2. + (lead - (width - lead - page)) / 2.).clamp(spare, px(0.))
        } else {
            spare
        };
        let above = if banner {
            (photo_height - height) * 0.25
        } else {
            (photo_height * 0.2).min(photo_height - height)
        };
        let top = -above.max(bleed);
        // The wash is stronger and wider where the words have less to stand on:
        // a narrow card, where the photo passes under them, or a banner too
        // close to the words' own colour.
        let strong = if banner {
            page < Rems(40.).to_pixels(rem) || self.hero.heavy
        } else {
            left - lead < page * 0.3
        };

        let part = |take_photo: bool| {
            let cache = self.image_cache.clone();
            let url = url.clone();
            img(move |window: &mut Window, cx: &mut App| {
                cache.update(cx, |cache, cx| {
                    if banner {
                        return cache.artist_picture(&url, window, cx);
                    }
                    cache
                        .artist_hero(&url, window, cx)
                        .map(|art| art.map(|art| if take_photo { art.photo } else { art.side }))
                })
            })
            .absolute()
            .top(top)
            .h(photo_height)
            .object_fit(ObjectFit::Fill)
        };
        let wash = self.hero.wash.as_ref().map(|(_, wash)| {
            // A banner fills the card, so its wash stays nearer the words and
            // leaves more of the picture clear.
            let (across, strength) = match (strong, banner) {
                (true, _) => (lead + page * 0.85, 1.),
                (false, true) => (lead + page * 0.52, 0.85),
                (false, false) => (lead + page * 0.62, 1.),
            };
            let wash = || {
                img(ImageSource::Render(wash.clone()))
                    .absolute()
                    .left(-bleed)
                    .top(-bleed)
                    .w((across + bleed) * crate::app::artist_art::WASH_TAIL)
                    .h(height + bleed)
                    .object_fit(ObjectFit::Fill)
                    .opacity(strength)
            };
            div()
                .absolute()
                .inset_0()
                .child(wash())
                .when(strong, |layer| layer.child(wash()))
        });
        Some(
            div()
                .id("artist-backdrop")
                .test_support()
                .absolute()
                .top_0()
                .left_0()
                .w(width)
                .h(height)
                .overflow_hidden()
                .opacity(fade)
                .when(!banner && left > px(0.), |layer| {
                    // It reaches under the photo, so no seam opens between them.
                    let span = left + bleed + px(2.);
                    let over = span * crate::app::artist_art::SIDE_OVER;
                    layer.child(part(false).left(-bleed - over).w(span + over * 2.))
                })
                .child(
                    div()
                        .id("artist-hero-photo")
                        .test_support()
                        .absolute()
                        .left(left)
                        .top_0()
                        .w(photo_width)
                        .h_full()
                        // The photo's padding is cut off at its sides.
                        .overflow_hidden()
                        .child(
                            part(true)
                                .left(-photo_width * pad)
                                .w(photo_width * (1. + pad * 2.)),
                        ),
                )
                .children(wash)
                // No frame's sidebar and toolbar stand on it, so it turns
                // towards the page's colour under them.
                .when(behind, |layer| {
                    let veil = |degrees: f32, strength: f32| {
                        let page = rgb(palette.surface);
                        div()
                            .absolute()
                            .top_0()
                            .left_0()
                            .bg(gpui_kit::linear_gradient(
                                degrees,
                                gpui_kit::linear_color_stop(page.opacity(strength), 0.),
                                gpui_kit::linear_color_stop(page.opacity(0.), 1.),
                            ))
                    };
                    layer.child(veil(90., 0.8).bottom_0().w(lead * 1.7)).child(
                        veil(180., 0.6 + 0.35 * self.hero.top_against)
                            .right_0()
                            .h(Rems(9. + 3. * self.hero.top_against).to_pixels(rem)),
                    )
                })
                // Apple's row stands on the picture, so its top is dimmed.
                .when(palette.apple(), |layer| {
                    layer.child(
                        div()
                            .absolute()
                            .top_0()
                            .left_0()
                            .right_0()
                            .h(apple::rems(120.))
                            .bg(gpui_kit::linear_gradient(
                                180.,
                                gpui_kit::linear_color_stop(rgb(0x000000).opacity(0.42), 0.),
                                gpui_kit::linear_color_stop(rgb(0x000000).opacity(0.), 1.),
                            )),
                    )
                })
                .child(
                    div()
                        .absolute()
                        .left_0()
                        .right_0()
                        .top(height * if palette.apple() { 0.7 } else { 0.42 })
                        .bottom_0()
                        .bg(gpui_kit::linear_gradient(
                            180.,
                            gpui_kit::linear_color_stop(rgb(palette.surface).opacity(0.), 0.),
                            gpui_kit::linear_color_stop(rgb(palette.surface), 0.948),
                        )),
                )
                // An unrounded fill over the last pixels, which the gradient
                // can leave a shade off.
                .child(
                    div()
                        .absolute()
                        .left_0()
                        .right_0()
                        .bottom_0()
                        .h(px(2.))
                        .bg(rgb(palette.surface)),
                )
                .into_any_element(),
        )
    }

    /// Asks for the picture and says what is known of it, before the window is
    /// drawn in its colour.
    pub(in crate::app) fn window_sight(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> PictureSight {
        self.prepare_hero(window, cx);
        if self.hero.ready_at.is_some() {
            return PictureSight::Shown(self.hero.colour);
        }
        let coming = if self.artist.is_none() {
            self.error.is_none()
        } else {
            self.listeners_request.is_some()
                || (self.wanted_picture().is_some() && !self.hero.failed)
        };
        if coming {
            PictureSight::Coming
        } else {
            PictureSight::Missing
        }
    }

    /// The picture across No frame's window, at the height the page is scrolled
    /// to. `lead` is where the page starts.
    pub(in crate::app) fn window_picture(
        &self,
        palette: CadencePalette,
        lead: Pixels,
        window: &Window,
        cx: &App,
    ) -> Option<WindowPicture> {
        if self.releases.show_all && self.releases.shelves.is_some() {
            return None;
        }
        let rem = window.rem_size();
        let unit = |value: Rems| value.to_pixels(rem);
        let top = self.content_state.logical_scroll_top();
        if top.item_ix > 0 {
            return None;
        }
        // The header starts under the toolbar, and the picture above it.
        let header = self.hero.height.max(unit(Rems(HEIGHT))) + unit(tokens::TOOLBAR_HEIGHT);
        let height = header + unit(Rems(RUNS_ON));
        let bottom = height - top.offset_in_item;
        if bottom <= px(0.) {
            return None;
        }
        let place = Place {
            width: window.viewport_size().width,
            height,
            header,
            lead,
            page: self.hero_width(window),
        };
        Some(WindowPicture {
            layer: div()
                .absolute()
                .top(-top.offset_in_item)
                .left_0()
                .child(self.hero_picture(palette, place, rem, cx)?)
                .into_any_element(),
            bottom,
            fade: self.hero.fade(cx),
        })
    }

    /// Play and Shuffle. Held in place but off while the songs load; gone when
    /// there are none.
    fn play_actions(&self, palette: CadencePalette, cx: &mut Context<Self>) -> Option<AnyElement> {
        let loading = self.tracks.is_empty() && !self.loaded;
        if self.tracks.is_empty() && !loading {
            return None;
        }
        let play = components::PlayAction {
            id: "artist-play",
            label: "Play popular songs",
            shuffle: false,
            loading,
        };
        let shuffle = components::PlayAction {
            id: "artist-shuffle",
            label: "Shuffle popular songs",
            shuffle: true,
            loading,
        };
        Some(
            components::play_actions(loading)
                .child(
                    play.button(
                        palette,
                        cx.listener(|this, _, _, cx| this.play_popular(false, cx)),
                    )
                    .test_support(),
                )
                .child(
                    shuffle
                        .button(
                            palette,
                            cx.listener(|this, _, _, cx| this.play_popular(true, cx)),
                        )
                        .test_support(),
                )
                .into_any_element(),
        )
    }

    /// Plays the artist's popular songs, all that loaded and not only the rows
    /// showing: from the first, or shuffled from a random one.
    fn play_popular(&mut self, shuffled: bool, cx: &mut Context<Self>) {
        if self.tracks.is_empty() {
            return;
        }
        let mut tracks = self.tracks.to_vec();
        services::AppServices::player(cx).update(cx, |player, cx| {
            if shuffled {
                player.shuffle_list(&mut tracks, cx);
            }
            player.play_context(tracks, 0, cx);
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every letter half as wide as the type is tall.
    fn wide(text: &str, size: f32) -> f32 {
        text.chars().count() as f32 * size * 0.55
    }

    #[test]
    fn a_name_steps_down_until_no_word_breaks_and_two_lines_hold_it() {
        let fit = |name: &str| fit_name(name, wide, 430.);
        assert_eq!(fit("glaive"), (96., vec!["glaive".into()]));
        // Ten letters that are too wide for one large line step down.
        assert_eq!(fit("The Weeknd"), (72., vec!["The Weeknd".into()]));
        assert_eq!(
            fit("Pierce The Veil"),
            (72., vec!["Pierce The".into(), "Veil".into()])
        );
        // One long word is set smaller, not broken.
        assert_eq!(fit("Sweetnighters"), (56., vec!["Sweetnighters".into()]));
        let (size, lines) = fit("Godspeed You Black Emperor And The Silver Mountain");
        assert_eq!(size, 56.);
        assert_eq!(lines.len(), 2);
        assert!(lines[1].ends_with("Mountain"), "{lines:?}");
        assert_eq!(fit("").1, Vec::<String>::new());
    }
}
