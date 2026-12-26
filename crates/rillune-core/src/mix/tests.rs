//! What the parts of Automix do, measured on songs that were made up for it.

use super::{
    analyse::{Analyser, Analysis, Kind},
    deck::{Bus, Deck, Part, Turn, sides},
    key::Key,
    order::{roughness, smooth_order},
    plan::*,
    synth::{Song, noise, speech, strings},
};
use crate::dsp::{Clock, Effects, Parameters};
use rodio::Source;
use std::{
    num::NonZero,
    sync::{Arc, Mutex},
    time::Duration,
};

fn listen(samples: &[f32], rate: u32, channels: usize) -> Analysis {
    let mut a = Analyser::new(rate, channels as u16);
    // In uneven helpings, as a decoder gives them.
    for part in samples.chunks(4099 * channels) {
        a.push(part);
    }
    a.finish()
}
fn heard(song: &Song) -> Analysis {
    listen(&song.make(), song.rate, song.channels)
}
/// How far each beat found is from one that was struck, in milliseconds, in order.
fn off(song: &Song, a: &Analysis) -> Vec<f32> {
    let struck = song.beats();
    let mut out: Vec<f32> = a.beats.iter().map(|b| struck.iter().map(|s| (b.at - s) * 1000.).min_by(|x, y| x.abs().total_cmp(&y.abs())).unwrap_or(1e9)).collect();
    out.sort_by(f32::total_cmp);
    out
}
fn at(v: &[f32], share: f32) -> f32 {
    v[((v.len() - 1) as f32 * share) as usize]
}

#[test]
fn tempo_and_beats_are_found_from_70_to_180() {
    let mut halved = Vec::new();
    for pattern in ["clicks", "house", "rock", "busy", "half"] {
        for bpm in [70., 93.7, 120., 128., 140., 174.] {
            let song = Song { pattern, seconds: 40., ..Song::at(bpm) };
            let a = heard(&song);
            let times = a.bpm / bpm;
            let near = [1f32, 0.5, 2.].into_iter().min_by(|x, y| (times / x).ln().abs().total_cmp(&(times / y).ln().abs())).unwrap();
            assert!((times / near - 1.).abs() < 0.003, "{pattern} {bpm}: {}", a.bpm);
            assert_eq!(a.kind, Kind::Beat, "{pattern} {bpm}: {}", a.certain);
            if near != 1. {
                halved.push((pattern, bpm, a.bpm));
            }
            // Twice as many beats are half of them between those that were struck.
            if near <= 1. {
                let off = off(&song, &a);
                assert!(at(&off, 0.5).abs() < 5. && at(&off, 0.05) > -12. && at(&off, 0.95) < 16., "{pattern} {bpm}: {} {} {}", at(&off, 0.05), at(&off, 0.5), at(&off, 0.95));
            }
        }
    }
    // Which of two tempos a listener would clap to cannot be told from the sound alone. It is
    // known where that happens, and it stays there.
    assert!(halved.iter().all(|(_, bpm, _)| *bpm >= 140. || *bpm <= 70.), "{halved:?}");
}

#[test]
fn a_drummer_who_hurries_is_followed() {
    for (bpm, pattern) in [([120., 126.], "house"), ([100., 90.], "rock")] {
        let song = Song { bpm, pattern, seconds: 150., ..Song::default() };
        let a = heard(&song);
        let off = off(&song, &a);
        assert!(at(&off, 0.5).abs() < 5. && at(&off, 0.95) < 17. && at(&off, 0.05) > -12., "{bpm:?}: {:?}", at(&off, 0.95));
    }
}

#[test]
fn the_first_beat_of_a_bar_is_found_when_the_chords_say_so() {
    for bpm in [85., 120., 128.] {
        let song = Song { before: 1.3, ..Song::at(bpm) };
        let a = heard(&song);
        let first = a.beats[a.bar as usize].at;
        let beat = song.beats().iter().position(|s| (s - first).abs() < 0.03).unwrap();
        assert_eq!(beat % 4, 0, "{bpm}");
    }
}

