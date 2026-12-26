//! Covers decoded at exactly the size they are drawn, in one cache with a budget.
//!
//! Slint's software renderer copies pixels without smoothing between them, so a cover
//! scaled on screen, up or down, comes out in blocks. Every place that draws one
//! therefore has a size of its own here, taken at the screen's scale. What is held is
//! memory the renderer keeps resident: past the budget, the least recently used goes
//! first. A file that is missing or does not decode is remembered as missing, so a
//! list scrolled past it does not ask the disk again.

use slint::{Image, Rgb8Pixel, Rgba8Pixel, SharedPixelBuffer};
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
};

/// Rows, the sidebar and what plays next.
pub const ROW: u32 = 44;
/// The quick tiles on Home.
pub const TILE: u32 = 60;
/// The play bar.
pub const BAR: u32 = 52;
/// The head of the sheet a song is saved in.
pub const SHEET: u32 = 72;
/// Cards on shelves and in grids.
pub const CARD: u32 = 192;
/// Artists on the Stats page.
pub const STATS: u32 = 128;
/// What is drawn as large as there is room for: the head of a list, the panel, the full
/// lyrics. The window says how large that is, in logical pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sizes {
    pub head: u32,
    pub panel: u32,
    pub full: u32,
}
impl Default for Sizes {
    fn default() -> Self {
        Self { head: 232, panel: 300, full: 380 }
    }
}

/// How much the cache may hold, at a screen of ordinary density.
const BUDGET: usize = 8 * 1024 * 1024;

struct Entry {
    image: Option<Image>,
    bytes: usize,
    used: u64,
}

pub struct Covers {
    scale: f32,
    tick: u64,
    held: usize,
    /// Where covers are kept, to find one the library has lost sight of.
    pub dir: PathBuf,
    map: HashMap<(PathBuf, u32), Entry>,
}

impl Default for Covers {
    fn default() -> Self {
        Self { scale: 1., tick: 0, held: 0, dir: PathBuf::new(), map: HashMap::new() }
    }
}

/// A square of `size` pixels from the middle of a cover. The library keeps a 192 pixel
/// copy next to every cover; it is read instead whenever it is big enough — that is, for
/// any square up to 192 pixels, cards included, which at the ordinary scale is most of the
/// covers a page decodes. Reading the 640 pixel original for a 192 pixel card was the bulk
/// of a page change's work, and gained nothing the eye could see.
/// The second number is the bytes it takes: three for each pixel, or four if any of it can be
/// seen through, which photographs never are.
pub fn decode(path: &Path, size: u32) -> Option<(Image, usize)> {
    let small = rillune_core::library::small_cover(path);
    let file = if size <= rillune_core::theme::COVER_SMALL && small.is_file() { small } else { path.to_path_buf() };
    let img = image::open(&file).ok()?;
    let side = img.width().min(img.height()).max(1);
    let img = img.crop_imm((img.width() - side) / 2, (img.height() - side) / 2, side, side);
    // Halving first costs little and leaves the filter few pixels to weigh.
    let img = if side > size * 3 { img.thumbnail_exact(size * 2, size * 2) } else { img };
    let img = img.resize_exact(size, size, image::imageops::FilterType::CatmullRom);
    // The conversions take over pixels that are already of that kind instead of copying them.
    if img.color().has_alpha() {
        let rgba = img.into_rgba8();
        if rgba.pixels().any(|p| p.0[3] < 255) {
            let image = Image::from_rgba8(SharedPixelBuffer::<Rgba8Pixel>::clone_from_slice(rgba.as_raw(), size, size));
            return Some((image, rgba.as_raw().len()));
        }
        let rgb = image::DynamicImage::from(rgba).into_rgb8();
        return Some((Image::from_rgb8(SharedPixelBuffer::<Rgb8Pixel>::clone_from_slice(rgb.as_raw(), size, size)), rgb.as_raw().len()));
    }
    let rgb = img.into_rgb8();
    Some((Image::from_rgb8(SharedPixelBuffer::<Rgb8Pixel>::clone_from_slice(rgb.as_raw(), size, size)), rgb.as_raw().len()))
}

