use super::*;
use gpui_kit::TestSupportExt as _;
use gpui_kit::base::ElementExt as _;
use page::PageEvent;

pub(super) mod apple_bar;
mod pill;

const TRACK_HEIGHT: Rems = Rems(0.3125);
const TRACK_HEIGHT_ACTIVE: Rems = Rems(0.4375);
const THUMB_SIZE: Rems = Rems(0.8125);
const MIN_VISIBLE_THUMB_SIZE: Pixels = px(0.5);
/// The invisible target around the track. Larger than the 12px Spotify uses and
/// the 16px YouTube uses, so it clears the 24px WCAG 2.5.8 minimum.
const HIT_HEIGHT: Pixels = px(24.);
/// Classic's transport buttons, `size_10`.
const CONTROL_SIZE: Rems = Rems(2.5);
const VOLUME_TRACK_HEIGHT: Rems = Rems(0.25);
const VOLUME_THUMB_SIZE: Rems = Rems(0.75);
/// The card over Previous and Next.
const SKIP_CARD_WIDTH: Rems = Rems(14.);
/// Wide enough for "100%" in the label above the thumb while dragging.
const VOLUME_LABEL_WIDTH: Rems = Rems(3.);
const GROW_DURATION: Duration = Duration::from_millis(160);

const ARROW_STEP_MS: u32 = 5_000;
const PAGE_STEP_MS: u32 = 30_000;

fn compact_progress_slider_width(viewport_width: Pixels, rem_size: Pixels) -> Rems {
    let available = Rems(viewport_width / rem_size) - COMPACT_PLAYER_RESERVED_WIDTH;
    Rems(available.0.max(COMPACT_PROGRESS_SLIDER_MIN_WIDTH.0))
}

/// The transport strip pinned to the bottom of the window.
///
/// It redraws because it reads the `Player` entity, which gpui tracks per
/// window. Adding `.cached(..)` here would break that: `Player` is a model and
/// has no dispatch node, so it cannot mark this view dirty on its own.
pub(super) struct PlayerBar {
    player: Entity<player::Player>,
    metadata: Entity<PlayerMetadata>,
    _metadata_events: Subscription,
    _now_playing_events: Subscription,
    queue_open: bool,
    lyrics_open: bool,
    /// Lyrics are showing as the Now playing page (opened from the cover),
    /// whatever place the listener chose for them otherwise.
    now_playing_view: bool,
    scrubber: scrubber::Scrubber,
    /// The skip button the pointer is over, whose card names the song it goes to.
    skip_hover: Option<Skip>,
    /// The rail's width, which the Y2K pill sits beside.
    pub(super) sidebar_width: Rc<Cell<Rems>>,
    /// The Y2K time dial counts up instead of down.
    dial_shows_played: bool,
    /// Apple's output devices, while their menu is open.
    device_menu: Option<apple_bar::DeviceMenu>,
    devices_dismissed_at: Option<std::time::Instant>,
}

/// A skip button on the player bar.
#[derive(Clone, Copy, Eq, PartialEq)]
enum Skip {
    Previous,
    Next,
}

/// Raised when the listener asks to see or hide the queue.
pub(super) struct ToggleQueue;

/// Raised when the listener asks to see or hide the lyrics.
pub(super) struct ToggleLyrics;

impl EventEmitter<ToggleLyrics> for PlayerBar {}

impl EventEmitter<ToggleQueue> for PlayerBar {}

impl EventEmitter<page::PageEvent> for PlayerBar {}

/// The album the playing track came from, when Spotify knows which it is.
fn playing_album(track: Option<&model::Track>) -> Option<model::AlbumRef> {
    track?
        .album_ref
        .clone()
        .filter(|album| album.source_id.is_some())
}

/// Who the bar credits, one entry per artist. A track stored with only its
/// joined artist names credits that whole line as a single plain entry.
fn artist_credits(track: Option<&model::Track>) -> Vec<model::ArtistRef> {
    let plain = |name: SharedString| model::ArtistRef {
        name,
        source_id: None,
        spotify_uri: None,
    };
    match track {
        Some(track) if !track.artists.is_empty() => track.artists.clone(),
        Some(track) => vec![plain(track.artist.clone())],
        None => vec![plain(SharedString::default())],
    }
}

impl PlayerBar {
    pub(super) fn new(cx: &mut Context<Self>) -> Self {
        let player = services::AppServices::player(cx);
        let metadata = cx.new(|cx| {
            let image_cache = services::AppServices::image_cache(cx);
            let artwork_events = cx.subscribe(
                &image_cache,
                |_, _, _: &image_cache::ArtworkInvalidated, cx| cx.notify(),
            );
            let library = services::AppServices::library(cx);
            let library_events = cx.observe(&library, |this: &mut PlayerMetadata, _, cx| {
                if this.heart_state != this.read_heart(cx) {
                    cx.notify();
                }
            });
            PlayerMetadata {
                library,
                heart_state: (false, false),
                _library_events: library_events,
                track: None,
                cover: None,
                #[cfg(test)]
                renders: 0,
                image_cache,
                _artwork_events: artwork_events,
            }
        });
        let now_playing_events = cx.subscribe(&metadata, |this, _, _: &NowPlayingPressed, cx| {
            // The same cover opens and closes the Now playing page.
            this.toggle_now_playing(cx);
        });
        Self {
            player,
            _metadata_events: page::forward(&metadata, cx),
            _now_playing_events: now_playing_events,
            metadata,
            queue_open: false,
            lyrics_open: services::AppServices::lyrics_open(cx),
            now_playing_view: false,
            scrubber: scrubber::Scrubber::new(cx),
            skip_hover: None,
            sidebar_width: Rc::new(Cell::new(EXPANDED_SIDEBAR_WIDTH)),
            dial_shows_played: false,
            device_menu: None,
            devices_dismissed_at: None,
        }
    }

    #[cfg(test)]
    pub(super) fn metadata_render_count(&self, cx: &App) -> usize {
        self.metadata.read(cx).renders
    }

    fn toggle_now_playing(&mut self, cx: &mut Context<Self>) {
        let open = !self.now_playing_view();
        self.now_playing_view = open;
        self.set_lyrics_open(open, cx);
        cx.emit(ToggleLyrics);
    }

    pub(super) fn queue_open(&self) -> bool {
        self.queue_open
    }

    pub(super) fn set_queue_open(&mut self, open: bool, cx: &mut Context<Self>) {
        if self.queue_open != open {
            self.queue_open = open;
            cx.notify();
        }
    }

    pub(super) fn lyrics_open(&self) -> bool {
        self.lyrics_open
    }

