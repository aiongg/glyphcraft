//! In the window with places, what changes how a glyph is built goes to all its masters, whatever Edit All Masters says
//! (`glyphcraft_engine::cmd::every_master`), because the weights between them are calculated only while they match. This
//! module sends it there ([`building`]), has the second way, for the master in use alone ([`ONLY`]), and says what came of
//! it ([`message`]).
//!
//! | What the person does | Goes to |
//! |---|---|
//! | a command that builds: from a menu, a key, a panel, a dialog | all masters that match |
//! | the same with a tool on the canvas: drawing, erasing, cutting, moving | the master in use, or all with Edit All Masters |
//! | adding a node to a path, converting a node or a segment with a tool | all masters that match |
//! | Cut, and Paste of what was copied from all masters: each gets its own | all masters that match |
//! | Paste of anything else | the master in use, or all with Edit All Masters |
//! | a command under "In Regular Only", or a button pressed with Alt | the master in use |
//! | anything on a background, a color layer or a kept version | that layer |
//!
//! A panel that repairs one master says so with `matchLayers: false`, which keeps its command there. A batch whose steps are
//! for masters that a person or a panel chose, also when that is a single one, says so with `everyMaster: false`
//! ([`for_chosen`]); Batch Edit for all of them with `everyMaster: "listed"` ([`LISTED`]).
//!
//! Copy and Cut ask for the same parts of the other masters ([`naming`]), whatever a cut takes them from: a paste knows by that
//! what it has for each. With Edit All Masters on, a paste in another glyph gives a master for which the copy has nothing the
//! same shapes as the one in use, and the anchors it lacks.

use std::collections::BTreeSet;

use craft::i18n::fmt;
use craft::ui::runtime::commands::CommandRef;
use craft::ui::runtime::env::WordSet as _;
use glyphcraft_engine::cmd::every_master::{Goes, Open, REPEAT, goes, goes_now, parted};
use glyphcraft_engine::interp::labels::layer_title;
use glyphcraft_engine::interp::{Designspace, missing};
use glyphcraft_engine::model::{Font, Layer, Shape};
use serde_json::{Map, Value, json};

use super::commands::{Module, UiCommand};
use super::every_weight::{Everywhere, glyphs_in, stays};
use crate::app::GlyphCraftApp;
use crate::app::clipboard::PasteKind;
use crate::app::font_view;
use crate::app::notices::{self, counted};
use crate::app::plain_text;
use crate::app::targets::BATCH;
use crate::app::tongue::Tongue;
use crate::places::edit::missing::MissingWords;
use crate::places::kit::panel::Reach;
use crate::places::shared::doc::Doc;

mod locked;

use locked::Found;

const COPY: &str = "edit.copy";
const CUT: &str = "edit.cut";
const PASTE: &str = "edit.paste";

/// Runs a command on the master in use alone.
pub const ONLY: &str = "glyph.inThisMasterOnly";

/// These find the masters that match themselves, and name the others in their reply ([`makes_part`]).
const FROM_SELECTION: &str = "glyph.componentFromSelection";
const CORNER_FROM_SELECTION: &str = "cornerComponent.fromSelection";
const CAP_FROM_SELECTION: &str = "capComponent.fromSelection";

/// What a tool does to a path that is there goes to all masters at once: one that lacked the node would no longer match.
const AT_ONCE: &[&str] = &["path.addNodesAtLine", "path.convertNodes", "path.convertSegmentToCurve", "path.insertNode"];

/// What the Knife and the Eraser send, for the master in use or, with Edit All Masters, for all. The others are cut at the same
/// nodes and segments, a segment at the same share of its length, not along the same line.
const CUTS: &[&str] = &["edit.delete", "path.cutWithLine", "path.deleteAndBreak", "path.erase", "path.openAtLine"];

/// The steps that put shapes somewhere else in a glyph. An `edit.delete` of the same shapes after one of them makes the two a
/// move.
const PUTS: &[&str] = &["layers.copyShapes", "path.addSelectionToBackground"];

/// They say nothing while the masters that matched still do: what they change is seen at once.
const QUIET: &[&str] = &[
    "path.addNodesAtLine",
    "path.convertNodes",
    "path.convertSegmentToCurve",
    "path.insertNode",
    "path.makeNodeFirst",
    "path.reverseContours",
    "path.setCorner",
];

pub const MODULE: Module = Module {
    commands: &[UiCommand {
        id: ONLY,
        label: "In This Master Only",
        menu: &[],
        shortcut: None,
        params: "{command: id (a command that changes how a glyph is built, such as glyph.decomposeGlyph), params?: object (what its row gives it)} run it as its menu row does, on the master in use alone; without this it goes to every master of the glyph that matches",
    }],
    run,
};

