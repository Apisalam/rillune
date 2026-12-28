//! Rillune's icon set: the exact 24×24 drawings Riff 0.7.0 writes into its own
//! `<svg>` elements. Riff draws its icons as inline Lucide/Feather geometry —
//! `fill="none" stroke="currentColor" stroke-width="2"` with round caps and
//! joins — and only falls back to Material Symbols behind the optional icon
//! pack, so this file mirrors the inline geometry glyph for glyph, including the
//! places Riff thins the stroke: 1.6 on the transport triangles, 1.8 on repeat
//! and shuffle in the play bar, 2.2 on the plus, 3.5 on the verified check.
//!
//! GPUI rasterises an SVG into an alpha mask and tints it a single colour, so
//! the `#ffffff` below is only a placeholder: what survives from the file is the
//! geometry and the stroke weight, which is why the weights are pinned here.

use gpui::{AssetSource, SharedString};
use std::borrow::Cow;

/// How a glyph is painted.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Paint {
    /// `fill="none"`, outline only.
    Line,
    /// `fill="currentColor"`, no stroke.
    Solid,
    /// Filled and stroked, which is how Riff fattens the transport triangles.
    Filled,
}

/// `(name, paint, stroke width, inner markup)` in Riff's 24×24 viewBox.
const ICONS: &[(&str, Paint, &str, &str)] = &[
    (
        "lock",
        Paint::Line,
        "2",
        r#"<rect x="5" y="11" width="14" height="9.5" rx="2.5"/><path d="M8 11V8a4 4 0 0 1 8 0v3"/>"#,
    ),
    (
        "devices",
        Paint::Line,
        "2",
        r#"<rect x="3" y="5" width="12" height="10" rx="2"/><path d="M6 19h6"/><rect x="15.5" y="9" width="5.5" height="10.5" rx="1.6"/><circle cx="18.2" cy="15.6" r="1.1"/>"#,
    ),
    (
        "computer",
        Paint::Line,
        "2",
        r#"<rect x="3" y="4.5" width="18" height="12" rx="2"/><path d="M8.5 20h7M12 16.5V20"/>"#,
    ),
    (
        "bluetooth",
        Paint::Line,
        "2",
        r#"<path d="m7 7.5 10 9-5 4.5V3l5 4.5-10 9"/>"#,
    ),
    (
        "tv",
        Paint::Line,
        "2",
        r#"<rect x="3" y="5" width="18" height="12" rx="2"/><path d="M8 20.5h8"/>"#,
    ),
    (
        "speaker",
        Paint::Line,
        "2",
        r#"<rect x="6" y="3" width="12" height="18" rx="2.5"/><circle cx="12" cy="14.5" r="3.2"/><circle cx="12" cy="7.2" r="1"/>"#,
    ),
    (
        "server",
        Paint::Line,
        "2",
        r#"<rect x="3.5" y="4" width="17" height="7" rx="2"/><rect x="3.5" y="13" width="17" height="7" rx="2"/><path d="M7.5 7.5h.01M7.5 16.5h.01M11 7.5h.01M11 16.5h.01"/>"#,
    ),
    // Rillune's own additions, drawn on the same 24 grid with the same stroke.
    (
        "pin",
        Paint::Solid,
        "2",
        r#"<path d="M14.5 2.6a1 1 0 0 1 1.4 0l5.5 5.5a1 1 0 0 1 0 1.4l-1.2 1.2a1 1 0 0 1-1.1.2l-1.3-.5-3.4 3.4.4 3.3a1 1 0 0 1-.3.8l-1 1a1 1 0 0 1-1.4 0L8.4 15.2 4.7 19a1 1 0 0 1-1.4-1.4L7 13.8 3.3 10.1a1 1 0 0 1 0-1.4l1-1a1 1 0 0 1 .8-.3l3.3.4 3.4-3.4-.5-1.3a1 1 0 0 1 .2-1.1z"/>"#,
    ),
    (
        "downloaded",
        Paint::Solid,
        "2",
        r#"<path d="M12 1.5a10.5 10.5 0 1 0 0 21 10.5 10.5 0 0 0 0-21zm1 5.5v6.6l2.3-2.3a1 1 0 1 1 1.4 1.4l-4 4a1 1 0 0 1-1.4 0l-4-4a1 1 0 1 1 1.4-1.4l2.3 2.3V7a1 1 0 1 1 2 0z"/>"#,
    ),
    (
        "grid",
        Paint::Line,
        "2",
        r#"<rect x="3" y="3" width="7" height="7" rx="1.5"/><rect x="14" y="3" width="7" height="7" rx="1.5"/><rect x="3" y="14" width="7" height="7" rx="1.5"/><rect x="14" y="14" width="7" height="7" rx="1.5"/>"#,
    ),
    (
        "artist",
        Paint::Line,
        "2",
        r#"<circle cx="12" cy="8" r="4"/><path d="M4 21a8 8 0 0 1 16 0"/>"#,
    ),
    (
        "stats",
        Paint::Line,
        "2",
        r#"<line x1="5" y1="20" x2="5" y2="13"/><line x1="12" y1="20" x2="12" y2="5"/><line x1="19" y1="20" x2="19" y2="10"/>"#,
    ),
    (
        "columns",
        Paint::Line,
        "2",
        r#"<rect x="3" y="4" width="18" height="16" rx="2"/><line x1="9" y1="4" x2="9" y2="20"/><line x1="15" y1="4" x2="15" y2="20"/>"#,
    ),
    (
        "image",
        Paint::Line,
        "2",
        r#"<rect x="3" y="3" width="18" height="18" rx="2"/><circle cx="8.5" cy="8.5" r="1.5"/><polyline points="21 15 16 10 5 21"/>"#,
    ),
    (
        "filter",
        Paint::Line,
        "2",
        r#"<polygon points="22 3 2 3 10 12.46 10 19 14 21 14 12.46 22 3"/>"#,
    ),
    (
        "info",
        Paint::Line,
        "2",
        r#"<circle cx="12" cy="12" r="10"/><line x1="12" y1="16" x2="12" y2="12"/><line x1="12" y1="8" x2="12.01" y2="8"/>"#,
    ),
    (
        "sun",
        Paint::Line,
        "2",
        r#"<circle cx="12" cy="12" r="4"/><path d="M12 2v2M12 20v2M4.9 4.9l1.4 1.4M17.7 17.7l1.4 1.4M2 12h2M20 12h2M4.9 19.1l1.4-1.4M17.7 6.3l1.4-1.4"/>"#,
    ),
    (
        "palette",
        Paint::Line,
        "2",
        r#"<path d="M12 22a10 10 0 1 1 10-10c0 2.8-2.2 4-4 4h-2.2a1.8 1.8 0 0 0-1.3 3.1A1.8 1.8 0 0 1 12 22z"/><circle cx="7.5" cy="11" r="1.2"/><circle cx="10.5" cy="7" r="1.2"/><circle cx="15.5" cy="7.5" r="1.2"/>"#,
    ),
    (
        "keyboard",
        Paint::Line,
        "2",
        r#"<rect x="2" y="5" width="20" height="14" rx="2"/><path d="M6 9h.01M10 9h.01M14 9h.01M18 9h.01M6 13h.01M18 13h.01M8 16h8"/>"#,
    ),
    (
        "layout",
        Paint::Line,
        "2",
        r#"<rect x="3" y="3" width="18" height="18" rx="2"/><line x1="9" y1="3" x2="9" y2="21"/><line x1="9" y1="15" x2="21" y2="15"/>"#,
    ),
    (
        "link",
        Paint::Line,
        "2",
        r#"<path d="M10 13a5 5 0 0 0 7.5.5l3-3a5 5 0 0 0-7-7l-1.7 1.7"/><path d="M14 11a5 5 0 0 0-7.5-.5l-3 3a5 5 0 0 0 7 7l1.7-1.7"/>"#,
    ),
    (
        "moon",
        Paint::Line,
        "2",
        r#"<path d="M21 12.8A9 9 0 1 1 11.2 3a7 7 0 0 0 9.8 9.8z"/>"#,
    ),
    // Rail and window chrome. The Home glyph is the solid house Riff uses for
    // its compact bars; Riff's main rail shows its own app logo instead, and
    // Rillune shows its own mark in that slot.
    (
        "home",
        Paint::Solid,
        "2",
        r#"<path d="M4,19V10Q4,9.52 4.21,9.1Q4.43,8.67 4.8,8.4l6-4.5Q11.33,3.5 12,3.5t1.2,0.4l6,4.5q0.38,0.28 0.59,0.7Q20,9.52 20,10v9q0,0.82-0.59,1.41T18,21H15q-0.42,0-0.71-0.29Q14,20.43 14,20V15q0-0.43-0.29-0.71T13,14H11q-0.42,0-0.71,0.29T10,15v5q0,0.43-0.29,0.71T9,21H6q-0.82,0-1.41-0.59T4,19Z"/>"#,
    ),
    // The four marks Riff writes into its message droplet. Their stroke weights
    // come straight from app.js: 2.2 on the info circle, 2.6 on the rest.
    (
        "toast-info",
        Paint::Line,
        "2.2",
        r#"<circle cx="12" cy="12" r="10"/><line x1="12" y1="16" x2="12" y2="12"/><line x1="12" y1="8" x2="12.01" y2="8"/>"#,
    ),
    (
        "toast-error",
        Paint::Line,
        "2.6",
        r#"<line x1="12" y1="5" x2="12" y2="14"/><line x1="12" y1="19" x2="12.01" y2="19"/>"#,
    ),
    (
        "toast-warning",
        Paint::Line,
        "2.6",
        r#"<path d="M10.29 3.86L1.82 18a2 2 0 0 0 1.71 3h16.94a2 2 0 0 0 1.71-3L13.71 3.86a2 2 0 0 0-3.42 0z"/><line x1="12" y1="9" x2="12" y2="13"/><line x1="12" y1="17" x2="12.01" y2="17"/>"#,
    ),
    (
        "toast-success",
        Paint::Line,
        "2.6",
        r#"<polyline points="5 12.5 10 17.5 19 7.5"/>"#,
    ),
    (
        "search",
        Paint::Line,
        "2",
        r#"<circle cx="11" cy="11" r="7"/><line x1="21" y1="21" x2="16.5" y2="16.5"/>"#,
    ),
    (
        "search-library",
        Paint::Line,
        "2",
        r#"<circle cx="11" cy="11" r="7"/><line x1="21" y1="21" x2="16.5" y2="16.5"/>"#,
    ),
    (
        "library",
        Paint::Line,
        "2",
        // A stack of records with a note on the front sleeve: a collection of music,
        // which a drawer or a pair of spines never quite said.
        r##"<rect x="3" y="7.5" width="13.5" height="13.5" rx="2.5"/><path d="M7 4.5h11a2.5 2.5 0 0 1 2.5 2.5v11"/><circle cx="8.6" cy="16.6" r="1.9"/><path d="M10.5 16.6V11.2l3.2-0.9"/>"##,
    ),
    (
        "albums",
        Paint::Line,
        "2",
        r#"<circle cx="12" cy="12" r="10"/><circle cx="12" cy="12" r="3"/>"#,
    ),
    (
        "files",
        Paint::Line,
        "2",
        r#"<path d="M22 19a2 2 0 0 1-2 2H4a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2h5l2 3h9a2 2 0 0 1 2 2z"/>"#,
    ),
    (
        // A speech bubble with two lines in it: the words of the song.
        "words",
        Paint::Line,
        "2",
        r#"<path d="M20 4H4a1.5 1.5 0 0 0-1.5 1.5v10A1.5 1.5 0 0 0 4 17h3v3.5L11.5 17H20a1.5 1.5 0 0 0 1.5-1.5v-10A1.5 1.5 0 0 0 20 4Z"/><path d="M7 8.8h10"/><path d="M7 12.4h6"/>"#,
    ),
    (
        "clock",
        Paint::Line,
        "2",
        r#"<circle cx="12" cy="12" r="9"/><path d="M12 7v5.3l3.4 2"/>"#,
    ),
    (
        // Three lines, the middle one short: the sidebar folding away.
        "sidebar-lines",
        Paint::Line,
        "2",
        r#"<path d="M4 6h16"/><path d="M4 12h10"/><path d="M4 18h16"/>"#,
    ),
    (
        "split-right",
        Paint::Line,
        "2",
        r#"<rect x="3" y="4" width="18" height="16" rx="2"/><path d="M12 4v16"/>"#,
    ),
    (
        "split-down",
        Paint::Line,
        "2",
        r#"<rect x="3" y="4" width="18" height="16" rx="2"/><path d="M3 12h18"/>"#,
    ),
    (
        "history",
        Paint::Line,
        "2",
        // A clock whose ring turns back on itself. The plain clock stays with `plays`,
        // which is what it means there; here the listener is looking at what already ran.
        r#"<path d="M12 7.5V12l3.2 1.9"/><path d="M3.6 12a8.4 8.4 0 1 0 2.7-6.2"/><path d="M3.2 3.4v4.6h4.6"/>"#,
    ),
    (
        "queue",
        Paint::Line,
        "2",
        // Lines with a play mark, so the queue is not the same three strokes as the
        // sort and playlist marks.
        r##"<path d="M4 6.5h13"/><path d="M4 12h13"/><path d="M4 17.5h7"/><path d="M15.8 14.2l5.8 3.3-5.8 3.3Z" fill="#ffffff" stroke="none"/>"##,
    ),
    (
        "now-playing",
        Paint::Line,
        "2",
        r##"<path d="M15 6H3"/><path d="M15 12H3"/><path d="M11 18H3"/><polygon points="17 14 22 17 17 20 17 14" fill="#ffffff" stroke="none"/>"##,
    ),
    (
        "playlists",
        Paint::Line,
        "2",
        r#"<path d="M21 15V6M18.5 18a2.5 2.5 0 1 0 0-5 2.5 2.5 0 0 0 0 5ZM12 12H3M16 6H3M12 18H3"/>"#,
    ),
    (
        "settings",
        Paint::Line,
        "2",
        r#"<path d="M12 15a3 3 0 1 0 0-6 3 3 0 0 0 0 6Z"/><path d="M19.4 15a1.65 1.65 0 0 0 .33 1.82l.06.06a2 2 0 0 1-2.83 2.83l-.06-.06a1.65 1.65 0 0 0-1.82-.33 1.65 1.65 0 0 0-1 1.51V21a2 2 0 0 1-4 0v-.09A1.65 1.65 0 0 0 9 19.4a1.65 1.65 0 0 0-1.82.33l-.06.06a2 2 0 0 1-2.83-2.83l.06-.06A1.65 1.65 0 0 0 4.68 15a1.65 1.65 0 0 0-1.51-1H3a2 2 0 0 1 0-4h.09A1.65 1.65 0 0 0 4.6 9a1.65 1.65 0 0 0-.33-1.82l-.06-.06a2 2 0 0 1 2.83-2.83l.06.06A1.65 1.65 0 0 0 9 4.68a1.65 1.65 0 0 0 1-1.51V3a2 2 0 0 1 4 0v.09a1.65 1.65 0 0 0 1 1.51 1.65 1.65 0 0 0 1.82-.33l.06-.06a2 2 0 0 1 2.83 2.83l-.06.06A1.65 1.65 0 0 0 19.4 9a1.65 1.65 0 0 0 1.51 1H21a2 2 0 0 1 0 4h-.09a1.65 1.65 0 0 0-1.51 1Z"/>"#,
    ),
    // Creating and managing playlists.
    (
        "new-playlist",
        Paint::Line,
        "2",
        r#"<path d="M16 6H3"/><path d="M11 12H3"/><path d="M11 18H3"/><path d="M18 10v8"/><path d="M14 14h8"/>"#,
    ),
    // The tick Riff draws on a playlist that already holds the song, at its own
    // stroke weight of 2.5.
    (
        "check",
        Paint::Line,
        "2.5",
        r#"<polyline points="20 6 9 17 4 12"/>"#,
    ),
    (
        "add",
        Paint::Line,
        "2.2",
        r#"<line x1="12" y1="5" x2="12" y2="19"/><line x1="5" y1="12" x2="19" y2="12"/>"#,
    ),
    (
        "import",
        Paint::Line,
        "2",
        r#"<path d="M21 15v4a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2v-4"/><polyline points="7 10 12 15 17 10"/><line x1="12" y1="15" x2="12" y2="3"/>"#,
    ),
    (
        "rename",
        Paint::Line,
        "2",
        r#"<path d="M12 20h9"/><path d="M16.5 3.5a2.121 2.121 0 0 1 3 3L7 19l-4 1 1-4L16.5 3.5z"/>"#,
    ),
    (
        "delete",
        Paint::Line,
        "2",
        r#"<polyline points="3 6 5 6 21 6"/><path d="M19 6v14a2 2 0 0 1-2 2H7a2 2 0 0 1-2-2V6m3 0V4a2 2 0 0 1 2-2h4a2 2 0 0 1 2 2v2"/>"#,
    ),
    (
        "remove-from-library",
        Paint::Line,
        "2",
        r#"<polyline points="3 6 5 6 21 6"/><path d="M19 6v14a2 2 0 0 1-2 2H7a2 2 0 0 1-2-2V6m3 0V4a2 2 0 0 1 2-2h4a2 2 0 0 1 2 2v2"/><line x1="10" y1="11" x2="10" y2="17"/><line x1="14" y1="11" x2="14" y2="17"/>"#,
    ),
    (
        "trash",
        Paint::Solid,
        "2",
        r#"<path d="M6 19c0 1.1.9 2 2 2h8c1.1 0 2-.9 2-2V7H6v12zM19 4h-3.5l-1-1h-5l-1 1H5v2h14V4z"/>"#,
    ),
    // Liking. `like` is the outline, `liked` the filled heart Riff shows once a
    // track is in the library.
    (
        "like",
        Paint::Line,
        "2",
        r#"<path d="M19 14c1.49-1.46 3-3.21 3-5.5A5.5 5.5 0 0 0 16.5 3c-1.76 0-3 .5-4.5 2-1.5-1.5-2.74-2-4.5-2A5.5 5.5 0 0 0 2 8.5c0 2.3 1.5 4.05 3 5.5l7 7Z"/>"#,
    ),
    (
        "liked",
        Paint::Solid,
        "2",
        r#"<path d="M19 14c1.49-1.46 3-3.21 3-5.5A5.5 5.5 0 0 0 16.5 3c-1.76 0-3 .5-4.5 2-1.5-1.5-2.74-2-4.5-2A5.5 5.5 0 0 0 2 8.5c0 2.3 1.5 4.05 3 5.5l7 7Z"/>"#,
    ),
    (
        "thumbs-up",
        Paint::Line,
        "2",
        r#"<path d="M14 9V5a3 3 0 0 0-3-3l-4 9v11h11.28a2 2 0 0 0 2-1.7l1.38-9a2 2 0 0 0-2-2.3zM7 22H4a2 2 0 0 1-2-2v-7a2 2 0 0 1 2-2h3"/>"#,
    ),
    (
        "thumbs-down",
        Paint::Line,
        "2",
        r#"<path d="M10 15v4a3 3 0 0 0 3 3l4-9V2H5.72a2 2 0 0 0-2 1.7l-1.38 9a2 2 0 0 0 2 2.3zm7-13h2.67A2.31 2.31 0 0 1 22 4v7a2.31 2.31 0 0 1-2.33 2H17"/>"#,
    ),
    // Transport. The triangles are filled and stroked at 1.6 so they read at
    // 20 pixels, exactly as Riff's play bar draws them.
    (
        "play",
        Paint::Filled,
        "1.6",
        r#"<path d="M 8.8 5.8 L 13.5 8.8 L 13.5 15.2 L 8.8 18.2 Z"/><path d="M 13.5 8.8 L 18 12 L 18 12 L 13.5 15.2 Z"/>"#,
    ),
    (
        "pause",
        Paint::Filled,
        "1.6",
        r#"<path d="M 6.8 5.8 L 9.2 5.8 L 9.2 18.2 L 6.8 18.2 Z"/><path d="M 14.8 5.8 L 17.2 5.8 L 17.2 18.2 L 14.8 18.2 Z"/>"#,
    ),
    (
        "stop",
        Paint::Filled,
        "1.6",
        r#"<path d="M 7 7 L 17 7 L 17 17 L 7 17 Z"/>"#,
    ),
    (
        "play-solid",
        Paint::Solid,
        "2",
        r#"<path d="M7 5.25C7 4.22 8.13 3.59 9.01 4.14L18.8 10.89C19.6 11.39 19.6 12.61 18.8 13.11L9.01 19.86C8.13 20.41 7 19.78 7 18.75V5.25Z"/>"#,
    ),
    (
        "more",
        Paint::Solid,
        "2",
        r#"<circle cx="5" cy="12" r="2"/><circle cx="12" cy="12" r="2"/><circle cx="19" cy="12" r="2"/>"#,
    ),
    (
        "download",
        Paint::Line,
        "2",
        r#"<path d="M21 15v4a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2v-4"/><polyline points="7 10 12 15 17 10"/><line x1="12" y1="15" x2="12" y2="3"/>"#,
    ),
    (
        "chevron-down",
        Paint::Line,
        "2",
        r#"<polyline points="6 9 12 15 18 9"/>"#,
    ),
    (
        "chevron-up",
        Paint::Line,
        "2",
        r#"<polyline points="18 15 12 9 6 15"/>"#,
    ),
    (
        "play-circle",
        Paint::Line,
        "2",
        r#"<circle cx="12" cy="12" r="10"/><polygon points="10 8 16 12 10 16 10 8"/>"#,
    ),
    (
        "previous",
        Paint::Filled,
        "1.6",
        r#"<path d="M18 5.5v13L8.5 12z"/><line x1="6" y1="6" x2="6" y2="18"/>"#,
    ),
    (
        "next",
        Paint::Filled,
        "1.6",
        r#"<path d="M6 5.5v13L15.5 12z"/><line x1="18" y1="6" x2="18" y2="18"/>"#,
    ),
    (
        "shuffle",
        Paint::Line,
        "1.8",
        r#"<polyline points="16 3 21 3 21 8"/><line x1="4" y1="20" x2="21" y2="3"/><polyline points="21 16 21 21 16 21"/><line x1="15" y1="15" x2="21" y2="21"/><line x1="4" y1="4" x2="9" y2="9"/>"#,
    ),
    (
        "repeat",
        Paint::Line,
        "1.8",
        r#"<polyline points="17 1 21 5 17 9"/><path d="M3 11V9a4 4 0 0 1 4-4h14"/><polyline points="7 23 3 19 7 15"/><path d="M21 13v2a4 4 0 0 1-4 4H3"/>"#,
    ),
    // Two songs crossing: the mark Automix has in every design.
    (
        "mix",
        Paint::Line,
        "1.8",
        r#"<path d="M3 7c6 0 12 10 18 10M3 17c6 0 12-10 18-10"/>"#,
    ),
    // Karaoke alignment, taken from Riff's own three buttons.
    (
        "align-left",
        Paint::Line,
        "2",
        r#"<line x1="17" y1="10" x2="3" y2="10"/><line x1="21" y1="6" x2="3" y2="6"/><line x1="21" y1="14" x2="3" y2="14"/><line x1="17" y1="18" x2="3" y2="18"/>"#,
    ),
    (
        "align-center",
        Paint::Line,
        "2",
        r#"<line x1="18" y1="10" x2="6" y2="10"/><line x1="21" y1="6" x2="3" y2="6"/><line x1="21" y1="14" x2="3" y2="14"/><line x1="18" y1="18" x2="6" y2="18"/>"#,
    ),
    (
        "align-right",
        Paint::Line,
        "2",
        r#"<line x1="21" y1="10" x2="7" y2="10"/><line x1="21" y1="6" x2="3" y2="6"/><line x1="21" y1="14" x2="3" y2="14"/><line x1="21" y1="18" x2="7" y2="18"/>"#,
    ),
    // Sound Lab and playback helpers.
    (
        "equalizer",
        Paint::Line,
        "2",
        r#"<line x1="4" y1="21" x2="4" y2="14"/><line x1="4" y1="10" x2="4" y2="3"/><line x1="12" y1="21" x2="12" y2="12"/><line x1="12" y1="8" x2="12" y2="3"/><line x1="20" y1="21" x2="20" y2="16"/><line x1="20" y1="12" x2="20" y2="3"/><line x1="1" y1="14" x2="7" y2="14"/><line x1="9" y1="8" x2="15" y2="8"/><line x1="17" y1="16" x2="23" y2="16"/>"#,
    ),
    (
        "audio",
        Paint::Line,
        "2",
        r#"<line x1="4" y1="21" x2="4" y2="14"/><line x1="4" y1="10" x2="4" y2="3"/><line x1="12" y1="21" x2="12" y2="12"/><line x1="12" y1="8" x2="12" y2="3"/><line x1="20" y1="21" x2="20" y2="16"/><line x1="20" y1="12" x2="20" y2="3"/><circle cx="4" cy="12" r="2"/><circle cx="12" cy="10" r="2"/><circle cx="20" cy="14" r="2"/>"#,
    ),
    (
        "effects",
        Paint::Line,
        "2",
        r#"<path d="M2 10v4"/><path d="M6 7v10"/><path d="M10 4v16"/><path d="M14 7v10"/><path d="M18 9v6"/><path d="M22 11v2"/>"#,
    ),
    (
        "speed",
        Paint::Line,
        "2",
        r#"<path d="M12 15h.01"/><path d="M20.2 16.8A10 10 0 1 0 3.8 16.8"/><path d="M12 15l3.5-3.5"/>"#,
    ),
    (
        "reset",
        Paint::Line,
        "2",
        r#"<path d="M3 12a9 9 0 1 0 9-9 9.75 9.75 0 0 0-6.74 2.74L3 8"/><path d="M3 3v5h5"/>"#,
    ),
    (
        "volume",
        Paint::Line,
        "2",
        r#"<polygon points="11 5 6 9 2 9 2 15 6 15 11 19 11 5"/><path d="M15.54 8.46a5 5 0 0 1 0 7.07"/><path d="M19.07 4.93a10 10 0 0 1 0 14.14"/>"#,
    ),
    (
        // Rillune's own mark: a moon bitten to a crescent, its foot cut off by a stream.
        "brand",
        Paint::Solid,
        "2",
        r##"<mask id="rill"><rect width="24" height="24" fill="#000"/><circle cx="12" cy="12" r="10.2" fill="#fff"/><circle cx="17" cy="7.6" r="7.7" fill="#000"/><path d="M-2 17.2C2 13.6 4.8 13.9 8.2 16.2S14.4 18.9 18 16.3 22.5 13.6 26 15.4" fill="none" stroke="#000" stroke-width="2"/></mask><rect width="24" height="24" mask="url(#rill)"/>"##,
    ),
    (
        // The speaker with its waves crossed out, for a muted player.
        "volume-off",
        Paint::Line,
        "2",
        r#"<polygon points="11 5 6 9 2 9 2 15 6 15 11 19 11 5"/><line x1="22" y1="9" x2="16" y2="15"/><line x1="16" y1="9" x2="22" y2="15"/>"#,
    ),
    (
        // The speaker with one wave, for a quiet player.
        "volume-low",
        Paint::Line,
        "2",
        r#"<polygon points="11 5 6 9 2 9 2 15 6 15 11 19 11 5"/><path d="M15.54 8.46a5 5 0 0 1 0 7.07"/>"#,
    ),
    (
        "headphones",
        Paint::Line,
        "2",
        r#"<path d="M3 18v-6a9 9 0 0 1 18 0v6"/><path d="M21 19a2 2 0 0 1-2 2h-1a2 2 0 0 1-2-2v-3a2 2 0 0 1 2-2h3zM3 19a2 2 0 0 0 2 2h1a2 2 0 0 0 2-2v-3a2 2 0 0 0-2-2H3z"/>"#,
    ),
    (
        "timer",
        Paint::Line,
        "2",
        r#"<path d="M21 12.79A9 9 0 1 1 11.21 3 7 7 0 0 0 21 12.79z"/>"#,
    ),
    // Lyrics. `note` is the music note Riff uses for playlists and lyrics,
    // `lyrics` the panel with the text column.
    (
        "note",
        Paint::Line,
        "2",
        r#"<path d="M9 18V5l12-2v13"/><circle cx="6" cy="18" r="3"/><circle cx="18" cy="16" r="3"/>"#,
    ),
    (
        "lyrics",
        Paint::Line,
        "2",
        r#"<rect x="3" y="4" width="18" height="16" rx="3"/><line x1="15" y1="4" x2="15" y2="20"/>"#,
    ),
    (
        "karaoke",
        Paint::Line,
        "2",
        r#"<path d="M8 3H5a2 2 0 0 0-2 2v3m18 0V5a2 2 0 0 0-2-2h-3m0 18h3a2 2 0 0 0 2-2v-3M3 16v3a2 2 0 0 0 2 2h3"/>"#,
    ),
    // Navigation and window buttons.
    (
        "back",
        Paint::Line,
        "2.4",
        r#"<polyline points="15 18 9 12 15 6"/>"#,
    ),
    (
        "forward",
        Paint::Line,
        "2.4",
        r#"<polyline points="9 18 15 12 9 6"/>"#,
    ),
    (
        "arrow-back",
        Paint::Line,
        "2",
        r#"<line x1="19" y1="12" x2="5" y2="12"/><polyline points="12 19 5 12 12 5"/>"#,
    ),
    (
        "share",
        Paint::Line,
        "2",
        r#"<polyline points="15 14 20 9 15 4"/><path d="M4 20v-7a4 4 0 0 1 4-4h12"/>"#,
    ),
    (
        "close",
        Paint::Line,
        "2",
        r#"<line x1="18" y1="6" x2="6" y2="18"/><line x1="6" y1="6" x2="18" y2="18"/>"#,
    ),
    (
        "minimize",
        Paint::Line,
        "2",
        r#"<line x1="5" y1="12" x2="19" y2="12"/>"#,
    ),
    (
        "maximize",
        Paint::Line,
        "2",
        r#"<rect x="4" y="4" width="16" height="16" rx="2"/>"#,
    ),
    (
        "mini-player",
        Paint::Line,
        "2",
        r#"<rect x="3" y="3" width="18" height="18" rx="2"/><rect x="11" y="11" width="8" height="8" rx="1"/>"#,
    ),
    (
        "menu",
        Paint::Solid,
        "2",
        r#"<circle cx="5" cy="12" r="2"/><circle cx="12" cy="12" r="2"/><circle cx="19" cy="12" r="2"/>"#,
    ),
    (
        "verified",
        Paint::Line,
        "3.5",
        r#"<polyline points="20 6 9 17 4 12"/>"#,
    ),
    (
        "plays",
        Paint::Line,
        "2",
        r#"<circle cx="12" cy="12" r="10"/><polyline points="12 6 12 12 16 14"/>"#,
    ),
    (
        "sort",
        Paint::Line,
        "2",
        r#"<line x1="3" y1="6" x2="21" y2="6"/><line x1="6" y1="12" x2="18" y2="12"/><line x1="10" y1="18" x2="14" y2="18"/>"#,
    ),
];