    #[cfg(test)]
    pub(super) fn show_now_playing(&mut self, cx: &mut Context<Self>) {
        self.now_playing_view = true;
        self.set_lyrics_open(true, cx);
    }

    pub(super) fn now_playing_view(&self) -> bool {
        self.lyrics_open && self.now_playing_view
    }

    pub(super) fn set_lyrics_open(&mut self, open: bool, cx: &mut Context<Self>) {
        if !open {
            self.now_playing_view = false;
        }
        if self.lyrics_open != open {
            self.lyrics_open = open;
            services::AppServices::set_lyrics_open(open, cx);
            cx.notify();
        }
    }

    fn lyrics_button(
        &self,
        palette: CadencePalette,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> gpui_kit::base::Button {
        gpui_kit::base::Button::new("lyrics-toggle")
            .key_context(CONTROL_KEY_CONTEXT)
            .cursor_pointer()
            .on_mouse_down(gpui_kit::MouseButton::Left, |_, window, _| {
                // A click must not leave this button holding focus: Space then
                // belongs to playback.
                window.prevent_default();
            })
            .accessibility_label("Lyrics")
            .aria_expanded(self.lyrics_open)
            .size_10()
            .flex_none()
            .rounded_full()
            .line_height(window.text_style().line_height)
            .text_color(rgb(palette.text_primary))
            .hover(|style| style.bg(hover_wash(palette)))
            .active(|style| style.bg(rgb(palette.control_hover)))
            .focus_visible(|style| style.border_2().border_color(rgb(palette.focus_ring)))
            .when(self.lyrics_open, |button| button.bg(rgb(palette.selection)))
            .child(components::icon(
                CadenceIcon::Lyrics,
                tokens::CONTROL_ICON,
                palette.text_primary,
            ))
            .on_click(cx.listener(|this, _, _, cx| {
                this.now_playing_view = false;
                this.set_lyrics_open(!this.lyrics_open, cx);
                cx.emit(ToggleLyrics);
            }))
    }

    fn queue_button(
        &self,
        palette: CadencePalette,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> gpui_kit::base::Button {
        gpui_kit::base::Button::new("queue-toggle")
            .key_context(CONTROL_KEY_CONTEXT)
            .cursor_pointer()
            .on_mouse_down(gpui_kit::MouseButton::Left, |_, window, _| {
                // A click must not leave this button holding focus: Space then
                // belongs to playback.
                window.prevent_default();
            })
            .accessibility_label("Queue")
            .aria_expanded(self.queue_open)
            .size_10()
            .flex_none()
            .rounded_full()
            .line_height(window.text_style().line_height)
            .text_color(rgb(palette.text_primary))
            .hover(|style| style.bg(hover_wash(palette)))
            .active(|style| style.bg(rgb(palette.control_hover)))
            .focus_visible(|style| style.border_2().border_color(rgb(palette.focus_ring)))
            .when(self.queue_open, |button| button.bg(rgb(palette.selection)))
            .child(components::icon(
                CadenceIcon::Queue,
                tokens::CONTROL_ICON,
                palette.text_primary,
            ))
            .on_click(cx.listener(|this, _, _, cx| {
                this.set_queue_open(!this.queue_open, cx);
                cx.emit(ToggleQueue);
            }))
    }

    /// Previous or Next. While the pointer is over it a card above names the
    /// song it goes to, with its cover, and follows the queue as it moves.
    fn skip_control(
        &self,
        skip: Skip,
        palette: CadencePalette,
        target: &Option<Option<model::Track>>,
        size: Rems,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (id, feedback, glyph) = match skip {
            Skip::Previous => ("previous", "previous-feedback", CadenceIcon::SkipBack),
            Skip::Next => ("next", "next-feedback", CadenceIcon::SkipForward),
        };
        let button = components::icon_button(palette, id, glyph)
            .size(size)
            .test_support()
            .on_click(cx.listener(move |this, _, _, cx| {
                this.player.update(cx, |player, cx| match skip {
                    Skip::Previous => player.previous(cx),
                    Skip::Next => player.next(cx),
                });
            }));
        self.skip_hover_card(
            skip,
            palette,
            target,
            size,
            components::press_feedback(feedback, button).into_any_element(),
            cx,
        )
    }

    /// Stands `button` under the card naming the song it goes to.
    fn skip_hover_card(
        &self,
        skip: Skip,
        palette: CadencePalette,
        target: &Option<Option<model::Track>>,
        size: Rems,
        button: AnyElement,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let id = match skip {
            Skip::Previous => "previous",
            Skip::Next => "next",
        };
        div()
            .id(format!("{id}-hover"))
            .relative()
            .flex_none()
            .on_hover(cx.listener(move |this, hovered: &bool, _, cx| {
                let wanted = hovered.then_some(skip);
                if (*hovered || this.skip_hover == Some(skip)) && this.skip_hover != wanted {
                    this.skip_hover = wanted;
                    cx.notify();
                }
            }))
            .child(button)
            // With no song to name there is no card at all.
            .when_some(
                target
                    .as_ref()
                    .and_then(Option::as_ref)
                    .filter(|_| self.skip_hover == Some(skip)),
                |wrapper, track| {
                    let cache = services::AppServices::image_cache(cx);
                    // Deferred, like the menus, so it paints over the bar's own top
                    // line and the page above instead of being cut at the bar's edge.
                    // Y2K's card clears the whole pill, not only the button.
                    let lift = match (palette.y2k(), size.0 >= 2.25) {
                        (false, _) => Rems(0.5),
                        (true, true) => Rems(2.25),
                        (true, false) => Rems(6.),
                    };
                    let card = skip_card(id, palette, &cache, track, size / 2., lift);
                    wrapper.child(deferred(card).with_priority(1))
                },
            )
            .into_any_element()
    }

    /// Hands the song, and in Y2K the cover's size, to the cached metadata
    /// view, which repaints only when either changes.
    fn sync_metadata(
        &self,
        now_playing: Option<Arc<model::Track>>,
        cover: Option<Rems>,
        cx: &mut Context<Self>,
    ) {
        self.metadata.update(cx, |metadata, cx| {
            let same = match (&metadata.track, &now_playing) {
                (Some(old), Some(new)) => Arc::ptr_eq(old, new),
                (None, None) => true,
                _ => false,
            };
            if !same || metadata.cover != cover {
                metadata.track = now_playing.clone();
                metadata.cover = cover;
                cx.notify();
            }
        });
    }

    /// A slider's track. Y2K's groove is a layer behind the fill and knob, so
    /// its border is not painted across them.
    fn groove(track: Div, palette: CadencePalette) -> Div {
        if palette.y2k() {
            track.child(
                y2k::well(div(), palette)
                    .absolute()
                    .inset_0()
                    .rounded_full(),
            )
        } else if palette.new_look() {
            track.bg(new_look::track(palette))
        } else if palette.apple() {
            track.bg(rgb(apple::slider_track(palette)))
        } else {
            track.bg(rgb(palette.surface_raised))
        }
    }

    fn shuffle_control(
        &self,
        palette: CadencePalette,
        shuffle: bool,
        size: Rems,
        cx: &mut Context<Self>,
    ) -> components::PressFeedback {
        components::press_feedback(
            "shuffle-feedback",
            components::icon_button(palette, "shuffle", CadenceIcon::Shuffle)
                .size(size)
                .when(shuffle, |button| button.bg(rgb(palette.selection)))
                .tooltip(move |window, cx| {
                    gpui_kit::component::tooltip::Tooltip::new(if shuffle {
                        "Shuffle on"
                    } else {
                        "Shuffle off"
                    })
                    .build(window, cx)
                })
                .test_support()
                .on_click(cx.listener(|this, _, _, cx| {
                    this.player
                        .update(cx, |player, cx| player.toggle_shuffle(cx));
                })),
        )
    }

    fn play_control(
        &self,
        palette: CadencePalette,
        playing: bool,
        size: Rems,
        glyph: Rems,
        cx: &mut Context<Self>,
    ) -> components::PressFeedback {
        components::press_feedback(
            "play-toggle-feedback",
            components::filled_button(palette, "play-toggle")
                .aria_label(if playing { "Pause" } else { "Play" })
                .size(size)
                .rounded_full()
                .map(|button| {
                    components::accent_surface(button, palette, |style| style.opacity(0.9))
                })
                .child(components::icon(
                    if playing {
                        CadenceIcon::Pause
                    } else {
                        CadenceIcon::Play
                    },
                    glyph,
                    palette.on_accent,
                ))
                .test_support()
                .on_click(cx.listener(|this, _, _, cx| {
                    this.player.update(cx, |player, cx| player.toggle(cx));
                })),
        )
    }

    fn repeat_control(
        &self,
        palette: CadencePalette,
        repeat: model::Repeat,
        size: Rems,
        cx: &mut Context<Self>,
    ) -> components::PressFeedback {
        components::press_feedback(
            "repeat-feedback",
            components::icon_button(
                palette,
                "repeat",
                if repeat == model::Repeat::One {
                    CadenceIcon::RepeatOne
                } else {
                    CadenceIcon::Repeat
                },
            )
            .size(size)
            .when(repeat != model::Repeat::Off, |button| {
                button.bg(rgb(palette.selection))
            })
            .tooltip(move |window, cx| {
                gpui_kit::component::tooltip::Tooltip::new(match repeat {
                    model::Repeat::Off => "Repeat off",
                    model::Repeat::All => "Repeat all",
                    model::Repeat::One => "Repeat one",
                })
                .build(window, cx)
            })
            .test_support()
            .on_click(cx.listener(|this, _, _, cx| {
                this.player.update(cx, |player, cx| player.cycle_repeat(cx));
            })),
        )
    }

    fn mini_player_control(
        palette: CadencePalette,
    ) -> impl gpui_kit::StatefulInteractiveElement + Styled + IntoElement {
        components::icon_button(palette, "mini-player-toggle", CadenceIcon::MiniPlayer)
            .test_support()
            .tooltip(|window, cx| {
                gpui_kit::component::tooltip::Tooltip::new("Mini player").build(window, cx)
            })
            .on_click(|_, _, cx| windows::toggle_mini_player(cx))
    }

    fn volume_button(
        &self,
        palette: CadencePalette,
        glyph: CadenceIcon,
        cx: &mut Context<Self>,
    ) -> impl gpui_kit::StatefulInteractiveElement + Styled + IntoElement + use<> {
        components::icon_button(palette, "volume", glyph)
            .test_support()
            .on_click(cx.listener(|this, _, _, cx| {
                this.player.update(cx, |player, cx| player.toggle_mute(cx));
            }))
    }

    fn volume_slider(
        &self,
        palette: CadencePalette,
        volume: f32,
        volume_dragging: bool,
        width: Rems,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let slider = self.player.read(cx).volume_slider();
        let volume_percent = (volume * 100.).round() as u32;
        let volume_thumb_left = (width - VOLUME_THUMB_SIZE) * volume;
        let volume_thumb_top = (VOLUME_TRACK_HEIGHT - VOLUME_THUMB_SIZE) / 2.;
        div()
            .id("volume-slider")
            .group("volume-slider")
            .test_support()
            .cursor_pointer()
            .w(width)
            .h_6()
            .flex()
            .items_center()
            .on_prepaint(move |bounds, _, _| slider.set(bounds))
            .on_mouse_down(
                gpui_kit::MouseButton::Left,
                cx.listener(|this, event: &gpui_kit::MouseDownEvent, _, cx| {
                    this.player.update(cx, |player, cx| {
                        player.begin_volume_drag(event.position.x, cx);
                    });
                }),
            )
            .child(
                div()
                    .relative()
                    .w_full()
                    .h(VOLUME_TRACK_HEIGHT)
                    .rounded_full()
                    .map(|track| Self::groove(track, palette))
                    .child(
                        div()
                            .h_full()
                            .w(width * volume)
                            .rounded_full()
                            .map(|fill| components::slider_fill(fill, palette)),
                    )
                    .when(volume_dragging, |track| {
                        // A small label above the thumb while the
                        // slider is held, so the level can be read.
                        track.child(
                            div()
                                .id("volume-percent")
                                .test_support()
                                .absolute()
                                .w(VOLUME_LABEL_WIDTH)
                                .left(
                                    volume_thumb_left
                                        + (VOLUME_THUMB_SIZE - VOLUME_LABEL_WIDTH) / 2.,
                                )
                                .bottom(Rems(1.25))
                                .flex()
                                .justify_center()
                                .child(
                                    div()
                                        .px_2()
                                        .py_0p5()
                                        .rounded_md()
                                        .map(|fill| components::accent_fill(fill, palette))
                                        .text_color(rgb(palette.on_fill(palette.on_accent)))
                                        .text_xs()
                                        .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                                        .child(format!("{volume_percent}%")),
                                ),
                        )
                    })
                    .child(
                        div()
                            .absolute()
                            .left(volume_thumb_left)
                            .top(volume_thumb_top)
                            .size(VOLUME_THUMB_SIZE)
                            .rounded_full()
                            .map(|thumb| components::thumb_material(thumb, palette))
                            // Only the line shows at rest; the dot
                            // appears while the slider is hovered
                            // or being dragged.
                            .opacity(if volume_dragging { 1. } else { 0. })
                            .group_hover("volume-slider", |style| style.opacity(1.)),
                    ),
            )
    }

    fn bar(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let palette = appearance::Appearance::palette(cx);
        let viewport_width = window.viewport_size().width;
        let rem_size = window.rem_size();
        let compact = uses_compact_player_layout(viewport_width, rem_size);
        let progress_slider_width = if compact {
            compact_progress_slider_width(viewport_width, rem_size)
        } else {
            PROGRESS_SLIDER_WIDTH
        };
        let player = self.player.read(cx);
        let now_playing = player.shared_now_playing();
        let playing = player.playing();
        let shuffle = player.shuffle();
        let repeat = player.repeat();
        let position_ms = player.position_ms(cx.background_executor().now());
        let volume = player.volume();
        // The song a skip button would go to, for the card over it. Shuffle picks
        // the next song when the button is pressed, so there is none to name.
        let skip_target = self.skip_hover.map(|skip| match skip {
            Skip::Previous => player.previous_track().map(|track| (**track).clone()),
            Skip::Next => player.next_track().cloned(),
        });
        self.sync_metadata(now_playing.clone(), None, cx);
        let volume_dragging = self.player.read(cx).volume_dragging();
        let duration = SharedString::from(now_playing.as_deref().map_or_else(
            || "0:00".to_owned(),
            |track| format_duration(track.duration_ms),
        ));
        let volume_icon = if volume == 0. {
            CadenceIcon::SpeakerMuted
        } else {
            CadenceIcon::Speaker
        };
        let duration_ms = now_playing.as_deref().map_or(0, |track| track.duration_ms);
        div()
            .relative()
            .h_24()
            .w_full()
            .flex_none()
            .flex()
            .items_center()
            .justify_between()
            .gap_6()
            .px_6()
            .map(|bar| {
                if palette.no_frame() {
                    // On the window's own colour.
                    bar
                } else if palette.new_look() {
                    // Part of the frame, with no line above it.
                    bar.bg(rgb(palette.canvas))
                } else {
                    bar.bg(rgb(palette.surface))
                        .border_t_1()
                        .border_color(rgb(palette.border))
                }
            })
            .child(
                div()
                    .w(if compact {
                        COMPACT_PLAYER_LEFT_WIDTH
                    } else {
                        PLAYER_LEFT_WIDTH
                    })
                    .flex()
                    .items_center()
                    .gap_3()
                    .child(self.metadata.clone().cached(gpui_kit::StyleRefinement {
                        size: gpui_kit::SizeRefinement {
                            width: Some(gpui_kit::relative(1.).into()),
                            height: Some(tokens::PLAYER_ARTWORK.size.into()),
                        },
                        ..Default::default()
                    })),
            )
            .child(
                div()
                    .w(if compact {
                        progress_slider_width + PROGRESS_TIME_WIDTH * 2. + PROGRESS_GAP * 2.
                    } else {
                        PLAYER_CENTER_WIDTH
                    })
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(self.shuffle_control(palette, shuffle, CONTROL_SIZE, cx))
                            .child(self.skip_control(
                                Skip::Previous,
                                palette,
                                &skip_target,
                                CONTROL_SIZE,
                                cx,
                            ))
                            .child(self.play_control(
                                palette,
                                playing,
                                CONTROL_SIZE,
                                tokens::PLAYBACK_ICON,
                                cx,
                            ))
                            .child(self.skip_control(
                                Skip::Next,
                                palette,
                                &skip_target,
                                CONTROL_SIZE,
                                cx,
                            ))
                            .child(self.repeat_control(palette, repeat, CONTROL_SIZE, cx)),
                    )
                    .child(
                        div()
                            .w_full()
                            .flex()
                            .items_center()
                            .gap(PROGRESS_GAP)
                            .text_size(tokens::CAPTION_TEXT)
                            .text_color(rgb(palette.text_muted))
                            .child(div().w(PROGRESS_TIME_WIDTH).flex_none().text_right().child(
                                format_duration(
                                    self.scrubber.displayed_ms(position_ms, duration_ms),
                                ),
                            ))
                            .child(self.seek_bar(
                                palette,
                                position_ms,
                                duration_ms,
                                progress_slider_width,
                                window,
                                cx,
                            ))
                            .child(div().w(PROGRESS_TIME_WIDTH).flex_none().child(duration)),
                    ),
            )
            .child(
                div()
                    .w(if compact {
                        COMPACT_PLAYER_RIGHT_WIDTH
                    } else {
                        PLAYER_RIGHT_WIDTH
                    })
                    .flex()
                    .items_center()
                    .justify_end()
                    .gap_2()
                    .when(!compact, |controls| {
                        controls.child(Self::mini_player_control(palette))
                    })
                    .child(self.lyrics_button(palette, window, cx))
                    .child(self.queue_button(palette, window, cx))
                    .child(self.volume_button(palette, volume_icon, cx))
                    .when(!compact, |controls| {
                        controls.child(self.volume_slider(
                            palette,
                            volume,
                            volume_dragging,
                            VOLUME_SLIDER_WIDTH,
                            cx,
                        ))
                    }),
            )
            .into_any_element()
    }
}

/// Behind a flat glyph button under the pointer. New's is a see-through wash,
/// which reads on its frame.
fn hover_wash(palette: CadencePalette) -> gpui_kit::Rgba {
    if palette.new_look() {
        new_look::veil(palette)
    } else {
        rgb(palette.control)
    }
}

/// The card over a skip button: the cover, title and artist of the song it
/// goes to. It sits above the button and is as small as it can be while
/// staying readable.
fn skip_card(
    id: &'static str,
    palette: CadencePalette,
    cache: &Entity<image_cache::BoundedImageCache>,
    track: &model::Track,
    button_centre: Rems,
    lift: Rems,
) -> impl IntoElement {
    div()
        .id(format!("{id}-card"))
        .test_support()
        .absolute()
        .bottom_full()
        .mb(lift)
        // Centred on the button.
        .left(button_centre - SKIP_CARD_WIDTH / 2.)
        .w(SKIP_CARD_WIDTH)
        .flex()
        .items_center()
        .gap_2()
        .p_2()
        .rounded_lg()
        .bg(rgb(palette.surface_raised))
        .border_1()
        .border_color(rgb(palette.border))
        .shadow_md()
        .map(|card| components::dialog_material(card, palette))
        .child(components::artwork(
            palette,
            cache,
            track.artwork_url.as_deref(),
            tokens::SKIP_CARD_ARTWORK,
            CadenceIcon::MusicNote,
        ))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .child(
                    div()
                        .truncate()
                        .text_sm()
                        .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                        .text_color(rgb(palette.text_primary))
                        .child(track.title.clone()),
                )
                .child(
                    div()
                        .truncate()
                        .text_xs()
                        .text_color(rgb(palette.text_muted))
                        .child(track.artist.clone()),
                ),
        )
}

