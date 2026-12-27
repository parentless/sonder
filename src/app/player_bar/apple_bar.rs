//! Apple's player: a flat strip across the whole bottom, the song at the left,
//! the transport centred on the window and the quiet controls at the right,
//! with the output devices in a menu of their own.

use super::*;

/// The transport's width with room to spare.
const MIDDLE: f32 = 457.;
const MIDDLE_LEAST: f32 = 250.;
/// The bar's own margins, left and right.
const LEFT_PAD: f32 = 18.;
const RIGHT_PAD: f32 = 13.;
/// One of the small buttons, and the space between neighbours.
const BUTTON: f32 = 30.;
const GAP: f32 = 4.;
const VOLUME: f32 = 81.;
const COVER: f32 = 49.;
/// The times at either end of the bar.
const TIME: f32 = 32.;

/// The output devices, while their menu is open.
pub(in crate::app) struct DeviceMenu {
    names: Vec<String>,
}

/// An output was chosen from the bar's menu; empty follows the system.
pub(in crate::app) struct ChooseOutput(pub(in crate::app) String);

impl EventEmitter<ChooseOutput> for PlayerBar {}

/// Which of the right side's controls a window of this width has room for.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Fit {
    pub(super) middle: f32,
    pub(super) expand: bool,
    pub(super) devices: bool,
    pub(super) slider: bool,
}

/// `width` is the window's, in pixels at 100% zoom. The transport stays in the
/// middle of it, so each side gets half of what is left.
pub(super) fn fit(width: f32) -> Fit {
    let middle = (width * 0.42).clamp(MIDDLE_LEAST, MIDDLE);
    let side = (width - middle) / 2. - LEFT_PAD.max(RIGHT_PAD);
    // Lyrics, queue and the speaker are always there.
    let always = BUTTON * 3. + GAP * 2.;
    let slider = side >= always + VOLUME + GAP;
    let devices = slider && side >= always + VOLUME + BUTTON + GAP * 2.;
    let expand = devices && side >= always + VOLUME + BUTTON * 2. + GAP * 3.;
    Fit {
        middle,
        expand,
        devices,
        slider,
    }
}

/// A small flat button, red while what it stands for is on.
fn key(
    palette: CadencePalette,
    id: &'static str,
    label: &'static str,
    glyph: CadenceIcon,
    size: f32,
    active: bool,
) -> gpui_kit::Stateful<Div> {
    components::control(palette, div().id(id))
        .aria_label(label)
        .flex_none()
        .size(apple::rems(BUTTON))
        .flex()
        .items_center()
        .justify_center()
        .rounded_full()
        .hover(move |style| style.bg(apple::veil(palette)))
        .active(|style| style.opacity(0.82))
        // A click must not take the keyboard from playback.
        .on_mouse_down(gpui_kit::MouseButton::Left, |_, window, _| {
            window.prevent_default();
        })
        .tooltip(move |window, cx| {
            gpui_kit::component::tooltip::Tooltip::new(label).build(window, cx)
        })
        .child(components::icon(
            glyph,
            apple::rems(size),
            if active {
                palette.accent_text
            } else {
                apple::icon_ink(palette)
            },
        ))
}

impl PlayerBar {
    /// Takes down the output menu. Reports whether there was one.
    pub(in crate::app) fn close_device_menu(&mut self, cx: &mut Context<Self>) -> bool {
        let open = self.device_menu.take().is_some();
        if open {
            cx.notify();
        }
        open
    }

    fn toggle_device_menu(&mut self, cx: &mut Context<Self>) {
        // A press on the button while the menu is open already closed it.
        let just_dismissed = self
            .devices_dismissed_at
            .take()
            .is_some_and(|at| at.elapsed() < Duration::from_millis(300));
        if self.close_device_menu(cx) || just_dismissed {
            return;
        }
        self.device_menu = Some(DeviceMenu { names: Vec::new() });
        self.list_outputs(cx);
        cx.notify();
    }

