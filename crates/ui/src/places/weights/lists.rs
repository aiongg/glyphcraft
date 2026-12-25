//! The left pane: the masters, the styles and the axes of the font as three lists (cards W1 to W3), with what adds, copies,
//! orders and deletes them. Properties shows the values of the row that is selected.
//!
//! What is selected follows what one looks at, the held place on the axes, and the other way round: a master or style that
//! is picked is held. While one looks at a place where nothing lies, the last one stays selected.

use std::rc::Rc;
use std::sync::Arc;

use craft::ui::runtime::commands::CommandRef;
use craft::ui::runtime::env::{Env, WordSet as _};
use egui::{Key, Rect, Stroke, Ui, Vec2, pos2, vec2};
use glyphcraft_engine::cmd::variation_tools::usual_places;
use glyphcraft_model::Font;
use glyphcraft_model::axes::{self, Mapping};
use glyphcraft_model::pinned::intermediate_location;
use serde_json::{Value, json};

use super::add::{self, Sides, Which};
use super::axis::{APART, Axis};
use super::edit::{batch, step};
use super::family::{self, Family};
use super::{Mode, Weights, WeightsWords, fill, names, step_name};
use crate::places::PlaceCx;
use crate::places::kit::panel::{HeadIcon, MenuRow, Row, RowTurn, Section, body_and_foot, foot, list, tabs};
use crate::places::kit::{self, Icon, number};
use crate::places::shared::doc::Doc;
use crate::places::shared::scripts;
use crate::places::shared::stand::Stand;
use crate::places::shared::weights::Weight;
use crate::places::tokens::{Look, part};
use crate::places::used::{self, Thing};

craft::ui::words! {
    /// The words of the lists of the screen Masters.
    pub struct MastersWords {
        masters: "glyphcraftMastersScreen.masters" = "Masters";
        styles: "glyphcraftMastersScreen.styles" = "Styles";
        axes: "glyphcraftMastersScreen.axes" = "Axes";
        properties: "glyphcraftMastersScreen.properties" = "Properties";
        menu: "glyphcraftMastersScreen.menu" = "Panel Menu";
        add_master: "glyphcraftMastersScreen.addMaster" = "Add Master…";
        add_style: "glyphcraftMastersScreen.addStyle" = "Add Style…";
        add_axis: "glyphcraftMastersScreen.addAxis" = "Add Axis…";
        /// Adds a master or a style at the place one looks at.
        here: "glyphcraftMastersScreen.here" = "Here: {name}";
        from_font: "glyphcraftMastersScreen.fromFont" = "Add Master from Font…";
        duplicate: "glyphcraftMastersScreen.duplicate" = "Duplicate Master";
        /// What the copy of a master is called.
        copy_of: "glyphcraftMastersScreen.copyOf" = "{name} Copy";
        distribute: "glyphcraftMastersScreen.distribute" = "Distribute Weights Evenly";
        create_styles: "glyphcraftMastersScreen.createStyles" = "Create Styles from Axes";
        cross_axis: "glyphcraftMastersScreen.crossAxis" = "Cross-Axis Mappings…";
        rename_master: "glyphcraftMastersScreen.renameMaster" = "Rename Master";
        delete_master: "glyphcraftMastersScreen.deleteMaster" = "Delete Master";
        delete_style: "glyphcraftMastersScreen.deleteStyle" = "Delete Style";
        delete_axis: "glyphcraftMastersScreen.deleteAxis" = "Delete Axis";
        order_styles: "glyphcraftMastersScreen.orderStyles" = "Reorder Styles";
        exported: "glyphcraftMastersScreen.exported" = "Exported";
        not_exported: "glyphcraftMastersScreen.notExported" = "Not exported";
        hide_axis: "glyphcraftMastersScreen.hideAxis" = "Hide Axis in Apps";
        show_axis: "glyphcraftMastersScreen.showAxis" = "Show Axis in Apps";
        weight: "glyphcraftMastersScreen.weight" = "Weight";
        width: "glyphcraftMastersScreen.width" = "Width";
        slant: "glyphcraftMastersScreen.slant" = "Slant";
        italic: "glyphcraftMastersScreen.italic" = "Italic";
        optical: "glyphcraftMastersScreen.optical" = "Optical size";
        other_axis: "glyphcraftMastersScreen.otherAxis" = "Other…";
        sample_text: "glyphcraftMastersScreen.sampleText" = "Sample text";
        /// The rows of the middle, for those who hear them.
        master_row: "glyphcraftMastersScreen.masterRow" = "Master {name}";
        style_row: "glyphcraftMastersScreen.styleRow" = "Style {name}";
        map: "glyphcraftMastersScreen.map" = "Map";
        /// A master or a style on the map.
        on_map: "glyphcraftMastersScreen.onMap" = "{name} on map";
        no_styles: "glyphcraftMastersScreen.noStyles" = "No styles";
        /// The axes of the map, in a font with more than two.
        across: "glyphcraftMastersScreen.across" = "Horizontal axis";
        up: "glyphcraftMastersScreen.up" = "Vertical axis";
        open: "glyphcraftMastersScreen.open" = "Open in Edit";
    }
}

/// Most rows a list has.
const MAX_ROWS: usize = 400;
/// The room of the letter before a name, and its size.
const LETTER: f32 = 26.0;
const LETTER_SIZE: f32 = 24.0;
/// How far from its master a copy may go to find a free place, in design units.
const FAR: u32 = 100;

/// The lists.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Tab {
    #[default]
    Masters,
    Styles,
    Axes,
}

impl Tab {
    const ALL: [Tab; 3] = [Tab::Masters, Tab::Styles, Tab::Axes];

