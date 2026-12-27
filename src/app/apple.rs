//! The Apple look: a bright window with the library down its side, one row
//! over every page and the player along the bottom. This file holds its
//! colours, sizes and materials; the views that are Apple's own live beside
//! the ones they stand in for.

use super::*;

pub(in crate::app) mod history;
pub(in crate::app) mod library_model;
pub(in crate::app) mod page_header;

// --- Sizes, in the mockup's pixels at 100% zoom ------------------------------

/// `pixels` at 100% zoom, as a length that follows the zoom.
pub(super) fn rems(pixels: f32) -> Rems {
    Rems(pixels / 16.)
}

pub(super) const SIDEBAR_WIDTH: Rems = Rems(293. / 16.);
/// The open sidebar in a window too narrow for the whole one.
pub(super) const COMPACT_SIDEBAR_WIDTH: Rems = Rems(232. / 16.);
/// The sidebar shrunk to icons and covers.
pub(super) const RAIL_WIDTH: Rems = Rems(76. / 16.);
/// The row over every page: back and forward, search, account.
pub(super) const TOP_ROW_HEIGHT: Rems = Rems(74. / 16.);
/// The queue's and the lyrics' panel.
pub(super) const PANEL_WIDTH: Rems = Rems(286. / 16.);
pub(super) const PLAYER_HEIGHT: Rems = Rems(78. / 16.);
/// A page's margin at each side.
pub(super) const PAGE_SIDE: Rems = Rems(21. / 16.);
/// The room between the top row and a page's first words.
pub(super) const PAGE_TOP: Rems = Rems(14. / 16.);
/// A song row on a page.
pub(super) const TRACK_ROW_HEIGHT: Rems = Rems(3.);

/// How tall one song's place in a list is, for estimating a long list.
pub(super) fn row_slot(palette: CadencePalette) -> Rems {
    if palette.style == ThemeStyle::Apple {
        TRACK_ROW_HEIGHT
    } else {
        tokens::TRACK_ROW_HEIGHT
    }
}
/// How far down the page the header's tint reaches.
const TINT_HEIGHT: Rems = Rems(300. / 16.);
/// The least a page may be left with beside a panel; with less the panel
/// slides over it.
const PAGE_MIN: Rems = Rems(35.);

// --- Palettes ----------------------------------------------------------------

pub(super) const LIGHT: CadencePalette = CadencePalette {
    style: ThemeStyle::Apple,
    dark: false,
    canvas: 0xFFFFFF,
    surface: 0xF8F9FB,
    lyrics_backdrop: 0xFFFFFF,
    surface_raised: 0xFFFFFF,
    surface_hover: 0xEDEEF1,
    control: 0xEFF0F4,
    control_hover: 0xE4E6EB,
    card: 0xEFF0F4,
    card_hover: 0xE4E6EB,
    selection: 0xE4E6EB,
    text_primary: 0x0D1215,
    text: 0x33373C,
    text_muted: 0x676A70,
    border: 0xE9EAED,
    focus_ring: 0x676A70,
    danger: 0xC81E3A,
    destructive: 0xB42318,
    on_destructive: 0xFFFFFF,
    scrim: gpui_kit::Hsla {
        h: 0.,
        s: 0.,
        l: 0.,
        a: 0.32,
    },
    link: 0xDA1D3E,
    accent_hover: 0x2B2F37,
    on_accent: 0xFFFFFF,
    accent: 0x13161B,
    accent_bottom: 0x13161B,
    accent_edge: 0x13161B,
    accent_glyph: 0xFFFFFF,
    accent_text: 0xDA1D3E,
    tinted: false,
};

pub(super) const DARK: CadencePalette = CadencePalette {
    style: ThemeStyle::Apple,
    dark: true,
    canvas: 0x101114,
    surface: 0x17181B,
    lyrics_backdrop: 0x101114,
    surface_raised: 0x222428,
    surface_hover: 0x232428,
    control: 0x25272C,
    control_hover: 0x31343A,
    card: 0x25272C,
    card_hover: 0x31343A,
    selection: 0x31343A,
    text_primary: 0xF4F5F7,
    text: 0xD3D5D9,
    text_muted: 0x9A9DA4,
    border: 0x2A2C31,
    focus_ring: 0x9A9DA4,
    danger: 0xFF6B7F,
    destructive: 0xFF6961,
    on_destructive: 0x171717,
    scrim: gpui_kit::Hsla {
        h: 0.,
        s: 0.,
        l: 0.,
        a: 0.56,
    },
    link: 0xFF4D67,
    accent_hover: 0xFFFFFF,
    on_accent: 0x111317,
    accent: 0xF4F5F7,
    accent_bottom: 0xF4F5F7,
    accent_edge: 0xF4F5F7,
    accent_glyph: 0x111317,
    accent_text: 0xFF4D67,
    tinted: false,
};

/// Icons that are not words.
pub(super) fn icon_ink(palette: CadencePalette) -> u32 {
    if palette.dark { 0xB4B7BD } else { 0x50565C }
}

