//! Curves and arcs. The software renderer draws boxes, words and pictures; what is round
//! or bent is written as an SVG and handed to it as a picture.

use rillune_core::dsp;
use slint::{Color, Image};
use std::fmt::Write;

/// Decibels from the middle of the equaliser's stage to its edge.
pub const REACH: f32 = 13.5;

fn hex(c: Color) -> String {
    format!("#{:02x}{:02x}{:02x}", c.red(), c.green(), c.blue())
}
fn picture(w: f32, h: f32, body: &str) -> Image {
    let svg = format!("<svg xmlns='http://www.w3.org/2000/svg' width='{w}' height='{h}' viewBox='0 0 {w} {h}'>{body}</svg>");
    Image::load_from_svg_data(svg.as_bytes()).unwrap_or_default()
}

/// The equaliser's curve over its stage, with the ground under it.
pub fn curve(eq: &[f32; 10], accent: Color) -> Image {
    let (w, h) = (800f32, 240f32);
    let mut points = String::new();
    for i in 0..=160 {
        let x = i as f32 / 160.;
        let hz = 31.25 * 2f32.powf(x * 10. - 0.5);
        let y = (h / 2. - dsp::response(eq, hz) / REACH * h / 2.).clamp(2., h - 2.);
        let _ = write!(points, "{:.1},{:.1} ", x * w, y);
    }
    let c = hex(accent);
    picture(
        w,
        h,
        &format!("<polygon points='0,{h} {points}{w},{h}' fill='{c}' fill-opacity='.1'/><polyline points='{points}' fill='none' stroke='{c}' stroke-width='3' stroke-linejoin='round'/>"),
    )
}

/// A preset in a line: its equaliser as a curve, its speed as a slope.
pub fn small_curve(eq: &[f32; 10], speed: f32, ink: Color) -> Image {
    let (w, h) = (92f32, 32f32);
    let points: String = (0..10)
        .map(|i| {
            let lift = eq[i] / 12. * h * 0.42 + (speed - 1.) * (i as f32 - 4.5) * 2.6;
            format!("{:.1},{:.1} ", 3. + (w - 6.) * i as f32 / 9., (h / 2. - lift).clamp(2., h - 2.))
        })
        .collect();
    picture(w, h, &format!("<polyline points='{points}' fill='none' stroke='{}' stroke-width='2' stroke-linejoin='round' stroke-linecap='round'/>", hex(ink)))
}

/// Part of a circle, from one turn to another, in turns from the top.
fn arc(r: f32, from: f32, to: f32, width: f32, color: Color) -> String {
    let at = |t: f32| {
        let (s, c) = (t * std::f32::consts::TAU).sin_cos();
        (100. + s * r, 100. - c * r)
    };
    if to - from >= 0.999 {
        return format!("<circle cx='100' cy='100' r='{r}' fill='none' stroke='{}' stroke-width='{width}'/>", hex(color));
    }
    let ((x0, y0), (x1, y1)) = (at(from), at(to));
    let large = i32::from(to - from > 0.5);
    format!("<path d='M{x0:.2} {y0:.2}A{r} {r} 0 {large} 1 {x1:.2} {y1:.2}' fill='none' stroke='{}' stroke-width='{width}' stroke-linecap='round'/>", hex(color))
}

/// How far round the dial a speed is: normal on top, half and double at its ends.
pub fn turn_of(speed: f32) -> f32 {
    (speed.max(0.01).log2() * 0.375).clamp(-0.375, 0.375)
}

/// The speed's dial: ticks around a knob, and the hand on it.
pub fn dial(speed: f32, accent: Color, line: Color, ground: Color, quiet: Color) -> Image {
    let mut body = String::new();
    let turn = turn_of(speed);
    for i in 0..=30 {
        let t = -0.375 + 0.75 * i as f32 / 30.;
        let long = i % 5 == 0;
        // The ticks from normal to where the hand is are lit.
        let lit = (t - 0.0125 <= turn.max(0.) && t + 0.0125 >= turn.min(0.)) && (turn.abs() > 0.01 || t.abs() < 0.01);
        let _ = write!(
            body,
            "<line x1='100' y1='8' x2='100' y2='{}' stroke='{}' stroke-width='2' transform='rotate({:.1} 100 100)'/>",
            if long { 20 } else { 14 },
            hex(if lit { accent } else { quiet }),
            t * 360.
        );
    }
    let _ = write!(body, "<circle cx='100' cy='100' r='68' fill='{}' stroke='{}'/>", hex(ground), hex(line));
    let _ = write!(body, "<line x1='100' y1='39' x2='100' y2='56' stroke='{}' stroke-width='5' stroke-linecap='round' transform='rotate({:.1} 100 100)'/>", hex(accent), turn * 360.);
    picture(200., 200., &body)
}

/// The sleep timer's ring: how much of it is left.
pub fn ring(share: f32, accent: Color, track: Color) -> Image {
    let mut body = arc(86., 0., 1., 10., track);
    if share > 0.004 {
        body += &arc(86., 0., share.min(1.), 10., accent);
    }
    picture(200., 200., &body)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_picture_can_be_drawn() {
        let c = Color::from_rgb_u8(0xb6, 0x9d, 0xf8);
        for image in [
            curve(&[12., -12., 0., 6., 0., 0., -3., 9., 12., 12.], c),
            small_curve(&[0.; 10], 1.4, c),
            dial(0.5, c, c, c, c),
            dial(1., c, c, c, c),
            dial(2., c, c, c, c),
            ring(0., c, c),
            ring(0.3, c, c),
            ring(0.8, c, c),
            ring(1., c, c),
        ] {
            assert!(image.size().width > 0 && image.size().height > 0);
        }
    }

    #[test]
    fn the_dial_turns_up_for_faster() {
        assert_eq!((turn_of(1.), turn_of(2.), turn_of(0.5)), (0., 0.375, -0.375));
        let turns: Vec<f32> = (50..=200).map(|s| turn_of(s as f32 / 100.)).collect();
        assert!(turns.windows(2).all(|w| w[1] > w[0]));
    }
}