craft::ui::words! {
    /// What the window says of the masters after a command.
    pub struct EveryMasterWords {
        /// The submenu of the commands for the master in use; `{master}` is its name.
        only: "glyphcraftEveryMaster.only" = "In {master} Only";
        /// Cut or Paste for one master where no drawing has the keys; `{master}` is its name.
        no_drawing: "glyphcraftEveryMaster.noDrawing" = "Open a glyph in Edit to cut or paste in {master} only.";
        /// The same where no master is in use.
        no_drawing_at_all: "glyphcraftEveryMaster.noDrawingAtAll" = "Open a glyph in Edit to cut or paste in one master only.";
        /// Paste for one master, when more than one glyph was copied.
        several_glyphs: "glyphcraftEveryMaster.severalGlyphs" = "Several glyphs were copied. They can’t be pasted into one master.";
        /// After the name of a command.
        only_in: "glyphcraftEveryMaster.onlyIn" = "in {master} Only";
        command_only: "glyphcraftEveryMaster.commandOnly" = "{command} in {master} Only";
        /// A paste, of which the copy has nothing for this master; `{names}` are glyphs.
        nothing: "glyphcraftEveryMaster.nothing" = "The copy has nothing for {master}.";
        nothing_in: "glyphcraftEveryMaster.nothingIn" = "The copy has nothing for {master}: {names}.";
        /// The masters for which the copy had nothing, and which got what `{master}` got; `{names}` are masters.
        filled: "glyphcraftEveryMaster.filled" = "{names} got the same drawing as {master}.";
        filled_many: count "glyphcraftEveryMaster.filledMany" =
            "{n} master got the same drawing as {master}." | "{n} masters got the same drawing as {master}.";
        /// After what was done, as in "Glyph decomposed in 3 masters".
        all: count "glyphcraftEveryMaster.all" = "{done} in {n} master" | "{done} in {n} masters";
        some: "glyphcraftEveryMaster.some" = "{done} in {count} of {total} masters.";
        one: "glyphcraftEveryMaster.one" = "{done} in {master} only";
        /// The same for several glyphs.
        glyphs_all: "glyphcraftEveryMaster.glyphsAll" = "{done} in {glyphs} glyphs, {count} masters";
        glyphs_decomposed: "glyphcraftEveryMaster.glyphsDecomposed" = "{glyphs} glyphs decomposed in {count} masters";
        composites: "glyphcraftEveryMaster.composites" = "{glyphs} composites created in {count} masters";
        /// The same when some of the glyphs did not change in every master; `{whole}` of them did.
        glyphs_some: "glyphcraftEveryMaster.glyphsSome" = "{done} in {whole} of {glyphs} glyphs, {count} masters.";
        some_decomposed: "glyphcraftEveryMaster.someDecomposed" = "{whole} of {glyphs} glyphs decomposed in {count} masters.";
        some_composites: "glyphcraftEveryMaster.someComposites" = "{whole} of {glyphs} composites created in {count} masters.";
        decomposed_one: "glyphcraftEveryMaster.decomposedOne" = "{glyphs} glyphs decomposed in {master} only";
        some_decomposed_one: "glyphcraftEveryMaster.someDecomposedOne" = "{whole} of {glyphs} glyphs decomposed in {master} only";
        composites_one: "glyphcraftEveryMaster.compositesOne" = "{glyphs} composites created in {master} only";
        some_composites_one: "glyphcraftEveryMaster.someCompositesOne" = "{whole} of {glyphs} composites created in {master} only";
        /// Several glyphs that changed in one master alone; `{whole}` of them did.
        glyphs_one: "glyphcraftEveryMaster.glyphsOne" = "{done} in {glyphs} glyphs, {master} only";
        some_one: "glyphcraftEveryMaster.someOne" = "{done} in {whole} of {glyphs} glyphs, {master} only";
        /// Correct Path Direction had nothing to do.
        unchanged: "glyphcraftEveryMaster.unchanged" = "Nothing changed.";
        right: "glyphcraftEveryMaster.right" = "Nothing changed. All paths run the right way.";
        right_in: "glyphcraftEveryMaster.rightIn" = "Nothing changed. All paths run the right way in {master}.";
        right_behind: "glyphcraftEveryMaster.rightBehind" = "Nothing changed. All paths run the right way in the background.";
        directed_behind: "glyphcraftEveryMaster.directedBehind" = "Path direction corrected in the background";
        no_paths: "glyphcraftEveryMaster.noPaths" = "Nothing changed. There are no paths.";
        /// After "All paths run the right way", the layers for a range of weights, which are a set of their own.
        not_checked: "glyphcraftEveryMaster.notChecked" = "Not checked: {names}.";
        /// After it, the first master that was left alone, and in which glyphs, as in "a, b, c and 14 more".
        differs_in: "glyphcraftEveryMaster.differsIn" = "{master} doesn’t match: {names}.";
        refused_in: "glyphcraftEveryMaster.refusedIn" = "Not possible in {master}: {names}.";
        more: count "glyphcraftEveryMaster.more" = "{names} and {n} more" | "{names} and {n} more";
        /// The button that opens those that did not change in every master.
        show_glyph: "glyphcraftEveryMaster.showGlyph" = "Show 1 Glyph";
        show_glyphs: count "glyphcraftEveryMaster.showGlyphs" = "Show {n} Glyph" | "Show {n} Glyphs";
        /// Over the list it opens.
        shown: "glyphcraftEveryMaster.shown" = "Not changed in every master";
        empty: "glyphcraftEveryMaster.empty" = "Nothing is drawn in {master} yet.";
        start: "glyphcraftEveryMaster.start" = "A shape (path) begins at another node in {master}.";
        differs: "glyphcraftEveryMaster.differs" = "{master} doesn’t match.";
        /// It matches, but the command can't be done with its own drawing.
        refused: "glyphcraftEveryMaster.refused" = "It can’t be done in {master}.";
        /// It was put back, since it isn't sure that its nodes would pair up after the command; `{master}` may be several names.
        unsure: "glyphcraftEveryMaster.unsure" = "Unchanged in {master}, because the nodes might no longer match.";
        unsure_in: "glyphcraftEveryMaster.unsureIn" = "Unchanged in {master}, because the nodes might no longer match: {names}.";
        show: "glyphcraftEveryMaster.show" = "Show {master}";
        in_all: "glyphcraftEveryMaster.inAll" = "{command} in All Masters";
        undo: "glyphcraftEveryMaster.undo" = "Undo";
        done: "glyphcraftEveryMaster.done" = "{command} done";
        composite: "glyphcraftEveryMaster.composite" = "Composite created";
        component: "glyphcraftEveryMaster.component" = "Component added";
        made: "glyphcraftEveryMaster.made" = "Component made";
        corner_made: "glyphcraftEveryMaster.cornerMade" = "Corner shape made";
        cap_made: "glyphcraftEveryMaster.capMade" = "Stroke end made";
        replaced: "glyphcraftEveryMaster.replaced" = "Component replaced";
        decomposed: "glyphcraftEveryMaster.decomposed" = "Glyph decomposed";
        part_decomposed: "glyphcraftEveryMaster.partDecomposed" = "Component decomposed";
        deleted: "glyphcraftEveryMaster.deleted" = "Deleted";
        moved: "glyphcraftEveryMaster.moved" = "Moved";
        taken: "glyphcraftEveryMaster.taken" = "Cut";
        pasted: "glyphcraftEveryMaster.pasted" = "Pasted";
        flipped: "glyphcraftEveryMaster.flipped" = "Flipped";
        turned: "glyphcraftEveryMaster.turned" = "Turned";
        /// After the first sentence, when a master was drawn in another way before; `{master}` may be several names.
        redrawn: "glyphcraftEveryMaster.redrawn" = "The drawing in {master} was replaced.";
        /// What was done, then what came of it.
        both: "glyphcraftEveryMaster.both" = "{done}. {more}";
        /// Two sentences that have their full stop. Without the space where the language has none between sentences.
        next: "glyphcraftEveryMaster.next" = "{first} {second}";
        /// A sentence that has no full stop yet.
        full: "glyphcraftEveryMaster.full" = "{sentence}.";
        /// The same number of nodes, but not the same ones; `{master}` may be several names.
        twisted: "glyphcraftEveryMaster.twisted" = "The nodes in {master} no longer match, so weights in between are distorted.";
        twisted_in: "glyphcraftEveryMaster.twistedIn" = "The nodes in {master} no longer match, so weights in between are distorted: {names}.";
        /// The last two of several names.
        and: "glyphcraftEveryMaster.and" = "{a} and {b}";
        started: "glyphcraftEveryMaster.started" = "Start node set";
        cut: "glyphcraftEveryMaster.cut" = "Paths cut";
        reversed: "glyphcraftEveryMaster.reversed" = "Direction reversed";
        directed: "glyphcraftEveryMaster.directed" = "Path direction corrected";
        overlap: "glyphcraftEveryMaster.overlap" = "Overlap removed";
        united: "glyphcraftEveryMaster.united" = "Paths united";
        subtracted: "glyphcraftEveryMaster.subtracted" = "Paths subtracted";
        order: "glyphcraftEveryMaster.order" = "Order changed";
        extremes: "glyphcraftEveryMaster.extremes" = "Extremes added";
        tidied: "glyphcraftEveryMaster.tidied" = "Paths tidied up";
        anchor_added: "glyphcraftEveryMaster.anchorAdded" = "Anchor added";
        anchor_removed: "glyphcraftEveryMaster.anchorRemoved" = "Anchor removed";
        anchors_set: "glyphcraftEveryMaster.anchorsSet" = "Anchors set";
    }
}

/// What the window says, with the button beside it: its name, and the commands it runs one after the other.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Told {
    /// In English, for the status line.
    pub words: String,
    /// `words` and the name of the button as they are drawn: in the language of the window.
    pub shown: String,
    pub button: Option<(String, Vec<CommandRef>)>,
}

impl Told {
    /// Words in one language; [`message_in`] puts the English beside those of another.
    fn new(shown: String, button: Option<(String, Vec<CommandRef>)>) -> Told {
        Told { words: shown.clone(), shown, button }
    }
}

/// What ends a sentence in the languages of the window.
const STOPS: [char; 4] = ['.', '。', '।', '۔'];

/// `text` without the full stop at its end.
fn without_stop(text: &str) -> &str {
    text.trim_end_matches(STOPS)
}

/// `template` with whole sentences in it. They get no marks of direction, which are for names: a sentence runs as the window does,
/// also when it begins with the name of a master.
fn with_sentences(template: &str, values: &[(&str, &str)]) -> String {
    let mut out = String::new();
    let mut rest = template;
    while let Some((before, after)) = rest.split_once('{') {
        out.push_str(before);
        let Some((key, after)) = after.split_once('}') else {
            out.push('{');
            rest = after;
            continue;
        };
        out.push_str(values.iter().find(|(name, _)| *name == key).map_or("", |(_, value)| *value));
        rest = after;
    }
    out.push_str(rest);
    out
}

