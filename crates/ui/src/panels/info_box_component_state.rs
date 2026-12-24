//! The second half of the component part of the Info box: what the selected components are and where they draw from.
//!
//! | Control | Runs |
//! |---|---|
//! | Align Automatically | `component.enableAutomaticAlignment`, `component.disableAutomaticAlignment` |
//! | Lock | `component.lock`, `component.unlock` |
//! | Decompose | `component.decompose` |
//! | Flatten, only on a component of a glyph made of components | `component.flatten` |
//! | Drawn From, for one component whose glyph has several layers | `component.setInstanceLocation` with that layer |
//! | one field per axis, for one component that is not smart | `component.setInstanceLocation` with the location; an emptied field takes its axis away |
//!
//! Each acts on the selected components it can change and is greyed out, with the reason as its tooltip, when there are
//! none. Decompose needs every selected component unlocked.

use craft::behavior::Mixed;
use craft::ui::buttons::Button;
use craft::ui::choice::Checkbox;
use craft::ui::contract::{Bind, Entry, Props as _, Show as _, ShowContainer as _};
use craft::ui::layout_components::Row;
use craft::ui::pickers::Select;
use craft::ui::runtime::env::{Env, Label};
use craft::ui::text::NumberField;
use egui::Ui;
use serde_json::{Map, Value, json};

use super::widgets::{self, NumberEdit};
use crate::app::Msg;
use crate::app::models::component_state::ComponentSource;
use crate::app::models::components::ComponentBox;

craft::ui::words! {
    /// The words of the component state controls.
    pub struct ComponentStateWords {
        align: "glyphcraftComponentState.align" = "Align Automatically";
        align_tip: "glyphcraftComponentState.alignTip" = "Place the component by its anchors and side bearings";
        align_none: "glyphcraftComponentState.alignNone" = "Unlock the component first, or turn automatic alignment on for the font";
        lock: "glyphcraftComponentState.lock" = "Lock";
        lock_tip: "glyphcraftComponentState.lockTip" = "Keep the component from being moved or decomposed until it is unlocked";
        lock_none: "glyphcraftComponentState.lockNone" = "An automatically aligned component cannot be locked: turn its alignment off first";
        decompose: "glyphcraftComponentState.decompose" = "Decompose";
        decompose_tip: "glyphcraftComponentState.decomposeTip" = "Replace the component with the paths and components of its glyph";
        decompose_locked: "glyphcraftComponentState.decomposeLocked" = "Unlock the component to decompose it";
        flatten: "glyphcraftComponentState.flatten" = "Flatten";
        flatten_tip: "glyphcraftComponentState.flattenTip" = "Replace the component with the innermost components it is built from";
        source: "glyphcraftComponentState.source" = "Drawn From";
        source_tip: "glyphcraftComponentState.sourceTip" = "The layer of the glyph that the component shows; a position on an axis goes before it";
        follow: "glyphcraftComponentState.follow" = "Same Master";
        axis_tip: "glyphcraftComponentState.axisTip" = "Show the glyph interpolated at this position on the axis; empty follows the layer";
    }
}

pub fn view(ui: &mut Ui, b: &ComponentBox, sent: &mut Vec<Msg>) {
    let words = Env::of(ui).words::<ComponentStateWords>();
    let state = &b.state;
    let run = |sent: &mut Vec<Msg>, id: &str, components: &[usize]| {
        sent.push(Msg::run(id, json!({"glyph": b.glyph, "layer": b.layer, "components": components})));
    };
    let _ = Row::new().id_salt("state").show(ui, |ui, _| {
        let align = Switch {
            label: &words.align,
            tip: &words.align_tip,
            none: &words.align_none,
            on: &state.aligned,
            off: &state.alignable,
            count: state.count,
        };
        if let Some(on) = align.show(ui) {
            if on {
                run(sent, "component.enableAutomaticAlignment", &state.alignable);
            } else {
                run(sent, "component.disableAutomaticAlignment", &state.aligned);
            }
        }
        let lock =
            Switch { label: &words.lock, tip: &words.lock_tip, none: &words.lock_none, on: &state.locked, off: &state.lockable, count: state.count };
        if let Some(on) = lock.show(ui) {
            if on {
                run(sent, "component.lock", &state.lockable);
            } else {
                run(sent, "component.unlock", &state.locked);
            }
        }
    });
    let _ = Row::new().id_salt("stateActions").show(ui, |ui, _| {
        let free = state.locked.is_empty();
        let tip = if free { &words.decompose_tip } else { &words.decompose_locked };
        if Button::new(words.decompose.clone()).tooltip(tip.clone()).enabled(free).show(ui).clicked() && free {
            run(sent, "component.decompose", &b.components);
        }
        if !state.nested.is_empty() && Button::new(words.flatten.clone()).tooltip(words.flatten_tip.clone()).show(ui).clicked() {
            run(sent, "component.flatten", &state.nested);
        }
    });
    if let Some(source) = &state.source {
        source_part(ui, &words, b, source, sent);
    }
}

