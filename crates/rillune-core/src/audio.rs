use crate::{
    devices::{Device, Elsewhere, Remote, Stage},
    dsp::{Clock, Effects, Fade, Parameters},
    mix::{
        Analysis, Around, Ask, Live, Notes, Transition, Turn,
        deck::{Bus, Deck, Part},
        plan::Why,
    },
    model::{Queue, Settings, Track},
    provider::{self, Ready, Tools},
    spectrum::Levels,
    work::Worker,
};
use anyhow::{Context, Result};
use rodio::{Decoder, DeviceSinkBuilder, MixerDeviceSink, Player, Source};
use std::{
    collections::HashMap,
    fs::File,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, mpsc},
    time::{Duration, Instant},
};

#[derive(Clone, Default)]
pub struct State {
    pub queue: Arc<Queue>,
    pub position: f32,
    pub duration: f32,
    pub playing: bool,
    pub loading: bool,
    pub status: String,
    pub revision: u64,
    pub crossfading: bool,
    pub device: String,
    /// The device on the network that plays instead of this computer.
    pub elsewhere: Option<Elsewhere>,
    /// Whether the output is held for Rillune alone, if that was asked for: how, or why not.
    pub exclusive: Option<std::result::Result<String, String>>,
    /// Automix: how this song goes over into the next, or is doing so.
    pub mix: Option<Arc<Live>>,
}
/// The messages the audio engine takes. One variant carries a whole list, which
/// makes it far larger than the rest; boxing it would put every command behind a
/// pointer to save a few dozen bytes on the hot path, and the engine takes one
/// command at a time.
#[allow(clippy::large_enum_variant)]
pub enum Command {
    Choose(Vec<Track>, usize),
    Select(usize),
    Play,
    Pause,
    Toggle,
    Stop,
    Next,
    Previous,
    Seek(f32),
    Volume(f32),
    Settings(Settings),
    Queue(Queue),
    /// Play on a device of the network, or here.
    PlayOn(Option<Box<Device>>),
    /// How loud that device is.
    VolumeThere(f32),
    /// Songs added to the end of whatever the queue is now, for autoplay, so a
    /// copy of the queue taken a moment ago never overwrites a skip.
    Append(Vec<Track>),
    /// What autoplay adds at the end. What has played goes.
    Continue(Vec<Track>),
    /// Smart Shuffle's picks, mixed into whatever songs are still to come now.
    Suggest(Vec<Track>),
    /// What the listener wants of the mix that comes or is on.
    Mix(Ask),
    /// The output is opened anew, where it was: the system had taken it away.
    Renew,
    /// The decks play now: this player pauses where it is, and stays paused for as long as
    /// they are open. It answers with the output and the volume the listener has chosen.
    Lend(std::sync::Weak<Lent>, mpsc::SyncSender<(String, f32)>),
    Snapshot(mpsc::SyncSender<State>),
    Shutdown,
}
/// Held by whoever plays instead of the engine: it goes on being quiet for as long.
pub struct Lent;
pub struct Engine {
    sender: mpsc::SyncSender<Command>,
    state: Arc<Mutex<State>>,
    pub updates: async_channel::Receiver<()>,
    thread: Option<std::thread::JoinHandle<()>>,
    levels: Arc<Mutex<Levels>>,
    notes: Arc<Notes>,
}
impl Engine {
    /// What is known of songs for mixing them, and the pairs set by hand.
    pub fn notes(&self) -> Arc<Notes> {
        self.notes.clone()
    }
    /// What the sound reaching the device looks like right now, for the bars that
    /// dance with it.
    pub fn levels(&self) -> Levels {
        self.levels.lock().map(|saved| *saved).unwrap_or_default()
    }
    /// The analyser's readings, shared, for a layer that draws them on its own.
    pub fn levels_handle(&self) -> Arc<Mutex<Levels>> {
        self.levels.clone()
    }
    pub fn new(settings: Settings, queue: Queue, cache: PathBuf) -> Self {
        crate::better::set(settings.best_copy);
        crate::better::prefer(crate::provider::current_source(&settings.music_source));
        let queue = Arc::new(queue);
        let (updated, updates) = async_channel::bounded(1);
        let (sender, receive) = mpsc::sync_channel(64);
        let state = Arc::new(Mutex::new(State {
            duration: queue.current().map_or(0., |t| t.duration as f32),
            position: queue.position,
            queue: queue.clone(),
            ..State::default()
        }));
        let shared = state.clone();
        let levels = Arc::new(Mutex::new(Levels::default()));
        let readout = levels.clone();
        let data = cache.parent().filter(|_| cache.ends_with("audio-cache"));
        let notes = Notes::open(data, cache.clone(), PathBuf::new());
        let known = notes.clone();
        let thread = std::thread::Builder::new()
            .name("rillune-audio-owner".into())
            .spawn(move || {
                // Beside the library, where a window keeps one.
                let log = cache.ends_with("audio-cache").then(|| cache.parent().map(crate::stats::log_path)).flatten();
                let mut listening = crate::stats::Listening::new(log);
                if let Some(data) = cache.parent().filter(|_| cache.ends_with("audio-cache")).map(Path::to_path_buf) {
                    let songs = settings.cache_mib;
                    let _ = std::thread::Builder::new().name("rillune-tidy".into()).spawn(move || crate::storage::tidy(&data, songs));
                }
                let mut owner = Owner::new(settings, queue, cache, levels);
                owner.know(known);
                loop {
                    let message = if owner.busy() {
                        receive.recv_timeout(Duration::from_millis(20))
                    } else if owner.remote.is_some() {
                        receive.recv_timeout(Duration::from_millis(200))
                    } else {
                        receive
                            .recv()
                            .map_err(|_| mpsc::RecvTimeoutError::Disconnected)
                    };
                    match message {
                        Ok(Command::Shutdown) | Err(mpsc::RecvTimeoutError::Disconnected) => break,
                        Ok(command) => owner.command(command),
                        Err(mpsc::RecvTimeoutError::Timeout) => {}
                    }
                    owner.poll();
                    let waits = owner.waiting.as_ref().is_some_and(|w| w.load(std::sync::atomic::Ordering::Acquire));
                    let sounds = owner.state.playing && !owner.state.loading && !waits;
                    listening.look(Instant::now(), owner.state.queue.current().map(|t| t.id.as_str()), sounds);
                    let mut view = shared
                        .lock()
                        .unwrap_or_else(|poisoned| poisoned.into_inner());
                    if owner.changed
                        || (owner.busy() && owner.published.elapsed() > Duration::from_millis(180))
                    {
                        owner.state.mix = owner.live();
                        owner.state.revision = view.revision + 1;
                        *view = owner.state.clone();
                        // Waiting for data looks like loading, and is not a new song.
                        view.loading |= owner.state.playing
                            && (owner.waiting.as_ref().is_some_and(|w| w.load(std::sync::atomic::Ordering::Acquire))
                                || owner.state.elsewhere.as_ref().is_some_and(|e| e.stage == Stage::Starting));
                        owner.changed = false;
                        owner.published = Instant::now();
                        let _ = updated.try_send(());
                    }
                }
                listening.keep(true);
                owner.stop();
                if let Some(remote) = owner.remote.take() {
                    remote.finish();
                }
            })
            .expect("create audio owner");
        Self {
            sender,
            state,
            updates,
            thread: Some(thread),
            levels: readout,
            notes,
        }
    }
    pub fn send(&self, command: Command) -> Result<()> {
        self.sender
            .try_send(command)
            .map_err(|_| anyhow::anyhow!("Player is busy. Try again."))
    }
    pub fn state(&self) -> State {
        self.state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone()
    }
    pub fn command_sender(&self) -> mpsc::SyncSender<Command> {
        self.sender.clone()
    }
    pub fn flush(&self) -> State {
        let (send, receive) = mpsc::sync_channel(1);
        if self.sender.send(Command::Snapshot(send)).is_ok() {
            receive
                .recv_timeout(Duration::from_secs(2))
                .unwrap_or_else(|_| self.state())
        } else {
            self.state()
        }
    }
}
impl Drop for Engine {
    fn drop(&mut self) {
        let _ = self.sender.send(Command::Shutdown);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}
type Prepared = Result<Vec<Ready>, String>;
/// A place in a song as it can be used, whatever a file or a caller says: not before its start,
/// not past its end where that is known, and a number.
fn place(at: f32, duration: f32) -> f32 {
    // As long as anything is; a Duration takes no infinite one.
    const LONGEST: f32 = 1e7;
    let end = if duration.is_finite() && duration > 0. { duration } else { LONGEST };
    if at.is_nan() { 0. } else { at.clamp(0., end.min(LONGEST)) }
}
/// Where the players are mixed: the shared device rodio opens, or a device Rillune
/// holds in exclusive mode.
enum Output {
    Shared(MixerDeviceSink),
    Exclusive(crate::exclusive::Exclusive),
    /// What a device on the network fetches.
    There(rodio::mixer::Mixer),
}
impl Output {
    fn mixer(&self) -> &rodio::mixer::Mixer {
        match self {
            Output::Shared(sink) => sink.mixer(),
            Output::Exclusive(e) => e.mixer(),
            Output::There(m) => m,
        }
    }
    /// How many channels are mixed there, and at what rate.
    fn shape(&self) -> Option<(rodio::ChannelCount, rodio::SampleRate)> {
        match self {
            Output::Shared(sink) => Some((sink.config().channel_count(), sink.config().sample_rate())),
            Output::Exclusive(e) => Some((std::num::NonZero::new(e.format.channels)?, std::num::NonZero::new(e.format.rate)?)),
            Output::There(_) => Some((std::num::NonZero::new(2)?, std::num::NonZero::new(48_000)?)),
        }
    }
}
struct Owner {
    state: State,
    settings: Settings,
    muted: bool,
    effects: Arc<Mutex<Parameters>>,
    /// Where the current song is, kept by its effects.
    clock: Clock,
    levels: Arc<Mutex<Levels>>,
    output: Option<Output>,
    /// Why the device would not open in exclusive mode, said beside its name.
    exclusive_refused: Option<String>,
    /// The shared output has gone, and when one last did.
    gone: Arc<std::sync::atomic::AtomicBool>,
    mended: Option<Instant>,
    /// A device on the network that plays, and since when the sound it has not played yet
    /// was all there is of a song.
    remote: Option<Remote>,
    over: Option<Instant>,
    player: Option<Player>,
    /// The song fading out, while the next fades in.
    outgoing: Option<Player>,
    fade: Fade,
    /// The next song, already behind this one in the same player.
    queued: Option<Queued>,
    cache: PathBuf,
    prepared: HashMap<String, Ready>,
    /// The song being made ready ahead of time, and when that was last asked for.
    preparing: Option<String>,
    asked: Option<Instant>,
    /// The song being opened follows by itself, and how many before it could not be played.
    by_itself: bool,
    failed: u32,
    loader: Worker<(Vec<Track>, bool, crate::source::Quality, Tools)>,
    results: mpsc::Receiver<(u64, Prepared)>,
    version: u64,
    published: Instant,
    changed: bool,
    pending_seek: Option<f32>,
    pending_pause: bool,
    stream_error: Option<Arc<Mutex<String>>>,
    /// Whether the song on is waiting for data, and what FFmpeg found out about it.
    waiting: Option<Arc<std::sync::atomic::AtomicBool>>,
    found: Option<Arc<Mutex<crate::pcm::Found>>>,
    tools: Tools,
    current_decode: Option<crate::pcm::DecoderTask>,
    outgoing_decode: Option<crate::pcm::DecoderTask>,
    /// Where songs that may be mixed come together, while Automix is on.
    bus: Option<Bus>,
    notes: Arc<Notes>,
    /// The part the current song has in a mix, and what it is made of.
    turn: Option<Turn>,
    shape: (u16, u32),
    file: Option<Heard>,
    /// How this song goes over into the next, and the next one, opened and waiting.
    planned: Option<Planned>,
    coming: Option<Coming>,
    /// Both are heard now.
    mixing: Option<Mixing>,
    /// Two songs that are not mixed this time: because the listener said so, or because it
    /// did not work out.
    apart: Option<(String, String, Why)>,
    /// The listener wants the next song now.
    hasten: bool,
    /// The current song is busy with coming in until here.
    settled: f32,
    /// The songs to come were put in an order for mixing: neighbours on a record are no more.
    ordered: bool,
    /// The decks, while they are open.
    lent: std::sync::Weak<Lent>,
}
/// The file a song is played from.
#[derive(Clone)]
struct Heard {
    path: PathBuf,
    progress: Option<Arc<crate::stream::Progress>>,
}
impl Heard {
    fn of(ready: &Ready) -> Option<Self> {
        (ready.stream.is_none() && !ready.progress.as_ref().is_some_and(|p| p.in_memory())).then(|| Self { path: ready.path.clone(), progress: ready.progress.clone() })
    }
    /// The file, once it is whole.
    fn whole(&self) -> Option<PathBuf> {
        match &self.progress {
            Some(p) => p.done().then(|| p.done_path.clone()),
            None => Some(self.path.clone()),
        }
    }
}
/// A plan, and what it was made for: made for something else, it is made again.
struct Planned {
    old: String,
    new: String,
    made_for: (u64, u32, bool, bool),
    at: Instant,
    plan: Option<(Transition, [Arc<Analysis>; 2])>,
}
struct Coming {
    song: Song,
    player: Player,
    plan: Transition,
    songs: [Arc<Analysis>; 2],
}
struct Mixing {
    old: Song,
    plan: Transition,
    songs: [Arc<Analysis>; 2],
}
/// What is done at the end of the current song.
#[derive(PartialEq)]
enum Way {
    /// What is done without Automix.
    Usual,
    /// Nothing: the mix takes care of it.
    Mix,
    /// The next song follows with nothing between.
    Join,
}
/// A song made ready to be heard.
struct Song {
    /// None: a song that is played as it is and never mixed.
    turn: Option<Turn>,
    channels: u16,
    file: Option<Heard>,
    track: Track,
    index: usize,
    duration: f32,
    rate: u32,
    clock: Clock,
    fade: Fade,
    started: Arc<std::sync::atomic::AtomicBool>,
    decode: Option<crate::pcm::DecoderTask>,
    error: Option<Arc<Mutex<String>>>,
    waiting: Option<Arc<std::sync::atomic::AtomicBool>>,
    found: Option<Arc<Mutex<crate::pcm::Found>>>,
}
type Queued = Song;
impl Owner {
    fn new(
        settings: Settings,
        queue: Arc<Queue>,
        cache: PathBuf,
        levels: Arc<Mutex<Levels>>,
    ) -> Self {
        let tools =
            Tools::discover(&settings.yt_dlp, &settings.ffmpeg).with_cookies(&settings.cookies);
        let output_tools = tools.clone();
        let dir = cache.clone();
        let (loader, results) = Worker::new(
            "rillune-preload",
            move |(tracks, offline, quality, tools): (Vec<Track>, bool, crate::source::Quality, Tools), ticket| {
                let mut out = Vec::new();
                let mut problem = None;
                for track in tracks {
                    if ticket.canceled() {
                        return Err("Canceled".into());
                    }
                    match provider::prepare(&tools, &track, &dir, offline, quality, &|| {
                        ticket.canceled()
                    }) {
                        Ok(mut ready) => {
                            if track.is_local() {
                                ready.track = track;
                            }
                            out.push(ready);
                        }
                        // One that cannot be had does not cost the one behind it.
                        Err(e) => problem = Some(e.to_string()),
                    }
                }
                match problem {
                    Some(e) if out.is_empty() => Err(e),
                    _ => Ok(out),
                }
            },
        );
        Self {
            muted: muted(),
            state: State {
                duration: queue.current().map_or(0., |t| t.duration as f32),
                position: queue.position,
                queue,
                ..State::default()
            },
            effects: Arc::new(Mutex::new(Parameters::from(&settings))),
            clock: Clock::default(),
            levels: Arc::clone(&levels),
            settings,
            output: None,
            player: None,
            outgoing: None,
            fade: Fade::default(),
            queued: None,
            cache,
            prepared: HashMap::new(),
            preparing: None,
            asked: None,
            by_itself: false,
            failed: 0,
            loader,
            results,
            version: 0,
            published: Instant::now(),
            changed: true,
            pending_seek: None,
            pending_pause: false,
            stream_error: None,
            waiting: None,
            found: None,
            exclusive_refused: None,
            gone: Arc::default(),
            mended: None,
            remote: None,
            over: None,
            tools: output_tools,
            current_decode: None,
            outgoing_decode: None,
            bus: None,
            notes: Notes::open(None, PathBuf::new(), PathBuf::new()),
            turn: None,
            shape: (2, 44_100),
            file: None,
            planned: None,
            coming: None,
            mixing: None,
            apart: None,
            hasten: false,
            settled: 0.,
            ordered: false,
            lent: std::sync::Weak::new(),
        }
    }
    fn know(&mut self, notes: Arc<Notes>) {
        notes.set_ffmpeg(&self.tools.ffmpeg);
        self.notes = notes;
    }
    fn busy(&self) -> bool {
        self.state.playing || self.state.loading
    }
    /// The loudness the slider asks for. Ears hear loudness on a log scale, so a
    /// slider that set the gain directly was already loud a few steps from the left.
    /// A curve a little below a cube puts half way at about -15 dB.
    fn gain(&self) -> f32 {
        // A device has a volume of its own, and gets the sound as loud as it is.
        if self.remote.is_some() { 1. } else if self.muted { 0. } else { curve(self.settings.volume) }
    }
    fn speed(&self) -> f32 {
        // Pitch is the shifter's business (dsp::Shifter), so the playback rate is
        // the speed alone.
        self.settings.speed.clamp(0.4, 2.5)
    }
    fn source_position(&self) -> f32 {
        self.player.as_ref().map_or(self.state.queue.position, |_| match &self.remote {
            // What is made is heard a little later there.
            Some(r) => {
                let since = self.over.map_or(0., |at| at.elapsed().as_secs_f32());
                (self.clock.seconds() - (r.behind() - since).max(0.) * self.speed()).max(0.)
            }
            None => self.clock.seconds(),
        })
    }
    /// The device comes for what is in the player now.
    fn start_there(&self) {
        if let (Some(r), Some(t)) = (&self.remote, self.state.queue.current()) {
            let cover = t.cover.clone().filter(|c| c.is_file()).or_else(|| crate::library::kept_thumbnail(t, &crate::store::data_dir().join("covers")));
            r.start(&t.title, &t.artist, cover);
        }
    }
    fn hush_there(&mut self) {
        self.over = None;
        if let Some(r) = &self.remote {
            r.hush();
        }
    }
    /// Move the player to a place in its song. A device's sound runs while this is done.
    /// This computer's output is not waited for, as rodio's seek would: one that has not
    /// begun to take sound would keep the engine from everything else. The song moves
    /// there as the output next takes its sound.
    fn seek_player(&self, to: f32) -> Result<()> {
        let Some(p) = &self.player else { return Ok(()) };
        let to = place(to, 0.);
        match &self.remote {
            Some(r) => Ok(r.running(|| p.try_seek(Duration::from_secs_f32(to)))?),
            None => {
                self.clock.move_to(f64::from(to));
                Ok(())
            }
        }
    }
    /// The output, opened if it is not. In exclusive mode a song at another sample
    /// rate reopens the device at that rate, so it plays at its own; a crossfade
    /// across two rates is let go for it.
    fn output(&mut self, rate: u32) -> Result<()> {
        if let Some(r) = &self.remote {
            if !matches!(self.output, Some(Output::There(_))) || !r.going() {
                self.outgoing.take();
                self.outgoing_decode.take();
                r.fresh(rate);
                self.output = Some(Output::There(r.mixer()));
            }
            self.state.device = r.device.name.clone();
            return Ok(());
        }
        if let Some(Output::Exclusive(e)) = &self.output
            && (e.failed() || (rate > 0 && e.format.rate != rate))
        {
            self.outgoing.take();
            self.outgoing_decode.take();
            self.bus = None;
            self.output = None;
        }
        if self.output.is_none() {
            self.state.exclusive = None;
        }
        if self.output.is_none() && self.settings.exclusive {
            match crate::exclusive::open(&self.settings.device, rate) {
                Ok(e) => {
                    let name = if self.settings.device.is_empty() { "System default" } else { &self.settings.device };
                    self.state.device = format!("{name} ({})", e.format.describe());
                    self.state.exclusive = Some(Ok(e.format.words()));
                    self.output = Some(Output::Exclusive(e));
                    return Ok(());
                }
                // A device that will not be held alone still plays, shared, and says why.
                Err(e) => self.exclusive_refused = Some(e.to_string()),
            }
        }
        if self.output.is_none() {
            let (device, name) = find(&self.settings.device)?;
            self.state.device = name;
            if self.settings.exclusive
                && let Some(why) = self.exclusive_refused.take()
            {
                self.state.device = format!("{} (shared: {why})", self.state.device);
                self.state.exclusive = Some(Err(why));
            }
            self.gone = Arc::default();
            self.output = Some(Output::Shared(shared(device, &self.state.device, self.gone.clone())?));
        }
        Ok(())
    }
    fn quality(&self) -> crate::source::Quality {
        crate::source::Quality::from_setting(&self.settings.quality)
    }
    /// The decoder for a recording that is still arriving: the native decoders read
    /// the growing file through a thread of their own, so the device never waits.
    fn streamed(ready: &Ready) -> Result<Option<crate::stream::Buffered>> {
        // A song held in memory is always read from there: it has no file to fall back on.
        let Some(progress) = ready.progress.clone().filter(|p| !p.done() || p.in_memory()) else {
            return Ok(None);
        };
        // FLAC is read as it arrives; other kinds held in memory want their whole length first.
        let flac = ready.mime.contains("flac");
        if progress.in_memory() && progress.total().is_none() && !flac {
            progress.wait_for(u64::MAX, Duration::from_secs(120), || false)?;
        }
        let reader = crate::stream::Growing::open(progress.clone())?;
        // MP4 in pieces is read straight through: told it may seek, the decoder reads it twice.
        let pieces = progress.in_memory() && ready.mime.contains("mp4");
        let mut builder = Decoder::builder()
            .with_data(reader)
            .with_seekable(!pieces)
            .with_gapless(true);
        // The decoder wants to know where the end is before it begins, where it can be known.
        match progress.total() {
            Some(total) => builder = builder.with_byte_len(total),
            None if flac && progress.in_memory() => {}
            None => anyhow::bail!("how long it is, is not known yet"),
        }
        let mime = ready.mime.to_ascii_lowercase();
        if mime.contains("mp4") {
            builder = builder.with_hint("m4a").with_mime_type("audio/mp4");
        } else if mime.contains("flac") {
            builder = builder.with_hint("flac").with_mime_type("audio/flac");
        } else if mime.contains("mpeg") {
            builder = builder.with_hint("mp3").with_mime_type("audio/mpeg");
        }
        // A decoder that gives up in a panic must not take the player with it.
        let decoder = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| builder.build()))
            .map_err(|_| anyhow::anyhow!("The recording could not be read as it arrived."))?
            .map_err(|e| anyhow::anyhow!("The recording could not be read as it arrived: {e}"))?;
        Ok(Some(crate::stream::Buffered::new(
            decoder,
            ready.track.duration,
        )?))
    }
    /// The decoder of a song and everything that goes with it, not heard yet.
    fn build(&mut self, ready: Ready, index: usize) -> Result<(Song, Box<dyn Source<Item = f32> + Send>)> {
        // Every song that sounds comes by here. Nothing of TIDAL's goes to another device: not
        // by what the song says it is, nor by being held in memory, as only TIDAL's are.
        let theirs = crate::source::tidal::is_tidal(&ready.track) || ready.progress.as_ref().is_some_and(|p| p.in_memory());
        anyhow::ensure!(self.remote.is_none() || !theirs, crate::source::tidal::HERE_ONLY);
        crate::source::tidal_kept::before_playing(&ready.track)?;
        let track = ready.track.clone();
        let streamed = match Self::streamed(&ready) {
            Ok(s) => s,
            // Held in memory only: there is no file to wait for.
            Err(e) if ready.progress.as_ref().is_some_and(|p| p.in_memory()) => return Err(e),
            // The partial file could not be read as it arrives; the finished file
            // can, once the download is done, so wait for it rather than giving up.
            Err(_) => {
                if let Some(p) = &ready.progress {
                    p.wait_for(u64::MAX, Duration::from_secs(60), || false)?;
                }
                None
            }
        };
        let path = match &ready.progress {
            Some(p) if streamed.is_none() && p.done() => p.done_path.clone(),
            _ => ready.path.clone(),
        };
        let mut song = Song {
            turn: (!theirs && self.remote.is_none()).then(Turn::default),
            channels: 2,
            file: Heard::of(&ready),
            index,
            duration: 0.,
            rate: 0,
            // Each song keeps its own clock: in a crossfade the old one is still running.
            clock: Clock::default(),
            fade: Fade::default(),
            started: Arc::default(),
            decode: None,
            error: None,
            waiting: None,
            found: None,
            track: track.clone(),
        };
        let ffmpeg = |song: &mut Song, input: crate::pcm::Input| -> Result<Box<dyn Source<Item = f32> + Send>> {
            let (pcm, task) = crate::pcm::Pcm::new(&self.tools.ffmpeg, input, track.duration, track.sample_rate, song.clock.clone())?;
            song.decode = Some(task);
            song.error = Some(pcm.error());
            song.waiting = Some(pcm.waiting());
            song.found = Some(pcm.found());
            Ok(Box::new(pcm))
        };
        let decoder: Box<dyn Source<Item = f32> + Send> = if let Some((stream, renew)) = ready.stream.clone() {
            ffmpeg(&mut song, crate::pcm::Input::Stream(stream, renew))?
        } else if let Some(s) = streamed {
            song.error = Some(s.error());
            Box::new(s.with_clock(song.clock.clone()))
        } else {
            let file = File::open(&path)?;
            match std::panic::catch_unwind(|| Decoder::try_from(file)) {
                Ok(Ok(decoder)) => Box::new(decoder),
                _ => ffmpeg(&mut song, crate::pcm::Input::File(path.clone()))?,
            }
        };
        song.duration = decoder.total_duration().map(|d| d.as_secs_f32()).unwrap_or(track.duration as f32);
        song.rate = decoder.sample_rate().get();
        song.channels = decoder.channels().get();
        // TIDAL's songs, and those that go to another device, have no deck at all.
        let source: Box<dyn Source<Item = f32> + Send> = match song.turn.clone() {
            Some(turn) => Box::new(self.shaped(Deck::new(decoder, song.clock.clone(), turn.clone()), &song).with_turn(turn)),
            None => Box::new(self.shaped(decoder, &song)),
        };
        Ok((song, source))
    }
    fn shaped<S: Source<Item = f32>>(&self, source: S, song: &Song) -> Effects<S> {
        Effects::new(source, self.effects.clone(), self.levels.clone())
            .with_clock(song.clock.clone())
            .with_fade(song.fade.clone())
            .with_start(song.started.clone())
    }
    fn forget_played(&mut self) {
        let gone = Arc::make_mut(&mut self.state.queue).drop_played();
        if let Some(next) = &mut self.queued {
            next.index = next.index.saturating_sub(gone);
        }
    }
    /// This song is the one being heard from now on.
    fn become_current(&mut self, song: Song) {
        self.clock = song.clock;
        self.fade = song.fade;
        self.current_decode = song.decode;
        self.stream_error = song.error;
        self.waiting = song.waiting;
        self.found = song.found;
        (self.turn, self.shape, self.file) = (song.turn, (song.channels, song.rate), song.file);
        self.planned = None;
        self.settled = 0.;
        self.state.duration = song.duration;
        self.state.loading = false;
        if self.failed == 0 {
            self.state.status.clear();
        }
        self.failed = 0;
        self.by_itself = false;
        // The address was for playing, and goes no further than this.
        let track = Track { stream: None, ..song.track };
        if let Some(slot) = Arc::make_mut(&mut self.state.queue).tracks.get_mut(song.index) {
            *slot = track;
        }
        // The song that goes may be asked to stay.
        if self.mixing.is_none() {
            self.forget_played();
        }
    }
    /// Play a song. `fade` is how long it takes to come in, if it does not start at once.
    fn open(&mut self, ready: Ready, fade: f32) -> Result<()> {
        let index = self.state.queue.current.unwrap_or_default();
        let (song, mut source) = self.build(ready, index)?;
        let seek = place(self.pending_seek.take().unwrap_or_default(), song.duration);
        // The song is moved to its place before the player has it: a player moves only as
        // the output takes its sound, and one that has not begun to would be waited for.
        if seek > 0. {
            source.try_seek(Duration::from_secs_f32(seek))?;
        }
        self.output(song.rate)?;
        let sink = self.output.as_ref().ok_or_else(|| {
            anyhow::anyhow!("Audio output is unavailable. Choose an available device in Settings.")
        })?;
        let mixed = self.settings.automix && self.remote.is_none() && song.turn.is_some();
        if mixed && self.bus.is_none() {
            self.bus = sink.shape().map(|(channels, rate)| Bus::new(sink.mixer(), channels, rate));
        } else if !mixed && fade <= 0. {
            self.bus = None;
        }
        let player = Player::connect_new(match &self.bus {
            Some(bus) if mixed => bus.mixer(),
            _ => sink.mixer(),
        });
        player.set_volume(self.gain());
        if self.lent.strong_count() > 0 {
            // The decks are open: it is made ready and not heard.
            self.pending_pause = true;
            player.pause();
        }
        if fade > 0. {
            song.fade.come_in(fade);
        }
        player.append(source);
        let paused = std::mem::take(&mut self.pending_pause);
        if let Some(bus) = &self.bus {
            bus.pause(paused);
        }
        self.player = Some(player);
        if paused && let Some(p) = &self.player {
            p.pause();
        }
        self.over = None;
        self.queued = None;
        self.become_current(song);
        self.state.position = seek;
        self.state.playing = !paused;
        if !paused && self.remote.as_ref().is_some_and(|r| !r.started()) {
            self.start_there();
        }
        Ok(())
    }
    /// A song of the queue, when it is ready to be opened.
    fn ready(&self, i: usize) -> Option<Ready> {
        let t = self.state.queue.tracks.get(i)?;
        if t.is_local() {
            return Path::new(&t.location).is_file().then(|| Ready::file(t.clone(), PathBuf::from(&t.location)));
        }
        self.prepared.get(&t.id).filter(|r| !r.spent()).cloned()
    }
    /// The song that follows this one, which is this one again when it repeats.
    fn next_ready(&mut self) -> Option<(usize, Ready)> {
        let i = self.state.queue.next(true)?;
        Some((i, self.ready(i)?))
    }
    /// Fade into the next song. Both play until this one has gone.
    fn cross_into(&mut self, i: usize, ready: Ready, seconds: f32) -> bool {
        self.let_go();
        self.mixing = None;
        let (outgoing, decode, fade) = (self.player.take(), self.current_decode.take(), self.fade.clone());
        let (clock, error, waiting, found) = (self.clock.clone(), self.stream_error.take(), self.waiting.take(), self.found.take());
        let (old, duration) = (self.state.queue.current, self.state.duration);
        Arc::make_mut(&mut self.state.queue).current = Some(i);
        self.changed = true;
        match self.open(ready, seconds) {
            Ok(()) => {
                fade.go_out(seconds);
                self.outgoing = outgoing;
                self.outgoing_decode = decode;
                self.preload();
                true
            }
            Err(_) => {
                (self.player, self.current_decode, self.fade) = (outgoing, decode, fade);
                (self.clock, self.stream_error, self.waiting, self.found) = (clock, error, waiting, found);
                Arc::make_mut(&mut self.state.queue).current = old;
                self.state.duration = duration;
                false
            }
        }
    }
    /// Put the next song behind this one, so it begins with the very next sample.
    fn append(&mut self, i: usize, ready: Ready) {
        let Ok((song, source)) = self.build(ready, i) else { return };
        // A device that is held at one rate has to be opened again for another.
        if matches!(&self.output, Some(Output::Exclusive(e)) if e.format.rate != song.rate) {
            return;
        }
        if Some(i) == self.state.queue.current {
            // The same song behind itself would be told apart from this one by nothing.
            return;
        }
        if let Some(player) = &self.player {
            player.append(source);
            self.queued = Some(song);
        }
    }
    /// What was planned for the end of this song is planned anew, and a song that waits to
    /// come in goes.
    fn let_go(&mut self) {
        self.planned = None;
        if let Some(c) = self.coming.take() {
            if let Some(turn) = &c.song.turn {
                turn.call_off();
            }
            if let Some(bus) = &self.bus {
                bus.guard(false);
            }
        }
    }
    /// Everything of the kind goes: another song is chosen, or none.
    fn no_mix(&mut self) {
        self.let_go();
        self.mixing = None;
        self.apart = None;
        (self.hasten, self.settled) = (false, 0.);
    }
    /// All that sounds stops, or goes on, at one and the same sample.
    fn hold(&self, on: bool) {
        let all = [&self.player, &self.outgoing].into_iter().flatten();
        if on {
            if let Some(bus) = &self.bus {
                bus.pause(true);
            }
            all.for_each(Player::pause);
        } else {
            all.for_each(Player::play);
            if let Some(bus) = &self.bus {
                bus.pause(false);
            }
        }
    }
    /// The current song, with everything that goes with it, to be put aside.
    fn put_aside(&mut self) -> Option<Song> {
        let index = self.state.queue.current?;
        Some(Song {
            track: self.state.queue.tracks.get(index)?.clone(),
            index,
            duration: self.state.duration,
            rate: self.shape.1,
            channels: self.shape.0,
            clock: self.clock.clone(),
            fade: self.fade.clone(),
            started: Arc::default(),
            decode: self.current_decode.take(),
            error: self.stream_error.take(),
            waiting: self.waiting.take(),
            found: self.found.take(),
            turn: self.turn.take(),
            file: self.file.take(),
        })
    }
    /// The old song let the new one in: that is the current one from now on.
    fn hand_over(&mut self) {
        let Some(c) = self.coming.take() else { return };
        let still = self.state.queue.next(true) == Some(c.song.index) && self.state.queue.tracks.get(c.song.index).is_some_and(|t| t.id == c.song.track.id);
        let old = if still { self.put_aside() } else { None };
        let Some(old) = old else {
            // The queue was changed in the last moment: the old song stays.
            if let Some(turn) = &c.song.turn {
                turn.stay();
            }
            self.outgoing = Some(c.player);
            self.outgoing_decode = c.song.decode;
            self.planned = None;
            return;
        };
        Arc::make_mut(&mut self.state.queue).current = Some(c.song.index);
        self.outgoing = self.player.replace(c.player);
        self.mixing = Some(Mixing { old, plan: c.plan, songs: c.songs });
        self.become_current(c.song);
        self.settled = c.plan.enter + c.plan.seconds * c.plan.new_rate + c.plan.ease + 0.5;
        self.state.position = self.clock.seconds();
        (self.apart, self.hasten) = (None, false);
        self.preload();
        self.changed = true;
    }
    /// While both are heard: the old song stays, and is played to its end.
    fn stay(&mut self) {
        let Some(m) = &self.mixing else { return };
        let done = (self.clock.seconds() - m.plan.enter) / (m.plan.seconds * m.plan.new_rate).max(0.01);
        let near = self.state.queue.current.unwrap_or_default();
        let place = (0..self.state.queue.tracks.len()).filter(|i| self.state.queue.tracks[*i].id == m.old.track.id).min_by_key(|i| i.abs_diff(near));
        // Gone already, there is nothing left of it to stay.
        let (Some(place), true) = (place, done < 0.96 && self.outgoing.as_ref().is_some_and(|p| !p.empty())) else { return };
        let Some(mut m) = self.mixing.take() else { return };
        if let Some(turn) = &self.turn {
            turn.stay();
        }
        let new = self.put_aside();
        std::mem::swap(&mut self.player, &mut self.outgoing);
        m.old.index = place;
        Arc::make_mut(&mut self.state.queue).current = Some(place);
        self.apart = new.as_ref().map(|n| (m.old.track.id.clone(), n.track.id.clone(), Why::Asked));
        self.outgoing_decode = new.and_then(|n| n.decode);
        self.become_current(m.old);
        self.state.position = self.clock.seconds();
        self.preload();
    }
    fn ask(&mut self, ask: Ask) {
        match ask {
            Ask::Now if self.mixing.is_some() => self.ask(Ask::SkipAhead),
            Ask::Now => {
                if !self.state.playing {
                    self.command(Command::Play);
                }
                // One that is about to begin begins.
                let soon = self.coming.as_ref().is_some_and(|c| (c.plan.leave - self.state.position) / self.speed() < 4.);
                if !soon {
                    self.let_go();
                    (self.apart, self.hasten) = (None, true);
                }
            }
            Ask::NotThisTime => {
                if let Some(next) = self.state.queue.next(true).and_then(|i| self.state.queue.tracks.get(i)).map(|t| t.id.clone())
                    && let Some(now) = self.state.queue.current().map(|t| t.id.clone())
                {
                    self.let_go();
                    (self.apart, self.hasten) = (Some((now, next, Why::Asked)), false);
                }
            }
            Ask::Stay => self.stay(),
            Ask::SkipAhead => {
                if self.mixing.is_some() && let Some(turn) = &self.turn {
                    turn.hurry();
                }
            }
            Ask::Order => {
                let from = self.state.queue.current.unwrap_or(0);
                if from + 2 < self.state.queue.tracks.len() {
                    let rest = self.state.queue.tracks[from..].to_vec();
                    self.notes.learn(&rest);
                    let order = crate::mix::live::order(&self.notes, &rest);
                    let queue = Arc::make_mut(&mut self.state.queue);
                    for (slot, i) in queue.tracks[from..].iter_mut().zip(order) {
                        *slot = rest[i].clone();
                    }
                    self.ordered = true;
                    self.let_go();
                    self.preload();
                }
            }
        }
    }
    /// How this song goes over into the one at `i`, as far as both are known.
    fn plan(&mut self, i: usize, ready: &Ready) -> Option<(Transition, [Arc<Analysis>; 2])> {
        let (now, next) = (self.state.queue.current()?, self.state.queue.tracks.get(i)?);
        let (one, two) = (self.file.as_ref()?.whole(), Heard::of(ready)?.whole());
        let known = |t: &Track, path: Option<PathBuf>| {
            let path = path?;
            let found = self.notes.of(&t.id, &path);
            if found.is_none() {
                self.notes.listen(t, &path);
            }
            found
        };
        let (a, b) = (known(now, one), known(next, two));
        let (a, b) = (a?, b?);
        let speed = self.speed();
        let around = Around {
            record: !self.ordered && !self.state.queue.shuffle && crate::mix::live::one_record(now, next),
            // Opening the next song and winding it to its place takes a moment.
            from: (self.state.position + if self.hasten { 2.2 } else { 0.4 } * speed).max(self.settled),
            fade: self.settings.crossfade * speed,
            even: self.settings.normalize,
            now: self.hasten,
        };
        let plan = match &self.apart {
            Some((x, y, why)) if *x == now.id && *y == next.id => Transition::join(*why),
            // Asked for now it is not what was set for the end.
            _ if self.hasten => crate::mix::plan(&a, &b, &around),
            _ => self.notes.meet((&now.id, &a), (&next.id, &b), &around),
        };
        Some((plan, [a, b]))
    }
    /// Open the next song, have it wait at its place, and tell this one when to let it in.
    fn arm(&mut self, i: usize, ready: Ready, plan: Transition, songs: [Arc<Analysis>; 2]) -> std::result::Result<(), Why> {
        let (mut song, mut source) = self.build(ready, i).map_err(|_| Why::NoTime)?;
        if matches!(&self.output, Some(Output::Exclusive(e)) if e.format.rate != song.rate) {
            return Err(Why::Held);
        }
        let (Some(turn), Some(old), Some(output)) = (song.turn.clone(), self.turn.clone(), &self.output) else { return Err(Why::NoTime) };
        if self.bus.is_none() {
            self.bus = output.shape().map(|(channels, rate)| Bus::new(output.mixer(), channels, rate));
        }
        let Some(bus) = &self.bus else { return Err(Why::NoTime) };
        // Far into a song it is moved there; the last bit is always counted out.
        if plan.enter > 4. {
            source.try_seek(Duration::from_secs_f32(place(plan.enter - 2., song.duration))).map_err(|_| Why::NoTime)?;
        }
        turn.give(Part::enter(plan, song.channels, song.rate));
        let player = Player::connect_new(bus.mixer());
        player.set_volume(self.gain());
        player.append(source);
        bus.guard(true);
        old.give(Part::leave(plan, turn, self.shape.0, self.shape.1));
        song.index = i;
        self.coming = Some(Coming { song, player, plan, songs });
        Ok(())
    }
    /// Look after the mix that comes or is on. What is to be done at the end of this song.
    fn mix(&mut self) -> Way {
        if let Some(turn) = self.coming.as_ref().and_then(|c| c.song.turn.clone()) {
            if turn.fired() {
                self.hand_over();
                return Way::Mix;
            }
            if turn.missed() {
                self.let_go();
                self.apart = self.pair().map(|(a, b)| (a, b, Why::NoTime));
                return Way::Usual;
            }
        }
        if !self.settings.automix || self.remote.is_some() || self.turn.is_none() || self.player.is_none() || self.state.duration <= 0. {
            if self.hasten {
                self.hasten = false;
                self.command(Command::Next);
                return Way::Mix;
            }
            if self.coming.is_some() || self.planned.is_some() {
                self.let_go();
            }
            return Way::Usual;
        }
        if !self.state.playing || self.queued.is_some() || self.outgoing.is_some() {
            return Way::Mix;
        }
        let next = self.state.queue.next(true).filter(|i| self.pair().is_some_and(|(a, b)| a != b) && self.state.queue.tracks.get(*i).is_some_and(crate::mix::keep::may));
        // Whether its file is there is asked of the disk, so not at every look.
        let sure = self.coming.is_some() || self.planned.as_ref().is_some_and(|p| p.at.elapsed() < Duration::from_millis(400) && !self.hasten);
        if sure && let Some(i) = next && let Some((old, new)) = self.pair() {
            if let Some(c) = &mut self.coming && c.song.track.id == new {
                c.song.index = i;
                return Way::Mix;
            }
            if let Some(p) = self.planned.as_ref().filter(|p| p.old == old && p.new == new && p.made_for == self.made_for()) {
                match &p.plan {
                    None => return Way::Usual,
                    Some((plan, _)) if plan.join => return Way::Join,
                    // Far off yet.
                    Some((plan, _)) if (plan.begins() - self.state.position) / self.speed() > 6. => return Way::Mix,
                    _ => {}
                }
            }
        }
        let ready = next.and_then(|i| self.ready(i).map(|r| (i, r)));
        let (Some((i, ready)), Some((old, new))) = (ready, self.pair()) else {
            self.let_go();
            if std::mem::take(&mut self.hasten) {
                self.command(Command::Next);
                return Way::Mix;
            }
            return Way::Usual;
        };
        if let Some(c) = &mut self.coming {
            if c.song.track.id == new {
                c.song.index = i;
                return Way::Mix;
            }
            self.let_go();
        }
        let made_for = self.made_for();
        let good = self.planned.as_ref().is_some_and(|p| p.old == old && p.new == new && p.made_for == made_for && (p.plan.is_some() || p.at.elapsed() < Duration::from_millis(400)));
        if !good {
            let plan = self.plan(i, &ready);
            self.planned = Some(Planned { old: old.clone(), new: new.clone(), made_for, at: Instant::now(), plan });
            self.changed = true;
        } else if let Some(p) = &mut self.planned {
            p.at = if p.plan.is_some() { Instant::now() } else { p.at };
        }
        let Some((plan, songs)) = self.planned.as_ref().and_then(|p| p.plan.clone()) else {
            if std::mem::take(&mut self.hasten) {
                // Nothing is known of one of them: the next song comes in as it always does.
                self.command(Command::Next);
                return Way::Mix;
            }
            return Way::Usual;
        };
        if plan.join {
            // Not to be fitted in, the listener still wants the next song now.
            if std::mem::take(&mut self.hasten) {
                self.command(Command::Next);
                return Way::Mix;
            }
            return Way::Join;
        }
        let left = (plan.begins() - self.state.position) / self.speed();
        if left < 0.15 {
            // Too late for this one: another that begins later, or none.
            self.planned = None;
        } else if left < 6. {
            if let Err(why) = self.arm(i, ready, plan, songs) {
                self.apart = Some((old, new, why));
                self.planned = None;
            }
        }
        Way::Mix
    }
    fn made_for(&self) -> (u64, u32, bool, bool) {
        (self.notes.version(), self.settings.crossfade.to_bits(), self.settings.normalize, self.hasten)
    }
    /// The song that plays and the one that follows, by id.
    fn pair(&self) -> Option<(String, String)> {
        let next = self.state.queue.next(true)?;
        Some((self.state.queue.current()?.id.clone(), self.state.queue.tracks.get(next)?.id.clone()))
    }
    /// What a window shows of it.
    fn live(&self) -> Option<Arc<Live>> {
        let speed = self.speed();
        if let Some(m) = &self.mixing {
            let at = self.clock.seconds();
            let done = ((at - m.plan.enter) / (m.plan.seconds * m.plan.new_rate).max(0.01)).clamp(0., 1.);
            return Some(Arc::new(Live {
                old: m.old.track.clone(),
                new: self.state.queue.current()?.clone(),
                words: m.plan.words(),
                running: true,
                starts_in: 0.,
                done,
                beats_left: (f32::from(m.plan.beats) * (1. - done)).ceil() as u16,
                old_at: m.old.clock.seconds(),
                new_at: at,
                songs: m.songs.clone(),
                plan: m.plan,
            }));
        }
        let (plan, songs) = match (&self.coming, self.planned.as_ref().and_then(|p| p.plan.as_ref())) {
            (Some(c), _) => (c.plan, &c.songs),
            (None, Some((plan, songs))) => (*plan, songs),
            _ => return None,
        };
        let until = if plan.join { self.state.duration } else { plan.leave };
        Some(Arc::new(Live {
            old: self.state.queue.current()?.clone(),
            new: self.state.queue.tracks.get(self.state.queue.next(true)?)?.clone(),
            words: plan.words(),
            running: false,
            starts_in: ((until - self.state.position) / speed).max(0.),
            done: 0.,
            beats_left: plan.beats,
            old_at: self.state.position,
            new_at: plan.enter,
            songs: songs.clone(),
            plan,
        }))
    }
    fn select(&mut self, i: usize) {
        self.select_at(i, 0.);
    }
    /// Begin a song at a place in it.
    fn select_at(&mut self, i: usize, at: f32) {
        if i >= self.state.queue.tracks.len() {
            return;
        }
        // Picked while another plays, the song that is ready comes in under it, in a
        // shorter fade: whoever presses a button wants to hear what it did.
        self.no_mix();
        let fade = self.settings.crossfade.min(1.5);
        if fade > 0.
            && at <= 0.
            && self.state.playing
            && !self.by_itself
            && self.queued.is_none()
            && self.pending_seek.is_none()
            && self.remote.is_none()
            && self.player.as_ref().is_some_and(|p| !p.empty())
            && let Some(ready) = self.ready(i)
        {
            Arc::make_mut(&mut self.state.queue).position = 0.;
            self.state.status.clear();
            if self.cross_into(i, ready, fade) {
                self.failed = 0;
                return;
            }
        }
        self.loader.cancel();
        self.preparing = None;
        // Whoever picks a song does not want to hear the rest of what is on its way to a
        // device; a song that follows by itself comes behind it.
        if !self.by_itself {
            self.hush_there();
        }
        self.player.take();
        self.outgoing.take();
        self.queued.take();
        self.current_decode.take();
        self.outgoing_decode.take();
        Arc::make_mut(&mut self.state.queue).current = Some(i);
        Arc::make_mut(&mut self.state.queue).position = 0.;
        self.pending_seek = (at > 0.).then_some(at);
        self.pending_pause = false;
        self.state.position = 0.;
        self.state.duration = self.state.queue.tracks[i].duration as f32;
        self.state.status.clear();
        self.state.playing = false;
        self.state.loading = true;
        let t = self.state.queue.tracks[i].clone();
        if self.remote.is_some() && crate::source::tidal::is_tidal(&t) {
            // Not even asked for.
            self.fail(crate::source::tidal::HERE_ONLY.into());
            self.changed = true;
            return;
        }
        self.prepared.retain(|_, r| !r.spent());
        if let Some(ready) = self.prepared.get(&t.id).cloned() {
            let written = ready.path.clone();
            let track = ready.track.clone();
            let web = ready.stream.is_some();
            let coming = ready.progress.clone();
            if let Err(e) = self.open(ready, 0.) {
                // A song that was still arriving says why it did not.
                let why = coming.and_then(|p| p.error());
                self.fail(why.unwrap_or_else(|| if web { e.to_string() } else { Self::load_message(&track, &written, &e) }))
            }
            self.preload();
        } else if t.is_local() {
            let written = PathBuf::from(&t.location);
            if !written.exists() {
                // A local song whose file has gone cannot be prepared into
                // anything, so it is answered with the reason rather than with a
                // promise to prepare.
                self.fail(Self::load_message(
                    &t,
                    &written,
                    &anyhow::anyhow!("the file is not there"),
                ));
            } else if let Err(e) =
                self.open(Ready::file(t.clone(), written.clone()), 0.)
            {
                let said = Self::load_message(&t, &written, &e);
                self.version = self
                    .loader
                    .submit((vec![t], self.settings.offline, self.quality(), self.tools.clone()));
                self.state.status = format!("Preparing audio ({said})");
            } else {
                self.preload();
            }
        } else if self.settings.offline {
            let path = self
                .cache
                .join(format!("{}.audio", crate::model::digest(t.id.as_bytes())));
            if path.is_file() {
                self.version = self.loader.submit((vec![t], true, self.quality(), self.tools.clone()));
            } else {
                self.fail("This recording has no offline copy".into())
            }
        } else {
            self.version = self.loader.submit((vec![t], false, self.quality(), self.tools.clone()));
        }
        self.changed = true;
    }
    /// Make the songs that come ready: the one that follows first, whichever that is, and
    /// the one behind it.
    fn preload(&mut self) {
        let Some(i) = self.state.queue.current else {
            return;
        };
        let count = self.state.queue.tracks.len();
        let mut order: Vec<usize> = self.state.queue.next(true).into_iter().collect();
        order.extend((i + 1..count).take(2));
        if self.state.queue.repeat == 1 && count > 0 {
            order.extend([(i + 1) % count, (i + 2) % count]);
        }
        let mut next: Vec<Track> = Vec::new();
        for n in order {
            let t = &self.state.queue.tracks[n];
            if next.len() < 2 && !next.iter().any(|x| x.id == t.id) {
                next.push(t.clone());
            }
        }
        let mut keep: Vec<_> = next.iter().map(|t| t.id.clone()).collect();
        keep.push(self.state.queue.tracks[i].id.clone());
        self.prepared.retain(|id, ready| {
            let kept = keep.contains(id);
            // A download nobody will play stops, rather than spending the network on
            // a song the listener skipped past.
            if !kept && let Some(p) = &ready.progress {
                p.abandon();
            }
            kept && !ready.spent()
        });
        // One at a time: the song that follows does not wait for the one after it.
        let missing = next.into_iter().find(|t| !t.is_local() && !self.settings.offline && !(self.remote.is_some() && crate::source::tidal::is_tidal(t)) && !self.prepared.contains_key(&t.id));
        if self.state.loading || self.preparing.is_some() && self.preparing.as_ref() == missing.as_ref().map(|t| &t.id) {
            return;
        }
        if let Some(t) = missing {
            self.preparing = Some(t.id.clone());
            self.asked = Some(Instant::now());
            self.version = self.loader.submit((vec![t], self.settings.offline, self.quality(), self.tools.clone()));
        }
    }
    /// A load failure turned into something a listener can act on. The operating
    /// system's words are correct, but "No such file or directory (os error 2)" is
    /// not a sentence about a song, and a person cannot do anything with it.
    fn load_message(track: &Track, path: &Path, error: &anyhow::Error) -> String {
        let named = if track.title.is_empty() {
            "That song"
        } else {
            track.title.as_str()
        };
        if !path.exists() {
            return if track.is_local() {
                format!("{named} is no longer where Rillune last found it.")
            } else {
                format!("Rillune could not find its saved copy of {named}.")
            };
        }
        if std::fs::File::open(path).is_err() {
            return format!("{named} is there, but Rillune is not allowed to read it.");
        }
        crate::secret::clean(&error.to_string())
    }
    /// The song that should have followed cannot be played: the one after it can. A few
    /// times; then something else is wrong, and the last reason is shown.
    fn skip_failed(&mut self, gone: bool) -> bool {
        let next = self.state.queue.next(true).filter(|n| Some(*n) != self.state.queue.current);
        // One that is kept from the listener is skipped also where they chose it: pressing
        // again would not help, and the rest of the list can be played.
        if !(self.by_itself && self.failed < 4 || gone && self.failed < 40) {
            return false;
        }
        let Some(next) = next else { return false };
        let mut title = self.state.queue.current().map(|t| t.title.clone()).unwrap_or_default();
        if title.chars().count() > 42 {
            title = format!("{}…", title.chars().take(40).collect::<String>().trim_end());
        }
        let failed = self.failed + 1;
        self.follow(next);
        self.failed = failed;
        if self.state.status.is_empty() {
            self.state.status = if gone { format!("{title} is not available where you are, so the next song plays.") } else { format!("{title} could not be played and was skipped.") };
        }
        true
    }
    /// The next song, because this one is over.
    fn follow(&mut self, i: usize) {
        self.by_itself = true;
        self.select(i);
        if !self.state.loading {
            self.by_itself = false;
        }
    }
    fn fail(&mut self, error: String) {
        self.state.loading = false;
        if self.skip_failed(provider::gone(&error)) {
            return;
        }
        self.by_itself = false;
        self.failed = 0;
        // The place it was to go on from is kept for the next try.
        if self.player.is_none() && let Some(at) = self.pending_seek.take() {
            Arc::make_mut(&mut self.state.queue).position = at;
        }
        // Whichever window shows it, and whoever it is copied to.
        self.state.status = crate::secret::clean(&error);
        self.state.loading = false;
        self.state.playing = false;
        self.changed = true;
    }
    fn stop(&mut self) {
        Arc::make_mut(&mut self.state.queue).position = 0.;
        self.loader.cancel();
        self.preparing = None;
        self.no_mix();
        self.player.take();
        self.outgoing.take();
        self.queued.take();
        self.current_decode.take();
        self.outgoing_decode.take();
        self.bus.take();
        self.output.take();
        self.hush_there();
        self.prepared.clear();
        self.state.playing = false;
        self.state.loading = false;
        self.state.crossfading = false;
        self.state.position = 0.;
        self.changed = true;
        self.pending_seek = None;
        self.pending_pause = false;
    }
    /// Go on with the current song at a place, on an output that has changed.
    fn resume_at(&mut self, pos: f32, paused: bool) {
        let Some(i) = self.state.queue.current else { return };
        self.by_itself = false;
        self.select_at(i, pos);
        if self.state.loading {
            self.pending_pause = paused;
        } else if paused {
            self.command(Command::Pause);
        }
        // An output that would not open has not moved the place in the song.
        if self.player.is_none() {
            Arc::make_mut(&mut self.state.queue).position = pos;
        }
    }
    fn command(&mut self, command: Command) {
        // The output may have let the next song in since the last look.
        if self.coming.as_ref().and_then(|c| c.song.turn.as_ref()).is_some_and(Turn::fired) {
            self.hand_over();
        }
        if self.lent.strong_count() > 0 && (matches!(command, Command::Play) || matches!(command, Command::Toggle) && !self.state.playing) {
            self.state.status = "The decks are open. Close them to play here.".into();
            self.changed = true;
            return;
        }
        match command {
            Command::Lend(to, reply) => {
                if self.state.playing || self.state.loading {
                    self.command(Command::Pause);
                }
                if matches!(self.output, Some(Output::Exclusive(_))) {
                    // Held for this player alone, nobody else could play on it.
                    let pos = self.source_position();
                    self.stop();
                    Arc::make_mut(&mut self.state.queue).position = pos;
                    self.state.position = pos;
                }
                self.lent = to;
                let _ = reply.try_send((self.settings.device.clone(), self.settings.volume));
            }
            Command::Mix(ask) => self.ask(ask),
            Command::Choose(tracks, i) => {
                self.by_itself = false;
                self.ordered = false;
                let (tracks, i, gone) = crate::source::tidal::apart(tracks, i);
                if gone > 0 {
                    self.state.status = crate::source::tidal::APART.into();
                }
                let queue = Arc::make_mut(&mut self.state.queue);
                let start = queue.choose(tracks, i);
                self.select(start);
            }
            Command::Select(i) => {
                self.by_itself = false;
                self.select(i)
            }
            Command::Play => {
                self.pending_pause = false;
                self.mend();
                if self.state.elsewhere.as_ref().is_some_and(|e| matches!(e.stage, Stage::Lost(_))) {
                    // Nobody is there to play it: the window asks what now.
                    return;
                }
                if self.player.is_some() {
                    self.hold(false);
                    if !self.state.playing && let Some(r) = &self.remote {
                        r.again();
                        self.start_there();
                    }
                    self.state.playing = true;
                } else if !self.state.loading && !self.state.queue.tracks.is_empty() {
                    let seek = self.state.queue.position;
                    self.select_at(self.state.queue.current.unwrap_or(0), seek);
                }
            }
            Command::Pause => {
                if self.state.loading {
                    self.pending_pause = true;
                }
                if self.remote.is_some() && self.player.is_some() {
                    // What the device has not played yet is played when it goes on.
                    let heard = self.source_position();
                    self.hush_there();
                    self.outgoing.take();
                    self.outgoing_decode.take();
                    self.fade.full();
                    if !self.player.as_ref().is_some_and(|p| p.is_paused()) {
                        let _ = self.seek_player(heard);
                    }
                }
                self.hold(true);
                self.state.playing = false;
            }
            Command::Renew => {
                self.gone.store(true, std::sync::atomic::Ordering::Release);
                self.mended = None;
                self.mend();
            }
            Command::Toggle => self.command(if self.state.playing {
                Command::Pause
            } else {
                Command::Play
            }),
            Command::Stop => self.stop(),
            Command::Next => {
                self.by_itself = false;
                if let Some(i) = self.state.queue.next(false) {
                    self.select(i)
                } else {
                    self.stop()
                }
            }
            Command::Previous => {
                if self.source_position() > 3. {
                    self.command(Command::Seek(0.))
                } else if let Some(i) = self.state.queue.current {
                    self.by_itself = false;
                    self.select(i.saturating_sub(1));
                }
            }
            Command::Seek(pos) => {
                self.let_go();
                self.mixing = None;
                (self.hasten, self.settled) = (false, 0.);
                self.outgoing.take();
                self.outgoing_decode.take();
                self.fade.full();
                if pos.is_finite()
                    && let Some(p) = &self.player
                {
                    p.set_volume(self.gain());
                    self.hush_there();
                    if let Err(e) = self.seek_player(place(pos, self.state.duration)) {
                        self.state.status = e.to_string();
                    }
                    if self.state.playing && let Some(r) = &self.remote {
                        r.again();
                        self.start_there();
                    }
                }
            }
            Command::Volume(v) => {
                if v.is_finite() {
                    self.settings.volume = v.clamp(0., 1.);
                    for p in [self.player.as_ref(), self.outgoing.as_ref(), self.coming.as_ref().map(|c| &c.player)].into_iter().flatten() {
                        p.set_volume(self.gain());
                    }
                }
            }
            Command::Settings(settings) => {
                crate::better::set(settings.best_copy);
                crate::better::prefer(crate::provider::current_source(&settings.music_source));
                let pos = self.source_position();
                let paused = !self.state.playing;
                // A new device, or exclusive mode turned on or off, reopens the
                // output and carries on at the same place.
                let change_device = self.remote.is_none()
                    && (settings.device != self.settings.device || settings.exclusive != self.settings.exclusive);
                // Tool paths and the browser sign-in apply to the next song at once,
                // rather than after a restart.
                if settings.yt_dlp != self.settings.yt_dlp
                    || settings.ffmpeg != self.settings.ffmpeg
                    || settings.cookies != self.settings.cookies
                {
                    self.tools = Tools::discover(&settings.yt_dlp, &settings.ffmpeg)
                        .with_cookies(&settings.cookies);
                    self.notes.set_ffmpeg(&self.tools.ffmpeg);
                }
                self.settings = settings;
                *self
                    .effects
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner()) =
                    Parameters::from(&self.settings);
                if change_device {
                    self.stop();
                    self.resume_at(pos, paused);
                } else {
                    for p in [self.player.as_ref(), self.outgoing.as_ref(), self.coming.as_ref().map(|c| &c.player)].into_iter().flatten() {
                        p.set_volume(self.gain());
                    }
                }
            }
            Command::VolumeThere(v) => {
                if let Some(r) = &self.remote
                    && v.is_finite()
                {
                    r.volume(v);
                }
            }
            Command::PlayOn(device) => {
                // TIDAL's songs go to no other device: Rillune has no authorization for that.
                if device.is_some() && self.state.queue.current().is_some_and(crate::source::tidal::is_tidal) {
                    self.state.status = crate::source::tidal::HERE_ONLY.into();
                    self.changed = true;
                    return;
                }
                let pos = self.source_position();
                let loaded = self.player.is_some() || self.state.loading;
                let paused = !self.state.playing && !(self.state.loading && !self.pending_pause);
                self.stop();
                self.remote = None;
                self.state.elsewhere = None;
                if let Some(device) = device {
                    match Remote::open(*device, &self.tools.ffmpeg) {
                        Ok(r) => {
                            self.state.elsewhere = Some(r.state());
                            self.remote = Some(r);
                        }
                        Err(e) => self.state.status = e.to_string(),
                    }
                }
                if loaded {
                    self.resume_at(pos, paused);
                } else {
                    Arc::make_mut(&mut self.state.queue).position = pos;
                }
            }
            Command::Queue(mut queue) => {
                // A list the listener changed is a new one to autoplay: emptied after the song
                // that plays, it is filled again, and an answer asked for the old one goes.
                queue.chosen = self.state.queue.chosen.wrapping_add(1);
                if queue.keep_apart() > 0 {
                    self.state.status = crate::source::tidal::APART.into();
                }
                self.state.queue = Arc::new(queue);
                self.preload();
            }
            Command::Continue(tracks) => {
                let before = self.state.queue.tracks.len();
                // Autoplay's songs that do not fit beside TIDAL go without a word.
                self.add_to_end(tracks);
                let queue = Arc::make_mut(&mut self.state.queue);
                if queue.continued.is_none() {
                    queue.continued = queue.tracks.get(before).map(|t| t.id.clone());
                }
                self.forget_played();
            }
            Command::Append(tracks) => {
                if self.add_to_end(tracks) > 0 {
                    self.state.status = crate::source::tidal::APART.into();
                }
            }
            Command::Suggest(picks) => {
                let mut rng = fastrand::Rng::new();
                let queue = Arc::make_mut(&mut self.state.queue);
                let added = queue.add_suggestions(picks, &mut rng);
                queue.keep_apart();
                if added > 0 {
                    self.preload();
                }
            }
            Command::Snapshot(reply) => {
                self.state.position = self.source_position();
                Arc::make_mut(&mut self.state.queue).position = self.state.position;
                let _ = reply.send(self.state.clone());
            }
            Command::Shutdown => {}
        }
        self.changed = true;
    }
    /// Songs added to the end of the queue. How many were left out because TIDAL plays apart
    /// from other services.
    fn add_to_end(&mut self, tracks: Vec<Track>) -> usize {
        let queue = Arc::make_mut(&mut self.state.queue);
        let room = 5000usize.saturating_sub(queue.tracks.len());
        // Another upload of a song already in the queue is the same song again.
        let held: std::collections::HashSet<String> = queue.tracks.iter().map(crate::recommend::song_key).collect();
        let fresh = crate::recommend::unique(tracks).into_iter().filter(|t| t.is_local() || !held.contains(&crate::recommend::song_key(t)));
        queue.tracks.extend(fresh.take(room));
        let gone = queue.keep_apart();
        self.preload();
        gone
    }
    /// An output that was unplugged, or that another program holds for itself, plays no
    /// more. It is opened again at the same place; one that is not there pauses the music.
    fn mend(&mut self) {
        let lost = match &self.output {
            Some(Output::Shared(_)) => self.gone.load(std::sync::atomic::Ordering::Acquire),
            Some(Output::Exclusive(e)) => e.failed(),
            _ => false,
        };
        if !lost {
            return;
        }
        let (pos, paused, loaded) = (self.source_position(), !self.state.playing, self.player.is_some());
        let name = self.state.device.split(" (").next().unwrap_or_default().to_owned();
        // Twice in a row it is not a hiccup.
        let again = self.mended.replace(Instant::now()).is_some_and(|at| at.elapsed() < Duration::from_secs(4));
        self.stop();
        if loaded && !again && self.there() {
            self.resume_at(pos, paused);
        } else {
            Arc::make_mut(&mut self.state.queue).position = pos;
            if loaded && !paused {
                self.state.status = if name.is_empty() { "The output has gone. The music is paused.".into() } else { format!("{name} has gone. The music is paused.") };
            }
        }
        self.changed = true;
    }
    /// Whether the output that was chosen is one the system has.
    fn there(&self) -> bool {
        self.settings.device.is_empty() || devices().contains(&self.settings.device)
    }
    /// Whether what was made before now has been heard, also by whom a device plays it to.
    fn heard_out(&mut self) -> bool {
        let Some(behind) = self.remote.as_ref().map(Remote::behind) else { return true };
        let at = *self.over.get_or_insert_with(Instant::now);
        if at.elapsed().as_secs_f32() < behind.min(8.) {
            return false;
        }
        self.over = None;
        true
    }
    fn poll(&mut self) {
        while let Ok((v, result)) = self.results.try_recv() {
            if v != self.version {
                continue;
            }
            match result {
                Ok(values) => {
                    self.preparing = None;
                    for ready in values {
                        self.prepared.insert(ready.track.id.clone(), ready);
                    }
                    if self.state.loading {
                        let active = self
                            .state
                            .queue
                            .current()
                            .and_then(|t| self.prepared.get(&t.id))
                            .cloned();
                        if let Some(ready) = active {
                            let written = ready.path.clone();
                            let t = ready.track.clone();
                            let web = ready.stream.is_some();
                            let coming = ready.progress.clone();
                            if let Err(e) = self.open(ready, 0.) {
                                // A song that was still arriving says why it did not.
                                let why = coming.and_then(|p| p.error());
                                self.fail(why.unwrap_or_else(|| if web { e.to_string() } else { Self::load_message(&t, &written, &e) }))
                            }
                        }
                    }
                    self.preload();
                    let keep: Vec<_> = self
                        .prepared
                        .values()
                        .flat_map(|r| {
                            [
                                Some(r.path.clone()),
                                r.progress.as_ref().map(|p| p.done_path.clone()),
                            ]
                        })
                        .flatten()
                        .collect();
                    provider::trim_cache(&self.cache, self.settings.cache_mib, &keep);
                    self.changed = true;
                }
                Err(e) if self.state.loading => self.fail(e),
                Err(_) => self.preparing = None,
            }
        }
        // What could not be made ready is tried again while there is time.
        if self.state.playing
            && !self.state.loading
            && self.preparing.is_none()
            && self.asked.is_none_or(|at| at.elapsed() > Duration::from_secs(8))
            && let Some(i) = self.state.queue.next(true)
            && self.ready(i).is_none()
        {
            self.asked = Some(Instant::now());
            self.preload();
        }
        self.mend();
        if let Some(why) = self.clock.failed() {
            self.state.status = why;
            self.changed = true;
        }
        self.state.position = self.source_position();
        if let Some(now) = self.remote.as_ref().map(Remote::state)
            && self.state.elsewhere.as_ref() != Some(&now)
        {
            if self.state.playing {
                match &now.stage {
                    Stage::Stopped => self.command(Command::Pause),
                    Stage::Lost(why) => {
                        self.state.status.clone_from(why);
                        self.command(Command::Pause);
                    }
                    _ => {}
                }
            }
            self.state.elsewhere = Some(now);
            self.changed = true;
        }
        // What FFmpeg found out as it opened the song fills in what nobody knew.
        let found = self.found.as_ref().and_then(|f| f.try_lock().ok().map(|f| f.clone())).filter(|f| !f.codec.is_empty());
        if let Some(found) = found
            && let Some(i) = self.state.queue.current
        {
            self.found = None;
            if self.state.duration <= 0. {
                self.state.duration = found.duration as f32;
            }
            let track = &mut Arc::make_mut(&mut self.state.queue).tracks[i];
            if track.duration <= 0. {
                track.duration = found.duration;
            }
            if track.codec.is_empty() || track.source != "Local" && track.sample_rate == 0 {
                track.codec = found.codec;
                track.sample_rate = found.sample_rate;
                track.bit_depth = found.bit_depth;
                track.bitrate = found.bitrate;
            }
            self.changed = true;
        }
        let decode_error = self
            .stream_error
            .as_ref()
            .map(|error| {
                error
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner())
                    .clone()
            })
            .filter(|s| !s.is_empty());
        if let Some(error) = decode_error {
            self.no_mix();
            self.player.take();
            self.outgoing.take();
            self.current_decode.take();
            self.outgoing_decode.take();
            self.stream_error = None;
            self.fail(error);
        }
        // The song behind this one has begun, in the same breath: it is the current one now.
        if self.queued.as_ref().is_some_and(|q| q.started.load(std::sync::atomic::Ordering::Acquire))
            && self.heard_out()
            && let Some(song) = self.queued.take()
        {
            let still = self.state.queue.next(true) == Some(song.index)
                && self.state.queue.tracks.get(song.index).is_some_and(|t| t.id == song.track.id);
            if still {
                Arc::make_mut(&mut self.state.queue).current = Some(song.index);
                self.become_current(song);
                self.state.position = 0.;
                self.preload();
            } else if let Some(i) = self.state.queue.next(true) {
                // The queue was changed in the song's last second.
                self.follow(i);
            } else {
                self.stop();
            }
            self.changed = true;
        }
        let way = self.mix();
        if self.outgoing.as_ref().is_some_and(|p| p.empty()) {
            self.outgoing.take();
            self.outgoing_decode.take();
            if let Some(bus) = &self.bus {
                bus.guard(false);
            }
            if self.mixing.take().is_some() {
                self.forget_played();
            }
        } else if way != Way::Mix && self.outgoing.is_none() && self.state.playing && self.queued.is_none() && self.player.is_some() {
            let made = if self.remote.is_some() { self.clock.seconds() } else { self.state.position };
            let remaining = (self.state.duration - made) / self.speed();
            let fade = if way == Way::Join { 0. } else { self.settings.crossfade.min(self.state.duration / self.speed() / 2.) };
            let near = self.state.duration > 0. && remaining > 0.08;
            if near && remaining <= fade.max(1.5)
                && let Some((i, ready)) = self.next_ready()
            {
                if fade > 0. {
                    // A song that was not ready in time fades over what is left.
                    if remaining <= fade {
                        self.cross_into(i, ready, remaining);
                    }
                } else if remaining <= 1.5 {
                    self.append(i, ready);
                }
            }
        }
        if self.state.playing && self.queued.is_none() && self.player.as_ref().is_some_and(|p| p.empty()) {
            if let Some(i) = self.state.queue.next(true) {
                self.over = None;
                self.follow(i)
            } else if self.heard_out() {
                self.stop();
            }
        }
        self.state.crossfading = self.outgoing.is_some();
    }
}
/// A few seconds of sound heard by themselves, beside the engine. Over when it is let go.
pub struct Audition {
    player: Player,
    _out: MixerDeviceSink,
}
impl Audition {
    /// Stereo samples, at a rate, as loud as the volume slider says.
    pub fn play(samples: Vec<f32>, rate: u32, volume: f32) -> Result<Self> {
        anyhow::ensure!(!samples.is_empty(), "There is nothing to hear.");
        let mut out = DeviceSinkBuilder::open_default_sink().context("The output is held by something else.")?;
        out.log_on_drop(false);
        let player = Player::connect_new(out.mixer());
        player.set_volume(perceived(volume));
        let (channels, rate) = (std::num::NonZero::new(2).context("channels")?, std::num::NonZero::new(rate).context("rate")?);
        player.append(rodio::buffer::SamplesBuffer::new(channels, rate, samples));
        Ok(Self { player, _out: out })
    }
    pub fn over(&self) -> bool {
        self.player.empty()
    }
}

