//! Shared building blocks for Sonder views.
//!
//! These are free functions rather than methods so that every view entity can
//! reach them, and they take the palette by value so a view always draws with
//! the appearance resolved for the frame it is rendering.

use super::*;
use gpui_kit::TestSupportExt as _;

/// A centred dialog over a dimmed window. Pressing the dim area calls `close`.
///
/// The dim fades in while the card settles up from just below, so the dialog
/// arrives where the eye already is. Opening is occasional, so the motion is
/// short and never repeats; `opened` counts openings so each plays its own.
pub(super) fn dialog_layer(
    scrim_id: &'static str,
    animation_ids: (&'static str, &'static str),
    opened: u32,
    window: &Window,
    cx: &App,
    card: impl IntoElement,
    close: impl Fn(&gpui_kit::MouseDownEvent, &mut Window, &mut App) + 'static,
) -> AnyElement {
    use gpui_kit::TestSupportExt as _;
    let size = window.viewport_size();
    let scrim = appearance::Appearance::palette(cx).scrim;
    let dialog = div()
        .on_mouse_down(gpui_kit::MouseButton::Left, |_, _, cx| {
            cx.stop_propagation()
        })
        .child(card);
    let backdrop = div()
        .id(scrim_id)
        .test_support()
        .w(size.width)
        .h(size.height)
        .occlude()
        .flex()
        .items_center()
        .justify_center()
        .on_mouse_down(gpui_kit::MouseButton::Left, close);
    let content: AnyElement = if cx.reduce_motion() {
        backdrop.bg(scrim).child(dialog).into_any_element()
    } else {
        backdrop
            .child(dialog.with_animation(
                (animation_ids.0, opened),
                Animation::new(Duration::from_millis(220)).with_easing(ease_out_quint()),
                |card, progress| card.opacity(progress).mt(px((1. - progress) * 14.)),
            ))
            .with_animation(
                (animation_ids.1, opened),
                Animation::new(Duration::from_millis(180)).with_easing(ease_out_quint()),
                move |backdrop, progress| backdrop.bg(scrim.opacity(progress)),
            )
            .into_any_element()
    };
    deferred(anchored().position(point(px(0.), px(0.))).child(content)).into_any_element()
}

/// How far down an album or playlist page its cover colour reaches.
const COVER_WASH_HEIGHT: Rems = Rems(36.);

/// The colour of a cover spread behind the top of its page, fading out down the
/// song list. `colour` is `0xRRGGBB`. It is a single gradient, so there are no
/// bands to join, and it fades in when the colour first arrives, unless motion
/// is reduced. The page must be `relative`, and this its first child.
pub(super) fn cover_wash(palette: CadencePalette, colour: u32, cx: &App) -> AnyElement {
    let surface = palette.surface;
    let brightness = ((surface >> 16) & 0xff) + ((surface >> 8) & 0xff) + (surface & 0xff);
    // A tint reads stronger on a dark page than on a light one.
    let strength = if brightness < 384 { 0.55 } else { 0.3 };
    let wash = div()
        .absolute()
        .top_0()
        .left_0()
        .right_0()
        .h(COVER_WASH_HEIGHT)
        .bg(gpui_kit::linear_gradient(
            180.,
            gpui_kit::linear_color_stop(rgb(colour).opacity(strength), 0.),
            gpui_kit::linear_color_stop(rgb(colour).opacity(0.), 1.),
        ));
    if cx.reduce_motion() {
        wash.into_any_element()
    } else {
        wash.with_animation(
            ("cover-wash", colour),
            Animation::new(Duration::from_millis(300)).with_easing(ease_out_quint()),
            |wash, progress| wash.opacity(progress),
        )
        .into_any_element()
    }
}

/// How much of the top of a page the toolbar floats over, on the pages that
/// colour their top. New keeps the toolbar in its frame, so nothing does.
pub(super) fn toolbar_overlap(palette: CadencePalette) -> Rems {
    if palette.new_look() || palette.apple() {
        Rems(0.)
    } else {
        tokens::TOOLBAR_HEIGHT
    }
}

/// A cover on a scrolling page runs under the toolbar. This covers the rows
/// that scroll up there with the page's own colour, and is clear at rest so
/// the cover's wash shows. `scrolled` is how far the page has moved.
pub(super) fn toolbar_scrim(palette: CadencePalette, scrolled: Pixels, window: &Window) -> Div {
    // With the toolbar off the page there is nothing to cover.
    let amount = if palette.new_look() || palette.apple() {
        0.
    } else {
        (f32::from(scrolled) / f32::from(window.rem_size() * 6.)).clamp(0., 1.)
    };
    let bar = tokens::TOOLBAR_HEIGHT.to_pixels(window.rem_size());
    let page = rgb(palette.surface);
    let scrim = div().absolute().top_0().left_0().right_0().h(bar + px(32.));
    if amount <= 0. {
        // Nothing to cover, so nothing to paint.
        return scrim.h_0();
    }
    scrim
        .child(div().h(bar).w_full().bg(page.opacity(amount)))
        .child(div().h(px(32.)).w_full().bg(gpui_kit::linear_gradient(
            180.,
            gpui_kit::linear_color_stop(page.opacity(amount), 0.),
            gpui_kit::linear_color_stop(page.opacity(0.), 1.),
        )))
}

/// The keyboard focus ring's stroke, the same physical width as `border_2`.
const FOCUS_RING_WIDTH: Pixels = px(2.);

/// Makes an identified element a control the keyboard can reach: a Tab stop
/// that Enter and Space activate. Like a macOS button, it does not take
/// keyboard focus from a pointer press, so Space after a click still controls
/// playback.
fn keyboard_control(element: Stateful<Div>) -> Stateful<Div> {
    element
        .focusable()
        .tab_stop(true)
        .cursor_pointer()
        .key_context(CONTROL_KEY_CONTEXT)
        .on_mouse_down(gpui_kit::MouseButton::Left, |_, window, _| {
            window.prevent_default();
        })
}

/// A keyboard control that draws the focus ring inside its own edge, so the
/// ring follows the control's radius, takes no layout space and no clipping
/// ancestor can hide it.
pub(super) fn control(palette: CadencePalette, element: Stateful<Div>) -> Stateful<Div> {
    keyboard_control(element).focus_visible(|style| style.shadow(inset_focus_ring(palette)))
}

/// A centered control without a drawn focus state, for a control that shows
/// focus on an inner surface.
pub(super) fn bare_button(id: impl Into<ElementId>) -> Stateful<Div> {
    keyboard_control(div().id(id))
        .flex()
        .items_center()
        .justify_center()
        .active(|style| style.opacity(0.82))
}

pub(super) fn row_button(palette: CadencePalette, id: impl Into<ElementId>) -> Stateful<Div> {
    control(palette, div().id(id))
        .flex()
        .items_center()
        .justify_center()
        .active(|style| style.opacity(0.82))
}

/// Static pointer feedback: no timer, animation wrapper, or layout changes.
pub(super) fn button(palette: CadencePalette, id: impl Into<ElementId>) -> Stateful<Div> {
    row_button(palette, id)
}

