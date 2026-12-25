//! Edit View tabs: Font View is the fixed first tab of the document area's strip, Edit View tabs follow
//! (`tabs.windowHoldsFontViewPlusEditTabs`).
//!
//! What a tab shows is part of the state of the window ([`Tabs`]): its glyph, text, master, picked layers and side, for every open
//! font. [`ViewState::tabs`] has those of the font that shows and [`ViewState::tab`] the *live* one, which is the showing tab or,
//! while Font View shows, the tab shown last. [`GlyphCraftApp::tab`] changes them.
//!
//! What is selected in the drawing is part of the tab as well: [`ViewState::selected`] has it for the live one, and
//! [`GlyphCraftApp::select`] and its neighbours change it.
//!
//! How a tab is seen is beside it ([`TabView`]): the canvas view, how the text is set, whether the Preview Area shows, and what the
//! record of the undo steps has of its selection. [`ViewState`] and [`GlyphCraftApp::tools`] have those of the live tab, [`TabViews`]
//! keeps them for every other one, and [`show_live`] exchanges the two whenever another tab is live.
//!
//! The tab commands are the engine's (`glyphcraft_engine::edit_tabs`), which the window runs on these tabs
//! ([`super::commands::own`]). They name tabs by their position in the strip, counting from 1 for Font View, as Cmd+Alt+1 to Cmd+Alt+9
//! do.
//!
//! Each open document has its own tabs. [`follow_document`] shows those of the active one, with what is picked beside them
//! ([`picks`]). A document shown for the first time opens on Font View with no Edit View tab, as the reference opens a font;
//! File › Open then adds a tab per display string the file stores ([`upkeep`]). A closed document's tabs go with it.

use std::collections::{BTreeMap, HashSet};

use craft::behavior::CanvasView;
use craft::behavior::kurbo::Point;
use craft::ui::runtime::commands::CommandRef;
use glyphcraft_editing::past::Parked;
use glyphcraft_engine::font_changes::FontChange;
use glyphcraft_engine::model::Font;
use glyphcraft_model::LayerSide;
use glyphcraft_textlayout::{Item, MAX_ITEMS, Text};
use glyphcraft_tools::Selection;
use glyphcraft_window::shared::Shared;
use glyphcraft_window::tabs::{Selected, Tab, TabAct, Tabs, Target};
use glyphcraft_window::{Action, DocId, DocState};
use serde_json::{Map, Value, json};

use crate::app::carry::moves_rows;
use crate::app::{GlyphCraftApp, ViewState};
use crate::canvas::text::TabLook;

mod open;
mod picks;
pub mod upkeep;

pub use glyphcraft_window::tabs::MAX_TABS;

/// How an Edit View tab is seen, kept while another tab is live.
struct TabView {
    canvas: CanvasView,
    look: TabLook,
    /// The Preview Area shows under the canvas (`PreviewState::area_open`); all tabs share its height.
    preview_area: bool,
    /// What the record of the undo steps has of what is selected in it.
    past: Parked,
}

impl Default for TabView {
    fn default() -> Self {
        TabView { canvas: fresh_canvas(), look: TabLook::default(), preview_area: false, past: Parked::default() }
    }
}

/// A canvas view the canvas fits to the document the first time it draws.
fn fresh_canvas() -> CanvasView {
    CanvasView::new(egui::Rect::NOTHING, Point::ZERO, 1.0)
}

/// Whose tabs show, and what the tabs have beside the state of the window.
#[derive(Default)]
pub struct TabViews {
    /// The document whose tabs show; `None` until a document shows.
    document: Option<DocId>,
    /// The document and the tab whose view [`ViewState`] has; no tab: Font View while none is live.
    live: (Option<DocId>, Option<u64>),
    /// The views of the other tabs of all documents, by tab. One that was never live has none.
    views: BTreeMap<u64, TabView>,
    /// What is picked beside the tabs of the other documents.
    picks: BTreeMap<DocId, picks::Picks>,
    /// The tabs of no document.
    none: Tabs,
}

impl TabViews {
    pub(crate) fn document(&self) -> Option<DocId> {
        self.document
    }
}

