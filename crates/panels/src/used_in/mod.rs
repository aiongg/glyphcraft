//! 20.1.12 Used In: every glyph with the selected component, and the link that changes them all while one of them is
//! changed ([`follow`]).

mod cell;
mod follow;
#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::panic)]
mod tests;

use std::collections::{BTreeSet, HashMap};
use std::rc::Rc;
use std::sync::Arc;

use egui::{Align2, FontId, Label, Rect, RichText, ScrollArea, Sense, Stroke, StrokeKind, UiBuilder, pos2, vec2};
use glyphcraft_kit::controls::{fresh, icon_toggle, words_in};
use glyphcraft_kit::engine::cmd::same_change::{Shown, linked_to};
use glyphcraft_kit::engine::model::glyphdata::GlyphData;
use glyphcraft_kit::engine::model::review::Review;
use glyphcraft_kit::engine::model::{Font, Shape, ShapeId};
use glyphcraft_kit::state::Link;
use glyphcraft_kit::{Cx, Look, Part, Ui, Value, Way, gap, json, own, size, t};
use glyphcraft_widgets::Asked;

use crate::dimensions::open;
use cell::{Cell, Draws};
pub use follow::follow;

/// The least width of a cell.
const CELL: f32 = 62.0;

#[derive(Default)]
pub struct UsedIn {
    listed: Option<(Key, Rc<Listed>)>,
    /// The users of the glyph that is shared, or of the component's base, in the state of the font they were counted in.
    users: Option<((u64, u64, String, String), Rc<Vec<String>>)>,
    order: Asked,
    /// The Reviewed glyphs that don't show a form yet.
    waiting: Asked,
    /// The font before what is being dragged.
    rest: Option<(u64, Arc<Font>)>,
    /// How far up and down the cells reach, as it was before the drag.
    reach: (f64, f64),
}

/// What the panel is about.
enum About {
    /// One component of the open letter: the link can carry what is done to it to the others.
    Component { letter: String, base: String, master: String, at: usize, id: ShapeId },
    /// A glyph that others show as a component: they all change with it.
    Drawing { base: String, master: String, open: Option<String> },
}

/// What the list of a component's glyphs depends on. It stays as it was while the component is changed.
#[derive(PartialEq)]
struct Key {
    font: u64,
    letter: String,
    master: String,
    component: ShapeId,
    users: usize,
}

struct Listed {
    /// With the component in the same place, each with its place among the shapes.
    same: Vec<(String, usize)>,
    /// With it elsewhere: the link does not reach them.
    elsewhere: Vec<String>,
}

fn about(cx: &Cx<'_>) -> Option<About> {
    let font = cx.font()?;
    let master = cx.master()?.to_owned();
    let tab = cx.tab();
    let open = cx.letter()?;
    let outer = tab.and_then(|tab| tab.outer_letter()).map(str::to_owned);
    let inside = tab.is_some_and(|tab| !tab.inside().is_empty());
    let component = || {
        let tab = tab?;
        let layer = font.glyph(open)?.layer(&master)?;
        let is = |at: &usize| matches!(layer.shapes.get(*at), Some(Shape::Component(_)));
        let chosen: Vec<usize> = tab.selection.shapes.iter().copied().filter(is).collect();
        let all: Vec<usize> = (0..layer.shapes.len()).filter(is).collect();
        let [at] = *(if chosen.is_empty() { all } else { chosen }) else { return None };
        let Some(Shape::Component(own)) = layer.shapes.get(at) else { return None };
        Some(About::Component { letter: open.to_owned(), base: own.glyph.clone(), master: master.clone(), at, id: own.id })
    };
    let drawing = || About::Drawing { base: open.to_owned(), master: master.clone(), open: outer.clone().filter(|_| inside) };
    if inside { Some(drawing()) } else { component().or_else(|| Some(drawing())) }
}

/// A Reviewed glyph that has a form's letter at one of its places and shows another drawing.
struct Waiting {
    glyph: String,
    layer: String,
    component: usize,
    form: String,
}