/// A button whose own fill covers it. The ring sits outside the edge, where it
/// contrasts with the surface around the button rather than with the fill.
pub(super) fn filled_button(palette: CadencePalette, id: impl Into<ElementId>) -> Stateful<Div> {
    bare_button(id).focus_visible(|style| style.shadow(outset_focus_ring(palette)))
}

pub(super) fn inset_focus_ring(palette: CadencePalette) -> Vec<gpui_kit::BoxShadow> {
    vec![focus_ring_shadow(palette).inset()]
}

/// Painted under the element, so only an element with an opaque fill shows it
/// as a ring.
fn outset_focus_ring(palette: CadencePalette) -> Vec<gpui_kit::BoxShadow> {
    vec![focus_ring_shadow(palette)]
}

fn focus_ring_shadow(palette: CadencePalette) -> gpui_kit::BoxShadow {
    gpui_kit::BoxShadow::new(px(0.), px(0.), rgb(palette.focus_ring).into())
        .spread_radius(FOCUS_RING_WIDTH)
}

/// Whether a control that draws its own ring should show it: focused, and
/// reached from the keyboard.
pub(super) fn is_focus_visible(focus_handle: &FocusHandle, window: &Window) -> bool {
    focus_handle.is_focused(window) && window.last_input_was_keyboard()
}

/// The bordered frame of a text field, ringed while `input` has focus, however
/// focus got there, as a macOS text field does. The frame keeps its one-pixel
/// border and the ring grows inward from it, so the text does not move.
pub(super) fn text_field_frame(
    palette: CadencePalette,
    input: &Entity<InputState>,
    window: &Window,
    cx: &App,
) -> Div {
    let focused = input.read(cx).focus_handle(cx).is_focused(window);
    div()
        .flex()
        .items_center()
        .px_3p5()
        .rounded_xl()
        .border_1()
        .border_color(rgb(palette.border))
        .bg(rgb(palette.surface))
        .when(palette.y2k(), |frame| {
            y2k::well(frame, palette).rounded_full()
        })
        .when(palette.new_look(), |frame| new_look::field(frame, palette))
        .when(focused, |frame| ring_field(frame, palette))
}

/// How a text field shows that the cursor is in it.
fn ring_field(frame: Div, palette: CadencePalette) -> Div {
    if palette.new_look() {
        new_look::field_focus(frame, palette)
    } else {
        frame
            .border_color(rgb(palette.focus_ring))
            .shadow(inset_focus_ring(palette))
    }
}

/// A button that sits flush with the content around it: its padding makes
/// room for the focus ring and its negative margin takes that room back.
pub(super) fn flush_button(palette: CadencePalette, id: impl Into<ElementId>) -> Stateful<Div> {
    button(palette, id)
        .px(tokens::FOCUS_RING_CLEARANCE)
        .mx(-tokens::FOCUS_RING_CLEARANCE)
}

/// Rings a component that draws no focus state of its own while the keyboard
/// focus is inside it. The wrapper tracks `focus_handle` only to observe that
/// focus, so it must not be a Tab stop itself.
pub(super) fn focus_ring_around(
    palette: CadencePalette,
    focus_handle: &FocusHandle,
    window: &Window,
    cx: &App,
    component: impl IntoElement,
) -> Div {
    let focus_visible = is_focus_visible_within(focus_handle, window, cx);
    div()
        .track_focus(focus_handle)
        .key_context(CONTROL_KEY_CONTEXT)
        .rounded_full()
        .when(focus_visible, |wrapper| {
            wrapper.shadow(outset_focus_ring(palette))
        })
        .child(component)
}

/// Whether [`focus_ring_around`] draws its ring for `focus_handle`.
pub(super) fn is_focus_visible_within(
    focus_handle: &FocusHandle,
    window: &Window,
    cx: &App,
) -> bool {
    focus_handle.contains_focused(window, cx) && window.last_input_was_keyboard()
}

/// A link that reads like the copy around it until the pointer or keyboard
/// focus reaches it, so a line of credits stays quiet at rest.
///
/// Built on the base button with the link role because gpui-kit 0.7 cannot
/// observe its base link in tests. The button's neutral line height is set
/// back to the window's so the text keeps its metrics.
pub(super) fn link(
    palette: CadencePalette,
    id: impl Into<ElementId>,
    window: &Window,
) -> gpui_kit::base::Button {
    gpui_kit::base::Button::new(id)
        .role(gpui_kit::Role::Link)
        .on_mouse_down(gpui_kit::MouseButton::Left, |_, window, _| {
            window.prevent_default();
        })
        .line_height(window.text_style().line_height)
        .cursor_pointer()
        .hover(|style| style.underline().text_color(rgb(palette.text_primary)))
        .focus_visible(|style| style.underline().text_color(rgb(palette.text_primary)))
}

/// The transient banner for things that finished without a page to say so.
pub(super) fn action_notice_banner(
    palette: CadencePalette,
    message: SharedString,
    on_dismiss: impl Fn(&gpui_kit::ClickEvent, &mut Window, &mut App) + 'static,
) -> AnyElement {
    deferred(
        div()
            .occlude()
            .absolute()
            .top(tokens::NOTICE_BANNER_TOP)
            .right_6()
            .w(tokens::NOTICE_BANNER_WIDTH)
            .min_h_12()
            .px_3p5()
            .py_2()
            .rounded(tokens::CONTAINER_RADIUS)
            .border_1()
            .border_color(rgb(palette.border))
            .bg(rgb(palette.surface_raised))
            .shadow_lg()
            .map(|card| components::dialog_material(card, palette))
            .flex()
            .items_center()
            .gap_2p5()
            .text_size(tokens::BODY_TEXT)
            .text_color(rgb(palette.text_primary))
            .child(div().flex_1().child(message))
            .child(
                icon_button(palette, "dismiss-action-notice", CadenceIcon::Close)
                    .size_8()
                    .on_click(on_dismiss),
            ),
    )
    .into_any_element()
}

pub(super) fn icon(glyph: CadenceIcon, size: Rems, color: u32) -> Icon {
    Icon::new(glyph).size(size).text_color(rgb(color))
}

pub(super) fn pill(
    palette: CadencePalette,
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    primary: bool,
) -> Stateful<Div> {
    let hover_background = if primary {
        rgb(palette.accent_hover)
    } else {
        rgb(palette.control_hover)
    };
    let surface = pill_surface(palette, filled_button(palette, id), primary);
    let button = if palette.y2k() {
        y2k::button(surface, palette, primary)
    } else if palette.new_look() {
        new_look::button(surface, palette, primary)
    } else {
        surface.hover(move |style| style.bg(hover_background))
    };
    button.child(label.into())
}

/// A [`pill`] with a glyph before its label.
pub(super) fn icon_pill(
    palette: CadencePalette,
    id: impl Into<ElementId>,
    glyph: CadenceIcon,
    label: impl Into<SharedString>,
    primary: bool,
) -> Stateful<Div> {
    let (hover_background, foreground) = if primary {
        (rgb(palette.accent_hover), palette.on_fill(palette.surface))
    } else {
        (rgb(palette.control_hover), palette.text_primary)
    };
    let surface = pill_surface(palette, filled_button(palette, id), primary)
        .gap_1p5()
        .pl_3();
    let button = if palette.y2k() {
        y2k::button(surface, palette, primary)
    } else if palette.new_look() {
        new_look::button(surface, palette, primary)
    } else {
        surface.hover(move |style| style.bg(hover_background))
    };
    button
        .child(icon(glyph, Rems(1.), foreground))
        .child(label.into())
}