impl ViewState {
    /// The tabs of the document whose tabs show; without one there are none.
    pub fn tabs(&self) -> &Tabs {
        self.tab_views.document.and_then(|doc| self.state.doc(doc)).map_or(&self.tab_views.none, DocState::tabs)
    }

    /// The tab one draws in: the one that shows, else the one shown last, else what shows without any.
    pub fn tab(&self) -> &Tab {
        self.tabs().live()
    }

    /// What is selected in the drawing one edits.
    pub fn selected(&self) -> &Selected {
        &self.tab().selected
    }

    /// Whether the canvas edits the background of the layer (`path.editBackground`).
    pub fn edits_background(&self) -> bool {
        self.tab().side == LayerSide::Background
    }

    /// A view of a font on its own, after `acts`.
    #[cfg(test)]
    pub(crate) fn of(font: &Font, acts: &[TabAct]) -> ViewState {
        use glyphcraft_window::{Facts, reduce};
        const DOC: DocId = 1;
        let mut view = ViewState::default();
        let facts = Facts { layout: view.layout, font: Some(font), font_step: 0, data: None };
        let acts = acts.iter().map(|act| Action::Tabs { doc: DOC, act: act.clone() });
        for action in std::iter::once(Action::Opened { doc: DOC, first: "".into() }).chain(acts) {
            if let Some(state) = reduce(&view.state, &action, &facts) {
                view.state = state;
            }
        }
        view.tab_views.document = Some(DOC);
        view.tab_views.live = (Some(DOC), view.tabs().live_id());
        view
    }
}

/// What a person or a command selects in the drawing one edits. The numbers are of the font as it is now.
impl GlyphCraftApp {
    pub(crate) fn select(&mut self, selection: Selection) {
        self.hear();
        let now = self.view.selected();
        if now.selection != selection || now.is_ahead() {
            let (focus, image) = (now.focus.clone(), now.image);
            self.tab(TabAct::Select { tab: None, selection, focus, image, ahead: false });
        }
    }

    /// Shows the nodes of these paths alone; `None`: of all.
    pub(crate) fn focus(&mut self, paths: Option<Vec<usize>>) {
        self.edit_selected(|selected| selected.focus = paths);
    }

    pub(crate) fn select_image(&mut self, image: bool) {
        self.edit_selected(|selected| selected.image = image);
    }

    pub(crate) fn edit_selected(&mut self, edit: impl FnOnce(&mut Selected)) {
        self.hear();
        let mut selected = self.view.selected().copy();
        edit(&mut selected);
        let now = self.view.selected();
        if !selected.same_as(now) || now.is_ahead() {
            self.tab(selects(None, selected, false));
        }
    }
}

/// The action that selects what `selected` has in the tab `tab`; `None`: the one that is edited.
pub(crate) fn selects(tab: Option<u64>, selected: Selected, ahead: bool) -> TabAct {
    let Selected { selection, focus, image, .. } = selected;
    TabAct::Select { tab, selection, focus, image, ahead }
}

pub(crate) fn run(app: &mut GlyphCraftApp, command: &CommandRef) -> Result<(), String> {
    let p = command.params.as_object().cloned().unwrap_or_default();
    let positions = app.view.tabs().positions();
    let current = app.view.tabs().position();
    match command.id.as_str() {
        "view.newTab" => new_tab(app, &p),
        "view.showTab" => {
            let at = position(&p, "index", positions)?.ok_or("`index` (a tab position, 1 for Font View) is required")?;
            let to = app.view.tabs().id_at(at);
            show(app, to);
            Ok(())
        }
        "view.showNextTab" | "view.showPreviousTab" => {
            // `current` is at least 1 and at most `positions`, so neither sum underflows.
            let next = if command.id == "view.showNextTab" { current % positions + 1 } else { (current + positions - 2) % positions + 1 };
            let to = app.view.tabs().id_at(next);
            show(app, to);
            Ok(())
        }
        "view.closeTab" => {
            let at = position(&p, "index", positions)?.unwrap_or(current);
            let id = app.view.tabs().id_at(at).ok_or("Font View cannot be closed")?;
            app.tab(TabAct::Close(id));
            Ok(())
        }
        "view.closeOtherTabs" => {
            let keep = position(&p, "keep", positions)?.unwrap_or(current);
            let keep = app.view.tabs().id_at(keep);
            show(app, keep);
            let others = app.view.tabs().tabs().iter().rev().map(Tab::id).filter(|id| Some(*id) != keep);
            let others = others.map(TabAct::Close).collect();
            app.tab(TabAct::All(others));
            Ok(())
        }
        "view.reopenLastClosedTab" => {
            let tabs = app.view.tabs();
            if tabs.closed().is_empty() {
                return Err("no tab was closed".into());
            }
            has_room(tabs)?;
            app.tab(TabAct::Reopen);
            Ok(())
        }
        other => Err(format!("no tab command `{other}`")),
    }
}

