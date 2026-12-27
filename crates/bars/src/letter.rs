//! 19.2.1 Fields of the letter: name, left side, width, right side and the two kerning groups. In the Glyphs view they are
//! those of all chosen letters.

use glyphcraft_kit::controls::{caption, text};
use glyphcraft_kit::engine::model::Font;
use glyphcraft_kit::{Cx, Part, Ui, Value, json, plain};
use glyphcraft_widgets::fields::{Line, MULTIPLE, MULTIPLE_SHORT};
use glyphcraft_widgets::{Asked, Entered, Keyed};

const NAME: f32 = 110.0;
/// A number and a group, in a narrow window and in one with room for `=n (80)`.
const FIELD: (f32, f32) = (52.0, 78.0);
/// From this width of the bar on the fields are the wider ones.
const ROOMY: f32 = 1250.0;

/// The fields: a letter, its name, its word in the engine, and the commands that set it and change it by a number.
const NUMBERS: [(&str, &str, &str, &str, &str); 3] = [
    ("L", "Left", "left", "spacing.setLeftSidebearing", "spacing.increaseLeftSidebearing"),
    ("W", "Width", "width", "spacing.setWidth", "spacing.increaseRightSidebearing"),
    ("R", "Right", "right", "spacing.setRightSidebearing", "spacing.increaseRightSidebearing"),
];
const GROUPS: [(&str, &str, &str); 2] = [("Left Group", "left", "kerning.setLeftGroup"), ("Right Group", "right", "kerning.setRightGroup")];

#[derive(Default)]
pub struct Letter {
    asked: Asked,
}

/// The letters the bar is about.
fn letters(cx: &Cx<'_>, font: &Font) -> Vec<String> {
    let names: Vec<String> = match cx.tab() {
        Some(_) => cx.letter().map(str::to_owned).into_iter().collect(),
        None => cx.stand.picked.iter().cloned().collect(),
    };
    names.into_iter().filter(|name| font.glyph(name).is_some()).collect()
}

/// What the engine is asked about these letters in the master in hand.
fn question(cx: &Cx<'_>) -> Option<Value> {
    let font = cx.font()?;
    let names = letters(cx, font);
    let first = names.first()?;
    Some(json!({ "glyph": first, "layer": cx.master()?, "glyphs": names }))
}

impl Part for Letter {
    fn show(&mut self, ui: &mut Ui, cx: &Cx<'_>) {
        let answer = question(cx).and_then(|question| self.asked.get(ui, cx, "selection.describe", &question));
        let asked = answer.as_ref().map_or(&Value::Null, |answer| &*answer.asked);
        let shown = answer.as_ref().and_then(|answer| answer.get("glyphBox")).unwrap_or(&Value::Null);
        // What the fields show and what is typed into them is about these letters, also when others were chosen since.
        let (names, layer) = (asked.get("glyphs").cloned().unwrap_or_default(), asked.get("layer").cloned().unwrap_or_default());
        let several = names.as_array().is_some_and(|names| names.len() > 1);
        let one = asked.get("glyph").and_then(Value::as_str).unwrap_or("");
        let locked = !several && cx.font().and_then(|font| font.glyph(one)).is_some_and(|glyph| glyph.info.locked);
        let any = !shown.is_null();
        let of = asked.to_string();
        let width = if ui.available_width() < ROOMY { FIELD.0 } else { FIELD.1 };

        if several {
            let _ = Line::new("Name", Some("")).gray(MULTIPLE).enabled(false).show(ui, NAME);
        } else if let Some(new) = text(ui, "Name", one, any && !locked, NAME) {
            set(cx, "glyph.rename", json!({ "glyph": one, "newName": new.trim() }));
        }
        let open = any && !locked && shown.get("linked").is_none_or(Value::is_null);
        for (label, tip, field, to, by) in NUMBERS {
            caption(ui, label);
            match Keyed::of(shown, field).show(ui, tip, &of, open, width) {
                Some(Entered::Set(value)) => set(cx, to, json!({ "glyphs": names, "layer": layer, "value": value })),
                Some(Entered::By(amount)) => set(cx, by, json!({ "glyphs": names, "layer": layer, "amount": amount })),
                None => {}
            }
        }
        for (tip, side, command) in GROUPS {
            let group = shown.get("groups").and_then(|groups| groups.get(side)).and_then(Value::as_str).unwrap_or("");
            let mixed = shown.get("mixedGroups").and_then(Value::as_array).is_some_and(|sides| sides.iter().any(|name| name == side));
            let mut line = Line::new(tip, Some(group)).enabled(any).of(&of).tip(tip);
            if mixed {
                line = line.gray(MULTIPLE_SHORT);
            }
            if let Some(new) = line.show(ui, width).filter(|new| new.trim() != group) {
                set(cx, command, json!({ "glyphs": names, "group": new.trim() }));
            }
        }
    }
}

/// Changes something of the letters, and says how many letters the engine left as they are.
fn set(cx: &Cx<'_>, command: &'static str, params: Value) {
    cx.work(move |session, _, _| match session.execute(command, &params) {
        Ok(reply) => match reply.get("skipped").and_then(Value::as_array).map_or(0, Vec::len) {
            0 => None,
            1 => Some("1 letter was left out: it is locked, or its components set its spacing".to_owned()),
            many => Some(format!("{many} letters were left out: they are locked, or their components set their spacing")),
        },
        Err(e) => Some(plain(&e)),
    });
}
