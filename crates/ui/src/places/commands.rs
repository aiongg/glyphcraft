//! The shell commands of the new window: what its keys and buttons do, for the control channel and the command search.

use craft::ui::runtime::commands::CommandRef;
use craft_ext::ui::list::{EditCommand, deliver};
use egui::Context;
use glyphcraft_engine::file_access;
use glyphcraft_window::State;
use serde_json::Value;

use super::edit::layers::{Peek, differs_from_saved};
use super::edit::ligature;
use super::frame::{self, Places, arrange, work};
use super::proof::{templates, text_file};
use super::{moved, used};
use crate::app::GlyphCraftApp;
use crate::app::clipboard::PasteKind;
use crate::places::change::steps::Step;
use crate::places::kit::panel::features as chips;
use crate::places::shared::stand::Stand;
use crate::shell::commands::{Module, UiCommand};
use crate::shell::dock::PanelId;
use crate::shell::params::{flag, quoted, string};

/// The setting that opens the new window instead of the old one.
pub const SETTING: &str = "appearance.newWindow";

pub const MODULE: Module = Module { commands: COMMANDS, run };

const COMMANDS: &[UiCommand] = &[
    UiCommand {
        id: "window.newWindow",
        label: "New Window Design",
        menu: &[],
        shortcut: None,
        params: "{on?: bool (default: the other one)} shows the window with places, or the one with panels; the choice is kept in the setting `appearance.newWindow`",
    },
    UiCommand {
        id: chips::COMMAND,
        label: "Show Feature Codes",
        menu: &[],
        shortcut: None,
        params: "{on?: bool (default: the other one)} shows every chip of a feature with its code of four letters, or with its name; the choice is kept in the setting `appearance.featureCodes`",
    },
    UiCommand {
        id: "places.go",
        label: "Go to Place",
        menu: &[],
        shortcut: None,
        params: "{place: start | glyphs | edit | marks | features | weights | proof | release, glyph?: name, master?: id (goes to the place it is drawn at; weights: brings Masters to the front with it selected, and beside an Edit it is linked to no line moves), fit?: bool (edit: false leaves the zoom as it is, where the glyph is otherwise shown large), line?: new (edit: the glyph, or the caret, in a new line), side?: left | right (edit), weight?: index in the row of masters and instances, axes?: {tag: number} (a place on the axes), layer?: id of a drawing (edit), pair?: [name, name] (edit), spot?: name of an anchor (marks), tool?: id of a tool (edit; the places draw, space and kern of older versions open edit with the tool select, space or kern, and change and compare open it with the panel Batch Edit or Compare), view?: masters | styles | axes | letter | word (weights), color?: shape | layers (edit: the color of the selected shapes, the list of color layers), rows?: {layer: id, shapes: [index]} (edit: the paths and components whose rows are lit in the panel Layers, once that drawing shows), checks?: font | files (edit: what the panel Checks is about), transform?: panel | batch (edit: the panel Transform shows its first tab, or Batch Edit gets a step that scales unless one scales, slants or moves; opens no panel), batch?: bool (edit, in the first place: the view of Batch Edit opens once its panel shows, where its recipe does something), step?: {kind: shape | accent | replace | space, part: name (shape: a corner glyph or a cap; accent: a mark; replace: the new part, which may be left open), from?: name (replace: the part it takes the place of), height?: baseline | xHeight | capHeight | ascender | descender, side?: left | right | both, source?: name of the glyph the shape comes from (all three with shape), way?: optical | tight | fixed, a?: units added to each sidebearing (optical), white?: units beside a straight side where the master has none of n, o, v, H, O and V (optical), b?: percent of the em (fixed), like?: [names] of glyphs the others are spaced like beside n, o, v, H, O and V (all five with space)} (place change, in the first place: Batch Edit shows this step alone, for all glyphs in every master, or with space in the master in use and, where several glyphs are selected in Glyphs and the one in Edit is among them, for those; and one's own recipe comes back when the panel closes), page?: combinations | one | missing | marks (marks), letters | checks | lines | names | credits | files (release), folder?: where Release writes, write?: bool (with page files and folder: write the files there now), with?: saved | id of a version, or path?: a font file (edit: the panel Compare sets the font against it), add?: true | languages | sets | font (glyphs: opens Add Glyphs there; with font it takes glyphs from the file at path, where one is given), path?: a text file in UTF-8 or UTF-16 of at most 1 MB (proof: the page shows its text once it was read, and the window says it when it cannot be), set?: id of a ready-made set, language?: script/id, or own?: path of an own set (glyphs), groups?: name of a glyph (edit, with the tool kern: the kerning groups large, at that glyph), second?: bool (the place beside the first)} shows a place, at a letter or a page; a value the place does not know is left out",
    },
    UiCommand {
        id: "places.arrange",
        label: "Arrange Places",
        menu: &[],
        shortcut: None,
        params: "{window?: an arrangement as ui.inspect gives it (what it lacks takes its default; of texts and other work in it only what the window lacks is taken), name?: a kept workspace to take, saveAs?: a name to keep the arrangement under, which happens after `window` or `name` is taken, remove?: a kept workspace to delete} arranges the places and panels of the window; without parameters it asks for a name to keep the arrangement under",
    },
    UiCommand {
        id: templates::COMMAND,
        label: "Proof Template",
        menu: &[],
        shortcut: None,
        params: "{name?: a kept template to take, saveAs?: a name to keep the settings of the proof under (one of the same name is replaced), remove?: a kept template to delete, second?: bool (the place beside the first; without it the side that shows Proof)} takes, keeps or deletes a template of Proof: its page, text, language, instance, size, line spacing, columns, format, paper and features; one of the three names is given, and without any it asks for a name to keep the settings under",
    },
    UiCommand {
        id: "view.leftPane",
        label: "Left Pane",
        menu: &["View"],
        shortcut: None,
        params: "{on?: bool} show or hide the pane at the left of the place that has the keys (omitted: toggle); refused while the window with panels shows",
    },
    UiCommand {
        id: "view.rightPane",
        label: "Right Pane",
        menu: &["View"],
        shortcut: None,
        params: "{on?: bool} show or hide the pane at the right of the place that has the keys (omitted: toggle); refused while the window with panels shows",
    },
    UiCommand {
        id: SPLIT,
        label: "Split Window",
        menu: &["View"],
        shortcut: None,
        params: "{on?: bool (default: the other one), place?: glyphs | edit | marks | features | weights | proof | release (default: Glyphs, or Edit beside Glyphs)} show or hide a second place beside the one that shows; a place that is named changes the one that stands there; refused while no font is open or the window with panels shows",
    },
    UiCommand {
        id: ONE_GLYPH,
        label: "One Glyph",
        menu: &["View"],
        shortcut: None,
        params: "{on?: bool (default: the other one)} show one glyph of the line in use alone in Edit, or the lines of text again; the tools Text, Spacing and Kerning give way to Select; refused while Edit does not show",
    },
    UiCommand {
        id: PREVIOUS,
        label: "Previous Glyph in Line",
        menu: &["View"],
        shortcut: None,
        params: "{} go to the glyph before the held one in its line in Edit, spaces left out; refused at the start of the line and while Edit does not show",
    },
    UiCommand {
        id: NEXT,
        label: "Next Glyph in Line",
        menu: &["View"],
        shortcut: None,
        params: "{} go to the glyph after the held one in its line in Edit, spaces left out; refused at the end of the line and while Edit does not show",
    },
    UiCommand {
        id: "view.resetWindow",
        label: "Reset Window",
        menu: &["View"],
        shortcut: None,
        params: "{} put the panes, the folded sections, the places in the bar and the panels back to how they start, and stay in the place that shows; refused while the window with panels shows",
    },
    UiCommand {
        id: TRANSFORM,
        label: "Transform",
        menu: &["Path", "Transform"],
        shortcut: None,
        params: "{} bring the panel Transform to the front, with its tab Transform; with several glyphs selected in Glyphs, the panel Batch Edit with a step that scales them; refused while the window with panels shows",
    },
    UiCommand {
        id: COLOR_SHAPE,
        label: "Color Shape",
        menu: &[],
        shortcut: None,
        params: "{} go to the color of the shapes selected in Edit: on the black drawing to the glyph's full-color layer, which is added in every master when the glyph has no color layer, else to its uppermost one, with the same shapes selected and their colors open; refused while Edit does not show",
    },
    UiCommand {
        id: Peek::Similar.command(),
        label: Peek::Similar.label(),
        menu: &[],
        shortcut: None,
        params: "{} show or hide a similar glyph behind the edited one in Edit: the row of it in the background of Layers, which is added the first time; refused while Edit does not show",
    },
    UiCommand {
        id: Peek::Styles.command(),
        label: Peek::Styles.label(),
        menu: &[],
        shortcut: None,
        params: "{} show or hide the instances added to the background of Layers in Edit; with none added, open the list of instances to add; refused while Edit does not show",
    },
    UiCommand {
        id: Peek::Saved.command(),
        label: Peek::Saved.label(),
        menu: &[],
        shortcut: None,
        params: "{} show or hide the outline of the edited glyph as it was last saved in Edit: the row of it in the background of Layers, which is added the first time; refused while Edit does not show",
    },
];

