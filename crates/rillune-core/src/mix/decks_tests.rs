//! The decks, played into memory: nothing here goes to a device.

use super::*;
use crate::mix::{analyse::Analyser, synth::Song as Made};
use std::path::PathBuf;

const RATE: u32 = 48_000;

fn sound_of(samples: &[f32], rate: u32) -> Arc<Sound> {
    let mut a = Analyser::new(rate, 2);
    a.push(samples);
    let a = a.finish();
    let beats = Beats::of(&a);
    Arc::new(Sound { samples: samples.iter().map(|v| Sound::pack(*v)).collect(), rate, bpm: if beats.is_some() { f64::from(a.bpm) } else { 0. }, beats })
}
fn made(bpm: f32, pattern: &'static str, seconds: f32) -> Made {
    Made { rate: RATE, pattern, seconds, before: 0.4, chords: if pattern == "clicks" { Vec::new() } else { Made::default().chords }, ..Made::at(bpm) }
}
fn tone(hz: &[(f64, f32)], seconds: f32) -> Arc<Sound> {
    let samples: Vec<f32> = (0..(seconds * RATE as f32) as usize)
        .flat_map(|i| {
            let v: f32 = hz.iter().map(|(hz, level)| ((i as f64 * hz / f64::from(RATE)).fract() * std::f64::consts::TAU).sin() as f32 * level).sum();
            [v, v]
        })
        .collect();
    Arc::new(Sound { samples: samples.iter().map(|v| Sound::pack(*v)).collect(), rate: RATE, beats: None, bpm: 0. })
}
struct Rig {
    table: Table,
    acts: mpsc::Sender<Act>,
    shown: Arc<Shown>,
}
impl Rig {
    fn new(songs: [Option<Arc<Sound>>; 2]) -> Self {
        let (table, acts, shown) = Table::new(RATE);
        let mut rig = Self { table, acts, shown };
        rig.act(Act::Volume(1.));
        rig.act(Act::Ear(1.));
        for (i, s) in songs.into_iter().enumerate() {
            rig.act(Act::Put(i, s, 0.));
        }
        rig.table.still();
        rig
    }
    fn act(&self, act: Act) {
        self.acts.send(act).unwrap();
    }
    fn play(&mut self, seconds: f64) -> Vec<f32> {
        let mut out = Vec::new();
        for _ in 0..(seconds * f64::from(RATE)) as usize / 256 {
            self.table.block();
            out.extend(self.table.out);
        }
        out
    }
    /// Each side by itself, before the fader, one channel.
    fn sides(&mut self, seconds: f64) -> [Vec<f32>; 2] {
        let mut out = [Vec::new(), Vec::new()];
        for _ in 0..(seconds * f64::from(RATE)) as usize / 256 {
            self.table.block();
            for (i, o) in out.iter_mut().enumerate() {
                o.extend(self.table.side(i).iter().step_by(2));
            }
        }
        out
    }
}
/// When something was struck, in seconds.
fn struck(v: &[f32]) -> Vec<f64> {
    let mut out: Vec<f64> = Vec::new();
    for (i, s) in v.iter().enumerate() {
        let t = i as f64 / f64::from(RATE);
        if s.abs() > 0.25 && out.last().is_none_or(|l| t - l > 0.15) {
            out.push(t);
        }
    }
    out
}
/// How far each of these is from the nearest of those, in milliseconds, the worst.
fn apart(a: &[f64], b: &[f64]) -> f64 {
    assert!(a.len() > 5 && b.len() > 5, "{} {}", a.len(), b.len());
    // The ends have no neighbour.
    a[1..a.len() - 1].iter().map(|x| b.iter().map(|y| (x - y).abs() * 1000.).fold(f64::MAX, f64::min)).fold(0., f64::max)
}
/// The largest step from one sample of a channel to its next.
fn jump(v: &[f32]) -> f32 {
    v.windows(3).map(|w| (w[2] - w[0]).abs()).fold(0., f32::max)
}
fn level(v: &[f32]) -> f32 {
    10. * (v.iter().map(|s| s * s).sum::<f32>() / v.len().max(1) as f32).max(1e-14).log10()
}
/// How loud one tone is in it, in dB.
fn at(v: &[f32], hz: f64) -> f64 {
    let (mut re, mut im, mut n) = (0f64, 0f64, 0f64);
    let all = v.len() as f64 / 2.;
    for (i, s) in v.iter().step_by(2).enumerate() {
        let w = 0.5 - 0.5 * (std::f64::consts::TAU * i as f64 / all).cos();
        let (sin, cos) = (std::f64::consts::TAU * (i as f64 * hz / f64::from(RATE)).fract()).sin_cos();
        (re, im, n) = (re + f64::from(*s) * cos * w, im + f64::from(*s) * sin * w, n + w);
    }
    20. * ((re * re + im * im).sqrt() * 2. / n).max(1e-9).log10()
}

#[test]
fn three_minutes_in_step_the_beats_stay_together() {
    let songs = [made(118., "clicks", 215.), made(122.6, "clicks", 215.)].map(|s| Some(sound_of(&s.make(), RATE)));
    let mut rig = Rig::new(songs);
    rig.act(Act::Run(0, true));
    rig.play(3.3);
    rig.act(Act::Step(1, true));
    rig.act(Act::Run(1, true));
    rig.play(1.);
    let [a, b] = rig.sides(180.);
    let off = apart(&struck(&b), &struck(&a));
    println!("three minutes in step: the farthest beat is {off:.2} ms beside the other's");
    assert!(off < 10., "{off}");
    assert!((rig.shown.rate(1) - 118. / 122.6).abs() < 0.001, "{}", rig.shown.rate(1));
    // The one that leads gets faster: the other goes with it.
    rig.act(Act::Tempo(0, 1.04));
    rig.play(3.);
    let [a, b] = rig.sides(12.);
    let off = apart(&struck(&b), &struck(&a));
    println!("after the tempo was moved: {off:.2} ms");
    assert!(off < 10., "{off}");
}

#[test]
fn a_side_that_plays_already_comes_into_step_and_stays_on_its_bar() {
    let songs = [made(100., "clicks", 60.), made(104., "clicks", 60.)].map(|s| Some(sound_of(&s.make(), RATE)));
    let mut rig = Rig::new(songs.clone());
    rig.act(Act::Run(0, true));
    rig.play(0.37);
    rig.act(Act::Run(1, true));
    rig.play(4.);
    rig.act(Act::Step(1, true));
    rig.play(1.5);
    let [a, b] = rig.sides(6.);
    assert!(apart(&struck(&b), &struck(&a)) < 10.);
    // To wherever the listener wants, on whichever side: on the same beat of the bar.
    for (i, to) in [(1, 31.3), (0, 20.9), (1, 7.77)] {
        rig.act(Act::Jump(i, to));
        rig.play(0.02);
        let place = rig.shown.place(i);
        assert!((place - to).abs() < 1.3, "{place} {to}");
        rig.play(0.6);
        let bars = [0, 1].map(|i| songs[i].as_ref().unwrap().beats.as_ref().unwrap().phase(rig.shown.place(i)));
        let off = (bars[0] - bars[1]).rem_euclid(4.);
        assert!(!(0.03..=3.97).contains(&off), "{bars:?}");
        let [a, b] = rig.sides(5.);
        assert!(apart(&struck(&b), &struck(&a)) < 10., "{i} {to}");
    }
}

