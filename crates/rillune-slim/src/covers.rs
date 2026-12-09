//! Covers decoded at exactly the size they are drawn, in one cache with a budget.
//!
//! Slint's software renderer copies pixels without smoothing between them, so a cover
//! scaled on screen, up or down, comes out in blocks. Every place that draws one
//! therefore has a size of its own here, taken at the screen's scale. What is held is
//! memory the renderer keeps resident: past the budget, the least recently used goes
//! first. A file that is missing or does not decode is remembered as missing, so a
//! list scrolled past it does not ask the disk again.

use slint::{Image, Rgba8Pixel, SharedPixelBuffer};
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
/// copy next to every cover; it is read instead whenever it is big enough.
pub fn decode(path: &Path, size: u32) -> Option<Image> {
    let small = rillune_core::library::small_cover(path);
    let file = if size <= 128 && small.is_file() { small } else { path.to_path_buf() };
    let img = image::open(&file).ok()?;
    let side = img.width().min(img.height()).max(1);
    let img = img.crop_imm((img.width() - side) / 2, (img.height() - side) / 2, side, side);
    // Halving first costs little and leaves the filter few pixels to weigh.
    let img = if side > size * 3 { img.thumbnail_exact(size * 2, size * 2) } else { img };
    // into_rgba8 takes over pixels that are already RGBA instead of copying them once more.
    let rgba = img.resize_exact(size, size, image::imageops::FilterType::CatmullRom).into_rgba8();
    Some(Image::from_rgba8(SharedPixelBuffer::<Rgba8Pixel>::clone_from_slice(rgba.as_raw(), size, size)))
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
        let image = decode(&key.0, key.1);
        let bytes = if image.is_some() { (key.1 * key.1 * 4) as usize } else { 0 };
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

    #[test]
    fn the_cache_keeps_its_budget_and_remembers_missing_files() {
        let dir = std::env::temp_dir().join(format!("rillune-slim-lru-{}", std::process::id()));
        let mut covers = Covers::default();
        const FULL: u32 = 380;
        let fits = BUDGET / (FULL * FULL * 4) as usize;
        let paths: Vec<PathBuf> = (0..fits + 2).map(|i| write_cover(&dir, &format!("{i}.png"), 64, 64)).collect();
        for p in &paths {
            assert!(covers.get(Some(p), FULL).is_some());
        }
        assert_eq!(covers.map.len(), fits);
        assert!(covers.held <= BUDGET && !covers.map.contains_key(&(paths[0].clone(), FULL)));
        covers.arrived(&paths[fits]);
        assert_eq!(covers.map.len(), fits - 1);
        assert_eq!(covers.held, (fits - 1) * (FULL * FULL * 4) as usize);
        let missing = dir.join("nope.png");
        assert!(covers.get(Some(&missing), ROW).is_none());
        assert!(covers.map.contains_key(&(missing, ROW)), "a missing cover is remembered");
        std::fs::remove_dir_all(&dir).ok();
    }
}