#[test]
fn keys_are_found() {
    let mut right = 0;
    for tonic in 0..12 {
        for minor in [false, true] {
            let chord = |n: u8, m| ((tonic + n) % 12, m);
            let chords = if minor { vec![chord(0, true), chord(5, true), chord(7, true), chord(0, true)] } else { vec![chord(0, false), chord(5, false), chord(7, false), chord(0, false)] };
            let a = heard(&Song { chords, seconds: 30., pattern: "rock", ..Song::at(110.) });
            let key = a.key.expect("a key");
            right += usize::from(key == Key { tonic, minor });
            assert!(key.distance(Key { tonic, minor }) <= 1);
        }
    }
    assert!(right >= 22, "{right} of 24");
    assert_eq!(Key { tonic: 9, minor: true }.code(), "8A");
    assert_eq!(Key { tonic: 0, minor: false }.code(), "8B");
}

#[test]
fn silence_fades_and_loudness() {
    let song = Song { before: 3.3, after: 4.2, ..Song::at(120.) };
    let a = heard(&song);
    assert!((a.from - 3.3).abs() < 0.1 && (a.to - 55.8).abs() < 0.3, "{} {}", a.from, a.to);
    assert!(heard(&Song { fade: 10., ..Song::at(120.) }).fades);
    let tone: Vec<f32> = (0..44_100 * 20).flat_map(|i| [(i as f32 * 1000. * std::f32::consts::TAU / 44_100.).sin() * 0.1; 2]).collect();
    let a = listen(&tone, 44_100, 2);
    assert!((a.loudness + 20.).abs() < 1., "{}", a.loudness);
    assert_ne!(a.kind, Kind::Beat, "a steady tone has none");
}

#[test]
fn what_has_no_beat_is_not_given_one() {
    for seed in 1..4 {
        assert_eq!(listen(&noise(44_100, 40., 0.3, seed), 44_100, 2).kind, Kind::Loose);
        assert_eq!(listen(&speech(44_100, 60., seed), 44_100, 2).kind, Kind::Talk);
        assert_eq!(listen(&strings(44_100, 90., seed), 44_100, 2).kind, Kind::Free);
    }
}

#[test]
fn odd_files_are_taken_as_they_are() {
    for (rate, channels) in [(8000, 1), (11_025, 1), (16_000, 2), (48_000, 1), (96_000, 2), (44_100, 6)] {
        let a = heard(&Song { rate, channels, seconds: 40., ..Song::at(117.3) });
        assert!((a.bpm - 117.3).abs() < 0.3, "{rate}/{channels}: {}", a.bpm);
    }
    for n in [0, 1, 2, 100, 4410, 44_100] {
        let a = listen(&vec![0.; n * 2], 44_100, 2);
        assert!(a.beats.is_empty() && a.loudness <= 0.);
        plan(&a, &a, &Around::default());
        plan_by_hand(&a, &a, &ByHand { style: Style::Blend, beats: 16, leave: 3., enter: 9. }, &Around::default());
    }
    // Broken samples do not break it.
    let mut odd = noise(44_100, 5., 0.3, 1);
    (odd[1000], odd[2001], odd[3000]) = (f32::NAN, f32::INFINITY, -900.);
    assert!(listen(&odd, 44_100, 2).loudness.is_finite());
}

// ---- the plan

#[test]
fn a_plan_says_why() {
    let two = |a: &Song, b: &Song, around: Around| plan(&heard(a), &heard(b), &around);
    let d = Around::default();
    let short = |bpm| Song { seconds: 45., ..Song::at(bpm) };
    let t = two(&short(118.), &short(120.), d);
    assert_eq!((t.join, t.beats, t.style, t.old_rate), (false, 16, Style::BassSwap, 1.));
    assert!((t.new_rate - 118. / 120.).abs() < 0.002);
    assert_eq!(t.words(), "Bass swap over 16 beats");
    assert_eq!(t.tempo_words(("One", 118.), ("Two", 120.)), "Two starts 2 BPM slower and is back at its own tempo after 8 bars. Its pitch stays as it is.");
    let t = two(&short(120.), &short(132.), d);
    assert!(!t.join && (t.old_rate - 1.).abs() < 0.06 && (t.new_rate - 1.).abs() < 0.06);
    assert_eq!(two(&short(120.), &short(96.), d).words(), "Clean cut, the tempos are too far apart");
    assert_eq!(two(&short(120.), &short(120.), Around { record: true, ..d }).words(), "Clean cut, they belong together on one record");
    // Twice as fast is the same to dance to.
    assert!(two(&short(87.), &short(174.), d).beats >= 8);
    assert!(two(&short(140.), &short(70.), d).beats >= 8);
    let talk = listen(&speech(44_100, 60., 2), 44_100, 2);
    assert_eq!(plan(&talk, &heard(&short(120.)), &d).words(), "Clean cut, somebody speaks");
    let free = listen(&strings(44_100, 90., 2), 44_100, 2);
    assert_eq!(plan(&free, &heard(&short(120.)), &d).words(), "Clean cut, one of them has no steady beat");
    let t = two(&Song { loose: 0.035, ..short(120.) }, &short(120.), d);
    assert!(t.beats == 0 && t.words().ends_with("the beat is not clear enough"), "{}", t.words());
}

