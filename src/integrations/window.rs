//! Hiding the window to the tray and bringing it back. GPUI can minimise a window
//! and bring it forward but has no way to take it off the taskbar, so on Windows the
//! native handle is used directly. Elsewhere hiding falls back to minimising, which
//! is why "minimize to tray on close" starts off on Linux.

use raw_window_handle::{HasWindowHandle, RawWindowHandle};

/// The window's native handle, where the platform has one Rillune can use.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Native(pub isize);

impl Native {
    pub fn of(window: &gpui::Window) -> Self {
        match HasWindowHandle::window_handle(window).map(|handle| handle.as_raw()) {
            Ok(RawWindowHandle::Win32(handle)) => Self(handle.hwnd.get()),
            _ => Self(0),
        }
    }
    /// Whether the window can really leave the taskbar, rather than only minimise.
    pub fn can_hide(&self) -> bool {
        cfg!(windows) && self.0 != 0
    }
    #[cfg(windows)]
    fn hwnd(&self) -> windows_sys::Win32::Foundation::HWND {
        self.0 as _
    }
    /// On screen and not minimised.
    pub fn shown(&self, window: &gpui::Window) -> bool {
        #[cfg(windows)]
        if self.0 != 0 {
            use windows_sys::Win32::UI::WindowsAndMessaging::{IsIconic, IsWindowVisible};
            // SAFETY: the handle belongs to a window this process owns, and both calls
            // only read its state.
            return unsafe { IsWindowVisible(self.hwnd()) != 0 && IsIconic(self.hwnd()) == 0 };
        }
        window.is_window_active()
    }
    pub fn hide(&self, window: &gpui::Window) {
        #[cfg(windows)]
        if self.0 != 0 {
            use windows_sys::Win32::UI::WindowsAndMessaging::{SW_HIDE, ShowWindow};
            // SAFETY: as above; hiding a window is undone by `show`.
            unsafe { ShowWindow(self.hwnd(), SW_HIDE) };
            return;
        }
        window.minimize_window();
    }
    pub fn show(&self, window: &gpui::Window) {
        #[cfg(windows)]
        if self.0 != 0 {
            use windows_sys::Win32::UI::WindowsAndMessaging::{
                IsIconic, SW_RESTORE, SW_SHOW, SetForegroundWindow, ShowWindow,
            };
            // SAFETY: as above.
            unsafe {
                let hwnd = self.hwnd();
                ShowWindow(hwnd, if IsIconic(hwnd) != 0 { SW_RESTORE } else { SW_SHOW });
                SetForegroundWindow(hwnd);
            }
        }
        window.activate_window();
    }
}
