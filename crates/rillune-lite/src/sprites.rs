//! The pictures Classic is drawn from: small sheets in the layout the players of the late
//! nineties used, so a skin made for them fits. The skin Rillune comes with is its own, and
//! is drawn here, pixel by pixel, when the window opens.

use std::{collections::HashMap, io::Cursor};

/// A picture, 0RGB.
#[derive(Clone, Default, PartialEq)]
pub struct Sheet {
    pub w: usize,
    pub h: usize,
    pub px: Vec<u32>,
}
impl Sheet {
    pub fn new(w: usize, h: usize, colour: u32) -> Self {
        Self { w, h, px: vec![colour; w * h] }
    }
    pub fn dot(&mut self, x: i32, y: i32, c: u32) {
        if x >= 0 && y >= 0 && (x as usize) < self.w && (y as usize) < self.h {
            self.px[y as usize * self.w + x as usize] = c;
        }
    }
    pub fn at(&self, x: i32, y: i32) -> u32 {
        if x >= 0 && y >= 0 && (x as usize) < self.w && (y as usize) < self.h { self.px[y as usize * self.w + x as usize] } else { 0 }
    }
    pub fn fill(&mut self, x: i32, y: i32, w: i32, h: i32, c: u32) {
        for yy in y.max(0)..(y + h).min(self.h as i32) {
            for xx in x.max(0)..(x + w).min(self.w as i32) {
                self.px[yy as usize * self.w + xx as usize] = c;
            }
        }
    }
    /// A part of another picture put here. What lies outside either is left out.
    pub fn put(&mut self, from: &Sheet, sx: i32, sy: i32, w: i32, h: i32, x: i32, y: i32) {
        // What can be copied at all, worked out once, and then whole rows.
        let left = 0.max(-sx).max(-x);
        let right = w.min(from.w as i32 - sx).min(self.w as i32 - x);
        if left >= right {
            return;
        }
        for yy in 0.max(-sy).max(-y)..h.min(from.h as i32 - sy).min(self.h as i32 - y) {
            let a = (sy + yy) as usize * from.w + (sx + left) as usize;
            let b = (y + yy) as usize * self.w + (x + left) as usize;
            let n = (right - left) as usize;
            self.px[b..b + n].copy_from_slice(&from.px[a..a + n]);
        }
    }
    /// A raised plate, or a sunken one.
    fn plate(&mut self, x: i32, y: i32, w: i32, h: i32, face: u32, up: bool) {
        let (light, dark) = if up { (lift(face, 46), lift(face, -38)) } else { (lift(face, -38), lift(face, 46)) };
        self.fill(x, y, w, h, face);
        self.fill(x, y, w, 1, light);
        self.fill(x, y, 1, h, light);
        self.fill(x, y + h - 1, w, 1, dark);
        self.fill(x + w - 1, y, 1, h, dark);
    }
    fn letters(&mut self, text: &str, x: i32, y: i32, c: u32) {
        let mut x = x;
        for ch in text.chars() {
            glyph(ch, |gx, gy| self.dot(x + gx, y + gy, c));
            x += 6;
        }
    }
    /// The smallest letters there are, three by five, for what stands close together.
    fn mini(&mut self, text: &str, x: i32, y: i32, c: u32) {
        const DIGITS: [u16; 10] = [0x7B6F, 0x2492, 0x73E7, 0x73CF, 0x5BC9, 0x79CF, 0x79EF, 0x7292, 0x7BEF, 0x7BCF];
        for (i, ch) in text.chars().enumerate() {
            let rows = match ch {
                '0'..='9' => DIGITS[ch as usize - '0' as usize],
                'K' => 0x5BAD,
                'P' => 0x7BE4,
                'R' => 0x7BAD,
                'E' => 0x79E7,
                _ => 0,
            };
            for k in 0..15 {
                if rows >> (14 - k) & 1 == 1 {
                    self.dot(x + i as i32 * 4 + k % 3, y + k / 3, c);
                }
            }
        }
    }
    /// A little picture drawn with characters: `#` is ink.
    fn stamp(&mut self, x: i32, y: i32, rows: &[&str], c: u32) {
        for (yy, row) in rows.iter().enumerate() {
            for (xx, ch) in row.chars().enumerate() {
                if ch == '#' {
                    self.dot(x + xx as i32, y + yy as i32, c);
                }
            }
        }
    }
}

fn lift(c: u32, by: i32) -> u32 {
    let ch = |s: u32| (((c >> s & 255) as i32 + by).clamp(0, 255) as u32) << s;
    ch(16) | ch(8) | ch(0)
}
pub fn mix(a: u32, b: u32, t: f32) -> u32 {
    let ch = |s: u32| {
        let (x, y) = ((a >> s & 255) as f32, (b >> s & 255) as f32);
        ((x + (y - x) * t).round().clamp(0., 255.) as u32) << s
    };
    ch(16) | ch(8) | ch(0)
}

