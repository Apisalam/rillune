//! The notification area icon Riff keeps: a click shows or hides the window, and
//! its menu holds Show/Hide, Play/Pause, Next, Previous and Quit.
//!
//! Windows draws it with `tray-icon`, whose hidden window lives on the thread that
//! made it, which is GPUI's own thread with its own message loop, so nothing extra
//! runs. Linux publishes a StatusNotifierItem over D-Bus with `ksni`, which every
//! current panel reads (GNOME needs the AppIndicator extension). Both hand what was
//! pressed to the app as an [`Action`].

use super::Action;
#[cfg(any(windows, target_os = "linux"))]
use super::send;

/// The menu, in order: the id each entry reports and the words it shows.
pub const MENU: [(&str, &str); 5] = [
    ("toggle", "Show/Hide"),
    ("play", "Play/Pause"),
    ("next", "Next"),
    ("previous", "Previous"),
    ("quit", "Quit"),
];

pub fn action(id: &str) -> Option<Action> {
    match id {
        "toggle" => Some(Action::ToggleWindow),
        "play" => Some(Action::PlayPause),
        "next" => Some(Action::Next),
        "previous" => Some(Action::Previous),
        "quit" => Some(Action::Quit),
        _ => None,
    }
}

/// The app's own mark at `size` pixels, as RGBA, from the pictures in the
/// executable's icon. A Mac has no tray here: the Dock is where Rillune waits.
#[cfg(any(windows, target_os = "linux", test))]
fn picture(size: u32) -> Option<(Vec<u8>, u32)> {
    let pictures = crate::pack::icon_pictures();
    let (_, payload) = pictures
        .iter()
        .find(|(side, _)| *side >= size)
        .or_else(|| pictures.last())?;
    let image = image::load_from_memory(payload).ok()?.to_rgba8();
    let image = if image.width() != size {
        image::imageops::resize(&image, size, size, image::imageops::FilterType::Triangle)
    } else {
        image
    };
    Some((image.into_raw(), size))
}

#[cfg(windows)]
mod native {
    use super::*;
    use tray_icon::menu::{Menu, MenuEvent, MenuItem, PredefinedMenuItem};
    use tray_icon::{MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};

    pub struct Tray {
        _icon: TrayIcon,
        play: MenuItem,
    }

    impl Tray {
        pub fn start() -> Option<Self> {
            match Self::build() {
                Ok(tray) => Some(tray),
                Err(error) => {
                    crate::secret::log(format_args!("Rillune: no tray icon: {error}"));
                    None
                }
            }
        }
        fn build() -> Result<Self, String> {
            let (rgba, size) = picture(32).ok_or("the app icon did not decode")?;
            let icon = tray_icon::Icon::from_rgba(rgba, size, size).map_err(|e| e.to_string())?;
            let menu = Menu::new();
            let mut play = None;
            for (index, (id, label)) in MENU.iter().enumerate() {
                if *id == "quit" || index == 1 {
                    let _ = menu.append(&PredefinedMenuItem::separator());
                }
                let item = MenuItem::with_id(*id, *label, true, None);
                let _ = menu.append(&item);
                if *id == "play" {
                    play = Some(item);
                }
            }
            MenuEvent::set_event_handler(Some(|event: MenuEvent| {
                if let Some(action) = action(event.id.0.as_str()) {
                    send(action);
                }
            }));
            TrayIconEvent::set_event_handler(Some(|event: TrayIconEvent| {
                if let TrayIconEvent::Click {
                    button: MouseButton::Left,
                    button_state: MouseButtonState::Up,
                    ..
                } = event
                {
                    send(Action::ToggleWindow);
                }
            }));
            let icon = TrayIconBuilder::new()
                .with_icon(icon)
                .with_tooltip("Rillune")
                .with_menu(Box::new(menu))
                // The left button toggles the window; the menu is on the right.
                .with_menu_on_left_click(false)
                .build()
                .map_err(|e| e.to_string())?;
            Ok(Self {
                _icon: icon,
                play: play.ok_or("the menu has no play entry")?,
            })
        }
        pub fn set_playing(&self, playing: bool) {
            self.play.set_text(if playing { "Pause" } else { "Play" });
        }
    }
}

#[cfg(target_os = "linux")]
mod native {
    use super::*;
    use ksni::blocking::{Handle, TrayMethods};

    struct Item {
        playing: bool,
        icon: Vec<ksni::Icon>,
    }

    impl ksni::Tray for Item {
        fn id(&self) -> String {
            "rillune".into()
        }
        fn title(&self) -> String {
            "Rillune".into()
        }
        fn icon_name(&self) -> String {
            // The menu entry `--install-desktop` writes installs this name too.
            "rillune".into()
        }
        fn icon_pixmap(&self) -> Vec<ksni::Icon> {
            self.icon.clone()
        }
        fn activate(&mut self, _x: i32, _y: i32) {
            send(Action::ToggleWindow);
        }
        fn menu(&self) -> Vec<ksni::MenuItem<Self>> {
            use ksni::menu::{MenuItem, StandardItem};
            let mut items = Vec::new();
            for (index, (id, label)) in MENU.iter().enumerate() {
                if *id == "quit" || index == 1 {
                    items.push(MenuItem::Separator);
                }
                let label = if *id == "play" {
                    if self.playing { "Pause" } else { "Play" }.to_string()
                } else {
                    label.to_string()
                };
                let id = *id;
                items.push(
                    StandardItem {
                        label,
                        activate: Box::new(move |_: &mut Self| {
                            if let Some(action) = action(id) {
                                send(action);
                            }
                        }),
                        ..Default::default()
                    }
                    .into(),
                );
            }
            items
        }
    }

    pub struct Tray {
        handle: Handle<Item>,
    }

    impl Tray {
        pub fn start() -> Option<Self> {
            // StatusNotifierItem wants ARGB in network order.
            let icon = picture(32)
                .map(|(rgba, size)| {
                    let data = rgba
                        .chunks_exact(4)
                        .flat_map(|p| [p[3], p[0], p[1], p[2]])
                        .collect();
                    vec![ksni::Icon {
                        width: size as i32,
                        height: size as i32,
                        data,
                    }]
                })
                .unwrap_or_default();
            let handle = Item {
                playing: false,
                icon,
            }
            .spawn()
            .ok()?;
            Some(Self { handle })
        }
        pub fn set_playing(&self, playing: bool) {
            self.handle.update(|item| item.playing = playing);
        }
    }
}

#[cfg(not(any(windows, target_os = "linux")))]
mod native {
    pub struct Tray;
    impl Tray {
        pub fn start() -> Option<Self> {
            None
        }
        pub fn set_playing(&self, _playing: bool) {}
    }
}

pub use native::Tray;

/// Riff hides to the tray when the window is closed on Windows, where that is what
/// players do; on Linux a closed window quits, because some panels show no tray.
pub fn close_to_tray_by_default() -> bool {
    cfg!(windows)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_menu_entry_does_something() {
        for (id, _) in MENU {
            assert!(action(id).is_some(), "{id}");
        }
        assert_eq!(action("toggle"), Some(Action::ToggleWindow));
        assert_eq!(action("nothing"), None);
    }

    #[test]
    fn the_tray_has_a_picture_to_show() {
        let (rgba, size) = picture(32).expect("the executable icon decodes");
        assert_eq!(size, 32);
        assert_eq!(rgba.len(), 32 * 32 * 4);
        assert!(rgba.chunks_exact(4).any(|p| p[3] > 0));
    }
}
