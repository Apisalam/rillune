//! The part of the engine that plays a transition.
//!
//! Every song Rillune may mix has a `Deck` between its decoder and its effects. Most of the
//! time a deck only hands on what it gets. For a transition the next song is opened early and
//! waits, wound to its place, while the old song's deck watches for the moment to leave: both
//! are pulled by the same output, sample after sample, so the new song begins on the very
//! sample the old one says, and no clock of the engine's has a part in it.
//!
//! A song that plays at another tempo for a while goes through the stretcher the Sound Lab's
//! pitch uses. It needs to hear a little ahead; a deck reads that ahead beforehand and gives
//! it back afterwards, so that nothing is missing and nothing is late when it is done.

use super::plan::{Style, Transition};
use crate::dsp::Clock;
use rodio::Source;
use std::{
    collections::VecDeque,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU8, AtomicU32, Ordering::{Acquire, Relaxed, Release}},
    },
    time::Duration,
};

/// What a deck still knows of what was just heard, in seconds: the stretcher begins with it.
const BEHIND: f32 = 0.17;
/// Frames the stretcher gives at a time.
const BLOCK: usize = 256;
/// How long a cut takes: as short as it can be without a click.
const CUT: f32 = 0.008;
/// The loudest boost and the deepest cut the bass gets, in dB.
const BASS: [f32; 2] = [-30., 4.];

/// What a deck is told to do.
pub struct Part {
    pub plan: Transition,
    pub what: What,
    /// Made by the engine, so that the thread of the output makes nothing.
    bend: Option<Box<Bend>>,
    echo: Vec<f32>,
}
pub enum What {
    /// Go, and let the song of this turn in.
    Leave(Turn),
    /// Come in when it is time.
    Enter,
}
impl Part {
    pub fn leave(plan: Transition, next: Turn, channels: u16, rate: u32) -> Self {
        let echo = if plan.style == Style::EchoOut { vec![0.; (plan.beat() * rate as f32) as usize * channels as usize] } else { Vec::new() };
        Self { bend: (plan.old_rate != 1.).then(|| Box::new(Bend::new(channels, rate))), what: What::Leave(next), plan, echo }
    }
    pub fn enter(plan: Transition, channels: u16, rate: u32) -> Self {
        Self { bend: (plan.new_rate != 1.).then(|| Box::new(Bend::new(channels, rate))), what: What::Enter, plan, echo: Vec::new() }
    }
}

/// What the listener says while two songs are heard.
const STAY: u8 = 1;
const HURRY: u8 = 2;

#[derive(Default)]
struct Shared {
    part: Mutex<Option<Part>>,
    news: AtomicBool,
    /// The song is wound to its place and not heard yet.
    waits: AtomicBool,
    /// It has everything it needs to begin.
    ready: AtomicBool,
    fired: AtomicBool,
    /// The moment came and the song was not ready.
    missed: AtomicBool,
    /// Nothing comes of it.
    off: AtomicBool,
    said: AtomicU8,
    /// Whether the gain and the bass below are anything but as they are.
    shaped: AtomicBool,
    gain: AtomicU32,
    bass: AtomicU32,
}
/// What the engine, a deck and its effects know of one song's part in a transition.
#[derive(Clone, Default)]
pub struct Turn(Arc<Shared>);
impl Turn {
    /// Give the deck its part. A song that is to come in waits from now on.
    pub fn give(&self, part: Part) {
        self.0.off.store(false, Release);
        if matches!(part.what, What::Enter) {
            self.0.waits.store(true, Release);
        }
        *self.0.part.lock().unwrap_or_else(|p| p.into_inner()) = Some(part);
        self.0.news.store(true, Release);
    }
    /// The transition does not take place. Whatever the old song had begun it lets go of.
    pub fn call_off(&self) {
        self.0.off.store(true, Release);
    }
    pub fn fired(&self) -> bool {
        self.0.fired.load(Acquire)
    }
    pub fn missed(&self) -> bool {
        self.0.missed.load(Acquire)
    }
    pub fn ready(&self) -> bool {
        self.0.ready.load(Acquire)
    }
    /// The old song stays after all, and the new one goes again.
    pub fn stay(&self) {
        self.0.said.store(STAY, Release);
    }
    /// The new song takes over at once.
    pub fn hurry(&self) {
        self.0.said.store(HURRY, Release);
    }
    /// Asked by the effects before every frame: whether the song still waits.
    pub(crate) fn waits(&self) -> bool {
        if !self.0.waits.load(Relaxed) {
            return false;
        }
        if self.0.fired.load(Acquire) {
            self.0.waits.store(false, Release);
            return false;
        }
        true
    }
    /// How loud the song is to be, and how much more or less bass it has, in dB. None: as it is.
    pub(crate) fn shape(&self) -> Option<(f32, f32)> {
        self.0.shaped.load(Relaxed).then(|| (f32::from_bits(self.0.gain.load(Relaxed)), f32::from_bits(self.0.bass.load(Relaxed))))
    }
    fn set(&self, side: Side) {
        self.0.gain.store(side.gain.to_bits(), Relaxed);
        self.0.bass.store(side.bass.to_bits(), Relaxed);
        self.0.shaped.store(true, Relaxed);
    }
    fn plain(&self) {
        self.0.shaped.store(false, Relaxed);
    }
}

