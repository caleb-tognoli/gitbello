//! gitbello's title row as the window's title bar on Windows (UX.md, Title row).
//!
//! The window stays a normal Windows window (caption, sizing border, minimize
//! and maximize boxes), so Windows keeps snapping it, moving it with Win+arrows,
//! maximizing it to the work area and drawing its outline, rounded corners and
//! shadow. A subclassed window procedure only moves the line between the frame
//! and the client area: `WM_NCCALCSIZE` gives the client the caption's rows
//! (the left, right and bottom sizing borders stay, invisible outside the
//! window), and `WM_NCHITTEST` makes a thin band along the top a sizing border
//! and the title row's drag area (`set_caption`) the caption, so dragging,
//! double-clicking and right-clicking it behave as a title bar's do. The
//! empty space after the tabs is a second caption, dragged and double-clicked
//! the same, but a right-click there goes to the client as a plain click
//! (gitbello's own menu) instead of opening the system menu.
//!
//! Godot's own window procedure handles everything else. One window at a time
//! (the app's main window).

#[cfg(windows)]
pub use imp::{active, enable, set_caption};

#[cfg(not(windows))]
pub fn enable(_hwnd: isize, _on: bool) -> bool {
    false
}

#[cfg(not(windows))]
pub fn set_caption(_hwnd: isize, _drag: [i32; 4], _tabs: [i32; 4]) {}

#[cfg(not(windows))]
pub fn active(_hwnd: isize) -> bool {
    false
}

#[cfg(windows)]
#[allow(unsafe_code)]
mod imp {
    use gitbello_core::window_caption::{caption_at, Caption};
    use std::ffi::c_void;
    use std::sync::Mutex;

    type Hwnd = *mut c_void;
    type WndProc = unsafe extern "system" fn(Hwnd, u32, usize, isize) -> isize;

    #[repr(C)]
    #[derive(Clone, Copy, Default)]
    struct Rect {
        left: i32,
        top: i32,
        right: i32,
        bottom: i32,
    }

    #[repr(C)]
    struct Point {
        x: i32,
        y: i32,
    }

    #[link(name = "user32")]
    extern "system" {
        fn SetWindowLongPtrW(hwnd: Hwnd, index: i32, value: isize) -> isize;
        fn CallWindowProcW(
            prev: isize,
            hwnd: Hwnd,
            msg: u32,
            wparam: usize,
            lparam: isize,
        ) -> isize;
        fn DefWindowProcW(hwnd: Hwnd, msg: u32, wparam: usize, lparam: isize) -> isize;
        fn SetWindowPos(
            hwnd: Hwnd,
            after: Hwnd,
            x: i32,
            y: i32,
            cx: i32,
            cy: i32,
            flags: u32,
        ) -> i32;
        fn ScreenToClient(hwnd: Hwnd, point: *mut Point) -> i32;
        fn GetClientRect(hwnd: Hwnd, rect: *mut Rect) -> i32;
        fn IsZoomed(hwnd: Hwnd) -> i32;
        fn IsWindow(hwnd: Hwnd) -> i32;
        fn GetDpiForWindow(hwnd: Hwnd) -> u32;
        fn GetSystemMetricsForDpi(index: i32, dpi: u32) -> i32;
    }

    const GWLP_WNDPROC: i32 = -4;
    const WM_NCCALCSIZE: u32 = 0x0083;
    const WM_NCHITTEST: u32 = 0x0084;
    const WM_NCDESTROY: u32 = 0x0082;
    const WM_NCRBUTTONDOWN: u32 = 0x00A4;
    const WM_NCRBUTTONUP: u32 = 0x00A5;
    const WM_RBUTTONDOWN: u32 = 0x0204;
    const WM_RBUTTONUP: u32 = 0x0205;
    const MK_RBUTTON: usize = 0x0002;
    const HTCLIENT: isize = 1;
    const HTCAPTION: isize = 2;
    const HTTOP: isize = 12;
    const HTTOPLEFT: isize = 13;
    const HTTOPRIGHT: isize = 14;
    const SWP_NOSIZE: u32 = 0x0001;
    const SWP_NOMOVE: u32 = 0x0002;
    const SWP_NOZORDER: u32 = 0x0004;
    const SWP_NOACTIVATE: u32 = 0x0010;
    const SWP_FRAMECHANGED: u32 = 0x0020;
    const SM_CXSIZEFRAME: i32 = 32;
    const SM_CYSIZEFRAME: i32 = 33;
    const SM_CXPADDEDBORDER: i32 = 92;

