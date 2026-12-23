//! The expressions of the anchor selected alone, under its name and position in the Info box: one text field for each
//! coordinate runs `anchor.setExpressions`, and an emptied field makes that coordinate a number again. The anchor moves
//! to the value at once and follows what the expression names from then on.

use craft::ui::contract::{Bind, Props as _, Show as _, ShowContainer as _};
use craft::ui::runtime::env::Env;
use craft::ui::sections::Section;
use craft::ui::text::TextField;
use egui::Ui;
use serde_json::{Map, Value, json};

use super::widgets;
use crate::app::Msg;
use crate::app::models::component_state::AnchorBox;

/// Most characters an expression field takes; the engine's limit is 1,024 bytes.
const MAX_EXPRESSION_CHARS: usize = 1024;

craft::ui::words! {
    /// The words of the anchor expressions.
    pub struct AnchorBoxWords {
        title: "glyphcraftAnchorBox.title" = "Anchor Position by Expression";
        x: "glyphcraftAnchorBox.x" = "X =";
        y: "glyphcraftAnchorBox.y" = "Y =";
        tip: "glyphcraftAnchorBox.tip" = "For example width / 2, xHeight + 20 or anchor:top.x. Empty: the anchor stays where it is put";
        locked: "glyphcraftAnchorBox.locked" = "The anchor is locked";
    }
}

pub fn view(ui: &mut Ui, b: &AnchorBox, sent: &mut Vec<Msg>) {
    let words = Env::of(ui).words::<AnchorBoxWords>();
    Section::new(words.title.clone()).show(ui, |ui, _| {
        for (label, key, value) in [(&words.x, "x", &b.x), (&words.y, "y", &b.y)] {
            let committed = widgets::labelled(ui, label, |ui| {
                let tip = if b.locked { &words.locked } else { &words.tip };
                let field = TextField::new(label.clone(), Bind::given(value.clone())).select_on_focus().limit(MAX_EXPRESSION_CHARS);
                field.tooltip(tip.clone()).enabled(!b.locked).show(ui).events.committed().cloned()
            });
            if let Some(Some(text)) = committed
                && text.trim() != value
                && !b.locked
            {
                let mut m = Map::new();
                m.insert("glyph".into(), json!(b.glyph));
                m.insert("layer".into(), json!(b.layer));
                m.insert("anchor".into(), json!(b.anchor));
                m.insert(key.into(), json!(text.trim()));
                sent.push(Msg::run("anchor.setExpressions", Value::Object(m)));
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::rc::Rc;

    use craft::ui::testing::Fixture;
    use egui::{Key, Modifiers};
    use serde_json::json;

    use super::view;
    use crate::app::Msg;
    use crate::app::models::component_state::AnchorBox;

    /// A typed expression goes to its coordinate alone; an emptied field takes the expression away.
    #[test]
    fn a_field_sets_and_clears_its_own_coordinate() {
        for (label, typed, expected) in [("X =", "width / 2", json!({"x": "width / 2"})), ("Y =", "", json!({"y": ""}))] {
            let b = AnchorBox { glyph: "A".into(), layer: "m01".into(), anchor: "top".into(), y: "capHeight".into(), ..Default::default() };
            let posted = Rc::new(RefCell::new(Vec::new()));
            let seen = Rc::clone(&posted);
            let mut fixture = Fixture::new(move |ui| {
                let mut sent = Vec::new();
                view(ui, &b, &mut sent);
                seen.borrow_mut().extend(sent);
            });
            fixture.settle();
            let field = fixture.by_label(label).unwrap_or_else(|| panic!("the {label} field"));
            fixture.click(&field).key(Key::A, Modifiers::COMMAND).key(Key::Delete, Modifiers::NONE);
            if !typed.is_empty() {
                fixture.type_text(typed);
            }
            fixture.key(Key::Enter, Modifiers::NONE).settle();
            let mut params = json!({"glyph": "A", "layer": "m01", "anchor": "top"});
            params.as_object_mut().expect("an object").extend(expected.as_object().cloned().unwrap_or_default());
            assert_eq!(*posted.borrow(), vec![Msg::run("anchor.setExpressions", params)], "{label}");
        }
    }
}
