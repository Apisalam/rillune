//! A picture of a few lines of a song to hand on: its cover, its title and artist, and up to
//! five lines the listener chose, in one of three shapes and in the one accent.
//!
//! The board (`Board`) says where everything stands and which sizes and colours it has. An
//! interface with text of its own, as the phone has, draws that. On Windows the picture is
//! drawn here, with the system's own text, which shapes and orders every script it has a
//! typeface for; elsewhere an interface hands over a `Pen`.

use crate::{
    lyrics::{Lyrics, is_rtl},
    model::Track,
    theme::{blend, contrast},
};
use anyhow::{Context, Result, ensure};
use image::{Rgba, RgbaImage, imageops::FilterType};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// Lines on one picture at most.
pub const LINES: usize = 5;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Shape {
    Square,
    #[default]
    Story,
    Wide,
}
impl Shape {
    pub const ALL: [(Self, &'static str); 3] = [(Self::Square, "Square"), (Self::Story, "Story"), (Self::Wide, "Wide")];
    /// Width and height in pixels.
    pub fn size(self) -> (u32, u32) {
        match self {
            Self::Square => (1080, 1080),
            Self::Story => (1080, 1920),
            Self::Wide => (1600, 900),
        }
    }
}

/// The lines at these places, in the order of the song. Empty ones are passed over.
pub fn choose(lyrics: &Lyrics, places: &[usize]) -> Result<Vec<String>> {
    let mut places = places.to_vec();
    places.sort_unstable();
    places.dedup();
    let lines: Vec<String> = places.iter().filter_map(|p| lyrics.lines.get(*p)).map(|l| tidy(&l.1)).filter(|l| !l.is_empty()).collect();
    ensure!(!lines.is_empty(), "Choose a line first.");
    ensure!(lines.len() <= LINES, "Five lines at most.");
    Ok(lines)
}
/// `Four lines chosen, five at most`
pub fn chosen(n: usize) -> String {
    let word = ["No lines", "One line", "Two lines", "Three lines", "Four lines", "Five lines"].get(n).copied().unwrap_or("Too many lines");
    if n < LINES { format!("{word} chosen, five at most") } else { format!("{word} chosen") }
}
/// One line of text without what cannot be drawn, and no longer than a line of a song is.
fn tidy(text: &str) -> String {
    let text: String = text.chars().map(|c| if c.is_whitespace() { ' ' } else { c }).filter(|c| !c.is_control() && !matches!(c, '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}' | '\u{feff}')).collect();
    let text = text.split(' ').filter(|w| !w.is_empty()).collect::<Vec<_>>().join(" ");
    if text.chars().count() <= 180 { text } else { format!("{}\u{2026}", text.chars().take(179).collect::<String>().trim_end()) }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize)]
pub struct Area {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Line {
    pub text: String,
    /// In the accent; else in the colour of text.
    pub accent: bool,
    pub rtl: bool,
}
/// Where everything stands, in pixels of the finished picture. Colours are `0xRRGGBB`.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Board {
    pub shape: Shape,
    pub width: u32,
    pub height: u32,
    pub ground: u32,
    pub text: u32,
    pub quiet: u32,
    pub accent: u32,
    pub cover: Area,
    pub cover_round: f32,
    /// One row of the title and one of the artist, cut with an ellipsis if too long.
    pub title: Area,
    pub title_text: String,
    pub title_size: f32,
    pub artist: Area,
    pub artist_text: String,
    pub artist_size: f32,
    /// The lines, bold, one under the other: the largest size between the two with which
    /// they all fit, each in one row if six tenths of the largest will do, else broken between words; the rows as high as `row` times the size.
    pub words: Area,
    pub words_size: (f32, f32),
    pub row: f32,
    /// The words stand in the middle of their place rather than at its top.
    pub middle: bool,
    pub lines: Vec<Line>,
    pub moon: Area,
    pub name: Area,
    pub name_size: f32,
    /// The picture reads from right to left: everything stands on the right.
    pub rtl: bool,
}

/// Lays a picture out. The second half of the lines is in the accent.
pub fn board(track: &Track, lines: &[String], shape: Shape, accent: u32, light: bool) -> Board {
    let (width, height) = shape.size();
    let (w, h) = (width as f32, height as f32);
    let ground = if light { blend(0xffffff, accent, 0.10) } else { blend(0x131316, accent, 0.12) };
    let to = if light { 0 } else { 0xffffff };
    // As much of the accent as can be read on the ground.
    let accent = (0..=20).map(|i| blend(accent, to, i as f32 / 20.)).find(|c| contrast(*c, ground) >= 5.).unwrap_or(to);
    let text = if light { 0x1c1b20 } else { 0xecebf0 };
    let pad = if shape == Shape::Story { 96. } else { 80. };
    let cover = 184.;
    let foot = 44.;
    // What a story's own buttons cover at its top and foot stays free.
    let edge = if shape == Shape::Story { 250. } else { pad };
    let rtl = lines.iter().filter(|l| is_rtl(l)).count() * 2 > lines.len();
    let half = lines.len().div_ceil(2);
    let beside = Area { x: pad + cover + 36., y: edge, width: w - 2. * pad - cover - 36., height: cover };
    let words = Area { x: pad, y: edge + cover + 56., width: w - 2. * pad, height: h - 2. * edge - cover - 56. - foot - 56. };
    let mut b = Board {
        shape,
        width,
        height,
        ground,
        text,
        quiet: blend(text, ground, 0.28),
        accent,
        cover: Area { x: pad, y: edge, width: cover, height: cover },
        cover_round: 26.,
        title: Area { y: beside.y + 34., height: 60., ..beside },
        title_text: tidy(&track.title),
        title_size: 46.,
        artist: Area { y: beside.y + 98., height: 52., ..beside },
        artist_text: tidy(&track.artist),
        artist_size: 38.,
        words,
        words_size: (30., if shape == Shape::Story { 104. } else { 88. }),
        row: 1.24,
        middle: shape == Shape::Story,
        lines: lines.iter().enumerate().map(|(i, l)| Line { text: l.clone(), accent: i >= half, rtl: is_rtl(l) }).collect(),
        moon: Area { x: pad, y: h - edge - foot, width: foot, height: foot },
        name: Area { x: pad + foot + 18., y: h - edge - foot, width: 400., height: foot },
        name_size: 34.,
        rtl,
    };
    if rtl {
        for a in [&mut b.cover, &mut b.title, &mut b.artist, &mut b.words, &mut b.moon, &mut b.name] {
            a.x = w - a.x - a.width;
        }
    }
    b
}

/// Text as it covers its pixels, 0 to 255, row by row. `left` pixels stand before the text
/// begins, for what reaches out of it.
#[derive(Clone, Debug, Default)]
pub struct Ink {
    pub width: u32,
    pub height: u32,
    pub left: u32,
    pub cover: Vec<u8>,
}
/// What draws one row of text. Sizes are of the letter's square, in pixels.
pub trait Pen {
    fn width(&mut self, text: &str, size: f32, bold: bool, rtl: bool) -> f32;
    fn ink(&mut self, text: &str, size: f32, bold: bool, rtl: bool) -> Ink;
}

/// A sign that stays with the one before it.
fn joins(c: char) -> bool {
    matches!(c, '\u{0300}'..='\u{036f}' | '\u{0483}'..='\u{0489}' | '\u{0591}'..='\u{05c7}' | '\u{0610}'..='\u{061a}' | '\u{064b}'..='\u{065f}' | '\u{0670}' | '\u{06d6}'..='\u{06ed}' | '\u{0900}'..='\u{0903}' | '\u{093a}'..='\u{094f}'
        | '\u{0981}'..='\u{0983}' | '\u{09bc}'..='\u{09cd}' | '\u{0b80}'..='\u{0b82}' | '\u{0bbe}'..='\u{0bcd}' | '\u{0e31}' | '\u{0e33}'..='\u{0e3a}' | '\u{0e45}'..='\u{0e4e}' | '\u{200c}' | '\u{200d}' | '\u{20d0}'..='\u{20ff}' | '\u{3099}' | '\u{309a}' | '\u{fe00}'..='\u{fe0f}' | '\u{1f3fb}'..='\u{1f3ff}'
        // What does not begin a row in Chinese and Japanese.
        | '\u{3001}' | '\u{3002}' | '\u{300d}' | '\u{300f}' | '\u{3011}' | '\u{30fc}' | '\u{ff01}' | '\u{ff09}' | '\u{ff0c}' | '\u{ff1f}')
}
/// Scripts written without spaces: a row may end after any sign.
fn spaceless(c: char) -> bool {
    matches!(c, '\u{0e00}'..='\u{0eff}' | '\u{1000}'..='\u{109f}' | '\u{1780}'..='\u{17ff}' | '\u{2e80}'..='\u{30ff}' | '\u{3400}'..='\u{9fff}' | '\u{f900}'..='\u{faff}' | '\u{ff00}'..='\u{ffef}' | '\u{20000}'..='\u{3ffff}')
}
/// The pieces a row may be broken between; `apart` breaks words as well.
fn pieces(text: &str, apart: bool) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut last = ' ';
    for c in text.chars() {
        let free = apart || spaceless(c) || spaceless(last);
        let new = out.is_empty() || last == ' ' && c != ' ' || free && !joins(c) && last != '\u{200d}' && c != ' ';
        if new { out.push(c.to_string()) } else if let Some(o) = out.last_mut() { o.push(c) }
        last = c;
    }
    out
}
/// One line in rows of this width, or nothing when a word is wider than that.
fn wrap(pen: &mut dyn Pen, line: &Line, size: f32, width: f32, apart: bool) -> Option<Vec<String>> {
    let mut rows = Vec::new();
    let mut row = String::new();
    for p in pieces(&line.text, apart) {
        let longer = format!("{row}{p}");
        if pen.width(longer.trim_end(), size, true, line.rtl) <= width {
            row = longer;
            continue;
        }
        if !row.is_empty() {
            rows.push(row.trim_end().to_owned());
        }
        if !apart && pen.width(p.trim_end(), size, true, line.rtl) > width {
            return None;
        }
        row = p;
    }
    if !row.trim().is_empty() {
        rows.push(row.trim_end().to_owned());
    }
    Some(rows)
}
/// The size the words have, and their rows with the line each belongs to.
fn set(b: &Board, pen: &mut dyn Pen) -> (f32, Vec<(usize, String)>) {
    let (least, most) = b.words_size;
    // Somewhat smaller letters are better than a broken line, much smaller ones are not.
    for (apart, whole, least) in [(false, true, most * 0.6), (false, false, least), (true, false, least)] {
        let mut size = most;
        while size >= least {
            let rows: Option<Vec<(usize, String)>> = b.lines.iter().enumerate().map(|(i, l)| wrap(pen, l, size, b.words.width, apart).map(|r| r.into_iter().map(move |t| (i, t)))).collect::<Option<Vec<_>>>().map(|r| r.into_iter().flatten().collect());
            if let Some(rows) = rows && (!whole || rows.len() == b.lines.len()) && rows.len() as f32 * size * b.row <= b.words.height {
                return (size, rows);
            }
            size -= 2.;
        }
    }
    // More than fits even in the smallest size: it ends with an ellipsis.
    let mut rows: Vec<(usize, String)> = b.lines.iter().enumerate().flat_map(|(i, l)| wrap(pen, l, least, b.words.width, true).unwrap_or_default().into_iter().map(move |t| (i, t))).collect();
    let fit = (b.words.height / (least * b.row)).floor().max(1.) as usize;
    if rows.len() > fit {
        rows.truncate(fit);
        if let Some(r) = rows.last_mut() {
            let short: String = r.1.chars().take(r.1.chars().count().saturating_sub(2)).collect();
            r.1 = format!("{}\u{2026}", short.trim_end());
        }
    }
    (least, rows)
}
/// A text in one row, with an ellipsis where it had to be cut.
fn one_row(pen: &mut dyn Pen, text: &str, size: f32, bold: bool, width: f32) -> String {
    let rtl = is_rtl(text);
    if pen.width(text, size, bold, rtl) <= width {
        return text.to_owned();
    }
    let parts = pieces(text, true);
    let cut = |n: usize| format!("{}\u{2026}", parts[..n].concat().trim_end());
    let (mut a, mut z) = (0, parts.len());
    while a + 1 < z {
        let m = (a + z) / 2;
        if pen.width(&cut(m), size, bold, rtl) <= width { a = m } else { z = m }
    }
    cut(a)
}

