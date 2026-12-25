//! The glyph picker of the component commands (`editView.chooseGlyph`): a search field over a result list. Add
//! Component, the base glyph name of the component Info box, Add Corner Component, the corner Info box's name and the
//! cap, segment component and brush equivalents all open it. The attachment pickers are this one module, each listing
//! only the glyphs of its kind's prefix (`_corner.`, `_cap.`, `_segment.`, `_brush.`).
//!
//! | Purpose | Opened by | Lists | OK runs |
//! |---|---|---|---|
//! | `addComponent` | Glyph › Add Component (`dialog.componentPicker`) | glyphs by name or Unicode value | `glyph.addComponent` |
//! | `addComponentAllMasters` | Glyph › Add Component (all masters) | the same | `glyph.addComponentAllMasters` |
//! | `baseGlyph` | the base glyph name of the component Info box (`infoBox.componentGlyphPicker`) | the same | `component.setBaseGlyph` |
//! | `addCorner` | Add Corner Component (`dialog.cornerPicker`) | corner glyphs (`_corner.` names) | `cornerComponent.add` |
//! | `cornerGlyph` | the name of the corner Info box | corner glyphs | `cornerComponent.setGlyph` |
//! | `addCap` | Add Cap Component (`dialog.capPicker`) | cap glyphs (`_cap.` names) | `capComponent.add` |
//! | `capGlyph` | the name of the cap Info box | cap glyphs | `capComponent.setGlyph` |
//! | `addSegment` | Add Segment Component (`dialog.segmentPicker`) | segment glyphs (`_segment.` names) | `segmentComponent.add` |
//! | `segmentGlyph` | the name of the segment component Info box | segment glyphs | `segmentComponent.setGlyph` |
//! | `addBrush` | Add Brush (`dialog.brushPicker`) | brush glyphs (`_brush.` names) | `brush.add` |
//! | `brushGlyph` | the name of the brush Info box | brush glyphs | `brush.setGlyph` |
//!
//! Typing searches again and highlights the first result; OK (Return) runs the purpose's command with the highlighted
//! glyph and closes the picker; Cancel (Escape) changes nothing. What the command acts on is fixed when the picker
//! opens, from the parameters or else from the canvas selection.
//!
//! In the window with places a picker that replaces parts which all draw with one glyph asks where: This Glyph runs the
//! purpose's command, All Glyphs… opens Batch Edit with the step that puts the highlighted glyph in place of that one
//! everywhere (`places::doors`). Until something is typed it lists the glyphs named like that one first.

use std::borrow::Cow;
use std::collections::HashMap;
use std::sync::Arc;

use craft::behavior::{ColumnKey, ColumnWidth, Selection, keyed};
use craft::ui::buttons::Button;
use craft::ui::contract::{Bind, ColumnSpec, Props as _, SelectMode, Show as _, ShowCollection as _};
use craft::ui::dialog::{DialogHost, DialogId, DialogResult, DialogStack, StackDialog, dialog_id};
use craft::ui::display::{Shade, Text};
use craft::ui::list::{ListRow, ThumbSize};
use craft::ui::patterns::form_dialogs::FormDialog;
use craft::ui::primitives::ContentPainterCx;
use craft::ui::runtime::commands::CommandRef;
use craft::ui::runtime::env::{Env, Label};
use craft::ui::sections::{DialogRole, FooterButton};
use craft::ui::table::Table;
use craft::ui::text::TextField;
use egui::{Rect, Ui, pos2};
use glyphcraft_engine::cmd::stroke::shown_outline;
use glyphcraft_engine::model::{Font, attach, metric};
use glyphcraft_window::tabs::TabAct;
use serde_json::{Map, Value, json};

use super::windows;
use crate::app::models::Stamp;
use crate::app::models::components::{caps_on_nodes, corners_on_nodes, segments_on_nodes, selected_components};
use crate::app::models::font_view::{self, CellArt};
use crate::app::plain_text;
use crate::app::tongue::Tongue;
use crate::app::{GlyphCraftApp, Msg};
use crate::canvas::tools::scene;
use crate::canvas::tools::targets::{selected_extra_nodes, selected_segments};
use crate::panels::font_view::cells;
use crate::places::change::steps::replaces;
use crate::places::doors;
use crate::places::shared::cell;
use crate::shell::commands::{Module, UiCommand};
use crate::shell::masters::shown_layer;
use crate::shell::params::{flag, quoted, string};

craft::ui::words! {
    /// The words of the component glyph picker.
    pub struct GlyphPickerWords {
        component: "glyphcraftGlyphPicker.component" = "Add Component";
        component_all: "glyphcraftGlyphPicker.componentAll" = "Add Component in All Masters";
        base: "glyphcraftGlyphPicker.base" = "Choose Base Glyph";
        corner: "glyphcraftGlyphPicker.corner" = "Choose Corner Component";
        cap: "glyphcraftGlyphPicker.cap" = "Choose Cap Component";
        segment: "glyphcraftGlyphPicker.segment" = "Choose Segment Component";
        brush: "glyphcraftGlyphPicker.brush" = "Choose Brush";
        search: "glyphcraftGlyphPicker.search" = "Search";
        results: "glyphcraftGlyphPicker.results" = "Glyphs";
        name: "glyphcraftGlyphPicker.name" = "Name";
        unicode: "glyphcraftGlyphPicker.unicode" = "Unicode";
        choose: "glyphcraftGlyphPicker.choose" = "Choose";
        this_glyph: "glyphcraftGlyphPicker.thisGlyph" = "This Glyph";
        all_glyphs: "glyphcraftGlyphPicker.allGlyphs" = "All Glyphs…";
        nothing: "glyphcraftGlyphPicker.nothing" = "No glyph matches";
        new: "glyphcraftGlyphPicker.new" = "New";
        new_tip: template "glyphcraftGlyphPicker.newTip" = "Makes a glyph {prefix}… and opens it for drawing";
    }
}

/// The command that drives the picker.
pub const COMMAND: &str = "editView.chooseGlyph";
/// Longest query, in characters: four bytes each stay within the search's byte limit.
const MAX_QUERY_CHARS: usize = 64;
/// Most results one search lists (the search's own limit).
const MAX_RESULTS: usize = 1000;
/// Most entries in a target list given to the picker.
const MAX_TARGET_ITEMS: usize = 4096;
/// Rows the result table shows before it scrolls.
const LIST_ROWS: u16 = 12;
/// The index of All Glyphs… among the buttons: the first after OK and Cancel.
const ALL_GLYPHS: usize = 2;
/// How strong the sign of a glyph without a drawing is, of the strength of a drawn one.
const PALE: f32 = 0.35;

