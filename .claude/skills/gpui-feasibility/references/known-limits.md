# What Sonder's GPUI can and cannot do

Verdicts: ✅ yes · 🟡 yes with a workaround · ❌ no · ❓ not found, unverified.
Source paths: `GP` = `~/.cargo/registry/src/*/gpui-pre-0.3.7/src`. Sonder pins
`gpui-kit 0.7.0` and a patched `vendor/gpui-pre-windows` (debug shader loading
and hiding the title bar differ; see `vendor/gpui-pre-windows/CADENCE_PATCH.md`).
Checked 2026-11-24 unless a row says otherwise.

## Things that work

| Effect | Verdict | Evidence and notes |
|---|---|---|
| Opacity on any element | ✅ | `GP/styled.rs:746`. Applies to the element's children too. |
| Colours, borders, per-corner radii | ✅ | `rounded_tl` etc. Round the element that paints the background. |
| Box shadows (offset, spread, blur) | ✅ | `GP/style.rs:377` `blur_radius`. Shadows only, not blur of content. |
| Linear gradients as a background | ✅ | `linear_gradient`, `GP/color.rs:865`. |
| Inset shadows (gloss, pressed-in wells) | ✅ | `BoxShadow::inset()`, `GP/style.rs:389` in 0.3.9, painted at `style.rs:740`. Checked 2026-12-22. |
| Gradients with 3+ stops | 🟡 | `colors: [LinearColorStop; 2]`, `GP/color.rs:784`. Stack layers or add inset shadows. Checked 2026-12-22. |
| Gradient fill on a drawn path | ✅ | `paint_path` takes `impl Into<Background>`, `GP/window.rs:4755` in 0.3.9. Paths have no shadow: stroke a second path instead. Checked 2026-12-22, from source only. |
| Font width (condensed, expanded) | 🟡 | No `font-stretch` in `GP/style.rs`. Bundle static condensed and expanded font files. Checked 2026-12-22. |
| Hatch pattern | ✅ | `pattern_slash`, `GP/color.rs:827`. |
| Animations on any style property | ✅ | `with_animation` plus easings in `GP/elements/animation.rs`: linear, quadratic, ease_in_out, ease_out_quint, bounce, pulsating_between. |
| Absolute and relative positioning, flex, grid | ✅ | `grid()` exists at `GP/styled.rs:52`; Sonder is flex-based. |
| Custom drawn shapes | ✅ | `canvas` plus `PathBuilder` (fill, stroke, arcs, beziers). Used in `settings/audio.rs` and `components::page_corner`. |
| SVG rotate and scale | ✅ | `with_transformation`, `GP/elements/svg.rs:66`. SVG only. |
| Image grayscale and fit | ✅ | `GP/elements/img.rs:153`. |
| Blur of an image | 🟡 | Not a GPU effect. Sonder blurs on the CPU at 160 px and stretches it (`blur_artist_image`, `src/app/image_cache.rs`). Good for static images only. |
| Text size, weight, colour, ellipsis, line clamp | ✅ | `GP/styled.rs`. |
| Text underline (solid, wavy), per-range colour and weight | ✅ | `text_decoration_*`; `StyledText::with_highlights` (used for search highlighting). |
| Virtualised long lists | ✅ | `uniform_list`. |
| Drag and drop between views | ✅ | `on_drag`, `drag_over`, `on_drop`, `GP/elements/div.rs:1620`, `:1191`, `:1229` in 0.3.9. Sonder uses `on_drag` for sliders and the lyrics edge only, so dropping is unproven here. Checked 2026-12-26, from source only. |
| Overlays and menus above content | ✅ | `deferred`, `anchored`, `occlude`. |
| Soft fade or mask over a picture | 🟡 | No mask in the style system. Build a small alpha picture on the CPU and stretch it over the image (`wash`, `src/app/artist_art.rs`). Checked 2026-12-24. |
| Stretched picture without an edge line | 🟡 | A magnified image's last half-pixel is sampled together with its neighbour in the atlas (packed without a gap, so the color depends on what was loaded beside it) and shows as a line. A clear margin alone does not help: the margin's own edge does it too. Draw the picture past where it is wanted and **cut the margin off** with `overflow_hidden` (`backdrop` in `no_frame.rs`), or let it run off the window (`SIDE_OVER`, `WASH_TAIL`). Seen in Metal 2026-12-24 and on Windows 2026-12-28. Since 0.8.118 the Windows shader clamps to the tile (`tile_limits`); Metal still does it. To reproduce, paint solid pictures 128 to 512 wide and as tall as yours right before and after it. |
| A window with no system title bar, switched while open (Windows) | 🟡 | `gpui` has no call for it; Sonder's `vendor/gpui-pre-windows` takes a registered window message (`src/app/title_bar.rs`). Own buttons need `window_control_area` and `.occlude()`. Checked on real Windows in CI (`src/app/test_support/windows_smoke.rs`). 2026-12-24. |
| Window blur or material | 🟡 | `WindowBackgroundAppearance::{Transparent, Blurred, MicaBackdrop, MicaAltBackdrop}` (`GP/platform.rs:2461-2468`). `Blurred` is "not always supported"; Mica is Windows 11 only. Sonder tried window styles in 0.8.66 to 0.8.68 and removed them in 0.8.69, so check with the user first. |

