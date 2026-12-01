//! Softbuffer implementation using CoreGraphics.
use crate::backend_interface::*;
use crate::error::InitError;
use crate::{Rect, SoftBufferError};
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, Bool};
use objc2::{define_class, msg_send, sel, AllocAnyThread, DefinedClass, MainThreadMarker, Message};
use objc2_core_foundation::{CFDictionary, CFNumber, CFRetained, CFString, CGPoint, CGRect, CGSize};
use objc2_foundation::{
    ns_string, NSDictionary, NSKeyValueChangeKey, NSKeyValueChangeNewKey,
    NSKeyValueObservingOptions, NSNumber, NSObject, NSObjectNSKeyValueObserverRegistration,
    NSString, NSValue,
};
use objc2_io_surface::{
    kIOSurfaceBytesPerElement, kIOSurfaceBytesPerRow, kIOSurfaceHeight, kIOSurfacePixelFormat,
    kIOSurfaceWidth, IOSurfaceLockOptions, IOSurfaceRef,
};
use objc2_quartz_core::{kCAGravityResize, CALayer, CATransaction};
use raw_window_handle::{HasDisplayHandle, HasWindowHandle, RawWindowHandle};

use std::ffi::c_void;
use std::marker::PhantomData;
use std::num::NonZeroU32;
use std::ops::Deref;
use std::ptr::{self, slice_from_raw_parts_mut};
use std::slice;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

extern "C" {
    fn mmap(at: *mut c_void, len: usize, may: i32, how: i32, file: i32, off: i64) -> *mut c_void;
    fn munmap(at: *mut c_void, len: usize) -> i32;
    static _dispatch_main_q: c_void;
    fn dispatch_time(from: u64, ns: i64) -> u64;
    fn dispatch_after_f(at: u64, queue: *const c_void, context: *mut c_void, work: extern "C" fn(*mut c_void));
}

/// Something to draw on that takes memory only where it is drawn on, and none once it was
/// wiped.
#[derive(Debug)]
struct Paper {
    at: *mut c_void,
    bytes: usize,
    used: bool,
}
// SAFETY: it is memory of its own, which nobody else knows of.
unsafe impl Send for Paper {}
// SAFETY: the same.
unsafe impl Sync for Paper {}
impl Paper {
    const fn none() -> Self {
        Self { at: ptr::null_mut(), bytes: 0, used: false }
    }
    fn new(bytes: usize) -> Option<Self> {
        // PROT_READ | PROT_WRITE, MAP_PRIVATE | MAP_ANON.
        // SAFETY: asks for new memory, wherever there is some.
        let at = unsafe { mmap(ptr::null_mut(), bytes, 1 | 2, 0x0002 | 0x1000, -1, 0) };
        (at as isize != -1).then_some(Self { at, bytes, used: false })
    }
}
impl Drop for Paper {
    fn drop(&mut self) {
        if self.bytes > 0 {
            // SAFETY: what `mmap` gave, as long as it was asked for.
            unsafe { munmap(self.at, self.bytes) };
        }
    }
}

