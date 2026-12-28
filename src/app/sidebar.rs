use super::*;
use gpui_kit::TestSupportExt as _;
use gpui_kit::base::ElementExt as _;

pub(super) mod apple_look;

/// Navigation the sidebar asks the workspace to perform.
pub(super) enum SidebarEvent {
    Navigate(Route),
    Failed(SharedString),
    OpenPlaylist {
        playlist: model::Playlist,
        origin: Route,
    },
    OpenAlbum {
        album: model::AlbumRef,
        origin: Route,
    },
    /// Apple's library lists followed artists.
    OpenArtist {
        artist: model::ArtistRef,
        origin: Route,
    },
    /// The dashed button shown while there are no playlists, and New's + beside
    /// the Playlists heading.
    CreatePlaylist,
    /// "Delete playlist" was chosen in a playlist's right-click menu.
    DeletePlaylist(model::Playlist),
}

/// How many albums New offers while there are no playlists.
const JUMP_BACK_ALBUMS: usize = 3;

/// The albums most lately played, each once with its artist, leaving out the
/// pinned ones already listed above and songs with no album page to open.
fn jump_back_albums(
    recent: &[model::Track],
    pinned: &[model::Album],
) -> Vec<(model::AlbumRef, SharedString)> {
    let mut seen: HashSet<&str> = pinned
        .iter()
        .map(|album| album.source_id.as_str())
        .collect();
    recent
        .iter()
        .filter_map(|track| {
            let album = track.album_ref.as_ref()?;
            seen.insert(album.source_id.as_deref()?)
                .then(|| (album.clone(), track.artist.clone()))
        })
        .take(JUMP_BACK_ALBUMS)
        .collect()
}

/// A library route the rail links to.
struct NavItem {
    id: &'static str,
    label: &'static str,
    icon: CadenceIcon,
    selected_icon: CadenceIcon,
    route: Route,
}

const NAV_ITEMS: [NavItem; 5] = [
    NavItem {
        id: "nav-home",
        label: "Home",
        icon: CadenceIcon::Home,
        selected_icon: CadenceIcon::HomeFilled,
        route: Route::Home,
    },
    NavItem {
        id: "nav-library",
        label: "Liked Songs",
        icon: CadenceIcon::Heart,
        selected_icon: CadenceIcon::HeartFilled,
        route: Route::LikedSongs,
    },
    NavItem {
        id: "nav-playlist",
        label: "Playlists",
        icon: CadenceIcon::Playlist,
        selected_icon: CadenceIcon::PlaylistFilled,
        route: Route::Playlists,
    },
    NavItem {
        id: "nav-recent",
        label: "Recently played",
        icon: CadenceIcon::Clock,
        selected_icon: CadenceIcon::ClockFilled,
        route: Route::Recent,
    },
    // Shown only once the listener has added a folder.
    NavItem {
        id: "nav-local-files",
        label: "Local Files",
        icon: CadenceIcon::Folder,
        selected_icon: CadenceIcon::FolderFilled,
        route: Route::LocalFiles,
    },
];

/// An update the rail offers, in the order a listener meets it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum UpdateOffer {
    Available(String),
    #[cfg(target_os = "windows")]
    Downloading(String),
    #[cfg(target_os = "windows")]
    Ready(String),
}

impl UpdateOffer {
    /// `previous` supplies the version while a download is under way, since
    /// that state does not repeat it.
    pub(super) fn from_check(
        check: &updater::UpdateCheck,
        #[cfg_attr(not(target_os = "windows"), allow(unused_variables))] previous: Option<&Self>,
    ) -> Option<Self> {
        use updater::UpdateCheck;
        match check {
            UpdateCheck::Available(version) => Some(Self::Available(version.clone())),
            #[cfg(target_os = "windows")]
            UpdateCheck::Downloading => previous.map(|offer| match offer {
                Self::Available(v) | Self::Downloading(v) | Self::Ready(v) => {
                    Self::Downloading(v.clone())
                }
            }),
            #[cfg(target_os = "windows")]
            UpdateCheck::Ready(version) => Some(Self::Ready(version.clone())),
            _ => None,
        }
    }
}

/// Where the rail stands between collapsed (0) and expanded (1). One spring
/// drives the rail's width and everything inside it, so the page edge, labels
/// and pills move together.
struct RowTransition {
    progress: f32,
    row_width: Rems,
}

/// A nav row's fill. Y2K's selected row has none: the sheet's tab is behind it.
fn row_fill(
    palette: CadencePalette,
    selected: bool,
    base: u32,
    hover: Option<components::HoverTransition>,
    window: &mut Window,
    cx: &App,
) -> gpui_kit::Rgba {
    if palette.y2k() || palette.new_look() {
        // New's selected row is painted by its material over this.
        let (clear, lit) = if palette.y2k() {
            y2k::row_hover(palette)
        } else {
            new_look::row_hover(palette)
        };
        match hover {
            Some(hover) if !selected => hover.color_over(window, clear, lit, cx.reduce_motion()),
            _ => clear,
        }
    } else {
        hover.map_or_else(
            || rgb(base),
            |hover| hover.color(window, base, palette.control_hover, cx.reduce_motion()),
        )
    }
}

/// New raises the row of the page you are on; the others leave it as it is.
fn selected_material<E: Styled>(fill: E, palette: CadencePalette, selected: bool) -> E {
    if palette.new_look() && selected {
        new_look::selected(fill, palette).rounded(new_look::ROW_RADIUS)
    } else {
        fill
    }
}

/// A nav row's keyboard focus ring, beside its material's own shadows.
fn row_focus(palette: CadencePalette, selected: bool) -> Vec<gpui_kit::BoxShadow> {
    if palette.new_look() && selected {
        new_look::selected_focus(palette)
    } else {
        components::inset_focus_ring(palette)
    }
}

/// The colour of a nav row's words and glyph.
fn row_ink(palette: CadencePalette, selected: bool, classic: u32) -> u32 {
    if selected {
        palette.marked(classic)
    } else {
        classic
    }
}

/// New's Playlists row is not one of the nav rows: it heads the list below.
const PLAYLISTS_NAV: usize = 2;
/// The heading's height in the open sidebar, and the + at its right end.
const HEADING_HEIGHT: Rems = Rems(1.75);
/// New's panel button at the right of the open sidebar's brand row.
const PANEL_BUTTON_SIZE: Rems = Rems(2.25);

/// One line of section-label text: the body size times GPUI's default line height.
/// How long the Albums section takes to arrive or leave.
const ALBUMS_SETTLE: f32 = 0.32;
/// The album row starts this long after the label, so the two read as one
/// motion that settles downwards.
const ALBUMS_ROW_DELAY: f32 = 0.07;
/// Pinned albums shown before the section scrolls.
const ALBUMS_VISIBLE_ROWS: usize = 4;
/// A sidebar row, as `h_11`.
const SIDEBAR_ROW_HEIGHT: Rems = Rems(2.75);

const SECTION_LABEL_HEIGHT: Rems = Rems(0.8125 * 1.618_034);

/// Shrinks `block` toward nothing as `progress` falls from 1, and takes back the
/// flex gap that followed it, so the rows below slide up instead of jumping.
/// At rest (progress 1) it adds nothing.
fn collapsing(block: Div, progress: f32, natural: Rems, gap: Rems) -> Div {
    if progress >= 1. {
        return block;
    }
    block
        .h(natural * progress)
        .overflow_hidden()
        .mb(Rems(-gap.0 * (1. - progress)))
}

/// The Albums section arriving and leaving: a short tween on a strong
/// ease-out, which can be turned around part-way.
#[derive(Default)]
struct AlbumsMotion {
    /// Set once the pins have been read, so a launch with pins already saved
    /// shows them at once instead of animating them in.
    primed: bool,
    shown: bool,
    from: f32,
    started: Option<std::time::Instant>,
}

impl AlbumsMotion {
    fn target(&self) -> f32 {
        if self.shown { 1. } else { 0. }
    }

    /// How far in the section is, and how far in its row is: the row lags a
    /// little on the way in.
    fn at(&self, now: std::time::Instant) -> (f32, f32) {
        let Some(start) = self.started else {
            return (self.target(), self.target());
        };
        let elapsed = now.saturating_duration_since(start).as_secs_f32();
        let ease = ease_out_quint();
        let lerp = |t: f32| self.from + (self.target() - self.from) * ease(t.clamp(0., 1.));
        let section = lerp(elapsed / ALBUMS_SETTLE);
        let row = if self.shown {
            lerp((elapsed - ALBUMS_ROW_DELAY) / (ALBUMS_SETTLE - ALBUMS_ROW_DELAY))
        } else {
            section
        };
        (section, row)
    }

