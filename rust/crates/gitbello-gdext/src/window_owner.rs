//! Owner windows on Windows (`godot/ui/owned_window`): Windows keeps an owned
//! window above its owner. Godot sets the owner only of an exclusive window,
//! which also blocks its parent.

#[cfg(windows)]
pub use imp::{get, set};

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
    }

    const GWLP_HWNDPARENT: i32 = -8;
    const GW_OWNER: u32 = 4;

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
