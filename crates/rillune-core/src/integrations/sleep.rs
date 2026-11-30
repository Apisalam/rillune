//! Riff's sleep timer: stop the music after a number of minutes, or when the song
//! that is on comes to its end. Riff cuts the sound when the time is up; Rillune
//! lowers it over the last ten seconds first, so nobody is woken by the silence.
//!
//! The timer is a plain state machine with the clock passed in. The app steps it
//! each time the audio owner publishes a change, which it does several times a
//! second while music plays and not at all while it is paused, so a timer that runs
//! out during a pause costs nothing until the app looks again.

use std::time::{Duration, Instant};

/// How long the sound takes to fade out before the pause.
pub const FADE: f64 = 10.;
/// The choices Riff's menu offers, in minutes.
pub const MINUTES: [u32; 4] = [15, 30, 45, 60];
/// What the "+5 minutes" button adds.
pub const EXTRA: u32 = 5;
/// The song counts as having run out when it was this close to its end the last time
/// it was seen. A crossfade hands over to the next song a few seconds early, and a
/// listener who skips a song in the middle has not reached the end of anything.
const NATURAL_END: f64 = FADE + 2.;
/// The pause comes this close to the end of the song, before the engine moves on.
const LAST_MOMENT: f64 = 0.35;

#[derive(Clone, Debug, PartialEq)]
enum Mode {
    Off,
    Until { ends: Instant, minutes: u32 },
    EndOfTrack { track: String, left: f64 },
    /// When the last song of the queue ends.
    EndOfQueue,
}

/// What the app should do with the sound after a step.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Step {
    /// The fraction of the listener's volume the sound should be at: 1 untouched,
    /// 0 silent.
    pub scale: f32,
    /// The timer has run out: pause, and put the volume back.
    pub pause: bool,
}

impl Step {
    const UNTOUCHED: Step = Step {
        scale: 1.,
        pause: false,
    };
    const DONE: Step = Step {
        scale: 0.,
        pause: true,
    };
}

#[derive(Clone, Debug, PartialEq)]
pub struct SleepTimer {
    mode: Mode,
    /// How long the sound takes to fade out, in seconds.
    fade: f64,
    /// The song that is on is the last of the queue.
    last: bool,
}

impl Default for SleepTimer {
    fn default() -> Self {
        Self { mode: Mode::Off, fade: FADE, last: false }
    }
}

