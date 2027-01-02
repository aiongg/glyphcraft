//! 18.2 The Glyphs view: every glyph of the font in a grid or a table, the sidebar beside it and the foot below.
#![forbid(unsafe_code)]

mod aside;
mod drop;
mod filing;
mod flow;
mod foot;
mod grid;
mod keys;
mod menu;
mod other_filters;
mod own_filters;
mod parts;
mod review;
mod rows;
mod shown;
mod sidebar;
mod table;
mod zoom;

use std::collections::BTreeSet;
use std::rc::Rc;

use egui::Rect;
use glyphcraft_glyphquery::{closeness, exact_glyph};
use glyphcraft_kit::controls::{Typed, ask_paste, field_in_place, words_in};
use glyphcraft_kit::state::Picked;
use glyphcraft_kit::tongue::{Label, t, told, told_as};
use glyphcraft_kit::{Cx, Desk, Fit, Front, Look, Part, Stand, Ui, json, plain, size};
use glyphcraft_widgets::ending::ending_note;
use glyphcraft_widgets::{Asked, Marks, Offer, acting, offer};

pub use rows::ROWS;

/// Hands the menu of a glyph cell to the panels.
pub fn offer_menu() {
    glyphcraft_widgets::glyph_menu::offer(menu::one_glyph);
}

use crate::shown::List;

pub fn part() -> Box<dyn Part> {
    Box::new(Glyphs { side: 76.0, ..Glyphs::default() })
}

pub fn sidebar() -> Box<dyn Part> {
    Box::new(sidebar::Sidebar::default())
}

/// The three views, in the order of their buttons at the foot.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Show {
    #[default]
    Grid,
    Details,
    Table,
}

#[derive(Default)]
struct Glyphs {
    /// The side of a cell, from the slider at the foot.
    side: f32,
    show: Show,
    lister: shown::Lister,
    /// What was selected and isn't shown.
    aside: aside::Aside,
    /// The signs of the cells seen, and the facts under their names.
    marks: Marks,
    facts: Asked,
    /// Where a selection with Shift or a drag begins, and the glyph the keys act on.
    anchor: Option<String>,
    cursor: Option<String>,
    /// The selected cells of glyphs the font lacks. The window keeps only glyphs that are there, so the view holds
    /// these, for as long as the window's selection stays the one they were chosen with.
    pale: BTreeSet<String>,
    pale_with: Picked,
    /// While cells are dragged over: what was selected before.
    dragged: Option<Picked>,
    /// The search whose exact glyph was selected.
    searched: String,
    /// The glyph to scroll to at the next frame.
    reveal: Option<String>,
    /// The glyph that was selected alone at the last frame.
    seen: Option<String>,
    /// How far the view is scrolled, and how many rows a page holds.
    offset: f32,
    page_rows: usize,
    /// Where the cells stood at the last frame, and the glyph that keeps its height while they change.
    flow: flow::Flow,
    held: Option<zoom::Anchor>,
    /// The letters typed to jump to a glyph, and when the last one was typed.
    typed: (String, f64),
    /// The glyph whose name is being typed over, and what stands in the field.
    renaming: Option<(String, String)>,
    /// What there is to say about the ending of the name being typed.
    ending: Asked,
    table: table::Table,
    /// The glyphs to add when the search finds none.
    offer: Offer,
    /// What the menu of a cell shows of the selected glyphs.
    menu: Option<Rc<menu::Facts>>,
}

impl Part for Glyphs {
    fn show(&mut self, ui: &mut Ui, cx: &Cx<'_>) {
        let room = ui.max_rect();
        let (page, foot) = room.split_top_bottom_at_y(room.bottom() - size::foot());
        self.lister.with_missing = self.show != Show::Table;
        let mut list = self.lister.list(ui, cx);
        // *Show in Glyphs View* lets go of the filter instead, when it hides what is selected.
        if self.lister.current && cx.stand.overview.wish != Some(rows::SHOW) && glyphcraft_kit::controls::fresh(ui) {
            self.aside.settle(cx, &list);
        }
        if self.show == Show::Table {
            list = self.table.sorted(ui, cx, list);
        }
        self.follow(cx, &list);
        self.found(cx, &list);
        self.keys(ui, cx, &list);
        self.carry_out(ui, cx, &list);
        match self.show {
            Show::Table => self.table(ui, page, cx, &list),
            Show::Grid | Show::Details => self.grid(ui, page, cx, &list),
        }
        if list.names.is_empty() {
            self.nothing(ui, cx, page);
        }
        drop::files(ui, cx, page);
        let foot = Rect::from_min_max(foot.min, room.max);
        glyphcraft_kit::theme::as_window(ui, foot, |ui| self.foot(ui, foot, cx, &list));
    }
}