/// A tab position from the parameter `key`: 1 to `positions`.
fn position(p: &Map<String, Value>, key: &str, positions: usize) -> Result<Option<usize>, String> {
    let Some(value) = p.get(key).filter(|v| !v.is_null()) else { return Ok(None) };
    let n = value.as_u64().ok_or_else(|| format!("`{key}` must be a tab position (1 is Font View)"))?;
    usize::try_from(n).ok().filter(|i| (1..=positions).contains(i)).map(Some).ok_or_else(|| {
        let word = glyphcraft_model::noun(positions, "position", "positions");
        format!("there is no tab at position {n} (1 is Font View; {positions} {word} now)")
    })
}

/// `view.newTab`: the glyphs the parameters name, else the showing tab's edited glyph, else Font View's selection.
fn new_tab(app: &mut GlyphCraftApp, p: &Map<String, Value>) -> Result<(), String> {
    let text = {
        let font = app.session.font().map_err(|e| e.to_string())?;
        let items = match crate::canvas::text::commands::items(font, p)? {
            Some(items) => items,
            None => {
                let names: Vec<String> = if app.view.tabs().font_view_shows() {
                    app.view.tabs().selected().iter().take(MAX_ITEMS).cloned().collect()
                } else {
                    crate::canvas::tools::edited_glyph(font, &app.view).map(str::to_string).into_iter().collect()
                };
                names.iter().map(|name| crate::canvas::text::commands::glyph_item(font, name)).collect()
            }
        };
        if !items.iter().any(|item| matches!(item, Item::Glyph { .. })) {
            return Err("no glyph is selected".into());
        }
        crate::canvas::text::text_of(items)?
    };
    open(app, text)
}

/// Opens `glyphs` for editing (Font View's double-click, Return and Cmd+Down): an open tab whose text is exactly
/// these glyphs shows, else a new tab opens with them.
pub(crate) fn edit_glyphs(app: &mut GlyphCraftApp, glyphs: &[String]) -> Result<(), String> {
    let text = glyph_text(app, glyphs)?;
    let holding = app.view.tabs().tabs().iter().find(|tab| holds(&tab.text, glyphs)).map(Tab::id);
    match holding {
        Some(id) => {
            show(app, Some(id));
            // The canvas may have gone to a glyph that is not in the tab's text.
            let shown = app.view.tab().glyph.as_ref().is_some_and(|shown| glyphs.contains(shown));
            if !shown && let Some(first) = glyphs.first() {
                app.tab(TabAct::Glyph(first.clone()));
            }
            Ok(())
        }
        None => open(app, text),
    }
}

/// Opens `glyphs` in a new tab (`url.show`).
pub(crate) fn open_glyphs(app: &mut GlyphCraftApp, glyphs: &[String]) -> Result<(), String> {
    let text = glyph_text(app, glyphs)?;
    open(app, text)
}

