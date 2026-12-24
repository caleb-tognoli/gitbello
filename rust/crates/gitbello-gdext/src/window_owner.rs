//! The app's window on Windows: coming to the front for a later launch
//! (docs/COMMAND.md), and owner windows (`godot/ui/owned_window`): Windows keeps an owned
//! window above its owner. Godot sets the owner only of an exclusive window,
//! which also blocks its parent.

#[cfg(windows)]
pub use imp::{come_forward, get, set};

#[cfg(not(windows))]
pub fn come_forward(_hwnd: isize) -> bool {
    false
}

#[cfg(not(windows))]
pub fn set(_hwnd: isize, _owner: isize) -> bool {
    false
}

#[cfg(not(windows))]
pub fn get(_hwnd: isize) -> isize {
    0
}

#[cfg(windows)]
#[allow(unsafe_code)]
mod imp {
    use std::ffi::c_void;

    type Hwnd = *mut c_void;

    #[link(name = "user32")]
    extern "system" {
        fn SetWindowLongPtrW(hwnd: Hwnd, index: i32, value: isize) -> isize;
        fn GetWindow(hwnd: Hwnd, command: u32) -> Hwnd;
        fn IsWindow(hwnd: Hwnd) -> i32;
        fn IsIconic(hwnd: Hwnd) -> i32;
        fn ShowWindow(hwnd: Hwnd, command: i32) -> i32;
        fn SetForegroundWindow(hwnd: Hwnd) -> i32;
    }

    const GWLP_HWNDPARENT: i32 = -8;
    const GW_OWNER: u32 = 4;
    const SW_RESTORE: i32 = 9;

    /// Brings `hwnd` to the front, out of the taskbar as it was (maximized
    /// too). Without the right to, Windows flashes its taskbar button.
    pub fn come_forward(hwnd: isize) -> bool {
        // SAFETY: all of them accept any handle and fail for a bad one.
        unsafe {
            if IsWindow(hwnd as Hwnd) == 0 {
                return false;
            }
            if IsIconic(hwnd as Hwnd) != 0 {
                ShowWindow(hwnd as Hwnd, SW_RESTORE);
            }
            SetForegroundWindow(hwnd as Hwnd);
        }
        true
    }

    /// Makes `owner` the owner of `hwnd`; whether it is after.
    pub fn set(hwnd: isize, owner: isize) -> bool {
        if hwnd == 0 || owner == 0 || hwnd == owner {
            return false;
        }
        // SAFETY: both handles are checked to be windows; for a top-level
        // window this index sets its owner and touches no memory of ours.
        unsafe {
            if IsWindow(hwnd as Hwnd) == 0 || IsWindow(owner as Hwnd) == 0 {
                return false;
            }
            SetWindowLongPtrW(hwnd as Hwnd, GWLP_HWNDPARENT, owner);
        }
        get(hwnd) == owner
    }

    /// The owner of `hwnd`, 0 without one.
    pub fn get(hwnd: isize) -> isize {
        // SAFETY: GetWindow accepts any handle and returns null for a bad one.
        unsafe { GetWindow(hwnd as Hwnd, GW_OWNER) as isize }
    }
}