    /// The name it is kept and opened under.
    pub fn id(self) -> &'static str {
        match self {
            Tab::Masters => "masters",
            Tab::Styles => "styles",
            Tab::Axes => "axes",
        }
    }

    pub fn of(id: &str) -> Option<Tab> {
        Tab::ALL.into_iter().find(|tab| tab.id() == id)
    }
}

/// A master by its id, or a style by its place among the font's instances.
#[derive(Clone, Debug, Hash, PartialEq, Eq)]
pub enum Pick {
    Master(String),
    Style(usize),
}

/// A row of the masters or of the styles.
#[derive(Debug)]
pub struct Listed {
    pub pick: Pick,
    /// Where it lies in design units, as its row says it.
    quiet: String,
    /// Its name, its place on the axes, and what it is drawn from.
    pub weight: Weight,
    exports: bool,
}

/// The masters and the styles of a font, in its own order.
#[derive(Debug, Default)]
pub struct Listing {
    pub masters: Vec<Listed>,
    pub styles: Vec<Listed>,
}

impl Listing {
    fn read(cx: &mut PlaceCx<'_>) -> Listing {
        let doc = Rc::clone(&cx.view.doc);
        let font = &doc.font;
        // The value of a place, never the coordinate of its drawings.
        let maps: Vec<Mapping> = (0..font.axes.len()).map(|i| axes::mapping(font, i)).collect();
        let quiet = |location: &[f64]| location.iter().zip(&maps).map(|(v, map)| number(map.to_user(*v))).collect::<Vec<_>>().join(" \u{b7} ");
        let row = |pick: Pick, name: &str, location: Vec<f64>, drawn: Option<String>, blend: Vec<(String, f64)>, exports: bool| {
            let name = if name.trim().is_empty() { "–" } else { name }.to_string();
            Listed { pick, quiet: quiet(&location), weight: Weight { name, location, drawn, along: 0.0, blend }, exports }
        };
        let mut out = Listing::default();
        for master in font.masters.iter().take(MAX_ROWS) {
            let id = &master.id;
            let blend = vec![(id.clone(), 1.0)];
            out.masters.push(row(
                Pick::Master(id.clone()),
                font.master_name(master),
                family::full(font, &master.location),
                Some(id.clone()),
                blend,
                true,
            ));
        }
        // Without axes a style belongs to the drawing of its name.
        let family = font.axes.is_empty().then(|| Family::read(&doc));
        for (i, instance) in font.instances.iter().enumerate().filter(|(_, i)| i.kind.is_none()).take(MAX_ROWS) {
            let location = family::full(font, &instance.location);
            let drawn = match &family {
                Some(family) => family.styles.iter().find(|s| s.instance == Some(i)).and_then(|s| s.weight.drawn.clone()),
                None => out.masters.iter().find(|m| family::same(&m.weight.location, &location)).and_then(|m| m.weight.drawn.clone()),
            };
            let blend = match &drawn {
                Some(id) => vec![(id.clone(), 1.0)],
                None => cx.blend(&location),
            };
            out.styles.push(row(Pick::Style(i), family::name_of(instance), location, drawn, blend, instance.exports));
        }
        out
    }

    pub fn of(&self, pick: &Pick) -> Option<&Listed> {
        let rows = if matches!(pick, Pick::Master(_)) { &self.masters } else { &self.styles };
        rows.iter().find(|row| row.pick == *pick)
    }
}

/// Whether what lies at `row` is what one looks at while `held` is held.
fn stands_at(row: &Weight, held: &Weight) -> bool {
    if held.location.is_empty() { row.drawn.is_some() && row.drawn == held.drawn } else { family::same(&row.location, &held.location) }
}

/// A row that a person selected, or that was selected for them.
///
/// It counts while the same font shows, has the row, and one stands where one stood then, whatever else lies there. A change
/// of the font that takes one along to another place is no going elsewhere. [`Lists::keep_up`] drops it as soon as one of
/// these no longer holds, so that it doesn't count again when one comes back.
struct Picked {
    row: Pick,
    doc: u64,
    /// Where one stood, and the font as it was then.
    from: Stand,
    font: Arc<Font>,
}

impl Picked {
    fn now(row: Pick, cx: &PlaceCx<'_>) -> Picked {
        Picked { row, doc: cx.view.doc.id, from: cx.stand(), font: Arc::clone(&cx.view.doc.font) }
    }

    /// Whether it still counts.
    fn holds(&self, cx: &PlaceCx<'_>, listing: &Listing) -> bool {
        let font = &cx.view.doc.font;
        let stays = || {
            let now = cx.stand();
            now == self.from || (!Arc::ptr_eq(&self.font, font) && self.from.carried(&self.font, font).settled(font) == now.settled(font))
        };
        // Whoever goes elsewhere ends an open change first.
        self.doc == cx.view.doc.id && listing.of(&self.row).is_some() && (cx.changing() || stays())
    }
}

/// What the lists keep from pass to pass.
#[derive(Default)]
pub struct Lists {
    pub tab: Tab,
    /// The rows that are selected.
    pub master: Option<String>,
    pub style: usize,
    pub axis: usize,
    /// The font they were read from.
    read: Option<(Arc<Font>, Rc<Listing>)>,
    /// The letter before the names, for one state of the font.
    letter: Option<(Arc<Font>, Option<Arc<str>>)>,
    /// The master and the style that were picked. A list without one follows the place.
    master_pick: Option<Picked>,
    style_pick: Option<Picked>,
    /// The font and its masters when one was to come: the new one is selected once it is there.
    before: Option<(u64, Vec<String>)>,
    /// The place of a style that was to come.
    next: Option<Vec<f64>>,
    /// The row that is dragged to another place in its list.
    dragged: Option<usize>,
    /// The master that gets another name, and whether the field for it had the keyboard already.
    renaming: Option<(String, bool)>,
    /// The middle scrolls to the row that is selected.
    pub follow: bool,
}

