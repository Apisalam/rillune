//! Classic's window, in Slint: its software renderer paints the strips of the picture, and
//! says what the pointer, the wheel and the keys do. What Slint has no word for comes from
//! winit underneath: dropped files, whether the window is in front, and being put away.

use crate::{
    Exit,
    player::{Lite, Pane, Stroke},
    skin::{ROW, WIDTH},
    strips::{STRIP, Strips},
};
use slint::{
    ComponentHandle, Timer, TimerMode,
    platform::Key,
    winit_030::{
        CustomApplicationHandler, EventResult, WinitWindowAccessor,
        winit::{
            dpi::LogicalPosition,
            event::{MouseScrollDelta, WindowEvent},
            event_loop::ActiveEventLoop,
            window::{Icon, Window, WindowAttributes, WindowId},
        },
    },
};
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Instant,
};

slint::include_modules!();

impl Pane for slint::Weak<Classic> {
    fn scale(&self) -> f64 {
        self.upgrade().and_then(|ui| ui.window().with_winit_window(|w| w.scale_factor()).or(Some(f64::from(ui.window().scale_factor())))).unwrap_or(1.)
    }
    fn screen(&self) -> Option<u32> {
        self.upgrade()?.window().with_winit_window(|w| w.current_monitor().map(|m| m.size().height)).flatten()
    }
    fn resize(&self, dot: u32, high: i32) {
        // The window follows: what it shows is the smallest and the largest it may be.
        if let Some(ui) = self.upgrade() {
            ui.set_dot(dot as i32);
            ui.set_high(high);
        }
    }
    fn place(&self) -> Option<[f64; 4]> {
        self.upgrade()?
            .window()
            .with_winit_window(|w| {
                let (at, size, s) = (w.outer_position().ok()?, w.inner_size(), w.scale_factor());
                Some([f64::from(at.x) / s, f64::from(at.y) / s, f64::from(size.width) / s, f64::from(size.height) / s])
            })
            .flatten()
    }
    fn drag(&self) {
        if let Some(ui) = self.upgrade() {
            ui.window().with_winit_window(|w| w.drag_window());
        }
    }
    fn minimise(&self) {
        if let Some(ui) = self.upgrade() {
            ui.window().set_minimized(true);
        }
    }
}

/// What a key is here, if anything, from the text Slint has for it.
fn stroke(text: &str) -> Option<Stroke> {
    let c = text.chars().next()?;
    Some(match c {
        ' ' => Stroke::Space,
        // The other Enter of a keyboard with digits on the side may come as it is typed.
        '\r' => Stroke::Enter,
        c if c == char::from(Key::Return) => Stroke::Enter,
        c if c == char::from(Key::LeftArrow) => Stroke::Left,
        c if c == char::from(Key::RightArrow) => Stroke::Right,
        c if c == char::from(Key::UpArrow) => Stroke::Up,
        c if c == char::from(Key::DownArrow) => Stroke::Down,
        c if c == char::from(Key::Escape) => Stroke::Escape,
        c if c == char::from(Key::Backspace) => Stroke::Backspace,
        c if c == char::from(Key::Delete) => Stroke::Delete,
        // Shift, Tab, F1 and the like, which Slint writes as letters nobody types.
        c if c.is_control() || ('\u{F700}'..='\u{F8FF}').contains(&c) => return None,
        _ => Stroke::Text(text.into()),
    })
}

/// How many rows of the list a turn of the wheel is, downwards. A notch comes from Slint as
/// sixty pixels and is three rows; a finger on a pad moves the list as far as it moved.
fn rows(turned: f32, notches: bool, scale: f32, dot: u32) -> f32 {
    if notches { -turned / 20. } else { -turned * scale / (ROW as u32 * dot.max(1)) as f32 }
}