impl Waiting {
    fn cell(&self) -> Cell {
        Cell { name: self.glyph.clone(), parts: vec![self.component], open: false, linked: false, take: true }
    }
}

/// The glyphs that show `base` as a component in `master`, in the order of the font.
fn users(font: &Font, base: &str, master: &str) -> Vec<String> {
    let shows = |shape: &Shape| matches!(shape, Shape::Component(own) if own.glyph == base);
    let of = font.glyphs.iter().filter(|glyph| glyph.layer(master).is_some_and(|layer| layer.shapes.iter().any(shows)));
    of.map(|glyph| glyph.name.to_string()).collect()
}

fn glyph_data() -> Option<&'static GlyphData> {
    static DATA: std::sync::OnceLock<Option<GlyphData>> = std::sync::OnceLock::new();
    DATA.get_or_init(|| GlyphData::new().ok()).as_ref()
}

fn say(ui: &mut Ui, words: &str) {
    let color = Look::of(ui).quiet;
    ui.add(Label::new(RichText::new(words).color(color)).wrap());
}

impl UsedIn {
    fn users(&mut self, cx: &Cx<'_>, base: &str, master: &str) -> Rc<Vec<String>> {
        let Some(doc) = cx.doc() else { return Rc::default() };
        let key = (doc.id, doc.revision, base.to_owned(), master.to_owned());
        if let Some((_, found)) = self.users.as_ref().filter(|(kept, _)| *kept == key) {
            return Rc::clone(found);
        }
        let found = Rc::new(users(&doc.font, base, master));
        self.users = Some((key, Rc::clone(&found)));
        found
    }