/// What a person did with a row.
enum Turn {
    Pick(Pick, bool),
    Axis(usize),
    Export(usize, bool),
    Hidden(usize, bool),
    /// The row goes from one place in its list to another, counted without it.
    Order(usize, usize),
    /// A master gets this name.
    Rename(String, String),
}

impl Lists {
    /// The masters and styles of the font as it is now, once what is selected goes by where one stands now. Whatever shows a
    /// selected row or acts on it reads the lists first.
    pub fn read(&mut self, cx: &mut PlaceCx<'_>) -> Rc<Listing> {
        let listing = self.listing(cx);
        self.keep_up(cx, &listing);
        listing
    }

    /// The masters and styles of the font as it is now.
    pub(super) fn listing(&mut self, cx: &mut PlaceCx<'_>) -> Rc<Listing> {
        let font = Arc::clone(&cx.view.doc.font);
        let same = |a: &Font, b: &Font| {
            Arc::ptr_eq(&a.masters, &b.masters)
                && Arc::ptr_eq(&a.instances, &b.instances)
                && Arc::ptr_eq(&a.axes, &b.axes)
                && Arc::ptr_eq(&a.info, &b.info)
        };
        if let Some((_, listing)) = self.read.as_ref().filter(|(seen, _)| same(seen, &font)) {
            return Rc::clone(listing);
        }
        let listing = Rc::new(Listing::read(cx));
        self.read = Some((font, Rc::clone(&listing)));
        listing
    }

    /// The letter that stands for the font.
    pub fn letter(&mut self, doc: &Doc) -> Option<Arc<str>> {
        match &self.letter {
            Some((font, letter)) if Arc::ptr_eq(font, &doc.font) => letter.clone(),
            _ => {
                let letter = scripts::plain_letter(doc);
                self.letter = Some((Arc::clone(&doc.font), letter.clone()));
                letter
            }
        }
    }

    /// The row that is selected in the front list.
    pub fn picked(&self) -> Option<Pick> {
        match self.tab {
            Tab::Masters => self.master.clone().map(Pick::Master),
            Tab::Styles => Some(Pick::Style(self.style)),
            Tab::Axes => None,
        }
    }

    /// The row that is selected in the front list, for the key Delete.
    pub(super) fn thing(&self, font: &Font) -> Thing {
        match self.tab {
            Tab::Masters => Thing::of(("master", &self.master)),
            Tab::Styles => Thing::of(("style", self.style, font.instances.get(self.style).map(|style| &style.name))),
            Tab::Axes => Thing::of(("axis", self.axis, font.axes.get(self.axis).map(|axis| &axis.tag))),
        }
    }

    /// Selects what lies where one looks, but for a row that was picked there, and what was to come once it is there.
    fn keep_up(&mut self, cx: &mut PlaceCx<'_>, listing: &Listing) {
        let doc = Rc::clone(&cx.view.doc);
        self.axis = self.axis.min(doc.font.axes.len().saturating_sub(1));
        for pick in [&mut self.master_pick, &mut self.style_pick] {
            *pick = pick.take().filter(|pick| pick.holds(cx, listing));
            // While a change is open the pick keeps the place and the font of its beginning, which each preview starts from.
            if let Some(pick) = pick.as_mut().filter(|_| !cx.changing()) {
                (pick.from, pick.font) = (cx.stand(), Arc::clone(&doc.font));
            }
        }
        let (master, style) = (self.master_pick.is_some(), self.style_pick.is_some());
        if let Some(held) = cx.view.weight() {
            let there = |row: &&Listed| stands_at(&row.weight, held);
            // Of several masters at one spot it is the one that one stands at.
            let own = |row: &&Listed| row.weight.drawn == held.drawn;
            let masters = || listing.masters.iter().filter(there);
            let stays = self.master.as_ref().and_then(|id| listing.of(&Pick::Master(id.clone()))).is_some_and(|row| there(&row) && own(&row));
            if !master
                && !stays
                && let Some(id) = masters().find(own).or_else(|| masters().next()).and_then(|row| row.weight.drawn.clone())
            {
                self.master = Some(id);
            }
            if !style
                && listing.of(&Pick::Style(self.style)).is_none_or(|row| !there(&row))
                && let Some(Pick::Style(i)) = listing.styles.iter().find(there).map(|row| &row.pick)
            {
                self.style = *i;
            }
        }
        if self.master.as_ref().is_none_or(|id| doc.font.master(id).is_err()) {
            self.master = axes::origin(&doc.font).or(doc.font.masters.first()).map(|m| m.id.clone());
        }
        if listing.of(&Pick::Style(self.style)).is_none() {
            // One that is gone leaves the selection to the one before it.
            let near = listing.styles.iter().rev().find(|row| matches!(row.pick, Pick::Style(i) if i <= self.style)).or(listing.styles.first());
            self.style = near.map_or(0, |row| if let Pick::Style(i) = row.pick { i } else { 0 });
        }
        if let Some((id, before)) = &self.before {
            let new = doc.font.masters.iter().find(|m| !before.contains(&m.id)).map(|m| m.id.clone());
            if *id != doc.id {
                self.before = None;
            } else if let Some(new) = new {
                self.before = None;
                self.pick(cx, &Pick::Master(new), listing);
            }
        }
        if let Some(place) = &self.next
            && let Some(pick) = listing.styles.iter().find(|row| family::same(&row.weight.location, place)).map(|row| row.pick.clone())
        {
            self.next = None;
            self.pick(cx, &pick, listing);
        }
    }

    /// Selects the row of the master `id` and moves nothing.
    pub(super) fn mark(&mut self, id: &str, cx: &PlaceCx<'_>) {
        self.master = Some(id.to_string());
        self.master_pick = Some(Picked::now(Pick::Master(id.to_string()), cx));
    }