impl Render for PlayerBar {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let palette = appearance::Appearance::palette(cx);
        if palette.y2k() {
            self.pill(window, cx)
        } else if palette.apple() {
            self.apple_bar(window, cx)
        } else {
            self.bar(window, cx)
        }
    }
}

/// Stable track information is cached independently of the progress/volume
/// controls. A clock tick retains one Arc instead of copying Track/artist Vecs.
struct PlayerMetadata {
    _artwork_events: Subscription,
    library: Entity<library::Library>,
    /// What the heart last showed: (liked, busy). The library notifies for
    /// many reasons, so only a change here repaints the song info.
    heart_state: (bool, bool),
    _library_events: Subscription,
    #[cfg(test)]
    renders: usize,
    track: Option<Arc<model::Track>>,
    /// The cover's size in Y2K's pill. `None` in Classic.
    cover: Option<Rems>,
    image_cache: Entity<image_cache::BoundedImageCache>,
}
impl EventEmitter<page::PageEvent> for PlayerMetadata {}

/// The cover was pressed.
struct NowPlayingPressed;
impl EventEmitter<NowPlayingPressed> for PlayerMetadata {}
impl PlayerMetadata {
    /// Whether the playing song is liked, and whether a like change is in flight.
    fn read_heart(&self, cx: &App) -> (bool, bool) {
        let library = self.library.read(cx);
        let liked = self
            .track
            .as_deref()
            .is_some_and(|track| library.is_spotify_liked(track));
        (liked, library.spotify_like_busy())
    }

