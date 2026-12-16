//! External Preview status headless: off by default with no address, the devices waiting, trusted
//! and refused as the answers move them, and a reset of the trusted devices.
// Integration tests may unwrap and panic, unlike shipped code (AGENTS.md › Never crash).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use glyphcraft_engine::Session;
use serde_json::{Value, json};

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id} {p}: {e}"))
}

#[test]
fn status_reports_the_devices_as_answers_move_them() {
    let mut s = Session::new();
    let st = run(&mut s, "sharing.status", json!({}));
    assert_eq!(st["enabled"], false, "off by default: {st}");
    assert_eq!(st["address"], Value::Null, "nothing serves headless");
    assert_eq!((st["pending"].clone(), st["trusted"].clone(), st["refused"].clone()), (json!([]), json!([]), json!([])));

    for device in ["10.0.0.5", "10.0.0.6"] {
        assert!(s.sharing_mut().ask(device, &[]));
    }
    assert_eq!(run(&mut s, "sharing.status", json!({}))["pending"], json!(["10.0.0.5", "10.0.0.6"]));
    run(&mut s, "sharing.answerDevice", json!({"device": "10.0.0.5", "trust": true}));
    run(&mut s, "sharing.answerDevice", json!({"device": "10.0.0.6", "trust": false}));
    let st = run(&mut s, "sharing.status", json!({}));
    assert_eq!(st["pending"], json!([]), "{st}");
    assert_eq!(st["trusted"], json!(["10.0.0.5"]), "{st}");
    assert_eq!(st["refused"], json!(["10.0.0.6"]), "{st}");

    run(&mut s, "settings.set", json!({"id": "sharing.enableExternalPreview", "value": true}));
    assert_eq!(run(&mut s, "sharing.status", json!({}))["enabled"], true);
    run(&mut s, "settings.resetTrustedDevices", json!({}));
    assert_eq!(run(&mut s, "sharing.status", json!({}))["trusted"], json!([]));
}
