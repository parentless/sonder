# Shell redesign: design A

`shell-a.html` is the agreed mockup, built on the real home-page baseline (`shell-a.png` is
the same at 1280x820). Measurements, in logical px at a 1280x820 window:

| Part | Value |
| --- | --- |
| Shell gutter | 12 |
| Title bar | 56 tall: logo (aligned over the tab icons), search pill 440x40 centred, avatar, window buttons |
| Tabs | on the shell, 203 wide, 12 from the left edge |
| Content panel | starts 8 below the title bar (y 64) and 12 right of the tabs (x 227); 12 from the right edge; radius 20 |
| Panel padding | 44 each side, 36 above the first line |
| Player | full-width pill, 12 from left, right and bottom; 88 tall; radius 24; the panel stops 12 above it |
| Colours | shell `#121212`, panel `#1a1a1a`, panel border `#2a2a2a`, pill `#1a1a1a` with `#2c2c2e` border |

GPUI notes (see `.claude/skills/gpui-feasibility`): the rounded panel needs the corner
caps in `components::page_corner`, since each page paints its own square background. No
blur is used. The title bar and window buttons are untested on Windows.

Other variants considered: B (separate rounded cards), C (content to the edge, floating
player), D (album-tinted). Not built.