    /// The heart beside the song info. Only Spotify songs can be liked.
    fn like_button(
        &mut self,
        palette: CadencePalette,
        track: &model::Track,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if track.provider != model::Provider::Spotify {
            return None;
        }
        let (liked, busy) = self.read_heart(cx);
        self.heart_state = (liked, busy);
        let label = if liked {
            "Remove from Liked Songs"
        } else {
            "Add to Liked Songs"
        };
        let track = track.clone();
        Some(
            gpui_kit::base::Button::new("player-like")
                .key_context(CONTROL_KEY_CONTEXT)
                .cursor_pointer()
                .on_mouse_down(gpui_kit::MouseButton::Left, |_, window, _| {
                    // Like the other player buttons, a click leaves Space to playback.
                    window.prevent_default();
                })
                .accessibility_label(label)
                .size_8()
                .flex_none()
                .rounded_lg()
                .line_height(window.text_style().line_height)
                .when(busy, |button| button.opacity(0.6))
                .hover(|style| style.bg(hover_wash(palette)))
                .active(|style| style.bg(rgb(palette.control_hover)))
                .focus_visible(|style| style.border_2().border_color(rgb(palette.focus_ring)))
                .child(if liked {
                    components::icon(
                        CadenceIcon::HeartFilled,
                        tokens::LIKE_ICON,
                        if palette.apple() {
                            palette.accent_text
                        } else {
                            palette.text
                        },
                    )
                } else {
                    components::icon(CadenceIcon::Heart, tokens::LIKE_ICON, palette.text)
                })
                .on_click(cx.listener(move |this, _, _, cx| {
                    let liked = this.read_heart(cx).0;
                    this.library.update(cx, |library, cx| {
                        library.set_spotify_liked(track.clone(), !liked, cx)
                    });
                }))
                .into_any_element(),
        )
    }

