//! A phone steering this computer: the host of `rillune_core::remote`, the code to show, and
//! what the phone asks, done as if it were pressed here.
use crate::{App, AppWindow, Pair, shared};
use rillune_core::{
    audio::State,
    remote::{Ask, Event, Host},
};
use slint::ComponentHandle;
use std::sync::mpsc::Receiver;

#[derive(Default)]
pub(crate) struct Steer {
    host: Option<(Host, Receiver<Event>)>,
}
impl Steer {
    pub(crate) fn on(&self) -> bool {
        self.host.is_some()
    }
}

/// What this computer is called on the phone: its own name, or plainer words.
fn name() -> String {
    let own = std::env::var("COMPUTERNAME").or_else(|_| std::env::var("HOSTNAME")).unwrap_or_default();
    let own = own.trim();
    if own.is_empty() { "This computer".into() } else { own.to_owned() }
}

/// Where a phone reaches this computer, as it is typed on an iPhone: its address on the home
/// network and the port. Nothing is sent to find it out.
pub(crate) fn address(app: &App) -> Option<String> {
    let (host, _) = app.steer.host.as_ref()?;
    let socket = std::net::UdpSocket::bind("0.0.0.0:0").ok()?;
    socket.connect("192.0.2.1:9").ok()?;
    Some(format!("{}:{}", socket.local_addr().ok()?.ip(), host.port))
}

/// Open or close the way for phones, as the setting says.
pub(crate) fn apply(ui: &AppWindow, app: &mut App) {
    let wanted = app.settings.remote_host && std::env::var_os("RILLUNE_NO_SYSTEM").is_none();
    match (wanted, app.steer.host.is_some()) {
        (true, false) => {
            let (tx, rx) = std::sync::mpsc::channel();
            match Host::start(&name(), &app.data, tx) {
                Ok(host) => app.steer.host = Some((host, rx)),
                Err(e) => ui.global::<crate::Nav>().invoke_say(shared(&e.to_string())),
            }
        }
        (false, true) => {
            app.steer.host = None;
            ui.global::<Pair>().set_shown(false);
        }
        _ => {}
    }
}

/// What the phones are told, and what they asked.
pub(crate) fn step(ui: &AppWindow, app: &mut App, st: &State) {
    let Some((host, events)) = &app.steer.host else { return };
    host.publish(rillune_core::remote::now_of(st, app.settings.volume));
    let asked: Vec<Event> = events.try_iter().collect();
    for e in asked {
        let pair = ui.global::<Pair>();
        match e {
            Event::Code { phone, code } => {
                pair.set_phone(shared(&phone));
                pair.set_code(shared(&format!("{} {}", &code[..3], &code[3..])));
                pair.set_shown(true);
            }
            Event::CodeGone => pair.set_shown(false),
            Event::Paired { phone } => ui.global::<crate::Nav>().invoke_say(shared(&format!("{phone} may steer this computer now."))),
            Event::Asked(ask) => act(app, ask),
        }
    }
}

fn act(app: &mut App, ask: Ask) {
    let queue = app.engine.state().queue.as_ref().clone();
    if let Some(command) = rillune_core::remote::command_for(ask, &queue, &app.store, &mut app.settings) {
        let _ = app.engine.send(command);
    }
}