    /// Nothing is picked any more: both lists follow the place.
    pub(super) fn let_go(&mut self) {
        (self.master_pick, self.style_pick) = (None, None);
    }

    /// Where the row of the front list lies that a person selected, which need not be where one stands. Properties shows that
    /// row and Open opens it, as the other commands act on it. `None` where only the place counts. Between masters that leaves
    /// the row last selected marked: Rename, Duplicate and Trash act on that one, while Properties and Open are of the place.
    pub(super) fn selected(&mut self, cx: &mut PlaceCx<'_>) -> Option<Stand> {
        let listing = self.read(cx);
        let pick = match self.tab {
            Tab::Masters => self.master_pick.as_ref()?,
            Tab::Styles => self.style_pick.as_ref()?,
            Tab::Axes => return None,
        };
        listing.of(&pick.row).map(|row| Stand::of(&row.weight).settled(&cx.view.doc.font))
    }

    /// Selects a master or a style, and holds its place.
    pub fn pick(&mut self, cx: &mut PlaceCx<'_>, pick: &Pick, listing: &Listing) {
        match pick {
            Pick::Master(id) => (self.tab, self.master) = (Tab::Masters, Some(id.clone())),
            Pick::Style(i) => (self.tab, self.style) = (Tab::Styles, *i),
        }
        let Some(row) = listing.of(pick) else { return };
        cx.move_to(Stand::of(&row.weight));
        let now = Some(Picked::now(pick.clone(), cx));
        (self.master_pick, self.style_pick) = if let Pick::Master(_) = pick { (now, None) } else { (None, now) };
    }

    /// The rows of the front list.
    fn rows(&mut self, ui: &mut Ui, cx: &PlaceCx<'_>, listing: &Listing, words: &MastersWords) -> Option<Turn> {
        let look = Look::of(ui);
        let letter = self.letter(&cx.view.doc);
        let (ink, em) = (cx.ink, cx.view.em() as f32);
        let picked = self.picked();
        let mut turn = None;
        let mut places: Vec<Rect> = Vec::new();
        let rows: &[Listed] = match self.tab {
            Tab::Masters => &listing.masters,
            Tab::Styles => &listing.styles,
            Tab::Axes => &[],
        };
        for (nth, listed) in rows.iter().enumerate() {
            if let Pick::Master(id) = &listed.pick
                && let Some((_, held)) = self.renaming.as_mut().filter(|(named, _)| named == id)
            {
                let rect = ui.allocate_space(vec2(ui.available_width(), part::row())).1;
                places.push(rect);
                let (field, now) = (ui.scope_id().with(("masters.name", id)), listed.weight.name.as_str());
                let out = kit::typed(ui, rect, field, words.rename_master.as_str(), now, "", !*held);
                let over = out.escaped || (*held && !out.has_focus) || (out.has_focus && kit::typing_ended(ui.ctx()));
                // The menu one came from takes the keyboard away once more.
                *held |= out.has_focus && !kit::menu_left(ui.ctx());
                let entered = out.entered.is_some();
                if let Some(name) = out.entered.map(|name| name.trim().to_string()).filter(|name| !name.is_empty()) {
                    turn = Some(Turn::Rename(id.clone(), name));
                }
                if over || entered {
                    self.renaming = None;
                }
                continue;
            }
            let on = picked.as_ref() == Some(&listed.pick);
            let drawn = letter.as_ref().map(|name| cx.view.shown_at(&listed.weight, name));
            let paint = |ui: &Ui, rect: Rect| {
                let Some((drawn, instead)) = &drawn else { return };
                let colour = if instead.is_some() { look.pale } else { look.ink };
                let scale = LETTER_SIZE / em;
                let at = pos2(rect.center().x - drawn.width as f32 * scale / 2.0, rect.center().y + LETTER_SIZE * 0.26);
                ink.letter(ui.painter(), drawn, at, scale, colour);
            };
            let mut row = Row::new((self.tab.id(), nth), &listed.weight.name).paint(LETTER, &paint).quiet(&listed.quiet).on(on);
            if let Pick::Style(_) = listed.pick {
                let (icon, name) =
                    if listed.exports { (Icon::Export, words.exported.as_str()) } else { (Icon::ExportOff, words.not_exported.as_str()) };
                row = row.grip().icons(vec![HeadIcon::new("export", icon, name)]);
                if !listed.exports && !on && !ui.rect_contains_pointer(next_row(ui)) {
                    row = row.sign(Icon::ExportOff, look.quiet, name);
                }
            }
            let (response, did) = row.show(ui);
            places.push(response.rect);
            if response.drag_started() {
                self.dragged = Some(nth);
            }
            turn = match (did, &listed.pick) {
                (Some(RowTurn::Icon(_)), Pick::Style(i)) => Some(Turn::Export(*i, !listed.exports)),
                (Some(RowTurn::Press(_)), pick) => Some(Turn::Pick(pick.clone(), false)),
                (Some(RowTurn::Open), pick) => Some(Turn::Pick(pick.clone(), true)),
                _ => turn,
            };
        }
        if self.tab == Tab::Axes {
            for (i, axis) in cx.view.doc.font.axes.iter().enumerate() {
                let (icon, name) = if axis.hidden { (Icon::EyeOff, words.show_axis.as_str()) } else { (Icon::Seen, words.hide_axis.as_str()) };
                let on = i == self.axis;
                let mut row = Row::new(("axes", i), &axis.name).grip().icon(Icon::Axis).quiet(&axis.tag).on(on);
                row = row.icons(vec![HeadIcon::new("hidden", icon, name)]);
                if axis.hidden && !on && !ui.rect_contains_pointer(next_row(ui)) {
                    row = row.sign(Icon::EyeOff, look.quiet, name);
                }
                let (response, did) = row.show(ui);
                places.push(response.rect);
                if response.drag_started() {
                    self.dragged = Some(i);
                }
                turn = match did {
                    Some(RowTurn::Icon(_)) => Some(Turn::Hidden(i, !axis.hidden)),
                    Some(RowTurn::Press(_) | RowTurn::Open) => Some(Turn::Axis(i)),
                    _ => turn,
                };
            }
        }
        self.drag(ui, &places).or(turn)
    }