/// How one of the two songs sounds at a moment.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Side {
    pub gain: f32,
    pub bass: f32,
}
const FULL: Side = Side { gain: 1., bass: 0. };

fn rise(x: f32) -> f32 {
    (x.clamp(0., 1.) * std::f32::consts::FRAC_PI_2).sin()
}
fn smooth(x: f32) -> f32 {
    let x = x.clamp(0., 1.);
    x * x * (3. - 2. * x)
}
/// Both songs so many seconds into the transition: the old one, and the new one. Together
/// they are as loud as one, the bass by itself as well.
pub fn sides(t: &Transition, at: f32) -> (Side, Side) {
    let x = at / t.seconds.max(0.001);
    match t.style {
        Style::Cut => (Side { gain: rise(1. - at / CUT), bass: 0. }, Side { gain: rise(at / CUT), bass: 0. }),
        // The echo has no bass, or it would be in the way of the new song's.
        Style::EchoOut => (Side { gain: 1. - smooth((x - 0.8) / 0.2), bass: -14. * smooth(at / t.beat() * 2.) }, Side { gain: rise(at / CUT), bass: 0. }),
        Style::Blend => (Side { gain: rise(1. - x), bass: 0. }, Side { gain: rise(x), bass: 0. }),
        Style::BassSwap => {
            // Handed over within a beat.
            let part = (t.beat() / t.seconds).clamp(0.02, 0.25);
            let low = (x - 0.5) / part + 0.5;
            let side = |gain: f32, low: f32| Side { gain, bass: (20. * (low.max(1e-4) / gain.max(1e-4)).log10()).clamp(BASS[0], BASS[1]) };
            (side(rise(1. - x), rise(1. - low)), side(rise(x), rise(low)))
        }
    }
}
/// Such a side on its way to another.
fn towards(a: Side, b: Side, k: f32) -> Side {
    let k = smooth(k);
    Side { gain: a.gain + (b.gain - a.gain) * k, bass: a.bass + (b.bass - a.bass) * k }
}

