//! No frame: New without its frame. One colour, taken from the page's own
//! picture or from the song playing, fills the whole window, and the sidebar,
//! the page and the player all sit on it.
//!
//! [`CadencePalette::new_look`] holds here too, so No frame has New's layout,
//! buttons and menus. This file is what differs: the window's colour, the
//! pictures behind it, and how one page's colour crosses over to the next.

use super::artist_art::{Tint, from_oklch, mix, oklch, tinted_palette};
use super::*;
use gpui_kit::{ImageSource, ObjectFit, RenderImage};
use image::{Rgba, RgbaImage, imageops};
use std::collections::VecDeque;
use std::time::Instant;

// --- Palettes ----------------------------------------------------------------

/// No frame's roles before the window has a colour. The page and what was the
/// frame are one.
pub(super) const DARK: CadencePalette = CadencePalette {
    style: ThemeStyle::NoFrame,
    canvas: new_look::DARK.surface,
    ..new_look::DARK
};

pub(super) const LIGHT: CadencePalette = CadencePalette {
    style: ThemeStyle::NoFrame,
    canvas: new_look::LIGHT.canvas,
    surface: new_look::LIGHT.canvas,
    ..new_look::LIGHT
};

/// The colour of the window: `wash` at its top, `page` from its middle down
/// and `deep` at its foot.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Ground {
    pub wash: u32,
    pub page: u32,
    pub deep: u32,
}

impl Ground {
    /// The window without a colour: nothing is playing, or the listener turned
    /// cover colours off.
    pub(super) fn plain(dark: bool) -> Self {
        if dark {
            Self {
                wash: 0x2B2B2E,
                page: 0x1F1F21,
                deep: 0x161618,
            }
        } else {
            Self {
                wash: 0xE3E0DB,
                page: 0xEEECE8,
                deep: 0xE6E3DE,
            }
        }
    }

    /// The window in the hue of `colour`.
    pub(super) fn of(colour: u32, dark: bool) -> Self {
        let Tint { page, wash } = artist_art::tint(colour, dark);
        let (_, chroma, hue) = oklch(page);
        let (lightness, share) = if dark { (0.215, 0.79) } else { (0.915, 1.) };
        Self {
            wash,
            page,
            deep: from_oklch(lightness, chroma * share, hue),
        }
    }

    /// The same, in the one tone an artist's picture fades into at whatever
    /// height it ends.
    fn level(self) -> Self {
        Self {
            wash: self.page,
            ..self
        }
    }

    fn towards(self, to: Self, amount: f32) -> Self {
        Self {
            wash: mix(self.wash, to.wash, amount),
            page: mix(self.page, to.page, amount),
            deep: mix(self.deep, to.deep, amount),
        }
    }

    /// The colour `share` of the way down the window.
    pub(super) fn at(self, share: f32) -> u32 {
        if share < SPLIT {
            mix(self.wash, self.page, (share / SPLIT).max(0.))
        } else {
            mix(
                self.page,
                self.deep,
                ((share - SPLIT) / (1. - SPLIT)).min(1.),
            )
        }
    }
}

/// `base` on a window of `ground`: words and fills are mixed from the ground,
/// so they keep their contrast on any hue.
pub(super) fn palette(base: CadencePalette, ground: Ground) -> CadencePalette {
    let Ground { wash, page, .. } = ground;
    let tinted = tinted_palette(base, Tint { page, wash }, 1.);
    // Fills stand on any height of the window, so they are lifted from between
    // its two upper tones: from the page's alone they would sink at the top.
    let middle = mix(page, wash, 0.5);
    let lift = |amount: f32| mix(middle, 0xFFFFFF, amount);
    let fills = if base.dark {
        CadencePalette {
            card: lift(0.09),
            card_hover: lift(0.15),
            control: lift(0.12),
            control_hover: lift(0.18),
            surface_hover: lift(0.07),
            ..tinted
        }
    } else {
        CadencePalette {
            card: lift(0.55),
            card_hover: lift(0.8),
            ..tinted
        }
    };
    // The grey the listener starts with would stand out as blue on most
    // grounds; a colour they chose is left as it is.
    let selection = if base.selection == crate::storage::SelectionColor::Graphite.fill(base.dark) {
        fills.control_hover
    } else {
        base.selection
    };
    CadencePalette {
        selection,
        canvas: page,
        lyrics_backdrop: if base.dark {
            mix(page, 0x000000, 0.22)
        } else {
            mix(page, 0xFFFFFF, 0.55)
        },
        ..fills
    }
}

