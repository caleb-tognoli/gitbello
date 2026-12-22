//! Windows: the type's default from `IQueryAssociations` (what
//! `AssocQueryStringW` asks), the recommended handlers from
//! `SHAssocEnumHandlers` (`IAssocHandler`: name, UI name, icon, `Invoke`),
//! Other app… through `SHOpenWithDialog`, and icons from
//! `SHDefExtractIconW` or a packaged app's logo (`SHLoadIndirectString`)
//! turned into pixels by WIC. COM by hand, as `metered.rs` does.
//!
//! Only ole32, shell32, user32 and kernel32 are linked (their import
//! libraries ship with both Windows toolchains); `SHLoadIndirectString`
//! lives in shlwapi, which windows-gnu has no import library for, so it is
//! looked up at run time.

#![allow(unsafe_code)]

use std::ffi::{c_void, OsStr};
use std::os::windows::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::ptr;
use std::sync::OnceLock;

use super::{
    icon_files, icon_key, split_default, split_icon_location, write_atomically, App, AppIcon, Apps,
    DefaultInfo, Handler, OpenWithError, OtherApp,
};

#[repr(C)]
#[derive(Clone, Copy)]
struct Guid {
    data1: u32,
    data2: u16,
    data3: u16,
    data4: [u8; 8],
}

const fn guid(data1: u32, data2: u16, data3: u16, data4: [u8; 8]) -> Guid {
    Guid {
        data1,
        data2,
        data3,
        data4,
    }
}

// a07034fd-6caa-4954-ac3f-97a27216f98a
const CLSID_QUERY_ASSOCIATIONS: Guid = guid(
    0xa070_34fd,
    0x6caa,
    0x4954,
    [0xac, 0x3f, 0x97, 0xa2, 0x72, 0x16, 0xf9, 0x8a],
);
// c46ca590-3c3f-11d2-bee6-0000f805ca57
const IID_IQUERY_ASSOCIATIONS: Guid = guid(
    0xc46c_a590,
    0x3c3f,
    0x11d2,
    [0xbe, 0xe6, 0x00, 0x00, 0xf8, 0x05, 0xca, 0x57],
);
// 43826d1e-e718-42ee-bc55-a1e261c37bfe
const IID_ISHELL_ITEM: Guid = guid(
    0x4382_6d1e,
    0xe718,
    0x42ee,
    [0xbc, 0x55, 0xa1, 0xe2, 0x61, 0xc3, 0x7b, 0xfe],
);
// b8c0bd9f-ed24-455c-83e6-d5390c4fe8c4
const BHID_DATA_OBJECT: Guid = guid(
    0xb8c0_bd9f,
    0xed24,
    0x455c,
    [0x83, 0xe6, 0xd5, 0x39, 0x0c, 0x4f, 0xe8, 0xc4],
);
// 0000010e-0000-0000-c000-000000000046
const IID_IDATA_OBJECT: Guid = guid(0x0000_010e, 0, 0, [0xc0, 0, 0, 0, 0, 0, 0, 0x46]);
// cacaf262-9370-4615-a13b-9f5539da4c0a
const CLSID_WIC_IMAGING_FACTORY: Guid = guid(
    0xcaca_f262,
    0x9370,
    0x4615,
    [0xa1, 0x3b, 0x9f, 0x55, 0x39, 0xda, 0x4c, 0x0a],
);
// ec5ec8a9-c395-4314-9c77-54d7a935ff70
const IID_IWIC_IMAGING_FACTORY: Guid = guid(
    0xec5e_c8a9,
    0xc395,
    0x4314,
    [0x9c, 0x77, 0x54, 0xd7, 0xa9, 0x35, 0xff, 0x70],
);
// 6fddc324-4e03-4bfe-b185-3d77768dc90f / …910
const PIXEL_BGRA: Guid = guid(
    0x6fdd_c324,
    0x4e03,
    0x4bfe,
    [0xb1, 0x85, 0x3d, 0x77, 0x76, 0x8d, 0xc9, 0x0f],
);
const PIXEL_PBGRA: Guid = guid(
    0x6fdd_c324,
    0x4e03,
    0x4bfe,
    [0xb1, 0x85, 0x3d, 0x77, 0x76, 0x8d, 0xc9, 0x10],
);