/// An output of this computer by its name, or the system's own, and what it is called.
pub(crate) fn find(name: &str) -> Result<(rodio::cpal::Device, String)> {
    use rodio::cpal::traits::{DeviceTrait, HostTrait};
    let host = rodio::cpal::default_host();
    let device = if name.is_empty() {
        host.default_output_device()
    } else {
        host.output_devices()?.find(|d| d.description().is_ok_and(|s| s.name() == name))
    }
    .context("Audio output is unavailable. Choose an available device in Settings.")?;
    let called = device.description().map(|v| v.name().to_string()).unwrap_or_default();
    Ok((device, called))
}
/// That output, opened beside whatever else plays on it. `gone` is told when it goes.
pub(crate) fn shared(device: rodio::cpal::Device, name: &str, gone: Arc<std::sync::atomic::AtomicBool>) -> Result<MixerDeviceSink> {
    let mut sink = DeviceSinkBuilder::from_device(device)?
        .with_error_callback(move |e: rodio::cpal::Error| {
            use rodio::cpal::ErrorKind as K;
            // The system's own output is followed by itself; one that was chosen is not.
            if matches!(e.kind(), K::DeviceNotAvailable | K::StreamInvalidated | K::DeviceBusy) {
                gone.store(true, std::sync::atomic::Ordering::Release);
            }
        })
        .open_sink_or_fallback()
        .map_err(|_| {
            let name = name.split(" (").next().unwrap_or_default();
            anyhow::anyhow!("{} does not open. Another program may hold it for itself.", if name.is_empty() { "The output" } else { name })
        })?;
    // Quitting should be quiet. rodio warns when the sink it opened is
    // dropped, which is exactly what happens on a normal exit.
    sink.log_on_drop(false);
    Ok(sink)
}