/// Whether `sentence` has its full stop. A value that ends it may have one, with a mark of direction behind it.
fn has_stop(sentence: &str) -> bool {
    sentence.trim_end_matches('\u{2069}').ends_with(STOPS)
}

/// `sentence`, which may lack its full stop, with one.
pub fn full(t: &Tongue, sentence: &str) -> String {
    if has_stop(sentence) {
        return sentence.to_owned();
    }
    with_sentences(t.words::<EveryMasterWords>().full.as_str(), &[("sentence", sentence)])
}

/// `first` and `second`, which both have their full stop.
fn next(t: &Tongue, first: &str, second: &str) -> String {
    with_sentences(t.words::<EveryMasterWords>().next.as_str(), &[("first", first), ("second", second)])
}

/// The sentence `first`, which may lack its full stop, and `more` after it.
pub fn and_then(t: &Tongue, first: &str, more: &str) -> String {
    if has_stop(first) {
        return next(t, first, more);
    }
    with_sentences(t.words::<EveryMasterWords>().both.as_str(), &[("done", first), ("more", more)])
}

/// Whether the engine command `id`, with the `params` its row gives it, has a second way in the menus, for one master:
/// it builds, whatever is selected.
pub fn offered(id: &str, params: &Value) -> bool {
    let none = Map::new();
    id == FROM_SELECTION || (id != "edit.delete" && !id.ends_with("AllMasters") && goes(id, params.as_object().unwrap_or(&none)).is_some())
}

/// Whether the menus of the window with places leave out the command `id`: a "for All Masters" of what goes to all of them
/// already, or follows Edit All Masters.
pub fn left_out(id: &str) -> bool {
    let one = ["InAllMasters", "ForAllMasters", "AllMasters"].iter().find_map(|end| id.strip_suffix(*end));
    id != "glyph.updateMetricsForAllMasters" && one.is_some_and(|one| glyphcraft_engine::find_command(one).is_some())
}

/// `command`, a batch whose steps are for the layers they name and no other: a person or a panel has chosen them.
pub fn for_chosen(mut command: CommandRef) -> CommandRef {
    if let Some(params) = command.params.as_object_mut().filter(|_| command.id == BATCH) {
        params.insert("everyMaster".into(), Value::Bool(false));
    }
    command
}

/// Whether `command` is a batch that says itself which layers its steps are for.
pub fn has_chosen(command: &CommandRef) -> bool {
    command.id == BATCH && command.params.get("everyMaster").is_some()
}

/// [`for_chosen`] for a batch whose steps name all the masters: those that match stay alike, by the rules of the engine for
/// a step that goes to them all.
pub const LISTED: &str = "listed";

/// The master in use, its id and its name, where a command can be kept to it: in a font with several, while one of its
/// drawings shows, not a background, a color layer or a version.
pub fn in_use(app: &GlyphCraftApp) -> Option<(String, String)> {
    app.places.as_ref()?;
    at_hand(app)
}

/// [`in_use`] for a place or a panel of the window with places, which draws itself while the app has no hold of them.
pub fn at_hand(app: &GlyphCraftApp) -> Option<(String, String)> {
    let font = app.session.font().ok()?;
    if font.masters.len() < 2 || (app.view.edits_background() && !app.font_view_shows()) {
        return None;
    }
    // In Glyphs with nothing selected no layer shows.
    let layer = super::masters::panel_layer(font, &app.view);
    let master = match layer {
        Some(layer) if !layer.is_master_layer() => return None,
        Some(layer) => font.masters.iter().find(|m| m.id == layer.id)?,
        None => super::masters::current_master(font, app.view.tab())?,
    };
    Some((master.id.clone(), font.master_label(master).to_string()))
}

/// The name of the submenu for the master called `master`: "In Regular Only".
pub fn only_name(master: &str) -> String {
    EveryMasterWords::english().only.as_str().replace("{master}", master)
}

/// [`only_name`] in the language of `t`.
pub fn only_name_drawn(t: &Tongue, master: &str) -> String {
    fmt(t.words::<EveryMasterWords>().only.as_str(), &[("master", master)])
}

/// `label`, a name of [`only_name`] or any other of a command `id`, in the language of `t`.
pub fn label_drawn(t: &Tongue, id: &str, label: &str) -> String {
    if id == crate::places::make::MAKE {
        return crate::places::make::label_drawn(t, label);
    }
    let words = EveryMasterWords::english();
    let master = words.only.as_str().split_once("{master}").filter(|_| id == ONLY);
    match master.and_then(|(before, after)| label.strip_prefix(before)?.strip_suffix(after)) {
        Some(master) => only_name_drawn(t, master),
        None => t.command(id, label).into_owned(),
    }
}

/// The same after the name of a command, as in "Decompose Glyph in Regular Only".
pub fn only_in(master: &str) -> String {
    EveryMasterWords::english().only_in.as_str().replace("{master}", master)
}

/// The name of a command or a dialog and the master, of a `name` with [`only_in`] after it.
pub fn kept_to_one(name: &str) -> Option<(&str, &str)> {
    let words = EveryMasterWords::english();
    let (before, after) = words.only_in.as_str().split_once("{master}")?;
    let rest = name.strip_suffix(after)?;
    // The name of the master may have the word in it too.
    rest.match_indices(before).find_map(|(at, _)| {
        let (own, master) = rest.split_at_checked(at)?;
        let own = own.strip_suffix(' ').filter(|own| plain_text::is_ours(own))?;
        Some((own, master.strip_prefix(before)?))
    })
}

/// `command`, a name in the language of `t`, with [`only_in`] after it.
pub fn only_in_drawn(t: &Tongue, command: &str, master: &str) -> String {
    let words = t.words::<EveryMasterWords>();
    fmt(words.command_only.as_str(), &[("command", command), ("master", master)])
}

/// Why several copied glyphs are not pasted into one master: they are added to the font.
pub fn several_glyphs() -> String {
    EveryMasterWords::english().several_glyphs.as_str().to_string()
}

/// Runs the command that `command` names on the master in use.
fn run(app: &mut GlyphCraftApp, command: &CommandRef) -> Result<(), String> {
    let id = command.params.get("command").and_then(Value::as_str).ok_or("give `command`, the id of the command to run")?;
    let given = command.params.get("params").cloned().unwrap_or_default();
    if !offered(id, &given) {
        return Err(format!("`{id}` is no command that changes how a glyph is built"));
    }
    let master = in_use(app);
    if [CUT, PASTE].contains(&id) && (app.font_view_shows() || crate::places::commands::has_caret(app)) {
        let words = EveryMasterWords::english();
        return Err(match master {
            Some((_, name)) => words.no_drawing.as_str().replace("{master}", &name),
            None => words.no_drawing_at_all.as_str().to_string(),
        });
    }
    let was_open = app.dialogs.open.is_some();
    match app.fired(CommandRef::with_params(id.to_string(), given))? {
        Some(crate::app::Msg::Run(mut run)) => {
            keep(&mut run, master.as_ref().map(|(id, _)| id.as_str()));
            app.sent.push(crate::app::Msg::Run(run));
        }
        Some(other) => app.sent.push(other),
        // It asks first, in a dialog or in the picker.
        None => {
            let master = master.as_ref().map(|(id, name)| (id.as_str(), name.as_str()));
            if !was_open && app.dialogs.open.as_ref().is_some_and(|dialog| dialog.command == id) {
                crate::dialogs::form::keep_to(app, master);
            }
            if let Some(picker) = app.view.components.picker.as_mut() {
                picker.keep_to(master);
            }
            // Paste waits for the text of the clipboard.
            if id == PASTE && app.clipboard.request == Some(PasteKind::Paste) {
                app.clipboard.only = master.map(|(id, _)| id.to_string());
            }
        }
    }
    Ok(())
}