pub const SHELL: Module = Module { commands: COMMANDS, run };

const COMMANDS: &[UiCommand] = &[UiCommand {
    id: COMMAND,
    label: "Choose Glyph",
    menu: &[],
    shortcut: None,
    params: "{purpose?: \"addComponent\" (default) | \"addComponentAllMasters\" | \"baseGlyph\" | \"addCorner\" | \"cornerGlyph\" | \"addCap\" | \"capGlyph\" | \"addSegment\" | \"segmentGlyph\" | \"addBrush\" | \"brushGlyph\", glyph?: name, layer?: id, component?: index, components?: [indices], points?: [[shape, node]], extraNodes?: [[x, y]], segments?: [[shape, node]], corners?: [indices], caps?: [indices], segmentComponents?: [indices], brushes?: [indices], query?: string, title?: string, select?: name, everywhere?: bool, pick?: bool, new?: bool, open?: bool (default true)} show the glyph picker of a component command. Component purposes search the font as glyph.search does; the corner, cap, segment and brush purposes list the glyphs named _corner.…, _cap.…, _segment.… or _brush.… whose names hold every word of the query. The purpose and its targets are fixed when the picker opens: glyph and layer default to the edited ones, the components to the selected ones, points and extraNodes to the selected nodes and extra nodes, segments to the selected segments (a brush falls back to the selected nodes), and corners, caps, segment components and brushes to the selected ones or those on the selected nodes. title stands over the picker in place of its own: the words of the button that opened it. select highlights a result; everywhere, in the window with places and for parts that all draw with one glyph, opens the panel Batch Edit and its view with the step that replaces that glyph with the highlighted one in every glyph, changes nothing by itself and closes the picker; pick runs the purpose's command with the highlighted glyph and closes the picker; new (corner, cap, segment and brush purposes) makes an empty glyph instead, named by the query behind the prefix of its kind, opens it and closes the picker",
}];

/// What a pick does.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Purpose {
    #[default]
    AddComponent,
    AddComponentAllMasters,
    BaseGlyph,
    AddCorner,
    CornerGlyph,
    AddCap,
    CapGlyph,
    AddSegment,
    SegmentGlyph,
    AddBrush,
    BrushGlyph,
}

impl Purpose {
    const ALL: [(&'static str, Purpose); 11] = [
        ("addComponent", Purpose::AddComponent),
        ("addComponentAllMasters", Purpose::AddComponentAllMasters),
        ("baseGlyph", Purpose::BaseGlyph),
        ("addCorner", Purpose::AddCorner),
        ("cornerGlyph", Purpose::CornerGlyph),
        ("addCap", Purpose::AddCap),
        ("capGlyph", Purpose::CapGlyph),
        ("addSegment", Purpose::AddSegment),
        ("segmentGlyph", Purpose::SegmentGlyph),
        ("addBrush", Purpose::AddBrush),
        ("brushGlyph", Purpose::BrushGlyph),
    ];

    /// The command a pick runs.
    pub fn command(self) -> &'static str {
        match self {
            Purpose::AddComponent => "glyph.addComponent",
            Purpose::AddComponentAllMasters => "glyph.addComponentAllMasters",
            Purpose::BaseGlyph => "component.setBaseGlyph",
            Purpose::AddCorner => "cornerComponent.add",
            Purpose::CornerGlyph => "cornerComponent.setGlyph",
            Purpose::AddCap => "capComponent.add",
            Purpose::CapGlyph => "capComponent.setGlyph",
            Purpose::AddSegment => "segmentComponent.add",
            Purpose::SegmentGlyph => "segmentComponent.setGlyph",
            Purpose::AddBrush => "brush.add",
            Purpose::BrushGlyph => "brush.setGlyph",
        }
    }

    /// The parameter of that command the picked glyph goes into.
    fn key(self) -> &'static str {
        match self {
            Purpose::AddComponent | Purpose::AddComponentAllMasters => "component",
            Purpose::BaseGlyph => "base",
            Purpose::AddCorner | Purpose::CornerGlyph => "corner",
            Purpose::AddCap | Purpose::CapGlyph => "cap",
            Purpose::AddSegment | Purpose::SegmentGlyph => "segmentGlyph",
            Purpose::AddBrush | Purpose::BrushGlyph => "brush",
        }
    }

    /// The name prefix of the glyphs the purpose lists; `None`: every glyph.
    fn prefix(self) -> Option<&'static str> {
        match self {
            Purpose::AddCorner | Purpose::CornerGlyph => Some("_corner."),
            Purpose::AddCap | Purpose::CapGlyph => Some("_cap."),
            Purpose::AddSegment | Purpose::SegmentGlyph => Some("_segment."),
            Purpose::AddBrush | Purpose::BrushGlyph => Some("_brush."),
            _ => None,
        }
    }

    /// The parameter that lists the parts the purpose replaces; `None` when it adds one.
    fn replaces(self) -> Option<&'static str> {
        match self {
            Purpose::BaseGlyph => Some("components"),
            Purpose::CornerGlyph => Some("corners"),
            Purpose::CapGlyph => Some("caps"),
            Purpose::SegmentGlyph => Some("segmentComponents"),
            Purpose::BrushGlyph => Some("brushes"),
            _ => None,
        }
    }
}

/// One result as the picker lists it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Found {
    pub name: String,
    /// The first code point in hexadecimal, or empty.
    pub unicode: String,
}

/// The picker's state, in the app's view state while it is open.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PickerState {
    pub purpose: Purpose,
    /// The targets of the purpose's command, fixed when the picker opened.
    pub targets: Map<String, Value>,
    pub query: String,
    /// What stands over the picker in place of the title of its purpose, in English.
    pub title: Option<String>,
    /// The name of the master its pick is kept to ([`PickerState::keep_to`]).
    pub only: Option<String>,
    /// The glyph all the parts draw with that a pick replaces, where every glyph can be asked for as well.
    pub from: Option<String>,
    /// The highlighted result.
    pub selected: Option<String>,
    pub results: Vec<Found>,
    /// How many glyphs matched, also beyond the listed ones.
    pub total: usize,
    /// Why the last search was refused.
    pub error: Option<String>,
    /// What the results were searched for.
    searched: Option<(Purpose, String, Stamp)>,
    /// The targets of each glyph, when the pick goes into several (Font View's selection, the text selection); `targets`
    /// is empty then.
    each: Vec<Map<String, Value>>,
}