impl Glyphs {
    /// What stands in the place of the cells when there are none: what is wrong with the search, else the glyphs that are known
    /// by what was typed, to add them.
    fn nothing(&mut self, ui: &mut Ui, cx: &Cx<'_>, page: Rect) {
        /// The width of the list, and how far from the top it stands, in parts of the page.
        const WIDTH: f32 = 380.0;
        const FROM_TOP: f32 = 0.3;
        let overview = &cx.stand.overview;
        let words = match &self.lister.problem {
            Some(problem) => told_as(problem),
            None if overview.search.is_empty() && overview.shows_all() => return,
            None => Label::from("No glyphs"),
        };
        // An expression, and words of a note, name no glyph.
        let names = self.lister.problem.is_none() && !overview.regex && overview.field != Some("note") && !overview.search.trim().is_empty();
        if !names {
            let line = Rect::from_center_size(page.center(), egui::vec2(page.width() * 0.8, size::control()));
            words_in(ui, line, words, egui::FontId::proportional(size::WORDS), Look::of(ui).quiet, egui::Align2::CENTER_CENTER);
            return;
        }
        let width = WIDTH.min(page.width() * 0.9);
        let top = page.top() + page.height() * FROM_TOP;
        let room = Rect::from_min_max(egui::pos2(page.center().x - width / 2.0, top), egui::pos2(page.center().x + width / 2.0, page.bottom()));
        match self.offer.show(ui, cx, room, &overview.search, &shown::search(overview), words) {
            Some(offer::Taken::Add(name)) => add(name, cx),
            Some(offer::Taken::Show(name)) => cx.desk(move |_, stand| {
                stand.picked = Picked::from_iter([name]);
                stand.overview.wish = Some(rows::SHOW);
            }),
            Some(offer::Taken::All) => cx.desk(|_, stand| stand.overview.show_all()),
            None => {}
        }
    }

    /// Scrolls to a glyph that was selected from outside the view, such as a new one.
    fn follow(&mut self, cx: &Cx<'_>, list: &List) {
        if cx.stand.picked != self.pale_with {
            self.pale.clear();
        } else if let Some(font) = cx.font() {
            self.pale.retain(|name| font.glyph(name).is_none());
        }
        let gone = |name: &String| !list.set.missing.contains_key(name) && cx.font().is_some_and(|font| font.glyph(name).is_none());
        if self.cursor.as_ref().is_some_and(gone) {
            // Renamed with others, or removed: the first of the selected ones takes its place.
            self.cursor = cx.stand.picked.iter().find(|name| !gone(name)).cloned();
            self.anchor.clone_from(&self.cursor);
            self.reveal.clone_from(&self.cursor);
        }
        let alone = cx.stand.picked.first().filter(|_| cx.stand.picked.len() == 1);
        if alone == self.seen.as_ref() {
            return;
        }
        self.seen = alone.cloned();
        if let Some(name) = alone.filter(|name| self.cursor.as_ref() != Some(*name)) {
            self.cursor = Some(name.clone());
            self.anchor = Some(name.clone());
            self.reveal = Some(name.clone());
        }
    }

    /// Selects the glyph that was searched for by its own name, once the list answers the search.
    fn found(&mut self, cx: &Cx<'_>, list: &List) {
        let typed = &cx.stand.overview.search;
        if !self.lister.current || *typed == self.searched {
            return;
        }
        self.searched.clone_from(typed);
        if let Some(name) = cx.font().and_then(|font| exact_glyph(font, &list.names, typed)) {
            self.reveal = Some(name.to_owned());
            self.pick_one(name, cx);
        }
    }

    /// Where the glyph to scroll to stands. The list is a frame or more behind the font, so the wish stays until the glyph
    /// is in it, or is no longer selected.
    fn place_to_reveal(&mut self, cx: &Cx<'_>, list: &List) -> Option<usize> {
        let name = self.reveal.as_ref()?;
        let place = list.place(name);
        if place.is_some() || !cx.stand.picked.contains(name) {
            self.reveal = None;
        }
        place
    }

