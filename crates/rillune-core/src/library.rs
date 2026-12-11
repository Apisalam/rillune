use crate::{
    model::{self, Track},
    store::Store,
    work::Ticket,
};
use anyhow::Result;
use lofty::file::TaggedFileExt;
use std::{
    io::Read,
    path::{Path, PathBuf},
    time::Duration,
};

pub struct Scan {
    pub paths: Vec<PathBuf>,
    pub database: PathBuf,
    pub covers: PathBuf,
}
pub fn scan(input: Scan, ticket: &Ticket) -> Result<(usize, usize, usize)> {
    std::fs::create_dir_all(&input.covers)?;
    let store = Store::open(&input.database)?;
    let mut paths = input.paths;
    let mut scanned = 0;
    let mut changed = 0;
    let mut failed = 0;
    while let Some(path) = paths.pop() {
        if ticket.canceled() {
            break;
        }
        scanned += 1;
        anyhow::ensure!(
            scanned <= 150_000,
            "Import limit reached. Add smaller folders."
        );
        let meta = match std::fs::symlink_metadata(&path) {
            Ok(m) => m,
            Err(_) => {
                failed += 1;
                continue;
            }
        };
        if meta.file_type().is_symlink() {
            continue;
        }
        if meta.is_dir() {
            match std::fs::read_dir(path) {
                Ok(entries) => {
                    for e in entries {
                        if let Ok(e) = e {
                            if paths.len() < 150_000 {
                                paths.push(e.path())
                            }
                        } else {
                            failed += 1
                        }
                    }
                }
                Err(_) => failed += 1,
            }
            continue;
        }
        if !meta.is_file() || !model::supported(&path) {
            continue;
        }
        let Ok(canonical) = path.canonicalize() else {
            failed += 1;
            continue;
        };
        let id = model::digest(canonical.to_string_lossy().as_bytes());
        let old = store.get(&id)?;
        if old
            .as_ref()
            .is_some_and(|t| t.modified == model::modified(&canonical))
        {
            continue;
        }
        match Track::local(&canonical) {
            Ok(mut track) => {
                if let Some(old) = old {
                    track.liked = old.liked;
                    track.blocked = old.blocked;
                    track.plays = old.plays;
                    track.skips = old.skips;
                }
                track.cover = embedded_cover(&canonical, &input.covers, &track.id);
                store.upsert(&track)?;
                changed += 1;
            }
            Err(_) => failed += 1,
        }
    }
    if !ticket.canceled() {
        crate::musicbrainz::start(input.database);
    }
    Ok((scanned, changed, failed))
}
/// Copy the picture carried inside an audio file into the cover cache so the
/// library can show it. Used by the scan and by a finished download.
pub fn embedded_cover(file: &Path, covers: &Path, id: &str) -> Option<PathBuf> {
    let picture = {
        let tagged = lofty::read_from_path(file).ok()?;
        let tag = tagged.primary_tag().or_else(|| tagged.first_tag())?;

        tag.pictures().first()?.clone()
    };
    if picture.data().len() >= 8 * 1024 * 1024 {
        return None;
    }
    let cover = covers.join(format!("{id}.jpg"));
    let mut reader = image::ImageReader::new(std::io::Cursor::new(picture.data().to_vec()))
        .with_guessed_format()
        .ok()?;
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(4096);
    limits.max_image_height = Some(4096);
    reader.limits(limits);
    let decoded = reader.decode().ok()?;
    save_cover(&decoded, &cover).ok()?;
    Some(cover)
}
/// The small version of a cached cover: the same picture, sized for a row rather than
/// a panel. It sits beside the large file under the same name with a suffix, so an old
/// cache without one simply keeps using the large file.
pub fn small_cover(cover: &Path) -> PathBuf {
    let stem = cover
        .file_stem()
        .map(|stem| stem.to_string_lossy().to_string())
        .unwrap_or_default();
    let extension = cover
        .extension()
        .map(|e| e.to_string_lossy().to_string())
        .unwrap_or_else(|| "jpg".into());
    cover.with_file_name(format!("{stem}-small.{extension}"))
}