impl PickerState {
    /// Has the pick change the master in use alone, `master` by its id and its name, or the layers it was opened for.
    pub fn keep_to(&mut self, master: Option<(&str, &str)>) {
        // `targets` is empty when there are several glyphs.
        for targets in std::iter::once(&mut self.targets).filter(|t| !t.is_empty()).chain(&mut self.each) {
            crate::shell::every_master::keep_params(targets, master.map(|(id, _)| id));
        }
        self.only = master.map(|(_, name)| name.to_string());
    }

    /// The glyph that can be replaced in every glyph: a picker that keeps to one master has none.
    fn replaced(&self) -> Option<&str> {
        self.from.as_deref().filter(|_| self.only.is_none())
    }

    /// The command that opens Batch Edit to put the highlighted result in place of [`Self::from`] in every glyph.
    pub fn everywhere(&self, app: &GlyphCraftApp) -> Result<Msg, String> {
        let from = self.replaced().ok_or("`everywhere` needs parts that all draw with one glyph of the font, in the window with places")?;
        let part = self.selected.as_deref().ok_or("no result is highlighted")?;
        if part == from {
            return Err(format!("choose another glyph than `{}`", quoted(from)));
        }
        if !replaces(part, from) {
            return Err(format!("`{}` cannot take the place of `{}` everywhere", quoted(part), quoted(from)));
        }
        // The font may have changed since the picker opened.
        let font = app.session.font().map_err(|e| e.to_string())?;
        if let Some(gone) = [from, part].into_iter().find(|name| font.glyph(name).is_none()) {
            return Err(format!("no glyph is named `{}`", quoted(gone)));
        }
        Ok(Msg::Shell(doors::batch_edit(&json!({ "kind": "replace", "from": from, "part": part }))))
    }

    /// The command a pick of the highlighted result runs.
    pub fn pick(&self) -> Result<Msg, String> {
        let name = self.selected.clone().ok_or("no result is highlighted")?;
        let pick = |targets: &Map<String, Value>| {
            let mut params = targets.clone();
            params.insert(self.purpose.key().into(), json!(name));
            params
        };
        if let Some(spec) = glyphcraft_engine::find_command(self.purpose.command()).filter(|_| !self.each.is_empty()) {
            return Ok(Msg::Run(crate::app::targets::batch(spec, self.each.iter().map(pick))));
        }
        Ok(Msg::run(self.purpose.command(), Value::Object(pick(&self.targets))))
    }
}

/// Searches again when the purpose's list, the query or the font changed; a new search highlights its first result,
/// and the list shown before anything is typed none.
fn refresh(app: &mut GlyphCraftApp, st: &mut PickerState) {
    let key = (st.purpose, st.query.clone(), Stamp::of(&app.session, 0));
    if st.searched.as_ref() == Some(&key) {
        return;
    }
    let (mut results, total, error) = search(app, st.purpose, &st.query);
    if let (true, Some(from), Ok(font)) = (st.query.trim().is_empty(), &st.from, app.session.font()) {
        similar_first(font, st.purpose, from, &mut results);
    }
    // Nothing is picked by Enter before a glyph was searched for or clicked.
    st.selected = results.first().filter(|_| !st.query.trim().is_empty()).map(|r| r.name.clone());
    (st.results, st.total, st.error, st.searched) = (results, total, error, Some(key));
}

/// Puts the glyphs whose name is that of `from` up to the first dot in front, also those beyond the listed ones.
fn similar_first(font: &Font, purpose: Purpose, from: &str, results: &mut Vec<Found>) {
    let prefix = purpose.prefix().unwrap_or_default();
    let stem = |name: &str| name.strip_prefix(prefix).and_then(|rest| rest.split('.').next()).map(str::to_string);
    let Some(own) = stem(from).filter(|own| !own.is_empty()) else { return };
    let alike = |name: &str| stem(name).is_some_and(|s| s == own);
    let similar = font.glyphs.iter().filter(|g| alike(&g.name)).map(|g| {
        let unicode = if purpose.prefix().is_some() { None } else { g.unicodes.first().map(|u| format!("{u:04X}")) };
        Found { name: g.name.to_string(), unicode: unicode.unwrap_or_default() }
    });
    let mut all: Vec<Found> = similar.take(MAX_RESULTS).collect();
    all.extend(results.drain(..).filter(|r| !alike(&r.name)));
    all.truncate(MAX_RESULTS);
    *results = all;
}

/// The results for `query`, how many matched, and the refusal.
fn search(app: &mut GlyphCraftApp, purpose: Purpose, query: &str) -> (Vec<Found>, usize, Option<String>) {
    if let Some(prefix) = purpose.prefix() {
        let Ok(font) = app.session.font() else { return (Vec::new(), 0, Some("no document is open".into())) };
        let terms: Vec<String> = query.split_whitespace().map(str::to_lowercase).collect();
        let mut found = Vec::new();
        let mut total = 0usize;
        for glyph in font.glyphs.iter() {
            let name = glyph.name.as_str();
            if !name.starts_with(prefix) || name.len() <= prefix.len() {
                continue;
            }
            let lower = name.to_lowercase();
            if !terms.iter().all(|t| lower.contains(t.as_str())) {
                continue;
            }
            total += 1;
            if found.len() < MAX_RESULTS {
                found.push(Found { name: name.to_string(), unicode: String::new() });
            }
        }
        return (found, total, None);
    }
    if query.trim().is_empty() {
        let Ok(font) = app.session.font() else { return (Vec::new(), 0, Some("no document is open".into())) };
        let (found, total) = super::find_glyphs::every_glyph(font);
        return (found.into_iter().map(|f| Found { name: f.name, unicode: f.unicode }).collect(), total, None);
    }
    match app.session.query("glyph.search", &json!({ "query": query, "mode": "all", "limit": MAX_RESULTS })) {
        Ok(v) => {
            let found: Vec<Found> = v
                .get("results")
                .and_then(Value::as_array)
                .map(|list| {
                    list.iter()
                        .take(MAX_RESULTS)
                        .filter_map(|r| {
                            let name = r.get("name").and_then(Value::as_str)?.to_string();
                            let unicode = r.pointer("/unicodes/0").and_then(Value::as_str).unwrap_or_default().to_string();
                            Some(Found { name, unicode })
                        })
                        .collect()
                })
                .unwrap_or_default();
            let total = v.get("total").and_then(Value::as_u64).and_then(|n| usize::try_from(n).ok()).unwrap_or(found.len());
            (found, total, None)
        }
        Err(e) => (Vec::new(), 0, Some(e.to_string())),
    }
}