/// Keeps `command`, or each step of a batch, on the layers it names. In a line of text that shows a glyph in another master,
/// it goes to `master`, the one in use.
pub fn keep(command: &mut CommandRef, master: Option<&str>) {
    if command.params.is_null() {
        command.params = json!({});
    }
    each_step(command, |_, params| keep_params(params, master));
}

/// Changes the parameters of `command`, or of each step of a batch.
fn each_step(command: &mut CommandRef, mut change: impl FnMut(&str, &mut Map<String, Value>)) {
    if command.id != BATCH {
        if let Some(params) = command.params.as_object_mut() {
            change(&command.id, params);
        }
        return;
    }
    let steps = command.params.get_mut("steps").and_then(Value::as_array_mut);
    for step in steps.into_iter().flatten() {
        let id = step.get("command").and_then(Value::as_str).unwrap_or_default().to_string();
        if let Some(params) = step.get_mut("params").and_then(Value::as_object_mut) {
            change(&id, params);
        }
    }
}

/// `command` as a button was pressed for it ([`Reach`]).
pub fn reaching(mut command: CommandRef, reach: Reach) -> CommandRef {
    if reach == Reach::Only {
        keep(&mut command, None);
    }
    command
}

/// [`keep`] for the parameters of one run.
pub fn keep_params(params: &mut Map<String, Value>, master: Option<&str>) {
    params.insert("matchLayers".into(), Value::Bool(false));
    let Some(master) = master else { return };
    if params.contains_key("layer") {
        params.insert("layer".into(), json!(master));
    }
    if params.contains_key("layers") {
        params.insert("layers".into(), json!([master]));
    }
}

/// The steps of `command`: its own, or those of a batch.
fn steps(command: &CommandRef) -> Vec<(&str, &Map<String, Value>)> {
    if command.id != BATCH {
        return command.params.as_object().map(|params| (&*command.id, params)).into_iter().collect();
    }
    let steps = command.params.get("steps").and_then(Value::as_array).into_iter().flatten();
    steps.filter_map(|step| Some((step.get("command")?.as_str()?, step.get("params")?.as_object()?))).collect()
}

/// Whether the step goes to the other masters.
fn builds(app: &GlyphCraftApp, (id, params): (&str, &Map<String, Value>)) -> bool {
    // Marks places its anchors master by master, as its own choice of masters says.
    let marks = app.places.as_ref().is_some_and(|places| places.active().place == crate::places::marks::DEF.id);
    let by_tool = app.tools.by_tool && !AT_ONCE.contains(&id) && !(CUTS.contains(&id) && super::every_weight::on(app));
    !by_tool
        && !(marks && id.starts_with("anchor."))
        && !stays(params)
        && params.get("side").and_then(Value::as_str) != Some("background")
        && goes_now(&app.session, id, params).is_some()
}

/// Whether `command` is a paste that gives each master its own shapes, or a batch with one, so that it goes by [`building`]
/// whether Edit All Masters is on or off.
pub fn pastes_own(app: &GlyphCraftApp, command: &CommandRef) -> bool {
    let several = app.places.is_some() && app.session.font().is_ok_and(|font| font.masters.len() > 1);
    several && !has_chosen(command) && steps(command).into_iter().any(|step| step.0 == PASTE && builds(app, step))
}

/// `command` as a person gives it, where the font has several masters: Copy and Cut ask for the same parts of the other masters,
/// also a cut that is kept to one, and Paste says whether Edit All Masters is on. Any other command is as it was.
pub fn naming(app: &GlyphCraftApp, mut command: CommandRef) -> CommandRef {
    if app.places.is_some() && app.session.font().is_ok_and(|font| font.masters.len() > 1) {
        let on = super::every_weight::on(app);
        each_step(&mut command, |id, params| {
            let (asked, value) = match id {
                COPY | CUT => ("everyMaster", true),
                // Also when it is off: a paste made again from a message was named when it may have been on.
                PASTE => ("fillOthers", on),
                _ => return,
            };
            // Whole glyphs have all their masters.
            if params.contains_key("glyph") {
                params.insert(asked.into(), Value::Bool(value));
            }
        });
    }
    command
}

/// `command` for all masters when it changes how a glyph is built, or when it is a batch with such a step. `None` for any
/// other, and for a batch that names several layers of one glyph: it has chosen its masters. The steps that build nothing
/// go where `other` sends them.
pub fn building(
    app: &GlyphCraftApp,
    command: &CommandRef,
    mut other: impl FnMut(&str, &Map<String, Value>) -> Option<Vec<(String, Map<String, Value>)>>,
) -> Option<Everywhere> {
    app.places.as_ref()?;
    let font = app.session.interaction_start().or_else(|| app.session.font().ok())?;
    if font.masters.len() < 2 || has_chosen(command) || (command.id == BATCH && command.params.get("matchAdded").is_some()) {
        return None;
    }
    let all = steps(command);
    if !all.iter().any(|step| builds(app, *step)) {
        return None;
    }
    let mut layers: std::collections::HashMap<&str, &str> = std::collections::HashMap::new();
    for (_, params) in &all {
        let text = |key: &str| params.get(key).and_then(Value::as_str);
        let one = |key: &str| params.get(key).and_then(Value::as_array).and_then(|list| list.first()).and_then(Value::as_str);
        let Some(layer) = text("layer").or_else(|| one("layers")) else { continue };
        if params.get("layers").and_then(Value::as_array).is_some_and(|list| list.len() > 1) {
            return None;
        }
        let listed = params.get("glyphs").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str);
        for glyph in text("glyph").into_iter().chain(listed) {
            if *layers.entry(glyph).or_insert(layer) != layer {
                return None;
            }
        }
    }
    let mut out: Vec<Value> = Vec::with_capacity(all.len());
    for (id, params) in all {
        if builds(app, (id, params)) {
            out.push(json!({ "command": id, "params": params }));
            continue;
        }
        let more = other(id, params).unwrap_or_else(|| vec![(id.to_string(), params.clone())]);
        for (id, mut params) in more {
            // It is where it goes: the batch must not take it to the other masters once more.
            if !params.contains_key("matchLayers") && goes_now(&app.session, &id, &params).is_some() {
                params.insert("matchLayers".into(), Value::Bool(false));
            }
            out.push(json!({ "command": id, "params": params }));
        }
    }
    let own = command.params.get("label").and_then(Value::as_str).filter(|_| command.id == BATCH);
    let label = own.or_else(|| glyphcraft_engine::step_names::label(&command.id, &command.params)).unwrap_or_default();
    let params = json!({ "label": label, "steps": out, "everyMaster": true });
    Some(Everywhere { command: CommandRef::with_params(BATCH, params), left_out: Vec::new() })
}

/// What was done, as in "Glyph decomposed".
fn done(t: &Tongue, id: &str, label: &str) -> String {
    let words = t.words::<EveryMasterWords>();
    let done = match id {
        "glyph.createComposite" => &words.composite,
        "glyph.addComponent" => &words.component,
        FROM_SELECTION => &words.made,
        CORNER_FROM_SELECTION => &words.corner_made,
        CAP_FROM_SELECTION => &words.cap_made,
        "component.setBaseGlyph" => &words.replaced,
        "glyph.decomposeGlyph" => &words.decomposed,
        "component.decompose" => &words.part_decomposed,
        "edit.delete" => &words.deleted,
        CUT => &words.taken,
        PASTE => &words.pasted,
        "transform.mirrorHorizontal" | "transform.mirrorVertical" | "transform.scale" | "transform.reverseScale" => &words.flipped,
        "transform.rotateClockwise" | "transform.rotateCounterclockwise" => &words.turned,
        "path.makeNodeFirst" => &words.started,
        "path.cutWithLine" | "path.openAtLine" => &words.cut,
        "path.reverseContours" => &words.reversed,
        "path.correctPathDirection" => &words.directed,
        "path.removeOverlap" => &words.overlap,
        "transform.booleanUnion" => &words.united,
        "transform.booleanSubtract" => &words.subtracted,
        "filter.shapeOrder" | "glyph.setShapeOrder" | "glyph.swapShapes" => &words.order,
        "path.addExtremes" | "path.forceExtremes" => &words.extremes,
        "path.tidyUpPaths" => &words.tidied,
        "anchor.add" => &words.anchor_added,
        "anchor.remove" => &words.anchor_removed,
        "glyph.setAnchors" | "glyph.resetAnchors" => &words.anchors_set,
        _ => return fmt(words.done.as_str(), &[("command", called(t, id, label).as_str())]),
    };
    done.as_str().to_string()
}

