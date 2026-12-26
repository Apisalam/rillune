# Riff 0.7.6 to Rillune GPUI coverage

## Parity push, November 2026 (branch feat/riff-parity)

The reference is now the Riff 0.7.6 source. What changed, with how it is checked:

- **YouTube Music from the service itself** (`src/source/ytm/`): search with filters and
  paging, Home shelves, charts, moods, artist / record / playlist pages, radio and lyrics.
  Parsers are tested against saved answers in `tests/fixtures/ytm/`; `cargo test
  live_search -- --ignored` exercises the live service.
- **Play while downloading** (`src/stream.rs`): ranged downloads into the cache file,
  decoding on its own thread. `--verify-online` measured ready in 1.1 s cold, the next
  song in 0.2 s, a seek to 60 % mid-download, and offline replay from the same file.
- **TIDAL** (`crates/rillune-core/src/source/tidal/`, only in builds made with a client ID):
  sign-in on TIDAL's own page (PKCE), search, pages and the listener's collection, read only,
  and TIDAL's own 30-second previews in the native engine. Whole songs and encrypted streams
  are refused, nothing is kept as a file, and no plays are reported.
- **Pages and shelves**: service artists, records and playlists open as pages; search shows
  the service's own artist/album/playlist cards; Home shows Jump back in, Made for you and
  the service's shelves with no song repeated between them.
- **Three skins** (`src/app/skins.rs`): Rillune, Classic (LCD, spectrum, EQ strip,
  playlist editor, media library) and Columns (tree, column list, properties, status bar).
  `--verify-theme` checks contrast for all three.
- **Imports**: Spotify past 100 songs, Deezer, Apple Music, YouTube Music links, M3U and
  JSON files; export as M3U / JSON (`src/imports.rs`, tested).
- **Sound**: presets (built-in and saved), loudness normalisation (tested), cover-coloured
  panel and play bar.
- **Interaction**: search suggestions close on click-away; every opener closes on a second
  press (Settings, Connections, Sound Lab, the panel, the queue); dialogs and the Settings
  wash no longer let the closing press fall through; the duplicate Connections dialog is
  gone. Openers animate in and respect Reduced motion.
- **Fixes found on the way**: GPUI truncated text froze at its first width (titles drew as
  "•••") and re-measuring then panicked on multi-byte text; Windows debug builds overflowed
  the 1 MiB main stack; Spotify imports used a search prefix yt-dlp lacks; Sound Lab
  mislabelled three sliders; the suggestions close was never polled; bitrates in kbps were
  divided by a thousand; the palette was regenerated for every colour every frame.

- **End-to-end checks, late November 2026**:
  - `--verify-qualities` played one YouTube Music song at each quality setting through the
    whole engine (`evidence/stream-qualities.json`): Low is Opus at 54 kbps, Medium is AAC at
    130 kbps, and High and Max are Opus at 142 kbps. Each sounded about 1.3 s after a
    cold-cache press. Without FFmpeg, High and Max fall back to AAC.
  - `--verify-autoplay` appended a 49-song radio for a one-song queue, and the engine moved on
    to a song nobody chose (`evidence/autoplay.json`). In the app, autoplay continued from
    Dire Straits to Creedence by itself.
  - `--verify-services` found LRCLIB lyrics with every one of 60 lines word-timed
    (`evidence/services-lyrics-words.json`). Word-by-word lighting was seen in the panel and
    in fullscreen karaoke.
  - Bugs found and fixed:
    - **Shuffle**: a chosen list ignored shuffle; turning shuffle off did not restore the order.
    - **Autoplay**: it overwrote Made for you, and Home loads added songs to the queue.
    - **Shortcuts**: they stopped answering once nothing had focus.
    - **Second launch**: it started a second player.
    - **Covers**: the cover cache deleted the playing song's picture (covers are now JPEG,
      pruned least recently used first).
    - **Quality labels**: one read "VIDEO", another "4 kbps".
    - **Mini player**: it saved its own size as the window size.
    - **Spectrum**: half the bars never moved.

**Still open**: the audio trim/export
editor; independent pitch shifting; a separate always-on-top mini window; TIDAL against a
real account; the 8-hour soak and the Linux run (no WSL distribution is
installed on the build machine); packaging with the new crates.

## Earlier record (written against Riff 44.2.0)

This working native build has incomplete Riff parity. GPUI is the UI framework. No Slint, Electron, Chromium, Tauri or WebView2 appears in the active dependency tree.

- The type Rillune ships was exercised end to end. The four Inter weights are read out of their own name tables in a unit test, `evidence/fonts-resolution.json` records the width the running app measured for the same string at weights 400, 500, 600 and 700 (149.0, 151.4, 153.9, 156.3), which is what shows the text system really selects a different face per weight rather than faking one bold, and it also shows that asking for the per-weight family names ("Inter Medium" and so on) does not resolve. `RILLUNE_FONTS=<path>` writes that report. The same probe has to be run once on Windows before a release there, because the family-naming quirk above is a Linux measurement.


- **Every kind of message Riff sends.** Four marks, four colours, two clocks:
  accent for news, Riff's own green `#388e3c` when a file lands, its amber
  `#f9a825` when a drop was not audio, and its red for a failed download, which
  stays up 4 000 ms against the usual 2 600. A finished download answers with one
  in all three of its outcomes, so nothing that ends a task passes in silence.
- **The decode check builds its own recordings.** `--verify-files` took one
  argument that was both the folder of fixtures and the path of the report, so it
  wrote its JSON over the folder and died with `Is a directory`. The folder is now
  its own argument, and an empty one is filled with two generated tones, so a
  clean machine measures the same two decodes without a fixture hand-made first.
- **Karaoke is customisable, at Riff's numbers.** A panel of Riff's own shape —
  300 wide, padded 16, rounded 24, hung 64 pixels from the top, rows 14 apart,
  each row a label and its live value above the control, pill groups at radius 12
  padded 3 with 2 pixel gaps and pills padded 6 by 4 at radius 8, the chosen one
  on `primary-container` at weight 600 — carries the five knobs Riff keeps on the
  surface: size 60–160% in steps of 5, weight 400–900 in steps of 100, line
  spacing 4–40 px in steps of 1, alignment left/centre/right, and animation
  smooth/slide/fade/pop/none. They are stored in Settings, so they survive a
  restart, and a settings file written before they existed still loads. GPUI has
  no transitions, so the animation choice shows as the one thing it can express —
  how far the rest of the song is held back — at each mode's own number (0.45,
  0.35, 0.3, 0.5, 0.5). The speed slider and the font picker stay in the parity list;
  Riff's three visualizer rows are on the surface (see the karaoke bars note).
- **The lints are part of the gate.** `cargo clippy` was not installed here and
  had never been run; it is now, and `tools/verify-offline.sh` fails on any warning
  in Rillune's own source. The tree is clean: nineteen findings were fixed by the
  machine (collapsed `if`s, needless references, an `rfind` in place of
  `filter(..).next_back()` twice, four stray parentheses around a scroll handle
  that had outlived its own borrow), and three are left as deliberate choices with
  a comment each — the OKLab curve that chains `min`/`max` instead of `clamp`
  because `clamp` panics on swapped bounds, a progress division whose guard is
  written one line above it, and the audio command enum where one variant carries
  a whole list. Two tangles got named instead of repeated: `ScanReport` and
  `LyricReport`. Nothing semantic turned up — the two division sites were read by
  hand and both are guarded — but the app now compiles without a single lint, which
  is the kind of thing a shipped product should not have to be reminded of.
- **A file manager can open a song with Rillune.** The desktop entry declares the audio
  types the player reads, and the program takes what a file manager appends — a plain
  path or a `file://` link with escapes, decoded as bytes so names in other alphabets
  survive — starting the first and queueing the rest in order. A folder, a missing file
  or an unsupported recording is left out and named on the status strip
  (`1 file could not be opened.`) instead of being passed over in silence; a flag argument
  is not counted as a failure. Dropping a file on the window follows the same rule.
  `tools/verify-open-file.sh` runs the real binary with two songs (one named with a space,
  arriving as a link), a missing file and a flag, then reads the player back through a new
  state probe: two queued, `First Song` playing, both sources `Local`, the missing file
  reported, clean start — in debug and in release (`evidence/open-file.json`).
