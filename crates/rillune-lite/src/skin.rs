//! What the classic window looks like: three small units stacked, the player, its
//! equaliser and its playlist, each of which can be put away, and a strip it rolls up
//! into. Everything is drawn here, and every control says here where it can be pressed.

use crate::paint::{Fonts, Painter, Rect};
use rillune_core::{audio::State, model::Settings};

pub const BARS: usize = 19;
pub const ROW: f32 = 22.;
pub const WIDTH: f32 = 500.;
const BAR: f32 = 26.;
const MAIN: f32 = 244.;
const EQ: f32 = 176.;
const LIST: f32 = 250.;
pub const SHADE: f32 = 36.;
const GAP: f32 = 4.;

const FACE: (u32, u32) = (0x2d3038, 0x22252c);
const KEY: (u32, u32) = (0x3a3e48, 0x262931);
const EDGE: u32 = 0x0b0c0f;
const SHINE: u32 = 0x4a4f5b;
const LCD: u32 = 0x07090b;
const GREEN: u32 = 0x9ff0c0;
const DIM: u32 = 0x2c4034;
const UNLIT: u32 = 0x0e1512;
const INK: u32 = 0xdfe4ee;
const MUTED: u32 = 0x9aa1ad;
const VIOLET: u32 = 0xcfc0ff;
const CHOSEN: u32 = 0x2b2560;
const BACK: u32 = 0x0d0e0f;

/// What a press on the window does.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Hit {
    Drag,
    Minimise,
    Shade,
    Close,
    Full,
    Previous,
    Play,
    Pause,
    Stop,
    Next,
    Like,
    Open,
    Shuffle,
    Repeat,
    Autoplay,
    ShowEq,
    ShowList,
    Words,
    Sleep,
    Seek,
    Volume,
    Analyzer,
    Row(usize),
    Remove,
    Clear,
    Find,
    Preset,
    Reset,
    Level,
    Link,
    Band(usize),
    Speed,
    Pitch,
    Reverb,
}
impl Hit {
    /// A control that follows the pointer while it is held.
    pub fn slides(self) -> bool {
        matches!(self, Hit::Seek | Hit::Volume | Hit::Band(_) | Hit::Speed | Hit::Pitch | Hit::Reverb)
    }
}

/// Which units are on show, kept from one day to the next.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Units {
    pub eq: bool,
    pub list: bool,
    pub words: bool,
    pub shade: bool,
}
impl Default for Units {
    fn default() -> Self {
        Self { eq: true, list: true, words: true, shade: false }
    }
}
impl Units {
    /// As small as the window may be, and as tall as it opens.
    pub fn height(&self, list: f32) -> f32 {
        if self.shade {
            return SHADE;
        }
        MAIN + if self.eq { GAP + EQ } else { 0. } + if self.list { GAP + list.max(140.) } else { 0. }
    }
    pub fn opens(&self) -> f32 {
        self.height(LIST)
    }
    pub fn least(&self) -> f32 {
        self.height(0.)
    }
}

/// What a frame shows.
pub struct View<'a> {
    pub state: &'a State,
    pub settings: &'a Settings,
    pub units: Units,
    pub title: Option<String>,
    pub facts: Vec<String>,
    pub liked: bool,
    pub line: String,
    pub sleep: Option<String>,
    pub preset: String,
    pub bars: &'a [f32; BARS],
    pub marquee: f32,
    pub scroll: usize,
    pub selected: Option<usize>,
    pub find: Option<&'a str>,
    /// The slider being held and where it has been taken.
    pub held: Option<(Hit, f32)>,
    pub over: (f32, f32),
}

pub fn clock(seconds: f32) -> String {
    let s = seconds.max(0.) as u32;
    if s >= 3600 { format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60) } else { format!("{}:{:02}", s / 60, s % 60) }
}

struct Pen<'p, 'b, 'f> {
    p: &'p mut Painter<'b>,
    f: &'f mut Fonts,
    hits: &'f mut Vec<(Rect, Hit)>,
    over: (f32, f32),
}

