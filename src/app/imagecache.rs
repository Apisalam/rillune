//! Pictures held in memory only while they are worth holding.
//!
//! GPUI's own cache keeps every picture it ever decoded until the app closes, both
//! the pixels in memory and the copy on the graphics card. A listener who browses
//! for an hour would carry every cover they scrolled past. This cache keeps a budget
//! instead: after each full repaint, pictures that were not painted are let go,
//! oldest first, once the total is over budget. A picture on screen is never
//! dropped, because everything visible is painted in that repaint.

use futures::FutureExt;
use gpui::*;
use std::{
    collections::HashMap,
    hash::{DefaultHasher, Hash, Hasher},
    sync::Arc,
    time::Instant,
};

struct Entry {
    item: ImageCacheItem,
    used: Instant,
    bytes: usize,
}

pub struct CoverImages {
    me: WeakEntity<Self>,
    items: HashMap<u64, Entry>,
    budget: usize,
    /// When the repaint now under way asked for its first picture.
    painting: Option<Instant>,
}

impl CoverImages {
    /// A cache that holds at most `budget` bytes of pictures nobody is looking at.
    pub fn new(budget: usize, cx: &mut App) -> Entity<Self> {
        let cache = cx.new(|cx| CoverImages {
            me: cx.weak_entity(),
            items: HashMap::new(),
            budget,
            painting: None,
        });
        cx.observe_release(&cache, |cache, cx| {
            for (_, mut entry) in std::mem::take(&mut cache.items) {
                if let Some(Ok(image)) = entry.item.get() {
                    cx.drop_image(image, None);
                }
            }
        })
        .detach();
        cache
    }

    fn sweep(&mut self, window: &mut Window, cx: &mut App) {
        let Some(painted) = self.painting.take() else {
            return;
        };
        let held: Vec<(u64, Instant, usize)> =
            self.items.iter().map(|(k, e)| (*k, e.used, e.bytes)).collect();
        for key in evictable(&held, painted, self.budget) {
            if let Some(mut entry) = self.items.remove(&key)
                && let Some(Ok(image)) = entry.item.get()
            {
                cx.drop_image(image, Some(window));
            }
        }
    }
}

/// Which pictures to let go: none while the total is within budget; otherwise the
/// least recently used of those not painted in the repaint that began at `painted`,
/// until the total fits. A picture on screen is never chosen.
fn evictable(held: &[(u64, Instant, usize)], painted: Instant, budget: usize) -> Vec<u64> {
    let mut total: usize = held.iter().map(|(_, _, b)| b).sum();
    if total <= budget {
        return Vec::new();
    }
    let mut idle: Vec<&(u64, Instant, usize)> = held
        .iter()
        .filter(|(_, used, bytes)| *used < painted && *bytes > 0)
        .collect();
    idle.sort_by_key(|(_, used, _)| *used);
    let mut out = Vec::new();
    for (key, _, bytes) in idle {
        if total <= budget {
            break;
        }
        total = total.saturating_sub(*bytes);
        out.push(*key);
    }
    out
}

fn key(resource: &Resource) -> u64 {
    let mut hasher = DefaultHasher::new();
    resource.hash(&mut hasher);
    hasher.finish()
}

fn bytes(image: &RenderImage) -> usize {
    (0..image.frame_count())
        .map(|i| {
            let size = image.size(i);
            size.width.0.max(0) as usize * size.height.0.max(0) as usize * 4
        })
        .sum()
}

impl ImageCache for CoverImages {
    fn load(
        &mut self,
        resource: &Resource,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<Result<Arc<RenderImage>, ImageCacheError>> {
        let now = Instant::now();
        // The first picture of a repaint books a sweep for when it is done.
        if self.painting.is_none() {
            self.painting = Some(now);
            let me = self.me.clone();
            window.on_next_frame(move |window, cx| {
                let _ = me.update(cx, |cache, cx| cache.sweep(window, cx));
            });
        }
        let key = key(resource);
        if let Some(entry) = self.items.get_mut(&key) {
            entry.used = now;
            let got = entry.item.get();
            if entry.bytes == 0
                && let Some(Ok(image)) = &got
            {
                entry.bytes = bytes(image);
            }
            return got;
        }
        let load = ImgResourceLoader::load(resource.clone(), cx);
        let task = cx.background_executor().spawn(load).shared();
        self.items.insert(
            key,
            Entry {
                item: ImageCacheItem::Loading(task.clone()),
                used: now,
                bytes: 0,
            },
        );
        let view = window.current_view();
        window
            .spawn(cx, async move |cx| {
                let _ = task.await;
                cx.on_next_frame(move |_, cx| cx.notify(view));
            })
            .detach();
        None
    }
}

#[cfg(test)]
mod tests {
    // Not a glob: `gpui::*` brings its own `test` attribute along.
    use super::evictable;
    use std::time::{Duration, Instant};

    #[test]
    fn only_unpainted_pictures_go_and_oldest_first() {
        let start = Instant::now();
        let at = |ms| start + Duration::from_millis(ms);
        let painted = at(100);
        // Two old pictures off screen, one on screen from this repaint.
        let held = [(1, at(10), 40), (2, at(20), 40), (3, at(150), 40)];
        assert!(evictable(&held, painted, 200).is_empty(), "within budget nothing goes");
        assert_eq!(evictable(&held, painted, 80), vec![1], "the oldest goes first");
        assert_eq!(evictable(&held, painted, 10), vec![1, 2], "the painted one stays");
    }
}