#[test]
fn nothing_the_listener_does_clicks() {
    // Tones show every crack; the largest step of their own is known.
    let hz = [(110., 0.25), (900., 0.1)];
    let songs = || [Some(tone(&hz, 60.)), Some(tone(&[(146.8, 0.25), (1200., 0.08)], 60.))];
    let own = {
        let mut rig = Rig::new(songs());
        rig.act(Act::Fade(-1.));
        rig.act(Act::Run(0, true));
        rig.play(0.5);
        jump(&rig.play(1.))
    };
    let mut rng = fastrand::Rng::with_seed(7);
    let mut worst: Vec<(&str, f32)> = Vec::new();
    let what: [(&str, Box<dyn Fn(&mut fastrand::Rng) -> Act>); 9] = [
        ("fader", Box::new(|r| Act::Fade(r.f32() * 2. - 1.))),
        ("bass", Box::new(|r| Act::Band(r.usize(..2), 2, -r.f32()))),
        ("middle", Box::new(|r| Act::Band(r.usize(..2), 1, -r.f32()))),
        ("high", Box::new(|r| Act::Band(r.usize(..2), 0, -r.f32()))),
        ("cue", Box::new(|r| Act::Jump(r.usize(..2), r.f64() * 40.))),
        ("play", Box::new(|r| Act::Run(r.usize(..2), true))),
        ("pause", Box::new(|r| Act::Run(r.usize(..2), false))),
        ("tempo", Box::new(|r| Act::Tempo(r.usize(..2), 0.92 + r.f64() * 0.16))),
        ("own tempo", Box::new(|r| Act::Tempo(r.usize(..2), 1.))),
    ];
    for (name, make) in &what {
        let mut rig = Rig::new(songs());
        rig.act(Act::Run(0, true));
        rig.act(Act::Run(1, true));
        rig.play(0.3);
        let mut heard = Vec::new();
        for _ in 0..25 {
            rig.act(make(&mut rng));
            if rng.bool() {
                rig.act(make(&mut rng));
            }
            heard.extend(rig.play(0.02 + rng.f64() * 0.25));
            if *name == "pause" {
                rig.act(Act::Run(0, true));
                rig.act(Act::Run(1, true));
                heard.extend(rig.play(0.05));
            } else if *name == "play" {
                rig.act(Act::Run(0, false));
                rig.act(Act::Run(1, false));
                heard.extend(rig.play(0.05));
            }
        }
        worst.push((name, jump(&heard)));
    }
    // Everything at once, and a mix that hands the bass over in the middle of it.
    let mut rig = Rig::new(songs());
    let mut heard = Vec::new();
    rig.act(Act::Fade(-1.));
    rig.act(Act::Run(0, true));
    heard.extend(rig.play(0.5));
    for n in 0..8 {
        rig.act(Act::Mix(Plan { to: (n + 1) % 2, leave: 0., enter: 3., seconds: 1.5, beats: 0, style: Style::BassSwap }));
        heard.extend(rig.play(if n % 3 == 2 { 0.8 } else { 1.8 }));
        rig.act(Act::Stay);
        heard.extend(rig.play(0.3));
    }
    worst.push(("mix", jump(&heard)));
    let mut heard = Vec::new();
    for n in 0..300 {
        if n % 6 == 0 {
            rig.act(Act::Run(n / 6 % 2, true));
            rig.act(Act::Band(n / 6 % 2, 2, 0.));
        }
        let i = rng.usize(..what.len());
        rig.act(what[i].1(&mut rng));
        heard.extend(rig.play(rng.f64() * 0.1));
    }
    worst.push(("all", jump(&heard)));
    println!("a tone by itself steps by {own:.4}; the largest steps: {worst:.4?}");
    // Two at once step twice as far; a crack would be ten times that.
    assert!(worst.iter().all(|(_, j)| *j < own * 2.6), "{worst:?} {own}");
}

#[test]
fn a_band_goes_and_leaves_the_others() {
    let hz = [60., 800., 9_000.];
    let song = tone(&hz.map(|h| (h, 0.1)), 30.);
    let mut rig = Rig::new([Some(song.clone()), None]);
    rig.act(Act::Fade(-1.));
    rig.act(Act::Run(0, true));
    rig.play(0.5);
    // As it is, it is the song itself, sample for sample.
    let plain = rig.play(1.);
    let from = plain.iter().zip(song.samples.iter().skip((0.5 * f64::from(RATE)) as usize / 256 * 512)).map(|(a, b)| (a - f32::from(*b) * (1.5 / 32_767.)).abs()).fold(0., f32::max);
    assert!(from < 1e-6, "{from}");
    let was = hz.map(|h| at(&plain, h));
    for band in 0..3 {
        for (v, want) in [(-1., -200.), (1., 6.)] {
            rig.act(Act::Band(0, band, v));
            rig.play(1.);
            let now = rig.play(1.);
            for (i, h) in hz.iter().enumerate() {
                let by = at(&now, *h) - was[i];
                // The bass is the last of the three knobs.
                if i == 2 - band {
                    println!("band {band} at {v}: {by:.1} dB at {h} Hz");
                    assert!(if v < 0. { by < -40. } else { (by - want).abs() < 0.2 }, "{band} {v}: {by}");
                } else {
                    assert!(by.abs() < 0.3, "{band} {v}: {h} Hz {by}");
                }
            }
            rig.act(Act::Band(0, band, 0.));
            rig.play(0.2);
            let back = rig.play(1.);
            for (i, h) in hz.iter().enumerate() {
                assert!((at(&back, *h) - was[i]).abs() < 0.1);
            }
        }
    }
}

#[test]
fn the_fader_keeps_the_loudness() {
    let songs = [101u64, 202].map(|seed| {
        let mut r = fastrand::Rng::with_seed(seed);
        let v: Vec<i16> = (0..RATE as usize * 40).map(|_| Sound::pack((r.f32() - 0.5) * 0.4)).collect();
        Some(Arc::new(Sound { samples: v, rate: RATE, beats: None, bpm: 0. }))
    });
    let mut rig = Rig::new(songs);
    rig.act(Act::Run(0, true));
    rig.act(Act::Run(1, true));
    let mut all = Vec::new();
    for f in [-1., -0.6, -0.2, 0., 0.3, 0.8, 1.] {
        rig.act(Act::Fade(f));
        rig.play(0.2);
        all.push(level(&rig.play(1.)));
    }
    assert!(all.iter().all(|l| (l - all[0]).abs() < 0.2), "{all:?}");
}

#[test]
fn the_place_that_is_shown_is_the_one_that_is_heard() {
    let song = made(120., "clicks", 60.);
    let beats = song.beats();
    for tempo in [1., 1.06, 0.93] {
        let mut rig = Rig::new([Some(sound_of(&song.make(), RATE)), None]);
        rig.act(Act::Fade(-1.));
        rig.act(Act::Tempo(0, tempo));
        rig.act(Act::Run(0, true));
        rig.play(0.5);
        for to in [None, Some(30.2), Some(12.7)] {
            if let Some(to) = to {
                rig.act(Act::Jump(0, to));
                rig.play(0.05);
                assert!((rig.shown.place(0) - to - 0.045 * tempo).abs() < 0.012, "{} {to}", rig.shown.place(0));
            }
            let mut worst = 0f64;
            let mut last = 0.;
            for _ in 0..1500 {
                rig.table.block();
                // The limiter behind it hands it on 5 ms later, and that is counted already.
                let place = rig.shown.place(0) + 0.005 * tempo;
                if let Some(i) = rig.table.out.iter().step_by(2).position(|s| s.abs() > 0.25) {
                    let heard = place + i as f64 / f64::from(RATE) * tempo;
                    if heard - last > 0.2 {
                        worst = worst.max(beats.iter().map(|b| (f64::from(*b) - heard).abs()).fold(f64::MAX, f64::min));
                        last = heard;
                    }
                }
            }
            println!("tempo {tempo}: shown {:.1} ms beside what is heard at most", worst * 1000.);
            assert!(worst < 0.008, "{worst}");
        }
    }
}

