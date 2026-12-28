//! Lyrics for the playing song, in a side panel, over the whole page, or as one
//! line above the player.
//!
//! Nothing is asked of the network until this view is on screen, and a song is
//! asked for once: answers are kept for the last few songs. While a synced song
//! plays, a single timer is set for the moment the next line starts, so the view
//! redraws a few times a minute rather than every frame. A line change glides:
//! for a third of a second the lines ease up while the old line shrinks and the
//! new one grows, then the view goes quiet again.

use std::{collections::VecDeque, time::Instant};

use super::*;
use crate::{
    backend::BackendCommand,
    lyrics::{Line, Lyrics, Query},
};
use gpui_kit::TestSupportExt as _;

/// How many songs' answers are kept, including songs with no lyrics.
const CACHE_ENTRIES: usize = 16;
/// The soonest a line change is scheduled, so a clock that runs a hair early
/// cannot spin the timer.
const MIN_DELAY_MS: u32 = 30;
/// The most lines drawn for one song.
const MAX_LINES: usize = 300;
/// The cover on the Now playing page, and the narrowest window (in rems) that
/// still has room for it beside the lyrics.
const NOW_PLAYING_COVER: tokens::ArtworkSize = tokens::ArtworkSize {
    size: Rems(24.),
    radius: Rems(1.),
};
const NOW_PLAYING_MIN_WIDTH: f32 = 62.;
/// Apple's cover is smaller, and fits beside the words in less.
const APPLE_COVER: tokens::ArtworkSize = tokens::ArtworkSize {
    size: Rems(330. / 16.),
    radius: Rems(0.5),
};
const APPLE_MIN_WIDTH: f32 = 46.;
/// Where the current line sits, as a share of the height.
const CURRENT_AT: f32 = 0.34;
/// How far (in pixels) the column may sit from where it last placed itself
/// before the listener is taken to have moved it with the wheel or the bar.
const MOVED_BY_LISTENER: f32 = 2.;
/// Scrolling back to within this many pixels of the current line hands the
/// column back to the song.
const CAUGHT_UP: f32 = 6.;
/// How long the column takes to glide back to the current line.
const RETURN_GLIDE: Duration = Duration::from_millis(320);
/// While the listener browses, lines far from the current one are held at least
/// this strong, so the words they came to read stay legible.
const BROWSING_STRENGTH: f32 = 0.62;
/// How wide the side panel is until the listener drags its edge, and the
/// limits of that drag (in rems). It never takes more than `PANEL_MAX_SHARE`
/// of the window, so the page behind it stays usable.
const PANEL_DEFAULT: f32 = 26.25;
const PANEL_MIN: f32 = 20.;
const PANEL_MAX: f32 = 52.;
const PANEL_MAX_SHARE: f32 = 0.6;
/// The strip along the panel's edge that takes the drag, in pixels.
const PANEL_GRAB: f32 = 8.;

/// The panel's width in rems for a pointer at `pointer` (pixels from the left
/// of a window `viewport` wide), kept within what the window can spare.
fn panel_rems(pointer: f32, viewport: f32, rem: f32) -> f32 {
    limit_panel((viewport - pointer) / rem, viewport, rem)
}

fn limit_panel(rems: f32, viewport: f32, rem: f32) -> f32 {
    let most = (viewport * PANEL_MAX_SHARE / rem).clamp(PANEL_MIN, PANEL_MAX);
    rems.clamp(PANEL_MIN, most)
}

/// Payload for the drag on the panel's edge. gpui delivers pointer moves
/// during a drag even once the pointer leaves the hitbox, which a plain
/// mouse-move handler would not.
#[derive(Clone)]
struct PanelEdgeDrag;

/// The panel arriving: it fades in while sliding in from the right edge.
pub(super) const PANEL_ENTER: Duration = Duration::from_millis(220);
pub(super) const PANEL_SLIDE: f32 = 24.;
/// The panel leaving: the same fade and slide backwards, a little quicker,
/// because the listener has already decided.
pub(super) const PANEL_EXIT: Duration = Duration::from_millis(160);
/// The lines arriving once the panel is up: the one being sung first, the rest
/// spreading out from it a beat apart, by fading only.
const RIPPLE_LEAD: Duration = Duration::from_millis(60);
const RIPPLE_STEP: Duration = Duration::from_millis(80);
const RIPPLE_FADE: Duration = Duration::from_millis(420);
/// Lines further than this from the current one arrive with the last ring.
const RIPPLE_RINGS: usize = 6;

/// A strong ease-out: quick to answer, slow to settle.
fn ease_out(progress: f32) -> f32 {
    1. - (1. - progress.clamp(0., 1.)).powi(4)
}

/// How far an animation that began `elapsed` ago, after `delay`, has got.
pub(super) fn progress(elapsed: Duration, delay: Duration, length: Duration) -> f32 {
    ease_out(elapsed.saturating_sub(delay).as_secs_f32() / length.as_secs_f32())
}

enum State {
    Idle,
    Loading,
    Ready(Arc<Lyrics>),
    Missing,
    Failed,
}

/// Raised when the listener closes the lyrics.
pub(super) struct CloseLyrics;

impl EventEmitter<CloseLyrics> for LyricsPane {}

