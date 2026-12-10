//! The update, from the news that there is one to the new Rillune opening: a look at GitHub
//! twice a day, one window, one press. rillune_core::updater puts it in place.

use crate::{App, AppWindow, Nav, Updater, UpdateLine, shared};
use rillune_core::{
    integrations::unix_now,
    update::{self, Release},
    updater,
};
use slint::{ComponentHandle, ModelRc, VecModel};
use std::{
    cell::RefCell,
    rc::Rc,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

/// How far a download is, and whether it is wanted no more.
#[derive(Clone, Debug, Default)]
pub(crate) struct Going {
    bytes: Arc<Mutex<(u64, u64)>>,
    stop: Arc<AtomicBool>,
}

#[derive(Clone, Default)]
pub(crate) enum Update {
    #[default]
    Idle,
    Checking,
    Latest,
    /// It is out, and its package for this computer is still being made.
    Soon(String),
    Available(Release),
    Downloading(Going, Release),
    Installing(Release),
    Restarting(Release),
    /// What went wrong, and with what: nothing, if it was the look itself.
    Failed(String, Option<Release>),
}

impl Update {
    pub fn moving(&self) -> bool {
        matches!(self, Update::Checking | Update::Downloading(..) | Update::Installing(_) | Update::Restarting(_))
    }
    /// The line and the button in Settings.
    pub fn row(&self, looks: bool) -> (String, &'static str) {
        match self {
            Update::Idle if looks => ("Looks for a new version twice a day.".into(), "Check now"),
            Update::Idle => ("Automatic checks are off.".into(), "Check now"),
            Update::Checking => ("Looking for a new version…".into(), ""),
            Update::Latest => (format!("Rillune {} is the latest version.", update::current()), "Check now"),
            Update::Soon(v) => (format!("Rillune {v} is out. Its package for this computer is still being made."), "Check now"),
            Update::Available(r) => (format!("Rillune {} is here.", r.version), "Update"),
            Update::Downloading(_, r) => (format!("Getting Rillune {}…", r.version), "Show"),
            Update::Installing(r) | Update::Restarting(r) => (format!("Putting Rillune {} in place…", r.version), "Show"),
            Update::Failed(why, None) => (format!("The last look did not work: {why}"), "Check now"),
            Update::Failed(why, Some(_)) => (format!("The update did not work: {why}"), "Try again"),
        }
    }
}

fn say(ui: &AppWindow, text: impl AsRef<str>) {
    ui.global::<Nav>().invoke_say(shared(text.as_ref()));
}

/// What the window shows of it.
pub(crate) fn fill(ui: &AppWindow, app: &App) {
    let g = ui.global::<Updater>();
    if !g.get_shown() {
        return;
    }
    let mb = |b: u64| b as f64 / 1_048_576.;
    match &app.prefs.update {
        Update::Available(r) => {
            g.set_stage(0);
            about(ui, r);
        }
        Update::Downloading(going, r) => {
            let (done, total) = going.bytes.lock().map(|p| *p).unwrap_or_default();
            g.set_stage(1);
            // The last part of the bar belongs to putting it in place.
            g.set_part(if total > 0 { done as f32 / total as f32 * 0.9 } else { 0. });
            g.set_words(shared(&if total > 0 { format!("{:.1} of {:.1} MB", mb(done), mb(total)) } else { format!("Rillune {}", r.version) }));
        }
        Update::Installing(_) => {
            g.set_stage(2);
            g.set_part(0.94);
            g.set_words(shared(match updater::way().warns() {
                "" => "It is checked and unpacked. This takes a moment.",
                warns => warns,
            }));
        }
        Update::Restarting(_) => {
            g.set_stage(3);
            g.set_part(1.);
            g.set_words(shared("Rillune closes and opens again by itself."));
        }
        Update::Failed(why, Some(r)) => {
            g.set_stage(4);
            g.set_words(shared(why));
            g.set_version(shared(&r.version));
        }
        _ => g.set_shown(false),
    }
}

fn about(ui: &AppWindow, r: &Release) {
    let g = ui.global::<Updater>();
    g.set_version(shared(&r.version));
    g.set_now(shared(update::current()));
    let story: Vec<_> = r.story().into_iter().map(|(kind, text)| UpdateLine { kind: i32::from(kind), text: shared(&text) }).collect();
    g.set_story(ModelRc::new(VecModel::from(story)));
}

pub(crate) fn open(ui: &AppWindow, app: &App) {
    ui.global::<Updater>().set_shown(true);
    fill(ui, app);
}

/// Look for a release. `asked` is a press of the button: it says when there is none.
pub(crate) fn check(app: &mut App, asked: bool) {
    if app.prefs.update.moving() {
        return;
    }
    app.prefs.update = Update::Checking;
    app.prefs.away(move || {
        let found = update::latest().map_err(|e| e.to_string());
        Box::new(move |ui, app| {
            app.settings.update_looked(found.is_ok(), unix_now());
            app.prefs.update = match found {
                Ok(Some(r)) if !r.here() => {
                    if asked {
                        say(ui, format!("Rillune {} is out. Its package for this computer is still being made.", r.version));
                    }
                    Update::Soon(r.version)
                }
                Ok(Some(r)) if asked || r.version != app.settings.update_skipped => Update::Available(r),
                Ok(_) => {
                    if asked {
                        say(ui, "Rillune is up to date.");
                    }
                    Update::Latest
                }
                Err(e) => {
                    if asked {
                        say(ui, format!("Could not look for updates: {e}"));
                    }
                    Update::Failed(e, None)
                }
            };
            if let Update::Available(r) = &app.prefs.update {
                // Its window comes by itself once for a version; after that a line says so.
                let first = app.slim.update_told != r.version;
                let version = r.version.clone();
                let nav = ui.global::<Nav>();
                if asked || first && !nav.get_mini() && !ui.global::<crate::Welcome>().get_shown() {
                    app.slim.update_told = version;
                    open(ui, app);
                } else {
                    say(ui, format!("Rillune {version} is here."));
                    nav.set_toast_action(shared("Update"));
                }
            }
            app.save();
        })
    });
}

/// The look when it is on and due: at the start, and every ten minutes asked again while
/// Rillune is open, which also finds a computer that slept over the time.
pub(crate) fn check_soon(app: &mut App, starting: bool) {
    let s = &app.settings;
    if s.auto_update && !s.offline && std::env::var_os("RILLUNE_NO_SYSTEM").is_none() && s.update_due(unix_now(), starting) {
        check(app, false);
    }
}

/// The press: download, check, put in place, open the new one.
fn go(app: &mut App) {
    let release = match &app.prefs.update {
        Update::Available(r) | Update::Failed(_, Some(r)) => r.clone(),
        _ => return,
    };
    let going = Going::default();
    if let Ok(mut b) = going.bytes.lock() {
        *b = (0, release.installer.as_ref().map_or(0, |i| i.size));
    }
    app.prefs.update = Update::Downloading(going.clone(), release.clone());
    let sender = app.prefs.sender.clone();
    app.prefs.away(move || {
        let done = update::download(&release, &update::download_dir(), |done, total| {
            if let Ok(mut b) = going.bytes.lock() {
                *b = (done, total);
            }
            !going.stop.load(Ordering::Relaxed)
        })
        .and_then(|file| {
            let r = release.clone();
            let _ = sender.send(Box::new(move |ui, app: &mut App| {
                app.prefs.update = Update::Installing(r);
                fill(ui, app);
            }));
            crate::wake();
            updater::install(&file, &updater::way())
        });
        let stopped = going.stop.load(Ordering::Relaxed);
        Box::new(move |ui, app| {
            match done {
                Ok(restart) => {
                    app.prefs.update = Update::Restarting(release);
                    fill(ui, app);
                    app.save();
                    // Long enough to be read, and for what is saved to be on the disk.
                    let weak = ui.as_weak();
                    let restart = RefCell::new(Some(restart));
                    slint::Timer::single_shot(Duration::from_millis(700), move || {
                        let Some(r) = restart.borrow_mut().take() else { return };
                        match r.go() {
                            Ok(()) => {
                                let _ = slint::quit_event_loop();
                            }
                            Err(e) => {
                                if let Some(ui) = weak.upgrade() {
                                    say(&ui, e.to_string());
                                    ui.global::<Updater>().set_shown(false);
                                }
                            }
                        }
                    });
                    return;
                }
                Err(_) if stopped => app.prefs.update = Update::Available(release),
                Err(e) => {
                    app.prefs.update = Update::Failed(format!("{e}"), Some(release));
                    if !ui.global::<Updater>().get_shown() {
                        say(ui, format!("The update did not work: {e}"));
                    }
                }
            }
            fill(ui, app);
        })
    });
}

pub(crate) fn wire(ui: &AppWindow, app: &Rc<RefCell<App>>) {
    let g = ui.global::<Updater>();
    let with = |app: &Rc<RefCell<App>>, work: fn(&AppWindow, &mut App)| {
        let (a, weak) = (app.clone(), ui.as_weak());
        move || {
            if let (Some(ui), Ok(mut app)) = (weak.upgrade(), a.try_borrow_mut()) {
                work(&ui, &mut app);
                crate::prefs::fill(&ui, &mut app);
            }
        }
    };
    g.on_go(with(app, |ui, app| {
        go(app);
        fill(ui, app);
    }));
    g.on_later(with(app, |ui, _| ui.global::<Updater>().set_shown(false)));
    g.on_cancel(with(app, |_, app| {
        if let Update::Downloading(going, _) = &app.prefs.update {
            going.stop.store(true, Ordering::Relaxed);
        }
    }));
    g.on_skip(with(app, |ui, app| {
        if let Update::Available(r) = &app.prefs.update {
            app.settings.update_skipped = r.version.clone();
            app.prefs.update = Update::Latest;
            app.save();
        }
        ui.global::<Updater>().set_shown(false);
    }));
    let a = app.clone();
    let timer = slint::Timer::default();
    timer.start(slint::TimerMode::Repeated, Duration::from_secs(10 * 60), move || {
        if let Ok(mut app) = a.try_borrow_mut() {
            check_soon(&mut app, false);
        }
    });
    // As long as the window is.
    std::mem::forget(timer);
}

/// A made-up release, for the pictures.
pub(crate) fn pictured(ui: &AppWindow, app: &mut App, stage: i32) {
    let release = Release {
        version: "0.4.1".into(),
        notes: include_str!("../../../packaging/release-0.4.1.md").into(),
        page: String::new(),
        installer: None,
        checksum: None,
    };
    let going = Going::default();
    if let Ok(mut b) = going.bytes.lock() {
        *b = (11_300_000, 18_400_000);
    }
    ui.global::<Updater>().set_shown(true);
    app.prefs.update = Update::Available(release.clone());
    fill(ui, app);
    app.prefs.update = match stage {
        1 => Update::Downloading(going, release),
        2 => Update::Installing(release),
        3 => Update::Restarting(release),
        4 => Update::Failed("It was not allowed, so nothing has changed.".into(), Some(release)),
        _ => Update::Available(release),
    };
    fill(ui, app);
}