/// A checkbox over the components that are something (`on`) and those that can become it (`off`).
struct Switch<'a> {
    label: &'a Label,
    tip: &'a Label,
    /// The tooltip while no component can change.
    none: &'a Label,
    on: &'a [usize],
    off: &'a [usize],
    count: usize,
}

impl Switch<'_> {
    /// What the person set, when there is a component to set it on.
    fn show(&self, ui: &mut Ui) -> Option<bool> {
        let shown = match self.on.len() {
            0 => Mixed::Same(false),
            n if n == self.count => Mixed::Same(true),
            _ => Mixed::Mixed,
        };
        let enabled = !(self.on.is_empty() && self.off.is_empty());
        let tip = if enabled { self.tip } else { self.none };
        let out = Checkbox::new(Bind::given(shown)).label(self.label.clone()).tooltip(tip.clone()).enabled(enabled).show(ui);
        let on = out.events.committed().copied()?;
        // A mixed box ticks: with none to turn on, it turns the others off.
        let on = on && !self.off.is_empty();
        (enabled && (on || !self.on.is_empty())).then_some(on)
    }
}

/// What the one component of `b` is drawn from: a layer of its glyph, or a place on the axes.
pub fn source(ui: &mut Ui, b: &ComponentBox, sent: &mut Vec<Msg>) {
    if let Some(source) = &b.state.source {
        source_part(ui, &Env::of(ui).words::<ComponentStateWords>(), b, source, sent);
    }
}

