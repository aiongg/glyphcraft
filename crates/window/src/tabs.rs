//! The tabs of a font, each with the letter, master and layers it shows and what is selected there ([`Tabs`]).

use std::collections::BTreeMap;
use std::sync::Arc;

use glyphcraft_model::{Font, Glyph, Guide, Layer, LayerSide, Master};
use glyphcraft_textlayout::Text;
use glyphcraft_tools::{Held, Selection};

use crate::Change;
use crate::names::{self, Names};
use crate::shared::Shared;
use crate::texts::Ids;

/// Most tabs open at once.
pub const MAX_TABS: usize = 1_000;
/// Most closed tabs that can be opened again; the oldest is dropped first.
pub const MAX_CLOSED_TABS: usize = 32;

/// What a selection belongs to. The font is that whose state has it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Target {
    pub glyph: String,
    pub layer: String,
    pub side: LayerSide,
}

impl Target {
    fn drawing<'f>(&self, font: &'f Font) -> Option<Drawing<'f>> {
        self.drawing_of(font, &self.glyph)
    }

    /// The drawing with the glyph called `name`.
    fn drawing_of<'f>(&self, font: &'f Font, name: &str) -> Option<Drawing<'f>> {
        let glyph = font.glyph(name)?;
        let layer = glyph.layers.iter().find(|layer| layer.id == self.layer)?;
        let guides = font.master(&layer.master).map(|master| master.guides.as_slice()).unwrap_or_default();
        Some(Drawing { glyph, layer, guides })
    }
}

/// What a selection has its numbers from.
#[derive(Clone, Copy)]
struct Drawing<'f> {
    glyph: &'f Arc<Glyph>,
    layer: &'f Layer,
    /// Those of the layer's master.
    guides: &'f [Guide],
}

impl Drawing<'_> {
    /// Whether both are one in memory, as they are when something else in the font changed.
    fn is(&self, other: &Drawing<'_>) -> bool {
        Arc::ptr_eq(self.glyph, other.glyph) && std::ptr::eq(self.guides, other.guides)
    }

    /// Whether both look the same. The things in them can be other ones all the same: their ids are not compared.
    fn same_as(&self, other: &Drawing<'_>) -> bool {
        (Arc::ptr_eq(self.glyph, other.glyph) || self.glyph == other.glyph) && self.guides == other.guides
    }
}

/// Which drawing the things were held in that [`Selected`] holds.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Taken {
    #[default]
    Now,
    /// One from before the font changed.
    Before,
    /// None yet: the numbers are of the drawing that the next command makes.
    Ahead,
}

/// What is selected, by its numbers in the layer of `target`, as the font is now.
///
/// The same things are held by their ids, which give the numbers after each change of the font. What the font does not have has no
/// number, and has one again when it comes back.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Selected {
    target: Option<Target>,
    pub selection: Selection,
    /// The paths whose nodes alone show.
    pub focus: Option<Vec<usize>>,
    /// The placed image is selected.
    pub image: bool,
    held: Held,
    in_focus: Held,
    taken: Taken,
    /// The numbers are of a font that is only shown, by a change that goes on.
    shown: bool,
}

impl Selected {
    pub fn target(&self) -> Option<&Target> {
        self.target.as_ref()
    }

    /// Whether the numbers are of the drawing that the next command makes ([`TabAct::Select`]).
    pub fn is_ahead(&self) -> bool {
        self.taken == Taken::Ahead
    }

    /// Whether the drawing changed since this was selected. Selected again as it is, it goes along with changes that replace the paths
    /// one after the other, each of which has some from before ([`Held`]).
    pub fn is_from_before(&self) -> bool {
        self.taken == Taken::Before
    }

    /// A copy to change and to select, which holds nothing: the state takes that from the numbers ([`TabAct::Select`]).
    pub fn copy(&self) -> Selected {
        let (selection, focus) = (self.selection.clone(), self.focus.clone());
        Selected { target: self.target.clone(), selection, focus, image: self.image, ..Selected::default() }
    }