// --- What a cover gives the window -------------------------------------------

/// The glow is as large as the design's: this much of the window, from its top
/// right corner.
const GLOW_ACROSS: f32 = 0.8;
const GLOW_DOWN: f32 = 0.575;
/// The glow's picture, and the room round it: GPUI's atlas can sample a
/// stretched picture's last pixels together with its neighbour's, so its edges
/// are drawn past the window's, or are clear.
const GLOW_WIDTH: u32 = 160;
const GLOW_HEIGHT: u32 = 84;
const GLOW_PAD: u32 = 8;
const GLOW_BLUR: f32 = 15.;
/// The brightest a dark window's glow may be, and the darkest a light one's,
/// so that words over it still read.
const GLOW_LIGHTEST: f32 = 0.56;
const GLOW_DARKEST: f32 = 0.86;

/// One cover, read for the window: its colour and its blurred picture.
pub(super) struct Look {
    pub colour: Option<u32>,
    glow: Arc<RenderImage>,
}

/// What is known of a cover so far.
pub(super) enum Sight {
    /// It is still loading.
    Coming,
    /// It cannot be had.
    Missing,
    Seen(Arc<Look>),
}

/// The covers read last. Few: a page and the song playing are in use, and the
/// ones they cross over from.
#[derive(Default)]
struct Looks {
    kept: VecDeque<(String, bool, Option<Arc<Look>>)>,
    reading: Vec<(String, bool)>,
}

const LOOKS_KEPT: usize = 8;

impl gpui_kit::Global for Looks {}

/// Reads the cover at `url`, once. Its work is done off the main thread, and
/// the windows are drawn again when it is ready.
pub(super) fn look(url: &str, dark: bool, window: &mut Window, cx: &mut App) -> Sight {
    let looks = cx.default_global::<Looks>();
    if let Some(index) = looks
        .kept
        .iter()
        .position(|(kept, for_dark, _)| kept == url && *for_dark == dark)
    {
        // The one used last goes to the back.
        let entry = looks.kept.remove(index).expect("found above");
        let seen = entry.2.clone();
        looks.kept.push_back(entry);
        return seen.map_or(Sight::Missing, Sight::Seen);
    }
    let key = (url.to_owned(), dark);
    if looks.reading.contains(&key) {
        return Sight::Coming;
    }
    let cover = services::AppServices::image_cache(cx).update(cx, |cache, cx| {
        let resource = gpui_kit::Resource::Uri(url.to_owned().into());
        cache.load_sized(&resource, GLOW_WIDTH, window, cx)
    });
    let cover = match cover {
        None => return Sight::Coming,
        // The cache tries again after a while, and then this does.
        Some(Err(_)) => return Sight::Missing,
        Some(Ok(cover)) => cover,
    };
    cx.global_mut::<Looks>().reading.push(key.clone());
    let read = cx
        .background_executor()
        .spawn(async move { read_cover(&cover, dark) });
    cx.spawn(async move |cx| {
        let look = read.await.map(Arc::new);
        cx.update(|cx| {
            let looks = cx.global_mut::<Looks>();
            looks.reading.retain(|reading| *reading != key);
            looks.kept.push_back((key.0, key.1, look));
            let dropped = if looks.kept.len() > LOOKS_KEPT {
                looks.kept.pop_front().and_then(|(_, _, look)| look)
            } else {
                None
            };
            if let Some(look) = dropped {
                cx.drop_image(look.glow.clone(), None);
            }
            cx.refresh_windows();
        });
    })
    .detach();
    Sight::Coming
}