/// Look up one glyph.
fn glyph(name: &str) -> Option<(Paint, &'static str, &'static str)> {
    ICONS
        .iter()
        .find(|(icon, _, _, _)| *icon == name)
        .map(|(_, paint, width, markup)| (*paint, *width, *markup))
}

fn svg(name: &str) -> Option<String> {
    let (paint, width, markup) = glyph(name)?;
    let (fill, stroke) = match paint {
        Paint::Line => ("none", "#ffffff"),
        Paint::Solid => ("#ffffff", "none"),
        Paint::Filled => ("#ffffff", "#ffffff"),
    };
    let weight = if paint == Paint::Line || paint == Paint::Filled {
        width
    } else {
        "0"
    };
    Some(format!(
        "<svg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 24 24' fill='{fill}' stroke='{stroke}' stroke-width='{weight}' stroke-linecap='round' stroke-linejoin='round'>{markup}</svg>"
    ))
}

pub struct Assets;

impl AssetSource for Assets {
    fn load(&self, path: &str) -> anyhow::Result<Option<Cow<'static, [u8]>>> {
        if let Some(name) = path
            .strip_prefix("rillune/")
            .and_then(|p| p.strip_suffix(".svg"))
        {
            return match svg(name) {
                Some(svg) => Ok(Some(Cow::Owned(svg.into_bytes()))),
                // An unknown name reaches the caller as an empty drawing
                // rather than a crash, and the test below keeps the set honest.
                None => Ok(Some(Cow::Owned(
                    "<svg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 24 24'></svg>".into(),
                ))),
            };
        }
        gpui_component_assets::Assets.load(path)
    }

    fn list(&self, path: &str) -> anyhow::Result<Vec<SharedString>> {
        gpui_component_assets::Assets.list(path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_name_is_unique_and_draws_something() {
        let mut names: Vec<&str> = ICONS.iter().map(|(name, _, _, _)| *name).collect();
        let count = names.len();
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), count, "icon names must be unique");
        for (name, _, _, markup) in ICONS {
            assert!(!markup.is_empty(), "{name} has no drawing");
            assert!(markup.starts_with('<'), "{name} is not markup");
            assert_eq!(
                svg(name).map(|svg| svg.contains("<path")
                    || svg.contains("<circle")
                    || svg.contains("<line")
                    || svg.contains("<rect")
                    || svg.contains("<polyline")
                    || svg.contains("<polygon")),
                Some(true),
                "{name} paints nothing"
            );
        }
    }

    #[test]
    fn the_stroke_weights_match_what_riff_writes() {
        // Transport triangles and the morphed bars are fattened by a stroke.
        for name in ["previous", "next", "play", "pause"] {
            let (paint, width, _) = glyph(name).unwrap();
            assert_eq!(paint, Paint::Filled, "{name} is filled and stroked");
            assert_eq!(width, "1.6", "{name}");
        }
        for name in ["shuffle", "repeat"] {
            assert_eq!(glyph(name).unwrap().1, "1.8", "{name}");
        }
        assert_eq!(glyph("add").unwrap().1, "2.2");
        assert_eq!(glyph("verified").unwrap().1, "3.5");
        assert_eq!(glyph("back").unwrap().1, "2.4");
        assert_eq!(glyph("search").unwrap().1, "2");
        for name in ["home", "menu", "liked", "play-solid", "trash"] {
            assert_eq!(glyph(name).unwrap().0, Paint::Solid, "{name} is solid");
        }
    }

    /// The sidebar is drawn from names, and a name that is not in this table draws
    /// nothing at all. So the marks the sidebar asks for are checked here: every one of
    /// them is drawn, and no two rows carry the same mark.
    #[test]
    fn the_sidebar_marks_exist_and_are_all_different() {
        let sidebar = include_str!("app/sidebar.rs");
        let marks: [(&str, &str); 11] = [
            ("home", "nav-home"),
            ("queue", "nav-queue"),
            ("history", "nav-history"),
            ("library", "library-toggle"),
            ("add", "playlist-add"),
            ("liked", "the liked songs square"),
            ("artist", "an artist with no picture"),
            ("albums", "a record with no picture"),
            ("note", "a playlist with no picture"),
            ("import", "add-files"),
            ("settings", "the gear"),
        ];
        let mut drawn: Vec<&str> = Vec::new();
        for (mark, place) in marks {
            assert!(
                glyph(mark).is_some(),
                "{place} asks for a mark that is not drawn: {mark}"
            );
            assert!(
                !drawn.contains(&mark),
                "two places in the sidebar carry the same mark: {mark}"
            );
            assert!(
                sidebar.contains(&format!("\"{mark}\"")),
                "the sidebar no longer asks for {mark}, so the marks checked here are stale"
            );
            drawn.push(mark);
        }
        for row in ["\"nav-home\"", "\"nav-history\"", "\"nav-queue\"", "\"library-toggle\""] {
            assert!(
                sidebar.contains(row),
                "the sidebar no longer carries {row}, so the marks checked here are stale"
            );
        }
        for extra in ["pin", "downloaded", "grid", "sort", "search", "close"] {
            assert!(glyph(extra).is_some(), "the sidebar asks for {extra}");
        }
    }

    #[test]
    fn the_search_glyph_is_the_same_circle_and_handle() {
        let (_, _, markup) = glyph("search").unwrap();
        assert!(markup.contains(r#"<circle cx="11" cy="11" r="7"/>"#));
        assert!(markup.contains(r#"<line x1="21" y1="21" x2="16.5" y2="16.5"/>"#));
    }

    #[test]
    fn the_pause_bars_are_where_riff_parks_them() {
        let (_, _, markup) = glyph("pause").unwrap();
        assert!(markup.contains("M 6.8 5.8 L 9.2 5.8 L 9.2 18.2 L 6.8 18.2 Z"));
        assert!(markup.contains("M 14.8 5.8 L 17.2 5.8 L 17.2 18.2 L 14.8 18.2 Z"));
    }

    #[test]
    fn a_missing_icon_degrades_instead_of_breaking_the_frame() {
        let assets = Assets;
        let loaded = assets
            .load("rillune/not-a-real-icon.svg")
            .unwrap()
            .expect("rillune/ paths are always answered");
        assert_eq!(
            std::str::from_utf8(&loaded).unwrap(),
            "<svg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 24 24'></svg>"
        );
        assert!(svg("search").unwrap().starts_with("<svg xmlns="));
        assert!(svg("search").unwrap().contains("stroke-width='2'"));
        assert!(svg("previous").unwrap().contains("stroke-width='1.6'"));
    }
}