pub(super) struct LyricsPane {
    backend: BackendHandle,
    player: Entity<player::Player>,
    view: LyricsView,
    state: State,
    /// The song the state answers for.
    key: Option<String>,
    cache: VecDeque<(String, Arc<Lyrics>)>,
    request: Option<gpui_kit::Task<()>>,
    /// Wakes the view when the next line starts. Replaced on every draw.
    tick: Option<gpui_kit::Task<()>>,
    scroll: gpui_kit::ScrollHandle,
    motion: Motion,
    /// When the panel was opened, while it is still arriving.
    entered: Option<Instant>,
    /// When the panel was closed, while it is still leaving.
    left: Option<Instant>,
    /// The lines arrive once the column has its first placement; `waiting`
    /// holds that back, and `rippling` is when it began.
    waiting: bool,
    rippling: Option<Instant>,
    /// The side panel's width in rems, and whether its edge is being dragged.
    panel_width: f32,
    resizing: bool,
    _player_events: Subscription,
}

/// Where the glide from one line to the next has got to.
struct Motion {
    /// The line (by style anchor, -1 before the first) the view is laid out for.
    target: Option<isize>,
    /// Which line is in focus, as a position that eases from line to line. A
    /// line that arrives while it is still moving takes it over smoothly.
    focus: gpui_motion_kit::ValueState,
    /// Whether the focus was still moving at the last draw.
    moving: bool,
    /// Frames still to re-place the view after a jump, so it follows the layout
    /// of the lines it has just been given rather than the previous song's.
    settling: u8,
    /// Frames asked for while the lines had no layout yet. A view that never
    /// gets one (hidden, or zero-sized) must not ask for frames forever.
    unmeasured: u8,
    /// Frames still to re-place the column after a glide ends. The column is
    /// placed from where lines were laid out on the previous frame, so the
    /// last frame of a glide leaves it a pixel or so off the final sizes.
    trailing: u8,
    /// Where the column was last placed (its scroll offset, in pixels). If it
    /// is anywhere else at the next draw, the listener moved it.
    placed: Option<f32>,
    /// The listener has scrolled away with the wheel or the scrollbar, so the
    /// column stays where they left it until they return to the current line.
    browsing: bool,
    /// The glide back to the current line: when it began and where it began.
    returning: Option<(Instant, f32)>,
}

impl Default for Motion {
    fn default() -> Self {
        Self {
            target: None,
            focus: gpui_motion_kit::ValueState::new(0.),
            moving: false,
            settling: 0,
            unmeasured: 0,
            trailing: 0,
            placed: None,
            browsing: false,
            returning: None,
        }
    }
}

/// Which way the current line lies from where the listener has scrolled to.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Live {
    Above,
    Below,
}

/// Type sizes for one way of showing the lines.
#[derive(Clone, Copy)]
struct Scale {
    current: Rems,
    near: Rems,
    padding: Rems,
}

/// How one line is drawn.
#[derive(Clone, Copy)]
struct Look {
    scale: Scale,
    palette: CadencePalette,
    /// Whether a line can be clicked to seek.
    synced: bool,
}

impl Scale {
    const PANEL: Self = Self {
        current: Rems(1.9),
        near: Rems(1.25),
        padding: Rems(0.35),
    };
    const PAGE: Self = Self {
        current: Rems(2.75),
        near: Rems(2.),
        padding: Rems(0.5),
    };
    const APPLE_PANEL: Self = Self {
        current: Rems(18. / 16.),
        near: Rems(17. / 16.),
        padding: Rems(6. / 16.),
    };
    const APPLE_PAGE: Self = Self {
        current: Rems(27. / 16.),
        near: Rems(24. / 16.),
        padding: Rems(7. / 16.),
    };
}

impl LyricsPane {
    pub(super) fn new(backend: BackendHandle, cx: &mut Context<Self>) -> Self {
        let player = services::AppServices::player(cx);
        Self {
            backend,
            _player_events: cx.observe(&player, |_, _, cx| cx.notify()),
            player,
            view: LyricsView::default(),
            state: State::Idle,
            key: None,
            cache: VecDeque::new(),
            request: None,
            tick: None,
            scroll: gpui_kit::ScrollHandle::new(),
            motion: Motion::default(),
            entered: None,
            left: None,
            waiting: false,
            rippling: None,
            panel_width: services::AppServices::lyrics_panel_width(cx).unwrap_or(PANEL_DEFAULT),
            resizing: false,
        }
    }

    fn resize_to(&mut self, pointer: Pixels, window: &Window, cx: &mut Context<Self>) {
        let width = panel_rems(
            f32::from(pointer),
            f32::from(window.viewport_size().width),
            f32::from(window.rem_size()),
        );
        self.resizing = true;
        if (width - self.panel_width).abs() > f32::EPSILON {
            self.panel_width = width;
            cx.notify();
        }
    }

    /// The drag is over: keep the width for next time.
    fn end_resize(&mut self, cx: &mut Context<Self>) {
        if !std::mem::take(&mut self.resizing) {
            return;
        }
        let width = self.panel_width;
        if let Some(result) = services::AppServices::set_lyrics_panel_width(width, cx) {
            services::preference_save_error("lyrics panel width", result);
        }
        cx.notify();
    }

    /// Double-clicking the edge puts the panel back to its usual width.
    fn reset_width(&mut self, cx: &mut Context<Self>) {
        self.panel_width = PANEL_DEFAULT;
        self.resizing = true;
        self.end_resize(cx);
    }

    /// Forgets where the lines were, so the next draw places them afresh.
    fn reset_motion(&mut self) {
        self.motion = Motion::default();
        self.scroll.set_offset(point(px(0.), px(0.)));
    }

