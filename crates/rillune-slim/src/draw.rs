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

/// How lively each song of a set is, as a line over it with a dot for every one; and its part
/// up to the song that plays, to be laid over it in the accent. Nothing for fewer than two.
pub fn energies(values: &[Option<f32>], at: Option<usize>, w: f32, h: f32) -> Option<(Image, Image)> {
    let known: Vec<f32> = values.iter().flatten().copied().collect();
    if known.len() < 2 {
        return None;
    }
    // Sets are more alike than songs can be: their own range fills the picture, but a small
    // difference is not made a large one.
    let (low, high) = known.iter().fold((f32::MAX, f32::MIN), |(l, h), v| (l.min(*v), h.max(*v)));
    let (middle, reach) = ((low + high) / 2., ((high - low) / 2.).max(0.12));
    let step = w / values.len() as f32;
    let x = |i: usize| (i as f32 + 0.5) * step;
    let y = |v: f32| h * 0.5 - (v - middle) / reach * (h * 0.5 - 16.);
    // Of thousands of songs a part is enough for a line.
    let skip = (values.len() / 400).max(1);
    let dots: Vec<(usize, f32, f32)> = values.iter().enumerate().filter_map(|(i, v)| v.map(|v| (i, x(i), y(v)))).filter(|(i, ..)| i % skip == 0 || Some(*i) == at).collect();
    let bent = |points: &[(usize, f32, f32)]| {
        let mut path = String::new();
        let (mut from_x, mut from_y) = (0., points.first().map_or(h / 2., |p| p.2));
        let _ = write!(path, "M0 {from_y:.1}");
        for (_, x, y) in points {
            let half = (from_x + x) / 2.;
            let _ = write!(path, "C{half:.1} {from_y:.1} {half:.1} {y:.1} {x:.1} {y:.1}");
            (from_x, from_y) = (*x, *y);
        }
        path
    };
    let path = format!("{}H{w}", bent(&dots));
    let mut body = format!("<path d='{path}V{h}H0Z' fill='#fff' fill-opacity='.1'/><path d='{path}' fill='none' stroke='#fff' stroke-width='2.5'/>");
    if step * skip as f32 > 9. {
        for (_, x, y) in &dots {
            let _ = write!(body, "<circle cx='{x:.1}' cy='{y:.1}' r='3' fill='#fff'/>");
        }
    }
    let lit = match at {
        Some(at) if values.get(at).copied().flatten().is_some() => {
            let until: Vec<_> = dots.iter().copied().filter(|(i, ..)| *i <= at).collect();
            let (_, x, y) = until[until.len() - 1];
            format!("<path d='{}' fill='none' stroke='#fff' stroke-width='2.5'/><circle cx='{x:.1}' cy='{y:.1}' r='6' fill='#fff'/>", bent(&until))
        }
        _ => String::new(),
    };
    Some((picture(w, h, &body), if lit.is_empty() { Image::default() } else { picture(w, h, &lit) }))
}

/// A song's outline as bars round a middle line, 0 to 1 each. Where there is none, nothing.
pub fn bars(values: &[Option<f32>], pitch: f32, h: f32) -> Image {
    let mut body = String::new();
    let wide = pitch * 0.6;
    for (i, v) in values.iter().enumerate() {
        if let Some(v) = v {
            let tall = (v.clamp(0., 1.) * h).max(wide);
            let _ = write!(body, "<rect x='{:.1}' y='{:.1}' width='{wide:.1}' height='{tall:.1}' rx='{:.1}' fill='#fff'/>", i as f32 * pitch, (h - tall) / 2., wide / 2.);
        }
    }
    picture((values.len() as f32 * pitch).max(1.), h, &body)
}