    fn navigate_on_click(
        event: page::PageEvent,
        cx: &mut Context<Self>,
    ) -> impl Fn(&gpui_kit::ClickEvent, &mut Window, &mut App) + 'static {
        cx.listener(move |_, _, _, cx| cx.emit(event.clone()))
    }

    /// The artwork opens the album for the pointer only. The title beside it
    /// reaches the same page from the keyboard, and a focus ring drawn under
    /// the art would never show.
    fn artwork_link(
        &self,
        palette: CadencePalette,
        track: Option<&model::Track>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let art = self.cover.map_or(
            if palette.apple() {
                tokens::ArtworkSize {
                    size: apple::rems(49.),
                    radius: apple::rems(5.),
                }
            } else {
                tokens::PLAYER_ARTWORK
            },
            |size| tokens::ArtworkSize {
                size,
                radius: size * 0.17,
            },
        );
        let Some(track) = track else {
            // Y2K's cover is large enough to read as a hole without a glyph.
            if palette.y2k() {
                return components::artwork(
                    palette,
                    &self.image_cache,
                    None,
                    art,
                    CadenceIcon::MusicNote,
                )
                .into_any_element();
            }
            return div()
                .size(art.size)
                .rounded(art.radius)
                .bg(rgb(palette.surface_raised))
                .into_any_element();
        };
        let artwork = components::artwork(
            palette,
            &self.image_cache,
            track.artwork_url.as_deref(),
            art,
            CadenceIcon::MusicNote,
        );
        gpui_kit::base::Button::new("player-artwork")
            .on_mouse_down(gpui_kit::MouseButton::Left, |_, window, _| {
                window.prevent_default();
            })
            .tab_stop(false)
            .accessibility_label("Now playing")
            .flex_none()
            .cursor_pointer()
            .on_click(cx.listener(|_, _, _, cx| cx.emit(NowPlayingPressed)))
            .child(artwork)
            .into_any_element()
    }

    fn title_line(
        palette: CadencePalette,
        track: Option<&model::Track>,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let title = track.map_or_else(
            || SharedString::new_static("Nothing playing"),
            |track| track.title.clone(),
        );
        let text = div()
            .min_w_0()
            .truncate()
            .text_sm()
            .font_weight(gpui_kit::FontWeight::SEMIBOLD)
            .text_color(rgb(palette.text_primary))
            .child(title);
        div().flex().min_w_0().child(match playing_album(track) {
            Some(album) => components::link(palette, "player-title", window)
                .min_w_0()
                .on_click(Self::navigate_on_click(
                    page::PageEvent::OpenAlbum(album),
                    cx,
                ))
                .child(text)
                .into_any_element(),
            None => text.into_any_element(),
        })
    }

    fn credits_line(
        palette: CadencePalette,
        track: Option<&model::Track>,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let mut credits: Vec<AnyElement> = Vec::new();
        for (index, artist) in artist_credits(track).into_iter().enumerate() {
            if index > 0 {
                credits.push(div().flex_none().child(", ").into_any_element());
            }
            credits.push(Self::artist_link(palette, index, artist, window, cx));
        }
        div()
            .flex()
            .min_w_0()
            .text_xs()
            .text_color(rgb(palette.text_muted))
            .children(credits)
    }

    fn artist_link(
        palette: CadencePalette,
        index: usize,
        artist: model::ArtistRef,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let name = div().min_w_0().truncate().child(artist.name.clone());
        if artist.source_id.is_none() {
            return name.into_any_element();
        }
        components::link(palette, ("player-artist", index), window)
            .min_w_0()
            .on_click(Self::navigate_on_click(
                page::PageEvent::OpenArtist(artist),
                cx,
            ))
            .child(name)
            .into_any_element()
    }
}
impl Render for PlayerMetadata {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        #[cfg(test)]
        {
            self.renders += 1;
        }
        let palette = appearance::Appearance::palette(cx);
        let track = self.track.clone();
        let heart = track
            .as_deref()
            .and_then(|track| self.like_button(palette, track, window, cx));
        if let Some(cover) = self.cover {
            // The name and heart centre on the pill, under the cover's top.
            let beside = Rems(4.);
            return div()
                .size_full()
                .min_w_0()
                .flex()
                .items_end()
                .gap_3()
                .child(
                    div()
                        .flex_none()
                        .size(cover)
                        .rounded(cover * 0.17)
                        .shadow_md()
                        // Above the page, but no wider than itself.
                        .occlude()
                        .child(self.artwork_link(palette, track.as_deref(), cx)),
                )
                .child(
                    div()
                        .min_w_0()
                        .h(beside)
                        .flex()
                        .flex_col()
                        .justify_center()
                        .child(Self::title_line(palette, track.as_deref(), window, cx))
                        .child(Self::credits_line(palette, track.as_deref(), window, cx)),
                )
                .children(heart.map(|heart| {
                    div()
                        .flex_none()
                        .h(beside)
                        .flex()
                        .items_center()
                        .child(heart)
                }))
                .into_any_element();
        }
        div()
            .w_full()
            .min_w_0()
            .flex()
            .items_center()
            .gap_3()
            .child(self.artwork_link(palette, track.as_deref(), cx))
            .child(
                // Sized to its text, shrinking (and truncating) only when the
                // bar is narrow, so the heart sits right after the song info.
                div()
                    .min_w_0()
                    .child(Self::title_line(palette, track.as_deref(), window, cx))
                    .child(Self::credits_line(palette, track.as_deref(), window, cx)),
            )
            .children(heart)
            .into_any_element()
    }
}