fn paint(to: &mut RgbaImage, x: i64, y: i64, colour: u32, cover: u8) {
    if cover == 0 || x < 0 || y < 0 || x >= i64::from(to.width()) || y >= i64::from(to.height()) {
        return;
    }
    let p = to.get_pixel_mut(x as u32, y as u32);
    let part = |shift: u32, under: u8| (((colour >> shift) & 0xff) * u32::from(cover) + u32::from(under) * (255 - u32::from(cover))).div_ceil(255).min(255) as u8;
    *p = Rgba([part(16, p[0]), part(8, p[1]), part(0, p[2]), 255]);
}
/// A shape that is asked about at sixteen places of each pixel.
fn fill(to: &mut RgbaImage, a: Area, inside: impl Fn(f32, f32) -> bool, colour: impl Fn(u32, u32) -> u32) {
    for py in 0..a.height as u32 {
        for px in 0..a.width as u32 {
            let n = (0..16).filter(|s| inside(px as f32 + (s % 4) as f32 / 4. + 0.125, py as f32 + (s / 4) as f32 / 4. + 0.125)).count();
            paint(to, a.x as i64 + i64::from(px), a.y as i64 + i64::from(py), colour(px, py), (n * 255 / 16) as u8);
        }
    }
}
/// Rillune's moon, as `mark` has it.
fn moon(to: &mut RgbaImage, a: Area, colour: u32) {
    let unit = 24. / a.width;
    fill(to, a, |x, y| (x * unit - 12.).hypot(y * unit - 12.) <= 10.2 && (x * unit - 17.).hypot(y * unit - 7.6) > 7.7, |_, _| colour);
}
/// One row of text, `at` the left or the right end of its place, in the middle of its height.
fn write(to: &mut RgbaImage, pen: &mut dyn Pen, text: &str, a: Area, right: bool, size: f32, bold: bool, colour: u32) {
    if text.is_empty() {
        return;
    }
    let rtl = is_rtl(text);
    let ink = pen.ink(text, size, bold, rtl);
    let long = pen.width(text, size, bold, rtl);
    let x = (if right { a.x + a.width - long } else { a.x }).round() as i64 - i64::from(ink.left);
    let y = (a.y + (a.height - ink.height as f32) / 2.).round() as i64;
    for (i, c) in ink.cover.iter().enumerate() {
        paint(to, x + i as i64 % i64::from(ink.width.max(1)), y + i as i64 / i64::from(ink.width.max(1)), colour, *c);
    }
}