#[derive(Clone, Copy)]
enum Glyph {
    Previous,
    Play,
    Pause,
    Stop,
    Next,
    Heart,
    Open,
    Cross,
    Line,
    Up,
    Plus,
    Find,
    Bin,
}

impl Pen<'_, '_, '_> {
    fn say(&mut self, text: &str, x: f32, y: f32, size: f32, colour: u32, right: f32) -> f32 {
        self.p.text(self.f, text, x, y, size, colour, right)
    }
    fn wide(&mut self, text: &str, size: f32) -> f32 {
        self.f.width(text, size * self.p.scale) / self.p.scale
    }
    fn unit(&mut self, r: Rect) {
        self.p.round(r, 6., EDGE, EDGE);
        self.p.round(Rect::new(r.x + 1., r.y + 1., r.w - 2., r.h - 2.), 5., FACE.0, FACE.1);
        self.p.fill(Rect::new(r.x + 6., r.y + 1., r.w - 12., 1.), SHINE);
    }
    fn lcd(&mut self, r: Rect) {
        self.p.round(Rect::new(r.x, r.y, r.w, r.h + 1.), 4., 0x474c57, 0x474c57);
        self.p.round(r, 4., LCD, LCD);
    }
    fn glyph(&mut self, g: Glyph, r: Rect, c: u32) {
        let (x, y) = (r.x + r.w / 2., r.y + r.h / 2.);
        let p = &mut *self.p;
        match g {
            Glyph::Play => p.poly(&[(x - 4., y - 5.5), (x - 4., y + 5.5), (x + 5.5, y)], c),
            Glyph::Pause => {
                p.fill(Rect::new(x - 5., y - 5., 3.5, 10.), c);
                p.fill(Rect::new(x + 1.5, y - 5., 3.5, 10.), c);
            }
            Glyph::Stop => p.fill(Rect::new(x - 4.5, y - 4.5, 9., 9.), c),
            Glyph::Next => {
                p.poly(&[(x - 5., y - 5.), (x - 5., y + 5.), (x + 3., y)], c);
                p.fill(Rect::new(x + 3., y - 5., 2., 10.), c);
            }
            Glyph::Previous => {
                p.poly(&[(x + 5., y - 5.), (x + 5., y + 5.), (x - 3., y)], c);
                p.fill(Rect::new(x - 5., y - 5., 2., 10.), c);
            }
            Glyph::Heart => {
                p.round(Rect::new(x - 6., y - 5., 6.6, 6.6), 3.3, c, c);
                p.round(Rect::new(x - 0.6, y - 5., 6.6, 6.6), 3.3, c, c);
                p.poly(&[(x - 5.7, y - 0.4), (x + 5.7, y - 0.4), (x, y + 6.)], c);
                p.fill(Rect::new(x - 3., y - 2.5, 6., 3.), c);
            }
            Glyph::Open => {
                p.poly(&[(x - 5.5, y + 1.), (x + 5.5, y + 1.), (x, y - 5.)], c);
                p.fill(Rect::new(x - 5.5, y + 2.8, 11., 2.2), c);
            }
            Glyph::Cross => {
                p.poly(&[(x - 4., y - 3.), (x - 3., y - 4.), (x + 4., y + 3.), (x + 3., y + 4.)], c);
                p.poly(&[(x + 4., y - 3.), (x + 3., y - 4.), (x - 4., y + 3.), (x - 3., y + 4.)], c);
            }
            Glyph::Line => p.fill(Rect::new(x - 4., y + 2., 8., 1.6), c),
            Glyph::Up => {
                p.fill(Rect::new(x - 4., y - 4., 8., 1.6), c);
                p.poly(&[(x - 3.5, y + 3.), (x + 3.5, y + 3.), (x, y - 1.)], c);
            }
            Glyph::Plus => {
                p.fill(Rect::new(x - 5., y - 0.9, 10., 1.8), c);
                p.fill(Rect::new(x - 0.9, y - 5., 1.8, 10.), c);
            }
            Glyph::Find => {
                p.round(Rect::new(x - 5.5, y - 5.5, 9., 9.), 4.5, c, c);
                p.round(Rect::new(x - 3.8, y - 3.8, 5.6, 5.6), 2.8, KEY.0, KEY.1);
                p.poly(&[(x + 1.4, y + 2.6), (x + 2.6, y + 1.4), (x + 6., y + 4.8), (x + 4.8, y + 6.)], c);
            }
            Glyph::Bin => {
                p.fill(Rect::new(x - 5., y - 4., 10., 1.6), c);
                p.fill(Rect::new(x - 2., y - 5.6, 4., 1.6), c);
                p.poly(&[(x - 4., y - 1.4), (x + 4., y - 1.4), (x + 3.2, y + 5.6), (x - 3.2, y + 5.6)], c);
            }
        }
    }
    /// A key: raised, a little lighter under the pointer.
    fn face(&mut self, r: Rect) {
        let lit = r.contains(self.over.0, self.over.1);
        let up = |c: u32| if lit { c + 0x0a0a0c } else { c };
        self.p.round(r, 3., 0x101216, 0x101216);
        self.p.round(Rect::new(r.x + 1., r.y + 1., r.w - 2., r.h - 2.), 2., up(KEY.0), up(KEY.1));
        self.p.fill(Rect::new(r.x + 2., r.y + 1., r.w - 4., 1.), 0x5a606e);
    }
    fn key(&mut self, g: Glyph, r: Rect, hit: Hit, colour: u32) {
        self.face(r);
        self.glyph(g, r, colour);
        self.hits.push((r, hit));
    }
    /// A key with a lamp and a word. Returns where the next one may start.
    fn lamp(&mut self, word: &str, on: bool, x: f32, y: f32, hit: Hit) -> f32 {
        let w = self.wide(word, 10.) + 30.;
        let r = Rect::new(x, y, w, 26.);
        self.face(r);
        self.p.round(Rect::new(x + 9., y + 9.5, 7., 7.), 3.5, if on { GREEN } else { 0x14201a }, if on { GREEN } else { 0x14201a });
        self.say(word, x + 21., y + 16.8, 10., INK, r.x + r.w);
        self.hits.push((r, hit));
        x + w + 4.
    }
    /// A slider lying down, `at` from nought to one.
    fn slide(&mut self, r: Rect, at: f32, hit: Hit) {
        self.p.round(Rect::new(r.x, r.y + r.h / 2. - 4., r.w, 8.), 4., 0x050607, 0x14171b);
        let x = r.x + (r.w - 28.) * at.clamp(0., 1.);
        self.face(Rect::new(x, r.y + r.h / 2. - 8., 28., 16.));
        self.p.fill(Rect::new(x + 13., r.y + r.h / 2. - 4., 2., 8.), 0x14171b);
        self.hits.push((r, hit));
    }
    fn title_bar(&mut self, r: Rect, word: &str, player: bool) {
        self.hits.push((r, Hit::Drag));
        let w = self.wide(word, 11.);
        let middle = r.x + r.w / 2.;
        for k in 0..3 {
            let y = r.y + 9. + k as f32 * 3.5;
            let left = r.x + if player { 32. } else { 12. };
            self.p.fill(Rect::new(left, y, middle - w / 2. - 10. - left, 1.), 0x545a68);
            let from = middle + w / 2. + 10.;
            let end = r.x + r.w - if player { 78. } else { 34. };
            self.p.fill(Rect::new(from, y, end - from, 1.), 0x545a68);
        }
        self.say(word, middle - w / 2., r.y + 17., 11., 0xc9cedb, r.x + r.w);
        if player {
            // The mark: the moon over the water, on its own violet.
            let m = Rect::new(r.x + 9., r.y + 6., 15., 15.);
            self.p.round(m, 4., 0x7b6cff, 0x24186e);
            self.p.round(Rect::new(m.x + 4., m.y + 2.5, 7., 7.), 3.5, 0xffffff, 0xffffff);
            self.p.round(Rect::new(m.x + 6., m.y + 1.5, 6.5, 6.5), 3.2, 0x6e5ff0, 0x5344c4);
            self.p.fill(Rect::new(m.x + 3., m.y + 11.2, 9., 1.2), 0xffffff);
        }
    }
    fn corner(&mut self, g: Glyph, x: f32, y: f32, hit: Hit) {
        let r = Rect::new(x, y, 20., 20.);
        let lit = r.contains(self.over.0, self.over.1);
        self.glyph(g, r, if lit { 0xffffff } else { 0xc9cedb });
        self.hits.push((r, hit));
    }
    fn spectrum(&mut self, r: Rect, bars: &[f32; BARS], cells: usize) {
        let w = (r.w - (BARS as f32 - 1.) * 2.) / BARS as f32;
        let h = r.h / cells as f32;
        for (i, level) in bars.iter().enumerate() {
            let lit = (level * cells as f32).round() as usize;
            for cell in 0..cells {
                let part = cell as f32 / cells as f32;
                let c = if part > 0.82 { 0xff7a5c } else if part > 0.6 { 0xf5c43d } else { 0x6dd58c };
                let at = Rect::new(r.x + i as f32 * (w + 2.), r.y + r.h - (cell as f32 + 1.) * h, w, (h - 1.).max(1.));
                self.p.fill(at, if cell < lit { c } else { UNLIT });
            }
        }
    }
    fn time(&mut self, seconds: f32, x: f32, y: f32, w: f32, h: f32) {
        let t = seconds.max(0.) as u32;
        let (m, s) = ((t / 60).min(99), t % 60);
        let mut x = x;
        for (i, d) in [m / 10, m % 10, s / 10, s % 10].into_iter().enumerate() {
            if i == 2 {
                for part in [0.3, 0.64] {
                    self.p.fill(Rect::new(x, y + h * part, w * 0.2, w * 0.2), GREEN);
                }
                x += w * 0.5;
            }
            let on = if i == 0 && d == 0 { UNLIT } else { GREEN };
            self.p.digit(d as u8, x, y, w, h, on, UNLIT);
            x += w * 1.32;
        }
    }
}