const COINIT_APARTMENTTHREADED: u32 = 0x2;
const COINIT_DISABLE_OLE1DDE: u32 = 0x4;
const CLSCTX_INPROC_SERVER: u32 = 0x1;
const RPC_E_CHANGED_MODE: i32 = 0x8001_0106_u32 as i32;
const ERROR_CANCELLED_HRESULT: i32 = 0x8007_04c7_u32 as i32;
const ASSOC_FILTER_RECOMMENDED: i32 = 0x1;
const ASSOCF_INIT_IGNOREUNKNOWN: u32 = 0x400;
const ASSOCSTR_EXECUTABLE: u32 = 2;
const ASSOCSTR_FRIENDLYAPPNAME: u32 = 4;
const OAIF_ALLOW_REGISTRATION: u32 = 0x1;
const OAIF_REGISTER_EXT: u32 = 0x2;
const OAIF_EXEC: u32 = 0x4;
const GENERIC_READ: u32 = 0x8000_0000;
const WIC_DECODE_METADATA_CACHE_ON_DEMAND: u32 = 0;
const WIC_INTERPOLATION_FANT: u32 = 3;
const SW_SHOWNORMAL: i32 = 1;

#[repr(C)]
struct OpenAsInfo {
    file: *const u16,
    class: *const u16,
    flags: u32,
}

#[link(name = "ole32")]
extern "system" {
    fn CoInitializeEx(reserved: *mut c_void, flags: u32) -> i32;
    fn CoUninitialize();
    fn CoCreateInstance(
        clsid: *const Guid,
        outer: *mut c_void,
        context: u32,
        iid: *const Guid,
        out: *mut *mut c_void,
    ) -> i32;
    fn CoTaskMemFree(memory: *mut c_void);
}

#[link(name = "shell32")]
extern "system" {
    fn SHAssocEnumHandlers(extension: *const u16, filter: i32, out: *mut *mut c_void) -> i32;
    fn SHCreateItemFromParsingName(
        path: *const u16,
        bind_context: *mut c_void,
        iid: *const Guid,
        out: *mut *mut c_void,
    ) -> i32;
    fn SHOpenWithDialog(parent: isize, info: *const OpenAsInfo) -> i32;
    fn SHDefExtractIconW(
        file: *const u16,
        index: i32,
        flags: u32,
        large: *mut isize,
        small: *mut isize,
        sizes: u32,
    ) -> i32;
    fn ShellExecuteW(
        parent: isize,
        operation: *const u16,
        file: *const u16,
        parameters: *const u16,
        directory: *const u16,
        show: i32,
    ) -> isize;
}

#[link(name = "user32")]
extern "system" {
    fn DestroyIcon(icon: isize) -> i32;
}

#[link(name = "kernel32")]
extern "system" {
    fn LoadLibraryW(name: *const u16) -> isize;
    fn GetProcAddress(module: isize, name: *const std::ffi::c_char) -> usize;
}

/// Calls vtable slot `$index` of COM object `$obj` (a [`Com`]) with the
/// argument types after `fn` and the arguments after them.
macro_rules! com_call {
    ($obj:expr, $index:expr, fn($($ty:ty),*) $(, $arg:expr)* $(,)?) => {{
        let obj: &Com = &$obj;
        let method = std::mem::transmute::<
            usize,
            unsafe extern "system" fn(*mut c_void $(, $ty)*) -> i32,
        >(obj.slot($index));
        method(obj.0 $(, $arg)*)
    }};
}

/// An interface pointer we own, released on drop.
struct Com(*mut c_void);

impl Com {
    fn new(pointer: *mut c_void) -> Option<Self> {
        // Not `then_some`: it would build a `Com(NULL)` and drop it,
        // calling Release through a null vtable.
        if pointer.is_null() {
            None
        } else {
            Some(Self(pointer))
        }
    }

    /// The address in vtable slot `index`.
    ///
    /// # Safety
    /// `index` must be a slot of the object's interface.
    unsafe fn slot(&self, index: usize) -> usize {
        let vtable = *(self.0 as *const *const usize);
        *vtable.add(index)
    }
}

impl Drop for Com {
    fn drop(&mut self) {
        // SAFETY: slot 2 of every interface is IUnknown::Release; we own
        // one reference.
        unsafe {
            let release = std::mem::transmute::<usize, unsafe extern "system" fn(*mut c_void) -> u32>(
                self.slot(2),
            );
            release(self.0);
        }
    }
}