    /// Does what a menu row left for the view.
    fn carry_out(&mut self, ui: &Ui, cx: &Cx<'_>, list: &List) {
        let Some(wish) = cx.stand.overview.wish else { return };
        // The sidebar has the search field.
        if wish == "edit.find-glyph" || !glyphcraft_kit::controls::fresh(ui) {
            return;
        }
        // Whether the list hides a new glyph is known only when it is the list of the font as it is now.
        if wish == rows::SHOW && !self.lister.current {
            return;
        }
        cx.desk(|_, stand| stand.overview.wish = None);
        match wish {
            "edit.copy" => menu::copy(cx, ui.ctx(), &acting::targets(cx)),
            "edit.cut" => menu::cut(cx, ui.ctx(), acting::targets(cx)),
            "view.zoom-in" => self.zoom(1.25),
            "view.zoom-out" => self.zoom(0.8),
            rows::SHOW => {
                // What the sidebar or the search hides comes into view by letting go of both.
                if cx.stand.picked.iter().any(|name| list.place(name).is_none()) {
                    cx.desk(|_, stand| {
                        stand.overview.show_all();
                        stand.overview.search.clear();
                    });
                }
                self.cursor = list.names.iter().find(|name| cx.stand.picked.contains(*name)).cloned().or_else(|| cx.stand.picked.first().cloned());
                self.anchor.clone_from(&self.cursor);
                self.reveal.clone_from(&self.cursor);
            }
            "edit.paste" => ask_paste(ui.ctx()),
            sidebar::OPEN_FOUND => {
                // The exact glyph, else the first whose name begins with what was typed, else the first that was found.
                let typed = &cx.stand.overview.search;
                let exact = cx.font().and_then(|font| exact_glyph(font, &list.names, typed));
                if let Some(name) = exact.or_else(|| list.names.iter().min_by_key(|name| closeness(name, typed)).map(String::as_str)) {
                    self.pick_one(name, cx);
                    self.open(name, cx, list);
                }
            }
            review::REVIEWED => review::reviewed(cx, acting::targets(cx), list),
            "edit.select-all" => {
                let names = list.names.iter().cloned().collect();
                cx.desk(move |_, stand| stand.picked = names);
            }
            _ => {}
        }
    }

    fn is_picked(&self, cx: &Cx<'_>, name: &str) -> bool {
        cx.stand.picked.contains(name) || self.pale.contains(name)
    }

    /// Everything selected, the pale cells with it.
    fn all_picked(&self, cx: &Cx<'_>) -> Picked {
        let mut all = cx.stand.picked.clone();
        if !self.pale.is_empty() {
            all.extend(self.pale.iter().cloned());
        }
        all
    }

    fn select(&mut self, cx: &Cx<'_>, names: Picked) {
        let lacks = |name: &String| cx.font().is_some_and(|font| font.glyph(name).is_none());
        self.pale = names.iter().filter(|name| lacks(name)).cloned().collect();
        let there = if self.pale.is_empty() { names } else { names.iter().filter(|name| !lacks(name)).cloned().collect() };
        self.pale_with = there.clone();
        cx.desk(move |_, stand| stand.picked = there);
    }

    /// Selects one glyph alone and makes it the one the keys act on.
    fn pick_one(&mut self, name: &str, cx: &Cx<'_>) {
        self.anchor = Some(name.to_owned());
        self.cursor = Some(name.to_owned());
        self.select(cx, Picked::from_iter([name.to_owned()]));
    }

    /// A click selects one glyph; with ⌘ it adds or takes away, with ⇧ it selects up to it.
    fn choose(&mut self, ui: &Ui, name: &str, cx: &Cx<'_>, list: &List) {
        let keys = ui.input(|input| input.modifiers);
        if keys.shift
            && let Some((from, to)) = self.anchor.as_deref().and_then(|anchor| list.place(anchor)).zip(list.place(name))
        {
            let mut names = self.all_picked(cx);
            names.extend(list.between(from, to).cloned());
            self.cursor = Some(name.to_owned());
            self.select(cx, names);
        } else if keys.command {
            self.anchor = Some(name.to_owned());
            self.cursor = Some(name.to_owned());
            let mut names = self.all_picked(cx);
            if !names.remove(name) {
                names.insert(name.to_owned());
            }
            self.select(cx, names);
        } else {
            self.pick_one(name, cx);
        }
    }

    /// Opens the glyph, or all that are selected when it is one of them. One letter stands large, several in one line.
    fn open(&mut self, name: &str, cx: &Cx<'_>, list: &List) {
        let picked = self.all_picked(cx);
        let names = if picked.len() > 1 && picked.contains(name) {
            list.names.iter().filter(|name| picked.contains(*name)).cloned().collect()
        } else {
            vec![name.to_owned()]
        };
        let lacking: Vec<String> = names.iter().filter(|name| list.set.missing.contains_key(*name)).cloned().collect();
        if lacking.is_empty() {
            open(names, cx);
        } else {
            add_missing(lacking, Some(names), cx);
        }
    }

