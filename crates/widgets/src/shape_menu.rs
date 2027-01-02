//! 21.2.1 to 21.2.10 The menus about what is drawn, for the canvas and for the rows of *Layers*. The rows and their order are
//! the feature list's. What a row can do with what was clicked says the engine (`contextMenu.items`); a row that doesn't
//! apply there is left out.
//!
//! A list shows the menu of its rows with [`ShapeMenu::show`]. The canvas, which knows more of what lies under the pointer,
//! puts the parts together itself: [`Right::ask`], [`rows`] and [`draw`].

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::OnceLock;

use egui::{PointerButton, Response, Ui};
use glyphcraft_geom::Affine;
use glyphcraft_kit::controls::fresh;
use glyphcraft_kit::engine::Session;
use glyphcraft_kit::engine::cmd::corner_made::{CornerKind, corner_at};
use glyphcraft_kit::engine::model::attach::used_glyph;
use glyphcraft_kit::engine::model::node_width::path_stroke;
use glyphcraft_kit::engine::model::shown_metrics::glyph_slant;
use glyphcraft_kit::engine::model::{Font, Layer, LayerSide, Shape};
use glyphcraft_kit::letters::flatten;
use glyphcraft_kit::list::{self, Node};
use glyphcraft_kit::menu::{context_menu, menu_check, menu_drawing, menu_line, menu_row, menu_row_why, menu_valued, submenu};
use glyphcraft_kit::state::PictureAt;
use glyphcraft_kit::tongue::{self, Label};
use glyphcraft_kit::{Cx, Fit, Front, NOT_IN_MASK, Tool, Value, fill, json, plain};
use glyphcraft_tools::guide_drag::italic_guide_angle;
use glyphcraft_tools::{Selection, side_view};

use crate::Asked;
use crate::acting::{masters_left_out, users};
use crate::adjustments;
use crate::code_place::show_languages;
use crate::color_rows::color_rows;
use crate::files_in;
use crate::forms;
use crate::linked::{Linked, To};
use crate::links;

/// The most rows of corner components, brushes and the like.
const PARTS: usize = 100;
const MENUS: [&str; 12] = ["21.2.1", "21.2.2", "21.2.3", "21.2.4", "21.2.5", "21.2.6", "21.2.7", "21.2.8", "21.2.9", "21.2.10", "21.2.11", "21.2.12"];
/// *Show Hints*.
const HINTS: &str = "view.show-hints";

/// The rows of a menu, read once: each reading keeps the ids it makes.
pub fn rows_of(number: &str) -> &'static [Node] {
    static ROWS: OnceLock<Vec<Vec<Node>>> = OnceLock::new();
    let rows = ROWS.get_or_init(|| MENUS.iter().map(|id| list::context_menu(id).map(|menu| menu.rows).unwrap_or_default()).collect());
    MENUS.iter().position(|id| *id == number).and_then(|at| rows.get(at)).map(Vec::as_slice).unwrap_or_default()
}

/// What was right-clicked.
#[derive(Clone, Debug, Default)]
pub struct Right {
    /// The menu in the feature list.
    pub number: &'static str,
    pub glyph: String,
    pub layer: String,
    pub side: LayerSide,
    pub master: String,
    /// The place in units of the letter; `None` for a row of a list.
    pub at: Option<[f64; 2]>,
    /// The component's own glyph, or the corner component's.
    pub part: Option<String>,
    /// The place of that component among the shapes.
    pub shape: Option<usize>,
    /// The path or component that was clicked, when it is locked: it can't be selected, so the engine doesn't know of it.
    pub locked: Option<usize>,
    /// The node that makes a corner between the masters.
    pub kink: Option<[usize; 2]>,
    /// The segment that was clicked, by the node that ends it.
    pub segment: Option<[usize; 2]>,
    /// The selected segments, each by the node that ends it: a brush goes on these alone.
    pub lines: Vec<[usize; 2]>,
    /// The guide or the height that was clicked, which nodes can be linked to.
    pub line: Option<To>,
    /// The scan behind the letter, when the font keeps the work on its page.
    pub scan_behind: Option<PictureAt>,
    /// The picture that *Trace Image* takes is the one at the spot.
    pub traces_behind: bool,
    /// What the engine says about the rows: [`Right::ask`] fills it in.
    pub items: Value,
    /// The answer of `glyph.formPlaces` about it: [`forms::places`] asks.
    pub forms: Value,
}

impl Right {
    /// Asks the engine what applies to `selection`, and to `object`, the one thing of it that was clicked.
    pub fn ask(&mut self, session: &mut Session, selection: &Selection, object: Option<Value>, focus: Option<&[usize]>) -> Result<(), String> {
        let mut question = json!({ "glyph": self.glyph, "layer": self.layer, "selection": selection, "tool": "select", "hintsShown": true });
        if let Some(map) = question.as_object_mut() {
            if !self.side.is_outline() {
                map.insert("side".to_owned(), json!(self.side.as_str()));
            }
            if let Some(at) = self.at {
                map.insert("at".to_owned(), json!(at));
            }
            if let Some(object) = object {
                map.insert("object".to_owned(), object);
            }
            if let Some(focus) = focus {
                map.insert("focus".to_owned(), json!(focus));
            }
        }
        self.items = session.query("contextMenu.items", &question).map_err(|e| plain(&e))?;
        Ok(())
    }

    fn item(&self, command: &str) -> Option<&Value> {
        let sections = self.items.get("sections")?.as_array()?;
        let mut items = sections.iter().filter_map(|section| section.get("items")?.as_array()).flatten();
        items.find(|item| item.get("command").and_then(Value::as_str) == Some(command))
    }

