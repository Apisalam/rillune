# Rillune design spec — measured, not guessed

Two sources of truth, used for different things:

1. **Riff 0.7.0 `src/renderer/styles.css`** (15,958 lines) — the real design system: colour tokens, corner radii, type scale, state layers, motion curves. Values below were read out of the CSS, not eyeballed.
2. **`design/home.png` + `design/flows.png`** (1568×1003 mockups, the Rillune target look) — structure, hierarchy, density, what each screen contains. Sampled with Pillow: page surfaces land around `#16171B`, cards `#1C1D22`, accent `~#BF9CF7` (Riff's Purple swatch `#B69DF8`).

Where the mockup and Riff's CSS disagree on a hex, Riff's CSS wins (the mockup carries gradients and grain that shift the samples).

## 1. Tokens to add to `src/theme.rs`

Riff's full M3 surface ladder — the port currently has only four of these (`background/panel/raised/highest`):

| Token | Dark | Port today |
| --- | --- | --- |
| `surface-container-lowest` | `#0D0E0F` | missing |
| `surface-container-low` | `#1A1B1E` | missing |
| `surface` (page) | `#121214` | `background` ✓ |
| `surface-container` | `#1E1F22` | `panel` ✓ |
| `surface-container-high` | `#28292C` | `raised` ✓ |
| `surface-container-highest` | `#333438` | `highest` ✓ |
| `surface-bright` | `#38383A` | missing |
| `primary` | accent (default `#5247D1`) | ✓ |
| `primary-container` | `#282366` | missing |
| `on-primary-container` | `#E0DFFF` | missing |
| `secondary-container` | `#4A4458` | missing |
| `on-secondary-container` | `#E8DEF8` | missing |
| `outline` | `#938F99` | ✓ |
| `outline-variant` | `#49454F` | `border` ✓ |

Corner ladder — the port has 8/12/16/9999 and is missing two steps:
`xs 4 · s 8 · m 12 · l 16 · xl 28 · full 9999`. The **28px** step matters: it is the radius of the rail and of large panels, the most visible shape in the app.

State layers (Riff never uses a different colour on hover, it composites white/black over the surface):
hover `on-surface @ 8%`, pressed `on-surface @ 12%`, active/selected → `on-primary`.

## 2. Type scale — this is the biggest visual gap

Riff sets `--font-scale: 1.1875` and writes every size as `calc(Npx * var(--font-scale))`. The port renders raw pixel sizes, so its text is ~16% smaller than Riff's at the same layout, which is exactly why the current screenshots read denser and cheaper than the mockups.

Effective sizes at scale 1.1875 (weight from CSS frequency 500/600/700):

| Role | CSS | Rendered | Weight |
| --- | --- | --- | --- |
| display / page title ("Good evening") | 28px | **33.25** | 700 |
| large section ("Made for you", "Sound Lab") | 20–22px | **23.75–26.1** | 700 |
| section title (`.section-title`) | 16px, ls .01em | **19.0** | 500 |
| track title (`.track-row-title`) | 14px | **16.6** | 500 |
| search input | 16px | **19.0** | 400 |
| body / meta | 13px | **15.4** | 400–500 |
| secondary meta | 12px / 12.5px | **14.25 / 14.8** | 400 |
| chips, badges, labels | 11px / 11.5px | **13.06 / 13.6** | 500 |
| tiny caps | 10px | **11.9** | 500 |

Family: Riff loads `Google Sans` / `Google Sans Text` from a CDN and neither is redistributable, so **Rillune ships Inter** (SIL OFL 1.1): four static weights — 400, 500, 600, 700 — as `assets/fonts/Inter-*.ttf` with the licence beside them, registered through `TextSystem::add_fonts` before the first window opens, asked for by family `Inter` with the weight set on the style. Two facts were measured rather than assumed (`evidence/fonts-resolution.json`, `RILLUNE_FONTS=<path>`): the text system does pick a different face per weight (149.0 / 151.4 / 153.9 / 156.3 px for the same string at 16px), and asking for the per-weight family names Inter uses for its statics ("Inter Medium", "Inter Semi Bold") does not resolve — every style must say `Inter` and set a weight. Icons are a separate family (below).

## 3. Chrome geometry

These are the numbers that actually win in `styles.css` — the later rule or the
`!important` one, never the first match. The base rules (`--rail-w: 80px`,
`--sidebar-w: 288px`, `border-radius: 10px` on the right panel) are what the app
looks like before the layout script runs, and they have already misled this port
once each.

| Element | Riff live value | Port |
| --- | --- | --- |
| app layout | `gap: 16px`, `padding: 0 16px`, `margin-bottom: 16px`, and once the bar is up `height: calc(100% − 40 − 64 − 130)` | `LAYOUT_GAP` `LAYOUT_PADDING` `PLAYBAR_INSET` ✅ |
| rail sidebar | **84px** (overridden from 80), radius 28, `surface-container`, padding 16, gap 12, actions 44 | `RAIL` ✅ |
| rail drawer (expanded) | **296px** (overridden from 288), padding 12, gap 8 | `DRAWER` ✅ |
| nav item | **48×48 pill**, icon 24, badge `9 × 1.1875`, `border-radius: 999px` | `NAV_ITEM` `NAV_ICON` `NAV_BADGE` ✅ |
| top bar | 40px title row + 64px `.top-nav`, padding 24, gap 24, 34px arrow circles, 36px menu circle | `TITLE_BAR` `TOP_NAV` `NAV_ARROW` `MENU_BUTTON` ✅ |
| search box | **44px** tall, radius full, pad 0 16, width `min(560px, …)`, bg `surface-container` → `surface-container-highest` on focus | `SEARCH_FIELD` `SEARCH_MAX` ✅ |
| player bar | 98px (§3.1) | `PLAYER_BAR` ✅ |
| now playing panel | 340px (§3.2) | `RIGHT_PANEL` ✅ |
| content column | `.main-content` is a **panel**: `surface-container-low`, radius **28**, padding `22px 14px 120px 22px`, with the live rule taking the bottom padding to **24px** | `MAIN_*` ✅ |
| scrollbar | 5px thumb, `on-surface @ 28%`, radius full | GPUI default, still open |

Motion tokens (use these everywhere, never an ad-hoc duration):
`fast 150ms · normal 200ms · emphasized 400ms cubic-bezier(.2,0,0,1)`, `hover 70ms cubic-bezier(.1,.9,.2,1)` in / `100ms` out, `jelly 400ms cubic-bezier(.34,1.56,.64,1)` for press/pop, and Riff's stagger: `m3FadeUp 400ms` with `0/80/160ms` delay per card. GPUI has no transform and no CSS transition on hover, so `scale(0.92)` presses are carried by the state layers instead — `on-surface @ 8%` hover, `@ 12%` pressed — and the durations above are recorded in the verify report until GPUI animates them.

### 3.1 Player bar (`.playbar`)

`styles.css` 3269 defines the shape, 10619 and 10638 override it, 12095 is the Classic window variant.

- Fixed 16px off the bottom, left and right. Height **98px** (`--player-bar-height: 98px !important`, base said 64), padding `8px 0 10px`, radius **28**, bg `surface-container`, grid `minmax(0,1fr) auto minmax(0,1fr)` with gap 16. `--playbar-space: 130px` is what the layout reserves for it.
- Left cell: gap 14, `padding-left: 14px !important`; artwork **72×72** at radius 12 with `margin-top: -12px` so it lifts out of the bar; meta column gap 4, `padding-right: 6px`; title `14 × 1.1875` weight 500, artist **`12.5 × 1.1875`** in `on-surface-variant` (that half pixel is why `SUBTITLE` exists as its own token).
- Middle cell: `clamp(340px, 40vw, 580px)`, column gap 8. Controls row gap 6: `.control-btn` is a **36px transparent circle at `on-surface @ 55%`**, 18px glyph, full `on-surface` on hover and while active, `scale(0.92)` on press, and **no state layer**. The play button is a **48px transparent circle with a 28px glyph** — not a filled accent disc.
- Scrubber: container is 40px tall but `height: 28px !important`; `.squiggly-canvas` keeps its 40px height behind it. `.time-label` is `12 × 1.1875`, **36px wide**, centred, `tabular-nums`, `on-surface @ 65%`, and hidden unless the timeline is visible or `body.keep-bar-timestamps` — the port keeps them visible, as the mockup does.
- Right cell: gap 12, `padding-right: 24px`. `.volume-control-group` is gap 8: a 36px `.btn-icon-pill` circle (bg `surface-container`, 18px glyph) plus an 80px slider that is 24px tall with a **4px** radius-full track at `on-surface @ 30%` and a **12px** primary thumb.
- Classic window: full bleed, radius 0, height **96px**, padding `6px 18px 10px 18px`.

The three columns of the bar share one row, and at the narrow end they do not fit:
the artwork column needs 196 pixels (padding 14, art 72, gap 14, and 96 for a title
worth reading), the middle is `clamp(340px, 40vw, 580px)`, and the right column takes
340 with the volume slider up (three controls, the mute-and-slider group, the karaoke
pill, four 12 pixel gaps and 24 of padding) or 204 without it. Riff squeezes that with
a grid — `min-width: 0` lets the title column collapse — and hides
`.playbar-right .volume-control-group` when the row runs out of room. Rillune keeps the
artwork whole and does the arithmetic in the open (`playbar_inner`, `playbar_left_width`,
`playbar_right_width`, `playbar_volume_shown`, `playbar_center`):

| window | slider | middle column | room for the middle |
| --- | --- | --- | --- |
| 800 | away | 336 | 336 (exactly what it takes) |
| 900 | away | 360 | 436 |
| 940 | back | 340 | 340 |
| 1020 | back | 408 | 420 |
| 1440 | back | 576 | 840 |
| 1920 | back | 580 (clamped) | 1320 |

The slider returns at 940 — the width at which Riff's own minimum still fits beside
the artwork — and the middle column is allowed down to `PLAYBAR_CENTER_FLOOR` (280)
before anything overlaps, which it never reaches: at the 800 pixel floor it sits at
336. `--verify-theme` recomputes that table on every run and fails the build if a row
overflows or the scrubber gets smaller than the floor (`evidence/audit-theme.json` →
`playbarFit`). Mute is still reachable at every width, since M does it.

### 3.2 Now playing panel (`.right-panel`)

`styles.css` 2343 defines it, 2865 pins the header, 7657 and 13400 resize its parts, 13410 sizes the cover.

- Width `var(--right-panel-width, **340px**)`, min 260, max `min(720px, 100vw − 300px)`, radius **28**, bg `surface-container-low`, padding 24, gap 24 → **12** by the live override at 13400. Rillune keeps that clamp in `theme::panel_width(requested, viewport)` and offers 340 / 420 / 520 under Settings → Interface, so the column can be widened without the drag handle Riff uses. The `border-radius: 10px` at 10778 belongs to `body.app-skeleton-boot` and is not the live corner.
- `padding-top: **56px** !important`, because `.right-panel-header` is absolutely positioned at top/left/right 12 and floats over the panel: a `surface-container` pill (gap 6, padding 5px 10px, radius 999) holding **32px** circle buttons with **16px** glyphs.
- `.right-panel-artwork-box` is a centred column, gap 16 → **8** live. The cover is `clamp(240px, width − 36px, 320px)` = **304px** at the 340 width, radius `--radius-corner-l` = **16**, bg `surface-container`, with a 36px play-circle fallback in `outline`. With the lyrics block hidden (`.right-panel.lyrics-empty`, 13405) the cover grows to `clamp(268px, width − 28px, 356px)` = **312px**.
- `.right-panel-title` `16 × 1.1875` weight 500 centred; `.right-panel-artist` `12 × 1.1875` centred in `on-surface-variant`; `.right-panel-meta` puts the save/like control to the right of the title row.
- `.lyrics-header` is padded 0 0 8px, its label is `13 × 1.1875` weight 700, and `.lyrics-action-btn` is a chip: gap 4, padding 4px 10px, radius 999, `11 × 1.1875` type, bg `surface-container` → `surface-container-high` on hover, `primary`/`on-primary` while active.
- `.lyrics-container` is padded `0 8px`; each `.lyric-line` is `18 × 1.1875` weight **600**, line-height 1.45, padding `8px 12px`, radius `corner-m` 12, at `on-surface @ 45%`. The active line is the same size at full opacity in `on-surface` with a **transparent** background — Riff does not recolour the active line to `primary` in the side panel (that rule at 6946 is explicit), it moves it. Clicking a line seeks to it.

### 3.3 Lists and shelves

`.track-row` (1754), `.sp-quick`/`.sp-tile` (10308), `.sp-row`/`.sp-card` (10363) and `.sp-home` (10296) are the four rules every screen reuses.

- **Row**: gap 16, padding `10px 18px`, radius **10** (`border-radius: 10px !important`; the 20 pixel variant is `body.classic-track-rows`), transparent at rest, `surface-container` on hover, `surface-container-high` while playing with the title in `primary`. Thumb **44×44** at radius 12 on `surface-container-high` with a 20px `outline` fallback; index column 24px of `outline` type at `12 × 1.1875`; title `14 × 1.1875` weight 500; artist `12 × 1.1875` in `on-surface-variant`; duration `12 × 1.1875` in `outline`, tabular; info column gap **3**; actions gap 4, each a **32px** button, `opacity: 0` until the row is hovered. Rows stagger in with `m3FadeUp 350ms` at 30ms per row.
- **Home**: `.sp-home` is a **28px** column with 4px sides and 40px below. `.sp-section h2` is a flat **22px** weight 700 title (no font scale) with **14px** below it and a 10px gap to any action.
- **Quick tile** (`.sp-tile`): 3 columns, gap 8, **64px** tall, gap 12, padding `0 12px 0 0`, radius 12, bg `surface-container-high @ 70%` → `surface-container-highest` on hover; the cover is a flush **64×64** square with radius 0 (the tile clips it), fallback 26px glyph at 60%; title **14.5px** weight 600, sub **12.5px** `on-surface-variant`, both cut by a 28px fade mask rather than an ellipsis.
- **Card shelf** (`.sp-row` + `.sp-card`): columns **180px**, gap **16**, cover square at radius **14** on `surface-container-high`, lifting 2px on hover; title **14.5px** weight 600 **10px** under the cover; sub **12.5px** **2px** under the title; the empty cover's glyph is 30% of the card.
- Long titles: Riff never truncates with `…`, it fades the last 28px with a mask. GPUI has no mask on text, so the port truncates; keep the cut soft by leaving room rather than adding ellipsis characters.

### 3.4 Settings (`#view-settings`)

Live rules: `#view-settings` 8144, `.settings-view` 8175, `.settings-layout` 8198, `.settings-nav` 8044/8206, `.settings-nav-btn` 8050/8218, `.settings-search-box` 8083/8230, `.settings-pane` 8243, section gaps 5426/5433, `.settings-section-title` 5438, `.setting-item` 3986 ff./13466, `.theme-mode-toggle` 5447, `.settings-modal-close-btn` 8251.

- **Scrim**: `position: fixed; inset: 0`, `rgba(0,0,0,0.52)`, `padding: 28px`, flex-centred, fading over 190ms. Settings is a page **over** the app, not another page in the stack — the library stays behind it.
- **Card**: `min(1060px, 94vw)` × `min(750px, 88vh)`, radius **28**, `surface-container-low`, `overflow: hidden`, entering at `scale(0.95) translateY(8px)`.
- **Nav**: `flex: 0 0 256px`, radius 0, padding **`18px 12px`**, gap **4**, background `surface-container-lowest`. Items are **48px** pills with `padding: 0 18px`, gap 14, radius 999, type `14.5 × 1.1875` weight 500; hover is an 8% `on-surface` state layer and `:active` scales to 0.96. The search box above them is **42px**, `padding: 0 16px`, radius 999, `surface-container-high`, `margin-bottom: 8px`.
- **Pane**: `flex: 1 1 auto`, `min-width: 0`, padding **`28px 68px 40px 32px`**, sections **24px** apart.
- **Section**: gap **12**; the title is `0.85rem` (13.6px) weight 500 in `on-surface-variant` at **70%** with 0.5px tracking.
- **Setting item**: `surface-container` at radius **16**, gap 8, `min-height: 48px` with `padding: 10px 16px`; once it carries a hint it is `min-height: 60px` with `padding: 14px 18px`. The label row has gap 14 and the hint is `12 × 1.1875` in `outline`.
- **Segmented control** (`.theme-mode-toggle`): `surface-container` pill, `padding: 4px`, gap 4; buttons `6px 16px`, radius full, `12 × 1.1875` weight 500 in `on-surface-variant`; the chosen one is `secondary-container`/`on-secondary-container` at weight **700**.
- **Close**: absolute `top: 20px; right: 20px`; Escape closes it (Riff prints an "ESC" hint under the button).
- **Palette style**: Riff keeps it in `riff_palette_style` and defaults to **`classic`**; the five names are Classic / Tonal spot / Expressive / Vibrant / Neutral. Rillune stores the same keys and rebuilds the live palette from the choice.

### 3.5 Search page (`.search-results-container`)

`styles.css` 11868 (chips), 1656/1675 (artist cards), 9275/9350 (album shelf), 9414 (card type) and 1864 (which labels cut off).

- **Filter chips**: row gap **8**, wrapping, `margin-bottom: 14px`. A `.search-chip` is **32px** tall, `padding: 0 14px`, radius **16**, **13px flat** (this one rule ignores `--font-scale`) weight 500 in `on-surface-variant` on `surface-container`; hover is `surface-container-high` in `on-surface`; the chosen chip is `primary-container`/`on-primary-container` at weight **600**. Riff's filters are the content kinds — All / Songs / Artists / Albums / Playlists — not the source, so Rillune puts the shelf choice in a `.theme-mode-toggle` pill (§3.4) at the other end of the header row instead.
- **Section heads**: `.section-sub-header h3` is `20 × 1.1875` (**23.75**) weight 700 in `on-surface` with `margin: 0 0 12px 0`; `.search-albums-section` and `#search-artist-card-container` put **24px** between sections. The song list has no head.
- **Artist cards** stack, they are not a shelf: `max-width: 420px`, `padding: 20px`, radius **20**, gap **18**, **16px** between cards, `surface-container` → `surface-container-high` on hover. Inside, a **64px** full-radius avatar on `surface-container`, then a 2px column: the name at `16 × 1.1875` weight 700 line-height 1.3 and a label at `12 × 1.1875` weight 500 in `on-surface-variant`.
- **Album shelf**: `.search-albums-row` is `display: flex; gap: 16px; overflow-x: auto` with the scrollbar hidden, `padding: 4px 0 12px`. A `.search-album-card` is `flex: 0 0 **172px**` with a 10px gap; the cover box is 172 square at radius **18** on `surface-container`. Title `13 × 1.1875` weight **600**, sub `12 × 1.1875` in `on-surface-variant`, both cut with an ellipsis (1864 puts them in the fade list, which GPUI has no equivalent for, so they ellipsis instead).
- **Playlist shelf** uses the same card shape. Riff fills it with online playlists and floats a 38px add circle 10px into the cover; Rillune's search only returns songs, so this shelf lists the library playlists whose name matches the query and opens them, and the add button has nothing to add.
- **Songs** are the same `.track-row` as everywhere else, held 4px apart by `.tracks-list`.

Riff asks its sources only when Enter is pressed. Rillune answers as you type as
well, and that is the one place it is deliberately quicker to act than Riff: a
typed query settles for **280 ms** (`SEARCH_SETTLE_MS`) after the last keystroke
before the sources are asked, so writing a six letter word costs one search rather
than six, and Enter skips the wait and searches at once. The suggestions under the
box appear immediately, with no wait at all.

### 3.6 Sound Lab (`.audio-panel` EQ)

`styles.css` 8586 (rows), 6938/6939 (their type), 8595/8596 (the ten-band section), 8600/8602 (the curve and its labels).

- **`.eq-row`**: `grid-template-columns: 44px 1fr 56px`, gap **12**, padding **`12px 16px`**, radius **4**, background `surface-container-high`. `.eq-name` is `13 × 1.1875` weight 500 in `on-surface-variant`; `.eq-val` is `12 × 1.1875` weight 500 in **`primary`**, right aligned.
- **Ten-band block**: `.eq-section-10band` starts **14px** lower behind a 1px `outline-variant` hairline with **12px** of padding above it. `.eq-section-header` is a space-between row with **8px** under it. `.eq-spotify-stage` is **120px** tall and `.eq-spotify-label` is `11 × 1.1875` in `on-surface-variant`.
- **Two deliberate deviations.** Riff's 44px name column works because its labels are single words (Low, Mid, High); Rillune's are Speed, Pitch, Crossfade, so the column is **96px** and the label is allowed to truncate rather than be cut. Riff also draws the ten bands as one draggable SVG curve with white handle dots ringed in `primary` (`.eq-handle-dot`, `r` 6.5 on hover) while Rillune has ten vertical sliders — GPUI has no path-dragging primitive, so the curve is the one part of Sound Lab that is expressed rather than copied.


### 3.7 Messages (`.toast-container`, `.riff-toast`, `.toast-row`, `.toast-badge`)

Riff answers a one-off event — a download, a refusal, a file dropped in — with a **droplet hanging from the top edge of the window**, not a corner snack bar. Measured: the container is fixed at `top: 0`, centred, stacking cards with a **6px** gap; a card is **220px at least, 480px at most**, padded **6 / 16 / 8 / 16**, rounded **22px along the bottom edge only** (the top corners join the window edge through 18px radial fillets), on `surface-container-highest` (**#333438** dark) with a `0 4px 20px rgba(0,0,0,.35)` shadow. Inside, a row is **28px tall**, gap **10**, padding **6 / 4**, separated by a 1px line at on-surface 10%; the mark is **18px** tinted by kind — `primary` for news, **#388e3c** success, **#f9a825** warning, error red for bad news — and the text is **13.5px at weight 500** in on-surface. A message said twice does not stack: the existing line gains a **11px bold pill** reading `x2` (padding 1/7, radius full, on-surface at 16%) and its clock restarts. At most **4 lines** per card, the oldest giving way. Each line leaves after **2600ms**, or **4000ms** when it is bad news, and a click dismisses it early.

Deviations: GPUI has no keyframes or gradients, so the card appears and leaves at full size instead of springing in (340ms in, 200ms out) and its top corners are simply square against the window edge rather than joined by radial fillets. Rillune keeps the persistent status strip for continuous engine state ("Loading music…", buffering) and uses the droplet only for events. `RILLUNE_TOAST="text"` raises one on a smoke run.

### 3.8 Keycaps and the shortcuts card (`.keycap`, `.keycap.wide`, `#shortcuts-modal`)

Riff draws a key as a physical object. `.keycap` is an inline tile **40px tall** and **40px wide at least**, padded `0 12px 4px`, radius **9**, filled `on-surface 6% + surface-container-lowest`, with a `::before` plate inset **2px on the sides and top and 6px at the bottom**, radius **7**, filled `on-surface 16% + surface-container-high` and edged with a 1px top line at `on-surface 22%` — the highlight that reads as the top of a key. Pressing it slides the plate to `inset: 5px 2px 3px 2px`. The label is a flat **13px in weight 600**, letter-spacing .02em, in on-surface. Space, Ctrl, Shift and Escape take `.keycap.wide` (**72px** minimum); single keys and the arrows stay at 40. In the card the caps sit **6px** apart with a `+` or `/` between them in on-surface-variant, rows are justified label-to-caps and stacked with an **8px** gap at **13 × font-scale (15.44px)**, and the card itself is **440px** wide (max 90vw, max-height 80vh) under a header row whose close button is a **36px** full pill with a 16px X. The backdrop is `rgba(0,0,0,.45)` with a 6px blur, fading over 250ms while the card scales 0.92 → 1.

Rillune keeps the same tile geometry, the two stacked layers and the 2px/6px plate inset, and pins all of it in a test and in the `--verify-theme` report. It cannot do the pressed state (nothing under a keycap to press), the gradient on the plate, the backdrop blur or the scale-in; the dialog keeps Rillune's own scrim and card language rather than a second one. The entry point is Riff's: Settings → Keyboard → *Keyboard shortcuts*, and `RILLUNE_KEYS=1` opens it on a smoke run.

### 3.9 Scroll gutters (`::-webkit-scrollbar`, `::-webkit-scrollbar-thumb`)

Riff keeps scrolling quiet: `::-webkit-scrollbar` is **5px** wide and tall over a **transparent** track, and `::-webkit-scrollbar-thumb` is transparent with **radius 9999**, showing up as `on-surface` at **28%** only while the page is moving (`.is-scrolling`) or while the pointer sits on it. Whole surfaces opt out with `scrollbar-width: none` — the settings card, the modal and dialog cards, the lyrics textarea and the synced-lyrics panel — so a card never grows a second edge inside its own rounded border.

GPUI reserves a gutter for `overflow_y_scroll` (`scrollbar_width`, default **0**) but paints nothing in it, so a long list gives no hint that it scrolls. Rillune paints the bar itself, 5px wide, fully rounded, `on-surface` at 28%, sized by `theme::thumb` from the viewport, the content and the offset, with a **28px** floor so a thumb never shrinks below something a pointer could hit. It appears in the six page-level gutters — Home, the grouped library, the queue, the lyrics panel, search results and the sidebar playlist list — and in none of the places Riff hides it: the settings card and every dialog. Two deviations are recorded rather than hidden: the bar is drawn always rather than fading in on hover or motion, because a bar painted from a scroll handle has no hover or scroll state of its own to appear on, and it follows the wheel from the handle rather than from the compositor, so a person has to confirm it tracks a fast scroll.

### 3.10 Narrow windows (Riff's media queries)

Riff decides what fits with media queries, and three of them govern surfaces Rillune has: `body:not(.mini) .right-panel { display: none }` at **max-width 1020px**, `.sp-quick { grid-template-columns: repeat(2, minmax(0,1fr)) }` at **max-width 900px** (three quick tiles become a row of two with the third alone on the next row, still half the width, because a grid track that holds nothing still holds its width), and at **max-width 760px** the Settings card stacks — the 256px nav leaves the left edge and becomes a horizontal row of icon pills with labels hidden except on the chosen one. A `max-width: Npx` query takes effect *at* N, not below it, and the tests hold that boundary. GPUI has no media queries, so the thresholds are named constants — `PANEL_HIDE_BELOW`, `QUICK_TILES_TWO_BELOW`, `SETTINGS_STACK_BELOW` — read from the live viewport width. In the stacked card the nav keeps its pills at 48px and `flex: none` with `0 calc(14px * font-scale)` padding, the search pill is held at 220px so a horizontal row is not swallowed by it, and the row scrolls sideways with no painted gutter, which is Riff's `scrollbar-width: none` in the same rule. None of this is reachable at an arbitrary size, because Riff also refuses to be shrunk past **800 × 540** (`minWidth`/`minHeight` in its main process) and that floor is half of why its chrome never collides. Rillune holds the same floor; it used to ask for more — 960 × 620 — which quietly made its own narrow-window rules unreachable. GPUI fixes a window's minimum when the window is created and cannot change it afterwards, and the mini player is far smaller than 800 × 540, so the window is created at the mini floor of 280 × 115 and the working floor is held by the app itself (§3.16). A test now holds the relationship: the smallest window has to be narrower than the panel and quick-tile thresholds, or those rules are dead code. Riff's remaining queries (the artist card at 1150, the panel going absolute at 960, promo wrap at 720, and the 700/600 rules for surfaces Rillune has not built yet) are still unported.

### 3.11 Fullscreen karaoke — `#tv-karaoke`

Riff's F key opens a surface of its own over the whole window: black, the record
on one side, the words on the other, the line being sung at full colour with the
rest of the song held back behind it. The numbers, from the stylesheet:

| part | measurement |
| --- | --- |
| surface | `background: var(--tvk-base, #0a0a0e)`, words `var(--tvk-fg, #ffffff)`, secondary line at 75% |
| layout | row, centred, `gap: clamp(32px, 5vw, 72px)`, `padding: 40px clamp(32px, 6vw, 96px)` |
| side column | `gap: 24px`, and 10 once stacked |
| cover | `width: clamp(200px, 28vw, 420px)`, square, `border-radius: 28px`, `box-shadow: none !important` |
| title | `clamp(20px, 2.4vw, 30px)`, weight 700, `line-height: 1.25` |
| artist | `clamp(14px, 1.6vw, 18px)` at 75%, `line-height: 1.3` |
| controls | `gap: 8px`, `margin-top: 8px` |
| progress row | `width: clamp(220px, 28vw, 400px)`, `height: 36px`, `margin-top: 6px` |
| words | `clamp(1.8rem, 3.2vw, 2.8rem)` × `--tvk-scale`, weight 700, `line-height: 1.5`, `max-width: 900px`, `margin: var(--tvk-gap, 16px) 0` |
| rest of the song | `smooth` mode holds inactive lines at `opacity: .45`, `scale(.92)`, `blur(1.5px)` |
| close | 44 px pill at `top/right: 28px`, `rgba(255,255,255,.15)` fill, 1px `rgba(255,255,255,.2)` edge |
| at 700 and below | columns stack, `padding: 24px 16px 16px 16px`, `gap: 16px`, cover 140 with 18 radius, title 18, artist 13, words `clamp(1.4rem, 4vw, 1.8rem)` |

**The words only colour themselves when the file carries word stamps.** Rillune
reads them in the `<00:00.60>word` form inside a stamped LRC line, and
`--verify-lyrics` proves that path end to end — three lines, two of them stamped,
six words, in order. Real data is the limit, not the drawing: LRCLIB answers the
song in `evidence/services-check.json` with 60 synchronised lines and
**0 word timings**, so a streamed song colours whole lines, and the sweep lights
up only for a stamped file. Riff faces the same data and answers it with a manual
*Sync lyrics* button on this very surface; that editor is the karaoke parity item
left over.

`--tvk-scale`, `--tvk-weight`, `--tvk-gap`, the animation mode and the base colour
are Settings choices in Riff; the defaults above are what a fresh install shows,
and they are what Rillune resolves in `theme.rs` at the current window width.

Deviations: GPUI has neither `filter: blur()` nor a transform, so the rest of the
song is held back by opacity alone, and the lines stand in the layout instead of
being absolutely positioned and moved by `translateY(var(--y))` — Rillune shows a
window of seven lines around the one being sung, centred in the column. Riff sweeps a
gradient across the line being sung (`gradient-line`, `--k` advancing with the
word timing) and, in the other word style, marks `.past-word` at `on-surface`,
`.active-word` in `primary` at weight 600, keeps parenthetical phrases at
`0.72em` and 60% until they are reached — 90% inside karaoke once they are — and
separates words by 4px. GPUI cannot fill glyphs with a gradient, so Rillune reads
the sweep word by word with those same numbers: the words behind the singer at
full white, the word being sung in the accent at weight 600, the words ahead held
at 38%, the same `--tvk-fg 38%` the gradient leaves unsung. Of the four buttons Riff places
beside the close pill — edit lyrics, sync lyrics, customise, cover mode — only
customise has a Rillune equivalent, so close sits at 28 pixels and customise one
step left of it at 80, Riff's 52 pixel pitch.


### 3.12 The karaoke customise panel — `.tvk-panel`

Riff hangs a panel inside its karaoke surface, and its knobs are what make the
surface a product rather than a view:

| part | measurement |
| --- | --- |
| panel | `width: 300px`, `padding: 16px`, `border-radius: 24px`, `top: 64px` centred, `gap: 14px`, `surface-container`, shadow `0 4px 16px rgba(0,0,0,.25)` |
| row | column, `gap: 6px`, with a header row putting the label and the current value at the ends |
| label / value | `calc(12px * var(--font-scale))`, weight 500, label in `on-surface-variant`, value in `on-surface` |
| pill group | `surface-container-high`, `border-radius: 12px`, `padding: 3px`, `gap: 2px` |
| pill | `flex: 1`, `padding: 6px 4px`, `border-radius: 8px`, `calc(11px * var(--font-scale))` weight 500; chosen pill on `primary-container`, `on-primary-container`, weight 600 |
| Size | range 60–160%, step 5, default 100 |
| Weight | range 400–900, step 100, default 700 |
| Line spacing | range 4–40 px, step 1, default 16 |
| Alignment | left / center / right, default center |
| Animation | smooth / slide / fade / pop / none, default slide; speed 150–900 ms, default 900 |
| Visualizer | three toggles and a style dropdown, all left in the parity list with the visualizers themselves |

GPUI has no transitions, so the animation choice is carried by the one thing it
can show — how far the rest of the song is held back — using each mode's own
number: `smooth` 0.45, `slide` 0.35, `fade` 0.3, `pop` and `none` 0.5. The speed
slider and the font picker have no equivalent, and the panel keeps Riff's
alignment icons verbatim. The panel does carry Riff's three visualizer rows (§3.15).


### 3.13 Mini player — `body.mini`

Riff's P key does not open a window: it shrinks the one it has. `toggle-mini-window`
lowers the minimum to 280 x 115, sets the size to **380 x 160** and puts the
window on top; turning mini lyrics on lifts the minimum to 320 x 240 and the
height to 360, and turning it off returns to 160. Inside, `body.mini` hides the
sidebar, the main column, the right panel, the top nav and the drawer, squares the
play bar off to fill what is left, and grows everything from `vmin` — a
hundredth of the shorter window edge:

| part | measurement |
| --- | --- |
| play bar | `inset: 28px 0 0 0`, no radius, no margin, `padding: clamp(8px, 2.5vmin, 20px) clamp(12px, 3.5vmin, 24px)` |
| artwork | `clamp(48px, 24vmin, 136px)` square, 4px margin, radius 12, no shadow |
| title | `clamp(13px, 3.6vmin, 20px)`, weight 600, ellipsis |
| artist | `clamp(11px, 2.8vmin, 15px)` at 70%, ellipsis |
| controls | 6px row; buttons `clamp(32px, 8.5vmin, 46px)`; play `clamp(40px, 11vmin, 64px)` |
| scrubber | full-width row, 18px tall, radius 9; time labels, shuffle, repeat, favourite, share and more are hidden |
| lyrics | an extra scrolling row, and the toggle button turns `primary` while it is on |

Deviations: GPUI fixes a window's minimum size when the window is created and has
no way to change it afterwards, so Riff's 280 x 115 mini floor cannot replace the
800 x 540 floor the window is born with — the resize to 380 x 160 is asked for and
the window manager takes it or clamps it, which is why every measurement above is
resolved from `vmin` rather than from the window being a fixed size. GPUI 0.2.2
has no always-on-top either, and no custom titlebar in Rillune, so Riff's 28 pixel
titlebar row and its window buttons are not part of the card. The scrubber keeps
its waveform canvas in the parity list.


### 3.14 Playback queue

Riff keeps its queue in a page of its own — a heading, a **Clear queue** outline
pill, and the ordinary `.tracks-list` rows with a remove mark added to each one
(`btn-remove-from-queue`, a 36 pixel `surface-container` pill holding a 16 pixel
cross) — and turns the list over to `enableTrackSort`, so a row is reordered by
dragging it onto another row.

| part | measurement |
| --- | --- |
| outline pill | `surface-container-high`, radius 10, height 40, padding 8 × 20, words 14 × scale at weight 500 |
| row actions | 36 pixel round pills on `surface-container`, words and marks in `on-surface-variant` |
| list | column with a 4 pixel gap |

An empty list says so. Riff's `renderTracksList` puts a `.empty-hint` line where
the rows would have been, and gives it no styling of its own — body text in the
list's colour — with the wording chosen by view:

| view | line |
| --- | --- |
| local library | Your library is empty. Add some music to get started |
| search | No matching tracks. Try a different search |
| favourites | No favourites yet. Use the heart on a track to save it |
| playlist | This playlist is empty |
| anything else | No tracks to show |

Rillune keeps every line and centres it in the space the rows would have filled,
since an empty page that answers at the top-left of a tall column reads like a
layout mistake. It is one line at 14 × scale in `on-surface-variant`, no icon, no
card.

Rillune drags queue rows too: a picked-up row rides under the pointer as its own
number in a small dark pill, and dropping it on another row moves it there. The
up and down marks stay next to it, because a drag is awkward on a touchscreen and
Riff's list has no keyboard way to reorder. Clearing the queue stops the audio as
it empties the list — Riff empties only the list and leaves the song sounding,
which is an artifact of its audio element not living in the queue — and it keeps
shuffle and repeat, which are the listener's choices and not the list's.


### 3.15 Visualizer — `#tvk-visualizer`

Riff draws bars out of the sound itself. Its Web Audio analyser returns **64 bytes**
— a 128 point transform of what is playing, each byte a decibel reading squeezed
between −100 and −30 — and the karaoke surface paints **28 bars, two bytes to a
bar**, standing on the bottom edge of the window:

| part | measurement |
| --- | --- |
| strip | `height: clamp(52px, 8.5vh, 84px)`, pinned to the bottom, `opacity: 0.85`, no pointer events |
| bars | 28 of them; gap `max(3, min(6, round(w / 115)))`; width `max(4, floor((w − totalGap) / 28))`; radius `min(barWidth / 2, 3)` |
| height | `4 + pow(byte / 255, 1.3) * 0.78 * max(10, h − 4 − 2)` |
| while silent | `h += (4 − h) * 0.15` each frame, so the bars sink instead of freezing |
| on leave | each bar `*= 0.88` per frame to a floor of 0.4, at most 35 frames, fading to `0.85 * (1 − frame / 35)` |
| colour | the karaoke foreground, usually white |

Rillune has no Web Audio graph, so the analyser is its own: the effects chain hands
every sample it sends to the device to a 128 sample Hann windowed transform, which
is what a 128 point analyser is, and publishes bytes about forty times a second.
`--verify-spectrum` proves it on real decoded audio — a recorded 440 Hz tone at
48 kHz peaks in the band that contains 440 Hz, reads −36.3 dB, and leaves two bands
away quiet.

Deviations: the bars are drawn as elements rather than into a canvas, which is how
GPUI paints; the karaoke surface asks for a reading thirty times a second because
GPUI repaints on demand instead of every frame, and the loop stops with the surface.
Riff's alternate "connected" liquid wave style, its 12 bar visualizer under the
mini artwork and the scrubber squiggle are still unported.


The **now playing panel** carries the bars by default, which is where Riff puts them
(`riff_bar_viz_pos` starts as `behind`): 26 bands measured and mirrored into **52
bars** in the accent colour, at **22%** opacity (`riff_bar_viz_opacity` starts at
22), standing on the bottom edge of the panel behind the artwork and the words.

| part | measurement |
| --- | --- |
| bars | 52 = 26 mirrored, gap 2, width `max(2, (w − gaps)/52)`, radius 2 |
| height | `3 + pow(byte/255, 1.25) * (panel − 6)`, clamped to `2 … panel − 2` |
| smoothing | `h = h * 0.55 + target * 0.45` (`riff_viz_smooth` starts at 55) |
| sensitivity | 1.0 (`riff_viz_sens` starts at 100) |
| surface | the window less the play bar and its 16 pixel margins |

Riff also has a 12 bar visualizer in the play bar itself, hidden by
`display: none !important`, and alternate "connected" and "swift" wave styles; the
wave styles and the play bar box are still unported.

Three of those numbers are Riff's sliders, and they are Rillune's too, with Riff's
labels, ranges and starts:

| setting | key | slider | start | what the drawer accepts |
| --- | --- | --- | --- | --- |
| Playbar visualizer opacity | `riff_bar_viz_opacity` | 5–85, step 1 | **22** | `v / 100` with no clamp at all |
| Playbar visualizer sensitivity | `riff_viz_sens` | 20–250, step 5 | **100** | `Math.min(3, Math.max(0, v/100))` |
| Playbar visualizer smoothness | `riff_viz_smooth` | 0–90, step 5 | **55** | `Math.min(0.95, Math.max(0, v/100))` |

The ranges are what the sliders allow; the clamps are what the drawing accepts,
because a settings file can hold anything — a stored 1000 becomes 0.95, not 10.

Two rules decide when bars are drawn at all, and both come from Riff's drawing loop:

* the canvas behind the panel is cleared and redrawn only `if (state.isPlaying &&
  freqData)`, so **a paused song shows no bars** — not a flat line at the floor, which
  is what Rillune used to leave behind;
* the karaoke strip behaves differently in the two kinds of quiet. While the song runs
  and nothing is loud, each bar is pulled 15% toward its floor. When the song is
  **paused**, each bar is instead multiplied by **0.88** once a frame and the strip's
  opacity follows with `(1 − f/35) * opacity`, so the bars sink away over a little over
  a second instead of standing frozen. After 35 frames the strip is gone.

`--verify-theme` records the defaults, the ranges, the clamps and the paused rule in
`evidence/audit-theme.json` under `panelVisualizer`.

What the moving parts cost, measured on the release build as three untouched
eight-second runs of each case, reported as medians (`tools/measure-idle.sh` →
`evidence/idle-cost.json`): 0.80 s of CPU with the panel and its bars up, 0.71 s with
the panel hidden, 0.80 s in karaoke, the runs themselves spreading by 0.07–0.08 s. So
the moving spectrum is about a tenth of a second per eight idle seconds — of the order
of 1% of a core, and no larger than the noise of the measurement, which is the honest
way to say it is free. A single five second sample was reporting a *negative* cost
before the runs were repeated. The reading loop stops when nothing on screen shows
bars.

The karaoke bars carry three settings of Riff's own, and they live on the karaoke
surface as Riff keeps them — a pill pair for **Bars**, a pill pair for **Bars with
words**, and a range for **Bar opacity**:

| setting | key | default | what it does |
| --- | --- | --- | --- |
| bars | `riff_tvk_visualizer` | on | `.no-tvk-visualizer` hides the strip entirely |
| bars while the words are showing | `riff_tvk_visualizer_lyrics` | on | `.tvk-show-lyrics-visualizer` is the only way bars and words share the surface |
| opacity | `riff_tvk_visualizer_opacity` | **85** | `Math.max(10, Math.min(100, v)) / 100` → `--tvk-vis-opacity` |

So visibility is `on && (no words \|\| bars-with-words)`, held in
`karaoke_bars_shown`, and the opacity has a floor of 10% rather than zero — a bar
strip that cannot be seen is not a switch but a bug. `--verify-theme` records the
defaults, the ruler (0.10 / 0.85 / 1.0) and that truth table in
`evidence/audit-theme.json` under `karaokeVisualizer`.

Riff's fourth karaoke knob, `riff_tvk_bg_blur` (22 px, clamped to 0–60, off under 2),
has no equivalent: GPUI has no backdrop blur.


### 3.16 Window floors

GPUI takes a window minimum once, when the window is created, and never lets it
change. Riff's main process sets 800 × 540 and its mini player then lifts that
window down to 380 × 160 (`setMinimumSize(280, 115)` first). Rillune cannot do both
with one creation value, so:

- the window is **created** at the mini player's own floor, `WINDOW_CREATE_MIN_*` =
  280 × 115, which is what lets the mini card ever become small;
- Riff's working floor of 800 × 540 is **held by the app**: on any frame where the
  window is below it and the mini card is not up, the window is put back, with a
  400 ms pause between corrections so it is not arguing with a drag still in progress.

`tools/measure-windows.sh` asks for five windows and reports what the third frame is
actually holding (`evidence/window-sizes.json`, same numbers in debug and release):

| asked for | held |
| --- | --- |
| plain 1440 × 900 | 1440 × 900 |
| mini from 1440 × 900 | **380 × 160** |
| mini with lyrics | **380 × 360** |
| karaoke in a 700 × 620 window | 800 × 620 |
| created at 400 × 300 | 800 × 540 |

Before this, the creation floor of 800 × 540 swallowed Riff's mini size whole, and a
person pressing P on a desktop got a normal window with mini chrome in it. Riff also
keeps its mini card on top of other windows; GPUI 0.2.2 has no always-on-top and no
runtime minimum, which is why the floor lives in the app.


### 3.17 Theme knobs — Intensity, Brightness, and the tint switch

Riff's Look page carries three theme controls under the accent swatches, and the
palette engine is built around them:

| control | Riff's shape | default |
| --- | --- | --- |
| **Intensity** | `input[type=range]` 0–100 step 1, value shown as `85%`, hint row *Gray · Soft · Vivid* | **85** (`riff_theme_intensity`) |
| **Brightness** | 0–100 step 1, `20%`, hint row *Dark · Default · Bright* | **20** (`riff_theme_brightness`) |
| **Apply intensity to background** | switch | **off** (`riff_adv_intensity_bg`) |

What they change inside `generateM3Palette`, which is why they are not decorative:

- saturation of every derived token is multiplied by `intensity / 100`
  (`sat = min(100, round(60 * k * priSatScale))`, and the same shape for 50, 15 and 30);
- **below 8% the palette goes monochrome**: `isMonochrome = intensityFactor < 0.08`
  (or `< 0.05` for the Neutral style) and the accent becomes a flat gray;
- **Brightness** moves the surface ladder, in opposite directions per mode:
  dark `B(v) = clamp(round(v * (0.35 + br * 0.95)), 0, 24)`,
  light `LB(v) = clamp(round(v + (br − 0.5) * 24), 0, 100)`, with `br = brightness / 100`;
- the tint switch turns on `SB(v) = max(round(k * 4), B(v))` and a saturated surface
  `surfSat = min(28, round(s * k * (surfSatScale * 0.65)))`.

Rillune stores all three in Settings (`riff_theme_intensity` 85, `riff_theme_brightness`
20, `riff_adv_intensity_bg` off), clamps them to 0–100, and the palette is rebuilt the
moment a slider moves, so the whole app follows the drag.

Measured in `evidence/audit-theme.json` under `knobs`: intensity 0 paints the accent
`#FFFFFF` and intensity 100 paints `#9F99E6`; brightness 0 leaves the panel at
`#0D0D0D` and 100 lifts it to `#2B2B2B`; the tint switch moves the panel from
`#121212` to `#0E0D17`. The same report now checks that every one of the seven accent
swatches leaves readable text in both modes — the weakest contrast of accent against
its own label is **3.66:1**, and the check fails the build below 3:1.

Deviations: Rillune uses gpui-component's slider rather than Riff's pill range shape,
and Riff's hue slider (which writes the accent) and its mesh gradient brightness are
still unported.


### 3.18 Nothing stands on anything else

GPUI has no grid, no `min-width: 0` and no overflow to absorb a mistake: if the
measures do not add up, the chrome overlaps. So the whole window is measured in the
open and checked on every run (`--verify-theme` → `evidence/audit-theme.json`):

| check | measured |
| --- | --- |
| the rail holds its own buttons | `2 × 16 + 44 = 76` inside `RAIL` 84 |
| the expanded drawer | `DRAWER` 296 is narrower than the 1020 at which the panel leaves |
| chrome row at 1021 | rail 84 + panel 340 → main 597, at least `RIGHT_PANEL_KEEP` 300 |
| chrome row at 1440 | rail 84 + panel 340 → main 1016; a 180 home card and a 172 search card fit inside its padding |
| messages | `TOAST_MAX_WIDTH` 480 inside the 800 floor less its 32 of inset |
| settings at the stacking width | the card holds 625 of row and the stacked nav needs 308 (six pills of 48 with four-pixel gaps) |
| mini card at 380 × 160 | 356 of inner width; artwork 48 plus three 32 buttons plus gaps 156, leaving 200 for the words |
| a row in the narrowest main column | at the 800 floor with the drawer open the row has 440 inside; index 24, cover 44, clock 48 and four 32 buttons leave **120** for the words before they truncate |

Every one of those is an assertion that fails the build, and the settings list carries
a compile-time check (`const _: () = assert!(TABS.len() == SETTINGS_TABS)`) so the row
can never be measured against the wrong number of categories.


### 3.19 Filing a song

Riff lets a listener put a song into a playlist from the row's plus button
(`.btn-add-rec-to-pl`, title "Add to playlist") and opens
`#add-to-playlist-modal`. Rillune does the same, at Riff's measures:

| part | rule |
| --- | --- |
| the card | `min(440px, 100vw − 32px)` wide, 14 between its rows |
| the song | `.add-playlist-track-preview`: padded 8 × 12, gap 12, medium radius, hairline outline, artwork 40 at radius 8, title 13 at 600, artist 11 |
| the list | `.playlist-pick-list`: a column at a 6 gap, stopping at 300 and scrolling on a four pixel rail |
| an entry | `.playlist-pick-item`: 56 tall, padded 6 × 12, gap 12, radius 14, cover 44 at radius 10, name with "N tracks" under it |
| already inside | `.playlist-pick-item.already-added` dims to 0.75 and shows the tick instead of the plus |
| the buttons | "New playlist" and "Cancel" as outline pills, space-between |
| empty | "No playlists yet. Create one first." centred in the list |

The store answers the whole dialog in one read — `playlist_picks` asks SQLite for
`json_array_length(tracks)` beside each name — and `playlist_holds` decides the tick.
Writing is one song at a time: `add_to_playlist` upserts the song first so a search
result still has a record of its own, refuses to list the same song twice, and keeps
Riff's ceiling of 5,000 songs; `remove_from_playlist` takes every copy of a song out at
once and reports whether anything changed, so a second press changes nothing.

Riff's picker leaves its already-added check hardwired to `false` even though the CSS
for it is written; Rillune fills it in, because offering the same song twice is a
mistake waiting to happen.

"New playlist" closes the picker and opens the create dialog with an empty name, as
Riff's button does — but Riff loses the song on the way, so the listener has to file it
again. Rillune holds it: when the new playlist exists the song is put in it, the status
line says which playlist it went to, and cancelling the dialog drops the song rather
than filing it into something opened later.

Every one of those rules runs against a real store in `--verify-audio`, which files a
song, presses the same song again, takes it out, presses removal once more, reopens the
library and reports `playlistEditing` in `evidence/audio-smoke.json`.


### 3.20 Failure has to be survivable

A polished app is judged less by what it does than by what it does when something is
wrong, so the three ways Rillune used to die are closed:

| what goes wrong | what happens now |
| --- | --- |
| the catalogue cannot be read — truncated by a full disk, wrecked by a crash | the wreck is left byte for byte where it is, a fresh library opens beside it (`library-fresh.sqlite`), and the status line says so and names the old path; if not even a new file can be opened, the session runs from memory |
| no audio output device, or the chosen one disappears | the device is opened only when a song is asked for, and the failure comes back as a message — "Audio output is unavailable. Choose an available device in Settings." — never as a panic |
| a song's file has gone, or cannot be read | the status line says `Vanished is no longer where Rillune last found it.`, or that Rillune is not allowed to read it — never `No such file or directory (os error 2)`, and no promise to "prepare" a file that will never arrive |
| a panic while a lock is held | the lock is taken with `unwrap_or_else(|poisoned| poisoned.into_inner())` at every shared read — the audio thread, the worker, the tool probe and the app — so one fall over there does not stop the player from ever reading its own state again |

`tools/verify-library.sh` proves the first row rather than asserting it: it writes a
file that is not a database, starts the app with the frame probe, and reports that a
frame was drawn (`1440 × 920`), that the unreadable file's checksum is unchanged, and
that the fallback library appeared. It runs against both builds and writes
`evidence/library-recovery.json`. A fourth row is checked end to end in `--verify-audio`: a fixture recording is indexed,
its file deleted, the song chosen, and the report carries the sentence the player
settles on under `missingFileWords`.

The second row is non-fatal by construction: the
device is opened only when a song is asked for, and the failure travels back as a
message. The third has a test that poisons the player's state lock on purpose and then
reads the state, sends a command and asks for the analyser — all of which answer.


### 3.21 An app, not a program

Riff runs inside Electron, which brings its own shortcut and icon machinery; a native
binary has to make itself known. Rillune therefore ships the three things a desktop uses
to treat it as an application, and all three come from one source so they cannot drift.

| piece | what it is |
| --- | --- |
| the mark | an accent squircle with the note glyph from `icons.rs` on it — the same mark the title bar already carries. A quarter‑rounded corner because that is the ratio of the 32 pixel brand tile with its 8 pixel corner; solid note heads rather than outlines, because an outlined head is gone by sixteen pixels. A shallow vertical light in the accent gives it depth without a second colour. |
| the sizes | `tools/make-icons.py` draws the mark once at 1024 and writes `assets/rillune.svg`, PNGs for 16, 24, 32, 48, 64, 128 and 256 in an `hicolor` tree, and `assets/rillune.ico` with all seven as PNG entries. `--verify-package` decodes every entry out of the container rather than trusting the generator. |
| the entry | `packaging/rillune.desktop` with `Terminal=false`, `StartupWMClass=rillune` and placeholders for the executable and icon paths — the same text the app writes for itself and the same text the Debian package installs. |

Installation has two shapes because machines differ. A person who only has a downloaded
binary runs `rillune --install-desktop`, which puts the entry in
`~/.local/share/applications` and the icons in `~/.local/share/icons/hicolor` — no root,
no terminal afterwards. A machine that wants it for everyone takes the Debian package
from `tools/package-linux.sh`, whose version and architecture come from `Cargo.toml` and
`dpkg`, with the shared libraries the binary actually links against listed as
dependencies. Windows takes an Inno Setup script whose version is passed in from
`Cargo.toml`, installs per user without an administrator prompt, and leaves the data
directory alone on uninstall. Nothing is read from disk at run time: the four Inter faces
and the icons are compiled into the binary, so one file is the whole program.


### 3.22 The pointer has to be answered

Riff carries 241 `:hover` rules, because a control that does not react under the pointer
feels broken. Every clickable in Rillune answers the pointer in one of three ways, and
the values come from Riff rather than from taste:

| what | what happens under the pointer |
| --- | --- |
| list rows (tracks, queue, playlists, navigation) | a wash of `on-surface` at 8% — `HOVER_STATE`, Riff's `color-mix(in srgb, on-surface 8%, transparent)` — with the row's own radius, and the wash stays when motion is reduced |
| cards, chips and segmented controls | the surface steps up one level (`raised`, `highest`) and the words go to full colour, as `.chip-btn` and the artist cards do |
| karaoke circles and pills | the close and customise circles brighten to `rgba(255,255,255,0.3)` (`KARAOKE_CLOSE_HOVER`), and an unpicked pill goes from 70% of the ink to full ink with no background at all, exactly as `.tv-karaoke-close:hover` and `.tvk-pill-btn:hover` read |

The mini player had no hover at all; its four round controls now take the same 8% wash
as a play-bar control. And a row answers a click where its words are — the widest
natural target — which plays the song without putting the row's buttons inside the click
target, so liking a track can never also start it. Riff binds the whole row; Rillune
binds the text block, and the action buttons stay outside it. Two deviations are kept
honest: icon buttons made with the component library keep that library's hover wash where
Riff clears the background and shifts colour only, and pressed states are not animated
because the toolkit has no press style to hook.


### 3.23 It opens where you left it

A player that starts at the same size every time announces itself as a program that
forgets. Rillune keeps the window's rectangle in its settings and opens there, with the
rules that keep a remembered rectangle from becoming a trap:

| situation | what happens |
| --- | --- |
| the window was a normal size and still fits | it comes back exactly there, size and position |
| the last session was the mini player | remembered as the working floor of 800 × 540, never as a 380 × 160 window that looks broken |
| the remembered size is bigger than today's screen | folded into the screen with a 60 pixel margin so the title bar is always reachable |
| the remembered position no longer touches the screen — a monitor was unplugged | the position is dropped and the window is centred |
| the compositor reports no position at all (Wayland) | centred, rather than pinned to the top left corner |
| nothing was ever remembered | centred at the default 1440 × 920, or 900 × 540 in Classic |

The rectangle is written half a second after the window stops moving, through a timer
rather than by counting frames: a window that is merely sitting there is not repainted,
so a frame count would never reach its threshold. A maximised or full screen window
gives up the size it would go back to, which is the only size worth keeping.
`tools/verify-window-memory.sh` proves it in a private data directory: one run opens at
1100 × 700 and is left alone long enough to remember, the next run is asked for nothing,
and the frame probe reports **1100 × 700** — in debug and in release.


### 3.24 What a file manager hands over

"Open with Rillune" is how a music player joins the rest of the machine. A file manager
does it by running the program with the file appended — sometimes as a plain path,
sometimes as a `file://` link with escapes in it — so the desktop entry declares the
audio types Rillune reads, and the program takes either form, plus a folder, a missing
file and a flag argument without stumbling.

| what arrives | what happens |
| --- | --- |
| one or more audio files | they become the queue in the order given, starting at the first, and play |
| a `file:///…/First%20Song.wav` link | unescaped, including names with spaces and other alphabets, since the escapes are decoded as bytes rather than characters |
| a folder or a file Rillune cannot read | it is left out and the status line says `1 file could not be opened.` rather than staying silent |
| a flag such as `--flag` | ignored, and not counted as a failure |
| a file dropped on the window | the same rule as the command line, through the toolkit's own file drop |

Nothing is written to the library that a file manager did not already own: the opened
files join the queue, and the library picks them up as it always does.
`tools/verify-open-file.sh` runs the real binary with two songs — one named with a space
so the link form is exercised — a missing file and a flag, then reads the player back
through the state probe: two queued, `First Song` playing, both sources `Local`, the
status naming the one file that could not be opened, and a clean start. It passes in
debug and in release.


### 3.25 The order the library was left in

A library that always opens in the same order is a library nobody organises. Rillune
offers the orders Riff's sort menu offers, on the two lists Riff offers them on, and keeps
the choice for the next session:

| order | what it means |
| --- | --- |
| Title | case-insensitive, so `alpha` comes before `Beta` |
| Artist | artists together, then titles, both case-insensitive |
| Album | records together, then titles, both case-insensitive |
| Added (newest) | the day the recording joined the collection, which is the date on the file |
| Added (oldest) | the same, the other way |
| Manual | the order the collection was built in, untouched |

Two details carry the weight. The second key of a sort has to ignore case too — the
artist sort was `artist COLLATE NOCASE,title`, which left `Gamma` before `alpha` inside one
artist's rows, because a bare SQLite key compares byte by byte and every capital sits below
every lowercase letter. And the label shrinks: a narrow header cannot hold
`Sort · Added (newest)`, so under 1040 pixels the orders are named `Newest`, `Oldest` and
`Own`, which is the same choice Riff makes when it hides the words of its menu and leaves
only the icon.

Three checks hold it up. A unit test puts three songs with deliberately mixed case and
different file dates into a store and reads back the exact expected order for all six
sorts. `--verify-sort` does the same against a real database file, then reopens it and
insists the chosen order is still there, and that the control walks the whole cycle and
returns to the start — it is the ninth step of the offline gate. `tools/verify-sort-memory.sh`
seeds a settings row the way a finished session would leave one, starts the app asking for
nothing, and the state probe reports the order the running list is actually using:
`Added (newest)`, in debug and in release.


### 3.26 Two shapes for the same sound

Riff's `riff_viz_style` offers three visualizers. Rillune draws two of them and says
plainly what it has not drawn yet.

| style | what it is | status |
| --- | --- | --- |
| `bars` | 28 bars, Riff's start | ported, the default |
| `wave` | the same heights run together into one shape (Riff's connected liquid wave) | ported |
| `swift` | a radial shape breathing around the record | waits for a canvas; chosen, it draws bars |

GPUI has no filled path, so the wave is a column every three pixels with nothing
between them — a 600 pixel strip is 200 columns — and the heights come from the bars
read through **monotone cubic interpolation** with Fritsch–Carlson tangents. Two
properties matter and both are tested rather than hoped for: the curve passes through
every bar it was given, and it never leaves the pair of bars it stands between, so a
wave cannot invent a peak the sound never made. A unit test checks a flat strip, a
steady climb, and a single tall bar among quiet ones — the wave stays between 5 and 60
pixels and passes exactly through them.

`--verify-spectrum` does it again against a real recording of a known tone: 200 columns
for 600 pixels, the shortest column at the floor of 4 pixels, the tallest at 52.8, and
the widest jump between neighbouring columns **3.95 pixels against 25.54 for the bars**
— the wave moves six times more gently than the shape it was drawn from, which is the
whole point of drawing it.

Six columns cost nothing. `tools/measure-idle.sh` now runs karaoke twice, bars and wave,
three runs each: the median CPU over a six second window is **0.23 seconds either way**
and the reported difference is **0.000 seconds**. Two hundred divs are as cheap as
twenty eight.


### 3.27 A right click on a song

Riff answers a right click on a track row with a native menu of everything it can do to
that song. Rillune has the same answer, with the same shape by place:

| place | what the menu offers, in order |
| --- | --- |
| library, search, favourites | Like, Play next, Add to the queue, Add to a playlist, Block this song, Track details |
| inside a playlist | Like, Play next, Add to the queue, Remove from here, Block this song, Track details |
| in the queue | Like, Remove from here, Track details |

Three choices are worth stating. Items Riff offers and Rillune has no way to do — pinning
to the sidebar, pinning to the top, sharing a link, renaming a track, changing its banner —
are **not shown at all** rather than shown greyed out, so the menu never lies about what the
app can do. A queue row does not offer **Block**, because blocking hides a song from
searches while it carries on playing, which reads as a bug. And the words follow the rest of
Rillune: the row's own button says *Like*, so the menu says *Like* and *Unlike*, where Riff's
native menu says *Favorite*.

Blocking is not a new idea in the app — the library has filtered blocked songs out of every
list since it was written — but until the menu there was no way to set it, so the flag was a
door with no handle.

The list of items is a pure function of the place and the song's state, tested against the
exact order for all five places. `tools/verify-rows.sh` seeds two hundred songs into the
store the way the importer leaves them and opens the library, its narrow form, the favourites
list and a forty song queue: every row carries a menu, and the pages still draw clean in
debug and in release. Two hundred wrapped rows sitting idle cost 0.24 to 0.36 CPU seconds
per six second window in the release build, against 0.23 with the now playing panel and its
bars, so the menu takes nothing until it is opened.


### 3.28 A page says what it is a page of

A library of several thousand songs is normal and a window cannot hold it at once. Lists
are read in pages of 500 (`theme::PAGE_ROWS`, one number rather than the literal spread
over three files), only the rows on screen are drawn, and the controls under the list say
what is on show:

| situation | what the strip says and offers |
| --- | --- |
| library, more than one page | `1,312 tracks indexed · showing 501–1000` with Previous and Next |
| favourites, more than one page | `700 liked songs · showing 501–700` with the same controls |
| any list that fits in one page | no controls at all — buttons that do nothing look broken |
| an offset past the end | an empty page, not a crash and not a stuck list |

The favourites list used to be read a page at a time while the controls for turning that
page were drawn only on the library, so a listener with more than 500 liked songs could
never reach the rest. The total in the strip is not the size of the index either: it comes
from `Store::count_kind`, which runs the **same filters** as the list itself, so a count can
not disagree with what the list reads — blocked songs appear in neither.

Two proofs, both of which had to be made honest before they meant anything.
`tools/verify-paging.sh` seeds 1,200 songs with 700 liked into the store and reads the
running app back through the state probe: first page 500 of 1,200, second page 500, last
page the remaining 200, favourites 500 of 700 with a partial last page of 200, and an
offset of 5,000 giving zero rows cleanly — debug and release. `tools/verify-rows.sh` draws
two hundred rows behind right-click menus and now asserts that **200 rows were drawn**: the
first version passed while drawing an empty list, because the smoke hooks that ask for a
page by name set the field without loading the page, which was itself a real flaw and is
fixed by refreshing when a page or an offset is asked for.


### 3.29 The artists page is about artists, not about a page of songs

Artists and records are listed over the whole collection. Listing them by grouping the
page of songs that happened to be in memory made two things wrong at once: a catalogue of
1,200 songs with 1,200 different artists showed the forty-odd artists found in the first
500 songs, with nothing to reach the rest, and **Play 3 songs** on an artist started play
with only the part of that artist that was on screen. So the database does the grouping:

| read | what it answers |
| --- | --- |
| `Store::groups(kind, offset, limit)` | every artist, or every record, with how many songs it holds, in listing order, a page of groups at a time |
| `Store::count_groups(kind)` | how many groups there are, which is what a page of them is a page of |
| `Store::group_songs(kind, name)` | the songs of one group, read when its button is pressed, so a whole artist plays |

A group page therefore reads no songs at all until one is asked for. Blocked songs are
excluded from the grouping, from the counts and from the songs, so a hidden song cannot
appear as an artist or be played through one. The same page turning applies to playlists,
which used to be read whole on every visit: `playlist_page` and `count_playlist` give a
page of songs in the order they were saved, and the strip under a long playlist says
`1,312 songs in this playlist · showing 501–1000`.

`tools/verify-paging.sh` seeds two stores — 1,200 songs over 40 artists and 12 records, and
1,200 songs each with its own artist — with a playlist holding the whole catalogue, then
reads the running app back: the catalogue answers with 40 artists and 12 records; the crowd
answers with 500 artists of 1,200 and a last page of 200; songs page 500, 500, 200;
favourites 500 of 700 with a partial 200; a playlist 500 of 1,200 and a partial 200; an
offset past the end gives an empty page rather than a crash. Group pages report zero songs
read until a group is played. Debug and release alike (`evidence/paging.json`).


### 3.30 An artist, opened

A name in the artist list is not the end of the road. Pressing it opens that artist — and
pressing a record opens that record — as a list of its songs, built the same way every
other list is:

| control | what it does |
| --- | --- |
| the name | opens the group as `Page::Group { kind, name }`, with the name as the page title |
| **Play** | every song that artist has or that record holds, not just the page on screen |
| **Shuffle** | the same songs, shuffled |
| **Sort** | the library's order applies inside the group as well: title, artist, record, the day a recording was added, or by hand |
| a row | the same right-click menu as anywhere else — like it, play next, add to a playlist, block, read what it is |
| the strip below | `30 songs by Kai`, or `1,312 songs on Discovery · showing 501–1000` when there is more than a page |

The songs come from the database (`group_page`, `count_group`), so an artist with three
thousand songs opens a page at a time and never parses the rest. A blocked song is not in
the list, not in the count, and cannot be played by pressing **Play** on its artist.
Pressing Play on a page of songs in the library still plays that page: only an artist or a
record reaches past the screen, because that is what the name of a thing promises.


### 3.31 Pages that scroll and a window you can move

**Every long page must be scrollable, and it is easy to be tall but stuck.** A scroll
container only scrolls when its height is given to it from outside; left alone it grows to
the height of its own rows and the window simply cuts the lower half off, with nothing to
drag. Two places had that shape: the box holding the page body was not a column, so the
`flex_1` height of the page inside it meant nothing, and the artist and album lists were
missing a floor on their height. Both are fixed, and the fix is checked rather than
assumed: the state probe reports whether the page on show can actually be scrolled
(`ScrollHandle::max_offset`, `UniformListScrollHandle::is_scrollable`), and
`tools/verify-scroll.sh` seeds two hundred songs and runs every page in a 460-pixel-tall
window. Home, songs, favourites, artists, albums and a playlist all answer that they
scroll; two controls answer that they do not — an empty search, and twelve records in a
1500-pixel window where nothing needs scrolling (`evidence/scrolling.json`).

That probe caught a regression of its own. The artists page asked whether *the songs* were
empty before drawing its groups, and since a group page deliberately holds no songs, the
page had been answering with a polite nothing where its artists should have been. The
numbers in the other probe said "40 artists" the whole time, because they measured what was
read rather than what was drawn — which is why this one measures what can be scrolled.

**The window.** A client-decorated window on Wayland arrives with no title bar and no
borders, so the app has to provide the ways of moving and sizing it. The wide empty stretch
of the top bar is now a drag region (`window.start_window_move()`); before this only the
little block carrying the mark could move the window. The edges belong to the toolkit's
window border, which puts resize cursors on the frame and asks the compositor to resize
from them. Resizing is measured, not assumed: `tools/verify-window-control.sh` asks the
running app to change its own size and reads the window back — 1000×700 becomes 1200×820,
then 1600×1000, a request for 700×420 is refused at the 800×540 working floor rather than
leaving a broken window, and it goes back to 900×600 (`evidence/window-control.json`).

**Deterministic checks.** Home fills itself from the network, and those results become
library rows, so a check that counts a seeded catalogue found its ground moving. Runs that
must not talk to the network say so before anything is fetched (`RILLUNE_OFFLINE`, which
sets the same `offline` setting the app already honours).


### 3.32 Three looks, and what each one is for

Settings offers three looks, and they are three pieces of design rather than one window
in three hues. A look carries colour *and* shape: the padding a row takes, the size a list
is set in, how square its corners are, and whether rows keep hairlines.

| look | for | colour | shape |
| --- | --- | --- | --- |
| **Rillune** | the design the app was drawn against | the Material ladder: `#121214` page, `#5247D1` accent | 10 px rows of padding, rounded corners, no lines |
| **Detailed** | a listener with ten thousand files who wants to see more of them at once | near-neutral chrome, `#F2F3F5`, ink `#14161A`, one blue accent `#2F6FED` | 4 px padding, 13 px text, corners squared to a quarter, hairline under every row, and a column saying what each file is — `FLAC · 921 kbps · 44.1 kHz · 24-bit` |
| **Minimal** | a window that gets out of the way | almost black `#07070A`, one bright accent `#22C3FF` | 6 px padding, 12.5 px text, no radius at all, no lines |

The technical column says only what is known: a file without a bitrate is listed without
one, and a row that knows nothing about itself shows an empty column rather than a guess.
The wording is a small function with its own tests, so a look cannot invent a specification.

The toolkit's own widgets follow the look too — buttons, fields and menus take its radius
and text size — so a minimal window is square *everywhere* rather than only in the list.
An older setting of `Dark` or `Light` is still honoured as a colour and shows in Settings
as the look it behaves like.

Contrast is measured, not hoped at: the theme audit computes WCAG contrast for every look
and refuses one whose body text falls under 4.5:1 or whose text on the accent falls under
3:1. Today it reports 15.0, 16.3 and 17.2 for body text, and 6.6, 4.6 and 9.2 on the
accents. `tools/verify-looks.sh` runs each look at 1440×900, 900×600 and 700×560, plus the
settings page and the artist list, fifteen runs in all, and the state probe answers with the
look the app is *drawing* — name, row padding, radius scale, text size, hairline — so a look
that was merely stored instead of applied would be caught (`evidence/looks.json`,
`evidence/audit-theme.json`).


### 3.33 The sidebar, the search box, and what a page of names is

**The sidebar scrolls, and that is measured.** Thirty playlists in a 460 pixel window
answer that the list can be moved; two playlists in a 1200 pixel window answer that there
is nothing to move (`tools/verify-sidebar.sh`, `evidence/sidebar.json`). A control that
says "no" is what makes the "yes" worth reading.

**A playlist can be taken back out of the library.** Right-clicking one in the sidebar
offers the two things its own page offers — rename it, or delete it. The songs it named
stay in the collection; only the list goes. If the window was looking at that playlist it
moves to the library rather than staring at nothing, and the status line says what
happened.

**The name field starts empty.** One field serves "new playlist" and "rename playlist",
so it has to be set when the dialog opens rather than left holding whatever was typed
last time: blank for a new list, the current name for a rename.

**The search box empties in one press.** A field with words in it carries a clear button;
the same press empties the results and closes the suggestions. Typing brings the
suggestions up before Enter is pressed — the proof types "Song 00" and finds 80 matches
already waiting, with the clear button present and the suggestions open.

**Clicking away closes the suggestions, a beat late.** A click on a suggestion blurs the
field first, so a popup that closed on the blur would vanish out from under the click.
The close is deferred by `SUGGESTIONS_LINGER_MS` (180 ms) and runs on the frame loop,
which is the same machinery that settles a search. Escape closes them outright, and now
also closes the words panel when nothing else is in front — the order the dismiss chain
walks is modal, settings, suggestions, karaoke, words panel, mini player.

**A page of names is fifty, not five hundred.** Artists and records draw their rows whole
rather than virtualised, and a page sized for songs meant two hundred rows of layout that
no window could show. Measured in a debug build: 200 names took over 25 seconds to get to
a third frame, 80 names took 0.7 seconds. So names turn pages of their own size —
`PAGE_GROUPS` is 50, with `next_offset_at`, `previous_offset_at` and `pager_shown_at` so
the pager works the same for a page of any size. The paging proof now asserts a page of
names is fifty and its last page partial (`evidence/paging.json`, 17 checks).

One thing this exposed about the checks themselves: a proof that races a loaded machine
fails for the wrong reason, so the smoke timeouts were raised to 25–45 seconds. Debug
runs are slow; the release proofs are the ones that describe what a listener gets, and
they pass.


### 3.34 What the app costs, measured

A program chosen to be light has to be able to say how light it is, so the cost is read
from the kernel — `VmRSS` and `VmHWM` from `/proc/self/status`, reported by the state probe
— rather than estimated. `tools/measure-memory.sh` runs nine scenarios over the same
four-hundred-song library and reports each one's resident memory (`evidence/memory.json`).

What that showed, in order of what it turns out to be:

| what | resident |
| --- | --- |
| the app with no window at all (`--verify-*`) | **13 MB** |
| the same app with any window, even 400×300, no songs | **347 MB** |
| 400 songs, no pictures | 349 MB |
| 400 songs, each with a 640 pixel picture, in a list | 355 MB |
| the same list when only the big picture existed | 400 MB |

The window itself is the GPU backend, not this program: the same ~335 MB appears over
Wayland, over X11, and with the GL path, and it does not shrink when the window is small.
Everything the app is responsible for sits in the last three rows, and the largest of those
was the pictures.

**A cover is stored twice.** Rows and lists are served a 192 pixel file (`COVER_SMALL`);
the panel and the cards are served the full one (`COVER_LARGE`, 640). Serving a panel-sized
picture to a 44 pixel square is fourteen times more image than anyone can see, and on a
four-hundred-song page it was **45 MB** — measured on identical data, with the small file
present and absent. An older cache without the small files keeps working, and both files
count against the same 128 MB cover budget (`trim_artifacts` now recognises the `-small`
suffix).

**The frame loop asks the environment nothing.** The probe's frame number and its
"wait until settled" flag used to be read every frame — two allocations per frame, forever,
in a program that spends most frames doing nothing. They are read once at startup.

### 3.35 One song becomes a night: the radio

Riff's autoplay reaches out to a service: it searches for "〈artist〉 music mix" and appends
what comes back. That is the right thing when the music is on a server and the wrong thing
when every song is a file on disk — the queue ran out and the room went quiet. So the same
switch now answers from the library as well, and does it with an algorithm small enough to
read and test.

**The score** (`model::affinity`) adds up four signals, and nothing else:

| signal | Familiar | Balanced | Discovery |
| --- | --- | --- | --- |
| same artist | 6.0 | 4.0 | 2.0 |
| same record | 3.0 | 2.0 | 1.0 |
| words shared with the song being finished (0–3) | 0.5 each | 1.0 each | 1.4 each |
| play history, `ln(1+plays) − ½·ln(1+skips)` | ×1.2 | ×0.4 | **−0.8** |

Discovery counts the same signals *backwards*: a song played nine hundred times is exactly
the song not to play next. Words are deliberately the weak signal — worth something across
artists, worth nothing alone — and a song that scores zero is not offered at all, which is
what keeps the twelve unrelated records out of a queue about one band.

**What is never offered**: the song being finished, anything already in the queue, and
anything hidden. **How ties break**: more played, then title, then id — so the order is a
sort rather than a draw, and the same library answers the same question the same way every
time. That is what makes it testable: a test can say the answer is wrong.

**When it acts**: as soon as the queue is within two songs of its end, once per song
(`radio_local_for` remembers which song was last stretched), adding `RADIO_RUN` = 5 songs.
The next extension comes when those five are nearly done, so a listener who pressed play on
one song gets an evening rather than silence. Offline or with a local source the library
decides; otherwise the service is asked as before.

**The proof** is `tools/verify-radio.sh` (`evidence/radio.json`), over a library built to
have a shape: one band with four audible songs and one hidden one, one song from the same
record by someone else, one song sharing only a word, and twelve unrelated songs. It checks
both what the radio would suggest and what it did:

```
plan      : band-2 band-3 band-1 other-record word-1
expected  : band-2 band-3 band-1 other-record word-1
discovery : band-3 band-1 word-1 other-record band-2
queue length: on 6, off 1, discovery 1
```

The band's most played song leads because playing it a lot is a reason to play it again;
its bandmates follow in title order; the record and then the shared word follow; the hidden
bandmate and the twelve unrelated songs never appear. Discovery moves the over-played song
to last. With autoplay switched off the queue stays at one song — the control that says the
six came from the radio rather than from anything else. Four unit tests in `model.rs` hold
the same rules without a window, and a new smoke hook, `RILLUNE_PLAY=1`, starts playback so
the radio can be watched over music that is really moving.

### 3.36 A shuffle that does not sound shuffled

A true shuffle is not what a listener calls random. Fisher–Yates puts three songs by the
same artist side by side as often as chance demands, which is often enough to sound like the
player got stuck on one record. Riff shuffles plainly; Rillune shuffles and then spreads.

**The rule** (`model::spread`): inside any stretch of `SPREAD_WINDOW` = 5 songs, one artist
appears no more than `SPREAD_RUN` = 2 times. Songs are gathered into piles by artist (an
unnamed song stands alone), each pile is shuffled, and the piles are drawn one song at a
time: the pile with the most songs left goes first, ties are settled by chance so it stays a
shuffle, and an artist is passed over while the stretch being built is already full of it.
When nothing can be placed without repeating, the repeat is taken rather than stopping — a
list that is nearly one artist cannot be spread, and silence is worse than a repeat.

**The repair**: the greedy can reach a position where every artist already fills the stretch
(two artists of equal size will do it), so the song that would repeat is traded forward to
the next place it fits.

**What is guaranteed** is stated as it is: for a normal library — an artist with a handful of
songs among many others — the rule always holds (40 trials). For a library that is half one
artist, where the rule is not always reachable, spreading never leaves the list more crowded
than it was and never further than one song over the limit. Three tests, `a_shuffled_list_does_not_stay_on_one_artist`,
`a_list_that_is_half_one_artist_is_spread_as_far_as_it_can_be`, and the control
`a_plain_shuffle_does_cluster_sometimes` — which fails if a plain shuffle stops clustering,
so the other two cannot pass by doing nothing. Shuffle also only rearranges the songs that
have not been played yet, so switching it on mid-list does not send the listener back.

### 3.37 The button that opens a thing is the button that closes it

A listener who presses the gear a second time expects to be back where they were, not to
still be looking at Settings with nowhere obvious to go. Every control that brings something
forward is therefore its own way back:

| control | first press | second press |
| --- | --- | --- |
| the gear in the sidebar | opens Settings | closes Settings |
| Lyrics in the now playing panel | shows the lyrics | hides the panel |
| Queue in the now playing panel | shows the queue | — |
| the X in the panel | — | hides the panel |
| Escape | closes the front-most thing: modal → Settings → typing suggestions → karaoke → lyrics → mini player | |

**Minimise is proven, not assumed.** The button calls GPUI's `minimize_window()`, which on
Wayland is `xdg_toplevel.set_minimized()`; whether the compositor really takes the window
away is a fact about the machine, so it is measured rather than trusted.

**The proof** is `tools/verify-toggles.sh` (`evidence/toggles.json`), which drives the app's
own handlers through new smoke hooks — `RILLUNE_TOGGLE_SETTINGS=n`, `RILLUNE_TOGGLE_LYRICS=n`
(the same methods the buttons call), `RILLUNE_ESCAPE=n` (the same method the Escape binding
calls) and `RILLUNE_MINIMIZE` — and reads the result back from the state probe:

```
settings-none    settings=False …  active=True
settings-one     settings=True  …  active=True
settings-two     settings=False …  active=True
lyrics-none      lyricsShown=True  →  lyrics-one: False  →  lyrics-two: True
normal           active=True       minimized: active=False
lyrics-escape    lyricsShown=False
settings-escape  settings=False    settings-kept: settings=True
```

Two things make it worth something: a run with nothing pressed (`settings-none`,
`settings-kept`) so a check cannot pass because the state was already what the check wanted,
and `nothingStandsInTheWayAtTheStart`, which asserts no modal is open — an earlier version of
this proof silently measured the welcome modal being dismissed instead of Settings being
closed, and it looked like a pass. The probe now reports the modal, the panel, which half of
the panel is showing (`lyricsShown` is the panel *and* the lyrics, not the lyrics flag alone)
and the window's activation asked of the window itself rather than from the copy the app
keeps for its own drawing.

### 3.38 The bar that carries the way out

The window has no title bar, so the top bar is the chrome a listener grabs, and it is also
where the way out lives. A flex row that never gives way pushes the right-hand end off the
screen, and the first thing to fall off the end is the close button. The bar now shares its
width instead of losing it:

| piece | what it does when the window narrows |
| --- | --- |
| brand block | keeps its width down to a mark and a few letters |
| search box | shrinks to 200 px (`SEARCH_MIN`) before anything is dropped |
| the four right-hand buttons | cannot be squeezed (`flex_shrink_0`), so they stay |
| the gaps | tighten from 24 px to 12 px below 1120 px (`TOP_NAV_COMPACT_BELOW`) |

What that costs, measured by `top_nav_minimum`: **660 px** in an 800 px window — the floor —
and **756 px** at 1440 px where the gaps are at full size. The layout that gave way needed
**1336 px** with the brand block and the search box at full width, which is why the close
button disappeared at anything narrower than about 1340 px. Both numbers are in the theme
audit, the wide one deliberately included as the control: if the bar ever stops giving way,
the audit fails.

**The frame is a handle.** The app draws its own border, so eight invisible strips —
6 px (`RESIZE_GRAB`) along the edges and 22 px (`RESIZE_CORNER`) at the corners — sit inside
the window’s margin, show the resize cursor the edge deserves, and hand the press to the
compositor. Six pixels is inside the 16 px the layout leaves around the content, so the strips
never lie over a control, and thin enough not to swallow a click. Corners are painted last, so
a pointer that aims at a corner gets the corner. What is proven is that the app resizes itself,
refuses to go under the floor, and keeps the bar inside every width it allows; a pointer drag
itself cannot be driven headlessly, so that part rests on the same compositor call the proofs
exercise.

### 3.39 Three ways the app is dressed

Settings → Look → Theme offers the three looks by name, not Dark and Light. A look is colour
and shape together, so choosing one changes more than the palette:

| look | radius | row padding | list text | hairlines under rows | a column saying what a file is |
| --- | --- | --- | --- | --- | --- |
| **Rillune** | full (1×) | 10 | the title size the app normally sets (14, font scale applied) | no | no |
| **Detailed** | 0.25× | 4 px | 13 px | yes | yes |
| **Minimal** | square (0×) | 6 px | 12.5 px | no | no |

Detailed is the dense catalogue: more rows in the same window, a hairline to keep them
readable, and the codec/bitrate column. Minimal is Winamp-bred: square panels, small text,
nothing extra. Detailed draws on the light palette, so the toolkit’s own theme mode is set
to Light with it and to Dark for the other two.

A settings file written by an older version still says `Dark` or `Light`; it still colours the
app, and the picker shows the look it behaves like — Rillune for both — rather than a name
that no longer exists.

### 3.40 Settings are checked, not trusted

A settings page is easy to grow and easy to leave half wired: a control that draws itself and
changes nothing, or a number the app keeps that nobody can set. Two layers look at it.

The first reads the sources (`--verify-settings`): every control drawn on the page has to have
a handler, every slider drawn has to be listened to, and every setting the app stores has to be
written somewhere. Today: **14 controls, 14 handlers, 5 sliders, 49 stored settings**, and
**four** named as pending — a stream quality and three provider client ids that the providers
do not use yet. Naming those four is what makes the check a ratchet: anything new that nothing
can reach fails the build.

The second works the controls (`tools/verify-settings.sh`), each through the same handler a
click goes to, and reads back what the settings became:

| control | before | after | control | before | after |
| --- | --- | --- | --- | --- | --- |
| Theme | Rillune | Detailed / Minimal | Offline cache | 512 MB | 128 MB |
| Radio | Balanced | Discovery | Panel width | 340 | 520 |
| Palette | classic | Expressive | Visualizer | bars | Wave |
| Motion | off | on | Tint | off | on |
| Sidebar | open | closed | Autoplay | on | off |
| Offline | on | off | Cookies | none | Chrome |
| Source | YouTube Music | SoundCloud | | | |

A control counts as working only when its value differs from what the app started with, which
is what found that the panel widths and the cache size needed attention: the widths are words
in the page and a number in the app (340 / 420 / 520), and the cache size was a field nothing
could reach, so it became a control — 128 MB to 1 GB of streamed music kept on disk.

One plumbing note: the probe answers at the first frame **at or past** the frame it was asked
for. Frames are only drawn when something needs one, and a change like reduced motion can make
the app settle before it ever reaches the numbered frame.

### 3.41 A settings page you can finish reading

The first version of the settings page was one long stack: the Appearance tab alone held
thirteen rows, a device list grew the page by a row per output, and short settings each took a
row with nothing at the other end of it. It was complete and it was tiring.

Two rules now hold it together, and both are counted by `--verify-settings`:

- **A group holds at most six rows** (`SETTINGS_MAX_ITEMS`). The audit reads the settings page
  and counts the rows of every group; anything longer fails the build. Today: Colour 6, The
  sound you can see 4, Window and motion 2, Layout 3, Playback 5, Connections 5, Shortcuts 2,
  About 1.
- **Short settings share a row.** `pair` puts two of them side by side and lets them drop below
  one another once the card is narrower than 260 px each, so the page stops being a column of
  half-empty rows.

What that changed in practice:

| before | after |
| --- | --- |
| Appearance: 13 rows in one group | Colour (theme, accent, custom accent, palette, intensity, brightness), The sound you can see (style and three sliders), Window and motion (tint, motion) |
| Playback: a stack of one button per audio output | the outputs are chips in a row that wraps, and the card says which one sound leaves through |
| Offline mode and Keep playing on two rows | one row, side by side |
| the sidebar switch under Appearance | under Layout, beside the mode and the panel width |

The tab that the nav calls Playback is now titled Playback as well; it had been titled Sound,
which is what the equalizer modal is called.

### 3.42 The sound card, condensed

Sound Lab was the widest and tallest card in the app: six effects, each a full-width row of
name — slider — number, then ten equalizer bands below. In a 540 pixel card, a name column of
96 and a number column of 56 left the middle of every row doing all the work and the rest of
the card empty.

The effects now sit **two columns of three**. Each cell is deliberately compact: the name on
the left of a line, its value on the right of the same line, and the slider beneath at the
full width of the cell. The ten bands keep their own stage — they need the width — behind the
hairline, with the heading and the reset on the row above them, as Riff draws them. What stays
measured from Riff: the 12 px gap, the `12 × 16` padding, radius 4, the raised surface, the
name and value sizes, the 120 px stage height and the band labels. What is a deliberate
deviation: label-and-value above the slider instead of Riff's `name | slider | value` grid,
because the six rows no longer span the card.

The card is checked rather than trusted:

- the audit reads the card and fails if any of the ten band names or six effect names is not
  drawn, if the sliders it draws do not come from the app’s own list, or if the reset
  button leaves a single effect out;
- the app answers how many sliders it holds — **sixteen** — and `tools/verify-sound.sh` runs
  it three times: the card shut (control), the card open and untouched at its defaults, and
  the card open with three sliders moved. The moved run reports speed 1.4, reverb 0.35 and the
  250 Hz band at −6.0 where the untouched run reports 1.0, 0.0 and 0.0, so the values are
  known to have moved rather than to have been there already.

The DSP itself is measured elsewhere: `--verify-spectrum` feeds the engine a changed band and
reads the resulting spectrum, so the numbers above are not just stored — they reach the sound.

### 3.43 What sitting still costs

A player that repaints itself sixty times a second while nothing moves spends the
listener’s battery on nothing. The app is asked, in a smoke run, how many frames it drew
while it sat idle — from a timer rather than from the frame loop, precisely because an idle
app stops drawing and a frame hook would never get to answer.

Measured over ten idle seconds on four screens (Home, Library, Artists, the mini player),
with nobody at the desktop: **four frames each, 0.4 a second**. The count is reported rather
than treated as exact — this is a live desktop, and a window under a moving pointer redraws,
which is how a sample once came back at twenty eight. What is stable across every sample is
the cost of the parts the app controls: zero worker CPU and a fifth of a second on the main
thread per ten seconds. Every worker thread — search, home feed, artwork,
downloads, lyrics, import, preload, the tools pool, the audio output — used **zero** seconds
of CPU. The main thread used 0.21 seconds of the ten, which is the cost of waiting for the
window system and the GPU rather than of doing anything; it is a floor that app code cannot
lower, and it is roughly two percent of one core.

Finding the number also caught a flaw in the checks themselves. Every state probe answered
from the frame loop, and a window with nothing to draw stops being asked to draw — the
settings page, which settles before its third frame, simply never answered and the run hung
until its timeout. A probe now answers at a wall clock deadline as well as at the frame it
was given, and a run that asked for a probe is woken until it has answered, while a
listener’s window keeps its four frames a minute.

The numbers are re-measured by the offline gate (`tools/measure-frames.sh`), and the run
fails if idle redraws go above thirty a second — comfortably above anything the app asks for,
so it catches a repaint loop rather than a hand on the mouse — or if a worker thread starts
spinning while nothing is asked of it. A runaway redraw that creeps in later is caught by the
gate rather than noticed a year from now by someone with a flat battery.

## 4. Icon language — the second biggest gap

Measured from all 189 inline `<svg>` blocks in `app.js` / `index.html` / `welcome.html` (extracted to `reference/riff-icons.json`, 215 unique drawings):

- Riff's default icon language is **not** a font. It is inline **24×24 grid stroke SVG** — Lucide/Feather geometry: `fill="none" stroke="currentColor" stroke-width="2"` with round caps and joins. 109 of 126 stroked icons use exactly `stroke-width: 2`; the exceptions are deliberate emphasis (2.2/2.4/2.5/2.6 on toast and dialog glyphs, 3.5 on the "verified" tick).
- Rendered sizes by role: **20px** rows and player controls (47 uses), **18px** header/toolbar buttons (32), **16px** inline meta (19), **14px** dense meta and lyrics chip (18), **24px** brand/empty-state.
- Material Symbols appears only through the icon-pack setting (`data-icon-pack="material-rounded|material-filled|material-sharp"`, `data-icon-fill="1"`) — an option, not the default.
- 89 drawings are filled brand marks (YouTube, SoundCloud, Last.fm, YouTube Music) and must be kept as filled paths with their own colours, not stroked.

Two concrete errors in `src/icons.rs`: the port strokes at **1.7 instead of 2.0** (everything reads lighter and cheaper than Riff), and its 16 hand-drawn paths are approximations, e.g. its `home` is a 5-segment polyline while Riff's is a rounded-corner house with a proper door.

Fix: build the icon module from `reference/riff-icons.json` — exact path data per name (Close ×2 variants, Download, Lyrics, Search, Home, Shuffle play, Back, Favorites, Playlists, Albums, History, Settings, Refresh wave, Rename, Verified artist, Queue, Repeat, Play, Pause, Next, Previous, Volume, Equalizer/Audio presets, Block artist, Follow, Menu, plus the four brand marks), stroke 2.0 round caps, sizes 14/16/18/20. Licences are ISC (Lucide) for the stroked set. Add a test that every id the UI asks for resolves and that the stroke width is 2.0.

**Three marks in the rail were redrawn** because at 24 pixels they said the wrong thing:
`library` was a box with a line through it, which reads as a drawer, so it is now two spines
and a record; `queue` was the same three strokes as the sort mark, so it is now lines with a
play mark on the end; `history` was a plain clock, identical to the mark used for play counts,
so it is now a clock whose ring turns back on itself. The sidebar is built from names, and a
name that is not in the table draws nothing at all, so a test walks the marks the sidebar asks
for, fails if one is not drawn, and fails if two rows carry the same mark.

## 5. Screens the mockups define (structure to match)

- **Sidebar**: brand tile (rounded square, 4-bar mark) + "Rillune / by apisalam"; nav Home · Search · Library; `+ New Playlist`; playlist list; **Settings pinned to the bottom**. The current build puts Liked songs / Add track / Import folder in the nav and Settings inside the scrolling list — that is a structural mismatch, not a styling one.
- **Home**: greeting + subtitle; hero row; "Made for you" grid of square-artwork cards (4-up); "Recently played" rows with "See all".
- **Search overlay**: floating panel under the field, own input, "Search for "x"" label, rows = 44px artwork + title + `Song · Artist`, selected row tinted with accent container + play glyph.
- **Now playing (fullscreen)**: artwork top, lyrics column with active line in accent + accent bar; description text above.
- **Sound Lab**: card header with enable switch, FX rows on the left (Equalizer, Presets) + slider list (Speed, Pitch, Bandwidth, Echo, Distortion) with Reset, 10-band vertical EQ on the right with `31 62 125 250 500 1k 2k 4k 8k 16k` ticks.
- **Settings**: grouped cards, rows = label left / control right; swatch row; Light|Dark segmented; switches; selects; provider rows with logo + Connect/Configure.

## 6. Ordered work list

1. ✅ **Tokens.** `theme.rs` carries the surfaces, containers, radii, state layers, type scale and motion tokens; `palette.rs` regenerates the live Material You ramp the way `app.js` does, and `verify.rs` prints the stylesheet, the live palette and every measurement below.
2. ✅ **Icons.** `icons.rs` holds 57 drawings lifted verbatim from `reference/riff-icons.json` — stroke 2.0 round caps by default, with Riff's deliberate exceptions (1.6 transport triangles, 1.8 shuffle/repeat, 2.2 plus, 2.4 chevrons, 3.5 verified tick, filled brand marks kept filled).
3. ✅ **Shell.** 84px rail → 296px drawer, 48px nav pills, 44×560 search pill, 98px play bar at radius 28 floating 16px off three edges with the 72px lifted cover, 36px transparent controls, 48px play circle, 28px scrubber, 80px volume with a 4px track and 12px thumb, and the 340px now playing panel with its floating header pill.
4. ✅ **Lists and shelves.** One `row()` at Riff's measurements (44px thumb, 24px index column, 3px text gap, 32px hover-revealed actions) plus Home as `.sp-home`: greeting, 64px quick tiles, 180px card shelves, 22px section titles.
5. ✅ **Settings.** A scrim card over the app instead of a page in the stack: 52% wash padded 28, `min(1060,94vw) × min(750,88vh)` at radius 28, 256px nav on `surface-container-lowest` with 48px pills and a 42px search pill, pane padded `28 68 40 32`, and every row built on `.setting-item` (radius 16, 48px, `10px 16px`, taller with a hint) and `.theme-mode-toggle` (4px pill of `6px 16px` buttons, chosen at `secondary-container` weight 700). It also carries the two settings that were unreachable before — expanded sidebar, and Riff's five palette styles, which now rebuild the live palette.
6. ✅ **Search page.** Chips at Riff's measurements (32px pills, radius 16, `primary-container` when chosen) over the four shelves the same hits fold into — artist cards at 420/20/18/64, the 172px album shelf with a hidden scrollbar, matching library playlists, then the ordinary song rows 4px apart.
7. ✅ **Sound Lab.** Slider rows on `surface-container-high` at radius 4 with `12px 16px` padding and a 12px gap, names at 13 over values at 12 in `primary` right aligned in a 56px column, and the ten bands dropped below a hairline under a heading row, 120px tall with `11 × 1.1875` labels.
8. ✅ **Chrome surfaces.** The now playing panel follows Riff's clamp (260 floor, 720 ceiling, 300px of viewport kept), is selectable at 340 / 420 / 520 in Settings, and is set freely by the drag handle Riff uses for `--right-panel-width`. GPUI reserves a scroll gutter and paints nothing in it, so Riff's 5px transparent-track / 28% rounded thumb gutter is painted by hand in the six page-level gutters and left out of the cards Riff keeps clean. Riff's message droplet is ported (220–480 wide, rounded 22 along the bottom only, 28px rows, `x2` repeat badge, 2.6s or 4s of life), files dragged onto the window play, and Riff's keycap sheet stands behind Settings → Keyboard. The three media queries that govern surfaces Rillune has — panel hidden at 1020, quick tiles at two across below 900, Settings stacked below 760 — are ported as named thresholds. Riff's fullscreen karaoke overlay (`#tv-karaoke`) is ported to its measurements (§3.11): the `#0a0a0e` field, the clamped cover, title, artist, progress row and word sizes, the 45% hold-back on the rest of the song, the 44 pixel close pill and the 700 pixel stack. What still sits in the parity list is its word-by-word fill inside the active line, and the Customise-lyrics settings (base colour, scale, weight, gap, animation mode) that Riff exposes behind a button there.
9. ⏳ **Evidence.** Run Rillune and Riff at the same window size, screenshot both, and diff the geometry per screen. Weston is installed and runs Rillune as a nested session, but headless weston creates no input seat (GPUI needs one) and weston 14 answers every capture request with `unauthorized`; GNOME's shell API refuses and its portal waits for a click. `tools/shot-linux.sh` drives the portal path, and `RILLUNE_WINDOW=1600x1000` fixes the window size so two pictures line up.

