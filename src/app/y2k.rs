//! The optional Y2K look: every colour, material, shape and size it uses.
//!
//! Views ask for a material and never hold a Y2K colour of their own. Nothing
//! here runs while the Classic theme is chosen: the fonts are registered the
//! first time Y2K is used, and each function is reached only through a check of
//! [`CadencePalette::y2k`].

use super::*;
use gpui_kit::{
    BoxShadow, Fill, FontWeight, Hsla, PathBuilder, Point, Rgba, StyleRefinement,
    linear_color_stop, linear_gradient, rgba,
};
use std::borrow::Cow;

/// The family of everything in Y2K.
pub(super) const FONT: &str = "Archivo Y2K";
/// Page titles, section headings, the selected sidebar row and the brand.
pub(super) const FONT_WIDE: &str = "Archivo Y2K Wide";
/// Times and the dial.
pub(super) const FONT_NARROW: &str = "Archivo Y2K Narrow";

const FACES: [&[u8]; 5] = [
    include_bytes!("../../assets/fonts/y2k/ArchivoY2K-Medium.ttf"),
    include_bytes!("../../assets/fonts/y2k/ArchivoY2K-SemiBold.ttf"),
    include_bytes!("../../assets/fonts/y2k/ArchivoY2K-Bold.ttf"),
    include_bytes!("../../assets/fonts/y2k/ArchivoY2KWide-Bold.ttf"),
    include_bytes!("../../assets/fonts/y2k/ArchivoY2KNarrow-SemiBold.ttf"),
];

struct FontsRegistered;

impl gpui_kit::Global for FontsRegistered {}

/// Registers the Archivo cuts, once. Classic never calls this.
pub(super) fn register_fonts(cx: &mut App) {
    if cx.has_global::<FontsRegistered>() {
        return;
    }
    let faces = FACES.iter().map(|face| Cow::Borrowed(*face)).collect();
    match cx.text_system().add_fonts(faces) {
        Ok(()) => cx.set_global(FontsRegistered),
        Err(error) => log::error!("could not load the Y2K fonts: {error}"),
    }
}

/// The family a window sets as its own.
pub(super) fn font_family(palette: CadencePalette) -> &'static str {
    if palette.y2k() { FONT } else { "Inter" }
}

// --- Palettes ---------------------------------------------------------------

pub(super) const LIGHT: CadencePalette = CadencePalette {
    style: ThemeStyle::Y2k,
    dark: false,
    canvas: 0xCFE2ED,
    surface: 0xF5FAFD,
    lyrics_backdrop: 0xE6F1F8,
    surface_raised: 0xFFFFFF,
    surface_hover: 0xE8F2F9,
    control: 0xE4F0F8,
    control_hover: 0xD6E8F3,
    card: 0xFFFFFF,
    card_hover: 0xEBF5FC,
    selection: 0xCBF3FF,
    text_primary: 0x0D181E,
    text: 0x3D4D56,
    text_muted: 0x4B5B65,
    border: 0xD2DADE,
    focus_ring: 0x007AA0,
    danger: 0xB42318,
    destructive: 0xB42318,
    on_destructive: 0xFFFFFF,
    scrim: Hsla {
        h: 0.,
        s: 0.,
        l: 0.,
        a: 0.32,
    },
    link: 0x006788,
    accent_hover: 0x007AA0,
    on_accent: 0x002F47,
    accent: 0x00B6E1,
    accent_bottom: 0x71CCEB,
    accent_edge: 0x0081B4,
    accent_glyph: 0x002F47,
    accent_text: 0x006788,
    tinted: false,
};

pub(super) const DARK: CadencePalette = CadencePalette {
    style: ThemeStyle::Y2k,
    dark: true,
    canvas: 0x070F14,
    surface: 0x1B242A,
    lyrics_backdrop: 0x131C22,
    surface_raised: 0x2B363D,
    surface_hover: 0x252F36,
    control: 0x2A353C,
    control_hover: 0x333F47,
    card: 0x2E383F,
    card_hover: 0x354047,
    selection: 0x053F4E,
    text_primary: 0xF1F6F9,
    text: 0xBBC6CD,
    text_muted: 0xA9B6BE,
    border: 0x353F45,
    focus_ring: 0x00B6E1,
    danger: 0xFF9C9C,
    destructive: 0xFF6961,
    on_destructive: 0x171717,
    scrim: Hsla {
        h: 0.,
        s: 0.,
        l: 0.,
        a: 0.56,
    },
    link: 0x60C6E7,
    accent_hover: 0x71CCEB,
    on_accent: 0x002F47,
    accent: 0x00B6E1,
    accent_bottom: 0x71CCEB,
    accent_edge: 0x0081B4,
    accent_glyph: 0x002F47,
    accent_text: 0x60C6E7,
    tinted: false,
};