/// Colors the selected shapes, on the right click of a shape in Edit.
pub const COLOR_SHAPE: &str = "places.colorShape";

/// Shows the panel Transform.
pub const TRANSFORM: &str = "transform.show";

/// Shows or hides the second place.
pub const SPLIT: &str = "view.splitWindow";

/// Shows one glyph of a line alone, and goes to the one before or after it in the line.
pub const ONE_GLYPH: &str = "view.oneGlyph";
pub const PREVIOUS: &str = "view.previousGlyphInLine";
pub const NEXT: &str = "view.nextGlyphInLine";

/// The menu rows that only the window with places has.
pub const ROWS: &[&str] = &[
    "view.leftPane",
    "view.rightPane",
    SPLIT,
    ONE_GLYPH,
    PREVIOUS,
    NEXT,
    "view.resetWindow",
    "view.showMarkCloud",
    TRANSFORM,
    super::make::MAKE,
    super::doors::ADD,
    super::doors::REPLACE,
    ligature::MAKE,
];
/// The menu row that only the window with panels has: Reset Window does its work here.
pub const PANELS_ROW: &str = "window.resetLayout";

/// Shows the new window (`on`) or the old one.
pub fn switch(app: &mut GlyphCraftApp, on: bool) {
    if on == app.places.is_some() {
        return;
    }
    if on {
        let mut places = Places::stored(app);
        frame::panels::enter(&mut places, &mut app.view);
        app.places = Some(places);
    } else {
        frame::outside_command(app);
        frame::notes::give(app);
        if let Some(places) = app.places.take() {
            frame::panels::leave(&places, &mut app.view);
            app.kept_places = Some(places.stored_value());
        }
        app.view.between = None;
    }
    app.dress(on);
    app.view_changed();
}

