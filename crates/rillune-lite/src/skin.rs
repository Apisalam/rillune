//! Where everything is. The window is drawn at one dot a pixel, in the places the old
//! players had things, and the result is put on the screen two, three or four times as
//! large, without smoothing.

use crate::sprites::{Sheet, Skin, glyph};
use rillune_core::{audio::State, model::Settings};

/// The window's width, and the heights of what can be in it, in dots.
pub const WIDTH: i32 = 275;
pub const MAIN: i32 = 116;
pub const EQ: i32 = 116;
pub const LAB: i32 = 99;
pub const SHADE: i32 = 14;
/// A row of the list.
pub const ROW: i32 = 9;
/// The list is as tall as its frame and so many pieces of 29.
pub const LIST_FRAME: i32 = 58;
pub const PIECE: i32 = 29;
pub const BARS: usize = 19;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}
impl Rect {
    pub fn contains(&self, x: f32, y: f32) -> bool {
        x >= self.x as f32 && x < (self.x + self.w) as f32 && y >= self.y as f32 && y < (self.y + self.h) as f32
    }
}

/// Everything that can be pressed.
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
    Automix,
    ShowEq,
    ShowList,
    ShowLab,
    Words,
    Sleep,
    Time,
    Seek,
    Volume,
    Balance,
    Analyzer,
    Row(usize),
    Grow,
    Remove,
    Clear,
    Find,
    Preset,
    Reset,
    Level,
    Link,
    Band(usize),
    Preamp,
    Speed,
    Pitch,
    Reverb,
    Echo,
    Drive,
    Crossfade,
    Scroll,
}
impl Hit {
    /// A control that follows the pointer while it is held.
    pub fn slides(self) -> bool {
        matches!(
            self,
            Hit::Seek | Hit::Volume | Hit::Balance | Hit::Band(_) | Hit::Preamp | Hit::Speed | Hit::Pitch | Hit::Reverb | Hit::Echo | Hit::Drive | Hit::Crossfade | Hit::Scroll | Hit::Grow
        )
    }
    /// How long its handle is, along the way it slides.
    pub fn handle(self) -> f32 {
        match self {
            Hit::Seek => 29.,
            Hit::Volume | Hit::Balance => 14.,
            Hit::Band(_) | Hit::Preamp => 11.,
            Hit::Scroll => 18.,
            _ => 11.,
        }
    }
    pub fn upright(self) -> bool {
        matches!(self, Hit::Band(_) | Hit::Preamp | Hit::Scroll)
    }
}

/// Which parts are on show, kept from one day to the next.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Units {
    pub eq: bool,
    pub list: bool,
    pub lab: bool,
    pub words: bool,
    pub shade: bool,
    /// How many pieces of 29 the list has.
    pub pieces: i32,
}
impl Default for Units {
    fn default() -> Self {
        Self { eq: true, list: true, lab: false, words: true, shade: false, pieces: 4 }
    }
}
impl Units {
    pub fn height(&self) -> i32 {
        let top = if self.shade { SHADE } else { MAIN };
        top + if self.eq { EQ } else { 0 } + if self.lab { LAB } else { 0 } + if self.list { LIST_FRAME + self.pieces.clamp(1, 20) * PIECE } else { 0 }
    }
    /// The rows of the list that can be seen.
    pub fn rows(&self) -> usize {
        ((self.pieces.clamp(1, 20) * PIECE) / ROW) as usize
    }
}

/// What a frame shows.
pub struct View<'a> {
    pub state: &'a State,
    pub settings: &'a Settings,
    pub units: Units,
    pub title: Option<String>,
    pub kbps: String,
    pub khz: String,
    pub liked: bool,
    pub line: String,
    pub sleep: Option<String>,
    pub preset: String,
    pub bars: &'a [f32; BARS],
    pub peaks: &'a [f32; BARS],
    pub marquee: f32,
    pub remaining: bool,
    pub scroll: usize,
    pub selected: Option<usize>,
    pub find: Option<&'a str>,
    /// The slider being held and where it has been taken.
    pub held: Option<(Hit, f32)>,
    /// The button being held down.
    pub down: Option<Hit>,
    pub focused: bool,
}

pub fn clock(seconds: f32) -> String {
    let s = seconds.max(0.) as u32;
    if s >= 3600 { format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60) } else { format!("{}:{:02}", s / 60, s % 60) }
}