/// The image hosts the catalogues serve covers from. Anything else is refused, so a
/// stored track cannot be used to make the app fetch an arbitrary address.
pub fn artwork_host(host: &str) -> bool {
    matches!(
        host,
        "i.ytimg.com"
            | "i1.ytimg.com"
            | "i9.ytimg.com"
            | "yt3.googleusercontent.com"
            | "lh3.googleusercontent.com"
            | "yt3.ggpht.com"
            | "i1.sndcdn.com"
            | "i2.sndcdn.com"
            | "i3.sndcdn.com"
            | "i4.sndcdn.com"
            | "archive.org"
            | "coverartarchive.org"
            | "resources.tidal.com"
    )
}

/// The colour a cover is known by: the average of its pixels, weighted towards the
/// saturated ones so a grey border does not wash out a red sleeve, and lifted or
/// lowered into a range that reads behind white text.
pub fn cover_colour(path: &Path) -> Option<u32> {
    let small = small_cover(path);
    let source = if small.is_file() { small } else { path.to_path_buf() };
    let image = image::open(source).ok()?.thumbnail(48, 48).to_rgb8();
    let (mut r, mut g, mut b, mut weight) = (0f64, 0f64, 0f64, 0f64);
    for pixel in image.pixels() {
        let [pr, pg, pb] = pixel.0.map(f64::from);
        let max = pr.max(pg).max(pb);
        let min = pr.min(pg).min(pb);
        let saturation = if max > 0. { (max - min) / max } else { 0. };
        let w = 0.15 + saturation * saturation;
        r += pr * w;
        g += pg * w;
        b += pb * w;
        weight += w;
    }
    if weight <= 0. {
        return None;
    }
    let (mut r, mut g, mut b) = (r / weight, g / weight, b / weight);
    // Keep it between dim and medium, so it sits behind light text in any skin.
    let luma = 0.2126 * r + 0.7152 * g + 0.0722 * b;
    let scale = if luma > 150. { 150. / luma } else if luma < 40. && luma > 0. { 40. / luma } else { 1. };
    r = (r * scale).min(255.);
    g = (g * scale).min(255.);
    b = (b * scale).min(255.);
    Some(((r as u32) << 16) | ((g as u32) << 8) | b as u32)
}

/// The colour a cover is remembered for: the liveliest hue that takes up a fair part of
/// it, where `cover_colour` is what all of it comes to. A grey cover has none.
pub fn cover_vivid(path: &Path) -> Option<u32> {
    const HUES: usize = 24;
    let small = small_cover(path);
    let image = image::open(if small.is_file() { &small } else { path }).ok()?.thumbnail(64, 64).to_rgb8();
    let mut parts = [[0f64; 4]; HUES];
    let mut all = 0f64;
    for pixel in image.pixels() {
        let [r, g, b] = pixel.0.map(f64::from);
        let (max, min) = (r.max(g).max(b), r.min(g).min(b));
        all += 1.;
        // Hardly a colour, next to black, or burnt out: says nothing of the hue.
        if max < 40. || max - min < 26. || min > 225. {
            continue;
        }
        let d = max - min;
        let hue = if max == r { ((g - b) / d).rem_euclid(6.) } else if max == g { (b - r) / d + 2. } else { (r - g) / d + 4. };
        let weight = (d / max) * (0.35 + max / 255.);
        let at = ((hue / 6. * HUES as f64) as usize).min(HUES - 1);
        for (to, from) in parts[at].iter_mut().zip([r * weight, g * weight, b * weight, weight]) {
            *to += from;
        }
    }
    // A hue and its neighbours are one colour to the eye.
    let near = |i: usize, k: usize| parts[(i + HUES - 1) % HUES][k] * 0.6 + parts[i][k] + parts[(i + 1) % HUES][k] * 0.6;
    let best = (0..HUES).max_by(|a, b| near(*a, 3).total_cmp(&near(*b, 3)))?;
    let weight = near(best, 3);
    if weight < all * 0.015 {
        return None;
    }
    let [r, g, b] = [0, 1, 2].map(|k| (near(best, k) / weight).clamp(0., 255.) as u32);
    Some((r << 16) | (g << 8) | b)
}