fn run(app: &mut GlyphCraftApp, command: &CommandRef) -> Result<(), String> {
    let p = &command.params;
    match command.id.as_str() {
        "window.newWindow" => {
            let on = p.get("on").and_then(Value::as_bool).unwrap_or(app.places.is_none());
            if on != app.places.is_some() {
                crate::control::settings_scope(app).map_err(|e| format!("window.newWindow: {e}"))?;
            }
            app.session.settings_mut().set(SETTING, Value::Bool(on)).map_err(|e| e.to_string())?;
            switch(app, on);
            Ok(())
        }
        chips::COMMAND => {
            let on = flag(p, "on")?.unwrap_or(app.session.settings().get_bool(chips::SETTING) != Some(true));
            app.session.settings_mut().set(chips::SETTING, Value::Bool(on)).map_err(|e| e.to_string())
        }
        "places.go" => {
            let id = string(p, "place")?.ok_or("`place` is required")?;
            let place = super::def(moved::place(id)).ok_or("there is no such place")?.id;
            let panel = moved::panel(id);
            let mut p = p.clone();
            // A tool that is named goes before the one of a place that moved.
            if let Some(tool) = moved::tool(id).filter(|_| p.get("tool").is_none()) {
                super::put(&mut p, "tool", tool);
            }
            if panel == Some(super::edit::panels::batch::DEF.panel()) {
                super::put(&mut p, "batch", true);
            } else if let Some(p) = p.as_object_mut() {
                p.remove("step");
            }
            // It comes by `places.proofTemplate` alone, which looks at the file it names.
            if let Some(p) = p.as_object_mut() {
                p.remove("template");
            }
            let p = &p;
            with(app, |places, app| {
                places.read(app);
                if places.doc.is_none() && place != super::start::DEF.id {
                    return Err("no font is open".to_string());
                }
                let second = p.get("second").and_then(Value::as_bool).unwrap_or(false);
                if let Some(glyph) = string(p, "glyph")?
                    && places.doc.as_ref().is_none_or(|d| d.font.glyph(glyph).is_none())
                {
                    return Err("the font has no such glyph".to_string());
                }
                if let Some(path) = string(p, "path")?.filter(|_| place == super::proof::DEF.id) {
                    // What stands in it is told once it was read, as with a font to compare with.
                    text_file::path(path)?;
                }
                if let Some(step) = p.get("step") {
                    if second {
                        return Err("Batch Edit is in the first place: `step` goes without `second`".to_string());
                    }
                    let font = &places.doc.as_ref().ok_or("no font is open")?.font;
                    Step::handed(step, font)?;
                }
                let to = asked_place(places, &app.view.state, p, place, second)?;
                // A weight or a master that is named shows its own drawing, and none between the weights.
                let own = to
                    .as_ref()
                    .filter(|_| ["weight", "master"].iter().any(|named| p.get(*named).is_some_and(|v| !v.is_null())))
                    .and_then(|to| to.master().map(str::to_string));
                if second && places.second.is_none() {
                    places.beside(app, Some((place, arrange::Beside::Right)));
                }
                if let Some(id) = own {
                    places.with(app, second, |_, cx| super::edit::layers::show_own(cx, &id));
                }
                if place == super::edit::DEF.id {
                    places.go_at(app, second, place, p, to.as_ref());
                } else {
                    places.go(app, second, place, p);
                    if let Some(to) = to {
                        places.move_to(app, second, to);
                    }
                }
                match panel {
                    Some(panel) => super::edit::frame::show_panel(places, app, panel, Some(true)),
                    None => Ok(()),
                }
            })
        }
        "places.arrange" if p.is_null() || p.as_object().is_some_and(serde_json::Map::is_empty) => {
            if app.places.is_none() {
                return Err("the window with places is not shown (window.newWindow)".into());
            }
            let ask = crate::dialogs::find(crate::dialogs::workspaces::SAVE).ok_or("there is no dialog for the name")?;
            crate::dialogs::form::open(app, &ask, &serde_json::Map::new()).map(drop)
        }
        "places.arrange" => with(app, |places, app| arranged(places, app, p)),
        templates::COMMAND if [templates::TAKE, templates::KEEP, templates::DELETE].iter().all(|key| p.get(*key).is_none_or(Value::is_null)) => {
            if app.places.is_none() {
                return Err("the window with places is not shown (window.newWindow)".into());
            }
            let ask = crate::dialogs::find(crate::dialogs::proof_templates::SAVE).ok_or("there is no dialog for the name")?;
            let side = flag(p, "second")?.map(|second| ("second".to_string(), Value::Bool(second)));
            crate::dialogs::form::open(app, &ask, &side.into_iter().collect()).map(drop)
        }
        templates::COMMAND => with(app, |places, app| proof_template(places, app, p)),
        TRANSFORM => transform(app),
        "view.leftPane" | "view.rightPane" => {
            let on = flag(p, "on")?;
            with(app, |places, _| places.show_pane(command.id == "view.leftPane", on))
        }
        SPLIT => {
            let on = flag(p, "on")?;
            let place = match string(p, "place")? {
                Some(id) => {
                    Some(super::def(moved::place(id)).filter(|def| def.shows && def.id != super::start::DEF.id).ok_or("there is no such place")?.id)
                }
                None => None,
            };
            with(app, |places, app| {
                places.read(app);
                places.split(app, place, on)
            })
        }
        ONE_GLYPH => {
            let on = flag(p, "on")?;
            let shown = at_keys(app, |place, cx| {
                let now = place.one_glyph().ok_or(NOT_EDIT)?;
                place.show_one_glyph(on.unwrap_or(!now), cx)
            });
            shown.unwrap_or(Err(NO_PLACES)).map_err(str::to_string)
        }
        PREVIOUS | NEXT => {
            let next = command.id == NEXT;
            let went = at_keys(app, |place, cx| match place.one_glyph() {
                None => Err(NOT_EDIT),
                Some(_) if place.step_in_line(next, cx) => Ok(()),
                Some(_) => Err(if next { "no glyph comes after it in the line" } else { "no glyph comes before it in the line" }),
            });
            went.unwrap_or(Err(NO_PLACES)).map_err(str::to_string)
        }
        "view.resetWindow" => reset(app),
        COLOR_SHAPE => in_edit(app, &serde_json::json!({ "color": "shape" })),
        other => {
            let peek = Peek::of_command(other).ok_or_else(|| format!("unknown command {other}"))?;
            with(app, |places, app| {
                places.read(app);
                let second = edit_side(places).ok_or("Edit does not show")?;
                places.with(app, second, |made, _| made.peek(peek));
                Ok(())
            })
        }
    }
}