- **Settings text cannot be cut off by its own row.** A short settings row has a fixed
  height, so a label that wrapped would lose its second line: labels now take one line with
  an ellipsis, and the hint under them is given `min_w_0` so it wraps inside the row instead
  of pushing the control out of it.
- **Every control that opens something also closes it, and Escape closes what is in front.**
  The sidebar gear toggles Settings; the now playing Lyrics button hides the panel when the
  lyrics are already up; Escape walks modal → Settings → typing suggestions → karaoke →
  lyrics → mini player. Minimise is measured rather than trusted: GPUI's `minimize_window()`
  is `xdg_toplevel.set_minimized()` on Wayland, and the proof reads the window's activation
  back from the window. `tools/verify-toggles.sh` drives the buttons' own methods
  (`RILLUNE_TOGGLE_SETTINGS/LYRICS`), Escape's own method (`RILLUNE_ESCAPE`) and
  `RILLUNE_MINIMIZE`, and asserts open→closed on a second press, lyrics shown→hidden,
  Settings open→closed, and `windowActive` true normally / false minimised — with unpressed
  control runs and a check that no modal is in the way, which is what caught an earlier
  version measuring the welcome modal instead of Settings (`evidence/toggles.json`).
- **Shuffle is spread, not just shuffled.** A plain Fisher–Yates clusters, which sounds like
  the player got stuck; `model::spread` rearranges the not-yet-played part so no artist
  appears more than twice inside any stretch of five (`SPREAD_WINDOW`/`SPREAD_RUN`): piles by
  artist, each shuffled, drawn most-remaining-first with ties left to chance, artists passed
  over while the stretch is full, and a forward trade when the greedy paints itself into a
  corner. Guaranteed for a normal library (40 trials); for a library that is half one artist
  the promise is honest — never worse than it was, never more than one song over the limit.
  A control test asserts that a plain shuffle really does cluster, so the other two cannot
  pass by doing nothing.
- **Autoplay now carries on from the library, not only from a service.** `model::affinity`
  scores four signals — same artist, same record, words shared with the song being finished,
  and this listener's own play history — with the weights set per recommendation mode
  (Familiar / Balanced / Discovery, where Discovery counts play history *backwards*). Never
  offered: the current song, anything queued, anything hidden. Ties break by plays, title, id,
  so the same library always answers the same way. It acts when the queue is within two songs
  of its end, adding five at a time. Proof: `tools/verify-radio.sh` seeds a library with a
  deliberate shape and asserts both the suggestion order and that the queue really grew — 1 → 6
  songs with autoplay on, and staying at 1 with it off — plus Discovery answering differently
  and the hidden song never appearing; four unit tests cover the same rules headlessly, and the
  new `RILLUNE_PLAY=1` smoke hook drives it over music that is actually playing
  (`evidence/radio.json`).
- **What the app costs is measured, not claimed.** `tools/measure-memory.sh` runs nine
  scenarios over a 400-song library and reads resident memory from the kernel: **13 MB with
  no window at all**, ~347 MB the moment any window opens (the GPU backend — the same figure
  over Wayland, X11 and GL, and it does not shrink with a smaller window), 349 MB with 400
  songs and no pictures. The app's own largest cost was artwork: covers are now stored twice
  and rows are served a 192 pixel file (`COVER_SMALL`) instead of the 640 pixel panel file —
  **45 MB saved** on a 400-song page, measured on identical data. Both sizes count against
  the same cover budget, and an old cache without the small files keeps working. Per-frame
  environment reads (probe frame, settled flag) were moved to startup: the frame loop
  allocates nothing to ask what a smoke run wanted (`evidence/memory.json`).
- **The sidebar, its playlists, and the search box are measured.** Thirty playlists in a
  460 pixel window report that the list scrolls, two playlists in a tall window report that
  it does not (`tools/verify-sidebar.sh`, `evidence/sidebar.json`). Right-clicking a playlist
  renames or deletes it — songs stay in the collection, and a window looking at a deleted
  playlist moves to the library. The name field is set when the dialog opens (blank for new,
  current name for rename) instead of keeping the last thing typed. A search field with words
  in it carries a clear button, typing brings suggestions up before Enter (the proof finds 80
  matches already waiting), and clicking away closes the suggestions a beat late
  (`SUGGESTIONS_LINGER_MS`) so a click on one still lands. Escape now also closes the words
  panel. Artists and records turn pages of their own size (`PAGE_GROUPS` = 50, drawn whole
  rather than virtualised): 200 names took over 25 s to reach a third frame in a debug build
  where 80 took 0.7 s. Smoke timeouts were raised because a proof racing a loaded machine
  fails for the wrong reason.
- **Three looks, all applied and measured.** Settings offers **Rillune** (the main
  Material design), **Detailed** (near-neutral chrome, one blue accent, 4 px row padding,
  13 px text, corners squared, a hairline under every row — for a collection you want to see
  more of at once) and **Minimal** (almost black, one bright accent, no radius at all). A
  look carries shape as well as colour, and the toolkit's own widgets take its radius and
  text size, so a minimal window is square everywhere. The theme audit measures WCAG
  contrast per look and refuses body text under 4.5:1 or text on the accent under 3:1 —
  today 15.0/16.3/17.2 and 6.6/4.6/9.2. The detailed look also lists what each file *is* —
  codec, bitrate, rate and depth, `FLAC · 921 kbps · 44.1 kHz · 24-bit` — from fields that
  are known, never invented (`theme::technical`, tested). `tools/verify-looks.sh` runs each look at three
  window sizes plus settings and the artist list (15 runs) and the state probe reports the
  look the app is drawing, so a look only stored would fail (`evidence/looks.json`).
  An older `Dark` or `Light` setting still colours the app and shows as the look it
  behaves like.
- **Every long page scrolls, and the window moves and resizes.** The box holding the page
  body was not a column, so the height the pages asked for meant nothing and their lower
  half was cut off; the artist and album lists were missing a floor on their height. Both
  are fixed, and the state probe now reports whether the page on show can really be
  scrolled: `tools/verify-scroll.sh` runs every page in a 460-pixel window over two hundred
  songs and Home, songs, favourites, artists, albums and a playlist all scroll, while an
  empty search and a fitting list correctly say they do not (`evidence/scrolling.json`).
  That probe also caught the artists page asking whether its *songs* were empty before
  drawing groups — which was always true, so the page had shown a polite nothing. The wide
  empty stretch of the top bar drags the window (`start_window_move`), and
  `tools/verify-window-control.sh` measures resizing: 1000×700 to 1200×820, to 1600×1000,
  a request for 700×420 refused at the 800×540 floor, back to 900×600
  (`evidence/window-control.json`). Checks that count a seeded catalogue now run with
  `RILLUNE_OFFLINE`, because Home caches what it finds online into the library.
- **The bottom of the sidebar stops cutting words off.** Settings, Add music and Import
  folder share a 296 pixel drawer, and each button asked for the whole width, so the last
  one was cut at the edge and its label had nowhere to go. They now share the row with a
  floor of zero and truncate what does not fit, and the two import actions carry shorter
  words in the drawer — the icons and the pickers they open are unchanged.
- **An artist or an album opens as its songs.** Pressing a name in the artist or album
  list opens that group as a page of songs — title as the heading, the same rows with the
  same right-click menu, and the library's sort applied inside it. **Play** and **Shuffle**
  take every song that artist has rather than the part on screen; in the library pressing
  Play still means the page. Songs come from `group_page` and `count_group`, so a group of
  three thousand opens a page at a time, and a blocked song is neither listed nor counted
  nor played through its artist. The strip says `30 songs by Kai` or
  `600 songs on Record 0 · showing 501–600`. `tools/verify-paging.sh` opens an artist (30
  of 30), an album (100 of 100) and a record of 600 paging 500 then 100, checking the page
  kind and the name the running app resolved, debug and release (`evidence/paging.json`).