/// The targets of `purpose` from `p`, else from the canvas selection.
fn targets(app: &GlyphCraftApp, p: &Value, purpose: Purpose) -> Result<Map<String, Value>, String> {
    let font = app.session.font().map_err(|e| e.to_string())?;
    // The glyph behind Font View is not being edited.
    let edit_view = !app.font_view_shows();
    let shown = if edit_view { scene(font, app.session.glyph_data().ok().as_deref(), &app.view, app.view.selected().focus.as_ref()) } else { None };
    let glyph = match string(p, "glyph")? {
        Some(g) => g.to_string(),
        None => shown.as_ref().map(|s| s.glyph.clone()).ok_or("no glyph is being edited: give `glyph`")?,
    };
    let g = font.glyph(&glyph).ok_or_else(|| format!("no glyph is named `{}`", quoted(&glyph)))?;
    let edited = shown.as_ref().filter(|s| s.glyph == glyph).and_then(|s| g.layers.iter().find(|l| l.id == s.layer_id));
    let layer = match string(p, "layer")? {
        Some(id) => g.layers.iter().find(|l| l.id == id).ok_or_else(|| format!("glyph `{glyph}` has no layer `{}`", quoted(id)))?,
        None => match edited {
            Some(l) => l,
            None => shown_layer(font, app.view.tab(), g).ok_or_else(|| format!("glyph `{glyph}` has no master layer"))?,
        },
    };
    let mut m = Map::new();
    m.insert("glyph".into(), json!(glyph));
    m.insert("layer".into(), json!(layer.id));
    // On an intermediate layer or an alternate it goes on to those that blend with it (`shell::every_master`).
    let on_its_own = if app.places.is_some() { !layer.is_source_layer() } else { !layer.is_master_layer() };
    if on_its_own || p.as_object().is_some_and(crate::shell::every_weight::stays) {
        m.insert("matchLayers".into(), Value::Bool(false));
    }
    // The selection belongs to the layer the canvas shows.
    let selection = edited.filter(|l| l.id == layer.id).map(|_| &app.view.selected().selection);
    let points: Vec<(usize, usize)> = selection.map(|s| s.points.iter().copied().collect()).unwrap_or_default();
    let list = |key: &str| -> Result<Option<Value>, String> {
        match p.get(key).filter(|v| !v.is_null()) {
            None => Ok(None),
            Some(Value::Array(a)) if a.len() <= MAX_TARGET_ITEMS => Ok(Some(Value::Array(a.clone()))),
            Some(_) => Err(format!("`{key}` must be a list of at most {MAX_TARGET_ITEMS} entries")),
        }
    };
    let need = |found: Value, what: &str| if found.as_array().is_some_and(|a| !a.is_empty()) { Ok(found) } else { Err(what.to_string()) };
    match purpose {
        Purpose::AddComponent | Purpose::AddComponentAllMasters => {}
        Purpose::BaseGlyph => {
            let of_value = |v: &Value| v.as_u64().and_then(|i| usize::try_from(i).ok()).ok_or("a component must be an index");
            let picked: Vec<usize> = match (list("components")?, p.get("component").filter(|v| !v.is_null())) {
                (Some(_), Some(_)) => return Err("give `component` or `components`, not both".into()),
                (Some(given), None) => given.as_array().into_iter().flatten().map(of_value).collect::<Result<_, _>>()?,
                (None, Some(v)) => vec![of_value(v)?],
                (None, None) => selection.map(|s| selected_components(layer, s)).unwrap_or_default(),
            };
            if picked.is_empty() {
                return Err("select a component, or give `component` or `components`".into());
            }
            if let Some(i) = picked.iter().find(|&&i| !matches!(layer.shapes.get(i), Some(glyphcraft_engine::model::Shape::Component(_)))) {
                return Err(format!("shape {i} is not a component of the layer"));
            }
            m.insert("components".into(), json!(picked));
        }
        Purpose::AddCorner => {
            let (given, extra) = (list("points")?, list("extraNodes")?);
            let (nodes, extra) = if given.is_some() || extra.is_some() {
                (given, extra)
            } else {
                let extra = match (shown.as_ref(), selection) {
                    (Some(scene), Some(sel)) => selected_extra_nodes(scene, sel),
                    _ => Vec::new(),
                };
                (Some(Value::Array(points.iter().map(|&(a, b)| json!([a, b])).collect())), Some(json!(extra)))
            };
            let filled = |v: Option<Value>| v.filter(|v| v.as_array().is_some_and(|a| !a.is_empty()));
            let (nodes, extra) = (filled(nodes), filled(extra));
            if nodes.is_none() && extra.is_none() {
                return Err("select the nodes to attach it to, or give `points` or `extraNodes`".into());
            }
            for (key, v) in [("points", nodes), ("extraNodes", extra)] {
                if let Some(v) = v {
                    m.insert(key.into(), v);
                }
            }
            m.insert("mirrored".into(), json!("auto"));
        }
        Purpose::AddCap => {
            let given = list("points")?;
            let found = given.unwrap_or_else(|| Value::Array(points.iter().map(|&(a, b)| json!([a, b])).collect()));
            m.insert("points".into(), need(found, "select the nodes to attach it to, or give `points`")?);
        }
        Purpose::CornerGlyph => {
            let found = list("corners")?.unwrap_or_else(|| json!(corners_on_nodes(layer, &points)));
            m.insert("corners".into(), need(found, "select a node that holds a corner component, or give `corners`")?);
        }
        Purpose::CapGlyph => {
            let mut on: Vec<usize> = selected_kind(layer, selection, attach::is_cap);
            on.extend(caps_on_nodes(layer, &points).into_iter().map(|(i, _)| i));
            on.sort_unstable();
            on.dedup();
            let found = list("caps")?.unwrap_or_else(|| json!(on));
            m.insert("caps".into(), need(found, "select a cap component or one of its nodes, or give `caps`")?);
        }
        Purpose::AddSegment | Purpose::AddBrush => {
            let segments = match list("segments")? {
                Some(given) => given,
                None => {
                    let found = match (shown.as_ref(), selection) {
                        (Some(scene), Some(sel)) => selected_segments(scene, sel),
                        _ => Vec::new(),
                    };
                    Value::Array(found.iter().map(|&(a, b)| json!([a, b])).collect())
                }
            };
            let has_segments = segments.as_array().is_some_and(|a| !a.is_empty());
            if purpose == Purpose::AddSegment {
                m.insert("segments".into(), need(segments, "select the segments to attach it to, or give `segments`")?);
            } else if has_segments {
                m.insert("segments".into(), segments);
            } else {
                let given = list("points")?;
                let found = given.unwrap_or_else(|| Value::Array(points.iter().map(|&(a, b)| json!([a, b])).collect()));
                m.insert("points".into(), need(found, "select the segments or their end nodes to attach it to, or give `segments` or `points`")?);
            }
        }
        Purpose::SegmentGlyph | Purpose::BrushGlyph => {
            let brush = purpose == Purpose::BrushGlyph;
            let (key, what) = if brush { ("brushes", "a brush") } else { ("segmentComponents", "a segment component") };
            let mut on: Vec<usize> = selected_kind(layer, selection, |h| if brush { attach::is_brush(h) } else { attach::is_segment(h) });
            on.extend(segments_on_nodes(layer, &points, brush).into_iter().map(|(i, _)| i));
            on.sort_unstable();
            on.dedup();
            let found = list(key)?.unwrap_or_else(|| json!(on));
            m.insert(key.into(), need(found, &format!("select {what} or the node that ends its segment, or give `{key}`"))?);
        }
    }
    Ok(m)
}