/// A picture in memory that the window server reads as it is. Anything else it copies, so
/// that every picture is there twice.
#[derive(Debug)]
struct Surface {
    picture: CFRetained<IOSurfaceRef>,
    width: usize,
    height: usize,
    /// Bytes from one row to the next.
    row: usize,
}
// SAFETY: IOSurface may be used from any thread; what is in it is guarded by its own lock.
unsafe impl Send for Surface {}
// SAFETY: the same.
unsafe impl Sync for Surface {}
impl Surface {
    fn new(width: usize, height: usize) -> Option<Self> {
        // SAFETY: these are constants of the system.
        let (kw, kh, kr, ke, kf) = unsafe {
            (kIOSurfaceWidth, kIOSurfaceHeight, kIOSurfaceBytesPerRow, kIOSurfaceBytesPerElement, kIOSurfacePixelFormat)
        };
        let row = IOSurfaceRef::align_property(kr, width * 4);
        let number = |n: usize| CFNumber::new_i64(n as i64);
        let (w, h, r, e, f) = (number(width), number(height), number(row), number(4), number(0x4247_5241)); // BGRA
        let keys: [&CFString; 5] = [kw, kh, kr, ke, kf];
        let values: [&CFNumber; 5] = [&w, &h, &r, &e, &f];
        let wanted = CFDictionary::<CFString, CFNumber>::from_slices(&keys, &values);
        // SAFETY: the dictionary holds what the keys ask for.
        let picture = unsafe { IOSurfaceRef::new(wanted.as_opaque()) }?;
        let row = picture.bytes_per_row();
        Some(Self { picture, width, height, row })
    }
    fn lock(&self, on: bool) {
        // SAFETY: the seed may be null.
        unsafe {
            if on {
                self.picture.lock(IOSurfaceLockOptions(0), ptr::null_mut());
            } else {
                self.picture.unlock(IOSurfaceLockOptions(0), ptr::null_mut());
            }
        }
    }
    /// One of its rows. Locked by whoever calls, who has it alone.
    #[allow(clippy::mut_from_ref)]
    fn line(&self, y: usize) -> &mut [u32] {
        debug_assert!(y < self.height);
        // SAFETY: a row lies within the picture, whose rows are whole pixels long.
        unsafe { slice::from_raw_parts_mut(self.picture.base_address().cast::<u8>().as_ptr().add(y * self.row).cast(), self.width) }
    }
    fn fill(&self, color: impl Fn(usize) -> u32) {
        self.lock(true);
        for y in 0..self.height {
            self.line(y).fill(color(y));
        }
        self.lock(false);
    }
}

/// What a tile shows. Where every row is of one colour, only the colours are kept, and where
/// all of it is, only that one: then it needs no picture of its own.
#[derive(Debug)]
enum Shown {
    Nothing,
    Plain(u32),
    Rows(Vec<u32>),
    Picture(Surface),
}

/// A part of the window, as large as any other but at the edges.
#[derive(Debug)]
struct Tile {
    layer: SendCALayer,
    x: usize,
    y: usize,
    width: usize,
    height: usize,
    shown: Shown,
}

/// How long a tile's side is, in pixels.
const SIDE: usize = 192;
/// How wide a picture is that is pulled over a tile: no row takes less than that anyway.
const THIN: usize = 16;
/// How long nothing may have happened before what was set aside is let go of.
const CALM: Duration = Duration::from_millis(400);