#[test]
fn the_pitch_stays_when_the_tempo_changes() {
    let mut rig = Rig::new([Some(tone(&[(440., 0.4)], 30.)), None]);
    rig.act(Act::Fade(-1.));
    rig.act(Act::Tempo(0, 1.08));
    rig.act(Act::Run(0, true));
    rig.play(1.);
    let v = rig.play(2.);
    assert!(at(&v, 440.) > -9.5 && at(&v, 440. * 1.08) < -45., "{} {}", at(&v, 440.), at(&v, 475.2));
}

#[test]
fn another_sample_rate_is_brought_over_cleanly() {
    for (from, to) in [(44_100u32, 48_000u32), (48_000, 44_100), (22_050, 48_000), (96_000, 48_000), (47_999, 48_000)] {
        let song: Vec<f32> = (0..from as usize * 2).flat_map(|i| { let v = ((i as f64 * 1000. / f64::from(from)).fract() * std::f64::consts::TAU).sin() as f32 * 0.5; [v, v] }).collect();
        let (mut r, mut out) = (Resample::new(from, to), Vec::new());
        for part in song.chunks(4098) {
            r.push(part, &mut out);
        }
        r.finish(&mut out);
        assert!((out.len() as f64 / 2. - 2. * f64::from(to)).abs() < 40., "{from} {to}: {}", out.len());
        let off = (2000..to as usize).map(|i| (f64::from(out[i * 2]) * 1.5 / 32_767. - ((i as f64 * 1000. / f64::from(to)).fract() * std::f64::consts::TAU).sin() * 0.5).abs()).fold(0., f64::max);
        assert!(off < 4e-4, "{from} {to}: {off}");
    }
}

#[test]
fn two_sound_cards_that_do_not_run_alike_stay_together() {
    for drift in [0.9985, 1.0015] {
        let (ring, hz) = (Ring::new(), 300.);
        let (mut l, _gone) = Listener::new(ring.clone(), RATE);
        let (mut made, mut owed, mut out) = (0usize, 0., Vec::new());
        for _ in 0..(40 * RATE as usize / 256) {
            let part: Vec<f32> = (0..256).flat_map(|i| { let v = (((made + i) as f64 * hz / f64::from(RATE)).fract() * std::f64::consts::TAU).sin() as f32 * 0.5; [v, v] }).collect();
            made += 256;
            ring.push(&part);
            owed += 256. * drift;
            // The other card takes its sound in larger pieces.
            while owed >= 480. {
                out.extend(l.by_ref().take(960));
                owed -= 480.;
            }
        }
        let late = &out[RATE as usize..];
        assert!(jump(late) < 0.5 * (std::f32::consts::TAU * 300. / RATE as f32) * 1.05, "{}", jump(late));
        assert!(late.chunks(9600).all(|c| (level(c) + 9.03).abs() < 0.3));
    }
}

