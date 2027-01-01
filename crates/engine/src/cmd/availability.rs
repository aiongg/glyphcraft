//! Which commands a menu bar shows greyed out, as a query: the engine's own `enabled` rule, then what the chosen glyphs
//! and selected objects give the command as targets. A pure function of the document, the settings and the parameters.
//! The reply also lists the menu's on/off switches ([`SWITCHES`]), with the check mark of each one whose state the
//! session holds; the state of the window's own (its panels) stays in the window.

use serde_json::{Value, json};

use super::*;
use crate::params::{Params, TargetKind};

/// Most command ids one call may name.
const MAX_IDS: usize = 4_096;
/// Most entries one target list is read from; the rest only matter by being there.
const MAX_LIST: usize = glyphcraft_model::MAX_GLYPHS;

/// Edit menu rows that a focused list or text mode takes before the selection is asked.
const EDIT_ROWS: &[&str] = &["edit.copy", "edit.cut", "edit.paste", "edit.pasteSpecial", "edit.selectAll"];

/// Rows that open the component picker, which asks for what is missing.
const PICKER_ROWS: &[&str] =
    &["glyph.addComponent", "glyph.addComponentAllMasters", "cornerComponent.add", "capComponent.add", "segmentComponent.add", "brush.add"];

/// Commands that take selection targets but act on the whole layer when given none (their params docs say so).
const WHOLE_LAYER_WITHOUT_TARGETS: &[&str] = &[
    "edit.copy",
    "edit.cut",
    "path.expandOutline",
    "path.expandOutlineForAllMasters",
    "path.eraseOpenCorners",
    "path.selectionToBackground",
    "path.addSelectionToBackground",
];

/// Commands that run once for each glyph they are given although their `targets` do not list `glyphs`.
pub(super) const PER_GLYPH: &[&str] = &["glyph.addComponent", "glyph.addComponentAllMasters"];

/// The target lists a selection can fill: kind, key, and what to select for it.
const OBJECT_TARGETS: &[(TargetKind, &str, &str)] = &[
    (TargetKind::Points, "points", "nodes"),
    (TargetKind::Segments, "segments", "segments"),
    (TargetKind::Shapes, "shapes", "paths or components"),
    (TargetKind::Anchors, "anchors", "anchors"),
    (TargetKind::Guides, "guides", "guides"),
    (TargetKind::Annotations, "annotations", "annotations"),
];

/// Selected attachments reach a command under their own keys (Delete takes `hints`, the mirrors `corners`…).
const ATTACHMENT_KEYS: &[&str] = &["hints", "corners", "caps", "segmentComponents", "brushes", "extraNodes"];

/// The menu commands that flip an on/off switch: each row shows a check mark while its switch is on. A command that
/// only opens a window (its row never closes it) is not a switch.
pub const SWITCHES: &[&str] = &[
    "audit.toggleLiveAudit",
    "audit.toggleMarkers",
    "view.showNodes",
    "view.showNodesInForeground",
    "view.showNodesInBackground",
    "view.showExtraNodes",
    "view.showPathDirection",
    "view.showMetrics",
    "view.showMetricsNames",
    "view.showAlignmentZones",
    "view.showInfo",
    "view.showBackground",
    "view.showGuides",
    "view.showRulers",
    "view.showBoundingBox",
    "view.showAnnotations",
    "view.showAnchors",
    "view.fillPreview",
    "view.showImage",
    "view.showOutlineAtLocation",
    "view.showMasterCompatibility",
    "edit.keepLayerSelectionInSync",
    "edit.toggleMatchWhenEditing",
    "view.showGroupMembers",
    "view.showHints",
    "view.showTunniLines",
    "view.showCurveTension",
    "view.showCurveLength",
    "view.showCurvature",
    "view.showMarkCloud",
    "view.showIndexes",
    "view.showDetailsAcrossGlyphs",
    "view.lockOutline",
    "view.showMetricsBeam",
    "view.suggestHandles",
    "view.suggestLines",
    "view.suggestDistance",
    "view.suggestStems",
    "view.showStemWidths",
    "view.showCounterWidths",
    "view.showCornerAngles",
    "view.showQuickMeasurement",
    "view.showMeasurementLine",
    "view.setSpacingCutOff",
    "path.editBackground",
    "path.togglePowerNudge",
    "path.toggleMoveAlongSlant",
    "window.palette",
    "window.previewPanel",
    "view.animateAxis",
    "audit.showPanel",
    "view.leftPane",
    "view.rightPane",
    "view.splitWindow",
    "view.oneGlyph",
];

