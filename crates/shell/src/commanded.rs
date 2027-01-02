//! The menu rows that are one command of the engine on what is chosen: the glyphs selected in the Glyphs view, else the open
//! letter with its selected nodes and shapes. The engine says which of them can be used and why not
//! (`commands.availability`), and fills in what is chosen (`commands.resolveTargets`).

use std::collections::{BTreeSet, HashMap};

use craft::keymap::Mods;
use craft::ui::menu::Alternate;
use craft::ui::runtime::commands::CommandRef;
use glyphcraft_kit::engine::EngineError;
use glyphcraft_kit::engine::model::LayerSide;
use glyphcraft_kit::message::after;
use glyphcraft_kit::state::Picked;
use glyphcraft_kit::times::timed;
use glyphcraft_kit::{Cx, Front, NOT_IN_BACKGROUND, NOT_IN_MASK, Value, json, plain};
use glyphcraft_tools::Selection;

use crate::app::App;
use crate::rows::{REDO, UNDO};
use crate::undo::newest;
use crate::window::Help;

/// What the id of a row has at its end while Option is held.
const HELD: &str = ".option";

struct Commanded {
    row: &'static str,
    command: &'static str,
    /// What runs while Option is held.
    held: Option<&'static str>,
}

const fn on(row: &'static str, command: &'static str) -> Commanded {
    Commanded { row, command, held: None }
}

const fn or(row: &'static str, command: &'static str, held: &'static str) -> Commanded {
    Commanded { row, command, held: Some(held) }
}

static ROWS: &[Commanded] = &[
    on("glyph.revert-glyph", "file.revertGlyph"),
    // Anchors and composites are matched across masters, so the plain rows take all of them.
    or("glyph.reset-anchors", "glyph.resetAnchorsForAllMasters", "glyph.resetAnchors"),
    or("glyph.set-anchors", "glyph.setAnchorsForAllMasters", "glyph.setAnchors"),
    or("glyph.create-composite", "glyph.createCompositeAllMasters", "glyph.createComposite"),
    or("glyph.update-metrics", "glyph.updateMetrics", "glyph.updateMetricsForAllMasters"),
    or("path.correct-path-direction", "path.correctPathDirection", "path.correctPathDirectionForAllMasters"),
    or("path.reverse-contours", "path.reverseContours", "path.reverseContoursForAllMasters"),
    or("path.remove-overlap", "path.removeOverlap", "path.removeOverlapForAllMasters"),
    or("path.expand-outline", "path.expandOutline", "path.expandOutlineForAllMasters"),
    or("path.add-extremes", "path.addExtremes", "path.forceExtremes"),
    or("path.tidy-up-paths", "path.tidyUpPaths", "path.tidyUpPathsForAllMasters"),
    or("path.round-coordinates", "path.roundCoordinates", "path.roundCoordinatesForAllMasters"),
    or("path.align-selection", "path.alignSelection", "path.alignSelectionInAllMasters"),
    on("path.transform-again", AGAIN),
    on("path.move-along-slant", "path.toggleMoveAlongSlant"),
    or("path.clear-layer", "path.clearLayer", "path.clearLayerForAllMasters"),
    on("path.convert-to-cubic", "path.convertToCubic"),
    on("path.convert-to-quadratic", "path.convertToQuadratic"),
    or("path.selection-to-background", "path.selectionToBackground", "path.addSelectionToBackground"),
    on("path.swap-with-background", "path.swapWithBackground"),
    on("path.clear-background", "path.clearBackground"),
];

const TO_BACKGROUND: [&str; 2] = ["path.selectionToBackground", "path.addSelectionToBackground"];
const NOTHING_TO_COPY: &str = "Nothing to copy";
const AGAIN: &str = "transform.again";
const PICTURE_LOCKED: &str = "This picture is locked";
/// Change drawings in front only: a background has no anchors, and no composite.
const IN_FRONT: [&str; 6] = [
    "glyph.createComposite",
    "glyph.createCompositeAllMasters",
    "glyph.resetAnchors",
    "glyph.resetAnchorsForAllMasters",
    "glyph.setAnchors",
    "glyph.setAnchorsForAllMasters",
];
/// Change the letter or its background, and not the mask that is open, like [`IN_FRONT`].
const BESIDE_MASK: [&str; 4] = ["path.clearBackground", "path.swapWithBackground", "path.clearLayer", "path.clearLayerForAllMasters"];
/// The same of rows that are no single command, beside all of the menu Filter.
const ROWS_BESIDE_MASK: [&str; 7] = [
    "edit.paste-after",
    "edit.paste-special",
    "glyph.add-component",
    "glyph.create-component-from-selection",
    DECOMPOSE,
    "glyph.reorder-shapes",
    "path.background-from-file",
];
const DECOMPOSE: &str = "glyph.decompose";
/// Work in the open letter although its master has no layer of it yet: they make it, or change no drawing of that master alone.
const WITHOUT_LAYER: [&str; 4] = ["file.revertGlyph", "glyph.createComposite", "glyph.createCompositeAllMasters", "path.toggleMoveAlongSlant"];
const NOTHING_DRAWN: &str = "Nothing is drawn yet";

