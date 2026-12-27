# Apple theme: build plan

A fourth look in Settings > Themes, titled **Apple**: white sidebar with a
library of covers, tinted page tops, black round Play, red for what is on.
Classic stays the default. **Classic, New and Y2K must not change by a pixel or
a behaviour**, apart from the new card in Settings > Themes, What's new and the
version number.

The approved mockup is not in this public repository because it shows real
covers and photos; its place on disk is in the brief. It wins over this text
when they disagree about looks; this text wins about behaviour. The songs and
lyrics in it are invented. The strip of buttons above the mockup's window is
not part of the design.

Read first: `design/new-theme/PLAN.md`, `design/new-theme/round-2/PLAN.md`,
`.claude/skills/gpui-feasibility/SKILL.md` and its `references/known-limits.md`,
then `src/app/{new_look,appearance,title_bar,workspace,router,chrome,sidebar,player_bar,home,artist_art,lyrics_view,settings}.rs`.

## 0. Ground rules

- **No new network calls, timers or work in the other themes.** Here, load only what is on screen. No polling. Bounded memory. All I/O off the UI thread, through the backend and its existing `gated`/`pace` rate limiting.
- GPUI has two-stop linear gradients, no element blur, no rounded clipping of children and no letter spacing. Never animate a width that re-lays out the page every frame. Honour `cx.reduce_motion()`.
- Everything a listener can do today must still be reachable: voice play, update card, What's new and its badge, permission prompts, Friday drops, radio, credits, track menus, drag to seek, mini player, keyboard shortcuts, Escape order.
- Sizes below are the mockup's pixels at 100% zoom. Use rems, as the code does, so the zoom setting works.
- Keep Sonder's own font, name and mark. No Apple logo, font files or artwork.

## 1. Theme plumbing

- `ThemeStyle::Apple`, stored as `"apple"`; `palette.apple()`; new module `src/app/apple.rs` holding LIGHT, DARK, materials and theme-only helpers. Branches in shared files stay small and call into it. Move big theme-only views to their own file (for example `src/app/apple/library.rs`), do not grow `sidebar.rs` by a thousand lines.
- Go through **every** place that asks `new_look()`, `y2k()` or the style and decide on purpose what Apple does. Dialogs, menus, tooltips, toasts, fields, switches, sliders, mini player, onboarding, profile, review and What's new must all look like they belong.
- Preview flag `--apple-preview` in the render harness (prefix `APPLE`, folder `target/apple-review`), window controls forced on like New.
- `title_bar::own_window_controls` also returns true for Apple on Windows: same drag layer, occlusion rules and live switching. `windows_smoke.rs` covers Apple too.

| Role | Light | Dark |
|---|---|---|
| Sidebar, side panels | FFFFFF | 101114 |
| Page | F8F9FB | 17181B |
| Fill (tiles, chips, search) | EFF0F4 | 25272C |
| Fill, hover | E4E6EB | 31343A |
| Player bar | F7F9F8 | 131417 |
| Titles | 0D1215 | F4F5F7 |
| Text | 33373C | D3D5D9 |
| Muted | 676A70 | 9A9DA4 |
| Icons | 50565C | B4B7BD |
| Lines | E9EAED | 2A2C31 |
| Play, active chip | 13161B, glyph FFFFFF | F4F5F7, glyph 111317 |
| Red (playing, liked, active icon) | DA1D3E | FF4D67 |
| Slider track | CFD1D0 | 3A3D43 |
| Row hover veil | 000000 at 5% | FFFFFF at 8% |
| Scrollbar | 73777A | 5C6067 |
| Avatar | E31A33, white initial, 2px translucent white ring | same |

Text must reach 4.5:1 on what it sits on. Nudge a value if it does not, and note it.

## 2. Frame and top row