/// The place on the axes that `axes` and `weight` of `places.go` ask for, from where the side would stand without them
/// ([`Places::view_there`]). `weight` counts in the row that goes through the place `axes` names.
fn asked_place(places: &Places, state: &State, p: &Value, place: &str, second: bool) -> Result<Option<Stand>, String> {
    let (axes, weight, master) = (p.get("axes"), p.get("weight").and_then(Value::as_u64), string(p, "master")?);
    if axes.is_none() && weight.is_none() && master.is_none() {
        return Ok(None);
    }
    let mut view = places.view_there(state, second, place, p).ok_or("no font is open")?;
    let mut to = view.weight().map(|weight| weight.stand()).ok_or("the font has no weights")?;
    if let Some(at) = axes {
        let at = at.as_object().ok_or("`axes` must be an object of numbers by axis tag")?;
        for (tag, v) in at {
            let axis = view.doc.font.axes.iter().position(|a| a.tag == *tag).ok_or_else(|| format!("the font has no axis `{tag}`"))?;
            let v = v.as_f64().filter(|v| v.is_finite()).ok_or_else(|| format!("`{tag}` must be a number"))?;
            to = to.with(axis, v);
        }
        to = to.settled(&view.doc.font);
        view = places.view_at(&to).ok_or("no font is open")?;
    }
    if let Some(weight) = weight {
        let count = view.doc.weights.len();
        let there = usize::try_from(weight).ok().and_then(|weight| view.doc.weights.get(weight));
        to = there.map(|weight| weight.stand()).ok_or_else(|| format!("the row has {count} weights"))?;
    }
    if let Some(master) = master {
        to = Stand::at_master(&view.doc.font, master).ok_or("the font has no such master")?;
        // Masters selects it by itself, and beside an Edit that it is linked to no line moves for that.
        if place == super::weights::DEF.id {
            return Ok(None);
        }
    }
    Ok(Some(to))
}

