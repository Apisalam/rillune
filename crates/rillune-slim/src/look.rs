//! The palette and shape the window wears, worked out the way the GPUI window works
//! them out: `theme::live` for the accent, intensity and brightness, then the
//! listener's own colours over it with `theme::customise`.

use rillune_core::{model::Settings, theme};
use slint::Color;

/// Light or dark for these settings, with `System` following the desktop.
pub fn light(settings: &Settings, system_dark: bool) -> bool {
    match settings.color_mode.as_str() {
        "Light" => true,
        "System" => !system_dark,
        "Dark" => false,
        _ => settings.theme.eq_ignore_ascii_case("light"),
    }
}

/// The palette for these settings. Performance mode always wears the main design,
/// so a saved classic or catalogue skin falls back to its dark ladder here.
pub fn palette(settings: &Settings, light: bool) -> theme::Palette {
    theme::of(settings, light)
}

pub fn color(rgb: u32) -> Color {
    Color::from_rgb_u8((rgb >> 16) as u8, (rgb >> 8) as u8, rgb as u8)
}

/// How an accent is stored and compared: `#RRGGBB` in capitals.
pub fn accent_key(rgb: u32) -> String {
    format!("#{rgb:06X}")
}

/// The swatches Settings offers: Riff's default hue, then its seven named accents.
pub fn swatches() -> Vec<(&'static str, u32)> {
    let mut all = vec![("Indigo", theme::DEFAULT_ACCENT)];
    all.extend(theme::ACCENTS.iter().copied());
    all
}

/// Behind a page, at the panel's two ends, at the bar's two ends.
fn wash_set(p: &theme::Palette, light: bool, rich: bool) -> [u32; 5] {
    theme::washes(p, light, rich)
}