- Sidebar and page run to the window's edges: no card, no margins, no rounded page. The player bar spans the full width below both.
- **Header tint.** The top 300px of the page fades from the page's cover colour to nothing. Colour: the cover's average, mixed 24% into white (light) or 46% into 17181B (dark). Playlist and album use their own cover, Home and the rest use the playing song's cover, nothing playing means no tint. Reuse the existing cover-colour code; compute once per cover off the UI thread. A changed tint cross-fades; reduced motion snaps.
- **Top row, 74px, floats over every page.** Left to right: back and forward (28px circles, black at 10%, dimmed when they lead nowhere, always present so search never moves), search pill 387x30 with "What do you want to play?", free space, mini player, equalizer (opens Settings > Audio), settings gear, avatar 27px, window buttons. Search shrinks first, then the equalizer icon goes. No collisions at 720, 900, 1280, 1620, nor 1280 at 130% zoom.
- After scrolling 26px (230px on an artist) the row gets a solid background in the tint, so text never slides under bare icons. Over an artist photo the icons are white until then.
- Avatar menu: name, Profile, What's new (badge, and the dot on the avatar, as in New), Sign out. The search dropdown keeps all its features.
- **Back and forward.** Today `Router` only knows where each detail page came from. Add a bounded history (50 places) of route plus what the page shows (playlist, album or artist), so Back and Forward reopen the *right* album or artist, not whichever was loaded last. A new visit drops the forward part. Opening what is already open adds nothing. Settings and What's new count as places. A deleted playlist is skipped. Sign-out clears it. Only Apple uses it for its arrows; the other themes keep `back_target()` exactly. Switching theme midway must not strand the listener. Unit tests for all of this.

## 3. Sidebar: the library

293px wide. Collapsed: a 76px rail with the icons and covers only.

- Row of small mark and "Sonder" (34px, drag space on Windows). Home and Search rows (40px, 19px icon, 13.5px semibold): current one in title colour, others muted, no background. Search opens the Search page and focuses the field. A line.
- "Library" header with search, + (new playlist), list/grid toggle, and collapse.
- Chips: **Playlists, Albums, Artists** (26px pills, active one filled). Second row: sort chip (**Name / Recent**, with a chevron) and, for playlists, **By You**.
- Library search is a field that appears under the header and filters what is loaded by name, ignoring case and accents. Escape clears, then closes it. "Nothing found" when empty.
- **Grid** (default): two columns of 124px covers, radius 5, name 12.5px medium, second line 11.5px muted, 18px dark round pin badge at the cover's top left. Artists are round. **List**: 40px covers, pin at the right. Both are virtualised: a 500-playlist library must scroll smoothly and only ask for covers near the screen.
- Order: pinned first in their stored order, then Liked Songs, Recently played, Local Files as tiles (Playlists chip only), then the rest by the chosen sort. "Recent" means the order Spotify returns; do not invent a last-played date.
- Tile colours: Liked 4B2BF0 to BFE3DF, Recently played FF9A3D to FF3D5A, Local Files 54606B to 20262C, white glyph.
- What is open has its name in red. What is playing shows the playing mark. Right-click opens the same menu as today's sidebar rows (pin, delete and so on).
- Chosen chip, sort, By You and grid/list are saved in preferences and survive a restart. Defaults: Playlists, Name, off, grid.
- **Playlists**: the list already in memory. **Albums**: pinned plus the listener's saved albums (`GET /me/albums`, scope already requested), new backend call. **Artists**: followed artists (`GET /me/following`; the current helper keeps only id and name, and artists here need pictures and more than one page). Fetch when the chip is first opened, in pages as the list scrolls, at most 1000 items, kept for the session, refreshed when older than 10 minutes and the chip is opened again. Loading placeholders, an error row with Try again, empty text, and a clear line with the existing reconnect path when permission is missing. Rate limits wait and never block the playlists. Sign-out clears everything, and a late answer from the old account is dropped.
- The update card keeps its place at the bottom of the sidebar.
- Collapsing uses today's motion.

## 4. Player bar

78px, a line on top inset 14px at each side.

- Left: 49px cover (radius 5), title, artists, heart (red when liked).
- Middle: 457px column: shuffle, previous, 33px round Play, next, repeat; under it time, 4px track, length. Dragging, hover and keyboard as today.
- Right: lyrics (microphone), queue, output device, speaker, 81px volume, expand (opens Now playing; red and closes it when open). Active icons are red.
- **Output device menu:** heading, "System default", then the devices, a check on the current one. Reuse what Settings > Audio uses, including its list, saving and error handling; list devices off the UI thread, when the menu opens. Changing it must not restart the song or lose the position beyond what Settings does today. If the active player cannot choose a device, hide the button.
- Narrow windows: drop expand, then the device button, then the volume slider (speaker stays). Play stays centred on the window.