    /// Whether the same numbers are selected in both.
    pub fn same_as(&self, other: &Selected) -> bool {
        self.selection == other.selection && self.focus == other.focus && self.image == other.image
    }

    fn holds_nothing(&self) -> bool {
        self.selection.is_empty() && self.focus.is_none() && self.held.is_empty() && self.in_focus.is_empty()
    }

    /// Holds what the numbers are of in `font`.
    fn hold(&mut self, font: &Font) {
        (self.held, self.in_focus, self.taken, self.shown) = (Held::default(), Held::default(), Taken::Now, false);
        let Some(target) = &self.target else { return };
        let Some(Drawing { layer, guides, .. }) = target.drawing(font) else { return };
        self.held = Held::of(&self.selection, layer, target.side, guides);
        if let Some(paths) = &self.focus {
            self.in_focus = Held::of_paths(paths, layer, target.side);
        }
    }

    /// The same things in the font after `change`, `None` where that says nothing new.
    fn after(&self, change: &Change, names: &Names<'_>) -> Option<Selected> {
        let target = self.target.as_ref()?;
        let stays = if self.is_ahead() { change.open } else { self.holds_nothing() };
        if stays {
            return None;
        }
        let now = target.drawing(&change.after);
        let was = target.drawing_of(&change.before, names.was(&target.glyph));
        // `change.before` is the font at the beginning of a change, not the one shown last.
        let seen = was.zip(now).filter(|_| !self.shown);
        if seen.is_some_and(|(was, now)| was.is(&now) || (self.is_ahead() && was.same_as(&now))) {
            return None;
        }
        if self.is_ahead() {
            let mut new = self.clone();
            new.hold(&change.after);
            return Some(new);
        }
        let (selection, paths) = match now {
            Some(Drawing { layer, guides, .. }) => (self.held.on(layer, target.side, guides), self.in_focus.paths_on(layer, target.side)),
            None => Default::default(),
        };
        let focus = Some(paths).filter(|paths| !paths.is_empty());
        if selection == self.selection && focus == self.focus && seen.is_some_and(|(was, now)| was.same_as(&now)) {
            return None;
        }
        Some(Selected {
            target: Some(target.clone()),
            selection,
            focus,
            image: self.image,
            held: self.held.clone(),
            in_focus: self.in_focus.clone(),
            taken: Taken::Before,
            shown: change.open,
        })
    }
}

/// One tab.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Tab {
    id: u64,
    /// The shown glyph; `None`, or one the font lacks: its first.
    pub glyph: Option<String>,
    pub text: Shared<Text>,
    /// The master the tab draws in; `None`, or one the font lacks: its first. One that is taken out stays named, so that
    /// Undo has the tab back in it.
    pub master: Option<String>,
    /// The glyphs shown in another layer than theirs of the master.
    pub layers: BTreeMap<String, String>,
    /// The selected rows of the Layers panel; none: that of the shown layer.
    pub rows: Vec<String>,
    pub side: LayerSide,
    pub selected: Shared<Selected>,
}

impl Tab {
    pub fn id(&self) -> u64 {
        self.id
    }

