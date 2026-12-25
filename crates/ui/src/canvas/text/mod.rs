//! Text in the edit view: a line of glyphs around the edited glyph, and text mode, in which the Text tool types it.
//!
//! The edit view's text is that of the live tab ([`Tab::text`]), and how it is set is view state ([`EditText`] in
//! `ViewState::text`); the engine's text commands change both ([`commands`]) and never make an undo step. The edited glyph is
//! the text's current glyph (the glyph after the cursor): a text command that moves the cursor also makes that glyph the shown one
//! ([`Tab::glyph`]), and with it the edited item's own layer, when it has one, is the active layer ([`Tab::shown_layer`]). While
//! another glyph is shown (picked in Font View, say), the text stays as it was and the canvas shows that glyph alone.
//!
//! | Module | Holds |
//! |---|---|
//! | [`commands`] | the window's side of the engine's text commands (`editView.*`, `kerning.setMode`), `kerning.showPairInEditView`, `view.showGroupMembers`, the measurement line |
//! | [`tool`] | the Text tool: the canvas's active tool in text mode, which takes the whole plain keyboard |
//! | [`input`] | the Text tool's clicks, drags and keys, run in `drain` |
//! | [`paint`] | the text's paint layers: kerned gaps, selection, the other glyphs, group members, the cursor, the measurement line |
//! | [`tokens`] | their colours and sizes |
//! | [`features`] | the preview features the text is shaped with (`editView.toggleFeature` and its kin) |
//! | [`edit`] | Edit › Copy, Cut, Paste and Delete in text mode, on the text |
//!
//! Text mode and the Text tool go together: choosing the Text tool enters text mode, any other tool ends it. The
//! layout (`app::models::text`) is in text coordinates, the first line's baseline at y = 0; the canvas draws in the
//! edited glyph's font units, so the layout is shifted by the edited glyph's place in the text, and the canvas view
//! moves by the same amount when the edited glyph changes ([`after_project`]), so the text stays still on screen.

pub mod commands;
pub mod edit;
pub mod features;
pub mod input;
pub mod paint;
pub mod tokens;
pub mod tool;

use glyphcraft_engine::model::{Font, Master};
use glyphcraft_textlayout::{Direction, Item, KerningMode, Text};
use glyphcraft_window::tabs::{Tab, TabAct};
use serde_json::{Map, Value, json};

use crate::app::{GlyphCraftApp, ViewState};
use crate::shell::masters;

/// The id of the Text tool (`glyphcraft_tools::TOOLS`), which stands for text mode.
pub const TEXT_TOOL: &str = "text";

pub use glyphcraft_engine::text_session::WritingDirection;

/// How the edit view sets the text of the live tab, and what is open beside it.
#[derive(Clone, Debug, PartialEq)]
pub struct EditText {
    pub direction: WritingDirection,
    pub kerning: KerningMode,
    /// View › Show More › Show Group Members.
    pub group_members: bool,
    /// View › Measure › Show Measurement Line, and the line's height above the baseline (`None`: half the x-height).
    pub measurement: bool,
    pub measurement_height: Option<f64>,
    /// Moves with every change to the live tab's text, its cursor or its layout options, and with every other live tab.
    pub revision: u64,
    /// The cursor index where a drag that selects text began.
    pub drag: Option<usize>,
    /// The preview features the text is shaped with.
    pub features: features::Features,
    /// Edit › Sample Text › Select Sample Text: the window and the string chosen last.
    pub samples: crate::dialogs::sample_strings::SampleStrings,
    /// Find Glyphs: the pop-up, its search and its selected results.
    pub find: crate::dialogs::find_glyphs::FindGlyphs,
    /// Text for the system clipboard and a paste waiting for the clipboard's text.
    pub clipboard: edit::TextClipboard,
    /// The Text tool is in the canvas's active-tool slot.
    slot: bool,
    /// Where the edited glyph sat in the text when the canvas last drew it.
    origin: Option<(String, [f64; 2])>,
    /// The revision the canvas last scrolled the cursor into view for.
    followed: u64,
    /// The whole text was replaced: the canvas fits it once it has drawn the new text.
    pub(super) fit_pending: bool,
}

