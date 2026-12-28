//! The optional New look: a quiet near-black frame around a rounded page card,
//! with soft neutral gradient buttons. Every colour, material and size it uses
//! is here.
//!
//! Views ask for a material and never hold a New colour of their own. Each
//! function is reached only through a check of [`CadencePalette::new_look`].
//! It draws with Inter and keeps the listener's selection colour.

use super::y2k::{KAPPA, at, bar, sample_cover, shadow, vertical};
use super::*;
use gpui_kit::{
    BoxShadow, Fill, Hsla, PathBuilder, Rgba, StyleRefinement, linear_color_stop, linear_gradient,
    rgba,
};

// --- Sizes ------------------------------------------------------------------

/// The page card's corner radius.
pub(super) const CARD_RADIUS: f32 = 20.;
/// Room between the page card and the window's right edge.
pub(super) const CARD_MARGIN: Rems = Rems(0.75);
/// The queue's own card beside the page card.
pub(super) const QUEUE_CARD_WIDTH: Rems = Rems(22.);
/// The least the page card may be left with beside it; with less room the
/// queue is a drawer over the page, as in the other looks.
const PAGE_CARD_MIN: Rems = Rems(35.);
/// Below this the song rows beside the queue drop the album column.
const PAGE_CARD_ALBUM_MIN: Rems = Rems(40.);
/// The search bar in the frame.
pub(super) const SEARCH_HEIGHT: Rems = Rems(2.625);
/// Text fields and the search bar.
pub(super) const FIELD_RADIUS: Rems = Rems(0.875);
/// Menus, the search dropdown and dialogs.
pub(super) const MENU_RADIUS: Rems = Rems(1.125);
/// A sidebar row.
pub(super) const ROW_RADIUS: Rems = Rems(0.75);

// --- The queue card ---------------------------------------------------------

/// What the queue's card leaves of the window, while one stands beside the page.
#[derive(Clone, Copy, PartialEq)]
pub(super) struct PageRoom {
    /// The width the card and the gap before it take from the page.
    pub(super) taken: Rems,
    /// How wide the page card comes to be.
    pub(super) card: Pixels,
}

/// Where [`PageRoom`] is kept for the pages to read. `None` when the queue is
/// closed, or is a drawer over the page.
#[derive(Default)]
struct QueueBeside(Option<PageRoom>);

impl gpui_kit::Global for QueueBeside {}

/// The room beside a queue card, if the window has it: `sidebar` is the width
/// the sidebar is at or gliding to.
pub(super) fn queue_room(viewport: Pixels, rem: Pixels, sidebar: Rems) -> Option<PageRoom> {
    let taken = QUEUE_CARD_WIDTH + CARD_MARGIN;
    let card = viewport - (sidebar + taken + CARD_MARGIN).to_pixels(rem);
    (card >= PAGE_CARD_MIN.to_pixels(rem)).then_some(PageRoom { taken, card })
}

/// Records whether the queue stands beside the page in this frame.
pub(super) fn set_queue_room(room: Option<PageRoom>, cx: &mut App) {
    if cx.try_global::<QueueBeside>().and_then(|queue| queue.0) != room {
        cx.set_global(QueueBeside(room));
    }
}

fn queue_beside(cx: &App) -> Option<PageRoom> {
    cx.try_global::<QueueBeside>().and_then(|queue| queue.0)
}

/// How wide the page is, once a theme has worked it out for this frame.
pub(super) fn page_card(cx: &App) -> Option<Pixels> {
    queue_beside(cx).map(|room| room.card)
}

/// The width a page chooses its layout by: the window's, less the queue card
/// standing beside it.
pub(super) fn page_width(window: &Window, cx: &App) -> Pixels {
    let taken = queue_beside(cx).map_or(px(0.), |room| room.taken.to_pixels(window.rem_size()));
    window.viewport_size().width - taken
}

/// Whether a page takes its narrow layout.
pub(super) fn is_compact_page(window: &Window, cx: &App) -> bool {
    uses_compact_content_layout(page_width(window, cx), window.rem_size())
}