    /// The master glyphs are drawn in.
    pub fn current_master<'f>(&self, font: &'f Font) -> Option<&'f Master> {
        self.master.as_deref().and_then(|id| font.master(id).ok()).or_else(|| font.masters.first())
    }

    pub fn shown_glyph<'f>(&self, font: &'f Font) -> Option<&'f Glyph> {
        self.glyph.as_deref().and_then(|name| font.glyph(name)).or_else(|| font.glyphs.first()).map(|glyph| &**glyph)
    }

    /// Whether the text shows, around the shown glyph, and not that glyph alone.
    pub fn shows_text(&self, font: &Font) -> bool {
        let shown = self.shown_glyph(font).map(|glyph| glyph.name.as_str());
        shown.is_some() && self.text.current_glyph() == shown && self.text.edited_index().is_some()
    }

    /// The layer `glyph` is shown in: that of the edited item while the text shows, else [`Tab::base_layer`].
    pub fn shown_layer<'f>(&self, font: &'f Font, glyph: &'f Glyph) -> Option<&'f Layer> {
        let own = self.edited_layer(font).filter(|(name, _)| *name == glyph.name);
        own.and_then(|(_, id)| glyph.layers.iter().find(|layer| layer.id == id)).or_else(|| self.base_layer(font, glyph))
    }

    /// The layer `glyph` is shown in where no item of the text has its own: the one picked for it, else that of the master.
    pub fn base_layer<'f>(&self, font: &'f Font, glyph: &'f Glyph) -> Option<&'f Layer> {
        let picked = self.layers.get(&glyph.name).and_then(|id| glyph.layers.iter().find(|layer| layer.id == *id));
        picked.or_else(|| glyph.layer(&self.current_master(font)?.id))
    }

    /// The glyph of the edited item and the layer that has of its own, while the text shows.
    fn edited_layer<'t>(&'t self, font: &Font) -> Option<(&'t str, &'t str)> {
        let name = self.text.current_glyph()?;
        let glyph = self.shown_glyph(font).filter(|glyph| glyph.name == name)?;
        let id = self.text.layer(self.text.edited_index()?)?;
        glyph.layers.iter().any(|layer| layer.id == id).then_some((name, id))
    }

    /// The glyph of the edited item and its place in the text, while the text shows and the item has a layer of its own.
    pub fn item_with_layer(&self, font: &Font) -> Option<(&str, usize)> {
        let (name, _) = self.edited_layer(font)?;
        Some((name, self.text.edited_index()?))
    }

    /// What the tools change.
    pub fn target(&self, font: &Font) -> Option<Target> {
        let glyph = self.shown_glyph(font)?;
        Some(Target { glyph: glyph.name.clone(), layer: self.shown_layer(font, glyph)?.id.clone(), side: self.side })
    }

    /// What is selected belongs to one drawing: with another one nothing is.
    fn retarget(&mut self, font: &Font) {
        let target = self.target(font);
        if self.selected.target != target {
            self.selected = Shared::new(Selected { target, ..Selected::default() });
        }
    }

    /// Has what is selected in the font after `change`.
    fn renumber(&mut self, change: &Change, names: &Names<'_>) {
        if let Some(new) = self.selected.after(change, names)
            && *self.selected != new
        {
            self.selected = Shared::new(new);
        }
    }

    /// Has the glyphs by the names they have after `change`, without those that are gone, and the layers there are. Whether a glyph left
    /// the tab.
    fn follow_names(&mut self, change: &Change, names: &Names<'_>) -> bool {
        let (before, after) = (&*change.before, &*change.after);
        // A name a text has that the font never had stays: a display string may have one.
        let had = |name: &str| names.now(names.was(name)) == Some(name) && before.glyph(names.was(name)).is_some();
        let gone = |name: &str| after.glyph(name).is_none() && had(name);
        // What shows in place of the layer `id` of the glyph that is called `name` now; `None` while that has it.
        let instead = |name: &str, id: &str| -> Option<Option<String>> {
            let glyph = after.glyph(name)?;
            if glyph.layers.iter().any(|layer| layer.id == id) {
                return None;
            }
            let home = before.glyph(names.was(name))?.layers.iter().find(|layer| layer.id == id).map(|layer| layer.master.clone());
            Some(home.filter(|home| glyph.layer(home).is_some()))
        };
        let own = |text: &Text| {
            let item = text.edited_index()?;
            Some((text.item_glyph(item)?.to_string(), text.layer(item)?.to_string()))
        };
        let (shows_text, edited) = (self.shows_text(before), own(&self.text));
        let mut text = Text::clone(&self.text);
        let mut dropped = names::rename(&mut text, names, names::Taken::Leave);
        dropped |= names::remove(&mut text, &gone);
        if let Some(name) = self.glyph.take() {
            let now = names.now(&name).filter(|name| !gone(name)).map(str::to_string);
            dropped |= now.is_none();
            self.glyph = now.or_else(|| text.current_glyph().map(str::to_string));
        }
        for item in 0..text.len() {
            let other = text.item_glyph(item).zip(text.layer(item)).and_then(|(name, id)| instead(name, id));
            if let Some(home) = other {
                text.set_layer(item, home.as_deref());
            }
        }
        let same = match (&edited, &own(&text)) {
            (Some((name, layer)), Some((now, own))) => names.now(name) == Some(now.as_str()) && layer == own,
            (edited, now) => edited.is_none() && now.is_none(),
        };
        if shows_text && !same {
            // The rows were of the layers of what was edited before.
            self.rows.clear();
        }
        if *self.text != text {
            self.text = Shared::new(text);
        }
        let master = self.current_master(after).map(|master| master.id.clone());
        // That of a glyph that is gone stays, for when Undo brings it back, unless another glyph gets its name.
        let key = |name: &str| {
            let is_its = before.glyph(name).is_some() || !names.is_given(name);
            names.now(name).filter(|_| is_its).map(str::to_string)
        };
        let layers = std::mem::take(&mut self.layers).into_iter().filter_map(|(name, id)| Some((key(&name)?, id)));
        let layers = layers.filter_map(|(name, id)| match instead(&name, &id) {
            Some(home) => home.filter(|home| Some(home) != master.as_ref()).map(|home| (name, home)),
            None => Some((name, id)),
        });
        self.layers = layers.collect();
        if let Some(target) = &self.selected.target {
            let new = names.now(&target.glyph).map(|name| Target { glyph: name.to_string(), ..target.clone() });
            if new.is_none() {
                self.selected = Shared::default();
            } else if new != self.selected.target {
                self.selected = Shared::new(Selected { target: new, ..Selected::clone(&self.selected) });
            }
        }
        dropped
    }

    /// Another tab is shown: a placed image is selected again with a click.
    fn goes_behind(&mut self) {
        if self.selected.image {
            Shared::make_mut(&mut self.selected).image = false;
        }
    }
}