/// COM on this thread, single-threaded (what the shell's objects want),
/// balanced on drop. A thread already in another apartment works as is.
struct Apartment(bool);

impl Apartment {
    fn enter() -> Result<Self, OpenWithError> {
        // SAFETY: plain values.
        let hr = unsafe {
            CoInitializeEx(
                ptr::null_mut(),
                COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE,
            )
        };
        if hr >= 0 {
            Ok(Self(true))
        } else if hr == RPC_E_CHANGED_MODE {
            Ok(Self(false))
        } else {
            Err(os_error("CoInitializeEx", hr))
        }
    }
}

impl Drop for Apartment {
    fn drop(&mut self) {
        if self.0 {
            // SAFETY: balances the CoInitializeEx that succeeded here.
            unsafe { CoUninitialize() };
        }
    }
}

fn os_error(call: &'static str, hr: i32) -> OpenWithError {
    OpenWithError::Os {
        call,
        code: hr as u32,
    }
}

fn create(clsid: &Guid, iid: &Guid) -> Option<Com> {
    let mut out = ptr::null_mut();
    // SAFETY: valid GUIDs; `out` receives an interface pointer we own.
    let hr =
        unsafe { CoCreateInstance(clsid, ptr::null_mut(), CLSCTX_INPROC_SERVER, iid, &mut out) };
    if hr < 0 {
        return None;
    }
    Com::new(out)
}

fn wide(text: impl AsRef<OsStr>) -> Vec<u16> {
    text.as_ref().encode_wide().chain(Some(0)).collect()
}

/// Reads and frees a string the callee allocated with CoTaskMemAlloc.
///
/// # Safety
/// `text` is null or a NUL-terminated string from CoTaskMemAlloc.
unsafe fn take_string(text: *mut u16) -> Option<String> {
    if text.is_null() {
        return None;
    }
    let mut len = 0;
    while *text.add(len) != 0 {
        len += 1;
    }
    let value = String::from_utf16_lossy(std::slice::from_raw_parts(text, len));
    CoTaskMemFree(text.cast());
    Some(value)
}

fn from_buffer(buffer: &[u16]) -> String {
    let len = buffer.iter().position(|&c| c == 0).unwrap_or(buffer.len());
    String::from_utf16_lossy(&buffer[..len])
}

/// `.txt` for `notes.TXT`'s type (Windows' types ignore case); `None`
/// without an extension.
fn extension(path: &Path) -> Option<Vec<u16>> {
    let ext = path.extension()?.to_str()?;
    (!ext.is_empty()).then(|| wide(format!(".{ext}")))
}

pub fn apps_for(path: &Path, icon_dir: Option<&Path>) -> Apps {
    let Some(ext) = extension(path) else {
        return Apps::default();
    };
    let Ok(_apartment) = Apartment::enter() else {
        return Apps::default();
    };
    let info = default_info(&ext);
    let handlers = handlers(&ext).into_iter().map(|(h, _)| h).collect();
    let (default, others) = split_default(&info, handlers);
    let mut icons = icon_dir.map(Icons::new);
    let mut app = |handler: Handler| App {
        icon: icons
            .as_mut()
            .and_then(|icons| icons.icon(&handler.id, &handler.icon)),
        id: handler.id,
        name: handler.name,
    };
    Apps {
        default: default.map(&mut app),
        others: others.into_iter().map(app).collect(),
    }
}

/// The type's default app as `IQueryAssociations` names it; empty for an
/// unknown type.
fn default_info(ext: &[u16]) -> DefaultInfo {
    let Some(query) = create(&CLSID_QUERY_ASSOCIATIONS, &IID_IQUERY_ASSOCIATIONS) else {
        return DefaultInfo::default();
    };
    // SAFETY: IQueryAssociations::Init (slot 3) with a NUL-terminated
    // extension, no ProgID key and no window.
    let hr = unsafe {
        com_call!(
            query,
            3,
            fn(u32, *const u16, isize, isize),
            ASSOCF_INIT_IGNOREUNKNOWN,
            ext.as_ptr(),
            0,
            0
        )
    };
    if hr < 0 {
        return DefaultInfo::default();
    }
    let string = |kind: u32| -> Option<String> {
        let mut buffer = vec![0u16; 2048];
        let mut len = buffer.len() as u32;
        // SAFETY: IQueryAssociations::GetString (slot 4) writes at most
        // `len` characters into `buffer`.
        let hr = unsafe {
            com_call!(
                query,
                4,
                fn(u32, u32, *const u16, *mut u16, *mut u32),
                ASSOCF_INIT_IGNOREUNKNOWN,
                kind,
                ptr::null(),
                buffer.as_mut_ptr(),
                &mut len,
            )
        };
        let text = from_buffer(&buffer);
        (hr >= 0 && !text.is_empty()).then_some(text)
    };
    DefaultInfo {
        name: string(ASSOCSTR_FRIENDLYAPPNAME),
        executable: string(ASSOCSTR_EXECUTABLE),
    }
}