    /// A row that is dragged: a line shows where it goes. Escape leaves it where it was.
    fn drag(&mut self, ui: &Ui, places: &[Rect]) -> Option<Turn> {
        let from = self.dragged.filter(|from| *from < places.len())?;
        if ui.input(|i| i.key_pressed(Key::Escape)) {
            self.dragged = None;
            ui.ctx().stop_dragging();
            return None;
        }
        let (at, down) = ui.input(|i| (i.pointer.latest_pos(), i.pointer.primary_down()));
        let Some(at) = at else {
            self.dragged = None;
            return None;
        };
        let gap = places.iter().filter(|rect| at.y > rect.center().y).count();
        let to = if gap > from { gap - 1 } else { gap };
        let line = places.get(gap).map(|rect| (rect.x_range(), rect.top())).or(places.last().map(|rect| (rect.x_range(), rect.bottom())));
        if let Some((across, y)) = line.filter(|_| to != from) {
            ui.painter().hline(across, y, Stroke::new(2.0, Look::of(ui).hold));
        }
        if down {
            return None;
        }
        self.dragged = None;
        (to != from).then_some(Turn::Order(from, to))
    }
}

/// The room of the row that comes next, as wide as it can be pressed.
fn next_row(ui: &Ui) -> Rect {
    Rect::from_min_size(ui.cursor().min, vec2(ui.available_width(), part::row())).expand2(vec2(part::SIDE, 0.0))
}

/// What a row of the menu that adds a master or a style stands for.
fn adds(which: (Which, Sides)) -> &'static str {
    match which {
        (Which::Heavier, Sides::Give) => "heavier",
        (Which::Heavier, Sides::Stay) => "heavier.sides",
        (Which::Lighter, Sides::Give) => "lighter",
        (Which::Lighter, Sides::Stay) => "lighter.sides",
        (Which::Between, _) => "between",
    }
}

fn added(id: &str) -> Option<(Which, Sides)> {
    let kinds = [(Which::Heavier, Sides::Give), (Which::Heavier, Sides::Stay), (Which::Lighter, Sides::Give), (Which::Lighter, Sides::Stay)];
    kinds.into_iter().chain([(Which::Between, Sides::Give)]).find(|which| adds(*which) == id)
}

