//! The frame of a panel: its body and bottom row, its sections, and the head that says what is selected.

use craft::ui::runtime::env::Env;
use egui::{Align2, CursorIcon, Id, Key, Layout, Rect, Role, ScrollArea, Sense, Ui, UiBuilder, Vec2, WidgetInfo, pos2, vec2};

use super::super::controls::focus_ring;
use super::super::icon::{self, Icon};
use super::super::text::{lay, lay_in, say};
use super::super::way::{self, Way};
use super::super::{part as room, press_on, take_keys};
use super::{IconButton, MenuRow, Reach, form, menu, salted};
use crate::app::tongue::Tongue;
use crate::places::tokens::{Look, bold, font, part, size};
use crate::places::used::Thing;
use crate::places::{Ask, PlaceCx};

/// Takes the distances between the things of a panel: 8 across, 6 down.
fn spaced(ui: &mut Ui) {
    ui.spacing_mut().item_spacing = vec2(part::M, part::S);
}

/// The body of a panel, over the room `ui` has: it scrolls, and what stands in it goes over its whole width. Sections and
/// [`what`] keep the margins themselves; put anything else into [`Section::bare`].
pub fn body<R>(ui: &mut Ui, id: impl std::hash::Hash + std::fmt::Debug, add: impl FnOnce(&mut Ui) -> R) -> R {
    super::super::bare_scroll(ui);
    let scroll = ScrollArea::vertical().id_salt(("panel.body", &id)).auto_shrink([false, false]);
    scroll.show(ui, |ui| flow(ui, id, add)).inner
}

/// [`body`] in a room that scrolls by itself, as the right pane of a place does.
pub fn flow<R>(ui: &mut Ui, id: impl std::hash::Hash + std::fmt::Debug, add: impl FnOnce(&mut Ui) -> R) -> R {
    let id = ui.scope_id().with(("panel.flow", id));
    form::of(ui, id, part::WORDS, |ui| {
        ui.spacing_mut().item_spacing = Vec2::ZERO;
        add(ui)
    })
}

/// [`body`] with a bottom row that stays in view. `below` draws the row, with [`foot`].
pub fn body_and_foot<R, F>(
    ui: &mut Ui,
    id: impl std::hash::Hash + std::fmt::Debug,
    add: impl FnOnce(&mut Ui) -> R,
    below: impl FnOnce(&mut Ui) -> F,
) -> (R, F) {
    let all = ui.available_rect_before_wrap();
    let line = (all.bottom() - part::foot()).max(all.top());
    let above = Rect::from_min_max(all.min, pos2(all.right(), line));
    let under = Rect::from_min_max(pos2(all.left(), line), all.max);
    let out = room(ui, above, "panel.above", Layout::top_down(egui::Align::Min), |ui| body(ui, id, add));
    let look = Look::of(ui);
    ui.painter().rect_filled(under, 0.0, look.pane);
    ui.painter().hline(under.x_range(), under.top() + 0.5, look.rule());
    let under = Rect::from_min_max(pos2(under.left(), under.top() + 1.0), under.max);
    let foot = room(ui, under, "panel.foot", Layout::left_to_right(egui::Align::Center), below);
    ui.allocate_rect(all, egui::Sense::hover());
    (out, foot)
}

/// An icon at the end of a head or in a bottom row: what it is called where it is pressed, and how it looks. With rows it
/// opens a menu, and the row that is picked answers in its place.
#[derive(Clone, Debug)]
pub struct HeadIcon<'a> {
    id: &'static str,
    button: IconButton<'a>,
    name: &'a str,
    rows: Vec<MenuRow>,
    /// What it deletes, when the key Delete presses it.
    deletes: Option<Thing>,
    /// What it gives when it was pressed for the master in use alone, and the end of its name then.
    only: Option<(&'static str, &'a str)>,
}