/// Whether song rows drop the album column. Beside the queue the column stays,
/// cut short, for as long as the card can spare it.
pub(super) fn is_compact_song_list(window: &Window, cx: &App) -> bool {
    match queue_beside(cx) {
        Some(room) => room.card < PAGE_CARD_ALBUM_MIN.to_pixels(window.rem_size()),
        None => is_compact_content_layout(window),
    }
}

// --- Palettes ---------------------------------------------------------------

pub(super) const DARK: CadencePalette = CadencePalette {
    style: ThemeStyle::New,
    dark: true,
    canvas: 0x0B0B0C,
    surface: 0x1F1F21,
    lyrics_backdrop: 0x19191B,
    surface_raised: 0x2C2C30,
    surface_hover: 0x29292C,
    control: 0x29292C,
    control_hover: 0x3A3A3F,
    card: 0x29292C,
    card_hover: 0x333337,
    selection: 0x183B56,
    text_primary: 0xF5F3EF,
    text: 0xD5D1CB,
    text_muted: 0xA09D99,
    border: 0x38383C,
    focus_ring: 0xA8A5A1,
    danger: 0xF87171,
    destructive: 0xFF6961,
    on_destructive: 0x171717,
    scrim: Hsla {
        h: 0.,
        s: 0.,
        l: 0.,
        a: 0.56,
    },
    link: 0x2997FF,
    accent_hover: 0xFFFFFF,
    on_accent: 0x171717,
    accent: 0xFFFFFF,
    accent_bottom: 0xC9C5BE,
    accent_edge: 0xC9C5BE,
    accent_glyph: 0x171717,
    accent_text: 0xF5F3EF,
    tinted: false,
};

pub(super) const LIGHT: CadencePalette = CadencePalette {
    style: ThemeStyle::New,
    dark: false,
    canvas: 0xE9E7E3,
    surface: 0xFFFFFF,
    lyrics_backdrop: 0xF8F7F5,
    surface_raised: 0xF3F1ED,
    surface_hover: 0xF3F1ED,
    control: 0xEFEDE8,
    control_hover: 0xE4E1DB,
    card: 0xF3F1ED,
    card_hover: 0xEAE7E1,
    selection: 0xD8ECFC,
    text_primary: 0x171717,
    text: 0x494440,
    // A shade under the plan's 6B6865, which is 4.4:1 on the frame.
    text_muted: 0x65625F,
    border: 0xD6D2CB,
    focus_ring: 0x65625F,
    danger: 0xC62828,
    destructive: 0xB42318,
    on_destructive: 0xFFFFFF,
    scrim: Hsla {
        h: 0.,
        s: 0.,
        l: 0.,
        a: 0.32,
    },
    link: 0x0060C0,
    accent_hover: 0x2A2A2D,
    on_accent: 0xFFFFFF,
    accent: 0x3C3C40,
    accent_bottom: 0x171717,
    accent_edge: 0x171717,
    accent_glyph: 0xFFFFFF,
    accent_text: 0x171717,
    tinted: false,
};

/// The colours of the materials, which the palette's flat roles cannot say.
/// Alpha colours are `0xRRGGBBAA`; the gradient stops are `0xRRGGBB`.
struct Materials {
    primary_hover: (u32, u32),
    primary_pressed: (u32, u32),
    primary_highlight: u32,
    primary_drop: u32,
    /// Secondary fills are `0xRRGGBBAA`: see-through on a tinted page.
    secondary: (u32, u32),
    secondary_hover: (u32, u32),
    secondary_pressed: (u32, u32),
    secondary_highlight: u32,
    /// A one pixel line round a secondary surface, or clear.
    secondary_edge: u32,
    secondary_drop: u32,
    /// See-through, as the secondary fills, in No frame.
    selected: (u32, u32),
    selected_highlight: u32,
    field: u32,
    field_edge: u32,
    field_shade: u32,
    menu: (u32, u32),
    menu_edge: u32,
    menu_drop: u32,
    /// A wash for a control under the pointer, over frame or card.
    veil: u32,
    /// The same, held down or chosen with the arrow keys.
    veil_strong: u32,
    track: u32,
}