/// The stretcher, and where in the song it is.
struct Bend {
    stretch: signalsmith_stretch::Stretch,
    channels: usize,
    before: usize,
    after: usize,
    /// The next frame of the song it is to be given.
    fed: u64,
    part: f64,
    /// How much of the song it had been given at the start of each block, to tell which place
    /// is heard: that is a while behind.
    given: VecDeque<u64>,
    made: u64,
    out: Vec<f32>,
    read: usize,
}
impl Bend {
    fn new(channels: u16, rate: u32) -> Self {
        // As the shifter of the effects: a phone gets the lighter one.
        let stretch = if cfg!(any(target_os = "android", target_os = "ios")) {
            signalsmith_stretch::Stretch::preset_cheaper(u32::from(channels), rate)
        } else {
            signalsmith_stretch::Stretch::preset_default(u32::from(channels), rate)
        };
        let (before, after) = (stretch.input_latency(), stretch.output_latency());
        Self { stretch, channels: channels as usize, before, after, fed: 0, part: 0., given: VecDeque::with_capacity(64), made: 0, out: Vec::with_capacity(BLOCK * 8 * channels as usize), read: 0 }
    }
    /// How far ahead of what is heard it has to read.
    fn ahead(&self) -> usize {
        self.before + self.after + self.after / 8 + BLOCK * 2
    }
    /// The place in the song of the next frame it gives, in frames.
    fn heard(&self) -> f64 {
        let block = BLOCK as f64;
        // Blocks are counted from the first it made, which is before the first it gave.
        let at = self.made as f64 - (self.out.len() - self.read) as f64 / self.channels as f64 - self.after as f64;
        let last = self.made / BLOCK as u64;
        let first = last - (self.given.len() as u64 - 1);
        let i = ((at / block).floor() as i64 - first as i64).clamp(0, self.given.len() as i64 - 2) as usize;
        let (a, b) = (self.given[i] as f64, self.given[i + 1] as f64);
        let from = (first as f64 + i as f64) * block;
        a + (b - a) * (at - from) / block - self.before as f64
    }
}

enum Role {
    Plain,
    /// Waiting for the moment to go, and going: how many frames ago it came.
    Leave { plan: Transition, next: Turn, since: Option<u64>, said: Option<(u8, u64)> },
    Enter { plan: Transition, skip: u64, since: Option<u64>, said: Option<(u8, u64)> },
    /// Back to the song's own tempo, from this one, in so many frames.
    Relax { rate: f32, since: u64, frames: u64 },
}