/// A primary pill for an action already under way. It looks like [`pill`] at
/// rest but is not a control, so it is neither a Tab stop nor hoverable.
pub(super) fn pending_pill(
    palette: CadencePalette,
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
) -> Stateful<Div> {
    let frame = div().id(id).flex().items_center().justify_center();
    let surface = pill_surface(palette, frame, true);
    surface
        .when(palette.y2k(), |surface| y2k::candy(surface, palette))
        .when(palette.new_look(), |surface| {
            new_look::primary(surface, palette)
        })
        .child(label.into())
}

fn pill_surface(palette: CadencePalette, frame: Stateful<Div>, primary: bool) -> Stateful<Div> {
    let (background, foreground) = if primary {
        (rgb(palette.accent), rgb(palette.on_fill(palette.surface)))
    } else {
        (rgb(palette.control), rgb(palette.text_primary))
    };
    frame
        .h_10()
        .px_4()
        .rounded_full()
        .bg(background)
        .text_color(foreground)
        .text_size(tokens::PILL_TEXT)
        .font_weight(gpui_kit::FontWeight::SEMIBOLD)
}

pub(super) fn icon_button(
    palette: CadencePalette,
    id: impl Into<ElementId>,
    glyph: CadenceIcon,
) -> Stateful<Div> {
    icon_button_sized(palette, id, glyph, tokens::CONTROL_ICON)
}

pub(super) fn icon_button_sized(
    palette: CadencePalette,
    id: impl Into<ElementId>,
    glyph: CadenceIcon,
    size: Rems,
) -> Stateful<Div> {
    button(palette, id)
        .size_10()
        .flex_none()
        .rounded_full()
        .text_color(rgb(palette.text_primary))
        .hover(|style| {
            style.bg(if palette.new_look() {
                new_look::veil(palette)
            } else {
                rgb(palette.control)
            })
        })
        .child(icon(glyph, size, palette.text_primary))
}

pub(super) fn menu_item(
    palette: CadencePalette,
    id: impl Into<ElementId>,
    glyph: CadenceIcon,
    label: &'static str,
    destructive: bool,
) -> Stateful<Div> {
    let color = if destructive {
        palette.danger
    } else {
        palette.text
    };
    button(palette, id)
        .w_full()
        .h_9()
        .px_2p5()
        .justify_start()
        .gap_2p5()
        .rounded_lg()
        .text_size(tokens::BODY_TEXT)
        .text_color(rgb(color))
        .hover(|style| style.bg(rgb(palette.control_hover)))
        .child(icon(glyph, tokens::MENU_ICON, color))
        .child(label)
}

/// The round Play button an album or playlist page opens with.
pub(super) fn play_circle(palette: CadencePalette, id: impl Into<ElementId>) -> Stateful<Div> {
    let (side, glyph) = if palette.apple() {
        (apple::rems(46.), apple::rems(19.))
    } else {
        (Rems(3.), Rems(1.25))
    };
    let circle = filled_button(palette, id)
        .size(side)
        .flex_none()
        .rounded_full();
    accent_surface(circle, palette, |style| style.bg(rgb(palette.accent_hover))).child(icon(
        CadenceIcon::Play,
        glyph,
        palette.on_fill(palette.surface),
    ))
}

/// How tall New's Play is, and how wide its Shuffle.
pub(super) const PLAY_ACTION_SIZE: Rems = Rems(3.);

/// The row New's Play and Shuffle stand in.
pub(super) fn play_actions(loading: bool) -> Div {
    div()
        .flex()
        .items_center()
        .gap_3()
        .when(loading, |row| row.opacity(0.45))
}

/// New's Play, a pill, or the round Shuffle beside it, at the head of a page.
pub(super) struct PlayAction {
    pub id: &'static str,
    pub label: &'static str,
    pub shuffle: bool,
    /// Held in place but off, until there are songs.
    pub loading: bool,
}