    /// `names` in the order of the Glyphs view.
    fn ordered(&self, ui: &Ui, cx: &Cx<'_>, master: &str, mut names: Vec<(String, usize)>) -> Vec<(String, usize)> {
        if let Some(answer) = self.order.get(ui, cx, "fontView.queryGlyphs", &json!({ "master": master })) {
            let all = answer.get("glyphs").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str);
            let place: HashMap<&str, usize> = all.enumerate().map(|(at, name)| (name, at)).collect();
            names.sort_by_key(|(name, _)| place.get(name.as_str()).copied().unwrap_or(usize::MAX));
        }
        names
    }

    fn component(&mut self, ui: &mut Ui, cx: &Cx<'_>, letter: &str, base: &str, master: &str, at: usize, id: ShapeId) {
        let Some(doc) = cx.doc() else { return };
        let users = self.users(cx, base, master);
        let key = Key { font: doc.id, letter: letter.to_owned(), master: master.to_owned(), component: id, users: users.len() };
        if self.listed.as_ref().is_none_or(|(kept, _)| *kept != key) {
            let same = linked_to(&doc.font, letter, master, at);
            let found: BTreeSet<&str> = same.iter().map(|(name, _)| name.as_str()).collect();
            let elsewhere = users.iter().filter(|name| *name != letter && !found.contains(name.as_str())).cloned().collect();
            self.listed = Some((key, Rc::new(Listed { same, elsewhere })));
        }
        let Some((_, listed)) = &self.listed else { return };
        let listed = Rc::clone(listed);
        let used = &cx.stand.used_in;
        let about = (letter.to_owned(), base.to_owned(), master.to_owned());
        if used.about.as_ref() != Some(&about) {
            // What was looked at and found good is left out until one puts it in.
            let reviewed = |name: &String| doc.font.glyph(name).is_some_and(|glyph| glyph.info.review() == Some(Review::Reviewed));
            let out: BTreeSet<String> = listed.same.iter().map(|(name, _)| name).filter(|name| reviewed(name)).cloned().collect();
            cx.desk(move |_, stand| {
                stand.used_in.about = Some(about);
                stand.used_in.out = out;
            });
        }
        let on = used.link.as_ref().is_some_and(|link| link.letter == letter && link.component == id);
        let count = listed.same.len() + 1;
        let link = Link {
            letter: letter.to_owned(),
            base: base.to_owned(),
            master: master.to_owned(),
            component: id,
            members: listed.same.clone(),
            seen: 0,
        };
        self.head(ui, cx, base, master, count, Some((on, link)));

        let mut cells = vec![Cell { name: letter.to_owned(), parts: vec![at], open: true, linked: false, take: false }];
        let same = self.ordered(ui, cx, master, listed.same.clone());
        cells.extend(same.into_iter().map(|(name, at)| Cell { name, parts: vec![at], open: false, linked: true, take: false }));
        let elsewhere = listed.elsewhere.iter().map(|name| (name.clone(), 0)).collect();
        let elsewhere = self.ordered(ui, cx, master, elsewhere);
        let elsewhere = elsewhere.into_iter().map(|(name, _)| {
            let parts = parts_of(&doc.font, &name, base, master);
            Cell { name, parts, open: false, linked: false, take: false }
        });
        let elsewhere: Vec<Cell> = elsewhere.collect();
        let waiting = self.waiting(ui, cx, base);
        cells.extend(waiting.iter().map(Waiting::cell));

        // While something is dragged the other glyphs are not changed yet: what they will be is worked out for those seen.
        let shown =
            self.rest.as_ref().filter(|_| used.held && on).and_then(|(_, rest)| Shown::of(rest, &doc.font, glyph_data()?, letter, master, at));
        if !used.held {
            self.reach = cell::reach(cx, doc, &[letter, base], master);
        }
        let draws = Draws { master: master.to_owned(), rest: self.before(cx), shown, held: used.held, reach: self.reach };
        list(ui, cx, &draws, &cells, &elsewhere, &waiting);
    }

    fn drawing(&mut self, ui: &mut Ui, cx: &Cx<'_>, base: &str, master: &str, open: Option<&str>) {
        let users = self.users(cx, base, master);
        let waiting = self.waiting(ui, cx, base);
        let Some(font) = cx.font() else { return };
        if users.is_empty() && waiting.is_empty() {
            say(ui, t("Select a component to see where it is used."));
            return;
        }
        self.head(ui, cx, base, master, users.len(), None);
        let mut names = self.ordered(ui, cx, master, users.iter().map(|name| (name.clone(), 0)).collect());
        if let Some(at) = names.iter().position(|(name, _)| Some(name.as_str()) == open) {
            let first = names.remove(at);
            names.insert(0, first);
        }
        let cells: Vec<Cell> = (names.into_iter())
            .map(|(name, _)| Cell { parts: parts_of(font, &name, base, master), open: Some(name.as_str()) == open, linked: false, take: false, name })
            .chain(waiting.iter().map(Waiting::cell))
            .collect();
        let held = cx.stand.used_in.held;
        if let Some(doc) = cx.doc().filter(|_| !held) {
            self.reach = cell::reach(cx, doc, &[open.unwrap_or(base), base], master);
        }
        let draws = Draws { master: master.to_owned(), rest: self.before(cx), shown: None, held, reach: self.reach };
        list(ui, cx, &draws, &cells, &[], &waiting);
    }

    fn waiting(&self, ui: &Ui, cx: &Cx<'_>, form: &str) -> Vec<Waiting> {
        let question = json!({ "glyph": form });
        let answer = self.waiting.get(ui, cx, "glyph.formWaiting", &question).filter(|answer| *answer.asked == question);
        let rows = answer.as_deref().and_then(|answer| answer["glyphs"].as_array());
        let one = |row: &Value| {
            Some(Waiting {
                glyph: row["glyph"].as_str()?.to_owned(),
                layer: row["layer"].as_str()?.to_owned(),
                component: usize::try_from(row["component"].as_u64()?).ok()?,
                form: form.to_owned(),
            })
        };
        rows.into_iter().flatten().filter_map(one).collect()
    }

    fn before(&self, cx: &Cx<'_>) -> Option<Arc<Font>> {
        let font = cx.doc()?.id;
        self.rest.as_ref().filter(|(kept, _)| cx.stand.used_in.held && *kept == font).map(|(_, rest)| Arc::clone(rest))
    }

    /// The component with its picture and name, how many glyphs, and the link. `link` is `None` for a shared drawing.
    fn head(&mut self, ui: &mut Ui, cx: &Cx<'_>, base: &str, master: &str, count: usize, link: Option<(bool, Link)>) {
        let look = Look::of(ui);
        let high = size::control() + gap::xs();
        let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), high), Sense::hover());
        let way = Way::of(rect);
        let picture = Rect::from_min_size(rect.min, vec2(high, high));
        let paper = way.rect(picture);
        ui.painter().rect(paper, size::RADIUS, look.paper, Stroke::new(1.0, look.line), StrokeKind::Inside);
        if let Some(doc) = cx.doc() {
            cell::alone(ui, cx, doc, base, master, paper.shrink(gap::xs() / 2.0));
        }
        let button = Rect::from_min_size(pos2(rect.right() - high, rect.top()), vec2(high, high));
        link_button(ui, cx, way.rect(button), link);
        let mut right = button.left() - gap::xs();
        if cx.font().is_some_and(|font| font.masters.len() > 1) {
            let place =
                Rect::from_min_size(pos2(right - size::control(), rect.center().y - size::control() / 2.0), vec2(size::control(), size::control()));
            let mut masters = ui.new_child(UiBuilder::new().max_rect(way.rect(place)).id_salt("masters"));
            let all = cx.stand.used_in.all_masters;
            if icon_toggle(&mut masters, "weights", "All Masters", all) && fresh(ui) {
                cx.desk(move |_, stand| stand.used_in.all_masters = !all);
            }
            right = place.left() - gap::xs();
        }
        let count = count.to_string();
        // As wide as its digits: the rest is for the name.
        let wide = ui.painter().layout_no_wrap(count.clone(), FontId::proportional(size::SMALL), look.quiet).size().x;
        let number = Rect::from_min_max(pos2(right - wide - gap::xs(), rect.top()), pos2(right, rect.bottom()));
        words_in(ui, way.rect(number), own(count), FontId::proportional(size::SMALL), look.quiet, Align2::RIGHT_CENTER);
        let name = Rect::from_min_max(pos2(picture.right() + gap::s(), rect.top()), pos2(number.left(), rect.bottom()));
        words_in(ui, way.rect(name), own(base), FontId::proportional(size::WORDS), look.text, Align2::LEFT_CENTER);
        ui.add_space(gap::s());
    }
}