    #[cfg(test)]
    pub(super) fn scroll_offset_y(&self) -> f32 {
        f32::from(self.scroll.offset().y)
    }

    #[cfg(test)]
    pub(super) fn gliding(&self) -> bool {
        self.motion.moving || self.motion.settling > 0 || self.motion.returning.is_some()
    }

    #[cfg(test)]
    pub(super) fn browsing(&self) -> bool {
        self.motion.browsing
    }

    /// The pane was just opened: place the lines without a glide.
    pub(super) fn reopened(&mut self, cx: &mut Context<Self>) {
        self.reset_motion();
        self.entered = Some(cx.background_executor().now());
        self.left = None;
        self.waiting = true;
        self.rippling = None;
        cx.notify();
    }

    /// The pane was just closed: it fades and slides out before it goes. The
    /// strip is a single line along the bottom and simply goes.
    pub(super) fn closed(&mut self, cx: &mut Context<Self>) {
        if self.view != LyricsView::Strip && !cx.reduce_motion() && self.left.is_none() {
            self.left = Some(cx.background_executor().now());
            cx.notify();
        }
    }

    /// The place the pane still occupies while it leaves.
    pub(super) fn leaving(&self, cx: &App) -> Option<LyricsView> {
        let at = self.left?;
        (cx.background_executor().now().saturating_duration_since(at) < PANEL_EXIT)
            .then_some(self.view)
    }

    /// How long the lines have been arriving, or `None` once they are all in
    /// (or when motion is reduced). The ripple begins the first time the lines
    /// are on screen after the pane opened, so it is not spent on a column
    /// that is still being placed.
    fn ripple_age(&mut self, shown: bool, window: &mut Window, cx: &App) -> Option<Duration> {
        if cx.reduce_motion() {
            self.waiting = false;
            self.rippling = None;
            return None;
        }
        if self.waiting && shown {
            self.waiting = false;
            self.rippling = Some(cx.background_executor().now());
        }
        let age = cx
            .background_executor()
            .now()
            .saturating_duration_since(self.rippling?);
        if age >= RIPPLE_LEAD + RIPPLE_STEP * RIPPLE_RINGS as u32 + RIPPLE_FADE {
            self.rippling = None;
            return None;
        }
        window.request_animation_frame();
        Some(age)
    }

    /// How far a line has faded in, given how far it is from the focus.
    fn arrival(age: Option<Duration>, distance: usize) -> f32 {
        age.map_or(1., |age| {
            let delay = RIPPLE_LEAD + RIPPLE_STEP * distance.min(RIPPLE_RINGS) as u32;
            progress(age, delay, RIPPLE_FADE)
        })
    }

    pub(super) fn set_view(&mut self, view: LyricsView, cx: &mut Context<Self>) {
        if self.view != view {
            self.view = view;
            self.reset_motion();
            cx.notify();
        }
    }

    /// Asks for the playing song's lyrics when it is not the one already
    /// shown or on its way.
    fn sync(&mut self, track: Option<&model::Track>, cx: &mut Context<Self>) {
        let key = track.map(|track| {
            track
                .spotify_uri
                .clone()
                .unwrap_or_else(|| track.source_id.clone())
        });
        if self.key == key {
            return;
        }
        self.key = key.clone();
        self.request = None;
        self.reset_motion();
        let (Some(track), Some(key)) = (track, key) else {
            self.state = State::Idle;
            return;
        };
        if let Some((_, hit)) = self.cache.iter().find(|(known, _)| *known == key) {
            self.state = if hit.is_empty() {
                State::Missing
            } else {
                State::Ready(hit.clone())
            };
            return;
        }
        self.state = State::Loading;
        let query = Query {
            spotify_id: track
                .spotify_uri
                .as_deref()
                .and_then(|uri| uri.strip_prefix("spotify:track:"))
                .map(str::to_owned),
            title: track.title.to_string(),
            artist: track.artists.first().map_or_else(
                || track.artist.to_string(),
                |artist| artist.name.to_string(),
            ),
            album: track.album.to_string(),
            duration_ms: track.duration_ms,
        };
        // Dropping this task on the next song drops the reply, which ends the
        // request.
        let reply = catalog::request(&self.backend, |respond| BackendCommand::LoadLyrics {
            query,
            respond,
        });
        self.request = Some(cx.spawn(async move |this, cx| {
            let result = reply.await;
            let _ = this.update(cx, |this, cx| {
                if this.key.as_deref() != Some(key.as_str()) {
                    return;
                }
                match result {
                    Ok(lyrics) => {
                        let lyrics = Arc::new(lyrics);
                        this.cache.push_back((key, lyrics.clone()));
                        while this.cache.len() > CACHE_ENTRIES {
                            this.cache.pop_front();
                        }
                        this.state = if lyrics.is_empty() {
                            State::Missing
                        } else {
                            State::Ready(lyrics)
                        };
                    }
                    Err(error) => {
                        log::debug!("lyrics: {error}");
                        this.state = State::Failed;
                    }
                }
                cx.notify();
            });
        }));
    }

    /// Sets one timer for when the next line begins, while the song plays.
    fn arm_tick(
        &mut self,
        lyrics: &Lyrics,
        current: Option<usize>,
        position_ms: u32,
        playing: bool,
        cx: &mut Context<Self>,
    ) {
        self.tick = playing
            .then(|| lyrics.next_start_ms(current))
            .flatten()
            .map(|start| {
                let delay = start.saturating_sub(position_ms).max(MIN_DELAY_MS);
                cx.spawn(async move |this, cx| {
                    cx.background_executor()
                        .timer(Duration::from_millis(u64::from(delay)))
                        .await;
                    let _ = this.update(cx, |_, cx| cx.notify());
                })
            });
    }