pub fn draw(p: &mut Painter, f: &mut Fonts, hits: &mut Vec<(Rect, Hit)>, w: f32, h: f32, v: View) {
    p.clear(BACK);
    let mut pen = Pen { p, f, hits, over: v.over };
    if v.units.shade {
        return shade(&mut pen, w, &v);
    }
    let mut y = 0.;
    player(&mut pen, Rect::new(0., y, w, MAIN), &v);
    y += MAIN + GAP;
    if v.units.eq {
        equaliser(&mut pen, Rect::new(0., y, w, EQ), &v);
        y += EQ + GAP;
    }
    if v.units.list {
        playlist(&mut pen, Rect::new(0., y, w, (h - y).max(140.)), &v);
    }
}

fn share(v: &View, hit: Hit, otherwise: f32) -> f32 {
    match v.held {
        Some((held, at)) if held == hit => at,
        _ => otherwise,
    }
}

fn progress(v: &View) -> f32 {
    let now = if v.state.duration > 0. { v.state.position / v.state.duration } else { 0. };
    share(v, Hit::Seek, now.clamp(0., 1.))
}

fn shade(pen: &mut Pen, w: f32, v: &View) {
    let r = Rect::new(0., 0., w, SHADE);
    pen.unit(r);
    pen.hits.push((r, Hit::Drag));
    let m = Rect::new(10., 10., 16., 16.);
    pen.p.round(m, 4., 0x7b6cff, 0x24186e);
    let right = w - 48.;
    for (i, (g, hit)) in [
        (Glyph::Previous, Hit::Previous),
        (if v.state.playing { Glyph::Pause } else { Glyph::Play }, Hit::Pause),
        (Glyph::Next, Hit::Next),
    ]
    .into_iter()
    .enumerate()
    {
        pen.key(g, Rect::new(right - 92. + i as f32 * 30., 6., 28., 24.), hit, INK);
    }
    pen.time(v.state.position, right - 154., 10., 9., 16.);
    let spec = Rect::new(right - 226., 9., 62., 18.);
    pen.spectrum(spec, v.bars, 6);
    pen.hits.push((spec, Hit::Analyzer));
    let title = v.title.clone().unwrap_or_else(|| "Rillune".into());
    pen.say(&title, 34., 22.5, 12.5, GREEN, spec.x - 8.);
    pen.corner(Glyph::Up, w - 46., 8., Hit::Shade);
    pen.corner(Glyph::Cross, w - 25., 8., Hit::Close);
    let line = Rect::new(34., SHADE - 4., w - 260. - 34., 2.);
    pen.p.fill(line, 0x14171b);
    pen.p.fill(Rect::new(line.x, line.y, line.w * progress(v), 2.), VIOLET);
}