/// The first three covers of a set, one leaning over the other, as its board has them: 134 by
/// 112. The window's own drawing cannot turn a picture, so it is made here once.
pub fn fan(paths: &[PathBuf], scale: f32) -> Option<Image> {
    // Its side, where its corner is, and how far it leans.
    const PLACES: [(f32, f32, f32, f32); 3] = [(88., 0., 10., -7.), (92., 22., 6., -1.), (92., 42., 4., 5.)];
    let (w, h) = ((134. * scale).round() as u32, (112. * scale).round() as u32);
    let mut out = image::RgbaImage::new(w, h);
    for (path, (side, left, top, lean)) in paths.iter().zip(PLACES) {
        let small = rillune_core::library::small_cover(path);
        let img = image::open(if small.is_file() { &small } else { path }).ok()?;
        let cut = img.width().min(img.height()).max(1);
        let px = (side * scale).round() as u32;
        let img = img.crop_imm((img.width() - cut) / 2, (img.height() - cut) / 2, cut, cut).resize_exact(px, px, image::imageops::FilterType::CatmullRom).to_rgba8();
        let (sin, cos) = lean.to_radians().sin_cos();
        let half = px as f32 / 2.;
        let (cx, cy, round) = ((left + side / 2.) * scale, (top + side / 2.) * scale, 10. * scale);
        for (x, y, to) in out.enumerate_pixels_mut() {
            let (dx, dy) = (x as f32 + 0.5 - cx, y as f32 + 0.5 - cy);
            // Where this place is on the cover, from its middle.
            let (u, v) = (dx * cos + dy * sin, dy * cos - dx * sin);
            let (a, b) = (u.abs() - half + round, v.abs() - half + round);
            let off = a.max(0.).hypot(b.max(0.)) + a.max(b).min(0.) - round;
            let there = (0.5 - off).clamp(0., 1.);
            if there > 0. {
                let from = at(&img, u + half - 0.5, v + half - 0.5);
                for c in 0..3 {
                    // As much of the colour as is there, which is how the picture is handed over.
                    to.0[c] = (from[c] * there + f32::from(to.0[c]) * (1. - there)).round() as u8;
                }
                to.0[3] = (255. * there + f32::from(to.0[3]) * (1. - there)).round() as u8;
            }
        }
    }
    Some(Image::from_rgba8_premultiplied(SharedPixelBuffer::<Rgba8Pixel>::clone_from_slice(out.as_raw(), w, h)))
}
/// The colour between four pixels.
fn at(img: &image::RgbaImage, x: f32, y: f32) -> [f32; 3] {
    let last = img.width() as f32 - 1.;
    let (x, y) = (x.clamp(0., last), y.clamp(0., last));
    let (l, t) = (x as u32, y as u32);
    let (r, b) = ((l + 1).min(last as u32), (t + 1).min(last as u32));
    let (fx, fy) = (x.fract(), y.fract());
    std::array::from_fn(|c| {
        let p = |x, y| f32::from(img.get_pixel(x, y).0[c]);
        (p(l, t) * (1. - fx) + p(r, t) * fx) * (1. - fy) + (p(l, b) * (1. - fx) + p(r, b) * fx) * fy
    })
}

impl Covers {
    pub fn scale(&self) -> f32 {
        self.scale
    }

    /// The screen's scale. Everything held is for another one when it changes.
    pub fn set_scale(&mut self, scale: f32) -> bool {
        let scale = scale.clamp(1., 3.);
        if (scale - self.scale).abs() < 0.01 {
            return false;
        }
        self.scale = scale;
        self.map.clear();
        self.held = 0;
        true
    }

    /// The cover for a place `size` logical pixels wide.
    pub fn get(&mut self, path: Option<&Path>, size: u32) -> Option<Image> {
        let key = (path?.to_path_buf(), (size as f32 * self.scale).round() as u32);
        self.tick += 1;
        if let Some(entry) = self.map.get_mut(&key) {
            entry.used = self.tick;
            return entry.image.clone();
        }
        let (image, bytes) = decode(&key.0, key.1).map_or((None, 0), |(image, bytes)| (Some(image), bytes));
        let budget = (BUDGET as f32 * self.scale * self.scale) as usize;
        while self.held + bytes > budget
            && let Some(oldest) = self.map.iter().filter(|(_, e)| e.bytes > 0).min_by_key(|(_, e)| e.used).map(|(k, _)| k.clone())
        {
            self.held -= self.map.remove(&oldest).map_or(0, |e| e.bytes);
        }
        self.held += bytes;
        self.map.insert(key, Entry { image: image.clone(), bytes, used: self.tick });
        image
    }

    /// A song's cover: the one it names, or the one that was kept for it.
    pub fn of(&mut self, track: &rillune_core::model::Track, size: u32) -> Option<Image> {
        if let Some(image) = self.get(track.cover.as_deref(), size) {
            return Some(image);
        }
        let kept = rillune_core::library::kept_thumbnail(track, &self.dir)?;
        self.get(Some(&kept), size)
    }

    /// Let go of what has not been asked for lately. What is on screen is held by the
    /// screen; the rest is decoded again when it is wanted.
    pub fn shrink(&mut self, keep: usize) {
        while self.held > keep
            && let Some(oldest) = self.map.iter().min_by_key(|(_, e)| e.used).map(|(k, _)| k.clone())
        {
            self.held -= self.map.remove(&oldest).map_or(0, |e| e.bytes);
        }
        self.map.shrink_to_fit();
    }