    struct Frame {
        hwnd: isize,
        previous: isize,
        /// The drag area in client pixels: left, top, right, bottom.
        caption: Rect,
        /// The empty space after the tabs, the same way.
        tabs: Rect,
    }

    static FRAME: Mutex<Option<Frame>> = Mutex::new(None);

    /// Hooks (`on`) or releases the frame of `hwnd`; whether it is hooked after.
    pub fn enable(hwnd: isize, on: bool) -> bool {
        let Ok(mut frame) = FRAME.lock() else {
            return false;
        };
        let window = hwnd as Hwnd;
        // SAFETY: `hwnd` is checked to be a window; the procedure swapped in
        // forwards every message it does not answer to the one it replaced,
        // and the old one is put back before the state is dropped.
        unsafe {
            if hwnd == 0 || IsWindow(window) == 0 {
                return false;
            }
            match (on, frame.as_ref()) {
                (true, Some(current)) if current.hwnd == hwnd => return true,
                (true, _) => {
                    if let Some(old) = frame.take() {
                        release(&old);
                    }
                    let previous = SetWindowLongPtrW(
                        window,
                        GWLP_WNDPROC,
                        procedure as WndProc as usize as isize,
                    );
                    if previous == 0 {
                        return false;
                    }
                    *frame = Some(Frame {
                        hwnd,
                        previous,
                        caption: Rect::default(),
                        tabs: Rect::default(),
                    });
                }
                (false, Some(current)) if current.hwnd == hwnd => {
                    if let Some(old) = frame.take() {
                        release(&old);
                    }
                }
                (false, _) => return false,
            }
        }
        drop(frame);
        // SAFETY: a window checked above; recomputes its frame with the
        // procedure now in place (its size and place stay).
        unsafe {
            SetWindowPos(
                window,
                std::ptr::null_mut(),
                0,
                0,
                0,
                0,
                SWP_NOSIZE | SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED,
            );
        }
        on
    }

    /// Sets the hooked window's drag area and the empty space after its
    /// tabs, in client pixels (left, top, right, bottom).
    pub fn set_caption(hwnd: isize, drag: [i32; 4], tabs: [i32; 4]) {
        let rect = |r: [i32; 4]| Rect {
            left: r[0],
            top: r[1],
            right: r[2],
            bottom: r[3],
        };
        if let Ok(mut frame) = FRAME.lock() {
            if let Some(frame) = frame.as_mut().filter(|frame| frame.hwnd == hwnd) {
                frame.caption = rect(drag);
                frame.tabs = rect(tabs);
            }
        }
    }

    fn corners(rect: Rect) -> [i32; 4] {
        [rect.left, rect.top, rect.right, rect.bottom]
    }

    /// The client point of a message's screen position (`lparam`).
    unsafe fn client_point(hwnd: Hwnd, lparam: isize) -> Point {
        let mut point = Point {
            x: (lparam & 0xffff) as i16 as i32,
            y: ((lparam >> 16) & 0xffff) as i16 as i32,
        };
        ScreenToClient(hwnd, &mut point);
        point
    }

    /// Whether `hwnd`'s frame is hooked.
    pub fn active(hwnd: isize) -> bool {
        FRAME
            .lock()
            .map(|frame| frame.as_ref().is_some_and(|frame| frame.hwnd == hwnd))
            .unwrap_or(false)
    }

    /// Puts the replaced procedure back.
    unsafe fn release(frame: &Frame) {
        let window = frame.hwnd as Hwnd;
        if IsWindow(window) != 0 {
            SetWindowLongPtrW(window, GWLP_WNDPROC, frame.previous);
        }
    }