fn player(pen: &mut Pen, r: Rect, v: &View) {
    pen.unit(r);
    pen.title_bar(Rect::new(r.x, r.y, r.w, BAR), "RILLUNE", true);
    pen.corner(Glyph::Line, r.x + r.w - 70., r.y + 3., Hit::Minimise);
    pen.corner(Glyph::Up, r.x + r.w - 48., r.y + 3., Hit::Shade);
    pen.corner(Glyph::Cross, r.x + r.w - 26., r.y + 3., Hit::Close);

    // The clock over the spectrum.
    let lcd = Rect::new(r.x + 12., r.y + 34., 180., 106.);
    pen.lcd(lcd);
    let mark = Rect::new(lcd.x + 8., lcd.y + 16., 18., 18.);
    let g = if v.state.playing { Glyph::Play } else if v.state.position > 0. { Glyph::Pause } else { Glyph::Stop };
    pen.glyph(g, mark, GREEN);
    pen.time(v.state.position, lcd.x + 40., lcd.y + 10., 22., 34.);
    let spec = Rect::new(lcd.x + 12., lcd.y + 56., lcd.w - 24., 42.);
    if v.settings.amp_analyzer {
        pen.spectrum(spec, v.bars, 12);
    }
    pen.hits.push((spec, Hit::Analyzer));

    // What plays, what it is, and the line being sung.
    let x = lcd.x + lcd.w + 10.;
    let right = r.x + r.w - 12.;
    let mq = Rect::new(x, r.y + 34., right - x, 32.);
    pen.lcd(mq);
    let title = v.title.clone().unwrap_or_else(|| "Rillune".into());
    let wide = pen.wide(&title, 14.);
    let shift = if wide > mq.w - 24. { v.marquee % (wide + 48.) } else { 0. };
    pen.p.clip(mq);
    pen.say(&title, mq.x + 12. - shift, mq.y + 21., 14., GREEN, f32::MAX);
    if wide > mq.w - 24. {
        pen.say(&title, mq.x + 12. - shift + wide + 48., mq.y + 21., 14., GREEN, f32::MAX);
    }
    pen.p.unclip();
    let mut at = x + 2.;
    for fact in &v.facts {
        at = pen.say(fact, at, r.y + 84.5, 11., GREEN, right) + 14.;
    }
    if v.facts.is_empty() {
        pen.say("Nothing playing", at, r.y + 84.5, 11., DIM, right);
    }
    let words = Rect::new(x, r.y + 96., right - x, 44.);
    pen.lcd(words);
    if v.units.words {
        pen.p.clip(words);
        let size = if pen.wide(&v.line, 14.) > words.w - 24. { 11.5 } else { 14. };
        pen.say(&v.line, words.x + 12., words.y + 27., size, VIOLET, words.x + words.w - 6.);
        pen.p.unclip();
    }

    pen.slide(Rect::new(r.x + 12., r.y + 146., r.w - 24., 20.), progress(v), Hit::Seek);
    let y = r.y + 172.;
    let mut kx = r.x + 12.;
    for (g, hit) in [
        (Glyph::Previous, Hit::Previous),
        (Glyph::Play, Hit::Play),
        (Glyph::Pause, Hit::Pause),
        (Glyph::Stop, Hit::Stop),
        (Glyph::Next, Hit::Next),
    ] {
        pen.key(g, Rect::new(kx, y, 40., 32.), hit, INK);
        kx += 44.;
    }
    kx += 8.;
    pen.key(Glyph::Heart, Rect::new(kx, y, 34., 32.), Hit::Like, if v.liked { VIOLET } else { INK });
    pen.key(Glyph::Open, Rect::new(kx + 38., y, 34., 32.), Hit::Open, INK);
    let vol = Rect::new(right - 112., y + 6., 112., 20.);
    pen.say(if v.settings.volume <= 0.001 { "MUTE" } else { "VOL" }, vol.x - 34., y + 19.5, 10., MUTED, vol.x);
    pen.slide(vol, share(v, Hit::Volume, v.settings.volume), Hit::Volume);

    let q = &v.state.queue;
    let y = r.y + 210.;
    let mut lx = r.x + 12.;
    lx = pen.lamp("SHUF", q.shuffle, lx, y, Hit::Shuffle);
    lx = pen.lamp(if q.repeat == 2 { "ONE" } else { "RPT" }, q.repeat != 0, lx, y, Hit::Repeat);
    lx = pen.lamp("AUTO", v.settings.autoplay, lx, y, Hit::Autoplay);
    let words = [
        ("EQ", v.units.eq, Hit::ShowEq),
        ("LIST", v.units.list, Hit::ShowList),
        ("WORDS", v.units.words, Hit::Words),
        ("SLEEP", v.sleep.is_some(), Hit::Sleep),
        ("FULL", false, Hit::Full),
    ];
    let total: f32 = words.iter().map(|(w, ..)| pen.wide(w, 10.) + 34.).sum();
    let mut rx = (right - total + 4.).max(lx);
    for (word, on, hit) in words {
        rx = pen.lamp(word, on, rx, y, hit);
    }
}