/// What a person, or a command, does with the tabs.
#[derive(Clone, Debug)]
pub enum TabAct {
    /// A tab at the end of the strip, which draws in the master of the one that is edited. `shows`: it is shown.
    New {
        text: Text,
        shows: bool,
    },
    /// `None`: Font View.
    Show(Option<u64>),
    Close(u64),
    /// The tab that was closed last comes back.
    Reopen,
    Glyph(String),
    /// The text of the tab. `goes`: the caret moved, so that the letter there is the shown one.
    Text {
        text: Text,
        goes: bool,
    },
    Master(String),
    /// Glyphs with the layer each is to show; `None`: that of the master.
    Layers(Vec<(String, Option<String>)>),
    /// Items of the text with a layer of their own, or without one.
    ItemLayers(Vec<(usize, Option<String>)>),
    Rows(Vec<String>),
    Side(LayerSide),
    /// What is selected in the drawing of a tab.
    Select {
        /// `None`: the one that is edited.
        tab: Option<u64>,
        selection: Selection,
        focus: Option<Vec<usize>>,
        image: bool,
        /// The numbers are of the drawing that the next command makes. They stay as they are until that has changed the font, and no
        /// change that is still open does.
        ahead: bool,
    },
    /// The selected glyphs of Font View, and the one a range starts from.
    Cells {
        selected: Vec<String>,
        anchor: Option<String>,
    },
    /// The glyphs of the set Glyphs shows, in its order; `None`: it shows all of them.
    Set(Option<Vec<String>>),
    /// These, one after the other. The tabs are copied once for all of them.
    All(Vec<TabAct>),
}

/// The tabs of one font.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Tabs {
    /// In the order of the strip, after Font View.
    tabs: Vec<Tab>,
    /// The tab that shows; `None` while Font View does.
    active: Option<u64>,
    /// The tab shown last, which is the one that is edited.
    live: Option<u64>,
    /// What is edited while no tab is.
    blank: Tab,
    /// Closed tabs and the place each had, the last closed at the end.
    closed: Vec<(usize, Tab)>,
    selected: Shared<Vec<String>>,
    anchor: Option<String>,
    /// The glyphs of the set Glyphs showed last ([`Tabs::set`]).
    set: Option<Shared<Vec<String>>>,
    /// The font is shown as a change has it that goes on.
    open: bool,
}