/// What there is to draw on and to show, all of one size.
#[derive(Debug)]
struct Held {
    paper: Paper,
    tiles: Vec<Tile>,
    /// What the tiles were made for: the window's size, how dense its screen is, and how
    /// tall the layer they are in.
    made: (usize, usize, f64, f64),
    /// Pictures that are not shown any more, for what changes next.
    spare: Vec<Surface>,
    /// Pictures of one colour, which every tile of that colour shows.
    plain: Vec<(u32, Surface)>,
    last: Instant,
    waits: bool,
}
impl Held {
    fn calm(&mut self) {
        self.spare = Vec::new();
        let Held { tiles, plain, .. } = self;
        plain.retain(|(c, _)| tiles.iter().any(|t| matches!(t.shown, Shown::Plain(d) if d == *c)));
        if self.paper.used {
            self.paper = Paper::none();
        }
    }
    fn spare(&mut self, width: usize, height: usize) -> Option<Surface> {
        let fits = |s: &Surface| s.width == width && s.height == height && !s.picture.is_in_use();
        match self.spare.iter().position(fits) {
            Some(i) => Some(self.spare.swap_remove(i)),
            None => Surface::new(width, height),
        }
    }
    /// A tile's part of the paper was drawn on: what looks different is taken over.
    ///
    /// # Safety
    /// The paper has rows of `wide` pixels and holds the part, which lies within the tile.
    unsafe fn take(&mut self, i: usize, paper: *const u32, wide: usize, part: &Part, tells: bool) -> Option<()> {
        let (tx, ty, width, height) = {
            let t = &self.tiles[i];
            (t.x, t.y, t.width, t.height)
        };
        // SAFETY: the caller says that the paper holds it.
        let drawn = |y: usize| unsafe { slice::from_raw_parts(paper.add((ty + y) * wide + tx + part.x), part.width) };
        let (rows, columns) = (part.y..part.y + part.height, part.x..part.x + part.width);
        let whole = part.width == width && part.height == height;
        let same = match &self.tiles[i].shown {
            Shown::Nothing => false,
            Shown::Plain(c) => rows.clone().all(|y| drawn(y).iter().all(|p| p == c)),
            Shown::Rows(c) => rows.clone().all(|y| drawn(y).iter().all(|p| *p == c[y])),
            Shown::Picture(s) => {
                s.lock(true);
                let same = rows.clone().all(|y| *drawn(y) == s.line(y)[columns.clone()]);
                s.lock(false);
                same
            }
        };
        if same {
            return Some(());
        }
        // All of it was drawn anew: perhaps it is of few colours now.
        if whole && rows.clone().all(|y| drawn(y).iter().all(|p| *p == drawn(y)[0])) {
            return self.few(i, rows.map(|y| drawn(y)[0]).collect());
        }
        let small = part.width * part.height * 2 < width * height;
        if let (true, true, Shown::Picture(s)) = (small, tells, &self.tiles[i].shown) {
            // A little of it: it goes into the picture that is there.
            s.lock(true);
            for y in rows {
                s.line(y)[columns.clone()].copy_from_slice(drawn(y));
            }
            s.lock(false);
            // SAFETY: it was asked whether it knows this.
            let _: () = unsafe { msg_send![&**self.tiles[i].layer, setContentsChanged] };
            return Some(());
        }
        // Much of it: another picture, of what stays and what was drawn.
        let new = self.spare(width, height)?;
        if !whole {
            match &self.tiles[i].shown {
                Shown::Nothing => new.fill(|_| 0),
                Shown::Plain(c) => new.fill(|_| *c),
                Shown::Rows(c) => new.fill(|y| c[y]),
                Shown::Picture(s) => {
                    s.lock(true);
                    new.lock(true);
                    for y in 0..height {
                        new.line(y).copy_from_slice(s.line(y));
                    }
                    new.lock(false);
                    s.lock(false);
                }
            }
        }
        new.lock(true);
        for y in rows {
            new.line(y)[columns.clone()].copy_from_slice(drawn(y));
        }
        // Drawn in parts, it may be of few colours by now as well.
        let few = !whole && (0..height).all(|y| new.line(y).iter().all(|p| *p == new.line(y)[0]));
        let colors: Vec<u32> = if few { (0..height).map(|y| new.line(y)[0]).collect() } else { Vec::new() };
        new.lock(false);
        if few {
            self.spare.push(new);
            return self.few(i, colors);
        }
        show(&self.tiles[i].layer, &new);
        self.set(i, Shown::Picture(new));
        Some(())
    }
    fn set(&mut self, i: usize, shown: Shown) {
        if let Shown::Picture(old) = std::mem::replace(&mut self.tiles[i].shown, shown) {
            self.spare.push(old);
        }
    }
    /// Every row of the tile is of one colour.
    fn few(&mut self, i: usize, colors: Vec<u32>) -> Option<()> {
        let color = colors[0];
        if colors.iter().any(|c| *c != color) {
            let s = Surface::new(THIN, colors.len())?;
            s.fill(|y| colors[y]);
            show(&self.tiles[i].layer, &s);
            self.set(i, Shown::Rows(colors));
            return Some(());
        }
        let at = match self.plain.iter().position(|(c, _)| *c == color) {
            Some(at) => at,
            None => {
                let s = Surface::new(THIN, THIN)?;
                s.fill(|_| color);
                self.plain.push((color, s));
                self.plain.len() - 1
            }
        };
        show(&self.tiles[i].layer, &self.plain[at].1);
        self.set(i, Shown::Plain(color));
        Some(())
    }
}

/// A part of a tile.
struct Part {
    x: usize,
    y: usize,
    width: usize,
    height: usize,
}

fn show(layer: &CALayer, surface: &Surface) {
    let picture: *const IOSurfaceRef = &*surface.picture;
    // SAFETY: an IOSurfaceRef is an object, and a layer may have one as its contents.
    unsafe { layer.setContents(Some(&*picture.cast::<AnyObject>())) };
}