/// The palette of a small window that shows one cover, as the mini player.
pub(super) fn cover_palette(
    palette: CadencePalette,
    cover: Option<&str>,
    window: &mut Window,
    cx: &mut App,
) -> CadencePalette {
    let dark = palette.dark;
    let base = if dark { DARK } else { LIGHT };
    let base = CadencePalette {
        selection: palette.selection,
        ..base
    };
    let colours = services::AppServices::preferences(cx).cover_gradient;
    let ground = match cover
        .filter(|_| colours)
        .map(|url| look(url, dark, window, cx))
    {
        Some(Sight::Seen(look)) => seen_ground(&look, dark),
        // The window's own colour, until this cover's is known.
        Some(Sight::Coming) => return palette,
        _ => Ground::plain(dark),
    };
    self::palette(base, ground)
}

/// A cover without a colour, black or near it, gives a grey window.
fn seen_ground(look: &Look, dark: bool) -> Ground {
    Ground::of(look.colour.unwrap_or(0x808080), dark)
}

fn read_cover(cover: &RenderImage, dark: bool) -> Option<Look> {
    let size = cover.size(0);
    let pixels = image::ImageBuffer::<Rgba<u8>, &[u8]>::from_raw(
        u32::try_from(size.width.0).ok()?,
        u32::try_from(size.height.0).ok()?,
        cover.as_bytes(0)?,
    )?;
    if pixels.width() == 0 || pixels.height() == 0 {
        return None;
    }
    let small = imageops::resize(
        &pixels,
        GLOW_WIDTH,
        GLOW_WIDTH,
        imageops::FilterType::Triangle,
    );
    Some(Look {
        colour: main_hue(&small).or_else(|| image_cache::dominant_colour(cover)),
        glow: Arc::new(RenderImage::new([image::Frame::new(glow(&small, dark))])),
    })
}

/// The colour of the hue most of `cover` is made of. A single shade can win by
/// being flat, as yellow lettering does on a red photo; a colour that fills the
/// window has to be the one the cover is remembered by. Strong colours count
/// for more. `None` for a cover with next to no colour. Blue first, as GPUI
/// holds pictures.
fn main_hue(cover: &RgbaImage) -> Option<u32> {
    const HUES: usize = 18;
    const SKIP: usize = 7;
    let mut hues = [[0_f32; 4]; HUES];
    for pixel in cover.pixels().step_by(SKIP) {
        let [b, g, r, a] = pixel.0;
        let (most, least) = (r.max(g).max(b), r.min(g).min(b));
        // Near black and grey carry no colour.
        if a < 128 || most < 46 || u32::from(most - least) * 5 < u32::from(most) {
            continue;
        }
        let colour = u32::from(r) << 16 | u32::from(g) << 8 | u32::from(b);
        let (_, chroma, hue) = oklch(colour);
        let turn = hue.rem_euclid(std::f32::consts::TAU) / std::f32::consts::TAU;
        let group = &mut hues[((turn * HUES as f32) as usize).min(HUES - 1)];
        group[0] += chroma;
        for (sum, channel) in group[1..].iter_mut().zip([r, g, b]) {
            *sum += f32::from(channel) * chroma;
        }
    }
    let samples = (cover.width() * cover.height()) as f32 / SKIP as f32;
    if hues.iter().map(|group| group[0]).sum::<f32>() < samples * 0.005 {
        return None;
    }
    let [weight, r, g, b] = hues
        .into_iter()
        .max_by(|a, b| a[0].total_cmp(&b[0]))
        .expect("there are hues");
    let channel = |sum: f32| (sum / weight).round() as u32;
    Some(channel(r) << 16 | channel(g) << 8 | channel(b))
}

/// `cover` blurred past recognising, strongest in the top right corner and
/// clear at its left and foot.
fn glow(cover: &RgbaImage, dark: bool) -> RgbaImage {
    let blurred = imageops::blur(cover, GLOW_BLUR);
    let skipped = (blurred.height() - GLOW_HEIGHT) / 2;
    RgbaImage::from_fn(
        GLOW_WIDTH + GLOW_PAD * 2,
        GLOW_HEIGHT + GLOW_PAD * 2,
        |x, y| {
            // The pad at the top and right repeats the edge; at the left and
            // the foot it is clear.
            let across = x.saturating_sub(GLOW_PAD).min(GLOW_WIDTH - 1);
            let down = y.saturating_sub(GLOW_PAD).min(GLOW_HEIGHT - 1);
            let [b, g, r, _] = blurred.get_pixel(across, down + skipped).0;
            let [b, g, r] = calm([b, g, r], dark);
            let right = (across as f32 / (GLOW_WIDTH - 1) as f32 / 0.75).min(1.);
            let up = 1. - down as f32 / (GLOW_HEIGHT - 1) as f32;
            Rgba([b, g, r, (right * up * 255.).round() as u8])
        },
    )
}

