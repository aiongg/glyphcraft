//! The left pane: the masters, the styles and the axes of the font as three lists (cards W1 to W3), with what adds, copies,
//! orders and deletes them. Properties shows the values of the row that is selected.
//!
//! Which row is selected is asked of [`Weights::marked`] ([`super::pick`]): the one that was picked, else the master or style at
//! the place one looks at. The lists keep nothing of it. A master or style that is pressed takes one to its place.

use std::rc::Rc;
use std::sync::Arc;

use craft::ui::runtime::commands::CommandRef;
use craft::ui::runtime::env::{Env, WordSet as _};
use egui::{Rect, Stroke, Ui, Vec2, pos2, vec2};
use glyphcraft_engine::cmd::variation_tools::usual_places;
use glyphcraft_model::Font;
use glyphcraft_model::axes::{self, Mapping};
use glyphcraft_model::link::metrics_source;
use glyphcraft_model::pinned::intermediate_location;
use serde_json::{Value, json};

use super::add::{self, Adding, Sides, Which};
use super::axis::{APART, Axis};
use super::edit::{batch, step};
use super::family::{self, Family};
use super::{Mode, Weights, WeightsWords, fill, names, step_name, values};
use crate::places::PlaceCx;
use crate::places::follow::Then;
use crate::places::kit::panel::{HeadIcon, MenuRow, Row, RowTurn, Section, body_and_foot, fold_picked, fold_rows, foot, list, tabs};
use crate::places::kit::{self, Icon, number};
use crate::places::shared::doc::Doc;
use crate::places::shared::scripts;
use crate::places::shared::weights::Weight;
use crate::places::tokens::{Look, part};
use crate::places::used::{self, Thing};

craft::ui::words! {
    /// The words of the lists of the screen Masters.
    pub struct MastersWords {
        masters: "glyphcraftMastersScreen.masters" = "Masters";
        styles: "glyphcraftMastersScreen.styles" = "Instances";
        axes: "glyphcraftMastersScreen.axes" = "Axes";
        properties: "glyphcraftMastersScreen.properties" = "Properties";
        menu: "glyphcraftMastersScreen.menu" = "Panel Menu";
        add_master: "glyphcraftMastersScreen.addMaster" = "Add Master…";
        add_style: "glyphcraftMastersScreen.addStyle" = "Add Instance…";
        add_axis: "glyphcraftMastersScreen.addAxis" = "Add Axis…";
        /// Adds a master or a style at the place one looks at.
        here: "glyphcraftMastersScreen.here" = "Here: {name}";
        from_font: "glyphcraftMastersScreen.fromFont" = "Add Master from Font…";
        copy_values: "glyphcraftMastersScreen.copyValues" = "Copy Values from Master…";
        duplicate: "glyphcraftMastersScreen.duplicate" = "Duplicate Master";
        /// What the copy of a master is called.
        copy_of: "glyphcraftMastersScreen.copyOf" = "{name} Copy";
        distribute: "glyphcraftMastersScreen.distribute" = "Distribute Weights Evenly";
        create_styles: "glyphcraftMastersScreen.createStyles" = "Create Instances from Axes";
        cross_axis: "glyphcraftMastersScreen.crossAxis" = "Cross-Axis Mappings…";
        rename_master: "glyphcraftMastersScreen.renameMaster" = "Rename Master";
        delete_master: "glyphcraftMastersScreen.deleteMaster" = "Delete Master";
        delete_style: "glyphcraftMastersScreen.deleteStyle" = "Delete Instance";
        delete_axis: "glyphcraftMastersScreen.deleteAxis" = "Delete Axis";
        order_styles: "glyphcraftMastersScreen.orderStyles" = "Reorder Instances";
        order_masters: "glyphcraftMastersScreen.orderMasters" = "Reorder Masters";
        default_master: template "glyphcraftMastersScreen.defaultMaster" = "Default master: {name}";
        linked_metrics: template "glyphcraftMastersScreen.linkedMetrics" = "Linked metrics: {name}";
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
        style_row: "glyphcraftMastersScreen.styleRow" = "Instance {name}";
        map: "glyphcraftMastersScreen.map" = "Map";
        /// A master or a style on the map.
        on_map: "glyphcraftMastersScreen.onMap" = "{name} on map";
        no_styles: "glyphcraftMastersScreen.noStyles" = "No instances";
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

/// A master by its id, or a style or an axis by its place among those of the font as it is now. Nothing keeps one for another
/// pass: what is selected is kept in [`super::pick`].
#[derive(Clone, Debug, Hash, PartialEq, Eq)]
pub enum Pick {
    Master(String),
    Style(usize),
    Axis(usize),
}

impl Pick {
    /// The list it is a row of.
    pub(super) fn tab(&self) -> Tab {
        match self {
            Pick::Master(_) => Tab::Masters,
            Pick::Style(_) => Tab::Styles,
            Pick::Axis(_) => Tab::Axes,
        }
    }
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
                None => cx.style_blend(instance, &location),
            };
            out.styles.push(row(Pick::Style(i), family::name_of(instance), location, drawn, blend, instance.exports));
        }
        out
    }

    /// The row of a master or a style; `None` for an axis, which lies nowhere.
    pub fn of(&self, pick: &Pick) -> Option<&Listed> {
        let rows = match pick {
            Pick::Master(_) => &self.masters,
            Pick::Style(_) => &self.styles,
            Pick::Axis(_) => return None,
        };
        rows.iter().find(|row| row.pick == *pick)
    }
}