impl Tabs {
    pub(crate) fn new(font: &Font) -> Tabs {
        let mut tabs = Tabs::default();
        tabs.blank.retarget(font);
        tabs
    }

    pub fn tabs(&self) -> &[Tab] {
        &self.tabs
    }

    pub fn get(&self, id: u64) -> Option<&Tab> {
        self.tabs.iter().find(|tab| tab.id == id)
    }

    pub fn active(&self) -> Option<u64> {
        self.active
    }

    pub fn closed(&self) -> &[(usize, Tab)] {
        &self.closed
    }

    /// Whether Font View shows, and no tab.
    pub fn font_view_shows(&self) -> bool {
        self.active.is_none()
    }

    /// The place of a tab in [`Tabs::tabs`].
    pub fn index(&self, id: u64) -> Option<usize> {
        self.tabs.iter().position(|tab| tab.id == id)
    }

    /// How many positions the strip has: Font View and every tab.
    pub fn positions(&self) -> usize {
        self.tabs.len() + 1
    }

    /// The position of what shows: 1 for Font View.
    pub fn position(&self) -> usize {
        self.active.and_then(|id| self.index(id)).map_or(1, |at| at + 2)
    }

    /// The tab at a position; `None` for Font View.
    pub fn id_at(&self, position: usize) -> Option<u64> {
        position.checked_sub(2).and_then(|at| self.tabs.get(at)).map(|tab| tab.id)
    }

    /// The number of the tab one draws in, while there is one.
    pub fn live_id(&self) -> Option<u64> {
        self.live
    }

    /// The tab one draws in: the one that shows, else the one shown last, else what shows without any.
    pub fn live(&self) -> &Tab {
        self.live.and_then(|id| self.get(id)).unwrap_or(&self.blank)
    }

    fn live_mut(&mut self) -> &mut Tab {
        let live = self.live;
        self.tabs.iter_mut().find(|tab| Some(tab.id) == live).unwrap_or(&mut self.blank)
    }

    /// The tab `id`, also one that was closed; `None`: the one that is edited.
    fn tab_mut(&mut self, id: Option<u64>) -> Option<&mut Tab> {
        let Some(id) = id else { return Some(self.live_mut()) };
        self.tabs.iter_mut().chain(self.closed.iter_mut().map(|(_, tab)| tab)).find(|tab| tab.id == id)
    }

    /// The selected glyphs of Font View.
    pub fn selected(&self) -> &[String] {
        &self.selected
    }

    /// The glyphs of the current glyph set; `None` while that is all of them.
    pub fn set(&self) -> Option<&[String]> {
        self.set.as_ref().map(|set| set.as_slice())
    }

    pub fn anchor(&self) -> Option<&str> {
        self.anchor.as_deref()
    }

