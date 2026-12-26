//! How one song goes over into the next, worked out from what is known of both. Nothing is
//! played here and nothing is asked: the same two songs always get the same answer.

use super::analyse::{Analysis, Kind};
use serde::{Deserialize, Serialize};

/// By itself, no song is left earlier than this before its end, in seconds. Nobody misses
/// much of it, and whoever watches for the end of a song (the sleep timer) sees it coming.
pub const EARLIEST_LEAVE: f32 = 11.5;
/// No more than this of a song's beginning is passed over, silence aside.
const MOST_SKIPPED: f32 = 8.;
/// One song alone is moved this far in tempo, and each of two this far.
const ALONE: f32 = 0.04;
const EACH: f32 = 0.06;
/// Beats this uneven, in seconds, are not laid over others.
const UNEVEN: f32 = 0.012;
const CLEAR: f32 = 0.22;
/// The lengths a mix can have, in beats.
pub const LENGTHS: [u16; 4] = [4, 8, 16, 32];

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Style {
    /// One comes up as the other goes down.
    #[default]
    Blend,
    /// The same, with only one bass at a time: it changes hands in the middle.
    BassSwap,
    /// The old song stops and leaves its echo behind, in time, as the new one begins.
    EchoOut,
    /// From one to the other on a beat.
    Cut,
}
impl Style {
    pub const ALL: [Style; 4] = [Style::Blend, Style::BassSwap, Style::EchoOut, Style::Cut];
    pub fn name(self) -> &'static str {
        match self {
            Style::Blend => "Blend",
            Style::BassSwap => "Bass swap",
            Style::EchoOut => "Echo out",
            Style::Cut => "Cut",
        }
    }
}

/// Why two songs go over into each other as they do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Why {
    Fits,
    KeysClash,
    Record,
    Short,
    Talk,
    Free,
    TempoApart,
    BeatUnsure,
    NoTime,
    ByHand,
    /// The listener wants to hear the song to its end.
    Asked,
    /// The output is held for Rillune alone, at the rate of one of them.
    Held,
}
impl Why {
    fn words(self) -> &'static str {
        match self {
            Why::Fits | Why::ByHand => "",
            Why::KeysClash => "the keys do not go together for long",
            Why::Record => "they belong together on one record",
            Why::Short => "one of them is very short",
            Why::Talk => "somebody speaks",
            Why::Free => "one of them has no steady beat",
            Why::TempoApart => "the tempos are too far apart",
            Why::BeatUnsure => "the beat is not clear enough",
            Why::NoTime => "there is no time left for more",
            Why::Asked => "you asked for it",
            Why::Held => "the output has to change its sample rate",
        }
    }
}