- **Artists and records are listed over the whole collection.** Listing them by grouping
  whatever page of songs was in memory meant a 1,200-song catalogue with 1,200 artists
  showed only the artists found in the first 500 songs, and **Play 3 songs** played only
  the part of an artist on screen. The database groups them now — `Store::groups`,
  `count_groups`, and `group_songs` for the songs of one group when its button is pressed —
  so a group page reads no songs until one is asked for and an artist plays whole.
  Playlists are read a page at a time as well (`playlist_page`, `count_playlist`) and say
  `1,312 songs in this playlist · showing 501–1000`. Blocked songs are excluded from the
  grouping, the counts and the songs. `tools/verify-paging.sh` seeds 1,200 songs over 40
  artists (answered as 40 and 12) and 1,200 songs each with its own artist (500 artists of
  1,200, last page 200), plus a playlist of 1,200 paging 500 then 200, in debug and release
  (`evidence/paging.json`).
- **A long list is reachable and says how long it is.** Lists are read in pages of 500
  from one constant instead of a literal repeated across files, and the strip under them
  names what is on show — `1,312 tracks indexed · showing 501–1000` for the library,
  `700 liked songs · showing 501–700` for favourites. Favourites used to be read a page at a
  time with page controls drawn only on the library, so past 500 liked songs the rest was
  unreachable. The total comes from `Store::count_kind`, running the same filters as the
  list, so a count cannot disagree with what the list reads; blocked songs are in neither.
  Controls disappear when one page holds everything, and an offset past the end is an empty
  page rather than a crash. `tools/verify-paging.sh` seeds 1,200 songs with 700 liked and
  reads the running app back: 500 of 1,200, 500, the last 200, favourites 500 of 700 with a
  partial 200, offset 5,000 giving zero rows cleanly, in debug and release.
  `tools/verify-rows.sh` now asserts the 200 rows it actually drew — it had been passing
  while drawing an empty list, because the smoke hooks that name a page never loaded it,
  which was a flaw in its own right and is fixed (`evidence/paging.json`,
  `evidence/rows-drawn.json`).
- **A right click on a song answers it.** Riff's native track menu, ported for the items
  Rillune can actually do: Like/Unlike, Play next, Add to the queue, Add to a playlist or
  Remove from here, Block this song, Track details — by place, in Riff's order, with the
  items it offers and Rillune cannot do (sidebar pins, share link, rename, banner) left out
  entirely rather than greyed out. A queue row drops Block, because blocking hides a song
  from searches while it keeps playing. The words follow the app's own buttons (*Like*, not
  Riff's *Favorite*). Blocking itself was already honoured by every list in the library but
  had no way to set it, so the flag was a door with no handle. The item list is a pure
  function of place and state, tested for all five places; `tools/verify-rows.sh` seeds two
  hundred songs into the store as the importer leaves them and opens the library, its narrow
  form, favourites and a forty song queue — clean in debug and release
  (`evidence/rows-drawn.json`). Two hundred rows carrying menus idle at 0.24–0.36 CPU
  seconds per six second window in release against 0.23 for the panel and its bars, so the
  menu costs nothing until it opens.
