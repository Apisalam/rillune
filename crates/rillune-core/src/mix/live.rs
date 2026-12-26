//! What a window or a phone shows and asks of Automix: what a list looks like as one set,
//! what is happening now, and a transition set by hand and heard beforehand. The engine's
//! commands for it are `audio::Command::Mix`.

use super::{
    analyse::Analysis,
    deck::{Bus, Deck, Part, Turn},
    keep::{About, Notes, may},
    order::smooth_order,
    plan::{Around, ByHand, Style, Transition, Why},
};
use crate::{
    dsp::{Clock, Effects, Parameters},
    model::Track,
};
use anyhow::{Context, Result};
use std::{
    num::NonZero,
    path::Path,
    sync::{Arc, Mutex},
};

/// What the listener asks of the mix that is on, or the next one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ask {
    /// Go over into the next song as soon as it sounds good, not at the end.
    Now,
    /// This song is played to its end this time.
    NotThisTime,
    /// While both are heard: the song that was playing stays.
    Stay,
    /// While both are heard: the new song takes over at once.
    SkipAhead,
    /// The songs still to come, in an order in which they mix well.
    Order,
}

/// How a song in a list goes over into the one below it.
#[derive(Clone, Debug, PartialEq)]
pub struct Join {
    /// One after the other, with nothing between and nothing over each other.
    pub clean: bool,
    pub style: Style,
    /// None when the beats are not laid over each other.
    pub beats: Option<u16>,
    /// "Bass swap over 32 beats", "Clean cut, the tempos are too far apart".
    pub words: String,
    /// The listener set it.
    pub by_hand: bool,
}
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Row {
    /// Its BPM, key and energy; the energies of all rows are the line over the list.
    pub about: About,
    /// None after the last song, and while one of the two is not known yet.
    pub join: Option<Join>,
}

/// Two songs that stand beside each other are neighbours on one record, too.
pub fn one_record(a: &Track, b: &Track) -> bool {
    !a.album.trim().is_empty() && a.album == b.album && a.source == b.source && if a.album_id.is_empty() && b.album_id.is_empty() { a.artist == b.artist || a.is_local() && Path::new(&a.location).parent() == Path::new(&b.location).parent() } else { a.album_id == b.album_id }
}

/// A list as one set. Quick: it asks only what is known. `Notes::learn` makes more known, and
/// `Notes::version` says when to ask again. `in_order` is false for a shuffled list.
pub fn rows(notes: &Notes, tracks: &[Track], fade: f32, even: bool, in_order: bool) -> Vec<Row> {
    let known: Vec<Option<Arc<Analysis>>> = tracks.iter().map(|t| may(t).then(|| notes.get(&t.id)).flatten()).collect();
    (0..tracks.len())
        .map(|i| {
            let join = tracks.get(i + 1).and_then(|next| {
                let (a, b) = (known[i].as_ref()?, known[i + 1].as_ref()?);
                let around = Around { record: in_order && one_record(&tracks[i], next), fade, even, ..Around::default() };
                let t = notes.meet((&tracks[i].id, a), (&next.id, b), &around);
                Some(Join { clean: t.join, style: t.style, beats: (t.beats > 0).then_some(t.beats), words: t.words(), by_hand: t.why == Why::ByHand })
            });
            Row { about: known[i].as_ref().map(|a| About::from(&**a)).unwrap_or_default(), join }
        })
        .collect()
}
/// The places of a list's songs in an order in which they mix well. The first stays, and
/// those not known yet come last.
pub fn order(notes: &Notes, tracks: &[Track]) -> Vec<usize> {
    let known: Vec<Option<Arc<Analysis>>> = tracks.iter().map(|t| may(t).then(|| notes.get(&t.id)).flatten()).collect();
    smooth_order(&known.iter().map(Option::as_deref).collect::<Vec<_>>())
}