/// Whether the command `id` makes a shared part of what is drawn.
fn makes_part(id: &str) -> bool {
    matches!(id, FROM_SELECTION | CORNER_FROM_SELECTION | CAP_FROM_SELECTION)
}

/// The command `id` as the window calls it, in the language of `t`, without a "…".
fn called(t: &Tongue, id: &str, label: &str) -> String {
    t.command(id, crate::app::names::label(id, label).trim_end_matches('…')).into_owned()
}

/// The first step of `command` that builds, with the label of its command.
fn first_building(command: &CommandRef) -> Option<(&str, &Map<String, Value>, &'static str)> {
    let sketch = |params: &Map<String, Value>| params.get("side").and_then(Value::as_str) == Some("background");
    let (id, params) =
        steps(command).into_iter().find(|(id, params)| !sketch(params) && (makes_part(id) || *id == REPEAT || goes(id, params).is_some()))?;
    Some((id, params, glyphcraft_engine::find_command(id)?.label))
}

/// The layer that `params` name.
fn layer_in(params: &Map<String, Value>) -> Option<&str> {
    params.get("layer").and_then(Value::as_str).or_else(|| params.get("layers")?.get(0)?.as_str())
}

fn layer_at<'f>(font: &'f Font, glyph: &str, id: &str) -> Option<&'f Layer> {
    font.glyph(glyph)?.layers.iter().find(|layer| layer.id == id)
}

/// Whether `params` keep their command to one master.
fn kept(params: &Map<String, Value>) -> bool {
    stays(params) || params.get("masters").and_then(Value::as_str) == Some("own")
}

/// The styles of `font` that can't be calculated for `glyph` now: "Medium and SemiBold are unavailable." `None` when it differs
/// from the layer `own` only in that one of them is empty: the styles are calculated from the masters that are drawn.
fn unavailable(t: &Tongue, (before, font): (&Font, &Font), glyph: &str, own: &str) -> Option<String> {
    let missing = Designspace::new(font).map(|space| missing::styles(font, &space, glyph)).unwrap_or_default();
    let names = missing.iter().map(|style| font.instances.get(style.instance).map(|style| style.name.clone()).unwrap_or_default());
    let names = names.collect::<Vec<_>>();
    let is_empty = |id: &str| layer_at(font, glyph, id).is_none_or(|layer| layer.shapes.is_empty());
    let has_styles = font.instances.iter().any(|style| style.kind.as_deref() != Some("variable"));
    if names.is_empty() && has_styles && (is_empty(own) || parted(before, font, glyph, own).iter().all(|layer| layer.shapes.is_empty())) {
        return None;
    }
    Some(full(t, &t.words::<MissingWords>().missing(&names)))
}

/// Whether `command` takes shapes away only to have them elsewhere. It deletes nothing, so it is not called a deletion, and it
/// is not offered for all masters: its second step alone would take the shapes out of the others.
fn moves(command: &CommandRef) -> bool {
    let all = steps(command);
    all.iter().enumerate().any(|(at, (id, taken))| {
        *id == "edit.delete"
            && all
                .iter()
                .take(at)
                .any(|(put, from)| PUTS.contains(put) && ["glyph", "layer", "shapes"].into_iter().all(|key| from.get(key) == taken.get(key)))
    })
}

/// What the history calls `command` when it was kept to one master: "Decompose Glyph in Regular Only".
pub fn step_name(font: &Font, command: &CommandRef) -> Option<String> {
    // A move keeps the name of its batch.
    let (id, params, label) = first_building(command).filter(|_| !moves(command))?;
    let master = font.masters.iter().find(|m| kept(params) && Some(m.id.as_str()) == layer_in(params)).filter(|_| font.masters.len() > 1)?;
    let name = crate::app::names::label(id, label);
    Some(format!("{} {}", name.trim_end_matches('…'), only_in(font.master_label(master))))
}

/// What the window says after `asked` ran, which made `font` of `before` and answered `reply`: in how many masters it was
/// done, which were left out and why, and whether they still match. `None` for a command that has nothing to do with the
/// masters, and for one that changed nothing: then what the command itself says counts, such as that a glyph is locked. Only
/// when that is because its parts are locked, or because all paths run the right way, this says so, also in a font with one
/// master. `doc` has the characters of the parts it names, and `open` are the documents that are open. In English.
pub fn message(fonts: (&Font, &Font), doc: Option<&Doc>, open: &Open, asked: &CommandRef, reply: &Value) -> Option<Told> {
    let told = written(&Tongue::default(), fonts, doc, open, asked, reply)?;
    let button = told.button.map(|(name, runs)| (notices::plain(name), runs));
    Some(Told { words: notices::plain(told.words), shown: notices::plain(told.shown), button })
}

/// [`message`] in English and in the language of `t`, for `GlyphCraftApp::tell`.
pub fn message_in(t: &Tongue, fonts: (&Font, &Font), doc: Option<&Doc>, open: &Open, asked: &CommandRef, reply: &Value) -> Option<Told> {
    let english = message(fonts, doc, open, asked, reply)?;
    let drawn = if t.is_english() { None } else { written(t, fonts, doc, open, asked, reply) };
    Some(match drawn {
        Some(drawn) => Told { words: english.words, ..drawn },
        None => english,
    })
}

fn written(t: &Tongue, fonts: (&Font, &Font), doc: Option<&Doc>, open: &Open, asked: &CommandRef, reply: &Value) -> Option<Told> {
    // Batch Edit has its own words.
    if asked.id == BATCH && asked.params.get("everyMaster").is_some_and(|every| every.as_str() == Some(LISTED)) {
        return None;
    }
    let told = done_in(t, fonts, doc, open, asked, reply);
    let several = steps(asked).iter().flat_map(|(_, params)| glyphs_in(params)).collect::<BTreeSet<_>>().len() > 1;
    let Some(twisted) = twisted(t, several, reply) else { return told };
    // Whatever else there is to say, this is new, and Undo takes it back.
    let first = told.map(|told| told.shown).filter(|shown| !shown.is_empty());
    let shown = first.map_or_else(|| twisted.clone(), |first| and_then(t, &first, &twisted));
    Some(Told::new(shown, Some((t.words::<EveryMasterWords>().undo.as_str().to_string(), vec![CommandRef::new("edit.undo")]))))
}

/// The masters whose nodes are not those of the one in use any more, as `reply` lists them, and in which glyphs when there are
/// `several`.
fn twisted(t: &Tongue, several: bool, reply: &Value) -> Option<String> {
    let words = t.words::<EveryMasterWords>();
    let entries = reply.get("apart").and_then(Value::as_array).into_iter().flatten().filter(|entry| is_twisted(entry));
    of_masters(t, (if several { &words.twisted_in } else { &words.twisted }).as_str(), &entries.collect::<Vec<_>>())
}