impl PlayAction {
    pub(super) fn button(
        self,
        palette: CadencePalette,
        on_click: impl Fn(&gpui_kit::ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Stateful<Div> {
        let Self {
            id,
            label,
            shuffle,
            loading,
        } = self;
        let is_primary = !shuffle;
        let shape = |button: Stateful<Div>| {
            button
                .h(PLAY_ACTION_SIZE)
                .flex_none()
                .flex()
                .items_center()
                .justify_center()
                .rounded_full()
                .map(|button| {
                    if is_primary {
                        button.px_6().gap(Rems(0.4375))
                    } else {
                        button.w(PLAY_ACTION_SIZE)
                    }
                })
        };
        let (glyph, ink) = if is_primary {
            (CadenceIcon::Play, palette.on_accent)
        } else {
            (CadenceIcon::Shuffle, palette.text_primary)
        };
        let face = |button: Stateful<Div>| {
            button
                .text_color(rgb(ink))
                .text_size(Rems(0.9375))
                .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                .child(icon(glyph, tokens::CONTROL_ICON, ink))
                .when(is_primary, |button| button.child("Play"))
        };
        if loading {
            let button = shape(div().id(id))
                .role(gpui_kit::Role::Button)
                // GPUI has no disabled state to report, so the name says it.
                .aria_label(format!("{label}, unavailable"));
            let button = if is_primary {
                new_look::primary(button, palette)
            } else {
                new_look::secondary(button, palette)
            };
            face(button)
        } else {
            let button = new_look::button(shape(filled_button(palette, id)), palette, is_primary)
                .aria_label(label)
                .tooltip(move |window, cx| {
                    gpui_kit::component::tooltip::Tooltip::new(label).build(window, cx)
                })
                .on_click(on_click);
            face(button)
        }
    }
}

/// No frame's two buttons at the head of a list, each an id and a label.
pub(super) fn play_and_shuffle(
    palette: CadencePalette,
    play: (&'static str, &'static str),
    shuffle: (&'static str, &'static str),
    loading: bool,
    on_play: impl Fn(&gpui_kit::ClickEvent, &mut Window, &mut App) + 'static,
    on_shuffle: impl Fn(&gpui_kit::ClickEvent, &mut Window, &mut App) + 'static,
) -> [AnyElement; 2] {
    let action = |(id, label), shuffle| PlayAction {
        id,
        label,
        shuffle,
        loading,
    };
    let dim = move |button: Stateful<Div>| {
        button
            .when(loading, |button| button.opacity(0.45))
            .test_support()
            .into_any_element()
    };
    [
        dim(action(play, false).button(palette, on_play)),
        dim(action(shuffle, true).button(palette, on_shuffle)),
    ]
}

/// The fill of a primary control: Classic's solid ink with its own `hover`, or
/// Y2K's candy. Sets the hover style, so the caller must not.
pub(super) fn accent_surface<E: Styled + gpui_kit::StatefulInteractiveElement>(
    element: E,
    palette: CadencePalette,
    hover: impl FnOnce(gpui_kit::StyleRefinement) -> gpui_kit::StyleRefinement,
) -> E {
    if palette.y2k() {
        y2k::button(element, palette, true)
    } else if palette.new_look() {
        new_look::button(element, palette, true)
    } else {
        element.bg(rgb(palette.accent)).hover(hover)
    }
}

/// The same fill for something that does not answer the pointer: a slider's
/// filled part, a badge, a progress bar.
pub(super) fn accent_fill<E: Styled>(element: E, palette: CadencePalette) -> E {
    if palette.y2k() {
        y2k::candy(element, palette)
    } else if palette.new_look() {
        new_look::primary(element, palette)
    } else {
        element.bg(rgb(palette.accent))
    }
}

/// The filled part of a slider or progress line.
pub(super) fn slider_fill<E: Styled>(element: E, palette: CadencePalette) -> E {
    if palette.new_look() {
        new_look::slider_fill(element, palette)
    } else {
        accent_fill(element, palette)
    }
}

/// A slider's knob: the text colour in Classic, a pearl in Y2K.
pub(super) fn thumb_material<E: Styled>(element: E, palette: CadencePalette) -> E {
    if palette.y2k() {
        y2k::pearl(element, palette)
    } else {
        element.bg(rgb(palette.text_primary))
    }
}

/// In Y2K, turns a flat card into a pearl one. Classic's card is untouched.
pub(super) fn card_material<E: Styled>(element: E, palette: CadencePalette) -> E {
    if palette.y2k() {
        y2k::pearl(element, palette)
    } else {
        element
    }
}

/// In Y2K, the surface of a dialog. Classic's is untouched.
pub(super) fn dialog_material<E: Styled>(element: E, palette: CadencePalette) -> E {
    if palette.y2k() {
        y2k::pop(element, palette)
    } else if palette.new_look() {
        new_look::menu(element, palette)
    } else {
        element
    }
}

/// In Y2K, the groove of a slider or a field. Classic's is untouched.
pub(super) fn well_material<E: Styled>(element: E, palette: CadencePalette) -> E {
    if palette.y2k() {
        y2k::well(element, palette)
    } else if palette.new_look() {
        new_look::field(element, palette)
    } else {
        element
    }
}

/// In Y2K, the wide heading cut. Classic's heading is untouched.
pub(super) fn heading_face<E: Styled>(element: E, palette: CadencePalette) -> E {
    if palette.y2k() {
        y2k::heading(element)
    } else {
        element
    }
}

/// The "…" beside it, which opens the page's other actions. It stays lit
/// while its menu is open.
pub(super) fn more_button(
    palette: CadencePalette,
    id: impl Into<ElementId>,
    open: bool,
) -> Stateful<Div> {
    // Apple's is a flat glyph beside Play.
    if palette.apple() {
        return row_button(palette, id)
            .size(apple::rems(34.))
            .flex_none()
            .rounded_full()
            .when(open, |button| button.bg(apple::veil(palette)))
            .hover(|style| style.bg(apple::veil(palette)))
            .child(icon(
                CadenceIcon::More,
                apple::rems(19.),
                apple::icon_ink(palette),
            ));
    }
    let circle = filled_button(palette, id)
        .size_12()
        .flex_none()
        .rounded_full()
        .bg(rgb(if open {
            palette.control_hover
        } else {
            palette.control
        }));
    let circle = if palette.y2k() {
        y2k::button(circle, palette, false)
    } else if palette.new_look() {
        new_look::button(circle, palette, false)
    } else {
        circle.hover(|style| style.bg(rgb(palette.control_hover)))
    };
    circle.child(icon(
        CadenceIcon::More,
        tokens::CONTROL_ICON,
        palette.text_primary,
    ))
}

/// A row in a page's "…" menu, laid out like the rows of a song's menu.
pub(super) fn page_menu_item(
    palette: CadencePalette,
    id: impl Into<ElementId>,
    glyph: CadenceIcon,
    label: impl Into<SharedString>,
) -> Stateful<Div> {
    menu_row(palette, id, glyph, label, palette.text)
}

/// The same row for an action that removes something, in the warning colour.
pub(super) fn danger_menu_item(
    palette: CadencePalette,
    id: impl Into<ElementId>,
    glyph: CadenceIcon,
    label: impl Into<SharedString>,
) -> Stateful<Div> {
    menu_row(palette, id, glyph, label, palette.danger)
}

fn menu_row(
    palette: CadencePalette,
    id: impl Into<ElementId>,
    glyph: CadenceIcon,
    label: impl Into<SharedString>,
    colour: u32,
) -> Stateful<Div> {
    button(palette, id)
        .w_full()
        .h_9()
        .px_3()
        .justify_start()
        .gap_2p5()
        .rounded_lg()
        .text_size(tokens::BODY_TEXT)
        .text_color(rgb(colour))
        .hover(|style| style.bg(rgb(palette.control_hover)))
        .child(icon(glyph, tokens::MENU_ICON, colour))
        .child(label.into())
}

pub(super) fn text_menu_item(
    palette: CadencePalette,
    id: impl Into<ElementId>,
    label: &'static str,
) -> Stateful<Div> {
    text_menu_row(button(palette, id), label, palette.text)
        .hover(|style| style.bg(rgb(palette.control_hover)))
}

/// A menu item for an action that does not apply right now: muted, not
/// hoverable and not a Tab stop.
pub(super) fn disabled_text_menu_item(
    palette: CadencePalette,
    id: impl Into<ElementId>,
    label: &'static str,
) -> Stateful<Div> {
    let row = div().id(id).flex().items_center();
    text_menu_row(row, label, palette.text_muted)
}

fn text_menu_row(row: Stateful<Div>, label: &'static str, color: u32) -> Stateful<Div> {
    let glyph = match label {
        "Play now" => CadenceIcon::Play,
        "Play next" => CadenceIcon::SkipForward,
        "Add to queue" => CadenceIcon::Queue,
        "Add to playlist" => CadenceIcon::Plus,
        "Go to artist" => CadenceIcon::Person,
        "Go to album" => CadenceIcon::MusicNote,
        "Open track in Spotify" => CadenceIcon::ArrowUpRight,
        "Copy Spotify link" => CadenceIcon::Copy,
        "Show in folder" | "Show in Finder" => CadenceIcon::Folder,
        "Add to Liked Songs" | "Remove from Liked Songs" | "Updating Spotify library…" => {
            CadenceIcon::Heart
        }
        _ => CadenceIcon::MusicNote,
    };
    row.w_full()
        .h_9()
        .px_3()
        .justify_start()
        .gap_2p5()
        .rounded_lg()
        .text_size(tokens::BODY_TEXT)
        .text_color(rgb(color))
        .child(icon(glyph, tokens::MENU_ICON, color))
        .child(label)
}

/// The outlined secondary button used by the setup screens and settings.
pub(super) fn settings_button(
    palette: CadencePalette,
    id: impl Into<ElementId>,
    label: &'static str,
) -> Stateful<Div> {
    let button = filled_button(palette, id)
        .h_10()
        .px_3p5()
        .rounded(tokens::CONTROL_RADIUS)
        .border_1()
        .border_color(rgb(palette.border))
        .bg(rgb(palette.surface))
        .text_size(tokens::BODY_TEXT)
        .font_weight(gpui_kit::FontWeight::SEMIBOLD)
        .text_color(rgb(palette.text_primary));
    let button = if palette.y2k() {
        y2k::button(button.rounded_full(), palette, false)
    } else if palette.new_look() {
        // The material draws its own line, so the outline goes clear.
        new_look::button(
            button
                .rounded_full()
                .border_color(gpui_kit::transparent_black()),
            palette,
            false,
        )
    } else {
        button.hover(|style| style.bg(rgb(palette.control_hover)))
    };
    button.child(label)
}

/// A square outlined button with only an icon, named by its tooltip. It sits
/// beside [`settings_button`] and matches its outline, fill and corner.
pub(super) fn outlined_icon_button(
    palette: CadencePalette,
    id: impl Into<ElementId>,
    glyph: CadenceIcon,
    label: &'static str,
) -> Stateful<Div> {
    let button = filled_button(palette, id)
        .size_10()
        .flex_none()
        .rounded(tokens::CONTROL_RADIUS)
        .border_1()
        .border_color(rgb(palette.border))
        .bg(rgb(palette.surface));
    let button = if palette.y2k() {
        y2k::button(button.rounded_full(), palette, false)
    } else if palette.new_look() {
        // The material draws its own line, so the outline goes clear.
        new_look::button(
            button
                .rounded_full()
                .border_color(gpui_kit::transparent_black()),
            palette,
            false,
        )
    } else {
        button.hover(|style| style.bg(rgb(palette.control_hover)))
    };
    button
        .tooltip(move |window, cx| {
            gpui_kit::component::tooltip::Tooltip::new(label).build(window, cx)
        })
        .child(icon(glyph, tokens::OUTLINED_ICON, palette.text_primary))
}

/// Static translucent materials reuse the already-blurred artist backdrop;
/// no per-frame blur pass, animation, or image allocation is needed.
fn glass_frame(frame: Div, palette: CadencePalette, menu: bool) -> Div {
    if palette.y2k() {
        return if menu {
            y2k::pop(frame, palette).rounded_2xl()
        } else {
            y2k::well(frame, palette).rounded_full()
        };
    }
    if palette.new_look() {
        return if menu {
            new_look::menu(frame, palette)
        } else {
            new_look::field(frame, palette)
        };
    }
    let light = !palette.dark;
    let (top, bottom, rim) = match (light, menu) {
        (true, _) => (0xFFFFFFEE, 0xF2F0EDE0, 0xFFFFFFCC),
        (false, true) => (0x38363EEB, 0x26252BE8, 0xFFFFFF44),
        (false, false) => (0xFFFFFF2C, 0xFFFFFF12, 0xFFFFFF55),
    };
    frame
        .rounded_2xl()
        .border_1()
        .bg(gpui_kit::linear_gradient(
            165.,
            gpui_kit::linear_color_stop(gpui_kit::rgba(top), 0.),
            gpui_kit::linear_color_stop(gpui_kit::rgba(bottom), 1.),
        ))
        .border_color(gpui_kit::rgba(rim))
        .shadow(vec![
            gpui_kit::BoxShadow::new(px(0.), px(4.), gpui_kit::rgba(0x00000028).into())
                .blur_radius(px(12.)),
            gpui_kit::BoxShadow::new(px(0.), px(1.), gpui_kit::rgba(0xFFFFFF22).into()).inset(),
        ])
}

pub(super) fn glass_search_frame(
    palette: CadencePalette,
    input: &Entity<InputState>,
    window: &Window,
    cx: &App,
) -> Div {
    glass_frame(div().flex().items_center().px_3p5(), palette, false).when(
        input.read(cx).focus_handle(cx).is_focused(window),
        |frame| ring_field(frame, palette),
    )
}

/// A page subtitle that reports a background refresh without replacing the
/// contents already on screen.
pub(super) fn revalidating_detail(detail: impl Into<String>, refreshing: bool) -> String {
    let detail = detail.into();
    if refreshing {
        format!("{detail} · refreshing…")
    } else {
        detail
    }
}

pub(super) fn section_label(palette: CadencePalette, text: impl Into<SharedString>) -> Div {
    div()
        .text_size(tokens::BODY_TEXT)
        .font_weight(gpui_kit::FontWeight::MEDIUM)
        .text_color(rgb(palette.text_muted))
        .child(text.into())
}

/// A page with nothing to show, or that could not load: an icon tile, a plain
/// title and one line of help, centred. Callers add an action as a child.
pub(super) fn empty_state(
    palette: CadencePalette,
    glyph: CadenceIcon,
    title: impl Into<SharedString>,
    detail: Option<SharedString>,
) -> Div {
    div()
        .w_full()
        .pt_8()
        .pb_6()
        .px_6()
        .flex()
        .flex_col()
        .items_center()
        .gap_3()
        .text_center()
        .child(
            div()
                .size(Rems(3.5))
                .flex()
                .items_center()
                .justify_center()
                .rounded(Rems(1.))
                .bg(rgb(palette.control))
                .child(icon(glyph, Rems(1.625), palette.text_muted)),
        )
        .child(
            div()
                .mt_1()
                .text_xl()
                .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                .text_color(rgb(palette.text_primary))
                .child(title.into()),
        )
        .when_some(detail, |state, detail| {
            state.child(
                div()
                    .max_w(Rems(29.))
                    .text_sm()
                    .line_height(relative(1.5))
                    .text_color(rgb(palette.text_muted))
                    .child(detail),
            )
        })
}

pub(super) fn artwork(
    palette: CadencePalette,
    image_cache: &Entity<image_cache::BoundedImageCache>,
    url: Option<&str>,
    artwork_size: tokens::ArtworkSize,
    fallback_icon: CadenceIcon,
) -> gpui_kit::AnyElement {
    rectangular_artwork(
        palette,
        image_cache,
        url,
        artwork_size,
        artwork_size.size,
        fallback_icon,
    )
}

/// The scrollbar for a page that scrolls, so it never needs the mouse wheel.
/// Put it after the scrolling element, in a `relative` frame the size of the
/// page; it shows only when there is more to scroll to.
///
/// Wrapped in an `inset_0` overlay because `Scrollbar` uses `position: absolute`
/// with automatic insets, which in a block-layout parent drops it below the
/// preceding `size_full` child and off the bottom of the viewport.
pub(super) fn scrollbar(handle: &(impl gpui_kit::base::ScrollbarHandle + Clone)) -> Div {
    div().absolute().inset_0().child(
        gpui_kit::base::Scrollbar::vertical(handle)
            .viewport_from_layout()
            .mode(gpui_kit::base::ScrollbarMode::Always),
    )
}

/// A faint ring over a cover, so a dark one does not melt into the page. Put
/// it last in a `relative` frame the size of the cover.
pub(super) fn cover_ring(palette: CadencePalette, radius: Rems) -> Div {
    // Y2K's covers carry their own edge, at their own radius.
    let edge = if palette.y2k() { 0 } else { 0xffffff1f };
    div()
        .absolute()
        .top_0()
        .left_0()
        .size_full()
        .rounded(radius)
        .border_1()
        .border_color(gpui_kit::rgba(edge))
}

/// A cover that is round only on its left side, for one that sits flush
/// against the left edge of a card.
pub(super) fn artwork_flush_right(
    palette: CadencePalette,
    image_cache: &Entity<image_cache::BoundedImageCache>,
    url: Option<&str>,
    artwork_size: tokens::ArtworkSize,
    fallback_icon: CadenceIcon,
) -> gpui_kit::AnyElement {
    shaped_artwork(
        palette,
        image_cache,
        url,
        artwork_size,
        artwork_size.size,
        fallback_icon,
        CoverShape::FlushRight,
    )
}

/// A square cover that takes the width its parent gives it, for shelves whose
/// covers share a row's room. The frame follows the layout instead of a size
/// worked out beforehand, so it can never wrap or leave a gap when the two
/// differ by a pixel.
pub(super) fn fluid_artwork(
    palette: CadencePalette,
    image_cache: &Entity<image_cache::BoundedImageCache>,
    url: Option<&str>,
    radius: Rems,
    fallback_icon: CadenceIcon,
) -> gpui_kit::AnyElement {
    let artwork_size = tokens::ArtworkSize {
        size: Rems(3.),
        radius,
    };
    shaped_artwork(
        palette,
        image_cache,
        url,
        artwork_size,
        artwork_size.size,
        fallback_icon,
        CoverShape::Fluid,
    )
}

/// Fixed external dimensions keep source image proportions out of layout.
/// Search portraits use a wide frame; cache decoding still follows its short edge.
pub(super) fn rectangular_artwork(
    palette: CadencePalette,
    image_cache: &Entity<image_cache::BoundedImageCache>,
    url: Option<&str>,
    artwork_size: tokens::ArtworkSize,
    width: Rems,
    fallback_icon: CadenceIcon,
) -> gpui_kit::AnyElement {
    shaped_artwork(
        palette,
        image_cache,
        url,
        artwork_size,
        width,
        fallback_icon,
        CoverShape::Round,
    )
}

#[derive(Clone, Copy, Eq, PartialEq)]
enum CoverShape {
    /// Rounded on every corner, at a fixed size.
    Round,
    /// Round only on the left, for a cover flush against a card's edge.
    FlushRight,
    /// Takes the width it is given and stays square.
    Fluid,
}

fn shaped_artwork(
    palette: CadencePalette,
    image_cache: &Entity<image_cache::BoundedImageCache>,
    url: Option<&str>,
    artwork_size: tokens::ArtworkSize,
    width: Rems,
    fallback_icon: CadenceIcon,
    shape: CoverShape,
) -> gpui_kit::AnyElement {
    let flush_right = shape == CoverShape::FlushRight;
    // Without a cover, a tile. No frame's is of the window's colour.
    let empty = rgb(if palette.no_frame() {
        palette.control
    } else {
        palette.selection
    });
    let artwork_size = if palette.y2k() {
        tokens::ArtworkSize {
            radius: match shape {
                CoverShape::Fluid => Rems(artwork_size.radius.0 * 1.5),
                _ => y2k::cover_radius(artwork_size.radius, artwork_size.size),
            },
            ..artwork_size
        }
    } else {
        artwork_size
    };
    // A fluid cover's size is its parent's, so it takes the large cover's rim.
    let gloss = palette.y2k().then(|| {
        let size = if shape == CoverShape::Fluid {
            Rems(12.)
        } else {
            artwork_size.size
        };
        y2k::cover_gloss(artwork_size.radius, size)
    });
    let frame = if shape == CoverShape::Fluid {
        div().w_full().aspect_square().relative().overflow_hidden()
    } else {
        div()
            .w(width)
            .h(artwork_size.size)
            .relative()
            .flex_none()
            .overflow_hidden()
    };
    let frame = if flush_right {
        frame
            .rounded_tl(artwork_size.radius)
            .rounded_bl(artwork_size.radius)
    } else {
        frame.rounded(artwork_size.radius)
    };
    if let Some(url) = url {
        let cache = image_cache.clone();
        let resource = gpui_kit::Resource::Uri(url.to_owned().into());
        frame
            .child(
                gpui_kit::canvas(
                    move |bounds, window, cx| {
                        if !bounds.intersects(&window.content_mask().bounds) {
                            return None;
                        }
                        let physical = f32::from(bounds.size.width.min(bounds.size.height))
                            * window.scale_factor();
                        cache.update(cx, |cache, cx| {
                            cache
                                .load_visible_sized(&resource, physical.ceil() as u32, window, cx)
                                .and_then(Result::ok)
                        })
                    },
                    move |bounds, image: Option<Arc<gpui_kit::RenderImage>>, window, _| {
                        let radius = artwork_size.radius.to_pixels(window.rem_size());
                        if let Some(image) = image.filter(|image| image.frame_count() > 0) {
                            let fitted =
                                gpui_kit::ObjectFit::Cover.get_bounds(bounds, image.size(0));
                            if let Err(error) = window.paint_image(
                                bounds,
                                fitted,
                                if flush_right {
                                    gpui_kit::Corners {
                                        top_left: radius,
                                        top_right: gpui_kit::px(0.),
                                        bottom_right: gpui_kit::px(0.),
                                        bottom_left: radius,
                                    }
                                } else {
                                    gpui_kit::Corners::all(radius)
                                },
                                image,
                                0,
                                false,
                            ) {
                                log::warn!("could not paint artwork: {error}");
                            }
                        } else {
                            // A placeholder replaces the missing image; it is
                            // never an extra opaque quad behind a loaded cover.
                            window.paint_quad(gpui_kit::fill(bounds, empty).corner_radii(
                                if flush_right {
                                    gpui_kit::Corners {
                                        top_left: radius,
                                        top_right: gpui_kit::px(0.),
                                        bottom_right: gpui_kit::px(0.),
                                        bottom_left: radius,
                                    }
                                } else {
                                    gpui_kit::Corners::all(radius)
                                },
                            ));
                        }
                    },
                )
                .absolute()
                .inset_0()
                .size_full(),
            )
            .children(gloss)
            .into_any_element()
    } else {
        frame
            .bg(empty)
            .flex()
            .items_center()
            .justify_center()
            .child(icon(
                fallback_icon,
                artwork_size.size * 0.3,
                palette.text_primary,
            ))
            .relative()
            .children(gloss)
            .into_any_element()
    }
}

pub(super) fn profile_avatar(
    url: Option<&str>,
    initials: impl Into<SharedString>,
    window: &Window,
) -> gpui_kit::AnyElement {
    let avatar_size = tokens::AVATAR_SIZE.to_pixels(window.rem_size());
    let avatar = Avatar::new()
        .with_size(avatar_size)
        .border_0()
        .name(initials);
    if let Some(url) = url {
        avatar.src(url.to_owned()).into_any_element()
    } else {
        avatar.into_any_element()
    }
}

pub(super) fn initials(name: &str) -> String {
    name.split_whitespace()
        .filter_map(|part| part.chars().next())
        .take(2)
        .collect::<String>()
        .to_uppercase()
}

/// The large title a page opens with.
pub(super) fn page_title(palette: CadencePalette, title: impl Into<SharedString>) -> Div {
    div()
        .text_size(tokens::PAGE_TITLE_TEXT)
        .line_height(tokens::PAGE_TITLE_LINE_HEIGHT)
        .font_weight(gpui_kit::FontWeight::MEDIUM)
        .text_color(rgb(palette.text_primary))
        .map(|heading| heading_face(heading, palette))
        // No frame has no card to lead the eye, so its titles do.
        .when(palette.no_frame(), |title| {
            title
                .text_size(Rems(3.))
                .line_height(Rems(3.5))
                .font_weight(gpui_kit::FontWeight::BOLD)
        })
        .child(title.into())
}

/// The title beside a playlist's or album's cover. In a narrow window Y2K
/// keeps its normal width: the wide cut breaks a long name after its first
/// word.
pub(super) fn hero_title(
    palette: CadencePalette,
    title: impl Into<SharedString>,
    window: &Window,
) -> Div {
    let title = title.into();
    // No frame sets a short name largest, and a long one so that it fits the
    // room beside the cover.
    let size = match (title.chars().count(), is_compact_content_layout(window)) {
        _ if no_frame::is_tight(window) => 2.,
        (0..=14, false) => 4.,
        (0..=24, false) | (0..=14, true) => 3.,
        _ => 2.5,
    };
    page_title(palette, title)
        .when(
            palette.y2k() && is_compact_content_layout(window),
            |title| title.font_family(y2k::FONT),
        )
        .when(palette.no_frame(), |title| {
            title.text_size(Rems(size)).line_height(Rems(size * 1.125))
        })
}

/// The subtitle line under a page title.
pub(super) fn page_detail(palette: CadencePalette, detail: impl Into<SharedString>) -> Div {
    div()
        .text_sm()
        .text_color(rgb(palette.text_muted))
        .child(detail.into())
}

/// The title and subtitle every page opens with.
pub(super) fn page_heading(
    palette: CadencePalette,
    title: impl Into<SharedString>,
    detail: impl Into<SharedString>,
) -> Div {
    div()
        .flex()
        .items_end()
        .justify_between()
        .gap_6()
        .mb_6()
        .child(
            div()
                .flex()
                .flex_col()
                .gap(tokens::PAGE_HEADING_GAP)
                .child(page_title(palette, title))
                .child(page_detail(palette, detail)),
        )
}

/// The room above a page's title. In New the title sits under the card's top
/// edge rather than under the toolbar, so it needs more.
pub(super) fn title_inset<E: Styled>(page: E, palette: CadencePalette) -> E {
    if palette.new_look() {
        page.pt_6()
    } else {
        page.pt_3()
    }
}

/// The frame every page's contents sit in.
pub(super) fn page(id: impl Into<ElementId>) -> Stateful<Div> {
    div().id(id).size_full().min_h_0().flex().flex_col().p_8()
}

/// Opaque native menus; the search field retains its separate glass treatment.
pub(super) fn solid_menu_surface(palette: CadencePalette) -> Div {
    div()
        .occlude()
        .w(tokens::MENU_WIDTH)
        .p_1p5()
        .flex()
        .flex_col()
        .rounded_xl()
        .border_1()
        .border_color(rgb(palette.border))
        .bg(rgb(palette.surface_raised))
        .shadow_md()
        .text_color(rgb(palette.text))
        .text_size(tokens::BODY_TEXT)
        .map(|menu| {
            if palette.y2k() {
                y2k::pop(menu, palette).rounded(tokens::PANEL_RADIUS)
            } else if palette.new_look() {
                new_look::menu(menu, palette)
            } else {
                menu
            }
        })
}

/// Static placeholders have no shimmer timer and disappear when data arrives.
pub(super) fn list_skeleton(palette: CadencePalette) -> Div {
    list_skeleton_rows(palette, 8)
}

pub(super) fn list_skeleton_rows(palette: CadencePalette, count: usize) -> Div {
    div()
        .flex_1()
        .min_h_0()
        .overflow_hidden()
        .children((0..count).map(|index| {
            div()
                .h_16()
                .flex_none()
                .flex()
                .items_center()
                .gap_3()
                .px_3()
                .child(div().size_10().rounded_md().bg(rgb(palette.control)))
                .child(
                    div()
                        .flex_1()
                        .child(
                            div()
                                .h_3()
                                .w(relative(if index % 2 == 0 { 0.45 } else { 0.65 }))
                                .rounded_md()
                                .bg(rgb(palette.control)),
                        )
                        .child(
                            div()
                                .mt_2()
                                .h_2()
                                .w(relative(0.28))
                                .rounded_md()
                                .bg(rgb(palette.control)),
                        ),
                )
        }))
}

const HOVER_FADE: Duration = Duration::from_millis(140);

/// A list retains two row indices, never an entry per track. Only pointer changes
/// start a short repaint; no timer runs while the pointer is still or absent.
#[derive(Default)]
pub(super) struct HoverHighlight {
    hovered: Option<usize>,
    previous: Option<(usize, f32)>,
    started: Option<std::time::Instant>,
}

impl HoverHighlight {
    fn progress(&self, now: std::time::Instant) -> f32 {
        self.started.map_or(1., |start| {
            (now.saturating_duration_since(start).as_secs_f32() / HOVER_FADE.as_secs_f32())
                .clamp(0., 1.)
        })
    }

    pub(super) fn set(&mut self, index: usize, hovered: bool, now: std::time::Instant) {
        if hovered && self.hovered == Some(index) || !hovered && self.hovered != Some(index) {
            return;
        }
        let progress = self.progress(now);
        self.previous = self
            .hovered
            .map(|old| {
                let from = self
                    .previous
                    .filter(|(id, _)| *id == old)
                    .map_or(0., |(_, alpha)| alpha);
                (old, from + (1. - from) * progress)
            })
            .or_else(|| {
                self.previous
                    .map(|(old, alpha)| (old, alpha * (1. - progress)))
            });
        self.hovered = hovered.then_some(index);
        self.started = Some(now);
    }

    pub(super) fn transition(
        &self,
        index: usize,
        now: std::time::Instant,
    ) -> Option<HoverTransition> {
        let target = if self.hovered == Some(index) { 1. } else { 0. };
        let from = self
            .previous
            .filter(|(old, _)| *old == index)
            .map_or(0., |(_, alpha)| alpha);
        if target == 0. && from == 0. {
            return None;
        }
        let progress = self.progress(now);
        Some(HoverTransition {
            from: from + (target - from) * progress,
            target,
            remaining: HOVER_FADE.mul_f32(1. - progress),
        })
    }
}

pub(super) struct HoverTransition {
    from: f32,
    target: f32,
    remaining: Duration,
}

impl HoverTransition {
    pub(super) fn color(
        self,
        window: &mut Window,
        base: u32,
        highlight: u32,
        reduce_motion: bool,
    ) -> gpui_kit::Rgba {
        self.color_over(window, rgb(base), rgb(highlight), reduce_motion)
    }

    /// Like [`Self::color`], for fills that may be see-through. Pick a `base`
    /// with the highlight's own colour when it is clear, so the fade does not
    /// pass through a darker or lighter tone on the way.
    pub(super) fn color_over(
        self,
        window: &mut Window,
        base: gpui_kit::Rgba,
        highlight: gpui_kit::Rgba,
        reduce_motion: bool,
    ) -> gpui_kit::Rgba {
        if !reduce_motion && !self.remaining.is_zero() {
            let view = window.current_view();
            window.on_next_frame(move |_, cx| cx.notify(view));
        }
        let amount = if reduce_motion {
            self.target
        } else {
            self.from
        };
        let mix = |a: f32, b: f32| a + (b - a) * amount;
        gpui_kit::Rgba {
            r: mix(base.r, highlight.r),
            g: mix(base.g, highlight.g),
            b: mix(base.b, highlight.b),
            a: mix(base.a, highlight.a),
        }
    }

    pub(super) fn apply<T: Styled + IntoElement + 'static>(
        self,
        row: T,
        window: &mut Window,
        base: u32,
        highlight: u32,
        reduce_motion: bool,
    ) -> AnyElement {
        self.apply_over(row, window, rgb(base), rgb(highlight), reduce_motion)
    }

    pub(super) fn apply_over<T: Styled + IntoElement + 'static>(
        self,
        row: T,
        window: &mut Window,
        base: gpui_kit::Rgba,
        highlight: gpui_kit::Rgba,
        reduce_motion: bool,
    ) -> AnyElement {
        // Only the color changes: pointer tracking and nested controls retain identity.
        row.bg(self.color_over(window, base, highlight, reduce_motion))
            .into_any_element()
    }
}

