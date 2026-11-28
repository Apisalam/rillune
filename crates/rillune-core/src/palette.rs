//! Riff's dynamic Material 3 palette engine, ported line for line from
//! `hexToRgb`, `rgbToHsl`, `hslToHex`, `PALETTE_STYLES` and `generateM3Palette`
//! in `src/renderer/app.js` (lines 2148-2425) of Riff 0.7.0.
//!
//! Riff does not ship one dark palette: at boot it calls
//! `applyTheme(state.themeAccent, state.themeMode, state.themeIntensity,
//! state.themeBrightness)`, which rewrites every `--md-sys-color-*` token from
//! the stored accent. The `:root` values in `styles.css` are only the flash of
//! colour before that call, which is why the live app is darker than the
//! stylesheet suggests. The tests in this file pin the live values.

/// Riff's five palette styles (`PALETTE_STYLES` in app.js).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Style {
    Classic,
    TonalSpot,
    Expressive,
    Vibrant,
    Neutral,
}

impl Style {
    /// Matches the `localStorage` key `riff_palette_style`.
    pub fn parse(value: &str) -> Style {
        match value {
            "tonal-spot" => Style::TonalSpot,
            "expressive" => Style::Expressive,
            "vibrant" => Style::Vibrant,
            "neutral" => Style::Neutral,
            _ => Style::Classic,
        }
    }

    /// The name the setting stores.
    pub fn key(self) -> &'static str {
        match self {
            Style::Classic => "classic",
            Style::TonalSpot => "tonal-spot",
            Style::Expressive => "expressive",
            Style::Vibrant => "vibrant",
            Style::Neutral => "neutral",
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            Style::Classic => "Classic",
            Style::TonalSpot => "Tonal spot",
            Style::Expressive => "Expressive",
            Style::Vibrant => "Vibrant",
            Style::Neutral => "Neutral",
        }
    }

    pub const ALL: [Style; 5] = [
        Style::Classic,
        Style::TonalSpot,
        Style::Expressive,
        Style::Vibrant,
        Style::Neutral,
    ];

    fn sec_shift(self) -> i32 {
        match self {
            Style::Expressive => 60,
            _ => 0,
        }
    }

    fn tert_shift(self) -> i32 {
        match self {
            Style::TonalSpot | Style::Vibrant => 60,
            Style::Expressive => 120,
            _ => 0,
        }
    }

    fn pri_sat(self) -> f64 {
        match self {
            Style::Expressive => 1.25,
            Style::Vibrant => 1.4,
            Style::Neutral => 0.35,
            _ => 1.0,
        }
    }

    fn surf_sat(self) -> f64 {
        match self {
            Style::TonalSpot => 0.8,
            Style::Expressive => 1.5,
            Style::Vibrant => 1.2,
            Style::Neutral => 0.2,
            _ => 1.0,
        }
    }

    fn cont_sat(self) -> f64 {
        match self {
            Style::TonalSpot => 0.9,
            Style::Expressive => 1.3,
            Style::Vibrant => 1.4,
            Style::Neutral => 0.25,
            _ => 1.0,
        }
    }
}

/// The knobs Riff stores for one person's theme. Defaults are Riff's own:
/// accent `#5247d1`, intensity 85 (`riff_theme_intensity`), brightness 20
/// (`riff_theme_brightness`), Classic style, background tint off.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Theme {
    pub accent: u32,
    pub light: bool,
    pub intensity: i32,
    pub brightness: i32,
    pub style: Style,
    pub tint_background: bool,
    pub mono_brightness: i32,
}

impl Default for Theme {
    fn default() -> Theme {
        Theme {
            accent: crate::theme::DEFAULT_ACCENT,
            light: false,
            intensity: 85,
            brightness: 20,
            style: Style::Classic,
            tint_background: false,
            mono_brightness: 100,
        }
    }
}