/// The beats under two songs, at shares of the width; the strong ones stronger.
pub fn beats(at: &[(f32, bool)], w: f32, h: f32) -> Image {
    let mut body = String::new();
    for (x, strong) in at {
        let (wide, how) = if *strong { (2, ".16") } else { (1, ".07") };
        let _ = write!(body, "<rect x='{:.1}' width='{wide}' height='{h}' fill='#fff' fill-opacity='{how}'/>", x * w);
    }
    picture(w, h, &body)
}

/// Seconds of music across a strip.
const ACROSS: f32 = 14.;
/// A song around where it is now, which is in the middle: `each` values for a second of it, and
/// its bars as fine lines. `rate` is how fast it plays, so that songs in step keep their beats
/// one above the other. Drawn as the disc is, for the same reason, and only where there is a bar.
pub fn strip(values: &[f32], each: usize, bars: &[f32], at: f32, rate: f32, (w, h): (u32, u32), [past, next, line]: [Color; 3]) -> Image {
    let mut out = slint::SharedPixelBuffer::<slint::Rgba8Pixel>::new(w, h);
    let to = out.make_mut_slice();
    let (middle, second) = (w as f32 / 2., w as f32 / ACROSS / rate.max(0.1));
    let mut fill = |from: f32, wide: f32, tall: f32, c: Color| {
        let (left, right) = (from.max(0.), (from + wide).min(w as f32));
        let tall = (tall.round() as u32).clamp(1, h);
        let top = (h - tall) / 2;
        for x in left as u32..(right.ceil().max(0.) as u32).min(w) {
            // How much of this column is under it, so that it glides instead of jumping.
            let there = ((x as f32 + 1.).min(right) - (x as f32).max(left)).clamp(0., 1.);
            let p = slint::Rgba8Pixel { r: c.red(), g: c.green(), b: c.blue(), a: (there * f32::from(c.alpha())) as u8 };
            for y in top..top + tall {
                to[(y * w + x) as usize] = p;
            }
        }
    };
    let reach = middle / second;
    for b in bars.iter().skip_while(|b| **b < at - reach).take_while(|b| **b <= at + reach) {
        fill(middle + (b - at) * second - 1., 2., h as f32, line);
    }
    let pitch = second / each as f32;
    let first = ((at - reach) * each as f32).floor().max(0.) as usize;
    let last = (((at + reach) * each as f32).ceil().max(0.) as usize).min(values.len());
    for (i, v) in values.iter().enumerate().take(last).skip(first) {
        let x = middle + (i as f32 / each as f32 - at) * second;
        fill(x + pitch * 0.2, pitch * 0.6, (v * h as f32).max(2.), if x < middle { past } else { next });
    }
    Image::from_rgba8(out)
}

