//! Square copies of covers.
//!
//! Many covers are video stills, wider than tall. Drawn into a square they have to
//! be cut to fit, and GPUI rounds a picture's corners on the picture, not on the
//! box that clips it, so a wide still in a round frame came out square. A square
//! copy, cut from the middle once and kept beside the covers, draws round, rounded
//! or square exactly as asked, and is no larger than a frame ever shows it.

use sha2::{Digest, Sha256};
use std::{
    cell::{Cell, RefCell},
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
    sync::mpsc,
};

/// The side a square copy is kept at: the largest any frame draws it, at 2×.
const SIDE: u32 = 600;

pub(super) struct Squares {
    dir: PathBuf,
    /// Covers already worked out: the square copy, or the cover itself when it was
    /// square to begin with or could not be read.
    known: RefCell<HashMap<PathBuf, PathBuf>>,
    asked: RefCell<HashSet<PathBuf>>,
    pending: Cell<usize>,
    out: mpsc::Sender<(PathBuf, PathBuf)>,
    back: mpsc::Receiver<(PathBuf, PathBuf)>,
}

impl Squares {
    pub fn new(data: &Path) -> Self {
        let dir = data.join("covers-square");
        let (out, asked) = mpsc::channel::<(PathBuf, PathBuf)>();
        let (answer, back) = mpsc::channel::<(PathBuf, PathBuf)>();
        let _ = std::thread::Builder::new().name("square-covers".into()).spawn(move || {
            while let Ok((source, target)) = asked.recv() {
                let made = make(&source, &target).unwrap_or_else(|_| source.clone());
                if answer.send((source, made)).is_err() {
                    return;
                }
            }
        });
        Self {
            dir,
            known: RefCell::new(HashMap::new()),
            asked: RefCell::new(HashSet::new()),
            pending: Cell::new(0),
            out,
            back,
        }
    }

    /// The picture to draw for a cover: its square copy once there is one, the
    /// cover itself until then (the copy is asked for the first time it is wanted).
    pub fn get(&self, source: &Path) -> PathBuf {
        if let Some(known) = self.known.borrow().get(source) {
            return known.clone();
        }
        let target = self.dir.join(format!("{}.jpg", name(source)));
        if target.is_file() {
            self.known.borrow_mut().insert(source.to_path_buf(), target.clone());
            return target;
        }
        if self.asked.borrow_mut().insert(source.to_path_buf()) {
            let _ = std::fs::create_dir_all(&self.dir);
            if self.out.send((source.to_path_buf(), target)).is_ok() {
                self.pending.set(self.pending.get() + 1);
            }
        }
        source.to_path_buf()
    }

    /// Take the copies that are ready. True when something new can be drawn.
    pub fn arrived(&self) -> bool {
        let mut changed = false;
        while let Ok((source, made)) = self.back.try_recv() {
            self.pending.set(self.pending.get().saturating_sub(1));
            changed |= made != source;
            self.known.borrow_mut().insert(source, made);
        }
        changed
    }

    pub fn pending(&self) -> bool {
        self.pending.get() > 0
    }
}

/// The name a square copy is kept under: a hash of where the cover is.
fn name(source: &Path) -> String {
    let digest = Sha256::digest(source.to_string_lossy().as_bytes());
    digest.iter().take(12).map(|b| format!("{b:02x}")).collect()
}

/// Cut the middle square out of a cover and keep it. A cover that is square already
/// is used as it is.
fn make(source: &Path, target: &Path) -> anyhow::Result<PathBuf> {
    let picture = image::open(source)?;
    let (width, height) = (picture.width(), picture.height());
    if width == 0 || height == 0 {
        anyhow::bail!("empty picture");
    }
    // Within a pixel or two of square is square enough.
    if width.abs_diff(height) <= 2 {
        return Ok(source.to_path_buf());
    }
    let side = width.min(height);
    let cut = picture.crop_imm((width - side) / 2, (height - side) / 2, side, side);
    let cut = if side > SIDE {
        cut.resize_exact(SIDE, SIDE, image::imageops::FilterType::Triangle)
    } else {
        cut
    };
    let partial = target.with_extension("part");
    cut.to_rgb8().save_with_format(&partial, image::ImageFormat::Jpeg)?;
    std::fs::rename(&partial, target)?;
    Ok(target.to_path_buf())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_wide_still_is_cut_to_its_middle_square_and_a_square_cover_is_left_alone() {
        let dir = std::env::temp_dir().join(format!("rillune-square-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let wide = dir.join("wide.png");
        let mut still = image::RgbImage::new(160, 90);
        // A red band in the middle, so the cut can be seen to come from there.
        for x in 35..125 {
            for y in 0..90 {
                still.put_pixel(x, y, image::Rgb([255, 0, 0]));
            }
        }
        still.save(&wide).unwrap();
        let target = dir.join("cut.jpg");
        let made = make(&wide, &target).unwrap();
        assert_eq!(made, target);
        let cut = image::open(&made).unwrap().to_rgb8();
        assert_eq!((cut.width(), cut.height()), (90, 90));
        assert!(cut.get_pixel(45, 45)[0] > 200, "the middle of the still is kept");

        let square = dir.join("square.png");
        image::RgbImage::new(64, 64).save(&square).unwrap();
        assert_eq!(make(&square, &dir.join("unused.jpg")).unwrap(), square);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