/// The colours of the materials, which have no Classic counterpart. All but the
/// flat ones carry their alpha (`0xRRGGBBAA`).
struct Materials {
    pearl_top: u32,
    pearl_bottom: u32,
    /// A shade lighter, for a button under the pointer.
    hover_top: u32,
    hover_bottom: u32,
    glow: u32,
    shine: u32,
    edge: u32,
    hairline: u32,
    well: u32,
    well_shadow: u32,
    drop: u32,
}

fn materials(palette: CadencePalette) -> Materials {
    if palette.dark {
        Materials {
            pearl_top: 0x39434A,
            pearl_bottom: 0x222D34,
            hover_top: 0x3D484F,
            hover_bottom: 0x2A363E,
            glow: 0x3152658C,
            shine: 0xFFFFFF33,
            edge: 0x000101E6,
            hairline: 0xE2F1FA21,
            well: 0x0B1317,
            well_shadow: 0x00000099,
            drop: 0x00000061,
        }
    } else {
        Materials {
            pearl_top: 0xFFFFFF,
            pearl_bottom: 0xE6F2FA,
            hover_top: 0xFFFFFF,
            hover_bottom: 0xF3FAFF,
            glow: 0xABD8F399,
            shine: 0xFFFFFFF2,
            edge: 0x4558646B,
            hairline: 0x45586433,
            well: 0xD2E1EA,
            well_shadow: 0x253E4D47,
            drop: 0x153F5529,
        }
    }
}

pub(super) fn hairline(palette: CadencePalette) -> Rgba {
    rgba(materials(palette).hairline)
}

pub(super) fn edge(palette: CadencePalette) -> Rgba {
    rgba(materials(palette).edge)
}

pub(super) fn vertical(top: Rgba, bottom: Rgba) -> Fill {
    linear_gradient(
        180.,
        linear_color_stop(top, 0.),
        linear_color_stop(bottom, 1.),
    )
    .into()
}

pub(super) fn shadow(x: f32, y: f32, blur: f32, color: u32) -> BoxShadow {
    BoxShadow::new(px(x), px(y), rgba(color).into()).blur_radius(px(blur))
}

// --- Materials --------------------------------------------------------------

fn pearl_fill(palette: CadencePalette) -> Fill {
    let m = materials(palette);
    vertical(rgb(m.pearl_top), rgb(m.pearl_bottom))
}

fn pearl_shadows(palette: CadencePalette) -> Vec<BoxShadow> {
    let m = materials(palette);
    vec![
        shadow(0., 2., 2., m.shine).inset(),
        shadow(0., -8., 14., m.glow).spread_radius(px(-4.)).inset(),
        shadow(0., 3., 8., m.drop),
    ]
}

fn candy_fill(palette: CadencePalette) -> Fill {
    vertical(rgb(palette.accent), rgb(palette.accent_bottom))
}

fn candy_shadows(palette: CadencePalette) -> Vec<BoxShadow> {
    vec![
        shadow(0., 3., 5., 0xFFFFFF80).inset(),
        shadow(0., -5., 9., 0xFFFFFF47).inset(),
        shadow(0., 4., 10., (palette.accent << 8) | 0x52),
    ]
}

/// The raised, glassy white (or slate) surface: cards, tiles, secondary
/// buttons, the selected row, the player.
pub(super) fn pearl<E: Styled>(element: E, palette: CadencePalette) -> E {
    element
        .bg(pearl_fill(palette))
        .border_1()
        .border_color(edge(palette))
        .shadow(pearl_shadows(palette))
}

/// The accent-coloured surface of a primary control.
pub(super) fn candy<E: Styled>(element: E, palette: CadencePalette) -> E {
    element
        .bg(candy_fill(palette))
        .border(px(1.5))
        .border_color(rgb(palette.accent_edge))
        .shadow(candy_shadows(palette))
}

/// Candy whose glow is small enough to stay inside a row that clips it: the
/// brand mark and the New badge.
pub(super) fn candy_snug<E: Styled>(element: E, palette: CadencePalette) -> E {
    let mut shadows = candy_shadows(palette);
    shadows.pop();
    shadows.push(shadow(0., 1., 4., (palette.accent << 8) | 0x52));
    candy(element, palette).shadow(shadows)
}

