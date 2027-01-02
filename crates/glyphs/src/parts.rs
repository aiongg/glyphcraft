//! 5.2.6 The components of the font for the sidebar: the glyphs that only serve as parts of others, by kind.

use std::rc::Rc;

use glyphcraft_kit::controls::list_row;
use glyphcraft_kit::tongue::{Label, ours, own};
use glyphcraft_kit::{Cx, Ui, Value, count, fill, json, size};
use glyphcraft_widgets::Asked;

use crate::shown::capital;
use crate::sidebar::{name_and_count, number};

/// How far the components stand in under their kind.
const INDENT: f32 = 26.0;

/// One component.
pub(crate) struct Part {
    name: String,
    /// How many glyphs of the font need it.
    needed: u64,
    drawn: bool,
}

pub(crate) struct Group {
    /// As the engine names it.
    pub kind: String,
    pub parts: Vec<Part>,
}

#[derive(Default)]
pub(crate) struct Parts {
    asked: Asked,
    from: Option<Rc<Value>>,
    groups: Vec<Group>,
    /// The font and its state in which components were looked for, and whether it has any.
    any: Option<((u64, u64), bool)>,
}

/// The components of all kinds, in the order chosen.
pub(crate) fn ask(ui: &Ui, cx: &Cx<'_>, asked: &Asked) -> Option<Rc<Value>> {
    let order = if cx.stand.overview.components_by_name { "name" } else { "useful" };
    asked.get(ui, cx, "glyph.listComponents", &json!({ "order": order })).map(|answer| answer.value)
}

fn groups(answer: &Value) -> impl Iterator<Item = (&str, &Vec<Value>)> {
    let groups = answer.get("groups").and_then(Value::as_array).into_iter().flatten();
    groups.filter_map(|group| Some((group.get("kind")?.as_str()?, group.get("glyphs")?.as_array()?)))
}

/// The names of the components of a kind, in the order of the answer.
pub(crate) fn names<'a>(answer: &'a Value, kind: &'a str) -> impl Iterator<Item = &'a str> {
    let own = groups(answer).filter(move |(own, _)| *own == kind);
    own.flat_map(|(_, glyphs)| glyphs).filter_map(|glyph| glyph.get("glyph")?.as_str())
}

/// What a kind is called in the sidebar.
pub(crate) fn label(kind: &str) -> Label<'static> {
    match kind {
        "serifs" => "Corner Components".into(),
        "strokeEnds" => "Cap Components".into(),
        "characters" => "Parts of Characters".into(),
        kind => ours(capital(kind)),
    }
}

fn part(value: &Value) -> Option<Part> {
    Some(Part {
        name: value.get("glyph")?.as_str()?.to_owned(),
        needed: value.get("neededBy").and_then(Value::as_u64).unwrap_or(0),
        drawn: value.get("drawn").and_then(Value::as_bool).unwrap_or(true),
    })
}

impl Parts {
    /// Whether the section has something to show. A kind that is selected stays when its last component is gone, so that it can
    /// be let go.
    pub fn any(&mut self, cx: &Cx<'_>) -> bool {
        let Some(doc) = cx.doc() else { return false };
        let now = (doc.id, doc.revision);
        let any = match self.any {
            Some((of, any)) if of == now => any,
            _ => doc.font.glyphs.iter().any(|glyph| glyph.name.len() > 1 && glyph.name.starts_with('_') && glyph.unicodes.is_empty()),
        };
        self.any = Some((now, any));
        any || cx.stand.overview.components.is_some()
    }

    pub fn read(&mut self, ui: &Ui, cx: &Cx<'_>) {
        let Some(answer) = ask(ui, cx, &self.asked) else {
            self.groups.clear();
            self.from = None;
            return;
        };
        if self.from.as_ref().is_none_or(|from| !Rc::ptr_eq(from, &answer)) {
            let group = |(kind, glyphs): (&str, &Vec<Value>)| Group { kind: kind.to_owned(), parts: glyphs.iter().filter_map(part).collect() };
            self.groups = groups(&answer).map(group).collect();
            self.from = Some(answer);
        }
        if let Some(kind) = &cx.stand.overview.components
            && self.groups.iter().all(|group| group.kind != *kind)
        {
            self.groups.push(Group { kind: kind.clone(), parts: Vec::new() });
        }
    }

    /// The kinds. An empty one is there only while it is selected.
    pub fn groups(&self, cx: &Cx<'_>) -> impl Iterator<Item = &Group> {
        let chosen = cx.stand.overview.components.clone();
        self.groups.iter().filter(move |group| !group.parts.is_empty() || chosen.as_ref() == Some(&group.kind))
    }
}

/// A click shows the components of the kind alone; with ⌘ they narrow what is shown.
pub(crate) fn choose(ui: &Ui, cx: &Cx<'_>, kind: &str, chosen: bool) {
    let add = ui.input(|input| input.modifiers.command);
    let kind = kind.to_owned();
    cx.desk(move |_, stand| {
        if !add {
            stand.overview.show_all();
        }
        stand.overview.components = (!(add && chosen)).then_some(kind);
    });
}

/// The row of one component. A click shows its kind and selects it there.
pub(crate) fn row(ui: &mut Ui, cx: &Cx<'_>, kind: &str, part: &Part) {
    let room = egui::vec2(ui.available_width(), size::control());
    // A font can have thousands of them.
    if !ui.is_rect_visible(egui::Rect::from_min_size(ui.cursor().min, room)) {
        ui.allocate_space(room);
        return;
    }
    let (rect, response) = list_row(ui, ("component", &part.name), cx.stand.picked.contains(&part.name), size::control());
    name_and_count(ui, rect, rect.left() + INDENT, &own(&part.name), &number(part.needed));
    let needed = match part.needed {
        0 => Label::from("no glyph needs it"),
        many => count!(usize::try_from(many).unwrap_or(usize::MAX), "{n} glyph needs it", "{n} glyphs need it"),
    };
    let told = if part.drawn {
        fill!("{name}: {needed}", name = part.name, needed)
    } else {
        fill!("{name}: {needed}, not drawn yet", name = part.name, needed)
    };
    let response = response.on_hover_text(told.shown());
    if response.clicked() {
        let (kind, name) = (kind.to_owned(), part.name.clone());
        cx.desk(move |_, stand| {
            stand.overview.show_all();
            stand.overview.components = Some(kind);
            stand.picked = std::iter::once(name).collect();
        });
    }
}