impl SleepTimer {
    pub fn is_set(&self) -> bool {
        self.mode != Mode::Off
    }
    pub fn cancel(&mut self) {
        self.mode = Mode::Off;
    }
    pub fn set_minutes(&mut self, minutes: u32, now: Instant) {
        if minutes == 0 {
            self.cancel();
            return;
        }
        self.mode = Mode::Until {
            ends: now + Duration::from_secs(u64::from(minutes) * 60),
            minutes,
        };
    }
    /// Stop when the song that is on now ends.
    pub fn end_of_track(&mut self, track: &str) {
        self.mode = Mode::EndOfTrack {
            track: track.to_string(),
            left: f64::INFINITY,
        };
    }
    /// Stop when the queue has played.
    pub fn end_of_queue(&mut self) {
        self.mode = Mode::EndOfQueue;
    }
    pub fn at_end_of_queue(&self) -> bool {
        self.mode == Mode::EndOfQueue
    }
    pub fn set_fade(&mut self, seconds: f64) {
        self.fade = if seconds.is_finite() { seconds.clamp(1., 600.) } else { FADE };
    }
    /// Told with every step, for the end of the queue.
    pub fn is_last(&mut self, last: bool) {
        self.last = last;
    }
    /// Riff's "+5" stretches a running countdown and starts a five minute one
    /// otherwise, including over "end of track".
    pub fn add_five(&mut self, now: Instant) {
        match &mut self.mode {
            Mode::Until { ends, minutes } => {
                *ends += Duration::from_secs(u64::from(EXTRA) * 60);
                *minutes += EXTRA;
            }
            _ => self.set_minutes(EXTRA, now),
        }
    }
    /// The countdown's length as it was asked for, so the menu can mark it.
    pub fn minutes(&self) -> Option<u32> {
        match self.mode {
            Mode::Until { minutes, .. } => Some(minutes),
            _ => None,
        }
    }
    pub fn at_end_of_track(&self) -> bool {
        matches!(self.mode, Mode::EndOfTrack { .. })
    }
    pub fn remaining(&self, now: Instant) -> Option<Duration> {
        match self.mode {
            Mode::Until { ends, .. } => Some(ends.saturating_duration_since(now)),
            _ => None,
        }
    }
    /// The words the menu and the settings page show.
    pub fn label(&self, now: Instant) -> String {
        match &self.mode {
            Mode::Off => "Off".into(),
            Mode::EndOfTrack { .. } => "End of song".into(),
            Mode::EndOfQueue => "End of queue".into(),
            Mode::Until { ends, .. } => {
                let left = ends.saturating_duration_since(now).as_secs();
                format!("{}:{:02} left", left / 60, left % 60)
            }
        }
    }
    /// Look at the clock and the song. `track` is the id of the song that is on (empty
    /// when none), `position` and `duration` are in seconds, `duration` zero when the
    /// length is not known.
    pub fn step(&mut self, now: Instant, track: &str, position: f64, duration: f64) -> Step {
        let long = self.fade;
        match &mut self.mode {
            Mode::Off => Step::UNTOUCHED,
            Mode::EndOfQueue => {
                if !self.last {
                    return Step::UNTOUCHED;
                }
                self.end_of_track(track);
                self.step(now, track, position, duration)
            }
            Mode::Until { ends, .. } => {
                let left = ends.saturating_duration_since(now).as_secs_f64();
                if left <= 0. {
                    self.mode = Mode::Off;
                    return Step::DONE;
                }
                fade(left, long)
            }
            Mode::EndOfTrack {
                track: armed,
                left: seen,
            } => {
                if armed != track {
                    // Another song is on. If the last one was seen at its very end it
                    // ran out, which is what the timer was waiting for; if it was
                    // skipped, the timer waits for the end of this one instead.
                    if *seen <= NATURAL_END {
                        self.mode = Mode::Off;
                        return Step::DONE;
                    }
                    *armed = track.to_string();
                    *seen = f64::INFINITY;
                    return Step::UNTOUCHED;
                }
                if duration <= 0. {
                    return Step::UNTOUCHED;
                }
                let left = (duration - position).max(0.);
                *seen = left;
                if left <= LAST_MOMENT {
                    self.mode = Mode::Off;
                    return Step::DONE;
                }
                fade(left, long.min(duration / 2.))
            }
        }
    }
}