/// A picker opened for `purpose` with the parameters `p`: on every glyph of Font View's selection or of the text
/// selection when it adds components and `p` names no glyph, else on one ([`targets`]).
fn open(app: &GlyphCraftApp, p: &Value, purpose: Purpose) -> Result<PickerState, String> {
    let adds = matches!(purpose, Purpose::AddComponent | Purpose::AddComponentAllMasters);
    let names_glyph = ["glyph", "layer"].iter().any(|k| p.get(*k).is_some_and(|v| !v.is_null()));
    if adds && !names_glyph {
        let font = app.session.font().map_err(|e| e.to_string())?;
        let groups = crate::app::targets::once_each(app, purpose.command(), crate::app::targets::chosen_glyphs(font, &app.view));
        if app.font_view_shows() && groups.is_empty() {
            return Err(crate::app::select_glyph_first(purpose.command()));
        }
        if !groups.is_empty() {
            let batch = crate::app::targets::on_glyphs(CommandRef::new(purpose.command()), font, &groups);
            let each = crate::app::targets::target_sets(&batch, purpose.command());
            return Ok(PickerState { purpose, each, ..PickerState::default() });
        }
    }
    let targets = targets(app, p, purpose)?;
    // The selection of a background that is being edited is no part of the foreground.
    let elsewhere = app.view.edits_background() && !has_targets(p);
    let from = if elsewhere || for_one_master(app, p, &targets) { None } else { replaced(app, purpose, &targets) };
    Ok(PickerState { purpose, targets, from, ..PickerState::default() })
}

/// Whether `p` keep the pick to one master: on a drawing that is no master's they only say that it stays there.
fn for_one_master(app: &GlyphCraftApp, p: &Value, targets: &Map<String, Value>) -> bool {
    let text = |key: &str| targets.get(key).and_then(Value::as_str);
    let glyph = app.session.font().ok().zip(text("glyph")).and_then(|(font, name)| font.glyph(name));
    let layer = glyph.and_then(|g| g.layers.iter().find(|l| Some(l.id.as_str()) == text("layer")));
    p.as_object().is_some_and(crate::shell::every_weight::stays) && layer.is_some_and(|l| l.is_master_layer())
}

/// The glyph all the parts in `targets` draw with, where Batch Edit can replace it.
fn replaced(app: &GlyphCraftApp, purpose: Purpose, targets: &Map<String, Value>) -> Option<String> {
    app.places.as_ref()?;
    let index = |v: &Value| v.as_u64().and_then(|i| usize::try_from(i).ok());
    let at: Vec<usize> = targets.get(purpose.replaces()?)?.as_array()?.iter().map(index).collect::<Option<_>>()?;
    let (components, hints): (&[usize], &[usize]) = if purpose == Purpose::BaseGlyph { (&at, &[]) } else { (&[], &at) };
    let font = app.session.font().ok()?;
    let (glyph, layer) = (targets.get("glyph")?.as_str()?, targets.get("layer")?.as_str()?);
    let part = doors::Part::at(font, glyph, layer, components, hints).ok()?;
    font.glyph(part.name()?).map(|g| g.name.to_string())
}

/// The selected hints of `layer` that `is` accepts, in selection order.
fn selected_kind(
    layer: &glyphcraft_engine::model::Layer,
    selection: Option<&glyphcraft_tools::Selection>,
    is: impl Fn(&glyphcraft_engine::model::Hint) -> bool,
) -> Vec<usize> {
    selection.map(|s| s.hints.iter().copied().filter(|&i| layer.info.hints.get(i).is_some_and(&is)).collect()).unwrap_or_default()
}

fn purpose_arg(p: &Value) -> Result<Option<Purpose>, String> {
    match string(p, "purpose")? {
        None => Ok(None),
        Some(name) => Purpose::ALL.iter().find(|(n, _)| *n == name).map(|(_, v)| Some(*v)).ok_or_else(|| {
            let names: Vec<&str> = Purpose::ALL.iter().map(|(n, _)| *n).collect();
            format!("`purpose` must be one of {}, got \"{}\"", names.join(", "), quoted(name))
        }),
    }
}

fn has_targets(p: &Value) -> bool {
    ["glyph", "layer", "component", "components", "points", "extraNodes", "segments", "corners", "caps", "segmentComponents", "brushes"]
        .iter()
        .any(|k| p.get(*k).is_some_and(|v| !v.is_null()))
}

fn run(app: &mut GlyphCraftApp, command: &CommandRef) -> Result<(), String> {
    if command.id != COMMAND {
        return Err(format!("no picker command `{}`", command.id));
    }
    let p = &command.params;
    if flag(p, "open")? == Some(false) {
        app.view.components.picker = None;
        return Ok(());
    }
    let given = purpose_arg(p)?;
    let current = app.view.components.picker.clone();
    // An open picker keeps its purpose and targets unless others are asked for. Everything is checked on a copy.
    let mut next = match current {
        Some(st) if given.is_none_or(|g| g == st.purpose) && !has_targets(p) => st,
        _ => {
            let purpose = given.unwrap_or_default();
            open(app, p, purpose)?
        }
    };
    if let Some(q) = string(p, "query")? {
        if q.chars().count() > MAX_QUERY_CHARS {
            return Err(format!("`query` holds at most {MAX_QUERY_CHARS} characters"));
        }
        next.query = q.to_string();
    }
    if let Some(title) = super::form::given_title(p) {
        next.title = Some(title);
    }
    refresh(app, &mut next);
    if let Some(e) = &next.error {
        return Err(e.clone());
    }
    if let Some(name) = string(p, "select")? {
        if !next.results.iter().any(|r| r.name == name) {
            return Err(format!("`{}` is not among the results", quoted(name)));
        }
        next.selected = Some(name.to_string());
    }
    if flag(p, "new")? == Some(true) {
        return make(app, &next);
    }
    let everywhere = flag(p, "everywhere")? == Some(true);
    if everywhere || flag(p, "pick")? == Some(true) {
        let command = if everywhere { next.everywhere(app)? } else { next.pick()? };
        app.sent.push(command);
        app.view.components.picker = None;
        return Ok(());
    }
    app.view.components.picker = Some(next);
    Ok(())
}