#[test]
fn a_plan_can_always_be_played() {
    let mut rng = fastrand::Rng::with_seed(11);
    let songs: Vec<Analysis> = (0..14)
        .map(|i| {
            heard(&Song {
                seconds: 22. + rng.f32() * 30.,
                pattern: ["house", "rock", "busy", "none", "half"][rng.usize(..5)],
                before: rng.f32() * 3.,
                after: rng.f32() * 3.,
                fade: if rng.bool() { 6. } else { 0. },
                quiet_bars: rng.usize(..5),
                seed: i,
                ..Song::at(75. + rng.f32() * 100.)
            })
        })
        .collect();
    for a in &songs {
        for b in &songs {
            for _ in 0..6 {
                let around = Around { from: rng.f32() * a.duration, fade: rng.f32() * 12., now: rng.bool(), record: rng.u8(..5) == 0, even: rng.bool() };
                let set = ByHand { style: Style::ALL[rng.usize(..4)], beats: rng.u16(..40), leave: rng.f32() * 70. - 5., enter: rng.f32() * 70. - 5. };
                for t in [plan(a, b, &around), plan_by_hand(a, b, &set, &around)] {
                    if t.join {
                        continue;
                    }
                    assert!(t.leave >= around.from - 0.001 && t.begins() >= around.from - 0.001, "{t:?} {around:?}");
                    assert!(t.leave + t.seconds * t.old_rate <= a.duration + 0.6, "{t:?} {}", a.duration);
                    assert!(t.enter >= 0. && t.enter < b.duration && t.seconds > 0. && t.seconds < 60.);
                    assert!((t.old_rate - 1.).abs() <= 0.0601 && (t.new_rate - 1.).abs() <= 0.0601, "{t:?}");
                    assert!((-6. ..=0.).contains(&t.trim) && !t.words().is_empty());
                }
                let t = plan(a, b, &around);
                assert!(t.join || around.now || t.leave >= a.duration - EARLIEST_LEAVE - 0.001);
            }
        }
    }
}

#[test]
fn a_place_set_by_hand_may_be_nonsense() {
    let a = heard(&Song { seconds: 30., ..Song::at(120.) });
    for odd in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
        let t = plan_by_hand(&a, &a, &ByHand { style: Style::Cut, beats: 0, leave: odd, enter: odd }, &Around::default());
        assert!((0. ..=30.).contains(&t.leave) && (0. ..=30.).contains(&t.enter) && t.seconds.is_finite(), "{t:?}");
    }
}

#[test]
fn both_together_stay_as_loud_as_one() {
    for style in [Style::Blend, Style::BassSwap] {
        let t = Transition { join: false, style, seconds: 8., beats: 16, ..Transition::join(Why::Fits) };
        for i in 0..=800 {
            let (a, b) = sides(&t, i as f32 / 100.);
            let power = a.gain * a.gain + b.gain * b.gain;
            assert!((power - 1.).abs() < 0.001);
            let low = |s: super::deck::Side| (s.gain * 10f32.powf(s.bass / 20.)).powi(2);
            assert!((0.5..1.2).contains(&(low(a) + low(b))), "{style:?} {i}: {}", low(a) + low(b));
        }
    }
}