/// The handlers Windows recommends for the type, in its order, each with
/// its `IAssocHandler`.
fn handlers(ext: &[u16]) -> Vec<(Handler, Com)> {
    let mut list = ptr::null_mut();
    // SAFETY: a NUL-terminated extension; `list` receives an
    // IEnumAssocHandlers we own.
    let hr = unsafe { SHAssocEnumHandlers(ext.as_ptr(), ASSOC_FILTER_RECOMMENDED, &mut list) };
    let Some(list) = Com::new(list).filter(|_| hr >= 0) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    loop {
        let mut item = ptr::null_mut();
        let mut fetched = 0u32;
        // SAFETY: IEnumAssocHandlers::Next (slot 3) for one handler.
        let hr = unsafe {
            com_call!(
                list,
                3,
                fn(u32, *mut *mut c_void, *mut u32),
                1,
                &mut item,
                &mut fetched
            )
        };
        if hr != 0 || fetched != 1 {
            break;
        }
        let Some(handler) = Com::new(item) else {
            break;
        };
        // SAFETY: IAssocHandler's GetName (3), GetUIName (4) and
        // GetIconLocation (5) hand back CoTaskMemAlloc strings we free.
        let (id, name, icon) = unsafe {
            let mut id = ptr::null_mut();
            let _ = com_call!(handler, 3, fn(*mut *mut u16), &mut id);
            let mut name = ptr::null_mut();
            let _ = com_call!(handler, 4, fn(*mut *mut u16), &mut name);
            let mut icon = ptr::null_mut();
            let mut index = 0i32;
            let hr = com_call!(
                handler,
                5,
                fn(*mut *mut u16, *mut i32),
                &mut icon,
                &mut index
            );
            let icon = if hr >= 0 { take_string(icon) } else { None };
            (
                take_string(id),
                take_string(name),
                icon.map(|file| format!("{file},{index}")),
            )
        };
        let Some(id) = id.filter(|id| !id.is_empty()) else {
            continue;
        };
        let name = name.filter(|n| !n.is_empty()).unwrap_or_else(|| id.clone());
        out.push((
            Handler {
                id,
                name,
                icon: icon.unwrap_or_default(),
            },
            handler,
        ));
    }
    out
}

pub fn open_with(path: &Path, app_id: &str) -> Result<(), OpenWithError> {
    let ext = extension(path).ok_or_else(|| OpenWithError::NotFound(app_id.to_owned()))?;
    let path = std::path::absolute(path)?;
    if !path.exists() {
        return Err(std::io::Error::from(std::io::ErrorKind::NotFound).into());
    }
    let _apartment = Apartment::enter()?;
    let found = handlers(&ext)
        .into_iter()
        .find(|(h, _)| h.id.eq_ignore_ascii_case(app_id));
    match found {
        Some((_, handler)) => invoke(&handler, &path),
        None => {
            // A default no handler stands for (`split_default` made it
            // from the executable): the shell's own Open.
            let info = default_info(&ext);
            let is_default = info
                .executable
                .is_some_and(|exe| exe.eq_ignore_ascii_case(app_id));
            if is_default {
                shell_open(&path)
            } else {
                Err(OpenWithError::NotFound(app_id.to_owned()))
            }
        }
    }
}