/// Outputs that are none: each is a thread that takes the sound, a good deal faster than one
/// that plays it.
#[derive(Clone, Default)]
struct Cards(Arc<Mutex<Vec<Pump>>>);
#[derive(Clone)]
struct Pump {
    name: String,
    gone: Arc<AtomicBool>,
    stuck: Arc<AtomicBool>,
    heard: Arc<Mutex<Vec<f32>>>,
}
struct Held(Arc<AtomicBool>, Option<JoinHandle<()>>);
impl Drop for Held {
    fn drop(&mut self) {
        self.0.store(true, Relaxed);
        self.1.take().unwrap().join().unwrap();
    }
}
impl Cards {
    fn opener(&self) -> Opener {
        let all = self.0.clone();
        Box::new(move |name| {
            anyhow::ensure!(name != "Nowhere", "Audio output is unavailable. Choose an available device in Settings.");
            let name = if name.is_empty() { "Speakers (Made up)" } else { name }.to_owned();
            let (mixer, mut out) = rodio::mixer::mixer(rodio::ChannelCount::new(2).unwrap(), rodio::SampleRate::new(RATE).unwrap());
            let pump = Pump { name: name.clone(), gone: Arc::default(), stuck: Arc::default(), heard: Arc::default() };
            let (over, p) = (Arc::new(AtomicBool::new(false)), pump.clone());
            let stop = over.clone();
            let thread = std::thread::spawn(move || {
                while !stop.load(Relaxed) {
                    if !p.stuck.load(Relaxed) && !p.gone.load(Relaxed) {
                        let part: Vec<f32> = out.by_ref().take(960).collect();
                        p.heard.lock().unwrap().extend(part);
                    }
                    std::thread::sleep(Duration::from_millis(1));
                }
            });
            all.lock().unwrap().push(pump.clone());
            Ok(Card { mixer, rate: RATE, name, gone: pump.gone, _open: Box::new(Held(over, Some(thread))) })
        })
    }
    fn last(&self, name: &str) -> Pump {
        self.0.lock().unwrap().iter().rev().find(|p| p.name.starts_with(name)).unwrap().clone()
    }
}
struct Stage {
    dir: PathBuf,
    notes: Arc<Notes>,
    cards: Cards,
    lent: Arc<Lent>,
}
impl Stage {
    fn new() -> Self {
        let dir = std::env::temp_dir().join(format!("rillune-decks-{}-{}", std::process::id(), fastrand::u32(..)));
        std::fs::create_dir_all(&dir).unwrap();
        rusqlite::Connection::open(dir.join("library.sqlite")).unwrap().execute_batch("CREATE TABLE there(x)").unwrap();
        let notes = Notes::open(Some(&dir), dir.join("audio-cache"), PathBuf::new());
        Self { dir, notes, cards: Cards::default(), lent: Arc::new(Lent) }
    }
    fn open(&self) -> Decks {
        self.with(None)
    }
    fn with(&self, fetch: Option<Fetch>) -> Decks {
        Decks::start(self.notes.clone(), self.lent.clone(), String::new(), 1., self.cards.opener(), fetch).unwrap()
    }
    fn file(&self, name: &str, bytes: &[u8]) -> Track {
        let path = self.dir.join(name);
        std::fs::write(&path, bytes).unwrap();
        Track { id: name.into(), title: name.into(), source: "Local".into(), location: path.to_string_lossy().into(), duration: 1., ..Track::default() }
    }
    fn wav(&self, name: &str, samples: &[f32]) -> Track {
        let size = samples.len() as u32 * 2;
        let mut file = Vec::from(*b"RIFF");
        file.extend((36 + size).to_le_bytes());
        file.extend(*b"WAVEfmt ");
        for v in [16u32, 0x0002_0001, RATE, RATE * 4, 0x0010_0004] {
            file.extend(v.to_le_bytes());
        }
        file.extend(*b"data");
        file.extend(size.to_le_bytes());
        file.extend(samples.iter().flat_map(|s| ((s * 32767.) as i16).to_le_bytes()));
        Track { duration: samples.len() as f64 / 2. / f64::from(RATE), ..self.file(name, &file) }
    }
}
impl Drop for Stage {
    fn drop(&mut self) {
        self.notes = Notes::open(None, PathBuf::new(), PathBuf::new());
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}
fn until(d: &Decks, what: &str, so: impl Fn(&State) -> bool) -> State {
    let from = Instant::now();
    loop {
        let s = d.state();
        if so(&s) {
            return s;
        }
        assert!(from.elapsed() < Duration::from_secs(40), "never: {what}. Said: {:?}, plan {}, at {} and {}", s.said, s.plan, s.decks[0].position, s.decks[1].position);
        std::thread::sleep(Duration::from_millis(3));
    }
}
fn put(d: &Decks, side: Side, t: &Track) -> State {
    d.send(Do::Load(side, Box::new(t.clone())));
    until(d, "loaded", |s| s.decks[side as usize].track.as_ref().is_some_and(|x| x.id == t.id) && !s.decks[side as usize].loading)
}

#[test]
fn a_song_is_loaded_marked_and_played() {
    let stage = Stage::new();
    // Quiet at first, then drums, then a quiet part, and all of it again.
    let mut samples = made(120., "house", 90.).make();
    let quiet = |from: f32, to: f32, v: &mut Vec<f32>| v[(from * RATE as f32) as usize * 2..(to * RATE as f32) as usize * 2].iter_mut().for_each(|s| *s *= 0.12);
    quiet(0., 16.4, &mut samples);
    quiet(48.4, 56.4, &mut samples);
    let t = stage.wav("one", &samples);
    let d = stage.open();
    let s = put(&d, Side::Left, &t);
    let deck = &s.decks[0];
    println!("{:?} {} {}", deck.marks, deck.key, deck.position);
    assert!((deck.own_bpm - 120.).abs() < 0.3 && (deck.bpm - deck.own_bpm).abs() < 0.01 && !deck.playing && !deck.key.is_empty());
    assert!(deck.ring.len() == RING && deck.ring.iter().all(|v| (0. ..=1.).contains(v)) && deck.ring[5] < deck.ring[30]);
    // The strip: so many values for a second, and a bar every two seconds at 120.
    assert!((deck.wave.len() as f32 / WAVE as f32 - 90.).abs() < 1. && deck.wave.iter().all(|v| (0. ..=1.).contains(v)));
    assert!(deck.bars.len() > 40 && deck.bars.windows(2).all(|w| (w[1] - w[0] - 2.).abs() < 0.02), "{:?}", &deck.bars[..4]);
    assert!((deck.position - 0.395).abs() < 0.03, "{}", deck.position);
    let found: Vec<(&str, f32)> = deck.marks.iter().map(|m| (m.name.as_str(), m.at)).collect();
    assert!(found[0].0 == "Intro" && (found[0].1 - 0.4).abs() < 0.03, "{found:?}");
    assert!(found.iter().any(|(n, at)| *n == "Verse" && (at - 16.4).abs() < 2.1), "{found:?}");
    assert!(found.iter().any(|(n, at)| *n == "Drop" && (at - 56.4).abs() < 2.1), "{found:?}");
    // A mark of one's own lies on a beat, and is there another day.
    d.send(Do::Seek(Side::Left, 30.55));
    until(&d, "moved", |s| (s.decks[0].position - 30.55).abs() < 0.01);
    d.send(Do::Mark(Side::Left));
    let s = until(&d, "marked", |s| s.decks[0].marks.iter().any(|m| m.own));
    let m = s.decks[0].marks.iter().find(|m| m.own).unwrap().clone();
    assert!((m.at - 30.4).abs() < 0.02 && m.name == "0:30", "{m:?}");
    d.send(Do::Mark(Side::Left));
    until(&d, "said so", |s| s.said.as_deref() == Some("There is a mark here already."));
    d.send(Do::Unmark(Side::Left, 0));
    until(&d, "said so", |s| s.said.as_deref().is_some_and(|w| w.starts_with("Intro was found")));
    d.send(Do::Play(Side::Left));
    let s = until(&d, "plays", |s| s.decks[0].playing && s.decks[0].position > 33.);
    assert!(s.said.is_none() && s.version > 3);
    // Not over a song that plays.
    d.send(Do::Load(Side::Left, Box::new(t.clone())));
    until(&d, "refused", |s| s.said.as_deref().is_some_and(|w| w.starts_with("Pause this side")) && s.decks[0].playing);
    d.send(Do::Cue(Side::Left, 0));
    until(&d, "back at the start", |s| s.decks[0].position < 5.);
    // To its end, and from the start again.
    d.send(Do::Seek(Side::Left, 89.));
    until(&d, "over", |s| !s.decks[0].playing && s.decks[0].position > 89.9);
    d.send(Do::Play(Side::Left));
    until(&d, "again", |s| s.decks[0].playing && s.decks[0].position < 20.);
    drop(d);
    let d = stage.open();
    let s = put(&d, Side::Right, &t);
    let n = s.decks[1].marks.iter().position(|x| *x == m).expect("kept");
    d.send(Do::Unmark(Side::Right, n));
    until(&d, "taken away", |s| !s.decks[1].marks.iter().any(|m| m.own));
    assert!(stage.notes.marks("one").is_empty());
    assert_eq!(stage.dir.read_dir().unwrap().filter(|f| f.as_ref().unwrap().file_name().to_string_lossy().contains("listen")).count(), 0);
}

#[test]
fn what_cannot_be_played_is_said_in_words() {
    let stage = Stage::new();
    let good = stage.wav("good", &made(120., "house", 30.).make());
    let flat: Vec<f32> = tone(&[(220., 0.3), (331., 0.2)], 20.).samples.iter().map(|s| f32::from(*s) * 1.5 / 32_767.).collect();
    let flat = stage.wav("flat", &flat);
    let d = stage.open();
    let refused = |t: &Track, words: &str| {
        d.send(Do::Load(Side::Right, Box::new(t.clone())));
        let s = until(&d, words, |s| s.said.as_deref().is_some_and(|w| w.contains(words)) && !s.decks[1].loading);
        assert!(s.decks[1].track.is_none());
        d.send(Do::Fade(0.));
        until(&d, "heard", |s| s.said.is_none());
    };
    refused(&stage.file("noise", &[7; 5000]), "can't be read");
    refused(&stage.file("empty", b""), "can't be read");
    refused(&stage.wav("silent", &vec![0.; RATE as usize * 4]), "There is no sound");
    let mut cut = std::fs::read(&good.location).unwrap();
    cut.truncate(60);
    refused(&stage.file("cut", &cut), "no sound");
    refused(&Track { location: stage.dir.join("gone.flac").to_string_lossy().into(), ..good.clone() }, "isn't there anymore");
    refused(&Track { source: "YouTube Music".into(), location: String::new(), ..good.clone() }, "Rillune is offline");
    refused(&Track { duration: 4000., ..good.clone() }, "20 minutes");
    let theirs = Track { source: crate::source::tidal::SOURCE.into(), ..good.clone() };
    refused(&theirs, "TIDAL songs are played as they are, so they can't go on a deck.");
    assert_eq!(Decks::may(&theirs, &stage.notes).unwrap_err(), "TIDAL songs are played as they are, so they can't go on a deck.");
    assert!(Decks::may(&good, &stage.notes).is_ok());
    // Nothing is there yet.
    d.send(Do::Play(Side::Left));
    until(&d, "nothing to play", |s| s.said.as_deref() == Some("Load a song first."));
    put(&d, Side::Left, &good);
    d.send(Do::Step(Side::Left, true));
    until(&d, "alone", |s| s.said.as_deref() == Some("Load a song on the other side first."));
    // A song without a beat plays, is marked where one likes, and is mixed by a plain fade.
    let s = put(&d, Side::Right, &flat);
    assert!(s.decks[1].bpm == 0. && s.decks[1].own_bpm == 0., "{}", s.decks[1].bpm);
    d.send(Do::Step(Side::Right, true));
    until(&d, "no beat", |s| s.said.as_deref() == Some("flat has no steady beat, so it can't go in step."));
    d.send(Do::Seek(Side::Right, 7.123));
    until(&d, "there", |s| (s.decks[1].position - 7.123).abs() < 0.001);
    d.send(Do::Mark(Side::Right));
    until(&d, "here", |s| s.decks[1].marks.iter().any(|m| m.own && (m.at - 7.123).abs() < 0.001));
    let s = until(&d, "a plan", |s| !s.plan.is_empty());
    assert_eq!(s.plan, "3 seconds, blend");
    // Numbers that are none do nothing.
    for v in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
        for what in [Do::Fade(v), Do::Tempo(Side::Right, v), Do::Seek(Side::Right, v), Do::Band(Side::Left, Band::Bass, v), Do::Cue(Side::Left, 99), Do::Unmark(Side::Left, 99)] {
            d.send(what);
        }
    }
    d.send(Do::Fade(0.5));
    let s = until(&d, "still there", |s| s.fade == 0.5);
    assert!(s.decks.iter().all(|k| k.bpm.is_finite() && k.position.is_finite()));
}