/// The usual axes, by their tags.
fn usual(words: &MastersWords) -> [(&'static str, &str); 5] {
    [
        ("wght", words.weight.as_str()),
        ("wdth", words.width.as_str()),
        ("opsz", words.optical.as_str()),
        ("slnt", words.slant.as_str()),
        ("ital", words.italic.as_str()),
    ]
}

/// Where a copy of the master at `location` goes: a step beside it on the axis of the weights, towards the other masters
/// where it is the last one. Two masters at one place, or a master where a letter has a drawing for a place between
/// masters, would leave nothing between them.
fn beside(doc: &Doc, location: &[f64]) -> Option<(String, f64)> {
    let font = &doc.font;
    let index = doc.along.or((!font.axes.is_empty()).then_some(0))?;
    let tag = font.axes.get(index)?.tag.clone();
    let at = axes::design_value(location, index);
    let values = || font.masters.iter().map(|m| axes::design_value(&m.location, index));
    let way = if values().any(|v| v < at - APART) && !values().any(|v| v > at + APART) { -1.0 } else { 1.0 };
    let place = |v: f64| location.iter().enumerate().map(|(i, own)| if i == index { v } else { *own }).collect::<Vec<_>>();
    let mut held: Vec<Vec<f64>> = font.masters.iter().map(|m| family::full(font, &m.location)).collect();
    let between = font.glyphs.iter().flat_map(|g| &g.layers).filter(|l| !l.is_master_layer());
    held.extend(between.filter_map(|l| intermediate_location(font, l)));
    let taken = |v: f64| held.iter().any(|h| family::same(h, &place(v)));
    (1..=FAR).map(|n| at + way * f64::from(n)).find(|v| !taken(*v)).map(|v| (tag, v))
}

impl Weights {
    /// The left pane of the screen.
    pub(super) fn lists_pane(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>) {
        let words = Env::of(ui).words::<MastersWords>();
        let shared = Env::of(ui).words::<WeightsWords>();
        let listing = self.lists.read(cx);
        ui.spacing_mut().item_spacing = Vec2::ZERO;
        let menu = self.menu(cx, &listing, &words, &shared);
        let titles = [words.masters.as_str(), words.styles.as_str(), words.axes.as_str()];
        let front = Tab::ALL.iter().position(|tab| *tab == self.lists.tab).unwrap_or_default();
        let (tab, row) = tabs(ui, cx.slot.with("masters.tabs"), &titles, front, (words.menu.as_str(), &menu));
        if let Some(tab) = tab.and_then(|i| Tab::ALL.get(i)) {
            self.lists.tab = *tab;
            (self.lists.dragged, self.lists.renaming) = (None, None);
        }
        let (left, right) = self.foot(cx, &listing, &words, &shared);
        let lists = &mut self.lists;
        let id = ("masters", lists.tab.id());
        let (turn, pressed) = body_and_foot(
            ui,
            id,
            |ui| Section::bare(ui, "masters.list", |ui| list(ui, |ui| lists.rows(ui, cx, &listing, &words))),
            |ui| foot(ui, left, right),
        );
        if let Some(turn) = turn {
            let picks = matches!(turn, Turn::Pick(..) | Turn::Axis(_));
            self.turn(cx, turn, &listing);
            if picks {
                used::picks(ui.ctx(), self.lists.thing(&cx.view.doc.font));
            }
        }
        if let Some(id) = row.or(pressed) {
            self.act(cx, id, &listing, &shared);
        }
    }

    /// The head of Properties. Its menu does what the lists do with the row that is selected.
    pub(super) fn properties_head(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>) {
        let words = Env::of(ui).words::<MastersWords>();
        let shared = Env::of(ui).words::<WeightsWords>();
        let listing = self.lists.read(cx);
        let open = MenuRow::new("open", words.open.as_str()).key("D");
        let rows = match self.lists.tab {
            Tab::Masters => {
                let none = self.lists.master.is_none();
                let rename = MenuRow::new("rename", words.rename_master.as_str()).off(none);
                vec![rename, MenuRow::new("copy", words.duplicate.as_str()).off(none), MenuRow::Line, open]
            }
            Tab::Styles => vec![open],
            Tab::Axes => vec![MenuRow::new("cross", words.cross_axis.as_str()).off(cx.view.doc.font.axes.is_empty())],
        };
        let (_, picked) = tabs(ui, cx.slot.with("masters.properties"), &[words.properties.as_str()], 0, (words.menu.as_str(), &rows));
        if let Some(id) = picked {
            self.act(cx, id, &listing, &shared);
        }
    }

    fn turn(&mut self, cx: &mut PlaceCx<'_>, turn: Turn, listing: &Listing) {
        self.finish(cx);
        match turn {
            Turn::Pick(pick, open) => {
                self.lists.pick(cx, &pick, listing);
                self.lists.follow = true;
                if open {
                    let seen = self.as_seen(cx);
                    cx.open_in_edit(seen);
                }
            }
            Turn::Axis(i) => self.lists.axis = i,
            Turn::Export(i, on) => cx.run("font.instance.setActive", json!({ "instances": [{ "index": i }], "active": on })),
            Turn::Hidden(i, hidden) => cx.run("font.axes.set", json!({ "axis": i, "hidden": hidden })),
            Turn::Order(from, to) if self.lists.tab == Tab::Axes => {
                let mut order: Vec<usize> = (0..cx.view.doc.font.axes.len()).filter(|i| *i != from).collect();
                order.insert(to.min(order.len()), from);
                self.lists.axis = to;
                cx.run("font.axes.reorder", json!({ "order": order }));
            }
            Turn::Order(from, to) => {
                let at = |nth: usize| listing.styles.get(nth).and_then(|row| if let Pick::Style(i) = row.pick { Some(i) } else { None });
                // The place in the font, which may have settings of variable fonts between the styles.
                let Some((from, there)) = at(from).zip(at(to)) else { return };
                // The dragged one is selected, though one stands elsewhere.
                (self.lists.style, self.lists.style_pick) = (there, Some(Picked::now(Pick::Style(there), cx)));
                let params = json!({ "instances": [{ "index": from }], "toIndex": there });
                cx.edit(batch(MastersWords::english().order_styles.as_str(), vec![step("font.instance.reorder", params)]));
            }
            Turn::Rename(id, name) => {
                let params = json!({ "masters": [{ "id": id }], "name": name });
                cx.edit(batch(MastersWords::english().rename_master.as_str(), vec![step("font.master.set", params)]));
            }
        }
    }

    /// The rows behind the three dots.
    fn menu(&mut self, cx: &PlaceCx<'_>, listing: &Listing, words: &MastersWords, shared: &WeightsWords) -> Vec<MenuRow> {
        let doc = &cx.view.doc;
        let mut rows = match self.lists.tab {
            Tab::Masters => {
                vec![MenuRow::new("rename", words.rename_master.as_str()), MenuRow::Line, MenuRow::new("font", words.from_font.as_str())]
            }
            Tab::Styles => vec![
                MenuRow::new("even", words.distribute.as_str()).off(!spreads(doc, listing)),
                MenuRow::new("create", words.create_styles.as_str()).off(from_axes(doc).is_empty()),
            ],
            Tab::Axes => vec![MenuRow::new("cross", words.cross_axis.as_str()).off(doc.font.axes.is_empty())],
        };
        // The views of one glyph and of a word stay until their work stands in this screen.
        rows.extend([MenuRow::Line, MenuRow::new("open", words.open.as_str()).key("D")]);
        rows.extend([MenuRow::Line, MenuRow::new("letter", shared.letter.as_str()), MenuRow::new("word", shared.word.as_str())]);
        rows
    }

    /// The icons of the bottom row, at its left and at its right.
    fn foot<'w>(
        &mut self,
        cx: &PlaceCx<'_>,
        listing: &Listing,
        words: &'w MastersWords,
        shared: &WeightsWords,
    ) -> (Vec<HeadIcon<'w>>, Vec<HeadIcon<'w>>) {
        let doc = &cx.view.doc;
        let thing = self.lists.thing(&doc.font);
        let held = cx.view.weight;
        let choices = |between: bool| {
            let all = add::choices(doc, held, shared).into_iter();
            all.filter(move |((which, _), _)| (*which == Which::Between) == between).map(|(which, text)| MenuRow::new(adds(which), text))
        };
        match self.lists.tab {
            Tab::Masters => {
                let mut rows: Vec<MenuRow> = choices(false).collect();
                let between = add::choices(doc, held, shared).into_iter().find(|((which, _), _)| *which == Which::Between);
                rows.extend(between.map(|(_, text)| MenuRow::new("between.master", text)));
                rows.extend(calculated(cx, listing).map(|row| MenuRow::new("here", fill(words.here.as_str(), "name", &row.weight.name))));
                let family = self.family(cx);
                let bare = bare_place(cx, &family);
                rows.extend(bare.map(|(name, _)| MenuRow::new("here.master", fill(words.here.as_str(), "name", &name))));
                rows.extend([MenuRow::Line, MenuRow::new("font", words.from_font.as_str())]);
                let left = vec![
                    HeadIcon::new("add", Icon::Plus, words.add_master.as_str()).rows(rows),
                    HeadIcon::new("copy", Icon::Copy, words.duplicate.as_str()).off(self.lists.master.is_none()),
                ];
                let stays = self.lists.master.as_ref().is_none_or(|id| !master_goes(doc, id));
                (left, vec![HeadIcon::new("delete", Icon::Trash, words.delete_master.as_str()).key("Del").off(stays).deletes(thing)])
            }
            Tab::Styles => {
                let mut rows: Vec<MenuRow> = choices(true).collect();
                let family = self.family(cx);
                if let Some((name, _)) = add::here(&cx.view.doc, &family, held) {
                    rows.push(MenuRow::new("style", fill(words.here.as_str(), "name", &name)));
                }
                let none = rows.is_empty();
                let left = vec![
                    HeadIcon::new("add", Icon::Plus, words.add_style.as_str()).rows(rows).off(none),
                    HeadIcon::new("even", Icon::DistributeH, words.distribute.as_str()).off(!spreads(&cx.view.doc, listing)),
                ];
                let stays = listing.of(&Pick::Style(self.lists.style)).is_none();
                (left, vec![HeadIcon::new("delete", Icon::Trash, words.delete_style.as_str()).key("Del").off(stays).deletes(thing)])
            }
            Tab::Axes => {
                let lacks = usual(words).into_iter().filter(|(tag, _)| doc.font.axes.iter().all(|a| a.tag != *tag));
                let mut rows: Vec<MenuRow> = lacks.map(|(tag, name)| MenuRow::new(tag, name)).collect();
                rows.extend([MenuRow::Line, MenuRow::new("axis", words.other_axis.as_str())]);
                let left = vec![HeadIcon::new("add", Icon::Plus, words.add_axis.as_str()).rows(rows)];
                (left, vec![HeadIcon::new("delete", Icon::Trash, words.delete_axis.as_str()).key("Del").off(doc.font.axes.is_empty()).deletes(thing)])
            }
        }
    }

    /// Does what an icon of the bottom row or a row of a menu stands for.
    fn act(&mut self, cx: &mut PlaceCx<'_>, id: &'static str, listing: &Listing, shared: &WeightsWords) {
        self.finish(cx);
        // The names of undo steps, and those written into the font.
        let english = MastersWords::english();
        let doc = Rc::clone(&cx.view.doc);
        if let Some(which) = added(id) {
            self.add(cx, which);
            return;
        }
        match id {
            "here" => {
                if let Some(Pick::Style(i)) = calculated(cx, listing).map(|row| &row.pick) {
                    self.expect_master(&doc);
                    cx.run("font.instance.toMaster", json!({ "instance": { "index": i } }));
                }
            }
            "here.master" => {
                let family = self.family(cx);
                if let Some((name, command)) = bare_place(cx, &family) {
                    self.expect_master(&doc);
                    cx.edit(add::drawn(&command, &name));
                }
            }
            "between.master" => match add::ready(&cx.view, (Which::Between, Sides::Give), cx.view.weight, &self.stems, &cx.app.tongue) {
                Some(Ok((plan, command))) => {
                    self.expect_master(&doc);
                    cx.edit(add::drawn(&command, &plan.name));
                }
                Some(Err(why)) => cx.say(why),
                None => {}
            },
            "font" => {
                self.expect_master(&doc);
                cx.run("dialog.open", json!({ "dialog": "fontInfo.addOtherFont", "params": {} }));
            }
            "rename" => {
                self.lists.tab = Tab::Masters;
                self.lists.renaming = self.lists.master.clone().map(|id| (id, false));
            }
            "copy" => self.duplicate(cx, &doc),
            "delete" => self.delete(cx, &doc, shared),
            "style" => {
                let family = self.family(cx);
                if let Some((_, command)) = add::here(&doc, &family, cx.view.weight) {
                    self.lists.next = cx.view.weight().map(|w| w.location.clone());
                    cx.edit(command);
                }
            }
            "even" => {
                let letter = self.lists.letter(&doc);
                let line = listing.of(&Pick::Style(self.lists.style)).map(|row| &row.weight).or(doc.weights.get(doc.start));
                if let Some((letter, line)) = letter.zip(line) {
                    self.distribute(cx, &letter, line, english.distribute.as_str(), shared);
                }
            }
            "create" => {
                let steps = from_axes(&doc);
                if !steps.is_empty() {
                    cx.edit(batch(english.create_styles.as_str(), steps));
                }
            }
            "open" => {
                let seen = self.as_seen(cx);
                cx.open_in_edit(seen);
            }
            "cross" => cx.fire(CommandRef::new("window.crossAxisMappings")),
            "letter" => self.mode = Mode::Letter,
            "word" => self.mode = Mode::Word,
            "axis" => cx.fire(CommandRef::new("font.addVariation")),
            tag => {
                if let Some((tag, name)) = usual(&english).into_iter().find(|(own, _)| *own == tag) {
                    // The masters the font has stand at the usual place of the axis, not at 0.
                    let mut steps = vec![step("font.axes.add", json!({ "tag": tag, "name": name }))];
                    let (start, _) = usual_places(tag);
                    if start != 0.0 {
                        steps.push(step("font.setMasterLocations", json!({ "axis": tag, "offset": start })));
                    }
                    self.lists.axis = doc.font.axes.len();
                    // The list still has the axes from before in this pass.
                    cx.edit(batch(english.add_axis.as_str().trim_end_matches('…'), steps));
                }
            }
        }
    }

    /// Selects the master that comes next.
    fn expect_master(&mut self, doc: &Doc) {
        self.lists.before = Some((doc.id, doc.font.masters.iter().map(|m| m.id.clone()).collect()));
    }

    fn duplicate(&mut self, cx: &mut PlaceCx<'_>, doc: &Doc) {
        let english = MastersWords::english();
        let font = &doc.font;
        let Some(at) = self.lists.master.as_ref().and_then(|id| font.masters.iter().position(|m| m.id == *id)) else { return };
        let Some(master) = font.masters.get(at) else { return };
        let values = json!({ "masters": [{ "index": at + 1 }], "name": step_name(english.copy_of.as_str(), "name", font.master_name(master)) });
        let mut copy = json!({ "masters": [{ "id": master.id }] });
        if let Some((tag, v)) = beside(doc, &family::full(font, &master.location)) {
            crate::places::put(&mut copy, "axes", json!({ tag: v }));
        }
        self.expect_master(doc);
        // The copy comes after its master.
        let steps = vec![step("font.master.duplicate", copy), step("font.master.set", values)];
        cx.edit(batch(english.duplicate.as_str(), steps));
    }

    fn delete(&mut self, cx: &mut PlaceCx<'_>, doc: &Doc, shared: &WeightsWords) {
        let english = MastersWords::english();
        match self.lists.tab {
            Tab::Masters => {
                let Some(id) = self.lists.master.take().filter(|id| master_goes(doc, id)) else { return };
                self.lists.master_pick = None;
                let remove = step("font.master.remove", json!({ "masters": [{ "id": id }] }));
                family::edit(cx, batch(english.delete_master.as_str(), vec![remove]));
            }
            Tab::Styles => {
                let remove = step("font.instance.remove", json!({ "instances": [{ "index": self.lists.style }] }));
                cx.edit(batch(english.delete_style.as_str(), vec![remove]));
            }
            Tab::Axes => match family::take_axis_out(doc, self.lists.axis, english.delete_axis.as_str()) {
                Some(command) => family::edit(cx, command),
                None => cx.say(shared.start_stays.as_str()),
            },
        }
    }

    /// Selects the row `by` places down in the front list.
    pub(super) fn step_row(&mut self, cx: &mut PlaceCx<'_>, by: isize) {
        let listing = self.lists.read(cx);
        let rows = match self.lists.tab {
            Tab::Masters => &listing.masters,
            Tab::Styles => &listing.styles,
            Tab::Axes => {
                let last = cx.view.doc.font.axes.len().saturating_sub(1);
                self.lists.axis = self.lists.axis.saturating_add_signed(by).min(last);
                return;
            }
        };
        let now = self.lists.picked().and_then(|pick| rows.iter().position(|row| row.pick == pick)).unwrap_or_default();
        if let Some(row) = now.checked_add_signed(by).and_then(|i| rows.get(i)) {
            self.finish(cx);
            self.lists.pick(cx, &row.pick, &listing);
            self.lists.follow = true;
        }
    }
}

