//! The window without the system's frame: Rillune's own top bar moves it, its own buttons
//! close it, its edges resize it, and the system still gives it its shadow and rounded
//! corners. It is the same on Windows, Linux and macOS. On macOS the system's bar is still
//! there for what it does (shadow, corners, edges), but nothing of it is seen.

use crate::{AppWindow, Nav};
use slint::{
    ComponentHandle,
    winit_030::{
        EventResult, WinitWindowAccessor,
        winit::{
            dpi::PhysicalPosition,
            event::{ElementState, MouseButton, WindowEvent},
            window::{CursorIcon, ResizeDirection, WindowAttributes},
        },
    },
};
use std::time::{Duration, Instant};

/// Whether the edges are taken hold of here. A Mac's window still has the system's.
const EDGES: bool = !cfg!(target_os = "macos");
/// How close to the edge a press takes hold of it, in logical pixels.
const GRIP: f64 = 6.;

/// Before the first window: the software renderer, and the frame's leftovers.
pub fn backend() -> Result<(), slint::PlatformError> {
    // The desktop knows its window by this, for the icon and the name.
    let _ = slint::set_xdg_app_id(std::env::var("FLATPAK_ID").unwrap_or_else(|_| "rillune".into()));
    slint::BackendSelector::new()
        .backend_name("winit".into())
        .renderer_name("software".into())
        .with_winit_window_attributes_hook(dress)
        .select()
}

fn dress(attributes: WindowAttributes) -> WindowAttributes {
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
    let window = ui.window();
    let mut now = (window.size(), window.position(), window.is_maximized());
    #[cfg(windows)]
    if let Some((size, at)) = let_down(ui) {
        now = (size, at, true);
    }
    now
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
    fn the_edges_and_corners_are_taken_hold_of_and_the_inside_is_not() {
        let at = |x, y| edge(x, y, 1000., 600., 6.);
        assert_eq!(at(2., 2.), Some(ResizeDirection::NorthWest));
        assert_eq!(at(998., 300.), Some(ResizeDirection::East));
        assert_eq!(at(500., 598.), Some(ResizeDirection::South));
        assert_eq!(at(999., 599.), Some(ResizeDirection::SouthEast));
        assert_eq!(at(500., 300.), None);
    }
}