impl Default for EditText {
    fn default() -> Self {
        EditText {
            direction: WritingDirection::Ltr,
            kerning: KerningMode::Kerning,
            group_members: false,
            measurement: false,
            measurement_height: None,
            revision: 0,
            drag: None,
            features: Default::default(),
            samples: Default::default(),
            find: Default::default(),
            clipboard: Default::default(),
            slot: false,
            origin: None,
            followed: 0,
            fit_pending: false,
        }
    }
}

impl EditText {
    /// Records a change.
    pub fn touch(&mut self) {
        self.revision = self.revision.wrapping_add(1);
    }
}

/// The part of [`EditText`] each Edit View tab keeps for itself (`shell::tabs`): the layout options and preview features of its
/// text, and where its edited glyph sat when the canvas last drew it.
#[derive(Clone, Debug, PartialEq)]
pub struct TabLook {
    direction: WritingDirection,
    kerning: KerningMode,
    features: features::Features,
    origin: Option<(String, [f64; 2])>,
}

impl Default for TabLook {
    fn default() -> Self {
        TabLook { direction: WritingDirection::Ltr, kerning: KerningMode::Kerning, features: Default::default(), origin: None }
    }
}

impl EditText {
    /// Takes the tab's part out, leaving a fresh one: the tab goes behind another.
    pub fn park(&mut self) -> TabLook {
        let parked =
            TabLook { direction: self.direction, kerning: self.kerning, features: std::mem::take(&mut self.features), origin: self.origin.take() };
        self.restore(TabLook::default());
        parked
    }

    /// Puts a tab's part back: the tab shows again.
    pub fn restore(&mut self, tab: TabLook) {
        self.direction = tab.direction;
        self.kerning = tab.kerning;
        self.features = tab.features;
        self.origin = tab.origin;
        self.drag = None;
        self.touch();
    }
}

/// A text of `items`, the cursor before the first.
pub fn text_of(items: Vec<Item>) -> Result<Text, String> {
    let mut text = Text::new();
    text.replace(0..0, items).map_err(|e| e.to_string())?;
    text.set_cursor(0);
    Ok(text)
}

/// The master item `index` of the tab's text shows its glyph in.
pub fn item_master<'f>(font: &'f Font, tab: &Tab, index: usize) -> Option<&'f Master> {
    let master = masters::current_master(font, tab)?;
    glyphcraft_textlayout::item_master(font, &master.id, &tab.text, Some(&tab.layers), index)
}

/// The master whose kerning the line shows between the items `first` and `second`, and the kerning keys and the Info box edit:
/// that of both items, else the tab's.
pub fn pair_master<'f>(font: &'f Font, tab: &Tab, first: usize, second: usize) -> Option<&'f Master> {
    let master = masters::current_master(font, tab)?;
    glyphcraft_textlayout::kerning_master(font, &master.id, &tab.text, Some(&tab.layers), first, second)
}

/// The glyphs the text selection shows, each once, in text order and at most `limit`; empty with only a cursor.
pub fn selected_glyphs(text: &Text, limit: usize) -> Vec<String> {
    let mut seen = std::collections::HashSet::new();
    let mut out = Vec::new();
    for i in text.selection() {
        if out.len() >= limit {
            break;
        }
        if let Some(name) = text.item_glyph(i)
            && seen.insert(name)
        {
            out.push(name.to_string());
        }
    }
    out
}

/// The glyphs an edit view shows: the text's (placeholders as the current glyph) when the text's current glyph is
/// `shown`, else `shown` alone.
pub fn shown_glyphs(text: &Text, shown: Option<&str>) -> Vec<String> {
    let current = text.current_glyph();
    let glyph = |item: &Item| match item {
        Item::Glyph { name, .. } => Some(name.to_string()),
        Item::Placeholder => current.map(str::to_string),
        Item::Missing(_) | Item::LineBreak => None,
    };
    let glyphs: Vec<String> = text.items().iter().filter_map(glyph).collect();
    if shown.is_some() && current == shown && glyphs.iter().any(|g| Some(g.as_str()) == shown) {
        return glyphs;
    }
    shown.map(str::to_string).into_iter().collect()
}

/// Whether the edit view is in text mode: the Text tool is the current tool.
pub fn text_mode(view: &ViewState) -> bool {
    view.tool == TEXT_TOOL
}