type Shared = Arc<Mutex<Held>>;
fn held(s: &Shared) -> MutexGuard<'_, Held> {
    s.lock().unwrap_or_else(|e| e.into_inner())
}
/// On the main thread, as everything here, and never while something is being drawn on.
extern "C" fn later(context: *mut c_void) {
    // SAFETY: what `Arc::into_raw` gave below, once for each call.
    let shared: Shared = unsafe { Arc::from_raw(context.cast()) };
    let mut h = held(&shared);
    h.waits = false;
    if h.last.elapsed() >= CALM {
        h.calm();
    } else {
        wait(&shared, &mut h);
    }
}
fn wait(shared: &Shared, h: &mut Held) {
    if !std::mem::replace(&mut h.waits, true) {
        let context = Arc::into_raw(shared.clone()).cast_mut().cast();
        // SAFETY: the main queue lives as long as the program.
        unsafe { dispatch_after_f(dispatch_time(0, CALM.as_nanos() as i64 + 50_000_000), &raw const _dispatch_main_q, context, later) };
    }
}

define_class!(
    #[unsafe(super(NSObject))]
    #[name = "SoftbufferObserver"]
    #[ivars = SendCALayer]
    #[derive(Debug)]
    struct Observer;

    /// NSKeyValueObserving
    impl Observer {
        #[unsafe(method(observeValueForKeyPath:ofObject:change:context:))]
        fn observe_value(
            &self,
            key_path: Option<&NSString>,
            _object: Option<&AnyObject>,
            change: Option<&NSDictionary<NSKeyValueChangeKey, AnyObject>>,
            _context: *mut c_void,
        ) {
            self.update(key_path, change);
        }
    }
);

impl Observer {
    fn new(layer: &CALayer) -> Retained<Self> {
        let this = Self::alloc().set_ivars(SendCALayer(layer.retain()));
        unsafe { msg_send![super(this), init] }
    }

    fn update(
        &self,
        key_path: Option<&NSString>,
        change: Option<&NSDictionary<NSKeyValueChangeKey, AnyObject>>,
    ) {
        let layer = self.ivars();

        let change =
            change.expect("requested a change dictionary in `addObserver`, but none was provided");
        let new = change
            .objectForKey(unsafe { NSKeyValueChangeNewKey })
            .expect("requested change dictionary did not contain `NSKeyValueChangeNewKey`");

        // NOTE: Setting these values usually causes a quarter second animation to occur, which is
        // undesirable.
        //
        // However, since we're setting them inside an observer, there already is a transaction
        // ongoing, and as such we don't need to wrap this in a `CATransaction` ourselves.

        if key_path == Some(ns_string!("contentsScale")) {
            let new = new.downcast::<NSNumber>().unwrap();
            let scale_factor = new.as_cgfloat();

            // Set the scale factor of the layer to match the root layer when it changes (e.g. if
            // moved to a different monitor, or monitor settings changed).
            layer.setContentsScale(scale_factor);
        } else if key_path == Some(ns_string!("bounds")) {
            let new = new.downcast::<NSValue>().unwrap();
            let bounds = new.get_rect().expect("new bounds value was not CGRect");

            // Set `bounds` and `position` so that the new layer is inside the superlayer.
            //
            // This differs from just setting the `bounds`, as it also takes into account any
            // translation that the superlayer may have that we'd want to preserve.
            layer.setFrame(bounds);
        } else {
            panic!("unknown observed keypath {key_path:?}");
        }
    }
}

#[derive(Debug)]
pub struct CGImpl<D, W> {
    /// Our layer.
    layer: SendCALayer,
    /// The layer that our layer was created from.
    ///
    /// Can also be retrieved from `layer.superlayer()`.
    root_layer: SendCALayer,
    observer: Retained<Observer>,
    /// The width of the underlying buffer.
    width: usize,
    /// The height of the underlying buffer.
    height: usize,
    held: Shared,
    /// Whether the layer can be told that its picture has other contents now.
    tells: bool,
    window_handle: W,
    _display: PhantomData<D>,
}