    fn seek(&mut self, position_ms: u32, cx: &mut Context<Self>) {
        self.player
            .update(cx, |player, cx| player.seek(position_ms, cx));
        // The listener has picked a line to hear, so follow the song from there.
        self.return_to_live(cx);
    }

    /// Hands the column back to the song: it glides from wherever the listener
    /// left it to the current line, and follows from there.
    fn return_to_live(&mut self, cx: &mut Context<Self>) {
        if !self.motion.browsing {
            return;
        }
        self.motion.browsing = false;
        let from = f32::from(self.scroll.offset().y);
        // The glide begins where the listener left the column, which is not
        // where it was last placed, but it is not them moving it again.
        self.motion.placed = Some(from);
        self.motion.returning =
            (!cx.reduce_motion()).then(|| (cx.background_executor().now(), from));
        cx.notify();
    }

    fn note(palette: CadencePalette, text: &'static str) -> Div {
        div()
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .text_size(tokens::BODY_TEXT)
            .text_color(rgb(palette.text_muted))
            .child(text)
    }

    /// One line. Blank lines (instrumental breaks) show as a note.
    fn line(
        &self,
        index: usize,
        line: &Line,
        size: Rems,
        strength: f32,
        look: Look,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Look {
            scale,
            palette,
            synced,
        } = look;
        let text = if line.text.is_empty() {
            "♪".to_owned()
        } else {
            line.text.clone()
        };
        let start_ms = line.start_ms;
        div()
            .id(("lyric-line", index))
            .test_support()
            .flex_none()
            // A followed line is as wide as its type is big. Text laid out at
            // a size and at a width in the same proportion breaks at the same
            // words, so a line keeps its shape as it grows into focus rather
            // than hopping from one row to two.
            .when(synced, |row| {
                row.w(relative((size.0 / scale.current.0).clamp(0.1, 1.)))
            })
            .when(!synced, |row| row.w_full())
            .py(scale.padding)
            .font_weight(gpui_kit::FontWeight::BOLD)
            .line_height(relative(1.2))
            .text_size(size)
            // Y2K sets the line being sung in its accent; Apple keeps it in
            // the titles' colour.
            .text_color(rgb(
                if synced && size.0 > (scale.current.0 + scale.near.0) / 2. {
                    if palette.apple() {
                        palette.text_primary
                    } else {
                        palette.marked(palette.text_primary)
                    }
                } else {
                    palette.text_primary
                },
            ))
            .opacity(strength)
            .when(synced, |row| {
                row.cursor_pointer()
                    .hover(|style| style.opacity((strength + 0.3).min(1.)))
                    .on_click(cx.listener(move |this, _, _, cx| this.seek(start_ms, cx)))
            })
            .child(text)
            .into_any_element()
    }

    fn body(
        &mut self,
        lyrics: &Arc<Lyrics>,
        current: Option<usize>,
        scale: Scale,
        palette: CadencePalette,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if !lyrics.synced {
            // Without timestamps there is nothing to follow; just let it scroll.
            let look = Look {
                scale,
                palette,
                synced: false,
            };
            let age = self.ripple_age(true, window, cx);
            return div()
                .relative()
                .size_full()
                .child(
                    div()
                        .id("lyrics-scroll")
                        .size_full()
                        .overflow_y_scroll()
                        .track_scroll(&self.scroll)
                        .children(lyrics.lines.iter().take(MAX_LINES).enumerate().map(
                            |(index, line)| {
                                let strength = 0.85 * Self::arrival(age, index);
                                self.line(index, line, scale.near, strength, look, cx)
                            },
                        )),
                )
                .child(components::scrollbar(&self.scroll))
                .into_any_element();
        }
        self.synced_body(lyrics, current, scale, palette, window, cx)
    }