/// Draws the picture. Without a cover its place has the moon on a tile.
pub fn draw(b: &Board, cover: Option<&Path>, pen: &mut dyn Pen) -> RgbaImage {
    let g = b.ground;
    let mut to = RgbaImage::from_pixel(b.width, b.height, Rgba([(g >> 16) as u8, (g >> 8) as u8, g as u8, 255]));
    let side = b.cover.width;
    let r = b.cover_round;
    let round = |x: f32, y: f32| {
        let (dx, dy) = ((r - x).max(x - (side - r)).max(0.), (r - y).max(y - (side - r)).max(0.));
        dx * dx + dy * dy <= r * r
    };
    let picture = cover.and_then(|c| image::ImageReader::open(c).ok()?.with_guessed_format().ok()?.decode().ok()).map(|p| p.resize_to_fill(side as u32, side as u32, FilterType::CatmullRom).to_rgb8());
    match picture {
        Some(p) => fill(&mut to, b.cover, round, |x, y| { let c = p.get_pixel(x, y); u32::from_be_bytes([0, c[0], c[1], c[2]]) }),
        None => {
            fill(&mut to, b.cover, round, |_, _| blend(b.ground, b.accent, 0.22));
            let q = side / 4.;
            moon(&mut to, Area { x: b.cover.x + q, y: b.cover.y + q, width: side - 2. * q, height: side - 2. * q }, b.accent);
        }
    }
    let title = one_row(pen, &b.title_text, b.title_size, true, b.title.width);
    write(&mut to, pen, &title, b.title, b.rtl, b.title_size, true, b.text);
    let artist = one_row(pen, &b.artist_text, b.artist_size, false, b.artist.width);
    write(&mut to, pen, &artist, b.artist, b.rtl, b.artist_size, false, b.quiet);
    let (size, rows) = set(b, pen);
    let high = size * b.row;
    let mut y = b.words.y + if b.middle { ((b.words.height - rows.len() as f32 * high) / 2.).max(0.) } else { 0. };
    for (line, text) in &rows {
        let l = &b.lines[*line];
        write(&mut to, pen, text, Area { y, height: high, ..b.words }, b.rtl, size, true, if l.accent { b.accent } else { b.text });
        y += high;
    }
    moon(&mut to, b.moon, b.accent);
    write(&mut to, pen, "Rillune", b.name, b.rtl, b.name_size, false, b.quiet);
    to
}