pub struct Pen<'a> {
    pub on: &'a mut Sheet,
    pub skin: &'a Skin,
    pub hits: &'a mut Vec<(Rect, Hit)>,
}
impl Pen<'_> {
    fn hit(&mut self, x: i32, y: i32, w: i32, h: i32, hit: Hit) {
        self.hits.push((Rect { x, y, w, h }, hit));
    }
    /// Letters in the list's font, kept between two edges.
    fn say(&mut self, text: &str, x: i32, y: i32, right: i32, colour: u32) {
        let mut x = x;
        for c in text.chars() {
            if x + 5 > right {
                break;
            }
            glyph(c, |gx, gy| self.on.dot(x + gx, y + gy, colour));
            x += 6;
        }
    }
    /// Letters as the skin has them, five by six; starting anywhere, cut at the edges.
    fn lcd(&mut self, text: &str, x: i32, y: i32, left: i32, right: i32) {
        let skin = self.skin;
        let colour = skin.lcd();
        let step = if skin.text.is_some() { 5 } else { 6 };
        for (i, c) in text.chars().enumerate() {
            let at = x + i as i32 * step;
            if at + 6 < left || at > right {
                continue;
            }
            match &skin.text {
                Some(sheet) => {
                    let (col, row) = letter(c);
                    for yy in 0..6 {
                        for xx in 0..5 {
                            if at + xx >= left && at + xx < right {
                                self.on.dot(at + xx, y + yy, sheet.at(col * 5 + xx, row * 6 + yy));
                            }
                        }
                    }
                }
                None => glyph(c, |gx, gy| {
                    if at + gx >= left && at + gx < right {
                        self.on.dot(at + gx, y + gy, colour);
                    }
                }),
            }
        }
    }
}
/// Where a letter is in the skins' sheet of small letters.
fn letter(c: char) -> (i32, i32) {
    const ROWS: [&str; 3] = ["ABCDEFGHIJKLMNOPQRSTUVWXYZ\"@", "0123456789….:()-'!_+\\/[]^&%,=$#", "ÅÖÄ?* "];
    let c = crate::sprites::plain(c).to_ascii_uppercase();
    for (row, letters) in ROWS.iter().enumerate() {
        if let Some(col) = letters.chars().position(|l| l == c) {
            return (col as i32, row as i32);
        }
    }
    (30, 0)
}

/// Draw everything, or only what moves while a song plays: the top part.
pub fn draw(pen: &mut Pen, v: &View, all: bool) {
    let mut y = 0;
    if v.units.shade {
        shade(pen, v);
        y += SHADE;
    } else {
        main(pen, v);
        y += MAIN;
    }
    if !all {
        return;
    }
    if v.units.eq {
        equalizer(pen, v, y);
        y += EQ;
    }
    if v.units.lab {
        lab(pen, v, y);
        y += LAB;
    }
    if v.units.list {
        list(pen, v, y);
    }
}

fn held(v: &View, hit: Hit, value: f32) -> f32 {
    v.held.filter(|(h, _)| *h == hit).map_or(value, |(_, at)| at).clamp(0., 1.)
}

fn title(pen: &mut Pen, v: &View, row: i32) {
    let skin = pen.skin;
    pen.hit(0, 0, 275, 14, Hit::Drag);
    pen.on.put(&skin.title, 27, row, 275, 14, 0, 0);
    let down = |h: Hit| if v.down == Some(h) { 9 } else { 0 };
    pen.on.put(&skin.title, 0, down(Hit::Full), 9, 9, 6, 3);
    pen.on.put(&skin.title, 9, down(Hit::Minimise), 9, 9, 244, 3);
    pen.on.put(&skin.title, if v.down == Some(Hit::Shade) { 9 } else { 0 }, if v.units.shade { 27 } else { 18 }, 9, 9, 254, 3);
    pen.on.put(&skin.title, 18, down(Hit::Close), 9, 9, 264, 3);
    for (x, h) in [(6, Hit::Full), (244, Hit::Minimise), (254, Hit::Shade), (264, Hit::Close)] {
        pen.hit(x, 3, 9, 9, h);
    }
}

fn shown_seconds(v: &View) -> f32 {
    let at = held(v, Hit::Seek, if v.state.duration > 0. { v.state.position / v.state.duration } else { 0. }) * v.state.duration;
    if v.remaining && v.state.duration > 0. { v.state.duration - at } else if v.state.duration > 0. { at } else { v.state.position }
}