/// A tab text of `glyphs`, each a glyph of the font.
fn glyph_text(app: &GlyphCraftApp, glyphs: &[String]) -> Result<Text, String> {
    if glyphs.is_empty() {
        return Err("no glyph is selected".into());
    }
    if glyphs.len() > MAX_ITEMS {
        return Err(format!("at most {MAX_ITEMS} glyphs open in one tab"));
    }
    let font = app.session.font().map_err(|e| e.to_string())?;
    if let Some(missing) = glyphs.iter().find(|g| font.glyph(g).is_none()) {
        return Err(format!("no glyph named `{missing}`"));
    }
    crate::canvas::text::text_of(glyphs.iter().map(|g| crate::canvas::text::commands::glyph_item(font, g)).collect())
}

/// Shows `glyph` in the edit view: in the showing tab, or while Font View shows, in the tab shown last; in a new tab
/// when none is open.
pub(crate) fn show_glyph(app: &mut GlyphCraftApp, glyph: String) -> Result<(), String> {
    let tabs = app.view.tabs();
    match tabs.active().or(tabs.live_id()) {
        Some(id) => {
            show(app, Some(id));
            app.tab(TabAct::Glyph(glyph));
            Ok(())
        }
        None => edit_glyphs(app, &[glyph]),
    }
}

/// Brings an Edit View tab to the front: the showing one, while Font View shows the tab shown last, else the last of
/// the strip. `false` when no tab is open.
pub(crate) fn bring_edit_view(app: &mut GlyphCraftApp) -> bool {
    let tabs = app.view.tabs();
    if !tabs.font_view_shows() {
        return true;
    }
    let Some(id) = tabs.live_id().or_else(|| tabs.tabs().last().map(Tab::id)) else { return false };
    show(app, Some(id));
    !app.view.tabs().font_view_shows()
}

/// Whether `text` is exactly `glyphs`, with nothing else.
fn holds(text: &Text, glyphs: &[String]) -> bool {
    text.len() == glyphs.len() && text.items().iter().zip(glyphs).all(|(item, g)| matches!(item, Item::Glyph { name, .. } if **name == **g))
}

/// Adds a tab with `text` at the end of the strip and shows it. It draws in the master of the tab it was opened from.
fn open(app: &mut GlyphCraftApp, text: Text) -> Result<(), String> {
    has_room(app.view.tabs())?;
    app.tab(TabAct::New { text, shows: true });
    Ok(())
}

fn has_room(tabs: &Tabs) -> Result<(), String> {
    if tabs.tabs().len() < MAX_TABS { Ok(()) } else { Err(format!("at most {MAX_TABS} tabs can be open")) }
}

/// Adds a tab that shows the font's first glyph, as a tab with no text does, and shows it: the start the tests of the edit view
/// build on.
#[cfg(test)]
pub(crate) fn open_blank(app: &mut GlyphCraftApp) {
    app.tab(TabAct::New { text: Text::new(), shows: true });
}

/// Shows the tab `to` (`None`: Font View).
pub(crate) fn show(app: &mut GlyphCraftApp, to: Option<u64>) {
    app.tab(TabAct::Show(to));
}

/// The live tab before the state of the window changed.
pub(crate) struct Was {
    tab: Option<u64>,
    text: Shared<Text>,
    selected: Shared<Selected>,
    /// What that was of, under the name the glyph has now.
    target: Option<Target>,
    /// Another drawing was in the tab meanwhile.
    elsewhere: bool,
}

impl Was {
    pub(crate) fn of(view: &ViewState) -> Was {
        let tab = view.tab();
        let target = tab.selected.target().cloned();
        Was { tab: view.tabs().live_id(), text: tab.text.clone(), selected: tab.selected.clone(), target, elsewhere: false }
    }

    /// The font changed, and the state has heard of it.
    pub(crate) fn follow(&mut self, view: &ViewState, change: &FontChange) {
        if view.tab_views.document != Some(change.document) {
            return;
        }
        if let Some(target) = self.target.as_mut().filter(|_| moves_rows(change)) {
            let mut renames = change.renames.iter().filter(|renamed| renamed.from != renamed.to);
            if let Some(renamed) = renames.clone().find(|renamed| renamed.from.as_str() == target.glyph) {
                target.glyph = renamed.to.to_string();
            } else if renames.any(|renamed| renamed.to.as_str() == target.glyph) {
                // The glyph is gone, and another one has its name.
                self.target = None;
                self.elsewhere = true;
            }
        }
        self.elsewhere |= view.selected().target() != self.target();
    }