/// How two songs go over into each other. Times in a song are in its own seconds; how long
/// things take is in seconds as they are heard (at a playback speed of one).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Transition {
    /// The old song plays to its very end and the new one follows with nothing between.
    pub join: bool,
    pub style: Style,
    /// Where the old song begins to go, and where the new one comes in at that moment.
    pub leave: f32,
    pub enter: f32,
    /// How long both are heard, and how many beats that is: none when they are not in step.
    pub seconds: f32,
    pub beats: u16,
    /// How fast each plays meanwhile. The pitch stays.
    pub old_rate: f32,
    pub new_rate: f32,
    /// The old song comes to its rate in this time before it leaves; the new one goes back to
    /// its own in this time afterwards.
    pub ramp: f32,
    pub ease: f32,
    /// How much quieter the new song comes in, in dB, when it is the louder one.
    pub trim: f32,
    pub why: Why,
}
impl Transition {
    pub fn join(why: Why) -> Self {
        Self { join: true, style: Style::Cut, leave: 0., enter: 0., seconds: 0., beats: 0, old_rate: 1., new_rate: 1., ramp: 0., ease: 0., trim: 0., why }
    }
    /// The first moment of the old song that is not as it always is.
    pub fn begins(&self) -> f32 {
        self.leave - self.ramp * (1. + self.old_rate) / 2.
    }
    /// From one beat to the next while both are heard; half a second when nobody knows.
    pub fn beat(&self) -> f32 {
        if self.beats > 0 { self.seconds / f32::from(self.beats) } else { 0.5 }
    }
    /// What happens, for a person: "Bass swap over 32 beats".
    pub fn words(&self) -> String {
        let why = self.why.words();
        if self.join {
            return format!("Clean cut, {why}");
        }
        let name = self.style.name();
        let mut out = match (self.style, self.beats) {
            (Style::Cut, 0) => name.to_owned(),
            (Style::Cut, _) => "Cut on the beat".into(),
            (_, 0) => format!("{name} over {:.0} seconds", self.seconds.max(1.)),
            (_, n) => format!("{name} over {n} beats"),
        };
        if !why.is_empty() {
            out.push_str(", ");
            out.push_str(why);
        }
        out
    }
    /// What it does to the tempo of the two, for a person. Nothing when it does nothing.
    pub fn tempo_words(&self, old: (&str, f32), new: (&str, f32)) -> String {
        let one = |name: &str, bpm: f32, rate: f32| {
            let off = bpm * (rate - 1.);
            (off.abs() >= 0.5).then(|| format!("{name} {{}} {:.0} BPM {}", off.abs(), if off < 0. { "slower" } else { "faster" }))
        };
        let bars = (self.ease / self.beat() / 4.).round();
        match (one(old.0, old.1, self.old_rate).map(|s| s.replace("{}", "leaves")), one(new.0, new.1, self.new_rate).map(|s| s.replace("{}", "starts"))) {
            (_, _) if self.join => String::new(),
            (None, None) => String::new(),
            (Some(a), None) => format!("{a}. Its pitch stays as it is."),
            (None, Some(b)) => format!("{b} and is back at its own tempo after {bars:.0} bars. Its pitch stays as it is."),
            (Some(a), Some(b)) => format!("{a}; {b} and is back at its own tempo after {bars:.0} bars. The pitch of both stays as it is."),
        }
    }
}

/// What else there is to know about the two.
#[derive(Clone, Copy, Debug, Default)]
pub struct Around {
    /// They are neighbours on one record, in its order.
    pub record: bool,
    /// The old song is at this place already; what comes before it is over.
    pub from: f32,
    /// The crossfade the listener has set, in seconds.
    pub fade: f32,
    /// Every song is brought to an even loudness anyway.
    pub even: bool,
    /// Not at the end: as soon as it sounds good.
    pub now: bool,
}

/// A transition as the listener set it.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct ByHand {
    pub style: Style,
    pub beats: u16,
    /// In seconds of each song. They are moved to the nearest beat.
    pub leave: f32,
    pub enter: f32,
}
impl ByHand {
    /// What a transition of Rillune's would be, had it been set by hand.
    pub fn from(t: &Transition, old: &Analysis, new: &Analysis) -> Self {
        let beats = if t.beats > 0 { t.beats } else { 8 };
        if t.join {
            return Self { style: Style::Cut, beats, leave: old.to, enter: new.from };
        }
        Self { style: t.style, beats, leave: t.leave, enter: t.enter }
    }
}

/// Rillune's own choice.
pub fn plan(old: &Analysis, new: &Analysis, around: &Around) -> Transition {
    if around.record && !around.now {
        return Transition::join(Why::Record);
    }
    if !around.now {
        if old.to - old.from < 15. || new.to - new.from < 15. {
            return Transition::join(Why::Short);
        }
        for s in [old, new] {
            match s.kind {
                Kind::Talk => return Transition::join(Why::Talk),
                Kind::Free => return Transition::join(Why::Free),
                _ => {}
            }
        }
    }
    let why = if old.kind == Kind::Beat && new.kind == Kind::Beat {
        match beats(old, new, around) {
            Ok(t) => return t,
            Err(why) => why,
        }
    } else {
        Why::BeatUnsure
    };
    if why == Why::TempoApart && !around.now {
        return Transition::join(why);
    }
    fade(old, new, around, why)
}