/// Raised when the listener dismisses the queue panel.
pub(super) struct CloseQueue;

impl EventEmitter<CloseQueue> for QueueDrawer {}

/// The slide-over queue panel.
pub(super) struct QueueDrawer {
    player: Entity<player::Player>,
    tracks: Entity<track_list::TrackList>,
    /// When the drawer was opened, while it is still sliding in.
    entered: Option<std::time::Instant>,
    /// When it was closed, while it is still sliding out.
    left: Option<std::time::Instant>,
    /// New's own card beside the page, instead of a drawer over it. The
    /// workspace decides which, each time it draws.
    pub(super) beside: bool,
    _tracks_subscription: Subscription,
}

impl EventEmitter<PageEvent> for QueueDrawer {}

impl QueueDrawer {
    pub(super) fn new(cx: &mut Context<Self>) -> Self {
        let tracks = cx.new(|cx| track_list::TrackList::new(cx).for_queue());
        Self {
            player: services::AppServices::player(cx),
            _tracks_subscription: page::forward(&tracks, cx),
            tracks,
            entered: None,
            left: None,
            beside: false,
        }
    }

    /// The drawer was just opened: it fades in while sliding in from the edge,
    /// the way the lyrics panel does.
    pub(super) fn opened(&mut self, cx: &mut Context<Self>) {
        self.entered = Some(cx.background_executor().now());
        self.left = None;
        cx.notify();
    }

    /// The drawer was just closed: it fades out while sliding back to the edge.
    /// The card beside the page just goes, as the page takes its room back.
    pub(super) fn closed(&mut self, cx: &mut Context<Self>) {
        if self.beside {
            self.entered = None;
            cx.notify();
        } else if !cx.reduce_motion() && self.left.is_none() {
            self.left = Some(cx.background_executor().now());
            cx.notify();
        }
    }

    /// Whether the drawer is still on its way out, so it must stay drawn.
    pub(super) fn leaving(&self, cx: &App) -> bool {
        self.left.is_some_and(|at| {
            cx.background_executor().now().saturating_duration_since(at) < lyrics_view::PANEL_EXIT
        })
    }

    pub(super) fn close_menus(&mut self, cx: &mut Context<Self>) {
        self.tracks.update(cx, |list, cx| list.close_menu(cx));
    }