#[test]
fn a_set_is_smoother_than_a_shuffle() {
    let mut rng = fastrand::Rng::with_seed(4);
    let list: Vec<Analysis> = (0..120).map(|_| Analysis { bpm: 80. + rng.f32() * 80., kind: Kind::Beat, key: Some(Key { tonic: rng.u8(..12), minor: rng.bool() }), drive: rng.f32(), ..Default::default() }).collect();
    let songs: Vec<Option<&Analysis>> = list.iter().enumerate().map(|(i, a)| (i % 10 != 7).then_some(a)).collect();
    let order = smooth_order(&songs);
    let mut all = order.clone();
    all.sort_unstable();
    assert_eq!(all, (0..120).collect::<Vec<_>>(), "every song once");
    assert_eq!(order[0], 0, "the first stays the first");
    assert!(order[108..].iter().all(|i| i % 10 == 7), "what is not known yet comes last");
    let known: Vec<usize> = (0..120).filter(|i| i % 10 != 7).collect();
    assert!(roughness(&songs, &order[..108]) < roughness(&songs, &known) * 0.3);
    assert!(smooth_order(&[]).is_empty());
    assert_eq!(smooth_order(&[None]), [0]);
    assert_eq!(smooth_order(&[None, songs[1], songs[2]])[0], 0);
}

// ---- the decks

/// Samples from memory that can be wound.
struct Tape(Arc<Vec<f32>>, usize, u32);
impl Iterator for Tape {
    type Item = f32;
    fn next(&mut self) -> Option<f32> {
        self.1 += 1;
        self.0.get(self.1 - 1).copied()
    }
}
impl Source for Tape {
    fn current_span_len(&self) -> Option<usize> {
        None
    }
    fn channels(&self) -> rodio::ChannelCount {
        NonZero::new(2).unwrap()
    }
    fn sample_rate(&self) -> rodio::SampleRate {
        NonZero::new(self.2).unwrap()
    }
    fn total_duration(&self) -> Option<Duration> {
        None
    }
    fn try_seek(&mut self, pos: Duration) -> Result<(), rodio::source::SeekError> {
        self.1 = (pos.as_secs_f64() * f64::from(self.2)) as usize * 2;
        Ok(())
    }
}
struct Rig {
    out: rodio::mixer::MixerSource,
    bus: Bus,
    clocks: [Clock; 2],
    turns: [Turn; 2],
    rate: u32,
}
/// Two songs on a bus, the old one wound to a while before it leaves.
fn rig(old: &Arc<Vec<f32>>, new: &Arc<Vec<f32>>, t: &Transition, start: f32, p: Parameters, rate: u32) -> Rig {
    let (mixer, out) = rodio::mixer::mixer(NonZero::new(2).unwrap(), NonZero::new(rate).unwrap());
    let bus = Bus::new(&mixer, NonZero::new(2).unwrap(), NonZero::new(rate).unwrap());
    let (clocks, turns): ([Clock; 2], [Turn; 2]) = Default::default();
    let song = |tape: &Arc<Vec<f32>>, i: usize| {
        let (clock, turn) = (clocks[i].clone(), turns[i].clone());
        Effects::new(Deck::new(Tape(tape.clone(), 0, rate), clock.clone(), turn.clone()), Arc::new(Mutex::new(p)), Arc::default()).with_clock(clock).with_turn(turn)
    };
    let (mut one, two) = (song(old, 0), song(new, 1));
    one.try_seek(Duration::from_secs_f32(start)).unwrap();
    turns[1].give(Part::enter(*t, 2, rate));
    turns[0].give(Part::leave(*t, turns[1].clone(), 2, rate));
    bus.mixer().add(one);
    bus.mixer().add(two);
    bus.guard(true);
    Rig { out, bus, clocks, turns, rate }
}
impl Rig {
    fn play(&mut self, seconds: f32) -> Vec<f32> {
        self.out.by_ref().take((seconds * self.rate as f32) as usize * 2).collect()
    }
}
fn level(v: &[f32]) -> f32 {
    10. * (v.iter().map(|s| s * s).sum::<f32>() / v.len().max(1) as f32).max(1e-10).log10()
}
/// Where clicks are struck in a sound, in seconds: a thousandth of a second is told apart.
fn struck(v: &[f32], rate: u32) -> Vec<f32> {
    let step = rate as usize / 2000;
    let power: Vec<f32> = v.chunks(step * 2).map(|c| c.iter().map(|s| s * s).sum::<f32>()).collect();
    let mut out: Vec<f32> = Vec::new();
    let reach = 240;
    for i in 0..power.len() {
        let around = &power[i.saturating_sub(reach)..(i + reach).min(power.len())];
        let top = around.iter().copied().fold(0f32, f32::max);
        if top > 1e-7 && power[i] > top * 0.25 && out.last().is_none_or(|l| i as f32 / 2000. - l > 0.1) {
            out.push(i as f32 / 2000.);
        }
    }
    out
}
fn clicks(bpm: f32) -> Song {
    Song { pattern: "clicks", chords: vec![], rate: 48_000, seconds: 40., ..Song::at(bpm) }
}