fn materials(palette: CadencePalette) -> Materials {
    let materials = appearance_materials(palette);
    if palette.no_frame() {
        return window_materials(palette, materials);
    }
    // On a dark page in an artist's colour, graphite would look like a hole:
    // the buttons let the colour through. A light page's white suits it as is.
    if palette.tinted && palette.dark {
        Materials {
            secondary: (0xFFFFFF26, 0xFFFFFF1A),
            secondary_hover: (0xFFFFFF33, 0xFFFFFF26),
            secondary_pressed: (0xFFFFFF17, 0xFFFFFF17),
            secondary_highlight: 0xFFFFFF1F,
            secondary_drop: 0x00000000,
            ..materials
        }
    } else {
        materials
    }
}

/// The materials on No frame's window: veils over its colour, and menus mixed
/// from it.
fn window_materials(palette: CadencePalette, materials: Materials) -> Materials {
    let lift = |amount: f32| artist_art::mix(palette.surface, 0xFFFFFF, amount);
    if palette.dark {
        Materials {
            secondary: (0xFFFFFF26, 0xFFFFFF1A),
            secondary_hover: (0xFFFFFF33, 0xFFFFFF26),
            secondary_pressed: (0xFFFFFF17, 0xFFFFFF17),
            secondary_highlight: 0xFFFFFF1F,
            secondary_drop: 0x00000000,
            selected: (0xFFFFFF26, 0xFFFFFF12),
            selected_highlight: 0xFFFFFF1F,
            // Dense enough to read on over an artist's picture.
            field: lift(0.12) << 8 | 0xC4,
            field_shade: 0x0000001A,
            menu: (lift(0.12), lift(0.08)),
            menu_edge: 0xFFFFFF24,
            track: 0xFFFFFF2E,
            ..materials
        }
    } else {
        Materials {
            selected: (0xFFFFFFE6, 0xFFFFFFA6),
            secondary_edge: 0x0000000F,
            field: 0xFFFFFFB8,
            menu: (lift(0.9), lift(0.75)),
            track: 0x00000026,
            ..materials
        }
    }
}

fn appearance_materials(palette: CadencePalette) -> Materials {
    if palette.dark {
        Materials {
            primary_hover: (0xFFFFFF, 0xDAD7D0),
            primary_pressed: (0xD6D3CC, 0xCBC7C0),
            primary_highlight: 0xFFFFFFFF,
            primary_drop: 0x00000059,
            secondary: (0x434348FF, 0x2B2B2FFF),
            secondary_hover: (0x4E4E54FF, 0x333338FF),
            secondary_pressed: (0x303034FF, 0x2B2B2FFF),
            secondary_highlight: 0xFFFFFF2E,
            secondary_edge: 0x00000000,
            secondary_drop: 0x0000004D,
            selected: (0x343438FF, 0x222225FF),
            selected_highlight: 0xFFFFFF24,
            field: 0x1F1F22FF,
            field_edge: 0xFFFFFF1A,
            field_shade: 0x0000002E,
            menu: (0x313135, 0x29292C),
            menu_edge: 0xFFFFFF1C,
            menu_drop: 0x000000A6,
            veil: 0xFFFFFF14,
            veil_strong: 0xFFFFFF1C,
            track: 0x38383CFF,
        }
    } else {
        Materials {
            primary_hover: (0x4A4A4F, 0x27272A),
            primary_pressed: (0x252527, 0x1B1B1D),
            primary_highlight: 0xFFFFFF33,
            primary_drop: 0x0000002E,
            secondary: (0xFFFFFFFF, 0xECE9E4FF),
            secondary_hover: (0xFFFFFFFF, 0xF5F3EFFF),
            secondary_pressed: (0xE8E5DFFF, 0xE6E3DDFF),
            secondary_highlight: 0xFFFFFFFF,
            secondary_edge: 0x0000001A,
            secondary_drop: 0x00000014,
            selected: (0xFFFFFFFF, 0xECE9E4FF),
            selected_highlight: 0xFFFFFFFF,
            field: 0xFFFFFFFF,
            field_edge: 0x0000001C,
            field_shade: 0x00000012,
            menu: (0xFFFFFF, 0xFCFBF9),
            menu_edge: 0x0000001C,
            menu_drop: 0x00000033,
            veil: 0x0000000D,
            veil_strong: 0x00000017,
            track: 0xCFCBC4FF,
        }
    }
}