fn fade(left: f64, long: f64) -> Step {
    if left >= long {
        Step::UNTOUCHED
    } else {
        Step {
            scale: (left / long.max(0.01)).clamp(0., 1.) as f32,
            pause: false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(start: Instant, seconds: f64) -> Instant {
        start + Duration::from_secs_f64(seconds)
    }

    #[test]
    fn the_queues_end_is_the_end_of_its_last_song() {
        let start = Instant::now();
        let mut timer = SleepTimer::default();
        timer.set_fade(20.);
        timer.end_of_queue();
        timer.is_last(false);
        assert_eq!(timer.step(start, "a", 199.9, 200.), Step::UNTOUCHED);
        assert!(timer.at_end_of_queue());
        timer.is_last(true);
        assert_eq!(timer.step(start, "b", 100., 200.), Step::UNTOUCHED);
        assert_eq!(timer.step(start, "b", 190., 200.).scale, 0.5);
        assert_eq!(timer.step(start, "b", 199.9, 200.), Step::DONE);
        assert!(!timer.is_set());
    }

    #[test]
    fn a_countdown_leaves_the_sound_alone_until_the_last_ten_seconds() {
        let start = Instant::now();
        let mut timer = SleepTimer::default();
        timer.set_minutes(15, start);
        assert!(timer.is_set());
        assert_eq!(timer.minutes(), Some(15));
        assert_eq!(timer.step(at(start, 1.), "a", 1., 200.), Step::UNTOUCHED);
        assert_eq!(
            timer.step(at(start, 15. * 60. - 10.5), "a", 1., 200.),
            Step::UNTOUCHED
        );
        let halfway = timer.step(at(start, 15. * 60. - 5.), "a", 1., 200.);
        assert!(!halfway.pause);
        assert!((halfway.scale - 0.5).abs() < 0.01, "{halfway:?}");
        let nearly = timer.step(at(start, 15. * 60. - 1.), "a", 1., 200.);
        assert!(nearly.scale < 0.11 && !nearly.pause, "{nearly:?}");
    }

    #[test]
    fn a_countdown_that_runs_out_pauses_once_and_turns_itself_off() {
        let start = Instant::now();
        let mut timer = SleepTimer::default();
        timer.set_minutes(30, start);
        assert_eq!(timer.step(at(start, 30. * 60.), "a", 0., 0.), Step::DONE);
        assert!(!timer.is_set());
        assert_eq!(
            timer.step(at(start, 30. * 60. + 1.), "a", 0., 0.),
            Step::UNTOUCHED
        );
        assert_eq!(timer.label(at(start, 30. * 60. + 1.)), "Off");
    }

    #[test]
    fn plus_five_stretches_a_countdown_and_starts_one_otherwise() {
        let start = Instant::now();
        let mut timer = SleepTimer::default();
        timer.add_five(start);
        assert_eq!(timer.minutes(), Some(5));
        assert_eq!(timer.label(start), "5:00 left");
        timer.add_five(start);
        assert_eq!(timer.minutes(), Some(10));
        assert_eq!(timer.remaining(start), Some(Duration::from_secs(600)));
        // Over "end of track", the button starts a five minute countdown.
        timer.end_of_track("a");
        timer.add_five(start);
        assert_eq!(timer.minutes(), Some(5));
        // Stretching a timer that is already fading brings the sound back up.
        timer.set_minutes(15, start);
        let fading = timer.step(at(start, 15. * 60. - 4.), "a", 0., 0.);
        assert!(fading.scale < 0.5);
        timer.add_five(at(start, 15. * 60. - 4.));
        assert_eq!(
            timer.step(at(start, 15. * 60. - 3.), "a", 0., 0.),
            Step::UNTOUCHED
        );
    }

    #[test]
    fn end_of_track_fades_the_last_ten_seconds_and_pauses_at_the_end() {
        let start = Instant::now();
        let mut timer = SleepTimer::default();
        timer.end_of_track("song");
        assert!(timer.at_end_of_track());
        assert_eq!(timer.label(start), "End of song");
        assert_eq!(timer.step(start, "song", 100., 200.), Step::UNTOUCHED);
        let fading = timer.step(start, "song", 195., 200.);
        assert!((fading.scale - 0.5).abs() < 0.01 && !fading.pause);
        assert_eq!(timer.step(start, "song", 199.8, 200.), Step::DONE);
        assert!(!timer.is_set());
    }

    #[test]
    fn end_of_track_pauses_when_a_crossfade_hands_over_early() {
        let start = Instant::now();
        let mut timer = SleepTimer::default();
        timer.end_of_track("song");
        timer.step(start, "song", 197., 200.);
        // The engine moved to the next song three seconds before the end.
        assert_eq!(timer.step(start, "next", 0.1, 180.), Step::DONE);
    }

    #[test]
    fn end_of_track_follows_a_song_that_was_skipped() {
        let start = Instant::now();
        let mut timer = SleepTimer::default();
        timer.end_of_track("song");
        timer.step(start, "song", 30., 200.);
        // The listener skipped in the middle; the timer waits for the next song's end.
        assert_eq!(timer.step(start, "next", 0., 180.), Step::UNTOUCHED);
        assert!(timer.at_end_of_track());
        assert_eq!(timer.step(start, "next", 179.9, 180.), Step::DONE);
    }

    #[test]
    fn end_of_track_waits_on_a_song_of_unknown_length() {
        let start = Instant::now();
        let mut timer = SleepTimer::default();
        timer.end_of_track("stream");
        assert_eq!(timer.step(start, "stream", 5000., 0.), Step::UNTOUCHED);
        assert!(timer.is_set());
    }

    #[test]
    fn zero_minutes_and_cancel_both_turn_it_off() {
        let start = Instant::now();
        let mut timer = SleepTimer::default();
        timer.set_minutes(45, start);
        timer.set_minutes(0, start);
        assert!(!timer.is_set());
        timer.set_minutes(60, start);
        timer.cancel();
        assert!(!timer.is_set());
        assert_eq!(timer.remaining(start), None);
    }
}