#[test]
fn it_mixes_by_itself_and_stops_where_it_is() {
    let stage = Stage::new();
    let songs = [(120., 1), (124., 2)].map(|(bpm, seed)| stage.wav(&format!("song{seed}"), &Made { seed, ..made(bpm, "house", 90.) }.make()));
    let d = stage.open();
    put(&d, Side::Left, &songs[0]);
    put(&d, Side::Right, &songs[1]);
    let s = until(&d, "a plan", |s| !s.plan.is_empty());
    assert!(s.plan.ends_with(" beats, bass swap"), "{}", s.plan);
    d.send(Do::Mix);
    until(&d, "nothing plays", |s| s.said.as_deref() == Some("Play a song first."));
    d.send(Do::Fade(-1.));
    d.send(Do::Play(Side::Left));
    until(&d, "plays", |s| s.decks[0].position > 5.);
    d.send(Do::Mix);
    until(&d, "half way", |s| s.mixing.is_some_and(|x| x > 0.6));
    d.send(Do::Mix);
    let s = until(&d, "stopped", |s| s.mixing.is_none());
    assert!(s.fade > 0.1 && s.fade < 0.95 && s.decks[0].playing && s.decks[1].playing && s.decks[1].in_step, "{}", s.fade);
    assert!(s.decks[0].bands[2] < -0.9 && s.decks[1].bands[2] > -0.05, "{:?}", s.decks[0].bands);
    assert!((s.decks[1].bpm - 120.).abs() < 0.3, "{}", s.decks[1].bpm);
    std::thread::sleep(Duration::from_millis(60));
    assert_eq!(d.state().fade, s.fade);
    d.send(Do::Mix);
    let s = until(&d, "done", |s| s.mixing.is_none() && s.fade == 1. || s.fade == -1.);
    let on = usize::from(s.fade > 0.);
    let s = until(&d, "one is left", |s| !s.decks[1 - on].playing);
    assert!(s.decks[on].playing && s.decks[on].in_step == (on == 1));
    let heard = stage.cards.last("Speakers").heard.lock().unwrap().clone();
    assert!(heard.iter().all(|v| v.abs() <= 0.99) && jump(&heard) < 0.75, "{}", jump(&heard));
}

#[test]
fn an_output_that_goes_ends_in_words() {
    let stage = Stage::new();
    let t = stage.wav("song", &made(120., "house", 80.).make());
    let d = stage.open();
    put(&d, Side::Left, &t);
    for hangs in [false, true] {
        d.send(Do::Play(Side::Left));
        until(&d, "plays", |s| s.said.is_none() && s.decks[0].playing && s.decks[0].position > 3.);
        let card = stage.cards.last("Speakers");
        if hangs { &card.stuck } else { &card.gone }.store(true, Relaxed);
        let from = Instant::now();
        let s = until(&d, "gone", |s| s.said.as_deref() == Some("Speakers has gone. The decks are paused."));
        assert!(!s.decks[0].playing && s.decks[0].position > 3. && from.elapsed() < Duration::from_secs(5));
        // Everything can still be done, and is heard again on an output that is there.
        d.send(Do::Seek(Side::Left, 10.));
        until(&d, "moved", |s| (s.decks[0].position - 10.).abs() < 0.01);
    }
    d.send(Do::Play(Side::Left));
    until(&d, "plays again", |s| s.decks[0].position > 12.);
    // The second one: the first goes on.
    d.send(Do::Ahead(Some("Speakers (Made up)".into())));
    until(&d, "the same", |s| s.said.as_deref().is_some_and(|w| w.starts_with("The decks play on Speakers already")));
    d.send(Do::Ahead(Some("Nowhere".into())));
    until(&d, "none", |s| s.said.as_deref() == Some("Nowhere does not open."));
    d.send(Do::Ahead(Some("Phones (Made up)".into())));
    until(&d, "ahead", |s| s.ahead.is_some());
    stage.cards.last("Phones").gone.store(true, Relaxed);
    let s = until(&d, "gone", |s| s.said.as_deref() == Some("Phones has gone. Listening ahead is off."));
    assert!(s.ahead.is_none() && s.decks[0].playing);
    // None to begin with.
    assert!(Decks::start(stage.notes.clone(), stage.lent.clone(), "Nowhere".into(), 1., stage.cards.opener(), None).is_err());
}

/// A song of a service that is not on this computer goes on a deck all the same: it is fetched,
/// says how far it is, and can be let go of on the way.
#[test]
fn a_song_that_is_not_here_is_fetched_and_loaded() {
    let stage = Stage::new();
    let here = stage.wav("here", &made(120., "house", 30.).make());
    let away = Track { id: "ytmusic:away".into(), title: "Away".into(), source: "YouTube Music".into(), location: "https://music.youtube.com/watch?v=away".into(), ..here.clone() };
    assert_eq!((Decks::can(&here, &stage.notes), Decks::can(&away, &stage.notes)), (Can::Now, Can::Fetched));
    let (file, half, stopped) = (PathBuf::from(&here.location), Arc::new(AtomicBool::new(false)), Arc::new(AtomicBool::new(false)));
    let (go, saw) = (half.clone(), stopped.clone());
    let d = stage.with(Some(Arc::new(move |t: &Track, canceled: &dyn Fn() -> bool, told: &mut dyn FnMut(u64, u64)| {
        anyhow::ensure!(t.title != "Refused", "The service did not answer.");
        told(50, 200);
        while !go.load(Relaxed) {
            if canceled() {
                saw.store(true, Relaxed);
                anyhow::bail!("Canceled");
            }
            std::thread::sleep(Duration::from_millis(1));
        }
        told(200, 200);
        Ok(file.clone())
    })));
    // It says how much has come, and can be let go of.
    d.send(Do::Load(Side::Left, Box::new(away.clone())));
    let s = until(&d, "a quarter", |s| s.decks[0].fetching == Some(0.25));
    assert!(s.decks[0].loading && s.decks[0].track.as_ref().is_some_and(|t| t.id == away.id));
    d.send(Do::Off(Side::Left));
    until(&d, "let go of", |s| s.decks[0].track.is_none() && !s.decks[0].loading);
    until(&d, "stopped", |_| stopped.load(Relaxed));
    // All of it.
    half.store(true, Relaxed);
    let s = put(&d, Side::Left, &away);
    assert!(s.decks[0].fetching.is_none() && s.decks[0].own_bpm > 0. && s.said.is_none());
    // What does not come is said, and what lay there stays.
    d.send(Do::Load(Side::Left, Box::new(Track { id: "ytmusic:no".into(), title: "Refused".into(), ..away.clone() })));
    let s = until(&d, "said", |s| s.said.as_deref().is_some_and(|w| w.contains("Refused did not load")) && !s.decks[0].loading);
    assert!(s.decks[0].track.as_ref().is_some_and(|t| t.id == away.id));
}