/// The wash behind a flat control under the pointer.
pub(super) fn veil(palette: CadencePalette) -> Rgba {
    rgba(materials(palette).veil)
}

pub(super) fn veil_strong(palette: CadencePalette) -> Rgba {
    rgba(materials(palette).veil_strong)
}

/// A clear fill and the veil it fades to under the pointer.
pub(super) fn row_hover(palette: CadencePalette) -> (Rgba, Rgba) {
    let lit = veil(palette);
    (Rgba { a: 0., ..lit }, lit)
}

// --- Materials --------------------------------------------------------------

fn gradient(stops: (u32, u32)) -> Fill {
    vertical(rgb(stops.0), rgb(stops.1))
}

/// [`gradient`] for stops that carry their own alpha.
fn glass(stops: (u32, u32)) -> Fill {
    vertical(rgba(stops.0), rgba(stops.1))
}

/// The one pixel light along the top of a raised surface.
fn highlight(color: u32) -> BoxShadow {
    shadow(0., 1., 0., color).inset()
}

fn line(color: u32) -> BoxShadow {
    shadow(0., 0., 0., color).spread_radius(px(1.))
}

fn primary_fill(palette: CadencePalette) -> Fill {
    vertical(rgb(palette.accent), rgb(palette.accent_bottom))
}

fn primary_shadows(palette: CadencePalette) -> Vec<BoxShadow> {
    let m = materials(palette);
    vec![
        highlight(m.primary_highlight),
        shadow(0., 2., 6., m.primary_drop),
    ]
}

fn secondary_shadows(palette: CadencePalette) -> Vec<BoxShadow> {
    let m = materials(palette);
    vec![
        highlight(m.secondary_highlight),
        line(m.secondary_edge),
        shadow(0., 1., 4., m.secondary_drop),
    ]
}

/// The light (dark in the light appearance) gradient of the main action.
pub(super) fn primary<E: Styled>(element: E, palette: CadencePalette) -> E {
    element
        .bg(primary_fill(palette))
        .shadow(primary_shadows(palette))
}

/// The graphite (or white) gradient of every other button.
pub(super) fn secondary<E: Styled>(element: E, palette: CadencePalette) -> E {
    element
        .bg(glass(materials(palette).secondary))
        .shadow(secondary_shadows(palette))
}

fn selected_shadows(palette: CadencePalette) -> Vec<BoxShadow> {
    let m = materials(palette);
    vec![
        highlight(m.selected_highlight),
        line(m.secondary_edge),
        shadow(0., 1., 3., m.secondary_drop),
    ]
}

/// The row of the page you are on.
pub(super) fn selected<E: Styled>(element: E, palette: CadencePalette) -> E {
    element
        .bg(glass(materials(palette).selected))
        .shadow(selected_shadows(palette))
}

/// The selected row's shadows with the keyboard focus ring inside its edge.
pub(super) fn selected_focus(palette: CadencePalette) -> Vec<BoxShadow> {
    let mut shadows = selected_shadows(palette);
    shadows.push(ring(palette).inset());
    shadows
}

fn field_shadows(palette: CadencePalette) -> Vec<BoxShadow> {
    vec![shadow(0., 2., 4., materials(palette).field_shade).inset()]
}

/// The search bar and text fields. The element keeps its own one pixel border.
pub(super) fn field<E: Styled>(element: E, palette: CadencePalette) -> E {
    let m = materials(palette);
    element
        .bg(rgba(m.field))
        .border_1()
        .border_color(rgba(m.field_edge))
        .rounded(FIELD_RADIUS)
        .shadow(field_shadows(palette))
}

/// A field with the cursor in it: its pixel of border and half a pixel more.
pub(super) fn field_focus<E: Styled>(element: E, palette: CadencePalette) -> E {
    let mut shadows = field_shadows(palette);
    shadows.push(
        shadow(0., 0., 0., (palette.focus_ring << 8) | 0xFF)
            .spread_radius(px(0.5))
            .inset(),
    );
    element
        .border_color(rgb(palette.focus_ring))
        .shadow(shadows)
}