- **The sound can be drawn two ways.** `riff_viz_style` is honoured: `bars` (28 bars,
  Riff's start) and `wave`, Riff's connected liquid wave, drawn as a column every three
  pixels — 200 of them across 600 — whose heights come from the bars read through
  monotone cubic interpolation with Fritsch–Carlson tangents, so the curve passes through
  every bar and never leaves the pair it stands between and cannot invent a peak the sound
  never made. `swift`, the radial shape around the record, waits for a canvas and draws
  bars while chosen. A unit test checks a flat strip, a steady climb and one tall bar among
  quiet ones; `--verify-spectrum` repeats it against a real tone — 200 columns, shortest at
  the 4 pixel floor, tallest 52.8, widest step between columns **3.95 against 25.54 for the
  bars**, six times gentler. `tools/measure-idle.sh` runs karaoke twice, bars and wave:
  median CPU **0.23 s either way**, reported difference **0.000 s**, so two hundred divs cost
  the same as twenty eight (`evidence/spectrum-check.json`, `evidence/idle-cost.json`). The
  choice is a segmented control in settings and is kept between sessions.
- **The library opens in the order it was left in.** All six orders Riff's sort menu
  offers, on the two lists Riff offers a sort on: title, artist and album case-insensitive
  with case-insensitive second keys — the artist sort used to put `Gamma` before `alpha`
  inside one artist because a bare SQLite key compares bytes and capitals sit below
  lowercase letters — plus date added both ways, taken from the file's own date, and manual
  order, the order the collection was built in. Under 1040 pixels the control names the
  orders `Newest`, `Oldest` and `Own`, the way Riff hides the words of its menu. A unit
  test reads back the exact order for all six from a store with mixed case and different
  file dates; `--verify-sort` repeats it against a real database file, reopens it and
  insists the order is still there, and is the ninth step of the offline gate;
  `tools/verify-sort-memory.sh` seeds a settings row as a finished session leaves it, starts
  the app asking nothing, and the state probe reports `Added (newest)` as the order the
  running list uses, in debug and in release (`evidence/sort-order.json`,
  `evidence/sort-memory.json`).
- **It opens where it was left.** The window's rectangle is kept in settings and used at
  startup: the same size and place when they still fit, the working floor of 800 × 540
  when the last session was the mini player, folded into today's screen with a 60 pixel
  margin when the remembered size has outgrown it, centred when the remembered position no
  longer touches a screen (a monitor that went away) or when the compositor reports no
  position at all, which is what Wayland does. It is written half a second after the window
  stops moving — a timer, not a frame count, because an idle window is not repainted and a
  frame count would never fire — and a maximised or full screen window gives up the size it
  would return to. `tools/verify-window-memory.sh` runs it twice in a private data
  directory: the first run opens at 1100 × 700 and remembers, the second is asked for
  nothing and the frame probe reports **1100 × 700**, in debug and in release
  (`evidence/window-memory.json`). An older settings file still loads with nothing
  remembered.
- **The pointer is answered everywhere.** Riff has 241 `:hover` rules; Rillune had hover
  on 21 places out of 117 click sites. The mini player had none at all, and the row wash
  was switched off whenever reduced motion was on — so with motion reduced the main list
  looked inert. Hover sites are now 31: the mini player's four round controls take the
  same 8% `on-surface` wash as a play-bar control, home and search cards step up a surface
  level, karaoke's close and customise circles brighten to `rgba(255,255,255,0.3)`
  (`KARAOKE_CLOSE_HOVER`, from `.tv-karaoke-close:hover`) and an unpicked karaoke pill goes
  from 70% of the ink to full ink with no background, as `.tvk-pill-btn:hover` reads. The
  row wash no longer depends on motion — reduced motion takes animation out, not feedback.
  A row also plays the song when its words are clicked, the widest natural target, with the
  action buttons left outside that target so liking a track can never also start it.
- **It installs, and it opens like an app.** `rillune --install-desktop` writes the
  menu entry and seven icon sizes into the user's own directories, no root needed, and
  `tools/install-linux.sh` puts a release binary in `~/.local/bin` and registers it;
  `rillune --uninstall-desktop` takes the entry and eight icons back out.
  `tools/verify-desktop.sh` proves the whole chain instead of asserting it: install into
  a temporary data directory, start through `gtk-launch` — the same call a shell makes
  from a menu entry — and check that a frame was drawn (1440 × 920) with
  `Terminal=false` and `StartupWMClass=rillune` in the entry
  (`evidence/desktop-launch.json`). For everyone on a machine, `tools/package-linux.sh`
  builds `dist/rillune_0.2.0_amd64.deb` with the version from `Cargo.toml`, the
  architecture from `dpkg`, the libraries `ldd` actually shows as dependencies, and the
  same menu entry, which `desktop-file-validate` accepts inside the finished package.
  Windows gets `packaging/Rillune.iss` (Inno Setup 6) driven by
  `tools/package-windows.ps1`: per-user install without an administrator prompt, Start
  Menu entry, the icon and version compiled into the executable through `windows.rc`,
  and `%LOCALAPPDATA%\Rillune-GPUI` left in place by an uninstall. The mark itself — the
  accent squircle carrying the note glyph from `icons.rs` — is drawn once by
  `tools/make-icons.py` into an SVG, PNGs from 16 to 256 and a seven-entry `.ico`, and
  `--verify-package` now decodes every entry in that container rather than trusting the
  generator; it also re-runs the install and uninstall in a temporary tree and checks
  `windows.rc`'s version against `Cargo.toml`. 115 unit tests pass and the offline gate
  is eight steps (`package exit=0`).
- **Failure is described in words about the song, not about syscalls.** A local song
  whose file has gone used to be answered with `No such file or directory (os error 2)`
  — and with a promise to "prepare" a file that can never arrive. Now the player answers
  `Vanished is no longer where Rillune last found it.`, or that the file is there but
  Rillune is not allowed to read it, and a file that is genuinely unreadable keeps its
  real reason because a decoder's complaint is worth reading. `--verify-audio` indexes a
  recording, deletes its file, chooses it and fails the run unless the settled status
  names the song and never starts with "Preparing"; the exact sentence is recorded in
  `evidence/audio-smoke.json` under `missingFileWords`.
- **A bad day for the data does not end the app.** Three ways Rillune used to die are
  closed. A catalogue that cannot be read at all used to panic at startup with no
  explanation; now the unreadable file is left byte for byte where it is, a fresh
  library opens beside it as `library-fresh.sqlite`, and the status line says what
  happened and names the old path — and if not even a new file can be opened, the
  session runs from memory instead of refusing to start. Missing or broken audio
  devices were already non-fatal (the device is opened only when a song is asked for,
  and the failure comes back as a message), and the `as_ref().unwrap()` that followed it
  is gone. And every shared read — the audio thread, the worker, the tool probe, the
  app — now takes its lock with `unwrap_or_else(|poisoned| poisoned.into_inner())`, so a
  panic in one handler cannot leave the player unable to read its own state ever again.
  `tools/verify-library.sh` proves the first: it writes a file that is not a database,
  starts the app with the frame probe, and reports a drawn frame (1440 × 920), an
  unchanged checksum on the wreck and the fallback file beside it, in both builds
  (`evidence/library-recovery.json`). A test poisons the player's state lock on purpose
  and then reads the state, sends a command and asks for the analyser — all answer
  (`a_poisoned_lock_still_answers_the_player`), and 111 unit tests pass.
- **A song can be filed away and taken back out.** Riff's row plus button
  ("Add to playlist") opens Riff's dialog at Riff's measures — a card of
  `min(440px, 100vw − 32px)`, the song in a preview padded 8 × 12 with its artwork at
  40, the playlists under it in a column that stops at 300, entries 56 tall at radius
  14 with a 44 cover, "N tracks" under the name, and outline pills for "New playlist"
  and "Cancel". The picker reads names and counts in one SQLite pass
  (`json_array_length`), and unlike Riff — whose already-added check is hardwired off
  while its CSS exists — it dims a playlist that already holds the song and shows the
  tick. Writing goes through `add_to_playlist` (store the song, refuse a duplicate,
  keep Riff's 5,000 ceiling) and `remove_from_playlist` (every copy at once, reporting
  whether anything changed so a second press changes nothing). The whole sequence runs
  against a real store in `--verify-audio` and reports `playlistEditing`; playlist rows
  also carry a remove button, and the chrome audit now proves a row keeps 120 pixels of
  words at the 800 floor with the drawer open and all four action buttons present.
- **Nothing in the window stands on anything else.** GPUI has no grid, no
  `min-width: 0` and no overflow to hide a mistake, so every surface is measured in the
  open and asserted: the rail holds its own buttons (76 inside 84), the expanded drawer
  (296) is narrower than the width at which the panel leaves (1020), the chrome row at
  1021 leaves the main column 597 — over Riff's 300 keep — and cards fit inside its
  padding at every width up to 2560, a message (480) fits inside the 800 floor, the
  settings card at its stacking width holds 625 of row against the 308 the stacked nav
  needs, and the mini card at 380 × 160 keeps 200 of its 356 inner width for the words
  after artwork and three buttons. The settings list carries a compile-time check so the
  nav row can never be measured against the wrong number of categories. All of it runs
  in `--verify-theme` and fails the build; the numbers land in `evidence/audit-theme.json`
  under `chromeFit`.
- **The play bar cannot collide with itself.** Its three columns do not fit at the
  narrow end: artwork column 196 (padding 14, art 72, gap 14, 96 for a title worth
  reading), middle `clamp(340px, 40vw, 580px)`, right 340 with the volume slider up and
  204 without. Riff solves it with a grid that lets the title collapse and hides
  `.playbar-right .volume-control-group` when the row runs out; Rillune keeps the
  artwork whole and does the same arithmetic openly — the slider leaves the row below
  940 and comes back at 940, and the middle gives way (never under 280) before anything
  overlaps. Measured by `--verify-theme` and recorded in `evidence/audit-theme.json`
  under `playbarFit`: 800 → slider away, middle 336 with exactly 336 of room; 900 → away, 360; 940 →
  back, 340; 1020 → 408; 1440 → 576; 1920 → 580 clamped. The build fails if any width
  overflows or the scrubber drops under its floor. Mute stays reachable because M does
  it at every width.
- **The theme has knobs, and they are the ones Riff ships.** Look now carries
  Intensity (`riff_theme_intensity`, 85) and Brightness (`riff_theme_brightness`, 20) at
  Riff's shape — 0 to 100 in steps of 1, the value written with a percent sign, the hint
  words *Gray · Soft · Vivid* and *Dark · Default · Bright* under the track — plus the
  "Apply intensity to background" switch that Riff keeps off. They are not decoration:
  the palette engine multiplies every derived saturation by the intensity, goes
  monochrome under 8%, moves the whole surface ladder with brightness
  (dark `B(v) = clamp(round(v × (0.35 + br × 0.95)), 0, 24)`, light
  `LB(v) = clamp(round(v + (br − 0.5) × 24), 0, 100)`), and tints the surfaces when the
  switch is on. The palette is rebuilt as a slider moves, so the app follows the drag.
  A settings file written before the knobs existed still opens, with Riff's numbers
  filled in. `--verify-theme` now reports them (`evidence/audit-theme.json` → `knobs`):
  intensity 0 paints the accent `#FFFFFF` against `#9F99E6` at 100, brightness moves the
  panel from `#0D0D0D` to `#2B2B2B`, the tint switch moves it to `#0E0D17` — and every
  one of the seven swatches is checked for readable text in both modes, the weakest
  measured at 3.66:1 with the check failing the build under 3:1.
- **The mini player is actually mini.** GPUI fixes a window's minimum when the window
  is created, and Rillune asked for Riff's working floor of 800 × 540 there — which
  meant that pressing P on a desktop clamped Riff's 380 × 160 card back to a normal
  window with mini chrome squeezed into it. The window is now created at the mini
  floor of 280 × 115 and the 800 × 540 floor is held by the app on any frame that
  falls below it, with a 400 ms pause so it never fights a drag in progress. One rule,
  `mini_size`, sizes the card for both of its states, so entering it and turning the
  words on go the same way. `tools/measure-windows.sh` writes what the third frame is
  really holding into `evidence/window-sizes.json`: 1440 × 900 stays itself, mini
  becomes 380 × 160, mini with lyrics 380 × 360 (Riff lifts the height to 360 when the
  words are on), a 700 × 620 window is lifted to 800 × 620, and a window created at
  400 × 300 is put back to 800 × 540 — five cases, the same in debug and release.
- **The now playing panel breathes.** Riff's visualizer is not a karaoke-only thing:
  its default position (`riff_bar_viz_pos` = `behind`) puts it behind the now playing
  panel at 22% opacity, as 26 measured bands mirrored into 52 accent bars with 2
  pixel gaps, heights `3 + pow(byte/255, 1.25) * (panel − 6)` and a 55% blend with
  the previous frame. Rillune draws the same, and `tools/measure-idle.sh` proves it is
  nearly free — three untouched eight-second runs of each case in the release build,
  reported as medians: 0.80 s of CPU with the panel and its bars up, 0.71 s with the
  panel hidden, 0.80 s in karaoke, the runs spreading by 0.07–0.08 s. The whole moving
  spectrum is therefore about a tenth of a second of CPU per eight idle seconds — of the
  order of 1% of a core, and inside the noise of the measurement — and the loop
  that feeds it stops when no surface is showing bars (`evidence/idle-cost.json`).
- **The bars answer to Riff's three sliders, and to a paused song.**
  "Playbar visualizer opacity" (5–85, start 22), "…sensitivity" (20–250, start 100) and
  "…smoothness" (0–90 in fives, start 55) are settings in the Appearance card, drawn from
  Riff's own rows, and the drawing keeps Riff's two different clamps — the sliders
  constrain what can be chosen, while the drawer holds whatever a settings file already
  holds to `Math.min(3, …)` and `Math.min(0.95, …)`, so a stored 1000 becomes 0.95 and
  not ten. The panel canvas is cleared unless a song is actually playing, which fixes the
  flat line Rillune used to leave behind when paused; the karaoke strip distinguishes the
  two kinds of quiet the way Riff does — silence while playing pulls each bar 15% toward
  its floor, a pause multiplies it by 0.88 a frame while the strip's opacity falls as
  `(1 − f/35)`, so the bars sink away in about a second rather than freezing. The
  defaults, ranges, clamps and the paused rule are asserted and recorded in
  `evidence/audit-theme.json` under `panelVisualizer`, and `RILLUNE_VIZ=opacity:sens:smooth`
  drives them in a smoke run.
- **The karaoke bars answer to three switches, as Riff leaves them.**
  `riff_tvk_visualizer` (on), `riff_tvk_visualizer_lyrics` (on) and
  `riff_tvk_visualizer_opacity` (85) are stored in Settings and shown on the karaoke
  surface as two pill pairs and a range, matching Riff's classes: bars are up when they
  are switched on and either there are no words or the second switch is on, and the
  opacity is clamped to `10…100` percent — a strip that cannot be seen is a bug, not a
  setting. `--verify-theme` records the defaults, the ruler (0.10 / 0.85 / 1.0) and the
  truth table in `evidence/audit-theme.json` under `karaokeVisualizer`. Riff's fourth
  karaoke knob, `riff_tvk_bg_blur` (22 px, 0–60, off under 2), is still unported because
  GPUI has no backdrop blur.
- **Bars that answer to the sound.** The karaoke surface now carries Riff's 28
  bars, measured from its own code: a strip `clamp(52px, 8.5vh, 84px)` pinned to the
  bottom at 85% opacity, gaps `max(3, min(6, round(w/115)))`, widths
  `max(4, floor((w − gaps) / 28))`, radius `min(w/2, 3)`, heights
  `4 + pow(byte/255, 1.3) * 0.78 * (strip − 6)`, and an idle pull of 15% toward the
  floor each frame so a paused song sinks rather than freezes. Because Rillune has
  no Web Audio graph, the analyser is written here: the effects chain passes every
  sample it sends to the device through a 128 sample Hann windowed transform and
  publishes bytes about forty times a second, and a new `--verify-spectrum` check
  decodes a recorded 440 Hz tone and proves the band it lands in — band 1 at
  −36.3 dB, two bands away quiet — so the bars are known to be listening to audio
  and not to a guess. It is the seventh step of `tools/verify-offline.sh`.
- **A build worth shipping, and the numbers behind it.** The release profile now
  compiles as one code generation unit with thin link time optimisation across the
  dependency graph, keeps symbols but drops debug information so a panic on someone
  else's machine still names the function. `RILLUNE_STARTUP=<report>` writes how
  long the process took to build its first frame, and `tools/measure-startup.sh`
  runs it three times per build against a private data folder: **189 ms median to
  the first frame in the release build** (176.7 fastest) against 294 ms in debug,
  at 53.8 MB against 772 MB — `evidence/startup.json`. The release binary then ran
  the whole matrix clean: home, mini with lyrics, the karaoke customise panel, a
  twelve row queue, an empty library, settings with the shortcut sheet and a
  message, and audio output, plus `--verify-theme`, `--verify-lyrics`,
  `--verify-files` and the font probe, which measures Inter at four distinct
  weights rather than one synthesised one.
- **Empty pages speak.** Riff answers an empty list with a `.empty-hint` line and
  a different sentence for each view — library, search, favourites, playlist and a
  default. Rillune had a blank rectangle. The wording is Riff's word for word, held
  in one function with a test, and drawn in `on-surface-variant` at 14 × scale in
  the middle of the space the rows would have had; the library, queue, favourites,
  history, artists and albums pages all start clean on a fresh data folder.
- **Playback queue.** The page is Riff's now — heading, measured *Clear queue*
  outline pill (`surface-container-high`, radius 10, 40 tall, padded 8 × 20, words
  at 14 × scale and weight 500), and rows that can be picked up and dropped on
  another row the way Riff's `enableTrackSort` does it, with the dragged row
  riding along as its own number in a small pill. Clearing now keeps shuffle and
  repeat instead of silently switching them off with the list, stops the audio
  along with the row that was playing, and says so. Two smoke hooks,
  `RILLUNE_PAGE` and `RILLUNE_QUEUE`, open a page and a queue from a cold start;
  the queue page starts clean at nine rows in a 1440 x 900 window, empty at
  800 x 540, and with forty rows at 760 x 600.
- **Mini player (P).** Riff shrinks its own window rather than opening another
  one: minimum 280 x 115, size 380 x 160, and 320 x 240 / 360 tall with mini
  lyrics on. Rillune does the same with P, drawing Riff's `body.mini` card —
  artwork `clamp(48px, 24vmin, 136px)` at radius 12 with 4px of margin, title
  `clamp(13px, 3.6vmin, 20px)` at weight 600, artist at 70%, a 6 pixel row of
  controls at `clamp(32px, 8.5vmin, 46px)` with the play mark at
  `clamp(40px, 11vmin, 64px)`, an 18 pixel scrubber row and a scrolling lyric row
  whose button turns accent while it is on — every size resolved from the shorter
  window edge. Karaoke and mini now exclude each other, and Escape leaves either
  one; a latent bug went with them, where Escape un-fullscreened an OS window that
  F no longer fullscreened. GPUI cannot change a minimum size after a window is
  created and has no always-on-top, so the card is sized by what the window
  manager allows rather than by Riff's 280 x 115, and that is on the record.
- **Karaoke colours the words, not just the line.** The line being sung is split
  by its own word stamps: words behind the singer at full white, the word being
  sung in the accent at weight 600, the words ahead at 38% (Riff's unsung half of
  its gradient, `--tvk-fg 38%`), parenthetical phrases at 0.72em and 60% until
  reached and 90% after, all on Riff's 4px word gap. `--verify-lyrics` writes a
  stamped file and reads it back — 3 lines, 2 of them stamped, 6 words, in order —
  so the path is measured rather than assumed. The data reality is recorded too:
  LRCLIB answers with 60 synchronised lines and **no** word timings, so a streamed
  song paints whole lines and only a stamped file lights the sweep. Riff solves
  that with a manual *Sync lyrics* editor on this surface, which Rillune lacks.
- **Fullscreen karaoke (F).** Riff's `#tv-karaoke` surface is ported to its
  measurements: `#0a0a0e` base, white words, a cover clamped between 200 and 420
  with a 28 pixel corner, a title clamped 20–30 at weight 700, an artist line at
  75%, a control row at 8 pixel gaps, a progress row clamped 220–400 and 36 tall,
  words clamped `clamp(1.8rem, 3.2vw, 2.8rem)` at weight 700 with 1.5 leading and
  capped at 900 wide, the rest of the song held at 45%, and a 44 pixel close pill
  28 pixels in from the corner. It stacks into a column at Riff's 700 pixel query
  and takes the smaller cover, title, artist and word sizes with it. The clamps
  are functions in `theme.rs`, pinned by a test and reported by `--verify-theme`.
  GPUI cannot blur or transform, so inactive lines are held back by opacity only,
  and karaoke shows seven lines around the one being sung rather than Riff's
  absolutely positioned stack. The play bar stands down while it is open, since
  both would otherwise carry the same seek control.
## Exercised

- In-player YouTube search and playback through yt-dlp. Sixteen results, clock movement, next-track playback and pause during loading passed in `evidence/final-youtube.json`, and passed again in `evidence/online-owned-tools.json` using the tool Rillune downloaded itself.
- Pause/resume, seek, crossfade overlap, enabled DSP, stop and playlist restoration passed in `evidence/final-audio.json`.
- WAV, FLAC, MP3, M4A, AAC, OGG and Opus passed in `evidence/formats-fixed.json`. Earlier failures are retained. A valid AAC tag read failed in Lofty, so unreadable metadata now falls back to filenames and unknown properties. FFmpeg handles decoder fallback.
- SoundCloud search returned 16 tracks and Spotify import returned 50 exposed titles. See `evidence/services-checked.json`. SoundCloud audio and Spotify recording matching are unverified.
- First-run tool setup exercised for real: `evidence/tools-setup-download.json` records Rillune downloading yt-dlp into its own bin folder with an installed SHA-256 equal to the published checksum, and `evidence/tools-setup.json` records yt-dlp 2026.10.26 and FFmpeg 9.0.1 reporting their versions.
- Download engine exercised for real through `--verify-download`: `evidence/download-flow.json` records two jobs queued in order on the download thread, a finished file found and indexed into the library, a second job reporting its own reason without cancelling the first, the yt-dlp command line Rillune would run including the YouTube player clients, the search fallback for a refused source, retryable-error decisions, and stray half-file removal that keeps the finished file. A network fetch of an actual streamed track is still unrun.
- Twenty-six Release regression tests cover queue identity across mutations, repeat, latest-request cancellation, preservation of likes, literal search escaping, persistence, EQ coefficient validity, timed/enhanced LRC, pause at EOF, published checksum parsing, CPU-arch asset selection, resumed tool downloads and bin-folder tool resolution. Download coverage adds Windows-safe file naming, the six formats and four qualities Riff offers, the exact yt-dlp command line, the search fallback for a refused source, duplicate suppression, chosen-folder creation, the default Downloads fallback and stray-file sweeping. Appearance coverage pins Riff's dark and light colour tokens, its seven named accent swatches, the 44.2 default accent and the fallback for a saved colour that cannot be read.
- The colour system was checked against Riff's own stylesheet through `--verify-theme`: `evidence/theme-tokens.json` records the dark surfaces `#121214`/`#1E1F22`/`#28292C`/`#333438`, foreground `#E6E6E8`, muted `#CAC4D0`, border `#49454F`, danger `#F2B8B5`, the light page `#FAFAFC` with text `#1D1B20`, the seven accent swatches (Purple, Blue, Teal, Green, Amber, Red, Pink), the 44.2 default accent `#5247D1`, Riff's shape steps and the 40/64/84/96 pixel layout sizes.
- Computer control exercised first start, live search without Enter, clicking a YouTube result, clock movement, Sound Lab opening/closing, settings, Go Back from the restart dialog, and entering/leaving fullscreen lyrics.
- Actual screenshots are `evidence/live-search.png` and `evidence/sound-lab.png`. Misaligned search and overflowing covers discovered during inspection were fixed. A live capture of the Home view after the motion pass is `evidence/motion-home.png`. Synthetic input sent from the shell never reached the window, so still frames of individual dialogs, of the fullscreen artwork halo and of Classic/Studio remain UNRUN. Injected input was retried three ways for this pass (`mouse_event`, `keybd_event`, and `SendInput` after `AttachThreadInput` plus `SetForegroundWindow` and `SetFocus` reported success): screenshots before and after showed no change inside the window in every case, so the app's own screens must be clicked by a person to be certified.

- A smoke run can be pointed at surfaces that are otherwise only reached by clicking: `RILLUNE_SEEK="a query"` opens the search page with the query already typed, and `RILLUNE_SOUND=1` opens Sound Lab. `RILLUNE_WINDOW=1600x1000` fixes the starting window size.

- The tools are found the way Linux and macOS install them: by the name this platform uses (`yt-dlp`, not `yt-dlp.exe`) and on `PATH` after Rillune's own bin folder, and a candidate only counts when the machine can run it — a file without the executable bit is passed over rather than started and failing with "Permission denied". `evidence/tools-network.json` records `--verify-tools` passing on Linux against `/usr/bin/yt-dlp` 2026.03.17 and `/usr/bin/ffmpeg` 8.0.1, and a test pins the release asset names each platform publishes (`yt-dlp_linux`, `ffmpeg-master-latest-linux64-gpl.tar.xz`) against trimmed copies of the published checksum files.
- The catalogue no longer lives in `/tmp`. `store::data_dir` follows the XDG data home on Linux (`~/.local/share/Rillune-GPUI`) and application support on macOS while Windows keeps LOCALAPPDATA, and a test refuses a data home under the temporary directory, because a library that disappears at reboot is not a library.
- The YouTube Music shelf asks yt-dlp for `ytsearch16` and keeps the Music label and `music.youtube.com` links. Measured against the installed tool: `ytmsearch16:` and `ymsearch4:` both answer "Unsupported url scheme" while `ytsearch` and `scsearch` work; `ytmsearch` is a youtube-dl name that yt-dlp never had.
- A stream was proven end to end with the real tools and a real output device through the new `--verify-stream`: `evidence/stream-soundcloud.json` records 16 search results, the first playing with its clock advancing, the next taking over, and the same recording replaying from cache with the internet switched off. `tools/verify-network.sh` runs the four checks that need the internet.
- YouTube media refuses this particular network: the signed media URL answers 403 to yt-dlp, to ffmpeg and to a plain `curl`, whatever the player client (`default,android_vr`, `android`, `tv`, `web_safari`, `ios`, `tv_simply`), the format, HLS instead of DASH, or IPv4 versus IPv6. `evidence/online-music.json` keeps the refusal. Rillune now says what happened and what usually clears it instead of printing the tool's line, and Settings → Connections offers a browser sign-in that adds `--cookies-from-browser` to every tool call.

- Dropping files on the window plays them: every path the library accepts goes into the queue in the order it arrived and the first starts at once. `dropped_tracks` is tested against a real folder holding an untagged mp3, a jpg, a directory named `album.flac` and a missing `.flac`, and only the mp3 is taken. Wayland, X11 and macOS all deliver a platform file drop as the same event, but no synthetic drop can be sent from the shell here, so the drag itself still needs a person.
- Riff's message droplet was ported to its measured geometry — centred on the top edge, 220–480 wide, rounded 22 along the bottom only on `surface-container-highest`, 28-high rows 10 apart, an 18px mark tinted by kind, 13.5px/500 text, a `x2` badge for a repeated message, four rows at most, 2600ms of life or 4000ms for bad news. The numbers are pinned in a test and reported by `--verify-theme`; the repeat and overflow rules are tested through `push_toast`, and `RILLUNE_TOAST="…"` draws one in a smoke run. It is drawn last in the window, over the play bar, the settings scrim and any modal, which is what Riff's `z-index: 99999 !important` on the container means; Rillune had it under them, so a message raised while a card was open would have been washed out by the scrim. GPUI has no keyframes, so the spring-in and the 18px radial fillets that join the card to the window edge are the two things Rillune cannot do.

- The keyboard sheet was ported from Riff's `#shortcuts-modal`: 440px card, 8px rows at 15.44px, keycaps 40px tall and 40 wide (72 for Space, Ctrl, Shift and Escape) with radius 9, a plate inset 2/2/6 with radius 7 and a 22% hairline along its top, labels at a flat 13px in weight 600, and `+`/`/` marks 6px apart. `chips` turns each entry of Riff's map into the caps the sheet draws — arrows shown as arrows, Escape as `Esc` — and is tested against `Ctrl + Right`, `Space`, `Escape` and `M`, with a test that every listed shortcut yields at least one cap. The numbers are pinned in `theme.rs` and reported by `--verify-theme`; `RILLUNE_KEYS=1` draws the sheet in a smoke run. What Rillune cannot do is the pressed key (the plate slides down under a real finger), the plate gradient, the 6px backdrop blur and the scale-in.

- Riff's scroll gutter was ported where Riff shows one and left invisible where Riff hides it: 5px wide, fully rounded, `on-surface` at 28%, over a transparent track, in the six page-level gutters (Home, grouped library, queue, lyrics, search results, sidebar playlists) and not in the settings card or any dialog. GPUI reserves a gutter but paints nothing in it, so the bar is drawn from the scroll handle; `theme::thumb` is tested for a region that fits (no bar), three positions of a 300px viewport over 900px of content, offsets past either end, and a viewport too short for a proportional thumb to be hittable. The bar is always visible rather than appearing only on hover or motion, and whether it tracks a fast wheel smoothly still needs a person's eye.

- The catalogue is fast enough to notice, measured rather than asserted: two thousand records go through `ingest_all` in one transaction in **39 ms** on this machine against **52 ms** written one at a time, the first page of five hundred comes back in **3 ms**, and a substring search across the same two thousand in under **1 ms**. The batch path is what the app uses now for a playlist import, the Home shelf and cover lookups, and the numbers are printed by the test that guards them (a 700 ms ceiling on the import, 250 ms on the first page). SQLite already runs in WAL mode with indexes on title and artist, which is why the single-record path is not catastrophic here; on a spinning or networked disk the difference between the two paths is much wider than this NVMe shows.

- Riff's responsive rules were ported for the surfaces Rillune has, at their measured thresholds: the now playing panel disappears at `max-width: 1020px` (Rillune had guessed 1180 and was hiding it in a range where Riff shows it), the Home quick tiles drop from three across to two at 900 with the third alone on a second row at half the width, and Settings stacks below 760. `panel_shown`, `quick_tile_columns` and `settings_stacked` are tested at the boundary in both directions, because a CSS `max-width: Npx` query takes effect at N and not below it, The window is now floored at Riff's own 800 × 540 rather than the 960 × 620 Rillune had guessed at, which is what makes the 900-pixel tile rule reachable at all, and a test holds the invariant that the floor must sit below those thresholds so the responsive rules cannot rot into dead code. The app was smoke-run at 900x700, 1021x760, 1440x900, 1920x1080, 800x540 and a clamped 640x400 with nothing written to the log at any size. At 760 the Settings card stacks: the 256px nav becomes a left-aligned row of pills that scrolls sideways with its gutter hidden, each pill `flex: none` padded `0 16.625px` (Riff's `calc(14px * font-scale)`), the search pill fixed at 220px so it does not swallow the row, and the words hidden on every pill but the chosen one, which is exactly what Riff's `.settings-nav-btn span { display: none }` and `.active span { display: inline }` do. The app was started at 700x620, 760x700 and 1440x900 with Settings open and nothing was written to the log at any of them.

## Implemented with limited coverage

- Read-only folder scanning, incremental updates, path deduplication, cancellation and indexed browsing. Large libraries, filesystem errors, junction edge cases and long cancellation are untested.
- Library, likes, history, sorting, virtual lists, artist and album grouping. Grouping currently covers the loaded page.
- Playlist creation, rename, delete and queue restoration. Deleting app-owned entries preserves source audio.
- Familiar/Balanced/Discovery change the candidate pool or query. Autoplay appends after manual entries and filters duplicate IDs and blocked artists. Recommendation quality and extended playback are untested.
- Preloading and file-based offline playback. Crossfade requires prepared audio. Sample-accurate gapless output is open.
- Device selection and refresh. Unplug/reconnect and driver-loss recovery are untested. Output uses shared mode.
- Native reverb, echo, distortion and 10-band EQ. Sound parity with Riff's Tone effects is untested. Independent pitch shifting is open.
- LRC, enhanced LRC, plain text, overrides, cache, offsets, sidebar and fullscreen. Word timing requires supplied data. The live LRCLIB sample was insufficient, so online lyric coverage is inconclusive.
- One Windows media controller sends commands to the audio owner. Hardware media-key delivery is untested.
- Themes, arbitrary accent color, first-start customization and restart-only modes. Dark and light now use Riff's Material 3 tokens, the Settings appearance row offers Riff's seven named accent swatches with the saved colour named beside them, and a saved colour that cannot be parsed falls back to Riff's `#5247D1`. Track rows use Riff's 16 pixel gap and 18 pixel side padding, and the header uses Riff's 64 pixel height with Riff's back and forward controls at the left of the search field, which sits right-aligned at 420 pixels; the two history buttons disable themselves when there is nowhere to go, and pressing Enter in search now goes through the same history-aware navigation as the sidebar, whose list offers Home, Search, Library, Liked songs and Recently played above a playlist section that shows its count beside the heading and carries a New playlist button. A side-by-side pixel comparison with the Electron app, and Riff's theme intensity and brightness sliders, are still open. Modern was inspected. Classic/Studio need further layout validation. Studio has an inspector and lacks a complete panel editor.
- First-run tool setup matching Riff: a Required tools modal plus a settings row, GitHub asset names chosen by CPU architecture, SHA-256 verification against the published sums, five resume-aware download attempts with a curl fallback, WinGet fallback, Rillune's own bin folder, and Riff's tool lookup order (custom path, environment override, bin, legacy Riff bin, exe folder, WinGet Links, scoop, Chocolatey, WinGet Packages scan, PATH). Unit tested, and the real first-run download, checksum check and playback through the downloaded tool passed on this machine.
- Downloading streamed tracks: Riff's six formats and four qualities, the user's Downloads folder or a chosen one, a Download button on streamed rows and the track sheet, a sheet with format and quality chips, Cancel, live status text and a Settings folder picker. Files are named `Artist - Title.ext`, tags and artwork are embedded, the finished file is indexed into the library, and a track already on disk is never fetched twice. Cancelling mid-fetch, several downloads at once shown as a progress list, and the FFmpeg artwork fallback when the embedded thumbnail is missing are untested.
- Motion now runs on GPUI's own animation elements in `src/app/anim.rs`, driven by the render loop rather than a timer, so a finished one-shot animation stops requesting frames. Riff's durations and cubic-bezier feel are matched through GPUI's quint ease-out. Implemented: a view change rises 14 pixels and fades in over 350 ms, keyed to a visit counter so returning to a page animates again; a track row takes Riff's container colour on hover and its container-high colour while playing, and its action buttons fade in on hover the way Riff's `.track-row-actions` do, staying pinned for liked and playing rows; the playing row shows Riff's four 2.5 by 14 pixel bars, each cycling on its own 0.55 to 0.85 second beat; Home cards lift 3 pixels and pick up a shadow; loading cards breathe instead of sitting flat; the dialog panel rises into place behind a 200 ms scrim; and the fullscreen artwork sits inside a slow breathing accent halo. The Settings Motion switch turns all of it off and the layout is then identical. Measured on this machine with the release build: about 1 percent of one core idle and 2.8 percent while playing with the animated playing indicator on. Only the Home view was inspected by eye; per-dialog and per-mode motion, animation behaviour under rapid navigation and reduced-motion rendering remain to be eyeballed.
- Riff's keyboard map now works in Rillune, in `src/app/keys.rs`: Space play or pause, Ctrl+Right and Ctrl+Left skip, Shift+Right and Shift+Left jump five seconds, Ctrl+Up and Ctrl+Down move the volume by five points, M mutes and remembers the level it cleared, H shuffles, R walks repeat through off, all and one, L shows or hides the Now playing panel, F opens the fullscreen lyrics (Riff uses F for karaoke, which Rillune has no equivalent of yet), Ctrl+K puts the caret in the search box, and Escape closes whatever panel is in front. The keys are GPUI key bindings registered once for the application and connected to the player by one action listener on the window's root element; hanging them on the view while it was still being built crashed GPUI, so they live on the root element instead. Because a binding carries no key context, a text field keeps its own letters and only falls through to the player when nothing else wants the keystroke, and a modal swallows every shortcut except Escape, exactly as Riff's shortcut handler does. Each shortcut writes one short line in the status strip so the effect is visible without watching the transport, and Settings lists all fourteen keys under a Keyboard section. The parts that can go wrong were pulled out into small functions and unit tested here: the volume step clamps at both ends, mute restores the level it cleared and settles on a middle when nothing was remembered, seeking wraps at the ends of a track and refuses a track of unknown length, the panel key opens then closes, repeat cycles through three modes, and every bound key is listed exactly once. `evidence/keys-tests.txt` holds the run; the release build now passes 32 unit tests. Physical key presses on the running window remain UNRUN, because injected keystrokes never reached the app.
- Skeleton loading cards and finite popover animation. Inactive redraw suppression is implemented. Minimized playback verification is pending.

- The default search shelf is now Riff's Music catalogue (`ytmsearch`, links on `music.youtube.com`), with plain YouTube kept as the fallback shelf and as a choice in Settings. Riff links every YouTube song id to `music.youtube.com` as well. Only the plain YouTube shelf has been exercised end to end against the network so far.

- Riff's fullscreen lyric mode (`#tv-karaoke`) is not ported: a fixed full-bleed overlay on `--tvk-base` with a blurred ambient background, a vignette, a title at `clamp(20px, 2.4vw, 30px)` and word-by-word highlighting that paints each syllable as the clock passes it. Rillune's `F` key still just makes the window fullscreen and keeps the side panel.

- **Three looks, chosen in Settings**: Rillune, Detailed (a dense catalogue with a codec
  column and hairlines) and Minimal (square panels, small type). The look sets radius,
  row padding, text size and columns as well as the palette; an older settings file saying
  `Dark`/`Light` still colours the app. `--verify-theme` and `RILLUNE_LOOK` cover all three.
- **The top bar keeps its buttons at every width**: the search box shrinks to 200 px, the
  brand block gives way, the four right-hand buttons cannot be squeezed and the gaps tighten
  below 1120 px. It needs 660 px in an 800 px window where the old layout needed 1336 px,
  which is what had been pushing the close button off the screen (`evidence/frame.json`).
- **The frame is grabbable**: 6 px strips along the edges and 22 px at the corners, inside
  the layout margin, with the cursor each edge deserves, handing the press to the
  compositor (`start_window_resize`) the same way a title bar would.
- **Settings are audited twice**: `--verify-settings` pairs every drawn control with a
  handler and every stored setting with a writer (14 controls, 14 handlers, 5 sliders, 49
  settings, 4 named as waiting on providers), and `tools/verify-settings.sh` works each
  control through the real handler and reads back what changed (`evidence/settings-work.json`:
  theme, palette, look, radio, cache size, panel width, visualizer, motion, tint, sidebar,
  autoplay, offline, cookies, source). It found the panel width control and the offline cache
  size, which is now a control: 128 MB to 1 GB of streamed music kept on disk.

- **The settings page is grouped so it can be read**: no group holds more than six rows and
  the audit counts them (`--verify-settings` reports every group), short settings share a row,
  audio outputs are chips in a wrapping row instead of a stack, and the Playback tab is titled
  what the navigation calls it. `evidence/settings-audit.json` carries the counts.

- **Sidebar marks checked, three redrawn**: library is spines and a record, queue carries a
  play mark, history is a clock that turns back. A test fails if the sidebar asks for a mark
  that is not drawn or if two rows carry the same one.

- **Sound Lab is condensed and checked**: six effects in two columns (name and value on one
  line, slider under) above the ten-band stage. The audit fails if a band or effect is not
  drawn, if the card’s sliders do not come from the app’s list, or if the reset
  leaves an effect out; `tools/verify-sound.sh` opens the card, moves three sliders and reads
  them back — speed 1.4, reverb 0.35, 250 Hz at −6.0 — against a control run that leaves them
  at 1.0, 0.0 and 0.0 (`evidence/sound-card.json`). Deviation: Riff lays each row as
  `name | slider | value`; Rillune puts the name and value on one line with the slider under
  them, since the rows no longer span the card.

- **Proofs wake themselves**: a state probe answers at a deadline as well as at a frame
  number, because an app with nothing to draw stops drawing — a run that settled early
  (the settings page) hung until its timeout, and three proofs were failing for a flaw in
  the check rather than in the app. Two checks that needed the desktop to hand over focus
  now measure the window’s size and the app’s request to minimise instead; whether the
  compositor hid the window stays something a listener sees.
- **Sitting still is measured, not assumed**: over ten idle seconds the app drew **four
  frames** on each of Home, Library, Artists and the mini player (0.4 a second), every worker
  thread used **zero** CPU, and the main thread used 0.21 of those ten seconds — the wait for
  the window system and the GPU, which is app code’s floor. `tools/measure-frames.sh`
  re-runs it in the gate and fails if idle redraws pass thirty a second or a worker starts
  spinning (`evidence/frames.json`). The frame count is reported rather than exact: a window
  under a moving pointer redraws on a live desktop, so the ceiling is set to catch a repaint
  loop, not a hand on the mouse.

## Open parity and provider work

- YouTube/Google login, cookie connection, account recommendations and subscription sync. Riff's `default,android_vr` YouTube player clients are now requested, which cleared the HTTP 403 refusal seen before; cookie-backed age-restricted tracks remain open.
- Authenticated SoundCloud, Spotify and TIDAL integration. Connections exposes public sources and provider setup requirements.
- TIDAL lossless playback and authenticated quality selection. Approved playback integration and account credentials were unavailable. Spotify Web API does not provide full native audio.
- Full playlist pagination, private imports, local M3U import/export, progressive audio and offline management.
- Custom artwork editor, source album browsing, artist biographies, richer Home feeds, advanced radio, Studio panel customization and dockable Classic windows.
- Riff plugins, visualizers, translations, trim editor, presets, sharing, Last.fm, Discord, miniplayer/tray and updater/installer.
- Exclusive use of an audio device (WASAPI exclusive mode on Windows). On Linux
  PipeWire/PulseAudio mix every player, and taking a device for oneself is not offered for
  playback, so there is nothing to hold there; the device itself is already selectable.
- WASAPI Exclusive/bit-perfect output and measured sound parity.

- No frame of Rillune has been captured. GNOME's shell screenshot API refuses unsandboxed callers, its portal waits for a person to click Allow, and Weston (installed) runs Rillune happily as a nested session but answers its own capture requests with `unauthorized`. `tools/shot-linux.sh` drives the portal for the one-click path, and `RILLUNE_WINDOW=1600x1000` fixes the window size so two pictures can be lined up.

- YouTube playback on Linux is still unproven on this machine: its network is refused by YouTube with 403 on the media URL, which no yt-dlp setting here changes. The identical search, fetch, decode, play, next and offline-replay chain is proven through SoundCloud instead, and YouTube itself was proven earlier on Windows (`evidence/final-youtube.json`).

## Validation limits

Release builds used the in-workspace Rust 1.100.0 stable MSVC toolchain with Visual Studio 2022 Build Tools 14.44 and Windows SDK 10.0.26100. The normal dependency tree contains GPUI, Rodio, SQLite and Souvlaki, with no active webview dependency. proc-macro-error2 2.0.1 emits an upstream future Rust compatibility warning.

Long soaks, every device/provider/menu, keyboard accessibility, crash recovery, a full security audit and controlled Electron resource comparisons remain **UNRUN**. No memory, CPU, GPU or feature-equivalent performance gain is claimed. Replacing the working Riff/Electron app remains **NO-GO** while parity and reliability work is open.