## 5. Pages

- **Home**: greeting 27.5px bold; shortcut tiles in 3 columns (2 when narrow), 53px high, radius 5, 6px and 9px gaps, up to 8. New shelf **Pinned** (pinned playlists and albums, hidden when there are none). Then every section Home has today, restyled: titles 15.5px semibold, 130px cards, 27px gaps, name and one muted line. No boxes round cards.
- **Playlist and album**: 184px cover with a soft shadow, small kind line, 40px bold title (shrinks for long names, two lines at most), details line. 46px round Play, then flat icons for the actions the page has today. Table: #, Title, Album, Time under a thin line; 48px rows, **no stripes**, hover veil, playing row in red with the playing mark, liked heart red. Albums have no covers and no Album column.
- Liked Songs, Recently played, Local Files and Playlists use the same header and table, with their tile as the cover. Keep their filters, sorting and buttons.
- **Artist**: the wide picture 390px high to the top edge, dark scrim at the top, name 56px bold in white with the listeners line, fading into the page. Reuse `artist_art.rs` (banner, blurred side, fades). Play row, Popular, Discography and everything else the page has. No picture: plain tinted header with title-coloured text. Long names shrink.
- **Search**: Top result card beside Songs, then Artists, Albums, Playlists, using today's data and filters.
- **Queue and lyrics panel**: 286px on the right in the sidebar colour with a line at its left. It stands beside the page when the page keeps at least 35rem (generalise `new_look::queue_room`), otherwise slides over it. The page's layout must use the page's width, not the window's. Features as today.
- **Now playing**: page tinted top to bottom, 330px cover with title and artist at the left, lyrics 25px bold at the right with the current line in title colour. Without lyrics the cover is centred.
- **Settings > Themes**: card "Apple", line "Bright, with your library on the side", live miniature like the others, selected ring in red when Apple is on. Order: Classic, New, Apple, Y2K.

New icons (house, library, list, grid, chevrons, shrink, waveform, microphone,
output device, expand) go in `assets/icons/cadence/` in the stroke style of the
set. Reuse those that already exist. If you copy Lucide paths, add its ISC licence
where the repository keeps third-party notices.

## 6. Checks

1. **Before the first change**, render Classic (`cargo test --test ui_rendering` artifacts), New and Y2K, and keep them. At the end render again and compare: zero different pixels, apart from Settings > Themes, What's new and the version number.
2. Tests: storage round trip and unknown value; history rules; library filter, sort and order; paging, account switch and late answers; chips and grid/list saved; device menu; queue beside and over; window controls and drag space; no saved-album or followed-artist request in the other themes.
3. Renders of Apple in dark and light at 720, 900, 1280 and 1620, plus 1280 at 130%: Home, playlist, album, long names, artist (top, scrolled, no picture, loading), search page and dropdown, queue, lyrics panel, Now playing with and without lyrics, account and device menus, a dialog, all three chips, list view, collapsed rail, empty library, Settings > Themes, onboarding, mini player. **Open the images and compare them with the mockup. Fix what is off, and look again.** Add scenes to the harness where one is missing, for this preview only, so the baselines are not touched.
4. `cargo fmt --all --check`, `cargo clippy --all-targets --locked -- -D warnings`, `cargo test --locked`. Baseline images in `tests/visual/baseline` are not chased.
5. `gh workflow run windows.yml -R parentless/sonder --ref new-theme` must pass, smoke test included.

## 7. Finish

- Version 0.8.116 in `Cargo.toml` and `Cargo.lock`. What's new entry (usual plain style) for: the Apple theme; voice play understanding freer phrases, plus queue, previous, louder and quieter; the back arrow and "Jump back in" in New. Read the commit "Voice: free wording…" for what those are.
- Add what you learned about GPUI to `known-limits.md`.
- Commit in sensible steps on `new-theme`; messages end with `Co-Authored-By: Claude Code <noreply@anthropic.com>`.
- You may push `new-theme`. **Never push `main`, tag or release**: that happens after review. Do not wait for Mac CI.
- Never use bd/Beads. No personal details, covers or photos in the repository or in anything sent out.