/// Commands that change the letter in all masters, so that these keep matching. A version, a special layer or the background
/// is changed alone.
const TOGETHER: [&str; 4] = ["path.convertToCubic", "path.convertToQuadratic", "path.addExtremes", "path.forceExtremes"];
/// Those of them that change what is selected, if anything is.
const SELECTED_TOGETHER: [&str; 2] = ["path.addExtremes", "path.forceExtremes"];

/// What the button does that stands beside "The masters no longer match", for commands that can do the same in all masters.
const IN_ALL_MASTERS: [(&str, &str); 1] = [("path.tidyUpPaths", "Tidy Up All Masters")];

/// What is chosen, in the words of the engine's queries.
#[derive(Clone, Debug, Default, PartialEq)]
struct Chosen {
    overview: bool,
    picked: Picked,
    letter: Option<String>,
    master: Option<String>,
    layer: Option<String>,
    side: LayerSide,
    /// The master of the open letter has no layer of it.
    undrawn: bool,
    selection: Selection,
    /// The selected picture behind the letter: whether it is locked.
    picture: Option<bool>,
}

impl Chosen {
    fn of(cx: &Cx<'_>) -> Chosen {
        let own = |text: Option<&str>| text.map(str::to_owned);
        let tab = cx.tab();
        let picked = if tab.is_none() { cx.stand.picked.clone() } else { cx.selected_letters().into() };
        Chosen {
            overview: tab.is_none() || !picked.is_empty(),
            picked,
            letter: own(tab.and_then(|tab| tab.open_letter())),
            master: own(cx.master()),
            layer: own(cx.layer()),
            side: cx.side(),
            undrawn: tab.is_some_and(|tab| {
                let glyph = tab.open_letter().and_then(|name| cx.font()?.glyph(name));
                glyph.zip(cx.layer()).is_some_and(|(glyph, id)| glyph.layers.iter().all(|layer| layer.id != id))
            }),
            selection: tab.map(|tab| tab.selection.clone()).unwrap_or_default(),
            picture: picture(cx),
        }
    }

    /// Whether something is selected that can go to the background.
    fn copies_part(&self) -> bool {
        !(self.selection.points.is_empty() && self.selection.shapes.is_empty() && self.selection.anchors.is_empty())
    }