/// `IAssocHandler::Invoke` on the file's data object.
fn invoke(handler: &Com, path: &Path) -> Result<(), OpenWithError> {
    let file = wide(path);
    let mut item = ptr::null_mut();
    // SAFETY: an absolute NUL-terminated path; `item` receives an
    // IShellItem we own.
    let hr = unsafe {
        SHCreateItemFromParsingName(file.as_ptr(), ptr::null_mut(), &IID_ISHELL_ITEM, &mut item)
    };
    let item = Com::new(item)
        .filter(|_| hr >= 0)
        .ok_or_else(|| os_error("SHCreateItemFromParsingName", hr))?;
    let mut data = ptr::null_mut();
    // SAFETY: IShellItem::BindToHandler (slot 3) for its IDataObject.
    let hr = unsafe {
        com_call!(
            item,
            3,
            fn(*mut c_void, *const Guid, *const Guid, *mut *mut c_void),
            ptr::null_mut(),
            &BHID_DATA_OBJECT,
            &IID_IDATA_OBJECT,
            &mut data,
        )
    };
    let data = Com::new(data)
        .filter(|_| hr >= 0)
        .ok_or_else(|| os_error("BindToHandler", hr))?;
    // SAFETY: IAssocHandler::Invoke (slot 8) with a live IDataObject.
    let hr = unsafe { com_call!(*handler, 8, fn(*mut c_void), data.0) };
    if hr < 0 {
        return Err(os_error("IAssocHandler::Invoke", hr));
    }
    Ok(())
}

fn shell_open(path: &Path) -> Result<(), OpenWithError> {
    let file = wide(path);
    let verb = wide("open");
    // SAFETY: NUL-terminated strings; no window, parameters or folder.
    let result = unsafe {
        ShellExecuteW(
            0,
            verb.as_ptr(),
            file.as_ptr(),
            ptr::null(),
            ptr::null(),
            SW_SHOWNORMAL,
        )
    };
    if result <= 32 {
        return Err(os_error("ShellExecuteW", result as i32));
    }
    Ok(())
}

pub fn other_app() -> OtherApp {
    OtherApp::SystemDialog
}

pub fn open_with_other(path: &Path, parent_window: i64) -> Result<(), OpenWithError> {
    let path = std::path::absolute(path)?;
    let _apartment = Apartment::enter()?;
    let file = wide(&path);
    let info = OpenAsInfo {
        file: file.as_ptr(),
        class: ptr::null(),
        flags: OAIF_ALLOW_REGISTRATION | OAIF_REGISTER_EXT | OAIF_EXEC,
    };
    // SAFETY: `info` and the path it points to outlive the modal call.
    let hr = unsafe { SHOpenWithDialog(parent_window as isize, &info) };
    if hr < 0 && hr != ERROR_CANCELLED_HRESULT {
        return Err(os_error("SHOpenWithDialog", hr));
    }
    Ok(())
}

pub fn open_with_picked(_path: &Path, _app: &Path) -> Result<(), OpenWithError> {
    Err(OpenWithError::Unsupported)
}

type LoadIndirectString = unsafe extern "system" fn(*const u16, *mut u16, u32, *mut c_void) -> i32;

/// shlwapi's `SHLoadIndirectString`, looked up once.
fn load_indirect_string() -> Option<LoadIndirectString> {
    static FUNCTION: OnceLock<usize> = OnceLock::new();
    let address = *FUNCTION.get_or_init(|| {
        let module_name = wide("shlwapi.dll");
        // SAFETY: a NUL-terminated name; the module stays loaded for the
        // process, so the address stays valid.
        unsafe {
            let module = LoadLibraryW(module_name.as_ptr());
            if module == 0 {
                return 0;
            }
            GetProcAddress(module, c"SHLoadIndirectString".as_ptr())
        }
    });
    // SAFETY: the export's documented signature.
    (address != 0).then(|| unsafe { std::mem::transmute::<usize, LoadIndirectString>(address) })
}

/// A packaged app's `@{package?ms-resource://…}` resolved to its file.
fn resolve_indirect(source: &str) -> Option<PathBuf> {
    let function = load_indirect_string()?;
    let source = wide(source);
    let mut buffer = vec![0u16; 2048];
    // SAFETY: NUL-terminated input; writes at most the buffer's length.
    let hr = unsafe {
        function(
            source.as_ptr(),
            buffer.as_mut_ptr(),
            buffer.len() as u32,
            ptr::null_mut(),
        )
    };
    let path = from_buffer(&buffer);
    (hr >= 0 && !path.is_empty()).then(|| PathBuf::from(path))
}

/// Writes apps' icons to the cache, with one WIC factory for the lookup.
struct Icons {
    dir: PathBuf,
    factory: Option<Option<Com>>,
}