    /// How many decoded covers are held, and their bytes.
    pub fn kept(&self) -> (usize, usize) {
        (self.map.len(), self.held)
    }

    /// A cover that was missing has arrived on disk.
    pub fn arrived(&mut self, path: &Path) {
        let held = &mut self.held;
        self.map.retain(|(p, _), e| {
            let keep = p != path;
            if !keep {
                *held -= e.bytes;
            }
            keep
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write_cover(dir: &Path, name: &str, w: u32, h: u32) -> PathBuf {
        std::fs::create_dir_all(dir).unwrap();
        let path = dir.join(name);
        image::RgbaImage::from_pixel(w, h, image::Rgba([200, 40, 90, 255])).save(&path).unwrap();
        path
    }

    /// The renderer does not smooth: a cover drawn at another size than it was decoded at
    /// comes out in blocks. So every fixed size in the window has to be one of these.
    #[test]
    fn covers_are_drawn_at_the_size_they_are_decoded_at() {
        let sizes = [ROW, TILE, BAR, SHEET, CARD, STATS];
        for (name, text) in [("widgets", include_str!("../ui/widgets.slint")), ("pages", include_str!("../ui/pages.slint")), ("shell", include_str!("../ui/shell.slint")), ("saving", include_str!("../ui/saving.slint"))] {
            for part in text.split("Cover {").skip(1) {
                let body = part.split("source:").next().unwrap_or("");
                let Some(w) = body.split("width:").nth(1).and_then(|w| w.split(';').next()) else { continue };
                if let Some(px) = w.trim().strip_suffix("px").and_then(|n| n.parse::<u32>().ok()) {
                    assert!(sizes.contains(&px), "{name}: a cover {px} wide");
                }
            }
        }
    }

    #[test]
    fn a_cover_is_decoded_at_exactly_the_size_it_is_drawn() {
        let dir = std::env::temp_dir().join(format!("rillune-slim-covers-{}", std::process::id()));
        for (name, w, h) in [("square.png", 600, 600), ("video.png", 640, 360), ("tiny.png", 40, 40)] {
            let path = write_cover(&dir, name, w, h);
            let mut covers = Covers::default();
            assert_eq!(covers.get(Some(&path), CARD).unwrap().size().width, CARD);
            assert!(covers.set_scale(1.5) && !covers.set_scale(1.5));
            let image = covers.get(Some(&path), CARD).unwrap().size();
            assert_eq!((image.width, image.height), (288, 288));
        }
        std::fs::remove_dir_all(&dir).ok();
    }

    /// Nothing can be seen through a photograph: a byte less for each pixel, held and painted.
    /// A picture that can be seen through keeps what it is.
    #[test]
    fn only_a_cover_that_can_be_seen_through_keeps_how_much() {
        let dir = std::env::temp_dir().join(format!("rillune-slim-through-{}", std::process::id()));
        let solid = write_cover(&dir, "solid.png", 80, 80);
        let (image, bytes) = decode(&solid, ROW).unwrap();
        assert_eq!(bytes, (ROW * ROW * 3) as usize);
        assert!(image.to_rgb8().is_some_and(|p| p.as_slice().iter().all(|p| (p.r, p.g, p.b) == (200, 40, 90))));
        let glass = dir.join("glass.png");
        image::RgbaImage::from_pixel(80, 80, image::Rgba([200, 40, 90, 100])).save(&glass).unwrap();
        let (image, bytes) = decode(&glass, ROW).unwrap();
        assert_eq!(bytes, (ROW * ROW * 4) as usize);
        assert!(image.to_rgba8().is_some_and(|p| p.as_slice().iter().all(|p| p.a == 100)));
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn the_cache_keeps_its_budget_and_remembers_missing_files() {
        let dir = std::env::temp_dir().join(format!("rillune-slim-lru-{}", std::process::id()));
        let mut covers = Covers::default();
        const FULL: u32 = 380;
        let fits = BUDGET / (FULL * FULL * 3) as usize;
        let paths: Vec<PathBuf> = (0..fits + 2).map(|i| write_cover(&dir, &format!("{i}.png"), 64, 64)).collect();
        for p in &paths {
            assert!(covers.get(Some(p), FULL).is_some());
        }
        assert_eq!(covers.map.len(), fits);
        assert!(covers.held <= BUDGET && !covers.map.contains_key(&(paths[0].clone(), FULL)));
        covers.arrived(&paths[fits]);
        assert_eq!(covers.map.len(), fits - 1);
        assert_eq!(covers.held, (fits - 1) * (FULL * FULL * 3) as usize);
        let missing = dir.join("nope.png");
        assert!(covers.get(Some(&missing), ROW).is_none());
        assert!(covers.map.contains_key(&(missing, ROW)), "a missing cover is remembered");
        std::fs::remove_dir_all(&dir).ok();
    }
}