/// Several songs come one after the other. What is here is not asked for, a service that says no
/// is not asked for ever, and letting go of it stops it.
#[test]
fn songs_are_brought_here_together() {
    use crate::mix::gather::{Gather, Gathering};
    use std::sync::atomic::AtomicUsize;
    let stage = Stage::new();
    let here = stage.wav("here", &made(120., "house", 30.).make());
    let away = |n: usize, title: &str| Track { id: format!("ytmusic:{n}"), title: title.into(), source: "YouTube Music".into(), location: format!("https://music.youtube.com/watch?v={n}"), ..here.clone() };
    let asked = Arc::new(AtomicUsize::new(0));
    let (file, count) = (PathBuf::from(&here.location), asked.clone());
    let fetch: Fetch = Arc::new(move |t: &Track, canceled: &dyn Fn() -> bool, told: &mut dyn FnMut(u64, u64)| {
        count.fetch_add(1, Relaxed);
        anyhow::ensure!(t.title != "No", "The service did not answer.");
        while t.title == "Slow" {
            anyhow::ensure!(!canceled(), "Canceled");
            std::thread::sleep(Duration::from_millis(1));
        }
        told(1, 1);
        Ok(file.clone())
    });
    let over = |g: &Gather| -> Gathering {
        let from = Instant::now();
        while !g.state().over {
            assert!(from.elapsed() < Duration::from_secs(40), "never over: {:?}", g.state());
            std::thread::sleep(Duration::from_millis(2));
        }
        g.state()
    };
    let s = over(&Gather::start(stage.notes.clone(), fetch.clone(), vec![here.clone(), away(1, "A"), away(2, "No"), away(3, "B")]));
    assert_eq!((s.all, s.done, s.failed, s.now.is_none(), asked.swap(0, Relaxed)), (3, 2, 1, true, 3));
    assert!(s.says().starts_with("2 songs loaded, 1 song did not come.") && s.says().contains("did not answer"), "{}", s.says());
    assert!(stage.notes.get("ytmusic:1").is_some(), "its tempo is known");
    // Three in a row did not come: the others are not asked for.
    let s = over(&Gather::start(stage.notes.clone(), fetch.clone(), (10..20).map(|n| away(n, "No")).collect()));
    assert_eq!((s.done, asked.swap(0, Relaxed)), (0, 3));
    let g = Gather::start(stage.notes.clone(), fetch, vec![away(30, "Slow"), away(31, "A")]);
    let from = Instant::now();
    while asked.load(Relaxed) == 0 {
        assert!(from.elapsed() < Duration::from_secs(40));
        std::thread::sleep(Duration::from_millis(1));
    }
    assert_eq!(g.state().says(), "Loading 1 of 2");
    drop(g);
    std::thread::sleep(Duration::from_millis(60));
    assert_eq!(asked.load(Relaxed), 1, "the next one is not begun");
}

/// A song is taken off, even while it plays, and put on again.
#[test]
fn a_song_is_taken_off_and_put_back() {
    let stage = Stage::new();
    let songs = [stage.wav("one", &made(120., "house", 30.).make()), stage.wav("two", &made(122., "house", 30.).make())];
    let d = stage.open();
    put(&d, Side::Left, &songs[0]);
    put(&d, Side::Right, &songs[1]);
    d.send(Do::Tempo(Side::Left, 1.05));
    d.send(Do::Play(Side::Left));
    until(&d, "playing", |s| s.decks[0].playing);
    d.send(Do::Step(Side::Right, true));
    d.send(Do::Off(Side::Left));
    let s = until(&d, "off", |s| s.decks[0].track.is_none());
    assert!(!s.decks[0].playing && s.decks[1].track.is_some() && s.plan.is_empty());
    until(&d, "alone", |s| !s.decks[1].in_step);
    d.send(Do::Play(Side::Left));
    until(&d, "nothing there", |s| s.said.as_deref() == Some("Load a song first."));
    // Nothing is there to take off: nothing happens.
    d.send(Do::Off(Side::Left));
    let s = put(&d, Side::Left, &songs[0]);
    assert!((s.decks[0].bpm - s.decks[0].own_bpm).abs() < 0.05, "in its own tempo again");
    d.send(Do::Play(Side::Left));
    until(&d, "plays again", |s| s.decks[0].playing && s.decks[0].position > 0.1);
}

/// The output hears of what was taken off with its next sound. Until then it still says that
/// the song plays: another one can be put there all the same.
#[test]
fn another_song_is_put_where_one_was_taken_off_this_moment() {
    let stage = Stage::new();
    let songs = [stage.wav("one", &made(120., "house", 30.).make()), stage.wav("two", &made(122., "house", 30.).make())];
    let d = stage.open();
    put(&d, Side::Left, &songs[0]);
    d.send(Do::Play(Side::Left));
    until(&d, "playing", |s| s.decks[0].playing);
    let out = stage.cards.last("Speakers");
    out.stuck.store(true, Relaxed);
    d.send(Do::Off(Side::Left));
    d.send(Do::Load(Side::Left, Box::new(songs[1].clone())));
    let s = until(&d, "taken, or refused", |s| s.decks[0].track.as_ref().is_some_and(|t| t.id == "two") || s.said.is_some());
    assert_eq!(s.said, None);
    out.stuck.store(false, Relaxed);
    let s = until(&d, "loaded", |s| s.decks[0].track.is_some() && !s.decks[0].loading && !s.decks[0].playing);
    assert_eq!(s.decks[0].track.as_ref().map(|t| t.id.as_str()), Some("two"));
    // While one plays, it stays as it was: first a pause.
    d.send(Do::Play(Side::Left));
    until(&d, "plays", |s| s.decks[0].playing);
    d.send(Do::Load(Side::Left, Box::new(songs[0].clone())));
    until(&d, "refused", |s| s.said.as_deref() == Some("Pause this side before you load another song on it."));
}

/// Two tones, one on each side, both playing, the left one on: what comes out of both outputs.
fn both_outputs(volume: Option<f32>) -> [Vec<f32>; 2] {
    both_with(volume, None)
}
fn both_with(volume: Option<f32>, ear: Option<f32>) -> [Vec<f32>; 2] {
    let stage = Stage::new();
    let pure = |hz: f64| tone(&[(hz, 0.3)], 60.).samples.iter().map(|s| f32::from(*s) * 1.5 / 32_767.).collect::<Vec<f32>>();
    let songs = [stage.wav("low", &pure(300.)), stage.wav("high", &pure(700.))];
    let d = stage.open();
    put(&d, Side::Left, &songs[0]);
    put(&d, Side::Right, &songs[1]);
    d.send(Do::Fade(-1.));
    if let Some(v) = volume {
        d.send(Do::Volume(v));
    }
    d.send(Do::Ahead(Some("Phones".into())));
    if let Some(v) = ear {
        d.send(Do::AheadVolume(v));
        until(&d, "its own volume", |s| s.ahead_volume == v);
        // What is no number changes nothing.
        d.send(Do::AheadVolume(f32::NAN));
    }
    d.send(Do::Play(Side::Left));
    d.send(Do::Play(Side::Right));
    until(&d, "both play", |s| s.decks.iter().all(|k| k.position > 4.) && s.ahead.as_deref() == Some("Phones"));
    let heard = ["Speakers", "Phones"].map(|n| stage.cards.last(n).heard.lock().unwrap().clone());
    d.send(Do::Ahead(None));
    until(&d, "off", |s| s.ahead.is_none());
    heard
}
/// How loud a tone is near the end. These outputs run as unevenly as threads do, and the one
/// for listening ahead follows: on a busy computer it runs dry now and then, and its tone moves a
/// little. So the last two seconds are looked at in short pieces, and those with a hole in them
/// are left out.
fn late(v: &[f32], hz: f64) -> f64 {
    let piece = RATE as usize / 10;
    let whole = |p: &&[f32]| !p.chunks_exact(2).collect::<Vec<_>>().windows(8).any(|w| w.iter().all(|f| **f == [0., 0.]));
    let mut loud: Vec<f64> = v[v.len().saturating_sub(piece * 40)..].chunks_exact(piece).filter(whole).map(|p| at(p, hz)).collect();
    loud.sort_by(f64::total_cmp);
    loud.get(loud.len() / 2).copied().unwrap_or(-180.)
}