/// Every colour token `generateM3Palette` writes, as 24-bit RGB.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Tokens {
    pub primary: u32,
    pub on_primary: u32,
    pub primary_container: u32,
    pub on_primary_container: u32,
    pub secondary: u32,
    pub on_secondary: u32,
    pub secondary_container: u32,
    pub on_secondary_container: u32,
    pub tertiary: u32,
    pub on_tertiary: u32,
    pub tertiary_container: u32,
    pub on_tertiary_container: u32,
    pub background: u32,
    pub surface: u32,
    pub surface_dim: u32,
    pub surface_bright: u32,
    pub container_lowest: u32,
    pub container_low: u32,
    pub container: u32,
    pub container_high: u32,
    pub container_highest: u32,
    pub on_surface: u32,
    pub on_surface_variant: u32,
    pub outline: u32,
    pub outline_variant: u32,
    pub error: u32,
    pub on_error: u32,
}

/// `Math.round` in JavaScript rounds halves up, which is not what Rust does.
fn round(value: f64) -> f64 {
    (value + 0.5).floor()
}

fn clamp(value: f64, low: f64, high: f64) -> f64 {
    value.max(low).min(high)
}

/// `rgbToHsl` in app.js: hue, saturation and lightness are rounded to integers
/// before they are used again, so the rounding is part of the result.
pub fn rgb_to_hsl(color: u32) -> (i32, i32, i32) {
    let r = ((color >> 16) & 0xff) as f64 / 255.;
    let g = ((color >> 8) & 0xff) as f64 / 255.;
    let b = (color & 0xff) as f64 / 255.;
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let lightness = (max + min) / 2.;
    if max == min {
        return (0, 0, round(lightness * 100.) as i32);
    }
    let delta = max - min;
    let saturation = if lightness > 0.5 {
        delta / (2. - max - min)
    } else {
        delta / (max + min)
    };
    let hue = if max == r {
        ((g - b) / delta + if g < b { 6. } else { 0. }) / 6.
    } else if max == g {
        ((b - r) / delta + 2.) / 6.
    } else {
        ((r - g) / delta + 4.) / 6.
    };
    (
        round(hue * 360.) as i32,
        round(saturation * 100.) as i32,
        round(lightness * 100.) as i32,
    )
}

/// `hslToHex` in app.js, with hue in degrees and s/l in percent.
pub fn hsl(hue: i32, saturation: i32, lightness: i32) -> u32 {
    let s = saturation as f64 / 100.;
    let l = lightness as f64 / 100.;
    let a = s * l.min(1. - l);
    let channel = |n: f64| {
        let k = (n + (hue as f64 / 30.)) % 12.;
        // Deliberately not `clamp`: the chain below never sees a NaN `k`, and
        // `clamp` would panic if the bounds were ever swapped.
        #[allow(clippy::manual_clamp)]
        {
            l - a * (k - 3.).min(9. - k).min(1.).max(-1.)
        }
    };
    let pack = |n: f64| (round(channel(n) * 255.) as u32).clamp(0, 255);
    pack(0.) << 16 | pack(8.) << 8 | pack(4.)
}

/// CSS `rgba(top, alpha)` painted over an opaque colour, which is how Riff
/// writes its dark `--md-sys-color-primary-container`.
pub fn overlay(top: u32, alpha: f64, base: u32) -> u32 {
    let blend = |shift: u32| {
        let over = ((top >> shift) & 0xff) as f64;
        let under = ((base >> shift) & 0xff) as f64;
        (round(over * alpha + under * (1. - alpha)) as u32).clamp(0, 255)
    };
    blend(16) << 16 | blend(8) << 8 | blend(0)
}

