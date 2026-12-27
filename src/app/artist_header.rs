//! Scroll-driven identity overlay. No task, polling, or image processing per frame.
use super::*;
use gpui_kit::TestSupportExt as _;
use std::time::Instant;

pub(super) struct ArtistHeader {
    pub name: SharedString,
    pub artwork: Option<String>,
    /// "8,123,456 monthly listeners", once Spotify has said.
    pub listeners: Option<SharedString>,
    /// Asked for and not yet answered: a placeholder holds the line.
    pub listeners_loading: bool,
    cache: Entity<image_cache::BoundedImageCache>,
    pub target_bounds: Option<Bounds<Pixels>>,
    pub origin: gpui_kit::Point<Pixels>,
    pub viewport_width: Pixels,
    target: f32,
    current: f32,
    /// How far the page has scrolled, in rems, up to the dock distance.
    scrolled: f32,
    previous: Instant,
    changed: Instant,
    /// The progress last drawn, so New's toolbar hears where it came to rest.
    drawn: f32,
}

/// Left edge of the artist name and detail, clear of the portrait and a gap.
pub(super) const NAME_LEFT: Rems = Rems(2. + tokens::ARTIST_ARTWORK.size.0 + 1.5);
/// Extra line height above and below the big name. Truncating clips to the
/// line box, and the font's descenders reach past a 2.75rem line, which cut
/// the tail off letters like g and y. The box grows both ways, so the text
/// itself does not move.
const NAME_LEAD: f32 = 0.25;
/// The line for monthly listeners under the name. Always kept free, so the
/// name does not move when the count arrives.
const LISTENERS_ROW: f32 = 1.75;
/// How long New's small name takes to fade in at the top, and out again.
const DOCK_FADE: f32 = 0.12;

/// How heavy the artist's name is set.
#[cfg(not(test))]
pub(super) fn name_weight() -> gpui_kit::FontWeight {
    gpui_kit::FontWeight::SEMIBOLD
}

/// Previews try the weights side by side; tests and shipped builds use one.
#[cfg(test)]
pub(super) static PREVIEW_WEIGHT: std::sync::atomic::AtomicU16 =
    std::sync::atomic::AtomicU16::new(0);

#[cfg(test)]
pub(super) fn name_weight() -> gpui_kit::FontWeight {
    match PREVIEW_WEIGHT.load(std::sync::atomic::Ordering::Relaxed) {
        500 => gpui_kit::FontWeight::MEDIUM,
        700 => gpui_kit::FontWeight::BOLD,
        _ => gpui_kit::FontWeight::SEMIBOLD,
    }
}

/// Scroll distance, in rems, over which the portrait gives way to the dock.
const DOCK_DISTANCE: f32 = tokens::ARTIST_ARTWORK.size.0 + 6.25;

impl ArtistHeader {
    pub fn new(cx: &App) -> Self {
        Self {
            name: "Artist".into(),
            artwork: None,
            listeners: None,
            listeners_loading: false,
            cache: services::AppServices::image_cache(cx),
            target_bounds: None,
            origin: point(px(0.), px(0.)),
            viewport_width: px(800.),
            target: 0.,
            current: 0.,
            scrolled: 0.,
            previous: Instant::now(),
            changed: Instant::now(),
            drawn: 0.,
        }
    }

    /// The dock progress and hero shift for a page scrolled `offset` rems down
    /// with `available` rems of scrolling in all.
    fn resolve(offset: f32, available: f32) -> (f32, f32) {
        let distance = available.min(DOCK_DISTANCE);
        let target = if distance > 0. {
            (offset / distance).clamp(0., 1.)
        } else {
            0.
        };
        // The big identity scrolls with the page, so it follows the real offset.
        (target, offset.clamp(0., distance.max(0.)))
    }

    /// Whether the page has moved without this header hearing of it, as when the
    /// list below it grows or shrinks and the page is pulled to a new offset.
    pub fn is_stale(&self, offset: f32, available: f32) -> bool {
        let (target, scrolled) = Self::resolve(offset, available);
        self.target != target || (self.scrolled - scrolled).abs() > 0.005
    }

    pub fn scroll(&mut self, offset: f32, available: f32, cx: &mut Context<Self>) {
        let (target, scrolled) = Self::resolve(offset, available);
        let moved = (self.scrolled - scrolled).abs() > 0.005;
        if self.target != target {
            self.target = target;
            self.changed = Instant::now();
        }
        if moved || self.target != target {
            self.scrolled = scrolled;
            cx.notify();
        }
    }

    pub fn docked(&self) -> f32 {
        self.current
    }

    /// New's page scrolls its own big name; the toolbar shows the small one
    /// once that has left the view.
    pub fn set_name_gone(&mut self, gone: bool, cx: &mut Context<Self>) {
        let target = f32::from(u8::from(gone));
        if self.target != target {
            self.target = target;
            self.previous = Instant::now();
            cx.notify();
        }
    }