    /// Why `command` is not for the side that is worked on.
    fn not_here(&self, command: &str) -> Option<&'static str> {
        let in_front = IN_FRONT.contains(&command);
        if self.side.is_mask() && (in_front || TO_BACKGROUND.contains(&command) || BESIDE_MASK.contains(&command)) {
            return Some(NOT_IN_MASK);
        }
        (in_front && !self.side.is_outline()).then_some(NOT_IN_BACKGROUND)
    }

    /// Why `command` can't change the picture that is selected.
    fn held(&self, command: &str) -> Option<&'static str> {
        (command == AGAIN && self.picture == Some(true)).then_some(PICTURE_LOCKED)
    }

    /// Whether `command` needs a layer that the open letter doesn't have.
    fn lacks_layer(&self, command: &str) -> bool {
        self.undrawn && !self.overview && !command.ends_with("ForAllMasters") && !WITHOUT_LAYER.contains(&command)
    }

    /// The parameters of `commands.availability`.
    fn availability(&self) -> Value {
        let mut targets = json!({ "layer": self.layer });
        if let Some(map) = targets.as_object_mut() {
            let letter = self.letter.iter();
            let glyphs: Vec<&String> = if self.overview { self.picked.iter().collect() } else { letter.collect() };
            map.insert("glyphs".to_owned(), json!(glyphs));
            // One entry says as much as all of them here.
            if let (Some(node), false) = (self.selection.points.first(), self.overview) {
                map.insert("points".to_owned(), json!([node]));
            }
            if let (Some(shape), false) = (self.selection.shapes.first(), self.overview) {
                map.insert("shapes".to_owned(), json!([shape]));
            }
            if let (Some(anchor), false) = (self.selection.anchors.first(), self.overview) {
                map.insert("anchors".to_owned(), json!([anchor]));
            }
            if self.picture.is_some() {
                map.insert("image".to_owned(), json!(true));
            }
        }
        let ids: BTreeSet<&str> = commands().collect();
        json!({ "ids": ids, "view": if self.overview { "fontView" } else { "edit" }, "targets": targets })
    }

    /// The parameters of `commands.resolveTargets` for `command`.
    fn targets(&self, command: &str) -> Value {
        let mut asked = json!({
            "command": command,
            "front": if self.overview { "fontView" } else { "editView" },
            "side": self.side.as_str(),
            "selection": self.selection,
        });
        if let Some(map) = asked.as_object_mut() {
            if self.overview {
                map.insert("glyphs".to_owned(), json!(self.picked));
            }
            if self.picture.is_some() {
                map.insert("image".to_owned(), json!(true));
            }
            for (key, value) in [("editedGlyph", &self.letter), ("master", &self.master), ("layer", &self.layer)] {
                if let Some(value) = value {
                    map.insert(key.to_owned(), json!(value));
                }
            }
        }
        asked
    }

    /// What a command of [`TOGETHER`] gets instead of the layer that shows, which it would get as `params`.
    fn together(&self, command: &str, params: Option<&Value>) -> Option<Value> {
        let own = !self.side.is_outline() || (!self.overview && self.layer != self.master);
        let glyphs: Vec<&String> = if self.overview { self.picked.iter().collect() } else { self.letter.iter().collect() };
        if !TOGETHER.contains(&command) || own {
            return None;
        }
        if SELECTED_TOGETHER.contains(&command) {
            let mut params = params?.clone();
            params.as_object_mut()?.insert("allMasters".to_owned(), json!(true));
            return Some(params);
        }
        match glyphs.as_slice() {
            [] => None,
            // Named alone, a locked letter is refused with a sentence; among several it is left out.
            [glyph] => Some(json!({ "glyph": glyph, "allMasters": true })),
            _ => Some(json!({ "glyphs": glyphs, "allMasters": true })),
        }
    }
}

/// Whether the picture behind the open letter is locked, where it is what is selected.
fn picture(cx: &Cx<'_>) -> Option<bool> {
    let tab = cx.tab().filter(|tab| cx.stand.picture && tab.selection.is_empty() && !cx.in_mask())?;
    let id = cx.layer()?;
    let layer = cx.font()?.glyph(tab.open_letter()?)?.layers.iter().find(|layer| layer.id == id)?;
    Some(layer.image_on(cx.side())?.locked)
}

/// Whether the layer of the open letter has a shape or an anchor.
fn has_drawing(cx: &Cx<'_>) -> bool {
    let open = || {
        let id = cx.layer()?;
        cx.font()?.glyph(cx.tab()?.open_letter()?)?.layers.iter().find(|layer| layer.id == id)
    };
    open().is_some_and(|layer| !(layer.shapes.is_empty() && layer.anchors.is_empty()))
}

/// Which rows can be used, as the engine said last, and what that was about.
#[derive(Default)]
pub struct Offers {
    about: Option<(Option<u64>, u64, Chosen)>,
    /// Why a command can't be used.
    refused: HashMap<String, String>,
    checked: HashMap<String, bool>,
}

/// What a row of the menu shows.
pub struct Offer<'a> {
    pub refused: Option<&'a str>,
    pub checked: Option<bool>,
    pub held: Option<Alternate>,
}

impl Offers {
    /// `None` for a row that is no command of the engine.
    pub fn of(&self, row: &str) -> Option<Offer<'_>> {
        let own = ROWS.iter().find(|own| own.row == row)?;
        let held = own.held.map(|_| Alternate::new(Mods::ALT, CommandRef::new(format!("{row}{HELD}"))));
        Some(Offer { refused: self.refused.get(own.command).map(String::as_str), checked: self.checked.get(own.command).copied(), held })
    }
}

/// The rows that run something else while Option is held, by the id that is then run, with the name of the row.
pub fn held_rows() -> impl Iterator<Item = (String, &'static str)> {
    ROWS.iter().filter(|own| own.held.is_some()).map(|own| (format!("{}{HELD}", own.row), own.row))
}

