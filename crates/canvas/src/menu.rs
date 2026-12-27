//! 21.2.1 to 21.2.12 The menus at a right click: on a node, an outline, a component, an accent, a guide, a note, beside the
//! drawing, on another letter and between two letters. The rows and their order are the feature list's. What a row can do with
//! what was clicked says the engine (`contextMenu.items`); a row that doesn't apply there is left out.

use std::sync::OnceLock;

use egui::{Context, PointerButton, Response, Ui, ViewportCommand};
use glyphcraft_editing::marks::ps_marks;
use glyphcraft_editing::target::EditTarget;
use glyphcraft_geom::Point;
use glyphcraft_kit::engine::Session;
use glyphcraft_kit::engine::model::attach::used_glyph;
use glyphcraft_kit::engine::model::{Font, LayerSide, Shape};
use glyphcraft_kit::list::{self, Node};
use glyphcraft_kit::menu::{context_menu, menu_check, menu_line, menu_row, submenu};
use glyphcraft_kit::{Caret, Cx, Front, Place, Stand, Tool, Value, View, json, plain};
use glyphcraft_tools::hint_drag::HintLayout;
use glyphcraft_tools::hit::{Hit, hit_test_with_corners};
use glyphcraft_tools::selection::path_points;
use glyphcraft_tools::{Item, Scene, Selection};
use glyphcraft_widgets::acting::users;
use glyphcraft_widgets::color_rows::color_rows;

use crate::hand::{Held, NEAR, note_at};
use crate::naming::Naming;
use crate::{GUIDES, HINTS, NOTES, Page, sided};

/// How near to the place between two letters a click means the pair, in points.
const PAIR: f64 = 6.0;
/// The most rows of serifs, brushes and the like.
const PARTS: usize = 100;
const MENUS: [&str; 12] = ["21.2.1", "21.2.2", "21.2.3", "21.2.4", "21.2.5", "21.2.6", "21.2.7", "21.2.8", "21.2.9", "21.2.10", "21.2.11", "21.2.12"];

/// The rows of a menu, read once: each reading keeps the ids it makes.
fn rows_of(number: &str) -> &'static [Node] {
    static ROWS: OnceLock<Vec<Vec<Node>>> = OnceLock::new();
    let rows = ROWS.get_or_init(|| MENUS.iter().map(|id| list::context_menu(id).map(|menu| menu.rows).unwrap_or_default()).collect());
    MENUS.iter().position(|id| *id == number).and_then(|at| rows.get(at)).map(Vec::as_slice).unwrap_or_default()
}

/// What was right-clicked.
#[derive(Clone, Debug, Default)]
pub(crate) struct Right {
    /// The menu in the feature list.
    number: &'static str,
    glyph: String,
    layer: String,
    side: LayerSide,
    /// The master of the line.
    master: String,
    /// The place in units of the letter.
    at: Point,
    /// The letter in the line, for the menus of the text.
    place: Option<Place>,
    /// The component's own glyph, or the serif's.
    part: Option<String>,
    /// The node that makes a corner between the masters.
    kink: Option<[usize; 2]>,
    /// What the engine says about the rows.
    items: Value,
}

impl Right {
    fn item(&self, command: &str) -> Option<&Value> {
        let sections = self.items.get("sections")?.as_array()?;
        let mut items = sections.iter().filter_map(|section| section.get("items")?.as_array()).flatten();
        items.find(|item| item.get("command").and_then(Value::as_str) == Some(command))
    }
}

