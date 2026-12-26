//! Classic's window as it was before Slint drew it: winit's own window, and the picture put
//! into its buffer by hand. A phone still has it, and `RILLUNE_CLASSIC=direct` asks for it.

use crate::{
    Exit,
    player::{Lite, Pane, Stroke},
    skin::{self, ROW},
    sprites::Sheet,
};
use std::{num::NonZeroU32, rc::Rc};
use winit::{
    application::ApplicationHandler,
    dpi::PhysicalSize,
    event::{ElementState, MouseButton, MouseScrollDelta, WindowEvent},
    event_loop::{ActiveEventLoop, ControlFlow, EventLoop, EventLoopProxy},
    keyboard::{Key, ModifiersState, NamedKey},
    window::{Icon, Window, WindowId},
};

struct Direct {
    lite: Lite,
    /// The keys held with another, for a Mac's own Command keys.
    mods: ModifiersState,
    window: Option<Rc<Window>>,
    context: Option<softbuffer::Context<Rc<Window>>>,
    surface: Option<softbuffer::Surface<Rc<Window>, Rc<Window>>>,
    /// What is on the screen: only rows that differ go there.
    drawn: Sheet,
}

impl Pane for Window {
    fn scale(&self) -> f64 {
        self.scale_factor()
    }
    fn screen(&self) -> Option<u32> {
        self.current_monitor().map(|m| m.size().height)
    }
    fn resize(&self, dot: u32, high: i32) {
        let _ = self.request_inner_size(PhysicalSize::new(skin::WIDTH as u32 * dot, high as u32 * dot));
    }
    fn place(&self) -> Option<[f64; 4]> {
        let (at, size, s) = (self.outer_position().ok()?, self.inner_size(), self.scale_factor());
        Some([at.x as f64 / s, at.y as f64 / s, size.width as f64 / s, size.height as f64 / s])
    }
    fn drag(&self) {
        let _ = self.drag_window();
    }
    fn minimise(&self) {
        self.set_minimized(true);
    }
}

impl Direct {
    /// Draw the window, and put on the screen what is different from last time.
    fn paint(&mut self) {
        let Some(window) = self.window.clone() else { return };
        let size = window.inner_size();
        let (Some(pw), Some(ph)) = (NonZeroU32::new(size.width), NonZeroU32::new(size.height)) else {
            return;
        };
        self.lite.draw();
        let canvas = &self.lite.canvas;
        let Some(surface) = &mut self.surface else { return };
        if surface.resize(pw, ph).is_ok()
            && let Ok(mut buffer) = surface.buffer_mut()
        {
            let (sw, sh) = (size.width as usize, size.height as usize);
            let zoom = self.lite.scale() as usize;
            // The buffer keeps what was in it only as far as it says it does.
            let fresh = buffer.age() != 1 || self.drawn.h != canvas.h;
            let wide = skin::WIDTH as usize;
            let mut top = None;
            let mut bottom = 0;
            for y in 0..canvas.h {
                let row = &canvas.px[y * wide..(y + 1) * wide];
                if !fresh && self.drawn.px[y * wide..(y + 1) * wide] == *row {
                    continue;
                }
                let first = y * zoom * sw;
                if (y + 1) * zoom > sh {
                    break;
                }
                top.get_or_insert(y * zoom);
                bottom = (y + 1) * zoom;
                let line = &mut buffer[first..first + sw];
                for (x, cell) in line.chunks_mut(zoom).take(wide).enumerate() {
                    // A Mac shows what is opaque, and nothing else.
                    cell.fill(row[x] | 0xff00_0000);
                }
                for k in 1..zoom {
                    buffer.copy_within(first..first + sw, first + k * sw);
                }
            }
            self.drawn.clone_from(canvas);
            match top {
                Some(top) if !fresh => {
                    let damage = softbuffer::Rect {
                        x: 0,
                        y: top as u32,
                        width: pw,
                        height: NonZeroU32::new((bottom - top) as u32).unwrap_or(NonZeroU32::MIN),
                    };
                    let _ = buffer.present_with_damage(&[damage]);
                }
                Some(_) => {
                    let _ = buffer.present();
                }
                None => {}
            }
        }
    }
}

/// What a key is here, if anything.
fn stroke(key: Key<&str>) -> Option<Stroke> {
    Some(match key {
        Key::Named(NamedKey::Space) => Stroke::Space,
        Key::Named(NamedKey::ArrowLeft) => Stroke::Left,
        Key::Named(NamedKey::ArrowRight) => Stroke::Right,
        Key::Named(NamedKey::ArrowUp) => Stroke::Up,
        Key::Named(NamedKey::ArrowDown) => Stroke::Down,
        Key::Named(NamedKey::Enter) => Stroke::Enter,
        Key::Named(NamedKey::Escape) => Stroke::Escape,
        Key::Named(NamedKey::Backspace) => Stroke::Backspace,
        Key::Named(NamedKey::Delete) => Stroke::Delete,
        Key::Character(c) => Stroke::Text(c.into()),
        _ => return None,
    })
}

