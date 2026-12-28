//! The colour and the pictures New's artist page is made of. GPUI can neither
//! blur nor mask what it draws, so both are worked into small pictures, once
//! per artist and off the main thread.

use super::*;
use gpui_kit::RenderImage;
use image::{Rgba, RgbaImage, imageops};

/// The page's colour under one artist's photo.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Tint {
    /// The solid colour of the whole page.
    pub page: u32,
    /// The lighter tone washed behind the name.
    pub wash: u32,
}

/// Below this OKLCH chroma a colour is only a grey.
const GREY_CHROMA: f32 = 0.02;

/// The tint for a photo's main colour: its hue, at a lightness that words read
/// on whatever the photo is like.
pub(super) fn tint(colour: u32, dark: bool) -> Tint {
    let (_, chroma, hue) = oklch(colour);
    // Page and wash lightness, the most chroma, and how much of the wash's the
    // page carries.
    let (page, wash, most, share) = if dark {
        (0.28, 0.39, 0.09, 0.7)
    } else {
        (0.94, 0.91, 0.035, 1.)
    };
    let chroma = if chroma < GREY_CHROMA {
        0.
    } else {
        // Quieter than the photo, and short of the screen's strongest at this
        // lightness, which for a yellow would read as mustard.
        (chroma * 0.75)
            .min(most)
            .min(shown_chroma(wash, 0.4, hue) * if dark { 0.85 } else { 1. })
    };
    Tint {
        page: from_oklch(page, chroma * share, hue),
        wash: from_oklch(wash, chroma, hue),
    }
}

/// `palette` with its page taken to the tint, `amount` of the way: 0 leaves it
/// as it is, 1 is the tinted page. Words and fills are mixed from the page
/// towards white (black on a light page), so they keep their contrast on any
/// hue.
pub(super) fn tinted_palette(palette: CadencePalette, tint: Tint, amount: f32) -> CadencePalette {
    let amount = amount.clamp(0., 1.);
    if amount == 0. {
        return palette;
    }
    let page = tint.page;
    let ink = if palette.dark { 0xFFFFFF } else { 0x000000 };
    let on_page = |dark: f32, light: f32| mix(page, ink, if palette.dark { dark } else { light });
    let lerp = |from: u32, to: u32| mix(from, to, amount);
    CadencePalette {
        surface: lerp(palette.surface, page),
        surface_hover: lerp(palette.surface_hover, on_page(0.07, 0.04)),
        surface_raised: lerp(palette.surface_raised, on_page(0.12, 0.07)),
        control: lerp(palette.control, on_page(0.12, 0.07)),
        control_hover: lerp(palette.control_hover, on_page(0.18, 0.11)),
        card: lerp(palette.card, on_page(0.09, 0.05)),
        card_hover: lerp(palette.card_hover, on_page(0.15, 0.09)),
        border: lerp(palette.border, on_page(0.20, 0.13)),
        text: lerp(palette.text, on_page(0.90, 0.84)),
        text_muted: lerp(palette.text_muted, on_page(0.80, 0.70)),
        // Secondary buttons turn from graphite to a veil over the colour.
        tinted: amount >= 0.5,
        ..palette
    }
}

/// `from` moved `amount` of the way to `to`, channel by channel.
pub(super) fn mix(from: u32, to: u32, amount: f32) -> u32 {
    let channel = |shift: u32| {
        let a = ((from >> shift) & 0xff) as f32;
        let b = ((to >> shift) & 0xff) as f32;
        ((a + (b - a) * amount).round() as u32) << shift
    };
    channel(16) | channel(8) | channel(0)
}

fn linear(channel: u32) -> f32 {
    let value = (channel & 0xff) as f32 / 255.;
    if value <= 0.04045 {
        value / 12.92
    } else {
        ((value + 0.055) / 1.055).powf(2.4)
    }
}

/// Lightness, chroma and hue (radians) of `0xRRGGBB` in OKLab.
pub(super) fn oklch(colour: u32) -> (f32, f32, f32) {
    let (r, g, b) = (linear(colour >> 16), linear(colour >> 8), linear(colour));
    let l = (0.412_221_46 * r + 0.536_332_55 * g + 0.051_445_995 * b).cbrt();
    let m = (0.211_903_5 * r + 0.680_699_5 * g + 0.107_396_96 * b).cbrt();
    let s = (0.088_302_46 * r + 0.281_718_85 * g + 0.629_978_7 * b).cbrt();
    let lightness = 0.210_454_26 * l + 0.793_617_8 * m - 0.004_072_047 * s;
    let a = 1.977_998_5 * l - 2.428_592_2 * m + 0.450_593_7 * s;
    let b = 0.025_904_037 * l + 0.782_771_77 * m - 0.808_675_77 * s;
    (lightness, a.hypot(b), b.atan2(a))
}