/// Whether a master can go: the one every other place is measured from stays, and so does the last one.
fn master_goes(doc: &Doc, id: &str) -> bool {
    let font = &doc.font;
    let origin = axes::origin(font).or(font.masters.first()).is_some_and(|m| m.id == id);
    font.masters.len() > 1 && (font.axes.is_empty() || !origin)
}

/// The style at the place one looks at that has no master there.
fn calculated<'l>(cx: &PlaceCx<'_>, listing: &'l Listing) -> Option<&'l Listed> {
    let held = cx.view.weight().filter(|w| w.drawn.is_none() && !w.location.is_empty())?;
    listing.styles.iter().find(|row| family::same(&row.weight.location, &held.location))
}

/// The name for a style where one looks and the command that adds it, at a place between the masters without a style.
fn bare_place(cx: &PlaceCx<'_>, family: &Family) -> Option<(String, CommandRef)> {
    let doc = &cx.view.doc;
    cx.view.weight().filter(|w| w.drawn.is_none() && !w.location.is_empty())?;
    add::here(doc, family, cx.view.weight).filter(|(name, _)| !names::taken(&doc.font, name))
}

/// Whether the font has calculated styles between masters, which can be spread.
fn spreads(doc: &Doc, listing: &Listing) -> bool {
    doc.along.is_some() && listing.masters.len() > 1 && listing.styles.iter().any(|row| row.weight.drawn.is_none())
}