/// Five by seven dots a letter, columns from the left, the lowest bit on top.
#[rustfmt::skip]
const FONT: [[u8; 5]; 95] = [
    [0,0,0,0,0],[0,0,0x5F,0,0],[0,7,0,7,0],[0x14,0x7F,0x14,0x7F,0x14],[0x24,0x2A,0x7F,0x2A,0x12],[0x23,0x13,8,0x64,0x62],[0x36,0x49,0x56,0x20,0x50],[0,5,3,0,0],
    [0,0x1C,0x22,0x41,0],[0,0x41,0x22,0x1C,0],[0x2A,0x1C,0x7F,0x1C,0x2A],[8,8,0x3E,8,8],[0,0x50,0x30,0,0],[8,8,8,8,8],[0,0x60,0x60,0,0],[0x20,0x10,8,4,2],
    [0x3E,0x51,0x49,0x45,0x3E],[0,0x42,0x7F,0x40,0],[0x42,0x61,0x51,0x49,0x46],[0x21,0x41,0x45,0x4B,0x31],[0x18,0x14,0x12,0x7F,0x10],[0x27,0x45,0x45,0x45,0x39],[0x3C,0x4A,0x49,0x49,0x30],[1,0x71,9,5,3],
    [0x36,0x49,0x49,0x49,0x36],[6,0x49,0x49,0x29,0x1E],[0,0x36,0x36,0,0],[0,0x56,0x36,0,0],[8,0x14,0x22,0x41,0],[0x14,0x14,0x14,0x14,0x14],[0,0x41,0x22,0x14,8],[2,1,0x51,9,6],
    [0x32,0x49,0x79,0x41,0x3E],[0x7E,0x11,0x11,0x11,0x7E],[0x7F,0x49,0x49,0x49,0x36],[0x3E,0x41,0x41,0x41,0x22],[0x7F,0x41,0x41,0x22,0x1C],[0x7F,0x49,0x49,0x49,0x41],[0x7F,9,9,9,1],[0x3E,0x41,0x49,0x49,0x7A],
    [0x7F,8,8,8,0x7F],[0,0x41,0x7F,0x41,0],[0x20,0x40,0x41,0x3F,1],[0x7F,8,0x14,0x22,0x41],[0x7F,0x40,0x40,0x40,0x40],[0x7F,2,0xC,2,0x7F],[0x7F,4,8,0x10,0x7F],[0x3E,0x41,0x41,0x41,0x3E],
    [0x7F,9,9,9,6],[0x3E,0x41,0x51,0x21,0x5E],[0x7F,9,0x19,0x29,0x46],[0x46,0x49,0x49,0x49,0x31],[1,1,0x7F,1,1],[0x3F,0x40,0x40,0x40,0x3F],[0x1F,0x20,0x40,0x20,0x1F],[0x3F,0x40,0x38,0x40,0x3F],
    [0x63,0x14,8,0x14,0x63],[7,8,0x70,8,7],[0x61,0x51,0x49,0x45,0x43],[0,0x7F,0x41,0x41,0],[2,4,8,0x10,0x20],[0,0x41,0x41,0x7F,0],[4,2,1,2,4],[0x40,0x40,0x40,0x40,0x40],
    [0,1,2,4,0],[0x20,0x54,0x54,0x54,0x78],[0x7F,0x48,0x44,0x44,0x38],[0x38,0x44,0x44,0x44,0x20],[0x38,0x44,0x44,0x48,0x7F],[0x38,0x54,0x54,0x54,0x18],[8,0x7E,9,1,2],[0xC,0x52,0x52,0x52,0x3E],
    [0x7F,8,4,4,0x78],[0,0x44,0x7D,0x40,0],[0x20,0x40,0x44,0x3D,0],[0x7F,0x10,0x28,0x44,0],[0,0x41,0x7F,0x40,0],[0x7C,4,0x18,4,0x78],[0x7C,8,4,4,0x78],[0x38,0x44,0x44,0x44,0x38],
    [0x7C,0x14,0x14,0x14,8],[8,0x14,0x14,0x18,0x7C],[0x7C,8,4,4,8],[0x48,0x54,0x54,0x54,0x20],[4,0x3F,0x44,0x40,0x20],[0x3C,0x40,0x40,0x20,0x7C],[0x1C,0x20,0x40,0x20,0x1C],[0x3C,0x40,0x30,0x40,0x3C],
    [0x44,0x28,0x10,0x28,0x44],[0xC,0x50,0x50,0x50,0x3C],[0x44,0x64,0x54,0x4C,0x44],[0,8,0x36,0x41,0],[0,0,0x7F,0,0],[0,0x41,0x36,8,0],[0x10,8,8,0x10,8],
];
/// A letter without its accents, as the old players had to write it.
pub fn plain(c: char) -> char {
    match c {
        'À'..='Å' | 'Ā' | 'Ă' | 'Ą' => 'A',
        'à'..='å' | 'ā' | 'ă' | 'ą' => 'a',
        'Ç' | 'Ć' | 'Č' => 'C',
        'ç' | 'ć' | 'č' => 'c',
        'Ð' | 'Đ' | 'Ď' => 'D',
        'ð' | 'đ' | 'ď' => 'd',
        'È'..='Ë' | 'Ē' | 'Ę' | 'Ě' => 'E',
        'è'..='ë' | 'ē' | 'ę' | 'ě' => 'e',
        'Ğ' => 'G',
        'ğ' => 'g',
        'Ì'..='Ï' | 'İ' => 'I',
        'ì'..='ï' | 'ı' => 'i',
        'Ł' => 'L',
        'ł' => 'l',
        'Ñ' | 'Ń' | 'Ň' => 'N',
        'ñ' | 'ń' | 'ň' => 'n',
        'Ò'..='Ö' | 'Ø' | 'Ő' => 'O',
        'ò'..='ö' | 'ø' | 'ő' => 'o',
        'Ř' => 'R',
        'ř' => 'r',
        'Ś' | 'Š' | 'Ş' | 'Ș' => 'S',
        'ś' | 'š' | 'ş' | 'ș' => 's',
        'Ť' | 'Ţ' | 'Ț' => 'T',
        'ť' | 'ţ' | 'ț' => 't',
        'Ù'..='Ü' | 'Ů' | 'Ű' => 'U',
        'ù'..='ü' | 'ů' | 'ű' => 'u',
        'Ý' => 'Y',
        'ý' | 'ÿ' => 'y',
        'Ź' | 'Ż' | 'Ž' => 'Z',
        'ź' | 'ż' | 'ž' => 'z',
        '‘' | '’' | '´' => '\'',
        '“' | '”' => '"',
        '–' | '—' => '-',
        '…' => '.',
        '\u{a0}' => ' ',
        c => c,
    }
}
/// Every dot of a letter. One the font does not have is a small box.
pub fn glyph(c: char, mut dot: impl FnMut(i32, i32)) {
    let columns = match FONT.get((plain(c) as usize).wrapping_sub(32)) {
        Some(g) => *g,
        None => [0x7F, 0x41, 0x41, 0x41, 0x7F],
    };
    for (x, column) in columns.iter().enumerate() {
        for y in 0..7 {
            if column >> y & 1 == 1 {
                dot(x as i32, y);
            }
        }
    }
}