pub struct Deck<S> {
    inner: S,
    channels: usize,
    rate: f32,
    clock: Clock,
    turn: Turn,
    role: Role,
    /// Nothing to do but hand on.
    idle: bool,
    frame: Vec<f32>,
    part: usize,
    /// Samples read ahead, the place in the song of the first of them, and the next one to be
    /// heard when nothing is stretched.
    ahead: Vec<f32>,
    base: u64,
    front: usize,
    ended: bool,
    bend: Option<Box<Bend>>,
    /// A stretcher that is not needed yet.
    spare: Option<Box<Bend>>,
    /// Going over between the stretched sound and the song itself: which way, how far, and
    /// where in the song the plain one is.
    over: Option<(bool, usize, u64)>,
    echo: Vec<f32>,
    echo_at: usize,
    echo_full: bool,
    /// Frames handed on, as the effects count them.
    out: u64,
}
impl<S: Source> Deck<S> {
    pub fn new(inner: S, clock: Clock, turn: Turn) -> Self {
        let channels = inner.channels().get() as usize;
        Self {
            rate: inner.sample_rate().get() as f32,
            channels,
            inner,
            clock,
            turn,
            role: Role::Plain,
            idle: true,
            frame: vec![0.; channels],
            part: 0,
            ahead: Vec::new(),
            base: 0,
            front: 0,
            ended: false,
            bend: None,
            spare: None,
            over: None,
            echo: Vec::new(),
            echo_at: 0,
            echo_full: false,
            out: 0,
        }
    }
    fn there(&self) -> usize {
        (self.ahead.len() - self.front) / self.channels
    }
    /// The place in the song that is heard next, in frames, with the silence of a song that
    /// waited for data in it.
    fn place(&self) -> f64 {
        match &self.bend {
            Some(b) => b.heard(),
            None => (self.base + (self.front / self.channels) as u64) as f64,
        }
    }
    /// One frame more of the song into what was read ahead. Not one of silence when the
    /// decoder has fallen behind and nobody listens yet: then it is said that there is none.
    fn pull(&mut self, patient: bool) -> bool {
        if self.ended {
            return false;
        }
        let silent = self.clock.silent();
        let from = self.ahead.len();
        for _ in 0..self.channels {
            match self.inner.next() {
                Some(s) => self.ahead.push(s),
                None => {
                    self.ended = true;
                    self.ahead.truncate(from);
                    return false;
                }
            }
        }
        if patient && self.clock.silent() != silent {
            self.clock.unheard();
            self.ahead.truncate(from);
            return false;
        }
        true
    }
    /// What is long past goes.
    fn tidy(&mut self) {
        let keep = (BEHIND * self.rate) as usize * self.channels;
        if self.front > keep * 3 {
            let gone = self.front - keep;
            self.ahead.drain(..gone);
            self.base += (gone / self.channels) as u64;
            self.front = keep;
        }
    }
    /// The stretcher begins where the song is. What it needs has been read.
    fn engage(&mut self, rate: f32, heard: bool) {
        let Some(mut b) = self.spare.take() else { return };
        let c = self.channels;
        let start = self.front + b.before * c;
        while self.ahead.len() < start {
            // The song is over in there: silence.
            self.ahead.push(0.);
        }
        b.stretch.reset();
        b.stretch.seek(&self.ahead[..start], f64::from(rate));
        let place = self.base + (self.front / c) as u64;
        b.fed = place + b.before as u64;
        (b.made, b.part, b.read) = (0, 0., 0);
        b.out.clear();
        b.given.clear();
        b.given.push_back(b.fed);
        self.bend = Some(b);
        // The first it gives is from before this place.
        let after = self.bend.as_ref().map_or(0, |b| b.after);
        while self.bend.as_ref().is_some_and(|b| b.out.len() < after * c) {
            self.stretch(rate);
        }
        if let Some(b) = &mut self.bend {
            b.read = after * c;
        }
        if heard {
            self.over = Some((true, 0, place));
        }
    }
    /// One block more out of the stretcher, at this rate.
    fn stretch(&mut self, rate: f32) {
        let c = self.channels;
        let Some(mut b) = self.bend.take() else { return };
        let want = b.part + BLOCK as f64 * f64::from(rate);
        let n = want as usize;
        b.part = want - n as f64;
        let from = (b.fed - self.base) as usize * c;
        while self.ahead.len() < from + n * c {
            if !self.pull(false) {
                self.ahead.resize(from + n * c, 0.);
            }
        }
        if b.read > BLOCK * c * 4 {
            let gone = b.read;
            b.out.drain(..gone);
            b.read = 0;
        }
        let at = b.out.len();
        b.out.resize(at + BLOCK * c, 0.);
        b.stretch.process(&self.ahead[from..from + n * c], &mut b.out[at..]);
        b.fed += n as u64;
        b.made += BLOCK as u64;
        b.given.push_back(b.fed);
        if b.given.len() > 48 {
            b.given.pop_front();
        }
        self.bend = Some(b);
    }
    /// From the stretched sound back to the song itself, there where the two are most alike.
    fn release(&mut self) {
        let c = self.channels;
        const LOOK: usize = 1024;
        const REACH: i64 = 220;
        while self.bend.as_ref().is_some_and(|b| (b.out.len() - b.read) / c < LOOK) {
            self.stretch(1.);
        }
        let Some(b) = &self.bend else { return };
        let middle = b.heard().round() as i64;
        let mono = |v: &[f32], i: usize| v[i * c..i * c + c].iter().sum::<f32>();
        let mut best = (f32::MIN, middle);
        for off in -REACH..=REACH {
            let from = middle + off - self.base as i64;
            if from < 0 || (from as usize + LOOK) * c > self.ahead.len() {
                continue;
            }
            let (mut both, mut own) = (0f32, 1e-9f32);
            for i in (0..LOOK).step_by(4) {
                let y = mono(&self.ahead, from as usize + i);
                both += mono(&b.out[b.read..], i) * y;
                own += y * y;
            }
            let alike = both / own.sqrt() - off.unsigned_abs() as f32 * 1e-6;
            if alike > best.0 {
                best = (alike, middle + off);
            }
        }
        self.over = Some((false, 0, best.1.max(0) as u64));
    }
    /// The next frame of the song, stretched or as it is. False when it is over.
    fn song(&mut self, rate: f32) -> bool {
        let c = self.channels;
        if self.bend.is_none() {
            if self.there() == 0 && !self.pull(false) {
                return false;
            }
            let at = self.front;
            self.frame.copy_from_slice(&self.ahead[at..at + c]);
            self.front += c;
            self.tidy();
            return true;
        }
        if self.bend.as_ref().is_some_and(|b| b.read >= b.out.len()) {
            self.stretch(rate);
        }
        let end = self.base + (self.ahead.len() / c) as u64;
        let Some(b) = &mut self.bend else { return false };
        // Over when what is heard is past the last frame there was.
        if self.ended && b.heard() as u64 + 1 >= end.min(b.fed) {
            return false;
        }
        self.frame.copy_from_slice(&b.out[b.read..b.read + c]);
        b.read += c;
        let heard = b.heard().max(0.) as u64;
        if let Some((to_stretched, n, place)) = self.over {
            let long = (self.rate * if to_stretched { 0.012 } else { 0.020 }) as usize;
            let x = (n as f32 + 0.5) / long as f32;
            let k = if to_stretched { 1. - x } else { x };
            let at = (place.saturating_sub(self.base) as usize + n) * c;
            for (i, f) in self.frame.iter_mut().enumerate() {
                *f = *f * (1. - k) + self.ahead.get(at + i).copied().unwrap_or(0.) * k;
            }
            self.over = Some((to_stretched, n + 1, place));
            if n + 1 >= long {
                self.over = None;
                if !to_stretched {
                    self.front = at + c;
                    self.spare = None;
                    self.bend = None;
                    return true;
                }
            }
        }
        // The plain place goes along, so that what is past can be let go of.
        if heard > self.base {
            self.front = (((heard - self.base) as usize) * c).min(self.ahead.len());
        }
        self.tidy();
        true
    }
    fn take_part(&mut self) {
        let Ok(mut part) = self.turn.0.part.try_lock() else { return };
        self.turn.0.news.store(false, Release);
        let Some(p) = part.take() else { return };
        drop(part);
        self.idle = false;
        // A song still on its way back to its own tempo has its stretcher already.
        if self.bend.is_none() {
            self.spare = p.bend;
        }
        self.echo = p.echo;
        (self.echo_at, self.echo_full) = (0, false);
        self.role = match p.what {
            What::Leave(next) => Role::Leave { plan: p.plan, next, since: None, said: None },
            What::Enter => Role::Enter { plan: p.plan, skip: (f64::from(p.plan.enter) * f64::from(self.rate)).round() as u64, since: None, said: None },
        };
    }
    /// The next frame. False when the song is over, or has gone.
    fn step(&mut self) -> bool {
        if self.turn.0.news.load(Acquire) {
            self.take_part();
        }
        match std::mem::replace(&mut self.role, Role::Plain) {
            Role::Plain => {
                self.song(1.)
            }
            Role::Leave { plan, next, since, said } => self.leaving(plan, next, since, said),
            Role::Enter { plan, skip, since, said } => self.entering(plan, skip, since, said),
            Role::Relax { rate, since, frames } => {
                let x = since as f32 / frames.max(1) as f32;
                if self.bend.is_none() {
                    return self.song(1.);
                }
                if self.over.is_none() && x >= 1. {
                    self.release();
                }
                self.role = Role::Relax { rate, since: since + 1, frames };
                self.song(rate + (1. - rate) * smooth(x))
            }
        }
    }
    fn relax(&mut self, rate: f32, seconds: f32) {
        self.turn.plain();
        self.role = Role::Relax { rate, since: 0, frames: (seconds * self.rate) as u64 };
    }
    fn leaving(&mut self, plan: Transition, next: Turn, since: Option<u64>, mut said: Option<(u8, u64)>) -> bool {
        let Some(at) = since else {
            // A frame is not cut in two: the nearest is the moment.
            let now = ((self.place() - self.clock.silent() as f64 + 0.5) / f64::from(self.rate)) as f32;
            let begins = plan.begins();
            let mut rate = 1.;
            if plan.ramp > 0. {
                rate = 1. + (plan.old_rate - 1.) * smooth((now - begins) / (plan.leave - begins).max(0.01));
                if let Some(needs) = self.spare.as_ref().map(|b| b.ahead()) {
                    if now > begins - 0.6 && self.there() < needs {
                        // Two for every one that is heard, until there is enough.
                        self.pull(true);
                        self.pull(true);
                    }
                    if now >= begins && self.there() >= needs {
                        self.engage(rate, true);
                    }
                }
            }
            if next.0.off.load(Acquire) || self.turn.0.off.load(Acquire) {
                self.relax(rate, 2.);
                return self.song(rate);
            }
            // The place the next song comes in is counted to the sample.
            if self.place() - self.clock.silent() as f64 >= f64::from(plan.leave) * f64::from(self.rate) - 0.5 {
                if !next.ready() || plan.ramp > 0. && self.bend.is_none() {
                    next.0.missed.store(true, Release);
                    self.relax(rate, 2.);
                    return self.song(rate);
                }
                next.0.fired.store(true, Release);
                return self.leaving(plan, next, Some(0), None);
            }
            let more = self.song(rate);
            if !self.echo.is_empty() {
                for s in &self.frame {
                    self.echo[self.echo_at] = *s;
                    self.echo_at += 1;
                    if self.echo_at == self.echo.len() {
                        (self.echo_at, self.echo_full) = (0, true);
                    }
                }
            }
            self.role = Role::Leave { plan, next, since: None, said };
            return more;
        };
        let hertz = self.rate;
        let time = |frames: u64| frames as f32 / hertz;
        let word = next.0.said.load(Relaxed);
        if word != 0 && said.is_none() {
            said = Some((word, at));
        }
        let (mut side, _) = sides(&plan, time(at));
        let mut over = time(at) >= if plan.style == Style::Cut { CUT } else { plan.seconds };
        let mut dry = 1.;
        if plan.style == Style::EchoOut {
            dry = 1. - smooth(time(at) / 0.012);
        }
        if let Some((word, from)) = said {
            let k = time(at - from) / plan.beat().clamp(0.25, 0.8);
            let (then, _) = sides(&plan, time(from));
            if word == STAY {
                side = towards(then, FULL, k);
                dry = dry.max(smooth(k));
                over = false;
                if k >= 1. {
                    self.echo = Vec::new();
                    self.relax(plan.old_rate, 3.);
                    return self.song(plan.old_rate);
                }
            } else {
                side = towards(then, Side { gain: 0., ..then }, k);
                over |= k >= 1.;
            }
        }
        if over {
            return false;
        }
        self.turn.set(side);
        if !self.song(plan.old_rate) {
            // The song itself is over; its echo is not.
            if self.echo.is_empty() {
                return false;
            }
            self.frame.fill(0.);
        }
        if !self.echo.is_empty() && (self.echo_full || self.echo_at > 0) {
            let long = if self.echo_full { self.echo.len() } else { self.echo_at };
            let first = if self.echo_full { self.echo_at } else { 0 };
            let beats = time(at) / plan.beat();
            let within = (at as usize * self.channels) % long;
            // The seam of the loop is taken in, or it would click.
            let seam = (within / self.channels) as f32 / (self.rate * 0.004);
            let last = ((long - within) / self.channels) as f32 / (self.rate * 0.004);
            let gain = 0.75 * (-0.5 * beats).exp() * seam.min(last).min(1.) * (1. - dry);
            for (i, f) in self.frame.iter_mut().enumerate() {
                *f = *f * dry + self.echo[(first + within + i) % self.echo.len()] * gain;
            }
        }
        self.role = Role::Leave { plan, next, since: Some(at + 1), said };
        true
    }
    fn entering(&mut self, plan: Transition, mut skip: u64, since: Option<u64>, mut said: Option<(u8, u64)>) -> bool {
        let c = self.channels;
        let Some(at) = since else {
            if self.turn.0.waits.load(Relaxed) {
                // Wound to its place, many frames for every one that passes, and then as far
                // ahead as the stretcher needs, or a little.
                let place = self.base + (self.front / c) as u64;
                let needs = self.spare.as_ref().map_or(BLOCK, |b| b.ahead());
                if place < skip {
                    for _ in 0..24.min(skip - place) {
                        if !self.pull(true) {
                            break;
                        }
                        self.front += c;
                    }
                    self.tidy();
                } else if self.bend.is_none() {
                    if self.there() < needs {
                        for _ in 0..8 {
                            if !self.pull(true) {
                                break;
                            }
                        }
                    }
                    if self.there() >= needs {
                        if self.spare.is_some() {
                            self.engage(plan.new_rate, false);
                        }
                        self.turn.0.ready.store(true, Release);
                    }
                }
                self.frame.fill(0.);
                self.role = Role::Enter { plan, skip, since, said };
                return true;
            }
            skip = 0;
            return self.entering(plan, skip, Some(0), None);
        };
        let hertz = self.rate;
        let time = |frames: u64| frames as f32 / hertz;
        let word = self.turn.0.said.load(Relaxed);
        if word != 0 && said.is_none() {
            said = Some((word, at));
        }
        let trim = 10f32.powf(plan.trim / 20.);
        let (_, mut side) = sides(&plan, time(at));
        let mut long = plan.seconds;
        if let Some((word, from)) = said.filter(|(_, from)| time(*from) < plan.seconds) {
            let k = time(at - from) / plan.beat().clamp(0.25, 0.8);
            let (_, then) = sides(&plan, time(from));
            if word == STAY {
                if k >= 1. {
                    return false;
                }
                side = towards(then, Side { gain: 0., ..then }, k);
            } else {
                side = towards(then, FULL, k);
                long = time(from) + plan.beat().clamp(0.25, 0.8);
            }
        }
        // Afterwards, back to its own tempo and its own loudness.
        let mut rate = plan.new_rate;
        if time(at) >= long {
            let x = (time(at) - long) / plan.ease.max(0.05);
            rate += (1. - rate) * smooth(x);
            side = Side { gain: trim + (1. - trim) * smooth(x), bass: 0. };
            if x >= 1. {
                if self.bend.is_some() && self.over.is_none() {
                    self.release();
                }
                if self.bend.is_none() {
                    self.turn.plain();
                    return self.song(1.);
                }
            }
        } else {
            side.gain *= trim;
        }
        self.turn.set(side);
        self.role = Role::Enter { plan, skip, since: Some(at + 1), said };
        self.song(rate)
    }
    /// The clock counts what comes out; the song may be elsewhere.
    fn tell(&self) {
        self.clock.shift((self.place() - self.out as f64) / f64::from(self.rate));
    }
}
impl<S: Source> Iterator for Deck<S> {
    type Item = f32;
    fn next(&mut self) -> Option<f32> {
        if !self.idle && self.part == 0 && matches!(self.role, Role::Plain) && self.bend.is_none() && self.there() == 0 {
            // Everything that was read ahead has been heard: out of the way again.
            self.base += (self.ahead.len() / self.channels) as u64;
            self.ahead.clear();
            self.front = 0;
            self.spare = None;
            self.idle = true;
        }
        if self.idle {
            if self.part != 0 || !self.turn.0.news.load(Relaxed) {
                let sample = self.inner.next()?;
                self.part += 1;
                if self.part == self.channels {
                    self.part = 0;
                    self.base += 1;
                    self.out += 1;
                }
                return Some(sample);
            }
        }
        if self.part == 0 {
            let waits = self.turn.0.waits.load(Relaxed);
            if !self.step() {
                return None;
            }
            // What is read while nobody listens is not counted there either.
            self.out += u64::from(!waits);
            if self.out.is_multiple_of(64) || self.idle {
                self.tell();
            }
        }
        let sample = self.frame[self.part];
        self.part = (self.part + 1) % self.channels;
        Some(sample)
    }
}
impl<S: Source> Source for Deck<S> {
    fn current_span_len(&self) -> Option<usize> {
        None
    }
    fn channels(&self) -> rodio::ChannelCount {
        self.inner.channels()
    }
    fn sample_rate(&self) -> rodio::SampleRate {
        self.inner.sample_rate()
    }
    fn total_duration(&self) -> Option<Duration> {
        self.inner.total_duration()
    }
    /// Moved by hand, a song is itself again: whatever part it had is over.
    fn try_seek(&mut self, pos: Duration) -> Result<(), rodio::source::SeekError> {
        self.inner.try_seek(pos)?;
        self.role = Role::Plain;
        (self.bend, self.spare, self.over) = (None, None, None);
        self.ahead.clear();
        self.echo = Vec::new();
        (self.front, self.part, self.ended, self.idle) = (0, 0, false, true);
        self.base = (pos.as_secs_f64() * f64::from(self.rate)) as u64;
        self.out = self.base;
        self.turn.0.waits.store(false, Release);
        self.turn.plain();
        self.clock.shift(0.);
        Ok(())
    }
}

