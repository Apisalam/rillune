//! The five buttons Windows shows under the taskbar thumbnail: previous, back five
//! seconds, play or pause, forward five seconds, next. They are added through
//! `ITaskbarList3`, and their presses arrive as `WM_COMMAND` on the window, which is
//! why the window is subclassed. Elsewhere this module does nothing.

/// The glyphs, drawn in code so they stay sharp at whatever size the taskbar asks for.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Glyph {
    Previous,
    Back,
    Play,
    Pause,
    Forward,
    Next,
}

/// The glyph as white on transparent RGBA, `size` pixels square, four samples a
/// side per pixel so the slopes are smooth.
pub fn draw(glyph: Glyph, size: u32) -> Vec<u8> {
    type Triangle = [(f32, f32); 3];
    type Rect = (f32, f32, f32, f32);
    let (triangles, rects): (Vec<Triangle>, Vec<Rect>) = match glyph {
        Glyph::Play => (vec![[(0.3, 0.18), (0.3, 0.82), (0.82, 0.5)]], vec![]),
        Glyph::Pause => (vec![], vec![(0.27, 0.2, 0.43, 0.8), (0.57, 0.2, 0.73, 0.8)]),
        Glyph::Next => (
            vec![[(0.2, 0.2), (0.2, 0.8), (0.64, 0.5)]],
            vec![(0.66, 0.2, 0.8, 0.8)],
        ),
        Glyph::Previous => (
            vec![[(0.8, 0.2), (0.8, 0.8), (0.36, 0.5)]],
            vec![(0.2, 0.2, 0.34, 0.8)],
        ),
        Glyph::Forward => (
            vec![
                [(0.12, 0.25), (0.12, 0.75), (0.5, 0.5)],
                [(0.5, 0.25), (0.5, 0.75), (0.88, 0.5)],
            ],
            vec![],
        ),
        Glyph::Back => (
            vec![
                [(0.88, 0.25), (0.88, 0.75), (0.5, 0.5)],
                [(0.5, 0.25), (0.5, 0.75), (0.12, 0.5)],
            ],
            vec![],
        ),
    };
    fn inside(triangle: &Triangle, x: f32, y: f32) -> bool {
        let side = |(ax, ay): (f32, f32), (bx, by): (f32, f32)| (bx - ax) * (y - ay) - (by - ay) * (x - ax);
        let a = side(triangle[0], triangle[1]);
        let b = side(triangle[1], triangle[2]);
        let c = side(triangle[2], triangle[0]);
        (a >= 0. && b >= 0. && c >= 0.) || (a <= 0. && b <= 0. && c <= 0.)
    }
    const SAMPLES: u32 = 4;
    let mut pixels = vec![0u8; (size * size * 4) as usize];
    for row in 0..size {
        for column in 0..size {
            let mut hits = 0;
            for sy in 0..SAMPLES {
                for sx in 0..SAMPLES {
                    let x = (column as f32 + (sx as f32 + 0.5) / SAMPLES as f32) / size as f32;
                    let y = (row as f32 + (sy as f32 + 0.5) / SAMPLES as f32) / size as f32;
                    let hit = triangles.iter().any(|t| inside(t, x, y))
                        || rects
                            .iter()
                            .any(|&(left, top, right, bottom)| x >= left && x <= right && y >= top && y <= bottom);
                    if hit {
                        hits += 1;
                    }
                }
            }
            let at = ((row * size + column) * 4) as usize;
            pixels[at..at + 3].copy_from_slice(&[255, 255, 255]);
            pixels[at + 3] = (hits * 255 / (SAMPLES * SAMPLES)) as u8;
        }
    }
    pixels
}

#[cfg(windows)]
mod native {
    use super::{Glyph, draw};
    use crate::integrations::{Action, send};
    use std::ffi::c_void;
    use std::sync::Mutex;
    use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
    use windows_sys::Win32::System::Com::{
        CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx,
    };
    use windows_sys::Win32::UI::Shell::{
        DefSubclassProc, SetWindowSubclass, THB_FLAGS, THB_ICON, THB_TOOLTIP, THBF_ENABLED,
        THBN_CLICKED, THUMBBUTTON, TaskbarList,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        CreateIcon, GetSystemMetrics, HICON, RegisterWindowMessageW, SM_CXSMICON, WM_COMMAND,
    };
    use windows_sys::core::{GUID, HRESULT};

    const ITASKBARLIST3: GUID = GUID::from_u128(0xea1afb91_9e28_4b86_90e9_9e9f8a5eefaf);
    /// Button ids. They come back in the low word of `WM_COMMAND`.
    const PREVIOUS: u32 = 1;
    const BACK: u32 = 2;
    const TOGGLE: u32 = 3;
    const FORWARD: u32 = 4;
    const NEXT: u32 = 5;
    /// How far the two middle-outer buttons move the song.
    pub const STEP: f32 = 5.;
    const SUBCLASS_ID: usize = 0x5249_4c4c; // "RILL"

