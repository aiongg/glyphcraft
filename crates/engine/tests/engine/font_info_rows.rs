//! `font.info.rows`: the Font, Masters and Exports tabs' rows with editor kinds, mixed values and
//! refusals (H3.q.6).
// Integration tests may unwrap and panic, unlike shipped code (AGENTS.md › Never crash).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::sync::Arc;

use glyphcraft_engine::Session;
use glyphcraft_model::plist::{Dict, Str, Value as Plist};
use glyphcraft_model::{
    Axis, Extra, Font, Instance, Localized, Master, MetricDef, MetricValue, Param, PerAxis, Property, PropertyValue, StyleClass, metric,
};
use serde_json::{Value, json};

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id} {p}: {e}"))
}

/// Two masters (x-heights 500 and 540) and two static exports.
fn session() -> Session {
    session_with(|_| {})
}

/// [`session`]'s font after `edit`.
fn session_with(edit: impl FnOnce(&mut Font)) -> Session {
    let mut font = Font::new("Rows");
    font.metrics = vec![MetricDef::new(metric::X_HEIGHT)].into();
    let mut regular = font.masters[0].clone();
    regular.metric_values = glyphcraft_model::Keyed::as_read(vec![MetricValue { pos: 500.0, over: 10.0 }]);
    let bold = Master {
        id: "m02".into(),
        name: "Bold".into(),
        metric_values: glyphcraft_model::Keyed::as_read(vec![MetricValue { pos: 540.0, over: 10.0 }]),
        ..regular.clone()
    };
    font.masters = Arc::new(vec![regular, bold]);
    font.instances = Arc::new(vec![
        Instance { name: "Regular".into(), ..Default::default() },
        Instance { name: "Bold".into(), is_bold: true, ..Default::default() },
    ]);
    edit(&mut font);
    let mut s = Session::new();
    s.add_document(font, None).unwrap();
    s
}

fn row<'a>(rows: &'a Value, key: &str) -> &'a Value {
    rows.as_array().unwrap().iter().find(|r| r["key"] == key).unwrap_or_else(|| panic!("no row {key} in {rows}"))
}

fn keys(rows: &Value) -> Vec<&str> {
    rows.as_array().unwrap().iter().map(|r| r["key"].as_str().unwrap()).collect()
}

fn text(t: &str) -> Plist {
    Plist::String(Str::new(t))
}

/// Both masters link their metrics to the master named Bold; the second's parameter is switched off.
fn linked_masters() -> Session {
    session_with(|font| {
        for (at, master) in Arc::make_mut(&mut font.masters).iter_mut().enumerate() {
            let mut param = Param::new("Link Metrics With Master", text("Bold"));
            param.disabled = at == 1;
            master.params.0.push(param);
        }
    })
}
