use crate::{
    dsp::{Clock, Effects, Parameters},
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
    /// Songs added to the end of whatever the queue is now, for autoplay, so a
    /// copy of the queue taken a moment ago never overwrites a skip.
    Append(Vec<Track>),
    /// Smart Shuffle's picks, mixed into whatever songs are still to come now.
    Suggest(Vec<Track>),
    Snapshot(mpsc::SyncSender<State>),
    Shutdown,
}
pub struct Engine {
    sender: mpsc::SyncSender<Command>,
    state: Arc<Mutex<State>>,
    pub updates: async_channel::Receiver<()>,
    thread: Option<std::thread::JoinHandle<()>>,
    levels: Arc<Mutex<Levels>>,
}
impl Engine {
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
        let thread = std::thread::Builder::new()
            .name("rillune-audio-owner".into())
            .spawn(move || {
                let mut owner = Owner::new(settings, queue, cache, levels);
                loop {
                    let message = if owner.busy() {
                        receive.recv_timeout(Duration::from_millis(20))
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
                    let mut view = shared
                        .lock()
                        .unwrap_or_else(|poisoned| poisoned.into_inner());
                    if owner.changed
                        || (owner.busy() && owner.published.elapsed() > Duration::from_millis(180))
                    {
                        owner.state.revision = view.revision + 1;
                        *view = owner.state.clone();
                        owner.changed = false;
                        owner.published = Instant::now();
                        let _ = updated.try_send(());
                    }
                }
                owner.stop();
            })
            .expect("create audio owner");
        Self {
            sender,
            state,
            updates,
            thread: Some(thread),
            levels: readout,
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
/// Where the players are mixed: the shared device rodio opens, or a device Rillune
/// holds in exclusive mode.
enum Output {
    Shared(MixerDeviceSink),
    Exclusive(crate::exclusive::Exclusive),
}
impl Output {
    fn mixer(&self) -> &rodio::mixer::Mixer {
        match self {
            Output::Shared(sink) => sink.mixer(),
            Output::Exclusive(e) => e.mixer(),
        }
    }
}
struct Owner {
    state: State,
    settings: Settings,
    effects: Arc<Mutex<Parameters>>,
    /// Where the current song is, kept by its effects.
    clock: Clock,
    levels: Arc<Mutex<Levels>>,
    output: Option<Output>,
    /// Why the device would not open in exclusive mode, said beside its name.
    exclusive_refused: Option<String>,
    player: Option<Player>,
    outgoing: Option<(Player, f32)>,
    cache: PathBuf,
    prepared: HashMap<String, Ready>,
    loader: Worker<(Vec<Track>, bool, crate::source::Quality, Tools)>,
    results: mpsc::Receiver<(u64, Prepared)>,
    version: u64,
    published: Instant,
    changed: bool,
    pending_seek: Option<f32>,
    pending_pause: bool,
    stream_error: Option<Arc<Mutex<String>>>,
    tools: Tools,
    current_decode: Option<crate::pcm::DecoderTask>,
    outgoing_decode: Option<crate::pcm::DecoderTask>,
}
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
                        Err(e) if out.is_empty() => return Err(e.to_string()),
                        Err(_) => break,
                    }
                }
                Ok(out)
            },
        );
        Self {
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
            cache,
            prepared: HashMap::new(),
            loader,
            results,
            version: 0,
            published: Instant::now(),
            changed: true,
            pending_seek: None,
            pending_pause: false,
            stream_error: None,
            exclusive_refused: None,
            tools: output_tools,
            current_decode: None,
            outgoing_decode: None,
        }
    }
    fn busy(&self) -> bool {
        self.state.playing || self.state.loading
    }
    /// The loudness the slider asks for. Ears hear loudness on a log scale, so a
    /// slider that set the gain directly was already loud a few steps from the left.
    /// A cubic curve, as most desktop mixers use, puts half way at about -18 dB.
    fn gain(&self) -> f32 {
        perceived(self.settings.volume)
    }
    fn speed(&self) -> f32 {
        // Pitch is the shifter's business (dsp::Shifter), so the playback rate is
        // the speed alone.
        self.settings.speed.clamp(0.4, 2.5)
    }
    fn source_position(&self) -> f32 {
        self.player.as_ref().map_or(self.state.queue.position, |_| {
            self.clock.seconds()
        })
    }
    /// The output, opened if it is not. In exclusive mode a song at another sample
    /// rate reopens the device at that rate, so it plays at its own; a crossfade
    /// across two rates is let go for it.
    fn output(&mut self, rate: u32) -> Result<()> {
        if let Some(Output::Exclusive(e)) = &self.output
            && (e.failed() || (rate > 0 && e.format.rate != rate))
        {
            self.outgoing.take();
            self.outgoing_decode.take();
            self.output = None;
        }
        if self.output.is_none() && self.settings.exclusive {
            match crate::exclusive::open(&self.settings.device, rate) {
                Ok(e) => {
                    let name = if self.settings.device.is_empty() { "System default" } else { &self.settings.device };
                    self.state.device = format!("{name} ({})", e.format.describe());
                    self.output = Some(Output::Exclusive(e));
                    return Ok(());
                }
                // A device that will not be held alone still plays, shared, and says why.
                Err(e) => self.exclusive_refused = Some(e.to_string()),
            }
        }
        if self.output.is_none() {
            use rodio::cpal::traits::{DeviceTrait, HostTrait};
            let host = rodio::cpal::default_host();
            let device = if self.settings.device.is_empty() {
                host.default_output_device()
            } else {
                host.output_devices()?.find(|d| {
                    d.description()
                        .is_ok_and(|s| s.name() == self.settings.device)
                })
            }
            .context("Audio output is unavailable. Choose an available device in Settings.")?;
            self.state.device = device
                .description()
                .map(|v| v.name().to_string())
                .unwrap_or_default();
            if self.settings.exclusive
                && let Some(why) = self.exclusive_refused.take()
            {
                self.state.device = format!("{} (shared: {why})", self.state.device);
            }
            let mut sink = DeviceSinkBuilder::from_device(device)?.open_sink_or_fallback()?;
            // Quitting should be quiet. rodio warns when the sink it opened is
            // dropped, which is exactly what happens on a normal exit.
            sink.log_on_drop(false);
            self.output = Some(Output::Shared(sink));
        }
        Ok(())
    }
    fn quality(&self) -> crate::source::Quality {
        crate::source::Quality::from_setting(&self.settings.quality)
    }
    /// The decoder for a recording that is still arriving: the native decoders read
    /// the growing file through a thread of their own, so the device never waits.
    fn streamed(ready: &Ready) -> Result<Option<crate::stream::Buffered>> {
        let Some(progress) = ready.progress.clone().filter(|p| !p.done()) else {
            return Ok(None);
        };
        let reader = crate::stream::Growing::open(progress.clone())?;
        let mut builder = Decoder::builder()
            .with_data(reader)
            .with_seekable(true)
            .with_gapless(true);
        if let Some(total) = progress.total() {
            builder = builder.with_byte_len(total);
        }
        let mime = ready.mime.to_ascii_lowercase();
        if mime.contains("mp4") {
            builder = builder.with_hint("m4a").with_mime_type("audio/mp4");
        } else if mime.contains("flac") {
            builder = builder.with_hint("flac").with_mime_type("audio/flac");
        } else if mime.contains("mpeg") {
            builder = builder.with_hint("mp3").with_mime_type("audio/mpeg");
        }
        let decoder = builder
            .build()
            .map_err(|e| anyhow::anyhow!("The recording could not be read as it arrived: {e}"))?;
        Ok(Some(crate::stream::Buffered::new(
            decoder,
            ready.track.duration,
        )?))
    }
    fn open(&mut self, ready: Ready, gain: f32) -> Result<()> {
        let track = ready.track.clone();
        let mut decode_task = None;
        let streamed = match Self::streamed(&ready) {
            Ok(s) => s,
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
        let decoder: Box<dyn Source<Item = f32> + Send> = if let Some(s) = streamed {
            self.stream_error = Some(s.error());
            Box::new(s)
        } else {
            match Decoder::try_from(File::open(&path)?) {
                Ok(decoder) => {
                    self.stream_error = None;
                    Box::new(decoder)
                }
                Err(_) => {
                    let (pcm, task) =
                        crate::pcm::Pcm::new(&self.tools.ffmpeg, &path, track.duration)?;
                    decode_task = Some(task);
                    self.stream_error = Some(pcm.error());
                    Box::new(pcm)
                }
            }
        };
        let duration = decoder
            .total_duration()
            .map(|d| d.as_secs_f32())
            .unwrap_or(track.duration as f32);
        self.output(decoder.sample_rate().get())?;
        let sink = self.output.as_ref().ok_or_else(|| {
            anyhow::anyhow!("Audio output is unavailable. Choose an available device in Settings.")
        })?;
        let player = Player::connect_new(sink.mixer());
        player.set_volume(gain);
        // Each song keeps its own clock: in a crossfade the old one is still running.
        self.clock = Clock::default();
        player.append(
            Effects::new(decoder, self.effects.clone(), self.levels.clone()).with_clock(self.clock.clone()),
        );
        let seek = self
            .pending_seek
            .take()
            .unwrap_or_default()
            .clamp(0., duration);
        if seek > 0. {
            player.try_seek(Duration::from_secs_f32(seek))?;
        }
        let paused = std::mem::take(&mut self.pending_pause);
        if paused {
            player.pause();
        }
        self.player = Some(player);
        self.current_decode = decode_task;
        self.state.duration = duration;
        self.state.position = seek;
        self.state.playing = !paused;
        self.state.loading = false;
        self.state.status.clear();
        if let Some(i) = self.state.queue.current {
            Arc::make_mut(&mut self.state.queue).tracks[i] = track;
        }
        Ok(())
    }
    fn select(&mut self, i: usize) {
        if i >= self.state.queue.tracks.len() {
            return;
        }
        self.loader.cancel();
        self.player.take();
        self.outgoing.take();
        self.current_decode.take();
        self.outgoing_decode.take();
        Arc::make_mut(&mut self.state.queue).current = Some(i);
        Arc::make_mut(&mut self.state.queue).position = 0.;
        self.pending_seek = None;
        self.pending_pause = false;
        self.state.position = 0.;
        self.state.duration = self.state.queue.tracks[i].duration as f32;
        self.state.status.clear();
        self.state.playing = false;
        self.state.loading = true;
        let t = self.state.queue.tracks[i].clone();
        if let Some(ready) = self.prepared.get(&t.id).cloned() {
            let written = ready.path.clone();
            let track = ready.track.clone();
            if let Err(e) = self.open(ready, self.gain()) {
                self.fail(Self::load_message(&track, &written, &e))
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
                self.open(Ready::file(t.clone(), written.clone()), self.gain())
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
    fn preload(&mut self) {
        let Some(i) = self.state.queue.current else {
            return;
        };
        let next: Vec<_> = self
            .state
            .queue
            .tracks
            .iter()
            .skip(i + 1)
            .take(2)
            .cloned()
            .collect();
        let mut keep: Vec<_> = next.iter().map(|t| t.id.clone()).collect();
        keep.push(self.state.queue.tracks[i].id.clone());
        self.prepared.retain(|id, ready| {
            let kept = keep.contains(id);
            // A download nobody will play stops, rather than spending the network on
            // a song the listener skipped past.
            if !kept && let Some(p) = &ready.progress {
                p.abandon();
            }
            kept
        });
        let missing: Vec<_> = next
            .into_iter()
            .filter(|t| {
                !t.is_local() && !self.settings.offline && !self.prepared.contains_key(&t.id)
            })
            .collect();
        if !missing.is_empty() {
            self.version = self
                .loader
                .submit((missing, self.settings.offline, self.quality(), self.tools.clone()));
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
        error.to_string()
    }
    fn fail(&mut self, error: String) {
        self.state.status = error;
        self.state.loading = false;
        self.state.playing = false;
        self.changed = true;
    }
    fn stop(&mut self) {
        Arc::make_mut(&mut self.state.queue).position = 0.;
        self.loader.cancel();
        self.player.take();
        self.outgoing.take();
        self.current_decode.take();
        self.outgoing_decode.take();
        self.output.take();
        self.prepared.clear();
        self.state.playing = false;
        self.state.loading = false;
        self.state.crossfading = false;
        self.state.position = 0.;
        self.changed = true;
        self.pending_seek = None;
        self.pending_pause = false;
    }
    fn command(&mut self, command: Command) {
        match command {
            Command::Choose(tracks, i) => {
                let queue = Arc::make_mut(&mut self.state.queue);
                let start = queue.choose(tracks, i);
                self.select(start);
            }
            Command::Select(i) => self.select(i),
            Command::Play => {
                self.pending_pause = false;
                if let Some(p) = &self.player {
                    p.play();
                    if let Some((p, _)) = &self.outgoing {
                        p.play()
                    }
                    self.state.playing = true;
                } else if !self.state.loading && !self.state.queue.tracks.is_empty() {
                    let seek = self.state.queue.position;
                    self.select(self.state.queue.current.unwrap_or(0));
                    if self.state.loading {
                        self.pending_seek = Some(seek)
                    } else if seek > 0. {
                        self.command(Command::Seek(seek));
                    }
                }
            }
            Command::Pause => {
                if self.state.loading {
                    self.pending_pause = true;
                }
                if let Some(p) = &self.player {
                    p.pause()
                }
                if let Some((p, _)) = &self.outgoing {
                    p.pause()
                }
                self.state.playing = false;
            }
            Command::Toggle => self.command(if self.state.playing {
                Command::Pause
            } else {
                Command::Play
            }),
            Command::Stop => self.stop(),
            Command::Next => {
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
                    self.select(i.saturating_sub(1));
                }
            }
            Command::Seek(pos) => {
                self.outgoing.take();
                self.outgoing_decode.take();
                if pos.is_finite()
                    && let Some(p) = &self.player
                {
                    p.set_volume(self.gain());
                    if let Err(e) = p.try_seek(Duration::from_secs_f32(
                        pos.clamp(0., self.state.duration),
                    )) {
                        self.state.status = e.to_string();
                    }
                }
            }
            Command::Volume(v) => {
                if v.is_finite() {
                    self.settings.volume = v.clamp(0., 1.);
                    if self.outgoing.is_none()
                        && let Some(p) = &self.player
                    {
                        p.set_volume(self.gain())
                    }
                }
            }
            Command::Settings(settings) => {
                crate::better::set(settings.best_copy);
                let pos = self.source_position();
                let paused = !self.state.playing;
                // A new device, or exclusive mode turned on or off, reopens the
                // output and carries on at the same place.
                let change_device = settings.device != self.settings.device
                    || settings.exclusive != self.settings.exclusive;
                // Tool paths and the browser sign-in apply to the next song at once,
                // rather than after a restart.
                if settings.yt_dlp != self.settings.yt_dlp
                    || settings.ffmpeg != self.settings.ffmpeg
                    || settings.cookies != self.settings.cookies
                {
                    self.tools = Tools::discover(&settings.yt_dlp, &settings.ffmpeg)
                        .with_cookies(&settings.cookies);
                }
                self.settings = settings;
                *self
                    .effects
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner()) =
                    Parameters::from(&self.settings);
                if change_device {
                    let i = self.state.queue.current;
                    self.stop();
                    if let Some(i) = i {
                        self.select(i);
                        if self.state.loading {
                            self.pending_seek = Some(pos);
                            self.pending_pause = paused;
                        } else {
                            self.command(Command::Seek(pos));
                            if paused {
                                self.command(Command::Pause);
                            }
                        }
                    }
                } else if let Some(p) = &self.player {
                    if self.outgoing.is_none() {
                        p.set_volume(self.gain());
                    }
                }
            }
            Command::Queue(queue) => {
                self.state.queue = Arc::new(queue);
                self.preload();
            }
            Command::Append(tracks) => {
                let queue = Arc::make_mut(&mut self.state.queue);
                let room = 5000usize.saturating_sub(queue.tracks.len());
                // Another upload of a song already in the queue is the same song again.
                let held: std::collections::HashSet<String> =
                    queue.tracks.iter().map(crate::recommend::song_key).collect();
                let fresh = crate::recommend::unique(tracks)
                    .into_iter()
                    .filter(|t| t.is_local() || !held.contains(&crate::recommend::song_key(t)));
                queue.tracks.extend(fresh.take(room));
                self.preload();
            }
            Command::Suggest(picks) => {
                let mut rng = fastrand::Rng::new();
                if Arc::make_mut(&mut self.state.queue).add_suggestions(picks, &mut rng) > 0 {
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
    fn poll(&mut self) {
        while let Ok((v, result)) = self.results.try_recv() {
            if v != self.version {
                continue;
            }
            match result {
                Ok(values) => {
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
                            if let Err(e) = self.open(ready, self.gain()) {
                                self.fail(Self::load_message(&t, &written, &e))
                            } else {
                                self.preload()
                            }
                        }
                    }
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
                Err(_) => {}
            }
        }
        self.state.position = self.source_position();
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
            self.player.take();
            self.outgoing.take();
            self.current_decode.take();
            self.outgoing_decode.take();
            self.stream_error = None;
            self.fail(error);
        }
        if let Some((out, seconds)) = &self.outgoing {
            let ratio = (self.state.position / self.speed() / seconds).clamp(0., 1.);
            out.set_volume(self.gain() * (1. - ratio));
            if let Some(p) = &self.player {
                p.set_volume(self.gain() * ratio)
            }
            if ratio >= 1. || out.empty() {
                self.outgoing.take();
                self.outgoing_decode.take();
                if let Some(p) = &self.player {
                    p.set_volume(self.gain())
                }
            }
        } else if self.state.playing && self.settings.crossfade > 0. {
            let remaining = (self.state.duration - self.state.position) / self.speed();
            let fade = self
                .settings
                .crossfade
                .min(self.state.duration / self.speed() / 2.);
            if remaining > 0.08
                && remaining <= fade
                && let Some(i) = self
                    .state
                    .queue
                    .next(true)
                    .filter(|i| Some(*i) != self.state.queue.current)
            {
                let t = self.state.queue.tracks[i].clone();
                let prepared = if t.is_local() {
                    Some(Ready::file(t.clone(), PathBuf::from(&t.location)))
                } else {
                    self.prepared.get(&t.id).cloned()
                };
                if let Some(ready) = prepared {
                    let outgoing = self.player.take();
                    let outgoing_decode = self.current_decode.take();
                    let old = self.state.queue.current;
                    let duration = self.state.duration;
                    Arc::make_mut(&mut self.state.queue).current = Some(i);
                    match self.open(ready, 0.) {
                        Ok(()) => {
                            self.outgoing = outgoing.map(|p| (p, remaining));
                            self.outgoing_decode = outgoing_decode;
                            self.preload();
                            self.changed = true;
                        }
                        Err(_) => {
                            self.player = outgoing;
                            self.current_decode = outgoing_decode;
                            Arc::make_mut(&mut self.state.queue).current = old;
                            self.state.duration = duration;
                        }
                    }
                }
            }
        }
        if self.state.playing && self.player.as_ref().is_some_and(|p| p.empty()) {
            if let Some(i) = self.state.queue.next(true) {
                self.select(i)
            } else {
                self.stop();
            }
        }
        self.state.crossfading = self.outgoing.is_some();
    }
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

#[cfg(test)]
mod tests {
    use super::*;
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
}

/// The gain for a slider position between 0 and 1.
pub fn perceived(volume: f32) -> f32 {
    volume.clamp(0., 1.).powi(3)
}

#[cfg(test)]
mod curve_tests {
    use super::perceived;

    #[test]
    fn the_volume_slider_follows_the_ear() {
        assert_eq!(perceived(0.), 0.);
        assert_eq!(perceived(1.), 1.);
        // Half way is about -18 dB, a tenth is about -60 dB: quiet at the left end.
        let half = 20. * perceived(0.5).log10();
        assert!((-19. ..-17.).contains(&half), "{half}");
        assert!(perceived(0.1) <= 0.001 + f32::EPSILON);
    }
}

/// What the listener hears when the speed moves, measured at the far end of the same
/// chain a song plays through: decoder, effects, player, mixer.
#[cfg(test)]
mod speed_tests {
    use crate::dsp::{Effects, Parameters};
    use rodio::{Player, Source};
    use std::sync::{Arc, Mutex};
    use std::time::Duration;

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