/// Every command a row can run.
fn commands() -> impl Iterator<Item = &'static str> {
    ROWS.iter().flat_map(|own| [Some(own.command), own.held]).flatten()
}

/// Why the row `id` can't be used while a mask or a background is open.
pub(crate) fn not_behind(cx: &Cx<'_>, id: &str) -> Option<&'static str> {
    if cx.in_mask() {
        return (id.starts_with("filter.") || ROWS_BESIDE_MASK.contains(&id)).then_some(NOT_IN_MASK);
    }
    // It widens the letter, which one doesn't work on then.
    (id == "edit.paste-after" && cx.in_background()).then_some(NOT_IN_BACKGROUND)
}

impl App {
    /// Asks the engine again which rows can be used, when the font or what is chosen changed.
    pub(crate) fn offer(&mut self) {
        let about = (self.window.font, self.changes, self.read(Chosen::of));
        if self.window.offers.about.as_ref() == Some(&about) || self.window.font.is_none() {
            return;
        }
        let answer = self.session.query("commands.availability", &about.2.availability()).unwrap_or_else(|e| {
            log::error!("which menu rows can be used: {e}");
            Value::Null
        });
        let list = |key: &str| answer.get(key).and_then(Value::as_array).into_iter().flatten();
        let id = |entry: &Value| entry.get("id").and_then(Value::as_str).unwrap_or_default().to_owned();
        let mut refused: HashMap<String, String> =
            list("commands").filter_map(|entry| Some((id(entry), entry.get("reason")?.as_str()?.to_owned()))).collect();
        for command in commands() {
            if let Some(words) = about.2.not_here(command).or_else(|| about.2.held(command)) {
                refused.insert(command.to_owned(), words.to_owned());
            }
        }
        if self.nothing_to_copy(&about.2) {
            for command in TO_BACKGROUND {
                refused.entry(command.to_owned()).or_insert_with(|| NOTHING_TO_COPY.to_owned());
            }
        }
        for command in commands().filter(|command| about.2.lacks_layer(command)) {
            refused.entry(command.to_owned()).or_insert_with(|| NOTHING_DRAWN.to_owned());
        }
        let checked = list("switches").filter_map(|entry| Some((id(entry), entry.get("checked")?.as_bool()?))).collect();
        self.window.offers = Offers { about: Some(about), refused, checked };
    }

    /// Runs a row that is a command of the engine. `false` when it is none.
    pub(crate) fn run_commanded(&mut self, id: &str) -> bool {
        let (row, held) = id.strip_suffix(HELD).map_or((id, false), |row| (row, true));
        let Some(own) = ROWS.iter().find(|own| own.row == row) else { return false };
        // A background is changed alone, so Option adds nothing there.
        let command = own.held.filter(|_| held && !self.read(|cx| cx.in_background())).unwrap_or(own.command);
        if !self.work_here() {
            crate::working::ANOTHER.clone_into(&mut self.window.say);
            return true;
        }
        if let Err(words) = self.run_on_chosen(command) {
            self.window.say = words;
        }
        // A switch changes no font, but its check mark.
        self.window.offers = Offers::default();
        true
    }

    /// With nothing selected the whole drawing goes to the background: not an empty one, which would only clear it, and
    /// not the background itself.
    fn nothing_to_copy(&self, chosen: &Chosen) -> bool {
        !chosen.overview && !chosen.copies_part() && (!chosen.side.is_outline() || !self.read(has_drawing))
    }

    fn run_on_chosen(&mut self, command: &str) -> Result<(), String> {
        let chosen = self.read(Chosen::of);
        // A key runs its row without looking whether it is gray.
        if let Some(words) = chosen.not_here(command).or_else(|| chosen.held(command)) {
            return Err(words.to_owned());
        }
        if TO_BACKGROUND.contains(&command) && self.nothing_to_copy(&chosen) {
            return Err(NOTHING_TO_COPY.to_owned());
        }
        if chosen.lacks_layer(command) {
            return Err(NOTHING_DRAWN.to_owned());
        }
        // The layer that is cleared is the one worked on.
        let command = if chosen.side == LayerSide::Background && command == "path.clearLayer" { "path.clearBackground" } else { command };
        let found = timed("a menu command: what it is for", || self.session.query("commands.resolveTargets", &chosen.targets(command)));
        let found = found.map_err(|e| plain(&e))?;
        if let Some(words) = found.get("refused").and_then(Value::as_str) {
            return Err(words.to_owned());
        }
        let run = found.get("run").ok_or("The command could not be run")?;
        let (id, empty) = (run.get("command").and_then(Value::as_str).unwrap_or(command), json!({}));
        let together = chosen.together(id, run.get("params"));
        let params = together.as_ref().or(run.get("params")).unwrap_or(&empty);
        let (own, with) = (id.to_owned(), params.clone());
        let then = move |app: &mut App, done: Result<Value, EngineError>| match done {
            Ok(reply) => app.after_commanded(&own, &with, &reply),
            Err(e) => app.window.say = plain(&e),
        };
        if self.begin_many(id, params, then) {
            return Ok(());
        }
        let reply = self.execute(id, params)?;
        self.after_commanded(id, params, &reply);
        Ok(())
    }

    /// Says what came of a command, and selects what it left selected.
    fn after_commanded(&mut self, command: &str, params: &Value, reply: &Value) {
        self.say_after(reply);
        self.offer_all_masters(command, params, reply);
        // Nodes and shapes have other places after many commands: the reply says where the selected ones are.
        if let Front::Tab(tab) = self.window.stand.front
            && let Some(selection) = reply.get("selection").and_then(|selection| Selection::from_reply(selection).ok())
            && let Some(tab) = self.desk().tab_mut(tab)
        {
            tab.selection = selection;
        }
        self.ctx.request_repaint();
    }

    /// A button beside what the foot says when `command` changed one master so that the masters no longer match: it takes the
    /// step back and does the same in all masters, which decides about them together.
    fn offer_all_masters(&mut self, command: &str, params: &Value, reply: &Value) {
        let Some((command, label)) = IN_ALL_MASTERS.iter().copied().find(|(one, _)| *one == command) else { return };
        let unlike = reply.get("incompatible").and_then(Value::as_array).is_some_and(|names| !names.is_empty());
        let mut params = params.clone();
        let (true, Some(map), Ok(doc)) = (unlike, params.as_object_mut(), self.session.doc()) else { return };
        map.insert("allMasters".to_owned(), json!(true));
        let made = newest(doc);
        let then = move |cx: &Cx<'_>| {
            cx.work(move |session, desk, stand| {
                if session.doc().map(newest).ok() != Some(made) {
                    return Some("Other changes came after it".to_owned());
                }
                if let Err(e) = session.execute(UNDO, &json!({})) {
                    return Some(plain(&e));
                }
                let reply = match session.execute(command, &params) {
                    Ok(reply) => reply,
                    Err(e) => {
                        // What was there before the click stays.
                        let back = session.execute(REDO, &json!({}));
                        return Some(plain(&back.err().unwrap_or(e)));
                    }
                };
                if let Front::Tab(tab) = stand.front
                    && let Some(selection) = reply.get("selection").and_then(|selection| Selection::from_reply(selection).ok())
                    && let Some(tab) = desk.tab_mut(tab)
                {
                    tab.selection = selection;
                }
                Some(after(&reply, session.font().ok()).unwrap_or_default())
            });
        };
        self.window.help = Some(Help { words: self.window.say.clone(), label: label.to_owned(), then: Box::new(then) });
    }
}