impl<D, W> Drop for CGImpl<D, W> {
    fn drop(&mut self) {
        // SAFETY: Registered in `new`, must be removed before the observer is deallocated.
        unsafe {
            self.root_layer
                .removeObserver_forKeyPath(&self.observer, ns_string!("contentsScale"));
            self.root_layer
                .removeObserver_forKeyPath(&self.observer, ns_string!("bounds"));
        }
    }
}

impl<D: HasDisplayHandle, W: HasWindowHandle> SurfaceInterface<D, W> for CGImpl<D, W> {
    type Context = D;
    type Buffer<'a>
        = BufferImpl<'a, D, W>
    where
        Self: 'a;

    fn new(window_src: W, _display: &D) -> Result<Self, InitError<W>> {
        // `NSView`/`UIView` can only be accessed from the main thread.
        let _mtm = MainThreadMarker::new().ok_or(SoftBufferError::PlatformError(
            Some("can only access Core Graphics handles from the main thread".to_string()),
            None,
        ))?;

        let root_layer = match window_src.window_handle()?.as_raw() {
            RawWindowHandle::AppKit(handle) => {
                // SAFETY: The pointer came from `WindowHandle`, which ensures that the
                // `AppKitWindowHandle` contains a valid pointer to an `NSView`.
                //
                // We use `NSObject` here to avoid importing `objc2-app-kit`.
                let view: &NSObject = unsafe { handle.ns_view.cast().as_ref() };

                // Force the view to become layer backed
                let _: () = unsafe { msg_send![view, setWantsLayer: Bool::YES] };

                // SAFETY: `-[NSView layer]` returns an optional `CALayer`
                let layer: Option<Retained<CALayer>> = unsafe { msg_send![view, layer] };
                layer.expect("failed making the view layer-backed")
            }
            RawWindowHandle::UiKit(handle) => {
                // SAFETY: The pointer came from `WindowHandle`, which ensures that the
                // `UiKitWindowHandle` contains a valid pointer to an `UIView`.
                //
                // We use `NSObject` here to avoid importing `objc2-ui-kit`.
                let view: &NSObject = unsafe { handle.ui_view.cast().as_ref() };

                // SAFETY: `-[UIView layer]` returns `CALayer`
                let layer: Retained<CALayer> = unsafe { msg_send![view, layer] };
                layer
            }
            _ => return Err(InitError::Unsupported(window_src)),
        };

        // Add a sublayer, to avoid interfering with the root layer, since setting the contents of
        // e.g. a view-controlled layer is brittle.
        let layer = CALayer::new();
        root_layer.addSublayer(&layer);

        // Set the anchor point and geometry. Softbuffer's uses a coordinate system with the origin
        // in the top-left corner.
        //
        // NOTE: This doesn't really matter unless we start modifying the `position` of our layer
        // ourselves, but it's nice to have in place.
        layer.setAnchorPoint(CGPoint::new(0.0, 0.0));
        layer.setGeometryFlipped(true);
        // A pixel's fourth byte means nothing here, and may be 0: without this, what is drawn
        // by a program that leaves it so cannot be seen.
        layer.setOpaque(true);

        // Do not use auto-resizing mask.
        //
        // This is done to work around a bug in macOS 14 and above, where views using auto layout
        // may end up setting fractional values as the bounds, and that in turn doesn't propagate
        // properly through the auto-resizing mask and with contents gravity.
        //
        // Instead, we keep the bounds of the layer in sync with the root layer using an observer,
        // see below.
        //
        // layer.setAutoresizingMask(kCALayerHeightSizable | kCALayerWidthSizable);

        let observer = Observer::new(&layer);
        // Observe changes to the root layer's bounds and scale factor, and apply them to our layer.
        //
        // The previous implementation updated the scale factor inside `resize`, but this works
        // poorly with transactions, and is generally inefficient. Instead, we update the scale
        // factor only when needed because the super layer's scale factor changed.
        //
        // Note that inherent in this is an explicit design decision: We control the `bounds` and
        // `contentsScale` of the layer directly, and instead let the `resize` call that the user
        // controls only be the size of the underlying buffer.
        //
        // SAFETY: Observer deregistered in `Drop` before the observer object is deallocated.
        unsafe {
            root_layer.addObserver_forKeyPath_options_context(
                &observer,
                ns_string!("contentsScale"),
                NSKeyValueObservingOptions::New | NSKeyValueObservingOptions::Initial,
                ptr::null_mut(),
            );
            root_layer.addObserver_forKeyPath_options_context(
                &observer,
                ns_string!("bounds"),
                NSKeyValueObservingOptions::New | NSKeyValueObservingOptions::Initial,
                ptr::null_mut(),
            );
        }

        // SAFETY: every object answers this.
        let tells: bool = unsafe { msg_send![&*layer, respondsToSelector: sel!(setContentsChanged)] };

        // Grab initial width and height from the layer (whose properties have just been initialized
        // by the observer using `NSKeyValueObservingOptionInitial`).
        let size = layer.bounds().size;
        let scale_factor = layer.contentsScale();
        let width = (size.width * scale_factor) as usize;
        let height = (size.height * scale_factor) as usize;

        Ok(Self {
            layer: SendCALayer(layer),
            root_layer: SendCALayer(root_layer),
            observer,
            width,
            height,
            held: Arc::new(Mutex::new(Held { paper: Paper::none(), tiles: Vec::new(), made: (0, 0, 0.0, 0.0), spare: Vec::new(), plain: Vec::new(), last: Instant::now(), waits: false })),
            tells,
            _display: PhantomData,
            window_handle: window_src,
        })
    }

