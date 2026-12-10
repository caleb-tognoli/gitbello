//! Open in ▸'s apps for GDScript: ask for a file type's apps, read them,
//! open a file with one, Other app…. Conversion and forwarding only; the
//! lookups, their cache and the launches are the core runtime's
//! (`gitbello_core::runtime::Runtime::request_apps`, ARCHITECTURE §3.11).

use std::cell::RefCell;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use gitbello_core::open_with::{App, AppIcon, Apps, OtherApp};
use gitbello_core::runtime::{FakeApps, Launch, SystemApps};
use godot::prelude::*;

use crate::app_core::AppCore;
use crate::convert::{gstr, path_str};
use crate::runtime_cell;

thread_local! {
    /// The fake source `use_fake_apps` installed, for its launches.
    static FAKE: RefCell<Option<Arc<FakeApps>>> = const { RefCell::new(None) };
}

#[godot_api(secondary)]
impl AppCore {
    /// Asks for the apps of `path`'s type (by its extension) unless they are
    /// known and fresh or being looked up; `apps_ready(extension)` follows.
    #[func]
    fn request_apps(&self, path: GString) {
        runtime_cell::with(|rt| rt.request_apps(Path::new(&path.to_string())));
    }

    /// The apps of `path`'s type: `{extension, loaded (a lookup has
    /// landed, possibly stale), pending (one is queued or running),
    /// default: app or {} (none, or not loaded), others: [app…]}`, an app
    /// being `{id, name, icon16, icon32}` (icon paths, "" for none: PNG or
    /// SVG, about 16 and 32 px).
    #[func]
    fn apps(&self, path: GString) -> VarDictionary {
        let path = PathBuf::from(path.to_string());
        runtime_cell::with(|rt| {
            let apps = rt.apps(&path);
            let mut out = vdict! {
                "extension" => &gstr(&gitbello_core::runtime::app_type_key(&path)),
                "loaded" => apps.is_some(),
                "pending" => rt.apps_pending(&path),
                "default" => &apps.and_then(|a| a.default.as_ref()).map(app_dict).unwrap_or_default(),
            };
            let mut others: Array<VarDictionary> = Array::new();
            for app in apps.map(|a| a.others.as_slice()).unwrap_or_default() {
                others.push(&app_dict(app));
            }
            out.set("others", &others);
            out
        })
        .unwrap_or_default()
    }

    /// The app came back to the front: every type's apps turn stale (still
    /// shown, looked up again on the next request).
    #[func]
    fn mark_apps_stale(&self) {
        runtime_cell::with(|rt| rt.mark_apps_stale());
    }

    /// Opens `path` with app `id` on a thread of its own;
    /// `open_with_failed(error)` follows a failure.
    #[func]
    fn open_with_app(&self, path: GString, id: GString) {
        runtime_cell::with(|rt| rt.open_with_app(Path::new(&path.to_string()), &id.to_string()));
    }

    /// What Other app… does here: `{kind: "dialog"}` (call
    /// `open_with_other`) or `{kind: "pick", start_dir}` (pick an app in a
    /// file dialog there, then `open_with_picked`).
    #[func]
    fn other_app(&self) -> VarDictionary {
        match runtime_cell::with(|rt| rt.other_app()).unwrap_or(OtherApp::SystemDialog) {
            OtherApp::SystemDialog => vdict! { "kind" => "dialog" },
            OtherApp::PickApp { start_dir } => {
                vdict! { "kind" => "pick", "start_dir" => &path_str(&start_dir) }
            }
        }
    }

    /// Other app… on Windows: its dialog over the window `parent_window`
    /// (`DisplayServer.window_get_native_handle`), on a thread of its own.
    #[func]
    fn open_with_other(&self, path: GString, parent_window: i64) {
        runtime_cell::with(|rt| rt.open_with_other(Path::new(&path.to_string()), parent_window));
    }

    /// Other app… elsewhere: opens `path` with the app picked.
    #[func]
    fn open_with_picked(&self, path: GString, app: GString) {
        runtime_cell::with(|rt| {
            rt.open_with_picked(Path::new(&path.to_string()), Path::new(&app.to_string()))
        });
    }

