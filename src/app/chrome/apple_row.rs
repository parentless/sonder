//! Apple's row over every page: back and forward, search, the window's few
//! other doors and the account. It floats over the page, so it looks the same
//! on all of them and the search bar never moves.

use super::*;

/// What the row has to be told about the window around it.
#[derive(Clone, Copy, Default, PartialEq)]
pub(in crate::app) struct AppleRow {
    pub(in crate::app) can_back: bool,
    pub(in crate::app) can_forward: bool,
    /// The width the row does not get: the sidebar, and a panel beside.
    pub(in crate::app) taken: Rems,
    /// The page's picture reaches under the row.
    pub(in crate::app) over_photo: bool,
}

/// The narrowest row, in interface units, that keeps the equalizer's button.
const EQUALIZER_ROOM: f32 = 36.;
/// The search field's width with room to spare.
const SEARCH_WIDTH: Rems = Rems(387. / 16.);
/// A window button's width in this row.
const WINDOW_BUTTON: Rems = Rems(2.5);

/// The narrowest row, in interface units, that fits the whole question.
const QUESTION_ROOM: f32 = 37.;

/// The width the row gets, in interface units.
fn row_room(row: AppleRow, window: &Window) -> f32 {
    let rem = window.rem_size();
    (window.viewport_size().width - row.taken.to_pixels(rem)) / rem
}

/// What the empty search field says.
pub(super) fn search_prompt(row: AppleRow, window: &Window) -> &'static str {
    if row_room(row, window) < QUESTION_ROOM {
        "Search"
    } else {
        "What do you want to play?"
    }
}

/// The room the window's own buttons take at the right of the window.
pub(in crate::app) fn window_buttons_width() -> Rems {
    WINDOW_BUTTON * 3.
}

/// The search field's pill.
pub(super) fn search_frame(palette: CadencePalette, focused: bool) -> Div {
    div()
        .flex()
        .items_center()
        .rounded_full()
        .border_1()
        .border_color(if focused {
            rgb(palette.focus_ring)
        } else {
            gpui_kit::rgba(0)
        })
        .bg(rgb(palette.control))
        .pl(apple::rems(9.))
        .pr(apple::rems(12.))
}

/// One of the row's round, quiet buttons.
fn door(
    palette: CadencePalette,
    id: &'static str,
    label: &'static str,
    glyph: CadenceIcon,
    ink: u32,
) -> gpui_kit::Stateful<Div> {
    components::control(palette, div().id(id))
        .aria_label(label)
        .flex_none()
        .size(apple::rems(30.))
        .flex()
        .items_center()
        .justify_center()
        .rounded_full()
        .hover(move |style| style.bg(apple::veil(palette)))
        .active(|style| style.opacity(0.82))
        .tooltip(move |window, cx| {
            gpui_kit::component::tooltip::Tooltip::new(label).build(window, cx)
        })
        .child(components::icon(glyph, apple::rems(18.), ink))
}

impl Toolbar {
    pub(in crate::app) fn set_apple_row(&mut self, row: AppleRow, cx: &mut Context<Self>) {
        if self.apple != row {
            self.apple = row;
            cx.notify();
        }
    }