/// Draws the picture and keeps it as a PNG in this folder, under the song's name; a second
/// one gets a number.
pub fn save(b: &Board, cover: Option<&Path>, pen: &mut dyn Pen, folder: &Path) -> Result<PathBuf> {
    std::fs::create_dir_all(folder).context("The folder cannot be used.")?;
    let stem = crate::download::sanitize(&format!("{} - {}", b.artist_text, b.title_text), "Rillune");
    let path = (1..).map(|n| folder.join(if n == 1 { format!("{stem}.png") } else { format!("{stem} ({n}).png") })).find(|p| !p.exists()).context("The folder cannot be used.")?;
    draw(b, cover, pen).save_with_format(&path, image::ImageFormat::Png).context("The picture could not be saved.")?;
    Ok(path)
}

#[cfg(windows)]
pub use windows_pen::SystemPen;
#[cfg(windows)]
mod windows_pen {
    use super::{Ink, Pen};
    use std::{collections::HashMap, ptr::null};
    use windows_sys::Win32::Graphics::Gdi::*;

    /// Text as Windows draws it: with Rillune's typeface when it is handed over, and with
    /// the system's for every other script.
    pub struct SystemPen {
        dc: HDC,
        fonts: HashMap<(&'static str, i32, bool), HFONT>,
        loaded: Vec<windows_sys::Win32::Foundation::HANDLE>,
        latin: &'static str,
    }
    /// Letters are drawn this much larger and brought down, so that slants are smooth.
    const FINE: u32 = 2;