fn link_button(ui: &mut Ui, cx: &Cx<'_>, rect: Rect, link: Option<(bool, Link)>) {
    let look = Look::of(ui);
    let shared = link.is_none();
    let on = link.as_ref().is_none_or(|(on, _)| *on);
    let sense = if shared { Sense::hover() } else { Sense::click() };
    let response = ui.interact(rect, ui.scope_id().with("link"), sense);
    let name = t("Change in All");
    response.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, !shared, on, name));
    let (ground, ink) = match on {
        true => (look.fill, look.on_hold),
        false if response.hovered() => (look.hover, look.text),
        false => (look.paper, look.text),
    };
    let edge = if on { look.fill } else { look.edge };
    ui.painter().rect(rect, size::RADIUS, ground, Stroke::new(1.0, edge), StrokeKind::Inside);
    glyphcraft_kit::icons::paint(ui.painter(), rect.center(), "link", size::ICON, ink);
    let hint = match (shared, on) {
        (true, _) => t("They all show this drawing"),
        (false, true) => t("Change only this glyph"),
        (false, false) => t("Change them all"),
    };
    let clicked = response.on_hover_text(hint).clicked();
    if let Some((on, link)) = link.filter(|_| clicked && fresh(ui)) {
        cx.desk(move |_, stand| stand.used_in.link = (!on).then_some(link));
    }
}