    /// The lines in one scrolling column, with the current one a third of the
    /// way down. Moving to the next line eases the column up while the old line
    /// shrinks and the new one grows; both happen in the same frames.
    fn synced_body(
        &mut self,
        lyrics: &Arc<Lyrics>,
        current: Option<usize>,
        scale: Scale,
        palette: CadencePalette,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let reduce_motion = cx.reduce_motion();
        let count = lyrics.lines.len().min(MAX_LINES);
        // Before the first line the whole song is still ahead.
        let style_anchor = current.map_or(-1, |index| index as isize);

        // Where a line was last laid out, from the top of the view. The lines
        // are children 1..; child 0 is the space above them.
        let area = self.scroll.bounds();
        let anchor_y = area.size.height * CURRENT_AT;
        let top_of = |index: isize| {
            let index = index.clamp(0, count as isize - 1) as usize;
            self.scroll
                .bounds_for_item(index + 1)
                .map(|bounds| bounds.top() - area.top())
        };
        let laid_out = top_of(style_anchor).is_some() && top_of(style_anchor + 1).is_some();
        if !laid_out {
            // The layout of the lines arrives within a frame or two of showing
            // them; past that, wait for the next ordinary redraw instead.
            if self.motion.unmeasured < 8 {
                self.motion.unmeasured += 1;
                window.request_animation_frame();
            }
        } else if self.motion.target != Some(style_anchor) {
            if self.motion.target.is_none() || reduce_motion || self.motion.settling > 0 {
                // A first placement, or a jump: put the lines straight in place.
                self.motion.focus = gpui_motion_kit::ValueState::new(style_anchor as f64);
                self.motion.settling = 2;
            }
            self.motion.target = Some(style_anchor);
        }
        let focus = if self.motion.target.is_some() {
            let frame = self.motion.focus.frame(
                style_anchor as f64,
                super::motion::lyrics_spring(),
                window,
                cx,
            );
            self.motion.moving = frame.is_animating();
            frame.value() as f32
        } else {
            self.motion.moving = false;
            style_anchor as f32
        };
        let mut live = None;
        if laid_out {
            self.motion.unmeasured = 0;
            // The point between two lines the view is centred on, so the column
            // follows the focus exactly as it moves.
            let whole = focus.floor();
            let between = focus - whole;
            let upper = whole as isize;
            if let (Some(top), Some(next)) = (top_of(upper), top_of(upper + 1)) {
                let at = top + (next - top) * between;
                let want = anchor_y - at;
                let want = f32::from(want);
                let now_at = f32::from(self.scroll.offset().y);
                // Nothing else moves the column but this view, so a column that
                // is not where it was left has been scrolled by the listener,
                // with the wheel or the scrollbar. Leave it there.
                if !self.motion.browsing
                    && self
                        .motion
                        .placed
                        .is_some_and(|placed| (now_at - placed).abs() > MOVED_BY_LISTENER)
                {
                    self.motion.browsing = true;
                    self.motion.returning = None;
                }
                // Scrolling back to the current line hands the column back.
                if self.motion.browsing && (now_at - want).abs() <= CAUGHT_UP {
                    self.motion.browsing = false;
                }
                if self.motion.browsing {
                    live = Some(if now_at < want {
                        Live::Above
                    } else {
                        Live::Below
                    });
                } else {
                    let y = match self.motion.returning {
                        Some((began, from)) => {
                            let elapsed = cx
                                .background_executor()
                                .now()
                                .saturating_duration_since(began);
                            let eased = progress(elapsed, Duration::ZERO, RETURN_GLIDE);
                            if elapsed >= RETURN_GLIDE {
                                self.motion.returning = None;
                                want
                            } else {
                                window.request_animation_frame();
                                from + (want - from) * eased
                            }
                        }
                        None => want,
                    };
                    self.scroll.set_offset(point(px(0.), px(y)));
                    self.motion.placed = Some(f32::from(self.scroll.offset().y));
                }
            }
            if self.motion.moving {
                self.motion.trailing = 2;
            } else if self.motion.settling > 0 {
                self.motion.settling -= 1;
                window.request_animation_frame();
            } else if self.motion.trailing > 0 {
                self.motion.trailing -= 1;
                window.request_animation_frame();
            }
        }
        let shown = self.motion.target.is_some() && self.motion.settling == 0;
        let age = self.ripple_age(shown, window, cx);
        let focused = focus.round().max(0.) as usize;

        // Bigger and stronger the nearer a line is to the focus, fading in
        // between so the look follows the focus as it moves.
        let look_at = |distance: f32| {
            let distance = distance.abs();
            let size = scale.current.0 + (scale.near.0 - scale.current.0) * distance.min(1.);
            let strength = if distance <= 1. {
                1. + (0.55 - 1.) * distance
            } else if distance <= 2. {
                0.55 + (0.38 - 0.55) * (distance - 1.)
            } else if distance <= 3. {
                0.38 + (0.26 - 0.38) * (distance - 2.)
            } else {
                0.26
            };
            (size, strength)
        };
        let look = Look {
            scale,
            palette,
            synced: true,
        };
        let browsing = self.motion.browsing;
        let mut children = Vec::with_capacity(count + 2);
        children.push(div().h(relative(CURRENT_AT)).flex_none().into_any_element());
        for index in 0..count {
            let (size, strength) = look_at(index as f32 - focus);
            // Someone scrolling the lyrics has come to read them, so no line
            // fades out of reach. The current one stays the largest, which is
            // where the song is.
            let strength = if browsing {
                strength.max(BROWSING_STRENGTH)
            } else {
                strength
            };
            let strength = strength * Self::arrival(age, index.abs_diff(focused));
            children.push(self.line(index, &lyrics.lines[index], Rems(size), strength, look, cx));
        }
        // Room below, so the last lines can still rise to the centre.
        children.push(div().h(relative(0.7)).flex_none().into_any_element());
        // The way back sits at the edge the current line is past, pointing to it.
        // The lyrics fade out behind it, so the pill never cuts through a word.
        let back = live.map(|live| {
            let (glyph, top) = match live {
                Live::Above => (CadenceIcon::ChevronUp, true),
                Live::Below => (CadenceIcon::ChevronDown, false),
            };
            // No frame's page shows the window, whose colour goes by the height.
            let window_colour = appearance::Appearance::ground(cx)
                .filter(|_| self.view == LyricsView::Page)
                .map(|ground| ground.at(if top { 0.12 } else { 0.8 }));
            let backdrop = rgb(window_colour.unwrap_or(palette.lyrics_backdrop));
            let pill = div()
                .w_full()
                .h(px(64.))
                .flex()
                .justify_center()
                .bg(backdrop.opacity(0.94))
                .when(top, |band| band.pt_3())
                .when(!top, |band| band.items_end().pb_3())
                .child(
                    components::icon_pill(palette, "lyrics-return", glyph, "Back to live", true)
                        .test_support()
                        .shadow_lg()
                        .on_click(cx.listener(|this, _, _, cx| this.return_to_live(cx))),
                );
            let fade = div().w_full().h(px(40.)).bg(gpui_kit::linear_gradient(
                if top { 180. } else { 0. },
                gpui_kit::linear_color_stop(backdrop.opacity(0.94), 0.),
                gpui_kit::linear_color_stop(backdrop.opacity(0.), 1.),
            ));
            // The band sits over the lines, so it must take the click itself:
            // otherwise the line beneath the pill is clicked too, and the song
            // seeks to it. The wheel still reaches the lyrics through it.
            let edge = div()
                .block_mouse_except_scroll()
                .absolute()
                .left_0()
                .right_0()
                .flex()
                .flex_col();
            if top {
                edge.top_0().child(pill).child(fade)
            } else {
                edge.bottom_0().child(fade).child(pill)
            }
        });
        div()
            .relative()
            .size_full()
            .child(
                div()
                    .id("lyrics-scroll")
                    .test_support()
                    .size_full()
                    .flex()
                    .flex_col()
                    .track_scroll(&self.scroll)
                    .overflow_y_scroll()
                    .opacity(if shown { 1. } else { 0. })
                    .children(children),
            )
            .children(back)
            .child(components::scrollbar(&self.scroll))
            .into_any_element()
    }