    /// The small picture and name as New's toolbar draws them, beside the
    /// account. It takes the room to the left of the account button.
    pub fn frame_dock(&self, palette: CadencePalette, window: &Window) -> Option<AnyElement> {
        let shown = self.current;
        if shown <= 0. {
            return None;
        }
        let rem = window.rem_size();
        Some(
            div()
                .absolute()
                .when(title_bar::own_window_controls(palette.style), |dock| {
                    dock.occlude()
                })
                // Left of the account: its 40px and a gap.
                .left_0()
                .right(Rems(3.5))
                .top(Rems(0.25))
                .h(Rems(2.))
                .flex()
                .items_center()
                .justify_end()
                .gap(Rems(0.625))
                .opacity(shown)
                .child(
                    div()
                        .id("artist-dock-portrait")
                        .test_support()
                        .flex_none()
                        .child(self.dock_portrait(palette)),
                )
                .child(
                    div()
                        .id("artist-dock-name")
                        .test_support()
                        .min_w_0()
                        .truncate()
                        .text_size(px(14.) * (rem / px(16.)))
                        .line_height(Rems(1.5))
                        .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                        .text_color(rgb(palette.text_primary))
                        .child(self.name.clone()),
                )
                .into_any_element(),
        )
    }

    fn dock_portrait(&self, palette: CadencePalette) -> AnyElement {
        components::artwork(
            palette,
            &self.cache,
            self.artwork.as_deref(),
            tokens::ArtworkSize {
                size: Rems(2.),
                radius: Rems(0.5),
            },
            CadenceIcon::Person,
        )
    }

    pub fn reset(&mut self, cx: &mut Context<Self>) {
        self.current = 0.;
        self.target = 0.;
        self.scrolled = 0.;
        cx.notify();
    }
}

impl ArtistHeader {
    /// Returns whether another frame is needed; settling is strictly bounded.
    fn advance(&mut self, now: Instant, reduce_motion: bool) -> bool {
        if reduce_motion || now.duration_since(self.changed) >= Duration::from_millis(180) {
            self.current = self.target;
        } else {
            let dt = now.duration_since(self.previous).as_secs_f32().min(0.04);
            self.current += (self.target - self.current) * (1. - (-dt / 0.036).exp());
            if (self.current - self.target).abs() < 0.001 {
                self.current = self.target;
            }
        }
        self.previous = now;
        self.current != self.target
    }
}

impl ArtistHeader {
    /// New's fade: straight there at a steady rate. Returns whether another
    /// frame is needed.
    fn fade(&mut self, now: Instant, reduce_motion: bool) -> bool {
        let step = now.duration_since(self.previous).as_secs_f32().min(0.04) / DOCK_FADE;
        self.current = if reduce_motion {
            self.target
        } else if self.target > self.current {
            (self.current + step).min(self.target)
        } else {
            (self.current - step).max(self.target)
        };
        self.previous = now;
        self.current != self.target
    }
}

/// How far the dock has grown at progress `p`. It grows out once the page has
/// mostly scrolled; reduced motion shows it whole instead of growing it.
fn dock_growth(p: f32, reduce_motion: bool) -> f32 {
    if reduce_motion {
        if p >= 1. { 1. } else { 0. }
    } else {
        1. - (1. - smoothstep(0.3, 1., p)).powi(4)
    }
}

fn smoothstep(from: f32, to: f32, value: f32) -> f32 {
    let t = ((value - from) / (to - from)).clamp(0., 1.);
    t * t * (3. - 2. * t)
}