/// The side of the window whose Edit the commands act on, `true` for the second: the one that has the keys, else the first.
pub fn edit_side(places: &Places) -> Option<bool> {
    places.doc.as_ref()?;
    let on_second = places.on_second && places.second.as_ref().is_some_and(|slot| slot.place == super::edit::DEF.id);
    (on_second || places.docks()).then_some(on_second)
}

/// Why the command of `peek` can't be chosen now.
pub fn peek_lacks(app: &GlyphCraftApp, peek: Peek) -> Option<&'static str> {
    let Some(places) = &app.places else { return Some("only the new window design has this") };
    let Some(second) = edit_side(places) else { return Some("go to Edit first") };
    if peek != Peek::Saved {
        return None;
    }
    match app.session.active() {
        Some(doc) if doc.path.is_none() => Some("save the font first"),
        Some(doc) if differs_from_saved(doc, &places.glyph_of(&app.view.state, second)) => None,
        _ => Some("the glyph is as it was saved"),
    }
}

/// Puts the window with places back to how it starts.
pub fn reset(app: &mut GlyphCraftApp) -> Result<(), String> {
    with(app, |places, app| {
        places.reset(app);
        Ok(())
    })
}

/// Shows or hides a panel of Edit, for `window.togglePanel`.
pub fn panel(app: &mut GlyphCraftApp, panel: PanelId, show: Option<bool>) -> Result<(), String> {
    with(app, |places, app| {
        places.read(app);
        super::edit::frame::show_panel(places, app, panel, show)
    })
}

/// Opens the window of Font Info at `at`, for `font.info`.
pub fn font_info(app: &mut GlyphCraftApp, at: &super::info::Where) -> Result<(), String> {
    with(app, |places, app| {
        places.read(app);
        super::info::window::open(places, app, at);
        Ok(())
    })
}

/// Shows Start, for the command that opens the Start Window of the window with panels.
pub fn start(app: &mut GlyphCraftApp) -> Result<(), String> {
    with(app, |places, app| {
        places.read(app);
        places.go(app, false, super::start::DEF.id, &Value::Null);
        Ok(())
    })
}

/// Opens Search, which finds more than the command palette of the window with panels.
pub fn search(app: &mut GlyphCraftApp) -> Result<(), String> {
    with(app, |places, app| {
        places.read(app);
        places.menus_open(app);
        places.search.begin();
        Ok(())
    })
}

/// The menu row that compares the font with a file, which the window with places answers with the panel Compare.
const COMPARE: &str = "document.compareWithFile";

/// Whether `command`, fired without parameters, leads to the panel Compare in the window with places.
pub fn compares(command: &CommandRef) -> bool {
    command.id == COMPARE && bare(command)
}

fn bare(command: &CommandRef) -> bool {
    command.params.is_null() || command.params.as_object().is_some_and(serde_json::Map::is_empty)
}

/// Moves, scales and slants whole glyphs, for scripts. Fired without parameters it leads to the panel Transform.
const TRANSFORMATIONS: &str = "path.transformations";

/// Shows the panel Transform, which is about the glyph on the canvas; for several glyphs of Glyphs, Batch Edit.
fn transform(app: &mut GlyphCraftApp) -> Result<(), String> {
    // Who is drawing already keeps the view.
    let comes = app.font_view_shows();
    let several = comes && app.view.tabs().selected().len() > 1;
    let (def, what) = if several { (super::edit::panels::batch::DEF, "batch") } else { (super::edit::panels::transform::DEF, "panel") };
    with(app, |places, app| {
        places.read(app);
        let glyph = places.doc.as_ref().map(|_| places.glyph_of(&app.view.state, places.active_side()).to_string()).ok_or("open a font first")?;
        let second = places.on_second && places.second.is_some();
        places.go(app, second, super::edit::DEF.id, &serde_json::json!({ "glyph": glyph, "fit": comes, "transform": what }));
        super::edit::frame::show_panel(places, app, def.panel(), Some(true))
    })
}