    pub(crate) fn tab(&self) -> Option<u64> {
        self.tab
    }

    pub(crate) fn selected(&self) -> &Selected {
        &self.selected
    }

    pub(crate) fn target(&self) -> Option<&Target> {
        self.target.as_ref()
    }

    pub(crate) fn was_elsewhere(&self) -> bool {
        self.elsewhere
    }
}

/// After the state of the window changed in the tabs that show, whose live one was `was`.
pub(crate) fn changed(app: &mut GlyphCraftApp, was: &Was) {
    if !show_live(app, was) && app.view.tab().text != was.text {
        app.view.text.touch();
    }
    app.view_changed();
}

/// Has the window see the tab that is live now, and keeps how it saw the one before: the one place where they are exchanged. A
/// gesture ends with its tab. Whether another one is live.
fn show_live(app: &mut GlyphCraftApp, left: &Was) -> bool {
    let now = (app.view.tab_views.document, app.view.tabs().live_id());
    let was = std::mem::replace(&mut app.view.tab_views.live, now);
    if was == now {
        return false;
    }
    let seen = take_view(app, was, left.selected());
    if let Some(id) = was.1 {
        app.view.tab_views.views.insert(id, seen);
    }
    forget_gone(&mut app.view);
    let view = now.1.and_then(|id| app.view.tab_views.views.remove(&id)).unwrap_or_default();
    app.view.canvas = view.canvas;
    app.view.text.restore(view.look);
    app.view.preview.area_open = view.preview_area;
    app.tools.restore(view.past);
    true
}

/// Takes how the tab `id` of `document`, in which `selected` was selected, is seen out of the window, leaving a fresh view.
fn take_view(app: &mut GlyphCraftApp, (document, id): (Option<DocId>, Option<u64>), selected: &Selected) -> TabView {
    // Nothing else would end the change the gesture of a tool has open. The drags of an image and of a color's knob open
    // theirs the same way.
    if app.tools.changes() && app.session.interaction().is_some() {
        let _ = app.session.cancel();
    }
    app.images.let_go();
    app.knobs = Default::default();
    let mut kept = selected.copy();
    let past = app.tools.park(&app.session, document, id, &mut kept);
    // While an interaction goes on the state holds what was selected before the previews, and has it when they are withdrawn.
    // Without a number it is what shows without a tab, which it is still while the document has no live one.
    let is_there = |doc: &DocId| id.is_some() || app.view.state.doc(*doc).is_some_and(|doc| doc.tabs().live_id().is_none());
    if app.session.interaction().is_none()
        && !kept.same_as(selected)
        && let Some(doc) = document.filter(is_there)
    {
        app.act(&Action::Tabs { doc, act: selects(id, kept, false) });
    }
    let view = &mut app.view;
    TabView {
        canvas: std::mem::replace(&mut view.canvas, fresh_canvas()),
        look: view.text.park(),
        preview_area: std::mem::take(&mut view.preview.area_open),
        past,
    }
}

/// Lets go of the views of tabs that are neither open nor to be opened again.
pub(crate) fn forget_gone(view: &mut ViewState) {
    if view.tab_views.views.is_empty() {
        return;
    }
    let there: HashSet<u64> = view.state.documents().filter_map(|doc| view.state.doc(doc)).flat_map(|doc| ids(doc.tabs())).collect();
    view.tab_views.views.retain(|id, _| there.contains(id));
}

/// The tabs of a document, the closed ones among them.
fn ids(tabs: &Tabs) -> impl Iterator<Item = u64> + '_ {
    tabs.tabs().iter().chain(tabs.closed().iter().map(|(_, tab)| tab)).map(Tab::id)
}