/// Everything Classic is drawn from.
#[derive(Clone)]
pub struct Skin {
    pub main: Sheet,
    pub title: Sheet,
    pub buttons: Sheet,
    pub numbers: Sheet,
    /// The small letters. None: they are drawn with the font, in the display's colour.
    pub text: Option<Sheet>,
    pub seek: Sheet,
    pub volume: Sheet,
    pub balance: Sheet,
    pub mono: Sheet,
    pub state: Sheet,
    pub shuffle: Sheet,
    pub eq: Sheet,
    pub list: Sheet,
    /// The analyser's colours: ground, dots, sixteen for the bars from the top, the
    /// oscilloscope's five, and the peaks.
    pub vis: [u32; 24],
    /// The list's: a song, the one on, the ground, the chosen one's ground.
    pub songs: [u32; 4],
    pub own: bool,
}

const FACE: u32 = 0x34384e;
const DEEP: u32 = 0x1c1e2c;
const INK: u32 = 0xc8cde0;
const GREEN: u32 = 0x20e840;
const DIM: u32 = 0x0a3412;
const STEEL: u32 = 0x8088a8;

/// Brushed metal, lit from above.
fn metal(s: &mut Sheet, x: i32, y: i32, w: i32, h: i32) {
    for yy in 0..h {
        let t = yy as f32 / h.max(1) as f32;
        for xx in 0..w {
            let grain = ((xx * 7 + yy * 13 + (xx * yy) % 5) % 4) as i32 - 1;
            s.dot(x + xx, y + yy, lift(mix(0x40455e, 0x2a2d40, t), grain * 2));
        }
    }
}
fn frame(s: &mut Sheet, x: i32, y: i32, w: i32, h: i32) {
    metal(s, x, y, w, h);
    s.fill(x, y, w, 1, 0x6a7090);
    s.fill(x, y, 1, h, 0x6a7090);
    s.fill(x, y + h - 1, w, 1, 0x12131c);
    s.fill(x + w - 1, y, 1, h, 0x12131c);
    s.fill(x + 1, y + h - 2, w - 2, 1, 0x1e2030);
    s.fill(x + w - 2, y + 1, 1, h - 2, 0x1e2030);
}
fn well(s: &mut Sheet, x: i32, y: i32, w: i32, h: i32) {
    s.plate(x - 1, y - 1, w + 2, h + 2, 0x000000, false);
    s.fill(x - 1, y - 1, w + 2, 1, 0x10111a);
    s.fill(x - 1, y - 1, 1, h + 2, 0x10111a);
    s.fill(x - 1, y + h, w + 2, 1, 0x565c78);
    s.fill(x + w, y - 1, 1, h + 2, 0x565c78);
    s.fill(x, y, w, h, 0x000000);
}
fn bar(s: &mut Sheet, x: i32, y: i32, name: &str, on: bool) {
    frame(s, x, y, 275, 14);
    let (line, word) = if on { (0xd8b84a, 0xf4f0dc) } else { (0x5a6080, 0x9098b4) };
    let w = name.len() as i32 * 6;
    let mid = x + 137;
    for (a, b) in [(x + 18, mid - w / 2 - 5), (mid + w / 2 + 4, x + 240)] {
        for k in [4, 8] {
            s.fill(a, y + k, b - a, 1, line);
            s.fill(a, y + k + 1, b - a, 1, 0x14151f);
        }
    }
    s.letters(name, mid - w / 2, y + 3, 0x0c0d14);
    s.letters(name, mid - w / 2, y + 2, word);
}
fn small(s: &mut Sheet, x: i32, y: i32, rows: &[&str], down: bool) {
    s.plate(x, y, 9, 9, if down { DEEP } else { FACE }, !down);
    s.stamp(x + 2, y + 2, rows, if down { GREEN } else { INK });
}