    /// The parameters that name the selected nodes and shapes.
    fn targets(&self, text: Option<&str>) -> Value {
        let mut question = self.items.get("selection").cloned().unwrap_or_default();
        if let Some(map) = question.as_object_mut() {
            map.retain(|key, _| matches!(key.as_str(), "points" | "shapes"));
            if let Some(text) = text {
                map.insert("text".to_owned(), json!(text));
            }
        }
        self.of_layer(question)
    }

    fn picture(&self) -> PictureAt {
        PictureAt { glyph: self.glyph.clone(), layer: self.layer.clone(), background: !self.side.of_image().is_outline() }
    }

    fn of_layer(&self, mut params: Value) -> Value {
        if let Some(map) = params.as_object_mut() {
            map.insert("glyph".to_owned(), json!(self.glyph));
            map.insert("layer".to_owned(), json!(self.layer));
            if !self.side.is_outline() {
                map.insert("side".to_owned(), json!(self.side.as_str()));
            }
        }
        params
    }
}

/// What a row does.
pub enum Act {
    /// A row of the menu Edit.
    Wish(&'static str),
    Steps(Vec<Value>),
    Run(&'static str, Value),
    /// The font's corner components, brushes and so on: the start of their names, the command and the parameter that takes the name.
    Parts(&'static str, Value, &'static str, &'static str),
    /// These glyphs in a new tab.
    Open(Vec<String>),
    /// These glyphs, selected and in sight in the Glyphs view.
    Show(Vec<String>),
    /// Edits the component with this place among the shapes in its letter.
    Inside(usize, String),
    Dialog(&'static str),
    /// The forms this letter has for languages, in Font Info.
    Languages(String),
    /// The filter window with this row of the menu Filter.
    Filter(&'static str),
    /// The picture in the window Links, and another file for it.
    Links(PictureAt),
    Relink(PictureAt),
    /// The page the picture lies on, in the window Trace Pages.
    TracedPage(PictureAt),
    /// An adjustment of this kind for the picture, or a mask.
    Adjust(PictureAt, &'static str),
    Mask(PictureAt),
    /// Copy Attributes.
    Take(Value),
    /// The color labels, for these glyphs.
    Colors(Vec<String>),
    Rows(Vec<Option<Line>>),
    /// The form for one place of a letter (`glyph.addForm`): its parameters, how many glyphs have the letter there and
    /// whether the font has the form.
    Form(Value, u64, bool),
    /// What only the one that shows the menu can do: [`draw`] gives it back.
    Own(&'static str),
}

/// A row of the menu. It is made anew in each frame.
pub struct Line {
    pub label: Label<'static>,
    /// `None`: gray.
    pub act: Option<Act>,
    pub checked: Option<bool>,
    /// Why it is gray, in English.
    pub why: Option<&'static str>,
}

pub fn line(label: impl Into<Label<'static>>, act: Option<Act>) -> Option<Line> {
    Some(Line { label: label.into(), act, checked: None, why: None })
}

/// Without a line at the start or the end, and never two together.
pub fn tidy(lines: impl Iterator<Item = Option<Line>>) -> Vec<Option<Line>> {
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

/// The commands behind a row, with the one for every master. The first that applies counts.
const COMMANDS: [(&str, &[(&str, &str)], Option<&str>); 17] = [
    ("make-node-first", &[("path.makeNodeFirst", "")], Some("path.makeNodeFirstInAllMasters")),
    ("open-corner", &[("path.openCorner", "")], Some("path.openCornerInAllMasters")),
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
const LOCKS: [(&str, &[(&str, &str)]); 4] = [
    ("21.2.2", &[("path.unlockPath", "Unlock"), ("path.lockPath", "")]),
    ("21.2.3", &[("component.unlock", "Unlock"), ("path.unlockPath", "Unlock"), ("component.lock", ""), ("path.lockPath", "")]),
    ("21.2.6", &[("guide.unlock", "Unlock"), ("guide.lock", "")]),
    ("21.2.8", &[("image.unlock", "Unlock")]),
];

const CORNER: &str = "cornerComponent.add";

/// The rows that mean the spot that was clicked.
const BESIDE_MASK: [&str; 14] = [
    "add-anchor",
    "add-guide",
    "add-guide-at-italic-angle",
    "add-guides-on-all-stems",
    "add-corner-component",
    "add-cap-component",
    "add-segment",
    "add-brush",
    "create-component-from-selection",
    "add-horizontal-hint",
    "add-vertical-hint",
    "make-ghost-hint",
    "autohint",
    "remove-hints",
];
const AT_SPOT: [&str; 6] = ["add-width-point", "add-segment", "add-anchor", "add-guide", "add-guide-at-italic-angle", "edit-anchor-name"];

fn steps(item: &Value) -> Option<Act> {
    let enabled = item.get("enabled").and_then(Value::as_bool) == Some(true);
    item.get("steps").and_then(Value::as_array).filter(|_| enabled).map(|steps| Act::Steps(steps.clone()))
}

/// The first of `commands` that can be used here, under its own label or the row's.
fn offered(right: &Right, label: &'static str, commands: &[(&str, &'static str)]) -> Option<Line> {
    let (act, own) = commands.iter().find_map(|(command, own)| Some((right.item(command).and_then(steps)?, *own)))?;
    line(if own.is_empty() { label } else { own }, Some(act))
}

/// The row of a component for every master and every drawing between them that has the same glyph at the same place. A row
/// about something else, or whose step names no component, stays as it is.
fn everywhere(font: &Font, right: &Right, line: Line) -> Line {
    let Some(Act::Steps(steps)) = &line.act else { return line };
    let ([step], "21.2.3") = (steps.as_slice(), right.number) else { return line };
    let Some((command, params)) = step.get("command").and_then(Value::as_str).zip(step.get("params")) else { return line };
    let named = ["components", "shapes"].iter().find_map(|key| params.get(*key)?.as_array()).into_iter().flatten();
    let named: Vec<usize> = named.filter_map(|at| usize::try_from(at.as_u64()?).ok()).collect();
    let Some(glyph) = font.glyph(&right.glyph).filter(|_| !named.is_empty()) else { return line };
    let Some(own) = glyph.layers.iter().find(|layer| layer.id == right.layer) else { return line };
    let part = |layer: &Layer, at: usize| match layer.shapes.get(at) {
        Some(Shape::Component(component)) => Some((component.glyph.to_string(), component.info.locked)),
        _ => None,
    };
    let name = |layer: &Layer, at: usize| part(layer, at).map(|part| part.0);
    let same = |layer: &&Layer| layer.is_source_layer() && named.iter().all(|at| name(layer, *at) == name(own, *at));
    if !own.is_source_layer() {
        return line;
    }
    // The open drawing first: its reply says what is selected afterwards.
    let layers: Vec<&Layer> = std::iter::once(own).chain(glyph.layers.iter().filter(same).filter(|layer| layer.id != own.id)).collect();
    // What is locked in one master is locked for all.
    let locked = command == "component.decompose" && layers.iter().any(|layer| named.iter().any(|at| part(layer, *at).is_some_and(|part| part.1)));
    let label = fill!("{row} in All Masters", row = line.label);
    let steps: Vec<Value> = layers
        .iter()
        .map(|layer| {
            let mut params = params.clone();
            if let Some(params) = params.as_object_mut() {
                params.insert("layer".to_owned(), json!(layer.id));
            }
            json!({ "command": command, "params": params })
        })
        .collect();
    let act = (!locked).then(|| Act::Run("command.batch", json!({ "label": label.english(), "steps": steps })));
    Line { label, act, checked: None, why: None }
}

/// The row for a guide through the spot at the italic angle, only in a letter that leans; with ⌥ a global one.
fn italic_guide(font: &Font, right: &Right, label: &'static str, alt: bool) -> Option<Line> {
    let master = font.master(&right.master).ok()?;
    let slant = glyph_slant(font, master, font.glyph(&right.glyph).map(|glyph| &**glyph), None);
    if slant == 0.0 {
        return None;
    }
    let global = right.item("guide.addGlobal").filter(|_| alt);
    let label = if global.is_some() { "Add Global Guide at Italic Angle" } else { label };
    let mut steps = global.or_else(|| right.item("guide.add")).and_then(|item| item.get("steps")?.as_array().cloned())?;
    for step in &mut steps {
        step.get_mut("params")?.as_object_mut()?.insert("angle".to_owned(), json!(italic_guide_angle(slant)));
    }
    line(label, Some(Act::Steps(steps)))
}

/// The row `label` for every master.
fn in_all_masters(label: &'static str) -> Label<'static> {
    fill!("{row} in All Masters", row = Label::from(label))
}

/// The rows of the menu about something in the open letter. `alt`: ⌥ is held.
pub fn rows(cx: &Cx<'_>, right: &Right, alt: bool) -> Vec<Option<Line>> {
    tidy(rows_of(right.number).iter().filter_map(|node| match node {
        Node::Line => Some(None),
        Node::Row(row) => row_of(cx, right, row, alt).map(|line| Some(if right.side.is_mask() { in_mask(row.id, line) } else { line })),
    }))
}

/// A mask holds paths only. What would go to its letter is gray.
fn in_mask(id: &str, line: Line) -> Line {
    let slug = id.rsplit('.').next().unwrap_or("");
    if BESIDE_MASK.contains(&slug) { Line { act: None, why: Some(NOT_IN_MASK), ..line } } else { line }
}

fn row_of(cx: &Cx<'_>, right: &Right, row: &'static list::MenuRow, alt: bool) -> Option<Line> {
    let slug = row.id.rsplit('.').next().unwrap_or("");
    let glyph = &right.glyph;
    let font = cx.font()?;
    if row.later || (right.at.is_none() && AT_SPOT.contains(&slug)) {
        return None;
    }
    let two =
        |right: &Right| right.items.get("selection").and_then(|selection| selection.get("points")?.as_array()).is_some_and(|points| points.len() > 1);
    if let Some((_, commands, every)) = COMMANDS.iter().find(|(own, ..)| *own == slug) {
        if let Some(item) = every.filter(|_| alt).and_then(|every| right.item(every)) {
            let label = if slug == "add-guide" { "Add Global Guide".into() } else { in_all_masters(row.label) };
            return line(label, steps(item));
        }
        // The engine offers it for a path without a stroke, too, and then refuses it.
        if slug == "expand-outline" && !has_stroke(font, right) {
            return None;
        }
        // The engine takes one node for all of its path.
        if slug == "reconnect-nodes" && !two(right) {
            return None;
        }
        // The menu asks the engine about whole paths, and this is about the one segment.
        if let ("add-width-point", Some(segment), Some(near)) = (slug, right.segment, right.at) {
            let params = right.of_layer(json!({ "segment": segment, "near": near }));
            return has_stroke(font, right).then(|| line(row.label, Some(Act::Run("path.addPenPoint", params)))).flatten();
        }
        let line = offered(right, row.label, commands);
        return if alt { line.map(|line| everywhere(font, right, line)) } else { line };
    }
    // The open letter carries them out, which has the tools; with the Text tool there is none.
    let wish = |row: &'static str| (cx.tool() != Tool::Text).then_some(Act::Wish(row));
    match slug {
        // About the letter in the line, so only where the canvas was clicked.
        "set-contextual-alternate" => right.at.and_then(|_| line(row.label, Some(Act::Own("set-contextual-alternate")))),
        // The picture is no part of the selection, and a row of *Layers* hasn't selected it.
        "cut" if right.number == "21.2.8" => line(row.label, wish("edit.cut-picture").filter(|_| right.item("image.unlock").is_none())),
        "copy" if right.number == "21.2.8" => line(row.label, wish("edit.copy-picture")),
        "delete" if right.number == "21.2.8" => {
            let locked = right.item("image.unlock").is_some();
            line(row.label, (!locked).then(|| Act::Run("edit.delete", right.of_layer(json!({ "image": true })))))
        }
        // Two nodes hold a segment; a single one is nothing to copy. Beside the drawing nothing is selected.
        "cut" | "copy" if (right.number == "21.2.1" && !two(right)) || right.number == "21.2.10" => line(row.label, None),
        "cut" => line(row.label, wish("edit.cut").filter(|_| !fixed(right))),
        "copy" => line(row.label, wish("edit.copy")),
        "paste" => line(row.label, wish("edit.paste")),
        "select-all" => line(row.label, wish("edit.select-all")),
        "delete" if alt && right.number == "21.2.3" => {
            line(in_all_masters(row.label), (!fixed(right)).then(|| Act::Run("edit.deleteInAllMasters", right.targets(None))))
        }
        "delete" => line(row.label, wish("edit.delete").filter(|_| !fixed(right))),
        "smooth-between-masters" => {
            right.kink.and_then(|node| line(row.label, Some(Act::Run("interpolation.repairKinks", json!({ "glyph": glyph, "point": node })))))
        }
        "sharpen-corner" => {
            let ends = open_corners(font, right);
            let act = |command, more: &[(&str, Value)]| {
                let mut params = right.of_layer(json!({ "points": ends }));
                if let Some(map) = params.as_object_mut() {
                    map.extend(more.iter().map(|(key, value)| ((*key).to_owned(), value.clone())));
                }
                Some(Act::Run(command, params))
            };
            match alt {
                _ if ends.is_empty() => None,
                true => line(in_all_masters(row.label), act("path.reconnectNodesInAllMasters", &[])),
                false => line(row.label, act("path.setCorner", &[("kind", json!("sharp"))])),
            }
        }
        "add-corner-component" => parts(right, row.label, CORNER, "_corner.", "corner"),
        "add-cap-component" => parts(right, row.label, "capComponent.add", "_cap.", "cap"),
        "add-segment" => parts(right, row.label, "segmentComponent.add", "_segment.", "segmentGlyph"),
        "add-brush" => parts(right, row.label, "brush.add", "_brush.", "brush"),
        // The engine offers it for one selected anchor of a glyph that is not locked.
        "edit-anchor-name" => line(row.label, right.item("anchor.editName").and_then(steps).map(|_| Act::Own("edit-anchor-name"))),
        "add-guide-at-italic-angle" => italic_guide(font, right, row.label, alt),
        "add-anchor" => line(row.label, (!is_locked(font, glyph)).then_some(Act::Own("add-anchor"))),
        "link-nodes" => {
            let to = right.line?;
            let own = font.glyph(glyph)?;
            let layer = side_view(own.layers.iter().find(|layer| layer.id == right.layer)?, right.side);
            let linked = Linked::of(font, own, &layer, right.side, to)?;
            let act = linked.why.is_none().then(|| linked.turn(glyph, &right.layer, right.side)).map(|(command, params)| Act::Run(command, params));
            let label = if linked.is_linked() { "Unlink Nodes" } else { row.label };
            Some(Line { label: label.into(), act, checked: None, why: linked.why })
        }
        "link-nodes-in-all-glyphs" => {
            let to = right.line?;
            let own = font.glyph(glyph)?;
            let layer = side_view(own.layers.iter().find(|layer| layer.id == right.layer)?, right.side);
            let linked = Linked::of(font, own, &layer, right.side, to)?;
            let why = linked.all_glyphs()?;
            let act = why.is_none().then(|| linked.link_all(glyph, &right.layer)).map(|(command, params)| Act::Run(command, params));
            Some(Line { label: row.label.into(), act, checked: None, why })
        }
        "unlink-nodes-in-all-glyphs" => {
            let to = right.line?;
            let own = font.glyph(glyph)?;
            let layer = side_view(own.layers.iter().find(|layer| layer.id == right.layer)?, right.side);
            let linked = Linked::of(font, own, &layer, right.side, to)?;
            let why = linked.unlinking_all()?;
            let act = why.is_none().then(|| linked.unlink_all(glyph, &right.layer)).map(|(command, params)| Act::Run(command, params));
            Some(Line { label: row.label.into(), act, checked: None, why })
        }
        "add-guides-on-all-stems" => {
            let act = has_stems_to_guide(font, right).then(|| Act::Run("guide.addPowerGuides", json!({ "glyph": glyph, "layer": right.layer })));
            line(row.label, act)
        }
        "guide-scope" => {
            // Only a global guide has one.
            right.item("guide.makeLocal").and_then(|_| line(row.label, Some(Act::Dialog("23.1.6"))))
        }
        "trace" if right.number == "21.2.10" && !right.traces_behind => None,
        "trace" => line(row.label, (!is_locked(font, glyph)).then_some(Act::Filter("filter.trace"))),
        // Beside the drawing the row is there only in front of such a scan.
        "open-in-trace-pages" if right.number == "21.2.10" => line(row.label, Some(Act::TracedPage(right.scan_behind.clone()?))),
        "open-in-trace-pages" => {
            let at = right.picture();
            let kept = files_in::traced_image(font, &at).is_some();
            let act = kept.then_some(Act::TracedPage(at));
            Some(Line { label: row.label.into(), act, checked: None, why: (!kept).then_some("Not traced in Trace Pages") })
        }
        "show-in-links" => line(row.label, Some(Act::Links(right.picture()))),
        "relink" => line(row.label, Some(Act::Relink(right.picture()))),
        "create-component-from-selection" => line(row.label, Some(Act::Dialog("23.2.8"))),
        "copy-attributes" => line(row.label, Some(Act::Take(right.targets(None)))),
        "paste-attributes" => {
            let text = cx.stand.attributes.as_deref()?;
            line(row.label, Some(Act::Run("edit.pasteAttributes", right.targets(Some(text)))))
        }
        "edit-component" => {
            let part = right.part.as_ref()?;
            line(
                row.label,
                right.shape.filter(|shape| cx.tool() != Tool::Text && can_enter(font, right, *shape)).map(|shape| Act::Inside(shape, part.clone())),
            )
        }
        "show-in-glyphs-view" => line(row.label, Some(Act::Show(vec![glyph.clone()]))),
        "add-form" if right.number == "21.2.3" => forms::place_line(row.label, right),
        "add-form" => line(row.label, Some(Act::Rows(forms::rows(font, std::slice::from_ref(glyph))))),
        "open-in-new-tab" if right.number == "21.2.10" => line(row.label, Some(Act::Open(vec![glyph.clone()]))),
        "open-in-new-tab" => {
            let part = right.part.as_ref()?;
            line(row.label, font.glyph(part).map(|_| Act::Open(vec![part.clone()])))
        }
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
        "add-adjustment" => {
            let kinds = || adjustments::KINDS.iter().map(|(kind, label, _)| line(*label, Some(Act::Adjust(right.picture(), kind))));
            line(row.label, adjustments::takes(cx, &right.picture()).0.then(|| Act::Rows(kinds().collect())))
        }
        "add-mask" => line(row.label, adjustments::takes(cx, &right.picture()).1.then(|| Act::Mask(right.picture()))),
        "lock" if right.locked.is_some() => line("Unlock", Some(Act::Run("path.unlockPath", right.of_layer(json!({ "shapes": [right.locked] }))))),
        "lock" if right.number != "21.2.10" => {
            let offers = LOCKS.iter().find(|(number, _)| *number == right.number).and_then(|(_, commands)| offered(right, row.label, commands));
            let offers = if alt { offers.map(|line| everywhere(font, right, line)) } else { offers };
            // The engine leaves the row out for a picture, and for a path without a component beside it.
            offers.or_else(|| match right.number {
                "21.2.2" => line(row.label, Some(Act::Run("path.lockPath", right.targets(None)))),
                "21.2.8" => line(row.label, Some(Act::Run("image.lock", right.of_layer(json!({}))))),
                _ => None,
            })
        }
        "export" | "lock" | "color-label" => whole(font, std::slice::from_ref(glyph), row.label, slug),
        // The engine has no command for it, or the row belongs to a thing that isn't there.
        _ => None,
    }
}

/// Whether the letter has a drawing whose stems can get guides: a closed path that isn't locked, in front.
fn has_stems_to_guide(font: &Font, right: &Right) -> bool {
    let glyph = font.glyph(&right.glyph).filter(|glyph| !glyph.info.locked && right.side == LayerSide::Foreground);
    let layer = glyph.and_then(|glyph| glyph.layers.iter().find(|layer| layer.id == right.layer));
    layer.is_some_and(|layer| layer.shapes.iter().any(|shape| matches!(shape, Shape::Path(path) if path.closed && !path.info.locked)))
}

/// Whether a selected path has a stroke.
fn has_stroke(font: &Font, right: &Right) -> bool {
    let selection = right.items.get("selection");
    let list = |key: &str| selection.and_then(|selection| selection.get(key)?.as_array()).into_iter().flatten();
    let shapes = list("shapes").chain(list("points").filter_map(|point| point.get(0)));
    let layer = font.glyph(&right.glyph).and_then(|glyph| glyph.layers.iter().find(|layer| layer.id == right.layer));
    let Some(parts) = layer.map(|layer| layer.parts(right.side)) else { return false };
    let mut shapes = shapes.filter_map(|at| parts.shapes.get(usize::try_from(at.as_u64()?).ok()?));
    shapes.any(|shape| matches!(shape, Shape::Path(path) if path_stroke(path).is_some()))
}

/// Whether the menu is about a locked guide or component.
fn fixed(right: &Right) -> bool {
    ["guide.unlock", "component.unlock"].iter().any(|unlock| right.item(unlock).is_some())
}

fn is_locked(font: &Font, glyph: &str) -> bool {
    font.glyph(glyph).is_some_and(|glyph| glyph.info.locked)
}

/// The rows about the whole glyph.
pub fn whole(font: &Font, names: &[String], label: &'static str, slug: &str) -> Option<Line> {
    let glyph = font.glyph(names.first()?)?;
    let (act, checked) = match slug {
        "export" => (Act::Run("glyph.setExport", json!({ "glyphs": names, "export": !glyph.export })), Some(glyph.export)),
        "lock" => (Act::Run("glyph.toggleLocked", json!({ "glyphs": names, "locked": !glyph.info.locked })), Some(glyph.info.locked)),
        _ => (Act::Colors(names.to_vec()), None),
    };
    Some(Line { label: label.into(), act: Some(act), checked, why: None })
}

/// The submenu of the font's corner components, brushes and so on. The one chosen goes onto every master, and a corner is turned to fit its
/// corner.
fn parts(right: &Right, label: &'static str, command: &'static str, starts: &'static str, key: &'static str) -> Option<Line> {
    let item = right.item(command).filter(|item| item.get("enabled").and_then(Value::as_bool) == Some(true))?;
    let mut params = right.of_layer(item.get("params").cloned().unwrap_or_default());
    if let Some(params) = params.as_object_mut() {
        params.insert("matchLayers".to_owned(), json!(true));
        if command == CORNER {
            params.insert("mirrored".to_owned(), json!("auto"));
        }
        if command == "brush.add" && !right.lines.is_empty() {
            params.remove("points");
            params.insert("segments".to_owned(), json!(right.lines));
        }
    }
    line(label, Some(Act::Parts(command, params, starts, key)))
}

/// Both ends of each open corner among the selected nodes, as shape and node.
fn open_corners(font: &Font, right: &Right) -> Vec<[usize; 2]> {
    let selected = right.items.get("selection").and_then(|selection| selection.get("points")?.as_array()).into_iter().flatten();
    let layer = font.glyph(&right.glyph).and_then(|glyph| glyph.layers.iter().find(|layer| layer.id == right.layer));
    let Some(parts) = layer.map(|layer| layer.parts(right.side)) else { return Vec::new() };
    let number = |value: Option<&Value>| value.and_then(Value::as_u64).and_then(|number| usize::try_from(number).ok());
    let mut ends = std::collections::BTreeSet::new();
    for point in selected {
        let (Some(shape), Some(node)) = (number(point.get(0)), number(point.get(1))) else { continue };
        let Some(Shape::Path(path)) = parts.shapes.get(shape) else { continue };
        if let Some(corner) = corner_at(font, path, node).filter(|corner| corner.kind == CornerKind::Open) {
            ends.extend([[shape, corner.start], [shape, corner.end]]);
        }
    }
    ends.into_iter().collect()
}

/// Whether the component `shape` can be edited in its letter: the font has its glyph, and it isn't squeezed flat there.
fn can_enter(font: &Font, right: &Right, shape: usize) -> bool {
    let layer = font.glyph(&right.glyph).and_then(|glyph| glyph.layers.iter().find(|layer| layer.id == right.layer));
    let layer = layer.map(|layer| glyphcraft_tools::side_view(layer, right.side));
    match layer.as_ref().and_then(|layer| layer.shapes.get(shape)) {
        Some(Shape::Component(part)) => font.glyph(&part.glyph).is_some() && part.affine().determinant().abs() > 1e-6,
        _ => false,
    }
}

/// Every glyph that has `name` in it, also inside another component, in the order of the font.
pub fn all_users(font: &Font, name: &str) -> Vec<String> {
    let mut found = std::collections::BTreeSet::new();
    let mut next = vec![name.to_owned()];
    while !next.is_empty() {
        let new: Vec<String> = users(font, &next).into_iter().map(|user| user.glyph.to_owned()).filter(|user| !found.contains(user)).collect();
        found.extend(new.iter().cloned());
        next = new;
    }
    font.glyphs.iter().map(|glyph| glyph.name.to_string()).filter(|glyph| found.contains(glyph)).collect()
}

/// Draws the rows and carries out the one that is picked. What only the caller can do is given back.
pub fn draw(ui: &mut Ui, cx: &Cx<'_>, right: &Right, lines: &[Option<Line>]) -> Option<&'static str> {
    let mut own = None;
    for line in lines {
        let Some(line) = line else {
            menu_line(ui);
            continue;
        };
        match &line.act {
            Some(Act::Rows(rows)) => submenu(ui, &line.label, |ui| own = draw(ui, cx, right, rows).or(own)),
            Some(Act::Colors(names)) => submenu(ui, &line.label, |ui| color_rows(ui, cx, names, Some(&right.layer))),
            Some(Act::Parts(command, params, starts, key)) => submenu(ui, &line.label, |ui| {
                let names = cx.font().into_iter().flat_map(|font| font.glyphs.iter()).map(|glyph| glyph.name.to_string());
                let names: Vec<String> = names.filter(|name| name.strip_prefix(starts).is_some_and(|rest| !rest.is_empty())).take(PARTS).collect();
                if names.is_empty() {
                    menu_row(ui, fill!("No glyph starts with {starts}", starts), false);
                }
                for name in names {
                    if menu_drawing(ui, tongue::own(&name), drawing(cx, &name, &right.master)) {
                        let mut params = params.clone();
                        if let Some(map) = params.as_object_mut() {
                            map.insert((*key).to_owned(), json!(name));
                        }
                        carry_out(cx, right, &Act::Run(command, params));
                    }
                }
                if *command == CORNER {
                    menu_line(ui);
                    if menu_row(ui, "Make Corner Component from Selection\u{2026}", true) {
                        cx.open("23.2.8");
                    }
                }
            }),
            Some(act @ Act::Form(_, count, made)) => {
                let count = tongue::with(|tongue| tongue.count(usize::try_from(*count).unwrap_or(usize::MAX)));
                if menu_valued(ui, &line.label, *made, tongue::own(count)) {
                    carry_out(cx, right, act);
                }
            }
            act => {
                let picked = match line.checked {
                    Some(on) => menu_check(ui, &line.label, Some(on)),
                    None => menu_row_why(ui, &line.label, act.is_some(), line.why.unwrap_or_default()),
                };
                match act.as_ref().filter(|_| picked) {
                    Some(Act::Own(id)) => own = Some(*id),
                    Some(Act::Languages(letter)) => show_languages(cx, letter),
                    Some(act) => carry_out(cx, right, act),
                    None => {}
                }
            }
        }
    }
    own
}

/// The paths of a corner component, cap component or brush as lines in a square from 0 to 1.
fn drawing(cx: &Cx<'_>, name: &str, master: &str) -> Vec<Vec<egui::Pos2>> {
    let Some(glyph) = cx.font().and_then(|font| font.glyph(name)) else { return Vec::new() };
    let Some(layer) = glyph.layers.iter().find(|layer| layer.id == master).or_else(|| glyph.layers.first()) else { return Vec::new() };
    let mut lines = Vec::new();
    for shape in &layer.shapes {
        let Shape::Path(path) = shape else { continue };
        lines.extend(path.to_bez().map(|path| flatten(&path, Affine::FLIP_Y)).unwrap_or_default());
    }
    let box_of = lines.iter().flatten().fold(egui::Rect::NOTHING, |found, at| found.union(egui::Rect::from_min_max(*at, *at)));
    let side = box_of.width().max(box_of.height());
    if !side.is_finite() || side <= 0.0 {
        return Vec::new();
    }
    for at in lines.iter_mut().flatten() {
        *at = egui::pos2(0.5, 0.5) + (*at - box_of.center()) / side;
    }
    lines
}

fn carry_out(cx: &Cx<'_>, right: &Right, act: &Act) {
    match act {
        Act::Wish(row) => {
            let row = *row;
            cx.desk(move |_, stand| stand.wish = Some(row));
        }
        Act::Steps(steps) => {
            // Who adds a hint wants to see it.
            let hints =
                steps.iter().any(|step| step.get("command").and_then(Value::as_str).is_some_and(|command| command.starts_with("hint.ps.add")));
            if hints && !cx.is_on(HINTS) {
                cx.switch(HINTS, true);
            }
            let steps = steps.clone();
            if cx.tool() == Tool::Text {
                cx.work(move |session, desk, stand| run_steps(session, desk, stand, &steps));
            } else {
                cx.desk(move |_, stand| stand.steps = steps);
            }
        }
        Act::Run(command, params) => {
            let step = [json!({ "command": command, "params": params })];
            cx.work(move |session, desk, stand| run_steps(session, desk, stand, &step));
        }
        Act::Open(names) => open(cx, names.clone(), right.master.clone()),
        Act::Form(params, ..) => forms::add_form(cx, params.clone()),
        Act::Show(names) => show_in_glyphs(cx, names.clone()),
        Act::Inside(shape, glyph) => {
            let (shape, glyph) = (*shape, glyph.clone());
            cx.change_tab(move |tab| tab.go_inside(shape, glyph));
        }
        Act::Dialog(id) => cx.open(id),
        Act::Filter(row) => {
            let row = *row;
            cx.desk(move |_, stand| stand.filter = Some(row));
            cx.open("23.1.1");
        }
        Act::Links(at) => links::show(cx, at.clone()),
        Act::Relink(at) => links::relink_picture(cx, at.clone()),
        Act::TracedPage(at) => files_in::trace_again(cx, at.clone()),
        Act::Adjust(at, kind) => adjustments::add(cx, at.clone(), kind),
        Act::Mask(at) => adjustments::add_mask(cx, at.clone()),
        Act::Take(question) => {
            let question = question.clone();
            cx.look(move |session, _, stand| match session.query("edit.copyAttributes", &question) {
                Ok(answer) => {
                    stand.attributes = answer.get("text").and_then(Value::as_str).map(str::to_owned);
                    None
                }
                Err(e) => Some(plain(&e)),
            });
        }
        Act::Colors(_) | Act::Rows(_) | Act::Parts(..) | Act::Own(_) | Act::Languages(_) => {}
    }
}

/// Runs the steps without the tools, which rest while the Text tool is on: those of the window alone are left out. Gives what
/// is to be said: a refusal, or the masters an edit of all of them left as they were.
fn run_steps(session: &mut Session, desk: &mut glyphcraft_kit::Desk, stand: &mut glyphcraft_kit::Stand, steps: &[Value]) -> Option<String> {
    let mut left_out = None;
    for step in steps.iter().filter(|step| step.get("shell").is_none()) {
        let Some(id) = step.get("command").and_then(Value::as_str) else { continue };
        match session.execute(id, step.get("params").unwrap_or(&Value::Null)) {
            Ok(reply) => {
                left_out = left_out.or_else(|| session.font().ok().and_then(|font| masters_left_out(font, &reply)));
                // Of several steps in one, the first is about the open drawing.
                let reply = reply.get("results").and_then(|all| all.get(0)).unwrap_or(&reply);
                if let Front::Tab(tab) = stand.front
                    && let Some(tab) = desk.tab_mut(tab)
                    && let Some(selection) = reply.get("selection").and_then(|selection| Selection::from_reply(selection).ok())
                {
                    tab.selection = selection;
                }
                // The canvas selects the width point that was made.
                let at = |k: usize| reply.get("widthPoint")?.get(k)?.as_u64().and_then(|n| usize::try_from(n).ok());
                if let (Some(shape), Some(node), Some(index)) = (at(0), at(1), at(2)) {
                    stand.width_point_made = Some((shape, node, index));
                }
            }
            Err(e) => return Some(plain(&e)),
        }
    }
    left_out
}

/// *Show in Glyphs View*: the glyphs are selected there, and the view scrolls to them.
fn show_in_glyphs(cx: &Cx<'_>, names: Vec<String>) {
    cx.desk(move |_, stand| {
        stand.picked = names.into_iter().collect();
        stand.front = Front::Glyphs;
        stand.overview.wish = Some("view.show-in-glyphs-view");
    });
}

/// The glyphs in a new tab, all in one line.
/// Opens a tab with these glyphs in `master`.
pub fn open(cx: &Cx<'_>, names: Vec<String>, master: String) {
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
            tab.fit = Some(if names.len() == 1 { Fit::Letter } else { Fit::Line });
        }
    });
}

/// What a row of a list stands for, in the drawing that is worked on ([`Cx::layer`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum What {
    /// A path, component or picture by its place among the shapes.
    Shape(usize),
    /// A corner component, cap component, segment or brush by its place among the hints.
    Attachment(usize),
    /// The picture behind the letter.
    Picture,
}

/// The menu of a list's rows. One for the list; [`ShapeMenu::show`] is called for each row.
#[derive(Default)]
pub struct ShapeMenu {
    right: Rc<RefCell<Option<(egui::Id, Right)>>>,
    places: Asked,
}

impl ShapeMenu {
    /// Shows the menu at a right click on `on`, which selects `what` if it isn't yet.
    pub fn show(&self, ui: &mut Ui, cx: &Cx<'_>, on: &Response, what: What) {
        if fresh(ui) && on.contains_pointer() && ui.input(|input| input.pointer.button_pressed(PointerButton::Secondary)) {
            self.right.borrow_mut().take();
            if let (Some(glyph), Some(layer), Some(master)) = (cx.letter(), cx.layer(), cx.master()) {
                let mut right =
                    Right { glyph: glyph.to_owned(), layer: layer.to_owned(), master: master.to_owned(), side: cx.side(), ..Right::default() };
                let (kept, id) = (Rc::clone(&self.right), on.id);
                cx.work(move |session, desk, stand| {
                    let Front::Tab(tab) = stand.front else { return None };
                    let tab = desk.tab_mut(tab)?;
                    let object = {
                        let layers = &session.font().ok()?.glyph(&right.glyph)?.layers;
                        let layer = layers.iter().find(|layer| layer.id == right.layer)?;
                        object(&glyphcraft_tools::side_view(layer, right.side), what, &mut right, &mut tab.selection)?
                    };
                    if let Err(e) = right.ask(session, &tab.selection, Some(object), None) {
                        return Some(e);
                    }
                    *kept.borrow_mut() = Some((id, right));
                    None
                });
                ui.ctx().request_repaint();
            }
        }
        let right = self.right.borrow().as_ref().filter(|(id, _)| *id == on.id).map(|(_, right)| right.clone());
        let Some(mut right) = right else { return };
        context_menu(ui, on, "Row in Layers", |ui| {
            forms::places(&self.places, ui, cx, &mut right);
            let alt = ui.input(|input| input.modifiers.alt);
            draw(ui, cx, &right, &rows(cx, &right, alt));
            if let What::Shape(index) = what
                && let Some(hidden) = hidden(cx, index)
            {
                menu_line(ui);
                if menu_row(ui, if hidden { "Show" } else { "Hide" }, true) {
                    set_hidden(cx, index, !hidden);
                }
            }
        });
    }
}

/// Whether the shape is hidden in the drawing that is worked on; `None` when there is no such shape.
fn hidden(cx: &Cx<'_>, index: usize) -> Option<bool> {
    let layer = cx.font()?.glyph(cx.letter()?)?.layers.iter().find(|layer| Some(layer.id.as_str()) == cx.layer())?;
    layer.parts(cx.side()).shapes.get(index).map(|shape| cx.desk.hidden.contains(&shape.id()))
}

/// Hides a shape of the drawing that is worked on, or shows it again. What isn't seen is not selected.
pub fn set_hidden(cx: &Cx<'_>, index: usize, hidden: bool) {
    cx.run(
        "view.setShapeHidden",
        json!({ "glyph": cx.letter(), "layer": cx.layer(), "side": cx.side().as_str(), "shapes": [index], "hidden": hidden }),
    );
    cx.change_tab(move |tab| {
        tab.selection.shapes.remove(&index);
        tab.selection.points.retain(|&(shape, _)| shape != index);
    });
}

/// Selects `what` and says it to the engine.
fn object(layer: &Layer, what: What, right: &mut Right, selection: &mut Selection) -> Option<Value> {
    let alone = |selection: &mut Selection| *selection = Selection::new();
    Some(match what {
        What::Shape(shape) => match layer.shapes.get(shape)? {
            Shape::Path(path) => {
                right.number = "21.2.2";
                right.locked = path.info.locked.then_some(shape);
                if !(0..path.nodes.len()).all(|node| selection.points.contains(&(shape, node))) {
                    alone(selection);
                    selection.points.extend((0..path.nodes.len()).map(|node| (shape, node)));
                }
                // The last node on the outline ends a segment, whether the path is closed or not.
                let node = path.nodes.iter().rposition(glyphcraft_kit::engine::model::Node::on_curve)?;
                json!({ "kind": "segment", "shape": shape, "node": node })
            }
            Shape::Component(component) => {
                right.number = "21.2.3";
                right.locked = component.info.locked.then_some(shape);
                right.part = Some(component.glyph.to_string());
                right.shape = Some(shape);
                if !selection.shapes.contains(&shape) {
                    alone(selection);
                    selection.shapes.insert(shape);
                }
                json!({ "kind": "component", "shape": shape })
            }
            Shape::Image(_) | Shape::Raw(_) => return None,
        },
        What::Attachment(hint) => {
            right.number = "21.2.4";
            right.part = layer.info.hints.get(hint).and_then(used_glyph).map(|(_, name)| name.to_owned());
            if !selection.hints.contains(&hint) {
                alone(selection);
                selection.hints.insert(hint);
            }
            json!({ "kind": "attachment", "hint": hint })
        }
        What::Picture => {
            layer.info.image.as_ref()?;
            right.number = "21.2.8";
            alone(selection);
            json!({ "kind": "image" })
        }
    })
}