/// Keeps the tabs on the active document's (module doc). Returns whether those of another document show now.
pub(crate) fn follow_document(app: &mut GlyphCraftApp) -> bool {
    let active = app.session.active().map(|d| d.id);
    let open: Vec<u64> = app.session.documents().iter().map(|d| d.id).collect();
    app.view.tab_views.picks.retain(|id, _| open.contains(id));
    let shown = app.view.tab_views.document;
    if shown == active {
        return false;
    }
    let left = Was::of(&app.view);
    let Some(was) = shown else {
        // What the window shows without a document becomes the first one's.
        app.view.tab_views.document = active;
        if app.view.tabs().live_id().is_none() {
            app.view.tab_views.live = (active, None);
        }
        show_live(app, &left);
        return false;
    };
    open::end(app, shown);
    crate::app::front::changed(app, shown);
    let mut picks = picks::Picks::default();
    picks.swap(&mut app.view);
    let views = &mut app.view.tab_views;
    if open.contains(&was) {
        views.picks.insert(was, picks);
    }
    let mut back = active.and_then(|now| views.picks.remove(&now)).unwrap_or_default();
    views.document = active;
    show_live(app, &left);
    back.swap(&mut app.view);
    super::kerning_tools::follow_document(app);
    app.view_changed();
    true
}

/// The tabs of the session's active document, also while the window shows another one (`dialogs::fonts`).
fn active_tabs(app: &GlyphCraftApp) -> Option<&Tabs> {
    app.session.active().and_then(|doc| app.view.state.doc(doc.id)).map(DocState::tabs)
}

/// The glyphs selected in Font View of the session's active document.
pub(crate) fn selected(app: &GlyphCraftApp) -> &[String] {
    active_tabs(app).map_or(&[], Tabs::selected)
}

/// The master the glyphs of `font`, the session's active one, are drawn in.
pub(crate) fn master_of(app: &GlyphCraftApp, font: &Font) -> Option<String> {
    let master = active_tabs(app).map_or_else(|| font.masters.first(), |tabs| tabs.live().current_master(font));
    master.map(|master| master.id.clone())
}

/// The glyphs a tab shows, in order.
pub fn tab_glyphs(font: Option<&Font>, tab: &Tab) -> Vec<String> {
    crate::canvas::text::shown_glyphs(&tab.text, edited(font, tab).as_deref())
}

/// The glyph a tab shows: its own while the font has it, else the font's first.
fn edited(font: Option<&Font>, tab: &Tab) -> Option<String> {
    let Some(font) = font else { return tab.glyph.clone() };
    tab.shown_glyph(font).map(|glyph| glyph.name.clone())
}

/// `ui.inspect`'s `tabs` (each `{id, position, glyphs, edited, master, zoom, center, selection}`), `activeTab` (an
/// index into `tabs`; `null` while Font View shows) and `closedTabs` (how many Reopen Last Closed Tab can bring back).
pub fn inspect(app: &GlyphCraftApp, state: &mut Map<String, Value>) {
    let font = app.session.font().ok();
    let tabs = app.view.tabs();
    let list: Vec<Value> = tabs
        .tabs()
        .iter()
        .zip(2usize..)
        .map(|(tab, position)| {
            let seen = app.view.tab_views.views.get(&tab.id()).filter(|_| tabs.live_id() != Some(tab.id()));
            let canvas = match seen {
                Some(seen) => seen.canvas,
                None if tabs.live_id() == Some(tab.id()) => app.view.canvas,
                None => fresh_canvas(),
            };
            json!({
                "id": tab.id(),
                "position": position,
                "glyphs": tab_glyphs(font, tab),
                "edited": edited(font, tab),
                "master": font.and_then(|font| tab.current_master(font)).map(|master| &master.id),
                "zoom": canvas.zoom,
                "center": [canvas.center.x, canvas.center.y],
                "selection": serde_json::to_value(&tab.selected.selection).unwrap_or(Value::Null),
            })
        })
        .collect();
    state.insert("tabs".into(), Value::Array(list));
    state.insert("activeTab".into(), json!(tabs.active().and_then(|id| tabs.index(id))));
    state.insert("closedTabs".into(), json!(tabs.closed().len()));
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::indexing_slicing, clippy::panic)]
mod fonts_tests;
#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing, clippy::panic)]
mod tests;