/// The empty part of a slider.
pub(super) fn slider_track(palette: CadencePalette) -> u32 {
    if palette.dark { 0x3A3D43 } else { 0xCFD1D0 }
}

pub(super) fn player_fill(palette: CadencePalette) -> u32 {
    if palette.dark { 0x131417 } else { 0xF7F9F8 }
}

/// The avatar's red, the same in both appearances.
pub(super) const AVATAR_RED: u32 = 0xE31A33;

/// The faint wash under a row the pointer is on.
pub(super) fn veil(palette: CadencePalette) -> gpui_kit::Rgba {
    gpui_kit::rgba(if palette.dark { 0xFFFFFF14 } else { 0x0000000D })
}

/// The round back and forward buttons' own wash.
pub(super) fn veil_strong(palette: CadencePalette) -> gpui_kit::Rgba {
    gpui_kit::rgba(if palette.dark { 0xFFFFFF1A } else { 0x0000001A })
}

// --- The header's tint -------------------------------------------------------

/// The colour the top of a page is washed in, from its cover's main colour.
pub(super) fn tint(cover: u32, dark: bool) -> u32 {
    if dark {
        artist_art::mix(0x17181B, cover, 0.46)
    } else {
        artist_art::mix(0xFFFFFF, cover, 0.24)
    }
}

/// The tint as it is drawn: from `colour` at the top to nothing.
pub(super) fn wash(colour: u32) -> Div {
    div()
        .absolute()
        .top_0()
        .left_0()
        .right_0()
        .h(TINT_HEIGHT)
        .bg(gpui_kit::linear_gradient(
            180.,
            gpui_kit::linear_color_stop(rgb(colour), 0.),
            gpui_kit::linear_color_stop(rgb(colour).opacity(0.), 1.),
        ))
}

/// How long a changed tint takes to cross over.
const TINT_FADE: Duration = Duration::from_millis(300);

/// The header's tint, gliding from one cover's colour to the next.
#[derive(Default)]
pub(super) struct TintFade {
    from: Option<u32>,
    to: Option<u32>,
    since: Option<std::time::Instant>,
}

impl TintFade {
    /// Heads for `target` and says what to draw now, and whether another frame
    /// is wanted. `None` as a target is the page's own colour, `page`.
    pub(super) fn step(
        &mut self,
        target: Option<u32>,
        page: u32,
        reduce_motion: bool,
        now: std::time::Instant,
    ) -> (Option<u32>, bool) {
        if self.to != target {
            self.from = self.at(page, now);
            self.to = target;
            self.since = (!reduce_motion).then_some(now);
        }
        if self
            .since
            .is_some_and(|since| now.saturating_duration_since(since) >= TINT_FADE)
        {
            self.since = None;
        }
        (self.at(page, now), self.since.is_some())
    }

    fn at(&self, page: u32, now: std::time::Instant) -> Option<u32> {
        let Some(since) = self.since else {
            return self.to;
        };
        let amount = (now.saturating_duration_since(since).as_secs_f32() / TINT_FADE.as_secs_f32())
            .clamp(0., 1.);
        Some(artist_art::mix(
            self.from.unwrap_or(page),
            self.to.unwrap_or(page),
            ease_out_quint()(amount),
        ))
    }
}

// --- Panels ------------------------------------------------------------------

/// Whether a panel can stand beside the page: `sidebar` is the width the
/// sidebar is at or gliding to.
pub(super) fn panel_fits(viewport: Pixels, rem: Pixels, sidebar: Rems) -> bool {
    viewport - (sidebar + PANEL_WIDTH).to_pixels(rem) >= PAGE_MIN.to_pixels(rem)
}

// --- The Settings miniature ---------------------------------------------------