/// The masters that were put back, all of them, as [`twisted`] names them.
fn unsure(t: &Tongue, several: bool, reply: &Value) -> Option<String> {
    let words = t.words::<EveryMasterWords>();
    let entries = reply.get("skipped").and_then(Value::as_array).into_iter().flatten().filter(|entry| is_unsure(entry));
    of_masters(t, (if several { &words.unsure_in } else { &words.unsure }).as_str(), &entries.collect::<Vec<_>>())
}

/// `text` with the masters and the glyphs of `entries`; `None` when there are none.
fn of_masters(t: &Tongue, text: &str, entries: &[&Value]) -> Option<String> {
    let mut masters: Vec<&str> = Vec::new();
    for name in entries.iter().filter_map(|entry| entry.get("name")?.as_str()) {
        if !masters.contains(&name) {
            masters.push(name);
        }
    }
    if masters.is_empty() {
        return None;
    }
    let glyphs: BTreeSet<&str> = entries.iter().filter_map(|entry| entry.get("glyph")?.as_str()).collect();
    let names = listed_names(t, &glyphs.into_iter().collect::<Vec<_>>());
    Some(fmt(text, &[("master", every_name(t, &masters).as_str()), ("names", names.as_str())]))
}

fn is_twisted(entry: &Value) -> bool {
    entry.get("why").and_then(Value::as_str) == Some("twisted")
}

/// Whether a layer was put back because its nodes might not pair up.
fn is_unsure(entry: &Value) -> bool {
    entry.get("why").and_then(Value::as_str) == Some("unsure")
}

/// [`message`] but for nodes that no longer pair up.
fn done_in(t: &Tongue, (before, font): (&Font, &Font), doc: Option<&Doc>, open: &Open, asked: &CommandRef, reply: &Value) -> Option<Told> {
    let total = font.masters.len();
    let all = steps(asked);
    let Some((id, params, label)) = first_building(asked) else { return directed_behind(t, (before, font), &all) };
    let names: BTreeSet<&str> = all.iter().flat_map(|(_, params)| glyphs_in(params)).collect();
    let glyphs = names.len();
    // Only a batch for all masters says which of them are apart.
    let alone = reply.get("apart").is_none();
    let locks = Found::of((before, font), doc, id, alone, all.iter().filter(|(other, _)| *other == id).map(|(_, params)| *params));
    let same = |glyph: &str| before.glyph(glyph) == font.glyph(glyph);
    if names.iter().all(|glyph| same(glyph)) {
        let results = reply.get("results").and_then(Value::as_array).into_iter().flatten();
        let replies: Vec<&Value> = std::iter::once(reply).chain(results).collect();
        let locked = locks.and_then(|locks| locks.nothing(t, glyphs, &replies));
        // An anchor alone was copied, and the letter has it, or the copy has none for the master in use.
        let nothing = id == "edit.paste" && replies.iter().any(|reply| reply.get("pasted").and_then(Value::as_u64) == Some(0));
        let unchanged = || nothing.then(|| Told::new(t.words::<EveryMasterWords>().unchanged.as_str().to_string(), None));
        return locked.or_else(|| all_right(t, font, (id, params), &names, alone, &replies)).or_else(unchanged);
    }
    let words = t.words::<EveryMasterWords>();
    let moved = moves(asked);
    let done = if moved { words.moved.as_str().to_string() } else { done(t, id, label) };
    // It puts right what is wrong: a glyph, or the master in use, that has nothing to be put right is not left out.
    let each_way = goes(id, params) == Some(Goes::EachWay);
    if total < 2 {
        return each_way.then(|| Told::new(done, None));
    }
    let own = layer_in(params)?;
    let name = |id: &str| font.masters.iter().find(|m| m.id == id).map(|m| font.master_label(m).to_string());
    let one = |master: &str| fmt(words.one.as_str(), &[("done", done.as_str()), ("master", master)]);
    if kept(params) {
        let one = one(&name(own)?);
        let Some(apart) = glyphs_in(params).find(|glyph| !parted(before, font, glyph, own).is_empty()) else {
            return Some(Told::new(one, None));
        };
        let said = unavailable(t, (before, font), apart, own).map_or_else(|| one.clone(), |lost| and_then(t, &one, &lost));
        if moved {
            let undo = (said != one).then(|| (words.undo.as_str().to_string(), vec![CommandRef::new("edit.undo")]));
            return Some(Told::new(said, undo));
        }
        if id == PASTE && !glyphcraft_engine::cmd::every_master::pastes_into_others(before, &all_layers(params), open) {
            return Some(Told::new(said, None));
        }
        let mut again = asked.clone();
        free(&mut again);
        let button = fmt(words.in_all.as_str(), &[("command", called(t, id, label).as_str())]);
        let runs = vec![CommandRef::new("edit.undo"), again];
        return Some(Told::new(said, Some((button, runs))));
    }
    let list = |key: &str| reply.get(key).and_then(Value::as_array).into_iter().flatten();
    if !makes_part(id) {
        reply.get("apart")?;
    }
    let master = |entry: &Value| entry.get("layer").and_then(Value::as_str).filter(|id| name(id).is_some()).map(str::to_string);
    // An alternate counts as the master it is drawn for; a layer between the masters is none.
    let drawn = |glyph: &str, id: &str| {
        let layer = font.glyph(glyph)?.layers.iter().find(|layer| layer.id == id)?;
        (layer.is_master_layer() || !layer.info.attrs.axis_rules.is_empty()).then(|| layer.master.clone())
    };
    let took = list("matched").filter_map(|entry| Some((entry.get("glyph")?.as_str()?, entry.get("layer")?.as_str()?)));
    let mut masters: BTreeSet<String> = took.filter_map(|(glyph, id)| drawn(glyph, id)).collect();
    let moved = |glyph: &str, id: &str| layer_at(before, glyph, id) != layer_at(font, glyph, id);
    masters.extend(names.iter().filter(|glyph| moved(glyph, own)).find_map(|glyph| drawn(glyph, own)));
    let left_alone = || list("skipped").filter_map(master).count();
    let count = if makes_part(id) { total.saturating_sub(left_alone()) } else { masters.len() };
    let (digits, of) = (t.count(count), t.count(total));
    let put = |text: &str, more: &[(&str, &str)]| {
        let mut values = vec![("done", done.as_str()), ("count", digits.as_str()), ("total", of.as_str())];
        values.extend_from_slice(more);
        fmt(text, &values)
    };
    let undo = || Some((words.undo.as_str().to_string(), vec![CommandRef::new("edit.undo")]));
    let apart = list("apart").find(|entry| !is_twisted(entry)).and_then(|entry| entry.get("glyph")?.as_str());
    let quiet = QUIET.contains(&id);
    let left_out = names.iter().filter(|glyph| !each_way && (same(glyph) || locks.as_ref().is_some_and(|locks| locks.keeps_part_of(glyph))));
    let left_out = left_out.map(|glyph| (*glyph).to_string()).collect();
    // The layers that changed, by name, when they are of one master at most: the one in use before the others and a master
    // before a layer between them.
    let only = (!makes_part(id) && count < 2).then(|| {
        let layers =
            names.iter().filter_map(|glyph| Some((*glyph, font.glyph(glyph)?))).flat_map(|(glyph, g)| g.layers.iter().map(move |l| (glyph, l)));
        let mut changed: Vec<&Layer> = layers.filter(|(glyph, layer)| moved(glyph, &layer.id)).map(|(_, layer)| layer).collect();
        changed.sort_by_key(|layer| (layer.id != own, !layer.is_master_layer()));
        let mut seen = BTreeSet::new();
        changed.into_iter().map(|layer| layer_title(font, layer)).filter(|title| seen.insert(title.clone())).collect::<Vec<_>>()
    });
    let only = only.filter(|titles| !titles.is_empty()).map(|titles| every_name(t, &titles.iter().map(String::as_str).collect::<Vec<_>>()));
    let of_several = (glyphs > 1 && (each_way || only.is_some())).then(|| {
        let whole = names.iter().filter(|glyph| !same(glyph)).count();
        let text = match (whole == glyphs, only.is_some(), id) {
            (true, true, "glyph.decomposeGlyph") => &words.decomposed_one,
            (false, true, "glyph.decomposeGlyph") => &words.some_decomposed_one,
            (true, true, "glyph.createComposite") => &words.composites_one,
            (false, true, "glyph.createComposite") => &words.some_composites_one,
            (true, true, _) => &words.glyphs_one,
            (false, true, _) => &words.some_one,
            (true, false, _) => &words.glyphs_all,
            (false, false, _) => &words.glyphs_some,
        };
        let (whole, glyphs) = (t.count(whole), t.count(glyphs));
        let values = [("master", only.as_deref().unwrap_or_default()), ("whole", whole.as_str()), ("glyphs", glyphs.as_str())];
        put(without_stop(text.as_str()), &values)
    });
    let first = of_several.clone();
    if let Some(told) = several(t, font, reply, (id, &done, first), (glyphs, left_out, locks.as_ref())).filter(|_| !quiet) {
        return Some(told);
    }
    let filled = filled(t, font, own, reply);
    // The row over the axes says already that they don't match.
    let left = || list("skipped").filter(|_| !quiet).filter(|entry| makes_part(id) || entry.get("why").is_some());
    if let Some(left) = left().find(|entry| is_unsure(entry)).or_else(|| left().next()) {
        let of_master = || left.get("layer").and_then(Value::as_str).and_then(name);
        let who = &left.get("name").and_then(Value::as_str).map(str::to_string).or_else(of_master).unwrap_or_default();
        let why = match left.get("why").and_then(Value::as_str) {
            Some("empty") => words.empty.as_str(),
            Some("start") => words.start.as_str(),
            Some("refused") => words.refused.as_str(),
            Some("nothing") => words.nothing.as_str(),
            _ => words.differs.as_str(),
        };
        // Of a layer between the masters it is not said in how many masters.
        let did = only.as_deref().filter(|_| count == 0).map_or_else(|| put(words.some.as_str(), &[]), |only| full(t, &one(only)));
        let put_back = unsure(t, false, reply);
        let button_undoes = put_back.is_some();
        let did = [Some(did), filled, put_back.or_else(|| Some(fmt(why, &[("master", who.as_str())])))];
        let said = did.into_iter().flatten().reduce(|said, more| next(t, &said, &more)).unwrap_or_default();
        let shows = left.get("layer").and_then(Value::as_str).filter(|id| name(id).is_some());
        let show = |id: &str| {
            (fmt(words.show.as_str(), &[("master", who.as_str())]), vec![CommandRef::with_params("view.selectMaster", json!({ "master": id }))])
        };
        return Some(Told::new(said, if button_undoes { undo() } else { shows.map(show) }));
    }
    let pattern = match id {
        _ if glyphs < 2 => counted(t, &words.all, count),
        "glyph.decomposeGlyph" => words.glyphs_decomposed.as_str().to_string(),
        "glyph.createComposite" => words.composites.as_str().to_string(),
        _ => words.glyphs_all.as_str().to_string(),
    };
    // Nothing went to another master, as when all that is drawn was deleted: then the one is named.
    let of_one = only.as_deref().filter(|_| glyphs < 2).map(one);
    let said = of_one.or(of_several).unwrap_or_else(|| put(&pattern, &[("glyphs", t.count(glyphs).as_str())]));
    // Which masters got the same as the one in use is said before anything else.
    let with = |more: Option<String>| [filled.clone(), more].into_iter().flatten().fold(full(t, &said), |said, more| next(t, &said, &more));
    let redrawn: BTreeSet<&str> = list("replaced").filter_map(|entry| entry.get("name")?.as_str()).collect();
    if !redrawn.is_empty() {
        let names = every_name(t, &redrawn.into_iter().collect::<Vec<_>>());
        return Some(Told::new(with(Some(fmt(words.redrawn.as_str(), &[("master", names.as_str())]))), undo()));
    }
    if let Some(lost) = apart.and_then(|apart| unavailable(t, (before, font), apart, own)) {
        return Some(Told::new(with(Some(lost)), undo()));
    }
    if let Some((stays, button)) = locks.filter(|_| glyphs < 2).and_then(|locks| locks.stays(t)) {
        return Some(Told::new(with(Some(stays)), button));
    }
    if filled.is_some() {
        return Some(Told::new(with(None), None));
    }
    (!quiet).then(|| Told::new(said, None))
}