/// A menu, the search dropdown or a dialog, lifted well off the page.
pub(super) fn menu<E: Styled>(element: E, palette: CadencePalette) -> E {
    let m = materials(palette);
    element
        .bg(gradient(m.menu))
        .border_1()
        .border_color(rgba(m.menu_edge))
        .rounded(MENU_RADIUS)
        .shadow(vec![shadow(0., 18., 44., m.menu_drop)])
}

fn ring(palette: CadencePalette) -> BoxShadow {
    BoxShadow::new(px(0.), px(0.), rgb(palette.focus_ring).into()).spread_radius(px(2.))
}

/// A primary or secondary surface that answers the pointer: a small step of
/// lightness under it and flatter while held. The focus ring joins the
/// material's own shadows. Sets the hover, active and focus styles, so the
/// caller must set none of them.
pub(super) fn button<E: Styled + gpui_kit::StatefulInteractiveElement>(
    element: E,
    palette: CadencePalette,
    is_primary: bool,
) -> E {
    let m = materials(palette);
    let (element, hover, pressed, mut focused, edge) = if is_primary {
        (
            primary(element, palette),
            gradient(m.primary_hover),
            gradient(m.primary_pressed),
            primary_shadows(palette),
            0,
        )
    } else {
        (
            secondary(element, palette),
            glass(m.secondary_hover),
            glass(m.secondary_pressed),
            secondary_shadows(palette),
            m.secondary_edge,
        )
    };
    focused.push(ring(palette));
    let held = vec![line(edge)];
    element
        .hover(move |style| style.bg(hover))
        .active(move |style: StyleRefinement| style.bg(pressed).shadow(held))
        .focus_visible(move |style| style.shadow(focused))
}

/// The filled part of a slider, running from dim to bright.
pub(super) fn slider_fill<E: Styled>(element: E, palette: CadencePalette) -> E {
    let (from, to) = if palette.dark {
        (palette.accent_bottom, palette.accent)
    } else {
        (palette.accent, palette.accent_bottom)
    };
    element.bg(linear_gradient(
        90.,
        linear_color_stop(rgb(from), 0.),
        linear_color_stop(rgb(to), 1.),
    ))
}

/// The unfilled part of a slider.
pub(super) fn track(palette: CadencePalette) -> Rgba {
    rgba(materials(palette).track)
}

/// The small key hint in the search bar and dropdown.
pub(super) fn key_hint(element: Div, palette: CadencePalette) -> Div {
    element
        .bg(rgba(if palette.dark { 0xFFFFFF17 } else { 0x0000000F }))
        .rounded(Rems(0.4375))
        .font_weight(gpui_kit::FontWeight::SEMIBOLD)
}

/// The listener's initials on a graphite disc, where Spotify has no picture.
pub(super) fn avatar(palette: CadencePalette, initials: String, size: Rems) -> Div {
    secondary(div(), palette)
        .size(size)
        .flex_none()
        .rounded_full()
        .flex()
        .items_center()
        .justify_center()
        .font_weight(gpui_kit::FontWeight::SEMIBOLD)
        .text_size(size * 0.33)
        .text_color(rgb(palette.text_primary))
        .child(initials)
}

/// The square at the left of a shortcut tile that has no cover.
pub(super) fn tile_icon(
    palette: CadencePalette,
    icon: CadenceIcon,
    lead: bool,
    size: Rems,
    radius: Rems,
) -> Div {
    let tile = div()
        .size_full()
        .flex()
        .items_center()
        .justify_center()
        .rounded_tl(radius)
        .rounded_bl(radius);
    let (tile, ink) = if lead {
        (tile.bg(primary_fill(palette)), palette.accent_glyph)
    } else if palette.no_frame() {
        let m = materials(palette);
        (tile.bg(rgba(m.veil_strong)), palette.text_primary)
    } else if palette.dark {
        (
            tile.bg(gradient((0x4A4A50, 0x303034))),
            palette.text_primary,
        )
    } else {
        (
            tile.bg(gradient((0xE6E3DD, 0xD9D5CE))),
            palette.text_primary,
        )
    };
    tile.child(components::icon(icon, size, ink))
}