/// Where the songs of a mix come together: one limiter over the sum of them, and one pause
/// for all, at the same sample, or two songs that ran together would not afterwards.
pub struct Bus {
    mixer: rodio::mixer::Mixer,
    shared: Arc<BusShared>,
}
#[derive(Default)]
struct BusShared {
    paused: AtomicBool,
    /// Two songs may be heard at once: the limiter looks.
    guard: AtomicBool,
    gone: AtomicBool,
}
impl Bus {
    pub fn new(output: &rodio::mixer::Mixer, channels: rodio::ChannelCount, rate: rodio::SampleRate) -> Self {
        let (mixer, songs) = rodio::mixer::mixer(channels, rate);
        let shared = Arc::new(BusShared::default());
        output.add(Sum { songs, shared: shared.clone(), limiter: crate::dsp::Limiter::new(channels.get() as usize, rate.get()), channel: 0, paused: false });
        Self { mixer, shared }
    }
    pub fn mixer(&self) -> &rodio::mixer::Mixer {
        &self.mixer
    }
    pub fn pause(&self, on: bool) {
        self.shared.paused.store(on, Release);
    }
    pub fn guard(&self, on: bool) {
        self.shared.guard.store(on, Release);
    }
}
impl Drop for Bus {
    fn drop(&mut self) {
        self.shared.gone.store(true, Release);
    }
}
struct Sum {
    songs: rodio::mixer::MixerSource,
    shared: Arc<BusShared>,
    limiter: crate::dsp::Limiter,
    channel: usize,
    paused: bool,
}
impl Iterator for Sum {
    type Item = f32;
    fn next(&mut self) -> Option<f32> {
        if self.channel == 0 {
            if self.shared.gone.load(Acquire) {
                return None;
            }
            self.paused = self.shared.paused.load(Acquire);
            self.limiter.watch(self.shared.guard.load(Relaxed));
        }
        let channel = self.channel;
        self.channel = (self.channel + 1) % self.songs.channels().get() as usize;
        if self.paused {
            return Some(0.);
        }
        let sum = self.songs.next().unwrap_or(0.);
        Some(self.limiter.push(sum, channel))
    }
}
impl Source for Sum {
    fn current_span_len(&self) -> Option<usize> {
        None
    }
    fn channels(&self) -> rodio::ChannelCount {
        self.songs.channels()
    }
    fn sample_rate(&self) -> rodio::SampleRate {
        self.songs.sample_rate()
    }
    fn total_duration(&self) -> Option<Duration> {
        None
    }
}