/// Makes a glyph of the kind the picker lists, opens it and closes the picker. What was searched for is its name.
fn make(app: &mut GlyphCraftApp, st: &PickerState) -> Result<(), String> {
    let prefix = st.purpose.prefix().ok_or("`new` needs a purpose for corners, caps, segments or brushes")?;
    let query = st.query.trim();
    let typed = query.strip_prefix(prefix).unwrap_or(query).chars().filter(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_'));
    let typed: String = typed.collect();
    let base = format!("{prefix}{}", if typed.is_empty() { "new" } else { typed.as_str() });
    let font = app.session.font().map_err(|e| e.to_string())?;
    let numbered = (1..=font.glyphs.len()).map(|n| format!("{base}.{n:03}"));
    let free = std::iter::once(base.clone()).chain(numbered).find(|name| font.glyph(name).is_none());
    let name = free.ok_or("no name is free")?;
    app.run_now(Msg::run("glyph.newGlyph", json!({ "name": name })), false)?;
    app.tab(TabAct::Glyph(name));
    app.view.components.picker = None;
    Ok(())
}

/// A command fired from a menu without the glyph to add opens the picker instead of running.
pub fn fired(app: &mut GlyphCraftApp, id: &str, params: &Value) -> bool {
    let purpose = match id {
        "glyph.addComponent" => Purpose::AddComponent,
        "glyph.addComponentAllMasters" => Purpose::AddComponentAllMasters,
        "cornerComponent.add" => Purpose::AddCorner,
        "capComponent.add" => Purpose::AddCap,
        "segmentComponent.add" => Purpose::AddSegment,
        "brush.add" => Purpose::AddBrush,
        _ => return false,
    };
    if params.get(purpose.key()).is_some_and(|v| !v.is_null()) {
        return false;
    }
    match open(app, params, purpose) {
        Ok(mut st) => {
            refresh(app, &mut st);
            app.view.components.picker = Some(st);
            super::fonts::asked(app, COMMAND);
        }
        Err(e) => app.status = e,
    }
    true
}

/// What the person did in the picker this pass.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Intent {
    query: Option<String>,
    highlight: Option<String>,
    /// New was pressed.
    new: bool,
    /// All Glyphs… was pressed.
    everywhere: bool,
    /// The rows in sight that have no picture yet.
    wanted: Vec<String>,
}

/// What a row shows of its glyph.
#[derive(Clone, Debug, Default, PartialEq)]
enum Picture {
    /// Its drawing at the weight one holds: the width and the closed contours, in font units.
    Drawn(f32, Arc<Vec<Vec<[f32; 2]>>>),
    /// It is not drawn: the sign the window's own font has for it, pale, and how high the font's letters of its kind are,
    /// in font units.
    Sign(String, f32),
    /// Neither: its name alone stands for it.
    #[default]
    Nothing,
}

impl Picture {
    fn of(app: &GlyphCraftApp, font: &Font, master: &str, name: &str) -> Picture {
        let Some(glyph) = font.glyph(name) else { return Picture::Nothing };
        let outline = shown_outline(font, glyph, master).unwrap_or_default();
        if !outline.elements().is_empty() {
            let width = glyph.layer(master).map_or(0.0, |l| l.width) as f32;
            return Picture::Drawn(width, Arc::new(font_view::flatten(&outline)));
        }
        let doc = app.places.as_ref().and_then(|places| places.doc.as_ref());
        let Some(sign) = doc.and_then(|doc| cell::sign(doc, name)) else { return Picture::Nothing };
        let (kind, or) = if cell::is_small(&sign) { (metric::X_HEIGHT, 0.5) } else { (metric::CAP_HEIGHT, 0.7) };
        let or = or * f64::from(font.units_per_em.max(1));
        let high = Some(font.master(master).map_or(or, |m| font.metric_pos(m, kind, or))).filter(|high| *high > 0.0);
        Picture::Sign(sign, high.unwrap_or(or) as f32)
    }

    fn paint(self, cx: &ContentPainterCx<'_>, rect: Rect, (ascender, descender): (f32, f32)) {
        match self {
            Picture::Drawn(width, contours) => {
                let art = CellArt { width, contours: contours.to_vec(), color: None };
                cells::paint(cx, rect, &art, ascender, descender);
            }
            Picture::Sign(sign, high) => {
                let Some((scale, origin)) = cells::stand(0.0, ascender, descender, rect) else { return };
                let (foot, size) = (pos2(rect.center().x, origin.y), cell::size_of_high(&sign, high * scale));
                cell::put_sign(&cx.painter, &sign, foot, size, rect.width(), cx.ink().gamma_multiply(PALE));
            }
            Picture::Nothing => {}
        }
    }
}

/// The pictures of the rows seen so far, and what they were made from.
#[derive(Default)]
struct Pictures {
    of: Option<(Stamp, Option<String>)>,
    /// The ascender and the descender every picture is drawn between.
    frame: (f32, f32),
    made: HashMap<String, Picture>,
}

impl Pictures {
    /// Makes the pictures of `wanted`, all anew once the font or the weight changed. Whether there is a new one.
    fn make(&mut self, app: &GlyphCraftApp, wanted: Vec<String>) -> bool {
        let Ok(font) = app.session.font() else { return false };
        let master = crate::shell::tabs::master_of(app, font);
        let of = Some((Stamp::of(&app.session, 0), master.clone()));
        let stale = self.of != of && !self.made.is_empty();
        if self.of != of {
            self.made.clear();
            self.of = of;
        }
        let Some(master) = master else { return stale };
        self.frame = font_view::frame(font, &master);
        let new = !wanted.is_empty();
        for name in wanted {
            let picture = Picture::of(app, font, &master, &name);
            self.made.insert(name, picture);
        }
        new || stale
    }
}