/// The state of the switch the command `id` flips when the session holds it: the view switches, the side the Edit View
/// tab edits, and Power Nudge and Move Along Slant, user settings. `None` for a switch of the window's own (its panels) and for any other command.
pub(super) fn switch_state(s: &Session, id: &str) -> Option<bool> {
    match id {
        "path.togglePowerNudge" => Some(s.settings().get_bool(super::drag_aids::POWER_NUDGE_SETTING).unwrap_or(false)),
        "path.toggleMoveAlongSlant" => Some(s.settings().get_bool(super::drag_aids::ALONG_SLANT_SETTING).unwrap_or(false)),
        // The tabs of a window are its own, and so is the side they edit.
        "path.editBackground" if s.tabs_are_the_windows() => None,
        "path.editBackground" => {
            let tab = s.edit_tabs().and_then(|t| t.strip().tab(t.current()?));
            Some(tab.is_some_and(|t| t.payload.side == glyphcraft_model::LayerSide::Background))
        }
        _ => s.view_switches().get(crate::view_state::switch_key(id)?),
    }
}

/// Every key the `targets` object may hold.
const TARGET_KEYS: &[&str] = &["glyphs", "layer", "points", "segments", "shapes", "anchors", "guides", "annotations", "image"];

pub fn specs() -> Vec<CommandSpec> {
    vec![cmd!(
        query "commands.availability",
        "Get Command Availability",
        [],
        None,
        "{ids?: [id], view?: \"edit\"|\"fontView\" (default edit), targets?: {glyphs?: [name] (the glyph shown, or the glyphs selected in Font View), layer?: id, points?, segments?, shapes?, anchors?, guides?, annotations?, hints?, corners?, caps?, segmentComponents?, brushes?, extraNodes?: [entries] (what is selected on the canvas), image?: bool (a placed image is selected)}, textMode?: bool, dialogs?: [id] (commands whose dialog asks for what is missing)} → {commands: [{id, enabled, reason?}], switches: [{id, checked?}]}: whether each command (those named in `ids`, else every command with a menu row) can be chosen now, and why not. A command is disabled when its own enabled rule refuses (the reason `commands.list` gives), else when it takes targets and none are supplied: `<label>: select a glyph first` with no glyphs, `edit a glyph first` or `edit a glyph and select nodes first` in Font View, `select nodes first` in the edit view. Never disabled for the targets: the clipboard rows of the Edit menu, the component pickers, `edit.delete` in text mode, and the commands in `dialogs`. `switches` lists the menu commands that flip an on/off switch, whose rows show a check mark while it is on; `checked` is given where the session holds the state (Power Nudge, Edit Background and the edit view's switches, as view.getDisplayOptions gives them) and left out for the window's own, such as its panels and, in the app, Edit Background",
        always,
        availability
    )]
}

fn availability(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("commands.availability", v)?;
    let ctx = Context::read(&p, s)?;
    let specs: Vec<&CommandSpec> = match p.opt_strings("ids")? {
        Some(ids) => {
            if ids.len() > MAX_IDS {
                return Err(p.bad(format!("`ids` names {} commands; at most {MAX_IDS} are allowed", ids.len())));
            }
            ids.into_iter().map(|id| super::find_command(id).ok_or_else(|| p.bad(format!("there is no command `{id}`")))).collect::<Result<_>>()?
        }
        None => super::registry::command_specs().iter().filter(|c| !c.menu.is_empty()).collect(),
    };
    let commands: Vec<Value> = specs
        .into_iter()
        .map(|spec| match refused(s, spec, &ctx) {
            Some(reason) => json!({"id": spec.id, "enabled": false, "reason": reason}),
            None => json!({"id": spec.id, "enabled": true}),
        })
        .collect();
    let session: &Session = s;
    let switches: Vec<Value> = SWITCHES
        .iter()
        .map(|&id| match switch_state(session, id) {
            Some(on) => json!({"id": id, "checked": on}),
            None => json!({"id": id}),
        })
        .collect();
    Ok(json!({ "commands": commands, "switches": switches }))
}

/// Where the window is and what it has selected, as a query's `view`, `targets`, `textMode` and `dialogs` say.
/// `menus.bar` reads the same parameters.
pub(super) struct Context<'a> {
    mode: Mode<'a>,
    targets: Supplied,
    have_doc: bool,
}

impl<'a> Context<'a> {
    pub(super) fn read(p: &Params<'a>, s: &Session) -> Result<Self> {
        let font_view = match p.opt_str("view")? {
            None | Some("edit") => false,
            Some("fontView") => true,
            Some(other) => return Err(p.bad(format!("`view` must be \"edit\" or \"fontView\", got \"{other}\""))),
        };
        let text_mode = p.bool_or("textMode", false)?;
        let dialogs = p.opt_strings("dialogs")?.unwrap_or_default();
        let targets = Supplied::read(p, s)?;
        Ok(Self { mode: Mode { font_view, text_mode, dialogs }, targets, have_doc: s.font().is_ok() })
    }
}