fn shade(pen: &mut Pen, v: &View) {
    title(pen, v, if v.focused { 29 } else { 42 });
    let skin = pen.skin;
    if skin.own {
        pen.on.fill(20, 3, 218, 9, 0x000000);
    }
    let time = clock(shown_seconds(v));
    if skin.own {
        marquee(pen, v, 22, 4, 108);
    }
    pen.lcd(&time, 166 - time.len() as i32 * if skin.text.is_some() { 5 } else { 6 }, 4, 132, 168);
    let x = 226;
    let at = held(v, Hit::Seek, if v.state.duration > 0. { v.state.position / v.state.duration } else { 0. });
    pen.on.fill(x, 4, 17, 7, 0x0a0b10);
    pen.on.fill(x + (at * 14.) as i32, 4, 3, 7, skin.vis[6]);
    pen.hit(x, 3, 17, 9, Hit::Seek);
    for (i, h) in [Hit::Previous, Hit::Play, Hit::Pause, Hit::Stop, Hit::Next, Hit::Open].into_iter().enumerate() {
        let x = 169 + 9 * i as i32;
        if skin.own {
            pen.on.fill(x, 4, 8, 7, 0x10111a);
            let sign = ["\"", ">", "=", "#", "'", "^"][i];
            let _ = sign;
            let c = if v.down == Some(h) { skin.lcd() } else { 0xc8cde0 };
            match i {
                0 => tri(pen, x + 2, 5, true, c),
                1 => tri(pen, x + 2, 5, false, c),
                2 => {
                    pen.on.fill(x + 2, 5, 1, 5, c);
                    pen.on.fill(x + 5, 5, 1, 5, c);
                }
                3 => pen.on.fill(x + 2, 5, 4, 5, c),
                4 => {
                    tri(pen, x + 2, 5, false, c);
                    pen.on.fill(x + 6, 5, 1, 5, c);
                }
                _ => {
                    pen.on.fill(x + 2, 9, 5, 1, c);
                    pen.on.fill(x + 3, 7, 3, 1, c);
                    pen.on.fill(x + 4, 6, 1, 1, c);
                }
            }
        }
        pen.hit(x, 3, 9, 9, h);
    }
}
fn tri(pen: &mut Pen, x: i32, y: i32, left: bool, c: u32) {
    for i in 0..3 {
        let h = 5 - 2 * i;
        pen.on.fill(if left { x + 3 - i } else { x + i }, y + i, 1, h, c);
    }
}

/// The song's name going round, or the words being sung while there are any.
fn marquee(pen: &mut Pen, v: &View, x: i32, y: i32, w: i32) {
    let skin = pen.skin;
    let step = if skin.text.is_some() { 5 } else { 6 };
    let say = match v.held {
        Some((Hit::Volume, _)) => format!("Volume: {}%", (v.settings.volume * 100.).round()),
        Some((Hit::Balance, _)) => match (v.settings.balance * 100.).round() as i32 {
            0 => "Balance: center".into(),
            b if b < 0 => format!("Balance: {}% left", -b),
            b => format!("Balance: {b}% right"),
        },
        Some((Hit::Seek, at)) => format!("Seek to: {}/{} ({}%)", clock(at * v.state.duration), clock(v.state.duration), (at * 100.) as i32),
        Some((Hit::Band(i), _)) => format!("EQ: {} Hz: {:+.1} dB", ["31", "62", "125", "250", "500", "1K", "2K", "4K", "8K", "16K"][i.min(9)], v.settings.eq[i.min(9)]),
        Some((Hit::Preamp, _)) => format!("Preamp: {:+.1} dB", v.settings.preamp),
        Some((Hit::Speed, _)) => format!("Speed: {:.2}x", v.settings.speed),
        _ if v.state.loading => "Loading...".into(),
        _ if !v.state.status.is_empty() && !v.state.playing => v.state.status.clone(),
        _ if v.units.words && !v.line.is_empty() => v.line.clone(),
        _ => v.title.clone().unwrap_or_else(|| "Rillune - drop some music here".into()),
    };
    let long = say.chars().count() as i32 * step;
    if long <= w {
        pen.lcd(&say, x, y, x, x + w);
    } else {
        let whole = format!("{say}  ***  ");
        let round = whole.chars().count() as i32 * step;
        let off = (v.marquee as i32).rem_euclid(round);
        pen.lcd(&whole, x - off, y, x, x + w);
        pen.lcd(&whole, x - off + round, y, x, x + w);
    }
}