/// What a row does.
enum Act {
    /// A row of the menu Edit.
    Wish(&'static str),
    Steps(Vec<Value>),
    Run(&'static str, Value),
    /// The font's serifs, brushes and so on: the start of their names, the command and the parameter that takes the name.
    Parts(&'static str, Value, &'static str, &'static str),
    AddAnchor,
    /// These glyphs in a new tab.
    Open(Vec<String>),
    Dialog(&'static str),
    /// Copy Attributes and Paste Attributes.
    Take(Value),
    Colors,
    Form(&'static str),
    Letters(Clip),
    Rows(Vec<Option<Line>>),
}

#[derive(Clone, Copy)]
enum Clip {
    Cut,
    Copy,
    Paste,
    Delete,
}

struct Line {
    label: String,
    /// `None`: gray.
    act: Option<Act>,
    checked: Option<bool>,
}

fn line(label: impl Into<String>, act: Option<Act>) -> Option<Line> {
    Some(Line { label: label.into(), act, checked: None })
}

/// Finds what lies under a right click and selects it, and shows the menu.
pub(crate) fn show(ui: &mut Ui, response: &Response, page: &Page<'_>, held: &Held) {
    let cx = page.cx;
    let pressed = ui.input(|input| input.pointer.button_pressed(PointerButton::Secondary).then(|| input.pointer.interact_pos()).flatten());
    if let Some(at) = pressed.filter(|at| response.contains_pointer() && page.room.contains(*at)) {
        held.borrow_mut().right = None;
        let (x, y) = page.canvas(at);
        if cx.tool() == Tool::Text {
            text_clicked(page, held, x, y);
        } else {
            letter_clicked(page, held, (x, y), at);
        }
        ui.ctx().request_repaint();
    }
    let right = held.borrow().right.clone();
    let Some(right) = right else { return };
    let ctx = ui.ctx().clone();
    context_menu(ui, response, "Canvas", |ui| {
        let copied = held.borrow().attributes.clone();
        let nodes = rows_of(right.number);
        let lines = tidy(nodes.iter().filter_map(|node| match node {
            Node::Line => Some(None),
            Node::Row(row) => row_of(cx, &right, row, ui.input(|input| input.modifiers.alt), copied.as_deref()).map(Some),
        }));
        draw(ui, &ctx, page, held, &right, &lines);
    });
}

/// Without a line at the start or the end, and never two together.
fn tidy(lines: impl Iterator<Item = Option<Line>>) -> Vec<Option<Line>> {
    let mut out: Vec<Option<Line>> = Vec::new();
    for line in lines {
        if line.is_some() || out.last().is_some_and(Option::is_some) {
            out.push(line);
        }
    }
    if out.last().is_some_and(Option::is_none) {
        out.pop();
    }
    out
}

/// With the Text tool: the pair at the cursor, or the letter under the pointer.
fn text_clicked(page: &Page<'_>, held: &Held, x: f64, y: f64) {
    let Some((line, at)) = page.plan.gap_at(x, y) else { return };
    let between = page.plan.caret(line, at).is_some_and(|(gap, _)| (gap - x).abs() * page.camera.scale <= PAIR);
    let place = page.plan.letter_at(x, y);
    let caret = match place.filter(|_| !between) {
        // The letter is the one before the cursor then, so that what is pasted follows it.
        Some(place) => Caret { line: place.line, at: place.letter.saturating_add(1) },
        None => Caret { line, at },
    };
    page.cx.change_tab(move |tab| tab.set_caret(caret));
    let found = match place.filter(|_| !between) {
        Some(place) => other(page, place),
        None => Some(Right { number: "21.2.12", ..Right::default() }),
    };
    held.borrow_mut().right = found;
}

/// The menu of a letter that isn't open.
fn other(page: &Page<'_>, place: Place) -> Option<Right> {
    let (row, letter) = page.plan.letter(place)?;
    Some(Right {
        number: "21.2.11",
        glyph: letter.glyph.clone(),
        layer: row.master.clone(),
        master: row.master.clone(),
        place: Some(place),
        ..Right::default()
    })
}

fn letter_clicked(page: &Page<'_>, held: &Held, (x, y): (f64, f64), at: egui::Pos2) {
    let cx = page.cx;
    let under = page.plan.letter_at(x, y);
    let open = cx.tab().and_then(|tab| tab.open_place());
    let elsewhere = under.filter(|place| Some(*place) != open);
    let Some((row, letter)) = open.and_then(|open| page.plan.letter(open)) else {
        held.borrow_mut().right = elsewhere.and_then(|place| other(page, place));
        return;
    };
    let origin = page.screen(letter.x, letter.baseline);
    let view = glyphcraft_tools::View::new(row.scale * page.camera.scale, Point::new(f64::from(origin.x), f64::from(origin.y)));
    let at = view.to_font(Point::new(f64::from(at.x), f64::from(at.y)));
    let (glyph, master, (layer, side)) = (letter.glyph.clone(), row.master.clone(), page.drawing(row));
    let elsewhere = elsewhere.and_then(|place| other(page, place));
    let held = std::rc::Rc::clone(held);
    cx.work(move |session, desk, stand| {
        let mut hand = held.borrow_mut();
        if hand.busy {
            return None;
        }
        let Front::Tab(id) = stand.front else { return None };
        let tab = desk.tab_mut(id)?;
        let mut right = Right { glyph, layer, side, master, at, ..Right::default() };
        let mut selection = tab.selection.clone();
        match under_pointer(session, stand, &mut right, &mut selection, &view, hand.focus.clone()) {
            Ok(true) => {}
            Ok(false) => {
                if elsewhere.is_some() {
                    hand.right = elsewhere;
                    return None;
                }
            }
            Err(e) => return Some(e),
        }
        let target = EditTarget {
            glyph: Some(right.glyph.clone()),
            layer: Some(right.layer.clone()),
            master: Some(right.master.clone()),
            side: right.side,
            focus: None,
        };
        tab.selection = hand.take_selection(session, target, view, selection);
        hand.right = Some(right);
        None
    });
}

/// Fills in what lies at `right.at` and what the engine offers for it. `false` when nothing lies there.
fn under_pointer(
    session: &mut Session,
    stand: &Stand,
    right: &mut Right,
    selection: &mut Selection,
    view: &glyphcraft_tools::View,
    focus: Option<Vec<usize>>,
) -> Result<bool, String> {
    let edited = EditTarget {
        glyph: Some(right.glyph.clone()),
        layer: Some(right.layer.clone()),
        master: Some(right.master.clone()),
        side: right.side,
        focus: None,
    };
    // The label of a hint lies beside the drawing and is asked first, as with the Select tool.
    let hint = ps_marks(session, &edited, stand.on.contains(HINTS), HintLayout::default()).hit(view, right.at, NEAR);
    let data = session.glyph_data().ok();
    let font = session.font().map_err(|e| plain(&e))?;
    let Some(mut scene) = Scene::from_font_side(font, data.as_deref(), &right.glyph, Some(&right.layer), right.side) else {
        return Ok(false);
    };
    scene.guides_shown = stand.on.contains(GUIDES);
    scene.focus.clone_from(&focus);
    let hit = hit_test_with_corners(&scene, view, right.at, NEAR);
    // A note is taken like with the Select tool: what lies on the outline comes first.
    let hit = hit.filter(|_| hint.is_none());
    let note = note_at(&scene.layer, view, right.at, selection).filter(|_| hint.is_none() && hit.is_none() && stand.on.contains(NOTES));
    if let Some(note) = note {
        if !selection.contains(&Item::Annotation(note)) {
            *selection = Selection::from_items([Item::Annotation(note)]);
        }
        right.number = "21.2.9";
        return Ok(true);
    }
    if let Some(hint) = &hint {
        if !selection.contains(&Item::Hint(hint.index)) {
            *selection = Selection::from_items([Item::Hint(hint.index)]);
        }
        right.number = "21.2.7";
    } else if let Some(hit) = &hit {
        if !hit.selected_in(selection) {
            *selection = match hit.hit {
                Hit::Segment { shape, .. } => path_points(&scene, shape),
                _ => Selection::from_items(hit.items()),
            };
        }
        right.number = match &hit.hit {
            Hit::Node { .. } | Hit::Handle { .. } | Hit::Implied { .. } | Hit::ExtraNode { .. } => "21.2.1",
            Hit::Segment { .. } => "21.2.2",
            Hit::Component { .. } => "21.2.3",
            Hit::Attachment { .. } => "21.2.4",
            Hit::Anchor { .. } => "21.2.5",
            Hit::Guide { .. } => "21.2.6",
        };
        right.part = match &hit.hit {
            Hit::Component { shape } => match scene.layer.shapes.get(*shape) {
                Some(Shape::Component(component)) => Some(component.glyph.to_string()),
                _ => None,
            },
            Hit::Attachment { hint } => scene.layer.info.hints.get(*hint).and_then(used_glyph).map(|(_, name)| name.to_owned()),
            _ => None,
        };
        if matches!(hit.hit, Hit::Node { .. } | Hit::Handle { .. }) {
            right.at = hit.at;
        }
    } else {
        right.number = "21.2.10";
        *selection = Selection::new();
    }
    let question = json!({
        "glyph": right.glyph, "layer": right.layer, "selection": json!(selection),
        "at": [right.at.x, right.at.y], "tool": "select", "hintsShown": true,
    });
    let mut question = sided(question, right.side);
    if let Some(map) = question.as_object_mut() {
        if let Some(hit) = &hit {
            let mut object = json!(hit.hit);
            if let Some(object) = object.as_object_mut() {
                object.insert("at".to_owned(), json!([hit.at.x, hit.at.y]));
            }
            map.insert("object".to_owned(), object);
        }
        if let Some(hint) = &hint {
            map.insert("object".to_owned(), json!({ "kind": "hint", "index": hint.index }));
        }
        if let Some(focus) = focus {
            map.insert("focus".to_owned(), json!(focus));
        }
    }
    drop(scene);
    if let Some(Hit::Node { shape, node }) =
        hit.as_ref().map(|hit| &hit.hit).filter(|_| right.layer == right.master && right.side == LayerSide::Foreground)
    {
        let kinks = session.query("interpolation.kinks", &json!({ "glyphs": [right.glyph] })).unwrap_or_default();
        let kinks = kinks.get("glyphs").and_then(|glyphs| glyphs.get(0)).and_then(|glyph| glyph.get("kinks")).and_then(Value::as_array).cloned();
        let here = |kink: &Value| kink.get("shape") == Some(&json!(shape)) && kink.get("node") == Some(&json!(node));
        right.kink = kinks.unwrap_or_default().iter().any(here).then_some([*shape, *node]);
    }
    right.items = session.query("contextMenu.items", &question).map_err(|e| plain(&e))?;
    Ok(hit.is_some() || hint.is_some())
}

/// The commands behind a row, with the one for every master. The first that applies counts.
const COMMANDS: [(&str, &[(&str, &str)], Option<&str>); 18] = [
    ("make-node-first", &[("path.makeNodeFirst", "")], Some("path.makeNodeFirstInAllMasters")),
    ("open-corner", &[("path.openCorner", "")], Some("path.openCornerInAllMasters")),
    ("sharpen-corner", &[("path.sharpenCorner", "")], None),
    ("connect-nodes", &[("path.connectNodes", "")], Some("path.connectNodesInAllMasters")),
    ("reconnect-nodes", &[("path.reconnectNodes", "")], Some("path.reconnectNodesInAllMasters")),
    ("add-horizontal-hint", &[("hint.ps.addHorizontalHint", "")], None),
    ("add-vertical-hint", &[("hint.ps.addVerticalHint", "")], None),
    ("make-ghost-hint", &[("hint.ps.makeGhostHint", "")], None),
    ("reverse-contours", &[("path.reverseContours", "")], None),
    ("close-open-paths", &[("path.closeOpenPaths", "")], Some("path.closeOpenPathsInAllMasters")),
    ("add-width-point", &[("path.addPenPoint", "")], None),
    ("expand-outline", &[("path.expandOutline", "")], Some("path.expandOutlineForAllMasters")),
    ("focus-on-selected-paths", &[("path.focusOnSelectedPath", "")], None),
    ("clear-focus-on-paths", &[("path.clearFocusOnPaths", "")], None),
    (
        "disable-automatic-alignment",
        &[("component.disableAutomaticAlignment", ""), ("component.enableAutomaticAlignment", "Enable Automatic Alignment")],
        None,
    ),
    ("make-global-guide", &[("guide.makeGlobal", ""), ("guide.makeLocal", "Make Local Guide")], None),
    ("add-guide", &[("guide.add", "")], Some("guide.addGlobal")),
    (
        "decompose",
        &[
            ("cornerComponent.decompose", ""),
            ("capComponent.decompose", ""),
            ("segmentComponent.decompose", ""),
            ("brush.decompose", ""),
            ("component.decompose", ""),
        ],
        None,
    ),
];

/// Lock and Unlock, by the menu.
const LOCKS: [(&str, &[(&str, &str)]); 3] = [
    ("21.2.2", &[("path.unlockPath", "Unlock"), ("path.lockPath", "")]),
    ("21.2.3", &[("component.unlock", "Unlock"), ("path.unlockPath", "Unlock"), ("component.lock", ""), ("path.lockPath", "")]),
    ("21.2.6", &[("guide.unlock", "Unlock"), ("guide.lock", "")]),
];

fn steps(item: &Value) -> Option<Act> {
    let enabled = item.get("enabled").and_then(Value::as_bool) == Some(true);
    item.get("steps").and_then(Value::as_array).filter(|_| enabled).map(|steps| Act::Steps(steps.clone()))
}

/// The first of `commands` that can be used here, under its own label or the row's.
fn offered(right: &Right, label: &str, commands: &[(&str, &str)]) -> Option<Line> {
    let (act, own) = commands.iter().find_map(|(command, own)| Some((right.item(command).and_then(steps)?, *own)))?;
    line(if own.is_empty() { label } else { own }, Some(act))
}

fn row_of(cx: &Cx<'_>, right: &Right, row: &'static list::MenuRow, alt: bool, copied: Option<&str>) -> Option<Line> {
    let slug = row.id.rsplit('.').next().unwrap_or("");
    let text = matches!(right.number, "21.2.11" | "21.2.12");
    let glyph = &right.glyph;
    let font = cx.font()?;
    if row.later {
        return None;
    }
    if text {
        return text_row(cx, right, row, slug);
    }
    if let Some((_, commands, every)) = COMMANDS.iter().find(|(own, ..)| *own == slug) {
        if let Some(item) = every.filter(|_| alt).and_then(|every| right.item(every)) {
            let label = if slug == "add-guide" { "Add Global Guide".to_owned() } else { format!("{} in All Masters", row.label) };
            return line(label, steps(item));
        }
        // The engine takes one node for all of its path.
        let two = |right: &Right| {
            right.items.get("selection").and_then(|selection| selection.get("points")?.as_array()).is_some_and(|points| points.len() > 1)
        };
        if slug == "reconnect-nodes" && !two(right) {
            return None;
        }
        return offered(right, row.label, commands);
    }
    let targets = |text: Option<&str>| {
        let mut question = right.items.get("selection").cloned().unwrap_or_default();
        if let Some(map) = question.as_object_mut() {
            map.retain(|key, _| matches!(key.as_str(), "points" | "shapes"));
            map.insert("glyph".to_owned(), json!(glyph));
            map.insert("layer".to_owned(), json!(right.layer));
            if right.side == LayerSide::Background {
                map.insert("side".to_owned(), json!(right.side.as_str()));
            }
            if let Some(text) = text {
                map.insert("text".to_owned(), json!(text));
            }
        }
        question
    };
    match slug {
        "cut" => line(row.label, Some(Act::Wish("edit.cut"))),
        "copy" => line(row.label, Some(Act::Wish("edit.copy"))),
        "paste" => line(row.label, Some(Act::Wish("edit.paste"))),
        "delete" => line(row.label, Some(Act::Wish("edit.delete"))),
        "smooth-between-masters" => {
            right.kink.and_then(|node| line(row.label, Some(Act::Run("interpolation.repairKinks", json!({ "glyph": glyph, "point": node })))))
        }
        "add-serif" => parts(right, row.label, "cornerComponent.add", "_corner.", "corner"),
        "add-stroke-end" => parts(right, row.label, "capComponent.add", "_cap.", "cap"),
        "add-segment" => parts(right, row.label, "segmentComponent.add", "_segment.", "segmentGlyph"),
        "add-brush" => parts(right, row.label, "brush.add", "_brush.", "brush"),
        "add-anchor" => line(row.label, (!is_locked(font, glyph)).then_some(Act::AddAnchor)),
        "guide-scope" => {
            // Only a global guide has one.
            right.item("guide.makeLocal").and_then(|_| line(row.label, Some(Act::Dialog("23.1.6"))))
        }
        "create-component-from-selection" => line(row.label, Some(Act::Dialog("23.2.8"))),
        "same-change-in-other-glyphs" => line(row.label, None),
        "copy-attributes" => line(row.label, Some(Act::Take(targets(None)))),
        "paste-attributes" => copied.and_then(|text| line(row.label, Some(Act::Run("edit.pasteAttributes", targets(Some(text)))))),
        "show-all-glyphs-that-use-this" => {
            let of = right.part.as_ref().unwrap_or(glyph);
            let found = all_users(font, of);
            // Beside the drawing the row is there only in a glyph that others use.
            (right.part.is_some() || !found.is_empty()).then(|| line(row.label, (!found.is_empty()).then_some(Act::Open(found))))?
        }
        "autohint" => line(row.label, Some(Act::Run("hint.ps.autohintGlyph", json!({ "glyphs": [glyph], "layer": right.layer })))),
        "remove-hints" => {
            let layers = if alt { json!("all") } else { json!([right.layer]) };
            line(row.label, Some(Act::Run("hint.ps.clearGlyphHints", json!({ "glyphs": [glyph], "layers": layers }))))
        }
        "lock" if right.number != "21.2.10" => {
            let offers = LOCKS.iter().find(|(number, _)| *number == right.number).and_then(|(_, commands)| offered(right, row.label, commands));
            // The engine leaves the row out for a path without a component beside it.
            offers.or_else(|| (right.number == "21.2.2").then(|| line(row.label, Some(Act::Run("path.lockPath", targets(None)))))?)
        }
        "export" | "lock" | "color-label" => whole(font, glyph, row.label, slug),
        // The engine has no command for it, or the row belongs to a thing that isn't there.
        _ => None,
    }
}

fn is_locked(font: &Font, glyph: &str) -> bool {
    font.glyph(glyph).is_some_and(|glyph| glyph.info.locked)
}

/// The rows about the whole glyph.
fn whole(font: &Font, name: &str, label: &str, slug: &str) -> Option<Line> {
    let glyph = font.glyph(name)?;
    let (act, checked) = match slug {
        "export" => (Act::Run("glyph.setExport", json!({ "glyphs": [name], "export": !glyph.export })), Some(glyph.export)),
        "lock" => (Act::Run("glyph.toggleLocked", json!({ "glyphs": [name] })), Some(glyph.info.locked)),
        _ => (Act::Colors, None),
    };
    Some(Line { label: label.to_owned(), act: Some(act), checked })
}

fn parts(right: &Right, label: &str, command: &'static str, starts: &'static str, key: &'static str) -> Option<Line> {
    let item = right.item(command).filter(|item| item.get("enabled").and_then(Value::as_bool) == Some(true))?;
    line(label, Some(Act::Parts(command, item.get("params").cloned().unwrap_or_default(), starts, key)))
}

/// Every glyph that has `name` in it, also inside another component, in the order of the font.
fn all_users(font: &Font, name: &str) -> Vec<String> {
    let mut found = std::collections::BTreeSet::new();
    let mut next = vec![name.to_owned()];
    while !next.is_empty() {
        let new: Vec<String> = users(font, &next).into_iter().map(|user| user.glyph.to_owned()).filter(|user| !found.contains(user)).collect();
        found.extend(new.iter().cloned());
        next = new;
    }
    font.glyphs.iter().map(|glyph| glyph.name.to_string()).filter(|glyph| found.contains(glyph)).collect()
}

/// The rows of a letter in the line, and of the place between two.
fn text_row(cx: &Cx<'_>, right: &Right, row: &'static list::MenuRow, slug: &str) -> Option<Line> {
    let font = cx.font()?;
    let glyph = &right.glyph;
    match slug {
        "cut" => line(row.label, Some(Act::Letters(Clip::Cut))),
        "copy" => line(row.label, Some(Act::Letters(Clip::Copy))),
        "delete" => line(row.label, Some(Act::Letters(Clip::Delete))),
        // The clipboard goes to the cursor, which only the Text tool has.
        "paste" => line(row.label, (cx.tool() == Tool::Text).then_some(Act::Letters(Clip::Paste))),
        "add-form" => line(row.label, Some(Act::Rows(form_rows(font, glyph, &row.rows)))),
        "open-in-new-tab" => line(row.label, Some(Act::Open(vec![glyph.clone()]))),
        "show-all-glyphs-that-use-this" => {
            let found = all_users(font, glyph);
            line(row.label, (!found.is_empty()).then_some(Act::Open(found)))
        }
        "autohint" => line(row.label, Some(Act::Run("hint.ps.autohintGlyph", json!({ "glyphs": [glyph], "layer": right.layer })))),
        "remove-hints" => line(row.label, Some(Act::Run("hint.ps.clearGlyphHints", json!({ "glyphs": [glyph], "layers": [right.layer] })))),
        "export" | "lock" | "color-label" => whole(font, glyph, row.label, slug),
        "use-another-form-here" => line(row.label, Some(Act::Dialog("23.3.9"))),
        // Make Ligature needs several letters, which can't be selected in a line yet.
        _ => None,
    }
}

/// The ending of a form that starts as a copy of the letter, by its row.
const COPIES: [(&str, &str); 15] = [
    ("start-of-a-word", "init"),
    ("middle-of-a-word", "medi"),
    ("end-of-a-word", "fina"),
    ("tabular", "tf"),
    ("old-style", "osf"),
    ("tabular-old-style", "tosf"),
    ("lining", "lf"),
    ("capital-form", "case"),
    ("vertical-form", "vert"),
    ("left", "left"),
    ("right", "right"),
    ("top", "top"),
    ("bottom", "bottom"),
    ("middle", "middle"),
    ("around", "around"),
];

/// The small figures: their ending, which is also their feature.
const SMALL: [(&str, &str); 4] =
    [("above-the-fraction-bar", "numr"), ("below-the-fraction-bar", "dnom"), ("superscript", "sups"), ("subscript", "subs")];

fn form_rows(font: &Font, glyph: &str, rows: &'static [Node]) -> Vec<Option<Line>> {
    let rows = rows.iter().filter_map(|node| {
        let Node::Row(row) = node else { return Some(None) };
        if !row.rows.is_empty() {
            return line(row.label, Some(Act::Rows(form_rows(font, glyph, &row.rows)))).map(Some);
        }
        let slug = row.id.rsplit('.').next().unwrap_or("");
        let ending = COPIES.iter().chain(&SMALL).find(|(own, _)| *own == slug).map(|(_, ending)| *ending);
        let act = match slug {
            "other" => Some(Act::Dialog("23.2.1")),
            "small-capital" => Some(Act::Form(slug_of(slug)?)),
            "alternate" => Some(Act::Form(slug_of(slug)?)),
            // A form the font has is not made again.
            _ => ending.filter(|ending| font.glyph(&format!("{glyph}.{ending}")).is_none()).and_then(|_| Some(Act::Form(slug_of(slug)?))),
        };
        line(row.label, act).map(Some)
    });
    tidy(rows)
}

fn slug_of(slug: &str) -> Option<&'static str> {
    let own = ["small-capital", "alternate"];
    COPIES.iter().chain(&SMALL).map(|(own, _)| *own).chain(own).find(|own| *own == slug)
}

/// Makes the form. It stands in the line after its letter, and is open when a drawing tool is on.
fn add_form(cx: &Cx<'_>, right: &Right, form: &'static str) {
    let (name, place) = (right.glyph.clone(), right.place);
    cx.work(move |session, desk, stand| {
        let names = |session: &Session| -> Vec<String> {
            session.font().map(|font| font.glyphs.iter().map(|glyph| glyph.name.to_string()).collect()).unwrap_or_default()
        };
        let before: std::collections::HashSet<String> = names(session).into_iter().collect();
        let (command, params) = if let Some((_, ending)) = SMALL.iter().find(|(own, _)| *own == form) {
            ("glyph.addSubSuperscripts", json!({ "glyphs": [name], "suffix": ending, "feature": ending }))
        } else if let Some((_, ending)) = COPIES.iter().find(|(own, _)| *own == form) {
            ("glyph.duplicateGlyph", json!({ "glyphs": [name], "suffix": ending }))
        } else if form == "alternate" {
            ("glyph.makeAlternate", json!({ "glyphs": [name] }))
        } else {
            ("glyph.addSmallCaps", json!({ "glyphs": [name] }))
        };
        if let Err(e) = session.execute(command, &params) {
            return Some(plain(&e));
        }
        let Some(new) = names(session).into_iter().find(|name| !before.contains(name)) else {
            return Some("The font already has this form".to_owned());
        };
        if let (Some(place), Front::Tab(id)) = (place, stand.front)
            && let Some(tab) = desk.tab_mut(id)
        {
            let at = place.letter.saturating_add(1);
            if let Some(line) = tab.line_mut(place.line).filter(|line| at <= line.letters.len()) {
                line.letters.insert(at, new.clone());
                if stand.tool == Tool::Text {
                    tab.set_caret(Caret { line: place.line, at: at.saturating_add(1) });
                } else {
                    tab.open_at(Place { line: place.line, letter: at });
                }
            }
        }
        Some(format!("Added {new}"))
    });
}

fn draw(ui: &mut Ui, ctx: &Context, page: &Page<'_>, held: &Held, right: &Right, lines: &[Option<Line>]) {
    let cx = page.cx;
    for line in lines {
        let Some(line) = line else {
            menu_line(ui);
            continue;
        };
        match &line.act {
            Some(Act::Rows(rows)) => submenu(ui, &line.label, |ui| draw(ui, ctx, page, held, right, rows)),
            Some(Act::Colors) => submenu(ui, &line.label, |ui| color_rows(ui, cx, std::slice::from_ref(&right.glyph), Some(&right.layer))),
            Some(Act::Parts(command, params, starts, key)) => submenu(ui, &line.label, |ui| {
                let names = cx.font().into_iter().flat_map(|font| font.glyphs.iter()).map(|glyph| glyph.name.to_string());
                let names: Vec<String> = names.filter(|name| name.strip_prefix(starts).is_some_and(|rest| !rest.is_empty())).take(PARTS).collect();
                if names.is_empty() {
                    menu_row(ui, &format!("No glyph starts with {starts}"), false);
                }
                for name in names {
                    if menu_row(ui, &name, true) {
                        let mut params = params.clone();
                        if let Some(map) = params.as_object_mut() {
                            map.insert((*key).to_owned(), json!(name));
                        }
                        cx.run(command, params);
                    }
                }
            }),
            act => {
                let picked = match line.checked {
                    Some(on) => menu_check(ui, &line.label, Some(on)),
                    None => menu_row(ui, &line.label, act.is_some()),
                };
                if let Some(act) = act.as_ref().filter(|_| picked) {
                    carry_out(ctx, page, held, right, act);
                }
            }
        }
    }
}

fn carry_out(ctx: &Context, page: &Page<'_>, held: &Held, right: &Right, act: &Act) {
    let cx = page.cx;
    match act {
        Act::Wish(row) => {
            let row = *row;
            cx.desk(move |_, stand| stand.wish = Some(row));
        }
        Act::Steps(steps) => {
            let (steps, held) = (steps.clone(), std::rc::Rc::clone(held));
            // Who adds a hint wants to see it.
            let hints =
                steps.iter().any(|step| step.get("command").and_then(Value::as_str).is_some_and(|command| command.starts_with("hint.ps.add")));
            if hints && !cx.is_on(HINTS) {
                cx.switch(HINTS, true);
            }
            cx.work(move |session, desk, stand| {
                let Front::Tab(id) = stand.front else { return None };
                held.borrow_mut().steps(session, desk.tab_mut(id)?, &steps)
            });
        }
        Act::Run(command, params) => cx.run(command, params.clone()),
        Act::AddAnchor => held.borrow_mut().naming = Some(Naming::add(&right.glyph, (&right.layer, right.side), right.at)),
        Act::Open(names) => open(cx, names.clone(), right.master.clone()),
        Act::Dialog(id) => cx.open(id),
        Act::Take(question) => {
            let (held, question) = (std::rc::Rc::clone(held), question.clone());
            cx.work(move |session, _, _| match session.query("edit.copyAttributes", &question) {
                Ok(answer) => {
                    held.borrow_mut().attributes = answer.get("text").and_then(Value::as_str).map(str::to_owned);
                    None
                }
                Err(e) => Some(plain(&e)),
            });
        }
        Act::Form(form) => add_form(cx, right, form),
        Act::Letters(clip) => letters(ctx, cx, right, *clip),
        Act::Colors | Act::Rows(_) | Act::Parts(..) => {}
    }
}

/// The glyphs in a new tab, all in one line.
fn open(cx: &Cx<'_>, names: Vec<String>, master: String) {
    cx.desk(move |desk, stand| {
        let before = desk.tabs().len();
        let Some(id) = desk.open(&names) else { return };
        stand.front = Front::Tab(id);
        if desk.tabs().len() == before {
            return;
        }
        if let Some(tab) = desk.tab_mut(id) {
            if let Some(line) = tab.line_mut(0) {
                line.master = Some(master);
            }
            tab.go(if names.len() == 1 { View::Letter } else { View::Line });
        }
    });
}

/// Cut, Copy, Paste and Delete for the letter in the line.
fn letters(ctx: &Context, cx: &Cx<'_>, right: &Right, clip: Clip) {
    if matches!(clip, Clip::Cut | Clip::Copy) {
        let character =
            cx.font().and_then(|font| font.glyph(&right.glyph)).and_then(|glyph| glyph.unicodes.first().copied()).and_then(char::from_u32);
        match character {
            Some(character) => ctx.copy_text(character.to_string()),
            None => {
                cx.say(format!("{} has no character, so there is no text to copy", right.glyph));
                return;
            }
        }
    }
    match clip {
        Clip::Copy => {}
        Clip::Paste => ctx.send_viewport_cmd(ViewportCommand::RequestPaste),
        Clip::Cut | Clip::Delete => {
            let Some(place) = right.place else { return };
            cx.change_tab(move |tab| {
                let open = tab.open_place();
                let Some(line) = tab.line_mut(place.line).filter(|line| place.letter < line.letters.len()) else { return };
                line.letters.remove(place.letter);
                // The open letter stays open when one before it goes.
                if let Some(open) = open.filter(|open| open.line == place.line && open.letter > place.letter) {
                    let kept = tab.selection.clone();
                    tab.open_at(Place { line: open.line, letter: open.letter.saturating_sub(1) });
                    tab.selection = kept;
                }
                tab.set_caret(Caret { line: place.line, at: place.letter });
            });
        }
    }
}
