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
    time::{Duration, Instant},
};

pub struct Scan {
    pub paths: Vec<PathBuf>,
    pub database: PathBuf,
    pub covers: PathBuf,
}
pub fn scan(input: Scan, ticket: &Ticket) -> Result<(usize, usize, usize)> {
    std::fs::create_dir_all(&input.covers)?;
    let store = Store::open(&input.database)?;
    // Whether an address is known to be the real one already: what lies in a folder has the
    // folder's, and need not be looked up file by file.
    let mut paths: Vec<(PathBuf, bool)> = input.paths.into_iter().map(|p| (p, false)).collect();
    let mut scanned = 0;
    let mut changed = 0;
    let mut failed = 0;
    let mut found = Found { store: &store, tracks: Vec::new(), since: Instant::now() };
    let mut last = LastCover::default();
    while let Some((path, real)) = paths.pop() {
        if ticket.canceled() {
            break;
        }
        scanned += 1;
        if scanned > 150_000 {
            found.write()?;
            anyhow::bail!("Import limit reached. Add smaller folders.");
        }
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
        let meant = meta.is_dir() || (meta.is_file() && model::supported(&path));
        if !meant {
            continue;
        }
        let path = if real {
            path
        } else {
            match path.canonicalize() {
                Ok(path) => path,
                Err(_) => {
                    failed += 1;
                    continue;
                }
            }
        };
        if meta.is_dir() {
            match std::fs::read_dir(path) {
                Ok(entries) => {
                    for e in entries {
                        if let Ok(e) = e {
                            if paths.len() < 150_000 {
                                paths.push((e.path(), true))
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
        let id = model::digest(path.to_string_lossy().as_bytes());
        let modified = meta.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map_or(0, |t| t.as_secs());
        // One whose row cannot be read is read from its file again.
        if store.readable(&id)?.is_some_and(|t| t.modified == modified) || found.tracks.iter().any(|t| t.id == id) {
            continue;
        }
        match Track::local(&path) {
            Ok(mut track) => {
                track.cover = last.of(&path, &input.covers, &track.id);
                changed += 1;
                found.add(track)?;
            }
            Err(_) => failed += 1,
        }
    }
    found.write()?;
    if !ticket.canceled() {
        crate::musicbrainz::start(input.database);
    }
    Ok((scanned, changed, failed))
}
/// What a scan has read and not yet written. Songs go into the library together: each on its
/// own is a trip to the disk. The files are read before, so the library is only ever held for
/// the writing, and the window never waits on a slow folder.
struct Found<'a> {
    store: &'a Store,
    tracks: Vec<Track>,
    since: Instant,
}
impl Found<'_> {
    /// Songs written at once, and how long one that was read may wait for others.
    const TOGETHER: usize = 200;
    const LONGEST: Duration = Duration::from_secs(2);

    fn add(&mut self, track: Track) -> Result<()> {
        if self.tracks.is_empty() {
            self.since = Instant::now();
        }
        self.tracks.push(track);
        if self.tracks.len() >= Self::TOGETHER || self.since.elapsed() > Self::LONGEST { self.write() } else { Ok(()) }
    }
    fn write(&mut self) -> Result<()> {
        self.store.reread(std::mem::take(&mut self.tracks))
    }
}

/// The songs of a record mostly carry the same picture. It is made into a cover once and
/// copied for the others.
#[derive(Default)]
struct LastCover {
    picture: Vec<u8>,
    cover: PathBuf,
    /// How many were made rather than copied.
    made: usize,
}
impl LastCover {
    fn of(&mut self, file: &Path, covers: &Path, id: &str) -> Option<PathBuf> {
        let picture = picture_in(file)?;
        let cover = covers.join(format!("{id}.jpg"));
        if picture == self.picture
            && self.cover != cover
            && std::fs::copy(&self.cover, &cover).is_ok()
            && std::fs::copy(small_cover(&self.cover), small_cover(&cover)).is_ok()
        {
            return Some(cover);
        }
        make_cover(&picture, &cover)?;
        self.made += 1;
        self.picture = picture;
        self.cover = cover.clone();
        Some(cover)
    }
}

/// Copy the picture carried inside an audio file into the cover cache so the
/// library can show it. Used by a finished download; a scan does the same.
pub fn embedded_cover(file: &Path, covers: &Path, id: &str) -> Option<PathBuf> {
    let cover = covers.join(format!("{id}.jpg"));
    make_cover(&picture_in(file)?, &cover)?;
    Some(cover)
}
/// The picture an audio file carries, unless it is out of all proportion.
fn picture_in(file: &Path) -> Option<Vec<u8>> {
    let tagged = crate::outside::tags(file)?;
    let tag = tagged.primary_tag().or_else(|| tagged.first_tag())?;
    let picture = tag.pictures().first()?;
    (picture.data().len() < 8 * 1024 * 1024).then(|| picture.data().to_vec())
}
fn make_cover(picture: &[u8], cover: &Path) -> Option<()> {
    let mut reader = image::ImageReader::new(std::io::Cursor::new(picture))
        .with_guessed_format()
        .ok()?;
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(4096);
    limits.max_image_height = Some(4096);
    reader.limits(limits);
    let decoded = reader.decode().ok()?;
    save_cover(&decoded, cover).ok()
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
mod scan_tests {
    use super::*;

    /// A second of nothing, with a name, a singer and, if given, a picture.
    fn song(path: &Path, title: &str, picture: Option<&[u8]>) {
        use lofty::{config::WriteOptions, picture::{MimeType, Picture, PictureType}, prelude::*, tag::{Tag, TagType}};
        let mut wave = b"RIFF".to_vec();
        wave.extend(836u32.to_le_bytes());
        wave.extend(b"WAVEfmt ");
        wave.extend(16u32.to_le_bytes());
        wave.extend([1, 0, 1, 0]);
        wave.extend(8000u32.to_le_bytes());
        wave.extend(8000u32.to_le_bytes());
        wave.extend([1, 0, 8, 0]);
        wave.extend(b"data");
        wave.extend(800u32.to_le_bytes());
        wave.extend([0x80; 800]);
        std::fs::write(path, wave).unwrap();
        let mut tag = Tag::new(TagType::Id3v2);
        tag.set_title(title.into());
        tag.set_artist("Paper Harbour".into());
        if let Some(data) = picture {
            tag.push_picture(Picture::new_unchecked(PictureType::CoverFront, Some(MimeType::Png), None, data.to_vec()));
        }
        tag.save_to_path(path, WriteOptions::default()).unwrap();
    }

    #[test]
    fn a_scan_writes_songs_together_and_makes_a_cover_once() {
        let dir = std::env::temp_dir().join(format!("rillune-scan-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let music = dir.join("music").join("Paper Harbour");
        std::fs::create_dir_all(&music).unwrap();
        let picture = |ink: u8| {
            let mut png = std::io::Cursor::new(Vec::new());
            image::RgbImage::from_pixel(40, 40, image::Rgb([ink, 40, 90])).write_to(&mut png, image::ImageFormat::Png).unwrap();
            png.into_inner()
        };
        let (one, two) = (picture(200), picture(20));
        for n in 0..6 {
            song(&music.join(format!("{n}.wav")), &format!("Song {n}"), Some(if n < 3 { &one } else { &two }));
        }
        std::fs::write(music.join("notes.txt"), "not a song").unwrap();
        let (database, covers) = (dir.join("library.sqlite"), dir.join("covers"));
        let run = || scan(Scan { paths: vec![dir.join("music")], database: database.clone(), covers: covers.clone() }, &Ticket::detached()).unwrap();
        assert_eq!(run(), (9, 6, 0));
        let store = Store::open(&database).unwrap();
        let first = music.join("0.wav").canonicalize().unwrap();
        let id = model::digest(first.to_string_lossy().as_bytes());
        // The address of a file is the one it always had, or it would be another song.
        let song = store.get(&id).unwrap().expect("under the digest of its real address");
        assert_eq!((song.title.as_str(), song.artist.as_str(), Path::new(&song.location)), ("Song 0", "Paper Harbour", first.as_path()));
        assert!(song.cover.as_ref().is_some_and(|c| c.is_file() && small_cover(c).is_file()));
        // Nothing is read a second time, and what the listener said of a song stays.
        assert_eq!(run(), (9, 0, 0));
        store.upsert(&Track { liked: true, plays: 7, modified: 1, ..song }).unwrap();
        assert_eq!(run().1, 1);
        assert!(store.get(&id).unwrap().is_some_and(|t| t.liked && t.plays == 7 && t.modified != 1));
        // Six songs with two pictures between them: two covers made, the others copied.
        let (mut last, out) = (LastCover::default(), dir.join("again"));
        std::fs::create_dir_all(&out).unwrap();
        for n in 0..6 {
            let cover = last.of(&music.join(format!("{n}.wav")), &out, &format!("{n:064}")).unwrap();
            assert!(cover.is_file() && small_cover(&cover).is_file());
        }
        assert_eq!(last.made, 2);
        // One transaction for a batch, not one for each song.
        let before = store.written();
        let mut found = Found { store: &store, tracks: Vec::new(), since: Instant::now() };
        for n in 0..450 {
            found.add(Track { id: format!("{n:064}"), title: "x".into(), source: "Local".into(), ..Track::default() }).unwrap();
        }
        found.write().unwrap();
        assert!((3..10).contains(&(store.written() - before)), "{}", store.written() - before);
        drop(store);
        let _ = std::fs::remove_dir_all(dir);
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