/// `bgr` no brighter than words over it can bear, or no darker on a light
/// window.
fn calm(bgr: [u8; 3], dark: bool) -> [u8; 3] {
    let [b, g, r] = bgr.map(u32::from);
    let (lightness, chroma, hue) = oklch(r << 16 | g << 8 | b);
    let held = if dark {
        lightness.min(GLOW_LIGHTEST)
    } else {
        lightness.max(GLOW_DARKEST)
    };
    if held == lightness {
        return bgr;
    }
    let [_, r, g, b] = from_oklch(held, chroma, hue).to_be_bytes();
    [b, g, r]
}

// --- The window's colour, crossing over --------------------------------------

/// How strong a page's own cover glows, and the playing song's on a page that
/// has none.
pub(super) const COVER_GLOW: f32 = 0.62;
pub(super) const SONG_GLOW: f32 = 0.5;

/// How long one page's colour takes to become the next one's.
const FADE: Duration = Duration::from_millis(240);

#[derive(Clone)]
struct Glow {
    look: Arc<Look>,
    strength: f32,
}

/// What a page wants the window to look like.
#[derive(Clone)]
pub(super) struct Scene {
    ground: Ground,
    glow: Option<Glow>,
}

impl Scene {
    pub(super) fn plain(dark: bool) -> Self {
        Self {
            ground: Ground::plain(dark),
            glow: None,
        }
    }

    /// An artist's page: the picture's own colour, or none, under the picture.
    pub(super) fn artist(colour: Option<u32>, dark: bool) -> Self {
        let ground = colour.map_or(Ground::plain(dark), |colour| Ground::of(colour, dark));
        Self {
            ground: ground.level(),
            glow: None,
        }
    }

    /// A cover's colour, with the cover itself glowing at `strength` in the
    /// corner.
    pub(super) fn cover(look: Arc<Look>, strength: f32, dark: bool) -> Self {
        Self {
            ground: seen_ground(&look, dark),
            glow: (strength > 0.).then_some(Glow { look, strength }),
        }
    }

    fn same(&self, other: &Self) -> bool {
        self.ground == other.ground
            && match (&self.glow, &other.glow) {
                (None, None) => true,
                (Some(a), Some(b)) => a.strength == b.strength && Arc::ptr_eq(&a.look, &b.look),
                _ => false,
            }
    }
}

/// The window's colour as it is now, on its way from one page's to the next.
#[derive(Default)]
pub(super) struct WindowColour {
    from: Option<Scene>,
    to: Option<Scene>,
    dark: bool,
    since: Option<Instant>,
}

impl WindowColour {
    /// Heads for `target`, or stays with what it has while the next page's
    /// picture is on its way. Says whether another frame is wanted.
    pub(super) fn step(
        &mut self,
        target: Option<Scene>,
        dark: bool,
        reduce_motion: bool,
        now: Instant,
    ) -> bool {
        // Nothing to cross over from, or the other appearance's words.
        if self.to.is_none() || self.dark != dark {
            self.from = None;
            self.to = Some(target.unwrap_or_else(|| Scene::plain(dark)));
            self.dark = dark;
            self.since = None;
            return false;
        }
        if let Some(target) = target
            && !self.to.as_ref().is_some_and(|to| to.same(&target))
        {
            let ground = self.ground(now);
            // Of two glows on their way, the stronger one carries on.
            let glow = self
                .glows(now)
                .into_iter()
                .max_by(|a, b| a.strength.total_cmp(&b.strength));
            self.from = Some(Scene { ground, glow });
            self.to = Some(target);
            self.since = (!reduce_motion).then_some(now);
        }
        if self
            .since
            .is_some_and(|since| now.saturating_duration_since(since) >= FADE)
        {
            self.since = None;
        }
        if self.since.is_none() {
            self.from = None;
        }
        self.since.is_some()
    }