/// Linear red, green and blue for an OKLab lightness, chroma and hue.
fn linear_rgb(lightness: f32, chroma: f32, hue: f32) -> [f32; 3] {
    let (a, b) = (chroma * hue.cos(), chroma * hue.sin());
    let l = (lightness + 0.396_337_78 * a + 0.215_803_76 * b).powi(3);
    let m = (lightness - 0.105_561_346 * a - 0.063_854_17 * b).powi(3);
    let s = (lightness - 0.089_484_18 * a - 1.291_485_5 * b).powi(3);
    [
        4.076_741_7 * l - 3.307_711_6 * m + 0.230_969_94 * s,
        -1.268_438 * l + 2.609_757_4 * m - 0.341_319_4 * s,
        -0.004_196_086 * l - 0.703_418_6 * m + 1.707_614_7 * s,
    ]
}

/// As much of `chroma` as a screen can show at that lightness and hue.
fn shown_chroma(lightness: f32, chroma: f32, hue: f32) -> f32 {
    let mut chroma = chroma;
    while chroma > 0.001
        && linear_rgb(lightness, chroma, hue)
            .iter()
            .any(|channel| !(-0.0005..=1.0005).contains(channel))
    {
        chroma -= 0.002;
    }
    chroma.max(0.)
}

/// The colour of that lightness and hue, with as much of the chroma as the
/// screen can show.
pub(super) fn from_oklch(lightness: f32, chroma: f32, hue: f32) -> u32 {
    let chroma = shown_chroma(lightness, chroma, hue);
    linear_rgb(lightness, chroma, hue)
        .iter()
        .fold(0, |colour, &value| {
            let value = value.clamp(0., 1.);
            let value = if value <= 0.003_130_8 {
                value * 12.92
            } else {
                1.055 * value.powf(1. / 2.4) - 0.055
            };
            (colour << 8) | (value * 255.).round() as u32
        })
}

/// The photo as the page draws it, its left edge softened, and the small
/// blurred strip that carries it on to the page's left edge. The photo has
/// [`PHOTO_PAD`] more columns at each side, which the page draws clipped away.
pub(super) struct HeroArt {
    pub photo: RgbaImage,
    pub side: RgbaImage,
}

/// The widths the design is drawn at: a photo 680 wide leaves this much of a
/// 1036 wide card to its left.
const DESIGN_PHOTO: f32 = 680.;
const DESIGN_GAP: f32 = 356.;
/// How wide the continuation is kept. It is blurred and stretched.
const SIDE_WIDTH: u32 = 160;
/// Columns repeating the strip's edges, drawn past where it is wanted: GPUI's
/// atlas can sample a stretched picture's last pixels together with its
/// neighbour's, which showed as a line beside the photo on a wide page.
const SIDE_PAD: u32 = 8;
/// Columns beside the photo, for the same reason as the strip's: at its left
/// what continues it, at its right its edge again. Its own first columns as the
/// picture's edge showed as a dark line down the join.
pub(super) const PHOTO_PAD: u32 = 8;
/// How far the padded strip is drawn past each end, as a share of the strip.
pub(super) const SIDE_OVER: f32 = SIDE_PAD as f32 / SIDE_WIDTH as f32;

/// The three blurs that ease in towards the left: how strong, and the design
/// positions, from the join, where each starts and where it is complete.
const BLURS: [(f32, f32, f32); 3] = [(5.3, 73., 10.), (24., 40., -20.), (73., 7., -87.)];