    fn running(&self, now: std::time::Instant) -> bool {
        self.started
            .is_some_and(|start| now.saturating_duration_since(start).as_secs_f32() < ALBUMS_SETTLE)
    }

    /// Follows whether any album is pinned. `animate` is false for reduced
    /// motion, which snaps.
    fn follow(&mut self, wanted: bool, loaded: bool, animate: bool, now: std::time::Instant) {
        if !self.primed {
            if loaded {
                self.primed = true;
                self.shown = wanted;
                self.from = self.target();
            }
            return;
        }
        if self.shown != wanted {
            self.from = self.at(now).0;
            self.shown = wanted;
            self.started = animate.then_some(now);
            if !animate {
                self.from = self.target();
            }
        }
        if self.started.is_some() && !self.running(now) {
            self.started = None;
            self.from = self.target();
        }
    }
}

/// The library navigation rail.
pub(super) struct Sidebar {
    library: Entity<library::Library>,
    brand_mark: Arc<gpui_kit::Image>,
    image_cache: Entity<image_cache::BoundedImageCache>,
    tooltip_anchor: Rc<Cell<Bounds<Pixels>>>,
    /// The playlist row under the pointer, so its menu opens beside the row
    /// whichever part of it was clicked.
    row_bounds: Rc<std::cell::RefCell<std::collections::HashMap<usize, Bounds<Pixels>>>>,
    playlist_hover: components::HoverHighlight,
    playlist_source: Arc<[model::Playlist]>,
    playlist_order: Arc<[usize]>,
    pinned_source: Arc<[model::Playlist]>,
    pinned_count: usize,
    playlist_scroll: gpui_kit::UniformListScrollHandle,
    active_playlist: Option<String>,
    active_album: Option<String>,
    active_artist: Option<String>,
    player: Entity<player::Player>,
    /// Apple's library: its choices, field and list.
    apple: apple_look::State,
    /// The window is Apple's, whose sidebar has widths of its own.
    apple_widths: bool,
    playing_from: Option<apple_look::PlayingFrom>,
    /// The pinned albums last drawn. Kept while the section leaves, after the
    /// last one is unpinned, so it has something to fade.
    albums_shown: Arc<[model::Album]>,
    albums_motion: AlbumsMotion,
    /// The playlist whose right-click menu is open, and where it was opened.
    playlist_menu: Option<(model::Playlist, gpui_kit::Point<Pixels>)>,
    reorder_generation: usize,
    reorder_position: usize,
    reorder_destination: usize,
    reorder_started: Option<std::time::Instant>,
    /// The route to highlight, pushed by the workspace when it navigates.
    route: Route,
    /// Where a pinned playlist should return to when the listener backs out.
    pinned_origin: Route,
    compact_layout: bool,
    hover: components::HoverHighlight,
    collapsed: bool,
    /// 0 collapsed to 1 expanded, sprung toward the chosen state.
    progress: gpui_motion_kit::ValueState,
    visual_width: Rems,
    /// The width last drawn, for the Y2K player, which sits beside the rail.
    shown_width: Rc<Cell<Rems>>,
    /// Where the Y2K tab should reach to.
    tab_target: y2k::TabTarget,
    /// The toggle and navigation rows draw keyboard focus on the fill inside
    /// them, so they own their focus handles.
    toggle_focus: FocusHandle,
    new_playlist_focus: FocusHandle,
    /// One per entry of [`NAV_ITEMS`], in the same order.
    nav_focus: [FocusHandle; NAV_ITEMS.len()],
    whats_new_focus: FocusHandle,
    /// This version's notes have not been opened yet.
    whats_new_unseen: bool,
    update: Option<UpdateOffer>,
}

impl EventEmitter<SidebarEvent> for Sidebar {}

fn expanded_sidebar_width(compact_layout: bool) -> Rems {
    if compact_layout {
        COMPACT_EXPANDED_SIDEBAR_WIDTH
    } else {
        EXPANDED_SIDEBAR_WIDTH
    }
}

fn item_label(index: usize) -> &'static str {
    NAV_ITEMS[index].label
}

impl Sidebar {
    pub(super) fn new(collapsed: bool, cx: &mut App) -> Self {
        let width = if collapsed {
            COLLAPSED_SIDEBAR_WIDTH
        } else {
            expanded_sidebar_width(false)
        };
        Self {
            library: services::AppServices::library(cx),
            image_cache: services::AppServices::image_cache(cx),
            tooltip_anchor: Rc::new(Cell::new(Bounds::default())),
            row_bounds: Rc::default(),
            playlist_hover: components::HoverHighlight::default(),
            playlist_source: Arc::from([]),
            playlist_order: Arc::from([]),
            pinned_source: Arc::from([]),
            pinned_count: 0,
            playlist_scroll: gpui_kit::UniformListScrollHandle::new(),
            active_playlist: None,
            active_album: None,
            active_artist: None,
            player: services::AppServices::player(cx),
            apple: apple_look::State::new(&services::AppServices::apple_library(cx)),
            apple_widths: false,
            playing_from: None,
            albums_shown: Arc::from([]),
            albums_motion: AlbumsMotion::default(),
            playlist_menu: None,
            reorder_generation: 0,
            reorder_position: 0,
            reorder_destination: 0,
            reorder_started: None,
            brand_mark: services::AppServices::brand_mark(cx),
            route: Route::LikedSongs,
            pinned_origin: Route::LikedSongs,
            compact_layout: false,
            hover: components::HoverHighlight::default(),
            collapsed,
            progress: gpui_motion_kit::ValueState::new(if collapsed { 0. } else { 1. }),
            visual_width: width,
            shown_width: Rc::new(Cell::new(width)),
            tab_target: y2k::TabTarget::default(),
            toggle_focus: cx.focus_handle().tab_stop(true),
            new_playlist_focus: cx.focus_handle().tab_stop(true),
            nav_focus: std::array::from_fn(|_| cx.focus_handle().tab_stop(true)),
            whats_new_focus: cx.focus_handle().tab_stop(true),
            whats_new_unseen: whats_new::unseen(),
            update: None,
        }
    }

    pub(super) fn shown_width(&self) -> Rc<Cell<Rems>> {
        self.shown_width.clone()
    }

    pub(super) fn tab_target(&self) -> y2k::TabTarget {
        self.tab_target.clone()
    }

