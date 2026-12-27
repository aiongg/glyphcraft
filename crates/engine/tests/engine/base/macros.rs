//! `macros` of `glyphcraft_engine_base`, with the commands installed.

use glyphcraft_engine_base::extensions::ExtensionState;
use glyphcraft_engine_base::macros::*;
use serde_json::Map;
use serde_json::Value;
use serde_json::json;

#[test]
fn a_macro_with_no_steps_parses_and_writes_back() {
    let m = Macro::parse(br#"{"format": "glyphcraft.macro", "version": 1}"#).unwrap();
    assert!(m.steps.is_empty());
    assert_eq!(Macro::parse(m.to_json().to_string().as_bytes()).unwrap(), m);
    assert!(matches!(Macro::parse(br#"{"format": "glyphcraft.macro", "version": 4}"#), Err(MacroError::NewerVersion(4))));
}

#[test]
fn a_macro_round_trips_through_its_file_form() {
    let text = br#"{"format": "glyphcraft.macro", "version": 1, "title": "Widen", "description": "Two\nlines",
            "args": {"width": {"type": "int", "min": 0, "max": 2000, "default": 600}}, "requires": ["com.example.shift"],
            "steps": [{"command": "spacing.setWidth", "params": {"glyphs": {"$arg": "glyphs"}, "value": {"$arg": "width"}}}]}"#;
    let m = Macro::parse(text).unwrap();
    assert_eq!(m.title, "Widen");
    assert_eq!(m.description, "Two\nlines");
    assert_eq!(m.requires, ["com.example.shift"]);
    assert_eq!(Macro::parse(m.to_json().to_string().as_bytes()).unwrap(), m);
    assert_eq!(Macro::from_value(&m.to_json()).unwrap(), m);
    assert!(matches!(Macro::parse(br#"{"format": "something.else", "version": 1}"#), Err(MacroError::Format(_))));
    assert!(matches!(Macro::parse(&vec![b' '; MAX_MACRO_BYTES + 1]), Err(MacroError::TooLarge(_))));
}

#[test]
fn step_references_are_version_2_and_name_earlier_steps() {
    glyphcraft_engine::cmd::install().unwrap();
    let with = |version: u32, second: Value| {
        let file = json!({"format": MACRO_FORMAT, "version": version,
                "steps": [{"command": "glyph.newGlyph"}, {"command": "spacing.setWidth", "params": second}]});
        Macro::parse(file.to_string().as_bytes()).unwrap()
    };
    let params = json!({"glyphs": [{"$step": 1, "pointer": "/name"}], "value": 5});
    let m = with(2, params.clone());
    assert!(m.check().is_ok());
    let path = vec![PathPart::Key("glyphs".into()), PathPart::Index(0)];
    assert_eq!(m.references().unwrap(), [vec![], vec![StepRef { path, step: 1, pointer: "/name".into() }]]);
    assert_eq!(m.to_json()["version"], json!(2));
    assert_eq!(Macro::parse(m.to_json().to_string().as_bytes()).unwrap(), m);

    // Version 1 reads as before: the object is data.
    let old = with(1, params);
    assert!(old.references().unwrap().is_empty() && old.check().is_ok());
    assert_eq!(old.to_json()["version"], json!(1));
    assert_eq!(with(2, json!({"value": 5})).to_json()["version"], json!(1));

    for bad in [
        json!({"$step": 2}),
        json!({"$step": 0}),
        json!({"$step": 3}),
        json!({"$step": "1"}),
        json!({"$step": 1, "pointer": "name"}),
        json!({"$step": 1, "pointer": 4}),
        json!({"$step": 1, "pointr": "/name"}),
    ] {
        let m = with(2, json!({"value": bad}));
        assert!(matches!(m.check(), Err(MacroError::BadReference { step: 2, .. })), "{bad}");
        assert!(matches!(m.resolve(&Value::Null), Err(MacroError::BadReference { step: 2, .. })), "{bad}");
    }
}

#[test]
fn placeholders_are_filled_from_arguments_defaults_and_the_selection() {
    // Steps resolve against the installed command tables; no session installs them here.
    glyphcraft_engine::cmd::install().unwrap();
    let m = Macro::from_value(&json!({
        "args": {"width": {"type": "int", "min": 0, "max": 2000, "default": 600}},
        "steps": [{"command": "spacing.setWidth", "params": {"glyphs": {"$arg": "glyphs"}, "value": {"$arg": "width"}}}],
    }))
    .unwrap();
    let steps = m.resolve(&json!({"glyphs": ["A", "B"]})).unwrap();
    assert_eq!(steps, [Step { command: "spacing.setWidth".into(), params: json!({"glyphs": ["A", "B"], "value": 600}) }]);
    let steps = m.resolve(&json!({"glyphs": ["A"], "width": 700})).unwrap();
    assert_eq!(steps.first().map(|s| &s.params), Some(&json!({"glyphs": ["A"], "value": 700})));
    assert!(matches!(m.resolve(&json!({"glyphs": ["A"], "width": 9000})), Err(MacroError::BadArg(..))));
    assert!(matches!(m.resolve(&json!({"glyphs": ["A"], "height": 1})), Err(MacroError::BadArg(..))));
    // `glyphs` is built in, but a run without a selection has no value for it.
    assert!(matches!(m.resolve(&json!({})), Err(MacroError::BadArg(..))));
}

#[test]
fn unknown_commands_and_arguments_are_refused_by_step() {
    glyphcraft_engine::cmd::install().unwrap();
    let unknown = Macro::from_value(&json!({"steps": [{"command": "glyph.newGlyph"}, {"command": "no.suchCommand"}]})).unwrap();
    assert_eq!(unknown.resolve(&Value::Null), Err(MacroError::UnknownCommand { step: 2, command: "no.suchCommand".into() }));
    assert!(unknown.check().is_err());
    let arg = Macro::from_value(&json!({"steps": [{"command": "glyph.newGlyph", "params": {"name": {"$arg": "nope"}}}]})).unwrap();
    assert_eq!(arg.resolve(&Value::Null), Err(MacroError::UnknownArg { step: 1, arg: "nope".into() }));
    assert!(arg.check().is_err());
    let undo = Macro::from_value(&json!({"steps": [{"command": "edit.undo"}]})).unwrap();
    assert!(matches!(undo.resolve(&Value::Null), Err(MacroError::NotAStep { step: 1, .. })));
    let mut deep = json!(1);
    for _ in 0..40 {
        deep = json!([deep]);
    }
    let deep = Macro::from_value(&json!({"steps": [{"command": "glyph.newGlyph", "params": {"name": deep}}]})).unwrap();
    assert!(matches!(deep.resolve(&Value::Null), Err(MacroError::Limit(_))));
}

#[test]
fn renamed_commands_and_parameters_resolve_through_their_aliases() {
    glyphcraft_engine::cmd::install().unwrap();
    let m = Macro::from_value(&json!({"steps": [{"command": "glyph.makeGlyph", "params": {"glyphName": "x"}}]})).unwrap();
    let mut left = MAX_RESOLVED_VALUES;
    let steps =
        m.resolve_with(&Value::Null, &[("glyph.makeGlyph", "glyph.newGlyph")], &[("glyph.newGlyph", "glyphName", "name")], &mut left).unwrap();
    assert_eq!(steps, [Step { command: "glyph.newGlyph".into(), params: json!({"name": "x"}) }]);
    assert!(m.resolve(&Value::Null).is_err(), "the test alias is not a real one");
    for (old, new) in COMMAND_ALIASES {
        assert!(glyphcraft_engine::cmd::find_command(old).is_none(), "{old} is still registered, so it needs no alias");
        assert_eq!(resolve_command(old), glyphcraft_engine::cmd::find_command(new).map(|c| c.id));
    }
}

#[test]
fn a_long_list_pasted_into_many_steps_is_refused() {
    glyphcraft_engine::cmd::install().unwrap();
    let glyphs: Vec<String> = (0..10_000).map(|i| format!("g{i}")).collect();
    let step = json!({"command": "spacing.setWidth", "params": {"glyphs": {"$arg": "glyphs"}, "value": 1}});
    let m = Macro::from_value(&json!({"steps": vec![step; 5_000]})).unwrap();
    assert!(matches!(m.resolve(&json!({"glyphs": glyphs})), Err(MacroError::Limit(_))));
}

#[test]
fn a_long_text_pasted_into_many_steps_counts_by_its_length() {
    glyphcraft_engine::cmd::install().unwrap();
    let text = "x".repeat(100 * TEXT_BYTES_PER_VALUE);
    let step = json!({"command": "font.note.set", "params": {"text": {"$arg": "text"}}});
    let m = Macro::from_value(&json!({"args": {"text": {}}, "steps": vec![step; 20]})).unwrap();
    let mut left = 1_000;
    assert!(matches!(m.resolve_within(&json!({"text": text}), &mut left), Err(MacroError::Limit(_))));
    assert!(m.resolve_within(&json!({"text": "short"}), &mut left).is_ok());

    // A long key counts like a long text, wherever it stands.
    let mut keyed = Map::new();
    keyed.insert(text, json!(1));
    assert_eq!(count_values(&json!([keyed]), usize::MAX), 103);
}

#[test]
fn results_are_held_up_to_their_limit() {
    let mut ext = ExtensionState::default();
    let result = json!("x".repeat(MAX_RESULT_VALUES / 4 * TEXT_BYTES_PER_VALUE));
    for _ in 0..3 {
        assert!(hold_result(&mut ext, &result).is_ok());
    }
    let held = ext.results_held;
    assert!(hold_result(&mut ext, &result).is_err());
    assert_eq!(ext.results_held, held);
}

#[test]
fn recording_stops_at_its_limit_and_skips_its_own_commands() {
    let mut r = Recording::new();
    r.record("script.recordMacro", &json!({"action": "start"}));
    r.record("glyph.newGlyph", &json!({"name": "a"}));
    r.record("edit.undo", &Value::Null);
    assert_eq!(r.steps.len(), 1);
    for _ in 0..MAX_RECORDED_STEPS + 5 {
        r.record("glyph.newGlyph", &Value::Null);
    }
    assert_eq!(r.steps.len(), MAX_RECORDED_STEPS);
    assert!(r.full);
}

#[test]
fn recording_stops_at_its_byte_limit() {
    let mut r = Recording::new();
    let big = json!({"name": "x".repeat(1 << 20)});
    for _ in 0..(MAX_RECORDED_BYTES >> 20) + 5 {
        r.record("glyph.newGlyph", &big);
    }
    assert!(r.full);
    assert!(r.bytes <= MAX_RECORDED_BYTES);
    assert!(r.steps.len() < (MAX_RECORDED_BYTES >> 20));
    let kept = r.steps.len();
    r.record("glyph.newGlyph", &json!({}));
    assert_eq!(r.steps.len(), kept, "a full recording takes no more steps");
}

#[test]
fn menu_labels_sort_naturally() {
    let mut v = vec!["step 10", "Step 2", "alpha", "Zulu", "step 1"];
    v.sort_by(|a, b| natural_cmp(a, b));
    assert_eq!(v, ["alpha", "step 1", "Step 2", "step 10", "Zulu"]);
    assert_eq!(file_stem("Tools/Tighten.fcmacro"), "Tighten");
    assert_eq!(file_stem("x.FCMACRO"), "x");
}