    /// The sizing border's thickness at the window's DPI (what Windows hangs
    /// off the screen's edges when it maximizes a window).
    unsafe fn border(hwnd: Hwnd, vertical: bool) -> i32 {
        let dpi = GetDpiForWindow(hwnd).max(96);
        let frame = GetSystemMetricsForDpi(
            if vertical {
                SM_CYSIZEFRAME
            } else {
                SM_CXSIZEFRAME
            },
            dpi,
        );
        frame + GetSystemMetricsForDpi(SM_CXPADDEDBORDER, dpi)
    }

    unsafe extern "system" fn procedure(
        hwnd: Hwnd,
        msg: u32,
        wparam: usize,
        lparam: isize,
    ) -> isize {
        let (previous, caption, tabs) = match FRAME.lock() {
            Ok(frame) => match frame.as_ref().filter(|frame| frame.hwnd == hwnd as isize) {
                Some(frame) => (frame.previous, frame.caption, frame.tabs),
                None => return DefWindowProcW(hwnd, msg, wparam, lparam),
            },
            Err(_) => return DefWindowProcW(hwnd, msg, wparam, lparam),
        };
        match msg {
            WM_NCCALCSIZE if lparam != 0 => {
                // The first rectangle (of NCCALCSIZE_PARAMS, or the lone RECT)
                // is the window's; Windows makes it the client's.
                let rect = lparam as *mut Rect;
                let top = (*rect).top;
                let result = DefWindowProcW(hwnd, msg, wparam, lparam);
                // No caption: the client starts at the window's top, below
                // the border Windows hangs off the screen when maximized.
                (*rect).top = if IsZoomed(hwnd) != 0 {
                    top + border(hwnd, true)
                } else {
                    top
                };
                result
            }
            WM_NCHITTEST => {
                let hit = CallWindowProcW(previous, hwnd, msg, wparam, lparam);
                if hit != HTCLIENT {
                    return hit;
                }
                let point = client_point(hwnd, lparam);
                if IsZoomed(hwnd) == 0 {
                    // The top sizing border, inside the client (the other
                    // three are Windows' own, outside it).
                    let dpi = GetDpiForWindow(hwnd).max(96);
                    let band = GetSystemMetricsForDpi(SM_CYSIZEFRAME, dpi);
                    if point.y < band {
                        let mut client = Rect::default();
                        GetClientRect(hwnd, &mut client);
                        let corner = border(hwnd, false) * 2;
                        return if point.x < corner {
                            HTTOPLEFT
                        } else if point.x >= client.right - corner {
                            HTTOPRIGHT
                        } else {
                            HTTOP
                        };
                    }
                }
                match caption_at(point.x, point.y, corners(caption), corners(tabs)) {
                    Caption::None => HTCLIENT,
                    Caption::Drag | Caption::Tabs => HTCAPTION,
                }
            }
            // A right-click in the tab row's caption goes to the client as a
            // plain one (gitbello's menu there), not to the system menu.
            WM_NCRBUTTONDOWN | WM_NCRBUTTONUP if wparam as isize == HTCAPTION => {
                let point = client_point(hwnd, lparam);
                if caption_at(point.x, point.y, corners(caption), corners(tabs)) != Caption::Tabs {
                    return CallWindowProcW(previous, hwnd, msg, wparam, lparam);
                }
                let (client_msg, keys) = if msg == WM_NCRBUTTONDOWN {
                    (WM_RBUTTONDOWN, MK_RBUTTON)
                } else {
                    (WM_RBUTTONUP, 0)
                };
                let position = ((point.y as u16 as isize) << 16) | (point.x as u16 as isize);
                CallWindowProcW(previous, hwnd, client_msg, keys, position);
                0
            }
            WM_NCDESTROY => {
                if let Ok(mut frame) = FRAME.lock() {
                    frame.take();
                }
                SetWindowLongPtrW(hwnd, GWLP_WNDPROC, previous);
                CallWindowProcW(previous, hwnd, msg, wparam, lparam)
            }
            _ => CallWindowProcW(previous, hwnd, msg, wparam, lparam),
        }
    }
}