impl ApplicationHandler<()> for Direct {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.window.is_some() {
            return;
        }
        let display = event_loop.primary_monitor().map_or(1., |m| m.scale_factor());
        let zoom = self.lite.scale_on(display, None);
        let mut attrs = Window::default_attributes()
            .with_title("Rillune")
            .with_decorations(false)
            .with_resizable(false)
            // A window a test opens does not take the keyboard from whatever the person is doing.
            .with_active(std::env::var_os("RILLUNE_NO_SYSTEM").is_none())
            .with_inner_size(PhysicalSize::new(skin::WIDTH as u32 * zoom, self.lite.high() as u32 * zoom))
            .with_window_icon(crate::icon().and_then(|(px, w, h)| Icon::from_rgba(px, w, h).ok()));
        if let Some((x, y)) = self.lite.place() {
            attrs = attrs.with_position(winit::dpi::LogicalPosition::new(x, y));
        }
        let Ok(window) = event_loop.create_window(attrs) else {
            event_loop.exit();
            return;
        };
        let window = Rc::new(window);
        let Ok(context) = softbuffer::Context::new(window.clone()) else {
            event_loop.exit();
            return;
        };
        let Ok(surface) = softbuffer::Surface::new(&context, window.clone()) else {
            event_loop.exit();
            return;
        };
        self.window = Some(window.clone());
        self.context = Some(context);
        self.surface = Some(surface);
        self.lite.open(window);
    }

    fn user_event(&mut self, _: &ActiveEventLoop, _: ()) {
        // The engine published a change.
        self.lite.follow();
    }

    fn window_event(&mut self, _: &ActiveEventLoop, _: WindowId, event: WindowEvent) {
        let lite = &mut self.lite;
        match event {
            WindowEvent::CloseRequested => lite.leave(),
            WindowEvent::RedrawRequested => self.paint(),
            WindowEvent::ScaleFactorChanged { .. } => {
                lite.fit();
                lite.redraw();
            }
            WindowEvent::Resized(_) => {
                self.drawn = Sheet::default();
                lite.redraw();
            }
            WindowEvent::Focused(on) => lite.focus(on),
            WindowEvent::CursorMoved { position, .. } => {
                let s = lite.scale() as f32;
                lite.moved(position.x as f32 / s, position.y as f32 / s);
            }
            WindowEvent::MouseInput { state: ElementState::Pressed, button: MouseButton::Left, .. } => lite.pressed(),
            WindowEvent::MouseInput { state: ElementState::Released, button: MouseButton::Left, .. } => lite.released(),
            WindowEvent::MouseWheel { delta, .. } => {
                let lines = match delta {
                    MouseScrollDelta::LineDelta(_, y) => -y * 3.,
                    MouseScrollDelta::PixelDelta(p) => -(p.y as f32) / (ROW * lite.scale() as i32) as f32,
                };
                lite.wheel(lines);
            }
            WindowEvent::DroppedFile(path) => lite.dropped(path),
            WindowEvent::ModifiersChanged(m) => self.mods = m.state(),
            WindowEvent::KeyboardInput { event, .. } if event.state == ElementState::Pressed => {
                if let Some(stroke) = stroke(event.logical_key.as_ref()) {
                    lite.key(stroke, self.mods.super_key());
                }
            }
            _ => {}
        }
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        let until = self.lite.turn();
        event_loop.set_control_flow(until.map_or(ControlFlow::Wait, ControlFlow::WaitUntil));
        if self.lite.leaving {
            return event_loop.exit();
        }
        if self.lite.stale()
            && let Some(w) = &self.window
        {
            w.request_redraw();
        }
    }
}

pub fn run(lite: Lite) -> anyhow::Result<Exit> {
    let event_loop = EventLoop::<()>::with_user_event().build()?;
    let mut direct = Direct { lite, mods: ModifiersState::empty(), window: None, context: None, surface: None, drawn: Sheet::default() };
    // Wake the window whenever the engine publishes a change.
    let proxy: EventLoopProxy<()> = event_loop.create_proxy();
    let updates = direct.lite.engine.updates.clone();
    std::thread::Builder::new()
        .name("rillune-lite-wake".into())
        .spawn(move || {
            while updates.recv_blocking().is_ok() {
                if proxy.send_event(()).is_err() {
                    break;
                }
            }
        })?;
    event_loop.run_app(&mut direct)?;
    Ok(direct.lite.exit)
}