impl Icons {
    fn new(dir: &Path) -> Self {
        Self {
            dir: dir.to_path_buf(),
            factory: None,
        }
    }

    fn factory(&mut self) -> Option<&Com> {
        self.factory
            .get_or_insert_with(|| create(&CLSID_WIC_IMAGING_FACTORY, &IID_IWIC_IMAGING_FACTORY))
            .as_ref()
    }

    /// The icon files of app `id` from icon `location`, written unless
    /// they already are.
    fn icon(&mut self, id: &str, location: &str) -> Option<AppIcon> {
        if location.is_empty() {
            return None;
        }
        let (file, index) = split_icon_location(location);
        // A packaged app's location names its version, so it changes with
        // the app; a file's modification time does the same for the rest.
        let modified = if file.starts_with('@') {
            None
        } else {
            std::fs::metadata(file).and_then(|m| m.modified()).ok()
        };
        let files = icon_files(&self.dir, &icon_key(id, location, modified));
        if files.px16.is_file() && files.px32.is_file() {
            return Some(files);
        }
        let (small, large) = if file.starts_with('@') {
            let image = resolve_indirect(file)?;
            self.image_file(&image)?
        } else if is_image_file(file) {
            self.image_file(Path::new(file))?
        } else {
            self.icon_resource(file, index)?
        };
        std::fs::create_dir_all(&self.dir).ok()?;
        write_atomically(&files.px16, &crate::png::rgba(16, 16, rgba_at(&small, 16))).ok()?;
        write_atomically(&files.px32, &crate::png::rgba(32, 32, rgba_at(&large, 32))).ok()?;
        Some(files)
    }

    /// A picture file scaled to 16 and 32 px.
    fn image_file(&mut self, path: &Path) -> Option<(Vec<u8>, Vec<u8>)> {
        let factory = self.factory()?;
        let name = wide(path);
        let mut decoder = ptr::null_mut();
        // SAFETY: IWICImagingFactory::CreateDecoderFromFilename (slot 3);
        // `decoder` receives an IWICBitmapDecoder we own.
        let hr = unsafe {
            com_call!(
                *factory,
                3,
                fn(*const u16, *const Guid, u32, u32, *mut *mut c_void),
                name.as_ptr(),
                ptr::null(),
                GENERIC_READ,
                WIC_DECODE_METADATA_CACHE_ON_DEMAND,
                &mut decoder,
            )
        };
        let decoder = Com::new(decoder).filter(|_| hr >= 0)?;
        let mut frame = ptr::null_mut();
        // SAFETY: IWICBitmapDecoder::GetFrame (slot 13), frame 0.
        let hr = unsafe { com_call!(decoder, 13, fn(u32, *mut *mut c_void), 0, &mut frame) };
        let frame = Com::new(frame).filter(|_| hr >= 0)?;
        let small = scaled(factory, &frame, 16)?;
        let large = scaled(factory, &frame, 32)?;
        Some((small, large))
    }

    /// An icon resource (an .exe's, a .dll's, an .ico) at 16 and 32 px.
    fn icon_resource(&mut self, file: &str, index: i32) -> Option<(Vec<u8>, Vec<u8>)> {
        let name = wide(file);
        let (mut large, mut small) = (0isize, 0isize);
        // SAFETY: a NUL-terminated path; the icons it hands back are
        // destroyed below. LOWORD of the sizes is the large icon's.
        let hr = unsafe {
            SHDefExtractIconW(
                name.as_ptr(),
                index,
                0,
                &mut large,
                &mut small,
                (16 << 16) | 32,
            )
        };
        let pixels = if hr == 0 && large != 0 && small != 0 {
            match self.factory() {
                Some(factory) => {
                    let small_pixels = from_icon(factory, small, 16);
                    let large_pixels = from_icon(factory, large, 32);
                    small_pixels.zip(large_pixels)
                }
                None => None,
            }
        } else {
            None
        };
        for icon in [large, small] {
            if icon != 0 {
                // SAFETY: an icon SHDefExtractIconW created for us.
                unsafe { DestroyIcon(icon) };
            }
        }
        pixels
    }
}

fn is_image_file(file: &str) -> bool {
    Path::new(file)
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| {
            ["png", "jpg", "jpeg", "bmp", "gif"]
                .iter()
                .any(|known| e.eq_ignore_ascii_case(known))
        })
}