pub fn devices() -> Vec<String> {
    use rodio::cpal::traits::{DeviceTrait, HostTrait};
    rodio::cpal::default_host()
        .output_devices()
        .ok()
        .into_iter()
        .flatten()
        .filter_map(|d| d.description().ok().map(|s| s.name().to_owned()))
        .collect()
}

/// What a system calls an output, in two parts: "OUT 1-2 (3- BEHRINGER UMC 204HD 192k)" is
/// OUT 1-2, of the BEHRINGER UMC 204HD 192k. Windows numbers a second one of a kind.
pub fn output_name(name: &str) -> (String, String) {
    let Some((title, rest)) = name.split_once(" (") else { return (name.trim().to_owned(), String::new()) };
    let from = rest.strip_suffix(')').unwrap_or(rest).trim();
    let from = match from.split_once("- ") {
        Some((n, device)) if !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()) => device,
        _ => from,
    };
    (title.trim().to_owned(), from.to_owned())
}


#[cfg(test)]
mod outputs {
    #[test]
    fn an_output_is_named_by_itself_and_by_what_it_belongs_to() {
        let name = |n: &str| {
            let (a, b) = super::output_name(n);
            format!("{a}|{b}")
        };
        assert_eq!(name("OUT 1-2 (3- BEHRINGER UMC 204HD 192k)"), "OUT 1-2|BEHRINGER UMC 204HD 192k");
        assert_eq!(name("Realtek Digital Output (Realtek USB Audio)"), "Realtek Digital Output|Realtek USB Audio");
        assert_eq!(name("Speakers (USB (2) Audio)"), "Speakers|USB (2) Audio");
        assert_eq!(name("pipewire"), "pipewire|");
        assert_eq!(name(""), "|");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    #[ignore = "reaches soundcloud.com"]
    fn live_soundcloud_songs_play_and_can_be_moved_in() {
        let dir = std::env::temp_dir().join(format!("rillune-sca-{}", std::process::id()));
        let found = crate::source::soundcloud::search("Kevin MacLeod", &crate::work::Ticket::detached()).unwrap();
        for t in found.iter().take(6) {
            let ready = provider::prepare(&Tools::discover("", ""), t, &dir, false, crate::source::Quality::Max, &|| false).unwrap();
            let began = Instant::now();
            assert!(Owner::streamed(&ready).is_err() || ready.progress.as_ref().is_none_or(|p| p.done()));
            let path = match &ready.progress {
                Some(p) => p.wait_for(u64::MAX, Duration::from_secs(60), || false).map(|_| p.done_path.clone()).unwrap(),
                None => ready.path.clone(),
            };
            let mut song = Decoder::try_from(File::open(path).unwrap()).unwrap();
            song.try_seek(Duration::from_secs_f64(t.duration - 10.)).unwrap();
            let left = song.by_ref().count() as f64 / f64::from(song.sample_rate().get()) / f64::from(song.channels().get());
            assert!((left - 10.).abs() < 1., "{left} s left of 10");
            println!("{}: growing {}, {left:.2} s left, after {:?}", t.title, ready.progress.is_some(), began.elapsed());
        }
        std::fs::remove_dir_all(&dir).ok();
    }
    /// A TIDAL preview from its manifest to the engine's own decoder, with a stand-in for TIDAL
    /// on this computer: resolved, fetched into memory, taken out of its MP4 pieces, and decoded
    /// whole, sample for sample. The sound is made for it: a level of a quarter, for 29.9 s.
    #[test]
    fn a_tidal_preview_plays_through_the_engine_from_memory() {
        use crate::source::tidal::{self, Account, PlaybackResolver, fake};
        use base64::Engine as _;
        let mpd = r#"<MPD mediaPresentationDuration="PT29.9S"><Period><AdaptationSet><Representation id="FLAC,44100,16" codecs="flac" bandwidth="128000" audioSamplingRate="44100"><SegmentTemplate timescale="44100" initialization="https://sp.tidal.test/0.mp4" media="https://sp.tidal.test/$Number$.mp4" startNumber="1"><SegmentTimeline><S t="0" d="177152" r="6"/><S d="79228"/></SegmentTimeline></SegmentTemplate></Representation></AdaptationSet></Period></MPD>"#;
        let uri = format!("data:application/dash+xml;base64,{}", base64::engine::general_purpose::STANDARD.encode(mpd));
        let answer = serde_json::json!({"data": {"attributes": {"uri": uri, "trackPresentation": "PREVIEW", "previewReason": "FULL_REQUIRES_HIGHER_ACCESS_TIER"}}});
        let server = fake::Tidal::new(move |asked, _| {
            let pieces: [&[u8]; 9] = [
                include_bytes!("source/tidal/testdata/0.mp4"),
                include_bytes!("source/tidal/testdata/1.mp4"),
                include_bytes!("source/tidal/testdata/2.mp4"),
                include_bytes!("source/tidal/testdata/3.mp4"),
                include_bytes!("source/tidal/testdata/4.mp4"),
                include_bytes!("source/tidal/testdata/5.mp4"),
                include_bytes!("source/tidal/testdata/6.mp4"),
                include_bytes!("source/tidal/testdata/7.mp4"),
                include_bytes!("source/tidal/testdata/8.mp4"),
            ];
            match asked.strip_prefix("GET /").and_then(|a| a.split_once(".mp4")).and_then(|(n, _)| n.parse::<usize>().ok()) {
                Some(n) => fake::Answer { status: 200, body: pieces[n].to_vec() },
                None => fake::json(200, answer.clone()),
            }
        });
        let dir = std::env::temp_dir().join(format!("rillune-preview-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        Account { access: "a".into(), refresh: "r".into(), until: i64::MAX, ..Account::default() }.save(&dir).unwrap();
        let mut stream = tidal::resolve::PreviewResolver.resolve(&dir, "77", crate::source::Quality::Max).unwrap();
        // Its pieces are at a safe address, which only here is this computer.
        for u in &mut stream.urls {
            *u = u.replace("https://sp.tidal.test", &server.address);
        }
        let (progress, mime) = tidal::decode::hand_over(&stream);
        assert_eq!(mime, "audio/flac");
        let total = progress.wait_for(u64::MAX, Duration::from_secs(20), || false).unwrap();
        assert!(progress.in_memory());
        let ready = Ready { track: Track { duration: stream.sound.seconds, ..Track::default() }, path: PathBuf::new(), progress: Some(progress.clone()), mime: mime.into(), stream: None };
        assert!(Owner::streamed(&ready).unwrap().is_some(), "the engine opens it from memory");
        // Read straight from memory, faster than it is heard: the engine's own reader would
        // fill the time it falls behind with silence.
        let song = Decoder::builder()
            .with_data(crate::stream::Growing::open(progress).unwrap())
            .with_byte_len(total)
            .with_hint("flac")
            .with_mime_type(mime)
            .build()
            .unwrap();
        let a_second = f64::from(song.sample_rate().get()) * f64::from(song.channels().get());
        let heard: Vec<f32> = song.collect();
        assert!((heard.len() as f64 / a_second - 29.9).abs() < 0.01, "{} s", heard.len() as f64 / a_second);
        assert!(heard.iter().all(|s| (s - 0.25).abs() < 0.001), "every sample is the sound that was made");
        // The pieces are asked for with nothing that says who listens, or that tells one listen
        // from another; and nobody is told that it played.
        let asked = server.asked();
        assert!(asked.iter().filter(|a| a.contains(".mp4")).count() == 9 && asked.len() == 10);
        assert!(asked.iter().filter(|a| a.contains(".mp4")).map(|a| a.to_lowercase()).all(|a| !a.contains("session") && !a.contains("authorization") && !a.contains("cookie")));
        // Nothing of the song was written: only the sign-in is in the folder.
        assert_eq!(std::fs::read_dir(&dir).unwrap().map(|f| f.unwrap().file_name()).collect::<Vec<_>>(), ["tidal.json"]);
        let _ = std::fs::remove_dir_all(&dir);
    }
    #[test]
    #[ignore = "reaches TIDAL with the account signed in on this computer"]
    fn live_a_tidal_song_plays_from_memory_through_the_engine() {
        use crate::source::tidal;
        let account = tidal::fresh(&crate::store::data_dir()).unwrap();
        let found = tidal::search(&account, "sweater weather the neighbourhood").unwrap();
        let t = found.first().unwrap();
        let began = Instant::now();
        let ready = provider::prepare(&Tools::discover("", ""), t, &std::env::temp_dir(), false, crate::source::Quality::Max, &|| false).unwrap();
        assert!(ready.path.as_os_str().is_empty(), "nothing of it is written anywhere");
        let mut first = Owner::streamed(&ready).unwrap().expect("the engine opens it as it arrives");
        let sounding = std::iter::from_fn(|| first.next()).take(200_000).filter(|s| *s != 0.).count();
        println!("first sound after {:?}, {} of the first samples not silent, {} bytes there then", began.elapsed(), sounding, ready.progress.as_ref().unwrap().written());
        // Read here straight from memory, faster than it is heard: the engine's own reader
        // would fill the time it falls behind with silence.
        let progress = ready.progress.clone().unwrap();
        let total = progress.wait_for(u64::MAX, Duration::from_secs(60), || false).unwrap();
        let open = || {
            Decoder::builder()
                .with_data(crate::stream::Growing::open(progress.clone()).unwrap())
                .with_byte_len(total)
                .with_seekable(true)
                .with_gapless(true)
                .with_hint("flac")
                .with_mime_type(&ready.mime)
                .build()
                .unwrap()
        };
        let song = open();
        let rate = f64::from(song.sample_rate().get()) * f64::from(song.channels().get());
        let heard = song.count() as f64 / rate;
        let mut later = open();
        later.try_seek(Duration::from_secs(20)).unwrap();
        let left = later.count() as f64 / rate;
        println!("{} ({}): {} {}/{} {} kbps, {:.2} s heard of {:.2}, {:.2} s after a seek to 0:20, after {:?}", t.title, ready.track.quality, ready.track.codec, ready.track.bit_depth, ready.track.sample_rate, ready.track.bitrate, heard, ready.track.duration, left, began.elapsed());
        assert!((heard - ready.track.duration).abs() < 1., "{heard} s of {}", ready.track.duration);
        assert!((left - (ready.track.duration - 20.)).abs() < 1., "{left} s left after 0:20");
    }
    /// One panic somewhere in a command handler must not stop the player from ever
    /// reading its own state again, which is exactly what a poisoned lock does.
    /// A song whose file has gone must be described as a song whose file has gone.
    #[test]
    fn a_missing_file_is_named_as_a_missing_file() {
        let mut song = Track {
            title: "Gone".into(),
            source: "Local".into(),
            location: "/rillune/definitely-not-here.flac".into(),
            ..Track::default()
        };
        let error = anyhow::anyhow!("No such file or directory (os error 2)");
        let said = Owner::load_message(&song, Path::new(&song.location), &error);
        assert!(said.contains("Gone"), "the song is named: {said}");
        assert!(
            !said.contains("os error"),
            "the operating system's words are not what is shown: {said}"
        );
        // A cached copy that has gone reads differently from a local file.
        song.source = crate::provider::MUSIC.into();
        let said = Owner::load_message(&song, Path::new(&song.location), &error);
        assert!(said.contains("saved copy"), "the cache is named: {said}");
        // A file that is there but unreadable is described as that. Only checked
        // where permissions mean what they say, and skipped if this user can read
        // anything regardless.
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let hidden =
                std::env::temp_dir().join(format!("rillune-unreadable-{}", std::process::id()));
            std::fs::write(&hidden, "not audio").unwrap();
            std::fs::set_permissions(&hidden, std::fs::Permissions::from_mode(0o000)).unwrap();
            if std::fs::File::open(&hidden).is_err() {
                let said = Owner::load_message(&song, &hidden, &error);
                assert!(
                    said.contains("not allowed to read"),
                    "a lockout is named: {said}"
                );
            }
            std::fs::set_permissions(&hidden, std::fs::Permissions::from_mode(0o644)).unwrap();
            let _ = std::fs::remove_file(&hidden);
        }
        // Anything else keeps its own reason, which is usually worth reading. The file
        // has to exist and be readable on every platform, so it is made here rather
        // than borrowed from `/dev/null`, which Windows does not have.
        let present = std::env::temp_dir().join(format!("rillune-present-{}", std::process::id()));
        std::fs::write(&present, "not audio").unwrap();
        let said = Owner::load_message(
            &song,
            &present,
            &anyhow::anyhow!("The decoder did not like this file"),
        );
        let _ = std::fs::remove_file(&present);
        assert!(said.contains("decoder"), "the reason survives: {said}");
    }

    #[test]
    fn a_poisoned_lock_still_answers_the_player() {
        let engine = Engine::new(
            Settings::default(),
            Queue::default(),
            std::env::temp_dir().join("rillune-poison-cache"),
        );
        let shared = engine.state.clone();
        let loud = std::panic::take_hook();
        std::panic::set_hook(Box::new(|_| {}));
        let broke = std::panic::catch_unwind(move || {
            let _held = shared.lock().unwrap();
            panic!("a handler fell over while it held the state");
        });
        std::panic::set_hook(loud);
        assert!(broke.is_err(), "the panic was taken on purpose");
        let state = engine.state();
        assert!(!state.playing, "the state still reads after a poison");
        assert!(
            engine.send(Command::Stop).is_ok(),
            "the player still takes commands after a poison"
        );
        let _ = engine.levels();
    }

    /// The song that was pressed is kept from the listener: the list goes on with the next.
    /// Any other fault of a pressed song is said, and nothing is skipped.
    #[test]
    fn a_pressed_song_that_is_not_there_is_passed_over() {
        let of = |n: usize| Track { id: format!("ytmusic:{n}"), title: format!("Song {n}"), source: provider::MUSIC.into(), ..Track::default() };
        let queue = Queue { tracks: (0..3).map(of).collect(), current: Some(0), ..Queue::default() };
        let mut owner = Owner::new(Settings::default(), Arc::new(queue), std::env::temp_dir().join("rillune-gone-cache"), Arc::new(Mutex::new(Levels::default())));
        let gone = "YouTube will not play this here: This video is not available";
        owner.fail("Nothing answered on the internet.".into());
        assert_eq!((owner.state.queue.current, owner.state.status.as_str()), (Some(0), "Nothing answered on the internet."));
        owner.state.status.clear();
        owner.fail(gone.into());
        assert_eq!(owner.state.queue.current, Some(1));
        owner.fail(gone.into());
        assert_eq!(owner.state.queue.current, Some(2));
        // The last one: nothing follows, so the reason is what there is to say.
        owner.fail(gone.into());
        assert!(!owner.state.playing && !owner.state.loading);
        assert_eq!((owner.state.queue.current, owner.state.status.as_str()), (Some(2), gone));
    }
    #[test]
    #[ignore = "reaches youtube.com; RILLUNE_LONG names an hour-long video"]
    fn live_a_long_mix_begins_soon() {
        let id = std::env::var("RILLUNE_LONG").unwrap();
        for quality in [crate::source::Quality::Low, crate::source::Quality::Medium, crate::source::Quality::High, crate::source::Quality::Max] {
            let dir = std::env::temp_dir().join(format!("rillune-long-{}", std::process::id()));
            std::fs::create_dir_all(&dir).unwrap();
            let t = Track { id: format!("ytmusic:{id}"), source_id: id.clone(), title: "Long".into(), duration: 3600., source: provider::MUSIC.into(), location: provider::music_link(&id), ..Track::default() };
            let began = Instant::now();
            match provider::prepare(&Tools::discover("", ""), &t, &dir, false, quality, &|| false) {
                Ok(r) => println!("{quality:?}: {:?}, growing {}, {} {} kbit/s, {}", began.elapsed(), r.progress.is_some(), r.track.codec, r.track.bitrate, r.mime),
                Err(e) => println!("{quality:?}: {:?}: {e}", began.elapsed()),
            }
            std::fs::remove_dir_all(&dir).ok();
        }
    }
    #[test]
    #[ignore = "reaches youtube.com and needs a sound device; RILLUNE_BLOCKED names a video that is blocked here"]
    fn live_a_blocked_song_is_passed_over() {
        let found = crate::source::ytm::search("Kevin MacLeod", crate::source::Filter::Songs, &crate::work::Ticket::detached()).unwrap();
        let id = std::env::var("RILLUNE_BLOCKED").unwrap();
        let blocked = Track { id: format!("ytmusic:{id}"), source_id: id.clone(), title: "Not to be had anywhere at all".into(), artist: "Nobody".into(), source: provider::MUSIC.into(), location: provider::music_link(&id), ..Track::default() };
        let dir = std::env::temp_dir().join(format!("rillune-blocked-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let engine = Engine::new(Settings { volume: 0., ..Settings::default() }, Queue::default(), dir.join("cache"));
        engine.send(Command::Choose(vec![blocked, found.tracks[0].clone()], 0)).unwrap();
        let began = Instant::now();
        let mut said = String::new();
        while began.elapsed().as_secs() < 60 {
            std::thread::sleep(Duration::from_millis(50));
            let s = engine.state();
            if s.status != said {
                said = s.status.clone();
                println!("{:?}: {said}", began.elapsed());
            }
            if s.queue.current == Some(1) && s.playing && s.position > 1. {
                println!("plays after {:?}", began.elapsed());
                drop(engine);
                std::fs::remove_dir_all(&dir).ok();
                return;
            }
        }
        panic!("it never went on: {:?}", engine.state().status);
    }
    #[test]
    fn pause_on_an_empty_source_keeps_the_queue_position() {
        let queue = Queue {
            tracks: vec![Track::default(), Track::default()],
            current: Some(0),
            ..Queue::default()
        };
        let mut owner = Owner::new(
            Settings::default(),
            Arc::new(queue),
            std::env::temp_dir().join("rillune-test-cache"),
            Arc::new(Mutex::new(Levels::default())),
        );
        let (mixer, _source) = rodio::mixer::mixer(
            rodio::ChannelCount::new(2).unwrap(),
            rodio::SampleRate::new(48000).unwrap(),
        );
        owner.player = Some(Player::connect_new(&mixer));
        owner.state.playing = true;
        owner.command(Command::Pause);
        owner.poll();
        assert!(!owner.state.playing);
        assert_eq!(owner.state.queue.current, Some(0));
        owner.state.loading = true;
        owner.command(Command::Pause);
        assert!(owner.pending_pause);
    }
    /// What an engine does with a song on an output that has not begun to take sound, as
    /// one that is waking up or asleep. Whatever is pressed is done at once: nothing waits
    /// for the output to run. The engine's player, whether it plays, and where it is.
    fn still(act: impl FnOnce(&mut Owner) + Send + 'static) -> (bool, bool, f32) {
        let dir = std::env::temp_dir().join(format!("rillune-still-{}-{}", std::process::id(), fastrand::u32(..)));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("tone.wav");
        let data: Vec<u8> = (0..44_100 * 4).flat_map(|i: i32| [((i % 100) as i16 * 80).to_le_bytes(); 2].concat()).collect();
        let mut file = Vec::from(*b"RIFF");
        file.extend((36 + data.len() as u32).to_le_bytes());
        file.extend(*b"WAVEfmt ");
        for v in [16u32, 0x0002_0001, 44_100, 176_400, 0x0010_0004] {
            file.extend(v.to_le_bytes());
        }
        file.extend(*b"data");
        file.extend((data.len() as u32).to_le_bytes());
        file.extend(data);
        std::fs::write(&path, file).unwrap();
        let track = Track { id: "t".into(), source: "Local".into(), location: path.to_string_lossy().into(), duration: 4., ..Track::default() };
        let (done, came) = mpsc::channel();
        let cache = dir.join("cache");
        std::thread::spawn(move || {
            let queue = Queue { tracks: vec![track], current: Some(0), ..Queue::default() };
            let mut owner = Owner::new(Settings::default(), Arc::new(queue), cache, Arc::new(Mutex::new(Levels::default())));
            // Nobody takes what is mixed here.
            let (mixer, _out) = rodio::mixer::mixer(rodio::ChannelCount::new(2).unwrap(), rodio::SampleRate::new(44_100).unwrap());
            owner.output = Some(Output::There(mixer));
            act(&mut owner);
            owner.poll();
            let _ = done.send((owner.player.is_some(), owner.state.playing, owner.source_position()));
            // The output is kept until the answer is in.
            std::thread::sleep(Duration::from_millis(100));
        });
        let answer = came.recv_timeout(Duration::from_secs(3));
        let _ = std::fs::remove_dir_all(&dir);
        answer.expect("the engine waited for an output that does not run")
    }
    #[test]
    fn a_song_goes_on_at_its_place_on_an_output_that_does_not_run() {
        let (loaded, playing, at) = still(|o| o.resume_at(2., true));
        assert!(loaded && !playing);
        assert!((at - 2.).abs() < 0.05, "{at}");
    }
    #[test]
    fn a_seek_is_done_at_once_on_an_output_that_does_not_run() {
        let (loaded, playing, at) = still(|o| {
            o.command(Command::Play);
            o.command(Command::Seek(2.5));
        });
        assert!(loaded && playing);
        assert!((at - 2.5).abs() < 0.05, "{at}");
    }
    #[test]
    fn a_song_is_moved_where_it_was_asked_to_once_its_sound_is_taken() {
        let dir = std::env::temp_dir().join(format!("rillune-taken-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("tone.wav");
        // A second of silence, then three of a tone: where it is can be heard.
        let data: Vec<u8> = (0..44_100 * 4).flat_map(|i: i32| [(if i < 44_100 { 0 } else { 8000 - (i % 100) as i16 * 160 }).to_le_bytes(); 2].concat()).collect();
        let mut file = Vec::from(*b"RIFF");
        file.extend((36 + data.len() as u32).to_le_bytes());
        file.extend(*b"WAVEfmt ");
        for v in [16u32, 0x0002_0001, 44_100, 176_400, 0x0010_0004] {
            file.extend(v.to_le_bytes());
        }
        file.extend(*b"data");
        file.extend((data.len() as u32).to_le_bytes());
        file.extend(data);
        std::fs::write(&path, file).unwrap();
        let track = Track { id: "t".into(), source: "Local".into(), location: path.to_string_lossy().into(), duration: 4., ..Track::default() };
        let queue = Queue { tracks: vec![track], current: Some(0), ..Queue::default() };
        let settings = Settings { volume: 1., crossfade: 0., ..Settings::default() };
        let mut owner = Owner::new(settings, Arc::new(queue), dir.join("cache"), Arc::new(Mutex::new(Levels::default())));
        let (mixer, mut out) = rodio::mixer::mixer(rodio::ChannelCount::new(2).unwrap(), rodio::SampleRate::new(44_100).unwrap());
        owner.output = Some(Output::There(mixer));
        // What comes out is only looked at, here, and goes to no device.
        owner.muted = false;
        owner.command(Command::Play);
        owner.command(Command::Seek(2.));
        let taken: Vec<f32> = out.by_ref().take(44_100 / 5 * 2).collect();
        let at = owner.source_position();
        let _ = std::fs::remove_dir_all(&dir);
        assert!((at - 2.2).abs() < 0.05, "{at}");
        assert!(taken[4_410..].iter().any(|s| s.abs() > 0.1), "it is still in the silence at the start");
    }
    #[test]
    fn play_goes_on_from_where_it_was_on_an_output_that_does_not_run() {
        let (loaded, playing, at) = still(|o| {
            Arc::make_mut(&mut o.state.queue).position = 1.5;
            o.command(Command::Play);
        });
        assert!(loaded && playing);
        assert!((at - 1.5).abs() < 0.05, "{at}");
    }
}

/// Whether nothing at all is to be heard: tests run where people sleep.
fn muted() -> bool {
    static QUIET: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *QUIET.get_or_init(|| std::env::var_os("RILLUNE_MUTE").is_some())
}
/// The gain for a slider position between 0 and 1.
pub fn perceived(volume: f32) -> f32 {
    if muted() { 0. } else { curve(volume) }
}
fn curve(volume: f32) -> f32 {
    // Between a mixer's cube and a square: half way is -15 dB, a little louder than the cube
    // gave, and still quiet at the left end.
    volume.clamp(0., 1.).powf(2.5)
}

#[cfg(test)]
mod curve_tests {
    use super::curve;

    #[test]
    fn the_volume_slider_follows_the_ear() {
        assert_eq!(curve(0.), 0.);
        assert_eq!(curve(1.), 1.);
        // Half way is about -18 dB, a tenth is about -60 dB: quiet at the left end.
        let half = 20. * curve(0.5).log10();
        assert!((-16. ..-14.).contains(&half), "{half}");
        assert!(curve(0.1) <= 0.004);
    }
}

/// What the listener hears when the speed moves, measured at the far end of the same
/// chain a song plays through: decoder, effects, player, mixer.
#[cfg(test)]
mod speed_tests {
    use super::{Command, Engine, State};
    use crate::{
        dsp::{Effects, Parameters},
        model::{Queue, Settings, Track},
    };
    use rodio::{Player, Source};
    use std::sync::{Arc, Mutex};
    use std::time::{Duration, Instant};

    const RATE: u32 = 48000;

    /// A synthetic song: a 440 Hz tone, or a click every half second. Decoders report
    /// their spans differently, so both kinds are played.
    struct Song {
        at: usize,
        clicks: bool,
        rate: u32,
        span: Option<usize>,
    }
    impl Iterator for Song {
        type Item = f32;
        fn next(&mut self) -> Option<f32> {
            let frame = self.at / 2;
            self.at += 1;
            let rate = self.rate as usize;
            if frame >= rate * 30 {
                return None;
            }
            Some(if self.clicks {
                let into = frame % (rate / 2);
                if into < 240 { 0.8 * (into as f32 * 0.3).sin() } else { 0. }
            } else {
                (frame as f32 * 440. * std::f32::consts::TAU / rate as f32).sin() * 0.5
            })
        }
    }
    impl Source for Song {
        fn current_span_len(&self) -> Option<usize> {
            self.span
        }
        fn channels(&self) -> rodio::ChannelCount {
            rodio::ChannelCount::new(2).unwrap()
        }
        fn sample_rate(&self) -> rodio::SampleRate {
            rodio::SampleRate::new(self.rate).unwrap()
        }
        fn total_duration(&self) -> Option<Duration> {
            Some(Duration::from_secs(30))
        }
        fn try_seek(&mut self, pos: Duration) -> Result<(), rodio::source::SeekError> {
            self.at = (pos.as_secs_f64() * f64::from(self.rate)) as usize * 2;
            Ok(())
        }
    }

    /// Four seconds of what comes out, left channel, with the speed set beforehand or
    /// moved while it plays, and the player's own clock at the end.
    fn hear(clicks: bool, span: Option<usize>, rate: u32, speed: f32, live: bool) -> (Vec<f32>, f32) {
        let (mixer, mut out) = rodio::mixer::mixer(
            rodio::ChannelCount::new(2).unwrap(),
            rodio::SampleRate::new(RATE).unwrap(),
        );
        let player = Player::connect_new(&mixer);
        let control = Arc::new(Mutex::new(Parameters {
            speed: if live { 1. } else { speed },
            ..Parameters::default()
        }));
        let clock = crate::dsp::Clock::default();
        player.append(
            Effects::new(Song { at: 0, clicks, rate, span }, control.clone(), Arc::default()).with_clock(clock.clone()),
        );
        if live {
            for _ in 0..RATE * 2 {
                out.next();
            }
            control.lock().unwrap().speed = speed;
        }
        // Settle past the shifter's delay, then four seconds.
        for _ in 0..RATE * 2 {
            out.next();
        }
        let heard: Vec<f32> = (0..RATE as usize * 4 * 2).map(|_| out.next().unwrap_or(0.)).step_by(2).collect();
        (heard, clock.seconds())
    }

    fn clicks_per_second(heard: &[f32]) -> f32 {
        let (mut count, mut quiet) = (0, 0usize);
        for s in heard {
            if s.abs() > 0.15 {
                if quiet > RATE as usize / 10 {
                    count += 1;
                }
                quiet = 0;
            } else {
                quiet += 1;
            }
        }
        count as f32 / 4.
    }

    fn pitch(heard: &[f32]) -> f32 {
        let rises = heard.windows(2).filter(|w| w[0] <= 0. && w[1] > 0.).count();
        rises as f32 / 4.
    }

    /// Short files, played by the real engine on the real device with the volume at zero.
    /// Says which song was current when, whether a fade was under way, and the positions.
    fn play(album: &str, crossfade: f32, seconds: f32, act: impl Fn(&Engine, f32)) -> Vec<(f32, State)> {
        let dir = std::env::temp_dir().join(format!("rillune-engine-{}-{}", std::process::id(), fastrand::u32(..)));
        std::fs::create_dir_all(&dir).unwrap();
        let tracks: Vec<Track> = (0..3)
            .map(|n| {
                let path = dir.join(format!("{n}.wav"));
                let data: Vec<u8> = (0..44_100 * 4)
                    .flat_map(|i| {
                        let v = ((i as f32 * (300. + 100. * n as f32) * 6.2832 / 44_100.).sin() * 8000.) as i16;
                        [v.to_le_bytes(), v.to_le_bytes()].concat()
                    })
                    .collect();
                let mut file = Vec::from(*b"RIFF");
                file.extend((36 + data.len() as u32).to_le_bytes());
                file.extend(*b"WAVEfmt ");
                for v in [16u32, 0x0002_0001, 44_100, 176_400, 0x0010_0004] {
                    file.extend(v.to_le_bytes());
                }
                file.extend(*b"data");
                file.extend((data.len() as u32).to_le_bytes());
                file.extend(data);
                std::fs::write(&path, file).unwrap();
                Track { id: format!("t{n}"), title: format!("Tone {n}"), album: album.into(), source: "Local".into(), location: path.to_string_lossy().into(), duration: 4., ..Track::default() }
            })
            .collect();
        let settings = Settings { volume: 0., crossfade, ..Settings::default() };
        let engine = Engine::new(settings, Queue::default(), dir.join("cache"));
        engine.send(Command::Choose(tracks, 0)).unwrap();
        let start = Instant::now();
        let mut seen = Vec::new();
        while start.elapsed().as_secs_f32() < seconds {
            std::thread::sleep(Duration::from_millis(20));
            let at = start.elapsed().as_secs_f32();
            act(&engine, at);
            seen.push((at, engine.state()));
        }
        drop(engine);
        let _ = std::fs::remove_dir_all(&dir);
        seen
    }
    fn began(seen: &[(f32, State)], song: usize) -> f32 {
        seen.iter().find(|(_, s)| s.queue.current == Some(song) && s.playing).map_or(f32::NAN, |(at, _)| *at)
    }

    #[test]
    #[ignore = "needs a sound device"]
    fn songs_follow_each_other_as_they_were_asked_to() {
        // Without a fade each begins when the one before is over.
        let seen = play("A record", 0., 9., |_, _| {});
        let (one, two) = (began(&seen, 1) - began(&seen, 0), began(&seen, 2) - began(&seen, 0));
        eprintln!("one record: {one:.2} {two:.2}");
        assert!((one - 4.).abs() < 0.35 && (two - 8.).abs() < 0.35);
        assert!(!seen.iter().any(|(_, s)| s.crossfading));
        assert!(seen.iter().all(|(_, s)| s.status.is_empty()), "{:?}", seen.iter().find(|(_, s)| !s.status.is_empty()).map(|(_, s)| s.status.clone()));
        // With one each begins two seconds early, under the one before, on one record too.
        let seen = play("A record", 2., 7.5, |_, _| {});
        let (one, two) = (began(&seen, 1) - began(&seen, 0), began(&seen, 2) - began(&seen, 0));
        eprintln!("crossfade: {one:.2} {two:.2}");
        assert!((one - 2.).abs() < 0.35 && (two - 4.).abs() < 0.45);
        assert!(seen.iter().any(|(_, s)| s.crossfading));
        // No fade at all.
        let seen = play("", 0., 5., |_, _| {});
        eprintln!("neither: {:.2}", began(&seen, 1) - began(&seen, 0));
        assert!((began(&seen, 1) - began(&seen, 0) - 4.).abs() < 0.35);
        // The end of the list is the end.
        let seen = play("A record", 0., 13.5, |_, _| {});
        let last = &seen.last().unwrap().1;
        assert!(!last.playing && last.status.is_empty());
    }

    #[test]
    #[ignore = "needs a sound device"]
    fn the_next_song_always_fades_in() {
        let once = |at: f32, when: f32| at >= when && at < when + 0.021;
        let faded = |seen: &[(f32, State)], from: f32| seen.iter().filter(|(t, s)| *t >= from && s.crossfading).count() > 10;
        // Repeat all: from the last song into the first.
        let seen = play("", 1., 11., |e, at| {
            if once(at, 0.1) {
                let mut q = (*e.state().queue).clone();
                q.repeat = 1;
                let _ = e.send(Command::Queue(q));
            }
        });
        let back = seen.iter().find(|(t, s)| *t > 6. && s.queue.current == Some(0)).expect("it goes round").0;
        assert!(faded(&seen, back - 0.1), "and fades as it does");
        // Repeat one: into itself.
        let seen = play("", 1., 5., |e, at| {
            if once(at, 0.1) {
                let mut q = (*e.state().queue).clone();
                q.repeat = 2;
                let _ = e.send(Command::Queue(q));
            }
        });
        assert!(seen.iter().filter(|(t, _)| *t > 0.5).all(|(_, s)| s.queue.current == Some(0)), "it stays on the song");
        assert!(faded(&seen, 2.), "and fades into it");
        // Skipped by hand.
        let seen = play("", 2., 3., |e, at| {
            if once(at, 1.) {
                let _ = e.send(Command::Next);
            }
        });
        assert!(faded(&seen, 1.) && seen.last().unwrap().1.queue.current == Some(1));
    }

    #[test]
    #[ignore = "needs a sound device"]
    fn autoplay_goes_on_and_what_has_played_goes() {
        let once = |at: f32, when: f32| at >= when && at < when + 0.021;
        for crossfade in [0., 1.] {
            let seen = play("", crossfade, 16., |e, at| {
                // Two songs more, as autoplay would: the same tones under other names.
                for (n, when) in [(0, 0.3), (1, 5.)] {
                    if once(at, when) {
                        let more = e.state().queue.tracks.first().cloned().into_iter().map(|t| Track { id: format!("more{n}"), title: format!("More {n}"), ..t });
                        let _ = e.send(Command::Continue(more.collect()));
                    }
                }
            });
            let mut order: Vec<String> = Vec::new();
            for (_, s) in &seen {
                assert!(s.status.is_empty(), "{}", s.status);
                if let Some(t) = s.queue.current().filter(|_| s.playing)
                    && order.last() != Some(&t.title)
                {
                    order.push(t.title.clone());
                }
            }
            assert_eq!(order[..4], ["Tone 0", "Tone 1", "Tone 2", "More 0"], "crossfade {crossfade}");
            let after = seen.iter().rev().find(|(_, s)| s.queue.current().is_some_and(|t| t.title == "More 0")).unwrap();
            assert_eq!(after.1.queue.tracks[0].title, "Tone 2", "only the song before it stays");
        }
    }

    #[test]
    #[ignore = "needs a sound device"]
    fn a_song_that_cannot_be_played_is_passed_over() {
        let once = |at: f32, when: f32| at >= when && at < when + 0.021;
        for crossfade in [0., 1.] {
            let seen = play("", crossfade, 7.5, |e, at| {
                if once(at, 0.1) {
                    let mut q = (*e.state().queue).clone();
                    q.tracks[1].location = "Z:/rillune/not-here.flac".into();
                    let _ = e.send(Command::Queue(q));
                }
            });
            let end = &seen.last().unwrap().1;
            assert!(end.playing && end.queue.current == Some(2), "crossfade {crossfade}: {:?} {}", end.queue.current, end.status);
            assert!(end.status.contains("Tone 1"), "it says which: {}", end.status);
        }
        // Picked by hand it is not skipped: the listener is told why.
        let seen = play("", 1., 2., |e, at| {
            if once(at, 0.1) {
                let mut q = (*e.state().queue).clone();
                q.tracks[1].location = "Z:/rillune/not-here.flac".into();
                let _ = e.send(Command::Queue(q));
            }
            if once(at, 0.6) {
                let _ = e.send(Command::Select(1));
            }
        });
        let end = &seen.last().unwrap().1;
        assert!(!end.playing && end.queue.current == Some(1) && !end.status.is_empty());
    }

    #[test]
    #[ignore = "needs a sound device"]
    fn a_fade_takes_whatever_is_done_to_it() {
        let once = |at: f32, when: f32| at >= when && at < when + 0.021;
        // Paused in the middle of it, nothing moves; then it goes on.
        let seen = play("", 2., 7., |e, at| {
            if once(at, 2.8) {
                let _ = e.send(Command::Pause);
            }
            if once(at, 4.8) {
                let _ = e.send(Command::Play);
            }
        });
        let at = |t: f32| seen.iter().find(|(x, _)| *x >= t).unwrap().1.clone();
        let (a, b) = (at(3.4), at(4.6));
        assert!((a.position - b.position).abs() < 0.05, "{} {}", a.position, b.position);
        assert_eq!(a.queue.current, Some(1));
        assert!(!b.playing && at(6.).playing && at(6.).position > b.position);
        // A seek in the middle of it plays the new song alone, from there.
        let seen = play("", 2., 4., |e, at| {
            if once(at, 2.8) {
                let _ = e.send(Command::Seek(1.5));
            }
        });
        let end = &seen.last().unwrap().1;
        assert!(end.queue.current.is_some_and(|i| i >= 1) && end.playing);
        assert!(seen.iter().filter(|(t, _)| *t > 2.9 && *t < 3.2).all(|(_, s)| !s.crossfading));
        // Skipping, faster, slower, turning the fade off and on again, over and over.
        let seen = play("", 3., 6., |e, at| {
            let n = (at * 50.) as usize;
            let _ = match n % 11 {
                0 => e.send(Command::Next),
                3 => e.send(Command::Seek(3.2)),
                5 => e.send(Command::Settings(Settings { volume: 0., crossfade: (n % 4) as f32, speed: 0.5 + (n % 7) as f32 / 4., ..Settings::default() })),
                7 => e.send(Command::Previous),
                9 => e.send(Command::Toggle),
                _ => Ok(()),
            };
        });
        assert!(seen.iter().all(|(_, s)| s.position.is_finite() && s.position <= s.duration + 1.));
    }

    #[test]
    fn a_higher_speed_is_faster_and_keeps_its_pitch() {
        let mut wrong = Vec::new();
        for (kind, span) in [("no spans", None), ("spans", Some(2304))] {
            for rate in [44100, 48000] {
                for live in [false, true] {
                    for speed in [0.75, 1., 1.5] {
                        let what = format!("{kind} {rate} Hz live={live} speed={speed}");
                        let (sound, clock) = hear(true, span, rate, speed, live);
                        let tempo = clicks_per_second(&sound);
                        // A second at the old speed first when it moves while playing,
                        // then one to settle and four heard.
                        let want = if live { 1. } else { 0. } + 5. * speed;
                        let tone = pitch(&hear(false, span, rate, speed, live).0);
                        eprintln!("{what}: {tempo:.2} clicks/s (want {:.2}), {tone:.0} Hz (want 440), clock {clock:.2} (want {want:.2})", 2. * speed);
                        if (clock - want).abs() > 0.3 || (tempo - 2. * speed).abs() > 0.3 || (tone - 440.).abs() > 15. {
                            wrong.push(what);
                        }
                    }
                }
            }
        }
        assert!(wrong.is_empty(), "wrong: {wrong:#?}");
    }
}

/// Automix through the whole engine, on songs that were made up for it.
#[cfg(test)]
#[path = "mix/played.rs"]
mod automix;
