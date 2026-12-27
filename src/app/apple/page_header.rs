//! What an album, a playlist or a collection opens with: the cover, the kind,
//! the name, a line about it and the row of buttons.

use super::*;
use gpui_kit::TestSupportExt as _;

const COVER: Rems = Rems(184. / 16.);
/// The cover in a page too narrow for the whole one.
const COVER_COMPACT: Rems = Rems(132. / 16.);
/// Names longer than this take the smaller title size.
const LONG_NAME: usize = 24;

/// The cover's size in this window.
pub(in crate::app) fn cover_size(window: &Window, cx: &App) -> Rems {
    if new_look::is_compact_page(window, cx) {
        COVER_COMPACT
    } else {
        COVER
    }
}

/// A cover lifted off the page by one soft shadow.
pub(in crate::app) fn cover(art: impl IntoElement) -> Div {
    div()
        .flex_none()
        .rounded(rems(8.))
        .shadow(vec![
            gpui_kit::BoxShadow::new(px(0.), px(8.), gpui_kit::rgba(0x0000002e).into())
                .blur_radius(px(20.)),
        ])
        .child(art)
}

/// A square cover for a collection with no picture and no tile of its own.
pub(in crate::app) fn glyph_tile(glyph: CadenceIcon, side: Rems) -> Div {
    div()
        .flex_none()
        .size(side)
        .rounded(rems(8.))
        .flex()
        .items_center()
        .justify_center()
        .bg(gpui_kit::linear_gradient(
            160.,
            gpui_kit::linear_color_stop(rgb(0x54606B), 0.),
            gpui_kit::linear_color_stop(rgb(0x20262C), 1.),
        ))
        .child(components::icon(glyph, side * 0.36, 0xFFFFFF))
}

/// The page's own header. `actions` is the row under it, Play first.
pub(in crate::app) fn header(
    palette: CadencePalette,
    cover: impl IntoElement,
    kind: &'static str,
    title: SharedString,
    detail: impl IntoElement,
    actions: impl IntoElement,
) -> Div {
    let long = title.chars().count() > LONG_NAME;
    let (size, line) = if long { (29., 34.) } else { (40., 46.) };
    div()
        .w_full()
        .flex_none()
        .flex()
        .flex_col()
        .pt(rems(4.))
        .child(
            div()
                .flex()
                .items_end()
                .gap(rems(22.))
                .mb(rems(20.))
                .child(cover)
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .text_size(rems(13.))
                        .text_color(rgb(palette.text))
                        .child(kind)
                        .child(
                            div()
                                .id("page-title")
                                .w_full()
                                .mt(rems(2.))
                                .mb(rems(8.))
                                .text_size(rems(size))
                                .line_height(rems(line))
                                .font_weight(gpui_kit::FontWeight::BOLD)
                                .text_color(rgb(palette.text_primary))
                                .text_ellipsis()
                                .line_clamp(2)
                                .child(title)
                                .test_support(),
                        )
                        .child(detail),
                ),
        )
        .child(
            div()
                .flex()
                .items_center()
                .gap(rems(12.))
                .mb(rems(16.))
                .child(actions),
        )
}

/// "By you • 8 songs, 25 min", from whichever parts are known.
pub(in crate::app) fn detail_line(parts: &[String]) -> String {
    parts
        .iter()
        .filter(|part| !part.is_empty())
        .map(String::as_str)
        .collect::<Vec<_>>()
        .join(" \u{2022} ")
}

/// "8 songs, 25 min". The length is left out until every song is known.
pub(in crate::app) fn songs_line(count: usize, known_ms: Option<u64>) -> String {
    let songs = if count == 1 {
        "1 song".to_owned()
    } else {
        format!("{count} songs")
    };
    match known_ms.map(|ms| ms.div_ceil(60_000)) {
        None | Some(0) => songs,
        Some(minutes) if minutes < 60 => format!("{songs}, {minutes} min"),
        Some(minutes) if minutes % 60 == 0 => format!("{songs}, {} h", minutes / 60),
        Some(minutes) => format!("{songs}, {} h {} min", minutes / 60, minutes % 60),
    }
}

#[cfg(test)]
mod tests {
    use super::{detail_line, songs_line};

    #[test]
    fn the_detail_line_says_only_what_is_known() {
        assert_eq!(songs_line(1, None), "1 song");
        assert_eq!(songs_line(8, Some(25 * 60_000)), "8 songs, 25 min");
        assert_eq!(songs_line(30, Some(125 * 60_000)), "30 songs, 2 h 5 min");
        assert_eq!(songs_line(15, Some(60 * 60_000)), "15 songs, 1 h");
        assert_eq!(songs_line(0, Some(0)), "0 songs");
        assert_eq!(
            detail_line(&["By you".into(), String::new(), "2 songs".into()]),
            "By you \u{2022} 2 songs"
        );
    }
}
