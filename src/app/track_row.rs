use super::*;
use gpui_kit::TestSupportExt as _;

use gpui_kit::ClickEvent;

/// Breathing room between the Title column and whatever follows it.
pub(super) const COLUMN_GUTTER: Rems = Rems(1.);
/// The fixed columns; Title and Album flex to share whatever remains.
pub(super) const INDEX_COLUMN_WIDTH: Rems = Rems(2.75);
pub(super) const TIME_COLUMN_WIDTH: Rems = Rems(3.75);
/// The heart that appears to the left of the time. Always reserved, so hovering
/// a row never moves its columns.
pub(super) const LIKE_COLUMN_WIDTH: Rems = Rems(2.25);
/// How far the actions menu drops below its trigger, and the room it keeps
/// from the window edges.
const ACTIONS_MENU_OFFSET: Rems = Rems(0.25);
const ACTIONS_MENU_WINDOW_MARGIN: Rems = Rems(0.5);

/// A row's columns: the side padding, the number, the room after the title,
/// the heart, the time, and how much wider the title is than the album.
#[derive(Clone, Copy)]
struct Columns {
    side: Rems,
    index: Rems,
    gutter: Rems,
    like: Rems,
    time: Rems,
    title_grow: f32,
}

fn columns(palette: CadencePalette, narrow: bool) -> Columns {
    if palette.apple() {
        Columns {
            side: Rems(0.),
            index: apple::rems(38.),
            gutter: COLUMN_GUTTER,
            like: apple::rems(34.),
            time: apple::rems(48.),
            title_grow: 1.4,
        }
    } else if narrow {
        Columns {
            side: Rems(0.5),
            index: Rems(2.),
            gutter: Rems(0.25),
            like: Rems(2.),
            time: Rems(3.),
            title_grow: 1.,
        }
    } else {
        Columns {
            side: Rems(0.75),
            index: INDEX_COLUMN_WIDTH,
            gutter: COLUMN_GUTTER,
            like: LIKE_COLUMN_WIDTH,
            time: TIME_COLUMN_WIDTH,
            title_grow: 1.,
        }
    }
}

/// A flexible column that takes `grow` shares of the spare width.
fn share(grow: f32) -> Div {
    let mut column = div().flex_1().min_w_0();
    column.style().flex_grow = Some(grow);
    column
}

/// The column header for a track list. Lives beside `TrackRow` so the fixed
/// columns cannot drift out of step with the rows they label.
/// With `plays`, the column where the album goes counts plays instead, and
/// needs no title.
pub(super) fn track_list_header(
    palette: CadencePalette,
    compact: bool,
    plays: bool,
    xray: bool,
) -> impl IntoElement {
    let columns = columns(palette, false);
    div()
        .id("track-list-header")
        .test_support()
        .flex_none()
        .px(columns.side)
        .flex()
        .items_center()
        .text_color(rgb(palette.text_muted))
        .map(|header| {
            if palette.apple() {
                header
                    .h(apple::rems(30.))
                    .mb(apple::rems(6.))
                    .border_b_1()
                    .border_color(rgb(palette.border))
                    .text_size(apple::rems(11.5))
            } else {
                header
                    .h_10()
                    .text_size(tokens::BODY_TEXT)
                    .font_weight(gpui_kit::FontWeight::SEMIBOLD)
            }
        })
        .child(div().w(columns.index).flex_none().text_center().child("#"))
        .child(share(columns.title_grow).pr(columns.gutter).child("Title"))
        .when(!compact, |header| {
            header.child(if xray {
                xray_cells(
                    div().flex_1().min_w_0().overflow_hidden(),
                    "BPM".into_any_element(),
                    "Key".into_any_element(),
                    "Energy".into_any_element(),
                )
            } else {
                div()
                    .flex_1()
                    .min_w_0()
                    .child(if plays { "" } else { "Album" })
            })
        })
        .child(div().w(columns.like).flex_none())
        .child(
            div()
                .w(columns.time)
                .flex_none()
                .flex()
                .items_center()
                .justify_end()
                .pr_2()
                .child("Time"),
        )
}