fn equaliser(pen: &mut Pen, r: Rect, v: &View) {
    pen.unit(r);
    pen.title_bar(Rect::new(r.x, r.y, r.w, BAR), "EQUALISER", false);
    pen.corner(Glyph::Cross, r.x + r.w - 26., r.y + 3., Hit::ShowEq);
    let y = r.y + 32.;
    let mut x = r.x + 12.;
    x = pen.lamp("LEVEL", v.settings.normalize, x, y, Hit::Level);
    x = pen.lamp("LINK", v.settings.link_pitch, x, y, Hit::Link);
    let flat = v.settings.eq == [0.; 10] && v.settings.speed == 1. && v.settings.pitch == 0. && v.settings.reverb == 0.;
    pen.lamp("RESET", !flat, x, y, Hit::Reset);
    let w = pen.wide(&v.preset, 12.) + 28.;
    let key = Rect::new(r.x + r.w - 12. - w, y, w, 26.);
    pen.face(key);
    pen.say(&v.preset, key.x + 14., key.y + 17.5, 12., INK, key.x + key.w);
    pen.hits.push((key, Hit::Preset));

    let side = 172.;
    let bands = Rect::new(r.x + 12., r.y + 68., r.w - 24. - side - 16., 82.);
    let each = bands.w / 10.;
    for (i, name) in ["31", "62", "125", "250", "500", "1K", "2K", "4K", "8K", "16K"].into_iter().enumerate() {
        let gain = share(v, Hit::Band(i), 0.5 - v.settings.eq[i] / 24.);
        let x = bands.x + i as f32 * each + each / 2.;
        pen.p.round(Rect::new(x - 4., bands.y, 8., bands.h), 4., 0xd9ac36, 0x5fba7a);
        pen.p.fill(Rect::new(x - 1., bands.y + 4., 2., bands.h - 8.), 0x14171b);
        pen.face(Rect::new(x - 10., bands.y + (bands.h - 12.) * gain.clamp(0., 1.), 20., 12.));
        let w = pen.wide(name, 9.5);
        pen.say(name, x - w / 2., bands.y + bands.h + 14., 9.5, MUTED, r.x + r.w);
        pen.hits.push((Rect::new(x - each / 2., bands.y, each, bands.h), Hit::Band(i)));
    }
    let x = r.x + r.w - 12. - side;
    pen.p.fill(Rect::new(x - 12., bands.y, 1., bands.h + 12.), EDGE);
    let s = v.settings;
    for (i, (name, at, hit, shown)) in [
        ("Speed", (s.speed - 0.5) / 1.25, Hit::Speed, format!("{:.2}x", s.speed)),
        ("Pitch", (s.pitch + 12.) / 24., Hit::Pitch, format!("{:+.1}", s.pitch)),
        ("Reverb", s.reverb, Hit::Reverb, format!("{:.0}%", s.reverb * 100.)),
    ]
    .into_iter()
    .enumerate()
    {
        let y = bands.y + i as f32 * 32.;
        pen.say(name, x, y + 14., 11., 0xc3c8d2, x + 44.);
        pen.slide(Rect::new(x + 44., y, 86., 20.), share(v, hit, at), hit);
        let w = pen.wide(&shown, 10.);
        pen.say(&shown, x + side - w, y + 13.5, 10., GREEN, x + side + 1.);
    }
}