impl Skin {
    /// The one Rillune comes with.
    pub fn own() -> Self {
        let mut main = Sheet::new(275, 116, 0);
        frame(&mut main, 0, 0, 275, 116);
        // The display: time and analyser on the left, the title and the lamps on the right.
        well(&mut main, 10, 22, 92, 44);
        well(&mut main, 110, 24, 155, 12);
        well(&mut main, 110, 41, 17, 9);
        well(&mut main, 155, 41, 13, 9);
        main.letters("kbps", 130, 42, STEEL);
        main.letters("kHz", 171, 42, STEEL);
        for x in (36..106).step_by(2) {
            main.dot(x, 61, 0x0c1a10);
        }
        main.plate(105, 55, 72, 16, 0x2a2d40, false);
        main.plate(175, 55, 42, 16, 0x2a2d40, false);
        main.plate(14, 70, 252, 14, 0x20222f, false);
        main.plate(14, 86, 118, 22, 0x2a2d40, false);

        let mut title = Sheet::new(344, 87, 0);
        small(&mut title, 0, 0, &["#####", "#...#", "#####", ".....", "#####"], false);
        small(&mut title, 0, 9, &["#####", "#...#", "#####", ".....", "#####"], true);
        small(&mut title, 9, 0, &[".....", ".....", ".....", "#####", "#####"], false);
        small(&mut title, 9, 9, &[".....", ".....", ".....", "#####", "#####"], true);
        small(&mut title, 18, 0, &["#...#", ".#.#.", "..#..", ".#.#.", "#...#"], false);
        small(&mut title, 18, 9, &["#...#", ".#.#.", "..#..", ".#.#.", "#...#"], true);
        small(&mut title, 0, 18, &["#####", "#####", ".....", ".....", "....."], false);
        small(&mut title, 9, 18, &["#####", "#####", ".....", ".....", "....."], true);
        small(&mut title, 0, 27, &["#####", "#...#", "#...#", "#...#", "#####"], false);
        small(&mut title, 9, 27, &["#####", "#...#", "#...#", "#...#", "#####"], true);
        bar(&mut title, 27, 0, "RILLUNE", true);
        bar(&mut title, 27, 15, "RILLUNE", false);
        bar(&mut title, 27, 29, "", true);
        bar(&mut title, 27, 42, "", false);
        for (i, (letter, on)) in ["O", "L", "S", "W", "F"].iter().flat_map(|l| [(l, false), (l, true)]).enumerate() {
            // The column of letters beside the display, dark and lit.
            let (col, row) = (304 + 9 * (i as i32 % 2), (i / 2) as i32);
            title.fill(col, row * 9, 8, 9, 0x000000);
            title.letters(letter, col + 1, row * 9 + 1, if on { GREEN } else { 0x3c5a48 });
        }

        let mut buttons = Sheet::new(136, 36, FACE);
        let signs: [&[&str]; 6] = [
            &["#....#", "#...##", "#..###", "#.####", "#..###", "#...##", "#....#"],
            &["#.....", "##....", "###...", "####..", "###...", "##....", "#....."],
            &["##..##", "##..##", "##..##", "##..##", "##..##", "##..##", "##..##"],
            &["######", "######", "######", "######", "######", "######", "######"],
            &["#....#", "##...#", "###..#", "####.#", "###..#", "##...#", "#....#"],
            &["...#...", "..###..", ".#####.", "#######", ".......", "#######", "#######"],
        ];
        for (i, sign) in signs.iter().enumerate() {
            let (x, w, h) = if i == 5 { (114, 22, 16) } else { (i as i32 * 23, if i == 4 { 22 } else { 23 }, 18) };
            for (y, down) in [(0, false), (if i == 5 { 16 } else { 18 }, true)] {
                buttons.plate(x, y, w, h, if down { 0x2a2d40 } else { 0x484e6a }, !down);
                let nudge = i32::from(down);
                let (sx, sy) = (x + (w - 7) / 2 + nudge, y + (h - 7) / 2 + nudge);
                buttons.stamp(sx + 1, sy + 1, sign, 0x14151f);
                buttons.stamp(sx, sy, sign, if down { GREEN } else { 0xe8ecf8 });
            }
        }

        let mut numbers = Sheet::new(108, 13, 0);
        for d in 0..10 {
            digit(&mut numbers, d * 9, d as usize);
        }
        numbers.fill(92 + 10, 6, 5, 1, GREEN);

        let mut seek = Sheet::new(307, 10, 0);
        seek.fill(0, 0, 248, 10, 0x20222f);
        seek.fill(2, 3, 244, 4, 0x0a0b10);
        seek.fill(2, 6, 244, 1, 0x3c4058);
        for (x, down) in [(248, false), (278, true)] {
            seek.plate(x, 0, 29, 10, if down { 0xa8944a } else { 0x8a7c48 }, true);
            for k in [12, 14, 16] {
                seek.fill(x + k, 2, 1, 6, 0x3a3418);
            }
        }
        let slide = |w: i32, middle: bool| {
            let mut s = Sheet::new(w as usize + 20, 433, 0x2a2d40);
            for f in 0..28 {
                let t = f as f32 / 27.;
                let c = if t < 0.5 { mix(0x1c8a34, 0xd8c83a, t * 2.) } else { mix(0xd8c83a, 0xe0462a, t * 2. - 1.) };
                let x = if middle { 9 } else { 0 };
                let y = f * 15;
                s.fill(x, y, w, 13, 0x2a2d40);
                s.fill(x + 2, y + 4, w - 4, 5, 0x0a0b10);
                s.fill(x + 3, y + 5, w - 6, 3, mix(0x101218, c, 0.35 + 0.65 * t));
            }
            for (x, down) in [(15, false), (0, true)] {
                s.plate(x, 422, 14, 11, if down { 0x6a7298 } else { 0x565c78 }, true);
                s.fill(x + 6, 424, 2, 7, 0x1c1e2c);
            }
            s
        };
        let mut mono = Sheet::new(56, 24, FACE);
        for (y, c) in [(0, GREEN), (12, 0x4a5070)] {
            metal(&mut mono, 0, y, 56, 12);
            mono.letters("ster", 1, y + 3, c);
            mono.letters("mono", 31, y + 3, c);
        }
        let mut state = Sheet::new(42, 9, 0);
        state.stamp(1, 1, &["##...", "###..", "####.", "#####", "####.", "###..", "##..."], GREEN);
        state.stamp(10, 1, &["##.##", "##.##", "##.##", "##.##", "##.##", "##.##", "##.##"], GREEN);
        state.stamp(19, 1, &[".....", "#####", "#####", "#####", "#####", "#####", "....."], GREEN);

        let mut shuffle = Sheet::new(92, 85, FACE);
        let lamp = |s: &mut Sheet, x: i32, y: i32, w: i32, h: i32, name: &str, on: bool, down: bool| {
            s.plate(x, y, w, h, if down { 0x2a2d40 } else { 0x40455e }, !down);
            s.letters(name, x + (w - name.len() as i32 * 6 + 1) / 2, y + (h - 7) / 2, if on { GREEN } else { 0xa8b0cc });
        };
        for (y, on, down) in [(0, false, false), (15, false, true), (30, true, false), (45, true, true)] {
            lamp(&mut shuffle, 0, y, 28, 15, "REP", on, down);
            lamp(&mut shuffle, 28, y, 47, 15, "SHUFFLE", on, down);
        }
        for (x, y, on, down) in [(0, 61, false, false), (46, 61, false, true), (0, 73, true, false), (46, 73, true, true)] {
            lamp(&mut shuffle, x, y, 23, 12, "EQ", on, down);
            lamp(&mut shuffle, x + 23, y, 23, 12, "PL", on, down);
        }

        let mut eq = Sheet::new(275, 315, 0);
        frame(&mut eq, 0, 0, 275, 116);
        well(&mut eq, 86, 17, 113, 19);
        for (i, name) in ["PRE", "60", "170", "310", "600", "1K", "3K", "6K", "12K", "14K", "16K"].iter().enumerate() {
            // The bands' own pitches, as the engine has them.
            let name = if i == 0 { name } else { ["31", "62", "125", "250", "500", "1K", "2K", "4K", "8K", "16K"][i - 1] };
            let x = if i == 0 { 21 } else { 60 + 18 * i as i32 };
            eq.mini(name, x + 7 - name.len() as i32 * 2, 106, STEEL);
        }
        eq.letters("+12", 44, 37, STEEL);
        eq.letters("0", 50, 66, STEEL);
        eq.letters("-12", 44, 95, STEEL);
        bar(&mut eq, 0, 134, "EQUALIZER", true);
        bar(&mut eq, 0, 149, "EQUALIZER", false);
        small(&mut eq, 0, 116, &["#...#", ".#.#.", "..#..", ".#.#.", "#...#"], false);
        small(&mut eq, 0, 125, &["#...#", ".#.#.", "..#..", ".#.#.", "#...#"], true);
        for (x, on, down) in [(10, false, false), (128, false, true), (69, true, false), (187, true, true)] {
            lamp(&mut eq, x, 119, 26, 12, "ON", on, down);
            lamp(&mut eq, x + 26, 119, 32, 12, "AUTO", on, down);
        }
        for f in 0..28 {
            let (x, y) = (13 + (f % 14) * 15, 164 + (f / 14) * 65);
            metal(&mut eq, x, y, 15, 65);
            eq.fill(x + 4, y + 1, 6, 62, 0x0a0b10);
            eq.fill(x + 10, y + 1, 1, 62, 0x565c78);
            let t = f as f32 / 27.;
            let c = if t < 0.5 { mix(0x28b048, 0xe0cc3c, t * 2.) } else { mix(0xe0cc3c, 0xe84828, t * 2. - 1.) };
            eq.fill(x + 6, y + 3, 2, 58, c);
        }
        for (y, down) in [(164, false), (176, true)] {
            eq.plate(0, y, 11, 11, if down { 0xa8944a } else { 0x8a7c48 }, true);
            eq.fill(2, y + 5, 7, 1, 0x3a3418);
            lamp(&mut eq, 224, y, 44, 12, "PRESETS", false, down);
        }
        eq.fill(0, 294, 113, 19, 0);
        for x in (0..113).step_by(2) {
            eq.dot(x, 303, 0x14401e);
        }
        for y in 0..19 {
            let t = y as f32 / 18.;
            eq.fill(115, 294 + y, 1, 1, if t < 0.5 { mix(0xe84828, 0xe0cc3c, t * 2.) } else { mix(0xe0cc3c, 0x28b048, t * 2. - 1.) });
        }
        eq.fill(0, 314, 113, 1, 0x4a6a50);

        let mut list = Sheet::new(280, 186, 0);
        for (y, on) in [(0, true), (21, false)] {
            let mut strip = Sheet::new(275, 20, 0);
            frame(&mut strip, 0, 0, 275, 24);
            let line = if on { 0xd8b84a } else { 0x5a6080 };
            for k in [6, 10] {
                strip.fill(0, k, 275, 1, line);
                strip.fill(0, k + 1, 275, 1, 0x14151f);
            }
            list.put(&strip, 1, 0, 25, 20, 0, y);
            list.fill(0, y, 1, 20, 0x6a7090);
            list.put(&strip, 40, 0, 100, 20, 26, y);
            list.put(&strip, 40, 0, 25, 20, 127, y);
            list.put(&strip, 250, 0, 25, 20, 153, y);
            let name = "PLAYLIST";
            list.fill(26 + 20, y + 4, 60, 11, FACE);
            list.letters(name, 26 + 26, y + 5, 0x0c0d14);
            list.letters(name, 26 + 26, y + 4, if on { 0xf4f0dc } else { 0x9098b4 });
            small(&mut list, 153 + 13, y + 3, &["#...#", ".#.#.", "..#..", ".#.#.", "#...#"], false);
        }
        metal(&mut list, 0, 42, 12, 29);
        list.fill(0, 42, 1, 29, 0x6a7090);
        list.fill(11, 42, 1, 29, 0x10111a);
        metal(&mut list, 31, 42, 20, 29);
        list.fill(31, 42, 1, 29, 0x565c78);
        list.fill(50, 42, 1, 29, 0x12131c);
        list.fill(36, 42, 8, 29, 0x0a0b10);
        for (x, down) in [(52, false), (61, true)] {
            list.plate(x, 53, 8, 18, if down { 0xa8944a } else { 0x8a7c48 }, true);
            list.fill(x + 2, 61, 4, 1, 0x3a3418);
        }
        for (x, w) in [(0, 125), (126, 150), (179, 25)] {
            let y = if x == 179 { 0 } else { 72 };
            metal(&mut list, x, y, w, 38);
            list.fill(x, y, w, 1, 0x10111a);
            list.fill(x, y + 1, w, 1, 0x565c78);
            list.fill(x, y + 37, w, 1, 0x12131c);
        }
        list.fill(0, 72, 1, 38, 0x6a7090);
        list.fill(275, 72, 1, 38, 0x12131c);
        for (i, name) in ["ADD", "REM", "FIND", "CLR"].iter().enumerate() {
            let x = 11 + 29 * i as i32;
            list.plate(x, 72 + 8, 27, 18, 0x484e6a, true);
            list.letters(name, x + (27 - name.len() as i32 * 6 + 1) / 2, 72 + 13, 0xe8ecf8);
        }
        well(&mut list, 126 + 8, 72 + 10, 94, 11);

        let mut vis = [0u32; 24];
        vis[1] = 0x0c2412;
        for i in 0..16 {
            let t = i as f32 / 15.;
            vis[2 + i] = if t < 0.4 { mix(0xe84020, 0xe8d040, t / 0.4) } else { mix(0xe8d040, 0x18a038, (t - 0.4) / 0.6) };
        }
        for (i, v) in vis.iter_mut().enumerate().skip(18).take(5) {
            *v = mix(0xe8f8e8, GREEN, (i - 18) as f32 / 4.);
        }
        vis[23] = 0xb8c0d0;
        Self {
            main,
            title,
            buttons,
            numbers,
            text: None,
            seek,
            volume: slide(68, false),
            balance: slide(38, true),
            mono,
            state,
            shuffle,
            eq,
            list,
            vis,
            songs: [0x20e840, 0xf4f8ff, 0x000000, 0x1c2a6a],
            own: true,
        }
    }