/// An HICON's pixels at `size` px.
fn from_icon(factory: &Com, icon: isize, size: u32) -> Option<Vec<u8>> {
    let mut bitmap = ptr::null_mut();
    // SAFETY: IWICImagingFactory::CreateBitmapFromHICON (slot 22) copies
    // the icon into an IWICBitmap we own.
    let hr = unsafe { com_call!(*factory, 22, fn(isize, *mut *mut c_void), icon, &mut bitmap) };
    let bitmap = Com::new(bitmap).filter(|_| hr >= 0)?;
    scaled(factory, &bitmap, size)
}

/// `source` (an IWICBitmapSource) fitted into `size` × `size`, centred, as
/// straight BGRA rows.
fn scaled(factory: &Com, source: &Com, size: u32) -> Option<Vec<u8>> {
    let (mut width, mut height) = (0u32, 0u32);
    // SAFETY: IWICBitmapSource::GetSize (slot 3).
    let hr = unsafe { com_call!(*source, 3, fn(*mut u32, *mut u32), &mut width, &mut height) };
    if hr < 0 || width == 0 || height == 0 {
        return None;
    }
    let (fit_w, fit_h) = if width >= height {
        (size, (height * size / width).max(1))
    } else {
        ((width * size / height).max(1), size)
    };
    // Scale premultiplied, so transparent pixels' colours do not bleed in.
    let premultiplied = convert(factory, source, &PIXEL_PBGRA)?;
    let mut scaler = ptr::null_mut();
    // SAFETY: IWICImagingFactory::CreateBitmapScaler (slot 11), then
    // IWICBitmapScaler::Initialize (slot 8).
    let scaler = unsafe {
        let hr = com_call!(*factory, 11, fn(*mut *mut c_void), &mut scaler);
        let scaler = Com::new(scaler).filter(|_| hr >= 0)?;
        let hr = com_call!(
            scaler,
            8,
            fn(*mut c_void, u32, u32, u32),
            premultiplied.0,
            fit_w,
            fit_h,
            WIC_INTERPOLATION_FANT,
        );
        if hr < 0 {
            return None;
        }
        scaler
    };
    let straight = convert(factory, &scaler, &PIXEL_BGRA)?;
    let stride = fit_w * 4;
    let mut pixels = vec![0u8; (stride * fit_h) as usize];
    // SAFETY: IWICBitmapSource::CopyPixels (slot 7) of the whole bitmap
    // into a buffer of exactly stride × height bytes.
    let hr = unsafe {
        com_call!(
            straight,
            7,
            fn(*const c_void, u32, u32, *mut u8),
            ptr::null(),
            stride,
            pixels.len() as u32,
            pixels.as_mut_ptr(),
        )
    };
    if hr < 0 {
        return None;
    }
    let mut square = vec![0u8; (size * size * 4) as usize];
    let (left, top) = ((size - fit_w) / 2, (size - fit_h) / 2);
    for y in 0..fit_h {
        let from = (y * stride) as usize;
        let to = (((top + y) * size + left) * 4) as usize;
        square[to..to + stride as usize].copy_from_slice(&pixels[from..from + stride as usize]);
    }
    Some(square)
}

/// `source` converted to pixel format `format`.
fn convert(factory: &Com, source: &Com, format: &Guid) -> Option<Com> {
    let mut converter = ptr::null_mut();
    // SAFETY: IWICImagingFactory::CreateFormatConverter (slot 10), then
    // IWICFormatConverter::Initialize (slot 8): no dither, no palette.
    unsafe {
        let hr = com_call!(*factory, 10, fn(*mut *mut c_void), &mut converter);
        let converter = Com::new(converter).filter(|_| hr >= 0)?;
        let hr = com_call!(
            converter,
            8,
            fn(*mut c_void, *const Guid, u32, *mut c_void, f64, u32),
            source.0,
            format,
            0,
            ptr::null_mut(),
            0.0,
            0,
        );
        (hr >= 0).then_some(converter)
    }
}

/// A pixel reader over BGRA rows of `size` px, for the PNG writer.
fn rgba_at(bgra: &[u8], size: u32) -> impl Fn(u32, u32) -> [u8; 4] + '_ {
    move |x, y| {
        let i = ((y * size + x) * 4) as usize;
        [bgra[i + 2], bgra[i + 1], bgra[i], bgra[i + 3]]
    }
}
