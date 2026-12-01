//! Softbuffer implementation using CoreGraphics.
use crate::backend_interface::*;
use crate::error::InitError;
use crate::{Rect, SoftBufferError};
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, Bool};
use objc2::{define_class, msg_send, sel, AllocAnyThread, DefinedClass, MainThreadMarker, Message};
use objc2_core_foundation::{CFDictionary, CFNumber, CFRetained, CFString, CGPoint};
use objc2_foundation::{
    ns_string, NSDictionary, NSKeyValueChangeKey, NSKeyValueChangeNewKey,
    NSKeyValueObservingOptions, NSNumber, NSObject, NSObjectNSKeyValueObserverRegistration,
    NSString, NSValue,
};
use objc2_io_surface::{
    kIOSurfaceBytesPerElement, kIOSurfaceBytesPerRow, kIOSurfaceHeight, kIOSurfacePixelFormat,
    kIOSurfaceWidth, IOSurfaceLockOptions, IOSurfaceRef,
};
use objc2_quartz_core::{kCAGravityTopLeft, CALayer, CATransaction};
use raw_window_handle::{HasDisplayHandle, HasWindowHandle, RawWindowHandle};

use std::ffi::c_void;
use std::marker::PhantomData;
use std::num::NonZeroU32;
use std::ops::Deref;
use std::ptr::{self, slice_from_raw_parts_mut};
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
    /// Bytes from one row to the next.
    row: usize,
    /// The frame it was last shown as; 0 is none that it could be gone on from.
    frame: u64,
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
        Some(Self { picture, row, frame: 0 })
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
    fn base(&self) -> *mut u8 {
        self.picture.base_address().cast::<u8>().as_ptr()
    }
    /// Makes it what another of the same size is, of which it is known what changed last.
    /// Locked by whoever calls.
    fn follow(&self, other: &Surface, height: usize, changed: &[Rect]) {
        other.lock(true);
        if self.frame != 0 && self.frame + 1 == other.frame {
            for part in changed {
                // SAFETY: `changed` is cut to the size both have, with rows as long.
                unsafe { self.take(other.base(), other.row / 4, part) };
            }
        } else {
            // SAFETY: both have as many rows, as long.
            unsafe { ptr::copy_nonoverlapping(other.base(), self.base(), self.row * height) };
        }
        other.lock(false);
    }
    /// Takes over a part of what was drawn on paper. Locked by whoever calls.
    ///
    /// # Safety
    /// The part lies within both, and the paper has rows of `width` pixels.
    unsafe fn take(&self, from: *const u8, width: usize, part: &Rect) {
        let (x, n) = (part.x as usize * 4, part.width.get() as usize * 4);
        for y in part.y as usize..(part.y + part.height.get()) as usize {
            // SAFETY: the caller says that it lies within both.
            unsafe { ptr::copy_nonoverlapping(from.add(y * width * 4 + x), self.base().add(y * self.row + x), n) };
        }
    }
}

/// How long nothing large may have happened before only one picture is kept.
const CALM: Duration = Duration::from_millis(1000);

/// What there is to draw on and to show, all of one size.
#[derive(Debug)]
struct Held {
    paper: Paper,
    /// The one that is shown, last of them, and what it was drawn on before.
    surfaces: Vec<Surface>,
    /// What the last frame changed.
    changed: Vec<Rect>,
    /// Much changes from frame to frame, so it is drawn on pictures that are shown in turn.
    /// Otherwise there is one picture, and what changes is copied into it.
    busy: bool,
    large: Instant,
    waits: bool,
}
impl Held {
    fn calm(&mut self) {
        self.busy = false;
        let n = self.surfaces.len();
        self.surfaces.drain(..n.saturating_sub(1));
        self.surfaces.shrink_to_fit();
        if self.paper.used {
            self.paper = Paper::none();
        }
    }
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
    if h.large.elapsed() >= CALM {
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
    /// How many frames have been shown.
    frame: u64,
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

        // Set the content so that it is placed in the top-left corner if it does not have the same
        // size as the surface itself.
        //
        // TODO(madsmtm): Consider changing this to `kCAGravityResize` to stretch the content if
        // resized to something that doesn't fit, see #177.
        layer.setContentsGravity(unsafe { kCAGravityTopLeft });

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
            held: Arc::new(Mutex::new(Held { paper: Paper::none(), surfaces: Vec::new(), changed: Vec::new(), busy: true, large: Instant::now(), waits: false })),
            tells,
            frame: 0,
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
            let mut h = held(&self.held);
            h.surfaces.clear();
            h.paper = Paper::none();
            h.busy = true;
        }
        (self.width, self.height) = now;
        Ok(())
    }

    fn buffer_mut(&mut self) -> Result<BufferImpl<'_, D, W>, SoftBufferError> {
        let (width, height) = (self.width, self.height);
        let none = || SoftBufferError::PlatformError(Some("there is no memory for the window's picture".to_string()), None);
        let shared = self.held.clone();
        let mut h = held(&shared);
        if h.busy {
            if let Some(i) = free_surface(&mut h, width, height) {
                // The one that is drawn on next is not the one that is shown, the last.
                let surface = h.surfaces.remove(i);
                if surface.row == width * 4 {
                    surface.lock(true);
                    let shown = h.surfaces.last().filter(|s| s.frame != 0 && s.row == surface.row);
                    if let Some(shown) = shown {
                        surface.follow(shown, height, &h.changed);
                    }
                    let age = u8::from(shown.is_some());
                    return Ok(BufferImpl { pixels: Pixels(surface.base().cast()), age, on: Some(surface), imp: self });
                }
                h.surfaces.insert(i, surface);
            }
        }
        let bytes = width * height * 4;
        if h.paper.bytes != bytes {
            h.paper = Paper::new(bytes).ok_or_else(none)?;
        }
        h.paper.used = true;
        // Only what changes is drawn: all else is in the picture that is shown.
        let age = u8::from(h.surfaces.last().is_some_and(|s| s.frame != 0));
        Ok(BufferImpl { pixels: Pixels(h.paper.at.cast()), age, on: None, imp: self })
    }
}