fn main(pen: &mut Pen, v: &View) {
    let skin = pen.skin;
    pen.on.put(&skin.main, 0, 0, 275, 116, 0, 0);
    title(pen, v, if v.focused { 0 } else { 15 });
    // The letters beside the display.
    let lit = [(Hit::Full, false), (Hit::Like, v.liked), (Hit::Sleep, v.sleep.is_some()), (Hit::Words, v.units.words), (Hit::ShowLab, v.units.lab)];
    for (i, (h, on)) in lit.into_iter().enumerate() {
        let y = 22 + 9 * i as i32;
        if skin.own {
            pen.on.put(&skin.title, if on || v.down == Some(h) { 313 } else { 304 }, 9 * i as i32, 8, 9, 10, y);
        }
        pen.hit(10, y, 9, 9, h);
    }
    let playing = v.state.playing;
    let sx = if playing { 0 } else if v.state.position > 0. && v.state.queue.current.is_some() { 9 } else { 18 };
    pen.on.put(&skin.state, sx, 0, 9, 9, 26, 28);
    // The time. A minus before it when it is what is left.
    let seconds = shown_seconds(v).max(0.) as u32;
    let minutes = seconds / 60;
    let (a, b) = if minutes < 100 { (minutes / 10, minutes % 10) } else { (minutes / 60 % 10, minutes % 60 / 10) };
    for (d, x) in [(a, 48), (b, 60), (seconds % 60 / 10, 78), (seconds % 10, 90)] {
        pen.on.put(&skin.numbers, d as i32 * 9, 0, 9, 13, x, 26);
    }
    if v.remaining {
        pen.on.fill(39, 32, 6, 1, skin.lcd());
    }
    if skin.own {
        pen.on.fill(72, 29, 2, 2, skin.lcd());
        pen.on.fill(72, 35, 2, 2, skin.lcd());
    }
    pen.hit(36, 24, 64, 17, Hit::Time);
    analyser(pen, v, 24, 43);
    pen.hit(22, 43, 78, 17, Hit::Analyzer);
    marquee(pen, v, 111, if skin.text.is_some() { 27 } else { 26 }, 153);
    let ty = if skin.text.is_some() { 43 } else { 42 };
    pen.lcd(&v.kbps, 111 + (3 - v.kbps.len().min(3) as i32) * 5, ty, 111, 128);
    pen.lcd(&v.khz, 156 + (2 - v.khz.len().min(2) as i32) * 5, ty, 155, 169);
    let on = v.state.queue.current.is_some();
    pen.on.put(&skin.mono, 29, if on { 12 } else { 12 }, 27, 12, 212, 41);
    pen.on.put(&skin.mono, 0, if on { 0 } else { 12 }, 29, 12, 239, 41);
    // Volume and balance: a picture for each of 28 places, and a handle on it.
    let volume = held(v, Hit::Volume, v.settings.volume);
    pen.on.put(&skin.volume, 0, (volume * 27.).round() as i32 * 15, 68, 13, 107, 57);
    pen.on.put(&skin.volume, if v.down == Some(Hit::Volume) { 0 } else { 15 }, 422, 14, 11, 107 + (volume * 51.).round() as i32, 58);
    pen.hit(107, 57, 65, 13, Hit::Volume);
    let balance = held(v, Hit::Balance, v.settings.balance / 2. + 0.5);
    pen.on.put(&skin.balance, 9, ((balance - 0.5).abs() * 54.).round() as i32 * 15, 38, 13, 177, 57);
    pen.on.put(&skin.balance, if v.down == Some(Hit::Balance) { 0 } else { 15 }, 422, 14, 11, 177 + (balance * 24.).round() as i32, 58);
    pen.hit(177, 57, 38, 13, Hit::Balance);
    let down = |h: Hit| v.down == Some(h);
    for (x, sx, h, on) in [(219, 0, Hit::ShowEq, v.units.eq), (242, 23, Hit::ShowList, v.units.list)] {
        pen.on.put(&skin.shuffle, sx + if down(h) { 46 } else { 0 }, if on { 73 } else { 61 }, 23, 12, x, 58);
        pen.hit(x, 58, 23, 12, h);
    }
    let at = held(v, Hit::Seek, if v.state.duration > 0. { v.state.position / v.state.duration } else { 0. });
    pen.on.put(&skin.seek, 0, 0, 248, 10, 16, 72);
    if v.state.duration > 0. {
        pen.on.put(&skin.seek, if down(Hit::Seek) { 278 } else { 248 }, 0, 29, 10, 16 + (at * 219.).round() as i32, 72);
    }
    pen.hit(16, 72, 248, 10, Hit::Seek);
    for (i, h) in [Hit::Previous, Hit::Play, Hit::Pause, Hit::Stop, Hit::Next].into_iter().enumerate() {
        let w = if i == 4 { 22 } else { 23 };
        pen.on.put(&skin.buttons, i as i32 * 23, if down(h) { 18 } else { 0 }, w, 18, 16 + i as i32 * 23, 88);
        pen.hit(16 + i as i32 * 23, 88, w, 18, h);
    }
    pen.on.put(&skin.buttons, 114, if down(Hit::Open) { 16 } else { 0 }, 22, 16, 136, 89);
    pen.hit(136, 89, 22, 16, Hit::Open);
    let lamp = |on: bool, h: Hit| if on { 30 } else { 0 } + if down(h) { 15 } else { 0 };
    pen.on.put(&skin.shuffle, 28, lamp(v.state.queue.shuffle, Hit::Shuffle), 47, 15, 164, 89);
    pen.hit(164, 89, 47, 15, Hit::Shuffle);
    pen.on.put(&skin.shuffle, 0, lamp(v.state.queue.repeat > 0, Hit::Repeat), 28, 15, 211, 89);
    if v.state.queue.repeat == 2 {
        pen.say("1", 234, 89, 240, skin.lcd());
    }
    pen.hit(211, 89, 28, 15, Hit::Repeat);
    // The corner: the songs that go on by themselves, and how long until it sleeps.
    if skin.own {
        let c = if v.settings.autoplay { skin.lcd() } else { 0x4a5070 };
        pen.say("AUTO", 245, 89, 272, c);
        if let Some(left) = &v.sleep {
            let left = left.split(' ').next().unwrap_or_default();
            let left = left.split(':').next().unwrap_or(left);
            pen.say(&format!("z{left}"), 245, 99, 272, skin.songs[1]);
        }
    }
    pen.hit(243, 87, 29, 10, Hit::Autoplay);
    // Under the buttons, where the plate is bare; another skin has its own picture there and
    // says it over the list and in the lab.
    if skin.own {
        automix(pen, v, 164, 105, 0xa8b0cc);
    }
}