impl Render for ArtistHeader {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let reduce_motion = cx.reduce_motion();
        let palette = appearance::Appearance::palette(cx);
        // Apple's page is laid out as New's is: its own name, a row that
        // fades in over it.
        let framed = palette.new_look() || palette.apple();
        let moving = if framed {
            self.fade(Instant::now(), reduce_motion)
        } else {
            self.advance(Instant::now(), reduce_motion)
        };
        // New's toolbar draws the dock, and has to hear of the last step too.
        let unheard = framed && self.drawn != self.current;
        self.drawn = self.current;
        if moving || unheard {
            let view = cx.entity_id();
            window.on_next_frame(move |_, cx| cx.notify(view));
        }
        // New's page holds its own identity, and its toolbar draws the dock.
        if framed {
            return div();
        }
        let p = self.current;
        let grown = dock_growth(p, reduce_motion);
        let rem = window.rem_size();
        let unit = |value: f32| Rems(value).to_pixels(rem);
        let hero_width = (self.viewport_width - NAME_LEFT.to_pixels(rem) - unit(2.))
            .max(unit(1.))
            .min(unit(44.));
        let end = self.target_bounds.unwrap_or(Bounds::new(
            self.origin + point(unit(25.), unit(1.25)),
            size(unit(10.), unit(2.)),
        ));
        let x = end.origin.x - self.origin.x;
        let y = end.origin.y - self.origin.y;
        // The large identity is part of the page: it scrolls up with it and
        // fades out as the dock takes over.
        let hero_scroll = unit(self.scrolled);
        let hero_opacity = 1. - smoothstep(0.25, 0.75, p);
        let name_width = (end.size.width - unit(2.5)).max(unit(1.));
        let mut header = div().absolute().inset_0().size_full().child(
            div()
                .absolute()
                .top_0()
                .left_0()
                .right_0()
                .h(tokens::TOOLBAR_HEIGHT)
                .bg(rgb(palette.surface).opacity(((p - 0.5) * 2.).clamp(0., 1.))),
        );
        if hero_opacity > 0. {
            header = header
                .child(
                    div()
                        .id("artist-portrait")
                        .test_support()
                        .absolute()
                        .left(unit(2.))
                        .top(unit(8.) - hero_scroll)
                        .opacity(hero_opacity)
                        .child(
                            div()
                                .relative()
                                .child(components::artwork(
                                    palette,
                                    &self.cache,
                                    self.artwork.as_deref(),
                                    tokens::ARTIST_ARTWORK,
                                    CadenceIcon::Person,
                                ))
                                .child(components::cover_ring(
                                    palette,
                                    tokens::ARTIST_ARTWORK.radius,
                                )),
                        ),
                )
                .child(
                    div()
                        .id("artist-moving-name")
                        .test_support()
                        .absolute()
                        .left(NAME_LEFT.to_pixels(rem))
                        .top(
                            unit(4. + tokens::ARTIST_ARTWORK.size.0 - NAME_LEAD - LISTENERS_ROW)
                                - hero_scroll,
                        )
                        .opacity(hero_opacity)
                        .w(hero_width)
                        .truncate()
                        .text_size(px(40.) * (rem / px(16.)))
                        .line_height(unit(2.75 + 2. * NAME_LEAD))
                        .font_weight(name_weight())
                        .text_color(rgb(palette.text_primary))
                        // The wide cut only where it has room to spare: in a
                        // narrow column it would cut the name far shorter.
                        .when(palette.y2k() && hero_width >= unit(28.), |name| {
                            name.font_family(y2k::FONT_WIDE)
                        })
                        .child(self.name.clone()),
                )
                .child(
                    div()
                        .id("artist-listeners")
                        .test_support()
                        .absolute()
                        .left(NAME_LEFT.to_pixels(rem))
                        .top(
                            unit(4. + tokens::ARTIST_ARTWORK.size.0 + 2.75 - LISTENERS_ROW)
                                - hero_scroll,
                        )
                        .opacity(hero_opacity)
                        .text_size(px(15.) * (rem / px(16.)))
                        .line_height(unit(LISTENERS_ROW))
                        .text_color(rgb(palette.text_muted))
                        .children(self.listeners.clone())
                        .when(self.listeners.is_none() && self.listeners_loading, |row| {
                            row.child(
                                div()
                                    .mt(unit(0.4))
                                    .h(unit(0.9))
                                    .w(unit(11.))
                                    .rounded_md()
                                    .bg(rgb(palette.control)),
                            )
                        }),
                );
        }
        if grown > 0. {
            header = header
                .child(
                    div()
                        .id("artist-dock-portrait")
                        .test_support()
                        .absolute()
                        .left(x - unit(0.75) * (1. - grown))
                        .top(y)
                        .opacity(grown)
                        .child(self.dock_portrait(palette)),
                )
                .child(
                    // The name is uncovered from the left as the chip grows,
                    // so it is never squeezed or re-wrapped on the way.
                    div()
                        .id("artist-dock-name")
                        .test_support()
                        .absolute()
                        .left(x + unit(2.5))
                        .top(y + unit(0.25))
                        .w(name_width * grown)
                        .overflow_hidden()
                        .child(
                            div()
                                .w(name_width)
                                .truncate()
                                .text_size(px(14.) * (rem / px(16.)))
                                .line_height(unit(1.5))
                                .font_weight(gpui_kit::FontWeight::MEDIUM)
                                .text_color(rgb(palette.text_primary))
                                .child(self.name.clone()),
                        ),
                );
        }
        header
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn motion_reverses_continuously_and_stops_requesting_frames() {
        let mut cx = gpui_kit::HeadlessAppContext::with_asset_source(
            Arc::new(gpui_kit::NoopTextSystem),
            Arc::new(assets::CadenceAssets),
        );
        cx.update(|cx| {
            let _backend = test_support::initialize(cx, ThemePreference::Dark);
            let mut header = ArtistHeader::new(cx);
            let start = Instant::now();
            header.changed = start;
            header.previous = start;
            header.target = 1.;
            assert!(header.advance(start + Duration::from_millis(16), false));
            let before = header.current;
            assert!(before > 0. && before < 1.);
            header.target = 0.;
            header.changed = start + Duration::from_millis(16);
            assert_eq!(header.current, before);
            assert!(header.advance(start + Duration::from_millis(32), false));
            assert!(header.current < before);
            assert!(!header.advance(start + Duration::from_millis(196), false));
            assert_eq!(header.current, 0.);
            for milliseconds in [200, 500, 10_000] {
                assert!(!header.advance(start + Duration::from_millis(milliseconds), false));
            }
            header.target = 1.;
            assert!(!header.advance(start + Duration::from_millis(10_001), true));
            assert_eq!(header.current, 1.);
        });
    }
}