/// Spaces glyphs by their shapes, for scripts. Fired without parameters it leads to Batch Edit, which shows what comes of it
/// before anything changes.
const AUTO_SPACE: &str = "spacing.autoSpace";

/// The command that opens the panel a row of the menus leads to, for a `command` that is for scripts when it has parameters:
/// Transform, or Batch Edit with the step Auto Space as the settings have it.
pub fn door(app: &GlyphCraftApp, command: &CommandRef) -> Option<CommandRef> {
    if !bare(command) {
        return None;
    }
    match command.id.as_str() {
        TRANSFORMATIONS => Some(CommandRef::new(TRANSFORM)),
        // A step that could not be written is refused there.
        AUTO_SPACE => Some(super::doors::batch_edit(&serde_json::to_value(Step::space(app.session.settings())).unwrap_or_default())),
        _ => None,
    }
}

const DELETE: &str = "edit.delete";
const SELECT_ALL: &str = "edit.selectAll";
const SELECT_MASTER: &str = "view.selectMaster";

const NOT_EDIT: &str = "Edit does not show";
const NO_PLACES: &str = "the window with places is not shown (window.newWindow)";

/// The base glyph `name` of a component is to be edited: where Edit has the keys it comes into the line, behind the held glyph.
/// `false` elsewhere.
pub fn bring_behind(app: &mut GlyphCraftApp, name: &str) -> bool {
    app.places.is_some() && at_keys(app, |place, cx| place.bring_behind(&name.into(), cx)) == Some(true)
}

/// Runs `f` with the place that has the keys. `None` where there is none.
fn at_keys<R>(app: &mut GlyphCraftApp, f: impl FnOnce(&mut dyn super::Place, &mut super::PlaceCx<'_>) -> R) -> Option<R> {
    let mut out = None;
    let _ = with(app, |places, app| {
        let second = places.on_second && places.second.is_some();
        out = places.with(app, second, f);
        Ok(())
    });
    out
}

/// Whether a caret stands in a text of the place that has the keys: then Cut and Paste are about that text.
pub fn has_caret(app: &mut GlyphCraftApp) -> bool {
    at_keys(app, |place, _| place.takes_text()) == Some(true)
}

/// The text of the clipboard goes to the caret of the place that has the keys.
pub fn paste_text(app: &mut GlyphCraftApp, text: &str) {
    let _ = at_keys(app, |place, cx| place.paste_text(text, cx));
}

/// Copy, Cut, Delete and Paste while a caret stands in a text of a place are about that text. Returns whether they were.
fn edits_text(app: &mut GlyphCraftApp, command: &CommandRef) -> bool {
    let id = command.id.as_str();
    // The menu of the panel Glyphs names the glyphs it is about: they come before a caret in a line.
    if command.params.get("glyphs").is_some() {
        let pastes = id == "edit.paste" && ["json", "svg", "pdf", "text"].iter().all(|k| command.params.get(k).is_none_or(Value::is_null));
        if pastes {
            app.clipboard.request = Some(PasteKind::Glyphs);
        }
        return pastes;
    }
    // A held kerning pair comes before the drawing of its letters.
    let held = matches!(id, "edit.copy" | "edit.cut" | "edit.paste" | DELETE) && bare(command);
    if held && at_keys(app, |place, cx| place.edit_held(id, cx)) == Some(true) {
        return true;
    }
    match id {
        "edit.copy" | "edit.cut" | DELETE => {
            let Some(text) = at_keys(app, |place, cx| place.copy_text(id != "edit.copy", cx)).flatten() else { return false };
            if let Some(text) = text.filter(|_| id != DELETE) {
                app.clipboard.out = Some(text);
            }
            true
        }
        "edit.paste" | "edit.pasteSpecial" => {
            if !has_caret(app) {
                return false;
            }
            match command.params.get("text").and_then(Value::as_str) {
                Some(text) => paste_text(app, text),
                None => app.clipboard.request = Some(PasteKind::Text),
            }
            true
        }
        _ => false,
    }
}

/// Delete, by a key of the person's own, Search or a menu, goes where the key Delete goes ([`super::used`]): to the list that
/// has the keyboard, else to the part of the window used last. `false` when it is for the canvas, or names what to delete.
/// The commands that say what they delete always do so on the canvas.
fn deletes_elsewhere(ctx: &Context, places: &Places, command: &CommandRef) -> bool {
    let named = !command.params.is_null() && command.params.as_object().is_none_or(|params| !params.is_empty());
    if named || command.id != DELETE {
        return false;
    }
    let slot = places.active();
    if used::is_middle(ctx, slot.id, slot.place) {
        return deliver(ctx, EditCommand::Delete);
    }
    used::give(ctx, true);
    true
}

/// Whether `command`, which a key fired, came from Delete or Backspace with other keys held while something else than the
/// canvas was used last. These keys are for the canvas alone; by a menu or Search the same command runs.
pub fn deletes_aside(app: &GlyphCraftApp, command: &CommandRef) -> bool {
    let (Some(ctx), Some(places)) = (&app.window, &app.places) else { return false };
    let slot = places.active();
    used::DELETES.contains(&command.id.as_str()) && used::delete_came(ctx) && !used::is_middle(ctx, slot.id, slot.place)
}

/// Hands Select All, Delete and another master to the place that has the keys. `false` when the command is still to run.
pub(super) fn by_place(places: &mut Places, app: &mut GlyphCraftApp, command: &CommandRef) -> bool {
    let ctx = app.window.clone();
    if command.id == SELECT_ALL {
        if let Some(ctx) = &ctx {
            used::middle(ctx);
        }
        let second = places.on_second && places.second.is_some();
        return places.with(app, second, |place, cx| place.select_all(cx)).unwrap_or(false);
    }
    // Fired without a name, New Glyph asks for one. The control channel runs the command as it is.
    if command.id == "glyph.newGlyph" && command.params.as_object().is_none_or(|p| p.is_empty()) && places.doc.is_some() {
        places.new_glyph = Some(super::glyphs::new::NewGlyph::open(&app.session));
        return true;
    }
    if command.id == SELECT_MASTER
        && let Some(master) = asked_master(app, command)
    {
        let second = places.on_second && places.second.is_some();
        let choose = |cx: &mut super::PlaceCx<'_>| {
            super::edit::layers::show_own(cx, &master);
            cx.move_to_master(&master);
        };
        return places.with(app, second, |_, cx| choose(cx)).is_some();
    }
    ctx.is_some_and(|ctx| deletes_elsewhere(&ctx, places, command))
}