fn playlist(pen: &mut Pen, r: Rect, v: &View) {
    pen.unit(r);
    pen.title_bar(Rect::new(r.x, r.y, r.w, BAR), "PLAYLIST", false);
    pen.corner(Glyph::Cross, r.x + r.w - 26., r.y + 3., Hit::ShowList);
    let list = Rect::new(r.x + 12., r.y + 30., r.w - 24., r.h - 30. - 46.);
    pen.lcd(list);
    let q = &v.state.queue;
    let shown = ((list.h - 8.) / ROW).floor().max(1.) as usize;
    let start = v.scroll.min(q.tracks.len().saturating_sub(shown));
    for (n, (i, t)) in q.tracks.iter().enumerate().skip(start).take(shown).enumerate() {
        let row = Rect::new(list.x + 4., list.y + 4. + n as f32 * ROW, list.w - 8., ROW);
        let playing = q.current == Some(i);
        if v.selected == Some(i) {
            pen.p.round(row, 3., CHOSEN, CHOSEN);
        } else if row.contains(pen.over.0, pen.over.1) {
            pen.p.round(row, 3., 0x12171a, 0x12171a);
        }
        let colour = if playing { 0xffffff } else { GREEN };
        let name = if t.artist.is_empty() { t.title.clone() } else { format!("{} - {}", t.artist, t.title) };
        let len = if t.duration > 0. { clock(t.duration as f32) } else { String::new() };
        let w = pen.wide(&len, 12.);
        pen.say(&format!("{}. {}", i + 1, name), row.x + 8., row.y + 15.5, 12., colour, row.x + row.w - w - 18.);
        pen.say(&len, row.x + row.w - w - 8., row.y + 15.5, 12., colour, row.x + row.w);
        pen.hits.push((row, Hit::Row(i)));
    }
    if q.tracks.len() > shown {
        let part = list.h - 8.;
        let h = (part * shown as f32 / q.tracks.len() as f32).max(16.);
        let at = (part - h) * start as f32 / (q.tracks.len() - shown) as f32;
        pen.p.round(Rect::new(list.x + list.w - 4., list.y + 4. + at, 3., h), 1.5, 0x3d5246, 0x3d5246);
    }
    if q.tracks.is_empty() {
        let text = "Drop songs here, or press the key with the plus.";
        let w = pen.wide(text, 12.);
        pen.say(text, list.x + (list.w - w) / 2., list.y + list.h / 2. + 4., 12., 0x5f7a6a, list.x + list.w);
    }
    let y = r.y + r.h - 40.;
    for (i, (g, hit)) in [(Glyph::Plus, Hit::Open), (Glyph::Line, Hit::Remove), (Glyph::Bin, Hit::Clear), (Glyph::Find, Hit::Find)].into_iter().enumerate() {
        pen.key(g, Rect::new(r.x + 12. + i as f32 * 38., y, 34., 30.), hit, if hit == Hit::Find && v.find.is_some() { GREEN } else { INK });
    }
    let total: f64 = q.tracks.iter().map(|t| t.duration).sum();
    let text = match (v.find, &v.sleep) {
        (Some(words), _) => format!("Find: {words}_"),
        (None, Some(left)) => format!("Sleep: {left}"),
        _ => format!("{} / {}   {} songs", clock(v.state.position), clock(total as f32), q.tracks.len()),
    };
    let w = pen.wide(&text, 12.);
    pen.say(&text, r.x + r.w - 14. - w, y + 19., 12., GREEN, r.x + r.w - 8.);
}