    fn heading(track: Option<&model::Track>) -> SharedString {
        track.map_or_else(SharedString::default, |track| {
            format!("{} · {}", track.title, track.artist).into()
        })
    }
}

impl Render for LyricsPane {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let palette = appearance::Appearance::palette(cx);
        let (track, position_ms, playing) = {
            let player = self.player.read(cx);
            (
                player.shared_now_playing(),
                player.position_ms(cx.background_executor().now()),
                player.playing(),
            )
        };
        self.sync(track.as_deref(), cx);
        let (lyrics, current) = match &self.state {
            State::Ready(lyrics) => (Some(lyrics.clone()), lyrics.current(position_ms)),
            _ => (None, None),
        };
        match &lyrics {
            Some(lyrics) => self.arm_tick(lyrics, current, position_ms, playing, cx),
            None => self.tick = None,
        }
        let status = |state: &State| match state {
            State::Idle => "Nothing is playing",
            State::Loading => "Finding lyrics…",
            State::Missing => "No lyrics for this song",
            State::Failed => "Couldn't load lyrics",
            State::Ready(_) => "",
        };
        let heading = Self::heading(track.as_deref());

        if self.view == LyricsView::Strip {
            let line = lyrics
                .as_ref()
                .filter(|lyrics| lyrics.synced)
                .and_then(|lyrics| current.and_then(|index| lyrics.lines.get(index)))
                .map(|line| {
                    if line.text.is_empty() {
                        "♪".to_owned()
                    } else {
                        line.text.clone()
                    }
                });
            let text: SharedString = match (&lyrics, line) {
                (_, Some(line)) => line.into(),
                (Some(lyrics), None) if lyrics.synced => SharedString::from("♪"),
                (Some(_), None) => {
                    SharedString::from("Lyrics without timing can't be followed here")
                }
                (None, _) => status(&self.state).into(),
            };
            let live = current.is_some();
            return div()
                .id("lyrics-strip")
                .test_support()
                // Y2K's strip is a pearl capsule as wide as the player.
                .when(!palette.y2k(), |strip| strip.w_full())
                .h_12()
                .flex_none()
                .flex()
                .items_center()
                .justify_center()
                .px_6()
                .map(|strip| {
                    if palette.y2k() {
                        y2k::pearl(strip, palette)
                            .mx(Rems(1.3125))
                            .mt_2()
                            .rounded_full()
                    } else if palette.new_look() {
                        // It sits in the frame, under the card.
                        strip
                    } else {
                        strip
                            .bg(rgb(palette.lyrics_backdrop))
                            .border_t_1()
                            .border_color(rgb(palette.border))
                    }
                })
                .child(
                    div()
                        .max_w_full()
                        .truncate()
                        .text_size(Rems(1.25))
                        .font_weight(gpui_kit::FontWeight::BOLD)
                        .text_color(rgb(if live {
                            palette.text_primary
                        } else {
                            palette.text_muted
                        }))
                        .child(text),
                )
                .into_any_element();
        }