/// Why `spec` cannot be chosen now: its own enabled rule, then the targets `ctx` gives it. `None`: it can.
pub(super) fn refused(s: &Session, spec: &CommandSpec, ctx: &Context) -> Option<String> {
    (spec.enabled)(s).err().or_else(|| if ctx.have_doc { refusal(spec, &ctx.targets, &ctx.mode).err() } else { None })
}

/// What the window says about where it is.
struct Mode<'a> {
    font_view: bool,
    text_mode: bool,
    dialogs: Vec<&'a str>,
}

/// The targets the caller says are chosen: which lists have entries.
struct Supplied {
    glyphs: bool,
    image: bool,
    lists: Vec<&'static str>,
}

impl Supplied {
    fn read(p: &Params, s: &Session) -> Result<Self> {
        let Some(map) = p.opt_object("targets")? else { return Ok(Self { glyphs: false, image: false, lists: Vec::new() }) };
        if let Some(key) = map.keys().find(|k| !TARGET_KEYS.contains(&k.as_str()) && !ATTACHMENT_KEYS.contains(&k.as_str())) {
            return Err(p.bad(format!("`targets` has no key `{key}`")));
        }
        // Without a document nothing is chosen; the enabled rule says so.
        let glyphs = match s.font() {
            Ok(font) => !Params::new(p.command(), &Value::Object(map.clone()))?.opt_glyphs("glyphs", font)?.unwrap_or_default().is_empty(),
            Err(_) => false,
        };
        let image = match map.get("image") {
            None | Some(Value::Null) => false,
            Some(Value::Bool(b)) => *b,
            Some(_) => return Err(p.bad("`targets.image` must be true or false")),
        };
        let mut lists = Vec::new();
        for key in OBJECT_TARGETS.iter().map(|(_, key, _)| *key).chain(ATTACHMENT_KEYS.iter().copied()) {
            match map.get(key) {
                None | Some(Value::Null) => {}
                Some(Value::Array(a)) if a.len() > MAX_LIST => {
                    return Err(p.bad(format!("`targets.{key}` holds {} entries; at most {MAX_LIST} are allowed", a.len())));
                }
                Some(Value::Array(a)) => {
                    if !a.is_empty() {
                        lists.push(key);
                    }
                }
                Some(_) => return Err(p.bad(format!("`targets.{key}` must be a list"))),
            }
        }
        Ok(Self { glyphs, image, lists })
    }

    fn has(&self, key: &str) -> bool {
        self.lists.contains(&key)
    }
}

fn takes_param(spec: &CommandSpec, param: &str) -> bool {
    spec.params.split('→').next().is_some_and(|given| given.contains(param))
}

fn takes_glyphs(spec: &CommandSpec) -> bool {
    spec.targets.contains(&TargetKind::Glyphs) || PER_GLYPH.contains(&spec.id)
}

/// What to select for `spec` (`nodes`, `paths or components`), when it acts on selected objects; `None` for a command
/// that takes no target lists, takes `glyphs` (it then acts on whole glyphs), or acts on the whole layer without targets.
fn objects_wanted(spec: &CommandSpec) -> Option<String> {
    let wanted: Vec<&str> = OBJECT_TARGETS.iter().filter(|(k, _, _)| spec.targets.contains(k)).map(|(_, _, what)| *what).collect();
    if wanted.is_empty() || spec.targets.contains(&TargetKind::Glyphs) || WHOLE_LAYER_WITHOUT_TARGETS.contains(&spec.id) {
        return None;
    }
    Some(match wanted.as_slice() {
        [one] => (*one).to_string(),
        [a, b] => format!("{a} or {b}"),
        _ => "something".to_string(),
    })
}

/// Why firing `spec` would be refused for the targets given, or `Ok` when the targets are enough or something else
/// answers for them.
fn refusal(spec: &CommandSpec, given: &Supplied, mode: &Mode) -> std::result::Result<(), String> {
    if spec.targets.is_empty()
        || EDIT_ROWS.contains(&spec.id)
        || PICKER_ROWS.contains(&spec.id)
        || (mode.text_mode && spec.id == "edit.delete")
        || mode.dialogs.contains(&spec.id)
    {
        return Ok(());
    }
    if !given.glyphs {
        return Err(format!("{}: select a glyph first", spec.label));
    }
    let wanted = objects_wanted(spec);
    if mode.font_view {
        return match wanted {
            _ if takes_glyphs(spec) => Ok(()),
            Some(what) => Err(format!("edit a glyph and select {what} first")),
            None => Err("edit a glyph first".to_string()),
        };
    }
    let Some(what) = wanted else { return Ok(()) };
    if given.image && takes_param(spec, "image?: bool") {
        return Ok(());
    }
    let supplied =
        ATTACHMENT_KEYS.iter().any(|k| given.has(k)) || OBJECT_TARGETS.iter().any(|(kind, key, _)| spec.targets.contains(kind) && given.has(key));
    if supplied { Ok(()) } else { Err(format!("select {what} first")) }
}