#[cfg(test)]
mod tests {
    use glyphcraft_kit::list::{self, Node};
    use glyphcraft_kit::state::Drawing;

    use super::*;

    /// A black and white page of 2 × 2 pixels.
    const PAGE: &[u8] = b"\x89\x50\x4e\x47\x0d\x0a\x1a\x0a\x00\x00\x00\x0d\x49\x48\x44\x52\x00\x00\x00\x02\x00\x00\x00\x02\x08\x00\x00\x00\x00\x57\xdd\x52\xf8\x00\x00\x00\x0c\x49\x44\x41\x54\x78\xda\x63\x60\xf8\x0f\x84\x00\x06\x00\x01\xff\xad\x2c\x37\x25\x00\x00\x00\x00\x49\x45\x4e\x44\xae\x42\x60\x82";

    /// Rows of the menus Edit, Glyph and Path that are neither refused in a mask nor run below. The canvas carries out the first
    /// seven (`edit_tests.rs` there); the others work on the mask, or change no drawing of the open letter.
    const KNOWN: [&str; 31] = [
        "edit.cut",
        "edit.copy",
        "edit.paste",
        "edit.duplicate",
        "edit.delete",
        "edit.select-all",
        "edit.deselect-all",
        "edit.undo",
        "edit.redo",
        "edit.find-glyph",
        "edit.rename-glyphs",
        "edit.new-line",
        "edit.sample-text",
        "edit.add-placeholder",
        "edit.show-all-masters",
        "edit.kerning-groups",
        "glyph.add-glyphs",
        "glyph.new-glyph",
        "glyph.duplicate",
        "glyph.add-form",
        "glyph.delete-glyph",
        "glyph.update-glyph-info",
        "glyph.reviewed",
        "glyph.to-review",
        // They move the sidebearings, which belong to the letter whatever is open in it.
        "glyph.transform-metrics",
        "glyph.auto-space",
        "path.subtract",
        "path.intersect",
        "path.exclude",
        "path.transformations",
        "path.edit-background",
    ];