    fn drawer(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let palette = appearance::Appearance::palette(cx);
        let since_close = self
            .left
            .map(|at| cx.background_executor().now().saturating_duration_since(at));
        if since_close.is_some_and(|elapsed| elapsed >= lyrics_view::PANEL_EXIT) {
            return div().into_any_element();
        }
        let arrival = match self.entered {
            _ if since_close.is_some() => {
                window.request_animation_frame();
                1. - lyrics_view::progress(
                    since_close.unwrap_or_default(),
                    Duration::ZERO,
                    lyrics_view::PANEL_EXIT,
                )
            }
            Some(at)
                if !cx.reduce_motion()
                    && cx.background_executor().now().saturating_duration_since(at)
                        < lyrics_view::PANEL_ENTER =>
            {
                window.request_animation_frame();
                lyrics_view::progress(
                    cx.background_executor().now().saturating_duration_since(at),
                    Duration::ZERO,
                    lyrics_view::PANEL_ENTER,
                )
            }
            _ => {
                self.entered = None;
                1.
            }
        };
        let player = self.player.read(cx);
        let playback_context = player.context().clone();
        self.tracks.update(cx, |list, cx| {
            list.set_narrow_queue(self.beside || palette.apple(), cx);
            list.show("queue-track-list", playback_context, cx)
        });

        let header = |title_size: Rems, weight: gpui_kit::FontWeight, cx: &mut Context<Self>| {
            div()
                .flex()
                .items_center()
                .justify_between()
                .mb_6()
                .child(
                    components::heading_face(div(), palette)
                        .text_size(title_size)
                        .font_weight(weight)
                        .text_color(rgb(palette.text_primary))
                        .child("Queue"),
                )
                .child(
                    components::icon_button(palette, "close-queue", CadenceIcon::Close)
                        .test_support()
                        .on_click(cx.listener(|_, _, _, cx| cx.emit(CloseQueue))),
                )
        };

        if palette.apple() {
            // The workspace owns the panel; this fills it.
            return div()
                .id("queue-drawer")
                .test_support()
                .occlude()
                .size_full()
                .flex()
                .flex_col()
                .opacity(arrival)
                .px(apple::rems(8.))
                .child(
                    div()
                        .flex_none()
                        .h(apple::rems(52.))
                        .flex()
                        .items_center()
                        .justify_between()
                        .pl(apple::rems(9.))
                        .pr(apple::rems(2.))
                        .child(
                            div()
                                .text_size(apple::rems(15.))
                                .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                                .text_color(rgb(palette.text_primary))
                                .child("Queue"),
                        )
                        .child(
                            components::icon_button(palette, "close-queue", CadenceIcon::Close)
                                .test_support()
                                .on_click(cx.listener(|_, _, _, cx| cx.emit(CloseQueue))),
                        ),
                )
                .child(
                    div()
                        .px(apple::rems(9.))
                        .pt(apple::rems(10.))
                        .pb(apple::rems(5.))
                        .text_size(apple::rems(11.5))
                        .font_weight(gpui_kit::FontWeight::MEDIUM)
                        .text_color(rgb(palette.text_muted))
                        .child("Now playing"),
                )
                .child(self.tracks.clone())
                .into_any_element();
        }

        if self.beside {
            // New's own card: it fills its slot and only fades in.
            return div()
                .id("queue-drawer")
                .test_support()
                .occlude()
                .size_full()
                .flex()
                .flex_col()
                .opacity(arrival)
                .pt_6()
                .px_4()
                .rounded(px(new_look::CARD_RADIUS))
                .bg(if palette.no_frame() {
                    no_frame::panel(palette)
                } else {
                    rgb(palette.surface)
                })
                .child(header(Rems(1.875), gpui_kit::FontWeight::SEMIBOLD, cx).px_2())
                .child(components::section_label(palette, "Now playing").px_2())
                .child(self.tracks.clone())
                .into_any_element();
        }

        div()
            .id("queue-drawer")
            .test_support()
            .occlude()
            .absolute()
            .top_0()
            .right(px(-lyrics_view::PANEL_SLIDE * (1. - arrival)))
            .bottom_0()
            .opacity(arrival)
            .w(tokens::QUEUE_DRAWER_WIDTH)
            .p_6()
            .bg(rgb(palette.surface))
            .map(|drawer| {
                if palette.y2k() {
                    // A rounded panel inside the sheet.
                    y2k::pop(drawer, palette)
                        .rounded(Rems(1.875))
                        .top(y2k::PANEL_INSET)
                        .bottom(y2k::PANEL_INSET)
                        .right(
                            y2k::PANEL_INSET.to_pixels(window.rem_size())
                                - px(lyrics_view::PANEL_SLIDE * (1. - arrival)),
                        )
                } else if palette.no_frame() {
                    no_frame::drawer(drawer, palette)
                } else {
                    drawer
                        .border_l_1()
                        .border_color(rgb(palette.border))
                        .shadow_xl()
                }
            })
            .flex()
            .flex_col()
            .child(header(
                tokens::DRAWER_TITLE_TEXT,
                gpui_kit::FontWeight::MEDIUM,
                cx,
            ))
            .child(components::section_label(palette, "Now playing"))
            .child(self.tracks.clone())
            .into_any_element()
    }
}

impl Render for QueueDrawer {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.drawer(window, cx)
    }
}

impl PlayerBar {
    /// Abandons an in-flight scrub. The seek commits on release, so a cancelled
    /// gesture never moved playback and has nothing to undo. Reports whether
    /// there was one, so Escape does not also close an overlay behind it.
    pub(super) fn cancel_scrub(&mut self, cx: &mut Context<Self>) -> bool {
        if !self.scrubber.cancel() {
            return false;
        }
        cx.notify();
        true
    }

    pub(super) fn seek_by(&mut self, delta_ms: i64, cx: &mut Context<Self>) {
        let now = cx.background_executor().now();
        let current = i64::from(self.player.read(cx).position_ms(now));
        let target = current.saturating_add(delta_ms).max(0);
        self.seek_to(u32::try_from(target).unwrap_or(u32::MAX), cx);
    }

    fn seek_to(&mut self, position_ms: u32, cx: &mut Context<Self>) {
        let position_ms = match self.playing_duration_ms(cx) {
            Some(duration_ms) => position_ms.min(duration_ms),
            None => position_ms,
        };
        self.player
            .update(cx, |player, cx| player.seek(position_ms, cx));
        cx.notify();
    }

    /// The duration of the live track, when there is one to seek within.
    fn playing_duration_ms(&self, cx: &App) -> Option<u32> {
        self.player
            .read(cx)
            .now_playing()
            .map(|track| track.duration_ms)
            .filter(|duration| *duration > 0)
    }