/// The faint band under every other song row. It is a veil of the page's
/// opposite tone, so it also reads over a cover colour.
pub(super) fn row_stripe(palette: CadencePalette) -> gpui_kit::Rgba {
    let surface = palette.surface;
    let brightness = ((surface >> 16) & 0xff) + ((surface >> 8) & 0xff) + (surface & 0xff);
    if brightness < 384 {
        gpui_kit::rgba(0xffffff0a)
    } else {
        gpui_kit::rgba(0x00000009)
    }
}

/// The fill of a song row that is playing or under the pointer: a see-through
/// wash of light on a dark page, or of shade on a light one, so the colour of
/// the page and a cover's wash show through instead of a flat grey patch.
pub(super) fn row_glass(palette: CadencePalette, selected: bool) -> gpui_kit::Rgba {
    if palette.apple() {
        return if selected {
            apple::veil_strong(palette)
        } else {
            apple::veil(palette)
        };
    }
    if palette.new_look() {
        return if selected {
            new_look::veil_strong(palette)
        } else {
            new_look::veil(palette)
        };
    }
    let surface = palette.surface;
    let dark = ((surface >> 16) & 0xff) + ((surface >> 8) & 0xff) + (surface & 0xff) < 384;
    match (dark, selected) {
        (true, true) => gpui_kit::rgba(0xffffff1c),
        (true, false) => gpui_kit::rgba(0xffffff12),
        (false, true) => gpui_kit::rgba(0x00000017),
        (false, false) => gpui_kit::rgba(0x0000000d),
    }
}

