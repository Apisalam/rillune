//! A tiny painter over a 0RGB framebuffer: filled rectangles, one-pixel bevels and
//! anti-aliased text from fontdue, all in window points scaled to device pixels.
//! Everything the classic window draws is one of these, which is why it needs no
//! GPU and almost no memory.

use std::collections::HashMap;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}
impl Rect {
    pub fn new(x: f32, y: f32, w: f32, h: f32) -> Self {
        Self { x, y, w, h }
    }
    pub fn contains(&self, px: f32, py: f32) -> bool {
        px >= self.x && px < self.x + self.w && py >= self.y && py < self.y + self.h
    }
}

/// Glyphs rasterised once per size and kept: a classic window shows a few dozen
/// distinct characters at two or three sizes.
pub struct Fonts {
    font: fontdue::Font,
    cache: HashMap<(char, u32), (fontdue::Metrics, Vec<u8>)>,
}
impl Fonts {
    pub fn new(bytes: &'static [u8]) -> Self {
        let font = fontdue::Font::from_bytes(bytes, fontdue::FontSettings::default())
            .expect("the embedded font reads");
        Self { font, cache: HashMap::new() }
    }
    fn glyph(&mut self, c: char, px: f32) -> &(fontdue::Metrics, Vec<u8>) {
        let key = (c, (px * 4.).round() as u32);
        let font = &self.font;
        self.cache.entry(key).or_insert_with(|| font.rasterize(c, px))
    }
    /// How wide `text` is at `px` device pixels.
    pub fn width(&mut self, text: &str, px: f32) -> f32 {
        text.chars().map(|c| self.glyph(c, px).0.advance_width).sum()
    }
}

pub struct Painter<'a> {
    pub buf: &'a mut [u32],
    pub w: usize,
    pub h: usize,
    pub scale: f32,
}

fn blend(dst: u32, src: u32, a: u32) -> u32 {
    if a >= 255 {
        return src;
    }
    let mix = |shift: u32| {
        let d = (dst >> shift) & 0xff;
        let s = (src >> shift) & 0xff;
        ((s * a + d * (255 - a)) / 255) << shift
    };
    mix(16) | mix(8) | mix(0)
}

impl Painter<'_> {
    fn px(&self, v: f32) -> i32 {
        (v * self.scale).round() as i32
    }
    pub fn clear(&mut self, color: u32) {
        self.buf.fill(color);
    }
    /// A filled rectangle in window points.
    pub fn fill(&mut self, r: Rect, color: u32) {
        let (x0, y0) = (self.px(r.x).max(0), self.px(r.y).max(0));
        let (x1, y1) = (
            self.px(r.x + r.w).min(self.w as i32),
            self.px(r.y + r.h).min(self.h as i32),
        );
        for y in y0..y1 {
            let row = y as usize * self.w;
            self.buf[row + x0 as usize..row + x1.max(x0) as usize].fill(color);
        }
    }
    /// A raised (or, with `inset`, sunken) one-pixel bevel around a face.
    pub fn bevel(&mut self, r: Rect, face: u32, light: u32, dark: u32, inset: bool) {
        self.fill(r, face);
        let (top, bottom) = if inset { (dark, light) } else { (light, dark) };
        let t = 1. / self.scale;
        self.fill(Rect::new(r.x, r.y, r.w, t), top);
        self.fill(Rect::new(r.x, r.y, t, r.h), top);
        self.fill(Rect::new(r.x, r.y + r.h - t, r.w, t), bottom);
        self.fill(Rect::new(r.x + r.w - t, r.y, t, r.h), bottom);
    }
    /// Text with its baseline at `y`, clipped at `right`. Returns where it ended.
    #[allow(clippy::too_many_arguments)]
    pub fn text(&mut self, fonts: &mut Fonts, text: &str, x: f32, y: f32, size: f32, color: u32, right: f32) -> f32 {
        let px = size * self.scale;
        let mut pen = self.px(x) as f32;
        let base = self.px(y);
        let limit = self.px(right);
        for c in text.chars() {
            let (m, bitmap) = fonts.glyph(c, px).clone();
            let gx = pen.round() as i32 + m.xmin;
            if gx + m.width as i32 > limit {
                break;
            }
            let gy = base - m.height as i32 - m.ymin;
            for row in 0..m.height {
                let y = gy + row as i32;
                if y < 0 || y >= self.h as i32 {
                    continue;
                }
                for col in 0..m.width {
                    let x = gx + col as i32;
                    if x < 0 || x >= self.w as i32 {
                        continue;
                    }
                    let a = bitmap[row * m.width + col] as u32;
                    if a > 0 {
                        let i = y as usize * self.w + x as usize;
                        self.buf[i] = blend(self.buf[i], color, a);
                    }
                }
            }
            pen += m.advance_width;
        }
        pen / self.scale
    }
    /// A seven-segment digit, the way the classic LCD drew its clock.
    pub fn digit(&mut self, d: u8, x: f32, y: f32, w: f32, h: f32, on: u32, off: u32) {
        // a b c d e f g
        const SEGMENTS: [u8; 10] = [
            0b1111110, 0b0110000, 0b1101101, 0b1111001, 0b0110011,
            0b1011011, 0b1011111, 0b1110000, 0b1111111, 0b1111011,
        ];
        let bits = SEGMENTS[(d % 10) as usize];
        let t = (w * 0.2).max(1.5);
        let half = h / 2.;
        let seg = [
            Rect::new(x + t, y, w - 2. * t, t),                       // a
            Rect::new(x + w - t, y + t, t, half - 1.5 * t),           // b
            Rect::new(x + w - t, y + half + t / 2., t, half - 1.5 * t), // c
            Rect::new(x + t, y + h - t, w - 2. * t, t),               // d
            Rect::new(x, y + half + t / 2., t, half - 1.5 * t),       // e
            Rect::new(x, y + t, t, half - 1.5 * t),                   // f
            Rect::new(x + t, y + half - t / 2., w - 2. * t, t),       // g
        ];
        for (i, r) in seg.iter().enumerate() {
            let lit = bits & (1 << (6 - i)) != 0;
            self.fill(*r, if lit { on } else { off });
        }
    }
}