    /// The pinned albums, under the playlists. `section` and `row` are how far
    /// in each is, 0 to 1, so the label settles first and the rows follow.
    fn albums_section(
        &self,
        section: f32,
        row: f32,
        row_pad: Rems,
        progress: f32,
        palette: CadencePalette,
        cx: &mut Context<Self>,
    ) -> Div {
        let collapsed = self.collapsed;
        let labels_shown = !collapsed || progress > 0.001;
        let shown = self.albums_shown.clone();
        let selected_album = (self.route == Route::Album)
            .then(|| self.active_album.clone())
            .flatten();
        let pinned_origin = self.pinned_origin;
        let visible = shown.len().min(ALBUMS_VISIBLE_ROWS);
        let gap = Rems(0.5);
        let rows_height = SIDEBAR_ROW_HEIGHT * visible as f32;
        let natural = if labels_shown {
            SECTION_LABEL_HEIGHT + gap + rows_height
        } else {
            rows_height
        };
        let drop = |amount: f32| px(-6. * (1. - amount));
        let rows = shown.iter().enumerate().map(|(index, album)| {
            let selected = selected_album.as_deref() == Some(album.source_id.as_str());
            let base = if selected {
                palette.selection
            } else {
                palette.canvas
            };
            let reference = model::AlbumRef {
                name: album.name.clone(),
                source_id: Some(album.source_id.clone()),
                spotify_uri: album.spotify_uri.clone(),
                artwork_url: album.artwork_url.clone(),
            };
            components::row_button(palette, ("pinned-album", index))
                .test_support()
                .h_11()
                .w_full()
                .min_w_0()
                .map(|row| match (palette.y2k(), selected) {
                    (false, _) if palette.new_look() => {
                        selected_material(row.rounded(new_look::ROW_RADIUS), palette, selected)
                    }
                    (false, _) => row.bg(rgb(base)).rounded_lg(),
                    (true, true) => y2k::pearl(row, palette).rounded_full(),
                    (true, false) => row.rounded_full(),
                })
                .aria_selected(selected)
                .map(move |row| {
                    if progress <= 0. {
                        row.justify_center()
                    } else {
                        row.justify_start().px(row_pad)
                    }
                })
                .gap_2()
                .text_sm()
                .text_color(rgb(if selected {
                    palette.marked(palette.text)
                } else {
                    palette.text
                }))
                .map(|row| match (palette.y2k(), selected) {
                    (false, true) if palette.new_look() => row,
                    (false, false) if palette.new_look() => {
                        let hover = new_look::veil(palette);
                        row.hover(move |style| style.bg(hover))
                    }
                    (false, _) => row.hover(move |style| style.bg(rgb(palette.control_hover))),
                    (true, true) => row,
                    (true, false) => {
                        let hover = y2k::row_hover(palette).1;
                        row.hover(move |style| style.bg(hover))
                    }
                })
                .child(components::artwork(
                    palette,
                    &self.image_cache,
                    album.artwork_url.as_deref(),
                    tokens::SIDEBAR_PLAYLIST_ARTWORK,
                    CadenceIcon::MusicNote,
                ))
                .when(labels_shown, |row| {
                    row.child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_ellipsis()
                            .line_clamp(1)
                            .opacity(progress)
                            .child(album.name.clone()),
                    )
                })
                .when(collapsed, |row| {
                    rail_tooltip(row, album.name.clone(), self.tooltip_anchor.clone())
                })
                .on_click(cx.listener(move |_, _, _, cx| {
                    cx.emit(SidebarEvent::OpenAlbum {
                        album: reference.clone(),
                        origin: pinned_origin,
                    })
                }))
        });
        let label = div()
            .relative()
            .top(drop(section))
            .opacity(section)
            .child(div().child(components::section_label(palette, "Albums")));
        let list = div()
            .id("sidebar-albums")
            .test_support()
            .relative()
            .top(drop(row))
            .opacity(row)
            .max_h(SIDEBAR_ROW_HEIGHT * ALBUMS_VISIBLE_ROWS as f32)
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .children(rows);
        collapsing(
            div()
                .flex()
                .flex_col()
                .gap_2()
                .when(labels_shown, |block| block.child(label))
                .child(list),
            section,
            natural,
            Rems(1.),
        )
    }

    /// New's stand-in for playlists: says there are none, then offers the
    /// albums last played, or how to make one when nothing has been played.
    fn jump_back_section(
        &self,
        albums: &[(model::AlbumRef, SharedString)],
        row_pad: Rems,
        progress: f32,
        palette: CadencePalette,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let origin = self.pinned_origin;
        let section = div()
            .id("sidebar-jump-back")
            .test_support()
            .px(row_pad)
            .flex()
            .flex_col()
            .gap_1()
            .opacity(progress);
        if albums.is_empty() {
            return section
                .whitespace_nowrap()
                .overflow_hidden()
                .text_sm()
                .child(
                    div()
                        .text_color(rgb(palette.text))
                        .child("No playlists yet."),
                )
                .child(
                    div()
                        .text_color(rgb(palette.text_muted))
                        .child("Press + to make one."),
                )
                .into_any_element();
        }
        let rows = albums.iter().enumerate().map(|(index, (album, artist))| {
            let album = album.clone();
            let hover = new_look::veil(palette);
            components::row_button(palette, ("jump-back-album", index))
                .test_support()
                .w_full()
                .min_w_0()
                .justify_start()
                .gap_2()
                .py_1()
                .rounded(new_look::ROW_RADIUS)
                .hover(move |style| style.bg(hover))
                .child(components::artwork(
                    palette,
                    &self.image_cache,
                    album.artwork_url.as_deref(),
                    tokens::SIDEBAR_PLAYLIST_ARTWORK,
                    CadenceIcon::MusicNote,
                ))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        // The two lines read as one label.
                        .line_height(relative(1.2))
                        .child(
                            div()
                                .text_sm()
                                .text_ellipsis()
                                .line_clamp(1)
                                .text_color(rgb(palette.text))
                                .child(album.name.clone()),
                        )
                        .child(
                            div()
                                .text_xs()
                                .text_ellipsis()
                                .line_clamp(1)
                                .text_color(rgb(palette.text_muted))
                                .child(artist.clone()),
                        ),
                )
                .on_click(cx.listener(move |_, _, _, cx| {
                    cx.emit(SidebarEvent::OpenAlbum {
                        album: album.clone(),
                        origin,
                    })
                }))
        });
        section
            .child(
                div()
                    .text_sm()
                    .whitespace_nowrap()
                    .overflow_hidden()
                    .text_color(rgb(palette.text))
                    .child("No playlists yet."),
            )
            .child(components::section_label(palette, "Jump back in").mt_3())
            .children(rows)
            .into_any_element()
    }

    /// Called once the notes are opened.
    pub(super) fn clear_whats_new_badge(&mut self, cx: &mut Context<Self>) {
        if self.whats_new_unseen {
            self.whats_new_unseen = false;
            cx.notify();
        }
    }

    pub(super) fn observe_update(&mut self, check: &updater::UpdateCheck, cx: &mut Context<Self>) {
        let next = UpdateOffer::from_check(check, self.update.as_ref());
        self.set_update(next, cx);
    }

    pub(super) fn set_update(&mut self, update: Option<UpdateOffer>, cx: &mut Context<Self>) {
        if self.update != update {
            self.update = update;
            cx.notify();
        }
    }

    /// The update prompt at the foot of the rail: what is waiting and one
    /// button. It is static, with no timer or animation.
    fn update_card(
        &self,
        palette: CadencePalette,
        collapsed: bool,
        animate: bool,
        transition: &RowTransition,
    ) -> Option<AnyElement> {
        let offer = self.update.as_ref()?;
        let (title, detail, action) = match offer {
            UpdateOffer::Available(version) => (
                "Update available",
                format!("Sonder {version}"),
                Some("Update now"),
            ),
            #[cfg(target_os = "windows")]
            UpdateOffer::Downloading(version) => (
                "Downloading update",
                format!("Sonder {version}. You can keep listening."),
                None,
            ),
            #[cfg(target_os = "windows")]
            UpdateOffer::Ready(version) => (
                "Update ready",
                format!("Sonder {version}"),
                Some("Restart to update"),
            ),
        };
        let install: fn(&mut App) = match offer {
            #[cfg(target_os = "windows")]
            UpdateOffer::Ready(_) => updater::restart_to_update,
            _ => updater::check_for_updates,
        };
        if collapsed {
            return action.map(|label| {
                components::icon_button(palette, "sidebar-update", CadenceIcon::Download)
                    .test_support()
                    .aria_label(label)
                    .tooltip(move |window, cx| {
                        gpui_kit::component::tooltip::Tooltip::new(title).build(window, cx)
                    })
                    .on_click(move |_, _, cx| install(cx))
                    .into_any_element()
            });
        }
        let key = title.len();
        let progress = transition.progress;
        // Laid out at the full row width however far the rail has opened, and
        // clipped by the rail, so its text never wraps and unwraps mid-slide.
        let card = div()
            .flex_none()
            .w(transition.row_width)
            .p_3p5()
            .rounded_2xl()
            .border_1()
            .border_color(rgb(palette.border))
            .bg(rgb(palette.surface_raised))
            .map(|card| components::card_material(card, palette))
            .child(
                div()
                    .text_size(tokens::BODY_TEXT)
                    .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                    .text_color(rgb(palette.text_primary))
                    .child(title),
            )
            .child(
                div()
                    .mt_0p5()
                    .text_size(tokens::BODY_TEXT)
                    .line_height(relative(1.4))
                    .text_color(rgb(palette.text_muted))
                    .child(detail),
            )
            .when_some(action, |card, label| {
                card.child(
                    components::filled_button(palette, "sidebar-update")
                        .test_support()
                        .mt_2p5()
                        .w_full()
                        .h_9()
                        .rounded_full()
                        .map(|button| {
                            components::accent_surface(button, palette, |style| style.opacity(0.9))
                        })
                        .text_color(rgb(palette.on_fill(palette.canvas)))
                        .text_size(tokens::BODY_TEXT)
                        .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                        .child(label)
                        .on_click(move |_, _, cx| install(cx)),
                )
            });
        // It shows up once, a moment after startup settles, so it eases in. Test
        // renders skip the fade so screenshots never catch it half-drawn.
        let card = if animate && !cfg!(test) {
            card.with_animation(
                ("update-card", key),
                Animation::new(Duration::from_millis(220)).with_easing(ease_out_quint()),
                |card, progress| card.opacity(progress),
            )
            .into_any_element()
        } else {
            card.into_any_element()
        };
        Some(
            div()
                .w_full()
                .overflow_hidden()
                .opacity(progress)
                .child(card)
                .into_any_element(),
        )
    }

    pub(super) fn show_route(
        &mut self,
        route: Route,
        pinned_origin: Route,
        active_playlist: Option<String>,
        active_album: Option<String>,
        cx: &mut Context<Self>,
    ) {
        if self.route != route
            || self.pinned_origin != pinned_origin
            || self.active_playlist != active_playlist
            || self.active_album != active_album
        {
            self.active_album = active_album;
            if route == Route::Playlist
                && self.active_playlist != active_playlist
                && let Some(position) = self.playlist_order.iter().position(|index| {
                    Some(self.playlist_source[*index].source_id.as_str())
                        == active_playlist.as_deref()
                })
                && position > 0
            {
                self.promote_playlist(position, cx);
            }
            self.active_playlist = active_playlist;
            self.route = route;
            self.pinned_origin = pinned_origin;
            cx.notify();
        }
    }

    fn promote_playlist(&mut self, position: usize, cx: &mut Context<Self>) {
        let destination = self.pinned_count;
        // Pins retain their order and cannot be displaced by recency.
        if position <= destination {
            return;
        }
        let mut order = self.playlist_order.to_vec();
        self.reorder_position = position;
        self.reorder_destination = destination;
        self.reorder_started = Some(cx.background_executor().now());
        let index = order.remove(position);
        order.insert(destination, index);
        self.playlist_order = order.into();
        self.playlist_scroll
            .scroll_to_item(0, gpui_kit::ScrollStrategy::Top);
        self.reorder_generation = self.reorder_generation.wrapping_add(1);
        cx.notify();
    }

    /// The width the sidebar is at, or is gliding to.
    pub(super) fn target_width(&self) -> Rems {
        match (self.collapsed, self.apple_widths) {
            (true, false) => COLLAPSED_SIDEBAR_WIDTH,
            (true, true) => apple::RAIL_WIDTH,
            (false, _) => self.expanded_width(),
        }
    }

    fn expanded_width(&self) -> Rems {
        match (self.apple_widths, self.compact_layout) {
            (false, compact) => expanded_sidebar_width(compact),
            (true, false) => apple::SIDEBAR_WIDTH,
            (true, true) => apple::COMPACT_SIDEBAR_WIDTH,
        }
    }

    pub(super) fn set_look(&mut self, apple: bool, cx: &mut Context<Self>) {
        if self.apple_widths != apple {
            self.apple_widths = apple;
            cx.notify();
        }
    }

    pub(super) fn set_active_artist(&mut self, artist: Option<String>, cx: &mut Context<Self>) {
        if self.active_artist != artist {
            self.active_artist = artist;
            cx.notify();
        }
    }

    pub(super) fn set_compact_layout(&mut self, compact: bool, cx: &mut Context<Self>) {
        if self.compact_layout != compact {
            self.compact_layout = compact;
            cx.notify();
        }
    }

    /// Takes down an open playlist menu. Reports whether there was one.
    pub(super) fn close_playlist_menu(&mut self, cx: &mut Context<Self>) -> bool {
        let open = self.playlist_menu.take().is_some();
        if open {
            cx.notify();
        }
        open
    }

    pub(super) fn set_collapsed(&mut self, collapsed: bool, cx: &mut Context<Self>) {
        if self.collapsed == collapsed {
            return;
        }
        self.collapsed = collapsed;
        if let Some(result) = services::AppServices::set_sidebar_collapsed(collapsed, cx)
            && let Some(error) = services::preference_save_error("sidebar", result)
        {
            cx.emit(SidebarEvent::Failed(error));
        }
        cx.notify();
    }

    #[cfg(test)]
    pub(super) fn rendered_width(&self) -> Rems {
        self.visual_width
    }

    fn nav_item(
        &self,
        item: &NavItem,
        focus_handle: &FocusHandle,
        transition: &RowTransition,
        palette: CadencePalette,
        window: &mut Window,
        cx: &Context<Self>,
    ) -> AnyElement {
        let index = NAV_ITEMS
            .iter()
            .position(|nav| nav.id == item.id)
            .unwrap_or(0);
        let route = self.route;
        let target = item.route;
        let selected = route == target;
        let glyph = if selected {
            item.selected_icon
        } else {
            item.icon
        };
        let base = if selected {
            palette.selection
        } else {
            palette.canvas
        };
        let hover = self.hover.transition(index, cx.background_executor().now());
        let fill_color = row_fill(palette, selected, base, hover, window, cx);
        let focus_visible = components::is_focus_visible(focus_handle, window);
        let progress = transition.progress;
        let row_width = transition.row_width;
        // The pill carries selection and hover, sized to what it visually
        // covers: the icon when collapsed, the whole row when expanded.
        let fill = div()
            .h(tokens::NAV_ROW_HEIGHT)
            .rounded_xl()
            .overflow_hidden()
            .flex()
            .items_center()
            .gap_3()
            .pr(NAV_ROW_PAD)
            .bg(fill_color)
            .map(|fill| selected_material(fill, palette, selected))
            .when(focus_visible, |fill| {
                fill.shadow(row_focus(palette, selected))
            })
            .child(
                div()
                    .relative()
                    .w_5()
                    .flex_none()
                    .flex()
                    .items_center()
                    .child(components::icon(
                        glyph,
                        tokens::CONTROL_ICON,
                        row_ink(palette, selected, palette.text_primary),
                    )),
            )
            .child(
                div()
                    .whitespace_nowrap()
                    .child(item.label)
                    .map(move |label| label.opacity(progress)),
            )
            .map(move |fill| {
                let (width, left, pad) =
                    sidebar_fill_geometry(NAV_ROW_PAD, NAV_GLYPH_WIDTH, row_width, progress);
                fill.w(width).ml(left).pl(pad)
            });
        components::bare_button(item.id)
            .test_support()
            .track_focus(focus_handle)
            .aria_selected(selected)
            .w_full()
            .h(tokens::NAV_ROW_HEIGHT)
            .justify_start()
            .text_color(rgb(row_ink(
                palette,
                selected,
                if selected {
                    palette.text_primary
                } else {
                    palette.text
                },
            )))
            .text_sm()
            .font_weight(gpui_kit::FontWeight::SEMIBOLD)
            .map(|row| self.y2k_row(row, palette, index, selected))
            .child(fill)
            .on_hover(cx.listener(move |this, hovered: &bool, _, cx| {
                this.hover
                    .set(index, *hovered, cx.background_executor().now());
                cx.notify();
            }))
            .when(self.collapsed, |row| {
                rail_tooltip(row, item_label(index).into(), self.tooltip_anchor.clone())
            })
            .on_click(cx.listener(move |_, _, _, cx| cx.emit(SidebarEvent::Navigate(target))))
            .into_any_element()
    }

    /// New's one "Playlists" heading: it opens the Playlists page and carries
    /// the + that makes a playlist. In the narrow sidebar the two stack as the
    /// Playlists icon and a +, and every part glides between the two layouts.
    fn playlists_heading(
        &self,
        transition: &RowTransition,
        palette: CadencePalette,
        window: &mut Window,
        cx: &Context<Self>,
    ) -> Div {
        let index = PLAYLISTS_NAV;
        let item = &NAV_ITEMS[index];
        let route = item.route;
        let selected = self.route == route;
        let collapsed = self.collapsed;
        let progress = transition.progress;
        let row_width = transition.row_width;
        let lerp = |from: Rems, to: Rems| from + (to - from) * progress;
        let hover = self.hover.transition(index, cx.background_executor().now());
        let fill_color = row_fill(palette, selected, palette.canvas, hover, window, cx);
        let focus = &self.nav_focus[index];
        let focus_visible = components::is_focus_visible(focus, window);
        // Where the glyph sits on the narrow rail, as in every nav row.
        let (rail_width, rail_left, rail_pad) =
            sidebar_fill_geometry(NAV_ROW_PAD, NAV_GLYPH_WIDTH, row_width, 0.);
        let height = lerp(tokens::NAV_ROW_HEIGHT, HEADING_HEIGHT);
        let width = lerp(rail_width, row_width - HEADING_HEIGHT - Rems(0.5));
        let left = lerp(rail_left, Rems(0.));
        let ink = row_ink(
            palette,
            selected,
            if selected {
                palette.text_primary
            } else {
                palette.text
            },
        );
        let fill = div()
            .relative()
            .w(width)
            .h(height)
            .ml(left)
            .rounded(new_look::ROW_RADIUS)
            .overflow_hidden()
            .bg(fill_color)
            .map(|fill| selected_material(fill, palette, selected))
            .when(focus_visible, |fill| {
                fill.shadow(row_focus(palette, selected))
            })
            .child(
                div()
                    .absolute()
                    .top_0()
                    .bottom_0()
                    .left(rail_pad)
                    .w_5()
                    .flex()
                    .items_center()
                    .opacity(1. - progress)
                    .child(components::icon(
                        if selected {
                            item.selected_icon
                        } else {
                            item.icon
                        },
                        tokens::CONTROL_ICON,
                        row_ink(palette, selected, palette.text_primary),
                    )),
            )
            .child(
                div()
                    .absolute()
                    .top_0()
                    .bottom_0()
                    .left(NAV_ROW_PAD)
                    .flex()
                    .items_center()
                    .gap(Rems(0.3125))
                    .opacity(progress)
                    .child(div().whitespace_nowrap().child(item.label))
                    .child(components::icon(
                        CadenceIcon::ChevronRight,
                        Rems(0.75),
                        palette.text_muted,
                    )),
            );
        let link = components::bare_button(item.id)
            .test_support()
            .track_focus(focus)
            .aria_selected(selected)
            .aria_label(item.label)
            .absolute()
            .top_0()
            .left_0()
            .h(height)
            .justify_start()
            .text_color(rgb(ink))
            .text_size(tokens::BODY_TEXT)
            .font_weight(gpui_kit::FontWeight::SEMIBOLD)
            .child(fill)
            .on_hover(cx.listener(move |this, hovered: &bool, _, cx| {
                this.hover
                    .set(index, *hovered, cx.background_executor().now());
                cx.notify();
            }))
            .when(collapsed, |row| {
                rail_tooltip(row, item.label.into(), self.tooltip_anchor.clone())
            })
            .on_click(cx.listener(move |_, _, _, cx| cx.emit(SidebarEvent::Navigate(route))));

        // Below the icon on the rail, at the heading's right end when open.
        let size = lerp(rail_width, HEADING_HEIGHT);
        let hover = new_look::veil(palette);
        let add = components::control(palette, div().id("sidebar-new-playlist"))
            .test_support()
            .track_focus(&self.new_playlist_focus)
            .aria_label("Create playlist")
            .absolute()
            .left(lerp(rail_left, row_width - HEADING_HEIGHT - Rems(0.375)))
            .top(lerp(tokens::NAV_ROW_HEIGHT + Rems(0.25), Rems(0.)))
            .size(size)
            .flex()
            .items_center()
            .justify_center()
            .rounded(new_look::ROW_RADIUS)
            .hover(move |style| style.bg(hover))
            .child(components::icon(
                CadenceIcon::Plus,
                tokens::CONTROL_ICON,
                palette.text,
            ))
            .map(|add| {
                if collapsed {
                    rail_tooltip(add, "Create playlist".into(), self.tooltip_anchor.clone())
                } else {
                    add.tooltip(|window, cx| {
                        gpui_kit::component::tooltip::Tooltip::new("Create playlist")
                            .build(window, cx)
                    })
                }
            })
            .on_click(cx.listener(|_, _, _, cx| cx.emit(SidebarEvent::CreatePlaylist)));

        // The sidebar column's gap is a rem; these close it to the rows' own
        // spacing on the rail and open it to the heading's when expanded.
        div()
            .relative()
            .flex_none()
            .h(lerp(
                tokens::NAV_ROW_HEIGHT * 2. + Rems(0.25),
                HEADING_HEIGHT,
            ))
            .mt(lerp(Rems(-0.75), Rems(0.25)))
            .mb(lerp(Rems(0.), Rems(-0.5)))
            .child(link)
            .child(add)
    }

    /// The foot of the rail: What's new, with a pill while this version's
    /// notes are unopened (a dot when the rail is collapsed).
    fn whats_new_footer(
        &self,
        transition: &RowTransition,
        palette: CadencePalette,
        window: &mut Window,
        cx: &Context<Self>,
    ) -> AnyElement {
        let index = NAV_ITEMS.len();
        let selected = self.route == Route::WhatsNew;
        let collapsed = self.collapsed;
        let unseen = self.whats_new_unseen;
        let base = if selected {
            palette.selection
        } else {
            palette.canvas
        };
        let hover = self.hover.transition(index, cx.background_executor().now());
        let fill_color = row_fill(palette, selected, base, hover, window, cx);
        let focus_visible = components::is_focus_visible(&self.whats_new_focus, window);
        let progress = transition.progress;
        let row_width = transition.row_width;
        let fade = move |element: Div| element.opacity(progress);
        let fill = div()
            .h(tokens::NAV_ROW_HEIGHT)
            .rounded_xl()
            .overflow_hidden()
            .flex()
            .items_center()
            .gap_3()
            .relative()
            .pr(NAV_ROW_PAD)
            .bg(fill_color)
            .map(|fill| selected_material(fill, palette, selected))
            .when(focus_visible, |fill| {
                fill.shadow(row_focus(palette, selected))
            })
            .child(
                div()
                    .relative()
                    .w_5()
                    .flex_none()
                    .flex()
                    .items_center()
                    .child(components::icon(
                        CadenceIcon::Sparkle,
                        tokens::CONTROL_ICON,
                        row_ink(palette, selected, palette.text_primary),
                    ))
                    .when(unseen && collapsed, |icon| {
                        icon.child(
                            div()
                                .absolute()
                                .right_0()
                                .top_0()
                                .size_2()
                                .rounded_full()
                                .map(|fill| components::accent_fill(fill, palette)),
                        )
                    }),
            )
            .child(div().whitespace_nowrap().child("What’s new").map(fade))
            .when(unseen, |row| {
                row.child(
                    div()
                        .map(|badge| {
                            // The narrow sidebar has no room for the badge in
                            // the row's flow, where it is cut off, so in these
                            // looks it sits against the row's end instead.
                            if (palette.y2k() || palette.new_look()) && self.compact_layout {
                                badge.absolute().right(Rems(0.25))
                            } else {
                                badge.ml_auto()
                            }
                        })
                        .px(
                            if palette.y2k() || (palette.new_look() && self.compact_layout) {
                                Rems(0.375)
                            } else {
                                Rems(0.5)
                            },
                        )
                        .py_0p5()
                        .rounded_full()
                        .map(|fill| {
                            if palette.y2k() {
                                y2k::candy_snug(fill, palette)
                            } else {
                                components::accent_fill(fill, palette)
                            }
                        })
                        .text_color(rgb(palette.on_fill(palette.canvas)))
                        .text_size(tokens::CAPTION_TEXT)
                        .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                        .child("New")
                        .map(fade),
                )
            })
            .map(move |fill| {
                let (width, left, pad) =
                    sidebar_fill_geometry(NAV_ROW_PAD, NAV_GLYPH_WIDTH, row_width, progress);
                fill.w(width).ml(left).pl(pad)
            });
        let row = components::bare_button("sidebar-whats-new")
            .test_support()
            .track_focus(&self.whats_new_focus)
            .aria_selected(selected)
            .w_full()
            .h(tokens::NAV_ROW_HEIGHT)
            .justify_start()
            .text_color(rgb(row_ink(
                palette,
                selected,
                if selected {
                    palette.text_primary
                } else {
                    palette.text
                },
            )))
            .text_sm()
            .font_weight(gpui_kit::FontWeight::SEMIBOLD)
            .map(|row| self.y2k_row(row, palette, index, selected))
            .child(fill)
            .on_hover(cx.listener(move |this, hovered: &bool, _, cx| {
                this.hover
                    .set(index, *hovered, cx.background_executor().now());
                cx.notify();
            }))
            .when(collapsed, |row| {
                rail_tooltip(row, "What’s new".into(), self.tooltip_anchor.clone())
            })
            .on_click(cx.listener(|_, _, _, cx| {
                cx.emit(SidebarEvent::Navigate(Route::WhatsNew));
            }));
        div()
            .flex_none()
            .flex()
            .flex_col()
            .pt_2()
            // Opening the notes dismisses the row until the next update; Settings
            // keeps a way back. It stays while the notes are the open page.
            .when(unseen || selected, |footer| footer.child(row))
            .into_any_element()
    }

    /// In Y2K the selected row is set in the wide cut and reports where it is,
    /// so the sheet's tab can reach it. The others are ruled off with a hairline.
    fn y2k_row<E: Styled + ParentElement + gpui_kit::StatefulInteractiveElement>(
        &self,
        row: E,
        palette: CadencePalette,
        index: usize,
        selected: bool,
    ) -> E {
        if !palette.y2k() {
            return row;
        }
        if selected {
            let target = self.tab_target.clone();
            y2k::heading(row).on_prepaint(move |bounds, _, _| target.set(Some((index, bounds))))
        } else if index == NAV_ITEMS.len() {
            row
        } else {
            row.relative().child(
                div()
                    .absolute()
                    .left_3()
                    .right_3()
                    .bottom(px(-2.))
                    .h(px(1.))
                    .bg(y2k::hairline(palette)),
            )
        }
    }

    /// The right-click menu over a playlist, when one is open.
    fn playlist_menu_layer(
        &self,
        palette: CadencePalette,
        cx: &mut Context<Self>,
    ) -> Option<gpui_kit::Deferred> {
        let me = services::AppServices::session(cx)
            .read(cx)
            .profile()
            .map(|profile| profile.display_name.clone());
        self.playlist_menu.clone().map(|(playlist, position)| {
            let own = me
                .as_ref()
                .is_none_or(|me| playlist.owner == *me || playlist.owner == "You");
            deferred(
                anchored()
                    .position(position)
                    .anchor(Anchor::TopLeft)
                    .snap_to_window_with_margin(px(8.))
                    .child(
                        components::solid_menu_surface(palette)
                            .id("sidebar-playlist-menu")
                            .test_support()
                            .on_mouse_down_out(cx.listener(|this, _, _, cx| {
                                this.playlist_menu = None;
                                cx.notify();
                            }))
                            .child(
                                components::danger_menu_item(
                                    palette,
                                    "sidebar-playlist-delete",
                                    CadenceIcon::Trash,
                                    if own {
                                        "Delete playlist"
                                    } else {
                                        "Remove from library"
                                    },
                                )
                                .test_support()
                                .on_click(cx.listener(
                                    move |this, _, _, cx| {
                                        this.playlist_menu = None;
                                        cx.emit(SidebarEvent::DeletePlaylist(playlist.clone()));
                                        cx.notify();
                                    },
                                )),
                            ),
                    ),
            )
        })
    }

    fn panel(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let palette = appearance::Appearance::palette(cx);
        let collapsed = self.collapsed;
        let pinned_origin = self.pinned_origin;
        let expanded_width = expanded_sidebar_width(self.compact_layout);
        let frame = self.progress.frame(
            if collapsed { 0. } else { 1. },
            super::motion::sidebar_spring(),
            window,
            cx,
        );
        let progress = (frame.value() as f32).clamp(0., 1.);
        let width_range = expanded_width - COLLAPSED_SIDEBAR_WIDTH;
        // The rail's real width follows the spring, so the page edge slides with it.
        let shown_width = COLLAPSED_SIDEBAR_WIDTH + width_range * progress;
        self.visual_width = shown_width;
        self.shown_width.set(shown_width);
        let row_width = expanded_width - SIDEBAR_CONTENT_PAD * 2.;
        let transition = RowTransition {
            progress,
            row_width,
        };
        let show_local_files = self.library.read(cx).has_local_files();
        let new_look = palette.new_look();
        let nav_rows: Vec<_> = NAV_ITEMS
            .iter()
            .zip(&self.nav_focus)
            .filter(|(item, _)| item.route != Route::LocalFiles || show_local_files)
            .filter(|(item, _)| !(new_look && item.route == Route::Playlists))
            .map(|(item, focus_handle)| {
                self.nav_item(item, focus_handle, &transition, palette, window, cx)
            })
            .collect();
        // New lists What's new in the account menu, and heads the playlists
        // with their own row.
        let whats_new_footer =
            (!new_look).then(|| self.whats_new_footer(&transition, palette, window, cx));
        let playlists_heading =
            new_look.then(|| self.playlists_heading(&transition, palette, window, cx));
        let library = self.library.read(cx);
        let playlists = if library.playlists().is_empty() {
            library.pinned_playlists().clone()
        } else {
            library.playlists().clone()
        };
        let pins = library.pinned_playlists().clone();
        let pinned_albums = library.pinned_albums().clone();
        let albums_loaded = library.pinned_albums_loaded();
        // Nothing to list once the library has settled: offer the first one.
        let show_create = playlists.is_empty() && library.loaded();
        // New has its + beside the heading, so the empty spot offers music to
        // go back to instead of a second button.
        let jump_back = (show_create && new_look)
            .then(|| jump_back_albums(library.recently_played(), &pinned_albums));
        let catalog_changed = !Arc::ptr_eq(&self.playlist_source, &playlists);
        let pins_changed = !Arc::ptr_eq(&self.pinned_source, &pins)
            && self.pinned_source.as_ref() != pins.as_ref();
        if catalog_changed || pins_changed {
            // Rebuild only when either Arc changes, never per hover/frame.
            let pinned_keys: HashSet<_> = pins
                .iter()
                .map(|p| (p.provider, p.source_id.as_str()))
                .collect();
            let index_at = |position| {
                if catalog_changed {
                    position
                } else {
                    self.playlist_order[position]
                }
            };
            let is_pinned = |index: &usize| {
                pinned_keys.contains(&(
                    playlists[*index].provider,
                    playlists[*index].source_id.as_str(),
                ))
            };
            let mut order = Vec::with_capacity(playlists.len());
            order.extend((0..playlists.len()).map(index_at).filter(is_pinned));
            self.pinned_count = order.len();
            order.extend(
                (0..playlists.len())
                    .map(index_at)
                    .filter(|index| !is_pinned(index)),
            );
            self.playlist_source = playlists.clone();
            self.pinned_source = pins;
            self.playlist_order = order.into();
            self.playlist_hover = components::HoverHighlight::default();
            self.reorder_started = None;
            self.reorder_generation = 0;
        } else {
            // Local favorite/history writes can return an equal new pin snapshot.
            // Adopt its Arc without rebuilding the playlist order.
            self.pinned_source = pins;
        }
        let now = cx.background_executor().now();
        let albums_wanted = !pinned_albums.is_empty();
        if albums_wanted {
            self.albums_shown = pinned_albums;
        }
        self.albums_motion
            .follow(albums_wanted, albums_loaded, !cx.reduce_motion(), now);
        if self.albums_motion.running(now) {
            window.request_animation_frame();
        }
        let pinned_count = self.pinned_count;
        let order = self.playlist_order.clone();
        let active_playlist = if self.route == Route::Playlist {
            self.active_playlist.clone()
        } else {
            None
        };
        let reorder_generation = self.reorder_generation;
        let reorder_position = self.reorder_position;
        let reorder_destination = self.reorder_destination;
        let show_pinned = !playlists.is_empty();
        let reduce_motion = cx.reduce_motion();
        let reorder_progress = if reduce_motion {
            1.
        } else {
            self.reorder_started.map_or(1., |start| {
                (cx.background_executor()
                    .now()
                    .saturating_duration_since(start)
                    .as_secs_f32()
                    / 0.14)
                    .clamp(0., 1.)
            })
        };
        if reorder_progress < 1. {
            window.request_animation_frame();
        }
        let reorder_progress = ease_out_quint()(reorder_progress);
        // Labels stay mounted until the rail has fully closed, fading and
        // shrinking with the spring, so nothing pops in or out mid-slide.
        let labels_shown = !collapsed || progress > 0.001;
        // A row's side padding eases from centring the cover on the rail to
        // the expanded inset, so the cover glides instead of snapping.
        let collapsed_pad = (COLLAPSED_SIDEBAR_WIDTH
            - SIDEBAR_CONTENT_PAD * 2.
            - tokens::SIDEBAR_PLAYLIST_ARTWORK.size)
            / 2.;
        let row_pad = collapsed_pad + (Rems(0.75) - collapsed_pad) * progress;
        let pinned_section = div()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .gap_2()
            .when(labels_shown && !new_look, |section| {
                section.child(
                    collapsing(
                        div().child(components::section_label(palette, "Playlists")),
                        progress,
                        SECTION_LABEL_HEIGHT,
                        Rems(0.5),
                    )
                    .opacity(progress),
                )
            })
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .child(
                uniform_list(
                    "sidebar-playlists",
                    playlists.len(),
                    cx.processor(move |this, range: Range<usize>, window, cx| {
                        range
                            .filter_map(|position| {
                                let index = order[position];
                                playlists.get(index).cloned().map(|playlist| {
                                    let selected_playlist = playlist.clone();
                                    let menu_playlist = playlist.clone();
                                    let label = playlist.name.clone();
                                    let selected = active_playlist.as_deref()
                                        == Some(playlist.source_id.as_str());
                                    let base = if selected {
                                        palette.selection
                                    } else {
                                        palette.canvas
                                    };
                                    let pinned = position < pinned_count;
                                    let row = components::row_button(
                                        palette,
                                        (
                                            if pinned {
                                                "pinned-playlist"
                                            } else {
                                                "sidebar-playlist"
                                            },
                                            index,
                                        ),
                                    )
                                    .test_support()
                                    .h_11()
                                    .w_full()
                                    .min_w_0()
                                    .map(|row| match (palette.y2k(), selected) {
                                        (false, _) if palette.new_look() => {
                        selected_material(row.rounded(new_look::ROW_RADIUS), palette, selected)
                    }
                    (false, _) => row.bg(rgb(base)).rounded_lg(),
                                        (true, true) => y2k::pearl(row, palette).rounded_full(),
                                        (true, false) => row.rounded_full(),
                                    })
                                    .aria_selected(selected)
                                    // Settled and collapsed, the cover is centred as before; while the
                                    // rail moves its padding eases between the two positions.
                                    .map(move |row| {
                                        if progress <= 0. {
                                            row.justify_center()
                                        } else {
                                            row.justify_start().px(row_pad)
                                        }
                                    })
                                    .gap_2()
                                    .text_sm()
                                    .text_color(rgb(if selected {
                                        palette.marked(palette.text)
                                    } else {
                                        palette.text
                                    }))
                                    .child(components::artwork(
                                        palette,
                                        &this.image_cache,
                                        playlist.artwork_url.as_deref(),
                                        tokens::SIDEBAR_PLAYLIST_ARTWORK,
                                        CadenceIcon::Playlist,
                                    ))
                                    .when(pinned && labels_shown, |row| {
                                        row.child(div().flex_none().opacity(progress).child(
                                            components::icon(
                                                CadenceIcon::PinFilled,
                                                Rems(0.625),
                                                palette.text_muted,
                                            ),
                                        ))
                                    })
                                    .when(labels_shown, |row| {
                                        row.child(
                                            div()
                                                .flex_1()
                                                .min_w_0()
                                                .text_ellipsis()
                                                .line_clamp(1)
                                                .opacity(progress)
                                                .child(playlist.name),
                                        )
                                    })
                                    .when(collapsed, |row| {
                                        rail_tooltip(
                                            row,
                                            label.clone(),
                                            this.tooltip_anchor.clone(),
                                        )
                                    })
                                    .on_hover(cx.listener(move |this, hovered: &bool, _, cx| {
                                        this.playlist_hover.set(
                                            index,
                                            *hovered,
                                            cx.background_executor().now(),
                                        );
                                        cx.notify();
                                    }))
                                    .when(
                                        menu_playlist.provider == model::Provider::Spotify,
                                        |row| {
                                            let writer = this.row_bounds.clone();
                                            row.on_prepaint(move |value, window, _| {
                                                // The measuring canvas starts inside the row's padding.
                                                let pad = if progress <= 0. {
                                                    px(0.)
                                                } else {
                                                    row_pad.to_pixels(window.rem_size())
                                                };
                                                let mut value = value;
                                                value.origin.x -= pad;
                                                writer.borrow_mut().insert(index, value);
                                            })
                                            .on_mouse_down(
                                                gpui_kit::MouseButton::Right,
                                                cx.listener(move |this, event: &gpui_kit::MouseDownEvent, _, cx| {
                                                    cx.stop_propagation();
                                                    // Always beside the row, level with its top.
                                                    let position = match this.row_bounds.borrow().get(&index) {
                                                        Some(row) => point(row.right() + px(8.), row.top()),
                                                        None => event.position,
                                                    };
                                                    this.playlist_menu =
                                                        Some((menu_playlist.clone(), position));
                                                    cx.notify();
                                                }),
                                            )
                                        },
                                    )
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        if let Some(position) =
                                            this.playlist_order.iter().position(|id| *id == index)
                                        {
                                            this.promote_playlist(position, cx);
                                        }
                                        cx.emit(SidebarEvent::OpenPlaylist {
                                            playlist: selected_playlist.clone(),
                                            origin: pinned_origin,
                                        })
                                    }));
                                    let row = if let Some(hover) = this
                                        .playlist_hover
                                        .transition(index, cx.background_executor().now())
                                        // A selected row with a material keeps it.
                                        .filter(|_| {
                                            !((palette.y2k() || palette.new_look()) && selected)
                                        })
                                    {
                                        if palette.y2k() || palette.new_look() {
                                            let (clear, lit) = if palette.y2k() {
                                                y2k::row_hover(palette)
                                            } else {
                                                new_look::row_hover(palette)
                                            };
                                            hover.apply_over(row, window, clear, lit, reduce_motion)
                                        } else {
                                            hover.apply(
                                                row,
                                                window,
                                                base,
                                                palette.control_hover,
                                                reduce_motion,
                                            )
                                        }
                                    } else {
                                        row.into_any_element()
                                    };
                                    let offset = if reorder_generation == 0 {
                                        0.
                                    } else if position == reorder_destination {
                                        (reorder_position - reorder_destination) as f32
                                    } else if position > reorder_destination
                                        && position <= reorder_position
                                    {
                                        -1.
                                    } else {
                                        0.
                                    };
                                    div()
                                        .relative()
                                        .w_full()
                                        .top(Rems(offset * 2.75 * (1. - reorder_progress)))
                                        .child(row)
                                        .into_any_element()
                                })
                            })
                            .collect()
                    }),
                )
                .track_scroll(&self.playlist_scroll)
                .size_full(),
            )
                    // Hidden in the narrow rail, which has no room for it.
                    .when(!(collapsed && progress <= 0.001), |list| {
                        list.child(components::scrollbar(&self.playlist_scroll))
                    }),
            );
        // One layout for every width. The row's side padding already narrows it
        // to the size of a cover when the rail closes, so the button only has to
        // ease its height and corners to match, and let its label fade and clip
        // away. Nothing switches layout part-way through the glide.
        let cover = tokens::SIDEBAR_PLAYLIST_ARTWORK;
        let create_height = cover.size + (Rems(2.75) - cover.size) * progress;
        let create_radius = cover.radius + (Rems(0.5) - cover.radius) * progress;
        let create_button = components::button(palette, "sidebar-create-playlist")
            .test_support()
            .aria_label("Create playlist")
            .w_full()
            .h(create_height)
            .rounded(create_radius)
            .overflow_hidden()
            .flex()
            .items_center()
            .justify_center()
            .border_1()
            .border_dashed()
            .border_color(if palette.y2k() {
                y2k::edge(palette)
            } else {
                rgb(palette.border)
            })
            .text_size(tokens::BODY_TEXT)
            .font_weight(gpui_kit::FontWeight::MEDIUM)
            .text_color(rgb(palette.text_muted))
            .hover(|style| {
                style
                    .bg(rgb(palette.control))
                    .text_color(rgb(palette.text_primary))
            })
            .child(components::icon(
                CadenceIcon::Plus,
                tokens::CONTROL_ICON,
                palette.text_muted,
            ))
            .when(labels_shown, |button| {
                button.child(
                    div()
                        .id("sidebar-create-label")
                        .test_support()
                        .flex_none()
                        .overflow_hidden()
                        .whitespace_nowrap()
                        .ml(Rems(0.5) * progress)
                        .max_w(Rems(9.) * progress)
                        .opacity(progress)
                        .child("Create playlist"),
                )
            })
            .on_click(cx.listener(|_, _, _, cx| cx.emit(SidebarEvent::CreatePlaylist)));
        let jump_back =
            jump_back.map(|albums| self.jump_back_section(&albums, row_pad, progress, palette, cx));
        let create_section = div()
            .px(row_pad)
            .flex()
            .flex_col()
            .gap_2()
            .when(labels_shown && !new_look, |section| {
                section.child(
                    collapsing(
                        div().child(components::section_label(palette, "Playlists")),
                        progress,
                        SECTION_LABEL_HEIGHT,
                        Rems(0.5),
                    )
                    .opacity(progress),
                )
            })
            .child(create_button);
        let (albums_in, albums_row_in) = self.albums_motion.at(now);
        let albums_section = (!self.albums_shown.is_empty() && albums_in > 0.)
            .then(|| self.albums_section(albums_in, albums_row_in, row_pad, progress, palette, cx));
        let toggle_focus_visible = components::is_focus_visible(&self.toggle_focus, window);
        // In New only the panel button toggles the open sidebar; the mark and
        // the name do nothing there (on Windows they move the window).
        let split_toggle = new_look && !collapsed;
        let toggle_label = if collapsed {
            "Expand sidebar"
        } else {
            "Collapse sidebar"
        };
        let toggle_tooltip = move |window: &mut Window, cx: &mut App| {
            gpui_kit::component::tooltip::Tooltip::new(toggle_label).build(window, cx)
        };
        let toggle_slot = if new_look {
            let glyph = components::icon(CadenceIcon::Panel, tokens::CONTROL_ICON, palette.text);
            if split_toggle {
                let hover = new_look::veil(palette);
                components::control(palette, div().id("sidebar-toggle"))
                    .test_support()
                    .track_focus(&self.toggle_focus)
                    .aria_label(toggle_label)
                    .occlude()
                    .size(PANEL_BUTTON_SIZE)
                    .flex_none()
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(new_look::ROW_RADIUS)
                    .hover(move |style| style.bg(hover))
                    .active(|style| style.opacity(0.82))
                    .child(glyph)
                    .tooltip_show_delay(Duration::ZERO)
                    .tooltip(toggle_tooltip)
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.set_collapsed(true, cx);
                    }))
                    .into_any_element()
            } else {
                div()
                    .size(PANEL_BUTTON_SIZE)
                    .flex_none()
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(glyph)
                    .into_any_element()
            }
        } else {
            components::icon(
                CadenceIcon::ChevronLeft,
                tokens::CONTROL_ICON,
                palette.text_primary,
            )
            .into_any_element()
        };
        let brand_fill = div()
            .h_12()
            .rounded_xl()
            .overflow_hidden()
            .flex()
            .items_center()
            .gap(tokens::BRAND_LABEL_GAP)
            .pr(BRAND_ROW_PAD)
            .when(toggle_focus_visible && !split_toggle, |fill| {
                fill.shadow(components::inset_focus_ring(palette))
            })
            .when(!split_toggle, |fill| {
                fill.hover(|style| style.bg(rgb(palette.control)))
            })
            .map(|fill| {
                if palette.y2k() {
                    fill.child(y2k::brand_mark(palette, BRAND_LOGO_SIZE))
                } else if palette.no_frame() {
                    fill.child(no_frame::brand_mark(palette, BRAND_LOGO_SIZE))
                } else {
                    fill.child(
                        img(self.brand_mark.clone())
                            .size(BRAND_LOGO_SIZE)
                            .flex_none(),
                    )
                }
            })
            .child(
                div()
                    .whitespace_nowrap()
                    .child("Sonder")
                    .map(|label| components::heading_face(label, palette))
                    .map(move |label| label.opacity(progress)),
            )
            .child(div().flex_1())
            .child(
                div()
                    .w(tokens::CONTROL_ICON)
                    .h_12()
                    .flex_none()
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(toggle_slot)
                    .map(move |button| button.opacity(progress)),
            )
            .map(move |fill| {
                let (width, left, pad) =
                    sidebar_fill_geometry(BRAND_ROW_PAD, BRAND_LOGO_SIZE, row_width, progress);
                // The logo is a bitmap, so a fractional position during the glide
                // is drawn rounded one way and then lands a pixel off when the
                // glide ends. Keep its offset on whole device pixels throughout.
                let device = |size: Rems| {
                    let scale = window.scale_factor();
                    let pixels = size.to_pixels(window.rem_size());
                    (pixels * scale).round() / scale
                };
                fill.w(width).ml(device(left)).pl(device(pad))
            });
        let brand = if split_toggle {
            div()
                .h_12()
                .w_full()
                .flex_none()
                .flex()
                .items_center()
                .text_color(rgb(palette.text_primary))
                .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                .child(brand_fill)
                .into_any_element()
        } else {
            components::bare_button("sidebar-toggle")
                .test_support()
                .track_focus(&self.toggle_focus)
                // On New's narrow rail the mark is the one thing to click, so
                // it is not part of the window's drag space.
                .when(new_look, |brand| brand.aria_label(toggle_label).occlude())
                .h_12()
                .w_full()
                .flex_none()
                .justify_start()
                .items_center()
                .text_color(rgb(palette.text_primary))
                .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                .child(brand_fill)
                .tooltip_show_delay(Duration::ZERO)
                .tooltip(toggle_tooltip)
                .on_click(cx.listener(|this, _, _, cx| {
                    let collapsed = !this.collapsed;
                    this.set_collapsed(collapsed, cx);
                }))
                .into_any_element()
        };

        let playlist_menu = self.playlist_menu_layer(palette, cx);

        div()
            .w(shown_width)
            .h_full()
            .flex_none()
            .overflow_hidden()
            // Y2K's rail is the bare canvas, so the sheet's tab shows through.
            // New's rail is the bare frame.
            .when(!palette.y2k() && !palette.new_look(), |rail| {
                rail.bg(rgb(palette.canvas))
                    .border_r_1()
                    .border_color(rgb(palette.border))
            })
            .child(
                div()
                    .w(shown_width)
                    .h_full()
                    .flex_none()
                    .flex()
                    .flex_col()
                    .gap_4()
                    .p(SIDEBAR_CONTENT_PAD)
                    .pt(tokens::SIDEBAR_TOP_INSET)
                    // Room for What's new's tab above the sheet's bottom corner.
                    .when(palette.y2k(), |rail| rail.pb(Rems(3.25)))
                    .child(brand)
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            // Level with the page card's first row.
                            .when(new_look, |nav| nav.pt_2())
                            .when(labels_shown && !new_look, |nav| {
                                // The label sits outside the rows' gapped column, and the
                                // space under it is its own padding on an inner div, so one
                                // height shrinks to nothing: a negative margin or padding on
                                // the shrinking block itself leaves a few pixels behind that
                                // jump when it unmounts.
                                nav.child(
                                    collapsing(
                                        div().child(
                                            div().px_3().pb_2().child(components::section_label(
                                                palette, "Library",
                                            )),
                                        ),
                                        progress,
                                        SECTION_LABEL_HEIGHT + Rems(0.5),
                                        Rems(0.),
                                    )
                                    .opacity(progress),
                                )
                            })
                            .child(div().flex().flex_col().gap_1().children(nav_rows)),
                    )
                    .children(playlists_heading)
                    .when(show_pinned, |sidebar| {
                        sidebar.child(
                            div()
                                .flex_1()
                                .min_h_0()
                                .flex()
                                .flex_col()
                                .child(pinned_section)
                                .map(move |pinned| {
                                    pinned.opacity(if collapsed { 1. } else { progress })
                                }),
                        )
                    })
                    .children(albums_section)
                    .when(show_create, |panel| {
                        match jump_back {
                            // New's rail is too narrow to say what these are.
                            Some(section) => panel.when(labels_shown, |panel| panel.child(section)),
                            None => panel.child(create_section),
                        }
                        .child(div().flex_1())
                    })
                    .when(!show_pinned && !show_create, |panel| {
                        panel.child(div().flex_1())
                    })
                    .children(self.update_card(
                        palette,
                        collapsed && progress <= 0.001,
                        !cx.reduce_motion(),
                        &transition,
                    ))
                    .children(whats_new_footer),
            )
            .children(playlist_menu)
    }
}

