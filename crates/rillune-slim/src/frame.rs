//! The window without the system's frame: Rillune's own top bar moves it, its own buttons
//! close it, its edges resize it, and the system still gives it its shadow and rounded
//! corners. It is the same on Windows, Linux and macOS. On macOS the system's bar is still
//! there for what it does (shadow, corners, edges), but nothing of it is seen.

use crate::{AppWindow, Nav};
use slint::{
    ComponentHandle,
    winit_030::{
        CustomApplicationHandler, EventResult, WinitWindowAccessor,
        winit::{
            dpi::PhysicalPosition,
            event::{ElementState, MouseButton, WindowEvent},
            event_loop::ActiveEventLoop,
            window::{CursorIcon, ResizeDirection, WindowAttributes},
        },
    },
};
use std::time::{Duration, Instant};

/// Whether the edges are taken hold of here. A Mac's window still has the system's.
const EDGES: bool = !cfg!(target_os = "macos");
/// How close to the edge a press takes hold of it, in logical pixels.
const GRIP: f64 = 6.;

/// Whether the system keeps a program that has no window in sight where a click brings it
/// back by itself: a Mac's Dock does.
pub const DOCK: bool = cfg!(target_os = "macos");

thread_local! {
    /// What is still to be done before the program ends, however it is ended.
    static LAST_WORDS: std::cell::RefCell<Option<Box<dyn FnOnce()>>> = const { std::cell::RefCell::new(None) };
    /// The program was asked to go to the Dock.
    static TO_DOCK: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    /// The system says nothing of the window can be seen. A Mac does, and some of Linux.
    static OUT_OF_SIGHT: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Done once, when the event loop ends. A Mac's own Quit (its menu, the Dock, logging out)
/// ends the program right after that, and never comes back to where the loop was begun.
pub fn at_the_end(what: impl FnOnce() + 'static) {
    LAST_WORDS.set(Some(Box::new(what)));
}
/// Do it now, unless it is done already.
pub fn last_words() {
    if let Some(what) = LAST_WORDS.take() {
        what();
    }
}

/// Puts the whole program away as Cmd+H does, where a Dock keeps it. False where there is none.
pub fn to_dock() -> bool {
    TO_DOCK.set(DOCK);
    DOCK
}

/// What only the event loop itself can do, or hears.
struct Loop;
impl CustomApplicationHandler for Loop {
    fn about_to_wait(&mut self, _event_loop: &ActiveEventLoop) -> EventResult {
        if TO_DOCK.take() {
            #[cfg(target_os = "macos")]
            slint::winit_030::winit::platform::macos::ActiveEventLoopExtMacOS::hide_application(_event_loop);
        }
        EventResult::Propagate
    }
    fn exiting(&mut self, _: &ActiveEventLoop) -> EventResult {
        last_words();
        EventResult::Propagate
    }
}

/// Before the first window: the software renderer, and the frame's leftovers.
pub fn backend() -> Result<(), slint::PlatformError> {
    slint::BackendSelector::new()
        .backend_name("winit".into())
        .renderer_name("software".into())
        .with_winit_window_attributes_hook(dress)
        .with_winit_custom_application_handler(Loop)
        .select()?;
    // The desktop knows its window by this, for the icon and the name. It is kept only once there
    // is a backend.
    slint::set_xdg_app_id(std::env::var("FLATPAK_ID").unwrap_or_else(|_| "rillune".into()))
}

fn dress(attributes: WindowAttributes) -> WindowAttributes {
    // A window a test opens does not take the keyboard from whatever the person is doing.
    let attributes = if crate::outside::quiet() { attributes.with_active(false) } else { attributes };
    #[cfg(windows)]
    {
        use slint::winit_030::winit::platform::windows::{CornerPreference, WindowAttributesExtWindows};
        // A shadow and round corners, and none of the light line Windows draws round them:
        // the window's own dark edge is its edge.
        attributes.with_undecorated_shadow(true).with_corner_preference(CornerPreference::Round).with_border_color(None)
    }
    #[cfg(target_os = "macos")]
    {
        use slint::winit_030::winit::platform::macos::WindowAttributesExtMacOS;
        // The first click of a window that was behind another does what it was for.
        attributes.with_titlebar_transparent(true).with_title_hidden(true).with_titlebar_buttons_hidden(true).with_fullsize_content_view(true).with_accepts_first_mouse(true)
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    attributes
}

/// Which edge or corner a point is on, if any.
fn edge(x: f64, y: f64, w: f64, h: f64, grip: f64) -> Option<ResizeDirection> {
    use ResizeDirection::*;
    let (left, right, top, bottom) = (x < grip, x >= w - grip, y < grip, y >= h - grip);
    Some(match (left, right, top, bottom) {
        (true, _, true, _) => NorthWest,
        (_, true, true, _) => NorthEast,
        (true, _, _, true) => SouthWest,
        (_, true, _, true) => SouthEast,
        (true, ..) => West,
        (_, true, ..) => East,
        (_, _, true, _) => North,
        (_, _, _, true) => South,
        _ => return None,
    })
}

/// A Mac does not put a window away that has the screen to itself: it is given back first.
pub fn minimize(ui: &AppWindow) {
    if !cfg!(target_os = "macos") || !ui.window().is_fullscreen() {
        return ui.window().set_minimized(true);
    }
    ui.window().set_fullscreen(false);
    let weak = ui.as_weak();
    slint::Timer::single_shot(Duration::from_millis(900), move || {
        if let Some(ui) = weak.upgrade() {
            ui.window().set_minimized(true);
        }
    });
}

/// The window comes before all others, from wherever it was put away.
pub fn forward(ui: &AppWindow) {
    let _ = ui.show();
    if crate::outside::quiet() {
        return;
    }
    ui.window().set_minimized(false);
    ui.window().with_winit_window(|w| {
        w.focus_window();
        // Wayland lets no program take the front by itself; there the desktop is asked to point to it.
        #[cfg(target_os = "linux")]
        if rillune_core::integrations::hotkeys::wayland() {
            w.request_user_attention(Some(slint::winit_030::winit::window::UserAttentionType::Informational));
        }
    });
}

/// Where the window was, how large, and whether it was maximised.
pub type Placement = (slint::PhysicalSize, slint::PhysicalPosition, bool);

thread_local! {
    /// How the window was before the lyrics took the whole screen: it goes back to just that.
    static BEFORE: std::cell::Cell<Option<Placement>> = const { std::cell::Cell::new(None) };
}

/// A maximised window let down, and its own size and place, the ones it has when it is not
/// maximised. Windows has them at once; read later, they would still be the maximised ones.
#[cfg(windows)]
fn let_down(ui: &AppWindow) -> Option<(slint::PhysicalSize, slint::PhysicalPosition)> {
    ui.window()
        .with_winit_window(|w| {
            if !w.is_maximized() {
                return None;
            }
            w.set_maximized(false);
            let (size, at) = (w.inner_size(), w.outer_position().ok()?);
            Some((slint::PhysicalSize::new(size.width, size.height), slint::PhysicalPosition::new(at.x, at.y)))
        })
        .flatten()
}

/// How the window is, a maximised one with its own size and place; while the lyrics have the
/// whole screen, how it was before them.
fn now(ui: &AppWindow) -> Placement {
    #[cfg(windows)]
    if let Some((size, at)) = let_down(ui) {
        return (size, at, true);
    }
    let window = ui.window();
    (window.size(), window.position(), window.is_maximized())
}

/// How the window is, to be given back when the mini player closes: a maximised window is let
/// down for it, and from the full-screen lyrics it is how the window was before them.
pub fn placement(ui: &AppWindow) -> Placement {
    let window = ui.window();
    match BEFORE.get() {
        Some(before) if window.is_fullscreen() => before,
        _ => now(ui),
    }
}

/// The whole screen, for the lyrics, or the window again, as large and where it was before.
/// On Windows the frameless window asks for a shadow and rounded corners; on the whole screen
/// they would stay as four cut corners around it, so they go while it is there. Windows' light
/// border is never drawn.
pub fn whole_screen(ui: &AppWindow, full: bool) {
    // A test leaves the screen to the person at it: the lyrics stay inside the window.
    if crate::outside::quiet() {
        return;
    }
    let window = ui.window();
    // A maximised window given back by the whole screen would stay marked maximised but keep
    // the whole screen's size, over the taskbar: Windows does not fit a window again that is
    // maximised already. So `now` lets it down first, and it is maximised again after.
    if full && !window.is_fullscreen() {
        BEFORE.set(Some(now(ui)));
    }
    #[cfg(windows)]
    window.with_winit_window(|w| {
        use slint::winit_030::winit::platform::windows::{CornerPreference, WindowExtWindows};
        w.set_undecorated_shadow(!full);
        w.set_corner_preference(if full { CornerPreference::DoNotRound } else { CornerPreference::Round });
        w.set_border_color(None);
    });
    window.set_fullscreen(full);
    if full {
        return;
    }
    let Some((size, position, maximized)) = BEFORE.take() else { return };
    if maximized {
        window.set_maximized(true);
    }
    // The system gives the screen back a moment later; then it is checked that the window has
    // its own size and place again, unless it was maximised or has become the mini player.
    #[cfg(windows)]
    {
        let weak = ui.as_weak();
        slint::Timer::single_shot(Duration::from_millis(250), move || {
            let Some(ui) = weak.upgrade() else { return };
            let window = ui.window();
            if maximized || window.is_fullscreen() || window.is_maximized() || ui.global::<Nav>().get_mini() {
                return;
            }
            if window.size() != size {
                window.set_size(size);
            }
            if window.position() != position {
                window.set_position(position);
            }
        });
    }
    #[cfg(not(windows))]
    let _ = (size, position);
}

pub fn toggle_maximized(ui: &AppWindow) {
    let window = ui.window();
    // On a Mac it does what the green button does: the screen to itself.
    if cfg!(target_os = "macos") {
        return window.set_fullscreen(!window.is_fullscreen());
    }
    window.set_maximized(!window.is_maximized());
}

/// How large a window may be on a screen, of which the system keeps some for itself (a Mac's
/// menu bar and dock), and where it then begins. Nothing, if it has room as it is.
fn fitted(window: (u32, u32), screen: (u32, u32), kept: u32) -> Option<((u32, u32), (u32, u32))> {
    let room = (screen.0, screen.1.saturating_sub(kept));
    if window.0 <= room.0 && window.1 <= room.1 {
        return None;
    }
    let size = (window.0.min(room.0), window.1.min(room.1));
    Some((size, ((screen.0 - size.0) / 2, kept / 3)))
}

/// A screen that is smaller than the window gets a smaller window.
fn fit(ui: &AppWindow) {
    ui.window().with_winit_window(|w| {
        let Some(m) = w.current_monitor().or_else(|| w.primary_monitor()).or_else(|| w.available_monitors().next()) else { return };
        let (s, room, at) = (w.outer_size(), m.size(), m.position());
        let kept = if cfg!(target_os = "macos") { (100. * m.scale_factor()) as u32 } else { 0 };
        if let Some((size, (x, y))) = fitted((s.width, s.height), (room.width, room.height), kept) {
            let _ = w.request_inner_size(slint::winit_030::winit::dpi::PhysicalSize::new(size.0, size.1));
            w.set_outer_position(PhysicalPosition::new(at.x + x as i32, at.y + y as i32));
        }
    });
}

/// Whether anybody can see the window.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Seen {
    Yes,
    /// Another program's window lies over all of it, or it is on another desktop or hidden.
    Covered,
    /// It is put away.
    Away,
}

thread_local! {
    /// When it was last looked up how the window can be seen, and what came of it.
    static LAST: std::cell::Cell<Option<(Instant, Seen)>> = const { std::cell::Cell::new(None) };
}

/// How the window can be seen, looked up twice a second at most. With `RILLUNE_SLIM_SEEN`, for
/// checks and measuring, other programs' windows do not count: somebody works on that screen.
pub fn seen(ui: &AppWindow) -> Seen {
    if let Some((at, seen)) = LAST.get()
        && at.elapsed() < Duration::from_millis(450)
    {
        return seen;
    }
    let seen = ui
        .window()
        .with_winit_window(|w| {
            if w.is_minimized() == Some(true) {
                Seen::Away
            } else if OUT_OF_SIGHT.get() || covered(w) && std::env::var_os("RILLUNE_SLIM_SEEN").is_none() {
                Seen::Covered
            } else {
                Seen::Yes
            }
        })
        .unwrap_or(Seen::Yes);
    LAST.set(Some((Instant::now(), seen)));
    seen
}

/// Whether one other window lies over all of this one. Only Windows has to be asked. A window that
/// might be seen through, or stands over all others as an overlay does, does not count, and
/// neither does one whose round corners might show what is under them.
#[cfg(windows)]
fn covered(window: &slint::winit_030::winit::window::Window) -> bool {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use std::ffi::c_void;
    #[link(name = "user32")]
    unsafe extern "system" {
        fn GetWindow(window: *mut c_void, which: u32) -> *mut c_void;
        fn IsWindowVisible(window: *mut c_void) -> i32;
        fn IsIconic(window: *mut c_void) -> i32;
        fn IsZoomed(window: *mut c_void) -> i32;
        fn GetWindowLongW(window: *mut c_void, which: i32) -> i32;
    }
    #[link(name = "dwmapi")]
    unsafe extern "system" {
        fn DwmGetWindowAttribute(window: *mut c_void, which: u32, to: *mut c_void, size: u32) -> i32;
    }
    const BEFORE: u32 = 3;
    const EXTENDED_STYLE: i32 = -20;
    // Topmost, seen through by the mouse, layered, and drawn by the program's own surface.
    const NOT_SOLID: i32 = 0x8 | 0x20 | 0x8_0000 | 0x20_0000;
    const FRAME: u32 = 9;
    const CLOAKED: u32 = 14;
    let Ok(RawWindowHandle::Win32(me)) = window.window_handle().map(|h| h.as_raw()) else { return false };
    let me = me.hwnd.get() as *mut c_void;
    // SAFETY: windows that have gone meanwhile are answered with an error or nothing, and what
    // is written to is as large as is said.
    let frame = |w: *mut c_void| unsafe {
        let mut r = [0i32; 4];
        (DwmGetWindowAttribute(w, FRAME, r.as_mut_ptr().cast(), 16) == 0).then_some(r)
    };
    let cloaked = |w: *mut c_void| unsafe {
        let mut c = 0u32;
        DwmGetWindowAttribute(w, CLOAKED, (&raw mut c).cast(), 4) == 0 && c != 0
    };
    // On another desktop.
    if cloaked(me) {
        return true;
    }
    let Some(mine) = frame(me) else { return false };
    let mut other = me;
    for _ in 0..400 {
        // SAFETY: as above; each call only asks about a window.
        unsafe {
            other = GetWindow(other, BEFORE);
            if other.is_null() {
                return false;
            }
            if IsWindowVisible(other) == 0 || IsIconic(other) != 0 || GetWindowLongW(other, EXTENDED_STYLE) & NOT_SOLID != 0 {
                continue;
            }
        }
        let zoomed = unsafe { IsZoomed(other) } != 0;
        if frame(other).is_some_and(|theirs| lies_over(theirs, mine, if zoomed { 0 } else { 12 })) && !cloaked(other) {
            return true;
        }
    }
    false
}
#[cfg(not(windows))]
fn covered(_: &slint::winit_030::winit::window::Window) -> bool {
    false
}
/// Whether one window (left, top, right, bottom) reaches past another on every side.
#[cfg(any(windows, test))]
fn lies_over(theirs: [i32; 4], mine: [i32; 4], past: i32) -> bool {
    theirs[0] + past <= mine[0] && theirs[1] + past <= mine[1] && theirs[2] - past >= mine[2] && theirs[3] - past >= mine[3]
}

/// Listen to the window's own events: the side buttons of the mouse everywhere, and
/// the top bar and the edges where there is no frame to do it.
pub fn listen(ui: &AppWindow) {
    if let Some((w, h)) = crate::shots::size() {
        ui.window().set_size(slint::LogicalSize::new(w, h));
    }
    // A slow first start has no screen to ask for a while. A window that fits is left alone.
    for wait in [0, 250, 1000, 2500, 5000] {
        let weak = ui.as_weak();
        slint::Timer::single_shot(Duration::from_millis(wait), move || {
            if let Some(ui) = weak.upgrade()
                && crate::shots::size().is_none()
            {
                fit(&ui);
            }
        });
    }
    let weak = ui.as_weak();
    let mut at = PhysicalPosition::new(0., 0.);
    let mut on_edge = false;
    let mut pressed: Option<Instant> = None;
    ui.window().on_winit_window_event(move |window, event| {
        let Some(ui) = weak.upgrade() else { return EventResult::Propagate };
        let nav = ui.global::<Nav>();
        let size = window.size();
        let free = EDGES && !window.is_maximized() && !window.is_fullscreen();
        let grip = GRIP * f64::from(window.scale_factor());
        let hold = |at: PhysicalPosition<f64>| {
            free.then(|| edge(at.x, at.y, f64::from(size.width), f64::from(size.height), grip)).flatten()
        };
        match event {
            WindowEvent::RedrawRequested => {
                crate::measure::painting();
                EventResult::Propagate
            }
            WindowEvent::Occluded(true) => {
                OUT_OF_SIGHT.set(true);
                LAST.set(None);
                EventResult::Propagate
            }
            // Come back to the front: what stood still moves on at once.
            WindowEvent::Focused(true) | WindowEvent::Occluded(false) => {
                OUT_OF_SIGHT.set(false);
                LAST.set(None);
                crate::wake();
                EventResult::Propagate
            }
            WindowEvent::CursorMoved { position, .. } => {
                at = *position;
                let side = hold(at);
                if side.is_some() || on_edge {
                    let icon = side.map_or(CursorIcon::Default, CursorIcon::from);
                    window.with_winit_window(|w| w.set_cursor(icon));
                }
                on_edge = side.is_some();
                if on_edge { EventResult::PreventDefault } else { EventResult::Propagate }
            }
            WindowEvent::MouseInput { state: ElementState::Pressed, button, .. } => match button {
                MouseButton::Back => {
                    nav.invoke_back();
                    EventResult::PreventDefault
                }
                MouseButton::Forward => {
                    nav.invoke_forward();
                    EventResult::PreventDefault
                }
                MouseButton::Left if hold(at).is_some() => {
                    if let Some(side) = hold(at) {
                        window.with_winit_window(|w| w.drag_resize_window(side));
                    }
                    EventResult::PreventDefault
                }
                MouseButton::Left if !window.is_fullscreen() && nav.get_on_bar() => {
                    if pressed.take().is_some_and(|t| t.elapsed() < Duration::from_millis(400)) {
                        toggle_maximized(&ui);
                    } else {
                        pressed = Some(Instant::now());
                        window.with_winit_window(|w| w.drag_window());
                    }
                    EventResult::PreventDefault
                }
                _ => EventResult::Propagate,
            },
            WindowEvent::DroppedFile(path) => {
                crate::columns::dropped(path.clone());
                EventResult::Propagate
            }
            _ => EventResult::Propagate,
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_window_is_never_larger_than_its_screen() {
        assert_eq!(fitted((1440, 900), (2560, 1440), 0), None);
        assert_eq!(fitted((1440, 900), (1440, 900), 0), None);
        assert_eq!(fitted((1440, 900), (1024, 768), 99), Some(((1024, 669), (0, 33))));
        assert_eq!(fitted((1440, 900), (1920, 800), 0), Some(((1440, 800), (240, 0))));
    }

    #[test]
    fn the_last_words_are_said_once_however_it_ends() {
        let said = std::rc::Rc::new(std::cell::Cell::new(0));
        let s = said.clone();
        at_the_end(move || s.set(s.get() + 1));
        last_words();
        last_words();
        assert_eq!(said.get(), 1);
    }

    #[test]
    fn only_a_mac_puts_the_program_in_the_dock() {
        assert_eq!(to_dock(), cfg!(target_os = "macos"));
        assert_eq!(TO_DOCK.take(), DOCK);
    }

    #[test]
    fn a_window_is_covered_only_by_one_that_reaches_past_it() {
        let mine = [100, 100, 900, 700];
        assert!(lies_over([0, 0, 1920, 1080], mine, 12));
        assert!(lies_over(mine, mine, 0), "both maximised on one screen");
        assert!(!lies_over(mine, mine, 12), "round corners show what is under them");
        assert!(!lies_over([0, 0, 899, 1080], mine, 0));
        assert!(!lies_over([200, 0, 1920, 1080], mine, 0));
    }

    #[test]
    fn the_edges_and_corners_are_taken_hold_of_and_the_inside_is_not() {
        let at = |x, y| edge(x, y, 1000., 600., 6.);
        assert_eq!(at(2., 2.), Some(ResizeDirection::NorthWest));
        assert_eq!(at(998., 300.), Some(ResizeDirection::East));
        assert_eq!(at(500., 598.), Some(ResizeDirection::South));
        assert_eq!(at(999., 599.), Some(ResizeDirection::SouthEast));
        assert_eq!(at(500., 300.), None);
    }
}