/// The client every cover is fetched with, so connections are kept and used again.
fn artwork_client() -> &'static reqwest::blocking::Client {
    static CLIENT: std::sync::OnceLock<reqwest::blocking::Client> = std::sync::OnceLock::new();
    CLIENT.get_or_init(|| {
        crate::source::http::builder()
            .timeout(Duration::from_secs(8))
            .pool_idle_timeout(Duration::from_secs(60))
            .pool_max_idle_per_host(6)
            // The Internet Archive answers from whichever of its own machines has the
            // picture, also for the Cover Art Archive. Nobody else is followed anywhere.
            .redirect(reqwest::redirect::Policy::custom(|next| {
                let own = |u: &url::Url| u.scheme() == "https" && u.host_str().is_some_and(|h| h == "archive.org" || h == "coverartarchive.org" || h.ends_with(".archive.org"));
                if next.previous().len() < 4 && own(next.url()) && next.previous().iter().all(own) { next.follow() } else { next.stop() }
            }))
            .build()
            .unwrap_or_else(|_| reqwest::blocking::Client::new())
    })
}

/// The cover of a song that is on the disk already.
pub fn kept_thumbnail(track: &Track, dir: &Path) -> Option<PathBuf> {
    let digest = model::digest(track.id.as_bytes());
    ["jpg", "png"].into_iter().map(|kind| dir.join(format!("{digest}.{kind}"))).find(|p| p.is_file())
}

pub fn thumbnail(track: &Track, dir: &Path, ticket: &Ticket) -> Result<Option<PathBuf>> {
    if let Some(path) = &track.cover
        && path.is_file()
    {
        return Ok(Some(path.clone()));
    }
    if track.thumbnail.is_empty() {
        return Ok(None);
    }
    let server = track.thumbnail.starts_with("subsonic:");
    let url = url::Url::parse(&track.thumbnail)?;
    if !server {
        anyhow::ensure!(
            url.scheme() == "https" && url.username().is_empty() && url.password().is_none(),
            "Invalid artwork"
        );
        let host = url.host_str().unwrap_or_default();
        anyhow::ensure!(artwork_host(host), "Unsupported artwork host");
    }
    std::fs::create_dir_all(dir)?;
    let digest = model::digest(track.id.as_bytes());
    let path = dir.join(format!("{digest}.jpg"));
    if path.is_file() {
        return Ok(Some(path));
    }
    // A cover fetched by an earlier version, before covers were stored as JPEG.
    let older = dir.join(format!("{digest}.png"));
    if older.is_file() {
        return Ok(Some(older));
    }
    let bytes = if server {
        crate::source::subsonic::cover(&track.thumbnail)?
    } else {
        let client = artwork_client();
        let response = client.get(url).send()?.error_for_status()?;
        let mut bytes = Vec::new();
        response.take(4 * 1024 * 1024 + 1).read_to_end(&mut bytes)?;
        bytes
    };
    anyhow::ensure!(
        bytes.len() <= 4 * 1024 * 1024 && !ticket.canceled(),
        "Artwork canceled or too large"
    );
    let mut reader = image::ImageReader::new(std::io::Cursor::new(bytes)).with_guessed_format()?;
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(4096);
    limits.max_image_height = Some(4096);
    reader.limits(limits);
    save_cover(&reader.decode()?, &path)?;
    // Counting the whole folder takes longer than fetching a cover: now and then is enough.
    static SAVED: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    if SAVED.fetch_add(1, std::sync::atomic::Ordering::Relaxed) % 64 == 0 {
        trim_artifacts(
            dir,
            &["jpg", "png"],
            COVER_BUDGET,
            &[path.clone(), small_cover(&path)],
        );
    }
    Ok(Some(path))
}
/// Save a picture twice: once at the size the panel asks for, once at the size a row
/// asks for. One decode, two files, and a list of covers costs a fraction of what it
/// used to.
/// A picture of the listener's own, cut to a square and no larger than it is drawn.
pub fn square(from: &Path, to: &Path, size: u32) -> Result<()> {
    let img = image::ImageReader::open(from)?.with_guessed_format()?.decode()?;
    let side = img.width().min(img.height()).max(1);
    let img = img.crop_imm((img.width() - side) / 2, (img.height() - side) / 2, side, side);
    let img = if side > size { img.resize_exact(size, size, image::imageops::FilterType::CatmullRom) } else { img };
    img.to_rgb8().save_with_format(to, image::ImageFormat::Jpeg)?;
    Ok(())
}
pub fn save_cover(decoded: &image::DynamicImage, cover: &Path) -> image::ImageResult<()> {
    // JPEG: a 640 pixel cover is a tenth of the size it is as PNG and looks the
    // same, so the cache holds ten times as many before anything is let go.
    let write = |size: u32, path: &Path| -> image::ImageResult<()> {
        let picture = decoded.thumbnail(size, size).to_rgb8();
        let file = std::io::BufWriter::new(std::fs::File::create(path)?);
        image::codecs::jpeg::JpegEncoder::new_with_quality(file, 88).encode_image(&picture)
    };
    write(crate::theme::COVER_LARGE, cover)?;
    write(crate::theme::COVER_SMALL, &small_cover(cover))?;
    Ok(())
}
/// How much disk the cover cache may take before the least recently used go.
pub const COVER_BUDGET: u64 = 128 * 1024 * 1024;
/// Mark a cover as just used, so the cache lets go of covers nobody has looked at
/// in a while rather than the one on screen.
pub fn touch_cover(cover: &Path) {
    let now = std::time::SystemTime::now();
    for path in [cover.to_path_buf(), small_cover(cover)] {
        if let Ok(file) = std::fs::File::options().append(true).open(&path) {
            let _ = file.set_modified(now);
        }
    }
}