/// Which layers a paste, whose batch answered `reply`, gave the same as the layer `own`, since the copy had nothing for them:
/// "Bold and Black got the same drawing as Regular." `None` when there are none.
fn filled(t: &Tongue, font: &Font, own: &str, reply: &Value) -> Option<String> {
    let words = t.words::<EveryMasterWords>();
    let results = reply.get("results").and_then(Value::as_array).into_iter().flatten();
    let matched = results.filter_map(|result| result.get("matched")?.as_array()).flatten();
    let (mut from, mut names) = (None, BTreeSet::new());
    for entry in matched.filter(|entry| entry.get("filled") == Some(&Value::Bool(true))) {
        let text = |key: &str| entry.get(key).and_then(Value::as_str);
        let Some((glyph, layer)) = text("glyph").zip(text("layer")) else { continue };
        let title = |id: &str| layer_at(font, glyph, id).map(|layer| layer_title(font, layer));
        names.extend(title(layer));
        from = from.or_else(|| title(own));
    }
    let from = from.filter(|_| !names.is_empty())?;
    if names.len() > NAMED {
        return Some(fmt(&counted(t, &words.filled_many, names.len()), &[("master", from.as_str())]));
    }
    let names = every_name(t, &names.iter().map(String::as_str).collect::<Vec<_>>());
    Some(fmt(words.filled.as_str(), &[("names", names.as_str()), ("master", from.as_str())]))
}

fn has_paths(shapes: &[Shape]) -> bool {
    shapes.iter().any(|shape| matches!(shape, Shape::Path(_)))
}

/// What is said of Correct Path Direction on a background, which has no other masters: what it did among `steps`, that made `font` of
/// `before`. `None` for any other command.
fn directed_behind(t: &Tongue, (before, font): (&Font, &Font), steps: &[(&str, &Map<String, Value>)]) -> Option<Told> {
    let (_, params) = steps.iter().find(|(id, params)| goes(id, params) == Some(Goes::EachWay))?;
    let own = layer_in(params)?;
    let glyphs: Vec<&str> = glyphs_in(params).collect();
    let words = t.words::<EveryMasterWords>();
    let drawn =
        |glyph: &&str| layer_at(font, glyph, own).and_then(|layer| layer.info.background.as_ref()).is_some_and(|back| has_paths(&back.shapes));
    let said = match glyphs.iter().any(|glyph| before.glyph(glyph) != font.glyph(glyph)) {
        true => &words.directed_behind,
        false if glyphs.iter().any(drawn) => &words.right_behind,
        false => &words.no_paths,
    };
    Some(Told::new(said.as_str().to_string(), None))
}