impl<'a> HeadIcon<'a> {
    pub fn new(id: &'static str, icon: Icon, name: &'a str) -> HeadIcon<'a> {
        HeadIcon { id, button: IconButton::new(icon, name), name, rows: Vec::new(), deletes: None, only: None }
    }

    #[must_use]
    pub fn key(self, key: &'a str) -> Self {
        HeadIcon { button: self.button.key(key), ..self }
    }

    #[must_use]
    pub fn on(self, on: bool) -> Self {
        HeadIcon { button: self.button.on(on), ..self }
    }

    #[must_use]
    pub fn off(self, off: bool) -> Self {
        HeadIcon { button: self.button.off(off), ..self }
    }

    /// It opens a menu of these rows.
    #[must_use]
    pub fn rows(self, rows: Vec<MenuRow>) -> Self {
        HeadIcon { button: self.button.flies(), rows, ..self }
    }

    /// It is the trash can of `thing`, which one picks in the panel ([`IconButton::deletes`]).
    #[must_use]
    pub fn deletes(self, thing: Thing) -> Self {
        HeadIcon { deletes: Some(thing), ..self }
    }

    /// It changes how a glyph is built, and gives `id` when that is for the master in use alone ([`IconButton::reach`]).
    #[must_use]
    pub fn only(self, id: &'static str, only: Option<&'a str>) -> Self {
        HeadIcon { only: only.map(|only| (id, only)), ..self }
    }

    pub(super) fn show(self, ui: &mut Ui, rect: Rect) -> Option<&'static str> {
        if let Some((id, only)) = self.only {
            return self.button.reach(ui, rect, Some(only)).map(|reach| if reach == Reach::Only { id } else { self.id });
        }
        if let Some(thing) = self.deletes {
            return self.button.deletes(ui, rect, || thing).then_some(self.id);
        }
        let response = self.button.show(ui, rect);
        if self.rows.is_empty() {
            return response.clicked().then_some(self.id);
        }
        menu(ui, &response, self.name, &self.rows)
    }
}

/// `icons` from the end of `line`, a part of the row that `way` turns, the last one outermost. Gives where they begin, counted
/// from the left, and what was pressed.
fn at_end(ui: &mut Ui, way: Way, line: Rect, icons: Vec<HeadIcon<'_>>) -> (f32, Option<&'static str>) {
    let (mut right, mut pressed) = (line.right(), None);
    for icon in icons.into_iter().rev() {
        let rect = Rect::from_center_size(pos2(right - part::slot() / 2.0, line.center().y), vec2(part::slot(), part::slot()));
        right = rect.left();
        pressed = icon.show(ui, way.rect(rect)).or(pressed);
    }
    (right, pressed)
}

/// The bottom row of a panel: `left` is what adds, where one begins to read, `right` what stands at the end, where the trash can is always the last
/// one. Gives the id of the icon or of the row of its menu that was pressed.
pub fn foot(ui: &mut Ui, left: Vec<HeadIcon<'_>>, right: Vec<HeadIcon<'_>>) -> Option<&'static str> {
    let line = ui.available_rect_before_wrap();
    let side = part::slot();
    let square = |x: f32| Way::of(line).rect(Rect::from_min_size(pos2(x, line.center().y - side / 2.0), vec2(side, side)));
    let mut pressed = None;
    let mut x = line.left() + part::S;
    for icon in left {
        pressed = icon.show(ui, square(x)).or(pressed);
        x += side;
    }
    let mut x = line.right() - part::S - side * right.len() as f32;
    for icon in right {
        pressed = icon.show(ui, square(x)).or(pressed);
        x += side;
    }
    pressed
}

craft::ui::words! {
    pub struct FoldWords {
        collapse_all: "glyphcraftSections.collapseAll" = "Collapse All Sections";
        expand_all: "glyphcraftSections.expandAll" = "Expand All Sections";
        panel_menu: "glyphcraftSections.panelMenu" = "Panel Menu";
    }
}

const FOLD_ALL: &str = "foldSections";
const OPEN_ALL: &str = "openSections";

/// The two rows of the menu of a panel that fold and open all its sections; [`fold_picked`] answers them.
pub fn fold_rows(ui: &Ui) -> [MenuRow; 2] {
    let words = Env::of(ui).words::<FoldWords>();
    [MenuRow::new(FOLD_ALL, words.collapse_all.as_str()), MenuRow::new(OPEN_ALL, words.expand_all.as_str())]
}

/// Whether `row` is one of [`fold_rows`]; then every section drawn with `cx` from here on is folded, or opened.
pub fn fold_picked(row: &str, cx: &mut PlaceCx<'_>) -> bool {
    let to = match row {
        FOLD_ALL => true,
        OPEN_ALL => false,
        _ => return false,
    };
    cx.folding = Some(to);
    true
}

/// What [`fold_picked`] would set for `row`, for a panel whose rows are answered before its form is drawn.
pub fn fold_of(row: &str) -> Option<bool> {
    (row == FOLD_ALL || row == OPEN_ALL).then_some(row == FOLD_ALL)
}