    pub(crate) fn act(&mut self, act: &TabAct, font: &Font, ids: &mut Ids) {
        let font_view = self.active.is_none();
        let edits = |tab: &Tab| (tab.id, tab.edited_layer(font).map(|(name, layer)| (name.to_string(), layer.to_string())));
        let edited = edits(self.live());
        match act {
            TabAct::All(acts) => return acts.iter().for_each(|act| self.act(act, font, ids)),
            TabAct::New { text, shows } => {
                if self.tabs.len() < MAX_TABS {
                    let id = ids.give();
                    let glyph = text.current_glyph().or_else(|| (0..text.len()).find_map(|item| text.item_glyph(item)));
                    let (glyph, master) = (glyph.map(str::to_string), self.live().master.clone());
                    let mut tab = Tab { id, glyph, text: Shared::new(text.clone()), master, ..Tab::default() };
                    tab.retarget(font);
                    self.tabs.push(tab);
                    if *shows {
                        self.show(Some(id));
                    }
                }
            }
            TabAct::Show(id) => self.show(*id),
            TabAct::Close(id) => self.close(*id),
            TabAct::Reopen => {
                if self.tabs.len() < MAX_TABS
                    && let Some((at, tab)) = self.closed.pop()
                {
                    let id = tab.id;
                    self.tabs.insert(at.min(self.tabs.len()), tab);
                    self.show(Some(id));
                }
            }
            TabAct::Glyph(name) if font.glyph(name).is_some() => self.live_mut().glyph = Some(name.clone()),
            TabAct::Glyph(_) => {}
            TabAct::Text { text, goes } => {
                let tab = self.live_mut();
                if *goes && let Some(name) = text.current_glyph() {
                    tab.glyph = Some(name.to_string());
                }
                if *tab.text != *text {
                    tab.text = Shared::new(text.clone());
                }
            }
            TabAct::Master(id) if font.master(id).is_ok() => {
                let tab = self.live_mut();
                tab.master = Some(id.clone());
                tab.layers.clear();
                tab.rows.clear();
                // The edited item keeps a layer of its own while the glyph has one in the master.
                if !font_view && let Some((_, item)) = tab.item_with_layer(font) {
                    let glyph = tab.text.item_glyph(item).and_then(|name| font.glyph(name));
                    let own = glyph.is_some_and(|glyph| glyph.layer(id).is_some()).then_some(id.as_str());
                    Shared::make_mut(&mut tab.text).set_layer(item, own);
                }
            }
            TabAct::Master(_) => {}
            TabAct::Layers(picks) => {
                let tab = self.live_mut();
                let master = tab.current_master(font).map(|master| master.id.clone());
                for (name, id) in picks {
                    let Some(id) = id else {
                        tab.layers.remove(name);
                        continue;
                    };
                    let Some(layer) = font.glyph(name).and_then(|glyph| glyph.layers.iter().find(|layer| layer.id == *id)) else { continue };
                    if layer.is_master_layer() && master.as_ref() == Some(&layer.master) {
                        tab.layers.remove(name);
                    } else {
                        tab.layers.insert(name.clone(), id.clone());
                    }
                }
            }
            TabAct::ItemLayers(items) => {
                let text = &mut self.live_mut().text;
                for (item, id) in items {
                    let glyph = text.item_glyph(*item).and_then(|name| font.glyph(name));
                    let has = |id: &String| glyph.is_some_and(|glyph| glyph.layers.iter().any(|layer| layer.id == *id));
                    let id = id.as_ref().filter(|id| has(id)).map(String::as_str);
                    if text.layer(*item) != id {
                        Shared::make_mut(text).set_layer(*item, id);
                    }
                }
            }
            TabAct::Rows(rows) => self.live_mut().rows.clone_from(rows),
            TabAct::Side(side) => self.live_mut().side = *side,
            TabAct::Select { tab, selection, focus, image, ahead } => {
                let open = self.open;
                if let Some(tab) = self.tab_mut(*tab) {
                    tab.retarget(font);
                    let mut new = Selected {
                        target: tab.selected.target.clone(),
                        selection: selection.clone(),
                        focus: focus.clone(),
                        image: *image,
                        taken: Taken::Ahead,
                        ..Selected::default()
                    };
                    if !ahead {
                        new.hold(font);
                        new.shown = open;
                    }
                    if *tab.selected != new {
                        tab.selected = Shared::new(new);
                    }
                }
            }
            TabAct::Cells { selected, anchor } => {
                self.select(selected.iter().filter(|name| font.glyph(name).is_some()).cloned().collect());
                self.anchor = anchor.clone().filter(|name| font.glyph(name).is_some());
            }
            TabAct::Set(names) => {
                let there = names.as_ref().map(|names| names.iter().filter(|name| font.glyph(name).is_some()).cloned().collect::<Vec<_>>());
                if self.set.as_ref().map(|set| set.as_slice()) != there.as_deref() {
                    self.set = there.map(Shared::new);
                }
            }
        }
        let now = edits(self.live());
        let tab = self.live_mut();
        if now.0 == edited.0 && now.1 != edited.1 {
            // The rows were of the layers of what was edited before.
            tab.rows.clear();
        }
        tab.retarget(font);
    }

    fn select(&mut self, selected: Vec<String>) {
        if *self.selected != selected {
            self.selected = Shared::new(selected);
        }
    }