#[test]
fn beats_fall_on_beats() {
    for (a, b, speed, linked) in [(120., 120., 1., false), (118., 120., 1., false), (120., 131., 1., false), (128., 122., 1., false), (120., 124., 1.25, true), (120., 124., 1.25, false)] {
        let (one, two) = (clicks(a), clicks(b));
        let t = plan(&heard(&one), &heard(&two), &Around::default());
        assert!(t.beats >= 16, "{a} {b}: {t:?}");
        let (x, y) = (Arc::new(one.make()), Arc::new(two.make()));
        let none = Arc::new(vec![0.; x.len()]);
        let p = Parameters { speed, linked, ..Parameters::default() };
        // The same transition with one of the songs silent, once each: what is left is the other.
        let start = t.begins() - 4.;
        let mut stems = [(&x, &none), (&none, &y)].map(|(x, y)| {
            let mut r = rig(x, y, &t, start, p, 48_000);
            let v = r.play((4. + t.ramp + t.seconds) / speed);
            assert!(r.turns[1].fired() && !r.turns[1].missed());
            v
        });
        let from = ((t.leave - start) / speed * 0.98 * 48_000.) as usize * 2;
        let [old, new] = stems.each_mut().map(|v| struck(&v[from..], 48_000));
        let mut off: Vec<f32> = new.iter().map(|n| old.iter().map(|o| (n - o) * 1000.).min_by(|x, y| x.abs().total_cmp(&y.abs())).unwrap_or(1e9)).collect();
        off.sort_by(|x, y| x.abs().total_cmp(&y.abs()));
        let (middle, most) = (at(&off, 0.5), at(&off, 0.9));
        println!("{a} -> {b} at {speed} linked {linked}: {} beats, median {middle:.1} ms, nine of ten within {most:.1} ms", off.len());
        assert!(off.len() >= 12 && middle.abs() < 6. && most.abs() < 15., "{off:?}");
    }
}