// --- The page card ----------------------------------------------------------

/// The frame's colour painted back over the four corners of `card`. Pages paint
/// square backgrounds, so this is what rounds them.
fn paint_card_corners(window: &mut Window, palette: CadencePalette, card: Bounds<Pixels>) {
    let r = CARD_RADIUS;
    let k = 1. - KAPPA;
    for (x, inward) in [(f32::from(card.left()), 1.), (f32::from(card.right()), -1.)] {
        for (y, down) in [(f32::from(card.top()), 1.), (f32::from(card.bottom()), -1.)] {
            let p = |dx: f32, dy: f32| point(px(x + dx * inward), px(y + dy * down));
            let mut cap = PathBuilder::fill();
            cap.move_to(p(-0.5, -0.5));
            cap.line_to(p(-0.5, r));
            cap.line_to(p(0., r));
            cap.cubic_bezier_to(p(r, 0.), p(0., r * k), p(r * k, 0.));
            cap.line_to(p(r, -0.5));
            cap.close();
            if let Ok(path) = cap.build() {
                window.paint_path(path, rgb(palette.canvas));
            }
        }
    }
}

/// The card's corners, over everything in it. A canvas takes no clicks.
pub(super) fn card_corners(palette: CadencePalette) -> impl IntoElement {
    gpui_kit::canvas(
        |_, _, _| {},
        move |bounds, _, window, _| paint_card_corners(window, palette, bounds),
    )
    .absolute()
    .inset_0()
    .size_full()
}

// --- The little example in Settings -----------------------------------------

pub(super) fn sample(frame: Div, palette: CadencePalette) -> Div {
    let page = (!palette.no_frame()).then(|| {
        at(4.7, 1.6, 13.75, 6.9)
            .rounded(Rems(0.75))
            .bg(rgb(palette.surface))
    });
    let tile = |x: f32| {
        [
            at(x, 2.15, 6.3, 1.5)
                .rounded(Rems(0.4))
                .bg(rgb(palette.card)),
            sample_cover(1, 0.25)
                .absolute()
                .left(Rems(x + 0.2))
                .top(Rems(2.3))
                .size(Rems(1.2)),
            bar(x + 1.7, 2.55, 3.3, 0.28, palette.text_primary),
            bar(x + 1.7, 3.05, 2.2, 0.23, palette.text_muted),
        ]
    };
    frame
        .child(bar(0.75, 0.6, 2.4, 0.42, palette.text_primary))
        .child(selected(at(0.45, 1.6, 3.8, 1.05), palette).rounded(Rems(0.35)))
        .child(bar(0.9, 2., 2.4, 0.28, palette.text_primary))
        .children(
            [3.2, 4.35, 5.5]
                .into_iter()
                .map(|y| bar(0.9, y, 2.7, 0.28, palette.text_muted)),
        )
        .child(field(at(4.7, 0.3, 8.4, 1.05), palette).rounded(Rems(0.4)))
        .child(bar(5.5, 0.7, 2.8, 0.25, palette.text_muted))
        .child(secondary(at(17.4, 0.3, 1.05, 1.05), palette).rounded_full())
        .children(page)
        .children(tile(5.25))
        .children(tile(11.95))
        .children((0..3).map(|index| {
            sample_cover(index, 0.4)
                .absolute()
                .left(Rems(5.25 + 4.43 * index as f32))
                .top(Rems(4.1))
                .size(Rems(4.1))
        }))
        .child(
            sample_cover(1, 0.35)
                .absolute()
                .left(Rems(0.7))
                .top(Rems(8.95))
                .size(Rems(1.4)),
        )
        .child(bar(2.4, 9.3, 2.6, 0.3, palette.text_primary))
        .child(bar(2.4, 9.85, 1.8, 0.25, palette.text_muted))
        .child(primary(at(8.9, 8.85, 1.05, 1.05), palette).rounded_full())
        .child(at(6.4, 10.2, 6., 0.16).rounded_full().bg(track(palette)))
        .child(slider_fill(at(6.4, 10.2, 2.4, 0.16), palette).rounded_full())
        .child(slider_fill(at(15.2, 9.55, 3., 0.18), palette).rounded_full())
}