## Things that do not work

| Effect | Verdict | Why and the nearest alternative |
|---|---|---|
| Blur of elements or text, frosted glass behind a panel | ❌ | No filter in the style system; only box-shadow blur and the window material. Alternatives: pre-blurred image, fade plus slight size change for "defocus", window material. |
| Dashed border | ✅ | `border_dashed()` at `GP/styled.rs:501`; `BorderStyle::Dashed` in `scene.rs:597`; the Windows renderer handles it (`vendor/gpui-pre-windows/src/shaders.hlsl`). Checked 2026-12-01. |
| Rotate, scale, skew, translate on ordinary elements | ❌ | `Transformation` appears only for SVG and low-level paint (`GP/elements/svg.rs`, `scene.rs`, `window.rs`). Alternatives: animate absolute `left`/`top` for movement, change font size for scale, swap SVGs. |
| Rounded clipping of children | ❌ | `overflow_hidden` clips to the rectangle only. Confirmed 2026-11-24: rounding the page container left square corners because each page paints its own square background. Alternative: overlay cap (`components::page_corner`), or round the child that paints. |
| Text shadow or glow | ❌ | No `text_shadow` in `GP/styled.rs`. Alternative: a duplicate copy of the text behind it, offset, at low opacity. |
| CSS-style filters (brightness, saturate, hue) | ❌ | Only image grayscale. Alternative: pre-process the image on the background executor. |
| Radial, conic or mesh gradients | ❌ | Only linear gradients. Alternative: pre-rendered image (cached, bounded). |
| Springs and physics | ✅ (updated 2026-11-27) | Use `gpui-motion-kit` (`ValueState` plus `Transition::Spring`/`Tween`), now in `main`: sidebar, account menu and lyrics use it (`src/app/motion.rs`). Springs retarget with their velocity; reduced motion snaps. Windows-tested for the sidebar. |
| Letter-spacing or tracking | ❓ | No `letter_spacing` or `tracking` in `GP/styled.rs`. Treat as no until a probe says otherwise. |
| Word-by-word karaoke fill | ❓ | Not built in. Might be possible with `with_highlights` updated per frame; needs a probe and a performance check. |

## Libraries

- **gpui-motion-kit 0.5** (checked 2026-11-25, on `redesign`): builds with Sonder
  after pinning `gpui-kit =0.7.3` (which moves gpui-pre to 0.3.9; the vendored
  `gpui-pre-windows` was rebased to 0.3.9). Gives exit animations
  (`Motion::exit`, `Frame::is_mounted`), springs, keyed presence. Its `width` and
  `height` animation is real layout, not a transform. Windows behaviour untested.

## Cost notes

- Animating width, height, margin or padding re-lays out siblings each frame.
  The original sidebar code avoided it on purpose. The `redesign` branch now
  animates the sidebar width; it is untested on Windows for jank.
- Reduced motion: `cx.reduce_motion()` must snap, not animate.
- Pixel baselines come from macOS 15 CI; local newer macOS shows false
  differences. Judge by where pixels differ.

## Learned building the Apple theme (2026-12-27)

- A row floating over one page and sitting above all others: keep the page
  clipped below the row and tint behind both, instead of scrolling pages under
  it. Anything that does go under it (the artist page) must also pad its other
  views, such as "Show all".
- `gpui_kit::component::input::Input` adds its own side padding and is taller
  than its text. In a custom pill use `.px_0()`, or long prompts are pushed and
  clipped. Text in a placeholder is clipped, not ellipsised: pick a shorter one
  when the field is narrow.
- A round picture is a square element with `rounded(width * 0.5)`; a percent
  width gives ellipses.
- `row_button`/`control` return `Stateful<Div>`; `.test_support()` changes the
  type, so call it last. `window.click` in tests only finds observed elements.
- The artist page sets its dock progress in two places (the list's scroll
  handler and render). Both must branch on the same themes.
- Drawn-over-everything controls (window buttons) are a separate view from the
  row under them: give them their colour and position from the same state.

## Learned building No frame (2026-12-27)

- One color for the whole window is cheap: change the global palette at the top
  of the root's render, before any child reads it, and every page follows. Step
  the fade there too, and ask for frames only while it runs.
- `Theme::update` refreshes every window. Skip it when the colors are the same.
- A picture that spans the window belongs to the root, not the page: a page is
  clipped to its own box. Move it with the page list's scroll offset.
- A see-through fill over its own shadow shows the shadow. Controls that sit on
  the color need a shadow outside their edge only, or none.
- With no card behind it, a page cuts a cover's shadow off as a visible straight
  line at its edge. Keep the shadow smaller than the page's padding. `blur_radius` is
  the gaussian's sigma: a shadow reaches nearly three times that, so a 32 px
  margin holds a blur of 12.
- A bright photo hides white words and window buttons. Measure the picture's top
  (`artist_art::top_against_words`) and darken only as much as it needs.
- The brand PNG has a black tile baked in. On a color, draw the rings instead.