    fn amount(&self, now: Instant) -> f32 {
        self.since.map_or(1., |since| {
            let share = now.saturating_duration_since(since).as_secs_f32() / FADE.as_secs_f32();
            ease_out_quint()(share.clamp(0., 1.))
        })
    }

    pub(super) fn ground(&self, now: Instant) -> Ground {
        let to = self
            .to
            .as_ref()
            .map_or(Ground::plain(self.dark), |scene| scene.ground);
        match &self.from {
            Some(from) => from.ground.towards(to, self.amount(now)),
            None => to,
        }
    }

    fn glows(&self, now: Instant) -> Vec<Glow> {
        let amount = self.amount(now);
        let part = |scene: &Option<Scene>, share: f32| {
            let glow = scene.as_ref()?.glow.clone()?;
            Some(Glow {
                strength: glow.strength * share,
                ..glow
            })
        };
        [part(&self.from, 1. - amount), part(&self.to, amount)]
            .into_iter()
            .flatten()
            .collect()
    }

    /// The window's colour and glow, behind everything in it. `split` is how
    /// far down its last tone starts, for a page whose picture reaches further
    /// than the middle.
    pub(super) fn backdrop(&self, split: f32, window: &Window, now: Instant) -> Div {
        let ground = self.ground(now);
        let split = split.clamp(SPLIT, 1.);
        let part = |from: u32, to: u32| {
            div()
                .absolute()
                .left_0()
                .right_0()
                .bg(gpui_kit::linear_gradient(
                    180.,
                    gpui_kit::linear_color_stop(rgb(from), 0.),
                    gpui_kit::linear_color_stop(rgb(to), 1.),
                ))
        };
        let viewport = window.viewport_size();
        let glow = |glow: Glow| {
            let (width, height) = (viewport.width * GLOW_ACROSS, viewport.height * GLOW_DOWN);
            let over = GLOW_PAD as f32;
            let (side, above) = (
                width * (over / GLOW_WIDTH as f32),
                height * (over / GLOW_HEIGHT as f32),
            );
            // A stretched picture's outermost pixels are blended with whatever
            // lies beside it in GPUI's atlas, clear or not, which showed as a
            // line down the window. So the pad is cut off, never drawn.
            div()
                .absolute()
                .right_0()
                .top_0()
                .w(width)
                .h(height)
                .overflow_hidden()
                .child(
                    img(ImageSource::Render(glow.look.glow.clone()))
                        .absolute()
                        .right(-side)
                        .top(-above)
                        .w(width + side * 2.)
                        .h(height + above * 2.)
                        .object_fit(ObjectFit::Fill)
                        .opacity(glow.strength),
                )
        };
        div()
            .absolute()
            .inset_0()
            .overflow_hidden()
            .bg(rgb(ground.page))
            .child(part(ground.wash, ground.page).top_0().h(relative(split)))
            .when(split < 1., |ground_layer| {
                ground_layer.child(
                    part(ground.page, ground.deep)
                        .top(relative(split))
                        .bottom_0(),
                )
            })
            .children(self.glows(now).into_iter().map(glow))
    }
}

/// The colour of the miniature in Settings.
pub(super) const SAMPLE_COLOUR: u32 = 0xB0344A;

/// How far down the window its upper gradient ends.
const SPLIT: f32 = 0.46;

/// Whether a cover and the words beside it have to be small: the narrowest
/// windows, and large type in a middling one.
pub(super) fn is_tight(window: &Window) -> bool {
    window.viewport_size().width < window.rem_size() * 50.
}

/// A panel standing on the window's colour, or over an artist's picture: a
/// veil, dense enough for words over the picture.
pub(super) fn panel(palette: CadencePalette) -> gpui_kit::Rgba {
    rgb(palette.lyrics_backdrop).opacity(0.72)
}

/// The same panel over the page, which it has to hide.
pub(super) fn drawer<E: Styled>(drawer: E, palette: CadencePalette) -> E {
    drawer
        .rounded(px(new_look::CARD_RADIUS))
        .bg(rgb(palette.lyrics_backdrop))
        .shadow_lg()
}