/// A groove pressed into the surface: search, tracks, text fields.
pub(super) fn well<E: Styled>(element: E, palette: CadencePalette) -> E {
    let m = materials(palette);
    element
        .bg(rgb(m.well))
        .border_1()
        .border_color(rgba(m.hairline))
        .shadow(vec![shadow(0., 2., 4., m.well_shadow).inset()])
}

/// A menu or dialog: the page's own colour, lifted well off it.
pub(super) fn pop<E: Styled>(element: E, palette: CadencePalette) -> E {
    let m = materials(palette);
    element
        .bg(rgb(if palette.dark {
            palette.surface_raised
        } else {
            palette.surface
        }))
        .border_1()
        .border_color(rgba(m.edge))
        .shadow(vec![
            shadow(0., 2., 2., m.shine).inset(),
            shadow(0., 16., 40., m.drop),
            shadow(0., 3., 8., m.drop),
        ])
}

fn ring(palette: CadencePalette) -> BoxShadow {
    BoxShadow::new(px(0.), px(0.), rgb(palette.focus_ring).into()).spread_radius(px(2.))
}

/// A pearl or candy surface that answers the pointer: a shade lighter under it
/// and pushed in while held. The focus ring joins the material's own shadows
/// instead of replacing them. Sets the hover, active and focus styles, so the
/// caller must set none of them.
pub(super) fn button<E: Styled + gpui_kit::StatefulInteractiveElement>(
    element: E,
    palette: CadencePalette,
    primary: bool,
) -> E {
    let m = materials(palette);
    let (element, hover, pressed_fill, mut focused) = if primary {
        (
            candy(element, palette),
            vertical(
                lighten(palette.accent, 0.12),
                lighten(palette.accent_bottom, 0.12),
            ),
            rgb(palette.accent),
            candy_shadows(palette),
        )
    } else {
        (
            pearl(element, palette),
            vertical(rgb(m.hover_top), rgb(m.hover_bottom)),
            rgb(m.pearl_bottom),
            pearl_shadows(palette),
        )
    };
    focused.push(ring(palette));
    let pressed = vec![shadow(0., 3., 7., m.well_shadow).inset()];
    element
        .hover(move |style| style.bg(hover))
        .active(move |style: StyleRefinement| style.bg(pressed_fill).shadow(pressed))
        .focus_visible(move |style| style.shadow(focused))
}

fn lighten(color: u32, amount: f32) -> Rgba {
    let base = rgb(color);
    let mix = |channel: f32| channel + (1. - channel) * amount;
    Rgba {
        r: mix(base.r),
        g: mix(base.g),
        b: mix(base.b),
        a: 1.,
    }
}

/// The glossy rim over a cover: a dark edge, light along the top and shade
/// along the bottom.
pub(super) fn cover_gloss(radius: Rems, size: Rems) -> Div {
    let small = size.0 < 2.25;
    div()
        .absolute()
        .inset_0()
        .rounded(radius)
        .border_1()
        .border_color(rgba(0x140A1E73))
        .shadow(vec![
            shadow(0., 2., 2., 0xFFFFFF8C).inset(),
            shadow(0., if small { -3. } else { -5. }, 8., 0x140A1E47).inset(),
        ])
}

/// Covers are rounder in Y2K.
pub(super) fn cover_radius(radius: Rems, size: Rems) -> Rems {
    Rems(radius.0.max(size.0 * 0.24).min(size.0 / 2.))
}

/// The wide cut, for headings.
pub(super) fn heading<E: Styled>(element: E) -> E {
    element.font_family(FONT_WIDE).font_weight(FontWeight::BOLD)
}

/// The brand: a candy disc with a ring in it.
pub(super) fn brand_mark(palette: CadencePalette, size: Rems) -> Div {
    candy_snug(div(), palette)
        .size(size)
        .flex_none()
        .rounded_full()
        .flex()
        .items_center()
        .justify_center()
        .child(
            div()
                .size(Rems(size.0 * 0.5))
                .rounded_full()
                .border(px(3.))
                .border_color(rgb(palette.accent_glyph)),
        )
}

// --- The sheet and its tab --------------------------------------------------

/// The page sheet's corner radius.
pub(super) const SHEET_RADIUS: f32 = 28.;
/// Room between the sheet and the window's right, top and bottom edges.
pub(super) const SHEET_MARGIN: Rems = Rems(0.625);
/// Room around the queue and lyrics panels inside the sheet.
pub(super) const PANEL_INSET: Rems = Rems(0.625);
/// Where the selected row's tab ends, from the window's left edge.
const TAB_LEFT: f32 = 12.;
const TAB_SHOULDER: f32 = 22.;
/// Circle quadrants drawn as cubic curves.
pub(super) const KAPPA: f32 = 0.5523;