const XRAY_BPM_WIDTH: Rems = Rems(4.);
const XRAY_KEY_WIDTH: Rems = Rems(8.);
const XRAY_ENERGY_WIDTH: Rems = Rems(6.);

/// The three X-ray columns, in the space the album column has. The header and
/// the rows both lay them out here, so they cannot drift apart.
fn xray_cells<E: ParentElement + Styled>(
    frame: E,
    bpm: AnyElement,
    key: AnyElement,
    energy: AnyElement,
) -> E {
    frame
        .flex()
        .items_center()
        .child(div().w(XRAY_BPM_WIDTH).flex_none().child(bpm))
        .child(div().w(XRAY_KEY_WIDTH).flex_none().child(key))
        .child(div().w(XRAY_ENERGY_WIDTH).flex_none().child(energy))
}

/// One song's X-ray cells: tempo, key and an energy bar. Empty until Spotify
/// has answered for the song.
fn xray_row(
    palette: CadencePalette,
    index: usize,
    features: Option<crate::xray::AudioFeatures>,
) -> AnyElement {
    let frame = div()
        .id(("track-xray", index))
        .test_support()
        .flex_1()
        .min_w_0()
        .overflow_hidden()
        .text_size(tokens::BODY_TEXT)
        .text_color(rgb(palette.text_muted));
    let Some(features) = features else {
        return frame.into_any_element();
    };
    let key = features.key_name().map_or_else(
        || div().into_any_element(),
        |name| {
            div()
                .flex()
                .items_baseline()
                .gap_2()
                .child(div().text_color(rgb(palette.text)).child(name))
                .children(
                    features
                        .camelot()
                        .map(|code| div().text_size(tokens::CAPTION_TEXT).child(code)),
                )
                .into_any_element()
        },
    );
    let bar = div()
        .w(Rems(4.))
        .h(Rems(0.375))
        .rounded_full()
        .bg(rgb(palette.control))
        .child(
            div()
                .h_full()
                .rounded_full()
                .w(relative(features.energy.clamp(0., 1.)))
                .bg(rgb(palette.text_muted)),
        )
        .into_any_element();
    xray_cells(
        frame,
        div()
            .text_color(rgb(palette.text))
            .child(features.bpm().to_string())
            .into_any_element(),
        key,
        bar,
    )
    .into_any_element()
}