    /// Listing the outputs can take a moment, and a device may have been
    /// plugged in since last time: off the UI thread, each time it opens.
    fn list_outputs(&mut self, cx: &mut Context<Self>) {
        // Tests must not depend on the sound hardware of the machine.
        if cfg!(test) {
            return;
        }
        cx.spawn(async move |this, cx| {
            let names = cx
                .background_executor()
                .spawn(async { crate::audio_output::output_names() })
                .await;
            let _ = this.update(cx, |this, cx| {
                if let Some(menu) = &mut this.device_menu {
                    menu.names = names;
                    cx.notify();
                }
            });
        })
        .detach();
    }

    #[cfg(test)]
    pub(in crate::app) fn show_devices(&mut self, names: Vec<String>, cx: &mut Context<Self>) {
        self.device_menu = Some(DeviceMenu { names });
        cx.notify();
    }

    fn device_list(&self, palette: CadencePalette, cx: &mut Context<Self>) -> Option<AnyElement> {
        let menu = self.device_menu.as_ref()?;
        let chosen = crate::audio_output::chosen_output();
        let mut names = menu.names.clone();
        // A chosen device that is not listed (unplugged) still shows as chosen.
        if !chosen.is_empty() && !names.contains(&chosen) {
            names.push(chosen.clone());
        }
        let rows = std::iter::once((String::new(), "System default".to_owned()))
            .chain(names.into_iter().map(|name| (name.clone(), name)))
            .enumerate()
            .map(|(index, (value, label))| {
                let selected = value == chosen;
                components::control(palette, div().id(("output-device", index)))
                    .aria_selected(selected)
                    .w_full()
                    .flex()
                    .items_center()
                    .gap(apple::rems(10.))
                    .px(apple::rems(9.))
                    .py(apple::rems(7.))
                    .rounded(apple::rems(6.))
                    .text_size(apple::rems(12.5))
                    .text_color(rgb(palette.text_primary))
                    .hover(move |style| style.bg(rgb(palette.control)))
                    .child(div().flex_1().min_w_0().truncate().child(label))
                    .when(selected, |row| {
                        row.child(components::icon(
                            CadenceIcon::Check,
                            apple::rems(14.),
                            palette.accent_text,
                        ))
                    })
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.close_device_menu(cx);
                        cx.emit(ChooseOutput(value.clone()));
                    }))
                    .test_support()
            });
        Some(
            components::solid_menu_surface(palette)
                .id("output-menu")
                .test_support()
                .occlude()
                .absolute()
                .bottom(apple::rems(44.))
                .right(apple::rems(-40.))
                .w(apple::rems(240.))
                .p(apple::rems(5.))
                .on_mouse_down_out(cx.listener(|this, _, _, cx| {
                    if this.close_device_menu(cx) {
                        this.devices_dismissed_at = Some(std::time::Instant::now());
                    }
                }))
                .child(
                    div()
                        .px(apple::rems(9.))
                        .py(apple::rems(6.))
                        .text_size(apple::rems(11.5))
                        .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                        .text_color(rgb(palette.text_muted))
                        .child("Output device"),
                )
                .child(
                    div()
                        .id("output-devices")
                        .max_h(apple::rems(280.))
                        .overflow_y_scroll()
                        .flex()
                        .flex_col()
                        .children(rows),
                )
                .into_any_element(),
        )
    }

    pub(super) fn apple_bar(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let palette = appearance::Appearance::palette(cx);
        let rem = window.rem_size();
        let width = window.viewport_size().width / rem * 16.;
        let room = fit(width);
        let player = self.player.read(cx);
        let now_playing = player.shared_now_playing();
        let playing = player.playing();
        let shuffle = player.shuffle();
        let repeat = player.repeat();
        let position_ms = player.position_ms(cx.background_executor().now());
        let volume = player.volume();
        let volume_dragging = player.volume_dragging();
        let skip_target = self.skip_hover.map(|skip| match skip {
            Skip::Previous => player.previous_track().map(|track| (**track).clone()),
            Skip::Next => player.next_track().cloned(),
        });
        self.sync_metadata(now_playing.clone(), None, cx);
        let duration_ms = now_playing.as_deref().map_or(0, |track| track.duration_ms);
        let duration = format_duration(duration_ms);
        let can_choose_output =
            services::AppServices::preferences(cx).player == crate::playback::Engine::BuiltIn;
        let now_playing_view = self.now_playing_view();
        let lyrics_on = self.lyrics_open && !now_playing_view;

        let shuffle_key = key(
            palette,
            "shuffle",
            if shuffle { "Shuffle on" } else { "Shuffle off" },
            CadenceIcon::Shuffle,
            15.,
            shuffle,
        )
        .on_click(cx.listener(|this, _, _, cx| {
            this.player
                .update(cx, |player, cx| player.toggle_shuffle(cx));
        }))
        .test_support();
        let repeat_key = key(
            palette,
            "repeat",
            match repeat {
                model::Repeat::Off => "Repeat off",
                model::Repeat::All => "Repeat all",
                model::Repeat::One => "Repeat one",
            },
            if repeat == model::Repeat::One {
                CadenceIcon::RepeatOne
            } else {
                CadenceIcon::Repeat
            },
            15.,
            repeat != model::Repeat::Off,
        )
        .on_click(cx.listener(|this, _, _, cx| {
            this.player.update(cx, |player, cx| player.cycle_repeat(cx));
        }))
        .test_support();
        let skip_button = |skip: Skip, cx: &mut Context<Self>| {
            let (id, label, glyph) = match skip {
                Skip::Previous => ("previous", "Previous", CadenceIcon::SkipBack),
                Skip::Next => ("next", "Next", CadenceIcon::SkipForward),
            };
            key(palette, id, label, glyph, 15., false)
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.player.update(cx, |player, cx| match skip {
                        Skip::Previous => player.previous(cx),
                        Skip::Next => player.next(cx),
                    });
                }))
                .test_support()
                .into_any_element()
        };
        let previous = skip_button(Skip::Previous, cx);
        let next = skip_button(Skip::Next, cx);
        let play = components::press_feedback(
            "play-toggle-feedback",
            components::filled_button(palette, "play-toggle")
                .aria_label(if playing { "Pause" } else { "Play" })
                .size(apple::rems(33.))
                .rounded_full()
                .flex()
                .items_center()
                .justify_center()
                .bg(rgb(palette.accent))
                .hover(|style| style.opacity(0.9))
                .child(components::icon(
                    if playing {
                        CadenceIcon::Pause
                    } else {
                        CadenceIcon::Play
                    },
                    apple::rems(14.),
                    palette.accent_glyph,
                ))
                .test_support()
                .on_click(cx.listener(|this, _, _, cx| {
                    this.player.update(cx, |player, cx| player.toggle(cx));
                })),
        );
        let time = || div().w(apple::rems(TIME)).flex_none();
        let progress_width = apple::rems(room.middle - TIME * 2. - 16.);
        let transport = div()
            .w(apple::rems(room.middle))
            .flex_none()
            .flex()
            .flex_col()
            .items_center()
            .gap(apple::rems(5.))
            .pt(apple::rems(3.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(apple::rems(9.))
                    .child(shuffle_key)
                    .child(self.skip_hover_card(
                        Skip::Previous,
                        palette,
                        &skip_target,
                        apple::rems(BUTTON),
                        previous,
                        cx,
                    ))
                    .child(play)
                    .child(self.skip_hover_card(
                        Skip::Next,
                        palette,
                        &skip_target,
                        apple::rems(BUTTON),
                        next,
                        cx,
                    ))
                    .child(repeat_key),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(apple::rems(8.))
                    .text_size(apple::rems(11.5))
                    .text_color(rgb(palette.text_muted))
                    .child(time().text_right().child(format_duration(
                        self.scrubber.displayed_ms(position_ms, duration_ms),
                    )))
                    .child(self.seek_bar(
                        palette,
                        position_ms,
                        duration_ms,
                        progress_width,
                        window,
                        cx,
                    ))
                    .child(time().child(duration)),
            );

        let lyrics = key(
            palette,
            "lyrics-toggle",
            "Lyrics",
            CadenceIcon::Microphone,
            16.,
            lyrics_on,
        )
        .aria_expanded(self.lyrics_open)
        .on_click(cx.listener(|this, _, _, cx| {
            this.now_playing_view = false;
            this.set_lyrics_open(!this.lyrics_open, cx);
            cx.emit(ToggleLyrics);
        }))
        .test_support();
        let queue = key(
            palette,
            "queue-toggle",
            "Queue",
            CadenceIcon::Queue,
            16.,
            self.queue_open,
        )
        .aria_expanded(self.queue_open)
        .on_click(cx.listener(|this, _, _, cx| {
            this.set_queue_open(!this.queue_open, cx);
            cx.emit(ToggleQueue);
        }))
        .test_support();
        let devices = (room.devices && can_choose_output).then(|| {
            let open = self.device_menu.is_some();
            div()
                .relative()
                .flex_none()
                .child(
                    key(
                        palette,
                        "output-toggle",
                        "Output device",
                        CadenceIcon::OutputDevice,
                        16.,
                        open,
                    )
                    .aria_expanded(open)
                    .on_click(cx.listener(|this, _, _, cx| this.toggle_device_menu(cx)))
                    .test_support(),
                )
                .children(self.device_list(palette, cx).map(deferred))
        });
        let speaker = key(
            palette,
            "volume",
            if volume == 0. { "Unmute" } else { "Mute" },
            if volume == 0. {
                CadenceIcon::SpeakerMuted
            } else {
                CadenceIcon::Speaker
            },
            16.,
            false,
        )
        .on_click(cx.listener(|this, _, _, cx| {
            this.player.update(cx, |player, cx| player.toggle_mute(cx));
        }))
        .test_support();
        let expand = room.expand.then(|| {
            key(
                palette,
                "now-playing-toggle",
                if now_playing_view {
                    "Close Now playing"
                } else {
                    "Open Now playing"
                },
                if now_playing_view {
                    CadenceIcon::Shrink
                } else {
                    CadenceIcon::Expand
                },
                15.,
                now_playing_view,
            )
            .on_click(cx.listener(|this, _, _, cx| this.toggle_now_playing(cx)))
            .test_support()
        });
        let slider = room.slider.then(|| {
            div().flex_none().child(self.volume_slider(
                palette,
                volume,
                volume_dragging,
                apple::rems(VOLUME),
                cx,
            ))
        });

        let side = || {
            div()
                .flex_1()
                .flex_basis(px(0.))
                .min_w_0()
                .flex()
                .items_center()
        };
        div()
            .id("apple-player")
            .test_support()
            .relative()
            .flex_none()
            .h(apple::PLAYER_HEIGHT)
            .w_full()
            .flex()
            .items_center()
            .pl(apple::rems(LEFT_PAD))
            .pr(apple::rems(RIGHT_PAD))
            .bg(rgb(apple::player_fill(palette)))
            .child(
                div()
                    .absolute()
                    .top_0()
                    .left(apple::rems(14.))
                    .right(apple::rems(14.))
                    .h(px(1.))
                    .bg(rgb(palette.border)),
            )
            .child(
                side().child(self.metadata.clone().cached(gpui_kit::StyleRefinement {
                    size: gpui_kit::SizeRefinement {
                        width: Some(gpui_kit::relative(1.).into()),
                        height: Some(apple::rems(COVER).into()),
                    },
                    ..Default::default()
                })),
            )
            .child(transport)
            .child(
                side()
                    .justify_end()
                    .gap(apple::rems(GAP))
                    .child(lyrics)
                    .child(queue)
                    .children(devices)
                    .child(speaker)
                    .children(slider)
                    .children(expand),
            )
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_narrow_bar_drops_expand_then_devices_then_the_slider() {
        assert_eq!(
            fit(1280.),
            Fit {
                middle: MIDDLE,
                expand: true,
                devices: true,
                slider: true
            }
        );
        let at_900 = fit(900.);
        assert!(at_900.slider && at_900.devices && !at_900.expand);
        let at_720 = fit(720.);
        assert!(at_720.slider && !at_720.devices && !at_720.expand);
        assert!(!fit(520.).slider);
    }
}