#[cfg(test)]
mod tests {
    use super::*;
    use rillune_core::model::{Queue, Track};

    fn frame(units: Units, songs: usize) -> (Vec<(Rect, Hit)>, f32) {
        let (w, h) = (WIDTH as usize, units.opens() as usize);
        let mut buf = vec![0u32; w * h];
        let mut fonts = Fonts::new(crate::FONT);
        let mut hits = Vec::new();
        let mut state = State::default();
        let tracks = (0..songs).map(|i| Track { title: format!("Song {i}"), duration: 200., ..Track::default() }).collect();
        state.queue = std::sync::Arc::new(Queue { tracks, current: Some(0), ..Queue::default() });
        let settings = Settings::default();
        let view = View {
            state: &state,
            settings: &settings,
            units,
            title: Some("Artist - a title long enough that it has to run along its window to be read".into()),
            facts: vec!["FLAC".into(), "96 kHz".into()],
            liked: true,
            line: "A line of the song".into(),
            sleep: None,
            preset: "Default".into(),
            bars: &[0.5; BARS],
            marquee: 40.,
            scroll: 0,
            selected: Some(1),
            find: None,
            held: None,
            over: (0., 0.),
        };
        let mut p = Painter::new(&mut buf, w, h, 1.);
        draw(&mut p, &mut fonts, &mut hits, w as f32, h as f32, view);
        assert!(buf.iter().any(|&c| c != buf[0]), "something was drawn");
        (hits, h as f32)
    }

