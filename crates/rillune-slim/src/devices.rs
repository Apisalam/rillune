//! "Play on": the outputs of this computer and the devices on its network.

use crate::{App, AppWindow, DeviceRow, Devices, Player, shared};
use rillune_core::{
    audio::{Command, State},
    devices::{self, Device, Elsewhere, Looks, Output, Stage},
};
use slint::{ComponentHandle, ModelRc, VecModel};
use std::{
    cell::RefCell,
    rc::Rc,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

/// Until a real one of each kind has been played on, they say so.
const NETWORK: &str = "On your network (experimental)";
/// How long a search for devices takes.
const LOOK: Duration = Duration::from_millis(4500);

#[derive(Default)]
pub(crate) struct Play {
    /// What answered, and when it last did: one that has gone is not offered for ever.
    found: Vec<(Device, Instant)>,
    outputs: Vec<Output>,
    /// What a search under way has found since it was last looked at.
    inbox: Arc<Mutex<Vec<Device>>>,
    looking: Option<Instant>,
    /// The device the window shows, and the last one that was played on.
    shown: Option<Elsewhere>,
    held: Option<Result<String, String>>,
    last: Option<Device>,
    /// How loud it was before it was muted.
    unmuted: f32,
    /// Nothing of it is real: the picture tour.
    pretended: bool,
}

fn icon(looks: Looks) -> i32 {
    match looks {
        Looks::Computer => 0,
        Looks::Speaker => 1,
        Looks::Headphones => 2,
        Looks::Tv => 3,
    }
}

fn look_around(app: &mut App) {
    // The outputs of this computer are there whether it is online or not.
    app.prefs.away(|| {
        let all = devices::outputs();
        Box::new(move |ui, app| {
            app.play.outputs = all;
            fill(ui, app);
        })
    });
    // Tests speak to no device of anybody's.
    if app.play.looking.is_some() || app.settings.offline || crate::outside::quiet() && std::env::var_os("RILLUNE_LOOK").is_none() {
        return;
    }
    app.play.looking = Some(Instant::now());
    let inbox = app.play.inbox.clone();
    let spawned = std::thread::Builder::new().name("rillune-look".into()).spawn(move || {
        devices::look(LOOK, |d| {
            inbox.lock().unwrap_or_else(|p| p.into_inner()).push(d);
            crate::wake();
        });
        crate::wake();
    });
    if spawned.is_err() {
        app.play.looking = None;
    }
}

fn fill(ui: &AppWindow, app: &App) {
    let g = ui.global::<Devices>();
    let there = app.play.shown.as_ref();
    let mut rows: Vec<DeviceRow> = Vec::new();
    let chosen = app.settings.device.as_str();
    // What the system would take by itself comes first, as the computer.
    let own = app.play.outputs.iter().find(|o| o.default);
    let current = app.play.outputs.iter().find(|o| o.id == chosen).or(own);
    let name = |o: &Output| if o.of.is_empty() { o.name.clone() } else { format!("{} ({})", o.name, o.of) };
    rows.push(DeviceRow {
        key: shared("here"),
        name: shared("This computer"),
        note: shared(&current.map(name).unwrap_or_else(|| "The system's own output".into())),
        icon: icon(Looks::Computer),
        on: there.is_none(),
        ..DeviceRow::default()
    });
    for (i, o) in app.play.outputs.iter().enumerate() {
        rows.push(DeviceRow {
            key: shared(&format!("output:{}", o.id)),
            section: shared(if i == 0 { "Outputs of this computer" } else { "" }),
            name: shared(&o.name),
            note: shared(&match (o.bluetooth, o.of.as_str()) {
                (true, "") => "Bluetooth".to_owned(),
                (true, of) => format!("Bluetooth, {of}"),
                (false, of) if o.default && chosen.is_empty() => if of.is_empty() { "The system's choice".into() } else { format!("{of}, the system's choice") },
                (false, of) => of.to_owned(),
            }),
            icon: icon(o.looks),
            bluetooth: o.bluetooth,
            tick: there.is_none() && current.is_some_and(|c| c.id == o.id),
            ..DeviceRow::default()
        });
    }
    // Elsewhere there is nothing to turn on: an ALSA `hw:` output is exclusive by itself, and
    // macOS mixes without touching the sound.
    if cfg!(windows) {
        let st = app.engine.state();
        let (note, bad) = match (app.settings.exclusive, there.is_some(), &st.exclusive) {
            (true, true, _) => ("On, for the outputs of this computer.".to_owned(), false),
            (true, _, Some(Ok(how))) => (format!("Held for Rillune alone, at {how}"), false),
            (true, _, Some(Err(why))) => (why.clone(), true),
            (true, ..) => ("Held for Rillune alone as soon as something plays.".to_owned(), false),
            _ => ("Each song at its own rate, straight to the output. Other programs go quiet.".to_owned(), false),
        };
        rows.push(DeviceRow { key: shared("exclusive"), name: shared("Exclusive mode"), note: shared(&note), toggle: true, tick: app.settings.exclusive, lost: bad, ..DeviceRow::default() });
    }
    let mut found: Vec<&Device> = app.play.found.iter().map(|(d, _)| d).collect();
    // The one that plays is there, whether it answers a search or not.
    if let (Some(e), Some(d)) = (there, &app.play.last)
        && e.id == d.id
        && !found.iter().any(|x| x.id == d.id)
    {
        found.push(d);
    }
    found.sort_by_key(|d| (d.name.to_lowercase(), d.id.clone()));
    let looking = app.play.looking.is_some();
    if found.is_empty() {
        rows.push(DeviceRow {
            section: shared(NETWORK),
            name: shared(if app.settings.offline { "Not while offline" } else if looking { "Looking" } else { "Nothing found" }),
            note: shared(if app.settings.offline {
                "Rillune does not look for devices in offline mode."
            } else if looking {
                "Televisions and speakers that know DLNA or Cast."
            } else {
                "They have to be on, and on the same network."
            }),
            quiet: true,
            ..DeviceRow::default()
        });
    }
    for (i, d) in found.iter().enumerate() {
        let on = there.filter(|e| e.id == d.id);
        rows.push(DeviceRow {
            key: shared(&format!("there:{}", d.id)),
            section: shared(if i == 0 { NETWORK } else { "" }),
            name: shared(&d.name),
            note: shared(match on.map(|e| &e.stage) {
                Some(Stage::Starting) => "Connecting",
                Some(Stage::Playing) => "Plays with your sound",
                Some(Stage::Resting) => "Ready",
                Some(Stage::Stopped) => "Stopped there",
                Some(Stage::Lost(_)) => "Does not answer",
                None if d.model.is_empty() || d.model == d.name => "Plays with your sound",
                None => &d.model,
            }),
            tag: shared(d.way.name()),
            icon: icon(d.looks),
            on: on.is_some(),
            lost: on.is_some_and(|e| matches!(e.stage, Stage::Lost(_))),
            starting: on.is_some_and(|e| e.stage == Stage::Starting),
            ..DeviceRow::default()
        });
    }
    g.set_rows(ModelRc::new(VecModel::from(rows)));
    g.set_looking(looking);
    let title = app.engine.state().queue.current().map(|t| t.title.clone()).unwrap_or_default();
    let place = there.map_or_else(|| "here".to_owned(), |e| format!("on {}", e.name));
    let does = if app.engine.state().playing { "plays" } else { "is paused" };
    g.set_words(shared(&if title.is_empty() { format!("Music plays {place}") } else { format!("{title} {does} {place}") }));
}

/// What has come of it since the last look.
pub(crate) fn look(ui: &AppWindow, app: &mut App, st: &State) {
    let g = ui.global::<Devices>();
    let new = std::mem::take(&mut *app.play.inbox.lock().unwrap_or_else(|p| p.into_inner()));
    let mut changed = !new.is_empty();
    for d in new {
        app.play.found.retain(|(x, _)| x.id != d.id);
        app.play.found.push((d, Instant::now()));
    }
    if app.play.looking.is_some_and(|at| at.elapsed() > LOOK + Duration::from_millis(400)) {
        app.play.looking = None;
        // What was there the last time and did not answer now has gone.
        app.play.found.retain(|(_, at)| at.elapsed() < LOOK * 3);
        changed = true;
    }
    if app.play.shown != st.elsewhere && !app.play.pretended {
        let was = std::mem::replace(&mut app.play.shown, st.elsewhere.clone());
        let lost = st.elsewhere.as_ref().and_then(|e| if let Stage::Lost(why) = &e.stage { Some((e.name.clone(), why.clone())) } else { None });
        let had = was.as_ref().is_some_and(|e| matches!(e.stage, Stage::Lost(_)));
        g.set_name(shared(st.elsewhere.as_ref().map_or("", |e| e.name.as_str())));
        g.set_icon(app.play.last.as_ref().map_or(1, |d| icon(d.looks)));
        g.set_away(lost.is_some());
        if let Some((_, why)) = lost.filter(|_| !had) {
            g.set_why(shared(&why));
            g.set_place(shared(&crate::songs::clock(f64::from(st.position))));
            g.set_lost(true);
            g.set_shown(false);
        } else if st.elsewhere.is_none() {
            g.set_lost(false);
        }
        let volume = st.elsewhere.as_ref().and_then(|e| e.volume);
        ui.global::<Player>().set_volume(volume.unwrap_or(if st.elsewhere.is_some() { 0.5 } else { app.settings.volume }));
        changed = true;
    }
    if app.play.held != st.exclusive {
        app.play.held.clone_from(&st.exclusive);
        changed = true;
    }
    if changed && g.get_shown() {
        fill(ui, app);
    }
}

/// The volume of the device, if one plays. Whether it was that.
pub(crate) fn volume(app: &App, v: f32) -> bool {
    let there = app.play.shown.is_some();
    if there {
        let _ = app.engine.send(Command::VolumeThere(v));
    }
    there
}
/// What muting makes of the device's volume, if one plays.
pub(crate) fn mute(app: &mut App) -> Option<f32> {
    let now = app.play.shown.as_ref()?.volume.unwrap_or(0.5);
    if now > 0. {
        app.play.unmuted = now;
    }
    let v = if now > 0. { 0. } else if app.play.unmuted > 0. { app.play.unmuted } else { 0.3 };
    let _ = app.engine.send(Command::VolumeThere(v));
    Some(v)
}

fn go(app: &mut App, device: Option<Device>) {
    if device.is_some() {
        app.play.last.clone_from(&device);
    }
    let _ = app.engine.send(Command::PlayOn(device.map(Box::new)));
}

/// Settings of the system, which are not Rillune's to make.
fn system(what: &str) {
    #[cfg(windows)]
    crate::outside::open(if what == "pair" { "ms-settings:bluetooth" } else { "ms-settings:sound" });
    #[cfg(target_os = "macos")]
    crate::outside::open(if what == "pair" { "x-apple.systempreferences:com.apple.Bluetooth" } else { "x-apple.systempreferences:com.apple.preference.sound" });
    #[cfg(all(not(windows), not(target_os = "macos")))]
    if !crate::outside::quiet() {
        let _ = std::process::Command::new("gnome-control-center").arg(if what == "pair" { "bluetooth" } else { "sound" }).spawn();
    }
}

pub(crate) fn wire(ui: &AppWindow, app: &Rc<RefCell<App>>) {
    let g = ui.global::<Devices>();
    let (a, weak) = (app.clone(), ui.as_weak());
    g.on_open(move || {
        let Some(ui) = weak.upgrade() else { return };
        let mut app = a.borrow_mut();
        let g = ui.global::<Devices>();
        let on = !g.get_shown();
        g.set_shown(on);
        if on {
            look_around(&mut app);
            fill(&ui, &app);
        }
    });
    let (a, weak) = (app.clone(), ui.as_weak());
    g.on_look(move || {
        let Some(ui) = weak.upgrade() else { return };
        let mut app = a.borrow_mut();
        look_around(&mut app);
        fill(&ui, &app);
    });
    let (a, weak) = (app.clone(), ui.as_weak());
    g.on_pick(move |key| {
        let Some(ui) = weak.upgrade() else { return };
        let mut app = a.borrow_mut();
        let there = app.play.shown.clone();
        if key == "exclusive" {
            app.settings.exclusive = !app.settings.exclusive;
            let _ = app.engine.send(Command::Settings(app.settings.clone()));
            app.save();
        } else if key == "here" {
            if there.is_some() {
                go(&mut app, None);
            }
        } else if let Some(id) = key.strip_prefix("output:") {
            if there.is_some() {
                go(&mut app, None);
            }
            // The system's own choice is followed wherever it goes.
            let own = app.play.outputs.iter().any(|o| o.id == id && o.default);
            app.settings.device = if own { String::new() } else { id.to_owned() };
            let _ = app.engine.send(Command::Settings(app.settings.clone()));
            app.save();
        } else if let Some(id) = key.strip_prefix("there:") {
            let on = there.is_some_and(|e| e.id == id && !matches!(e.stage, Stage::Lost(_)));
            let device = app.play.found.iter().map(|(d, _)| d).find(|d| d.id == id).cloned().or_else(|| app.play.last.clone().filter(|d| d.id == id));
            if !on && let Some(d) = device {
                go(&mut app, Some(d));
            }
        }
        fill(&ui, &app);
    });
    let (a, weak) = (app.clone(), ui.as_weak());
    g.on_again(move || {
        let Some(ui) = weak.upgrade() else { return };
        let mut app = a.borrow_mut();
        ui.global::<Devices>().set_lost(false);
        let device = app.play.last.clone();
        if device.is_some() {
            go(&mut app, device);
            let _ = app.engine.send(Command::Play);
        }
    });
    let (a, weak) = (app.clone(), ui.as_weak());
    g.on_here(move || {
        let Some(ui) = weak.upgrade() else { return };
        let mut app = a.borrow_mut();
        ui.global::<Devices>().set_lost(false);
        go(&mut app, None);
        let _ = app.engine.send(Command::Play);
    });
    g.on_system(|what| system(&what));
}

/// For the picture tour: devices no network has.
pub(crate) fn pretend(ui: &AppWindow, app: &mut App, on: bool) {
    let device = |id: &str, name: &str, looks, way| Device { id: id.into(), name: name.into(), model: String::new(), address: ([192, 168, 1, 9], 1).into(), looks, way };
    let output = |name: &str, of: &str, looks, bluetooth, default| Output { id: format!("{name} ({of})"), name: name.into(), of: of.into(), looks, bluetooth, default };
    app.play.outputs = vec![
        output("Headphones", "Focusrite USB", Looks::Headphones, false, true),
        output("Speakers", "Realtek Audio", Looks::Speaker, false, false),
        output("WH-1000", "", Looks::Headphones, true, false),
    ];
    app.play.found = vec![
        (device("a", "Kitchen", Looks::Speaker, devices::Way::Cast), Instant::now()),
        (device("b", "Living room TV", Looks::Tv, devices::Way::Dlna(Default::default())), Instant::now()),
    ];
    app.play.looking = None;
    app.play.pretended = true;
    app.play.last = Some(app.play.found[0].0.clone());
    app.play.shown = on.then(|| Elsewhere { id: "a".into(), name: "Kitchen".into(), stage: Stage::Playing, volume: Some(0.58) });
    let g = ui.global::<Devices>();
    g.set_name(shared(if on { "Kitchen" } else { "" }));
    fill(ui, app);
    g.set_shown(true);
}
