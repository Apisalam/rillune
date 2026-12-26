//! A list of songs in an order in which each goes over into the next as well as it can.

use super::analyse::{Analysis, Kind};

/// How badly one song follows another: nothing is perfect, one is a wrench.
pub(super) fn step(a: &Analysis, b: &Analysis) -> f32 {
    let tempo = if a.kind == Kind::Beat && b.kind == Kind::Beat && a.bpm > 0. && b.bpm > 0. {
        let gap = [1f32, 2., 0.5].into_iter().map(|k| (a.bpm / b.bpm * k).ln().abs()).fold(f32::MAX, f32::min);
        // Up to four in a hundred nobody hears; from twelve on it is a break.
        ((gap - 0.02).max(0.) / 0.1).min(1.)
    } else if a.kind == b.kind {
        0.4
    } else {
        0.7
    };
    let key = match (a.key, b.key) {
        (Some(x), Some(y)) => (f32::from(x.distance(y).saturating_sub(1)) / 4.).min(1.),
        _ => 0.4,
    };
    let lively = ((a.drive - b.drive).abs() / 0.5).min(1.);
    tempo * 0.5 + key * 0.3 + lively * 0.2
}

/// The places of the songs in a smooth order. The first stays the first; songs nothing is
/// known about come last, as they stood.
pub fn smooth_order(songs: &[Option<&Analysis>]) -> Vec<usize> {
    if songs.is_empty() {
        return Vec::new();
    }
    let mut out = vec![0];
    let mut left: Vec<usize> = (1..songs.len()).filter(|i| songs[*i].is_some()).collect();
    let cost = |a: usize, b: usize| songs[a].zip(songs[b]).map_or(0., |(a, b)| step(a, b));
    while !left.is_empty() {
        let now = out[out.len() - 1];
        // The one that fits best; of equals the one that stood first.
        let pick = (0..left.len()).min_by(|a, b| cost(now, left[*a]).total_cmp(&cost(now, left[*b]))).unwrap_or(0);
        out.push(left.remove(pick));
    }
    // Always taking the nearest leaves the odd ones for the end: turning parts of the list
    // round puts them where they belong. In long lists only parts that are not long.
    let reach = if out.len() <= 600 { out.len() } else { 60 };
    for _ in 0..12 {
        let mut better = false;
        for i in 1..out.len() {
            for j in i + 1..(i + reach).min(out.len()) {
                let after = out.get(j + 1).copied();
                let now = cost(out[i - 1], out[i]) + after.map_or(0., |a| cost(out[j], a));
                let then = cost(out[i - 1], out[j]) + after.map_or(0., |a| cost(out[i], a));
                if then + 1e-4 < now {
                    out[i..=j].reverse();
                    better = true;
                }
            }
        }
        if !better {
            break;
        }
    }
    out.extend((1..songs.len()).filter(|i| songs[*i].is_none()));
    out
}

/// How rough an order is as a whole, on average from song to song.
pub fn roughness(songs: &[Option<&Analysis>], order: &[usize]) -> f32 {
    let steps: Vec<f32> = order.windows(2).filter_map(|w| Some(step(songs[w[0]]?, songs[w[1]]?))).collect();
    steps.iter().sum::<f32>() / steps.len().max(1) as f32
}
