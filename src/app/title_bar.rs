//! Sonder's own minimise, maximise and close, where New on Windows has no
//! system title bar: the controls, the space that moves the window, and the
//! message that shows or hides the system's bar.
//!
//! Windows asks GPUI what is under the pointer, so these are ordinary elements
//! marked with a window control area: Windows itself moves, maximises and
//! closes the window, with its snap layouts and system menu.

use super::*;
use gpui_kit::TestSupportExt as _;
use gpui_kit::WindowControlArea;
use gpui_kit::component::Icon;

/// The width of one control's cell, which is the toolbar's full height.
const CONTROL_WIDTH: Rems = Rems(2.875);
/// The room between the account button and the controls.
const CONTROL_GAP: Rems = Rems(0.75);
/// Close's fill under the pointer, the red Windows uses.
const CLOSE_HOVER: u32 = 0xC42B1C;

#[cfg(test)]
thread_local! {
    static FORCED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Lets tests and preview renders draw the controls on a system that keeps its
/// own title bar. It holds for the calling thread.
#[cfg(test)]
pub(super) fn force(on: bool) {
    FORCED.set(on);
}

fn forced() -> bool {
    #[cfg(test)]
    {
        FORCED.get()
    }
    #[cfg(not(test))]
    {
        false
    }
}

/// Whether the main window has Sonder's own controls in place of the system's
/// title bar: New, No frame and Apple on Windows.
pub(super) fn own_window_controls(style: ThemeStyle) -> bool {
    matches!(
        style,
        ThemeStyle::New | ThemeStyle::NoFrame | ThemeStyle::Apple
    ) && (cfg!(target_os = "windows") || forced())
}

/// The room the toolbar keeps free for the controls and the gap before them.
pub(super) fn reserved_width() -> Rems {
    CONTROL_WIDTH * 3. + CONTROL_GAP
}

/// The empty parts of the top row, which move the window. Painted before the
/// sidebar and the toolbar, so everything over it that takes a click must
/// occlude.
pub(super) fn drag_area(height: Rems) -> impl IntoElement {
    div()
        .id("window-drag")
        .test_support()
        .absolute()
        .top_0()
        .left_0()
        .right_0()
        .h(height)
        .window_control_area(WindowControlArea::Drag)
}

/// Tells Windows to hide the main window's system title bar, or show it again.
/// The vendored GPUI platform handles the message; see its `CADENCE_PATCH.md`.
/// Posted, never sent: a sent message would re-enter GPUI while the app is
/// borrowed.
pub(super) fn set_system_title_bar_hidden(window: &Window, hidden: bool) {
    #[cfg(target_os = "windows")]
    {
        use windows_sys::Win32::UI::WindowsAndMessaging::{PostMessageW, RegisterWindowMessageW};
        let name = windows_sys::core::w!("Sonder.GpuiTitleBar.v1");
        let message = unsafe { RegisterWindowMessageW(name) };
        if message != 0
            && let Some(hwnd) = windows::hwnd(window)
            && unsafe { PostMessageW(hwnd, message, usize::from(hidden), 0) } == 0
        {
            log::warn!("could not switch the window's title bar");
        }
    }
    #[cfg(not(target_os = "windows"))]
    let _ = (window, hidden);
}

/// Maximises the window, or restores a maximised one. Only screen readers take
/// this path: a pointer's click is Windows' own.
fn toggle_maximize(window: &mut Window) {
    #[cfg(target_os = "windows")]
    {
        use windows_sys::Win32::UI::WindowsAndMessaging::{
            SW_MAXIMIZE, SW_RESTORE, ShowWindowAsync,
        };
        if let Some(hwnd) = windows::hwnd(window) {
            let show = if window.is_maximized() {
                SW_RESTORE
            } else {
                SW_MAXIMIZE
            };
            unsafe { ShowWindowAsync(hwnd, show) };
        }
    }
    #[cfg(not(target_os = "windows"))]
    window.zoom_window();
}

#[derive(Clone, Copy)]
enum Control {
    Minimize,
    Maximize,
    Close,
}

/// The three controls in the window's top right corner. Each cell reaches the
/// top edge, and Close the right edge, so the corner closes the window.
pub(super) fn controls(
    palette: CadencePalette,
    ink: u32,
    inset: Rems,
    window: &Window,
) -> impl IntoElement {
    let maximized = window.is_maximized();
    let active = window.is_window_active();
    let cell = |control: Control| {
        let (id, label, area, glyph) = match control {
            Control::Minimize => (
                "window-minimize",
                "Minimize",
                WindowControlArea::Min,
                CadenceIcon::WindowMinimize,
            ),
            Control::Maximize => (
                "window-maximize",
                if maximized { "Restore" } else { "Maximize" },
                WindowControlArea::Max,
                if maximized {
                    CadenceIcon::WindowRestore
                } else {
                    CadenceIcon::WindowMaximize
                },
            ),
            Control::Close => (
                "window-close",
                "Close",
                WindowControlArea::Close,
                CadenceIcon::WindowClose,
            ),
        };
        let close = matches!(control, Control::Close);
        let fill = if close {
            rgb(CLOSE_HOVER)
        } else if palette.apple() {
            apple::veil(palette)
        } else {
            new_look::veil(palette)
        };
        div()
            .id(id)
            .test_support()
            .role(gpui_kit::Role::Button)
            .aria_label(label)
            .group(id)
            .occlude()
            .window_control_area(area)
            .map(|cell| {
                // Apple's row is taller and its buttons closer together.
                if palette.apple() {
                    cell.w(Rems(2.5)).h(apple::TOP_ROW_HEIGHT)
                } else {
                    cell.w(CONTROL_WIDTH).h(tokens::TOOLBAR_HEIGHT)
                }
            })
            .flex()
            .items_center()
            .justify_center()
            .on_a11y_action(gpui_kit::AccessibleAction::Click, move |_, window, cx| {
                match control {
                    Control::Minimize => window.minimize_window(),
                    Control::Maximize => toggle_maximize(window),
                    // As the close action does: not while sign-in is locked on top.
                    Control::Close => {
                        if services::AppServices::onboarding_window(cx).is_none() {
                            window.remove_window();
                        }
                    }
                }
            })
            .child(
                div()
                    .size(Rems(2.25))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(Rems(0.625))
                    .text_color(rgb(ink))
                    .opacity(if active { 1. } else { 0.4 })
                    .group_hover(id, move |style| {
                        let style = style.bg(fill).opacity(1.);
                        if close {
                            style.text_color(rgb(0xFFFFFF))
                        } else {
                            style
                        }
                    })
                    .child(Icon::new(glyph).size(Rems(0.625))),
            )
    };
    div()
        .absolute()
        .top_0()
        .right(inset)
        .flex()
        .child(cell(Control::Minimize))
        .child(cell(Control::Maximize))
        .child(cell(Control::Close))
}