/// A bar standing where one line of text will be. It reserves the line with
/// invisible text of the same size, so the box is exactly the height (and, for
/// `Fixed`, the width) the real text takes, and the bar sits inside it.
enum Placeholder {
    /// As wide as this sample text.
    Fixed(&'static str),
    /// This fraction of the column.
    Fraction(f32),
}

fn placeholder_line(palette: CadencePalette, size: Rems, width: Placeholder) -> Div {
    let (sample, bar) = match width {
        Placeholder::Fixed(sample) => (sample, relative(1.)),
        Placeholder::Fraction(fraction) => ("M", relative(fraction)),
    };
    div()
        .relative()
        .text_size(size)
        .child(div().opacity(0.).child(sample))
        .child(
            div().absolute().inset_0().flex().items_center().child(
                div()
                    .h(relative(0.62))
                    .w(bar)
                    .rounded_md()
                    .bg(rgb(palette.control)),
            ),
        )
}

/// A row standing where a track will be, laid out exactly as `TrackRow` lays
/// it out: the same height, columns and text boxes, with the row number
/// already in place. Static, so it costs nothing while it waits.
pub(super) fn track_skeleton_row(
    palette: CadencePalette,
    index: usize,
    compact: bool,
    dense: bool,
    artwork: bool,
) -> impl IntoElement {
    // A few lengths, so the rows do not look stamped from one mould.
    const TITLES: [f32; 6] = [0.52, 0.38, 0.64, 0.45, 0.58, 0.33];
    const ARTISTS: [f32; 4] = [0.3, 0.42, 0.24, 0.36];
    // The slot a row sits in has this much room above and below it, as in
    // `TrackRow`.
    let columns = columns(palette, false);
    let (height, slot_pad) = if palette.apple() {
        (apple::TRACK_ROW_HEIGHT, Rems(0.))
    } else if dense {
        (Rems(3.25), Rems(0.125))
    } else {
        (Rems(3.75), Rems(0.125))
    };
    div().w_full().flex_none().py(slot_pad).child(
        div()
            .w_full()
            .h(height)
            .px(columns.side)
            .flex()
            .items_center()
            .child(
                div()
                    .w(columns.index)
                    .h_8()
                    .flex_none()
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_size(tokens::BODY_TEXT)
                    .text_color(rgb(palette.text_muted))
                    .child((index + 1).to_string()),
            )
            .child(
                share(columns.title_grow)
                    .pr(columns.gutter)
                    .flex()
                    .items_center()
                    .gap_2p5()
                    // The cover, where the real row has one.
                    .when(artwork, |column| {
                        column.child(
                            div()
                                .flex_none()
                                .size(tokens::TRACK_ARTWORK.size)
                                .rounded(tokens::TRACK_ARTWORK.radius)
                                .bg(rgb(palette.control)),
                        )
                    })
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .child(placeholder_line(
                                palette,
                                tokens::BODY_TEXT,
                                Placeholder::Fraction(TITLES[index % TITLES.len()]),
                            ))
                            .child(placeholder_line(
                                palette,
                                Rems(0.75),
                                Placeholder::Fraction(ARTISTS[index % ARTISTS.len()]),
                            )),
                    ),
            )
            .when(!compact, |row| {
                row.child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .child(placeholder_line(
                            palette,
                            tokens::BODY_TEXT,
                            Placeholder::Fraction(0.5),
                        )),
                )
            })
            .child(div().w(columns.like).flex_none())
            .child(
                div()
                    .w(columns.time)
                    .flex_none()
                    .flex()
                    .items_center()
                    .justify_end()
                    .pr_2()
                    .text_size(tokens::BODY_TEXT)
                    .child(placeholder_line(
                        palette,
                        tokens::BODY_TEXT,
                        Placeholder::Fixed("0:00"),
                    )),
            ),
    )
}

/// A single line that ellipsizes at the column edge. Wrapping text with a
/// one-line clamp rather than `.truncate()`: GPUI's text-measure cache
/// never recomputes truncation for nowrap text first measured at indefinite
/// width (as happens inside nested flex), while a wrap-width change between
/// measure passes forces the recompute.
fn ellipsized_line() -> Div {
    div().text_ellipsis().line_clamp(1)
}

#[derive(Clone, Copy)]
pub(super) enum TrackNavigation {
    Artist(usize),
    Album,
}

type NavigationCallback = Rc<dyn Fn(&TrackNavigation, &mut Window, &mut App)>;

type RowCallback = Rc<dyn Fn(&ClickEvent, &mut Window, &mut App) + 'static>;
type HoverCallback = Box<dyn Fn(&bool, &mut Window, &mut App) + 'static>;
type ContextCallback = Box<dyn Fn(&gpui_kit::MouseDownEvent, &mut Window, &mut App) + 'static>;

/// One track in a list.
///
/// Stateless: the list that shows it decides whether it is current
/// or has its menu open, and supplies the behaviour as callbacks. The row never
/// reaches for the player or the library itself.
#[derive(IntoElement)]
pub(super) struct TrackRow {
    index: usize,
    track: model::Track,
    palette: CadencePalette,
    image_cache: Entity<image_cache::BoundedImageCache>,
    compact: bool,
    dense: bool,
    hide_artwork: bool,
    unnumbered: bool,
    /// The plays shown where the album would be: `Some` turns the column on,
    /// and holds nothing until Spotify has said.
    plays: Option<Option<u64>>,
    /// The X-ray cells shown where the album would be: `Some` turns them on,
    /// and holds nothing until Spotify has said.
    xray: Option<Option<crate::xray::AudioFeatures>>,
    /// Spotify found this song by its words, not its title or artist.
    lyrics: bool,
    current: bool,
    playing: bool,
    on_toggle_playback: Option<RowCallback>,
    /// Anchored to the pointer while the context menu is open.
    menu: Option<AnyElement>,
    on_play: Option<RowCallback>,
    /// Double click on the song that is already playing.
    on_restart: Option<RowCallback>,
    on_navigate: Option<NavigationCallback>,
    on_context_menu: Option<ContextCallback>,
    hover_transition: Option<components::HoverTransition>,
    on_hover: Option<HoverCallback>,
    /// Whether the song is liked and a like is in flight, with what a click
    /// does. `None` for songs that cannot be liked.
    like: Option<(bool, bool, RowCallback)>,
    menu_position: Option<gpui_kit::Point<Pixels>>,
    /// Sits on the faint band that marks every other row.
    striped: bool,
    /// In the queue's own card, which is too narrow for a page's columns.
    narrow: bool,
}

