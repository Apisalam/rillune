//! Rillune's lightweight classic window.
//!
//! The same player as the full app — the same engine, library, queue and settings
//! from `rillune-core` — in a window the size of a hand, drawn from the bitmap sheets of a
//! skin. `player` is what it does and how it looks, at one dot a pixel; `window` puts that
//! on the screen with Slint's software renderer, in strips of which only those that changed
//! are painted. No GPU renderer and no fonts: the window wakes when the music or the
//! listener does something and otherwise sleeps.

mod direct;
mod player;
mod skin;
mod sprites;
#[cfg(not(target_os = "android"))]
mod strips;
#[cfg(not(target_os = "android"))]
mod window;

/// The two ways the classic window ends: closed, or handing over to the full player.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Exit {
    Closed,
    FullPlayer,
}

/// The window's icon: its pixels, and how wide and tall it is.
fn icon() -> Option<(Vec<u8>, u32, u32)> {
    let (_, png) = rillune_core::pack::ICON_PNGS.iter().find(|(s, _)| *s == 32)?;
    let rgba = image::load_from_memory(png).ok()?.to_rgba8();
    let (w, h) = rgba.dimensions();
    Some((rgba.into_raw(), w, h))
}

/// Run the classic window until it is closed or hands over to the full player.
/// `resume` is set when the full player just handed over, so the song carries on.
pub fn run(resume: bool) -> anyhow::Result<Exit> {
    let lite = player::Lite::new(resume)?;
    #[cfg(not(target_os = "android"))]
    if std::env::var_os("RILLUNE_CLASSIC").is_none_or(|way| way != "direct") {
        return window::run(lite);
    }
    direct::run(lite)
}