#[cfg(test)]
mod hover_tests {
    use super::*;

    #[test]
    fn a_selected_row_is_stronger_than_a_hovered_one_and_never_opaque() {
        for palette in [CadencePalette::DARK, CadencePalette::LIGHT] {
            let selected = row_glass(palette, true);
            let hovered = row_glass(palette, false);
            assert!(selected.a > hovered.a);
            assert!(selected.a < 0.2, "a page must show through the row");
        }
    }

    #[test]
    fn interrupted_hover_is_continuous_and_settles_without_frame_demand() {
        let mut hover = HoverHighlight::default();
        let start = std::time::Instant::now();
        hover.set(0, true, start);
        let halfway = start + HOVER_FADE / 2;
        let before = hover.transition(0, halfway).unwrap().from;
        hover.set(0, false, halfway);
        assert_eq!(hover.transition(0, halfway).unwrap().from, before);
        let returning = halfway + HOVER_FADE / 2;
        let faded = hover.transition(0, returning).unwrap().from;
        hover.set(0, true, returning);
        assert_eq!(hover.transition(0, returning).unwrap().from, faded);
        let settled = hover.transition(0, returning + HOVER_FADE).unwrap();
        assert_eq!(settled.from, 1.);
        assert!(settled.remaining.is_zero());
        // Repeated hover reports don't restart a completed transition.
        hover.set(0, true, returning + HOVER_FADE);
        assert!(
            hover
                .transition(0, returning + HOVER_FADE)
                .unwrap()
                .remaining
                .is_zero()
        );
        hover.set(0, false, returning + HOVER_FADE);
        assert_eq!(
            hover
                .transition(0, returning + HOVER_FADE * 2)
                .unwrap()
                .from,
            0.
        );
    }
}