/// Whether the canvas shows the text around the edited glyph: the text's current glyph is the shown glyph.
pub fn shows_text(font: &Font, view: &ViewState) -> bool {
    view.tab().shows_text(font)
}

/// The display toggles the canvas paints with: text mode hides the edited glyph's nodes and anchors.
pub fn display(view: &ViewState) -> crate::canvas::Display {
    let mut display = view.display;
    if text_mode(view) {
        display.nodes = false;
        display.nodes_in_background = false;
        display.extra_nodes = false;
        display.path_direction = false;
        display.anchors = false;
    }
    display
}

/// Lays the text out in `direction`: a tab opened for a kerning pair takes the direction of the pair.
pub(crate) fn set_direction(app: &mut GlyphCraftApp, direction: Direction) {
    if let Some(writing) = WritingDirection::ALL.into_iter().find(|w| w.layout() == direction) {
        app.view.text.direction = writing;
        app.view.text.touch();
    }
}

/// The shown glyph as a text of its own, the cursor before it, while the edit view shows it alone: the text is empty, or its
/// current glyph is another.
pub(crate) fn shown_alone(app: &GlyphCraftApp) -> Option<Text> {
    let font = app.session.font().ok()?;
    let shown = crate::canvas::tools::edited_glyph(font, &app.view)?;
    if shows_text(font, &app.view) {
        return None;
    }
    let mut alone = Text::new();
    alone.replace(0..0, vec![commands::glyph_item(font, shown)]).ok()?;
    alone.set_cursor(0);
    Some(alone)
}

/// Makes the text show the shown glyph ([`shown_alone`]). Entering text mode does this.
pub fn hold_shown_glyph(app: &mut GlyphCraftApp) {
    let Some(alone) = shown_alone(app) else { return };
    app.tab(TabAct::Text { text: alone, goes: false });
}

/// After `drain`: puts the Text tool in the active-tool slot while text mode is on and the tool bridge back when it
/// ends; entering text mode makes the text hold the shown glyph.
pub fn sync(app: &mut GlyphCraftApp) {
    let on = text_mode(&app.view);
    if on == app.view.text.slot {
        return;
    }
    app.view.text.slot = on;
    if on {
        hold_shown_glyph(app);
        app.active_tool = Box::new(tool::TextTool::default());
    } else {
        app.active_tool = Box::new(crate::canvas::tools::bridge::ToolBridge::default());
    }
    app.view_changed();
}

/// After the projection: when the edited glyph moved to another place in the text, the canvas view moves with it,
/// so the text stays where it was on screen; then a replaced text is fitted and the cursor kept in view.
pub fn after_project(app: &mut GlyphCraftApp) {
    let model = &app.models.text;
    let now = model.edited_glyph.clone().filter(|_| model.shown).map(|g| (g, model.origin));
    let before = std::mem::replace(&mut app.view.text.origin, now.clone());
    if let (Some((_, [x0, y0])), Some((_, [x1, y1]))) = (before, now) {
        let (dx, dy) = (x0 - x1, y1 - y0);
        if (dx != 0.0 || dy != 0.0) && dx.is_finite() && dy.is_finite() {
            app.view.canvas.center.x += dx;
            app.view.canvas.center.y += dy;
        }
    }
    fit_text(app);
    keep_cursor_in_view(app);
}

/// After `editView.setText`: fits the new text in the canvas, when it holds several glyphs and the canvas has drawn.
fn fit_text(app: &mut GlyphCraftApp) {
    if !app.view.text.fit_pending || !app.view.canvas.rect.is_positive() {
        return;
    }
    app.view.text.fit_pending = false;
    let Some(glyph) = app.models.canvas.glyph.as_ref() else { return };
    if let Some(rect) = text_rect(&app.models.text, glyph.ascender, glyph.descender) {
        crate::shell::view::fit(&mut app.view.canvas, rect, glyph.ascender, app.models.canvas_tokens.fit_margin);
    }
}