/// What the accent is written on: every surface there is, the accent's own tint of a tile and
/// of the row that plays, and the wash behind a page.
fn grounds(p: &theme::Palette, light: bool) -> [(&'static str, u32); 8] {
    let tint = |ground: u32, strength: f32| theme::blend(ground, p.accent, strength);
    [
        ("the page", p.background),
        ("the window", p.lowest),
        ("a low surface", p.low),
        ("a panel", p.panel),
        ("a raised one", p.raised),
        ("a tile in the accent's tint", tint(p.panel, 0.18)),
        ("the row that plays", tint(p.background, 0.14)),
        ("the wash", wash_set(p, light, true)[0]),
    ]
}
/// The accent as words and marks are written in it: one colour that reads on all of them.
fn lit(p: &theme::Palette, light: bool) -> u32 {
    grounds(p, light).into_iter().fold(p.accent, |c, (_, ground)| theme::lit(c, ground))
}

/// The wash behind Home, the heads of lists, the panel and the bar: one colour, from the
/// accent, as strong as the words on it allow.
pub fn washes(ui: &crate::AppWindow, settings: &Settings, system_dark: bool, rich: bool) {
    use slint::ComponentHandle;
    let light = light(settings, system_dark);
    let p = palette(settings, light);
    let t = ui.global::<crate::Theme>();
    let [page, panel, foot, bar, end] = wash_set(&p, light, rich).map(color);
    t.set_wash(page);
    t.set_wash_panel(panel);
    t.set_wash_foot(foot);
    t.set_wash_bar(bar);
    t.set_wash_bar_end(end);
    t.set_rich(rich);
}

/// What a cover throws on what is behind it: in the dark the light of its own colours,
/// in the light a soft shadow. Made once for a cover and drawn under it.
pub fn glow(path: &std::path::Path, side: u32, spread: f32, dark: bool) -> Option<slint::Image> {
    let soft = if dark {
        let small = rillune_core::library::small_cover(path);
        let img = image::open(if small.is_file() { &small } else { path }).ok()?;
        let cut = img.width().min(img.height()).max(1);
        let img = img.crop_imm((img.width() - cut) / 2, (img.height() - cut) / 2, cut, cut);
        img.thumbnail_exact(10, 10).resize_exact(side, side, image::imageops::FilterType::CatmullRom).to_rgba8()
    } else {
        image::RgbaImage::from_pixel(side, side, image::Rgba([24, 20, 34, 255]))
    };
    let mut out = slint::SharedPixelBuffer::<slint::Rgba8Pixel>::new(side, side);
    let reach = side as f32 * spread;
    let middle = side as f32 / 2. - reach;
    for (i, (to, from)) in out.make_mut_slice().iter_mut().zip(soft.pixels()).enumerate() {
        let (x, y) = ((i as u32 % side) as f32 + 0.5, (i as u32 / side) as f32 + 0.5);
        let (dx, dy) = (((x - side as f32 / 2.).abs() - middle).max(0.), ((y - side as f32 / 2.).abs() - middle).max(0.));
        let near = (1. - (dx * dx + dy * dy).sqrt() / reach).clamp(0., 1.);
        let grey = from.0[..3].iter().map(|c| f32::from(*c)).sum::<f32>() / 3.;
        let lively = |c: u8| (grey + (f32::from(c) - grey) * 1.4).clamp(0., 255.) as u8;
        let strength = if dark { near * near * (3. - 2. * near) * 120. } else { near * near * near * 70. };
        *to = slint::Rgba8Pixel { r: lively(from.0[0]), g: lively(from.0[1]), b: lively(from.0[2]), a: strength as u8 };
    }
    Some(slint::Image::from_rgba8(out))
}

/// The ground of the full-screen lyrics and the colour written on it, as in the full app:
/// its own black in dark mode, the page's ground in light mode.
pub fn deep_tint(settings: &Settings, system_dark: bool) -> (Color, Color) {
    if light(settings, system_dark) {
        let p = palette(settings, true);
        (color(p.background), color(p.foreground))
    } else {
        (color(theme::KARAOKE_BASE), color(theme::KARAOKE_FOREGROUND))
    }
}

pub fn apply(ui: &crate::AppWindow, settings: &Settings, system_dark: bool) {
    use slint::ComponentHandle;
    let light = light(settings, system_dark);
    let p = palette(settings, light);
    let t = ui.global::<crate::Theme>();
    t.set_dark(!light);
    t.set_background(color(p.background));
    t.set_lowest(color(p.lowest));
    t.set_low(color(p.low));
    t.set_panel(color(p.panel));
    t.set_raised(color(p.raised));
    t.set_highest(color(p.highest));
    t.set_foreground(color(p.foreground));
    t.set_muted(color(p.muted));
    t.set_outline(color(p.outline));
    t.set_border(color(p.border));
    t.set_danger(color(p.danger));
    t.set_accent(color(p.accent));
    t.set_lit(color(lit(&p, light)));
    t.set_on_accent(color(p.on_accent));
    t.set_tidal_on_accent(color(tidal_ink_on(p.on_accent)));
    let (top, foot) = theme::brand(p.accent);
    t.set_brand_top(color(top));
    t.set_brand_foot(color(foot));
    t.set_window_icon(slint::Image::from_rgba8(slint::SharedPixelBuffer::clone_from_slice(&rillune_core::mark::rgba(p.accent, 64), 64, 64)));
    t.set_accent_container(color(p.accent_container));
    t.set_on_accent_container(color(p.on_accent_container));
    t.set_secondary_container(color(p.secondary_container));
    t.set_on_secondary_container(color(p.on_secondary_container));
    // The taskbar has a picture of its own on Windows.
    #[cfg(windows)]
    {
        use slint::winit_030::{
            WinitWindowAccessor,
            winit::{platform::windows::WindowExtWindows, window::Icon},
        };
        if let Ok(icon) = Icon::from_rgba(rillune_core::mark::rgba(p.accent, 64), 64, 64) {
            let set = |ui: &crate::AppWindow, icon| ui.window().with_winit_window(|w| w.set_taskbar_icon(Some(icon)));
            if set(ui, icon.clone()).is_none() {
                // At the start there is no window yet.
                let weak = ui.as_weak();
                slint::Timer::single_shot(std::time::Duration::from_millis(400), move || {
                    if let Some(ui) = weak.upgrade() {
                        set(&ui, icon);
                    }
                });
            }
        }
    }
    let (corner, density) = theme::shape(&settings.corner_style, &settings.density);
    t.set_corner(corner);
    t.set_density(density);
    t.set_reduced_motion(settings.reduced_motion);
}

#[cfg(test)]
mod tests {
    use super::*;

    use theme::contrast;

    #[test]
    fn every_accent_reads_in_light_and_in_dark() {
        let mut bad = Vec::new();
        for mode in ["Light", "Dark"] {
            for (name, accent) in swatches() {
                let s = Settings { color_mode: mode.into(), accent: format!("#{accent:06X}"), ..Settings::default() };
                let p = palette(&s, mode == "Light");
                for (what, a, b, least) in [
                    ("words on the page", p.foreground, p.background, 4.5),
                    ("words on a panel", p.foreground, p.panel, 4.5),
                    ("words on a raised one", p.foreground, p.raised, 4.5),
                    ("quiet words on the page", p.muted, p.background, 4.5),
                    ("quiet words on a panel", p.muted, p.panel, 4.5),
                    ("a pressed button", p.on_accent, p.accent, 4.5),
                    ("a chosen one", p.on_accent_container, p.accent_container, 4.5),
                    ("a slider's fill on a panel", p.accent, p.panel, 2.2),
                ] {
                    let c = contrast(a, b);
                    if c < least {
                        bad.push(format!("{mode} {name}: {what} {a:06x} on {b:06x} = {c:.2}"));
                    }
                }
                for (ground, b) in grounds(&p, mode == "Light") {
                    let c = contrast(lit(&p, mode == "Light"), b);
                    if c < 4.5 {
                        bad.push(format!("{mode} {name}: a lit word on {ground} {b:06x} = {c:.2}"));
                    }
                }
                let (top, foot) = theme::brand(p.accent);
                if contrast(top, 0xffffff) < 3. || contrast(foot, 0xffffff) < 4.5 {
                    bad.push(format!("{mode} {name}: the logo on {top:06x} and {foot:06x}"));
                }
                let (ground, ink) = deep_tint(&s, false);
                let rgb = |c: Color| u32::from(c.red()) << 16 | u32::from(c.green()) << 8 | u32::from(c.blue());
                if contrast(rgb(ground), rgb(ink)) < 7. {
                    bad.push(format!("{mode} {name}: the full lyrics"));
                }
            }
        }
        assert!(bad.is_empty(), "{}", bad.join("
"));
    }

    #[test]
    fn system_follows_the_desktop_and_the_others_ignore_it() {
        let mut s = Settings { color_mode: "System".into(), ..Settings::default() };
        assert!(light(&s, false));
        assert!(!light(&s, true));
        s.color_mode = "Light".into();
        assert!(light(&s, true));
        s.color_mode = "Dark".into();
        assert!(!light(&s, false));
    }

    #[test]
    fn the_palette_is_the_one_the_main_window_paints_with() {
        let s = Settings::default();
        assert_eq!(
            palette(&s, false),
            theme::customise(
                theme::live("Dark", &s.accent, &s.palette_style, s.theme_intensity, s.theme_brightness, s.tint_background),
                "",
                "",
                ""
            )
        );
        let light_p = palette(&s, true);
        assert!(light_p.background > palette(&s, false).background, "light mode has the lighter page");
    }

    #[test]
    fn custom_colours_win_and_classic_skins_keep_the_main_design() {
        let s = Settings { custom_background: "#101418".into(), theme: "Amp".into(), ..Settings::default() };
        let p = palette(&s, false);
        assert_eq!(p.background, 0x101418);
        assert_ne!(p, theme::live("Amp", &s.accent, &s.palette_style, 85, 20, false));
    }

    #[test]
    fn the_wash_is_the_accents_and_can_be_read_on() {
        for accent in ["", "#b69df8", "#f2c94c", "#10b981", "#ef4444"] {
            let s = Settings { accent: accent.into(), ..Settings::default() };
            for light in [false, true] {
                let p = palette(&s, light);
                for w in wash_set(&p, light, true) {
                    assert!(theme::contrast(w, p.muted) >= 4.5 && theme::contrast(w, p.foreground) >= 4.5, "{accent} {light} {w:06x}");
                }
                // In performance mode the surfaces are the plain ones.
                assert_eq!(wash_set(&p, light, false)[1..], [p.panel; 4]);
            }
        }
    }

    #[test]
    fn what_deletes_can_be_read_in_both_modes() {
        for accent in ["", "#b69df8", "#f2c94c", "#10b981", "#ef4444", "#9aa0a6"] {
            let settings = Settings { accent: accent.into(), ..Settings::default() };
            for light in [false, true] {
                let p = palette(&settings, light);
                let seen = rillune_core::theme::contrast(p.danger, p.panel);
                assert!(seen >= 4.5, "{accent} light={light}: {seen}");
            }
        }
    }

    /// One accent: a colour that is written into a page is one nobody can change.
    #[test]
    fn no_page_has_a_colour_of_its_own() {
        // The two reds are the window's close button, as the system has it; the green is the
        // Classic design's, in its small picture.
        // A Mac's three lights are its own colours, as the close button's red is Windows's.
        let allowed = ["#ff5f57", "#febc2e", "#28c840", "#6dd58c", "#a51f1f", "#c42b2b", "#00000085", "#00000000", "#00000080", "#ffffff", "#000000", "#0f0f1185"];
        for (name, text) in [
            ("app", include_str!("../ui/app.slint")),
            ("pages", include_str!("../ui/pages.slint")),
            ("shell", include_str!("../ui/shell.slint")),
            ("widgets", include_str!("../ui/widgets.slint")),
            ("popups", include_str!("../ui/popups.slint")),
            ("sound", include_str!("../ui/sound.slint")),
            ("import", include_str!("../ui/import.slint")),
            ("saving", include_str!("../ui/saving.slint")),
            ("settings", include_str!("../ui/settings.slint")),
            ("welcome", include_str!("../ui/welcome.slint")),
            ("devices", include_str!("../ui/devices.slint")),
            ("mini", include_str!("../ui/mini.slint")),
            ("smart", include_str!("../ui/smart.slint")),
            ("meet", include_str!("../ui/meet.slint")),
            ("decks", include_str!("../ui/decks.slint")),
            ("columns", include_str!("../ui/columns.slint")),
            ("columns_state", include_str!("../ui/columns_state.slint")),
        ] {
            // The small picture of the Classic design is drawn in that design's colours.
            for line in text.lines().filter(|l| !l.trim_start().starts_with("//") && !(name == "settings" && l.contains("d4."))) {
                for word in line.split(|c: char| !(c == '#' || c.is_ascii_hexdigit())).filter(|w| w.starts_with('#') && w.len() >= 7) {
                    // Black in any strength dims what is behind it.
                    let dims = word.len() == 9 && word.starts_with("#000000");
                    assert!(dims || allowed.contains(&word.to_ascii_lowercase().as_str()), "{name}: {line}");
                }
            }
        }
    }

    #[test]
    fn the_default_accent_is_offered_first_and_matches_how_it_is_stored() {
        let all = swatches();
        assert_eq!(all[0].1, theme::DEFAULT_ACCENT);
        assert_eq!(accent_key(theme::accent(&Settings::default().accent)), accent_key(all[0].1));
        assert_eq!(all.len(), 8);
    }
}

/// TIDAL's mark is only ever white or black: on a colour, whichever the colour's own words are
/// closer to.
fn tidal_ink_on(words: u32) -> u32 {
    let (r, g, b) = ((words >> 16) & 0xff, (words >> 8) & 0xff, words & 0xff);
    if r * 299 + g * 587 + b * 114 > 128_000 { 0xffffff } else { 0x000000 }
}