/// A picture to draw on that is neither shown nor still being read: which of them it is.
fn free_surface(h: &mut Held, width: usize, height: usize) -> Option<usize> {
    let shown = h.surfaces.last().filter(|s| s.frame != 0).map(|s| s.frame);
    let rests = |s: &Surface| Some(s.frame) != shown;
    if let Some(i) = h.surfaces.iter().position(|s| rests(s) && !s.picture.is_in_use()) {
        return Some(i);
    }
    if h.surfaces.len() < 3 {
        h.surfaces.insert(0, Surface::new(width, height)?);
        return Some(0);
    }
    h.surfaces.iter().position(rests)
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
    /// The window server's own picture it is drawn on; otherwise it is paper.
    on: Option<Surface>,
}

/// Drawn on and not shown: it is not to be gone on from.
impl<D, W> Drop for BufferImpl<'_, D, W> {
    fn drop(&mut self) {
        if let Some(mut surface) = self.on.take() {
            surface.lock(false);
            surface.frame = 0;
            held(&self.imp.held).surfaces.insert(0, surface);
        }
    }
}

impl<D, W> CGImpl<D, W> {
    fn show(&self, surface: &Surface) {
        CATransaction::begin();
        CATransaction::setDisableActions(true);
        let picture: *const IOSurfaceRef = &*surface.picture;
        // SAFETY: an IOSurfaceRef is an object, and a layer may have one as its contents.
        unsafe { self.layer.setContents(Some(&*picture.cast::<AnyObject>())) };
        CATransaction::commit();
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

    fn present_with_damage(mut self, damage: &[Rect]) -> Result<(), SoftBufferError> {
        let (width, height) = (self.imp.width, self.imp.height);
        let shared = self.imp.held.clone();
        let mut h = held(&shared);
        let changed: usize = damage.iter().map(|r| r.width.get() as usize * r.height.get() as usize).sum();
        let large = changed * 4 > width * height;
        if large {
            h.large = Instant::now();
        }
        wait(&shared, &mut h);
        let inside = |r: &Rect| {
            let x = r.x.min(width as u32);
            let y = r.y.min(height as u32);
            Some(Rect { x, y, width: NonZeroU32::new(r.width.get().min(width as u32 - x))?, height: NonZeroU32::new(r.height.get().min(height as u32 - y))? })
        };
        h.changed = damage.iter().filter_map(inside).collect();
        self.imp.frame += 1;
        let frame = self.imp.frame;
        // Drawn on a picture of the window server's: it only has to be shown.
        if let Some(mut surface) = self.on.take() {
            surface.lock(false);
            surface.frame = frame;
            self.imp.show(&surface);
            h.surfaces.push(surface);
            return Ok(());
        }
        let paper: *const u8 = self.pixels.0.cast();
        // Little has changed: it goes into the picture that is there.
        if !large && self.imp.tells {
            let Held { surfaces, changed, .. } = &mut *h;
            if let Some(shown) = surfaces.last_mut().filter(|s| s.frame != 0) {
                shown.lock(true);
                for part in changed.iter() {
                    // SAFETY: cut to the window's size, which both have.
                    unsafe { shown.take(paper, width, part) };
                }
                shown.lock(false);
                shown.frame = frame;
                CATransaction::begin();
                CATransaction::setDisableActions(true);
                // SAFETY: it was asked whether it knows this.
                let _: () = unsafe { msg_send![&**self.imp.layer, setContentsChanged] };
                CATransaction::commit();
                return Ok(());
            }
        }
        // Much has: a new picture, of what stays and what was drawn.
        let Some(i) = free_surface(&mut h, width, height) else {
            return Err(SoftBufferError::PlatformError(Some("there is no memory for the window's picture".to_string()), None));
        };
        let mut surface = h.surfaces.remove(i);
        surface.lock(true);
        if changed < width * height {
            if let Some(shown) = h.surfaces.last().filter(|s| s.frame != 0 && s.row == surface.row) {
                surface.frame = 0;
                surface.follow(shown, height, &[]);
            }
        }
        for part in &h.changed {
            // SAFETY: cut to the window's size, which both have.
            unsafe { surface.take(paper, width, part) };
        }
        surface.lock(false);
        surface.frame = frame;
        self.imp.show(&surface);
        if surface.row == width * 4 {
            h.busy = true;
            h.paper = Paper::none();
        }
        h.surfaces.push(surface);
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