/// Automix by its name, with a lamp before it that is lit while it is on.
fn automix(pen: &mut Pen, v: &View, x: i32, y: i32, off: u32) {
    let on = v.settings.automix;
    let lit = pen.skin.lcd();
    pen.on.fill(x, y + 1, 5, 5, if on { lit } else { 0x1c3a24 });
    pen.say("AUTOMIX", x + 8, y, x + 52, if v.down == Some(Hit::Automix) { 0xffffff } else if on { lit } else { off });
    pen.hit(x - 1, y - 1, 52, 9, Hit::Automix);
}

fn analyser(pen: &mut Pen, v: &View, x: i32, y: i32) {
    let skin = pen.skin;
    if !v.settings.amp_analyzer {
        return;
    }
    for yy in 0..16 {
        for xx in 0..76 {
            pen.on.dot(x + xx, y + yy, if xx % 2 == 0 && yy % 2 == 1 { skin.vis[1] } else { skin.vis[0] });
        }
    }
    for (i, (bar, peak)) in v.bars.iter().zip(v.peaks).enumerate() {
        let tall = (bar * 16.).round() as i32;
        let bx = x + i as i32 * 4;
        for k in 0..tall.min(16) {
            pen.on.fill(bx, y + 15 - k, 3, 1, skin.vis[(2 + 15 - k) as usize]);
        }
        let top = (peak * 16.).round() as i32;
        if top > 0 {
            pen.on.fill(bx, y + 16 - top.min(16), 3, 1, skin.vis[23]);
        }
    }
}

fn equalizer(pen: &mut Pen, v: &View, y: i32) {
    let skin = pen.skin;
    pen.on.put(&skin.eq, 0, 0, 275, 116, 0, y);
    pen.on.put(&skin.eq, 0, if v.focused { 134 } else { 149 }, 275, 14, 0, y);
    pen.hit(0, y, 275, 14, Hit::Drag);
    pen.on.put(&skin.eq, 0, if v.down == Some(Hit::ShowEq) { 125 } else { 116 }, 9, 9, 264, y + 3);
    pen.hit(264, y + 3, 9, 9, Hit::ShowEq);
    let down = |h: Hit| v.down == Some(h);
    let lamp = |x: i32, on: bool, h: Hit| x + if on { 59 } else { 0 } + if down(h) { 118 } else { 0 };
    let on = v.settings.eq.iter().any(|g| g.abs() > 0.01) || v.settings.preamp != 0.;
    pen.on.put(&skin.eq, lamp(10, on, Hit::Reset), 119, 26, 12, 14, y + 18);
    pen.hit(14, y + 18, 26, 12, Hit::Reset);
    pen.on.put(&skin.eq, lamp(36, v.settings.normalize, Hit::Level), 119, 32, 12, 40, y + 18);
    pen.hit(40, y + 18, 32, 12, Hit::Level);
    pen.on.put(&skin.eq, 224, if down(Hit::Preset) { 176 } else { 164 }, 44, 12, 217, y + 18);
    pen.hit(217, y + 18, 44, 12, Hit::Preset);
    // The curve, in the colours the skin has for each height.
    pen.on.put(&skin.eq, 0, 294, 113, 19, 86, y + 17);
    let mut last = None;
    for x in 0..113 {
        let t = (x as f32 - 2.) / 108. * 9.;
        let hz = 31.25 * 2f32.powf(t);
        let db = rillune_core::dsp::response(&v.settings.eq, hz).clamp(-12., 12.);
        let yy = 9 - (db / 12. * 9.).round() as i32;
        let (from, to) = last.map_or((yy, yy), |l: i32| (l.min(yy), l.max(yy)));
        for k in from..=to {
            pen.on.dot(86 + x, y + 17 + k, skin.eq.at(115, 294 + k));
        }
        last = Some(yy);
    }
    let values: Vec<(Hit, f32, i32)> = std::iter::once((Hit::Preamp, v.settings.preamp, 21))
        .chain(v.settings.eq.iter().enumerate().map(|(i, g)| (Hit::Band(i), *g, 78 + 18 * i as i32)))
        .collect();
    for (h, gain, x) in values {
        let up = 1. - held(v, h, 0.5 - gain / 24.);
        let f = (up * 27.).round() as i32;
        pen.on.put(&skin.eq, 13 + (f % 14) * 15, 164 + (f / 14) * 65, 14, 63, x, y + 38);
        pen.on.put(&skin.eq, 0, if down(h) { 176 } else { 164 }, 11, 11, x + 1, y + 38 + ((1. - up) * 51.).round() as i32);
        pen.hit(x, y + 38, 14, 63, h);
    }
}