/// The picker on the window's dialog host: shows the app's state and hands back what was typed and highlighted.
pub(super) struct GlyphPicker {
    id: DialogId,
    shown: PickerState,
    intent: Intent,
    pictures: Pictures,
    open: bool,
}

impl StackDialog for GlyphPicker {
    /// What the person did in the pass that picked.
    type Result = Intent;

    fn id(&self) -> DialogId {
        self.id
    }

    fn show(&mut self, ui: &mut Ui, _: &DialogStack) -> Option<DialogResult<Self::Result>> {
        if !self.open {
            return Some(DialogResult::Cancel);
        }
        let words = Env::of(ui).words::<GlyphPickerWords>();
        let own = match self.shown.purpose {
            Purpose::AddComponent => words.component.clone(),
            Purpose::AddComponentAllMasters => words.component_all.clone(),
            Purpose::BaseGlyph => words.base.clone(),
            Purpose::AddCorner | Purpose::CornerGlyph => words.corner.clone(),
            Purpose::AddCap | Purpose::CapGlyph => words.cap.clone(),
            Purpose::AddSegment | Purpose::SegmentGlyph => words.segment.clone(),
            Purpose::AddBrush | Purpose::BrushGlyph => words.brush.clone(),
        };
        let t = Tongue::of(ui);
        let title = self.shown.title.as_ref().map_or(own, |title| Label::from(t.name(title).into_owned()));
        let title = match &self.shown.only {
            Some(master) => Label::from(crate::shell::every_master::only_in_drawn(&t, title.as_str(), master)),
            None => title,
        };
        let GlyphPicker { shown, intent, open, pictures, .. } = self;
        let positions: Vec<usize> = (0..shown.results.len()).collect();
        let lead = shown.selected.as_ref().and_then(|s| shown.results.iter().position(|r| &r.name == s));
        let mut selection = lead.map_or_else(Selection::default, Selection::single);
        let fits = |from: &str| shown.selected.as_deref().is_some_and(|part| replaces(part, from));
        let everywhere = shown.replaced().map(|from| FooterButton::new(words.all_glyphs.clone(), DialogRole::Alternative).enabled(fits(from)));
        let ok = if everywhere.is_some() { words.this_glyph.clone() } else { words.choose.clone() };
        let out = FormDialog::new(title, Bind::bound(&mut selection))
            .shaped(windows::form(ui, "glyphPicker"))
            .opened(Bind::bound(open))
            .ok_label(ok)
            .extra_buttons(everywhere)
            .show(ui, |ui, _, selection| {
                let typed = TextField::search(words.search.clone(), Bind::given(shown.query.clone())).show(ui);
                if let Some(q) = typed.events.value().filter(|q| **q != shown.query) {
                    intent.query = Some(q.chars().take(MAX_QUERY_CHARS).collect());
                }
                if let Some(e) = &shown.error {
                    Text::new(plain_text::refusal(&t, e, None)).show(ui);
                } else if shown.results.is_empty() {
                    Text::new(words.nothing.clone()).shade(Shade::Muted).show(ui);
                } else {
                    let columns = vec![
                        ColumnSpec::new(ColumnKey::new("name"), words.name.clone(), ColumnWidth::Content),
                        ColumnSpec::new(ColumnKey::new("unicode"), words.unicode.clone(), ColumnWidth::Content),
                    ];
                    let list = &shown.results;
                    let source = keyed(&positions, |at| *at).with_text(|at| Cow::Owned(list.get(*at).map_or_else(String::new, |r| r.name.clone())));
                    let _ = Table::<usize>::new(words.results.clone(), columns)
                        .select(SelectMode::Single)
                        .selection(Bind::bound(selection))
                        .max_rows(LIST_ROWS)
                        .show_items(ui, &source, &mut |at, icx| {
                            let Some(found) = list.get(*at) else { return ListRow::new("") };
                            let picture = pictures.made.get(&found.name).cloned();
                            if picture.is_none() {
                                intent.wanted.push(found.name.clone());
                            }
                            let frame = pictures.frame;
                            ListRow::new(found.name.clone())
                                .cells(icx.cells())
                                .cell(ColumnKey::new("unicode"), found.unicode.clone())
                                .thumb(ThumbSize::Small, move |cx, rect| picture.unwrap_or_default().paint(cx, rect, frame))
                        });
                }
                if let Some(prefix) = shown.purpose.prefix() {
                    let new = Button::new(words.new.clone())
                        .tooltip(Label::from(words.new_tip.fill(&[("prefix", prefix)])))
                        .id_salt("glyphcraftGlyphPicker.new");
                    intent.new |= new.show(ui).clicked();
                }
                !selection.items.is_empty()
            });
        let picked = |s: &Selection<usize>| s.items.first().and_then(|at| shown.results.get(*at)).map(|r| r.name.clone());
        if let Some(name) = picked(&selection).filter(|n| Some(n) != shown.selected.as_ref()) {
            intent.highlight = Some(name);
        }
        match (out.accepted, out.closed) {
            (Some(accepted), _) => {
                // Text typed in the pass of Return has results of its own, whose first is the one that is meant.
                intent.highlight = if intent.query.is_some() { None } else { picked(&accepted).or_else(|| shown.selected.clone()) };
                intent.everywhere = out.picked == Some(ALL_GLYPHS);
                Some(DialogResult::Ok(std::mem::take(intent)))
            }
            (None, Some(_)) => Some(DialogResult::Cancel),
            (None, None) => None,
        }
    }
}

/// Opens the picker while the app asks for it, hands typing and highlighting to the app's state, and runs the pick.
pub fn run_dialog(host: &mut DialogHost, app: &mut GlyphCraftApp) {
    let answer = host.take::<GlyphPicker>();
    let Some(mut st) = app.view.components.picker.clone() else {
        // Closed by its command: the dialog closes on its next pass.
        if let Some(picker) = host.get_mut::<GlyphPicker>() {
            picker.open = false;
        }
        return;
    };
    match answer {
        Some(DialogResult::Ok(intent)) => {
            let everywhere = intent.everywhere;
            follow(app, &mut st, intent);
            if st.selected.is_none() {
                // Nothing matches what was typed: the picker comes back with it.
                app.view.components.picker = Some(st);
                app.view_changed();
                return;
            }
            match if everywhere { st.everywhere(app) } else { st.pick() } {
                Ok(msg) => app.sent.push(msg),
                Err(e) => app.status = e,
            }
            app.view.components.picker = None;
            return;
        }
        Some(_) => {
            app.view.components.picker = None;
            return;
        }
        None => {}
    }
    let intent = host.get_mut::<GlyphPicker>().map(|picker| {
        let mut intent = std::mem::take(&mut picker.intent);
        if picker.pictures.make(app, std::mem::take(&mut intent.wanted))
            && let Some(ctx) = &app.window
        {
            ctx.request_repaint();
        }
        intent
    });
    let shown = intent.is_some();
    let intent = intent.unwrap_or_default();
    let new = intent.new;
    follow(app, &mut st, intent);
    if new {
        if let Err(e) = super::fonts::act(app).and_then(|()| make(app, &st)) {
            app.status = e;
        }
        app.view_changed();
        return;
    }
    if shown {
        if let Some(picker) = host.get_mut::<GlyphPicker>() {
            picker.shown = st.clone();
        }
    } else {
        host.open(GlyphPicker {
            id: dialog_id("component.glyphPicker"),
            shown: st.clone(),
            intent: Intent::default(),
            pictures: Pictures::default(),
            open: true,
        });
    }
    if app.view.components.picker.as_ref() != Some(&st) {
        app.view.components.picker = Some(st);
        app.view_changed();
    }
}