    /// The colour the display writes in.
    pub fn lcd(&self) -> u32 {
        self.songs[0]
    }

    /// A skin file as it was shared in those days: a zip with the sheets in it. What a
    /// skin leaves out stays our own.
    pub fn read(bytes: &[u8]) -> anyhow::Result<Self> {
        let files = unzip(bytes)?;
        let sheet = |name: &str, least: (usize, usize)| -> Option<Sheet> {
            let s = files.get(&format!("{name}.bmp")).and_then(|b| picture(b))?;
            (s.w >= least.0 && s.h >= least.1).then_some(s)
        };
        let mut skin = Self::own();
        skin.main = sheet("main", (200, 100)).ok_or_else(|| anyhow::anyhow!("That file is not a skin Classic can read."))?;
        skin.own = false;
        if let Some(s) = sheet("titlebar", (275, 29)) {
            skin.title = s;
        }
        if let Some(s) = sheet("cbuttons", (114, 36)) {
            skin.buttons = s;
        }
        if let Some(s) = sheet("nums_ex", (90, 13)).or_else(|| sheet("numbers", (90, 13))) {
            skin.numbers = s;
        }
        skin.text = sheet("text", (150, 12));
        if let Some(s) = sheet("posbar", (248, 8)) {
            skin.seek = s;
        }
        if let Some(s) = sheet("volume", (60, 405)) {
            // Where there is no picture for the balance, the volume's is it, as ever.
            skin.balance = s.clone();
            skin.volume = s;
        }
        if let Some(s) = sheet("balance", (40, 405)) {
            skin.balance = s;
        }
        if let Some(s) = sheet("monoster", (50, 20)) {
            skin.mono = s;
        }
        if let Some(s) = sheet("playpaus", (27, 9)) {
            skin.state = s;
        }
        if let Some(s) = sheet("shufrep", (75, 60)) {
            skin.shuffle = s;
        }
        if let Some(s) = sheet("eqmain", (275, 290)) {
            skin.eq = s;
        }
        if let Some(s) = sheet("pledit", (270, 110)) {
            skin.list = s;
        }
        if let Some(text) = files.get("viscolor.txt") {
            for (slot, line) in skin.vis.iter_mut().zip(String::from_utf8_lossy(text).lines()) {
                let n: Vec<u32> = line.split(|c: char| !c.is_ascii_digit()).filter(|p| !p.is_empty()).take(3).filter_map(|p| p.parse().ok()).collect();
                if let [r, g, b] = n[..] {
                    *slot = r.min(255) << 16 | g.min(255) << 8 | b.min(255);
                }
            }
        }
        if let Some(text) = files.get("pledit.txt") {
            for line in String::from_utf8_lossy(text).lines() {
                let Some((key, value)) = line.split_once('=') else { continue };
                let colour = u32::from_str_radix(value.trim().trim_start_matches('#'), 16).ok().filter(|c| *c <= 0xFFFFFF);
                let slot = match key.trim().to_ascii_lowercase().as_str() {
                    "normal" => 0,
                    "current" => 1,
                    "normalbg" => 2,
                    "selectedbg" => 3,
                    _ => continue,
                };
                if let Some(c) = colour {
                    skin.songs[slot] = c;
                }
            }
        }
        Ok(skin)
    }
}