    /// Turns red when a row reaches past the mask that is open: what it did to the letter or its background isn't seen there.
    /// A new row is red until it is refused there, or stands among the known ones.
    #[test]
    fn no_row_changes_the_letter_or_its_background_while_a_mask_is_open() {
        let page = std::env::temp_dir().join(format!("glyphcraft-mask-rows-{}.png", std::process::id()));
        std::fs::write(&page, PAGE).unwrap();
        let mut app = App::for_test();
        let square = |x: i32, side: &str| {
            let node = |x: i32, y: i32| json!({ "x": x, "y": y, "type": "line" });
            json!({ "glyph": "A", "side": side, "closed": true, "nodes": [node(x, 0), node(x + 200, 0), node(x + 200, 300), node(x, 300)] })
        };
        for (id, params) in [
            ("file.new", json!({})),
            ("path.addPath", square(0, "foreground")),
            ("path.addPath", square(50, "background")),
            ("glyph.addComponent", json!({ "glyph": "A", "side": "background", "component": "B" })),
            ("anchor.add", json!({ "glyph": "A", "name": "top", "x": 100, "y": 300 })),
            ("glyph.addImage", json!({ "files": [page], "glyphs": ["A"] })),
            ("image.addMask", json!({ "glyph": "A" })),
            ("path.addPath", square(100, "mask")),
        ] {
            app.session.execute(id, &params).unwrap();
        }
        app.settle();
        let tab = app.desk().add(vec!["A".to_owned()]).unwrap();
        app.desk().tab_mut(tab).unwrap().leave_text();
        app.window.stand.front = Front::Tab(tab);

        let side = |app: &mut App, side: &str| app.session.query("layer.inspect", &json!({ "glyph": "A", "side": side })).unwrap();
        let beside = |app: &mut App| (side(app, "foreground"), side(app, "background"));
        let (before, mask) = (beside(&mut app), side(&mut app, "mask"));
        let (mut wrong, mut edited) = (Vec::new(), 0);
        let held = ROWS.iter().filter(|own| own.held.is_some()).map(|own| format!("{}{HELD}", own.row));
        // Revert Glyph is about the whole letter.
        for row in ROWS.iter().map(|own| own.row.to_owned()).filter(|row| row != "glyph.revert-glyph").chain(held) {
            let open = app.desk().tab_mut(tab).unwrap();
            open.open_drawing(Drawing { layer: None, background: false, mask: true });
            open.selection = Selection { shapes: BTreeSet::from([1]), ..Selection::new() };
            app.act("a row", |app| drop(app.run_row(&row)));
            app.settle();
            if beside(&mut app) != before {
                wrong.push(row);
            }
            if side(&mut app, "mask") != mask {
                edited += 1;
                app.act(UNDO, |app| drop(app.run_row(UNDO)));
            }
            assert_eq!(side(&mut app, "mask"), mask);
        }
        let _ = std::fs::remove_file(&page);
        let menus = list::menus().iter().filter(|menu| ["Edit", "Glyph", "Path"].contains(&menu.name));
        for row in menus.flat_map(|menu| &menu.rows).filter_map(|node| if let Node::Row(row) = node { Some(row) } else { None }) {
            let refused = app.read(|cx| not_behind(cx, row.id)).is_some();
            if !(row.later || refused || KNOWN.contains(&row.id) || ROWS.iter().any(|own| own.row == row.id)) {
                wrong.push(row.id.to_owned());
            }
        }
        assert_eq!(wrong, Vec::<String>::new());
        assert!(edited > 3, "{edited} rows changed the mask");
    }
}