    /// `ITaskbarList3`'s table, in the order shobjidl.h declares it. Only the calls
    /// Rillune makes are typed; the rest hold their place.
    #[repr(C)]
    struct Table {
        query_interface: usize,
        add_ref: usize,
        release: unsafe extern "system" fn(*mut c_void) -> u32,
        hr_init: unsafe extern "system" fn(*mut c_void) -> HRESULT,
        add_tab: usize,
        delete_tab: usize,
        activate_tab: usize,
        set_active_alt: usize,
        mark_fullscreen_window: usize,
        set_progress_value: usize,
        set_progress_state: usize,
        register_tab: usize,
        unregister_tab: usize,
        set_tab_order: usize,
        set_tab_active: usize,
        thumb_bar_add_buttons:
            unsafe extern "system" fn(*mut c_void, HWND, u32, *const THUMBBUTTON) -> HRESULT,
        thumb_bar_update_buttons:
            unsafe extern "system" fn(*mut c_void, HWND, u32, *const THUMBBUTTON) -> HRESULT,
        thumb_bar_set_image_list: usize,
        set_overlay_icon: usize,
        set_thumbnail_tooltip: usize,
        set_thumbnail_clip: usize,
    }

    #[derive(Clone, Copy)]
    struct Shared {
        hwnd: isize,
        list: usize,
        icons: [isize; 6],
        playing: bool,
        created_message: u32,
    }
    // SAFETY: the raw handles are only ever used on the window's own thread; the mutex
    // exists so the subclass procedure can find them.
    unsafe impl Send for Shared {}

    static SHARED: Mutex<Option<Shared>> = Mutex::new(None);

    fn icon(glyph: Glyph, size: u32) -> HICON {
        let rgba = draw(glyph, size);
        let bgra: Vec<u8> = rgba
            .chunks_exact(4)
            .flat_map(|p| [p[2], p[1], p[0], p[3]])
            .collect();
        // One bit a pixel, each row padded to a whole number of 16-bit words, all clear:
        // the alpha channel decides what shows.
        let stride = size.div_ceil(16) as usize * 2;
        let mask = vec![0u8; stride * size as usize];
        // SAFETY: both buffers are the sizes CreateIcon reads for a 32-bit icon of
        // this size.
        unsafe {
            CreateIcon(
                std::ptr::null_mut(),
                size as i32,
                size as i32,
                1,
                32,
                mask.as_ptr(),
                bgra.as_ptr(),
            )
        }
    }

    fn tip(text: &str) -> [u16; 260] {
        let mut out = [0u16; 260];
        for (slot, unit) in out.iter_mut().zip(text.encode_utf16().take(259)) {
            *slot = unit;
        }
        out
    }

    fn buttons(shared: &Shared) -> [THUMBBUTTON; 5] {
        let make = |id: u32, icon: isize, text: &str| THUMBBUTTON {
            dwMask: THB_ICON | THB_TOOLTIP | THB_FLAGS,
            iId: id,
            iBitmap: 0,
            hIcon: icon as HICON,
            szTip: tip(text),
            dwFlags: THBF_ENABLED,
        };
        let (toggle_icon, toggle_tip) = if shared.playing {
            (shared.icons[3], "Pause")
        } else {
            (shared.icons[2], "Play")
        };
        [
            make(PREVIOUS, shared.icons[0], "Previous"),
            make(BACK, shared.icons[1], "Back 5 seconds"),
            make(TOGGLE, toggle_icon, toggle_tip),
            make(FORWARD, shared.icons[4], "Forward 5 seconds"),
            make(NEXT, shared.icons[5], "Next"),
        ]
    }

    /// # Safety
    /// `shared.list` must be a live `ITaskbarList3` and `shared.hwnd` this process's window.
    unsafe fn add(shared: &Shared) -> HRESULT {
        let table = unsafe { &**(shared.list as *mut *const Table) };
        let list = buttons(shared);
        unsafe {
            (table.thumb_bar_add_buttons)(
                shared.list as *mut c_void,
                shared.hwnd as HWND,
                list.len() as u32,
                list.as_ptr(),
            )
        }
    }

