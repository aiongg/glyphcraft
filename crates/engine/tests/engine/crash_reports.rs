//! Local crash reports (H.chrome.6): a panic a guard catches is written as a report, the next run is offered it, and
//! `app.crashReports` reads and removes reports.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use glyphcraft_engine::{Session, guard};
use serde_json::{Value, json};

fn reports(s: &mut Session) -> Vec<Value> {
    s.execute("app.crashReports", &json!({})).unwrap()["reports"].as_array().unwrap().clone()
}

#[test]
fn a_caught_panic_leaves_a_report_the_next_run_is_offered() {
    let dir = std::env::temp_dir().join(format!("glyphcraft-engine-crash-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let message = "crash report test: unique panic";

    let mut first = Session::new();
    first.crash_start(Some(dir.clone()));
    let caught = guard::catch_panic_in("test.boom", || -> u8 { panic!("crash report test: unique panic") });
    assert_eq!(caught, Err(message.to_string()));
    // This run's own report is listed, but is not an earlier run's.
    let mine: Vec<Value> = reports(&mut first).into_iter().filter(|r| r["message"] == message).collect();
    assert_eq!((mine.len(), mine[0]["context"].as_str(), mine[0]["earlier"].as_bool()), (1, Some("test.boom"), Some(false)));
    assert!(first.execute("app.crashReportOnNextLaunch", &json!({})).unwrap()["reports"].as_array().unwrap().iter().all(|r| r["message"] != message));
    drop(first);

    let mut next = Session::new();
    next.crash_start(Some(dir.clone()));
    let offered = next.execute("app.crashReportOnNextLaunch", &json!({})).unwrap();
    let offered: Vec<&Value> = offered["reports"].as_array().unwrap().iter().filter(|r| r["message"] == message).collect();
    assert_eq!(offered.len(), 1);
    let key = offered[0]["key"].as_str().unwrap().to_string();
    // The whole report says where it happened.
    let whole = next.execute("app.crashReports", &json!({"key": key})).unwrap();
    assert!(whole["report"]["location"].as_str().is_some_and(|l| l.contains("crash_reports.rs")), "{whole}");
    assert!(whole["report"]["backtrace"].as_str().is_some());

    // Later keeps it in the folder but stops offering it.
    next.execute("app.crashReportOnNextLaunch", &json!({"answer": "later"})).unwrap();
    let again = next.execute("app.crashReportOnNextLaunch", &json!({})).unwrap();
    assert!(again["reports"].as_array().unwrap().is_empty());
    assert!(reports(&mut next).iter().any(|r| r["key"] == key.as_str() && r["earlier"] == true));

    // Names that are not reports' are refused; discard removes.
    assert!(next.execute("app.crashReports", &json!({"key": "../x", "discard": true})).is_err());
    assert!(next.execute("app.crashReports", &json!({"key": "nothing"})).is_err());
    next.execute("app.crashReports", &json!({"key": key, "discard": true})).unwrap();
    assert!(reports(&mut next).iter().all(|r| r["key"] != key.as_str()));
    assert!(next.execute("app.crashReports", &json!({"key": key, "discard": true})).is_err(), "it is gone: nothing is discarded");

    next.crash_start(None);
    assert!(reports(&mut next).is_empty());
    let _ = std::fs::remove_dir_all(&dir);
}