/// The selected row's tab, in window coordinates. `presence` runs from 0
/// (no tab) to 1 (all the way out to the row).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct Tab {
    pub(super) y: f32,
    pub(super) height: f32,
    pub(super) presence: f32,
}

/// The outline of a sheet with a tab flowing out of its left side, the shape of
/// `tab.draw()` in the design preview.
pub(super) fn sheet_path(
    path: &mut PathBuilder,
    sheet: Bounds<Pixels>,
    radius: f32,
    shoulder: f32,
    tab_left: f32,
    tab: Tab,
) {
    let x0 = f32::from(sheet.left());
    let y0 = f32::from(sheet.top());
    let x1 = f32::from(sheet.right());
    let y1 = f32::from(sheet.bottom());
    let r = radius.min((x1 - x0) / 2.).min((y1 - y0) / 2.);
    let k = 1. - KAPPA;
    let p = |x: f32, y: f32| point(px(x), px(y));
    let curve = |path: &mut PathBuilder, a: Point<Pixels>, b: Point<Pixels>, to: Point<Pixels>| {
        path.cubic_bezier_to(to, a, b)
    };

    path.move_to(p(x0 + r, y0));
    path.line_to(p(x1 - r, y0));
    curve(path, p(x1 - r * k, y0), p(x1, y0 + r * k), p(x1, y0 + r));
    path.line_to(p(x1, y1 - r));
    curve(path, p(x1, y1 - r * k), p(x1 - r * k, y1), p(x1 - r, y1));
    path.line_to(p(x0 + r, y1));
    curve(path, p(x0 + r * k, y1), p(x0, y1 - r * k), p(x0, y1 - r));

    let length = (x0 - tab_left) * tab.presence;
    let (y, h) = (tab.y, tab.height);
    // A row outside the sheet's straight side has nowhere to join it.
    if tab.presence > 0.01 && length > 1. && y >= y0 + r && y + h <= y1 - r {
        let s = shoulder.min(length / 2.4);
        let below = s.min(y1 - r - (y + h));
        let above = s.min(y - (y0 + r));
        let q = (h / 2.).min(length / 2.4);
        let x = x0 - length;
        let soft = 0.42;
        path.line_to(p(x0, y + h + below));
        curve(
            path,
            p(x0, y + h + below * soft),
            p(x0 - s * soft, y + h),
            p(x0 - s, y + h),
        );
        path.line_to(p(x + q, y + h));
        curve(
            path,
            p(x + q * 0.35, y + h),
            p(x, y + h - q * 0.35),
            p(x, y + h / 2.),
        );
        curve(path, p(x, y + q * 0.35), p(x + q * 0.35, y), p(x + q, y));
        path.line_to(p(x0 - s, y));
        curve(
            path,
            p(x0 - s * soft, y),
            p(x0, y - above * soft),
            p(x0, y - above),
        );
    }
    path.line_to(p(x0, y0 + r));
    curve(path, p(x0, y0 + r * k), p(x0 + r * k, y0), p(x0 + r, y0));
    path.close();
}

/// Paints the sheet: its shadow, fill and edge.
pub(super) fn paint_sheet(
    window: &mut Window,
    palette: CadencePalette,
    sheet: Bounds<Pixels>,
    radius: f32,
    shoulder: f32,
    tab_left: f32,
    tab: Tab,
) {
    let m = materials(palette);
    let paint = |mut path: PathBuilder, color: Rgba, window: &mut Window| {
        sheet_path(&mut path, sheet, radius, shoulder, tab_left, tab);
        if let Ok(path) = path.build() {
            window.paint_path(path, color);
        }
    };
    paint(PathBuilder::stroke(px(7.)), rgba(m.drop), window);
    paint(PathBuilder::fill(), rgb(palette.surface), window);
    paint(PathBuilder::stroke(px(1.)), rgba(m.edge), window);
}

