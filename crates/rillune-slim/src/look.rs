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
    let base = theme::live(
        if light { "Light" } else { "Dark" },
        &settings.accent,
        &settings.palette_style,
        settings.theme_intensity,
        settings.theme_brightness,
        settings.tint_background,
    );
    theme::customise(base, &settings.custom_background, &settings.custom_surface, &settings.custom_text)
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

/// The wash behind the lyrics page: the cover's colour laid into the panel. On a
/// light page the colour is lifted 60 % toward white first, so the wash stays pastel.
pub fn cover_tint(settings: &Settings, system_dark: bool, cover: Option<u32>) -> Color {
    let light = light(settings, system_dark);
    let p = palette(settings, light);
    let Some(rgb) = cover else { return color(p.panel) };
    let rgb = if light { theme::blend(rgb, 0xffffff, 0.6) } else { rgb };
    color(theme::blend(p.panel, rgb, if light { 0.55 } else { 0.32 }))
}

/// The ground of the full-screen lyrics: the cover's colour (or the accent's) taken
/// down until white words read on it, as the main design's lyrics board does.
pub fn deep_tint(settings: &Settings, cover: Option<u32>) -> Color {
    let mut rgb = cover.unwrap_or_else(|| theme::accent(&settings.accent));
    for _ in 0..12 {
        if luminance(rgb) <= 0.09 {
            break;
        }
        rgb = theme::blend(rgb, 0x000000, 0.18);
    }
    color(rgb)
}

/// The wash behind a collection's header: its cover's colour in the dark ladder, a
/// pastel of it in the light one.
pub fn header_tint(settings: &Settings, system_dark: bool, cover: Option<u32>) -> Color {
    let light = light(settings, system_dark);
    let p = palette(settings, light);
    let Some(rgb) = cover else { return color(p.accent_container) };
    if light {
        color(theme::blend(rgb, 0xffffff, 0.6))
    } else {
        color(theme::blend(p.background, rgb, 0.55))
    }
}

/// Relative luminance, 0 for black to 1 for white.
pub fn luminance(rgb: u32) -> f32 {
    let ch = |shift: u32| {
        let c = ((rgb >> shift) & 0xff) as f32 / 255.;
        if c <= 0.03928 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) }
    };
    0.2126 * ch(16) + 0.7152 * ch(8) + 0.0722 * ch(0)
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
    t.set_on_accent(color(p.on_accent));
    t.set_accent_container(color(p.accent_container));
    t.set_on_accent_container(color(p.on_accent_container));
    t.set_secondary_container(color(p.secondary_container));
    t.set_on_secondary_container(color(p.on_secondary_container));
    let (corner, density) = theme::shape(&settings.corner_style, &settings.density);
    t.set_corner(corner);
    t.set_density(density);
    t.set_reduced_motion(settings.reduced_motion);
}

#[cfg(test)]
mod tests {
    use super::*;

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
    fn the_cover_tint_stays_near_the_panel_and_pastel_in_light() {
        let mut s = Settings { color_mode: "Dark".into(), ..Settings::default() };
        let panel = palette(&s, false).panel;
        assert_eq!(cover_tint(&s, true, None), color(panel), "no cover, no wash");
        let red = cover_tint(&s, true, Some(0xff0000));
        assert!(red.red() > red.green() && red.red() < 0xff);
        s.color_mode = "Light".into();
        let pastel = cover_tint(&s, false, Some(0x0000ff));
        assert!(pastel.red() > 0xb0 && pastel.blue() > pastel.red(), "a light wash is pastel, not muddy");
    }

    #[test]
    fn white_words_read_on_the_lyrics_ground() {
        let s = Settings::default();
        for cover in [0xffffff, 0xf5b83d, 0x6dd58c, 0x101010] {
            let c = deep_tint(&s, Some(cover));
            let rgb = (u32::from(c.red()) << 16) | (u32::from(c.green()) << 8) | u32::from(c.blue());
            assert!(luminance(rgb) <= 0.09, "{cover:06x} gives {rgb:06x}");
            // White on it holds at least 4.5:1.
            assert!(1.05 / (luminance(rgb) + 0.05) >= 4.5);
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