/// The state after what the person did: the search of the query typed, and the result highlighted in it.
fn follow(app: &mut GlyphCraftApp, st: &mut PickerState, intent: Intent) {
    if let Some(q) = intent.query {
        st.query = q;
    }
    refresh(app, st);
    if let Some(h) = intent.highlight.filter(|h| st.results.iter().any(|r| &r.name == h)) {
        st.selected = Some(h);
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use craft::host::Host;
    use craft::ui::runtime::commands::CommandRef;
    use glyphcraft_engine::Session;
    use glyphcraft_window::tabs::TabAct;
    use serde_json::json;

    use crate::app::{APP, GlyphCraftApp, Msg};
    use crate::testing::TestApp;

    /// Return right after the last letter takes what that text finds, not the row that was lit for the text before.
    #[test]
    fn a_quick_return_takes_the_result_of_what_was_typed() {
        use egui::{Event, Key, Modifiers};

        let mut session = crate::places::testing::font();
        for name in ["ab", "abc"] {
            session.execute("glyph.newGlyph", &json!({ "name": name })).expect("a new glyph");
        }
        let mut t = TestApp::with(session);
        let params = json!({"purpose": "addComponent", "glyph": "n", "query": "ab"});
        t.ok("engine.execute", json!({"command": super::COMMAND, "params": params}));
        t.frames(4);
        assert_eq!(t.app.view.components.picker.as_ref().and_then(|p| p.selected.clone()).as_deref(), Some("ab"));
        let field = crate::places::testing::element(&mut t, "Search");
        t.ok("ui.click", json!({ "element": field }));
        t.frames(3);
        let key = |key| Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::NONE };
        t.frame_with(vec![key(Key::End)]);
        t.frame_with(vec![Event::Text("c".into()), key(Key::Enter)]);
        t.frames(4);
        let font = t.app.session.font().expect("a font");
        let layer = font.glyph("n").and_then(|g| g.layers.first()).expect("a layer");
        let parts =
            layer.shapes.iter().filter_map(|s| if let glyphcraft_engine::model::Shape::Component(c) = s { Some(c.glyph.as_str()) } else { None });
        assert_eq!(parts.collect::<Vec<_>>(), ["abc"]);
    }

    /// A drawn glyph shows its drawing, an empty one the sign of its character, and one without a character nothing.
    #[test]
    fn every_row_has_the_picture_its_glyph_allows() {
        use super::Picture;

        let mut t = crate::places::testing::window();
        // A new font has the letter e, with nothing drawn in it.
        t.ok("engine.execute", json!({"command": "glyph.newGlyph", "params": {"name": "empty.part"}}));
        t.frames(3);
        let font = t.app.session.font().expect("a font");
        let master = &font.masters[1].id;
        let picture = |name: &str| Picture::of(&t.app, font, master, name);
        let width = font.glyph("n").and_then(|g| g.layer(master)).map(|l| l.width as f32);
        assert!(matches!(picture("n"), Picture::Drawn(w, contours) if Some(w) == width && contours.len() == 1));
        assert!(matches!(picture("e"), Picture::Sign(sign, high) if sign == "e" && high > 0.0));
        assert_eq!(picture("empty.part"), Picture::Nothing);
    }

    /// The picker searches as the query changes and a pick posts the purpose's command with the highlighted glyph.
    #[test]
    fn a_pick_adds_the_highlighted_component() {
        let mut app = GlyphCraftApp::with_edit_tab(Session::with_document(), Arc::new(Host::builder(APP).build()));
        for name in ["acutecomb", "Aacute"] {
            app.run_now(Msg::run("glyph.newGlyph", json!({ "name": name })), false).expect("a new glyph");
        }
        app.tab(TabAct::Glyph("Aacute".into()));
        let open = CommandRef::with_params(super::COMMAND, json!({"purpose": "addComponent", "query": "acute"}));
        app.apply_msg(Msg::Shell(open)).expect("the picker opens");
        let st = app.view.components.picker.clone().expect("an open picker");
        assert!(st.results.iter().any(|r| r.name == "acutecomb"), "{:?}", st.results);
        let pick = CommandRef::with_params(super::COMMAND, json!({"select": "acutecomb", "pick": true}));
        app.apply_msg(Msg::Shell(pick)).expect("the pick");
        assert!(app.view.components.picker.is_none());
        let layer = st.targets.get("layer").cloned().unwrap_or_default();
        assert_eq!(app.sent, vec![Msg::run("glyph.addComponent", json!({"glyph": "Aacute", "layer": layer, "component": "acutecomb"}))]);
    }

    /// New makes a glyph of the kind the picker lists and opens it, also where the name is taken.
    #[test]
    fn new_makes_a_glyph_of_the_kind_and_opens_it() {
        let mut app = GlyphCraftApp::with_edit_tab(Session::with_document(), Arc::new(Host::builder(APP).build()));
        // A new font has the letter n.
        for (query, name) in [("", "_corner.new"), ("serif", "_corner.serif"), ("_corner.serif", "_corner.serif.001")] {
            app.tab(TabAct::Glyph("n".into()));
            let open = json!({"purpose": "cornerGlyph", "glyph": "n", "corners": [0], "query": query, "new": true});
            app.apply_msg(Msg::Shell(CommandRef::with_params(super::COMMAND, open))).expect("a new corner");
            assert_eq!(app.view.tab().glyph.as_deref(), Some(name));
            assert!(app.session.font().expect("a font").glyph(name).is_some() && app.view.components.picker.is_none());
        }
    }
}