/// Makes the two pictures. The leftmost part of the photo is mirrored over the
/// gap beside it, then blurred more and more towards the left, so no line shows
/// where one turns into the other.
pub(super) fn hero_art(source: &RgbaImage) -> Option<HeroArt> {
    let (width, height) = source.dimensions();
    if width < 8 || height < 8 {
        return None;
    }
    // Source pixels per design pixel.
    let scale = width as f32 / DESIGN_PHOTO;
    let gap = ((DESIGN_GAP * scale).round() as u32).max(PHOTO_PAD);
    let strip = ((width as f32 * 0.12).round() as u32).max(1);
    let mirrored = imageops::flip_horizontal(&*imageops::crop_imm(source, 0, 0, strip, height));
    let mirrored = imageops::resize(&mirrored, gap, height, imageops::FilterType::Triangle);
    let mut canvas = RgbaImage::new(gap + width, height);
    imageops::replace(&mut canvas, &mirrored, 0, 0);
    imageops::replace(&mut canvas, source, i64::from(gap), 0);
    for (sigma, from, to) in BLURS {
        let sigma = sigma * scale;
        let from = gap as f32 + from * scale;
        let to = gap as f32 + to * scale;
        // Columns right of `from` are untouched, so only the rest is worked on,
        // with a margin for the blur to read from.
        let reach = ((from + sigma * 3.).ceil() as u32).clamp(1, canvas.width());
        let part = imageops::crop_imm(&canvas, 0, 0, reach, height).to_image();
        let blurred = soft_blur(&part, sigma);
        for x in 0..(from.ceil().max(0.) as u32).min(reach) {
            let amount = ((from - x as f32) / (from - to)).clamp(0., 1.);
            for y in 0..height {
                let under = canvas.get_pixel(x, y).0;
                let over = blurred.get_pixel(x, y).0;
                let blend = |channel: usize| {
                    let a = f32::from(under[channel]);
                    (a + (f32::from(over[channel]) - a) * amount).round() as u8
                };
                canvas.put_pixel(x, y, Rgba([blend(0), blend(1), blend(2), 255]));
            }
        }
    }
    let side = imageops::crop_imm(&canvas, 0, 0, gap, height).to_image();
    let side_height = ((u64::from(height) * u64::from(SIDE_WIDTH)) / u64::from(gap)).max(1) as u32;
    let side = imageops::resize(
        &side,
        SIDE_WIDTH,
        side_height,
        imageops::FilterType::Triangle,
    );
    let padded = RgbaImage::from_fn(SIDE_WIDTH + SIDE_PAD * 2, side_height, |x, y| {
        *side.get_pixel(x.saturating_sub(SIDE_PAD).min(SIDE_WIDTH - 1), y)
    });
    let photo = RgbaImage::from_fn(width + PHOTO_PAD * 2, height, |x, y| {
        *canvas.get_pixel((gap - PHOTO_PAD + x).min(gap + width - 1), y)
    });
    Some(HeroArt {
        photo,
        side: padded,
    })
}

/// A Gaussian blur, worked at a lower size when it is a wide one.
fn soft_blur(source: &RgbaImage, sigma: f32) -> RgbaImage {
    let shrink = (sigma / 4.).floor().max(1.);
    if shrink <= 1. {
        return imageops::blur(source, sigma);
    }
    let small = imageops::resize(
        source,
        ((source.width() as f32 / shrink) as u32).max(1),
        ((source.height() as f32 / shrink) as u32).max(1),
        imageops::FilterType::Triangle,
    );
    imageops::resize(
        &imageops::blur(&small, sigma / shrink),
        source.width(),
        source.height(),
        imageops::FilterType::Triangle,
    )
}

/// Relative luminances past which words need the stronger wash: white ones on
/// a lighter banner, black ones on a darker.
const BRIGHT: f32 = 0.45;
const DARK: f32 = 0.06;

/// Whether the part of a banner the words stand on would swallow them: in dark
/// mode, with a quarter of it or more near white or a vivid yellow; in light
/// mode, with half of it or more near black. The picture is blue first, as GPUI
/// holds it.
pub(super) fn words_need_more_wash(banner: &RenderImage, dark: bool) -> bool {
    // The left 40% of the picture, middle half of its height.
    let (against, of) = close_to_words(banner, (0, 40), (25, 75), dark);
    against * if dark { 4 } else { 2 } >= of
}

/// How much of a picture's top edge, 0 to 1, is too close to the colour of the
/// words and buttons No frame has there.
pub(super) fn top_against_words(picture: &RenderImage, dark: bool) -> f32 {
    let (against, of) = close_to_words(picture, (0, 100), (0, 20), dark);
    against as f32 / of.max(1) as f32
}