    unsafe extern "system" fn procedure(
        hwnd: HWND,
        message: u32,
        wparam: WPARAM,
        lparam: LPARAM,
        _id: usize,
        _data: usize,
    ) -> LRESULT {
        if message == WM_COMMAND && ((wparam >> 16) & 0xffff) as u32 == THBN_CLICKED {
            let action = match (wparam & 0xffff) as u32 {
                PREVIOUS => Some(Action::Previous),
                BACK => Some(Action::Seek(-STEP)),
                TOGGLE => Some(Action::PlayPause),
                FORWARD => Some(Action::Seek(STEP)),
                NEXT => Some(Action::Next),
                _ => None,
            };
            if let Some(action) = action {
                send(action);
                return 0;
            }
        }
        // `try_lock`, and a copy taken out of it: the taskbar may call back into this
        // procedure while a button is being changed, and that must not wait on itself.
        let shared = SHARED.try_lock().ok().and_then(|guard| *guard);
        if let Some(shared) = shared
            && message == shared.created_message
            && shared.created_message != 0
        {
            // Explorer made the taskbar button (again, after a restart or after the
            // window came back from the tray), and the buttons go on it.
            // SAFETY: the list and the window are the ones `install` checked.
            unsafe { add(&shared) };
        }
        // SAFETY: the arguments are the ones Windows handed in.
        unsafe { DefSubclassProc(hwnd, message, wparam, lparam) }
    }

    pub fn install(hwnd: isize) -> bool {
        if hwnd == 0 {
            return false;
        }
        // SAFETY: plain COM and user32 calls on the window's own thread, with the
        // pointers checked before they are used.
        unsafe {
            // GPUI has usually initialised COM on this thread already; either answer
            // is fine.
            CoInitializeEx(std::ptr::null(), COINIT_APARTMENTTHREADED as u32);
            let mut list: *mut c_void = std::ptr::null_mut();
            let created = CoCreateInstance(
                &TaskbarList,
                std::ptr::null_mut(),
                CLSCTX_INPROC_SERVER,
                &ITASKBARLIST3,
                &mut list,
            );
            if created < 0 || list.is_null() {
                return false;
            }
            let table = &**(list as *mut *const Table);
            if (table.hr_init)(list) < 0 {
                (table.release)(list);
                return false;
            }
            let size = (GetSystemMetrics(SM_CXSMICON).max(16)) as u32;
            let glyphs = [
                Glyph::Previous,
                Glyph::Back,
                Glyph::Play,
                Glyph::Pause,
                Glyph::Forward,
                Glyph::Next,
            ];
            let icons = glyphs.map(|glyph| icon(glyph, size) as isize);
            let name: Vec<u16> = "TaskbarButtonCreated\0".encode_utf16().collect();
            let shared = Shared {
                hwnd,
                list: list as usize,
                icons,
                playing: false,
                created_message: RegisterWindowMessageW(name.as_ptr()),
            };
            // The button may already exist, in which case this is the only chance;
            // if not, the subclass adds them when Explorer says it is there.
            add(&shared);
            *SHARED.lock().unwrap_or_else(|p| p.into_inner()) = Some(shared);
            SetWindowSubclass(hwnd as HWND, Some(procedure), SUBCLASS_ID, 0) != 0
        }
    }

    /// Swap the middle button between play and pause.
    pub fn set_playing(playing: bool) {
        let shared = {
            let mut guard = SHARED.lock().unwrap_or_else(|p| p.into_inner());
            let Some(shared) = guard.as_mut() else { return };
            if shared.playing == playing {
                return;
            }
            shared.playing = playing;
            *shared
        };
        let list = buttons(&shared);
        // SAFETY: the list and the window are the ones `install` checked.
        unsafe {
            let table = &**(shared.list as *mut *const Table);
            (table.thumb_bar_update_buttons)(
                shared.list as *mut c_void,
                shared.hwnd as HWND,
                list.len() as u32,
                list.as_ptr(),
            );
        }
    }
}

#[cfg(windows)]
pub use native::{install, set_playing};

#[cfg(not(windows))]
pub const STEP: f32 = 5.;
#[cfg(not(windows))]
pub fn install(_hwnd: isize) -> bool {
    false
}
#[cfg(not(windows))]
pub fn set_playing(_playing: bool) {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_glyph_has_ink_in_the_middle_and_none_in_the_corners() {
        for glyph in [
            Glyph::Previous,
            Glyph::Back,
            Glyph::Play,
            Glyph::Pause,
            Glyph::Forward,
            Glyph::Next,
        ] {
            let size = 20;
            let pixels = draw(glyph, size);
            assert_eq!(pixels.len(), (size * size * 4) as usize);
            let alpha = |x: u32, y: u32| pixels[((y * size + x) * 4 + 3) as usize];
            assert_eq!(alpha(0, 0), 0, "{glyph:?}");
            assert_eq!(alpha(size - 1, size - 1), 0, "{glyph:?}");
            let ink: u32 = pixels.chunks_exact(4).map(|p| u32::from(p[3])).sum();
            assert!(ink > 255 * 30, "{glyph:?} is nearly empty");
        }
    }
}