fn parts_of(font: &Font, glyph: &str, base: &str, master: &str) -> Vec<usize> {
    let layer = font.glyph(glyph).and_then(|glyph| glyph.layer(master));
    let shapes = layer.into_iter().flat_map(|layer| layer.shapes.iter().enumerate());
    shapes.filter(|(_, shape)| matches!(shape, Shape::Component(own) if own.glyph == base)).map(|(at, _)| at).collect()
}

/// The cells in lines, and under a heading of their own those the link does not reach. Only those seen are drawn.
fn list(ui: &mut Ui, cx: &Cx<'_>, draws: &Draws, cells: &[Cell], elsewhere: &[Cell], waiting: &[Waiting]) {
    ScrollArea::vertical().id_salt("used in").auto_shrink([false, false]).show_viewport(ui, |ui, seen| {
        let look = Look::of(ui);
        let width = ui.available_width();
        let columns = ((width / CELL).floor() as usize).max(1);
        let side = width / columns as f32;
        let high = side * 1.08;
        let heading = if elsewhere.is_empty() { 0.0 } else { size::control() + gap::s() };
        let lines = |count: usize| count.div_ceil(columns) as f32 * high;
        let (first, second) = (lines(cells.len()), lines(elsewhere.len()));
        let (all, _) = ui.allocate_exact_size(vec2(width, first + heading + second), Sense::hover());
        let (mut clicked, way) = (None, Way::of(all));
        for (group, top) in [(cells, 0.0), (elsewhere, first + heading)] {
            let from = ((seen.min.y - top) / high).floor().max(0.0) as usize;
            let to = ((seen.max.y - top) / high).ceil().max(0.0) as usize;
            let shown = group.iter().enumerate().skip(from.saturating_mul(columns)).take(to.saturating_sub(from).saturating_mul(columns));
            for (at, one) in shown {
                let at_column = (at % columns) as f32;
                let min = all.min + vec2(at_column * side, top + (at / columns) as f32 * high);
                let rect = way.rect(Rect::from_min_size(min, vec2(side, high))).shrink(1.5);
                clicked = one.show(ui, cx, draws, rect).or(clicked);
            }
        }
        if heading > 0.0 {
            let rect = Rect::from_min_size(all.min + vec2(0.0, first), vec2(width, heading));
            let count = elsewhere.len().to_string();
            words_in(ui, rect, "In another place", FontId::proportional(size::WORDS), look.text, Align2::LEFT_CENTER);
            words_in(ui, rect, own(count), FontId::proportional(size::SMALL), look.quiet, Align2::RIGHT_CENTER);
        }
        match clicked.filter(|_| fresh(ui)) {
            Some(cell::Did::Open(name)) => open(cx, name),
            Some(cell::Did::Turn(name)) => cx.desk(move |_, stand| {
                if !stand.used_in.out.remove(&name) {
                    stand.used_in.out.insert(name);
                }
            }),
            Some(cell::Did::Take(name)) => {
                if let Some(one) = waiting.iter().find(|one| one.glyph == name) {
                    let params = json!({ "glyph": one.glyph, "layer": one.layer, "components": [one.component], "form": one.form });
                    cx.run("component.setForm", params);
                }
            }
            None => {}
        }
    });
}

impl Part for UsedIn {
    fn show(&mut self, ui: &mut Ui, cx: &Cx<'_>) {
        if let Some(doc) = cx.doc()
            && !cx.stand.used_in.held
        {
            self.rest = Some((doc.id, Arc::clone(&doc.font)));
        }
        match about(cx) {
            Some(About::Component { letter, base, master, at, id }) => self.component(ui, cx, &letter, &base, &master, at, id),
            Some(About::Drawing { base, master, open }) => self.drawing(ui, cx, &base, &master, open.as_deref()),
            None => say(ui, t("Select a component to see where it is used.")),
        }
    }
}