/// The frame the list and the lab are put in, from the list's sheet.
fn window(pen: &mut Pen, v: &View, y: i32, h: i32, name: Option<&str>) {
    let skin = pen.skin;
    let top = if v.focused { 0 } else { 21 };
    let s = &skin.list;
    pen.on.put(s, 0, top, 25, 20, 0, y);
    for i in 0..9 {
        pen.on.put(s, 127, top, 25, 20, 25 + 25 * i, y);
    }
    pen.on.put(s, 153, top, 25, 20, 250, y);
    match name {
        None => pen.on.put(s, 26, top, 100, 20, 87, y),
        Some(name) => {
            let w = name.len() as i32 * 6;
            let ground = s.at(26 + 22, top + 5);
            pen.on.fill(137 - w / 2 - 5, y + 4, w + 9, 11, ground);
            pen.say(name, 137 - w / 2, y + 5, 270, if v.focused { 0xf4f0dc } else { 0x9098b4 });
        }
    }
    let mut at = y + 20;
    while at < y + h {
        let piece = PIECE.min(y + h - at);
        pen.on.put(s, 0, 42, 12, piece, 0, at);
        pen.on.put(s, 31, 42, 20, piece, 255, at);
        at += piece;
    }
    pen.hit(0, y, 275, 20, Hit::Drag);
}

fn lab(pen: &mut Pen, v: &View, y: i32) {
    let skin = pen.skin;
    window(pen, v, y, LAB, Some("SOUND LAB"));
    pen.on.fill(12, y + 20, 243, LAB - 22, skin.songs[2]);
    pen.on.fill(0, y + LAB - 2, 275, 2, 0x1e2030);
    pen.hit(264, y + 3, 9, 9, Hit::ShowLab);
    let s = v.settings;
    let linked = s.linked();
    let knobs = [
        (Hit::Speed, if linked { "SPEED" } else { "Speed" }, (s.speed - 0.5) / 1.5, format!("{:.2}x", s.speed)),
        (Hit::Pitch, "Pitch", s.pitch / 24. + 0.5, format!("{:+.1}", s.pitch)),
        (Hit::Reverb, "Reverb", s.reverb, format!("{:.0}%", s.reverb * 100.)),
        (Hit::Echo, "Echo", s.echo, format!("{:.0}%", s.echo * 100.)),
        (Hit::Drive, "Drive", s.distortion, format!("{:.0}%", s.distortion * 100.)),
        (Hit::Crossfade, "Fade", s.crossfade / 12., format!("{:.1}s", s.crossfade)),
    ];
    for (i, (h, name, value, shown)) in knobs.into_iter().enumerate() {
        let (x, yy) = (17 + 121 * (i as i32 / 3), y + 24 + 14 * (i as i32 % 3));
        let on = held(v, h, value);
        pen.say(name, x, yy + 1, x + 40, skin.songs[0]);
        pen.on.fill(x + 40, yy + 3, 44, 4, 0x14161f);
        pen.on.fill(x + 40, yy + 6, 44, 1, 0x3c4058);
        pen.on.fill(x + 41, yy + 4, (on * 42.) as i32, 2, skin.vis[(17. - on * 15.) as usize]);
        pen.on.put(&skin.eq, 0, if v.down == Some(h) { 176 } else { 164 }, 11, 11, x + 40 + (on * 33.) as i32, yy - 1);
        pen.say(&shown, x + 87, yy + 1, x + 119, skin.songs[1]);
        pen.hit(x + 40, yy - 1, 44, 11, h);
    }
    let foot = y + LAB - 29;
    let lamp = |pen: &mut Pen, x: i32, name: &str, on: bool, h: Hit| {
        let w = name.len() as i32 * 6 + 14;
        pen.on.fill(x, foot + 2, 5, 5, if on { skin.songs[0] } else { 0x1c3a24 });
        pen.say(name, x + 8, foot + 1, 255, skin.songs[if v.down == Some(h) { 1 } else { 0 }]);
        pen.hit(x, foot, w, 10, h);
        x + w + 4
    };
    let x = lamp(pen, 17, "LINK", linked, Hit::Link);
    let x = lamp(pen, x, "LEVEL", s.normalize, Hit::Level);
    let x = lamp(pen, x, "RESET", false, Hit::Reset);
    let name: String = v.preset.chars().take(((252 - x - 8) / 6).max(0) as usize).collect();
    lamp(pen, x, &name, false, Hit::Preset);
    automix(pen, v, 17, foot + 13, skin.songs[0]);
    pen.say(if s.automix { "songs run together" } else { "is off" }, 74, foot + 13, 255, skin.songs[0]);
}