impl Render for Sidebar {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if appearance::Appearance::palette(cx).apple() {
            self.apple_panel(window, cx)
        } else {
            self.panel(window, cx).into_any_element()
        }
    }
}

/// Native pointer tooltips use the pointer's bottom-right corner. Rail labels
/// instead follow the trigger's current layout, including scrolling/reordering.
/// One view exists only while hovered; no animation or timer is added.
fn rail_tooltip<E: StatefulInteractiveElement + gpui_kit::component::ElementExt>(
    row: E,
    label: SharedString,
    bounds: Rc<Cell<Bounds<Pixels>>>,
) -> E {
    let writer = bounds.clone();
    row.on_prepaint(move |value, window, _| {
        if value.contains(&window.mouse_position()) {
            writer.set(value);
        }
    })
    .tooltip_show_delay(Duration::ZERO)
    .tooltip(move |_, cx| {
        cx.new(|_| RailTooltip {
            bounds: bounds.clone(),
            label: label.clone(),
        })
        .into()
    })
}

struct RailTooltip {
    bounds: Rc<Cell<Bounds<Pixels>>>,
    label: SharedString,
}

impl Render for RailTooltip {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let palette = appearance::Appearance::palette(cx);
        let bounds = self.bounds.get();
        gpui_kit::base::Positioner::side(bounds)
            .placement(gpui_kit::base::Placement::Right)
            .offset(px(8.))
            .child(
                div()
                    .id("sidebar-tooltip")
                    .test_support()
                    .max_w(Rems(22.))
                    .py(Rems(0.375))
                    .px_3()
                    .line_height(Rems(1.25))
                    .rounded_md()
                    .bg(rgb(palette.surface_raised))
                    .text_color(rgb(palette.text_primary))
                    .text_size(Rems(0.875))
                    .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                    .child(div().max_w(Rems(20.5)).child(self.label.clone())),
            )
    }
}