/// Samples the part of `picture` between two widths and two heights, in
/// percent: how many are too bright under light words, or too dark under dark
/// ones, and of how many.
fn close_to_words(
    picture: &RenderImage,
    (left, right): (usize, usize),
    (top, bottom): (usize, usize),
    dark: bool,
) -> (usize, usize) {
    let size = picture.size(0);
    let (width, height) = (size.width.0 as usize, size.height.0 as usize);
    let (across, down) = (24, 12);
    let of = across * down;
    let Some(bytes) = picture.as_bytes(0) else {
        return (0, of);
    };
    let against = (0..of)
        .filter(|sample| {
            let x =
                width * left / 100 + width * (right - left) * (sample % across) / (across * 100);
            let y = height * top / 100 + height * (bottom - top) * (sample / across) / (down * 100);
            let at = (y * width + x) * 4;
            bytes.get(at..at + 3).is_some_and(|bgr| {
                let channel = |at: usize| linear(u32::from(bgr[at]));
                let luminance = 0.2126 * channel(2) + 0.7152 * channel(1) + 0.0722 * channel(0);
                if dark {
                    luminance > BRIGHT
                } else {
                    luminance < DARK
                }
            })
        })
        .count();
    (against, of)
}

/// The wash's strength across it and down it, as the design draws it.
const WASH_ACROSS: [(f32, f32); 3] = [(0., 0.88), (0.45, 0.63), (1., 0.)];
const WASH_DOWN: [(f32, f32); 4] = [(0., 0.4), (0.5, 1.), (0.7, 1.), (1., 0.)];
const WASH_SIDE: u32 = 96;
const WASH_WIDTH: u32 = 256;
/// How many times wider the wash picture is than the part that carries colour.
/// The clear rest runs off the card: a stretched picture's last pixels can be
/// sampled together with its neighbour's in GPUI's atlas, which showed as a line
/// down the middle of a wide page.
pub(super) const WASH_TAIL: f32 = WASH_WIDTH as f32 / WASH_SIDE as f32;

fn along(stops: &[(f32, f32)], at: f32) -> f32 {
    let mut previous = stops[0];
    for &stop in stops {
        if at <= stop.0 {
            let span = (stop.0 - previous.0).max(f32::EPSILON);
            return previous.1 + (stop.1 - previous.1) * ((at - previous.0) / span).clamp(0., 1.);
        }
        previous = stop;
    }
    previous.1
}