fn list(pen: &mut Pen, v: &View, y: i32) {
    let skin = pen.skin;
    let high = LIST_FRAME + v.units.pieces.clamp(1, 20) * PIECE;
    window(pen, v, y, high - 38, None);
    let foot = y + high - 38;
    pen.on.put(&skin.list, 0, 72, 125, 38, 0, foot);
    pen.on.put(&skin.list, 126, 72, 150, 38, 125, foot);
    pen.hit(264, y + 3, 9, 9, Hit::ShowList);
    // At the left of its title, on the plate the title itself is on.
    let ground = skin.list.at(26 + 22, if v.focused { 0 } else { 21 } + 5);
    pen.on.fill(13, y + 4, 58, 11, ground);
    automix(pen, v, 16, y + 6, if v.focused { 0xf4f0dc } else { 0x9098b4 });
    let rows = v.units.rows();
    let inner = v.units.pieces.clamp(1, 20) * PIECE;
    pen.on.fill(12, y + 20, 243, inner, skin.songs[2]);
    let q = &v.state.queue;
    for r in 0..rows {
        let i = v.scroll + r;
        let Some(t) = q.tracks.get(i) else { break };
        let ry = y + 21 + r as i32 * ROW;
        if v.selected == Some(i) {
            pen.on.fill(12, ry - 1, 243, ROW, skin.songs[3]);
        }
        let colour = skin.songs[usize::from(q.current == Some(i))];
        let length = if t.duration > 0. { clock(t.duration as f32) } else { String::new() };
        let end = 252 - length.len() as i32 * 6;
        pen.say(&length, end, ry, 256, colour);
        let name = if t.artist.is_empty() { t.title.clone() } else { format!("{} - {}", t.artist, t.title) };
        pen.say(&format!("{}. {name}", i + 1), 14, ry, end - 4, colour);
        pen.hit(12, ry - 1, 243, ROW, Hit::Row(i));
    }
    if q.tracks.is_empty() {
        pen.say("Drop music here, or press ADD.", 46, y + 20 + inner / 2 - 4, 252, skin.songs[0]);
    }
    let most = q.tracks.len().saturating_sub(rows).max(1) as f32;
    let at = held(v, Hit::Scroll, v.scroll as f32 / most);
    pen.on.put(&skin.list, if v.down == Some(Hit::Scroll) { 61 } else { 52 }, 53, 8, 18, 260, y + 20 + (at * (inner - 18) as f32) as i32);
    pen.hit(258, y + 20, 12, inner, Hit::Scroll);
    for (i, h) in [Hit::Open, Hit::Remove, Hit::Find, Hit::Clear].into_iter().enumerate() {
        pen.hit(11 + 29 * i as i32, foot + 8, 27, 18, h);
        if v.down == Some(h) {
            pen.on.fill(11 + 29 * i as i32, foot + 8, 27, 1, 0x14151f);
            pen.on.fill(11 + 29 * i as i32, foot + 8, 1, 18, 0x14151f);
        }
    }
    let whole: f64 = q.tracks.iter().map(|t| t.duration.max(0.)).sum();
    let say = match v.find {
        Some(words) => format!("{words}_"),
        None => format!("{}/{}", clock(v.state.position), clock(whole as f32)),
    };
    let from = say.chars().count().saturating_sub(15);
    let say: String = say.chars().skip(from).collect();
    pen.lcd(&say, 135, foot + 12, 133, 227);
    pen.hit(125 + 130, foot + 18, 20, 20, Hit::Grow);
    for k in 0..4 {
        for j in 0..=k {
            pen.on.dot(125 + 146 - j * 2, foot + 28 + k * 2, 0x8088a8);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rillune_core::model::{Queue, Track};
    use std::sync::Arc;

    fn view<'a>(state: &'a State, settings: &'a Settings, units: Units, bars: &'a [f32; BARS]) -> View<'a> {
        View {
            state, settings, units, bars, peaks: bars,
            title: Some("Somebody - A name that is too long for the display it is shown on".into()),
            kbps: "1411".into(), khz: "44".into(), liked: true, line: String::new(), sleep: Some("12:00 left".into()),
            preset: "A preset with a very long name of its own".into(), marquee: 33., remaining: true, scroll: 0,
            selected: Some(1), find: None, held: None, down: None, focused: true,
        }
    }

    #[test]
    fn every_arrangement_is_drawn_and_every_control_can_be_reached() {
        let skin = Skin::own();
        let mut q = Queue::default();
        q.tracks = (0..200).map(|i| Track { id: i.to_string(), title: format!("Song {i} žćč 字"), artist: "Somebody".into(), duration: 200., ..Track::default() }).collect();
        q.current = Some(3);
        let state = State { queue: Arc::new(q), playing: true, position: 61., duration: 200., ..State::default() };
        let settings = Settings { amp_analyzer: true, speed: 2., pitch: 12., reverb: 1., echo: 1., distortion: 1., crossfade: 12., balance: 1., preamp: 12., eq: [12.; 10], volume: 1., ..Settings::default() };
        let bars = [1.; BARS];
        for n in 0..32 {
            let units = Units { eq: n & 1 > 0, list: n & 2 > 0, lab: n & 4 > 0, words: true, shade: n & 8 > 0, pieces: if n & 16 > 0 { 20 } else { 1 } };
            let mut on = Sheet::new(WIDTH as usize, units.height() as usize, 0xFF00FF);
            let mut hits = Vec::new();
            draw(&mut Pen { on: &mut on, skin: &skin, hits: &mut hits }, &view(&state, &settings, units, &bars), true);
            assert!(!on.px.contains(&0xFF00FF), "a hole in {units:?}");
            for (r, h) in &hits {
                assert!(r.x >= 0 && r.y >= 0 && r.x + r.w <= WIDTH && r.y + r.h <= units.height(), "{h:?} {r:?}");
                let (x, y) = (r.x as f32 + 1., r.y as f32 + 1.);
                let top = hits.iter().rev().find(|(r, _)| r.contains(x, y)).map(|(_, h)| *h);
                assert!(top == Some(*h) || *h == Hit::Drag || matches!((top, h), (Some(_), Hit::Row(_))), "{h:?} is under {top:?}");
            }
        }
    }

    #[test]
    fn a_song_longer_than_an_hour_and_no_song_at_all_are_drawn() {
        let skin = Skin::own();
        for state in [State::default(), State { position: 9000., duration: 36000., playing: true, ..State::default() }] {
            let (settings, bars) = (Settings::default(), [0.; BARS]);
            let units = Units { lab: true, ..Units::default() };
            let mut on = Sheet::new(WIDTH as usize, units.height() as usize, 0);
            draw(&mut Pen { on: &mut on, skin: &skin, hits: &mut Vec::new() }, &view(&state, &settings, units, &bars), true);
        }
    }

    #[test]
    fn automix_is_named_under_the_buttons_over_the_list_and_in_the_lab() {
        let skin = Skin::own();
        let units = Units { eq: false, lab: true, ..Units::default() };
        let (state, bars) = (State::default(), [0.; BARS]);
        let drawn = |automix: bool| {
            let settings = Settings { automix, ..Settings::default() };
            let mut on = Sheet::new(WIDTH as usize, units.height() as usize, 0);
            let mut hits = Vec::new();
            draw(&mut Pen { on: &mut on, skin: &skin, hits: &mut hits }, &view(&state, &settings, units, &bars), true);
            (on, hits.into_iter().filter(|(_, h)| *h == Hit::Automix).map(|(r, _)| r).collect::<Vec<_>>())
        };
        let ((off, places), (on, _)) = (drawn(false), drawn(true));
        assert_eq!(places.len(), 3);
        for r in places {
            let look = |s: &Sheet| (r.y..r.y + r.h).flat_map(|y| (r.x..r.x + r.w).map(move |x| (x, y))).map(|(x, y)| s.at(x, y)).collect::<Vec<_>>();
            assert_ne!(look(&off), look(&on), "it looks the same on and off at {r:?}");
        }
    }
}