/// The steps that add a style at every usual weight between the masters of the font's own line that has none, and one for
/// every master there without a style.
fn from_axes(doc: &Doc) -> Vec<Value> {
    let font = &doc.font;
    let Some(row) = Axis::of(doc).filter(|a| font.axes.get(a.index).is_some_and(|axis| axis.tag == "wght")) else { return Vec::new() };
    let place = |v: f64| row.weight(v).location;
    let mut places: Vec<(f64, f64, String)> = Vec::new();
    for (v, id) in &row.drawn {
        if let Ok(master) = font.master(id) {
            places.push((*v, row.shown(*v), font.master_name(master).to_string()));
        }
    }
    for (class, _) in names::USUAL {
        let v = row.design(class);
        if v > row.low + APART && v < row.high - APART && places.iter().all(|(at, ..)| (at - v).abs() >= APART) {
            places.push((v, class, names::suggest(font, class)));
        }
    }
    let mut steps = add::of_drawings(font);
    let own = !steps.is_empty();
    for (v, class, name) in places {
        let there = place(v);
        let styled = font.instances.iter().any(|i| i.kind.is_none() && family::same(&family::full(font, &i.location), &there));
        // The first styles of a font bring one for every master.
        let brought = own && row.drawn.iter().any(|(at, _)| (at - v).abs() < APART);
        if !styled && !brought {
            steps.push(add::style(font, &name, add::places(font, &there), class));
        }
    }
    steps
}