/// This display's scale, moved by as little as it takes for a window of so many pixels to be
/// painted to its last one. Slint divides the window's size by the scale and multiplies it
/// again, and at 175% some sizes come back a hair smaller and lose a row of pixels.
fn whole(scale: f32, size: [u32; 2]) -> f32 {
    let kept = |s: &f32| size.iter().all(|&n| n as f32 / s * s >= n as f32);
    std::iter::successors(Some(scale), |s| Some(s.next_up())).take(400).find(kept).unwrap_or(scale)
}

/// Classic as it is on the screen: the player, the window's component and its strips.
struct Stage {
    ui: Classic,
    lite: Rc<RefCell<Lite>>,
    strips: RefCell<Strips>,
    /// The wheel last turned was one with notches, not a finger on a pad.
    notches: Rc<Cell<bool>>,
    /// Wakes the window when the next frame is due, and for when it is set.
    clock: Timer,
    due: Cell<Option<Instant>>,
}

impl Stage {
    fn new(lite: Lite) -> Result<Rc<Self>, slint::PlatformError> {
        let ui = Classic::new()?;
        let strips = Strips::new();
        ui.set_strip_high(STRIP as i32);
        ui.set_strips(strips.model());
        let lite = Rc::new(RefCell::new(lite));
        let notches = Rc::new(Cell::new(true));
        let at = |ui: &Classic| (ui.get_at_x(), ui.get_at_y());
        ui.on_moved({
            let (lite, weak) = (lite.clone(), ui.as_weak());
            move || {
                let (x, y) = at(&weak.unwrap());
                lite.borrow_mut().moved(x, y);
            }
        });
        ui.on_pressed({
            let (lite, weak) = (lite.clone(), ui.as_weak());
            move || {
                let (x, y) = at(&weak.unwrap());
                let mut lite = lite.borrow_mut();
                lite.moved(x, y);
                lite.pressed();
            }
        });
        ui.on_released({
            let (lite, weak) = (lite.clone(), ui.as_weak());
            move || {
                let (x, y) = at(&weak.unwrap());
                let mut lite = lite.borrow_mut();
                lite.moved(x, y);
                lite.released();
            }
        });
        // The pointer was taken away while it held something: a slider stays where it is, and
        // a button is let go of outside of it.
        ui.on_lost({
            let lite = lite.clone();
            move || lite.borrow_mut().lost()
        });
        ui.on_turned({
            let (lite, notches, weak) = (lite.clone(), notches.clone(), ui.as_weak());
            move |by| {
                let ui = weak.unwrap();
                let (x, y) = at(&ui);
                let mut lite = lite.borrow_mut();
                lite.moved(x, y);
                lite.wheel(rows(by, notches.get(), ui.window().scale_factor(), ui.get_dot() as u32));
            }
        });
        ui.on_typed({
            let lite = lite.clone();
            // On a Mac, Slint's Control is the Command key.
            move |text, command| {
                if let Some(stroke) = stroke(&text) {
                    lite.borrow_mut().key(stroke, command);
                }
            }
        });
        ui.window().on_close_requested({
            let lite = lite.clone();
            move || {
                lite.borrow_mut().leave();
                slint::CloseRequestResponse::KeepWindowShown
            }
        });
        Ok(Rc::new(Self { ui, lite, strips: RefCell::new(strips), notches, clock: Timer::default(), due: Cell::new(None) }))
    }

    /// Draw what is different, if anything is. Says which strips are.
    fn paint(&self) -> Vec<usize> {
        let mut lite = self.lite.borrow_mut();
        if !lite.stale() {
            return Vec::new();
        }
        lite.draw();
        self.strips.borrow_mut().show(&lite.canvas, self.ui.get_dot() as u32)
    }

    /// See `whole`. Slint takes the display's own scale again whenever the system says it.
    fn even(&self) {
        let window = self.ui.window();
        let (dot, high) = (self.ui.get_dot() as u32, self.ui.get_high() as u32);
        if let Some(display) = window.with_winit_window(|w| w.scale_factor() as f32) {
            let scale = whole(display, [WIDTH as u32 * dot, high * dot]);
            if window.scale_factor() != scale {
                window.dispatch_event(slint::platform::WindowEvent::ScaleFactorChanged { scale_factor: scale });
                window.request_redraw();
            }
        }
    }