/// What is said when Correct Path Direction, the command `id` with `params`, has changed nothing in `glyphs`: that all paths are as
/// they should be, of the master in use only when it was `alone`, or that there are none. `None` for another command, and
/// when the command has left something out: that has a reason of its own.
fn all_right(
    t: &Tongue,
    font: &Font,
    (id, params): (&str, &Map<String, Value>),
    glyphs: &BTreeSet<&str>,
    alone: bool,
    replies: &[&Value],
) -> Option<Told> {
    if goes(id, params) != Some(Goes::EachWay) {
        return None;
    }
    let refused = |entry: &Value| entry.get("why").is_none_or(|why| why.as_str() == Some("refused"));
    if replies.iter().filter_map(|reply| reply.get("skipped")?.as_array()).flatten().any(refused) {
        return None;
    }
    let own = layer_in(params);
    let layers = || glyphs.iter().filter_map(|glyph| font.glyph(glyph)).flat_map(|glyph| &glyph.layers);
    let held = layers().find(|layer| Some(layer.id.as_str()) == own);
    let of_one = (font.masters.len() > 1 && (alone || held.is_none_or(|layer| !layer.is_source_layer()))).then_some(held);
    let rules = held.map(|layer| &layer.info.attrs.axis_rules);
    let checked = |layer: &Layer| match of_one {
        Some(_) => Some(layer.id.as_str()) == own,
        None => {
            Some(layer.id.as_str()) == own
                || (layer.is_source_layer() && rules.map_or(layer.info.attrs.axis_rules.is_empty(), |rules| layer.info.attrs.axis_rules == *rules))
        }
    };
    let words = t.words::<EveryMasterWords>();
    let told = |shown: String| Some(Told::new(shown, None));
    if !layers().any(|layer| checked(layer) && has_paths(&layer.shapes)) {
        return told(words.no_paths.as_str().to_string());
    }
    if let Some(held) = of_one {
        return told(fmt(words.right_in.as_str(), &[("master", layer_title(font, held?).as_str())]));
    }
    let right = words.right.as_str().to_string();
    let others = layers().filter(|layer| !checked(layer) && layer.is_source_layer() && has_paths(&layer.shapes));
    let others: BTreeSet<String> = others.map(|layer| layer_title(font, layer)).collect();
    if others.is_empty() {
        return told(right);
    }
    let names = listed_names(t, &others.iter().map(String::as_str).collect::<Vec<_>>());
    told(next(t, &right, &fmt(words.not_checked.as_str(), &[("names", names.as_str())])))
}

/// Most glyphs that a message names.
const NAMED: usize = 3;

/// [`message`] for a step on `glyphs` glyphs, of which some did not change in every master: how many did, and for the first
/// master that was left alone, or in which something is locked, in which glyphs. `out` are those that did not change at all or
/// keep a locked part. `first` is the first sentence where it isn't the one that counts them. `None` when all of them changed,
/// or for a single glyph.
fn several(
    t: &Tongue,
    font: &Font,
    reply: &Value,
    (id, done, first): (&str, &str, Option<String>),
    (glyphs, mut out, locks): (usize, BTreeSet<String>, Option<&Found<'_>>),
) -> Option<Told> {
    if glyphs < 2 || makes_part(id) {
        return None;
    }
    let words = t.words::<EveryMasterWords>();
    let text = |entry: &Value, key: &str| entry.get(key).and_then(Value::as_str).map(str::to_string);
    let mut left: Vec<&Value> = reply.get("skipped").and_then(Value::as_array).into_iter().flatten().collect();
    // What the step itself has left alone is said before what didn't match to begin with.
    left.sort_by_key(|entry| !is_unsure(entry));
    out.extend(left.iter().filter_map(|entry| text(entry, "glyph")));
    if out.is_empty() {
        return None;
    }
    let pattern = match id {
        "glyph.decomposeGlyph" => &words.some_decomposed,
        "glyph.createComposite" => &words.some_composites,
        _ => &words.glyphs_some,
    };
    let (masters, of, whole) = (t.count(font.masters.len()), t.count(glyphs), t.count(glyphs.saturating_sub(out.len())));
    let values = [("done", done), ("count", masters.as_str()), ("glyphs", of.as_str()), ("whole", whole.as_str())];
    // The stop goes before the values come in: a name may end with one of its own.
    let bare = first.clone().unwrap_or_else(|| fmt(without_stop(pattern.as_str()), &values));
    let said = first.map_or_else(|| fmt(pattern.as_str(), &values), |first| full(t, &first));
    // A locked path keeps a merge from all masters, so none is named, and it is said beside any other reason.
    let paths = font_view::not_merged(t, reply).map(|paths| full(t, &paths));
    let Some(first) = left.first() else {
        // A glyph whose own words are given stands in no list of the reply.
        let whole = || Found::whole_glyphs(t, font, &out);
        let (why, master) = match (locks.and_then(|locks| locks.in_glyphs(t, &out)).or_else(whole), paths) {
            (Some((why, master)), Some(paths)) => (next(t, &why, &paths), master),
            (Some(found), None) => found,
            (None, Some(paths)) => (paths, None),
            (None, None) => return Some(Told::new(bare, None)),
        };
        return Some(Told::new(next(t, &said, &why), Some(show(t, font, &out, master))));
    };
    let pattern = |entry: &Value| match entry.get("why").and_then(Value::as_str) {
        Some("refused") => words.refused_in.as_str(),
        Some("nothing") => words.nothing_in.as_str(),
        _ => words.differs_in.as_str(),
    };
    let same = |entry: &&&Value| text(entry, "layer") == text(first, "layer") && pattern(entry) == pattern(first);
    let there: Vec<String> = left.iter().filter(same).filter_map(|entry| text(entry, "glyph")).collect();
    let names = listed_names(t, &there.iter().map(String::as_str).collect::<Vec<_>>());
    let of_first = || fmt(pattern(first), &[("master", text(first, "name").unwrap_or_default().as_str()), ("names", names.as_str())]);
    let why = unsure(t, true, reply).unwrap_or_else(of_first);
    let why = paths.map_or_else(|| why.clone(), |paths| next(t, &why, &paths));
    Some(Told::new(next(t, &said, &why), Some(show(t, font, &out, text(first, "layer")))))
}

/// The first of `names` as a message lists them: "a, b, c and 14 more".
fn listed_names(t: &Tongue, names: &[&str]) -> String {
    let first = names.iter().take(NAMED).copied().collect::<Vec<_>>().join(", ");
    match names.len().checked_sub(NAMED).filter(|more| *more > 0) {
        Some(more) => fmt(&counted(t, &t.words::<EveryMasterWords>().more, more), &[("names", first.as_str())]),
        None => first,
    }
}

/// The button that opens Glyphs with `glyphs`, all of them selected, at the master `master`.
fn show(t: &Tongue, font: &Font, glyphs: &BTreeSet<String>, master: Option<String>) -> (String, Vec<CommandRef>) {
    let words = t.words::<EveryMasterWords>();
    let name = match glyphs.len() {
        1 => words.show_glyph.as_str().to_string(),
        count => counted(t, &words.show_glyphs, count),
    };
    // A layer between the masters is none that Glyphs can show.
    let master = master.filter(|id| font.masters.iter().any(|m| m.id == *id));
    let at = json!({
        "place": crate::places::glyphs::DEF.id,
        "glyph": glyphs.first(),
        "master": master,
        "show": { "title": EveryMasterWords::english().shown.as_str(), "names": glyphs, "selected": true },
    });
    (name, vec![CommandRef::with_params("places.go", at)])
}

/// "Bold", "Bold and Black", "Light, Bold and Black".
fn every_name(t: &Tongue, names: &[&str]) -> String {
    match names {
        [first @ .., last] if !first.is_empty() => fmt(t.words::<EveryMasterWords>().and.as_str(), &[("a", first.join(", ").as_str()), ("b", last)]),
        _ => names.concat(),
    }
}

/// `params` without the words that keep their command on its layer.
fn all_layers(params: &Map<String, Value>) -> Map<String, Value> {
    let mut params = params.clone();
    params.remove("matchLayers");
    params.remove("masters");
    params
}

/// Takes the word off `command` that keeps it on its layer.
fn free(command: &mut CommandRef) {
    each_step(command, |_, params| *params = all_layers(params));
}

#[cfg(test)]
#[path = "every_master_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "../../../engine/src/cmd/every_master_made_up.rs"]
#[allow(clippy::unwrap_used, clippy::indexing_slicing)]
mod made_up;

#[cfg(test)]
#[path = "every_master_made_up_tests.rs"]
mod made_up_tests;