/// The id of the master `view.selectMaster` names, by its place in the font, its id or its name.
fn asked_master(app: &GlyphCraftApp, command: &CommandRef) -> Option<String> {
    let font = app.session.font().ok()?;
    let master = match command.params.get("master")? {
        Value::String(name) => font.masters.iter().find(|m| m.id == *name).or_else(|| font.masters.iter().find(|m| m.name == *name)),
        place => font.masters.get(usize::try_from(place.as_u64()?).ok()?),
    };
    master.map(|m| m.id.clone())
}

/// Hands Undo, Redo, Select All, Delete, another master and what is about a text to the place that has the keys, and shows
/// Transform, Batch Edit or Compare for the menu rows that lead there. `false` when the command is still to run.
pub fn fired(app: &mut GlyphCraftApp, command: &CommandRef) -> bool {
    if matches!(command.id.as_str(), "edit.undo" | "edit.redo") && app.places.is_some() {
        let redo = command.id == "edit.redo";
        return at_keys(app, |place, cx| place.undo(redo, cx)).unwrap_or(false);
    }
    let mut done = false;
    let _ = with(app, |places, app| {
        done = by_place(places, app, command);
        Ok(())
    });
    if done || (app.places.is_some() && edits_text(app, command)) {
        return true;
    }
    if app.places.is_some()
        && let Some(door) = door(app, command)
    {
        if let Err(error) = run(app, &door) {
            app.status = error;
        }
        return true;
    }
    if !compares(command) || app.places.is_none() {
        return false;
    }
    if let Err(error) = panel(app, super::edit::panels::compare::DEF.panel(), Some(true)) {
        app.status = error;
    }
    true
}

/// Shows the letter `glyph`, else the one that is held, in every weight that has a drawing of it: a strip in Edit, over the
/// texts, which stay as they are.
pub fn every_weight(app: &mut GlyphCraftApp, glyph: Option<&str>) -> Result<(), String> {
    with(app, |places, app| {
        places.read(app);
        let name = glyph.map_or_else(|| places.glyph_of(&app.view.state, places.active_side()).to_string(), str::to_string);
        let doc = &places.view_of(&app.view.state, places.active_side()).ok_or("no font is open")?.doc;
        let there = doc.font.glyph(&name).ok_or_else(|| format!("there is no glyph `{}`", quoted(&name)))?;
        if !doc.weights.iter().any(|weight| weight.drawn.as_deref().is_some_and(|id| there.layer(id).is_some())) {
            return Err(format!("glyph `{}` has no drawing in any weight", quoted(&name)));
        }
        let second = places.on_second && places.second.is_some();
        places.go(app, second, super::edit::DEF.id, &serde_json::json!({ "glyph": name, "weights": true }));
        Ok(())
    })
}