    /// Tests: lists scripted apps instead of the OS's and records what is
    /// opened (`fake_app_launches`). `spec`: `{apps: {extension: {default:
    /// app or {}, others: [app…]}}, pick_dir: "" (Other app… is the dialog)
    /// or a folder (Other app… picks an app there)}`, an app being `{id,
    /// name, icon16?, icon32?}`. An empty `spec` goes back to the OS's apps.
    #[func]
    fn use_fake_apps(&self, spec: VarDictionary) {
        if spec.is_empty() {
            FAKE.with(|fake| fake.borrow_mut().take());
            runtime_cell::with(|rt| {
                rt.set_app_source(Arc::new(SystemApps), gitbello_core::open_with::icon_dir())
            });
            return;
        }
        let mut apps: HashMap<String, Apps> = HashMap::new();
        if let Some(types) = spec
            .get("apps")
            .and_then(|v| v.try_to::<VarDictionary>().ok())
        {
            for (key, value) in types.iter_shared() {
                let Ok(entry) = value.try_to::<VarDictionary>() else {
                    continue;
                };
                let default = entry
                    .get("default")
                    .and_then(|v| v.try_to::<VarDictionary>().ok())
                    .and_then(|d| parse_app(&d));
                let others = entry
                    .get("others")
                    .and_then(|v| v.try_to::<Array<Variant>>().ok())
                    .map(|list| {
                        list.iter_shared()
                            .filter_map(|v| v.try_to::<VarDictionary>().ok())
                            .filter_map(|d| parse_app(&d))
                            .collect()
                    })
                    .unwrap_or_default();
                apps.insert(key.to_string().to_lowercase(), Apps { default, others });
            }
        }
        let pick_dir = text(&spec, "pick_dir");
        let other = if pick_dir.is_empty() {
            OtherApp::SystemDialog
        } else {
            OtherApp::PickApp {
                start_dir: PathBuf::from(pick_dir),
            }
        };
        let source = Arc::new(FakeApps::new(apps, other));
        FAKE.with(|fake| *fake.borrow_mut() = Some(Arc::clone(&source)));
        runtime_cell::with(|rt| rt.set_app_source(source, None));
    }

    /// Tests: what the fake source was asked to open, oldest first: `{kind:
    /// "app", path, id}`, `{kind: "other", path, parent_window}` or `{kind:
    /// "picked", path, app}`.
    #[func]
    fn fake_app_launches(&self) -> Array<VarDictionary> {
        let mut out: Array<VarDictionary> = Array::new();
        let launches = FAKE.with(|fake| fake.borrow().as_ref().map(|f| f.launches()));
        for launch in launches.unwrap_or_default() {
            out.push(&match launch {
                Launch::App { path, id } => {
                    vdict! { "kind" => "app", "path" => &path_str(&path), "id" => &gstr(&id) }
                }
                Launch::Other {
                    path,
                    parent_window,
                } => {
                    vdict! { "kind" => "other", "path" => &path_str(&path), "parent_window" => parent_window }
                }
                Launch::Picked { path, app } => {
                    vdict! { "kind" => "picked", "path" => &path_str(&path), "app" => &path_str(&app) }
                }
            });
        }
        out
    }

    /// Tests: the types the fake source looked up, oldest first.
    #[func]
    fn fake_app_lookups(&self) -> PackedStringArray {
        let lookups = FAKE.with(|fake| fake.borrow().as_ref().map(|f| f.lookups()));
        lookups
            .unwrap_or_default()
            .iter()
            .map(|key| gstr(key))
            .collect()
    }
}

fn app_dict(app: &App) -> VarDictionary {
    let (px16, px32) = app
        .icon
        .as_ref()
        .map_or((GString::new(), GString::new()), |icon| {
            (path_str(&icon.px16), path_str(&icon.px32))
        });
    vdict! {
        "id" => &gstr(&app.id),
        "name" => &gstr(&app.name),
        "icon16" => &px16,
        "icon32" => &px32,
    }
}

fn parse_app(dict: &VarDictionary) -> Option<App> {
    let id = text(dict, "id");
    if id.is_empty() {
        return None;
    }
    let (px16, px32) = (text(dict, "icon16"), text(dict, "icon32"));
    let icon = (!px16.is_empty()).then(|| AppIcon {
        px32: PathBuf::from(if px32.is_empty() { &px16 } else { &px32 }),
        px16: PathBuf::from(&px16),
    });
    Some(App {
        name: text(dict, "name"),
        id,
        icon,
    })
}

fn text(dict: &VarDictionary, key: &str) -> String {
    dict.get(key)
        .and_then(|v| v.try_to::<GString>().ok())
        .map(|s| s.to_string())
        .unwrap_or_default()
}