    /// The last thing before the window sleeps: what is due is done, drawn, and the clock set.
    fn settle(&self) {
        let until = self.lite.borrow_mut().turn();
        if self.lite.borrow().leaving {
            let _ = slint::quit_event_loop();
            return;
        }
        self.even();
        self.paint();
        if until != self.due.replace(until) || !self.clock.running() {
            match until {
                // Being awake is all it is for: this is done again after it.
                Some(at) => self.clock.start(TimerMode::SingleShot, at.saturating_duration_since(Instant::now()), || {}),
                None => self.clock.stop(),
            }
        }
    }

    /// What only the system's window knows.
    fn heard(&self, event: &WindowEvent) {
        match event {
            WindowEvent::MouseWheel { delta, .. } => self.notches.set(matches!(delta, MouseScrollDelta::LineDelta(..))),
            WindowEvent::DroppedFile(path) => self.lite.borrow_mut().dropped(path.clone()),
            WindowEvent::Focused(on) => self.lite.borrow_mut().focus(*on),
            // Windows makes a window it puts away no size at all; elsewhere it is said.
            WindowEvent::Resized(size) => self.lite.borrow_mut().hide(size.width == 0 || size.height == 0),
            WindowEvent::Occluded(away) => self.lite.borrow_mut().hide(*away),
            WindowEvent::ScaleFactorChanged { .. } => {
                let lite = self.lite.borrow();
                lite.fit();
                lite.redraw();
            }
            _ => {}
        }
    }
}

thread_local! {
    /// What is on the screen, for the event loop, which is there before it.
    static STAGE: RefCell<Option<Rc<Stage>>> = const { RefCell::new(None) };
}
fn stage() -> Option<Rc<Stage>> {
    STAGE.with(|s| s.borrow().clone())
}

struct Loop {
    opened: bool,
}
impl CustomApplicationHandler for Loop {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) -> EventResult {
        // Before there is a window: as large as it will be on the main screen.
        if let Some(stage) = stage()
            && !self.opened
        {
            let display = event_loop.primary_monitor().map_or(1., |m| m.scale_factor());
            let lite = stage.lite.borrow();
            let (dot, high) = (lite.scale_on(display, None), lite.high());
            stage.ui.set_dot(dot as i32);
            stage.ui.set_high(high);
            stage.ui.window().set_size(slint::PhysicalSize::new(WIDTH as u32 * dot, high as u32 * dot));
            drop(lite);
            // It opens with its picture in it.
            stage.paint();
        }
        EventResult::Propagate
    }
    fn window_event(&mut self, _: &ActiveEventLoop, _: WindowId, _: Option<&Window>, _: Option<&slint::Window>, event: &WindowEvent) -> EventResult {
        if let Some(stage) = stage() {
            stage.heard(event);
        }
        EventResult::Propagate
    }
    /// A Mac's own Quit (its menu, the Dock, logging out) ends the program right after this,
    /// and never comes back to where the loop was begun.
    fn exiting(&mut self, _: &ActiveEventLoop) -> EventResult {
        if let Some(stage) = stage()
            && let Ok(mut lite) = stage.lite.try_borrow_mut()
            && !lite.leaving
        {
            lite.leave();
        }
        EventResult::Propagate
    }
    fn about_to_wait(&mut self, _: &ActiveEventLoop) -> EventResult {
        if let Some(stage) = stage() {
            if !self.opened && stage.ui.window().has_winit_window() {
                self.opened = true;
                stage.lite.borrow_mut().open(Rc::new(stage.ui.as_weak()));
            }
            stage.settle();
        }
        EventResult::Propagate
    }
}