/// The sheet's two top corners painted again over the page, which draws its own
/// square background.
pub(super) fn paint_sheet_corners(
    window: &mut Window,
    palette: CadencePalette,
    sheet: Bounds<Pixels>,
) {
    let r = SHEET_RADIUS;
    let k = 1. - KAPPA;
    let top = f32::from(sheet.top());
    for (x, inward) in [
        (f32::from(sheet.left()), 1.),
        (f32::from(sheet.right()), -1.),
    ] {
        let p = |dx: f32, dy: f32| point(px(x + dx * inward), px(top + dy));
        let arc = |path: &mut PathBuilder| {
            path.cubic_bezier_to(p(r, 0.), p(0., r * k), p(r * k, 0.));
        };
        let mut cap = PathBuilder::fill();
        cap.move_to(p(-0.5, -0.5));
        cap.line_to(p(-0.5, r));
        cap.line_to(p(0., r));
        arc(&mut cap);
        cap.line_to(p(r, -0.5));
        cap.close();
        if let Ok(path) = cap.build() {
            window.paint_path(path, rgb(palette.canvas));
        }
        let mut line = PathBuilder::stroke(px(1.));
        line.move_to(p(0., r));
        arc(&mut line);
        if let Ok(path) = line.build() {
            window.paint_path(path, edge(palette));
        }
    }
}

/// Where the sidebar's selected row was drawn this frame, and which row it is.
pub(super) type TabTarget = Rc<Cell<Option<(usize, Bounds<Pixels>)>>>;

/// The tab sliding from the row it was on to the row now selected. It moves
/// only when the selection changes; a row that moves on its own (a resize, the
/// rail opening) is followed exactly.
pub(super) struct TabMotion {
    key: Option<usize>,
    from: Tab,
    shown: Tab,
    progress: gpui_motion_kit::core::MotionValue,
    epoch: Option<std::time::Instant>,
}

impl Default for TabMotion {
    fn default() -> Self {
        Self {
            key: None,
            from: Tab::default(),
            shown: Tab::default(),
            progress: gpui_motion_kit::core::MotionValue::new(1.),
            epoch: None,
        }
    }
}

impl TabMotion {
    /// The tab to draw now, and whether it is still moving.
    pub(super) fn frame(
        &mut self,
        target: Option<(usize, Bounds<Pixels>)>,
        now: std::time::Instant,
        reduced: bool,
    ) -> (Tab, bool) {
        let first = self.epoch.is_none();
        let at = now.saturating_duration_since(*self.epoch.get_or_insert(now));
        let key = target.map(|(key, _)| key);
        let goal = target.map_or(
            Tab {
                presence: 0.,
                ..self.shown
            },
            |(_, row)| Tab {
                y: f32::from(row.top()),
                height: f32::from(row.size.height),
                presence: 1.,
            },
        );
        if key != self.key {
            self.key = key;
            // A tab that was not there grows out of its own row.
            self.from = if self.shown.presence < 0.05 {
                Tab {
                    presence: self.shown.presence,
                    ..goal
                }
            } else {
                self.shown
            };
            self.progress = gpui_motion_kit::core::MotionValue::new(if first { 1. } else { 0. });
            self.progress.animate(1., super::motion::tab_spring(), at);
        }
        let frame = self.progress.sample(at, reduced);
        let amount = frame.value() as f32;
        let mix = |a: f32, b: f32| a + (b - a) * amount;
        self.shown = Tab {
            y: mix(self.from.y, goal.y),
            height: mix(self.from.height, goal.height),
            presence: mix(self.from.presence, goal.presence),
        };
        (self.shown, frame.is_animating())
    }
}

// --- The time dial ----------------------------------------------------------

/// The dial's share of a turn and where its gap starts: 270 degrees with the
/// opening at the bottom.
const DIAL_START: f32 = 135.;
const DIAL_SWEEP: f32 = 270.;

/// The arc around the player's time, filled as far as the song has played.
pub(super) fn dial_arc(palette: CadencePalette, played: f32) -> impl IntoElement {
    // Opaque, so the round caps do not show as darker dots on the arc.
    let muted = rgb(palette.surface_raised).blend(rgb(palette.text_muted).opacity(0.34));
    let ink = rgb(palette.text);
    gpui_kit::canvas(
        |_, _, _| {},
        move |bounds, _, window, _| {
            let side = f32::from(bounds.size.width.min(bounds.size.height));
            let stroke = side * 0.096;
            let radius = side * 0.397;
            let center = bounds.center();
            let at = |degrees: f32| {
                let angle = degrees.to_radians();
                point(
                    center.x + px(radius * angle.cos()),
                    center.y + px(radius * angle.sin()),
                )
            };
            for (share, color) in [(1., muted), (played.clamp(0., 1.), ink)] {
                let sweep = DIAL_SWEEP * share;
                if sweep <= 0.5 {
                    continue;
                }
                let mut path = PathBuilder::stroke(px(stroke));
                path.move_to(at(DIAL_START));
                // Short chords: the same circle on every renderer.
                let steps = (sweep / 4.).ceil() as usize;
                for step in 1..=steps {
                    path.line_to(at(DIAL_START + sweep * step as f32 / steps as f32));
                }
                if let Ok(path) = path.build() {
                    window.paint_path(path, color);
                }
                for end in [DIAL_START, DIAL_START + sweep] {
                    let cap = Bounds::new(
                        at(end) - point(px(stroke / 2.), px(stroke / 2.)),
                        size(px(stroke), px(stroke)),
                    );
                    window.paint_quad(gpui_kit::fill(cap, color).corner_radii(px(stroke / 2.)));
                }
            }
        },
    )
    .absolute()
    .inset_0()
    .size_full()
}

