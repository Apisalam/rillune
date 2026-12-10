# vendor/gpui — why this exists

`gpui 0.2.2`, unchanged except for the fixes below: two in `src/elements/text.rs` and one in
`src/platform/windows/direct_write.rs`.

## Also: moving the window on a Mac

`src/platform/mac/window.rs`: the view says `mouseDownCanMoveWindow` NO, so that a press at the top of the
window (a slider in a bar there) does not move it, and `start_window_move` moves it with
`performWindowDragWithEvent:` where the app asks for it, as on Windows and Linux.

## The bug

A text element measures itself through `request_measured_layout`. When the text
does not wrap (`whitespace_nowrap`, which `truncate()` sets), the measured size is
cached after the first measurement and reused for every later one, whatever width
the layout offers the second time. If that first measurement happens while the
width is still small, the text is truncated to a bare "…" and stays that way:
Rillune's page titles and search section headings rendered as "•••".

## The patch

`TextLayoutInner` also remembers the width the text was truncated to, and the
cached size is reused only when the truncation width is the same. A truncated text
is re-measured when its box changes width; nothing else changes.

Remove this directory and the `[patch.crates-io]` entry once an upstream gpui
release contains the equivalent fix.

## A second fix the first one exposed

`truncate_line` shortens the text's runs in place so they match the shortened text.
The measure closure owned one copy of the runs, so a second measurement started from
runs already cut for the first; for a wider box the runs then ended inside a
multi-byte character (`đ`) and DirectWrite panicked on the slice. Each measurement now
truncates a fresh copy of the element's runs.

## Right-to-left text on Windows

`src/platform/windows/direct_write.rs` turns DirectWrite's glyph runs into GPUI's
shaped glyphs. It placed every glyph left to right from the pen, and ignored the run's
bidi level. DirectWrite hands a right-to-left run (Arabic, Hebrew, Persian) over in
reading order and expects the pen to move leftwards from the run's right edge, so the
words came out mirrored: each letter correctly joined, the letters themselves in the
wrong order. Lyrics in those languages, and translations into them, were unreadable.

A run with an odd bidi level now places its glyphs back from its right edge. A
left-to-right run is placed exactly as before.

Wrapping is not changed. `compute_wrap_boundaries` still measures a line in reading
order from glyph positions, and `is_word_char` does not count Arabic or Hebrew letters
as word characters, so a right-to-left line that wraps can break inside a word. Rillune
sets right-to-left lyrics one word per element (`right_to_left` in
`src/app/library_view.rs`), which only ever asks this code to draw a single run.

## A frame clock that sleeps (Windows)

`src/platform/windows/platform.rs` ran a vsync thread that invalidated every window
sixty times a second for as long as the app was open. Each tick woke the main thread,
which then found nothing to draw. That alone kept an idle window at about two percent
of a core (1.4 % on the main thread, 0.6 % on the vsync thread).

The thread now ticks only while frames are wanted, and for 250 ms after. `wake_frames`
(a no-op on the other platforms, which already draw on demand) is called when a view is
invalidated, when the window is marked dirty, and when a callback is queued for the next
frame. Otherwise the thread sleeps, waking every 500 ms to check for a lost graphics
device. Idle CPU went from about 2 % of a core to 0 %, with memory unchanged.
`RILLUNE_VSYNC_ALWAYS=1` restores the old clock, for comparing or as an escape hatch.

## Only the image formats GPUI names (`Cargo.toml`)

Upstream takes `image` with its default features, which builds decoders for EXR,
AVIF, DDS, HDR, QOI, TGA and more. GPUI's own `ImageFormat` only names PNG, JPEG,
GIF, BMP, TIFF, WebP and SVG (SVG goes through resvg), so `image` is built with
just those, which keeps the program smaller.

## gpui-component, vendored beside it (`vendor/gpui-component`)

The text input called `cx.notify()` on its own state every time it painted, and
`update_scroll_offset` notified even when nothing scrolled. GPUI keeps a notification
sent during a paint for the next frame, so a window showing a text field redrew it, and
the whole view holding it, on every frame drawn for any reason. With the lyrics layer
drawing 30 frames a second, the player redrew 30 times a second with it (10-18 % of a
core). The input now notifies only when its bounds, cursor, selection, scroll size or
scroll offset changed. Remove the `[patch.crates-io]` entry when upstream does the same.

## fontconfig linked, not loaded at runtime (`Cargo.toml`, Linux)

Upstream builds font-kit with `source-fontconfig-dlopen`, which turns on the
`dlopen` feature of `yeslogic-fontconfig-sys`. Slint's text stack (`fontique`)
calls fontconfig's functions directly, and Cargo merges the two settings into one,
so with `dlopen` on, fontique no longer finds the functions and the Linux build
fails. font-kit uses `source-fontconfig` here instead: fontconfig is linked like
any other system library (every Linux desktop has it; building needs
`libfontconfig-dev`).

## A window floor that can change (Windows)

`Window::set_min_size` changes the smallest size a window may be dragged to. Upstream
fixes it when the window is created, so a window with a mini player had to be created
at the mini player's floor and could be shrunk until nothing fitted. Elsewhere the
call does nothing.

## The manifest (`resources/windows/gpui.manifest.xml`)

It is Rillune's: run as whoever starts it, long paths, and Windows' segment heap, which
gives back what is freed. With the old heap the window held on to up to 75 MB for 29 MB
in use; with this one it stays at 42.

- `src/platform/mac/window.rs`: a traffic light position left of the window hides the three
  buttons, for apps that draw their own.
- `src/platform/linux/x11/client.rs`: a window may have its own frame without a compositor.