/// The brand's rings without the black tile of the app's icon, which would be a
/// hole in the window's colour.
pub(super) fn brand_mark(palette: CadencePalette, size: Rems) -> Div {
    let ink = rgb(palette.text_primary);
    let circle = |width: f32| {
        let side = size * width;
        div()
            .absolute()
            .left((size - side) * 0.5)
            .top((size - side) * 0.5)
            .size(side)
            .rounded_full()
    };
    // The icon's own measures, as shares of its side.
    let ring = |width: f32, strength: f32| {
        circle(width)
            .border(size * 0.045)
            .border_color(ink.opacity(strength))
    };
    div()
        .relative()
        .size(size)
        .flex_none()
        .child(ring(0.691, 0.3))
        .child(ring(0.504, 0.55))
        .child(ring(0.314, 0.85))
        .child(circle(0.109).bg(ink))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn linear(channel: u32) -> f32 {
        let value = (channel & 0xff) as f32 / 255.;
        if value <= 0.04045 {
            value / 12.92
        } else {
            ((value + 0.055) / 1.055).powf(2.4)
        }
    }

    fn contrast(a: u32, b: u32) -> f32 {
        let luminance = |colour: u32| {
            0.2126 * linear(colour >> 16) + 0.7152 * linear(colour >> 8) + 0.0722 * linear(colour)
        };
        let (a, b) = (luminance(a), luminance(b));
        (a.max(b) + 0.05) / (a.min(b) + 0.05)
    }

    /// Every hue at several strengths and lightnesses, and the extremes.
    fn colours() -> Vec<u32> {
        let mut colours = vec![0xFFFFFF, 0x000000, 0x808080, 0xFFFF00, 0xFF0000, 0x0000FF];
        for step in 0..36 {
            let hue = step as f32 / 36. * std::f32::consts::TAU;
            for lightness in [0.3, 0.6, 0.9] {
                colours.push(from_oklch(lightness, 0.3, hue));
            }
        }
        colours
    }

    /// A cover, blue first, from `(r, g, b)` for each `(x, y)` of 160.
    fn cover(colour: impl Fn(u32, u32) -> (u8, u8, u8)) -> RenderImage {
        RenderImage::new([image::Frame::new(RgbaImage::from_fn(160, 160, |x, y| {
            let (r, g, b) = colour(x, y);
            Rgba([b, g, r, 255])
        }))])
    }

    #[test]
    fn words_read_on_every_part_of_the_window_in_any_colour() {
        for dark in [true, false] {
            let base = if dark { DARK } else { LIGHT };
            for ground in colours()
                .into_iter()
                .map(|colour| Ground::of(colour, dark))
                .chain([Ground::plain(dark)])
            {
                let palette = palette(base, ground);
                for under in [
                    ground.wash,
                    ground.page,
                    ground.deep,
                    palette.card,
                    palette.surface_hover,
                    palette.lyrics_backdrop,
                ] {
                    for (name, ink) in [
                        ("primary", palette.text_primary),
                        ("text", palette.text),
                        ("muted", palette.text_muted),
                    ] {
                        assert!(
                            contrast(ink, under) >= 4.5,
                            "{name} {ink:06x} on {under:06x}, dark {dark}: {ground:06x?}"
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn a_chosen_selection_colour_stays_and_the_plain_grey_joins_the_window() {
        use crate::storage::SelectionColor;
        let ground = Ground::of(0xD03030, true);
        let selected = |colour: SelectionColor| {
            let base = CadencePalette {
                selection: colour.fill(true),
                ..DARK
            };
            palette(base, ground).selection
        };
        for colour in SelectionColor::ALL {
            let kept = selected(colour) == colour.fill(true);
            assert_eq!(kept, colour != SelectionColor::Graphite, "{colour:?}");
        }
    }

    #[test]
    fn words_read_where_the_glow_is_strongest() {
        for dark in [true, false] {
            let base = if dark { DARK } else { LIGHT };
            for colour in colours() {
                let [_, r, g, b] = colour.to_be_bytes();
                let look = read_cover(&cover(|_, _| (r, g, b)), dark).expect("a look");
                let ground = seen_ground(&look, dark);
                let bytes = look.glow.as_bytes(0).expect("pixels");
                // The top right corner, at the strongest a page asks for.
                let at = (GLOW_WIDTH + GLOW_PAD * 2 - 1) as usize * 4;
                let glow = u32::from(bytes[at + 2]) << 16
                    | u32::from(bytes[at + 1]) << 8
                    | u32::from(bytes[at]);
                assert_eq!(bytes[at + 3], 255);
                let under = mix(ground.wash, glow, COVER_GLOW);
                let ink = palette(base, ground).text_primary;
                assert!(
                    contrast(ink, under) >= 4.5,
                    "{ink:06x} on {under:06x} for {colour:06x}, dark {dark}"
                );
            }
        }
    }

    #[test]
    fn a_window_takes_the_hue_a_cover_is_remembered_by() {
        // Yellow lettering in one flat shade over a red photo of many.
        let lettered = cover(|x, y| {
            if y < 40 {
                (240, 190, 10)
            } else {
                (120 + (x / 2) as u8, 10 + (y / 8) as u8, 30 + (x / 8) as u8)
            }
        });
        let colour = read_cover(&lettered, true).unwrap().colour.unwrap();
        let (r, g, b) = (colour >> 16, (colour >> 8) & 0xff, colour & 0xff);
        assert!(r > 120 && g < 60 && b < 80, "{colour:06x}");
        // Without colour there is a grey, and black has none to give.
        let grey = read_cover(&cover(|_, _| (120, 120, 120)), true).unwrap();
        assert_eq!(grey.colour, Some(0x787878));
        let black = read_cover(&cover(|_, _| (4, 4, 4)), true).unwrap();
        assert_eq!(black.colour, None);
        let page = seen_ground(&black, true).page;
        assert_eq!(page >> 16, page & 0xff, "{page:06x}");
    }

    #[test]
    fn the_glow_is_clear_at_its_left_and_foot() {
        let look = read_cover(&cover(|_, _| (200, 60, 60)), true).unwrap();
        let bytes = look.glow.as_bytes(0).expect("pixels");
        let (width, height) = (GLOW_WIDTH + GLOW_PAD * 2, GLOW_HEIGHT + GLOW_PAD * 2);
        let alpha = |x: u32, y: u32| bytes[((y * width + x) * 4 + 3) as usize];
        for y in 0..height {
            assert_eq!(alpha(0, y), 0);
        }
        for x in 0..width {
            assert_eq!(alpha(x, height - 1), 0);
        }
        assert_eq!(alpha(width - 1, 0), 255);
    }

    #[test]
    fn the_colour_crosses_over_and_waits_for_a_picture_on_its_way() {
        let start = Instant::now();
        let mut colour = WindowColour::default();
        let red = Scene::artist(Some(0xD03030), true);
        let blue = Scene::artist(Some(0x3050D0), true);
        // The first colour is simply there.
        assert!(!colour.step(Some(red.clone()), true, false, start));
        assert_eq!(colour.ground(start), red.ground);
        // The next page's picture is still loading: nothing changes.
        assert!(!colour.step(None, true, false, start));
        assert_eq!(colour.ground(start), red.ground);

        assert!(colour.step(Some(blue.clone()), true, false, start));
        assert_eq!(colour.ground(start), red.ground);
        let halfway = start + FADE / 4;
        assert!(colour.step(Some(blue.clone()), true, false, halfway));
        let between = colour.ground(halfway);
        assert!(between != red.ground && between != blue.ground);
        // Turning back part way starts from what is on screen.
        assert!(colour.step(Some(red.clone()), true, false, halfway));
        assert_eq!(colour.ground(halfway), between);
        let over = halfway + FADE;
        assert!(!colour.step(Some(red.clone()), true, false, over));
        assert_eq!(colour.ground(over), red.ground);

        // Reduced motion changes at once, and so does the other appearance.
        assert!(!colour.step(Some(blue.clone()), true, true, over));
        assert_eq!(colour.ground(over), blue.ground);
        let light = Scene::artist(Some(0x3050D0), false);
        assert!(!colour.step(Some(light.clone()), false, false, over));
        assert_eq!(colour.ground(over), light.ground);
    }
}