    pub(super) fn apple_row(
        &mut self,
        palette: CadencePalette,
        menu_progress: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let state = self.apple;
        let own_controls = title_bar::own_window_controls(palette.style);
        // Over the artist's picture the row has no ground of its own until the
        // page has moved on, and then it takes the page's.
        let docked = if self.route == Route::Artist {
            self.artist_header
                .as_ref()
                .map_or(0., |header| header.read(cx).docked())
        } else {
            0.
        };
        let on_photo = state.over_photo && docked < 0.5;
        let ink = if on_photo {
            0xFFFFFF
        } else {
            apple::icon_ink(palette)
        };
        let room = row_room(state, window);
        let arrow = |id: &'static str,
                     label: &'static str,
                     glyph,
                     on: bool,
                     event: fn() -> ToolbarEvent| {
            let fill = if on_photo {
                gpui_kit::rgba(0x00000066)
            } else {
                apple::veil_strong(palette)
            };
            let glyph = components::icon(glyph, apple::rems(16.), ink);
            let face = |button: gpui_kit::Stateful<Div>| {
                button
                    .test_support()
                    .flex_none()
                    .size(apple::rems(28.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded_full()
                    .bg(fill)
                    .when(own_controls, |button| button.occlude())
            };
            if on {
                face(components::control(palette, div().id(id)))
                    .aria_label(label)
                    .hover(|style| style.opacity(0.82))
                    .child(glyph)
                    .on_click(cx.listener(move |_, _, _, cx| cx.emit(event())))
            } else {
                // GPUI has no disabled state to report, so the name says it.
                face(div().id(id))
                    .role(gpui_kit::Role::Button)
                    .aria_label(format!("{label}, unavailable"))
                    .opacity(0.45)
                    .child(glyph)
            }
        };
        let back = arrow(
            "detail-back",
            "Back",
            CadenceIcon::ChevronLeft,
            state.can_back,
            || ToolbarEvent::Back,
        );
        let forward = arrow(
            "history-forward",
            "Forward",
            CadenceIcon::ChevronRight,
            state.can_forward,
            || ToolbarEvent::Forward,
        );
        let profile_name = self.profile_name(cx);
        let artwork = self
            .session
            .read(cx)
            .profile()
            .and_then(|profile| profile.artwork_url.clone());
        let search = self
            .search_field(palette, false, window, cx)
            .into_any_element();

        div()
            .h(apple::TOP_ROW_HEIGHT)
            .w_full()
            .flex()
            .items_center()
            .pl(apple::PAGE_SIDE)
            .when(docked > 0., |row| {
                row.bg(rgb(palette.surface).opacity(docked))
            })
            .child(back)
            .child(div().flex_none().ml(apple::rems(7.)).child(forward))
            .child(
                div()
                    .flex()
                    .flex_initial()
                    .w(SEARCH_WIDTH)
                    .max_w(gpui_kit::relative(0.44))
                    .min_w(apple::rems(130.))
                    .ml(apple::rems(14.))
                    .child(search),
            )
            .child(div().flex_1().min_w(apple::rems(8.)))
            .child(
                door(
                    palette,
                    "mini-player-toggle",
                    "Mini player",
                    CadenceIcon::MiniPlayer,
                    ink,
                )
                .when(own_controls, |door| door.occlude())
                .on_click(|_, _, cx| windows::toggle_mini_player(cx))
                .test_support(),
            )
            .when(room >= EQUALIZER_ROOM, |row| {
                row.child(
                    door(
                        palette,
                        "equalizer",
                        "Equalizer",
                        CadenceIcon::Waveform,
                        ink,
                    )
                    .ml(apple::rems(6.))
                    .when(own_controls, |door| door.occlude())
                    .on_click(cx.listener(|_, _, _, cx| cx.emit(ToolbarEvent::OpenEqualizer)))
                    .test_support(),
                )
            })
            .child(
                door(palette, "settings", "Settings", CadenceIcon::Settings, ink)
                    .ml(apple::rems(6.))
                    .when(own_controls, |door| door.occlude())
                    .on_click(cx.listener(|_, _, _, cx| cx.emit(ToolbarEvent::OpenSettings)))
                    .test_support(),
            )
            .child(
                div()
                    .relative()
                    .flex_none()
                    .ml(apple::rems(12.))
                    .child(
                        components::control(palette, div().id("account"))
                            .test_support()
                            .aria_label(if self.whats_new_unseen {
                                "Account, see what’s new"
                            } else {
                                "Account"
                            })
                            .relative()
                            .size(apple::rems(27.))
                            .rounded_full()
                            .flex()
                            .items_center()
                            .justify_center()
                            .bg(rgb(apple::AVATAR_RED))
                            .text_color(rgb(0xFFFFFF))
                            .text_size(apple::rems(11.))
                            .font_weight(gpui_kit::FontWeight::BOLD)
                            .when(own_controls, |avatar| avatar.occlude())
                            .child(match artwork.as_deref() {
                                Some(url) => components::profile_avatar(
                                    Some(url),
                                    components::initials(&profile_name),
                                    window,
                                )
                                .into_any_element(),
                                None => div()
                                    .child(components::initials(&profile_name))
                                    .into_any_element(),
                            })
                            // The faint ring, over the picture's edge.
                            .child(
                                div()
                                    .absolute()
                                    .inset_0()
                                    .rounded_full()
                                    .border_2()
                                    .border_color(gpui_kit::rgba(if palette.dark {
                                        0xFFFFFF26
                                    } else {
                                        0xFFFFFF80
                                    })),
                            )
                            .when(self.whats_new_unseen, |avatar| {
                                avatar.child(
                                    div()
                                        .absolute()
                                        .top(apple::rems(-1.))
                                        .right(apple::rems(-1.))
                                        .size(apple::rems(9.))
                                        .rounded_full()
                                        .border_2()
                                        .border_color(rgb(palette.surface))
                                        .bg(rgb(palette.accent_text)),
                                )
                            })
                            .on_click(cx.listener(|this, _, _, cx| this.toggle_menu(cx))),
                    )
                    .when(self.menu_open || menu_progress > 0.001, |anchor| {
                        anchor.child(deferred(self.account_menu(palette, menu_progress, cx)))
                    }),
            )
            // The window's buttons are drawn over everything by the workspace,
            // left of a panel that stands beside; the row only keeps their
            // room.
            .child(div().flex_none().w(if own_controls {
                window_buttons_width() + apple::rems(12.)
            } else {
                apple::PAGE_SIDE
            }))
            .into_any_element()
    }
}