// --- The little examples in Settings ----------------------------------------

/// The covers of an example: plain gradients.
/// A clear row and the fill it fades to under the pointer, so the sheet and
/// its tab show through the sidebar.
pub(super) fn row_hover(palette: CadencePalette) -> (Rgba, Rgba) {
    let fill = rgb(palette.control_hover);
    (Rgba { a: 0., ..fill }, Rgba { a: 0.75, ..fill })
}

/// What the window remembers between frames to draw the sheet: where it was
/// laid out, and how far the tab has slid.
#[derive(Default)]
pub(super) struct SheetState {
    pub(super) bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
    motion: Rc<std::cell::RefCell<TabMotion>>,
}

/// The sheet and tab, painted behind the sidebar and the page. It must be the
/// first child of the window so that it forgets last frame's positions before
/// either reports its own; it paints after both have.
pub(super) fn sheet_canvas(
    state: &SheetState,
    target: TabTarget,
    palette: CadencePalette,
) -> impl IntoElement {
    let bounds = state.bounds.clone();
    let motion = state.motion.clone();
    let forget = (bounds.clone(), target.clone());
    gpui_kit::canvas(
        move |_, _, _| {
            forget.0.set(None);
            forget.1.set(None);
        },
        move |_, _, window, cx| {
            let Some(sheet) = bounds.get() else {
                return;
            };
            let now = cx.background_executor().now();
            let (tab, moving) = motion
                .borrow_mut()
                .frame(target.get(), now, cx.reduce_motion());
            paint_sheet(
                window,
                palette,
                sheet,
                SHEET_RADIUS,
                TAB_SHOULDER,
                TAB_LEFT,
                tab,
            );
            if moving {
                window.request_animation_frame();
            }
        },
    )
    .absolute()
    .inset_0()
}

/// The sheet's top corners, painted over the page.
pub(super) fn corner_canvas(state: &SheetState, palette: CadencePalette) -> impl IntoElement {
    let bounds = state.bounds.clone();
    gpui_kit::canvas(
        |_, _, _| {},
        move |_, _, window, _| {
            if let Some(sheet) = bounds.get() {
                paint_sheet_corners(window, palette, sheet);
            }
        },
    )
    .absolute()
    .inset_0()
}

/// The foot of the page, fading into the sheet.
pub(super) fn page_fade(palette: CadencePalette) -> Div {
    let surface = rgb(palette.surface);
    div()
        .absolute()
        .bottom_0()
        .left_0()
        .right_0()
        .h_6()
        .bg(linear_gradient(
            180.,
            linear_color_stop(Rgba { a: 0., ..surface }, 0.),
            linear_color_stop(surface, 1.),
        ))
}

/// The listener's initials on a candy disc, where Spotify has no picture.
pub(super) fn avatar(palette: CadencePalette, initials: String, size: Rems) -> Div {
    candy(div(), palette)
        .size(size)
        .flex_none()
        .rounded_full()
        .flex()
        .items_center()
        .justify_center()
        .font_weight(FontWeight::BOLD)
        .text_size(size * 0.34)
        .text_color(rgb(palette.accent_glyph))
        .child(initials)
}

/// The knob of a switch.
pub(super) const fn switch_thumb(dark: bool) -> u32 {
    if dark { 0xF1F6F9 } else { 0xFFFFFF }
}

const SAMPLE_COVERS: [(u32, u32); 3] = [
    (0x63E0C4, 0x0E9E86),
    (0xFFB3D1, 0xF2558F),
    (0xFFE08A, 0xF5A623),
];

pub(super) fn sample_cover(index: usize, radius: f32) -> Div {
    let (top, bottom) = SAMPLE_COVERS[index % SAMPLE_COVERS.len()];
    div()
        .rounded(Rems(radius))
        .bg(vertical(rgb(top), rgb(bottom)))
}

/// A stand-in for a line of words.
pub(super) fn bar(x: f32, y: f32, width: f32, height: f32, color: u32) -> Div {
    at(x, y, width, height).rounded_full().bg(rgb(color))
}