/// What is about to happen, or happening, between the song that plays and the next.
#[derive(Clone, Debug)]
pub struct Live {
    /// The two songs: the one that goes, and the one that comes.
    pub old: Track,
    pub new: Track,
    pub plan: Transition,
    /// "Bass swap over 32 beats".
    pub words: String,
    /// Both are heard now.
    pub running: bool,
    /// Until the new one begins, in seconds as they pass. Nothing while both are heard.
    pub starts_in: f32,
    /// While both are heard: how far it is, 0 to 1, and how many beats are left.
    pub done: f32,
    pub beats_left: u16,
    /// Where each song is, in its own seconds. The new one stands where it will come in.
    pub old_at: f32,
    pub new_at: f32,
    /// What is known of both: tempo, key, and `outline`, ten values a second to draw.
    pub songs: [Arc<Analysis>; 2],
}

/// A transition as it will sound, with a few seconds before and after: stereo samples and
/// their rate, for `audio::Audition::play`. `lead` seconds of the old song come first.
pub fn preview(notes: &Notes, ffmpeg: &Path, old: &Track, new: &Track, set: Option<ByHand>, around: &Around, lead: f32) -> Result<(Vec<f32>, u32, Transition)> {
    anyhow::ensure!(may(old) && may(new), "TIDAL's songs are played as they are.");
    let missing = "Rillune can let you hear this once both songs have been played or kept.";
    let (one, two) = (notes.file(old).context(missing)?, notes.file(new).context(missing)?);
    let known = |t: &Track, path: &Path| notes.of(&t.id, path).map_or_else(|| notes.hear(&t.id, path), Ok);
    let (a, b) = (known(old, &one)?, known(new, &two)?);
    let mut t = match set {
        Some(set) => super::plan_by_hand(&a, &b, &set, around),
        None => notes.meet((&old.id, &a), (&new.id, &b), around),
    };
    let planned = t;
    let lead = lead.clamp(1., 20.);
    if t.join {
        // One behind the other, as they are.
        let from = (a.duration - lead).max(0.);
        let (mut out, rate) = super::keep::stretch_of(&one, ffmpeg, f64::from(from), f64::from(lead) + 2.)?;
        let (more, other) = super::keep::stretch_of(&two, ffmpeg, 0., f64::from(lead))?;
        if rate == other {
            out.extend(more);
        } else {
            let source = rodio::buffer::SamplesBuffer::new(NonZero::new(2).context("channels")?, NonZero::new(other).context("rate")?, more);
            out.extend(rodio::source::UniformSourceIterator::new(source, NonZero::new(2).context("channels")?, NonZero::new(rate).context("rate")?));
        }
        return Ok((out, rate, planned));
    }
    let from = (t.begins() - lead).max(0.);
    let back = (t.enter - 1.).max(0.);
    let (one, rate) = super::keep::stretch_of(&one, ffmpeg, f64::from(from), f64::from(t.leave - from + t.seconds * t.old_rate + 1.5))?;
    let after = t.ease.min(10.) + lead.min(4.);
    let (two, other) = super::keep::stretch_of(&two, ffmpeg, f64::from(back), f64::from(t.enter - back + t.seconds * t.new_rate + after + 2.))?;
    let whole = t.leave - from + t.seconds + after;
    t.leave -= from;
    t.enter -= back;
    let stereo = NonZero::new(2).context("channels")?;
    let rates = [NonZero::new(rate).context("rate")?, NonZero::new(other).context("rate")?];
    let (mixer, out) = rodio::mixer::mixer(stereo, rates[0]);
    let bus = Bus::new(&mixer, stereo, rates[0]);
    bus.guard(true);
    let turns = [Turn::default(), Turn::default()];
    let plain = Arc::new(Mutex::new(Parameters { normalize: around.even, ..Parameters::default() }));
    turns[1].give(Part::enter(t, 2, other));
    turns[0].give(Part::leave(t, turns[1].clone(), 2, rate));
    for ((samples, hz), turn) in [(one, rates[0]), (two, rates[1])].into_iter().zip(&turns) {
        let clock = Clock::default();
        let source = Deck::new(rodio::buffer::SamplesBuffer::new(stereo, hz, samples), clock.clone(), turn.clone());
        bus.mixer().add(Effects::new(source, plain.clone(), Arc::default()).with_clock(clock).with_turn(turn.clone()));
    }
    let samples: Vec<f32> = out.take((whole * rate as f32) as usize * 2).collect();
    anyhow::ensure!(turns[1].fired(), "The new song was not ready in time.");
    Ok((samples, rate, planned))
}
