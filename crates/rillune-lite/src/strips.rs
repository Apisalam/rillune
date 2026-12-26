//! The canvas as Slint has it: a stack of low, wide pictures, of which only those that
//! changed are made anew. Slint paints what is new and leaves the rest of the screen alone.

use crate::{skin::WIDTH, sprites::Sheet};
use slint::{Image, Model, ModelRc, Rgb8Pixel, SharedPixelBuffer, VecModel};
use std::rc::Rc;

/// How many dots tall a strip is. The analyser is sixteen, a line of letters seven.
pub const STRIP: usize = 8;

/// How many times larger than a dot the pictures are made themselves; the renderer does the
/// rest. It counts along a picture in 256ths of a pixel, so it may enlarge it twice, four
/// times and so on without missing a dot, but not three times.
pub fn made(dot: u32) -> u32 {
    let mut own = dot.max(1);
    while own % 2 == 0 && dot / own < 16 {
        own /= 2;
    }
    own
}

pub struct Strips {
    model: Rc<VecModel<Image>>,
    /// What the pictures show, and how large they were made.
    shown: Sheet,
    own: u32,
}

impl Strips {
    pub fn new() -> Self {
        Self { model: Rc::new(VecModel::default()), shown: Sheet::default(), own: 0 }
    }
    pub fn model(&self) -> ModelRc<Image> {
        self.model.clone().into()
    }

    /// Show this canvas. Says which strips are new.
    pub fn show(&mut self, canvas: &Sheet, dot: u32) -> Vec<usize> {
        let (wide, own) = (WIDTH as usize, made(dot));
        let fresh = self.own != own || self.shown.h != canvas.h;
        let count = canvas.h.div_ceil(STRIP);
        let mut new = Vec::new();
        if fresh {
            self.shown = Sheet::new(wide, canvas.h, 0);
            self.own = own;
            // A strip that is gone, or was not there yet.
            while self.model.row_count() > count {
                self.model.remove(self.model.row_count() - 1);
            }
            while self.model.row_count() < count {
                self.model.push(Image::default());
            }
        }
        for i in 0..count {
            let part = i * STRIP * wide..((i + 1) * STRIP).min(canvas.h) * wide;
            let dots = &canvas.px[part.clone()];
            if !fresh && self.shown.px[part.clone()] == *dots {
                continue;
            }
            self.shown.px[part].copy_from_slice(dots);
            self.model.set_row_data(i, picture(dots, wide, own as usize));
            new.push(i);
        }
        new
    }
}

/// Rows of dots as a picture, each dot so many pixels wide and tall.
fn picture(dots: &[u32], wide: usize, own: usize) -> Image {
    let long = wide * own;
    let mut out = SharedPixelBuffer::<Rgb8Pixel>::new(long as u32, (dots.len() / wide * own) as u32);
    let px = out.make_mut_slice();
    for (row, block) in dots.chunks_exact(wide).zip(px.chunks_exact_mut(long * own)) {
        let (first, others) = block.split_at_mut(long);
        for (c, cell) in row.iter().zip(first.chunks_exact_mut(own)) {
            cell.fill(Rgb8Pixel { r: (c >> 16) as u8, g: (c >> 8) as u8, b: *c as u8 });
        }
        for line in others.chunks_exact_mut(long) {
            line.copy_from_slice(first);
        }
    }
    Image::from_rgb8(out)
}