/// The dark half of the engine, monochrome included.
fn dark(theme: &Theme) -> Tokens {
    let (hue, raw_sat, _) = rgb_to_hsl(theme.accent);
    let saturation = if raw_sat == 0 { 60 } else { raw_sat };
    let intensity = theme.intensity as f64 / 100.;
    let style = theme.style;
    let surface_saturation = if theme.tint_background {
        clamp(
            round(saturation as f64 * intensity * (style.surf_sat() * 0.65)),
            0.,
            28.,
        ) as i32
    } else {
        0
    };
    let secondary_hue = (hue + style.sec_shift()).rem_euclid(360);
    let tertiary_hue = (hue + style.tert_shift()).rem_euclid(360);
    let monochrome = intensity < 0.08 || (style == Style::Neutral && intensity < 0.05);
    let brightness = theme.brightness as f64 / 100.;
    let black = |value: f64| clamp(round(value * (0.35 + brightness * 0.95)), 0., 24.);
    let lift = |value: f64| {
        if theme.tint_background {
            black(value).max(round(intensity * 4.))
        } else {
            black(value)
        }
    };
    // `--md-sys-color-error` and `--md-sys-color-on-error` are declared once in
    // styles.css and the coloured branch leaves them alone, so they survive here.
    let base = Tokens {
        error: 0xf2b8b5,
        on_error: 0x601410,
        ..Tokens::default()
    };
    if monochrome {
        let mono_light = round(50. + theme.mono_brightness as f64 / 100. * 50.).min(100.);
        let primary = hsl(0, 0, mono_light as i32);
        Tokens {
            primary,
            on_primary: 0x121212,
            primary_container: hsl(0, 0, black(24.) as i32),
            on_primary_container: primary,
            secondary: hsl(0, 0, (mono_light as i32 - 12).max(40)),
            secondary_container: hsl(0, 0, black(24.) as i32),
            on_secondary_container: primary,
            tertiary: hsl(0, 0, (mono_light as i32 - 12).max(40)),
            tertiary_container: hsl(0, 0, black(24.) as i32),
            on_tertiary_container: primary,
            background: hsl(0, 0, black(7.) as i32),
            surface: hsl(0, 0, black(7.) as i32),
            surface_dim: hsl(0, 0, black(7.) as i32),
            surface_bright: hsl(0, 0, black(19.) as i32),
            container_lowest: hsl(0, 0, black(5.) as i32),
            container_low: hsl(0, 0, black(10.) as i32),
            container: hsl(0, 0, black(13.) as i32),
            container_high: hsl(0, 0, black(16.) as i32),
            container_highest: hsl(0, 0, black(20.) as i32),
            on_surface: 0xffffff,
            on_surface_variant: 0xcfcfcf,
            outline: 0x8a8a8a,
            outline_variant: 0x3a3a3a,
            error: 0x8a8a8a,
            on_error: 0x121212,
            ..base
        }
    } else {
        let primary_sat = clamp(round(60. * intensity * style.pri_sat()), 0., 100.) as i32;
        let medium_sat = clamp(round(50. * intensity * style.pri_sat()), 0., 100.) as i32;
        let low_sat = clamp(round(15. * intensity * style.cont_sat()), 0., 100.) as i32;
        let mid_sat = clamp(round(30. * intensity * style.cont_sat()), 0., 100.) as i32;
        let primary = hsl(hue, primary_sat, 75);
        let surface_color = hsl(hue, surface_saturation, lift(8.) as i32);
        Tokens {
            primary,
            on_primary: hsl(hue, medium_sat, 20),
            // `rgba(primary, 0.18)`, flattened onto the surface it sits on.
            primary_container: overlay(primary, 0.18, surface_color),
            on_primary_container: primary,
            secondary: hsl(secondary_hue, mid_sat, 75),
            secondary_container: hsl(secondary_hue, low_sat, 22),
            on_secondary_container: hsl(secondary_hue, mid_sat, 85),
            tertiary: hsl(tertiary_hue, mid_sat, 75),
            tertiary_container: hsl(tertiary_hue, low_sat, 22),
            on_tertiary_container: hsl(tertiary_hue, mid_sat, 85),
            background: hsl(hue, surface_saturation, lift(7.) as i32),
            surface: surface_color,
            surface_dim: hsl(hue, surface_saturation, lift(7.) as i32),
            surface_bright: hsl(hue, surface_saturation, lift(24.) as i32),
            container_lowest: hsl(hue, surface_saturation, lift(5.) as i32),
            container_low: hsl(hue, surface_saturation, lift(10.) as i32),
            container: hsl(hue, surface_saturation, lift(13.) as i32),
            container_high: hsl(hue, surface_saturation, lift(16.) as i32),
            container_highest: hsl(hue, surface_saturation, lift(20.) as i32),
            on_surface: 0xe2e2e9,
            on_surface_variant: 0xc4c6d0,
            outline: 0x8e9099,
            outline_variant: 0x282a33,
            ..base
        }
    }
}