#[test]
fn a_mix_has_no_hole_no_click_and_nothing_too_loud() {
    let mut files = 0;
    for (a, b, style) in [(Song::at(120.), Song::at(123.), None), (Song { pattern: "rock", level: 0.95, ..Song::at(100.) }, Song { level: 0.95, seed: 5, ..Song::at(108.) }, None), (Song::at(120.), Song { pattern: "rock", ..Song::at(122.) }, Some(Style::Blend)), (Song::at(120.), Song::at(122.), Some(Style::EchoOut)), (Song::at(120.), Song::at(122.), Some(Style::Cut))] {
        let (a, b) = (Song { rate: 48_000, seconds: 45., ..a }, Song { rate: 48_000, seconds: 45., ..b });
        let (x, y) = (heard(&a), heard(&b));
        let mut t = plan(&x, &y, &Around::default());
        if let Some(style) = style {
            t = plan_by_hand(&x, &y, &ByHand { style, ..ByHand::from(&t, &x, &y) }, &Around::default());
        }
        assert!(!t.join && t.beats > 0, "{t:?}");
        let start = t.begins() - 5.;
        let (one, two) = (Arc::new(a.make()), Arc::new(b.make()));
        let mut r = rig(&one, &two, &t, start, Parameters::default(), 48_000);
        let v = r.play(5. + t.ramp + t.seconds + t.ease + 3.);
        let top = v.iter().fold(0f32, |m, s| m.max(s.abs()));
        assert!(top <= 0.99, "{top}");
        // Two bars at a time, against the quieter of the two songs before and after.
        let bar = (t.beat() * 4. * 48_000.) as usize * 2;
        let before = level(&v[48_000..48_000 * 9]);
        let after = level(&v[v.len() - 48_000 * 4..]);
        let floor = before.min(after);
        let quietest = v[48_000..].chunks_exact(bar).map(level).fold(0., f32::min);
        println!("{}: before {before:.1} after {after:.1} quietest bar {quietest:.1}, top {top:.2}", t.words());
        assert!(quietest > floor - 3., "{} is {quietest:.1}, beside {floor:.1}", t.words());
        // A click is a jump that the songs themselves do not have.
        let jump = |v: &[f32]| v.windows(6).map(|w| (w[4] - 2. * w[2] + w[0]).abs()).fold(0f32, f32::max);
        let own = jump(&one).max(jump(&two));
        // Two drums struck together jump by as much as both.
        assert!(jump(&v) < own * 1.5, "{}: {} beside {own}", t.words(), jump(&v));
        if let Ok(to) = std::env::var("RILLUNE_MIX_WAV") {
            files += 1;
            wav(&format!("{to}/{files}-{}.wav", t.style.name().replace(' ', "-")), &v, 48_000);
        }
    }
}
#[test]
fn steady_tones_show_every_click_and_there_is_none() {
    let tone = |hz: f32| -> Arc<Vec<f32>> { Arc::new((0..48_000 * 40).flat_map(|i| [((f64::from(i) * f64::from(hz) / 48_000.).fract() as f32 * std::f32::consts::TAU).sin() * 0.4; 2]).collect()) };
    let (one, two) = (tone(220.), tone(330.));
    for style in Style::ALL {
        let t = Transition { join: false, style, leave: 12., enter: 3., seconds: 6., beats: 12, old_rate: 1.05, new_rate: 0.95, ramp: 3., ease: 5., trim: -3., why: Why::Fits };
        let mut r = rig(&one, &two, &t, 5., Parameters::default(), 48_000);
        let v = r.play(24.);
        assert!(r.turns[1].fired());
        // How bent the line may be: that of both tones at their loudest, and a little.
        let w = std::f32::consts::TAU / 48_000.;
        let most = 0.4 * ((220. * w).powi(2) + (330. * w).powi(2));
        let worst = v.chunks(2).map(|f| f[0]).collect::<Vec<_>>().windows(3).skip(500).map(|w| (w[2] - 2. * w[1] + w[0]).abs()).fold(0f32, f32::max);
        println!("{}: bent {:.2} of what the tones are", style.name(), worst / most);
        assert!(worst < most * if matches!(style, Style::Cut | Style::EchoOut) { 6. } else { 2.5 }, "{style:?} {}", worst / most);
        assert!(v.iter().all(|s| s.abs() <= 0.99));
    }
}
fn wav(path: &str, v: &[f32], rate: u32) {
    let size = v.len() as u32 * 2;
    let mut out = Vec::with_capacity(44 + size as usize);
    out.extend(b"RIFF");
    out.extend((36 + size).to_le_bytes());
    out.extend(b"WAVEfmt ");
    out.extend(16u32.to_le_bytes());
    out.extend(1u16.to_le_bytes());
    out.extend(2u16.to_le_bytes());
    out.extend(rate.to_le_bytes());
    out.extend((rate * 4).to_le_bytes());
    out.extend(4u16.to_le_bytes());
    out.extend(16u16.to_le_bytes());
    out.extend(b"data");
    out.extend(size.to_le_bytes());
    out.extend(v.iter().flat_map(|s| ((s.clamp(-1., 1.) * 32767.) as i16).to_le_bytes()));
    std::fs::write(path, out).unwrap();
}

fn simple(leave: f32, seconds: f32) -> Transition {
    Transition { join: false, style: Style::Blend, leave, enter: 2., seconds, beats: 0, ease: 1., ..Transition::join(Why::BeatUnsure) }
}

#[test]
fn a_song_is_untouched_until_its_turn_and_after_it() {
    let sound = Arc::new(noise(48_000, 20., 0.3, 3));
    let clock = Clock::default();
    let turn = Turn::default();
    let whole: Vec<f32> = Deck::new(Tape(sound.clone(), 0, 48_000), clock.clone(), turn.clone()).collect();
    assert!(whole == *sound, "a deck with nothing to do hands on every sample");
    // One that waited to come in is itself again afterwards, sample for sample, and its clock
    // says the place that is heard.
    let t = Transition { new_rate: 0.97, ..simple(3., 2.) };
    let mut r = rig(&Arc::new(vec![0.; 48_000 * 40]), &sound, &t, 0., Parameters::default(), 48_000);
    let v = r.play(12.);
    let last = &v[v.len() - 2000..];
    let place = r.clocks[1].seconds();
    let guess = (place * 48_000.) as usize * 2;
    let found = (guess - 48_000..guess + 48_000).step_by(2).find(|i| (0..1500).all(|k| (sound[i + k] - last[k]).abs() < 1e-6)).expect("the song as it is");
    let behind = found as f32 / 96_000. + 1000. / 48_000. - place;
    assert!(behind.abs() < 0.03, "the clock is {behind} s off");
}

