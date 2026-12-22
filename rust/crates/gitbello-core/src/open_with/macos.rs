//! macOS: the type's default app and the others from Launch Services
//! (`LSCopyDefaultApplicationURLForURL`, `LSCopyApplicationURLsForURL`),
//! named as Finder names them (the localized name, else the bundle's),
//! with icons from AppKit (`NSWorkspace iconForFile:`) drawn into 16 and
//! 32 px bitmaps by Core Graphics; opened with `open -a`. CoreFoundation
//! and Objective-C by hand (`objc_msgSend`), as `windows.rs` does COM.

#![allow(unsafe_code)]

use std::ffi::{c_char, c_void, CStr, OsStr};
use std::fs;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::ptr;
use std::sync::atomic::{AtomicU64, Ordering};

use super::{
    bundle_display_name, icon_files, icon_key, write_atomically, App, AppIcon, Apps, OpenWithError,
    OtherApp, MAX_OTHERS,
};

type CFTypeRef = *const c_void;
type CFIndex = isize;
type Id = *mut c_void;
type Sel = *mut c_void;

#[repr(C)]
#[derive(Clone, Copy)]
struct CGPoint {
    x: f64,
    y: f64,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct CGSize {
    width: f64,
    height: f64,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct CGRect {
    origin: CGPoint,
    size: CGSize,
}

impl CGRect {
    fn square(side: f64) -> CGRect {
        CGRect {
            origin: CGPoint { x: 0.0, y: 0.0 },
            size: CGSize {
                width: side,
                height: side,
            },
        }
    }
}

const UTF8: u32 = 0x0800_0100;
const LS_ROLES_ALL: u32 = 0xFFFF_FFFF;
const IMAGE_ALPHA_PREMULTIPLIED_LAST: u32 = 1;
const BYTE_ORDER_32_BIG: u32 = 4 << 12;
const INTERPOLATION_HIGH: i32 = 3;

#[link(name = "CoreFoundation", kind = "framework")]
extern "C" {
    static kCFURLLocalizedNameKey: CFTypeRef;
    fn CFRelease(cf: CFTypeRef);
    fn CFGetTypeID(cf: CFTypeRef) -> usize;
    fn CFStringGetTypeID() -> usize;
    fn CFURLCreateFromFileSystemRepresentation(
        allocator: CFTypeRef,
        buffer: *const u8,
        len: CFIndex,
        is_directory: u8,
    ) -> CFTypeRef;
    fn CFURLGetFileSystemRepresentation(
        url: CFTypeRef,
        resolve_against_base: u8,
        buffer: *mut u8,
        max_len: CFIndex,
    ) -> u8;
    fn CFURLCopyResourcePropertyForKey(
        url: CFTypeRef,
        key: CFTypeRef,
        value: *mut CFTypeRef,
        error: *mut CFTypeRef,
    ) -> u8;
    fn CFArrayGetCount(array: CFTypeRef) -> CFIndex;
    fn CFArrayGetValueAtIndex(array: CFTypeRef, index: CFIndex) -> CFTypeRef;
    fn CFStringGetLength(string: CFTypeRef) -> CFIndex;
    fn CFStringGetMaximumSizeForEncoding(len: CFIndex, encoding: u32) -> CFIndex;
    fn CFStringGetCString(
        string: CFTypeRef,
        buffer: *mut c_char,
        size: CFIndex,
        encoding: u32,
    ) -> u8;
    fn CFStringCreateWithBytes(
        allocator: CFTypeRef,
        bytes: *const u8,
        len: CFIndex,
        encoding: u32,
        is_external: u8,
    ) -> CFTypeRef;
    fn CFBundleCreate(allocator: CFTypeRef, url: CFTypeRef) -> CFTypeRef;
    fn CFBundleGetIdentifier(bundle: CFTypeRef) -> CFTypeRef;
    fn CFBundleGetValueForInfoDictionaryKey(bundle: CFTypeRef, key: CFTypeRef) -> CFTypeRef;
}

#[link(name = "CoreServices", kind = "framework")]
extern "C" {
    fn LSCopyDefaultApplicationURLForURL(
        url: CFTypeRef,
        roles: u32,
        error: *mut CFTypeRef,
    ) -> CFTypeRef;
    fn LSCopyApplicationURLsForURL(url: CFTypeRef, roles: u32) -> CFTypeRef;
}

#[link(name = "CoreGraphics", kind = "framework")]
extern "C" {
    fn CGColorSpaceCreateDeviceRGB() -> CFTypeRef;
    fn CGColorSpaceRelease(space: CFTypeRef);
    fn CGBitmapContextCreate(
        data: *mut c_void,
        width: usize,
        height: usize,
        bits_per_component: usize,
        bytes_per_row: usize,
        space: CFTypeRef,
        bitmap_info: u32,
    ) -> CFTypeRef;
    fn CGContextSetInterpolationQuality(context: CFTypeRef, quality: i32);
    fn CGContextDrawImage(context: CFTypeRef, rect: CGRect, image: CFTypeRef);
    fn CGContextRelease(context: CFTypeRef);
}

// NSWorkspace lives in AppKit; nothing is called from it by name.
#[link(name = "AppKit", kind = "framework")]
extern "C" {}

#[link(name = "objc")]
extern "C" {
    fn objc_getClass(name: *const c_char) -> Id;
    fn sel_registerName(name: *const c_char) -> Sel;
    fn objc_msgSend();
    fn objc_autoreleasePoolPush() -> *mut c_void;
    fn objc_autoreleasePoolPop(pool: *mut c_void);
}

/// Sends `$sel` to `$obj` with the typed arguments, through
/// `objc_msgSend` cast to the method's exact signature (what arm64
/// needs). No method used here returns a struct.
macro_rules! msg {
    ($obj:expr, $sel:expr $(, $ty:ty = $arg:expr)* => $ret:ty) => {{
        let send = std::mem::transmute::<
            unsafe extern "C" fn(),
            unsafe extern "C" fn(Id, Sel $(, $ty)*) -> $ret,
        >(objc_msgSend);
        send($obj, sel_registerName($sel.as_ptr()) $(, $arg)*)
    }};
}

/// A Core Foundation object we own, released on drop.
struct Owned(CFTypeRef);

impl Owned {
    fn new(object: CFTypeRef) -> Option<Owned> {
        // Not `then_some`: it would build an `Owned(NULL)` and drop it,
        // and CFRelease(NULL) crashes.
        if object.is_null() {
            None
        } else {
            Some(Owned(object))
        }
    }
}

impl Drop for Owned {
    fn drop(&mut self) {
        // SAFETY: we hold one reference to a live CF object.
        unsafe { CFRelease(self.0) }
    }
}

/// An autorelease pool around a lookup (AppKit returns autoreleased
/// objects, and a worker thread has no pool of its own).
struct Pool(*mut c_void);

impl Pool {
    fn push() -> Pool {
        // SAFETY: pushes a pool on this thread; popped on drop, in order.
        Pool(unsafe { objc_autoreleasePoolPush() })
    }
}

impl Drop for Pool {
    fn drop(&mut self) {
        // SAFETY: the pool this thread pushed last.
        unsafe { objc_autoreleasePoolPop(self.0) }
    }
}

fn file_url(path: &Path, is_directory: bool) -> Option<Owned> {
    let bytes = path.as_os_str().as_bytes();
    // SAFETY: `bytes` is valid for its length; CF copies it.
    Owned::new(unsafe {
        CFURLCreateFromFileSystemRepresentation(
            ptr::null(),
            bytes.as_ptr(),
            bytes.len() as CFIndex,
            u8::from(is_directory),
        )
    })
}

fn url_path(url: CFTypeRef) -> Option<PathBuf> {
    let mut buffer = vec![0u8; 4096];
    // SAFETY: CF writes a NUL-terminated path of at most `buffer.len()` bytes.
    let ok = unsafe {
        CFURLGetFileSystemRepresentation(url, 1, buffer.as_mut_ptr(), buffer.len() as CFIndex)
    };
    if ok == 0 {
        return None;
    }
    let path = CStr::from_bytes_until_nul(&buffer).ok()?;
    Some(PathBuf::from(OsStr::from_bytes(path.to_bytes())))
}

/// A CFString's text; `None` for null or another type.
fn string(value: CFTypeRef) -> Option<String> {
    // SAFETY: `value` is null or a live CF object; the buffer is sized
    // for the string in UTF-8 plus its NUL.
    unsafe {
        if value.is_null() || CFGetTypeID(value) != CFStringGetTypeID() {
            return None;
        }
        let size = CFStringGetMaximumSizeForEncoding(CFStringGetLength(value), UTF8) + 1;
        let mut buffer = vec![0u8; usize::try_from(size).ok()?];
        if CFStringGetCString(value, buffer.as_mut_ptr().cast(), size, UTF8) == 0 {
            return None;
        }
        let text = CStr::from_bytes_until_nul(&buffer).ok()?;
        Some(text.to_string_lossy().into_owned())
    }
}

fn cf_string(text: &str) -> Option<Owned> {
    // SAFETY: `text` is valid UTF-8 for its length; CF copies it.
    Owned::new(unsafe {
        CFStringCreateWithBytes(ptr::null(), text.as_ptr(), text.len() as CFIndex, UTF8, 0)
    })
}

/// A file Launch Services can be asked about: `path` itself when it
/// exists, else an empty scratch file of the same name in a folder of its
/// own (removed after the lookup), so commit versions and deleted files
/// get their type's apps.
struct Probe {
    path: PathBuf,
    scratch: Option<PathBuf>,
}

impl Probe {
    fn new(path: &Path) -> Option<Probe> {
        if path.exists() {
            return Some(Probe {
                path: path.to_owned(),
                scratch: None,
            });
        }
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let dir = std::env::temp_dir().join(format!(
            "gitbello-open-with-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir_all(&dir).ok()?;
        let file = dir.join(path.file_name()?);
        let probe = Probe {
            path: file,
            scratch: Some(dir),
        };
        fs::write(&probe.path, b"").ok()?;
        Some(probe)
    }
}

impl Drop for Probe {
    fn drop(&mut self) {
        if let Some(dir) = &self.scratch {
            let _ = fs::remove_dir_all(dir);
        }
    }
}

/// An app bundle Launch Services lists.
struct Bundle {
    path: PathBuf,
    identifier: Option<String>,
    name: String,
}

fn bundle(path: PathBuf) -> Bundle {
    let url = file_url(&path, true);
    let localized = url.as_ref().and_then(|url| {
        let mut value: CFTypeRef = ptr::null();
        // SAFETY: on success `value` holds a reference we own.
        let ok = unsafe {
            CFURLCopyResourcePropertyForKey(
                url.0,
                kCFURLLocalizedNameKey,
                &mut value,
                ptr::null_mut(),
            )
        };
        let value = Owned::new(value)?;
        (ok != 0).then(|| string(value.0)).flatten()
    });
    // SAFETY: CFBundleCreate returns a reference we own; the identifier
    // and the info values belong to the bundle, read while it lives.
    let (identifier, display, short) = unsafe {
        match url
            .as_ref()
            .and_then(|url| Owned::new(CFBundleCreate(ptr::null(), url.0)))
        {
            Some(found) => {
                let value = |key: &str| {
                    let key = cf_string(key)?;
                    string(CFBundleGetValueForInfoDictionaryKey(found.0, key.0))
                };
                (
                    string(CFBundleGetIdentifier(found.0)),
                    value("CFBundleDisplayName"),
                    value("CFBundleName"),
                )
            }
            None => (None, None, None),
        }
    };
    let name = bundle_display_name(
        [localized.as_deref(), display.as_deref(), short.as_deref()],
        &path,
    );
    Bundle {
        path,
        identifier,
        name,
    }
}

/// Whether `path` lies inside another app's bundle (a helper app).
fn inside_another_app(path: &Path) -> bool {
    path.ancestors().skip(1).any(|dir| {
        dir.extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("app"))
    })
}

pub fn apps_for(path: &Path, icon_dir: Option<&Path>) -> Apps {
    let Some(probe) = Probe::new(path) else {
        return Apps::default();
    };
    let Some(url) = file_url(&probe.path, false) else {
        return Apps::default();
    };
    let _pool = Pool::push();
    // SAFETY: both calls return a reference we own, or null.
    let default = Owned::new(unsafe {
        LSCopyDefaultApplicationURLForURL(url.0, LS_ROLES_ALL, ptr::null_mut())
    })
    .and_then(|app| url_path(app.0))
    .map(bundle);
    let listed = Owned::new(unsafe { LSCopyApplicationURLsForURL(url.0, LS_ROLES_ALL) });
    let mut paths = Vec::new();
    if let Some(array) = &listed {
        // SAFETY: an array of CFURLs owned by `array`.
        let count = unsafe { CFArrayGetCount(array.0) };
        for i in 0..count {
            if let Some(app) = url_path(unsafe { CFArrayGetValueAtIndex(array.0, i) }) {
                paths.push(app);
            }
        }
    }
    drop(probe);

    let mut seen_paths: Vec<PathBuf> = default.iter().map(|d| d.path.clone()).collect();
    let mut seen_ids: Vec<String> = default
        .iter()
        .filter_map(|d| d.identifier.clone())
        .collect();
    let mut others = Vec::new();
    for app in paths {
        if others.len() == MAX_OTHERS {
            break;
        }
        if seen_paths.contains(&app) || inside_another_app(&app) {
            continue;
        }
        seen_paths.push(app.clone());
        let found = bundle(app);
        if let Some(id) = &found.identifier {
            if seen_ids.contains(id) {
                continue;
            }
            seen_ids.push(id.clone());
        }
        others.push(found);
    }
    let app = |found: Bundle| {
        let id = found.path.to_string_lossy().into_owned();
        App {
            icon: icon_dir.and_then(|dir| icon(dir, &id, &found.path)),
            id,
            name: found.name,
        }
    };
    Apps {
        default: default.map(app),
        others: others.into_iter().map(app).collect(),
    }
}

/// The app's icon as 16 and 32 px PNGs in `dir`, written once per app
/// version (its `Info.plist`'s modification time).
fn icon(dir: &Path, id: &str, app: &Path) -> Option<AppIcon> {
    let modified = fs::metadata(app.join("Contents/Info.plist"))
        .or_else(|_| fs::metadata(app))
        .and_then(|m| m.modified())
        .ok();
    let key = icon_key(id, "NSWorkspace iconForFile:", modified);
    let files = icon_files(dir, &key);
    if files.px16.is_file() && files.px32.is_file() {
        return Some(files);
    }
    let px16 = icon_png(app, 16)?;
    let px32 = icon_png(app, 32)?;
    fs::create_dir_all(dir).ok()?;
    write_atomically(&files.px16, &px16).ok()?;
    write_atomically(&files.px32, &px32).ok()?;
    Some(files)
}

/// `NSWorkspace`'s icon for `app` drawn into a `size` px square, as PNG.
fn icon_png(app: &Path, size: u32) -> Option<Vec<u8>> {
    let side = size as usize;
    let path = cf_string(&app.to_string_lossy())?;
    let mut pixels = vec![0u8; side * side * 4];
    // SAFETY: messages to live AppKit objects with the documented
    // signatures (a CFString is an NSString); the image is autoreleased
    // into the caller's pool. The bitmap context draws into `pixels`,
    // which outlives it.
    unsafe {
        let workspace = msg!(objc_getClass(c"NSWorkspace".as_ptr()), c"sharedWorkspace" => Id);
        if workspace.is_null() {
            return None;
        }
        let image = msg!(workspace, c"iconForFile:", Id = path.0.cast_mut() => Id);
        if image.is_null() {
            return None;
        }
        let mut proposed = CGRect::square(f64::from(size));
        let cg_image = msg!(
            image,
            c"CGImageForProposedRect:context:hints:",
            *mut CGRect = &mut proposed,
            Id = ptr::null_mut(),
            Id = ptr::null_mut()
            => CFTypeRef
        );
        if cg_image.is_null() {
            return None;
        }
        let space = CGColorSpaceCreateDeviceRGB();
        let context = CGBitmapContextCreate(
            pixels.as_mut_ptr().cast(),
            side,
            side,
            8,
            side * 4,
            space,
            IMAGE_ALPHA_PREMULTIPLIED_LAST | BYTE_ORDER_32_BIG,
        );
        CGColorSpaceRelease(space);
        if context.is_null() {
            return None;
        }
        CGContextSetInterpolationQuality(context, INTERPOLATION_HIGH);
        CGContextDrawImage(context, CGRect::square(f64::from(size)), cg_image);
        CGContextRelease(context);
    }
    // Rows are top first; undo the premultiplied alpha.
    Some(crate::png::rgba(size, size, |x, y| {
        let at = (y as usize * side + x as usize) * 4;
        let [r, g, b, a] = [pixels[at], pixels[at + 1], pixels[at + 2], pixels[at + 3]];
        let straight = |c: u8| match a {
            0 => 0,
            255 => c,
            _ => ((u32::from(c) * 255 + u32::from(a) / 2) / u32::from(a)).min(255) as u8,
        };
        [straight(r), straight(g), straight(b), a]
    }))
}

pub fn open_with(path: &Path, app_id: &str) -> Result<(), OpenWithError> {
    let app = Path::new(app_id);
    if !app.is_dir() {
        return Err(OpenWithError::NotFound(app_id.to_owned()));
    }
    open_in(app, path)
}

pub fn other_app() -> OtherApp {
    OtherApp::PickApp {
        start_dir: PathBuf::from("/Applications"),
    }
}

pub fn open_with_other(_path: &Path, _parent_window: i64) -> Result<(), OpenWithError> {
    Err(OpenWithError::Unsupported)
}

/// Opens `path` with a picked `.app`; not remembered, as in Finder.
pub fn open_with_picked(path: &Path, app: &Path) -> Result<(), OpenWithError> {
    let is_app = app.is_dir()
        && app
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("app"));
    if !is_app {
        return Err(OpenWithError::Io(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            format!("`{}` is not an app", app.display()),
        )));
    }
    open_in(app, path)
}

/// `open -a <app> <path>`: Launch Services opens it (or brings the app
/// forward with it) and `open` returns.
fn open_in(app: &Path, path: &Path) -> Result<(), OpenWithError> {
    let status = Command::new("/usr/bin/open")
        .arg("-a")
        .arg(app)
        .arg(path)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()?;
    if status.success() {
        Ok(())
    } else {
        Err(OpenWithError::Os {
            call: "open -a",
            code: status.code().unwrap_or(-1) as u32,
        })
    }
}