fn dress(attributes: WindowAttributes, place: Option<(f64, f64)>) -> WindowAttributes {
    let mut attributes = attributes
        .with_transparent(false)
        // A window a test opens does not take the keyboard from whatever the person is doing.
        .with_active(std::env::var_os("RILLUNE_NO_SYSTEM").is_none())
        .with_window_icon(crate::icon().and_then(|(px, w, h)| Icon::from_rgba(px, w, h).ok()));
    if let Some((x, y)) = place {
        attributes = attributes.with_position(LogicalPosition::new(x, y));
    }
    attributes
}

pub fn run(lite: Lite) -> anyhow::Result<Exit> {
    let place = lite.place();
    slint::BackendSelector::new()
        .backend_name("winit".into())
        .renderer_name("software".into())
        .with_winit_window_attributes_hook(move |a| dress(a, place))
        .with_winit_custom_application_handler(Loop { opened: false })
        .select()?;
    // The desktop knows its window by this, for the icon and the name. It is kept only once there
    // is a backend.
    let _ = slint::set_xdg_app_id(std::env::var("FLATPAK_ID").unwrap_or_else(|_| "rillune".into()));
    let updates = lite.engine.updates.clone();
    let stage = Stage::new(lite)?;
    STAGE.with(|s| *s.borrow_mut() = Some(stage.clone()));
    // Wake the window whenever the engine publishes a change. Many before it is awake are one.
    let asked = Arc::new(AtomicBool::new(false));
    std::thread::Builder::new().name("rillune-lite-wake".into()).spawn(move || {
        while updates.recv_blocking().is_ok() {
            if asked.swap(true, Ordering::AcqRel) {
                continue;
            }
            let heard = asked.clone();
            if slint::invoke_from_event_loop(move || heard.store(false, Ordering::Release)).is_err() {
                break;
            }
        }
    })?;
    stage.ui.show()?;
    slint::run_event_loop_until_quit()?;
    STAGE.with(|s| s.borrow_mut().take());
    let mut lite = stage.lite.borrow_mut();
    // Ended by something else than this window.
    if !lite.leaving {
        lite.save();
    }
    Ok(lite.exit)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{skin::Units, sprites::{Sheet, tests::{bmp, zip}}};
    use rillune_core::{
        model::{Queue, Settings, Track},
        store::Store,
    };
    use std::path::PathBuf;
    use slint::{
        PhysicalSize, Rgb8Pixel,
        platform::{
            Platform, PointerEventButton, WindowAdapter, WindowEvent as E,
            software_renderer::{MinimalSoftwareWindow, PhysicalRegion, RepaintBufferType},
        },
    };

    /// A screen in memory, which keeps what is on it from one frame to the next.
    struct Screen {
        window: Rc<MinimalSoftwareWindow>,
        px: Vec<Rgb8Pixel>,
        wide: usize,
    }
    struct Desk(Rc<MinimalSoftwareWindow>);
    impl Platform for Desk {
        fn create_window_adapter(&self) -> Result<Rc<dyn WindowAdapter>, slint::PlatformError> {
            Ok(self.0.clone())
        }
    }
    impl Screen {
        fn new() -> Self {
            let window = MinimalSoftwareWindow::new(RepaintBufferType::ReusedBuffer);
            slint::platform::set_platform(Box::new(Desk(window.clone()))).expect("one screen a test");
            Self { window, px: Vec::new(), wide: 0 }
        }
        /// As large as so many dots, on a display of this scale.
        fn size(&mut self, dot: u32, high: usize, scale: f32) {
            let (w, h) = (WIDTH as u32 * dot, high as u32 * dot);
            self.window.dispatch_event(E::ScaleFactorChanged { scale_factor: whole(scale, [w, h]) });
            self.window.set_size(PhysicalSize::new(w, h));
            self.wide = w as usize;
            self.px = vec![Rgb8Pixel { r: 1, g: 2, b: 3 }; (w * h) as usize];
            self.window.request_redraw();
        }
        fn paint(&mut self) -> Option<PhysicalRegion> {
            slint::platform::update_timers_and_animations();
            let (px, wide, mut painted) = (&mut self.px, self.wide, None);
            self.window.draw_if_needed(|r| painted = Some(r.render(px, wide)));
            painted
        }
        /// How many pixels are not what the canvas says, each dot so many pixels.
        fn wrong(&self, canvas: &Sheet, dot: usize) -> usize {
            self.px.iter().enumerate().filter(|(i, p)| canvas.px[i / self.wide / dot * canvas.w + i % self.wide / dot] != u32::from(p.r) << 16 | u32::from(p.g) << 8 | u32::from(p.b)).count()
        }
        fn at(&self, dot: f32, x: f32, y: f32) -> slint::LogicalPosition {
            let s = self.window.scale_factor();
            slint::LogicalPosition::new((x + 0.5) * dot / s, (y + 0.5) * dot / s)
        }
    }

    fn noise(high: usize, rng: &mut fastrand::Rng) -> Sheet {
        let mut s = Sheet::new(WIDTH as usize, high, 0);
        s.px.iter_mut().for_each(|p| *p = rng.u32(..) & 0xFF_FFFF);
        s
    }

    #[test]
    fn every_dot_is_whole_pixels_at_every_size_and_on_every_display() {
        let mut screen = Screen::new();
        let ui = Classic::new().unwrap();
        ui.show().unwrap();
        let mut rng = fastrand::Rng::with_seed(3);
        // Noise, in which a dot that is missed, moved or smoothed is seen at once.
        for high in [14, 116, 203, 319, 333, 406, 957] {
            let canvas = noise(high, &mut rng);
            for (dot, scale) in [(1, 1.), (2, 1.), (3, 1.), (4, 1.), (1, 1.25), (3, 1.25), (4, 1.25), (5, 1.25), (2, 1.5), (3, 1.5), (6, 1.5), (3, 1.75), (4, 1.75), (7, 1.75), (6, 2.), (8, 2.), (12, 3.)] {
                if high > 406 && dot > 4 {
                    continue;
                }
                let mut strips = Strips::new();
                ui.set_strip_high(STRIP as i32);
                ui.set_strips(strips.model());
                ui.set_dot(dot as i32);
                ui.set_high(high as i32);
                strips.show(&canvas, dot);
                screen.size(dot, high, scale);
                assert!(screen.paint().is_some());
                assert_eq!(screen.wrong(&canvas, dot as usize), 0, "{high} dots, each {dot} pixels, on a display of {scale}");
            }
        }
    }

    #[test]
    fn no_display_costs_a_window_its_last_row() {
        assert_eq!(whole(1.5, [550, 812]), 1.5, "left alone where nothing is lost");
        assert_ne!(whole(1.75, [825, 957]), 1.75);
        // Every scale Windows can be set to, every arrangement and every size of a dot.
        for scale in (96..=480).map(|dpi| dpi as f32 / 96.) {
            for bits in 0..8 {
                for pieces in 0..=20 {
                    let units = Units { shade: bits & 1 > 0, eq: bits & 2 > 0, lab: bits & 4 > 0, list: pieces > 0, pieces, ..Units::default() };
                    for dot in 1..=16 {
                        let size = [WIDTH as u32 * dot, units.height() as u32 * dot];
                        let s = whole(scale, size);
                        assert!(size.iter().all(|&n| n as f32 / s * s >= n as f32), "{size:?} at {scale}");
                        assert!((s - scale).abs() < scale * 0.0001);
                    }
                }
            }
        }
    }

    #[test]
    fn a_skin_dropped_on_the_window_is_worn_and_a_damaged_one_is_not() {
        let mut screen = Screen::new();
        let (stage, data) = classic("drop", &mut screen, 2, 1.);
        let mut drop_file = |name: &str, bytes: &[u8]| {
            let path = data.join(name);
            std::fs::write(&path, bytes).unwrap();
            stage.heard(&WindowEvent::DroppedFile(path));
            stage.paint();
            screen.paint();
            assert_eq!(screen.wrong(&stage.lite.borrow().canvas, 2), 0, "{name}");
            stage.lite.borrow().canvas.px.clone()
        };
        let good = zip(&[("main.bmp", bmp(275, 116, [10, 20, 30]))]);
        let worn = drop_file("good.wsz", &good);
        assert_eq!(worn[WIDTH as usize * 100 + 3], 0x0A141E, "the skin's own ground");
        for (name, bytes) in [("cut.wsz", &good[..good.len() / 2]), ("empty.wsz", &[][..]), ("words.wsz", &b"not a skin at all"[..])] {
            assert_eq!(drop_file(name, bytes)[WIDTH as usize * 100 + 3], 0x0A141E, "{name}: the skin that was worn stays");
        }
        drop(stage);
        let _ = std::fs::remove_dir_all(&data);
    }

    #[test]
    fn only_what_changed_is_painted_again() {
        let mut screen = Screen::new();
        let ui = Classic::new().unwrap();
        ui.show().unwrap();
        let mut rng = fastrand::Rng::with_seed(4);
        for (dot, scale) in [(1, 1.), (2, 1.), (3, 1.5), (3, 1.25)] {
            let mut canvas = noise(406, &mut rng);
            let mut strips = Strips::new();
            ui.set_strip_high(STRIP as i32);
            ui.set_strips(strips.model());
            ui.set_dot(dot as i32);
            ui.set_high(406);
            assert_eq!(strips.show(&canvas, dot).len(), 406usize.div_ceil(STRIP));
            screen.size(dot, 406, scale);
            screen.paint();
            // The same again is nothing to do, not even for Slint.
            assert!(strips.show(&canvas, dot).is_empty());
            assert!(screen.paint().is_none());
            for _ in 0..40 {
                let (x, y) = (rng.i32(0..WIDTH), rng.i32(0..406));
                canvas.dot(x, y, canvas.at(x, y) ^ 0x808080);
                let strip = y as usize / STRIP;
                assert_eq!(strips.show(&canvas, dot), [strip]);
                let painted = screen.paint().expect("something to paint");
                let (top, tall) = (painted.bounding_box_origin().y, painted.bounding_box_size().height);
                // A pixel more on a display whose scale is no whole number, never a strip more.
                assert!(top >= strip as i32 * STRIP as i32 * dot as i32 - 1 && tall <= STRIP as u32 * dot + 2, "{strip}: {top} {tall}");
                assert_eq!(screen.wrong(&canvas, dot as usize), 0);
            }
        }
    }

    #[test]
    fn a_window_that_grows_or_shrinks_keeps_its_strips_in_order() {
        let mut screen = Screen::new();
        let ui = Classic::new().unwrap();
        ui.show().unwrap();
        let mut strips = Strips::new();
        ui.set_strip_high(STRIP as i32);
        ui.set_strips(strips.model());
        let mut rng = fastrand::Rng::with_seed(5);
        for (high, dot) in [(406, 2), (14, 2), (406, 2), (290, 3), (290, 1), (203, 4), (116, 2)] {
            let canvas = noise(high, &mut rng);
            ui.set_dot(dot as i32);
            ui.set_high(high as i32);
            strips.show(&canvas, dot);
            screen.size(dot, high, 1.);
            screen.paint();
            assert_eq!(screen.wrong(&canvas, dot as usize), 0, "{high} at {dot}");
        }
    }

    /// Classic on a library of its own, with a screen in memory.
    fn classic(name: &str, screen: &mut Screen, dot: u32, scale: f32) -> (Rc<Stage>, PathBuf) {
        let data = std::env::temp_dir().join(format!("rillune-classic-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&data);
        std::fs::create_dir_all(&data).unwrap();
        let tracks: Vec<Track> = (0..60).map(|i| Track { id: format!("t{i}"), title: format!("Song {i}"), artist: "Nobody".into(), duration: 100., ..Track::default() }).collect();
        let store = Store::open(&data.join("library.sqlite")).unwrap();
        store.save_state("settings", &Settings { offline: true, autoplay: false, discord_presence: false, look_up: false, volume: 0.5, ..Settings::default() }).unwrap();
        store.save_state("queue", &Queue { tracks, ..Queue::default() }).unwrap();
        let stage = Stage::new(Lite::at(data.clone(), false).unwrap()).unwrap();
        stage.ui.show().unwrap();
        fit(&stage, screen, dot, scale);
        (stage, data)
    }
    fn fit(stage: &Stage, screen: &mut Screen, dot: u32, scale: f32) {
        let high = stage.lite.borrow().high();
        stage.ui.set_dot(dot as i32);
        stage.ui.set_high(high);
        screen.size(dot, high as usize, scale);
        stage.lite.borrow().redraw();
        stage.paint();
        screen.paint();
    }

    #[test]
    fn the_pointer_the_wheel_and_the_keys_do_what_they_did() {
        let mut screen = Screen::new();
        for (dot, scale) in [(1, 1.), (2, 1.), (3, 1.25)] {
            let (stage, data) = classic(&format!("input-{dot}"), &mut screen, dot, scale);
            let left = PointerEventButton::Left;
            let press = |s: &Screen, x: f32, y: f32| s.window.dispatch_event(E::PointerPressed { position: s.at(dot as f32, x, y), button: left });
            let release = |s: &Screen, x: f32, y: f32| s.window.dispatch_event(E::PointerReleased { position: s.at(dot as f32, x, y), button: left });
            let moves = |s: &Screen, x: f32, y: f32| s.window.dispatch_event(E::PointerMoved { position: s.at(dot as f32, x, y) });
            let key = |s: &Screen, text: slint::SharedString| {
                s.window.dispatch_event(E::KeyPressed { text: text.clone() });
                s.window.dispatch_event(E::KeyReleased { text });
            };
            let units = || stage.lite.borrow().units();
            let start = units();
            // A button acts when it is let go of over itself, and not when let go of elsewhere.
            press(&screen, 225., 63.);
            assert_eq!(units(), start);
            release(&screen, 225., 63.);
            assert_eq!(units(), Units { eq: false, ..start }, "EQ");
            fit(&stage, &mut screen, dot, scale);
            press(&screen, 250., 63.);
            release(&screen, 100., 100.);
            assert_eq!(units(), Units { eq: false, ..start }, "PL, thought better of");
            // The other buttons of a mouse do nothing.
            screen.window.dispatch_event(E::PointerPressed { position: screen.at(dot as f32, 250., 63.), button: PointerEventButton::Right });
            screen.window.dispatch_event(E::PointerReleased { position: screen.at(dot as f32, 250., 63.), button: PointerEventButton::Right });
            assert_eq!(units(), Units { eq: false, ..start });
            // The volume follows the pointer, also past its end and outside the window.
            press(&screen, 107. + 7. + 25., 62.);
            let volume = || stage.lite.borrow().volume();
            assert!((volume() - 0.5).abs() < 0.02, "{}", volume());
            moves(&screen, 400., 300.);
            assert_eq!(volume(), 1.);
            release(&screen, 400., 300.);
            moves(&screen, 110., 62.);
            assert_eq!(volume(), 1., "let go of, it stays");
            // The wheel turns the volume over it, and scrolls the list anywhere else.
            let wheel = |s: &Screen, x: f32, y: f32, by: f32| {
                moves(s, x, y);
                s.window.dispatch_event(E::PointerScrolled { position: s.at(dot as f32, x, y), delta_x: 0., delta_y: by });
            };
            wheel(&screen, 120., 62., -60.);
            assert!((volume() - 0.95).abs() < 0.001);
            wheel(&screen, 100., 200., -120.);
            assert_eq!(stage.lite.borrow().scrolled(), 6, "two notches are six rows");
            wheel(&screen, 100., 200., 60.);
            assert_eq!(stage.lite.borrow().scrolled(), 3);
            // Keys: the volume, the parts of the window, and looking for a song.
            key(&screen, Key::DownArrow.into());
            assert!((volume() - 0.9).abs() < 0.001);
            key(&screen, "G".into());
            assert_eq!(units(), start);
            for other in [Key::Tab, Key::F5, Key::Shift, Key::PageDown] {
                key(&screen, other.into());
            }
            assert_eq!(units(), start);
            for c in ["f", "s", "o", "n", "g", " ", "4", "2"] {
                key(&screen, c.into());
            }
            assert_eq!(stage.lite.borrow().looking(), (Some("song 42".into()), Some(42)));
            key(&screen, Key::Backspace.into());
            assert_eq!(stage.lite.borrow().looking().0.as_deref(), Some("song 4"));
            key(&screen, Key::Escape.into());
            assert_eq!(stage.lite.borrow().looking().0, None);
            assert_eq!(units(), start, "the letters were not taken for buttons");
            // The title bar pressed twice rolls the window up.
            for _ in 0..2 {
                press(&screen, 130., 6.);
                release(&screen, 130., 6.);
            }
            assert!(units().shade);
            // The X closes, and what was changed is kept.
            fit(&stage, &mut screen, dot, scale);
            press(&screen, 268., 7.);
            release(&screen, 268., 7.);
            assert!(stage.lite.borrow().leaving);
            let kept: [i32; 6] = Store::open(&data.join("library.sqlite")).unwrap().state("classic-units").unwrap();
            assert_eq!((kept[0], kept[4]), (1, 1));
            stage.ui.hide().unwrap();
            drop(stage);
            let _ = std::fs::remove_dir_all(&data);
        }
    }

    #[test]
    fn a_window_put_away_draws_nothing_and_everything_when_it_is_back() {
        let mut screen = Screen::new();
        let (stage, data) = classic("hidden", &mut screen, 2, 1.);
        stage.lite.borrow_mut().hide(true);
        stage.lite.borrow().redraw();
        assert!(stage.paint().is_empty());
        stage.lite.borrow_mut().focus(false);
        assert!(stage.paint().is_empty());
        stage.lite.borrow_mut().hide(false);
        assert!(!stage.paint().is_empty(), "its bars are dimmed now");
        screen.paint();
        assert_eq!(screen.wrong(&stage.lite.borrow().canvas, 2), 0);
        drop(stage);
        let _ = std::fs::remove_dir_all(&data);
    }

    #[test]
    fn keys_and_the_wheel_are_read_as_slint_writes_them() {
        let of = |k: Key| stroke(&slint::SharedString::from(k));
        assert_eq!([of(Key::Return), of(Key::Escape), of(Key::Backspace), of(Key::Delete), of(Key::LeftArrow), of(Key::RightArrow), of(Key::UpArrow), of(Key::DownArrow)].map(Option::unwrap), [Stroke::Enter, Stroke::Escape, Stroke::Backspace, Stroke::Delete, Stroke::Left, Stroke::Right, Stroke::Up, Stroke::Down]);
        assert_eq!((stroke(" "), stroke("\r"), stroke("ž"), stroke("")), (Some(Stroke::Space), Some(Stroke::Enter), Some(Stroke::Text("ž".into())), None));
        for k in [Key::Tab, Key::Backtab, Key::Shift, Key::Control, Key::Alt, Key::Meta, Key::F1, Key::F12, Key::Home, Key::End, Key::PageUp, Key::Insert, Key::Menu] {
            assert_eq!(of(k), None);
        }
        // A notch is three rows. On a pad, a row's height of movement is a row.
        assert_eq!((rows(-60., true, 1.5, 3), rows(120., true, 1., 1)), (3., -6.));
        assert_eq!((rows(-18., false, 1., 2), rows(12., false, 1.5, 2)), (1., -1.));
    }
}