pub fn trim_artifacts(dir: &Path, extensions: &[&str], budget: u64, keep: &[PathBuf]) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let mut files: Vec<_> = entries
        .flatten()
        .filter_map(|e| {
            let path = e.path();
            let meta = std::fs::symlink_metadata(&path).ok()?;
            let name = path.file_stem()?.to_str()?;
            // A cover is stored twice, once for a panel and once for a row, so the
            // smaller one carries a suffix. Both count against the same budget.
            let digest = name.strip_suffix("-small").unwrap_or(name);
            if !meta.is_file()
                || !extensions.contains(&path.extension()?.to_str()?)
                || digest.len() != 64
                || !digest.bytes().all(|b| b.is_ascii_hexdigit())
            {
                return None;
            }
            Some((meta.modified().ok(), meta.len(), path))
        })
        .collect();
    let mut total: u64 = files.iter().map(|(_, n, _)| n).sum();
    files.sort_by_key(|(t, _, _)| *t);
    for (_, size, path) in files {
        if total <= budget {
            break;
        }
        if !keep.contains(&path) && std::fs::remove_file(path).is_ok() {
            total = total.saturating_sub(size)
        }
    }
}

#[cfg(test)]
mod colour_tests {
    use super::*;

    #[test]
    fn a_cover_is_remembered_for_its_liveliest_colour() {
        let dir = std::env::temp_dir().join(format!("rillune-vivid-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let save = |name: &str, f: &dyn Fn(u32, u32) -> [u8; 3]| {
            let path = dir.join(name);
            image::RgbImage::from_fn(96, 96, |x, y| image::Rgb(f(x, y))).save(&path).unwrap();
            path
        };
        // Mostly grey, a fifth of it red: red.
        let red = cover_vivid(&save("r.png", &|x, _| if x < 20 { [200, 30, 40] } else { [120, 120, 122] })).unwrap();
        assert!(red >> 16 > 120 && (red >> 8) & 0xff < 90, "{red:06x}");
        // Red and green in equal parts come to a brown nobody sees in it.
        let both = cover_vivid(&save("b.png", &|x, _| if x < 50 { [210, 40, 40] } else { [40, 160, 60] })).unwrap();
        assert!((both >> 16).abs_diff((both >> 8) & 0xff) > 60, "{both:06x}");
        assert!(cover_vivid(&save("g.png", &|x, y| [(x + y) as u8; 3])).is_none());
        let _ = std::fs::remove_dir_all(dir);
    }
}

/// The country this computer is set to, in two letters, or nothing.
pub fn country() -> String {
    #[cfg(windows)]
    let found = {
        let mut name = [0u16; 16];
        let n = unsafe { windows_sys::Win32::Globalization::GetUserDefaultGeoName(name.as_mut_ptr(), name.len() as i32) };
        String::from_utf16_lossy(&name[..(n.max(1) as usize - 1).min(name.len())])
    };
    #[cfg(not(windows))]
    let found = ["LC_ALL", "LANG"]
        .iter()
        .filter_map(|v| std::env::var(v).ok())
        .find_map(|v| v.split('.').next().and_then(|l| l.split_once('_')).map(|(_, c)| c.to_owned()))
        .unwrap_or_default();
    if found.len() == 2 && found.bytes().all(|b| b.is_ascii_uppercase()) { found } else { String::new() }
}
