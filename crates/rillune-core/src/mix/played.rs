//! The engine with Automix on, played into memory: nothing here goes to a device.

use super::*;
use crate::mix::synth::Song as Made;

const RATE: usize = 48_000;
struct Stage {
    owner: Owner,
    out: rodio::mixer::MixerSource,
    dir: PathBuf,
}
fn output() -> (Output, rodio::mixer::MixerSource) {
    let (mixer, out) = rodio::mixer::mixer(rodio::ChannelCount::new(2).unwrap(), rodio::SampleRate::new(RATE as u32).unwrap());
    (Output::There(mixer), out)
}
fn write(path: &Path, samples: &[f32]) {
    let size = samples.len() as u32 * 2;
    let mut file = Vec::from(*b"RIFF");
    file.extend((36 + size).to_le_bytes());
    file.extend(*b"WAVEfmt ");
    for v in [16u32, 0x0002_0001, RATE as u32, RATE as u32 * 4, 0x0010_0004] {
        file.extend(v.to_le_bytes());
    }
    file.extend(*b"data");
    file.extend(size.to_le_bytes());
    file.extend(samples.iter().flat_map(|s| ((s * 32767.) as i16).to_le_bytes()));
    std::fs::write(path, file).unwrap();
}
impl Stage {
    fn new(songs: &[Made], settings: Settings) -> Self {
        let dir = std::env::temp_dir().join(format!("rillune-automix-{}-{}", std::process::id(), fastrand::u32(..)));
        std::fs::create_dir_all(&dir).unwrap();
        let tracks: Vec<Track> = songs
            .iter()
            .enumerate()
            .map(|(i, s)| {
                let path = dir.join(format!("{i}.wav"));
                write(&path, &s.make());
                Track { id: format!("song{i}"), title: format!("Song {i}"), source: "Local".into(), location: path.to_string_lossy().into(), duration: f64::from(s.seconds), ..Track::default() }
            })
            .collect();
        let mut owner = Owner::new(settings, Arc::new(Queue { tracks: tracks.clone(), current: Some(0), ..Queue::default() }), dir.join("cache"), Arc::default());
        for t in &tracks {
            owner.notes.hear(&t.id, Path::new(&t.location)).unwrap();
        }
        let (sink, out) = output();
        owner.output = Some(sink);
        owner.muted = false;
        Self { owner, out, dir }
    }
    /// Let the output take so many seconds, with a look every ten milliseconds as the engine has.
    fn run(&mut self, seconds: f32) -> Vec<f32> {
        let mut all = Vec::new();
        for _ in 0..(seconds * 100.) as usize {
            all.extend(self.out.by_ref().take(RATE / 100 * 2));
            self.owner.poll();
        }
        all
    }
    /// Until something is so, and what was heard until then.
    fn until(&mut self, most: f32, so: impl Fn(&Owner) -> bool) -> Vec<f32> {
        let mut all = Vec::new();
        while !so(&self.owner) {
            assert!(all.len() < (most * RATE as f32) as usize * 2, "it never came to that: at {}", self.owner.state.position);
            all.extend(self.run(0.01));
        }
        all
    }
    fn playing(&self) -> &str {
        self.owner.state.queue.current().map_or("", |t| &t.id)
    }
}
impl Drop for Stage {
    fn drop(&mut self) {
        self.owner.stop();
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}
fn song(bpm: f32, seed: u64) -> Made {
    Made { rate: RATE as u32, seconds: 30., seed, ..Made::at(bpm) }
}
fn on() -> Settings {
    Settings { volume: 1., automix: true, ..Settings::default() }
}
fn level(v: &[f32]) -> f32 {
    10. * (v.iter().map(|s| s * s).sum::<f32>() / v.len().max(1) as f32).max(1e-10).log10()
}
/// Three songs, the first one played to shortly before it leaves.
fn near_the_end() -> Stage {
    let mut s = Stage::new(&[song(120., 1), song(123., 2), song(118., 3)], on());
    s.owner.command(Command::Play);
    s.owner.command(Command::Seek(14.));
    s.run(0.1);
    s
}
fn in_the_mix() -> Stage {
    let mut s = near_the_end();
    s.until(14., |o| o.mixing.is_some());
    s.run(2.);
    s
}

#[test]
fn songs_are_mixed_at_their_end() {
    let mut s = near_the_end();
    let live = s.owner.live().expect("a mix is planned");
    assert!(!live.running && live.new.id == "song1" && live.beats_left == 16 && live.starts_in > 1. && live.starts_in < 12., "{} {}", live.words, live.starts_in);
    let leave = live.plan.leave;
    let mut heard = s.until(14., |o| o.mixing.is_some());
    assert!((s.owner.mixing.as_ref().unwrap().old.clock.seconds() - leave).abs() < 0.05);
    assert_eq!(s.playing(), "song1");
    assert!(s.owner.state.crossfading);
    heard.extend(s.run(3.));
    let live = s.owner.live().unwrap();
    assert!(live.running && live.old.id == "song0" && live.new.id == "song1" && (7..=13).contains(&live.beats_left), "{}", live.beats_left);
    assert!((live.new_at - live.plan.enter - 3. * live.plan.new_rate).abs() < 0.1, "{}", live.new_at);
    heard.extend(s.until(10., |o| o.mixing.is_none()));
    assert!(s.owner.outgoing.is_none() && !s.owner.state.crossfading);
    heard.extend(s.run(4.));
    let quietest = heard[RATE..].chunks_exact(RATE * 4).map(level).fold(0., f32::min);
    assert!(quietest > level(&heard) - 3., "{quietest} in {}", level(&heard));
    assert!(heard.iter().all(|v| v.abs() <= 0.99));
    // And the one after that is planned as well.
    assert_eq!(s.owner.live().unwrap().new.id, "song2");
}

#[test]
fn without_automix_everything_is_as_it_was() {
    let mut s = Stage::new(&[song(120., 1), song(123., 2)], Settings { volume: 1., ..Settings::default() });
    assert!(!Settings::default().automix);
    s.owner.command(Command::Play);
    let heard = s.run(2.);
    // The same song as it was played before there was a deck: a decoder, its effects, a player.
    let (Output::There(mixer), mut out) = output() else { unreachable!() };
    let player = Player::connect_new(&mixer);
    player.append(Effects::new(Decoder::try_from(File::open(s.dir.join("0.wav")).unwrap()).unwrap(), Arc::default(), Arc::default()));
    let before: Vec<f32> = out.by_ref().take(heard.len()).collect();
    assert!(level(&heard) > -30. && heard == before, "sample for sample");
    assert!(s.owner.bus.is_none() && s.owner.live().is_none() && s.owner.planned.is_none());
    s.owner.command(Command::Seek(26.));
    s.run(0.2);
    // Three seconds of crossfade, three seconds before the end.
    s.until(3., |o| o.outgoing.is_some());
    let old = 30. - s.owner.state.position;
    assert!(s.playing() == "song1" && old > 29.8, "{old}");
}

#[test]
fn a_mix_can_be_paused() {
    let mut s = in_the_mix();
    let at = (s.owner.clock.seconds(), s.owner.mixing.as_ref().unwrap().old.clock.seconds());
    s.owner.command(Command::Pause);
    let silent = s.run(1.);
    assert!(silent[RATE / 50..].iter().all(|v| *v == 0.));
    let then = (s.owner.clock.seconds(), s.owner.mixing.as_ref().unwrap().old.clock.seconds());
    assert!((at.0 - then.0).abs() < 0.02 && (at.1 - then.1).abs() < 0.02);
    s.owner.command(Command::Play);
    assert!(level(&s.run(1.)) > -35.);
    s.until(10., |o| o.mixing.is_none());
    assert!(s.playing() == "song1" && s.owner.state.playing);
}

#[test]
fn a_seek_in_a_mix_ends_it() {
    let mut s = in_the_mix();
    s.owner.command(Command::Seek(10.));
    let v = s.run(1.);
    assert!(s.owner.outgoing.is_none() && s.owner.mixing.is_none());
    assert_eq!(s.playing(), "song1");
    assert!((s.owner.state.position - 11.).abs() < 0.05, "{}", s.owner.state.position);
    assert!(level(&v[RATE..]) > -30.);
    // Before one, it is planned again from the new place, and still happens.
    let mut s = near_the_end();
    s.until(10., |o| o.coming.is_some());
    s.owner.command(Command::Seek(5.));
    s.run(0.2);
    assert!(s.owner.coming.is_none() && s.owner.live().unwrap().starts_in > 10.);
    s.owner.command(Command::Seek(17.));
    s.until(12., |o| o.mixing.is_some());
}

#[test]
fn a_skip_in_a_mix_goes_on() {
    let mut s = in_the_mix();
    s.owner.command(Command::Next);
    s.run(2.);
    assert_eq!(s.playing(), "song2");
    assert!(s.owner.mixing.is_none() && s.owner.outgoing.is_none() && s.owner.coming.is_none());
    assert!(level(&s.run(1.)) > -30.);
    s.owner.command(Command::Stop);
    assert!(s.owner.bus.is_none() && s.owner.live().is_none());
}

#[test]
fn the_queue_may_change_at_any_moment() {
    // The song that waits to come in is taken out.
    let mut s = near_the_end();
    s.until(10., |o| o.coming.is_some());
    let mut queue = (*s.owner.state.queue).clone();
    queue.remove(1);
    s.owner.command(Command::Queue(queue));
    s.owner.poll();
    assert!(s.owner.coming.as_ref().is_none_or(|c| c.song.track.id == "song2"));
    s.until(16., |o| o.state.queue.current().is_some_and(|t| t.id == "song2"));
    // While both are heard, everything after them.
    let mut s = in_the_mix();
    let mut queue = (*s.owner.state.queue).clone();
    queue.remove(2);
    s.owner.command(Command::Queue(queue));
    s.until(10., |o| o.mixing.is_none());
    assert!(s.playing() == "song1" && s.owner.state.playing);
}

#[test]
fn a_lost_output_goes_on_with_the_song_that_came_in() {
    let mut s = in_the_mix();
    // As `mend` does it, with an output that is ours.
    let at = s.owner.source_position();
    s.owner.stop();
    let (sink, out) = output();
    (s.owner.output, s.out) = (Some(sink), out);
    s.owner.resume_at(at, false);
    let v = s.run(1.);
    assert_eq!(s.playing(), "song1");
    assert!((s.owner.state.position - at - 1.).abs() < 0.06 && level(&v[RATE / 2..]) > -30.);
    assert!(s.owner.state.playing && s.owner.mixing.is_none());
}

#[test]
fn now_not_now_stay_and_skip_ahead() {
    let mut s = Stage::new(&[song(120., 1), song(123., 2), song(118., 3)], on());
    s.owner.command(Command::Play);
    s.run(3.);
    s.owner.command(Command::Mix(Ask::Now));
    s.until(9., |o| o.mixing.is_some());
    s.run(1.5);
    s.owner.command(Command::Mix(Ask::Stay));
    assert_eq!(s.playing(), "song0");
    let v = s.run(3.);
    assert!(s.owner.outgoing.is_none() && level(&v[RATE..]) > -30.);
    // It is played to its very end now.
    assert_eq!(s.owner.live().unwrap().words, "Clean cut, you asked for it");
    s.owner.command(Command::Seek(27.));
    s.until(4., |o| o.state.queue.current().is_some_and(|t| t.id == "song1"));
    assert!(s.owner.outgoing.is_none());

    let mut s = in_the_mix();
    s.owner.command(Command::Mix(Ask::SkipAhead));
    s.run(0.8);
    assert!(s.playing() == "song1" && s.owner.outgoing.is_none());

    let mut s = near_the_end();
    s.owner.command(Command::Mix(Ask::NotThisTime));
    s.until(17., |o| o.state.queue.current().is_some_and(|t| t.id == "song1"));
    assert!(s.owner.mixing.is_none() && s.owner.outgoing.is_none());
}

#[test]
fn a_record_is_left_as_it_was_made() {
    let mut s = Stage::new(&[song(120., 1), song(120., 2)], on());
    for t in &mut Arc::make_mut(&mut s.owner.state.queue).tracks {
        t.album = "One".into();
    }
    s.owner.command(Command::Play);
    s.owner.command(Command::Seek(28.));
    s.run(0.2);
    assert_eq!(s.owner.live().unwrap().words, "Clean cut, they belong together on one record");
    let v = s.until(3., |o| o.state.queue.current().is_some_and(|t| t.id == "song1"));
    assert!(s.owner.outgoing.is_none() && s.owner.mixing.is_none() && !v.is_empty());
}

#[test]
fn songs_of_tidal_are_never_touched() {
    let mut s = Stage::new(&[song(120., 1), song(120., 2)], on());
    let mut theirs = s.owner.state.queue.tracks[1].clone();
    (theirs.id, theirs.source) = ("tidal:1".into(), crate::source::tidal::SOURCE.into());
    assert!(!crate::mix::keep::may(&theirs) && s.owner.notes.file(&theirs).is_none());
    s.owner.notes.listen(&theirs, Path::new(&theirs.location));
    assert!(s.owner.notes.get("tidal:1").is_none() && !s.owner.notes.about(&theirs).known);
    // Whatever were known of one, it is not planned with.
    Arc::make_mut(&mut s.owner.state.queue).tracks[1] = theirs;
    s.owner.command(Command::Play);
    s.owner.command(Command::Seek(20.));
    s.run(0.3);
    assert!(s.owner.live().is_none() && s.owner.coming.is_none());
}

#[test]
fn songs_to_come_are_put_in_order() {
    let mut s = Stage::new(&[song(100., 1), song(140., 2), song(104., 3), song(136., 4), song(101., 5)], on());
    s.owner.command(Command::Play);
    s.owner.command(Command::Mix(Ask::Order));
    let ids: Vec<&str> = s.owner.state.queue.tracks.iter().map(|t| t.id.as_str()).collect();
    assert_eq!(ids[0], "song0");
    assert_eq!(ids[1..3].iter().collect::<std::collections::BTreeSet<_>>(), [&"song2", &"song4"].into());
}

#[test]
fn a_mix_at_another_speed_and_switching_it_on_and_off() {
    let mut s = Stage::new(&[song(120., 1), song(123., 2)], Settings { speed: 1.25, ..on() });
    s.owner.command(Command::Play);
    s.owner.command(Command::Seek(14.));
    s.until(12., |o| o.mixing.is_some());
    s.until(12., |o| o.mixing.is_none());
    assert_eq!(s.playing(), "song1");

    // Switched on while a song plays, that song is mixed already; switched off, it is not.
    let mut s = Stage::new(&[song(120., 1), song(123., 2)], Settings { automix: false, ..on() });
    s.owner.command(Command::Play);
    s.owner.command(Command::Seek(14.));
    s.run(0.2);
    s.owner.command(Command::Settings(on()));
    s.until(10., |o| o.coming.is_some());
    s.owner.command(Command::Settings(Settings { automix: false, ..on() }));
    s.run(0.1);
    assert!(s.owner.coming.is_none() && s.owner.live().is_none());
    s.owner.command(Command::Settings(on()));
    s.until(10., |o| o.mixing.is_some());
    assert!(level(&s.run(2.)) > -30.);
}

#[test]
fn what_was_heard_is_known_another_day() {
    let s = Stage::new(&[song(120., 1), song(123., 2)], on());
    let data = s.dir.join("data");
    std::fs::create_dir_all(&data).unwrap();
    let tracks = s.owner.state.queue.tracks.clone();
    let open = || Notes::open(Some(&data), data.join("audio-cache"), PathBuf::new());
    // Before there is a library nothing is written, and nothing is made.
    let notes = open();
    assert!(notes.get("song0").is_none() && !data.join("library.sqlite").exists());
    drop(crate::store::Store::open(&data.join("library.sqlite")).unwrap());
    let before = notes.version();
    assert_eq!(notes.learn(&tracks), 2);
    let began = Instant::now();
    while tracks.iter().any(|t| !notes.about(t).known) {
        // Five seconds, but the thread that listens gives way to all others: on a computer that
        // builds beside it, it is given time.
        assert!(began.elapsed() < Duration::from_secs(300));
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(notes.version() > before && notes.learn(&tracks) == 0);
    let set = crate::mix::ByHand { style: crate::mix::Style::EchoOut, beats: 8, leave: 20., enter: 4. };
    notes.keep("song0", "song1", Some(set)).unwrap();
    let was = notes.get("song0").unwrap();
    let again = open();
    let is = again.get("song0").unwrap();
    assert!(is.bpm == was.bpm && is.beats.len() == was.beats.len() && is.energy == was.energy && is.outline == was.outline && is.key == was.key);
    assert!(is.beats.iter().zip(&was.beats).all(|(a, b)| a.at == b.at && (a.clear - b.clear).abs() < 0.01));
    assert_eq!(again.by_hand("song0", "song1"), Some(set));
    // Another recording in the same place is heard anew.
    let path = Path::new(&tracks[0].location);
    assert!(again.of("song0", path).is_some());
    write(path, &song(90., 4).make());
    assert!(again.of("song0", path).is_none());
    assert_eq!(again.hear("song0", path).unwrap().bpm.round(), 90.);
    again.keep("song0", "song1", None).unwrap();
    assert!(open().by_hand("song0", "song1").is_none());
    // The library opens as before with the tables in it.
    assert!(crate::store::Store::open(&data.join("library.sqlite")).is_ok());
}

#[test]
fn a_busy_library_holds_nobody_up() {
    let s = Stage::new(&[song(100., 1), song(100., 2)], on());
    let data = s.dir.join("data");
    std::fs::create_dir_all(&data).unwrap();
    let file = data.join("library.sqlite");
    drop(crate::store::Store::open(&file).unwrap());
    let other = rusqlite::Connection::open(&file).unwrap();
    other.execute_batch("BEGIN IMMEDIATE").unwrap();
    let notes = Notes::open(Some(&data), data.join("audio-cache"), PathBuf::new());
    let set = crate::mix::ByHand { style: crate::mix::Style::Cut, beats: 1, leave: 20., enter: 4. };
    let began = Instant::now();
    for _ in 0..50 {
        assert!(notes.get("song0").is_none());
    }
    // What cannot be kept is said, not lost without a word.
    assert!(notes.keep("song0", "song1", Some(set)).unwrap_err().to_string().contains("busy"));
    assert!(began.elapsed() < Duration::from_secs(1), "{:?}", began.elapsed());
    other.execute_batch("ROLLBACK").unwrap();
    while notes.keep("song0", "song1", Some(set)).is_err() {
        assert!(began.elapsed() < Duration::from_secs(20));
        std::thread::sleep(Duration::from_millis(50));
    }
    let again = Notes::open(Some(&data), data.join("audio-cache"), PathBuf::new());
    assert_eq!(again.by_hand("song0", "song1"), Some(set));
}

#[test]
fn a_list_is_shown_as_one_set() {
    use crate::mix::live::{order, preview, rows};
    let s = Stage::new(&[song(120., 1), song(123., 2), song(96., 3), song(97., 4)], on());
    let mut tracks = s.owner.state.queue.tracks.clone();
    tracks.push(Track { id: "unknown".into(), ..Track::default() });
    let list = rows(&s.owner.notes, &tracks, 3., false, true);
    let words: Vec<Option<&str>> = list.iter().map(|r| r.join.as_ref().map(|j| j.words.as_str())).collect();
    assert_eq!(words, [Some("Bass swap over 16 beats"), Some("Clean cut, the tempos are too far apart"), Some("Bass swap over 16 beats"), None, None]);
    assert!(list[0].about.known && list[0].about.bpm.unwrap().round() == 120. && list[0].about.key.as_deref() == Some("8B") && list[0].about.energy > 0.);
    assert!(!list[4].about.known);
    let mixed: Vec<Track> = [0, 2, 1, 3, 4].map(|i| tracks[i].clone()).into();
    assert_eq!(order(&s.owner.notes, &mixed), [0, 2, 1, 3, 4], "the first stays, the unknown one is last");
    // Set by hand, it says so, and can be heard first.
    let set = crate::mix::ByHand { style: crate::mix::Style::EchoOut, beats: 8, leave: 15.9, enter: 4.1 };
    for by in [None, Some(set)] {
        let (samples, rate, t) = preview(&s.owner.notes, Path::new(""), &tracks[0], &tracks[1], by, &Around::default(), 4.).unwrap();
        assert!(rate == RATE as u32 && samples.iter().all(|v| v.abs() <= 0.99));
        let seconds = samples.len() as f32 / 2. / rate as f32;
        assert!(seconds > t.seconds + 8. && seconds < t.seconds + 20.);
        assert!(samples[RATE..].chunks_exact(RATE).map(level).all(|l| l > -32.), "{:?}", samples.chunks_exact(RATE).map(level).collect::<Vec<_>>());
    }
    s.owner.notes.keep("song0", "song1", Some(set)).unwrap();
    let join = rows(&s.owner.notes, &tracks, 3., false, true)[0].join.clone().unwrap();
    assert!(join.by_hand && join.words == "Echo out over 8 beats");
}

#[test]
fn a_transition_set_by_hand_is_the_one_that_is_played() {
    let mut s = Stage::new(&[song(120., 1), song(123., 2)], on());
    let set = crate::mix::ByHand { style: crate::mix::Style::EchoOut, beats: 8, leave: 15.9, enter: 12.1 };
    s.owner.notes.keep("song0", "song1", Some(set)).unwrap();
    s.owner.command(Command::Play);
    s.owner.command(Command::Seek(9.));
    s.until(9., |o| o.mixing.is_some());
    assert!((s.owner.mixing.as_ref().unwrap().old.clock.seconds() - 16.).abs() < 0.1);
    s.run(1.);
    let at = s.owner.live().unwrap();
    assert!((at.new_at - at.plan.enter - at.plan.new_rate).abs() < 0.08 && (at.plan.enter - 12.1).abs() < 0.3, "{} {}", at.new_at, at.plan.enter);
}

/// What it costs, for `cargo test --release -- --ignored --nocapture what_it_costs`.
#[test]
#[ignore = "measures, and proves nothing"]
fn what_it_costs() {
    let looks = std::cell::RefCell::new(Vec::new());
    // The sound by itself, and the engine's looks (fifty a second) by themselves.
    let per = |s: &mut Stage, seconds: f32| {
        let (mut sound, mut look, mut loud) = (Duration::ZERO, Duration::ZERO, 0f32);
        for _ in 0..(seconds * 50.) as usize {
            let began = Instant::now();
            for v in s.out.by_ref().take(RATE / 50 * 2) {
                loud = loud.max(v.abs());
            }
            sound += began.elapsed();
            let began = Instant::now();
            s.owner.poll();
            look += began.elapsed();
        }
        assert!(loud > 0.01);
        looks.borrow_mut().push(look.as_secs_f64() * 1000. / f64::from(seconds));
        sound.as_secs_f64() * 1000. / f64::from(seconds)
    };
    let median = |mut v: Vec<f64>| {
        v.sort_by(f64::total_cmp);
        v[v.len() / 2]
    };
    let long = |bpm, seed| Made { seconds: 60., ..song(bpm, seed) };
    let mut found: [Vec<f64>; 4] = Default::default();
    for _ in 0..9 {
        let (Output::There(mixer), mut out) = output() else { unreachable!() };
        let mut s = Stage::new(&[long(120., 1), long(123., 2)], Settings { automix: false, ..on() });
        let player = Player::connect_new(&mixer);
        player.append(Effects::new(Decoder::try_from(File::open(s.dir.join("0.wav")).unwrap()).unwrap(), Arc::default(), Arc::default()));
        let began = Instant::now();
        assert!(out.by_ref().take(RATE * 2 * 20).fold(0f32, |m, v| m.max(v.abs())) > 0.01);
        found[0].push(began.elapsed().as_secs_f64() * 50.);
        s.owner.command(Command::Play);
        found[1].push(per(&mut s, 20.));
        s.owner.command(Command::Stop);
        s.owner.command(Command::Settings(on()));
        (s.owner.output, s.out) = {
            let (a, b) = output();
            (Some(a), b)
        };
        s.owner.command(Command::Play);
        found[2].push(per(&mut s, 20.));
        s.owner.command(Command::Seek(44.));
        s.until(14., |o| o.mixing.is_some());
        found[3].push(per(&mut s, 7.));
    }
    println!("milliseconds of one core for a second of sound: before {:.2}, off {:.2}, on {:.2}, while two are mixed {:.2}", median(found[0].clone()), median(found[1].clone()), median(found[2].clone()), median(found[3].clone()));
    for (i, name) in ["off", "on", "mixed"].iter().enumerate() {
        println!("the engine's looks, {name}: {:.2}", median(looks.borrow().iter().skip(i).step_by(3).copied().collect()));
    }
    let dir = std::env::temp_dir().join(format!("rillune-cost-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    for (name, seconds) in [("four minutes", 240.), ("an hour", 3600.)] {
        let path = dir.join("long.wav");
        write(&path, &Made { seconds: 240., ..song(121.5, 3) }.make().iter().copied().cycle().take(RATE * 2 * seconds as usize).collect::<Vec<_>>());
        let times = (0..3)
            .map(|_| {
                let began = Instant::now();
                let a = crate::mix::keep::analyse_file(&path, Path::new(""), &|| false).unwrap();
                assert!((a.duration - seconds as f32).abs() < 1., "{}", a.duration);
                began.elapsed().as_secs_f64()
            })
            .collect();
        println!("{name}: heard in {:.2} s", median(times));
    }
    let _ = std::fs::remove_dir_all(dir);
}

/// The whole engine on this computer's own output, with the volume at nothing.
#[test]
#[ignore = "needs a sound device"]
fn a_mix_on_a_real_output() {
    let s = Stage::new(&[song(120., 1), song(123., 2)], Settings { volume: 0., ..on() });
    let cache = s.dir.join("audio-cache");
    let engine = Engine::new(Settings { volume: 0., ..on() }, (*s.owner.state.queue).clone(), cache);
    for t in &s.owner.state.queue.tracks {
        engine.notes().hear(&t.id, Path::new(&t.location)).unwrap();
    }
    engine.send(Command::Play).unwrap();
    std::thread::sleep(Duration::from_millis(500));
    engine.send(Command::Seek(14.)).unwrap();
    let (began, mut seen) = (Instant::now(), Vec::new());
    let mut paused = false;
    while began.elapsed() < Duration::from_secs(22) {
        std::thread::sleep(Duration::from_millis(50));
        let state = engine.state();
        if let Some(m) = &state.mix {
            seen.push((m.running, m.starts_in, m.beats_left, m.old_at, m.new_at));
            if m.running && !paused && m.done > 0.4 {
                paused = true;
                engine.send(Command::Pause).unwrap();
                std::thread::sleep(Duration::from_millis(700));
                engine.send(Command::Play).unwrap();
            }
        }
    }
    let state = engine.state();
    let mixed: Vec<_> = seen.iter().filter(|m| m.0).collect();
    println!("{}: {} looks at a mix, from {:?} to {:?}", state.device.is_empty(), mixed.len(), mixed.first(), mixed.last());
    assert!(state.playing && state.queue.current == Some(1) && !state.crossfading && mixed.len() > 60);
    // Both songs ran side by side: how far apart they are never changed by more than a look.
    let apart: Vec<f32> = mixed.iter().map(|m| m.3 - m.4 / 0.976).collect();
    let (least, most) = apart.iter().fold((f32::MAX, f32::MIN), |(a, b), v| (a.min(*v), b.max(*v)));
    assert!(most - least < 0.08, "{least} to {most}");
}

/// A small library of made-up songs to try Automix on, in the folder RILLUNE_MIX_LIBRARY names.
#[test]
#[ignore = "writes a library to try"]
fn a_set_to_try() {
    let Some(data) = std::env::var_os("RILLUNE_MIX_LIBRARY").map(PathBuf::from) else { return };
    std::fs::create_dir_all(data.join("songs")).unwrap();
    let c = [(0, false), (9, true), (5, false), (7, false)];
    let up = |by: u8| c.map(|(n, m)| ((n + by) % 12, m)).to_vec();
    let songs = [
        ("Lantern Street", 118., "house", up(0), 0., 0),
        ("Harbour Glass", 120., "house", up(7), 0., 4),
        ("Paper Kites", 124., "rock", up(2), 8., 0),
        ("Night Ferry", 128., "busy", up(9), 0., 2),
        ("Slow Copper", 92., "half", up(4), 0., 0),
        ("Marble Rain", 95., "rock", up(11), 0., 0),
        ("Tin Orchard", 174., "busy", up(4), 6., 0),
    ];
    let mut tracks = Vec::new();
    for (i, (title, bpm, pattern, chords, fade, quiet_bars)) in songs.into_iter().enumerate() {
        let path = data.join("songs").join(format!("{title}.wav"));
        write(&path, &Made { seconds: 75., pattern, chords, fade, quiet_bars, ..song(bpm, i as u64) }.make());
        tracks.push(Track { artist: "Invented".into(), title: title.into(), duration: 75., ..Track::local(&path).unwrap() });
    }
    let mut store = crate::store::Store::open(&data.join("library.sqlite")).unwrap();
    let tracks = store.ingest_all(&tracks).unwrap();
    store.save_playlist(None, "Automix", &tracks).unwrap();
    store.save_state("settings", &Settings { volume: 0.4, automix: true, ..Settings::default() }).unwrap();
}

#[test]
fn a_place_that_is_no_number_moves_nobody_out_of_the_song() {
    for (at, duration, is) in [(f32::NAN, 30., 0.), (f32::INFINITY, 30., 30.), (f32::NEG_INFINITY, 30., 0.), (-3., 30., 0.), (12., 30., 12.), (99., 30., 30.), (12., 0., 12.), (12., f32::NAN, 12.), (12., -5., 12.)] {
        assert_eq!(place(at, duration), is, "{at} in {duration}");
    }
    assert!(Duration::try_from_secs_f32(place(f32::INFINITY, f32::INFINITY)).is_ok());
    for odd in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY, f32::MAX, -1.] {
        // Where a song begins, and where it is moved to, with and without a known length.
        let mut s = Stage::new(&[song(120., 1), song(123., 2)], on());
        s.owner.select_at(0, odd);
        s.owner.pending_seek = Some(odd);
        let ready = s.owner.ready(0).unwrap();
        s.owner.open(ready, 0.).unwrap();
        s.run(0.05);
        s.owner.seek_player(odd).unwrap();
        s.run(0.05);
        s.owner.state.duration = odd;
        s.owner.command(Command::Seek(3.));
        s.run(0.05);
        s.owner.command(Command::Seek(odd));
        s.run(0.05);
    }
}

#[test]
fn the_decks_borrow_the_output_and_give_it_back() {
    let mut s = Stage::new(&[song(120., 1), song(123., 2), song(118., 3)], Settings { volume: 0.5, ..on() });
    s.owner.command(Command::Play);
    s.owner.command(Command::Seek(9.));
    s.run(0.5);
    let ids = |s: &Stage| s.owner.state.queue.tracks.iter().map(|t| t.id.clone()).collect::<Vec<_>>();
    let (at, list) = (s.owner.source_position(), ids(&s));
    let lent = Arc::new(Lent);
    let (reply, answer) = mpsc::sync_channel(1);
    s.owner.command(Command::Lend(Arc::downgrade(&lent), reply));
    assert_eq!(answer.try_recv().unwrap(), (String::new(), 0.5));
    assert!(!s.owner.state.playing);
    // Whatever is pressed, it stays quiet.
    s.run(0.1);
    for c in [Command::Play, Command::Toggle] {
        s.owner.command(c);
        assert!(!s.owner.state.playing && s.owner.state.status.starts_with("The decks are open"));
        assert!(s.run(0.3).iter().all(|v| *v == 0.));
    }
    assert!((s.owner.source_position() - at).abs() < 0.05 && ids(&s) == list && s.playing() == "song0");
    s.owner.command(Command::Next);
    assert!(s.run(0.5).iter().all(|v| *v == 0.) && !s.owner.state.playing && s.playing() == "song1");
    s.owner.command(Command::Previous);
    s.owner.command(Command::Seek(9.));
    drop(lent);
    assert!(s.run(0.3).iter().all(|v| *v == 0.) && !s.owner.state.playing);
    s.owner.command(Command::Play);
    let heard = s.run(0.5);
    assert!(s.owner.state.playing && level(&heard) > -50. && (s.owner.source_position() - 9.5).abs() < 0.1, "{} {}", level(&heard), s.owner.source_position());
}