/// The listener's own choice, made to fit: beats on beats where there are any.
pub fn plan_by_hand(old: &Analysis, new: &Analysis, set: &ByHand, around: &Around) -> Transition {
    let beats = if LENGTHS.contains(&set.beats) { set.beats } else { 16 };
    // What a window or a file says may be no number at all.
    let sane = |v: f32| if v.is_nan() { 0. } else { v };
    let leave = sane(set.leave).clamp(around.from.max(0.), (old.to - 0.05).max(around.from));
    let enter = sane(set.enter).clamp(0., (new.to - 1.).max(0.));
    let near = |song: &Analysis, at: f32, count: f32| {
        // An even grid around the place, and the beat of it that is nearest.
        let to = (at + 60. / song.bpm.max(40.) * count.max(8.)).min(song.to);
        let g = song.grid((to - 60. / song.bpm.max(40.) * count.max(8.)).min(at).max(0.), to)?;
        (g.off <= UNEVEN * 1.5).then(|| (g.at + ((at - g.at) / g.period).round() * g.period, g.period))
    };
    let base = Transition { join: false, style: set.style, leave, enter, trim: trim(old, new, around), why: Why::ByHand, ..Transition::join(Why::ByHand) };
    let fold = fold(old, new);
    let in_step = near(old, leave, f32::from(beats)).zip(near(new, enter, f32::from(beats) * fold)).and_then(|((leave, a), (enter, b))| {
        let (old_rate, new_rate) = rates(b * fold / a)?;
        let period = a / old_rate;
        let ramp = if old_rate == 1. { 0. } else { a * 8. };
        // Too late for the old song to change its tempo: then it does not.
        let t = Transition { leave: leave.max(0.), enter: enter.max(0.), seconds: period * f32::from(beats), beats, old_rate, new_rate, ramp, ease: period * 32., ..base };
        (t.begins() >= around.from).then_some(t)
    });
    let mut t = in_step.unwrap_or(Transition { seconds: f32::from(beats) * 60. / if old.bpm > 40. { old.bpm } else { 120. }, ease: 8., ..base });
    // The old song cannot be heard for longer than it is.
    let most = (old.duration - t.leave) / t.old_rate;
    if t.seconds > most {
        t.seconds = most.max(0.05);
        if t.beats > 0 {
            t.beats = ((t.seconds / (60. / old.bpm)).floor() as u16).clamp(1, beats);
        }
    }
    t
}

fn trim(old: &Analysis, new: &Analysis, around: &Around) -> f32 {
    if around.even { 0. } else { (old.loudness - new.loudness).clamp(-6., 0.) }
}

pub(super) fn fade(old: &Analysis, new: &Analysis, around: &Around, why: Why) -> Transition {
    let wanted = if around.fade >= 0.5 { around.fade.clamp(1., 6.) } else { 3. };
    let from = around.from.max(if around.now { 0. } else { old.duration - EARLIEST_LEAVE });
    let seconds = wanted.min(old.to - from - 0.2);
    if seconds < 0.8 {
        return Transition::join(Why::NoTime);
    }
    let leave = if around.now { from + 0.1 } else { old.to - seconds };
    Transition { join: false, style: Style::Blend, leave, enter: (new.from - 0.02).max(0.), seconds, trim: trim(old, new, around), ease: 8., ..Transition::join(why) }
}

/// Half or double the tempo is the same beat to dance to: how many beats of the new song go
/// with one of the old one.
fn fold(old: &Analysis, new: &Analysis) -> f32 {
    let gap = |k: f32| (old.bpm / (new.bpm / k)).max(1e-6).ln().abs();
    [1f32, 2., 0.5].into_iter().min_by(|a, b| gap(*a).total_cmp(&gap(*b))).unwrap_or(1.)
}
/// How fast the old song and the new one have to play for their beats to be as long, when
/// the new one's are this much longer.
fn rates(longer: f32) -> Option<(f32, f32)> {
    let gap = longer.max(1e-3).ln();
    if gap.abs() < 0.0004 {
        Some((1., 1.))
    } else if gap.abs() <= (1. + ALONE).ln() {
        Some((1., longer))
    } else if gap.abs() <= (1. + EACH).ln() * 2. {
        Some(((-gap / 2.).exp(), (gap / 2.).exp()))
    } else {
        None
    }
}