/// `places.arrange` with parameters. The window changes only once nothing can fail any more.
fn arranged(places: &mut Places, app: &mut GlyphCraftApp, p: &Value) -> Result<(), String> {
    let kept = places.setups.named.clone();
    let window = kept_workspaces(places, p).inspect_err(|_| places.setups.named = kept)?;
    places.settle(app);
    if let Some(window) = window {
        places.arrange(app, window);
        if let Some(name) = string(p, "saveAs")? {
            // As the places show it, with what the call left out. Should that be too much, the workspace stays as it was given.
            let now = places.arrangement();
            places.setups.save(name, &now);
        }
    }
    Ok(())
}

/// What `places.arrange` does to the kept workspaces, and the arrangement the window is to take. All that can fail is here.
fn kept_workspaces(places: &mut Places, p: &Value) -> Result<Option<arrange::Arrangement>, String> {
    if let Some(name) = string(p, "remove")? {
        places.setups.find(name).ok_or("there is no workspace with this name")?;
        places.setups.remove(name);
    }
    let window = match string(p, "name")? {
        Some(name) => Some(places.setups.find(name).ok_or("there is no workspace with this name")?),
        None => p.get("window").map(arrange::Arrangement::read).map(|window| {
            let file = |second: bool| Some(places.slot(second)?.made.get(super::proof::DEF.id)?.save().get("file")?.clone());
            work::without_outside(window, [false, true].map(file))
        }),
    };
    if let Some(name) = string(p, "saveAs")? {
        let given = window.clone().map_or_else(|| places.arrangement(), arrange::Arrangement::without_work);
        if !places.setups.save(name, &given) {
            return Err("a workspace needs a name, and there is room for 64 of them, 300 KB together; delete one first".into());
        }
    }
    Ok(window)
}

/// `places.proofTemplate` with a name. Nothing changes before all that can fail is done.
fn proof_template(places: &mut Places, app: &mut GlyphCraftApp, p: &Value) -> Result<(), String> {
    const NONE: &str = "there is no template with this name";
    places.read(app);
    let place = super::proof::DEF.id;
    let shows = |places: &Places, second: bool| places.slot(second).is_some_and(|slot| slot.place == place);
    let front = places.on_second && places.second.is_some();
    let side = [front, !front].into_iter().find(|side| shows(places, *side)).unwrap_or(front);
    let second = flag(p, "second")?.unwrap_or(side);
    if places.slot(second).is_none() {
        return Err("there is no place beside the first".into());
    }
    let mut kept = templates::read(&places.kept_work(templates::PART));
    let name = |key: &str| string(p, key).map(|name| name.map(str::trim));
    match (name(templates::TAKE)?, name(templates::KEEP)?, name(templates::DELETE)?) {
        (Some(name), None, None) => {
            let template = kept.remove(name).ok_or(NONE)?;
            if places.doc.is_none() {
                return Err("no font is open".into());
            }
            if templates::file(&template).is_some_and(|file| file_access::check_read(file).is_err()) {
                return Err("the text file of this template lies outside the folders this request may read".into());
            }
            places.go(app, second, place, &serde_json::json!({ "template": template }));
        }
        (None, Some(name), None) => {
            let now = if shows(places, second) { places.with(app, second, templates::now) } else { None };
            let all = templates::with(kept, name, now.ok_or("Proof does not show")?)?;
            places.keep_work(place, templates::PART, Value::Object(all));
        }
        (None, None, Some(name)) => {
            kept.remove(name).ok_or(NONE)?;
            places.keep_work(place, templates::PART, Value::Object(kept));
        }
        _ => return Err("give one of `name`, `saveAs` and `remove`".into()),
    }
    Ok(())
}

/// Has Edit carry out `what` ([`super::Place::open`]), where it shows.
pub fn in_edit(app: &mut GlyphCraftApp, what: &Value) -> Result<(), String> {
    with(app, |places, app| {
        places.read(app);
        if !places.docks() {
            return Err("Edit does not show".into());
        }
        places.with(app, false, |made, cx| made.open(what, cx));
        Ok(())
    })
}

/// Runs `f` on the new window's state.
fn with(app: &mut GlyphCraftApp, f: impl FnOnce(&mut Places, &mut GlyphCraftApp) -> Result<(), String>) -> Result<(), String> {
    let mut places = app.places.take().ok_or("the window with places is not shown (window.newWindow)")?;
    let out = f(&mut places, app);
    places.give_left(app);
    app.places = Some(places);
    out
}