impl TrackRow {
    pub(super) fn new(
        index: usize,
        track: model::Track,
        palette: CadencePalette,
        image_cache: Entity<image_cache::BoundedImageCache>,
    ) -> Self {
        Self {
            index,
            track,
            palette,
            image_cache,
            compact: false,
            dense: false,
            hide_artwork: false,
            unnumbered: false,
            plays: None,
            xray: None,
            lyrics: false,
            current: false,
            playing: false,
            on_toggle_playback: None,
            menu: None,
            on_play: None,
            on_restart: None,
            on_navigate: None,
            on_context_menu: None,
            hover_transition: None,
            on_hover: None,
            like: None,
            menu_position: None,
            striped: false,
            narrow: false,
        }
    }

    pub(super) fn narrow(mut self, narrow: bool) -> Self {
        self.narrow = narrow;
        self
    }

    pub(super) fn hover_transition(
        mut self,
        transition: Option<components::HoverTransition>,
        callback: impl Fn(&bool, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.hover_transition = transition;
        self.on_hover = Some(Box::new(callback));
        self
    }

    pub(super) fn compact(mut self, compact: bool) -> Self {
        self.compact = compact;
        self
    }

    pub(super) fn lyrics(mut self, lyrics: bool) -> Self {
        self.lyrics = lyrics;
        self
    }

    pub(super) fn plays(mut self, plays: Option<Option<u64>>) -> Self {
        self.plays = plays;
        self
    }

    pub(super) fn xray(mut self, xray: Option<Option<crate::xray::AudioFeatures>>) -> Self {
        self.xray = xray;
        self
    }

    pub(super) fn hide_artwork(mut self, hide: bool) -> Self {
        self.hide_artwork = hide;
        self
    }

    pub(super) fn striped(mut self, striped: bool) -> Self {
        self.striped = striped;
        self
    }

    /// Leaves out the number column; the row itself still plays the song.
    pub(super) fn unnumbered(mut self, unnumbered: bool) -> Self {
        self.unnumbered = unnumbered;
        self
    }

    pub(super) fn dense(mut self, dense: bool) -> Self {
        self.dense = dense;
        self
    }

    /// Marks the row as the track currently playing, which also stops it
    /// responding to clicks.
    pub(super) fn current(mut self, current: bool) -> Self {
        self.current = current;
        self
    }

    pub(super) fn playback_control(
        mut self,
        playing: bool,
        handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.playing = playing;
        self.on_toggle_playback = Some(Rc::new(handler));
        self
    }

    pub(super) fn like(
        mut self,
        liked: bool,
        busy: bool,
        handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.like = Some((liked, busy, Rc::new(handler)));
        self
    }

    pub(super) fn menu(mut self, menu: Option<AnyElement>) -> Self {
        self.menu = menu;
        self
    }

    pub(super) fn on_restart(
        mut self,
        handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_restart = Some(Rc::new(handler));
        self
    }

    pub(super) fn on_play(
        mut self,
        handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_play = Some(Rc::new(handler));
        self
    }

    pub(super) fn navigation(
        mut self,
        handler: impl Fn(&TrackNavigation, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_navigate = Some(Rc::new(handler));
        self
    }

    fn navigation_link(
        &self,
        id: impl Into<ElementId>,
        target: TrackNavigation,
        text: AnyElement,
        window: &Window,
        keyboard: bool,
    ) -> AnyElement {
        let Some(handler) = self.on_navigate.clone() else {
            return text;
        };
        components::link(self.palette, id, window)
            .min_w_0()
            .justify_start()
            .tab_stop(keyboard)
            .on_click(move |event, window, cx| {
                cx.stop_propagation();
                if event.is_keyboard() || event.click_count() == 1 {
                    handler(&target, window, cx);
                }
            })
            .child(text)
            .into_any_element()
    }

    fn artist_line(&self, window: &Window) -> AnyElement {
        let text = |name: SharedString| ellipsized_line().child(name).into_any_element();
        if self.track.artists.is_empty() {
            return text(self.track.artist.clone());
        }
        let mut next = next_artist_credit(&self.track, 0);
        if next.is_none() {
            return text(self.track.artist.clone());
        }
        let fragment = |value: &str| {
            if value == ", " {
                SharedString::new_static(", ")
            } else {
                value.to_owned().into()
            }
        };
        let mut credits = div()
            .id(("track-artists", self.index))
            .flex()
            .min_w_0()
            .overflow_hidden();
        let mut cursor = 0;
        // Preserve the displayed credit verbatim, even when older metadata
        // contains references for only some collaborators. Match whole credits,
        // including artists whose actual names contain commas.
        while let Some((start, index)) = next {
            if start > cursor {
                credits = credits.child(text(fragment(&self.track.artist[cursor..start])));
            }
            let artist = &self.track.artists[index];
            credits = credits.child(self.navigation_link(
                ("track-artist", index),
                TrackNavigation::Artist(index),
                text(artist.name.clone()),
                window,
                true,
            ));
            cursor = start + artist.name.len();
            next = next_artist_credit(&self.track, cursor);
        }
        if cursor < self.track.artist.len() {
            credits = credits.child(text(self.track.artist[cursor..].to_owned().into()));
        }
        credits.into_any_element()
    }

    pub(super) fn context_menu(
        mut self,
        position: Option<gpui_kit::Point<Pixels>>,
        handler: impl Fn(&gpui_kit::MouseDownEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.menu_position = position;
        self.on_context_menu = Some(Box::new(handler));
        self
    }
}

/// The next reference that matches a whole displayed credit. Borrowed string
/// scans avoid fetching metadata or retaining another copy of a track's names.
fn next_artist_credit(track: &model::Track, cursor: usize) -> Option<(usize, usize)> {
    track
        .artists
        .iter()
        .enumerate()
        .filter(|(_, artist)| artist.source_id.is_some() && !artist.name.is_empty())
        .filter_map(|(index, artist)| {
            track.artist[cursor..]
                .match_indices(artist.name.as_ref())
                .map(|(offset, _)| cursor + offset)
                .find(|start| {
                    let end = start + artist.name.len();
                    (*start == 0 || track.artist[..*start].ends_with(", "))
                        && (end == track.artist.len() || track.artist[end..].starts_with(", "))
                })
                .map(|start| (start, index))
        })
        .min_by_key(|(start, _)| *start)
}

impl RenderOnce for TrackRow {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let palette = self.palette;
        let index = self.index;
        let menu_position = self.menu_position;
        let rem_size = window.rem_size();
        // Rows are clear at rest, so a cover's colour wash shows through them.
        let highlight = components::row_glass(palette, false);
        let apple = palette.apple();
        let base = if self.current && !apple {
            components::row_glass(palette, true)
        } else if self.striped {
            components::row_stripe(palette)
        } else {
            gpui_kit::Rgba { a: 0., ..highlight }
        };
        let artists = self.artist_line(window);
        let album_text = ellipsized_line()
            .text_size(tokens::BODY_TEXT)
            .text_color(rgb(palette.text))
            .child(self.track.album.clone())
            .into_any_element();
        let album = self
            .track
            .album_ref
            .as_ref()
            .filter(|album| album.source_id.is_some());
        let album_label = if let Some(features) = self.xray {
            xray_row(palette, index, features)
        } else if let Some(plays) = self.plays {
            ellipsized_line()
                .id(("track-plays", index))
                .test_support()
                .text_size(tokens::BODY_TEXT)
                .text_color(rgb(palette.text_muted))
                .children(plays.map(profile::thousands))
                .into_any_element()
        } else if self.compact {
            album_text
        } else if album.is_some() {
            self.navigation_link(
                ("track-album", index),
                TrackNavigation::Album,
                album_text,
                window,
                true,
            )
        } else {
            album_text
        };
        let artwork = (!self.hide_artwork).then(|| {
            components::artwork(
                palette,
                &self.image_cache,
                self.track.artwork_url.as_deref(),
                if apple {
                    tokens::ArtworkSize {
                        size: apple::rems(36.),
                        radius: apple::rems(5.),
                    }
                } else {
                    tokens::TRACK_ARTWORK
                },
                CadenceIcon::MusicNote,
            )
        });
        let on_play = self.on_play;
        let on_restart = self.on_restart;
        let Columns {
            side: side_pad,
            index: index_width,
            gutter,
            like: like_width,
            time: time_width,
            title_grow,
        } = columns(palette, self.narrow);
        let height = if apple {
            apple::TRACK_ROW_HEIGHT
        } else if self.dense {
            Rems(3.25)
        } else {
            Rems(3.75)
        };
        let unnumbered = self.unnumbered;
        let side_pad = if unnumbered {
            apple::rems(6.)
        } else {
            side_pad
        };
        let row = components::row_button(palette, ("spotify-track", index))
            .test_support()
            .group("track-row")
            .w_full()
            .h(height)
            .px(side_pad)
            .map(|row| {
                if apple {
                    row.rounded(apple::rems(7.))
                } else {
                    row.rounded_lg()
                }
            })
            .justify_start()
            .bg(base)
            // In Y2K the playing row is a pearl capsule.
            .map(|row| {
                if palette.y2k() && self.current {
                    y2k::pearl(row, palette).rounded_full()
                } else {
                    row
                }
            })
            .when_some(self.on_hover, |row, handler| row.on_hover(handler))
            .children((!unnumbered).then(|| {
                div()
                    .id(("track-index", index))
                    .test_support()
                    .relative()
                    .w(index_width)
                    .h_8()
                    .flex_none()
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_size(tokens::BODY_TEXT)
                    .text_color(rgb(palette.text_muted))
                    .when(!self.current, |column| {
                        column.child(
                            div()
                                .group_hover("track-row", |style| style.opacity(0.))
                                .child((index + 1).to_string()),
                        )
                    })
                    .child(
                        components::button(
                            palette,
                            (
                                if self.current {
                                    "track-playback-toggle"
                                } else {
                                    "track-play"
                                },
                                index,
                            ),
                        )
                        .test_support()
                        .aria_label(if self.current && self.playing {
                            "Pause"
                        } else {
                            "Play"
                        })
                        .absolute()
                        .inset_0()
                        .rounded_md()
                        // A true circle, centred in its column.
                        .when(palette.y2k() && self.current, |button| {
                            let side = (index_width - gpui_kit::Rems(2.)) * 0.5;
                            y2k::candy(button, palette)
                                .left(side)
                                .right(side)
                                .rounded_full()
                        })
                        .when(!self.current, |button| {
                            // The row already provides keyboard activation. The
                            // pointer-only glyph adds no extra Tab stop per track.
                            button
                                .tab_stop(false)
                                .opacity(0.)
                                .group_hover("track-row", |style| style.opacity(1.))
                        })
                        .child(components::icon(
                            if self.current && self.playing {
                                CadenceIcon::Pause
                            } else {
                                CadenceIcon::Play
                            },
                            if apple {
                                apple::rems(12.)
                            } else {
                                tokens::CONTROL_ICON
                            },
                            if self.current && apple {
                                palette.accent_text
                            } else if self.current {
                                palette.on_candy(palette.text_primary)
                            } else {
                                palette.text_primary
                            },
                        ))
                        .when_some(
                            if self.current {
                                self.on_toggle_playback
                            } else {
                                on_play.clone()
                            },
                            |button, handler| {
                                button.on_click(move |event, window, cx| {
                                    cx.stop_propagation();
                                    if event.is_keyboard() || event.click_count() == 1 {
                                        handler(event, window, cx);
                                    }
                                })
                            },
                        ),
                    )
            }))
            .child(
                share(title_grow)
                    .pr(gutter)
                    .flex()
                    .items_center()
                    .gap_2p5()
                    .children(artwork.map(|artwork| {
                        div()
                            .id(("track-cover", index))
                            .test_support()
                            .flex_none()
                            .child(artwork)
                    }))
                    .child(
                        // Cross-axis stretch (the default) hands each line a
                        // definite width, which text layout needs to ellipsize
                        // instead of clipping mid-glyph.
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .child(
                                ellipsized_line()
                                    .text_size(if apple {
                                        apple::rems(13.5)
                                    } else {
                                        tokens::BODY_TEXT
                                    })
                                    .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                                    .text_color(rgb(if self.current {
                                        palette.marked(palette.text_primary)
                                    } else {
                                        palette.text_primary
                                    }))
                                    .child(self.track.title.clone()),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    // Apple's short rows have no room for a
                                    // second line of artists.
                                    .when(apple, |line| line.line_clamp(1))
                                    .text_color(rgb(palette.text_muted))
                                    .child(artists),
                            ),
                    )
                    .when(self.lyrics, |title| {
                        title.child(
                            div()
                                .id(("track-lyrics-match", index))
                                .test_support()
                                .flex_none()
                                .px(px(8.))
                                .py(px(2.))
                                .rounded_full()
                                .border_1()
                                .border_color(rgb(palette.border))
                                .bg(rgb(palette.control))
                                .text_size(px(11.))
                                .text_color(rgb(palette.text_muted))
                                .child("Lyrics match"),
                        )
                    }),
            )
            .when(!self.compact, |row| {
                row.child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .child(album_label),
                )
            })
            .child(
                div()
                    .w(if unnumbered && self.like.is_none() {
                        Rems(0.)
                    } else {
                        like_width
                    })
                    .flex_none()
                    .flex()
                    .items_center()
                    .justify_center()
                    .when_some(self.like, |column, (liked, busy, handler)| {
                        column.child(
                            components::button(palette, ("track-like", index))
                                .test_support()
                                .aria_label(if liked {
                                    "Remove from Liked Songs"
                                } else {
                                    "Add to Liked Songs"
                                })
                                .size_8()
                                .flex_none()
                                .rounded_md()
                                // Pointer-only, like the play glyph: the row's
                                // context menu is the keyboard way to like.
                                .tab_stop(false)
                                // A liked song keeps its red heart in Apple.
                                .opacity(if apple && liked { 1. } else { 0. })
                                .group_hover("track-row", |style| {
                                    style.opacity(if busy { 0.6 } else { 1. })
                                })
                                .child(components::icon(
                                    if liked {
                                        CadenceIcon::HeartFilled
                                    } else {
                                        CadenceIcon::Heart
                                    },
                                    if apple {
                                        apple::rems(14.)
                                    } else {
                                        tokens::LIKE_ICON
                                    },
                                    if apple && liked {
                                        palette.link
                                    } else {
                                        palette.text_primary
                                    },
                                ))
                                .on_click(move |event, window, cx| {
                                    cx.stop_propagation();
                                    if event.is_keyboard() || event.click_count() == 1 {
                                        handler(event, window, cx);
                                    }
                                }),
                        )
                    }),
            )
            .child(
                div()
                    .id(("track-duration", index))
                    .test_support()
                    .w(time_width)
                    .flex_none()
                    .flex()
                    .items_center()
                    .justify_end()
                    .pr_2()
                    .text_size(tokens::BODY_TEXT)
                    .text_color(rgb(palette.text_muted))
                    .child(format_duration(self.track.duration_ms)),
            )
            .child(
                div()
                    .relative()
                    .flex_none()
                    .when_some(self.menu, |anchor, menu| {
                        let menu_offset = point(px(0.), ACTIONS_MENU_OFFSET.to_pixels(rem_size));
                        let menu_window_margin = ACTIONS_MENU_WINDOW_MARGIN.to_pixels(rem_size);
                        anchor.child(deferred(
                            anchored()
                                .offset(menu_offset)
                                .anchor(Anchor::TopRight)
                                .when_some(menu_position, |menu, position| {
                                    menu.position(position)
                                        .anchor(Anchor::TopLeft)
                                        .offset(point(px(0.), px(0.)))
                                })
                                .snap_to_window_with_margin(menu_window_margin)
                                .child(menu),
                        ))
                    }),
            )
            .when_some(self.on_context_menu, |row, handler| {
                row.on_mouse_down(gpui_kit::MouseButton::Right, move |event, window, cx| {
                    cx.stop_propagation();
                    handler(event, window, cx);
                })
            })
            .when_some(on_play.filter(|_| !self.current), |row, handler| {
                row.on_click(move |event, window, cx| {
                    if event.is_keyboard() || event.click_count() == 2 {
                        handler(event, window, cx);
                    }
                })
            })
            .when_some(on_restart.filter(|_| self.current), |row, handler| {
                row.on_click(move |event, window, cx| {
                    if !event.is_keyboard() && event.click_count() == 2 {
                        handler(event, window, cx);
                    }
                })
            });
        let row = if let Some(transition) = self.hover_transition.filter(|_| !self.current) {
            transition.apply_over(row, window, base, highlight, cx.reduce_motion())
        } else {
            row.into_any_element()
        };
        // Permanent spacing, including at rest: hover cannot move any rows.
        div()
            .w_full()
            .flex_none()
            .py(if apple { Rems(0.) } else { Rems(0.125) })
            .child(row)
            .into_any_element()
    }
}

/// One playlist in a list. Stateless, like `TrackRow`.
#[derive(IntoElement)]
pub(super) struct PlaylistRow {
    index: usize,
    playlist: model::Playlist,
    palette: CadencePalette,
    image_cache: Entity<image_cache::BoundedImageCache>,
    on_open: Option<RowCallback>,
}

impl PlaylistRow {
    pub(super) fn new(
        index: usize,
        playlist: model::Playlist,
        palette: CadencePalette,
        image_cache: Entity<image_cache::BoundedImageCache>,
    ) -> Self {
        Self {
            index,
            playlist,
            palette,
            image_cache,
            on_open: None,
        }
    }