    pub(super) fn seek_bar(
        &mut self,
        palette: CadencePalette,
        position_ms: u32,
        duration_ms: u32,
        width: Rems,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        // A press whose release never arrives, because the track ended or the
        // window lost it, must not leave the bar stuck on its preview.
        let stale = self.scrubber.gesture_track().is_some_and(|track| {
            self.player
                .read(cx)
                .now_playing()
                .map(|playing| playing.source_id.as_str())
                != Some(track)
        });
        if stale {
            self.scrubber.cancel();
        }

        let focus_visible = components::is_focus_visible(&self.scrubber.focus_handle, window);
        // Hover alone collapses mid-drag: gpui stops reporting hover once a drag
        // is active, but the control is still in use.
        let active = self.scrubber.hovered || self.scrubber.dragging();
        let seekable = duration_ms > 0;

        let grow = gpui_kit::base::transition(
            "scrubber-grow",
            f32::from(active && seekable),
            gpui_kit::base::Transition::new(GROW_DURATION),
            window,
            cx,
        );
        let (track_height, thumb_size) = if palette.y2k() {
            (Rems(0.625), if seekable { Rems(1.375) } else { Rems(0.) })
        } else if palette.apple() {
            (apple::rems(4. + 2. * grow), THUMB_SIZE * grow)
        } else {
            (
                TRACK_HEIGHT + (TRACK_HEIGHT_ACTIVE - TRACK_HEIGHT) * grow,
                THUMB_SIZE * grow,
            )
        };
        let rem_size = window.rem_size();
        let thumb_visible = thumb_size.to_pixels(rem_size) > MIN_VISIBLE_THUMB_SIZE;
        let hit_top = (TRACK_HEIGHT.to_pixels(rem_size) - HIT_HEIGHT) / 2.;

        let shown_ms = self.scrubber.displayed_ms(position_ms, duration_ms);
        let fraction = if seekable {
            (shown_ms as f32 / duration_ms as f32).clamp(0., 1.)
        } else {
            0.
        };
        let track_bounds = self.scrubber.track_bounds.clone();

        // The row reserves only the resting track height, so neither the larger
        // target nor the growth on hover can reflow the bar.
        div().relative().w(width).h(TRACK_HEIGHT).flex_none().child(
            div()
                .id("progress-slider")
                .test_support()
                .track_focus(&self.scrubber.focus_handle)
                .key_context(SCRUBBER_KEY_CONTEXT)
                .role(gpui_kit::Role::Slider)
                .aria_label("Seek")
                .aria_orientation(gpui_kit::Orientation::Horizontal)
                .aria_min_numeric_value(0.)
                .aria_max_numeric_value(f64::from(duration_ms) / 1000.)
                .aria_numeric_value(f64::from(shown_ms) / 1000.)
                .aria_value(format!(
                    "{} of {}",
                    format_duration(shown_ms),
                    format_duration(duration_ms)
                ))
                .on_action(cx.listener(|this, _: &SeekBackward, _, cx| {
                    this.seek_by(-i64::from(ARROW_STEP_MS), cx);
                }))
                .on_action(cx.listener(|this, _: &SeekForward, _, cx| {
                    this.seek_by(i64::from(ARROW_STEP_MS), cx);
                }))
                .on_action(cx.listener(|this, _: &SeekBackwardLarge, _, cx| {
                    this.seek_by(-i64::from(PAGE_STEP_MS), cx);
                }))
                .on_action(cx.listener(|this, _: &SeekForwardLarge, _, cx| {
                    this.seek_by(i64::from(PAGE_STEP_MS), cx);
                }))
                .on_action(cx.listener(|this, _: &SeekToStart, _, cx| this.seek_to(0, cx)))
                .on_action(cx.listener(|this, _: &SeekToEnd, _, cx| {
                    if let Some(duration_ms) = this.playing_duration_ms(cx) {
                        this.seek_to(duration_ms, cx);
                    }
                }))
                .on_a11y_action(gpui_kit::AccessibleAction::Increment, {
                    let handle = cx.entity().downgrade();
                    move |_, _, cx| {
                        handle
                            .update(cx, |this, cx| this.seek_by(i64::from(ARROW_STEP_MS), cx))
                            .ok();
                    }
                })
                .on_a11y_action(gpui_kit::AccessibleAction::Decrement, {
                    let handle = cx.entity().downgrade();
                    move |_, _, cx| {
                        handle
                            .update(cx, |this, cx| this.seek_by(-i64::from(ARROW_STEP_MS), cx))
                            .ok();
                    }
                })
                // Lifted out of the row's flow: the target is wider than the track
                // it wraps, and letting it size the row would push the transport up.
                .absolute()
                .left_0()
                .top(hit_top)
                .w(width)
                .h(HIT_HEIGHT)
                .flex()
                .items_center()
                // gpui raises this only when hover actually changes.
                .on_hover(cx.listener(|this, hovered: &bool, _, cx| {
                    this.scrubber.hovered = *hovered;
                    cx.notify();
                }))
                .when(seekable, |scrubber| {
                    scrubber
                        .cursor_pointer()
                        .on_drag(scrubber::ScrubberDrag, |_, _, _, cx| {
                            cx.new(|_| scrubber::NoDragPreview)
                        })
                        .on_mouse_down(
                            gpui_kit::MouseButton::Left,
                            cx.listener(
                                move |this, event: &gpui_kit::MouseDownEvent, window, cx| {
                                    // The click that activates a background window
                                    // should not also move playback. gpui accepts the
                                    // first mouse for the whole window, so the control
                                    // has to decline it itself.
                                    if event.first_mouse {
                                        return;
                                    }
                                    window.focus(&this.scrubber.focus_handle, cx);
                                    let Some(track) = this
                                        .player
                                        .read(cx)
                                        .now_playing()
                                        .map(|track| track.source_id.clone())
                                    else {
                                        return;
                                    };
                                    this.scrubber.begin(event.position.x, track, duration_ms);
                                    cx.notify();
                                },
                            ),
                        )
                        .on_drag_move(cx.listener(
                            move |this,
                                  event: &gpui_kit::DragMoveEvent<scrubber::ScrubberDrag>,
                                  _,
                                  cx| {
                                this.scrubber.drag_to(event.event.position.x);
                                cx.notify();
                            },
                        ))
                })
                // Outside `when(seekable)`: a frame that cannot start a gesture must
                // still be able to end one that a previous frame started.
                .on_mouse_up(
                    gpui_kit::MouseButton::Left,
                    cx.listener(|this, _: &gpui_kit::MouseUpEvent, _, cx| {
                        this.commit_scrub(cx);
                    }),
                )
                .on_mouse_up_out(
                    gpui_kit::MouseButton::Left,
                    cx.listener(|this, _: &gpui_kit::MouseUpEvent, _, cx| {
                        this.commit_scrub(cx);
                    }),
                )
                .child(
                    div()
                        .relative()
                        .w_full()
                        .h(track_height)
                        .rounded_full()
                        .map(|track| Self::groove(track, palette))
                        .on_prepaint(move |bounds, _, _| track_bounds.set(bounds))
                        // Candy has an edge, which would show as a sliver
                        // with nothing played.
                        .when(!palette.y2k() || fraction > 0., |track| {
                            track.child(
                                div()
                                    .w(relative(fraction))
                                    .h_full()
                                    .rounded_full()
                                    .map(|fill| components::slider_fill(fill, palette)),
                            )
                        })
                        .when(thumb_visible, |track| {
                            track.child(
                                div()
                                    .absolute()
                                    .left(relative(fraction))
                                    .ml(-(thumb_size / 2.))
                                    .top((track_height - thumb_size) / 2.)
                                    .size(thumb_size)
                                    .rounded_full()
                                    .map(|thumb| components::thumb_material(thumb, palette)),
                            )
                        }),
                )
                .border_1()
                .border_color(if focus_visible {
                    rgb(palette.focus_ring)
                } else {
                    gpui_kit::transparent_black().into()
                }),
        )
    }

    fn commit_scrub(&mut self, cx: &mut Context<Self>) {
        let track = self
            .player
            .read(cx)
            .now_playing()
            .map(|track| track.source_id.clone());
        let Some(target) = self.scrubber.release(track.as_deref()) else {
            return;
        };
        self.seek_to(target, cx);
    }
}