    fn face(c: char, latin: &'static str) -> Option<&'static str> {
        Some(match c {
            '\u{0590}'..='\u{08ff}' | '\u{fb1d}'..='\u{fdff}' | '\u{fe70}'..='\u{fefc}' | '\u{0530}'..='\u{058f}' | '\u{10a0}'..='\u{10ff}' => "Segoe UI",
            '\u{0900}'..='\u{0dff}' => "Nirmala UI",
            '\u{0e00}'..='\u{0eff}' | '\u{1780}'..='\u{17ff}' => "Leelawadee UI",
            '\u{1000}'..='\u{109f}' => "Myanmar Text",
            '\u{1200}'..='\u{139f}' => "Ebrima",
            '\u{1100}'..='\u{11ff}' | '\u{3130}'..='\u{318f}' | '\u{ac00}'..='\u{d7af}' => "Malgun Gothic",
            '\u{3040}'..='\u{30ff}' | '\u{31f0}'..='\u{31ff}' => "Yu Gothic UI",
            '\u{2e80}'..='\u{9fff}' | '\u{f900}'..='\u{faff}' | '\u{ff00}'..='\u{ffef}' | '\u{20000}'..='\u{3ffff}' => "Microsoft YaHei UI",
            '\u{2190}'..='\u{2bff}' | '\u{1f000}'..='\u{1faff}' => "Segoe UI Emoji",
            // What has no script of its own goes with what stands before it.
            c if !c.is_alphanumeric() => return None,
            _ => latin,
        })
    }
    impl SystemPen {
        /// `inter` has the files of Inter, regular and bold, if they are to be used.
        pub fn new(inter: &[&[u8]]) -> Option<Self> {
            let dc = unsafe { CreateCompatibleDC(std::ptr::null_mut()) };
            if dc.is_null() {
                return None;
            }
            let loaded: Vec<_> = inter
                .iter()
                .filter_map(|f| {
                    let n = 0u32;
                    let h = unsafe { AddFontMemResourceEx(f.as_ptr().cast(), f.len() as u32, null(), &n) };
                    (!h.is_null()).then_some(h)
                })
                .collect();
            let latin = if loaded.is_empty() { "Segoe UI" } else { "Inter" };
            Some(Self { dc, fonts: HashMap::new(), loaded, latin })
        }
        fn font(&mut self, face: &'static str, size: f32, bold: bool) -> HFONT {
            let height = -((size * FINE as f32).round() as i32);
            *self.fonts.entry((face, height, bold)).or_insert_with(|| {
                let name: Vec<u16> = face.encode_utf16().chain([0]).collect();
                unsafe { CreateFontW(height, 0, 0, 0, if bold { 700 } else { 400 }, 0, 0, 0, DEFAULT_CHARSET as u32, OUT_TT_PRECIS as u32, CLIP_DEFAULT_PRECIS as u32, ANTIALIASED_QUALITY as u32, 0, name.as_ptr()) }
            })
        }
        /// The text in parts of one typeface each. A line from right to left stays whole, so
        /// that Windows puts all of it in order; its typefaces have Latin letters too.
        fn parts(&self, text: &str, rtl: bool) -> Vec<(&'static str, Vec<u16>)> {
            if rtl {
                return vec![("Segoe UI", text.encode_utf16().collect())];
            }
            // Kana says that the signs beside it are Japanese.
            let kana = text.chars().any(|c| matches!(c, '\u{3040}'..='\u{30ff}'));
            let mut out: Vec<(&'static str, Vec<u16>)> = Vec::new();
            for c in text.chars() {
                let f = match face(c, self.latin) {
                    Some("Microsoft YaHei UI") if kana => Some("Yu Gothic UI"),
                    f => f,
                };
                let mut two = [0; 2];
                let c = c.encode_utf16(&mut two);
                match (out.last_mut(), f) {
                    (Some(last), None) => last.1.extend_from_slice(c),
                    (Some(last), Some(f)) if last.0 == f => last.1.extend_from_slice(c),
                    (_, f) => out.push((f.unwrap_or(self.latin), c.to_vec())),
                }
            }
            out
        }
        /// Width and height of a part, in the finer pixels.
        fn extent(&mut self, face: &'static str, text: &[u16], size: f32, bold: bool) -> (i32, i32, i32) {
            let font = self.font(face, size, bold);
            unsafe {
                SelectObject(self.dc, font);
                let mut s = std::mem::zeroed();
                GetTextExtentPoint32W(self.dc, text.as_ptr(), text.len() as i32, &mut s);
                let mut m: TEXTMETRICW = std::mem::zeroed();
                GetTextMetricsW(self.dc, &mut m);
                (s.cx, m.tmAscent, m.tmDescent)
            }
        }
    }
    impl Pen for SystemPen {
        fn width(&mut self, text: &str, size: f32, bold: bool, rtl: bool) -> f32 {
            self.parts(text, rtl).iter().map(|(f, t)| self.extent(f, t, size, bold).0).sum::<i32>() as f32 / FINE as f32
        }
        fn ink(&mut self, text: &str, size: f32, bold: bool, rtl: bool) -> Ink {
            let parts = self.parts(text, rtl);
            let sizes: Vec<_> = parts.iter().map(|(f, t)| self.extent(f, t, size, bold)).collect();
            let up = sizes.iter().map(|s| s.1).max().unwrap_or(0);
            let down = sizes.iter().map(|s| s.2).max().unwrap_or(0);
            let left = size.ceil() as u32 / 2;
            let width = (sizes.iter().map(|s| s.0).sum::<i32>().max(0) as u32).div_ceil(FINE) + 2 * left;
            let height = ((up + down).max(1) as u32).div_ceil(FINE);
            let (fine_w, fine_h) = (width * FINE, height * FINE);
            let mut out = Ink { width, height, left, cover: vec![0; (width * height) as usize] };
            unsafe {
                let mut info: BITMAPINFO = std::mem::zeroed();
                info.bmiHeader = BITMAPINFOHEADER { biSize: size_of::<BITMAPINFOHEADER>() as u32, biWidth: fine_w as i32, biHeight: -(fine_h as i32), biPlanes: 1, biBitCount: 32, ..std::mem::zeroed() };
                let mut bits = std::ptr::null_mut();
                let bitmap = CreateDIBSection(self.dc, &info, DIB_RGB_COLORS, &mut bits, std::ptr::null_mut(), 0);
                if bitmap.is_null() || bits.is_null() {
                    return out;
                }
                // A new picture is black; white text on it says how much of a pixel is text.
                let before = SelectObject(self.dc, bitmap);
                SetTextColor(self.dc, 0xffffff);
                SetBkMode(self.dc, TRANSPARENT as i32);
                SetTextAlign(self.dc, TA_BASELINE | TA_LEFT);
                let mut x = (left * FINE) as i32;
                for ((f, t), s) in parts.iter().zip(&sizes) {
                    let font = self.font(f, size, bold);
                    SelectObject(self.dc, font);
                    ExtTextOutW(self.dc, x, up, if rtl { ETO_RTLREADING } else { 0 }, null(), t.as_ptr(), t.len() as u32, null());
                    x += s.0;
                }
                GdiFlush();
                let pixels = std::slice::from_raw_parts(bits.cast::<[u8; 4]>(), (fine_w * fine_h) as usize);
                for (i, c) in out.cover.iter_mut().enumerate() {
                    let (px, py) = (i as u32 % width * FINE, i as u32 / width * FINE);
                    let sum: u32 = (0..FINE * FINE).map(|s| u32::from(pixels[((py + s / FINE) * fine_w + px + s % FINE) as usize][1])).sum();
                    *c = (sum / (FINE * FINE)) as u8;
                }
                SelectObject(self.dc, before);
                DeleteObject(bitmap);
            }
            out
        }
    }
    impl Drop for SystemPen {
        fn drop(&mut self) {
            unsafe {
                DeleteDC(self.dc);
                for f in self.fonts.values() {
                    DeleteObject(*f);
                }
                for h in &self.loaded {
                    RemoveFontMemResourceEx(*h);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every sign as wide as half its size.
    struct Even;
    impl Pen for Even {
        fn width(&mut self, text: &str, size: f32, _: bool, _: bool) -> f32 {
            text.chars().filter(|c| !('\u{300}'..='\u{36f}').contains(c)).count() as f32 * size / 2.
        }
        fn ink(&mut self, text: &str, size: f32, bold: bool, rtl: bool) -> Ink {
            let (width, height) = (self.width(text, size, bold, rtl) as u32, size as u32);
            Ink { width, height, left: 0, cover: vec![255; (width * height) as usize] }
        }
    }
    fn song() -> Track {
        Track { title: "Hidden Lanterns".into(), artist: "The Marble Station".into(), ..Track::default() }
    }
    fn lines(all: &[&str]) -> Vec<String> {
        all.iter().map(|l| l.to_string()).collect()
    }

    #[test]
    fn one_to_five_lines_are_chosen_in_the_songs_order() {
        let l = Lyrics { lines: (0..9).map(|i| (i as f64, if i == 3 { "  ".into() } else { format!("line\t {i} ") })).collect(), ..Lyrics::default() };
        assert_eq!(choose(&l, &[5, 1, 3, 1, 99]).unwrap(), ["line 1", "line 5"]);
        assert!(choose(&l, &[]).is_err() && choose(&l, &[3]).is_err() && choose(&l, &[0, 1, 2, 4, 5, 6]).is_err());
        assert_eq!((chosen(4), chosen(5), chosen(1)), ("Four lines chosen, five at most".into(), "Five lines chosen".into(), "One line chosen, five at most".into()));
        assert_eq!(tidy("a\u{202e}b\n c"), "ab c", "nothing turns the rest of the picture round");
        assert!(tidy(&"long ".repeat(200)).chars().count() <= 180);
    }

    #[test]
    fn every_shape_keeps_all_of_it_inside() {
        let long = "word ".repeat(35);
        let sets = [lines(&["One"]), lines(&["Leave a light on", "by the water,", "I will find my own", "way over"]), vec![long.trim().to_owned(); 5], vec!["w".repeat(180); 5]];
        for (shape, _) in Shape::ALL {
            for set_of in &sets {
                for light in [false, true] {
                    let b = board(&song(), set_of, shape, 0xf2b59a, light);
                    assert!(contrast(b.accent, b.ground) >= 5. && contrast(b.text, b.ground) >= 7. && contrast(b.quiet, b.ground) >= 4.5);
                    for a in [b.cover, b.title, b.artist, b.words, b.moon, b.name] {
                        assert!(a.x >= 0. && a.y >= 0. && a.x + a.width <= b.width as f32 && a.y + a.height <= b.height as f32, "{shape:?} {a:?}");
                    }
                    let (size, rows) = set(&b, &mut Even);
                    assert!(rows.len() as f32 * size * b.row <= b.words.height && size >= 30.);
                    assert!(rows.iter().all(|r| Even.width(&r.1, size, true, false) <= b.words.width));
                }
            }
        }
        let b = board(&song(), &sets[1], Shape::Story, 0x5247d1, false);
        assert_eq!(b.lines.iter().map(|l| l.accent).collect::<Vec<_>>(), [false, false, true, true]);
        let (_, rows) = set(&b, &mut Even);
        assert_eq!(rows.iter().map(|r| r.0).collect::<Vec<_>>(), [0, 1, 2, 3], "short lines are not broken");
    }

    #[test]
    fn rows_break_where_the_script_allows() {
        let row = |t: &str| wrap(&mut Even, &Line { text: t.into(), ..Line::default() }, 20., 60., false);
        assert_eq!(row("ab cd efg"), Some(lines(&["ab cd", "efg"])));
        assert_eq!(row("abcdefghij"), None, "a word is not broken as long as smaller letters help");
        // Japanese has no spaces, and a full stop does not begin a row.
        assert_eq!(row("\u{6c34}\u{306e}\u{305d}\u{3070}\u{306b}\u{706f}\u{3002}\u{3092}"), Some(vec!["\u{6c34}\u{306e}\u{305d}\u{3070}\u{306b}".into(), "\u{706f}\u{3002}\u{3092}".into()]));
        // An accent stays with its letter even when a word has to be broken.
        assert_eq!(pieces("e\u{301}a", true), ["e\u{301}", "a"]);
        assert_eq!(one_row(&mut Even, "A very long title", 20., true, 80.), "A very\u{2026}");
    }

    #[test]
    fn a_song_from_right_to_left_stands_on_the_right() {
        let arabic = "\u{627}\u{62a}\u{631}\u{643} \u{636}\u{648}\u{621}";
        let b = board(&song(), &lines(&[arabic, arabic, "Oh"]), Shape::Square, 0x5247d1, false);
        assert!(b.rtl && b.cover.x + b.cover.width == 1000. && b.title.x + b.title.width < b.cover.x);
        assert_eq!(b.lines.iter().map(|l| l.rtl).collect::<Vec<_>>(), [true, true, false]);
        assert!(!board(&song(), &lines(&["Oh", arabic]), Shape::Square, 0, false).rtl);
    }

    #[test]
    fn it_is_drawn_and_kept() {
        let dir = std::env::temp_dir().join(format!("rillune-words-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let cover = dir.join("c.png");
        image::RgbImage::from_pixel(300, 200, image::Rgb([200, 30, 40])).save(&cover).unwrap();
        let b = board(&Track { title: "A/B?".into(), ..song() }, &lines(&["One", "Two"]), Shape::Wide, 0x5247d1, false);
        let one = save(&b, Some(&cover), &mut Even, &dir).unwrap();
        let two = save(&b, Some(&dir.join("none.jpg")), &mut Even, &dir).unwrap();
        assert!(one != two && one.extension().is_some_and(|e| e == "png") && one.parent() == Some(dir.as_path()));
        let p = image::open(&one).unwrap().to_rgb8();
        assert_eq!((p.dimensions(), p.get_pixel(170, 170).0), ((1600, 900), [200, 30, 40]));
        assert_eq!(p.get_pixel(80, 80), p.get_pixel(2, 2), "the cover's corners are round");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[cfg(windows)]
    #[test]
    fn the_system_draws_every_script() {
        let mut pen = SystemPen::new(&[]).unwrap();
        for (text, rtl) in [("Leave a light on", false), ("\u{627}\u{62a}\u{631}\u{643} \u{636}\u{648}\u{621}", true), ("\u{5e9}\u{5dc}\u{5d5}\u{5dd}", true), ("\u{6c34}\u{306e}\u{305d}\u{3070}", false), ("\u{c548}\u{b155}", false), ("\u{928}\u{92e}\u{938}\u{94d}\u{924}\u{947}", false), ("\u{e2a}\u{e27}\u{e31}\u{e2a}", false), ("\u{416}\u{430}\u{440}", false)] {
            let ink = pen.ink(text, 60., true, rtl);
            let dark = ink.cover.iter().filter(|c| **c > 128).count();
            assert!(dark > 300 && pen.width(text, 60., true, rtl) > 40., "{text}: {dark}");
            // Nothing is cut off at the sides of what was measured.
            assert!((0..ink.height).all(|y| ink.cover[(y * ink.width) as usize] == 0 && ink.cover[(y * ink.width + ink.width - 1) as usize] == 0), "{text}");
        }
        // Joined letters are narrower than the same ones apart: they were shaped.
        let joined = pen.width("\u{628}\u{628}\u{628}\u{628}", 60., false, true);
        let apart = pen.width("\u{628}", 60., false, true) * 4.;
        assert!(joined < apart * 0.8, "{joined} {apart}");
    }
}