    #[inline]
    fn window(&self) -> &W {
        &self.window_handle
    }

    fn resize(&mut self, width: NonZeroU32, height: NonZeroU32) -> Result<(), SoftBufferError> {
        let now = (width.get() as usize, height.get() as usize);
        if now != (self.width, self.height) {
            held(&self.held).paper = Paper::none();
        }
        (self.width, self.height) = now;
        Ok(())
    }

    fn buffer_mut(&mut self) -> Result<BufferImpl<'_, D, W>, SoftBufferError> {
        let (width, height) = (self.width, self.height);
        let none = || SoftBufferError::PlatformError(Some("there is no memory for the window's picture".to_string()), None);
        let shared = self.held.clone();
        let mut h = held(&shared);
        let bytes = width * height * 4;
        if h.paper.bytes != bytes {
            h.paper = Paper::new(bytes).ok_or_else(none)?;
        }
        h.paper.used = true;
        // Only what changes is drawn: all else is in the tiles, if they are this window's.
        let age = u8::from((h.made.0, h.made.1) == (width, height));
        Ok(BufferImpl { pixels: Pixels(h.paper.at.cast()), age, imp: self })
    }
}

#[derive(Debug)]
struct Pixels(*mut u32);
// SAFETY: they are the buffer's alone for as long as it is there.
unsafe impl Send for Pixels {}
// SAFETY: the same.
unsafe impl Sync for Pixels {}

#[derive(Debug)]
pub struct BufferImpl<'a, D, W> {
    imp: &'a mut CGImpl<D, W>,
    /// As many as the window has, one row right after the other.
    pixels: Pixels,
    age: u8,
}

impl<D, W> CGImpl<D, W> {
    /// Tiles for the window as it is now, in the place of those there were.
    fn lay(&self, h: &mut Held) {
        // A window may have been made for a denser screen than the one it came to.
        let told = self.width as f64 / self.layer.bounds().size.width.max(1.0);
        let near = told.round();
        let scale = if (1.0..=4.0).contains(&near) && (told - near).abs() < 0.02 { near } else { self.layer.contentsScale().max(0.5) };
        let tall = self.layer.bounds().size.height;
        if h.made == (self.width, self.height, scale, tall) {
            return;
        }
        if (h.made.0, h.made.1) != (self.width, self.height) {
            for t in h.tiles.drain(..) {
                t.layer.removeFromSuperlayer();
            }
            h.spare = Vec::new();
            for y in (0..self.height).step_by(SIDE) {
                for x in (0..self.width).step_by(SIDE) {
                    let layer = CALayer::new();
                    layer.setAnchorPoint(CGPoint::new(0.0, 0.0));
                    layer.setOpaque(true);
                    // SAFETY: a constant of the system.
                    layer.setContentsGravity(unsafe { kCAGravityResize });
                    self.layer.addSublayer(&layer);
                    let (width, height) = (SIDE.min(self.width - x), SIDE.min(self.height - y));
                    h.tiles.push(Tile { layer: SendCALayer(layer), x, y, width, height, shown: Shown::Nothing });
                }
            }
        }
        let at = |n: usize| n as f64 / scale;
        // Counted from the top, or as a Mac does, from the foot.
        let down = self.layer.contentsAreFlipped();
        for t in &h.tiles {
            t.layer.setContentsScale(scale);
            let y = if down { at(t.y) } else { tall - at(t.y) - at(t.height) };
            t.layer.setFrame(CGRect::new(CGPoint::new(at(t.x), y), CGSize::new(at(t.width), at(t.height))));
        }
        h.made = (self.width, self.height, scale, tall);
    }
}

