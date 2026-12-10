//! Open in ▸'s app book in the runtime: lookups per file type, the cache,
//! stale answers and launches, against a scripted app source (never the
//! OS's apps).

use crate::support::rt::poll_until;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use gitbello_core::config::Config;
use gitbello_core::open_with::{App, Apps, OtherApp};
use gitbello_core::runtime::{app_type_key, FakeApps, Launch, Runtime, RuntimeEvent};

fn app(id: &str, name: &str) -> App {
    App {
        id: id.into(),
        name: name.into(),
        icon: None,
    }
}

fn fake() -> Arc<FakeApps> {
    let mut apps = HashMap::new();
    apps.insert(
        "txt".to_string(),
        Apps {
            default: Some(app("notepad.exe", "Notepad")),
            others: vec![app("code.exe", "Visual Studio Code")],
        },
    );
    apps.insert(
        "png".to_string(),
        Apps {
            default: Some(app("photos", "Photos")),
            others: vec![app("paint.exe", "Paint")],
        },
    );
    Arc::new(FakeApps::new(
        apps,
        OtherApp::PickApp {
            start_dir: PathBuf::from("apps"),
        },
    ))
}

fn runtime(source: &Arc<FakeApps>) -> Runtime {
    let mut rt = Runtime::new(Config::default(), None).expect("git available");
    rt.set_app_source(source.clone(), None);
    rt
}

fn loaded(events: &[RuntimeEvent], key: &str) -> usize {
    events
        .iter()
        .filter(|e| matches!(e, RuntimeEvent::AppsLoaded { extension } if extension == key))
        .count()
}

#[test]
fn type_keys_are_lower_case_extensions() {
    assert_eq!(app_type_key(Path::new("a/Notes.TXT")), "txt");
    assert_eq!(app_type_key(Path::new("Makefile")), "");
    assert_eq!(app_type_key(Path::new("archive.tar.gz")), "gz");
}

#[test]
fn a_type_is_looked_up_once_and_kept() {
    let source = fake();
    let mut rt = runtime(&source);
    assert!(rt.apps(Path::new("a.txt")).is_none());
    rt.request_apps(Path::new("a.txt"));
    rt.request_apps(Path::new("B.TXT"));
    assert!(rt.apps_pending(Path::new("c.txt")));
    poll_until(&mut rt, |_, events| loaded(events, "txt") == 1);
    let apps = rt.apps(Path::new("other.txt")).expect("txt apps");
    assert_eq!(
        apps.default.as_ref().map(|a| a.name.as_str()),
        Some("Notepad")
    );
    assert_eq!(apps.others.len(), 1);
    assert!(!rt.apps_pending(Path::new("a.txt")));
    rt.request_apps(Path::new("again.txt"));
    assert!(
        !rt.apps_pending(Path::new("a.txt")),
        "a known type is not looked up again"
    );
    assert_eq!(source.lookups(), vec!["txt".to_string()]);
}

#[test]
fn types_are_looked_up_one_at_a_time() {
    let source = fake();
    let mut rt = runtime(&source);
    rt.request_apps(Path::new("a.txt"));
    rt.request_apps(Path::new("b.png"));
    rt.request_apps(Path::new("Makefile"));
    let events = poll_until(&mut rt, |rt, _| {
        rt.apps(Path::new("a.txt")).is_some()
            && rt.apps(Path::new("b.png")).is_some()
            && rt.apps(Path::new("Makefile")).is_some()
    });
    assert_eq!(loaded(&events, "png"), 1);
    assert_eq!(source.lookups(), vec!["txt", "png", ""]);
    let unknown = rt.apps(Path::new("Makefile")).unwrap();
    assert!(unknown.default.is_none() && unknown.others.is_empty());
}

#[test]
fn stale_answers_stay_until_looked_up_again() {
    let source = fake();
    let mut rt = runtime(&source);
    rt.request_apps(Path::new("a.txt"));
    poll_until(&mut rt, |_, events| loaded(events, "txt") == 1);
    rt.mark_apps_stale();
    assert!(
        rt.apps(Path::new("a.txt")).is_some(),
        "a stale answer is still shown"
    );
    rt.request_apps(Path::new("a.txt"));
    assert!(rt.apps_pending(Path::new("a.txt")));
    assert!(rt.apps(Path::new("a.txt")).is_some());
    poll_until(&mut rt, |_, events| loaded(events, "txt") == 1);
    rt.request_apps(Path::new("a.txt"));
    assert!(!rt.apps_pending(Path::new("a.txt")), "fresh again");
    assert_eq!(source.lookups(), vec!["txt", "txt"]);
}

#[test]
fn launches_reach_the_source() {
    let source = fake();
    let mut rt = runtime(&source);
    rt.open_with_app(Path::new("dir/a.txt"), "code.exe");
    rt.open_with_other(Path::new("dir/b.png"), 42);
    rt.open_with_picked(Path::new("dir/c.md"), Path::new("apps/editor"));
    poll_until(&mut rt, |_, _| source.launches().len() == 3);
    let launches = source.launches();
    assert!(launches.contains(&Launch::App {
        path: "dir/a.txt".into(),
        id: "code.exe".into()
    }));
    assert!(launches.contains(&Launch::Other {
        path: "dir/b.png".into(),
        parent_window: 42
    }));
    assert!(launches.contains(&Launch::Picked {
        path: "dir/c.md".into(),
        app: "apps/editor".into()
    }));
    assert_eq!(
        rt.other_app(),
        OtherApp::PickApp {
            start_dir: "apps".into()
        }
    );
}

#[test]
fn a_failed_launch_is_reported_and_marks_its_type_stale() {
    let source = fake();
    let mut rt = runtime(&source);
    rt.request_apps(Path::new("a.txt"));
    poll_until(&mut rt, |_, events| loaded(events, "txt") == 1);
    rt.open_with_app(Path::new("a.txt"), "gone.exe");
    let events = poll_until(&mut rt, |_, events| {
        events
            .iter()
            .any(|e| matches!(e, RuntimeEvent::OpenWithFailed { .. }))
    });
    let error = events.iter().find_map(|e| match e {
        RuntimeEvent::OpenWithFailed { error } => Some(error.clone()),
        _ => None,
    });
    assert!(error.unwrap().contains("gone.exe"));
    rt.request_apps(Path::new("a.txt"));
    assert!(rt.apps_pending(Path::new("a.txt")), "looked up again");
}