/// The light half of the engine, monochrome included.
fn light(theme: &Theme) -> Tokens {
    let (hue, raw_sat, _) = rgb_to_hsl(theme.accent);
    let saturation = if raw_sat == 0 { 60 } else { raw_sat };
    let intensity = theme.intensity as f64 / 100.;
    let style = theme.style;
    let surface_saturation = if theme.tint_background {
        clamp(
            round(saturation as f64 * intensity * (style.surf_sat() * 0.65)),
            0.,
            28.,
        ) as i32
    } else {
        0
    };
    let secondary_hue = (hue + style.sec_shift()).rem_euclid(360);
    let tertiary_hue = (hue + style.tert_shift()).rem_euclid(360);
    let monochrome = intensity < 0.08 || (style == Style::Neutral && intensity < 0.05);
    let brightness = theme.brightness as f64 / 100.;
    let lightness = |value: f64| clamp(round(value + (brightness - 0.5) * 24.), 0., 100.);
    let base = Tokens {
        error: 0xf2b8b5,
        on_error: 0x601410,
        ..Default::default()
    };
    if monochrome {
        let mono_light = round(11. + brightness * 45.);
        let primary = hsl(0, 0, mono_light as i32);
        Tokens {
            primary,
            on_primary: 0xffffff,
            primary_container: hsl(0, 0, lightness(90.) as i32),
            on_primary_container: 0x111111,
            secondary: 0x444444,
            secondary_container: hsl(0, 0, lightness(90.) as i32),
            on_secondary_container: 0x111111,
            tertiary: 0x444444,
            tertiary_container: hsl(0, 0, lightness(90.) as i32),
            on_tertiary_container: 0x111111,
            background: hsl(0, 0, lightness(99.) as i32),
            surface: hsl(0, 0, lightness(98.) as i32),
            surface_dim: hsl(0, 0, lightness(87.) as i32),
            surface_bright: hsl(0, 0, lightness(98.) as i32),
            container_lowest: hsl(0, 0, lightness(100.) as i32),
            container_low: hsl(0, 0, lightness(96.) as i32),
            container: hsl(0, 0, lightness(94.) as i32),
            container_high: hsl(0, 0, lightness(92.) as i32),
            container_highest: hsl(0, 0, lightness(90.) as i32),
            on_surface: 0x111111,
            on_surface_variant: 0x444444,
            outline: 0x777777,
            outline_variant: 0xcfcfcf,
            error: 0x777777,
            on_error: 0xffffff,
            ..base
        }
    } else {
        let primary_sat = clamp(round(48. * intensity * style.pri_sat()), 0., 100.) as i32;
        let bright_sat = clamp(round(80. * intensity * style.cont_sat()), 0., 100.) as i32;
        let medium_sat = clamp(round(55. * intensity * style.pri_sat()), 0., 100.) as i32;
        let low_sat = clamp(round(30. * intensity * style.cont_sat()), 0., 100.) as i32;
        let deep_sat = clamp(round(20. * intensity * style.cont_sat()), 0., 100.) as i32;
        Tokens {
            primary: hsl(hue, primary_sat, 40),
            on_primary: 0xfefbff,
            primary_container: hsl(hue, bright_sat, lightness(90.) as i32),
            on_primary_container: hsl(hue, medium_sat, 18),
            secondary: hsl(secondary_hue, low_sat, 45),
            secondary_container: hsl(secondary_hue, low_sat, lightness(90.) as i32),
            on_secondary_container: hsl(secondary_hue, deep_sat, 15),
            tertiary: hsl(tertiary_hue, low_sat, 45),
            tertiary_container: hsl(tertiary_hue, low_sat, lightness(90.) as i32),
            on_tertiary_container: hsl(tertiary_hue, deep_sat, 15),
            background: hsl(hue, surface_saturation, lightness(99.) as i32),
            surface: hsl(hue, surface_saturation, lightness(98.) as i32),
            surface_dim: hsl(hue, surface_saturation, lightness(87.) as i32),
            surface_bright: hsl(hue, surface_saturation, lightness(98.) as i32),
            container_lowest: hsl(hue, surface_saturation, lightness(100.) as i32),
            container_low: hsl(hue, surface_saturation, lightness(96.) as i32),
            container: hsl(hue, surface_saturation, lightness(94.) as i32),
            container_high: hsl(hue, surface_saturation, lightness(92.) as i32),
            container_highest: hsl(hue, surface_saturation, lightness(90.) as i32),
            on_surface: 0x1c1b1f,
            on_surface_variant: 0x49454f,
            outline: 0x79747e,
            outline_variant: 0xcac4d0,
            ..base
        }
    }
}