/// Apple's miniature window, drawn into `frame` in `palette`.
pub(super) fn sample(frame: Div, palette: CadencePalette) -> Div {
    let at = |x: f32, y: f32, width: f32, height: f32| {
        div()
            .absolute()
            .left(Rems(x))
            .top(Rems(y))
            .w(Rems(width))
            .h(Rems(height))
    };
    let bar = |x: f32, y: f32, width: f32, colour: u32| {
        at(x, y, width, 0.3).rounded_full().bg(rgb(colour))
    };
    let cover = |index: usize, x: f32, y: f32, side: f32| {
        const COVERS: [u32; 3] = [0xFF7D86, 0x8E7BF2, 0xFFA45C];
        at(x, y, side, side)
            .rounded(Rems(0.25))
            .bg(rgb(COVERS[index % 3]))
    };
    frame
        .bg(rgb(palette.surface))
        // gpui does not clip to the frame's rounding, so the pieces that reach
        // its corners round them themselves.
        .child(
            at(0., 0., 5.5, 8.6)
                .rounded_tl(Rems(0.75))
                .bg(rgb(palette.canvas)),
        )
        .child(bar(0.7, 0.8, 2.4, palette.text_primary))
        .child(bar(0.7, 1.6, 2., palette.text_muted))
        .child(at(0.6, 2.4, 4.3, 0.0625).bg(rgb(palette.border)))
        .child(
            at(0.6, 2.9, 1.9, 0.6)
                .rounded_full()
                .bg(rgb(palette.accent)),
        )
        .child(
            at(2.7, 2.9, 1.7, 0.6)
                .rounded_full()
                .bg(rgb(palette.control)),
        )
        .child(cover(0, 0.6, 4., 1.9))
        .child(cover(1, 2.9, 4., 1.9))
        .child(cover(2, 0.6, 6.3, 1.9))
        .child(cover(0, 2.9, 6.3, 1.9))
        .child(
            at(6.3, 0.6, 0.8, 0.8)
                .rounded_full()
                .bg(veil_strong(palette)),
        )
        .child(
            at(7.4, 0.65, 6.2, 0.7)
                .rounded_full()
                .bg(rgb(palette.control)),
        )
        .child(at(17.5, 0.55, 0.9, 0.9).rounded_full().bg(rgb(AVATAR_RED)))
        .children((0..3).map(|index| {
            at(6.3 + 4.15 * index as f32, 2.1, 3.9, 1.3)
                .rounded(Rems(0.25))
                .bg(rgb(palette.control))
        }))
        .children((0..3).map(|index| cover(index, 6.3 + 4.15 * index as f32, 2.1, 1.3)))
        .children((0..3).map(|index| cover(index + 1, 6.3 + 4.15 * index as f32, 4.3, 3.6)))
        .child(
            at(0., 8.6, 19., 2.15)
                .rounded_bl(Rems(0.75))
                .rounded_br(Rems(0.75))
                .bg(rgb(player_fill(palette))),
        )
        .child(at(0.4, 8.6, 18.2, 0.0625).bg(rgb(palette.border)))
        .child(cover(0, 0.7, 9., 1.35))
        .child(bar(2.4, 9.3, 2.4, palette.text_primary))
        .child(bar(2.4, 9.85, 1.7, palette.text_muted))
        .child(at(9., 8.95, 1., 1.).rounded_full().bg(rgb(palette.accent)))
        .child(
            at(6.5, 10.2, 6., 0.15)
                .rounded_full()
                .bg(rgb(slider_track(palette))),
        )
        .child(
            at(6.5, 10.2, 2.4, 0.15)
                .rounded_full()
                .bg(rgb(palette.accent)),
        )
        .child(bar(15.2, 9.5, 3., slider_track(palette)))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// WCAG's contrast ratio between two opaque colours.
    fn contrast(a: u32, b: u32) -> f32 {
        let light = |colour: u32| {
            let channel = |shift: u32| {
                let value = ((colour >> shift) & 0xff) as f32 / 255.;
                if value <= 0.04045 {
                    value / 12.92
                } else {
                    ((value + 0.055) / 1.055).powf(2.4)
                }
            };
            0.2126 * channel(16) + 0.7152 * channel(8) + 0.0722 * channel(0)
        };
        let (a, b) = (light(a), light(b));
        (a.max(b) + 0.05) / (a.min(b) + 0.05)
    }

    #[test]
    fn words_read_on_every_surface() {
        for palette in [LIGHT, DARK] {
            for ground in [
                palette.canvas,
                palette.surface,
                palette.surface_raised,
                player_fill(palette),
                palette.control,
            ] {
                for ink in [palette.text_primary, palette.text, palette.text_muted] {
                    assert!(contrast(ink, ground) >= 4.5, "{ink:06X} on {ground:06X}");
                }
            }
            for ground in [palette.canvas, palette.surface] {
                assert!(contrast(palette.accent_text, ground) >= 4.5);
            }
            assert!(contrast(palette.accent_glyph, palette.accent) >= 4.5);
        }
    }

    #[test]
    fn the_tint_crosses_over_once_and_snaps_with_reduced_motion() {
        let start = std::time::Instant::now();
        let mut fade = TintFade::default();
        let (first, moving) = fade.step(Some(0xFF0000), 0xFFFFFF, false, start);
        assert!(moving);
        assert_eq!(first, Some(0xFFFFFF));
        let (end, moving) = fade.step(Some(0xFF0000), 0xFFFFFF, false, start + TINT_FADE);
        assert_eq!((end, moving), (Some(0xFF0000), false));
        let (gone, moving) = fade.step(None, 0xFFFFFF, true, start + TINT_FADE);
        assert_eq!((gone, moving), (None, false));
    }

    #[test]
    fn a_panel_stands_beside_the_page_while_the_page_keeps_its_room() {
        let rem = px(16.);
        assert!(panel_fits(px(1280.), rem, SIDEBAR_WIDTH));
        assert!(!panel_fits(px(1130.), rem, SIDEBAR_WIDTH));
        assert!(panel_fits(px(940.), rem, RAIL_WIDTH));
    }
}