#[test]
fn the_new_song_begins_on_the_very_sample() {
    let one = Arc::new(vec![0.; 48_000 * 2 * 20]);
    // A single spike at two seconds, where it is to come in.
    let mut two = vec![0.; 48_000 * 2 * 20];
    for i in 0..960 {
        (two[96_000 * 2 + i * 2], two[96_000 * 2 + i * 2 + 1]) = (0.5, 0.5);
    }
    let t = Transition { style: Style::EchoOut, beats: 0, ..simple(3., 2.) };
    let v = rig(&one, &Arc::new(two), &t, 0., Parameters::default(), 48_000).play(6.);
    let first = v.iter().position(|s| s.abs() > 1e-4).unwrap() / 2;
    // The bus is five milliseconds behind.
    assert!((first as i64 - 48_000 * 3 - 240).abs() <= 4, "{first}");
}

#[test]
fn a_pause_holds_both_at_the_same_sample() {
    let (one, two) = (Arc::new(noise(48_000, 20., 0.2, 1)), Arc::new(noise(48_000, 20., 0.2, 2)));
    let t = simple(3., 4.);
    let whole = rig(&one, &two, &t, 0., Parameters::default(), 48_000).play(9.);
    let mut r = rig(&one, &two, &t, 0., Parameters::default(), 48_000);
    let mut parts = r.play(4.5);
    r.bus.pause(true);
    assert!(r.play(1.).iter().all(|s| *s == 0.));
    r.bus.pause(false);
    parts.extend(r.play(4.5));
    assert!(parts == whole);
}

#[test]
fn stay_and_skip_ahead() {
    let (one, two) = (Arc::new(vec![0.25; 48_000 * 2 * 30]), Arc::new(vec![0.; 48_000 * 2 * 30]));
    let t = Transition { old_rate: 1.03, ramp: 1., ..simple(6., 8.) };
    // Stay: the old song is whole again, the new one has gone.
    let mut r = rig(&one, &two, &t, 2., Parameters::default(), 48_000);
    r.play(7.);
    assert!(r.turns[1].fired());
    r.turns[1].stay();
    let v = r.play(6.);
    assert!(v[v.len() - 2000..].iter().all(|s| (s - 0.25).abs() < 0.002));
    // Skip ahead: the old song has gone within a beat, the new one is whole.
    let mut r = rig(&two, &one, &t, 2., Parameters::default(), 48_000);
    r.play(6.);
    r.turns[1].hurry();
    let v = r.play(2.);
    assert!(v[v.len() - 2000..].iter().all(|s| (s - 0.25).abs() < 0.002), "{:?}", &v[v.len() - 4..]);
    let mut r = rig(&one, &two, &t, 2., Parameters::default(), 48_000);
    r.play(6.);
    r.turns[1].hurry();
    let v = r.play(2.);
    assert!(v[v.len() - 2000..].iter().all(|s| s.abs() < 1e-4));
}

#[test]
fn a_mix_called_off_or_missed_leaves_the_old_song_alone() {
    let one = Arc::new(noise(48_000, 20., 0.3, 7));
    for late in [false, true] {
        let t = Transition { old_rate: if late { 1. } else { 1.03 }, ramp: if late { 0. } else { 1. }, ..simple(4., 3.) };
        let mut r = rig(&one, &one, &t, 0., Parameters::default(), 48_000);
        if late {
            // The song that is to come in is the one thing that is not ready.
            let (clock, turn) = (Clock::default(), Turn::default());
            r.turns[0] = turn.clone();
            let never = Turn::default();
            turn.give(Part::leave(t, never.clone(), 2, 48_000));
            let v: Vec<f32> = Deck::new(Tape(one.clone(), 0, 48_000), clock, turn).collect();
            assert!(never.missed() && !never.fired());
            assert!(v == *one, "not a sample is missing");
        } else {
            r.play(3.8);
            r.turns[1].call_off();
            let v = r.play(20.);
            assert!(!r.turns[1].fired());
            assert!(level(&v[48_000 * 4..48_000 * 8]) > level(&one) - 0.5);
        }
    }
}