/// `generateM3Palette`: the tokens Riff actually paints with.
pub fn generate(theme: &Theme) -> Tokens {
    if theme.light {
        light(theme)
    } else {
        dark(theme)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dark_theme(accent: u32) -> Theme {
        Theme {
            accent,
            ..Theme::default()
        }
    }

    #[test]
    fn the_accent_hue_comes_out_like_the_electron_build() {
        assert_eq!(rgb_to_hsl(0x5247d1), (245, 60, 55));
        assert_eq!(rgb_to_hsl(0x000000), (0, 0, 0));
        assert_eq!(rgb_to_hsl(0xffffff), (0, 0, 100));
        assert_eq!(hsl(245, 51, 75), 0xa49fe0);
    }

    #[test]
    fn the_default_dark_theme_is_the_live_one_not_the_css_one() {
        let tokens = generate(&Theme::default());
        assert_eq!(tokens.primary, 0xa49fe0);
        assert_eq!(tokens.on_primary, 0x211d49);
        assert_eq!(tokens.on_primary_container, 0xa49fe0);
        assert_eq!(tokens.secondary, 0xb1afd0);
        assert_eq!(tokens.secondary_container, 0x32313f);
        assert_eq!(tokens.on_secondary_container, 0xd0cfe3);
        assert_eq!(tokens.background, 0x0a0a0a);
        assert_eq!(tokens.surface, 0x0a0a0a);
        assert_eq!(tokens.surface_bright, 0x212121);
        assert_eq!(tokens.container_lowest, 0x080808);
        assert_eq!(tokens.container_low, 0x0d0d0d);
        assert_eq!(tokens.container, 0x121212);
        assert_eq!(tokens.container_high, 0x171717);
        assert_eq!(tokens.container_highest, 0x1c1c1c);
        assert_eq!(tokens.on_surface, 0xe2e2e9);
        assert_eq!(tokens.on_surface_variant, 0xc4c6d0);
        assert_eq!(tokens.outline, 0x8e9099);
        assert_eq!(tokens.outline_variant, 0x282a33);
        assert_eq!(tokens.error, 0xf2b8b5);
    }

    #[test]
    fn a_container_is_the_accent_at_eighteen_percent() {
        let tokens = generate(&Theme::default());
        assert_eq!(tokens.primary_container, overlay(0xa49fe0, 0.18, 0x0a0a0a));
        assert_ne!(tokens.primary_container, tokens.primary);
    }

    #[test]
    fn every_swatch_reaches_the_same_lightness_ladder() {
        for (_, swatch) in crate::theme::ACCENTS {
            let tokens = generate(&dark_theme(swatch));
            assert_eq!(tokens.container, 0x121212, "{swatch:06x}");
            assert_eq!(tokens.on_surface, 0xe2e2e9);
            assert_eq!(
                rgb_to_hsl(tokens.primary).2,
                75,
                "{swatch:06x} keeps its lightness"
            );
        }
        assert_eq!(generate(&dark_theme(0xf28b82)).primary, 0xe0a49f);
    }

    #[test]
    fn an_empty_accent_row_turns_the_theme_monochrome() {
        let tokens = generate(&Theme {
            intensity: 0,
            ..Theme::default()
        });
        assert_eq!(tokens.primary, 0xffffff);
        assert_eq!(tokens.on_primary, 0x121212);
        assert_eq!(tokens.container, 0x121212);
        assert_eq!(tokens.outline_variant, 0x3a3a3a);
        assert_eq!(tokens.error, 0x8a8a8a);
        let neutral = generate(&Theme {
            style: Style::Neutral,
            intensity: 4,
            ..Theme::default()
        });
        assert_eq!(neutral.primary, 0xffffff);
    }

    #[test]
    fn the_palette_styles_move_the_secondary_and_tertiary_hues() {
        let expressive = generate(&Theme {
            style: Style::Expressive,
            ..Theme::default()
        });
        assert_eq!(expressive.primary, 0x9d96e8);
        assert_eq!(expressive.secondary, 0xd4aad1);
        assert_eq!(expressive.tertiary, 0xd4aeaa);
        let vibrant = generate(&Theme {
            style: Style::Vibrant,
            ..Theme::default()
        });
        assert_eq!(vibrant.primary, 0x9a92ed);
        assert_eq!(vibrant.secondary, 0xaca8d6);
        assert_eq!(vibrant.tertiary, 0xd6a8d2);
        assert_ne!(vibrant.primary, generate(&Theme::default()).primary);
    }

    #[test]
    fn tinting_the_background_lifts_the_surfaces() {
        let tokens = generate(&Theme {
            tint_background: true,
            ..Theme::default()
        });
        assert_eq!(tokens.background, 0x08070d);
        assert_eq!(tokens.container_highest, 0x161424);
    }

    #[test]
    fn the_light_theme_is_the_live_one_too() {
        let tokens = generate(&Theme {
            light: true,
            ..Theme::default()
        });
        assert_eq!(tokens.primary, 0x433c90);
        assert_eq!(tokens.on_primary, 0xfefbff);
        assert_eq!(tokens.primary_container, 0xbbb6f1);
        assert_eq!(tokens.on_primary_container, 0x1c1843);
        assert_eq!(tokens.secondary_container, 0xcac8df);
        assert_eq!(tokens.background, 0xebebeb);
        assert_eq!(tokens.surface, 0xe8e8e8);
        assert_eq!(tokens.container, 0xdedede);
        assert_eq!(tokens.container_lowest, 0xededed);
        assert_eq!(tokens.on_surface, 0x1c1b1f);
        assert_eq!(tokens.outline_variant, 0xcac4d0);
        let mono = generate(&Theme {
            light: true,
            intensity: 0,
            ..Theme::default()
        });
        assert_eq!(mono.primary, 0x333333);
        assert_eq!(mono.on_primary, 0xffffff);
        assert_eq!(mono.error, 0x777777);
    }

    #[test]
    fn a_brighter_theme_lifts_every_surface() {
        let calm = generate(&Theme {
            brightness: 40,
            ..Theme::default()
        });
        let dim = generate(&Theme::default());
        assert!(calm.background > dim.background);
        assert!(calm.container > dim.container);
        assert!(calm.container <= 0x1a1a1a, "dark surfaces stay dark");
    }

    #[test]
    fn style_names_round_trip_the_player_style_setting() {
        assert_eq!(Style::parse("tonal-spot"), Style::TonalSpot);
        assert_eq!(Style::parse(""), Style::Classic);
        assert_eq!(Style::parse("anything"), Style::Classic);
        assert_eq!(Style::TonalSpot.label(), "Tonal spot");
        assert_eq!(Style::ALL.len(), 5);
    }
}