    fn show(&mut self, id: Option<u64>) {
        let id = id.filter(|id| self.get(*id).is_some());
        if id.is_some() && id != self.live {
            self.live_mut().goes_behind();
            self.live = id;
        }
        self.active = id;
    }

    fn close(&mut self, id: u64) {
        let Some(at) = self.index(id) else { return };
        let mut tab = self.tabs.remove(at);
        tab.goes_behind();
        self.blank_after(&tab);
        if self.active == Some(id) {
            let left = at.checked_sub(1).and_then(|at| self.tabs.get(at)).map(|tab| tab.id);
            self.show(left);
        }
        self.closed.push((at, tab));
        if self.closed.len() > MAX_CLOSED_TABS {
            self.closed.remove(0);
        }
    }

    /// `tab` is gone from the strip. Font View goes on in the master of the tab shown last.
    fn blank_after(&mut self, tab: &Tab) {
        if self.live == Some(tab.id) {
            self.live = None;
            self.blank = Tab { master: tab.master.clone(), ..Tab::default() };
        }
    }

    /// A change that is still open shows the font: the numbers of what is selected follow it. Nothing leaves the tabs before the change is
    /// kept, and what it takes away is held until then.
    pub(crate) fn show_change(&mut self, change: &Change, names: &Names<'_>) {
        self.open = true;
        for tab in self.tabs.iter_mut().chain(self.closed.iter_mut().map(|(_, tab)| tab)).chain([&mut self.blank]) {
            tab.renumber(change, names);
        }
    }

    /// The font changed: glyphs that have another name keep their places, those that are gone leave the tabs, and in place of a
    /// layer that is gone shows the one of its master. A tab left without glyphs closes and is forgotten.
    pub(crate) fn carry(&mut self, change: &Change, names: &Names<'_>) {
        // While it was only shown, glyphs could be selected that neither font of the change has.
        let was_shown = std::mem::replace(&mut self.open, false);
        let after = &*change.after;
        let nothing_gone = names.is_empty() && has_all(&change.before, after);
        // Whether the tab is left without glyphs.
        let follow = |tab: &mut Tab| -> bool {
            let emptied = !nothing_gone && tab.follow_names(change, names) && tab.text.is_empty();
            tab.retarget(after);
            tab.renumber(change, names);
            emptied
        };
        let mut emptied = Vec::new();
        for tab in &mut self.tabs {
            if follow(tab) {
                emptied.push(tab.id);
            }
        }
        follow(&mut self.blank);
        self.closed.retain_mut(|(_, tab)| !follow(tab));
        for id in emptied {
            if let Some(at) = self.index(id) {
                let tab = self.tabs.remove(at);
                self.blank_after(&tab);
                self.active = self.active.filter(|active| *active != id);
            }
        }
        self.blank.retarget(after);
        if was_shown || !nothing_gone {
            let now = |name: &String| names.now(name).filter(|name| after.glyph(name).is_some()).map(str::to_string);
            self.select(self.selected.iter().filter_map(now).collect());
            self.anchor = self.anchor.as_ref().and_then(now);
            if let Some(set) = &self.set {
                let carried: Vec<String> = set.iter().filter_map(now).collect();
                if **set != carried {
                    self.set = Some(Shared::new(carried));
                }
            }
        }
    }
}

/// Whether `after` has every glyph of `before` under its name, with every layer.
fn has_all(before: &Font, after: &Font) -> bool {
    let (old, new) = (before.glyphs.as_arcs(), after.glyphs.as_arcs());
    let has = |(at, glyph): (usize, &Arc<Glyph>)| {
        // Most glyphs keep their place, which saves looking them up.
        let now = new.get(at).filter(|now| Arc::ptr_eq(now, glyph) || now.name == glyph.name).or_else(|| after.glyph(&glyph.name));
        now.is_some_and(|now| {
            let same = |(at, layer): (usize, &Layer)| {
                now.layers.get(at).is_some_and(|now| now.id == layer.id) || now.layers.iter().any(|now| now.id == layer.id)
            };
            Arc::ptr_eq(now, glyph) || glyph.layers.iter().enumerate().all(same)
        })
    };
    std::ptr::eq(old, new) || old.iter().enumerate().all(has)
}
