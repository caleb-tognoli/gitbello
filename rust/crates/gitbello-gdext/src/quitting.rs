//! Quitting at once on Windows: the app's windows go before the rest of the
//! shutdown, and the library stays loaded for threads slow to stop.

#[cfg(windows)]
pub use imp::{hide_windows, keep_loaded};

/// Only on Windows: Godot cannot hide its main window, and has no call for it
/// elsewhere.
#[cfg(not(windows))]
pub fn hide_windows() {}

/// Only needed on Windows: glibc and macOS never unload a library whose
/// threads have thread-locals to destroy, as every Rust thread has.
#[cfg(not(windows))]
pub fn keep_loaded() {}

#[cfg(windows)]
#[allow(unsafe_code)]
mod imp {
    use std::ffi::c_void;
    use std::ptr;

    type Hwnd = *mut c_void;
    type EnumProc = unsafe extern "system" fn(hwnd: Hwnd, param: isize) -> i32;

    #[link(name = "user32")]
    extern "system" {
        fn EnumThreadWindows(thread: u32, callback: EnumProc, param: isize) -> i32;
        fn IsWindowVisible(hwnd: Hwnd) -> i32;
        fn ShowWindow(hwnd: Hwnd, command: i32) -> i32;
    }

    #[link(name = "kernel32")]
    extern "system" {
        fn GetCurrentThreadId() -> u32;
        fn GetModuleHandleExW(flags: u32, address: *const c_void, module: *mut *mut c_void) -> i32;
    }

    const SW_HIDE: i32 = 0;
    const GET_MODULE_HANDLE_EX_FLAG_PIN: u32 = 0x1;
    const GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS: u32 = 0x4;

    /// Hides every window of the calling (main) thread, dialogs included.
    pub fn hide_windows() {
        // Collected first: hiding one can run code that closes another.
        let mut windows: Vec<Hwnd> = Vec::new();
        // SAFETY: the callback runs only during this call, on this thread,
        // and `param` is the vector above; ShowWindow accepts any handle.
        unsafe {
            EnumThreadWindows(GetCurrentThreadId(), collect, &raw mut windows as isize);
            for hwnd in windows {
                ShowWindow(hwnd, SW_HIDE);
            }
        }
    }

    unsafe extern "system" fn collect(hwnd: Hwnd, param: isize) -> i32 {
        if IsWindowVisible(hwnd) != 0 {
            (*(param as *mut Vec<Hwnd>)).push(hwnd);
        }
        1
    }

    /// Keeps this library loaded until the process ends, so a thread still
    /// running its code when Godot unloads it does not crash.
    pub fn keep_loaded() {
        let mut module: *mut c_void = ptr::null_mut();
        // SAFETY: the address is this function's own, inside this library,
        // and `module` outlives the call.
        unsafe {
            GetModuleHandleExW(
                GET_MODULE_HANDLE_EX_FLAG_PIN | GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS,
                keep_loaded as *const c_void,
                &mut module,
            );
        }
    }
}