/// In text mode, after the text or the cursor changed: scrolls the canvas sideways, when the cursor left it, so the
/// cursor is back inside, the fit margin from the edge. The zoom stays.
fn keep_cursor_in_view(app: &mut GlyphCraftApp) {
    let revision = app.view.text.revision;
    if app.view.text.followed == revision {
        return;
    }
    let model = &app.models.text;
    let view = &mut app.view.canvas;
    let (left, right) = (f64::from(view.rect.left()), f64::from(view.rect.right()));
    // A canvas not drawn yet has no rect: it fits its document the first time it draws.
    if !(left.is_finite() && right.is_finite() && right > left && view.zoom > 0.0) {
        return;
    }
    app.view.text.followed = revision;
    let Some([[x, _], _]) = model.cursor.filter(|_| model.text_mode && model.shown) else { return };
    let at = f64::from(view.to_screen(craft::behavior::kurbo::Point::new(x, 0.0)).x);
    let margin = (right - left) * app.models.canvas_tokens.fit_margin.clamp(0.0, 0.45);
    let shift = if at < left + margin {
        at - (left + margin)
    } else if at > right - margin {
        at - (right - margin)
    } else {
        0.0
    };
    if shift != 0.0 && shift.is_finite() {
        view.center.x += shift / view.zoom;
    }
}

/// The text around the edited glyph as a rect `[x, y, width, height]` in the edited glyph's font units: every
/// placed glyph's advance box from the descender to the ascender of its line. `None` while the text shows fewer
/// than two glyphs.
pub fn text_rect(model: &crate::app::models::text::TextModel, ascender: f64, descender: f64) -> Option<[f64; 4]> {
    let layout = model.layout.as_ref().filter(|_| model.shown)?;
    let placed: Vec<_> = layout.placed.iter().filter(|p| p.glyph.is_some()).collect();
    if placed.len() < 2 {
        return None;
    }
    let [ox, oy] = model.origin;
    let (mut x0, mut x1, mut y0, mut y1) = (f64::INFINITY, f64::NEG_INFINITY, f64::INFINITY, f64::NEG_INFINITY);
    for p in placed {
        x0 = x0.min(p.x.min(p.x + p.advance));
        x1 = x1.max(p.x.max(p.x + p.advance));
        y0 = y0.min(p.y + descender);
        y1 = y1.max(p.y + ascender);
    }
    let rect = [x0 - ox, y0 - oy, x1 - x0, y1 - y0];
    (rect.iter().all(|v| v.is_finite()) && rect[2] > 0.0 && rect[3] > 0.0).then_some(rect)
}

/// The edit view's text as agents read it (`ui.inspect` → `editText`).
pub fn reply(app: &GlyphCraftApp) -> Value {
    let (text, set) = (&app.view.tab().text, &app.view.text);
    let font = app.session.font().ok();
    let items: Vec<Value> = text
        .items()
        .iter()
        .map(|item| match item {
            Item::Glyph { name, .. } => json!(name.as_ref()),
            Item::Placeholder => json!({"placeholder": true}),
            Item::LineBreak => json!({"lineBreak": true}),
            Item::Missing(c) => json!({"missing": c.to_string()}),
        })
        .collect();
    let selection = text.selection();
    let layers: Vec<Option<&str>> = (0..text.len()).map(|i| text.layer(i)).collect();
    json!({
        "items": items,
        "layers": layers.iter().any(Option::is_some).then_some(layers),
        "text": font.map(|f| text.to_display_string(f)),
        "cursor": text.cursor(),
        "selection": [selection.start, selection.end],
        "current": text.current_glyph(),
        "textMode": text_mode(&app.view),
        "shown": font.is_some_and(|f| shows_text(f, &app.view)),
        "direction": set.direction.name(),
        "kerning": set.kerning.name(),
        "groupMembers": set.group_members,
        "measurementLine": set.measurement,
        "measurementLineHeight": set.measurement_height,
        "features": features::reply(&app.models.features),
        "metricsLabels": app.models.text.labels.len(),
        "sampleStrings": crate::dialogs::sample_strings::reply(app),
        "findGlyphs": crate::dialogs::find_glyphs::reply(app),
    })
}

/// `ui.inspect`'s `editText` key.
pub fn inspect(app: &GlyphCraftApp, state: &mut Map<String, Value>) {
    state.insert("editText".into(), reply(app));
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::indexing_slicing, clippy::panic)]
mod tests;

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing, clippy::panic)]
mod feature_tests;

#[cfg(test)]
mod showing_tab_tests;