/// Lines with round ends on a square of so many pixels, in white: from where, to where, how
/// thick. A picture made of an SVG is drawn anew every time something in front of it moves;
/// this one is only copied, which is what turns beside the beat needs.
fn lines(px: u32, all: impl IntoIterator<Item = [f32; 5]>) -> Image {
    let mut out = slint::SharedPixelBuffer::<slint::Rgba8Pixel>::new(px, px);
    let to = out.make_mut_slice();
    let within = |v: f32| v.clamp(0., px as f32) as u32;
    for [x0, y0, x1, y1, thick] in all {
        let half = thick / 2.;
        let (dx, dy) = (x1 - x0, y1 - y0);
        let long = (dx * dx + dy * dy).max(1e-6);
        for y in within(y0.min(y1) - half - 1.)..within(y0.max(y1) + half + 2.) {
            for x in within(x0.min(x1) - half - 1.)..within(x0.max(x1) + half + 2.) {
                let (px_x, px_y) = (x as f32 + 0.5 - x0, y as f32 + 0.5 - y0);
                let along = ((px_x * dx + px_y * dy) / long).clamp(0., 1.);
                let far = (px_x - along * dx).hypot(px_y - along * dy);
                let there = ((half + 0.5 - far).clamp(0., 1.) * 255.) as u8;
                let p = &mut to[(y * px + x) as usize];
                if there > p.a {
                    *p = slint::Rgba8Pixel { r: 255, g: 255, b: 255, a: there };
                }
            }
        }
    }
    Image::from_rgba8(out)
}
/// How loud a song is, as lines round its disc, from the top and the way a clock goes; those of
/// `which` only. The disc is so many pixels wide.
pub fn disc(values: &[f32], which: std::ops::Range<usize>, px: u32) -> Image {
    let middle = px as f32 / 2.;
    // The board's disc is 338 wide, its lines begin 35 from the edge.
    let unit = middle / 169.;
    let turn = std::f32::consts::TAU / values.len().max(1) as f32;
    lines(
        px,
        values.iter().enumerate().filter(|(i, _)| which.contains(i)).map(|(i, v)| {
            let (sin, cos) = (i as f32 * turn).sin_cos();
            let (from, to) = ((134. + 1.6) * unit, (134. + 8.4 + 24.3 * v.clamp(0., 1.)) * unit);
            [middle + sin * from, middle - cos * from, middle + sin * to, middle - cos * to, 3.2 * unit]
        }),
    )
}
/// The hand of a knob: up in its middle, and three eighths of a turn to either side.
pub fn hand(value: f32, px: u32) -> Image {
    let middle = px as f32 / 2.;
    let (sin, cos) = (value.clamp(-1., 1.) * 0.375 * std::f32::consts::TAU).sin_cos();
    let long = 15. / 26. * middle;
    lines(px, [[middle, middle, middle + sin * long, middle - cos * long, 4. / 26. * middle]])
}
/// The same for one without a middle: from its lowest place, with a line round it as far as it
/// has been turned.
pub fn level(value: f32, px: u32) -> Image {
    let middle = px as f32 / 2.;
    let at = |v: f32, far: f32| {
        let (sin, cos) = ((v * 2. - 1.) * 0.375 * std::f32::consts::TAU).sin_cos();
        [middle + sin * far * middle, middle - cos * far * middle]
    };
    let value = value.clamp(0., 1.);
    let ([hx, hy], parts) = (at(value, 0.52), (value * 48.).ceil() as usize);
    let round = (0..parts).map(|i| {
        let ([x0, y0], [x1, y1]) = (at(i as f32 / 48., 0.93), at(((i + 1) as f32 / 48.).min(value), 0.93));
        [x0, y0, x1, y1, 0.1 * middle]
    });
    lines(px, round.chain([[middle, middle, hx, hy, 4. / 26. * middle]]))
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
            disc(&[0.5; 96], 0..96, 338),
            hand(0.4, 52),
            level(0., 36),
            level(0.7, 36),
            beats(&[(0., true), (0.5, false)], 884., 236.),
            bars(&[Some(0.), None, Some(1.), Some(7.)], 4., 34.),
            energies(&[Some(0.4), None, Some(0.4)], Some(2), 300., 92.).unwrap().1,
            energies(&vec![Some(0.7); 3000], Some(2999), 700., 92.).unwrap().0,
        ] {
            assert!(image.size().width > 0 && image.size().height > 0);
        }
    }

    #[test]
    fn a_line_needs_two_songs_that_are_known() {
        assert!(energies(&[Some(0.4), None], None, 300., 92.).is_none() && energies(&[], None, 300., 92.).is_none());
        // The song that plays is not known: nothing is lit.
        let (_, lit) = energies(&[Some(0.1), None, Some(0.9)], Some(1), 300., 92.).unwrap();
        assert_eq!(lit.size().width, 0);
    }

    #[test]
    fn the_dial_turns_up_for_faster() {
        assert_eq!((turn_of(1.), turn_of(2.), turn_of(0.5)), (0., 0.375, -0.375));
        let turns: Vec<f32> = (50..=200).map(|s| turn_of(s as f32 / 100.)).collect();
        assert!(turns.windows(2).all(|w| w[1] > w[0]));
    }
}
