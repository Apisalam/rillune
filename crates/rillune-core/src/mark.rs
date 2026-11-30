//! Rillune's mark on its tile as pixels, in the listener's accent: for the window's icon,
//! which the taskbar shows. The same shape as `tools/make-icons.py` draws.

/// How far a point is from the stream's curve, along the curve's own steps.
fn stream() -> Vec<(f32, f32)> {
    const CURVES: [[(f32, f32); 4]; 3] = [
        [(-2., 17.2), (2., 13.6), (4.8, 13.9), (8.2, 16.2)],
        [(8.2, 16.2), (11.6, 18.5), (14.4, 18.9), (18., 16.3)],
        [(18., 16.3), (21.6, 13.7), (22.5, 13.6), (26., 15.4)],
    ];
    let mut points = Vec::new();
    for [a, b, c, d] in CURVES {
        for step in 0..48 {
            let t = step as f32 / 48.;
            let u = 1. - t;
            let on = |a: f32, b: f32, c: f32, d: f32| u * u * u * a + 3. * u * u * t * b + 3. * u * t * t * c + t * t * t * d;
            points.push((on(a.0, b.0, c.0, d.0), on(a.1, b.1, c.1, d.1)));
        }
    }
    points
}

/// The icon, `size` by `size`, as RGBA.
pub fn rgba(accent: u32, size: u32) -> Vec<u8> {
    const FINE: u32 = 4;
    let (top, foot) = crate::theme::brand(accent);
    let stream = stream();
    let share = if size <= 24 { 0.8 } else { 0.68 };
    let n = size as f32;
    let corner = n * 0.25;
    let mut out = Vec::with_capacity((size * size * 4) as usize);
    for py in 0..size {
        for px in 0..size {
            let (mut tile, mut ink) = (0u32, 0u32);
            for s in 0..FINE * FINE {
                let x = px as f32 + ((s % FINE) as f32 + 0.5) / FINE as f32;
                let y = py as f32 + ((s / FINE) as f32 + 0.5) / FINE as f32;
                let (dx, dy) = ((corner - x).max(x - (n - corner)).max(0.), (corner - y).max(y - (n - corner)).max(0.));
                if dx * dx + dy * dy > corner * corner {
                    continue;
                }
                tile += 1;
                let (u, v) = ((x / n - 0.5) / share * 24. + 12., (y / n - 0.5) / share * 24. + 12.);
                let far = |cx: f32, cy: f32| (u - cx).hypot(v - cy);
                if far(12., 12.) <= 10.2 && far(17., 7.6) > 7.7 && !stream.iter().any(|p| far(p.0, p.1) <= 1.) {
                    ink += 1;
                }
            }
            let along = (px + py) as f32 / (2. * n - 2.).max(1.);
            let ground = crate::theme::blend(top, foot, along);
            let colour = crate::theme::blend(ground, 0xffffff, if tile == 0 { 0. } else { ink as f32 / tile as f32 });
            out.extend([(colour >> 16) as u8, (colour >> 8) as u8, colour as u8, (tile * 255 / (FINE * FINE)) as u8]);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_mark_wears_the_accent() {
        let at = |p: &[u8], x: usize, y: usize| <[u8; 4]>::try_from(&p[(y * 64 + x) * 4..][..4]).unwrap();
        let red = super::rgba(0xd03030, 64);
        assert_eq!(red.len(), 64 * 64 * 4);
        assert_eq!(at(&red, 0, 0)[3], 0, "the corners are cut");
        assert_eq!(at(&red, 20, 30), [255, 255, 255, 255], "the moon is white");
        let [r, g, b, a] = at(&red, 8, 32);
        assert!(a == 255 && r > 120 && r > g + 60 && r > b + 60, "the tile is red: {r} {g} {b}");
        let [r, g, b, _] = at(&super::rgba(0x30d050, 64), 8, 32);
        assert!(g > r + 40 && g > b + 40, "and green: {r} {g} {b}");
        assert_eq!(super::rgba(0x30d050, 16).len(), 1024);
    }
}