    #[test]
    fn every_control_can_be_pressed_and_none_is_off_the_window() {
        let (hits, h) = frame(Units::default(), 3);
        use Hit::*;
        for wanted in [
            Drag, Minimise, Shade, Close, Full, Previous, Play, Pause, Stop, Next, Like, Open, Shuffle, Repeat, Autoplay, ShowEq, ShowList,
            Words, Sleep, Seek, Volume, Analyzer, Remove, Clear, Find, Preset, Reset, Level, Link, Band(0), Band(9), Speed, Pitch, Reverb,
        ] {
            assert!(hits.iter().any(|(_, hit)| *hit == wanted), "{wanted:?} has nowhere to be pressed");
        }
        assert_eq!(hits.iter().filter(|(_, hit)| matches!(hit, Row(_))).count(), 3);
        for (r, hit) in &hits {
            assert!(r.x >= 0. && r.y >= 0. && r.x + r.w <= WIDTH + 0.5 && r.y + r.h <= h + 0.5, "{hit:?} is off the window: {r:?}");
        }
        // No two controls of the player's bottom row cover each other.
        let lamps: Vec<Rect> = hits.iter().filter(|(_, h)| matches!(h, Shuffle | Repeat | Autoplay | Words | Sleep | Full)).map(|(r, _)| *r).collect();
        for (i, a) in lamps.iter().enumerate() {
            assert!(lamps.iter().skip(i + 1).all(|b| a.x + a.w <= b.x + 0.1 || b.x + b.w <= a.x + 0.1), "lamps overlap");
        }
    }

    #[test]
    fn a_unit_put_away_takes_its_room_with_it() {
        let all = Units::default();
        let bare = Units { eq: false, list: false, ..all };
        assert!(bare.opens() < all.opens() && bare.opens() == bare.least());
        assert_eq!(Units { shade: true, ..all }.opens(), SHADE);
        let (hits, _) = frame(Units { shade: true, ..all }, 3);
        for wanted in [Hit::Drag, Hit::Shade, Hit::Close, Hit::Pause, Hit::Next] {
            assert!(hits.iter().any(|(_, h)| *h == wanted));
        }
        frame(bare, 0);
    }
}