    /// The field in the place of a name. Return takes it, Esc leaves the name as it was.
    fn rename_field(&mut self, ui: &mut Ui, rect: Rect, cx: &Cx<'_>) {
        let Some((old, new)) = &mut self.renaming else { return };
        let taken = new != old && cx.font().is_some_and(|font| font.glyph(new).is_some());
        let ended = field_in_place(ui, rect.expand2(egui::vec2(0.0, 2.0)), "Name", new);
        let ending = (!taken && new != old && new.contains('.'))
            .then(|| self.ending.get(ui, cx, "glyph.nameAdvice", &json!({ "names": [new.trim()] })))
            .flatten()
            .filter(|answer| answer.asked.get("names").and_then(|names| names.get(0)).and_then(|name| name.as_str()) == Some(new.trim()))
            .and_then(|answer| ending_note(&answer));
        if let Some(said) = if taken { Some(t("This name is taken").to_owned()) } else { ending.map(|note| told(&note)) } {
            let look = Look::of(ui);
            let ink = if taken { look.bad } else { look.warn };
            let under = rect.translate(egui::vec2(0.0, rect.height() + 3.0));
            let painter = ui.ctx().layer_painter(egui::LayerId::new(egui::Order::Tooltip, egui::Id::unique("glyph.rename.taken")));
            let galley = painter.layout(said, egui::FontId::proportional(size::SMALL), ink, 260.0);
            let at = egui::Align2::CENTER_TOP.anchor_size(under.center_top(), galley.size());
            painter.rect_filled(at.expand(3.0), size::RADIUS, look.pane);
            painter.galley(at.min, galley, ink);
        }
        // Return on a name that is taken leaves the field open, to change it.
        let Some(ended) = ended.filter(|ended| !(taken && *ended == Typed::Entered)) else { return };
        let (old, new) = (std::mem::take(old), new.trim().to_owned());
        self.renaming = None;
        if ended == Typed::Left || taken || new.is_empty() || new == old {
            return;
        }
        cx.work(move |session, desk, stand| {
            let answer = match session.execute("glyph.rename", &json!({ "glyph": old, "newName": new, "updateFeatureCode": true })) {
                Ok(answer) => answer,
                Err(e) => return Some(e.to_string()),
            };
            // A typed code such as `uni0041` becomes the usual name.
            let name = answer.get("glyph").and_then(|name| name.as_str()).map_or(new, str::to_owned);
            if stand.picked.remove(&old) {
                stand.picked.insert(name.clone());
            }
            desk.renamed(&old, &name);
            acting::left_behind(&answer)
        });
    }
}

/// Adds a glyph, selects it and brings it into view.
fn add(name: String, cx: &Cx<'_>) {
    cx.work(move |session, _, stand| match offer::add(session, &name) {
        Ok(added) => {
            if !added.is_empty() {
                stand.picked = added.into_iter().collect();
                stand.overview.wish = Some(rows::SHOW);
            }
            None
        }
        Err(said) => Some(said),
    });
}

/// Adds glyphs of the set that is shown which the font lacks, in one step of Undo, and opens `then`.
fn add_missing(names: Vec<String>, then: Option<Vec<String>>, cx: &Cx<'_>) {
    let [entry] = cx.stand.overview.entries.as_slice() else { return };
    let params = json!({ "entry": entry, "glyphs": names });
    let master = cx.master().map(str::to_owned);
    cx.work(move |session, desk, stand| {
        if let Err(e) = session.execute("fontView.generateMissingGlyphs", &params) {
            return Some(plain(&e));
        }
        if let Some(names) = then {
            open_in(desk, stand, master, names);
        }
        None
    });
}

/// Opens glyphs in a tab: one in its own, large; several in one line.
fn open(names: Vec<String>, cx: &Cx<'_>) {
    let master = cx.master().map(str::to_owned);
    cx.desk(move |desk, stand| open_in(desk, stand, master, names));
}

fn open_in(desk: &mut Desk, stand: &mut Stand, master: Option<String>, names: Vec<String>) {
    let before = desk.tabs().len();
    let Some(id) = desk.open(&names) else { return };
    stand.front = Front::Tab(id);
    if desk.tabs().len() == before {
        return;
    }
    if let Some(tab) = desk.tab_mut(id) {
        if let Some(line) = tab.line_mut(0) {
            line.master = master;
        }
        tab.fit = Some(if names.len() == 1 { Fit::Letter } else { Fit::Line });
    }
}