/// One way of laying the beats of a song under another's: where, how evenly, how good.
struct Place {
    at: f32,
    period: f32,
    good: f32,
}

/// The bars of a song from which so many of its beats can be used.
fn places(song: &Analysis, from: f32, to: f32, beats: usize) -> impl Iterator<Item = Place> + '_ {
    song.beats.iter().enumerate().skip(song.bar as usize).step_by(4).filter(move |(_, b)| b.at >= from && b.at <= to).filter_map(move |(i, b)| {
        // The last beat of the song may be the one that is missing.
        let last = song.beats.get(i + beats.max(8) - 1).or(song.beats.last().filter(|_| i + beats <= song.beats.len() + 1))?;
        let g = song.grid(b.at, last.at)?;
        (g.off <= UNEVEN && g.clear >= CLEAR).then(|| Place { at: g.beat(i), period: g.period, good: g.clear - g.off * 20. })
    })
}

fn beats(old: &Analysis, new: &Analysis, around: &Around) -> Result<Transition, Why> {
    let clash = matches!((old.key, new.key), (Some(a), Some(b)) if a.distance(b) >= 3);
    let fold = fold(old, new);
    if (old.bpm / (new.bpm / fold)).ln().abs() > (1. + EACH).ln() * 2. + 0.01 {
        return Err(Why::TempoApart);
    }
    let mut best: Option<(f32, Transition)> = None;
    let from = around.from.max(if around.now { 0. } else { old.duration - EARLIEST_LEAVE });
    // Asked for now, it does not wait for more than a few bars.
    let until = if around.now { from + 60. / old.bpm * 16. } else { old.to };
    for (count, liked) in [(32usize, 0.25), (16, if clash { 0.1 } else { 0.4 }), (8, if clash { 0.2 } else { 0. })] {
        let own = (count as f32 * fold) as usize;
        let worth = |p: &Place| p.good - (p.at - new.from) * 0.06;
        let Some(enter) = places(new, new.from - 0.05, new.from + MOST_SKIPPED, own).max_by(|a, b| worth(a).total_cmp(&worth(b))) else {
            continue;
        };
        for leave in places(old, from, until, count) {
            let end = leave.at + leave.period * count as f32;
            // The last beat may ring out into silence, and no more than that.
            if end > old.to + leave.period * 0.6 {
                continue;
            }
            let Some((old_rate, new_rate)) = rates(enter.period * fold / leave.period) else { continue };
            let period = leave.period / old_rate;
            let ramp = if old_rate == 1. { 0. } else { leave.period * 8. };
            let t = Transition {
                join: false,
                style: if count >= 16 { Style::BassSwap } else { Style::Blend },
                leave: leave.at,
                enter: enter.at.max(0.),
                seconds: period * count as f32,
                beats: count as u16,
                old_rate,
                new_rate,
                ramp,
                ease: period * 32.,
                trim: trim(old, new, around),
                why: if clash { Why::KeysClash } else { Why::Fits },
            };
            if t.begins() < around.from + 0.3 {
                continue;
            }
            // What is left out does not count for much where the song is being turned down.
            let lost = if around.now { (leave.at - from) * 0.08 } else { (old.to - end).max(0.) * if old.fades { 0.02 } else { 0.07 } };
            let score = leave.good + enter.good + liked - lost;
            if best.as_ref().is_none_or(|(s, _)| score > *s) {
                best = Some((score, t));
            }
        }
    }
    best.map(|(_, t)| t).ok_or(Why::BeatUnsure)
}