        let page = self.view == LyricsView::Page;
        let scale = match (palette.apple(), page) {
            (false, true) => Scale::PAGE,
            (false, false) => Scale::PANEL,
            (true, true) => Scale::APPLE_PAGE,
            (true, false) => Scale::APPLE_PANEL,
        };
        // The panel arriving: fade in while sliding in from the right edge.
        // Leaving runs the same way backwards.
        let since_open = self
            .entered
            .map(|at| cx.background_executor().now().saturating_duration_since(at));
        let since_close = self
            .left
            .map(|at| cx.background_executor().now().saturating_duration_since(at));
        if since_close.is_some_and(|elapsed| elapsed >= PANEL_EXIT) {
            return div().into_any_element();
        }
        let arrival = match (since_close, since_open) {
            (Some(elapsed), _) => {
                window.request_animation_frame();
                1. - progress(elapsed, Duration::ZERO, PANEL_EXIT)
            }
            (None, Some(elapsed)) if !cx.reduce_motion() && elapsed < PANEL_ENTER => {
                window.request_animation_frame();
                progress(elapsed, Duration::ZERO, PANEL_ENTER)
            }
            _ => {
                self.entered = None;
                1.
            }
        };
        let body = match &lyrics {
            Some(lyrics) => self.body(lyrics, current, scale, palette, window, cx),
            None => Self::note(palette, status(&self.state)).into_any_element(),
        };
        let close = components::icon_button(palette, "close-lyrics", CadenceIcon::Close)
            .test_support()
            .on_click(cx.listener(|_, _, _, cx| cx.emit(CloseLyrics)));
        // Apple's panel stands where the shell puts it, as its queue does.
        if palette.apple() && !page {
            return div()
                .id("lyrics-panel")
                .test_support()
                .size_full()
                .min_h_0()
                .flex()
                .flex_col()
                .opacity(arrival)
                .child(
                    div()
                        .flex_none()
                        .h(apple::rems(52.))
                        .pl(apple::rems(16.))
                        .pr(apple::rems(9.))
                        .flex()
                        .items_center()
                        .justify_between()
                        .text_size(apple::rems(15.))
                        .font_weight(gpui_kit::FontWeight::BOLD)
                        .text_color(rgb(palette.text_primary))
                        .child("Lyrics")
                        .child(close),
                )
                .child(div().flex_1().min_h_0().px(apple::rems(16.)).child(body))
                .into_any_element();
        }
        let header = div()
            .flex()
            .items_center()
            .justify_between()
            .gap_3()
            .child(if page && palette.apple() {
                // The cover beside already names the song.
                div()
            } else if page {
                div()
                    .min_w_0()
                    .truncate()
                    .text_size(tokens::BODY_TEXT)
                    .font_weight(gpui_kit::FontWeight::MEDIUM)
                    .text_color(rgb(palette.text_muted))
                    .child(heading.clone())
            } else {
                components::heading_face(div(), palette)
                    .text_size(tokens::DRAWER_TITLE_TEXT)
                    .font_weight(gpui_kit::FontWeight::MEDIUM)
                    .text_color(rgb(palette.text_primary))
                    .child("Lyrics")
            })
            .child(close);
        let container = |id: &'static str| {
            div()
                .id(id)
                .test_support()
                .occlude()
                .absolute()
                .top_0()
                .right_0()
                .bottom_0()
                // Y2K's page runs on into the sheet, with no step above the
                // player.
                // Apple's page is tinted by the window behind it, and so is
                // No frame's.
                .when(
                    !palette.apple() && !(palette.no_frame() && page),
                    |container| {
                        container.bg(rgb(if (palette.y2k() || palette.new_look()) && page {
                            palette.surface
                        } else {
                            palette.lyrics_backdrop
                        }))
                    },
                )
                .opacity(arrival)
                .flex()
                .flex_col()
        };
        if page {
            // The cover goes beside the lyrics when the page is wide enough
            // for both, and alone and centred when the song has no lyrics.
            let (art, min_width) = if palette.apple() {
                (APPLE_COVER, APPLE_MIN_WIDTH)
            } else {
                (NOW_PLAYING_COVER, NOW_PLAYING_MIN_WIDTH)
            };
            // Apple's sidebar takes its share of the window too.
            let room = new_look::page_card(cx)
                .filter(|_| palette.apple())
                .unwrap_or_else(|| new_look::page_width(window, cx));
            let beside = room >= window.rem_size() * min_width;
            let cover = track.as_ref().filter(|_| beside).map(|track| {
                let cache = services::AppServices::image_cache(cx);
                div()
                    .id("now-playing-cover")
                    .test_support()
                    .flex_none()
                    .w(art.size)
                    .flex()
                    .flex_col()
                    .gap_4()
                    .child(components::artwork(
                        palette,
                        &cache,
                        track.artwork_url.as_deref(),
                        art,
                        CadenceIcon::MusicNote,
                    ))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .child(
                                div()
                                    .truncate()
                                    .text_size(Rems(1.5))
                                    .font_weight(gpui_kit::FontWeight::BOLD)
                                    .text_color(rgb(palette.text_primary))
                                    .child(track.title.clone()),
                            )
                            .child(
                                div()
                                    .truncate()
                                    .text_size(tokens::BODY_TEXT)
                                    .text_color(rgb(palette.text_muted))
                                    .child(if palette.apple() {
                                        track.artist.clone()
                                    } else {
                                        SharedString::from(format!(
                                            "{} · {}",
                                            track.artist, track.album
                                        ))
                                    }),
                            ),
                    )
            });
            let lyrics_column = div().flex_1().min_w_0().h_full().child(body);
            let content = match (cover, lyrics.is_some()) {
                (Some(cover), true) => div()
                    .size_full()
                    .flex()
                    .items_center()
                    .gap_12()
                    .child(cover)
                    .child(lyrics_column),
                (Some(cover), false) => div()
                    .size_full()
                    .flex()
                    .flex_col()
                    .items_center()
                    .justify_center()
                    .gap_6()
                    .child(cover)
                    .child(Self::note(palette, status(&self.state))),
                (None, _) => div().size_full().child(lyrics_column),
            };
            // The content fills the page with the same room above and below,
            // so the cover sits on the page's centre rather than the centre of
            // what is left under the header. The header comes after it, to
            // stay on top and clickable.
            container("lyrics-page")
                .left_0()
                .child(div().absolute().inset_0().px_12().py_16().child(content))
                .child(div().px_12().pt_6().child(header))
                .into_any_element()
        } else {
            container("lyrics-panel")
                .right(px(-PANEL_SLIDE * (1. - arrival)))
                .w(Rems(limit_panel(
                    self.panel_width,
                    f32::from(window.viewport_size().width),
                    f32::from(window.rem_size()),
                )))
                .p_6()
                .map(|panel| {
                    if palette.y2k() {
                        // A rounded panel inside the sheet.
                        y2k::pop(panel, palette)
                            .rounded(Rems(1.875))
                            .top(y2k::PANEL_INSET)
                            .bottom(y2k::PANEL_INSET)
                            .right(px(f32::from(y2k::PANEL_INSET.to_pixels(window.rem_size()))
                                - PANEL_SLIDE * (1. - arrival)))
                    } else if palette.no_frame() {
                        no_frame::drawer(panel, palette)
                    } else {
                        panel
                            .border_l_1()
                            .border_color(rgb(palette.border))
                            .shadow_xl()
                    }
                })
                .child(header)
                .child(
                    div()
                        .mt_2()
                        .truncate()
                        .text_size(tokens::BODY_TEXT)
                        .text_color(rgb(palette.text_muted))
                        .child(heading),
                )
                .child(div().flex_1().min_h_0().mt_4().child(body))
                .child(self.edge(palette, cx))
                .into_any_element()
        }
    }
}