/// The tabs of a panel of Properties that stands outside the dock and has no rows of its own in its menu.
pub fn fold_tabs(ui: &mut Ui, cx: &mut PlaceCx<'_>, id: Id, title: &str) {
    let words = Env::of(ui).words::<FoldWords>();
    let (_, picked) = tabs(ui, id, &[title], 0, (words.panel_menu.as_str(), &fold_rows(ui)));
    if let Some(row) = picked {
        fold_picked(row, cx);
    }
}

/// A section of a panel: its head folds it, and the icons at the end of the head add, delete, or show the glyphs in the
/// grid.
#[derive(Debug)]
pub struct Section<'a> {
    id: &'static str,
    title: &'a str,
    count: Option<usize>,
    icons: Vec<HeadIcon<'a>>,
    shut: bool,
    empty: bool,
}

impl<'a> Section<'a> {
    /// `id` names it in what the window keeps folded: `panel.section`, the same in every font.
    pub fn new(id: &'static str, title: &'a str) -> Section<'a> {
        Section { id, title, count: None, icons: Vec::new(), shut: false, empty: false }
    }

    /// The number beside the title.
    #[must_use]
    pub fn count(self, count: usize) -> Self {
        Section { count: Some(count), ..self }
    }

    /// One more icon at the end of the head, in the order one reads.
    #[must_use]
    pub fn icon(mut self, icon: HeadIcon<'a>) -> Self {
        self.icons.push(icon);
        self
    }

    /// It is folded until the person opens it.
    #[must_use]
    pub fn shut(self) -> Self {
        Section { shut: true, ..self }
    }

    /// There is nothing in it: only the head shows, with its icons and without a chevron.
    #[must_use]
    pub fn empty(self, empty: bool) -> Self {
        Section { empty, ..self }
    }

    /// Shows it; `add` draws what is in it while it is open. Gives the id of the icon that was pressed.
    pub fn show(self, ui: &mut Ui, cx: &mut PlaceCx<'_>, add: impl FnOnce(&mut Ui, &mut PlaceCx<'_>)) -> Option<&'static str> {
        // The window keeps the sections that are not as they began.
        let turned = (cx.folded)(self.id);
        let shut = turned != self.shut;
        if let Some(fold) = cx.folding.filter(|fold| !self.empty && *fold != shut) {
            cx.asks.push(Ask::Fold { section: self.id, folded: fold != self.shut });
        }
        ui.push_id(self.id, |ui| {
            let look = Look::of(ui);
            let rect = ui.allocate_space(vec2(ui.available_width(), part::head() + 1.0)).1;
            ui.painter().hline(rect.x_range(), rect.top() + 0.5, look.rule());
            let way = Way::of(rect);
            let line = Rect::from_min_max(pos2(rect.left() + part::SIDE, rect.top() + 1.0), pos2(rect.right() - part::S, rect.bottom()));
            let (end, pressed) = at_end(ui, way, line, self.icons);
            let title = way.rect(Rect::from_min_max(pos2(rect.left(), line.top()), pos2(end, line.bottom())));
            let response = press_on(ui, title, ui.scope_id().with("panel.fold"), self.title, !self.empty, !shut && !self.empty);
            focus_ring(ui, &response, title.shrink(part::XS), look);
            let count = self.count.map(|count| lay(ui.painter(), &Tongue::of(ui).count(count), font(part::TEXT), look.quiet));
            let kept = count.as_ref().map_or(0.0, |count| count.size().x + part::S);
            let words = lay_in(ui.painter(), self.title, bold(part::TEXT), look.text, end - line.left() - kept - part::XS);
            let (at, wide, cut) = (way.rect(Align2::LEFT_CENTER.anchor_size(line.left_center(), words.size())).min, words.size().x, words.elided);
            ui.painter().galley(at, words, look.text);
            if let Some(count) = count {
                let at = way.rect(Align2::LEFT_CENTER.anchor_size(pos2(line.left() + wide + part::S, line.center().y), count.size())).min;
                ui.painter().galley(at, count, look.quiet);
            }
            if !self.empty {
                let at = Rect::from_center_size(pos2(rect.left() + part::S, line.center().y), Vec2::splat(part::CHEVRON));
                icon::paint(ui.painter(), way.rect(at), if shut { Icon::Fold } else { Icon::Down }, part::CHEVRON, look.quiet);
            }
            let clicked = response.clicked();
            if cut {
                let _ = response.on_hover_text(self.title);
            }
            if clicked && !self.empty {
                cx.asks.push(Ask::Fold { section: self.id, folded: !turned });
            }
            if !shut && !self.empty {
                inside(ui, |ui| add(ui, cx));
                ui.add_space(part::L);
            }
            pressed
        })
        .inner
    }

    /// What stands between two heads without one of its own, such as the first fields under [`what`].
    pub fn bare<R>(ui: &mut Ui, id: &'static str, add: impl FnOnce(&mut Ui) -> R) -> R {
        let out = ui.push_id(id, |ui| inside(ui, add)).inner;
        ui.add_space(part::L);
        out
    }

    /// The line between two of [`Section::bare`].
    pub fn line(ui: &mut Ui) {
        let rest = ui.available_rect_before_wrap();
        ui.painter().hline(rest.x_range(), rest.top() + 0.5, Look::of(ui).rule());
        ui.add_space(part::L);
    }
}