    pub(super) fn on_open(
        mut self,
        handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_open = Some(Rc::new(handler));
        self
    }
}

impl RenderOnce for PlaylistRow {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        let palette = self.palette;
        let detail = format!(
            "{} tracks · {}",
            self.playlist.track_count, self.playlist.owner
        );
        components::button(palette, ("spotify-playlist", self.index))
            .test_support()
            .w_full()
            .h(tokens::PLAYLIST_ROW_HEIGHT)
            .px_3()
            .justify_start()
            .gap_3p5()
            .rounded_lg()
            .hover(|style| style.bg(rgb(palette.surface_hover)))
            .child(components::artwork(
                palette,
                &self.image_cache,
                self.playlist.artwork_url.as_deref(),
                tokens::PLAYLIST_ROW_ARTWORK,
                CadenceIcon::Playlist,
            ))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .items_start()
                    .child(
                        div()
                            .text_sm()
                            .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                            .text_color(rgb(palette.text_primary))
                            .child(self.playlist.name.clone()),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(rgb(palette.text_muted))
                            .child(detail),
                    ),
            )
            .when_some(self.on_open, |row, handler| {
                row.on_click(move |event, window, cx| handler(event, window, cx))
            })
    }
}

#[cfg(test)]
mod credit_tests {
    use super::*;
    #[test]
    fn credit_matching_preserves_missing_references_and_names_with_commas() {
        let mut track = test_support::track(0);
        track.artist = "Tiffany Day, Tyler, The Creator, glaive".into();
        track.artists = ["glaive", "Tyler, The Creator"]
            .into_iter()
            .map(|name| model::ArtistRef {
                name: name.into(),
                source_id: Some(name.into()),
                spotify_uri: None,
            })
            .collect();
        assert_eq!(next_artist_credit(&track, 0), Some((13, 1)));
        assert_eq!(next_artist_credit(&track, 31), Some((33, 0)));
        track.artist = "glaive fan club".into();
        assert_eq!(next_artist_credit(&track, 0), None);
    }
}