/// Local pointer feedback keeps the control's layout and hit target fixed.
/// Only release interpolates; keyboard activation never enters pointer state.
#[derive(gpui_kit::IntoElement)]
pub(super) struct PressFeedback {
    id: ElementId,
    control: AnyElement,
}
#[derive(Default)]
struct PointerPress {
    down: bool,
}

pub(super) fn press_feedback(id: impl Into<ElementId>, control: impl IntoElement) -> PressFeedback {
    PressFeedback {
        id: id.into(),
        control: control.into_any_element(),
    }
}

impl gpui_kit::RenderOnce for PressFeedback {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let id = self.id.clone();
        window.with_id(self.id, |window| {
            let state = window.use_keyed_state("pointer-press", cx, |_, _| PointerPress::default());
            if !window.is_window_active() && state.read(cx).down {
                state.update(cx, |state, _| state.down = false);
            }
            let down = state.read(cx).down;
            let opacity = gpui_kit::base::transition(
                "press-release",
                if down { 0.90 } else { 1. },
                gpui_kit::base::Transition::new(if down {
                    Duration::ZERO
                } else {
                    Duration::from_millis(100)
                })
                .ease(gpui_kit::ease_out_quint()),
                window,
                cx,
            );
            let view = window.current_view();
            let pressed = state.clone();
            let released = state.clone();
            let departed = state.clone();
            div()
                .id(id)
                .flex_none()
                .flex()
                .items_center()
                .opacity(opacity)
                .on_mouse_down(gpui_kit::MouseButton::Left, move |_, _, cx| {
                    pressed.update(cx, |state, _| state.down = true);
                    cx.notify(view);
                })
                .on_mouse_up(gpui_kit::MouseButton::Left, move |_, _, cx| {
                    released.update(cx, |state, _| state.down = false);
                    cx.notify(view);
                })
                .on_hover(move |hovered, _, cx| {
                    if !*hovered && departed.read(cx).down {
                        departed.update(cx, |state, _| state.down = false);
                        cx.notify(view);
                    }
                })
                .on_mouse_up_out(gpui_kit::MouseButton::Left, move |_, _, cx| {
                    if state.read(cx).down {
                        state.update(cx, |state, _| state.down = false);
                        cx.notify(view);
                    }
                })
                .child(self.control)
        })
    }
}