/// Draws `add` between the two margins of a panel.
fn inside<R>(ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> R {
    let all = ui.available_rect_before_wrap();
    let rect = Rect::from_min_max(pos2(all.left() + part::SIDE, all.top()), pos2(all.right() - part::SIDE, all.bottom()));
    let mut child = ui.new_child(UiBuilder::new().max_rect(rect).layout(way::layout(Layout::top_down(egui::Align::Min))));
    spaced(&mut child);
    let out = add(&mut child);
    ui.allocate_space(vec2(all.width(), child.min_rect().height()));
    out
}

/// What the picture at the head of Properties shows.
pub enum Kind<'a> {
    /// The icon of the kind of thing: a node, a path, a guide.
    Icon(Icon),
    /// Something of the font, such as the glyph: it paints into the room it is given.
    Paint(&'a dyn Fn(&Ui, Rect)),
}

/// The head of Properties: the picture, the name of the thing, a quiet word at the end (its code, its number of nodes),
/// and icons. Gives the id of the icon that was pressed.
pub fn what(ui: &mut Ui, kind: Kind<'_>, name: &str, quiet: &str, icons: Vec<HeadIcon<'_>>) -> Option<&'static str> {
    let look = Look::of(ui);
    let rect = ui.allocate_space(vec2(ui.available_width(), part::what())).1;
    let room = Rect::from_center_size(pos2(rect.left() + part::SIDE + part::PICTURE / 2.0, rect.center().y), Vec2::splat(part::PICTURE));
    let way = Way::of(rect);
    let picture = way.rect(room);
    ui.painter().rect(picture, look.radius_chip, look.paper, look.rule(), egui::StrokeKind::Inside);
    match kind {
        Kind::Icon(icon) => icon::paint(ui.painter(), picture, icon, size::icon(), look.icon),
        Kind::Paint(paint) => paint(ui, picture.shrink(2.0)),
    }
    let line = Rect::from_min_max(pos2(room.right() + part::M, rect.top()), pos2(rect.right() - part::S, rect.bottom()));
    let bare = icons.is_empty();
    let (mut end, pressed) = salted(ui, "panel.what", |ui| at_end(ui, way, line, icons));
    if !quiet.is_empty() {
        let at = pos2(if bare { end - part::S } else { end - part::XS }, line.center().y);
        end = way.rect(say(ui, way.pos(at), way.anchor(Align2::RIGHT_CENTER), quiet, font(part::TEXT), look.quiet)).left();
    }
    let words = lay_in(ui.painter(), name, bold(part::TITLE), look.text, end - part::M - line.left());
    let cut = words.elided;
    ui.painter().galley(way.rect(Align2::LEFT_CENTER.anchor_size(line.left_center(), words.size())).min, words, look.text);
    let area = Rect::from_min_max(line.min, pos2(end, line.bottom()));
    if cut {
        super::super::tip(ui, "panel.what.name", way.rect(area), name);
    }
    pressed
}