#[test]
fn the_other_side_is_heard_ahead_and_the_volume_is_not_its_business() {
    let [main, ahead] = both_outputs(None);
    assert!(late(&main, 300.) > -12. && late(&main, 700.) < -60., "{} {}", late(&main, 300.), late(&main, 700.));
    assert!(late(&ahead, 700.) > -14. && late(&ahead, 300.) < -45., "{} {}", late(&ahead, 700.), late(&ahead, 300.));
    let [quieter, same] = both_outputs(Some(0.5));
    let by = late(&quieter, 300.) - late(&main, 300.);
    assert!((by - 20. * f64::from(perceived(0.5)).log10()).abs() < 0.3, "{by}");
    assert!((late(&same, 700.) - late(&ahead, 700.)).abs() < 2.);
    let [none, same] = both_outputs(Some(0.));
    assert!(none[none.len() - 96_000..].iter().all(|v| *v == 0.) && late(&same, 700.) > -14.);
}

#[test]
fn turning_the_volume_ahead_does_not_click() {
    let mut rig = Rig::new([Some(tone(&[(110., 0.25), (900., 0.1)], 60.)), None]);
    let ring = Ring::new();
    let (mut ear, _gone) = Listener::new(ring.clone(), RATE);
    // The left one plays and the fader is on the right: only who listens ahead hears it.
    for act in [Act::Tap(Some(ring)), Act::Fade(1.), Act::Run(0, true)] {
        rig.act(act);
    }
    let mut rng = fastrand::Rng::with_seed(3);
    let mut hear = |rig: &mut Rig, turn: bool| {
        let mut out = Vec::new();
        for i in 0..400 {
            if turn && i % 4 == 0 {
                rig.act(Act::Ear(rng.f32()));
            }
            rig.table.block();
            out.extend(ear.by_ref().take(512));
        }
        out
    };
    hear(&mut rig, false);
    let own = jump(&hear(&mut rig, false));
    let turned = hear(&mut rig, true);
    println!("ahead by itself steps by {own:.4}, turned at random {:.4}", jump(&turned));
    assert!(own > 0.005 && jump(&turned) < own * 1.5, "{own} {}", jump(&turned));
}
#[test]
fn listening_ahead_has_a_volume_of_its_own() {
    // How loud it is, taken where it is made: a sound card runs as evenly as the computer lets it.
    let mut rig = Rig::new([Some(tone(&[(300., 0.3)], 60.)), Some(tone(&[(700., 0.3)], 60.))]);
    let ring = Ring::new();
    let (mut ear, _gone) = Listener::new(ring.clone(), RATE);
    for act in [Act::Tap(Some(ring)), Act::Fade(-1.), Act::Run(0, true), Act::Run(1, true)] {
        rig.act(act);
    }
    let mut hear = |ahead: f32| {
        rig.act(Act::Ear(perceived(ahead)));
        let (mut main, mut own) = (Vec::new(), Vec::new());
        for _ in 0..RATE as usize / 256 {
            rig.table.block();
            main.extend(rig.table.out);
            own.extend(ear.by_ref().take(512));
        }
        (late(&main, 300.), late(&own, 700.))
    };
    let (main, full) = hear(1.);
    let (same, half) = hear(0.5);
    assert!((half - full - 20. * f64::from(perceived(0.5)).log10()).abs() < 0.3, "{full} {half}");
    assert!((same - main).abs() < 0.1, "what everybody hears is not touched: {main} {same}");
    // And the knob of the listener gets there.
    let [heard, none] = both_with(Some(0.5), Some(0.));
    assert!(late(&heard, 300.) > -40. && none[none.len() - 96_000..].iter().all(|v| *v == 0.));
}

/// `RILLUNE_MUTE` is read once, so this asks a second program of itself.
#[test]
fn mute_is_mute_on_both_outputs() {
    if std::env::var_os("RILLUNE_MUTE").is_some() {
        let [main, ahead] = both_outputs(Some(1.));
        assert!(main.len() > 96_000 && ahead.len() > 48_000 && main.iter().chain(&ahead).all(|v| *v == 0.));
        return;
    }
    let me = std::env::current_exe().unwrap();
    let out = std::process::Command::new(me).args(["--exact", "mix::decks::tests::mute_is_mute_on_both_outputs"]).env("RILLUNE_MUTE", "1").output().unwrap();
    let said = String::from_utf8_lossy(&out.stdout);
    assert!(out.status.success() && said.contains("1 passed"), "{said}");
}

#[test]
fn whoever_looks_sees_everything_that_is_said() {
    let stage = Stage::new();
    let d = stage.open();
    // As the page reads it: words are new when the last look saw others, or none.
    let mut last = None;
    let mut look = |seconds: f32| {
        let mut seen = Vec::new();
        let from = Instant::now();
        while from.elapsed().as_secs_f32() < seconds {
            let now = d.state().said;
            if now != last && let Some(w) = &now {
                seen.push(w.clone());
            }
            last = now;
            std::thread::sleep(Duration::from_millis(33));
        }
        seen
    };
    d.send(Do::Play(Side::Left));
    // What comes right behind it does not wipe it away.
    d.send(Do::Fade(0.2));
    assert_eq!(look(0.8), ["Load a song first."]);
    d.send(Do::Play(Side::Left));
    assert_eq!(look(0.8), ["Load a song first."]);
    d.send(Do::Play(Side::Left));
    d.send(Do::Mix);
    assert_eq!(look(1.2), ["Load a song first.", "Play a song first."]);
}

#[test]
fn fifty_times_open_and_closed_nothing_is_left() {
    let stage = Stage::new();
    let t = stage.wav("song", &made(120., "house", 20.).make());
    let from = Instant::now();
    for n in 0..50 {
        let d = stage.open();
        let table = Arc::downgrade(&d.shown);
        d.send(Do::Load(Side::Left, Box::new(t.clone())));
        d.send(Do::Play(Side::Left));
        if n % 5 == 0 {
            until(&d, "plays", |s| s.decks[0].playing);
        }
        if n % 3 == 0 {
            d.send(Do::Ahead(Some("Phones".into())));
        }
        d.send(Do::Load(Side::Right, Box::new(t.clone())));
        drop(d);
        // The threads of the decks hold on to the notes and the table for as long as they run.
        assert_eq!((Arc::strong_count(&stage.notes), Arc::strong_count(&stage.lent), table.strong_count()), (1, 1, 0), "after {n}");
    }
    println!("fifty times: {:?}", from.elapsed());
}