/// The master that gets another name.
struct Renaming {
    /// Another font may have a master with the same id.
    doc: u64,
    id: String,
    /// The field for it had the keyboard already.
    held: bool,
}

/// What the lists keep from pass to pass.
#[derive(Default)]
pub struct Lists {
    pub tab: Tab,
    /// The font they were read from.
    read: Option<(Arc<Font>, Rc<Listing>)>,
    /// The letter before the names, for one state of the font.
    letter: Option<(Arc<Font>, Option<Arc<str>>)>,
    /// The row that is dragged to another place in its list, by its place there in this font.
    dragged: Option<(Arc<Font>, usize)>,
    renaming: Option<Renaming>,
    /// The middle scrolls to the row that is selected.
    pub follow: bool,
}

/// What a person did with a row.
pub(super) enum Turn {
    Pick(Pick, bool),
    Export(usize, bool),
    Hidden(usize, bool),
    /// The row goes from one place in its list to another, counted without it.
    Order(usize, usize),
    /// A master gets this name.
    Rename(String, String),
}

impl Lists {
    /// The masters and styles of the font as it is now.
    pub(super) fn listing(&mut self, cx: &mut PlaceCx<'_>) -> Rc<Listing> {
        let font = Arc::clone(&cx.view.doc.font);
        let same = |a: &Font, b: &Font| {
            Arc::ptr_eq(&a.masters, &b.masters) && Arc::ptr_eq(&a.instances, &b.instances) && a.axes.shares(&b.axes) && Arc::ptr_eq(&a.info, &b.info)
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

    /// The rows of the front list, of which `marked` is selected.
    fn rows(&mut self, ui: &mut Ui, cx: &PlaceCx<'_>, listing: &Listing, words: &MastersWords, marked: Option<&Pick>) -> Option<Turn> {
        let look = Look::of(ui);
        let letter = self.letter(&cx.view.doc);
        let (ink, em) = (cx.ink, cx.view.em() as f32);
        let mut turn = None;
        let mut places: Vec<Rect> = Vec::new();
        let rows: &[Listed] = match self.tab {
            Tab::Masters => &listing.masters,
            Tab::Styles => &listing.styles,
            Tab::Axes => &[],
        };
        let finished = cx.view.finished();
        for (nth, listed) in rows.iter().enumerate() {
            if let Pick::Master(id) = &listed.pick
                && let Some(Renaming { held, .. }) = self.renaming.as_mut().filter(|one| one.id == *id)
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
            let on = marked == Some(&listed.pick);
            // A style shows what comes out of the font, a master its drawing.
            let there = if matches!(listed.pick, Pick::Style(_)) { &finished } else { &cx.view };
            let drawn = letter.as_ref().map(|name| there.shown_at(&listed.weight, name));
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
            if let Pick::Master(_) = listed.pick {
                row = row.grip();
            }
            let (response, did) = row.show(ui);
            places.push(response.rect);
            if response.drag_started() {
                self.dragged = Some((Arc::clone(&cx.view.doc.font), nth));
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
                let on = marked == Some(&Pick::Axis(i));
                let mut row = Row::new(("axes", i), &axis.name).grip().icon(Icon::Axis).quiet(&axis.tag).on(on);
                row = row.icons(vec![HeadIcon::new("hidden", icon, name)]);
                if axis.hidden && !on && !ui.rect_contains_pointer(next_row(ui)) {
                    row = row.sign(Icon::EyeOff, look.quiet, name);
                }
                let (response, did) = row.show(ui);
                places.push(response.rect);
                if response.drag_started() {
                    self.dragged = Some((Arc::clone(&cx.view.doc.font), i));
                }
                turn = match did {
                    Some(RowTurn::Icon(_)) => Some(Turn::Hidden(i, !axis.hidden)),
                    Some(RowTurn::Press(_) | RowTurn::Open) => Some(Turn::Pick(Pick::Axis(i), false)),
                    _ => turn,
                };
            }
        }
        self.drag(ui, &cx.view.doc.font, &places).or(turn)
    }

    /// A row that is dragged: a line shows where it goes. Escape leaves it where it was, and so does any change of the font, after
    /// which another row may have its place.
    fn drag(&mut self, ui: &Ui, font: &Arc<Font>, places: &[Rect]) -> Option<Turn> {
        self.dragged.take_if(|(began, from)| !Arc::ptr_eq(began, font) || *from >= places.len());
        let from = self.dragged.as_ref()?.1;
        if kit::gives_up(ui.ctx()) {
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
        (Which::Heavier, Sides::Stay) => "heavier",
        (Which::Heavier, Sides::Give) => "heavier.widths",
        (Which::Lighter, Sides::Stay) => "lighter",
        (Which::Lighter, Sides::Give) => "lighter.widths",
        (Which::Between, _) => "between",
    }
}

fn added(id: &str) -> Option<(Which, Sides)> {
    let kinds = [(Which::Heavier, Sides::Give), (Which::Heavier, Sides::Stay), (Which::Lighter, Sides::Give), (Which::Lighter, Sides::Stay)];
    kinds.into_iter().chain([(Which::Between, Sides::Stay)]).find(|which| adds(*which) == id)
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
    let values = || font.masters.iter().map(|m| m.location.design(&font.axes, index));
    let way = if values().any(|v| v < at - APART) && !values().any(|v| v > at + APART) { -1.0 } else { 1.0 };
    let place = |v: f64| location.iter().enumerate().map(|(i, own)| if i == index { v } else { *own }).collect::<Vec<_>>();
    let mut held: Vec<Vec<f64>> = font.masters.iter().map(|m| family::full(font, &m.location)).collect();
    let between = font.glyphs.iter().flat_map(|g| &g.layers).filter(|l| !l.is_master_layer());
    held.extend(between.filter_map(|l| intermediate_location(font, l)));
    let taken = |v: f64| held.iter().any(|h| family::same(h, &place(v)));
    (1..=FAR).map(|n| at + way * f64::from(n)).find(|v| !taken(*v)).map(|v| (tag, v))
}

impl Weights {
    /// The masters and styles of the font as it is now.
    pub(super) fn read_lists(&mut self, cx: &mut PlaceCx<'_>) -> Rc<Listing> {
        let listing = self.lists.listing(cx);
        let doc = &cx.view.doc;
        self.lists.renaming.take_if(|one| one.doc != doc.id || doc.font.master(&one.id).is_err());
        listing
    }

    /// The marked row of the front list, for the key Delete.
    pub(super) fn thing_of_row(&self, cx: &PlaceCx<'_>, listing: &Listing) -> Thing {
        let font = &cx.view.doc.font;
        match (self.lists.tab, self.marked(cx, listing)) {
            (_, Some(Pick::Axis(i))) => Thing::of(("axis", i, font.axes.get(i).map(|axis| &axis.tag))),
            (_, Some(Pick::Master(id))) => Thing::of(("master", id)),
            (_, Some(Pick::Style(i))) => Thing::of(("style", i, font.instances.get(i).map(|style| &style.name))),
            (tab, None) => Thing::of(tab.id()),
        }
    }

    /// The left pane of the screen.
    pub(super) fn lists_pane(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>) {
        let words = Env::of(ui).words::<MastersWords>();
        let shared = Env::of(ui).words::<WeightsWords>();
        let listing = self.read_lists(cx);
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
        let marked = self.marked(cx, &listing);
        let lists = &mut self.lists;
        let id = ("masters", lists.tab.id());
        let (turn, pressed) = body_and_foot(
            ui,
            id,
            |ui| Section::bare(ui, "masters.list", |ui| list(ui, |ui| lists.rows(ui, cx, &listing, &words, marked.as_ref()))),
            |ui| foot(ui, left, right),
        );
        if let Some(turn) = turn {
            let picks = matches!(turn, Turn::Pick(..));
            self.turn_and_tell(cx, turn, &listing, &words);
            if picks {
                used::picks(ui.ctx(), self.thing_of_row(cx, &listing));
            }
        }
        if let Some(id) = row.or(pressed) {
            self.act(cx, id, &listing, &shared);
        }
        self.values_dialog(ui, cx);
    }

    /// The head of Properties. Its menu does what the lists do with the row that is selected.
    pub(super) fn properties_head(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>) {
        let words = Env::of(ui).words::<MastersWords>();
        let shared = Env::of(ui).words::<WeightsWords>();
        let listing = self.read_lists(cx);
        let open = MenuRow::new("open", words.open.as_str()).key("D");
        let rows = match self.lists.tab {
            Tab::Masters => {
                let none = self.marked(cx, &listing).is_none();
                let rename = MenuRow::new("rename", words.rename_master.as_str()).off(none);
                vec![rename, MenuRow::new("copy", words.duplicate.as_str()).off(none), MenuRow::Line, open]
            }
            Tab::Styles => vec![open],
            Tab::Axes => vec![MenuRow::new("cross", words.cross_axis.as_str()).off(cx.view.doc.font.axes.is_empty())],
        };
        let [fold, unfold] = fold_rows(ui);
        let rows: Vec<MenuRow> = [fold, unfold, MenuRow::Line].into_iter().chain(rows).collect();
        let (_, picked) = tabs(ui, cx.slot.with("masters.properties"), &[words.properties.as_str()], 0, (words.menu.as_str(), &rows));
        if let Some(id) = picked.filter(|id| !fold_picked(id, cx)) {
            self.act(cx, id, &listing, &shared);
        }
    }

    /// [`Weights::turn`]; for a master that gets another place the status line names what the font then does differently.
    pub(super) fn turn_and_tell(&mut self, cx: &mut PlaceCx<'_>, turn: Turn, listing: &Listing, words: &MastersWords) {
        let said = match &turn {
            Turn::Order(from, to) if self.lists.tab == Tab::Masters => reordered(&cx.view.doc.font, *from, *to, words),
            _ => None,
        };
        self.turn(cx, turn, listing);
        if let Some(said) = said {
            cx.say_undo(said);
        }
    }

    /// Moves the selected master one row up or down in its list. `false` when the list is not the masters' or none is
    /// selected.
    pub(super) fn nudge_master(&mut self, ui: &Ui, cx: &mut PlaceCx<'_>, up: bool) -> bool {
        if self.lists.tab != Tab::Masters {
            return false;
        }
        let listing = self.read_lists(cx);
        let Some(Pick::Master(id)) = self.marked(cx, &listing) else { return false };
        let masters = &cx.view.doc.font.masters;
        let Some(from) = masters.iter().position(|master| master.id == id) else { return false };
        // Past either end it stays where it is.
        let to = if up { from.checked_sub(1) } else { Some(from + 1).filter(|to| *to < masters.len()) };
        if let Some(to) = to {
            let words = Env::of(ui).words::<MastersWords>();
            self.turn_and_tell(cx, Turn::Order(from, to), &listing, &words);
            self.lists.follow = true;
        }
        true
    }

    pub(super) fn turn(&mut self, cx: &mut PlaceCx<'_>, turn: Turn, listing: &Listing) {
        self.finish(cx);
        match turn {
            Turn::Pick(pick, open) => {
                self.pick_row(&pick, cx, listing);
                self.lists.follow = true;
                if open {
                    let seen = self.as_seen(cx);
                    cx.open_in_edit(seen);
                }
            }
            Turn::Export(i, on) => cx.run("font.instance.setActive", json!({ "instances": [{ "index": i }], "active": on })),
            Turn::Hidden(i, hidden) => cx.run("font.axes.set", json!({ "axis": i, "hidden": hidden })),
            Turn::Order(from, to) if self.lists.tab == Tab::Axes => {
                let mut order: Vec<usize> = (0..cx.view.doc.font.axes.len()).filter(|i| *i != from).collect();
                order.insert(to.min(order.len()), from);
                // The dragged one is selected, and goes along to its new place.
                self.keep(Some(&Pick::Axis(from)), cx);
                cx.run("font.axes.reorder", json!({ "order": order }));
            }
            // The list of masters is in the font's own order, so its places are the font's.
            Turn::Order(from, to) if self.lists.tab == Tab::Masters => {
                let Some(id) = cx.view.doc.font.masters.get(from).map(|master| master.id.clone()) else { return };
                // The dragged one is selected, and goes along to its new place.
                self.keep(Some(&Pick::Master(id.clone())), cx);
                let params = json!({ "masters": [{ "id": id }], "toIndex": to });
                cx.edit(batch(MastersWords::english().order_masters.as_str(), vec![step("font.master.reorder", params)]));
            }
            Turn::Order(from, to) => {
                let at = |nth: usize| listing.styles.get(nth).and_then(|row| if let Pick::Style(i) = row.pick { Some(i) } else { None });
                // The place in the font, which may have settings of variable fonts between the styles.
                let Some((from, there)) = at(from).zip(at(to)) else { return };
                // The dragged one is selected, though one stands elsewhere. It goes along to its new place in the list.
                self.keep(Some(&Pick::Style(from)), cx);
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
        let none = self.marked(cx, listing).is_none();
        let mut rows = match self.lists.tab {
            Tab::Masters => {
                let values = MenuRow::new("values", words.copy_values.as_str()).off(none || !values::can(&doc.font));
                let from_font = MenuRow::new("font", words.from_font.as_str());
                vec![MenuRow::new("rename", words.rename_master.as_str()).off(none), MenuRow::Line, from_font, values]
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
        let (marked, thing) = (self.marked(cx, listing), self.thing_of_row(cx, listing));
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
                let here = |name: &str| names::row(name, |name| fill(words.here.as_str(), "name", name));
                rows.extend(bare.map(|(name, _)| MenuRow::new("here.master", here(&name))));
                rows.extend([MenuRow::Line, MenuRow::new("font", words.from_font.as_str())]);
                let left = vec![
                    HeadIcon::new("add", Icon::Plus, words.add_master.as_str()).rows(rows),
                    HeadIcon::new("copy", Icon::Copy, words.duplicate.as_str()).off(marked.is_none()),
                ];
                let goes = matches!(&marked, Some(Pick::Master(id)) if master_goes(doc, id));
                (left, vec![HeadIcon::new("delete", Icon::Trash, words.delete_master.as_str()).key("Del").off(!goes).deletes(thing)])
            }
            Tab::Styles => {
                let mut rows: Vec<MenuRow> = choices(true).collect();
                let family = self.family(cx);
                if let Some((name, _)) = add::here(&cx.view.doc, &family, held) {
                    rows.push(MenuRow::new("style", names::row(&name, |name| fill(words.here.as_str(), "name", name))));
                }
                let none = rows.is_empty();
                let left = vec![
                    HeadIcon::new("add", Icon::Plus, words.add_style.as_str()).rows(rows).off(none),
                    HeadIcon::new("even", Icon::DistributeH, words.distribute.as_str()).off(!spreads(&cx.view.doc, listing)),
                ];
                (left, vec![HeadIcon::new("delete", Icon::Trash, words.delete_style.as_str()).key("Del").off(marked.is_none()).deletes(thing)])
            }
            Tab::Axes => {
                let lacks = usual(words).into_iter().filter(|(tag, _)| doc.font.axes.iter().all(|a| a.tag != *tag));
                let mut rows: Vec<MenuRow> = lacks.map(|(tag, name)| MenuRow::new(tag, name)).collect();
                rows.extend([MenuRow::Line, MenuRow::new("axis", words.other_axis.as_str())]);
                let left = vec![HeadIcon::new("add", Icon::Plus, words.add_axis.as_str()).rows(rows)];
                (left, vec![HeadIcon::new("delete", Icon::Trash, words.delete_axis.as_str()).key("Del").off(marked.is_none()).deletes(thing)])
            }
        }
    }

    /// Does what an icon of the bottom row or a row of a menu stands for.
    pub(super) fn act(&mut self, cx: &mut PlaceCx<'_>, id: &'static str, listing: &Listing, shared: &WeightsWords) {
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
                    let command = CommandRef::with_params("font.instance.toMaster", json!({ "instance": { "index": i } }));
                    cx.run_then("", command, Then::Master(0));
                }
            }
            "here.master" => {
                let family = self.family(cx);
                if let Some((name, style)) = bare_place(cx, &family) {
                    let master = add::drawn(&style, &name);
                    cx.run_then("", master.command, Then::Master(master.step));
                }
            }
            "between.master" => match add::ready(&cx.view, (Which::Between, Sides::Stay), cx.view.weight, &self.stems, &cx.app.tongue) {
                Some(Ok((plan, style))) => {
                    let master = add::drawn(&style, &plan.name);
                    cx.run_then("", master.command, Then::Master(master.step));
                }
                Some(Err(why)) => cx.say(why),
                None => {}
            },
            "font" => {
                let dialog = json!({ "dialog": "fontInfo.addOtherFont", "params": {} });
                cx.run_then("", CommandRef::with_params("dialog.open", dialog), Then::Master(0));
            }
            "rename" => {
                if let Some(Pick::Master(id)) = self.marked(cx, listing) {
                    self.lists.renaming = Some(Renaming { doc: doc.id, id, held: false });
                }
            }
            "values" => self.ask_values(cx, listing),
            "copy" => self.duplicate(cx, &doc, listing),
            "delete" => self.delete(cx, &doc, listing, shared),
            "style" => {
                let family = self.family(cx);
                if let Some((_, style)) = add::here(&doc, &family, cx.view.weight) {
                    cx.run_then("", style.command, Then::Style(style.step));
                }
            }
            "even" => {
                let letter = self.lists.letter(&doc);
                let marked = self.marked(cx, listing);
                // Its place is another one afterwards.
                self.keep(marked.as_ref(), cx);
                let line = marked.as_ref().and_then(|row| listing.of(row)).map(|row| &row.weight).or(doc.weights.get(doc.start));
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
                    cx.run_then("", batch(english.add_axis.as_str().trim_end_matches('…'), steps), Then::Axis(0));
                }
            }
        }
    }

    fn duplicate(&mut self, cx: &mut PlaceCx<'_>, doc: &Doc, listing: &Listing) {
        let english = MastersWords::english();
        let font = &doc.font;
        let Some(Pick::Master(id)) = self.marked(cx, listing) else { return };
        let Some(at) = font.masters.iter().position(|m| m.id == id) else { return };
        let Some(master) = font.masters.get(at) else { return };
        let values = json!({ "masters": [{ "index": at + 1 }], "name": step_name(english.copy_of.as_str(), "name", font.master_name(master)) });
        let mut copy = json!({ "masters": [{ "id": master.id }] });
        if let Some((tag, v)) = beside(doc, &family::full(font, &master.location)) {
            crate::places::put(&mut copy, "axes", json!({ tag: v }));
        }
        // The copy comes after its master.
        let steps = vec![step("font.master.duplicate", copy), step("font.master.set", values)];
        cx.run_then("", batch(english.duplicate.as_str(), steps), Then::Master(0));
    }

    fn delete(&mut self, cx: &mut PlaceCx<'_>, doc: &Doc, listing: &Listing, shared: &WeightsWords) {
        let english = MastersWords::english();
        match (self.lists.tab, self.marked(cx, listing)) {
            (Tab::Masters, Some(Pick::Master(id))) if master_goes(doc, &id) => {
                let remove = step("font.master.remove", json!({ "masters": [{ "id": id }] }));
                family::edit(cx, batch(english.delete_master.as_str(), vec![remove]));
            }
            (Tab::Styles, Some(Pick::Style(i))) => {
                let remove = step("font.instance.remove", json!({ "instances": [{ "index": i }] }));
                cx.edit(batch(english.delete_style.as_str(), vec![remove]));
            }
            (Tab::Axes, Some(Pick::Axis(i))) => match family::take_axis_out(doc, i, english.delete_axis.as_str()) {
                Some(command) => family::edit(cx, command),
                None => cx.say(shared.start_stays.as_str()),
            },
            _ => {}
        }
    }

    /// Selects the row `by` places down in the front list; where none is marked, the first or the last one.
    pub(super) fn step_row(&mut self, cx: &mut PlaceCx<'_>, by: isize) {
        let listing = self.read_lists(cx);
        let picks = |rows: &[Listed]| rows.iter().map(|row| row.pick.clone()).collect::<Vec<_>>();
        let rows = match self.lists.tab {
            Tab::Masters => picks(&listing.masters),
            Tab::Styles => picks(&listing.styles),
            Tab::Axes => (0..cx.view.doc.font.axes.len()).map(Pick::Axis).collect(),
        };
        let now = self.marked(cx, &listing).and_then(|marked| rows.iter().position(|row| *row == marked));
        let next = match now {
            Some(now) => now.checked_add_signed(by).and_then(|i| rows.get(i)),
            None if by > 0 => rows.first(),
            None => rows.last(),
        };
        if let Some(row) = next {
            self.finish(cx);
            self.pick_row(row, cx, &listing);
            self.lists.follow = true;
        }
    }
}

/// What the font does differently once its master at `from` stands at `to`, counted without it: another master is the
/// default one, or linked masters take their widths and kerning from another. `None` when neither is so.
fn reordered(font: &Font, from: usize, to: usize, words: &MastersWords) -> Option<String> {
    let mut masters = font.masters.as_ref().clone();
    if from >= masters.len() {
        return None;
    }
    let moved = masters.remove(from);
    masters.insert(to.min(masters.len()), moved);
    let mut after = font.clone();
    after.masters = Arc::new(masters);
    let default = |font: &Font| axes::default_source(font).map(|master| master.id.clone());
    let mut said = Vec::new();
    if default(font) != default(&after)
        && let Some(master) = axes::default_source(&after)
    {
        said.push(words.default_master.fill(&[("name", after.master_name(master))]));
    }
    let source = |font: &Font, id: &str| metrics_source(font, id).map(|master| master.id.clone());
    let relinked = font.masters.iter().find(|master| source(font, &master.id) != source(&after, &master.id));
    if let Some(followed) = relinked.and_then(|master| metrics_source(&after, &master.id)) {
        said.push(words.linked_metrics.fill(&[("name", after.master_name(followed))]));
    }
    (!said.is_empty()).then(|| said.join("  "))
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
fn bare_place(cx: &PlaceCx<'_>, family: &Family) -> Option<(String, Adding)> {
    let doc = &cx.view.doc;
    cx.view.weight().filter(|w| w.drawn.is_none() && !w.location.is_empty())?;
    add::here(doc, family, cx.view.weight).filter(|(name, _)| !names::taken(&doc.font, name))
}

/// Whether the font has calculated styles between masters, which can be spread.
fn spreads(doc: &Doc, listing: &Listing) -> bool {
    doc.along.is_some() && listing.masters.len() > 1 && listing.styles.iter().any(|row| row.weight.drawn.is_none())
}

/// The steps that add a style at every usual weight between the masters of the font's own line that has none, and one for
/// every master there without a style. A usual name that the font has elsewhere is not given twice, and its place stays free.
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
    for (class, name) in names::USUAL {
        let v = row.design(class);
        let free = !names::taken(font, name) && places.iter().all(|(at, ..)| (at - v).abs() >= APART);
        if free && v > row.low + APART && v < row.high - APART {
            places.push((v, class, name.to_string()));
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