/// A bar over the sections: what holds for all of the panel, such as "All masters". The sign of an error is red. Gives the
/// id of the icon that was pressed.
pub fn banner(ui: &mut Ui, icon: Icon, words: &str, icons: Vec<HeadIcon<'_>>) -> Option<&'static str> {
    let look = Look::of(ui);
    let rect = ui.allocate_space(vec2(ui.available_width(), part::head())).1;
    ui.painter().rect_filled(rect, 0.0, look.band);
    ui.painter().hline(rect.x_range(), rect.bottom() - 0.5, look.rule());
    let sign = Rect::from_center_size(pos2(rect.left() + part::SIDE + size::icon() / 2.0, rect.center().y), Vec2::splat(size::icon()));
    let colour = if icon == Icon::Fault { look.bad } else { look.icon };
    let way = Way::of(rect);
    icon::paint(ui.painter(), way.rect(sign), icon, size::icon(), colour);
    let line = Rect::from_min_max(pos2(sign.right() + part::M, rect.top()), pos2(rect.right() - part::S, rect.bottom()));
    let (end, pressed) = salted(ui, "panel.banner", |ui| at_end(ui, way, line, icons));
    let room = way.rect(Rect::from_min_max(line.min, pos2((end - part::XS).max(line.left()), line.bottom())));
    super::super::lay_line(ui, room.left_center(), words, font(part::TEXT), look.text, room.width());
    pressed
}

/// The tabs of a panel that stands outside the dock, as in the panes of the other screens, and the three dots with the
/// menu of the panel. In the dock both are the dock's (`edit::frame`). Gives the tab that was pressed and the row that was
/// picked.
pub fn tabs(ui: &mut Ui, id: Id, all: &[&str], front: usize, more: (&str, &[MenuRow])) -> (Option<usize>, Option<&'static str>) {
    row_of_tabs(ui, id, all, front, more, false)
}

/// The tabs a panel has inside, over the row the dock draws for it. They leave the pointer to what lies under them, so that
/// one still pulls the panel out by its row.
pub fn tabs_over(ui: &mut Ui, id: Id, all: &[&str], front: usize) -> Option<usize> {
    row_of_tabs(ui, id, all, front, ("", &[]), true).0
}

fn row_of_tabs(ui: &mut Ui, id: Id, all: &[&str], front: usize, more: (&str, &[MenuRow]), over: bool) -> (Option<usize>, Option<&'static str>) {
    let look = Look::of(ui);
    let rect = ui.allocate_space(vec2(ui.available_width(), part::tabs())).1;
    ui.painter().rect_filled(rect, 0.0, look.frame);
    let side = if all.len() > 2 { part::M } else { part::L };
    let way = Way::of(rect);
    let (mut x, mut pressed) = (rect.left(), None);
    for (nth, words) in all.iter().enumerate() {
        let on = nth == front;
        let face = if on { bold(part::TEXT) } else { font(part::TEXT) };
        let laid = lay(ui.painter(), words, face, if on { look.text } else { look.quiet });
        let tab = Rect::from_min_size(pos2(x, rect.top()), vec2(laid.size().x.ceil() + 2.0 * side, rect.height()));
        x = tab.right();
        let tab = way.rect(tab);
        let id = id.with(("tab", nth));
        let (response, clicked, hovered) = if over {
            let response = ui.interact(tab, id, Sense::focusable_noninteractive());
            response.widget_info(|| WidgetInfo::selected(Role::Button, true, on, words));
            let hovered = ui.rect_contains_pointer(tab);
            let mut chosen = false;
            if response.has_focus() {
                take_keys(ui, |key, _| {
                    let presses = matches!(key, Key::Enter | Key::Space);
                    chosen |= presses;
                    presses
                });
            }
            let clicked = chosen || (hovered && ui.input(|i| i.pointer.primary_clicked()));
            if hovered {
                ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
            }
            (response, clicked, hovered)
        } else {
            let response = press_on(ui, tab, id, words, true, on);
            let (clicked, hovered) = (response.clicked(), response.hovered());
            (response, clicked, hovered)
        };
        if on {
            ui.painter().rect_filled(tab, 0.0, look.pane);
        }
        focus_ring(ui, &response, tab.shrink(part::XS), look);
        let colour = if on || hovered { look.text } else { look.quiet };
        ui.painter().galley_with_override_text_color(Align2::CENTER_CENTER.anchor_size(tab.center(), laid.size()).min, laid, colour);
        if clicked && !on {
            pressed = Some(nth);
        }
    }
    let (name, rows) = more;
    if rows.is_empty() {
        return (pressed, None);
    }
    let at = way.rect(Rect::from_min_max(pos2(rect.right() - rect.height(), rect.top()), rect.max));
    let picked = salted(ui, id.with("more"), |ui| {
        let response = IconButton::new(Icon::Dots, name).show(ui, at);
        menu(ui, &response, name, rows)
    });
    (pressed, picked)
}
