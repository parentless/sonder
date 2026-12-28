# Cadence Windows patch

Upstream: gpui-pre-windows 0.3.9, from crates.io; license: LICENSE-APACHE.

Four source changes (the first two ported unchanged in behaviour from 0.3.7):

1. `src/clipboard.rs`: copying an image also offers the classic bitmap format
   (`CF_DIB`, composited over white) next to PNG, because many apps (Paint,
   Photos, Office, browsers, chat apps) only paste that.
2. `src/directx_renderer.rs`: debug shaders are embedded with `include_str!`, the
   alpha-correction include is inlined, and `D3DCompile` reads memory instead of
   `D3DCompileFromFile` reading the build machine's Cargo registry. Optimized
   builds still precompile the shaders in `build.rs`, as upstream does.
3. `src/window.rs`, `src/events.rs`: whether the system title bar is hidden can
   change while a window is open. `hide_title_bar` is a `Cell`, and the
   registered window message `Sonder.GpuiTitleBar.v1` (posted by the app,
   `WPARAM` 1 to hide, 0 to show) sets it, recalculates the frame with
   `SWP_FRAMECHANGED`, refreshes `border_offset` and reports the new client size.
   The app registers the same name in `src/app/title_bar.rs`; change both
   together. Upstream fixes the choice at window creation.

   While the bar is hidden, `DefWindowProc` shows no window menu for a
   right-click on the app's own `HTCAPTION` area, so `events.rs` takes both
   halves of that click and shows the system menu itself (`show_system_menu`).
   With the system bar showing, nothing changes.

4. `src/shaders.hlsl`: a picture is sampled no further out than the centres of its
   own outermost texels (`tile_limits`). The atlas packs tiles without a gap, so
   a stretched picture's edge blended with whatever stood beside it and showed as
   a faint line. Pictures at their own size are not changed.

Keep all four when updating GPUI until upstream carries them.