/// The wash of `colour` over the header's left side, which the words stand on:
/// a small picture stretched to size, strongest at the left and behind the
/// name. It is [`WASH_TAIL`] times as wide as its colour reaches.
pub(super) fn wash(colour: u32) -> Arc<RenderImage> {
    let [_, r, g, b] = colour.to_be_bytes();
    let last = (WASH_SIDE - 1) as f32;
    let pixels = RgbaImage::from_fn(WASH_WIDTH, WASH_SIDE, |x, y| {
        let alpha =
            along(&WASH_ACROSS, x as f32 / last) * along(&WASH_DOWN, y as f32 / last) * 255.;
        // GPUI holds pictures as BGRA.
        Rgba([b, g, r, alpha.round() as u8])
    });
    Arc::new(RenderImage::new([image::Frame::new(pixels)]))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn luminance(colour: u32) -> f32 {
        0.2126 * linear(colour >> 16) + 0.7152 * linear(colour >> 8) + 0.0722 * linear(colour)
    }

    fn contrast(a: u32, b: u32) -> f32 {
        let (a, b) = (luminance(a), luminance(b));
        (a.max(b) + 0.05) / (a.min(b) + 0.05)
    }

    /// Every hue at several strengths and lightnesses, and the extremes.
    fn colours() -> Vec<u32> {
        let mut colours = vec![0xFFFFFF, 0x000000, 0x808080, 0xFFFF00, 0xFF0000, 0x0000FF];
        for step in 0..72 {
            let hue = step as f32 / 72. * std::f32::consts::TAU;
            for lightness in [0.3, 0.6, 0.9] {
                colours.push(from_oklch(lightness, 0.3, hue));
            }
        }
        colours
    }

    #[test]
    fn small_words_read_on_the_page_and_the_wash_for_any_colour() {
        for dark in [true, false] {
            let base = if dark {
                new_look::DARK
            } else {
                new_look::LIGHT
            };
            for colour in colours() {
                let tint = tint(colour, dark);
                let palette = tinted_palette(base, tint, 1.);
                for (name, ink) in [
                    ("primary", palette.text_primary),
                    ("text", palette.text),
                    ("muted", palette.text_muted),
                ] {
                    for ground in [palette.surface, tint.wash, palette.surface_hover] {
                        assert!(
                            contrast(ink, ground) >= 4.5,
                            "{name} {ink:06x} on {ground:06x} for {colour:06x}"
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn the_tint_keeps_the_hue_and_a_colourless_photo_gives_grey() {
        for colour in [0x569AE3_u32, 0xB2A945] {
            let (_, _, hue) = oklch(colour);
            let (lightness, chroma, tinted) = oklch(tint(colour, true).page);
            assert!((lightness - 0.28).abs() < 0.01);
            assert!(chroma <= 0.095);
            assert!((tinted - hue).abs() < 0.08);
        }
        // The design's own examples, within a few steps per channel.
        let between = |colour: u32, low: u32, high: u32| {
            [16, 8, 0].into_iter().all(|shift| {
                let channel = (colour >> shift) & 0xff;
                let (low, high) = ((low >> shift) & 0xff, (high >> shift) & 0xff);
                channel + 8 >= low && channel <= high + 8
            })
        };
        for (photo, wash, deep, page) in [
            (0x569AE3, 0x1F4776, 0x10263F, 0x163458),
            (0xB2A945, 0x4D491A, 0x24220B, 0x3A3712),
        ] {
            let tint = tint(photo, true);
            assert!(between(tint.wash, wash, wash), "{:06x}", tint.wash);
            assert!(between(tint.page, deep, page), "{:06x}", tint.page);
        }
        for grey in [0xFFFFFF_u32, 0x777777, 0x101010] {
            let page = tint(grey, true).page;
            assert_eq!(page >> 16, page & 0xff, "{page:06x}");
        }
    }

    #[test]
    fn the_blurred_side_meets_the_photo_without_a_step() {
        let source = RgbaImage::from_fn(340, 340, |x, y| {
            let stripe = if (x / 20 + y / 20) % 2 == 0 { 0 } else { 120 };
            Rgba([stripe, (x % 250) as u8, (y % 250) as u8, 255])
        });
        let art = hero_art(&source).expect("pictures");
        assert_eq!(art.photo.dimensions(), (340 + PHOTO_PAD * 2, 340));
        assert_eq!(art.side.width(), SIDE_WIDTH + SIDE_PAD * 2);
        // The photo's right half is untouched.
        for y in (0..340).step_by(17) {
            assert_eq!(
                art.photo.get_pixel(PHOTO_PAD + 300, y),
                source.get_pixel(300, y)
            );
            // Past the right edge is the edge again.
            assert_eq!(
                art.photo.get_pixel(art.photo.width() - 1, y),
                source.get_pixel(339, y)
            );
        }
        for y in (0..art.side.height()).step_by(13) {
            let side = art.side.get_pixel(SIDE_PAD + SIDE_WIDTH - 1, y).0;
            assert_eq!(art.side.get_pixel(art.side.width() - 1, y).0, side);
            let row = y * 340 / art.side.height();
            let photo = art.photo.get_pixel(PHOTO_PAD, row).0;
            for channel in 0..3 {
                assert!(
                    side[channel].abs_diff(photo[channel]) <= 24,
                    "row {y}: {side:?} then {photo:?}"
                );
            }
        }
    }

    #[test]
    fn only_a_banner_that_would_swallow_the_words_asks_for_more_wash() {
        // The right half never counts.
        let banner = |left: [u8; 3]| {
            RenderImage::new([image::Frame::new(RgbaImage::from_fn(266, 114, |x, _| {
                let [r, g, b] = if x < 133 { left } else { [255, 0, 255] };
                // Blue first.
                Rgba([b, g, r, 255])
            }))])
        };
        // An olive and a sky blue read under the usual wash either way.
        for (colour, under_white, under_black) in [
            ([255, 255, 255], true, false),
            ([245, 220, 40], true, false),
            ([176, 170, 65], false, false),
            ([110, 150, 180], false, false),
            ([0, 0, 0], false, true),
        ] {
            let banner = banner(colour);
            assert_eq!(
                words_need_more_wash(&banner, true),
                under_white,
                "{colour:?}"
            );
            assert_eq!(
                words_need_more_wash(&banner, false),
                under_black,
                "{colour:?}"
            );
        }
    }

    #[test]
    fn the_wash_is_strongest_at_the_left_middle_and_gone_at_the_far_edges() {
        let wash = wash(0x112233);
        let bytes = wash.as_bytes(0).expect("pixels");
        let alpha = |x: u32, y: u32| bytes[((y * WASH_WIDTH + x) * 4 + 3) as usize];
        assert!(alpha(0, 57) > 220);
        assert!(alpha(0, 0) < alpha(0, 57));
        assert_eq!(alpha(WASH_SIDE - 1, 57), 0);
        assert_eq!(alpha(WASH_WIDTH - 1, 57), 0);
        assert_eq!(alpha(0, WASH_SIDE - 1), 0);
        assert_eq!(&bytes[..3], &[0x33, 0x22, 0x11]);
    }
}