impl<D: HasDisplayHandle, W: HasWindowHandle> BufferInterface for BufferImpl<'_, D, W> {
    fn width(&self) -> NonZeroU32 {
        NonZeroU32::new(self.imp.width as u32).unwrap()
    }

    fn height(&self) -> NonZeroU32 {
        NonZeroU32::new(self.imp.height as u32).unwrap()
    }

    #[inline]
    fn pixels(&self) -> &[u32] {
        // SAFETY: as large as the window, and there as long as this lives.
        unsafe { &*slice_from_raw_parts_mut(self.pixels.0, self.imp.width * self.imp.height) }
    }

    #[inline]
    fn pixels_mut(&mut self) -> &mut [u32] {
        // SAFETY: as above, and nobody else has it.
        unsafe { &mut *slice_from_raw_parts_mut(self.pixels.0, self.imp.width * self.imp.height) }
    }

    fn age(&self) -> u8 {
        self.age
    }

    fn present(self) -> Result<(), SoftBufferError> {
        let all = Rect { x: 0, y: 0, width: self.width(), height: self.height() };
        self.present_with_damage(&[all])
    }

    fn present_with_damage(self, damage: &[Rect]) -> Result<(), SoftBufferError> {
        let (width, height) = (self.imp.width, self.imp.height);
        let shared = self.imp.held.clone();
        let mut h = held(&shared);
        h.last = Instant::now();
        wait(&shared, &mut h);
        let mut whole = true;
        CATransaction::begin();
        CATransaction::setDisableActions(true);
        self.imp.lay(&mut h);
        for i in 0..h.tiles.len() {
            for r in damage {
                let t = &h.tiles[i];
                let (x, y) = ((r.x as usize).max(t.x), (r.y as usize).max(t.y));
                let right = (r.x as usize + r.width.get() as usize).min(t.x + t.width).min(width);
                let foot = (r.y as usize + r.height.get() as usize).min(t.y + t.height).min(height);
                if x < right && y < foot {
                    let part = Part { x: x - t.x, y: y - t.y, width: right - x, height: foot - y };
                    // SAFETY: cut to the tile and to the window, which the paper is as large as.
                    whole &= unsafe { h.take(i, self.pixels.0, width, &part, self.imp.tells) }.is_some();
                }
            }
        }
        CATransaction::commit();
        if !whole {
            h.made = (0, 0, 0.0, 0.0);
            return Err(SoftBufferError::PlatformError(Some("there is no memory for the window's picture".to_string()), None));
        }
        Ok(())
    }
}

#[derive(Debug)]
struct SendCALayer(Retained<CALayer>);

// SAFETY: CALayer is dubiously thread safe, like most things in Core Animation.
// But since we make sure to do our changes within a CATransaction, it is
// _probably_ fine for us to use CALayer from different threads.
//
// See also:
// https://developer.apple.com/documentation/quartzcore/catransaction/1448267-lock?language=objc
// https://stackoverflow.com/questions/76250226/how-to-render-content-of-calayer-on-a-background-thread
unsafe impl Send for SendCALayer {}
// SAFETY: Same as above.
unsafe impl Sync for SendCALayer {}

impl Deref for SendCALayer {
    type Target = CALayer;
    fn deref(&self) -> &Self::Target {
        &self.0
    }
}