/// A box placed in an example, in the example's own rems.
pub(super) fn at(x: f32, y: f32, width: f32, height: f32) -> Div {
    div()
        .absolute()
        .left(Rems(x))
        .top(Rems(y))
        .w(Rems(width))
        .h(Rems(height))
}

pub(super) const SAMPLE_WIDTH: Rems = Rems(19.);
pub(super) const SAMPLE_HEIGHT: Rems = Rems(10.75);

/// The child laid out and painted with its own rem, which draws a whole
/// example smaller without giving every measure in it a factor.
struct AtRem {
    scale: f32,
    child: gpui_kit::AnyElement,
}

impl AtRem {
    fn with<R>(scale: f32, window: &mut Window, f: impl FnOnce(&mut Window) -> R) -> R {
        let rem = window.rem_size() * scale;
        window.with_rem_size(Some(rem), f)
    }
}

impl gpui_kit::Element for AtRem {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<gpui_kit::ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&gpui_kit::GlobalElementId>,
        _: Option<&gpui_kit::InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (gpui_kit::LayoutId, ()) {
        let child = &mut self.child;
        let id = Self::with(self.scale, window, |window| {
            child.request_layout(window, cx)
        });
        (id, ())
    }

    fn prepaint(
        &mut self,
        _: Option<&gpui_kit::GlobalElementId>,
        _: Option<&gpui_kit::InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        let child = &mut self.child;
        Self::with(self.scale, window, |window| {
            child.prepaint(window, cx);
        });
    }

    fn paint(
        &mut self,
        _: Option<&gpui_kit::GlobalElementId>,
        _: Option<&gpui_kit::InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        let child = &mut self.child;
        Self::with(self.scale, window, |window| child.paint(window, cx));
    }
}

impl IntoElement for AtRem {
    type Element = Self;

    fn into_element(self) -> Self {
        self
    }
}

/// A live, miniature window in `palette`'s theme: a sidebar with a selected
/// row, two shortcut tiles, three covers and a player. `scale` shrinks it for
/// a narrow page.
pub(super) fn sample(palette: CadencePalette, scale: f32) -> impl IntoElement {
    AtRem {
        scale,
        child: full_sample(palette).into_any_element(),
    }
}

fn full_sample(palette: CadencePalette) -> Div {
    // No frame shows one colour of the many it takes.
    let ground = no_frame::Ground::of(no_frame::SAMPLE_COLOUR, palette.dark);
    let palette = if palette.no_frame() {
        no_frame::palette(palette, ground)
    } else {
        palette
    };
    let frame = div()
        .relative()
        .w(SAMPLE_WIDTH)
        .h(SAMPLE_HEIGHT)
        .flex_none()
        .rounded(Rems(0.75))
        .bg(rgb(palette.canvas));
    if palette.y2k() {
        y2k_sample(frame, palette)
    } else if palette.new_look() {
        let frame = if palette.no_frame() {
            frame.bg(vertical(rgb(ground.wash), rgb(ground.deep)))
        } else {
            frame
        };
        super::new_look::sample(frame, palette)
    } else if palette.apple() {
        super::apple::sample(frame, palette)
    } else {
        classic_sample(frame, palette)
    }
}

fn classic_sample(frame: Div, palette: CadencePalette) -> Div {
    let tile = |x: f32| {
        [
            at(x, 0.75, 6.325, 1.75)
                .rounded(Rems(0.3))
                .bg(rgb(palette.card)),
            sample_cover(1, 0.2)
                .absolute()
                .left(Rems(x + 0.2))
                .top(Rems(0.95))
                .size(Rems(1.35)),
            bar(x + 1.9, 1.25, 3.4, 0.3, palette.text_primary),
            bar(x + 1.9, 1.8, 2.3, 0.25, palette.text_muted),
        ]
    };
    frame
        // gpui does not clip to the frame's rounding, so the surfaces that
        // reach its corners round them themselves.
        .child(
            at(5., 0., 14., 8.25)
                .rounded_tr(Rems(0.75))
                .bg(rgb(palette.surface)),
        )
        .child(at(5., 0., 0.0625, 8.25).bg(rgb(palette.border)))
        .child(bar(0.75, 0.8, 2.6, 0.45, palette.text_primary))
        .child(
            at(0.45, 1.9, 4.1, 1.1)
                .rounded(Rems(0.35))
                .bg(rgb(palette.selection)),
        )
        .child(bar(0.9, 2.3, 2.6, 0.3, palette.text_primary))
        .children(
            [3.55, 4.75, 5.95]
                .into_iter()
                .map(|y| bar(0.9, y, 2.9, 0.3, palette.text_muted)),
        )
        .children(tile(5.75))
        .children(tile(12.425))
        .children((0..3).map(|index| {
            sample_cover(index, 0.4)
                .absolute()
                .left(Rems(5.75 + 4.45 * index as f32))
                .top(Rems(3.15))
                .size(Rems(4.1))
        }))
        .child(at(0., 8.25, 19., 0.0625).bg(rgb(palette.border)))
        .child(
            at(0., 8.3125, 19., 2.4375)
                .rounded_bl(Rems(0.75))
                .rounded_br(Rems(0.75))
                .bg(rgb(palette.surface)),
        )
        .child(
            sample_cover(1, 0.3)
                .absolute()
                .left(Rems(0.7))
                .top(Rems(8.8))
                .size(Rems(1.4)),
        )
        .child(bar(2.4, 9.15, 2.6, 0.3, palette.text_primary))
        .child(bar(2.4, 9.7, 1.8, 0.25, palette.text_muted))
        .child(
            at(8.85, 8.7, 1.1, 1.1)
                .rounded_full()
                .bg(rgb(palette.text_primary)),
        )
        .child(bar(6.4, 10.15, 6., 0.15, palette.surface_raised))
        .child(bar(6.4, 10.15, 2.4, 0.15, palette.text_primary))
        .child(bar(15.2, 9.4, 3., 0.2, palette.text_primary))
}