/// A digit of seven bars, nine by thirteen.
fn digit(s: &mut Sheet, x: i32, d: usize) {
    const BARS: [u8; 10] = [0b1110111, 0b0100100, 0b1011101, 0b1101101, 0b0101110, 0b1101011, 0b1111011, 0b0100101, 0b1111111, 0b1101111];
    // Bars: top, upper left, upper right, middle, lower left, lower right, bottom.
    let place = [(1, 0, 6, 1), (0, 1, 1, 5), (7, 1, 1, 5), (1, 6, 6, 1), (0, 7, 1, 5), (7, 7, 1, 5), (1, 12, 6, 1)];
    for (i, (bx, by, w, h)) in place.into_iter().enumerate() {
        let on = BARS[d] >> i & 1 == 1;
        s.fill(x + bx, by, w, h, if on { GREEN } else { DIM });
    }
}

fn picture(bytes: &[u8]) -> Option<Sheet> {
    let mut reader = image::ImageReader::with_format(Cursor::new(bytes), image::ImageFormat::Bmp);
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(2048);
    limits.max_image_height = Some(2048);
    limits.max_alloc = Some(32 << 20);
    reader.limits(limits);
    let rgb = reader.decode().ok()?.to_rgb8();
    let px = rgb.pixels().map(|p| u32::from(p[0]) << 16 | u32::from(p[1]) << 8 | u32::from(p[2])).collect();
    Some(Sheet { w: rgb.width() as usize, h: rgb.height() as usize, px })
}