impl LyricsPane {
    /// The panel's left edge, which can be dragged to resize it. It shows
    /// nothing until the pointer is over it, then a thin line.
    fn edge(&self, palette: CadencePalette, cx: &mut Context<Self>) -> impl IntoElement {
        let lit = self.resizing;
        div()
            .id("lyrics-resize")
            .test_support()
            .group("lyrics-resize")
            .absolute()
            .left_0()
            .top_0()
            .bottom_0()
            .w(px(PANEL_GRAB))
            .flex()
            .cursor(gpui_kit::CursorStyle::ResizeLeftRight)
            .on_drag(PanelEdgeDrag, |_, _, _, cx| {
                cx.new(|_| scrubber::NoDragPreview)
            })
            .on_drag_move(cx.listener(
                |this, event: &gpui_kit::DragMoveEvent<PanelEdgeDrag>, window, cx| {
                    this.resize_to(event.event.position.x, window, cx)
                },
            ))
            .on_mouse_down(
                gpui_kit::MouseButton::Left,
                cx.listener(|this, event: &gpui_kit::MouseDownEvent, _, cx| {
                    if event.click_count >= 2 {
                        this.reset_width(cx);
                    }
                }),
            )
            // Outside the drag handlers, so a frame that cannot start a drag
            // can still end one that an earlier frame started.
            .on_mouse_up(
                gpui_kit::MouseButton::Left,
                cx.listener(|this, _: &gpui_kit::MouseUpEvent, _, cx| this.end_resize(cx)),
            )
            .on_mouse_up_out(
                gpui_kit::MouseButton::Left,
                cx.listener(|this, _: &gpui_kit::MouseUpEvent, _, cx| this.end_resize(cx)),
            )
            .child(
                div()
                    .h_full()
                    .w(px(2.))
                    .bg(rgb(palette.focus_ring))
                    .opacity(if lit { 0.9 } else { 0. })
                    .group_hover("lyrics-resize", |line| line.opacity(0.9)),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dragging_the_edge_sets_the_width_within_limits() {
        // A 1600 px window at 16 px per rem: the pointer 480 px from the right
        // edge is 30 rems.
        assert_eq!(panel_rems(1120., 1600., 16.), 30.);
        // Too narrow, and too wide for the window: 60% of 1600 is 60 rems, but
        // the panel stops at its own maximum.
        assert_eq!(panel_rems(1500., 1600., 16.), PANEL_MIN);
        assert_eq!(panel_rems(0., 1600., 16.), PANEL_MAX);
        // A small window gives the panel at most its share, and a tiny one
        // never goes below the minimum.
        assert_eq!(panel_rems(0., 1000., 16.), 37.5);
        assert_eq!(panel_rems(0., 640., 16.), 24.);
        assert_eq!(panel_rems(0., 400., 16.), PANEL_MIN);
    }

    #[test]
    fn the_line_being_sung_arrives_first_and_the_rest_follow_outward() {
        let age = Some(Duration::from_millis(200));
        let rings: Vec<f32> = (0..=RIPPLE_RINGS + 3)
            .map(|distance| LyricsPane::arrival(age, distance))
            .collect();
        assert!(
            rings[0] > 0.5,
            "the current line is well on its way: {rings:?}"
        );
        assert!(
            rings.windows(2).all(|pair| pair[1] <= pair[0]),
            "each ring is later than the one inside it: {rings:?}"
        );
        // Everything beyond the last ring arrives together.
        assert_eq!(rings[RIPPLE_RINGS], rings[RIPPLE_RINGS + 3]);
    }

    #[test]
    fn every_line_is_fully_in_once_the_ripple_is_over() {
        let over = RIPPLE_LEAD + RIPPLE_STEP * RIPPLE_RINGS as u32 + RIPPLE_FADE;
        for distance in 0..20 {
            assert_eq!(LyricsPane::arrival(Some(over), distance), 1.);
        }
        assert_eq!(LyricsPane::arrival(None, 3), 1.);
    }

    #[test]
    fn a_line_waits_for_its_turn_before_it_starts_to_show() {
        let before = RIPPLE_LEAD + RIPPLE_STEP * 2 - Duration::from_millis(1);
        assert_eq!(LyricsPane::arrival(Some(before), 2), 0.);
        assert!(LyricsPane::arrival(Some(before), 0) > 0.);
    }
}