fn source_part(ui: &mut Ui, words: &ComponentStateWords, b: &ComponentBox, s: &ComponentSource, sent: &mut Vec<Msg>) {
    let set = |sent: &mut Vec<Msg>, key: &str, value: Value| {
        let mut m = Map::new();
        m.insert("glyph".into(), json!(b.glyph));
        m.insert("layer".into(), json!(b.layer));
        m.insert("component".into(), json!(s.component));
        m.insert(key.into(), value);
        sent.push(Msg::run("component.setInstanceLocation", Value::Object(m)));
    };
    if s.layers.len() > 1 || !s.pinned.is_empty() {
        let mut entries = vec![Entry::new(String::new(), words.follow.clone())];
        entries.extend(s.layers.iter().map(|l| Entry::new(l.id.clone(), l.label.clone())));
        let picked = widgets::labelled(ui, &words.source, |ui| {
            let menu = Select::new(words.source.clone(), Bind::given(s.pinned.clone()), &entries).tooltip(words.source_tip.clone());
            menu.show(ui).events.committed().cloned()
        });
        if let Some(Some(id)) = picked
            && id != s.pinned
        {
            set(sent, "layerName", json!(id));
        }
    }
    for (at, axis) in s.axes.iter().enumerate() {
        let label = Label::from(axis.name.clone());
        let edit = widgets::labelled(ui, &label, |ui| {
            let field = NumberField::new(label.clone(), Bind::given(axis.value)).tooltip(words.axis_tip.clone()).id_salt(("axis", at));
            widgets::clearable(ui, field, axis.value)
        });
        let value = match edit.flatten() {
            Some(NumberEdit::Set(n)) => Some(n),
            Some(NumberEdit::Clear) => None,
            None => continue,
        };
        let mut location: Map<String, Value> = s.axes.iter().filter_map(|a| Some((a.tag.clone(), json!(a.value?)))).collect();
        match value {
            Some(n) => {
                location.insert(axis.tag.clone(), json!(n));
            }
            None => {
                location.remove(&axis.tag);
            }
        }
        set(sent, "location", Value::Object(location));
    }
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
    use crate::app::models::component_state::{ComponentSource, ComponentState, SourceAxis};
    use crate::app::models::components::ComponentBox;

    fn posted_after(state: ComponentState, act: impl Fn(&mut Fixture)) -> Vec<Msg> {
        let b = ComponentBox { glyph: "Aacute".into(), layer: "m01".into(), components: vec![1, 2], state, ..Default::default() };
        let posted = Rc::new(RefCell::new(Vec::new()));
        let seen = Rc::clone(&posted);
        let mut fixture = Fixture::new(move |ui| {
            let mut sent = Vec::new();
            view(ui, &b, &mut sent);
            seen.borrow_mut().extend(sent);
        });
        fixture.settle();
        act(&mut fixture);
        posted.borrow().clone()
    }

    /// Each control acts on the components it can change, and on none when it cannot change any.
    #[test]
    fn controls_act_on_the_components_they_can_change() {
        let free = ComponentState { count: 2, lockable: vec![1, 2], alignable: vec![1, 2], nested: vec![2], ..Default::default() };
        let locked = ComponentState { count: 2, locked: vec![1, 2], ..Default::default() };
        let aligned = ComponentState { count: 2, aligned: vec![1, 2], ..Default::default() };
        let one_locked = ComponentState { count: 2, locked: vec![1], lockable: vec![2], alignable: vec![2], ..Default::default() };
        for (state, control, expected) in [
            (&free, "Align Automatically", Some(("component.enableAutomaticAlignment", vec![1, 2]))),
            (&free, "Lock", Some(("component.lock", vec![1, 2]))),
            (&free, "Decompose", Some(("component.decompose", vec![1, 2]))),
            (&free, "Flatten", Some(("component.flatten", vec![2]))),
            (&locked, "Align Automatically", None),
            (&locked, "Lock", Some(("component.unlock", vec![1, 2]))),
            (&locked, "Decompose", None),
            (&aligned, "Align Automatically", Some(("component.disableAutomaticAlignment", vec![1, 2]))),
            (&aligned, "Lock", None),
            (&one_locked, "Lock", Some(("component.lock", vec![2]))),
        ] {
            let posted = posted_after(state.clone(), |f| {
                let found = f.by_label(control).unwrap_or_else(|| panic!("the {control} control"));
                f.click(&found).settle();
            });
            let expected: Vec<Msg> =
                expected.map(|(id, list)| Msg::run(id, json!({"glyph": "Aacute", "layer": "m01", "components": list}))).into_iter().collect();
            assert_eq!(posted, expected, "{control} on {state:?}");
        }
    }

    /// A position typed for one axis keeps the component's positions on the others.
    #[test]
    fn an_axis_field_keeps_the_other_axes() {
        let axis = |tag: &str, name: &str, value| SourceAxis { tag: tag.into(), name: name.into(), value };
        let source =
            ComponentSource { component: 1, axes: vec![axis("wght", "Weight", Some(400.0)), axis("wdth", "Width", None)], ..Default::default() };
        let state = ComponentState { count: 1, source: Some(source), ..Default::default() };
        let posted = posted_after(state, |f| {
            let field = f.by_label("Width").expect("the Width field");
            f.click(&field).key(Key::A, Modifiers::COMMAND).type_text("80").key(Key::Enter, Modifiers::NONE).settle();
        });
        let params = json!({"glyph": "Aacute", "layer": "m01", "component": 1, "location": {"wght": 400.0, "wdth": 80.0}});
        assert_eq!(posted, vec![Msg::run("component.setInstanceLocation", params)]);
    }
}