/// The files of a zip that a skin may have, by their names in small letters and without
/// their folders. Nothing is written anywhere, and nothing large is unpacked.
fn unzip(bytes: &[u8]) -> anyhow::Result<HashMap<String, Vec<u8>>> {
    const MOST: usize = 4 << 20;
    let bad = || anyhow::anyhow!("That skin file is damaged.");
    anyhow::ensure!(bytes.len() >= 22 && bytes.len() <= 16 << 20, bad());
    let u16_at = |i: usize| bytes.get(i..i + 2).map(|b| u16::from_le_bytes([b[0], b[1]]) as usize);
    let u32_at = |i: usize| bytes.get(i..i + 4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]) as usize);
    let end = (0..=bytes.len() - 22).rev().take(70_000).find(|i| bytes[*i..].starts_with(b"PK\x05\x06")).ok_or_else(bad)?;
    let count = u16_at(end + 10).ok_or_else(bad)?.min(256);
    let mut at = u32_at(end + 16).ok_or_else(bad)?;
    let mut out = HashMap::new();
    let mut whole = 0usize;
    for _ in 0..count {
        if !bytes.get(at..).is_some_and(|b| b.starts_with(b"PK\x01\x02")) {
            break;
        }
        let (method, packed, full) = (u16_at(at + 10).ok_or_else(bad)?, u32_at(at + 20).ok_or_else(bad)?, u32_at(at + 24).ok_or_else(bad)?);
        let (name, extra, note) = (u16_at(at + 28).ok_or_else(bad)?, u16_at(at + 30).ok_or_else(bad)?, u16_at(at + 32).ok_or_else(bad)?);
        let start = u32_at(at + 42).ok_or_else(bad)?;
        let named = bytes.get(at + 46..at + 46 + name).ok_or_else(bad)?;
        let file = String::from_utf8_lossy(named).to_ascii_lowercase();
        let file = file.rsplit(['/', '\\']).next().unwrap_or_default().to_owned();
        at += 46 + name + extra + note;
        if !(file.ends_with(".bmp") || file.ends_with(".txt")) || full > MOST || packed > MOST {
            continue;
        }
        whole += full;
        anyhow::ensure!(whole <= 32 << 20, bad());
        let (Some(n), Some(e)) = (u16_at(start.saturating_add(26)), u16_at(start.saturating_add(28))) else { continue };
        let Some(data) = start.checked_add(30 + n + e).and_then(|from| bytes.get(from..from.checked_add(packed)?)) else { continue };
        let unpacked = match method {
            0 => data.to_vec(),
            8 => match miniz_oxide::inflate::decompress_to_vec_with_limit(data, MOST) {
                Ok(v) => v,
                Err(_) => continue,
            },
            _ => continue,
        };
        out.insert(file, unpacked);
    }
    Ok(out)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub(crate) fn bmp(w: i32, h: i32, c: [u8; 3]) -> Vec<u8> {
        let row = ((w * 3 + 3) / 4 * 4) as usize;
        let mut b = Vec::from(*b"BM");
        b.extend((54 + row as u32 * h as u32).to_le_bytes());
        b.extend([0; 4]);
        b.extend(54u32.to_le_bytes());
        b.extend(40u32.to_le_bytes());
        b.extend(w.to_le_bytes());
        b.extend(h.to_le_bytes());
        b.extend([1, 0, 24, 0]);
        b.extend([0; 24]);
        for _ in 0..h {
            let mut line: Vec<u8> = (0..w).flat_map(|_| [c[2], c[1], c[0]]).collect();
            line.resize(row, 0);
            b.extend(line);
        }
        b
    }
    pub(crate) fn zip(files: &[(&str, Vec<u8>)]) -> Vec<u8> {
        let (mut out, mut list) = (Vec::new(), Vec::new());
        for (name, data) in files {
            let packed = miniz_oxide::deflate::compress_to_vec(data, 6);
            let start = out.len() as u32;
            let sizes = |v: &mut Vec<u8>| {
                v.extend([20, 0, 0, 0, 8, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
                v.extend((packed.len() as u32).to_le_bytes());
                v.extend((data.len() as u32).to_le_bytes());
                v.extend((name.len() as u16).to_le_bytes());
                v.extend([0, 0]);
            };
            out.extend(*b"PK\x03\x04");
            sizes(&mut out);
            out.extend(name.as_bytes());
            out.extend(&packed);
            list.extend(*b"PK\x01\x02\x14\x00");
            sizes(&mut list);
            list.extend([0; 10]);
            list.extend(start.to_le_bytes());
            list.extend(name.as_bytes());
        }
        let (at, long, n) = (out.len() as u32, list.len() as u32, files.len() as u16);
        out.extend(list);
        out.extend(*b"PK\x05\x06\0\0\0\0");
        out.extend(n.to_le_bytes());
        out.extend(n.to_le_bytes());
        out.extend(long.to_le_bytes());
        out.extend(at.to_le_bytes());
        out.extend([0, 0]);
        out
    }

    #[test]
    fn a_skin_file_is_read_and_what_it_leaves_out_stays_our_own() {
        let file = zip(&[
            ("Some Skin/MAIN.BMP", bmp(275, 116, [10, 20, 30])),
            ("CButtons.bmp", bmp(136, 36, [200, 0, 0])),
            ("posbar.bmp", bmp(8, 8, [1, 1, 1])),
            ("viscolor.txt", b"1,2,3, // ground\n 255 , 0,0\n".to_vec()),
            ("PLEDIT.TXT", b"[Text]\r\nNormal=#00FF80\r\nCurrent=#FFFFFF\r\nNormalBG=#000010\r\nSelectedBG=zz\r\n".to_vec()),
            ("readme.exe", b"nothing".to_vec()),
        ]);
        let skin = Skin::read(&file).unwrap();
        let own = Skin::own();
        assert_eq!((skin.main.at(5, 5), skin.buttons.at(3, 3)), (0x0A141E, 0xC80000));
        assert!(skin.seek == own.seek, "a sheet too small to be one is not used");
        assert!(skin.eq == own.eq && !skin.own);
        assert_eq!((skin.vis[0], skin.vis[1], skin.vis[2]), (0x010203, 0xFF0000, own.vis[2]));
        assert_eq!(skin.songs, [0x00FF80, 0xFFFFFF, 0x000010, own.songs[3]]);
    }

    #[test]
    fn a_damaged_or_hostile_skin_file_is_refused_and_harms_nothing() {
        let good = zip(&[("main.bmp", bmp(275, 116, [1, 2, 3]))]);
        assert!(Skin::read(&good).is_ok());
        assert!(Skin::read(b"").is_err() && Skin::read(b"hello").is_err() && Skin::read(&[0; 4096]).is_err());
        assert!(Skin::read(&zip(&[("readme.txt", b"no pictures".to_vec())])).is_err());
        // Four megabytes of nothing, packed into four thousand bytes, over and over.
        let bomb = zip(&[("main.bmp", vec![0; 9 << 20]), ("text.bmp", vec![0; 9 << 20])]);
        assert!(Skin::read(&bomb).is_err());
        let mut rng = fastrand::Rng::with_seed(7);
        for _ in 0..3000 {
            let mut broken = good.clone();
            for _ in 0..rng.usize(1..12) {
                let i = rng.usize(..broken.len());
                broken[i] = rng.u8(..);
            }
            broken.truncate(rng.usize(..=broken.len()));
            let _ = Skin::read(&broken);
        }
    }

    #[test]
    fn names_from_anywhere_can_be_written() {
        assert_eq!("Željko Čučić – “Ünï”".chars().map(plain).collect::<String>(), "Zeljko Cucic - \"Uni\"");
        let mut dots = 0;
        glyph('字', |_, _| dots += 1);
        assert!(dots > 0);
    }
}