#[test]
fn what_fits_next_says_why() {
    use crate::mix::Key;
    let song = |bpm: f32, tonic: u8, minor: bool, drive: f32| Analysis { bpm, kind: Kind::Beat, key: Some(Key { tonic, minor }), drive, ..Analysis::default() };
    // A minor is 8A, E minor 9A, B minor 10A, D minor 7A, C major 8B.
    let now = song(120., 9, true, 0.5);
    let said = |a: Analysis| why(&now, &a).unwrap_or_default();
    assert_eq!(said(song(122., 9, true, 0.5)), "Same key, 2 BPM up");
    assert_eq!(said(song(124., 4, true, 0.5)), "One step up in key, 4 BPM up");
    assert_eq!(said(song(119., 2, true, 0.5)), "One step down in key, 1 BPM down");
    assert_eq!(said(song(120., 0, false, 0.5)), "The same notes in major, same tempo");
    assert_eq!(said(song(123.6, 6, true, 0.8)), "Lift in energy, 3 percent faster");
    assert_eq!(said(song(60.5, 9, true, 0.5)), "Same key, 1 BPM up, half the beat");
    assert_eq!(said(song(120., 11, true, 0.5)), "Same tempo");
    // Too far away in tempo, or two keys that rub, or no beat at all.
    assert_eq!(said(song(140., 9, true, 0.5)), "");
    assert_eq!(said(song(121., 3, false, 0.5)), "");
    assert!(why(&now, &Analysis { kind: Kind::Loose, ..song(120., 9, true, 0.5) }).is_none());

    let stage = Stage::new();
    let songs: Vec<Track> = [118., 120., 121.5, 150.].iter().enumerate().map(|(i, bpm)| stage.wav(&format!("s{i}"), &made(*bpm, "house", 30.).make())).collect();
    for t in &songs {
        stage.notes.hear(&t.id, Path::new(&t.location)).unwrap();
    }
    let mut all = songs.clone();
    all.push(Track { id: "s2".into(), source: crate::source::tidal::SOURCE.into(), ..songs[2].clone() });
    all.push(Track { id: "never heard".into(), ..songs[2].clone() });
    // Another day, from what is written down.
    let notes = Notes::open(Some(&stage.dir), stage.dir.join("audio-cache"), PathBuf::new());
    let fits = Decks::fits(&notes, &songs[1], &all, 5);
    println!("{:?}", fits.iter().map(|f| (&f.track.id, &f.why, f.bpm, &f.key)).collect::<Vec<_>>());
    assert_eq!(fits.len(), 2);
    assert!(fits.iter().all(|f| f.track.id != "s1" && f.track.id != "s3" && f.why.contains("BPM") && (f.bpm - 118.).abs() < 4. && !f.key.is_empty()));
    std::fs::remove_file(&songs[0].location).unwrap();
    assert_eq!(Decks::fits(&notes, &songs[1], &all, 5).len(), 1);
    assert_eq!(Decks::fits(&notes, &songs[1], &all, 0).len(), 0);
    // One that is heard and not kept here any more is offered when it can be loaded again.
    all.push(Track { id: "s2".into(), source: "YouTube Music".into(), location: "https://music.youtube.com/watch?v=s2".into(), ..songs[2].clone() });
    all.retain(|t| t.id != "s2" || t.source == "YouTube Music");
    assert!(Decks::fits(&notes, &songs[1], &all, 5).iter().any(|f| f.track.id == "s2"));
}

/// What the decks cost, of one core. By hand, in release:
/// `cargo test --release -p rillune-core --lib decks::tests::what -- --ignored --nocapture`
#[test]
#[ignore]
fn what_the_decks_cost() {
    let songs = [made(118., "house", 240.), made(122., "house", 240.)].map(|s| Some(sound_of(&s.make(), RATE)));
    let cost = |rig: &mut Rig| {
        let mut all: Vec<(f64, f64)> = (0..9)
            .map(|_| {
                let (from, mut most) = (Instant::now(), 0f64);
                for _ in 0..10 * RATE / 256 {
                    let t = Instant::now();
                    rig.table.block();
                    most = most.max(t.elapsed().as_secs_f64() * 1000.);
                }
                (from.elapsed().as_secs_f64() * 100., most)
            })
            .collect();
        all.sort_by(|a, b| a.0.total_cmp(&b.0));
        all[4]
    };
    let mut rig = Rig::new(songs);
    println!("nothing plays: {:.2?} (ms for a second of sound, longest block in ms)", cost(&mut rig));
    rig.act(Act::Run(0, true));
    println!("one song as it is: {:.2?}", cost(&mut rig));
    rig.act(Act::Band(0, 2, -0.5));
    rig.act(Act::Jump(0, 5.));
    println!("one song with its bands: {:.2?}, {} plays", cost(&mut rig), rig.shown.running(0));
    rig.act(Act::Band(0, 2, 0.));
    rig.act(Act::Jump(0, 5.));
    rig.act(Act::Step(1, true));
    rig.act(Act::Run(1, true));
    println!("both, one in step: {:.2?}", cost(&mut rig));
    rig.act(Act::Tempo(0, 1.03));
    rig.act(Act::Jump(0, 5.));
    println!("both at another tempo, in step: {:.2?}, {:?} play, {:?}", cost(&mut rig), [0, 1].map(|i| rig.shown.running(i)), [0, 1].map(|i| rig.shown.place(i)));
    for i in 0..2 {
        rig.act(Act::Band(i, 2, -0.5));
        rig.act(Act::Jump(i, 5.));
    }
    println!("and the bands of both: {:.2?}, {:?} play, {:?}", cost(&mut rig), [0, 1].map(|i| rig.shown.running(i)), [0, 1].map(|i| rig.shown.place(i)));
    let stage = Stage::new();
    let t = stage.wav("song", &made(120., "house", 240.).make());
    let load = |rate: u32, name: &str| {
        let from = Instant::now();
        let l = load(&t, Path::new(&t.location), &stage.notes, rate, &|| false).unwrap();
        println!("four minutes loaded {name}: {:?}, {} MB", from.elapsed(), l.sound.samples.len() * 2 / 1_000_000);
    };
    load(RATE, "for the first time");
    load(RATE, "once heard");
    load(44_100, "at another rate");
}

/// Fifty times on the real outputs, without a sound. By hand:
/// `cargo test -p rillune-core --lib decks::tests::real -- --ignored --nocapture`
#[test]
#[ignore]
fn real_outputs_fifty_times_without_a_sound() {
    let threads = || -> usize {
        let out = std::process::Command::new("powershell").args(["-NoProfile", "-Command", &format!("(Get-Process -Id {}).Threads.Count", std::process::id())]).output().unwrap();
        String::from_utf8_lossy(&out.stdout).trim().parse().unwrap()
    };
    let stage = Stage::new();
    let t = stage.wav("song", &made(120., "house", 20.).make());
    let engine = Engine::new(crate::model::Settings { volume: 0., ..Default::default() }, crate::model::Queue::default(), stage.dir.join("audio-cache"));
    let mut seen = Vec::new();
    for n in 0..50 {
        let d = Decks::open(stage.notes.clone(), &engine, None).unwrap();
        put(&d, Side::Left, &t);
        d.send(Do::Play(Side::Left));
        until(&d, "plays", |s| s.decks[0].playing && s.decks[0].position > 0.5);
        drop(d);
        if n % 10 == 9 || n == 1 {
            seen.push(threads());
        }
    }
    println!("threads after 2, 10, 20, 30, 40, 50 times: {seen:?}; outputs: {}", Decks::outputs().len());
    assert!(seen[5] <= seen[0] + 2, "{seen:?}");
}