fn y2k_sample(frame: Div, palette: CadencePalette) -> Div {
    let tile = |x: f32| {
        [
            pearl(at(x, 0.85, 6.3, 1.75), palette).rounded(Rems(0.65)),
            sample_cover(1, 0.35)
                .absolute()
                .left(Rems(x + 0.25))
                .top(Rems(1.05))
                .size(Rems(1.35)),
            bar(x + 1.95, 1.35, 3.1, 0.3, palette.text_primary),
            bar(x + 1.95, 1.9, 2.1, 0.25, palette.text_muted),
        ]
    };
    let sheet = gpui_kit::canvas(
        |_, _, _| {},
        move |bounds, _, window, _| {
            let rem = f32::from(window.rem_size());
            let sheet = Bounds::new(
                bounds.origin + point(px(4.6 * rem), px(0.3 * rem)),
                size(px(14.1 * rem), px(10.15 * rem)),
            );
            let tab = Tab {
                y: f32::from(bounds.origin.y) + 1.85 * rem,
                height: 1.2 * rem,
                presence: 1.,
            };
            paint_sheet(
                window,
                palette,
                sheet,
                0.9 * rem,
                0.6 * rem,
                f32::from(bounds.origin.x) + 0.35 * rem,
                tab,
            );
        },
    )
    .absolute()
    .inset_0()
    .size_full();
    frame
        .child(sheet)
        .child(
            brand_mark(palette, Rems(0.85))
                .absolute()
                .left(Rems(0.65))
                .top(Rems(0.55)),
        )
        .child(bar(1.75, 0.82, 2.1, 0.35, palette.text_primary))
        .child(bar(1., 2.3, 2.7, 0.3, palette.accent_text))
        .children(
            [3.75, 4.95, 6.15]
                .into_iter()
                .map(|y| bar(1., y, 2.8, 0.3, palette.text_muted)),
        )
        .children(tile(5.3))
        .children(tile(12.))
        .children((0..3).map(|index| {
            sample_cover(index, 0.75)
                .absolute()
                .left(Rems(5.3 + 4.4 * index as f32))
                .top(Rems(3.1))
                .size(Rems(4.1))
                .child(cover_gloss(Rems(0.75), Rems(4.1)))
        }))
        .child(pearl(at(5.1, 8.05, 13.1, 1.95), palette).rounded_full())
        .child(
            sample_cover(1, 0.45)
                .absolute()
                .left(Rems(5.75))
                .top(Rems(7.35))
                .size(Rems(2.35))
                .child(cover_gloss(Rems(0.45), Rems(2.35))),
        )
        .child(bar(8.45, 8.65, 2.2, 0.3, palette.text_primary))
        .child(bar(8.45, 9.2, 1.5, 0.25, palette.text_muted))
        .child(candy(at(11.35, 8.33, 1.4, 1.4), palette).rounded_full())
        .child(well(at(13.15, 8.93, 2.5, 0.25), palette).rounded_full())
        .child(candy(at(13.15, 8.93, 1.1, 0.25), palette).rounded_full())
        .child(
            pearl(at(16.15, 8.33, 1.4, 1.4), palette)
                .rounded_full()
                .child(dial_arc(palette, 0.6)),
        )
}
