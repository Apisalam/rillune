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
            | "resources.tidal.com"
            | "archive.org"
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
        let client = crate::source::http::builder()
            .timeout(Duration::from_secs(8))
            // The Internet Archive answers from whichever of its own machines has the
            // picture. Nobody else is followed anywhere.
            .redirect(reqwest::redirect::Policy::custom(|next| {
                let own = |u: &url::Url| u.scheme() == "https" && u.host_str().is_some_and(|h| h == "archive.org" || h.ends_with(".archive.org"));
                if next.previous().len() < 4 && own(next.url()) && next.previous().iter().all(own) { next.follow() } else { next.stop() }
            }))
            .build()?;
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
    trim_artifacts(
        dir,
        &["jpg", "png"],
        COVER_BUDGET,
        &[path.clone(), small_cover(&path)],
    );
    Ok(Some(path))
}
/// Save a picture twice: once at the size the panel asks for, once at the size a row
/// asks for. One decode, two files, and a list of covers costs a fraction of what it
/// used to.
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
