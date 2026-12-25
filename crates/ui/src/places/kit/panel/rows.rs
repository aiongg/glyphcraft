//! Rows: of a list, of the tree of layers, the strip of glyphs, and what stands where a list is empty.

use std::hash::Hash;
use std::sync::Arc;

use craft_ext::ui::runtime::clicks;
use craft_ext::ui::runtime::shown::passes;
use egui::{
    Align2, Color32, Id, Modifiers, Painter, Rect, Response, Role, ScrollArea, Sense, Shape, Stroke, StrokeKind, Ui, UiBuilder, Vec2, WidgetInfo,
    pos2, vec2,
};

use super::super::controls::focus_ring;
use super::super::field::{Shape as FieldShape, typed_in, typing_ended};
use super::super::icon::{self, Icon};
use super::super::text::{lay, lay_in, lay_line, lay_lines, say};
use super::super::way::Way;
use super::super::{part as room, press_on};
use super::{HeadIcon, check_at, faded, salted, tip};
use crate::places::shared::cell::{self, Cell};
use crate::places::shared::ink::Ink;
use crate::places::shared::store::View;
use crate::places::tokens::{Look, bold, font, part, size};

/// The most a [`Row::before`] takes, in parts of the row.
const BEFORE: f32 = 1.0 / 3.0;

/// Something that paints into the room it is given.
type Paint<'a> = &'a dyn Fn(&Ui, Rect);

/// Draws `add`, the rows of a list, without room between them.
pub fn list<R>(ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> R {
    ui.scope(|ui| {
        ui.spacing_mut().item_spacing = Vec2::ZERO;
        add(ui)
    })
    .inner
}

/// A list of `count` rows, each `part::row()` high, that scrolls in at most `high` points and draws only the rows one sees.
/// `row` draws the one at a place.
pub fn long_list(ui: &mut Ui, id: impl Hash + std::fmt::Debug, high: f32, count: usize, mut row: impl FnMut(&mut Ui, usize)) {
    list(ui, |ui| {
        super::super::bare_scroll(ui);
        let one = part::row();
        let scroll = ScrollArea::vertical().id_salt(super::super::scroll_id(ui, ("panel.list", id))).max_height(high).auto_shrink([false, true]);
        scroll.show_rows(ui, one, count, |ui, seen| {
            for nth in seen {
                row(ui, nth);
            }
        });
    });
}

/// What was done with a [`Row`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum RowTurn {
    /// Pressed, with these keys held: Shift and Cmd select several.
    Press(Modifiers),
    /// Pressed twice.
    Open,
    Check(bool),
    /// The icon with this id was pressed, or this row of its menu.
    Icon(&'static str),
}

/// A row of a list, over the margins of the panel.
pub struct Row<'a> {
    id: Id,
    name: &'a str,
    before: &'a str,
    quiet: &'a str,
    end: Option<(f32, Paint<'a>)>,
    icon: Option<Icon>,
    paint: Option<(f32, Paint<'a>)>,
    drawn: Option<Paint<'a>>,
    high: f32,
    icons: Vec<HeadIcon<'a>>,
    check: Option<Option<bool>>,
    sign: Option<(Icon, Color32, &'a str)>,
    grip: bool,
    on: bool,
    off: bool,
    plain: bool,
}

impl<'a> Row<'a> {
    pub fn new(id: impl Hash + std::fmt::Debug, name: &'a str) -> Row<'a> {
        Row {
            id: Id::unique(("panel.row", id)),
            name,
            before: "",
            quiet: "",
            end: None,
            icon: None,
            paint: None,
            drawn: None,
            high: part::row(),
            icons: Vec::new(),
            check: None,
            sign: None,
            grip: false,
            on: false,
            off: false,
            plain: false,
        }
    }

    /// Quiet words before what is [`Row::drawn`], cut with … where they take more than a third of the row. What the row is
    /// called has them whole.
    #[must_use]
    pub fn before(self, before: &'a str) -> Self {
        Row { before, ..self }
    }

    /// The quiet words at its end.
    #[must_use]
    pub fn quiet(self, quiet: &'a str) -> Self {
        Row { quiet, ..self }
    }

    /// At its end stands what `paint` draws, `width` points wide: the glyph it is about.
    #[must_use]
    pub fn end(self, width: f32, paint: Paint<'a>) -> Self {
        Row { end: Some((width, paint)), ..self }
    }

    #[must_use]
    pub fn icon(self, icon: Icon) -> Self {
        Row { icon: Some(icon), ..self }
    }

    /// Before the name stands what `paint` draws, `width` points wide: a glyph, a swatch.
    #[must_use]
    pub fn paint(self, width: f32, paint: Paint<'a>) -> Self {
        Row { paint: Some((width, paint)), ..self }
    }

    /// What `paint` draws stands in place of the name, which is still what the row is called and says in its tooltip.
    #[must_use]
    pub fn drawn(self, paint: Paint<'a>) -> Self {
        Row { drawn: Some(paint), ..self }
    }

    /// How high it is, for a row whose picture needs more than [`part::row`]. Not in a [`long_list`].
    #[must_use]
    pub fn high(self, high: f32) -> Self {
        Row { high, ..self }
    }

    /// Icons at its end, which show while the pointer is on the row or the row is selected.
    #[must_use]
    pub fn icons(self, icons: Vec<HeadIcon<'a>>) -> Self {
        Row { icons, ..self }
    }

    /// A check before the name; `None` for one that is neither on nor off.
    #[must_use]
    pub fn check(self, on: Option<bool>) -> Self {
        Row { check: Some(on), ..self }
    }

    /// It is dragged to another place in the list: the response has the drag.
    #[must_use]
    pub fn grip(self) -> Self {
        Row { grip: true, ..self }
    }

    #[must_use]
    pub fn on(self, on: bool) -> Self {
        Row { on, ..self }
    }

    #[must_use]
    pub fn off(self, off: bool) -> Self {
        Row { off, ..self }
    }

    /// A sign after the quiet words, called `name`: a warning, an error.
    #[must_use]
    pub fn sign(self, icon: Icon, colour: Color32, name: &'a str) -> Self {
        Row { sign: Some((icon, colour, name)), ..self }
    }

    /// It keeps to the room it is given instead of going over the margins, as in a popover.
    #[must_use]
    pub fn plain(self) -> Self {
        Row { plain: true, ..self }
    }

    /// Shows it. The response is for a menu ([`super::context_menu`]) and for a drag.
    pub fn show(self, ui: &mut Ui) -> (Response, Option<RowTurn>) {
        let look = Look::of(ui);
        let given = ui.allocate_space(vec2(ui.available_width(), self.high)).1;
        let rect = if self.plain { given } else { over_margins(ui, given) };
        let id = ui.scope_id().with(self.id);
        let response = pressable(ui, rect, id, self.name, (self.on, self.off, self.grip));
        let over = !self.off && ui.rect_contains_pointer(rect);
        if self.on || over {
            let corner = if self.plain { look.radius_chip } else { 0.0 };
            ui.painter().rect_filled(rect, corner, faded(if self.on { look.soft } else { look.hover }, self.off));
        }
        if over && !self.icons.is_empty() {
            ui.data_mut(|d| d.insert_temp(last_row(), id));
        }
        focus_ring(ui, &response, rect.shrink(3.0), look);
        let mut turn = pressed(ui, &response);

        let (way, middle) = (Way::of(rect), rect.center().y);
        let mut left = rect.left() + if self.plain { part::M } else { part::SIDE };
        if self.grip {
            let at = Rect::from_center_size(pos2(left + part::CHEVRON / 2.0, middle), Vec2::splat(part::L));
            icon::paint(ui.painter(), way.rect(at), Icon::Grip, part::L, faded(look.quiet, self.off));
            left += part::L + part::XS;
        }
        if let Some(on) = self.check {
            let at = Rect::from_min_size(pos2(left, rect.top()), vec2(part::BOX, rect.height()));
            if let Some(on) = salted(ui, self.id, |ui| check_at(ui, way.rect(at), self.name, on, self.off)) {
                turn = Some(RowTurn::Check(on));
            }
            left = at.right() + part::M;
        }
        if let Some(icon) = self.icon {
            let at = Rect::from_center_size(pos2(left + size::icon() / 2.0, middle), Vec2::splat(size::icon()));
            icon::paint(ui.painter(), way.rect(at), icon, size::icon(), faded(if self.on { look.hold } else { look.icon }, self.off));
            left = at.right() + part::S;
        }
        if let Some((width, paint)) = self.paint {
            paint(ui, way.rect(Rect::from_min_max(pos2(left, rect.top()), pos2(left + width, rect.bottom()))));
            left += width + part::S;
        }

        let mut right = rect.right() - part::S;
        let shows = self.on || over || (!self.icons.is_empty() && stays(ui, id));
        let side = part::row_icon();
        // The room for them is made in every pass: what stands under the row keeps its ids while the pointer comes and goes.
        let icon = salted(ui, self.id, |ui| {
            let mut chosen = None;
            for icon in self.icons.into_iter().rev().filter(|_| shows) {
                let at = Rect::from_min_size(pos2(right - side, middle - side / 2.0), Vec2::splat(side));
                right = at.left();
                chosen = icon.show(ui, way.rect(at)).or(chosen);
            }
            chosen
        });
        turn = icon.map(RowTurn::Icon).or(turn);
        if let Some((sign, colour, name)) = self.sign {
            let at = Rect::from_min_size(pos2(right - size::icon(), middle - size::icon() / 2.0), Vec2::splat(size::icon()));
            icon::paint(ui.painter(), way.rect(at), sign, size::icon(), faded(colour, self.off));
            super::super::tip(ui, ("row.sign", self.id), way.rect(at), name);
            right = at.left() - part::S;
        }
        if let Some((width, paint)) = self.end {
            paint(ui, way.rect(Rect::from_min_max(pos2(right - width, rect.top()), pos2(right, rect.bottom()))));
            right -= width + part::S;
        }
        if !self.quiet.is_empty() {
            let at = pos2(right - part::XS, middle);
            let said = say(ui, way.pos(at), way.anchor(Align2::RIGHT_CENTER), self.quiet, font(part::TEXT), faded(look.quiet, self.off));
            right = way.rect(said).left() - part::S;
        }
        if !self.before.is_empty() {
            let ink = faded(look.quiet, self.off);
            let laid = lay_in(ui.painter(), self.before, font(part::TEXT), ink, (rect.width() * BEFORE).min(right - left));
            let at = Align2::LEFT_CENTER.anchor_size(pos2(left, middle), laid.size());
            ui.painter().galley(way.rect(at).min, laid, ink);
            left = at.right() + part::S;
        }
        if let Some(paint) = self.drawn {
            paint(ui, way.rect(Rect::from_min_max(pos2(left, rect.top()), pos2(right.max(left), rect.bottom()))));
            return (tip(ui, response, self.name, ""), turn);
        }
        let ink = faded(look.text, self.off);
        let laid = lay_in(ui.painter(), self.name, font(part::TEXT), ink, right - left);
        let cut = laid.elided;
        ui.painter().galley(way.rect(Align2::LEFT_CENTER.anchor_size(pos2(left, middle), laid.size())).min, laid, ink);
        (if cut { tip(ui, response, self.name, "") } else { response }, turn)
    }
}

/// `given` over the margins of the panel. In a list that stands outside of a section `given` has them in it already.
fn over_margins(ui: &Ui, given: Rect) -> Rect {
    let over = given.expand2(vec2(part::SIDE, 0.0));
    if over.left() < ui.clip_rect().left() - 0.5 { given } else { over }
}

/// Whether the icons of the row `id` stay although the pointer is not on it: it went from there to the menu one of them
/// opened, which would close without its icon.
fn stays(ui: &Ui, id: Id) -> bool {
    let above = |at| ui.ctx().layer_id_at(at).is_some_and(|layer| layer != ui.layer_id());
    ui.data(|d| d.get_temp::<Id>(last_row())) == Some(id) && ui.ctx().pointer_hover_pos().is_some_and(above)
}

/// Where it is kept which row the pointer was on last.
fn last_row() -> Id {
    Id::unique("places.panel.row.last")
}

/// The room of a row to press, and to drag when it `drags`.
fn pressable(ui: &Ui, rect: Rect, id: Id, name: &str, (on, off, drags): (bool, bool, bool)) -> Response {
    let sense = match (off, drags) {
        (true, _) => Sense::hover(),
        (_, true) => Sense::click_and_drag(),
        _ => Sense::click(),
    };
    let response = ui.interact(rect, id, sense);
    response.widget_info(|| WidgetInfo::selected(Role::Button, !off, on, name));
    response
}

/// What a press on a row was.
fn pressed(ui: &Ui, response: &Response) -> Option<RowTurn> {
    if clicks::twice(response) {
        Some(RowTurn::Open)
    } else if response.clicked() {
        Some(RowTurn::Press(ui.input(|i| i.modifiers)))
    } else {
        None
    }
}

/// The small quiet words over a list: what its columns are, or how many it has. `left` stands where one begins to read.
pub fn over_list(ui: &mut Ui, left: &str, right: &str) {
    let look = Look::of(ui);
    let rect = ui.allocate_space(vec2(ui.available_width(), part::over_list())).1;
    let rect = over_margins(ui, rect).shrink2(vec2(part::SIDE, 0.0));
    let (way, face) = (Way::of(rect), font(part::OVER_LIST));
    let end = if right.is_empty() {
        rect.right()
    } else {
        way.rect(say(ui, way.pos(rect.right_center()), way.anchor(Align2::RIGHT_CENTER), right, face.clone(), look.quiet)).left() - part::M
    };
    let room = way.rect(Rect::from_min_max(rect.min, pos2(end.max(rect.left()), rect.bottom())));
    lay_line(ui, room.left_center(), left, face, look.quiet, room.width());
}

/// Where something that is dragged goes, beside or into the row under it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Edge {
    Above,
    Into,
    Below,
}

impl Edge {
    /// The one at the height `y` of a row in `rect`; `into` for a row that takes others into it.
    pub fn at(rect: Rect, y: f32, into: bool) -> Edge {
        let share = (y - rect.top()) / rect.height().max(1.0);
        match (into, share) {
            (true, share) if share > 0.25 && share < 0.75 => Edge::Into,
            (_, share) if share < 0.5 => Edge::Above,
            _ => Edge::Below,
        }
    }
}

/// What was done with a [`LayerRow`].
#[derive(Clone, Debug, PartialEq)]
pub enum LayerTurn {
    Press(Modifiers),
    /// Pressed twice: begin to rename it.
    Open,
    /// The chevron: fold what is in it, or unfold it.
    Fold,
    /// What the sign is to be.
    Eye(bool),
    Lock(bool),
    Export(bool),
    /// Another name was entered. The renaming ends with it.
    Rename(String),
    /// The renaming ends and the name stays.
    RenameEnd,
    /// The icon with this id was pressed, or this row of its menu.
    Icon(&'static str),
}

/// A row of the tree of layers.
pub struct LayerRow<'a> {
    id: Id,
    name: &'a str,
    depth: usize,
    fold: Option<bool>,
    eye: Option<(bool, &'a str)>,
    hidden: bool,
    drawn: bool,
    thumb: Option<Paint<'a>>,
    icons: Vec<HeadIcon<'a>>,
    value: &'a str,
    key: &'a str,
    told: &'a str,
    export: Option<(bool, &'a str)>,
    lock: Option<(bool, &'a str)>,
    on: bool,
    renaming: bool,
    drop: Option<Edge>,
    dragged: bool,
    unused: bool,
}

/// The deepest step inwards that is drawn: a tree that goes deeper keeps room for its names.
const DEEPEST: usize = 6;

impl<'a> LayerRow<'a> {
    pub fn new(id: impl Hash + std::fmt::Debug, name: &'a str) -> LayerRow<'a> {
        LayerRow {
            id: Id::unique(("panel.layer", id)),
            name,
            depth: 0,
            fold: None,
            eye: None,
            hidden: false,
            drawn: false,
            thumb: None,
            icons: Vec::new(),
            value: "",
            key: "",
            told: "",
            export: None,
            lock: None,
            on: false,
            renaming: false,
            drop: None,
            dragged: false,
            unused: false,
        }
    }

    /// How many groups it is in.
    #[must_use]
    pub fn depth(self, depth: usize) -> Self {
        LayerRow { depth, ..self }
    }

    /// It holds others, and shows them while `open`.
    #[must_use]
    pub fn fold(self, open: bool) -> Self {
        LayerRow { fold: Some(open), ..self }
    }

    /// Whether one sees it, and the name of the eye.
    #[must_use]
    pub fn eye(self, on: bool, name: &'a str) -> Self {
        LayerRow { eye: Some((on, name)), ..self }
    }

    /// It is in a group that is hidden: it is pale, also without an eye of its own.
    #[must_use]
    pub fn hidden(self, hidden: bool) -> Self {
        LayerRow { hidden, ..self }
    }

    /// The canvas has it to draw on: it is not pale, whatever its eye says.
    #[must_use]
    pub fn drawn(self, drawn: bool) -> Self {
        LayerRow { drawn, ..self }
    }

    /// Paints its picture.
    #[must_use]
    pub fn thumb(self, paint: Paint<'a>) -> Self {
        LayerRow { thumb: Some(paint), ..self }
    }

    /// Icons after the name, which show while the pointer is on the row or the row is selected.
    #[must_use]
    pub fn icons(self, icons: Vec<HeadIcon<'a>>) -> Self {
        LayerRow { icons, ..self }
    }

    /// Quiet words after the name, such as its location or its opacity.
    #[must_use]
    pub fn value(self, value: &'a str) -> Self {
        LayerRow { value, ..self }
    }

    /// The key that shows and hides it, named beside its name in the tooltip.
    #[must_use]
    pub fn key(self, key: &'a str) -> Self {
        LayerRow { key, ..self }
    }

    /// What the tooltip says in place of the name.
    #[must_use]
    pub fn told(self, told: &'a str) -> Self {
        LayerRow { told, ..self }
    }

    /// The sign of export, only for a layer that can be left out.
    #[must_use]
    pub fn export(self, on: bool, name: &'a str) -> Self {
        LayerRow { export: Some((on, name)), ..self }
    }

    /// Whether it is locked. The open lock shows only under the pointer.
    #[must_use]
    pub fn lock(self, on: bool, name: &'a str) -> Self {
        LayerRow { lock: Some((on, name)), ..self }
    }

    #[must_use]
    pub fn on(self, on: bool) -> Self {
        LayerRow { on, ..self }
    }

    /// Its name is a field to type in.
    #[must_use]
    pub fn renaming(self, renaming: bool) -> Self {
        LayerRow { renaming, ..self }
    }

    /// What is dragged goes there when it is let go.
    #[must_use]
    pub fn drop(self, drop: Option<Edge>) -> Self {
        LayerRow { drop, ..self }
    }

    /// It is what is dragged.
    #[must_use]
    pub fn dragged(self, dragged: bool) -> Self {
        LayerRow { dragged, ..self }
    }

    /// It has no part in what is made of the others: it is pale, also on the canvas, with a sign after its name.
    #[must_use]
    pub fn unused(self, unused: bool) -> Self {
        LayerRow { unused, ..self }
    }

    /// Shows it over the whole width of `ui`. The response is for its menu and for the drag.
    pub fn show(self, ui: &mut Ui) -> (Response, Option<LayerTurn>) {
        let rect = ui.allocate_space(vec2(ui.available_width(), part::layer())).1;
        let mut child = ui.new_child(UiBuilder::new().max_rect(rect).id_salt(self.id));
        if self.dragged {
            child.multiply_opacity(part::DRAGGED);
        }
        self.show_in(&mut child, rect)
    }

    fn show_in(mut self, ui: &mut Ui, rect: Rect) -> (Response, Option<LayerTurn>) {
        let look = Look::of(ui);
        let response = pressable(ui, rect, ui.scope_id().with("layer"), self.name, (self.on, false, !self.renaming));
        let over = ui.rect_contains_pointer(rect);
        if over && !self.icons.is_empty() {
            ui.data_mut(|d| d.insert_temp(last_row(), response.id));
        }
        if self.on || over || self.drop == Some(Edge::Into) {
            let ground = if self.on || self.drop == Some(Edge::Into) { look.soft } else { look.hover };
            ui.painter().rect_filled(rect, 0.0, ground);
        }
        focus_ring(ui, &response, rect.shrink(3.0), look);
        let mut turn = match pressed(ui, &response) {
            Some(RowTurn::Open) => Some(LayerTurn::Open),
            Some(RowTurn::Press(keys)) => Some(LayerTurn::Press(keys)),
            _ => None,
        };
        let (way, middle) = (Way::of(rect), rect.center().y);
        ui.painter().hline(rect.x_range(), rect.bottom() - 0.5, look.rule());

        let eye = Rect::from_min_size(rect.min, vec2(part::EYE, rect.height()));
        ui.painter().vline(way.x(eye.right() - 0.5), rect.y_range(), look.rule());
        let (eye, after) = (way.rect(eye), eye.right());
        let seen = !self.unused && (self.drawn || (!self.hidden && self.eye.is_none_or(|(on, _)| on)));
        if let Some((on, name)) = self.eye {
            // No eye says that it is hidden: only the pointer brings a pale one.
            let shown = (on || ui.rect_contains_pointer(eye)).then_some((Icon::Seen, if on { look.icon } else { look.pale }));
            if toggle(ui, eye.shrink(1.0), "eye", (shown, on, name)) {
                turn = Some(LayerTurn::Eye(!on));
            }
        }

        let mut left = after + self.depth.min(DEEPEST) as f32 * part::STEP;
        let fold = Rect::from_min_size(pos2(left, rect.top()), vec2(part::FOLD, rect.height()));
        left = fold.right();
        if let Some(open) = self.fold {
            let fold = way.rect(fold);
            let chevron = press_on(ui, fold, ui.scope_id().with("fold"), self.name, true, open);
            icon::paint(ui.painter(), fold, if open { Icon::Down } else { Icon::Fold }, part::CHEVRON, look.quiet);
            focus_ring(ui, &chevron, fold.shrink(3.0), look);
            if chevron.clicked() {
                turn = Some(LayerTurn::Fold);
            }
        }
        if let Some(paint) = self.thumb {
            let [wide, high] = part::THUMBNAIL;
            let at = Rect::from_min_size(pos2(left, middle - high / 2.0), vec2(wide, high));
            left = at.right() + part::INSET;
            let at = way.rect(at);
            let mut picture = ui.new_child(UiBuilder::new().max_rect(at).id_salt("thumb"));
            if !seen {
                picture.multiply_opacity(part::HIDDEN);
            }
            picture.painter().rect(at, part::BOX_CORNER, look.paper, look.rule(), StrokeKind::Inside);
            picture.set_clip_rect(ui.clip_rect().intersect(at.shrink(1.0)));
            paint(&picture, at.shrink(2.0));
        }

        let mut right = rect.right() - part::XS;
        if let Some((on, name)) = self.lock {
            let shown = match (on, over) {
                (true, _) => Some((Icon::Lock, look.icon)),
                (_, true) => Some((Icon::Unlocked, look.quiet)),
                _ => None,
            };
            if toggle(ui, way.rect(end(&mut right, middle)), "lock", (shown, on, name)) {
                turn = Some(LayerTurn::Lock(!on));
            }
        }
        if let Some((on, name)) = self.export {
            let shown = Some(if on { (Icon::Export, look.hold) } else { (Icon::ExportOff, look.quiet) });
            if toggle(ui, way.rect(end(&mut right, middle)), "export", (shown, on, name)) {
                turn = Some(LayerTurn::Export(!on));
            }
        }
        if !self.value.is_empty() {
            let at = way.pos(pos2(right - part::XS, middle));
            right = way.rect(say(ui, at, way.anchor(Align2::RIGHT_CENTER), self.value, font(part::TEXT), look.quiet)).left() - part::S;
        }
        if self.unused {
            icon::paint(ui.painter(), way.rect(end(&mut right, middle)), Icon::Unchain, size::icon(), look.icon);
        }
        let shows = !self.renaming && (self.on || over || (!self.icons.is_empty() && stays(ui, response.id)));
        for icon in std::mem::take(&mut self.icons).into_iter().rev().filter(|_| shows) {
            if let Some(id) = icon.show(ui, way.rect(end(&mut right, middle))) {
                turn = Some(LayerTurn::Icon(id));
            }
        }

        let name = way.rect(Rect::from_min_max(pos2(left, rect.top()), pos2(right.max(left), rect.bottom())));
        let mut cut = false;
        if self.renaming {
            turn = rename(ui, name, self.name).or(turn);
        } else {
            let ink = if seen { look.text } else { look.text.gamma_multiply(part::HIDDEN) };
            // The drawing that goes into the font stands out among its parts, its versions and its background.
            let face = if self.export.is_some() { bold(part::TEXT) } else { font(part::TEXT) };
            cut = super::super::write_line(ui, name.left_center(), self.name, face, ink, name.width());
        }
        self.dropped(ui, rect);
        let said = if self.told.is_empty() { self.name } else { self.told };
        let tells = cut || !self.key.is_empty() || !self.told.is_empty();
        (if tells { tip(ui, response, said, self.key) } else { response }, turn)
    }

    /// The mark of where something goes.
    fn dropped(&self, ui: &Ui, rect: Rect) {
        let line = Stroke::new(2.0, Look::of(ui).hold);
        let across = Way::of(rect).rect(rect.with_min_x(rect.left() + part::EYE)).x_range();
        match self.drop {
            Some(Edge::Above) => ui.painter().hline(across, rect.top() + 1.0, line),
            Some(Edge::Below) => ui.painter().hline(across, rect.bottom() - 1.0, line),
            Some(Edge::Into) => ui.painter().rect_stroke(rect, 0.0, line, StrokeKind::Inside),
            None => return,
        };
    }
}

/// The next room for an icon at the end of a row, counted from the left; `right` goes before it.
fn end(right: &mut f32, middle: f32) -> Rect {
    let side = part::row_icon();
    let at = Rect::from_min_size(pos2(*right - side, middle - side / 2.0), Vec2::splat(side));
    *right = at.left();
    at
}

/// A sign of a row that is on or off. It can be pressed where nothing of it shows, too.
fn toggle(ui: &Ui, at: Rect, id: &str, (shown, on, name): (Option<(Icon, Color32)>, bool, &str)) -> bool {
    let look = Look::of(ui);
    let response = press_on(ui, at, ui.scope_id().with(id), name, true, on);
    if response.hovered() {
        ui.painter().rect_filled(at, look.radius_chip, look.hover);
    }
    focus_ring(ui, &response, at, look);
    if let Some((icon, colour)) = shown {
        icon::paint(ui.painter(), at, icon, size::icon(), colour);
    }
    let clicked = response.clicked();
    tip(ui, response, name, "");
    clicked
}

/// The field for another name in `rect`.
fn rename(ui: &mut Ui, rect: Rect, name: &str) -> Option<LayerTurn> {
    let id = ui.scope_id().with("rename");
    let pass = passes(ui.ctx());
    // The last pass it showed in, and whether it had the keyboard. After a gap it is another renaming.
    let held = ui.data(|d| d.get_temp::<(u64, bool)>(id)).is_some_and(|(last, held)| held && pass.saturating_sub(last) <= 1);
    let at = Rect::from_center_size(rect.center(), vec2(rect.width(), part::chip()));
    let look = Look::of(ui);
    ui.painter().rect(at, part::SWATCH_CORNER, look.paper, Stroke::new(1.0, look.hold), StrokeKind::Inside);
    let clip = at.shrink(1.0);
    let out = room(ui, clip, id.with("clip"), egui::Layout::default(), |ui| {
        typed_in(ui, clip.expand(2.0), id.with("typed"), (name, name, ""), !held, FieldShape::PANEL)
    });
    ui.data_mut(|d| d.insert_temp(id, (pass, held || out.has_focus)));
    let entered = out.entered.map(|text| text.trim().to_string()).filter(|text| !text.is_empty() && text != name);
    let turn = match entered {
        Some(text) => Some(LayerTurn::Rename(text)),
        None if out.escaped || (held && !out.has_focus) || (out.has_focus && typing_ended(ui.ctx())) => Some(LayerTurn::RenameEnd),
        None => None,
    };
    if turn.is_some() {
        ui.data_mut(|d| d.remove::<(u64, bool)>(id));
    }
    turn
}

/// What was pressed in a [`Strip`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StripPick {
    Glyph(Arc<str>),
    /// The number of those that have no room.
    More,
}

/// Glyphs beside each other: as many as there is room for, and the number of the others.
pub struct Strip<'a> {
    id: Id,
    names: &'a [Arc<str>],
    on: Option<&'a str>,
    held: &'a [Arc<str>],
    out: Option<&'a dyn Fn(&str) -> bool>,
    told: Option<&'a dyn Fn(&str) -> String>,
    wrap: bool,
    most: usize,
    drawn: Option<(&'a str, Drawing<'a>)>,
}

/// What paints one of a strip in place of its glyph: the number of the one, and where it stands.
type Drawing<'a> = &'a dyn Fn(&Painter, usize, Cell);

/// The most glyphs a strip draws in rows without [`Strip::most`].
const STRIP_MOST: usize = 200;

impl<'a> Strip<'a> {
    pub fn new(id: impl Hash + std::fmt::Debug, names: &'a [Arc<str>]) -> Strip<'a> {
        Strip { id: Id::unique(("panel.strip", id)), names, on: None, held: &[], out: None, told: None, wrap: false, most: STRIP_MOST, drawn: None }
    }

    /// The one that is selected.
    #[must_use]
    pub fn on(self, on: Option<&'a str>) -> Self {
        Strip { on, ..self }
    }

    /// The ones that are selected, where several can be.
    #[must_use]
    pub fn held(self, held: &'a [Arc<str>]) -> Self {
        Strip { held, ..self }
    }

    /// The ones `out` says are left out: pale and struck through.
    #[must_use]
    pub fn out(self, out: &'a dyn Fn(&str) -> bool) -> Self {
        Strip { out: Some(out), ..self }
    }

    /// The tooltip of a glyph, where it says more than its name.
    #[must_use]
    pub fn told(self, told: &'a dyn Fn(&str) -> String) -> Self {
        Strip { told: Some(told), ..self }
    }

    /// It takes as many rows as it needs.
    #[must_use]
    pub fn wrap(self) -> Self {
        Strip { wrap: true, ..self }
    }

    /// It shows this many at most.
    #[must_use]
    pub fn most(self, most: usize) -> Self {
        Strip { most, ..self }
    }

    /// `paint` draws each one, as wide as the glyph `like`; the names stay what the ones are called.
    #[must_use]
    pub fn drawn(self, like: &'a str, paint: Drawing<'a>) -> Self {
        Strip { drawn: Some((like, paint)), ..self }
    }

    pub fn show(self, ui: &mut Ui, view: &View, ink: &Ink) -> Option<StripPick> {
        self.draw(ui, view, ink, false).0
    }

    /// [`Strip::show`] for glyphs that can be dragged out of it. Gives also the one a drag began on.
    pub fn show_dragged(self, ui: &mut Ui, view: &View, ink: &Ink) -> (Option<StripPick>, Option<Arc<str>>) {
        self.draw(ui, view, ink, true)
    }

    fn draw(self, ui: &mut Ui, view: &View, ink: &Ink, drags: bool) -> (Option<StripPick>, Option<Arc<str>>) {
        const GAP: f32 = 2.0;
        if self.names.is_empty() {
            return (None, None);
        }
        let look = Look::of(ui);
        let scale = part::STRIP_GLYPH / view.em() as f32;
        let high = part::strip();
        // The glyphs stand out over the margin, so that the first drawing begins on it.
        let area = ui.available_rect_before_wrap().expand2(vec2(part::XS, 0.0));
        let way = Way::of(area);
        let number = |left: usize| format!("+{left}");
        let number_wide = |left: usize| lay(ui.painter(), &number(left), bold(part::OVER_LIST), look.quiet).size().x.ceil() + 2.0 * part::XS;
        let kept = number_wide(self.names.len()).max(part::STRIP_LEAST);
        let mut at = area.min;
        let mut cells: Vec<(&Arc<str>, Rect)> = Vec::new();
        for (nth, name) in self.names.iter().take(self.most).enumerate() {
            let like = self.drawn.map_or(&**name, |(like, _)| like);
            let wide = cell::width(ui.painter(), look, view, like, part::STRIP_GLYPH, scale) + 2.0 * part::XS;
            let wide = wide.ceil().max(part::STRIP_LEAST).min(area.width());
            let last = nth + 1 == self.names.len();
            if self.wrap {
                if at.x > area.left() && at.x + wide > area.right() {
                    at = pos2(area.left(), at.y + high + GAP);
                }
            } else if !cells.is_empty() && at.x + wide + if last { 0.0 } else { GAP + kept } > area.right() {
                break;
            }
            let rect = Rect::from_min_size(at, vec2(wide, high));
            at.x = rect.right() + GAP;
            cells.push((name, way.rect(rect)));
        }
        let rest = self.names.len().saturating_sub(cells.len());
        if rest > 0 && self.wrap && at.x > area.left() && at.x + kept > area.right() {
            at = pos2(area.left(), at.y + high + GAP);
        }
        let more = way.rect(Rect::from_min_size(at, vec2(number_wide(rest).max(part::STRIP_LEAST), high)));
        ui.allocate_space(vec2(ui.available_width(), at.y + high - area.top()));

        let (mut pick, mut dragged) = (None, None);
        for (nth, (name, rect)) in cells.into_iter().enumerate() {
            let on = self.on == Some(&**name) || self.held.contains(name);
            let mut response = press_on(ui, rect, ui.scope_id().with((self.id, nth)), name, true, on);
            if drags {
                response = response.interact(Sense::click_and_drag());
                if response.drag_started_by(egui::PointerButton::Primary) {
                    dragged = Some(Arc::clone(name));
                }
            }
            if on || response.hovered() {
                ui.painter().rect_filled(rect, look.radius_chip, if on { look.soft } else { look.hover });
            }
            focus_ring(ui, &response, rect, look);
            let base = rect.center().y + part::STRIP_GLYPH * 0.35;
            let stands = Cell { room: rect.shrink(2.0), base, scale };
            let out = self.out.is_some_and(|out| out(name));
            match self.drawn {
                Some((_, paint)) => paint(ui.painter(), nth, stands),
                None => cell::letter(ui.painter(), look, view, ink, name, stands, if out { look.pale } else { look.ink }),
            }
            if out {
                ui.painter().hline(rect.shrink(part::XS).x_range(), rect.center().y, Stroke::new(1.0, look.quiet));
            }
            let told = self.told.filter(|_| response.hovered()).map(|told| told(name));
            if tip(ui, response, told.as_deref().unwrap_or(name), "").clicked() {
                pick = Some(StripPick::Glyph(Arc::clone(name)));
            }
        }
        if rest > 0 {
            let response = press_on(ui, more, ui.scope_id().with((self.id, "more")), &number(rest), true, false);
            if response.hovered() {
                ui.painter().rect_filled(more, look.radius_chip, look.hover);
            }
            focus_ring(ui, &response, more, look);
            say(ui, more.center(), Align2::CENTER_CENTER, &number(rest), bold(part::OVER_LIST), look.quiet);
            if response.clicked() {
                pick = Some(StripPick::More);
            }
        }
        (pick, dragged)
    }
}

/// What an empty list says: what one can put there.
pub fn empty(ui: &mut Ui, words: &str) {
    let look = Look::of(ui);
    let line = Rect::from_min_size(ui.available_rect_before_wrap().min, vec2(ui.available_width(), part::row()));
    let line = over_margins(ui, line).shrink2(vec2(part::SIDE, 0.0));
    let laid = lay_lines(ui.painter(), words, font(part::TEXT), look.quiet, line.width());
    let high = laid.size().y.max(part::row());
    let response = ui.allocate_response(vec2(ui.available_width(), high), Sense::hover());
    response.widget_info(|| WidgetInfo::labeled(Role::Label, true, words));
    let rect = Rect::from_min_size(line.min, vec2(line.width(), high));
    ui.painter().galley(Way::of(rect).rect(Align2::LEFT_CENTER.anchor_size(rect.left_center(), laid.size())).min, laid, look.quiet);
}

/// The room to drop something in. A press on it does the same by a dialog.
pub fn drop_zone(ui: &mut Ui, icon: Icon, words: &str) -> Response {
    let look = Look::of(ui);
    let rect = ui.allocate_space(vec2(ui.available_width(), part::DROP)).1;
    let response = super::super::press(ui, rect, ui.scope_id().with(("panel.drop", super::super::key(ui, words))), words, true);
    let files = ui.input(|i| !i.raw.hovered_files.is_empty());
    if response.hovered() || files {
        ui.painter().rect_filled(rect, look.radius, if files { look.soft } else { look.hover });
    }
    let line = rect.shrink(0.5);
    let corners = [line.left_top(), line.right_top(), line.right_bottom(), line.left_bottom(), line.left_top()];
    ui.painter().extend(Shape::dashed_line(&corners, Stroke::new(1.0, if files { look.hold } else { look.track }), 4.0, 3.0));
    focus_ring(ui, &response, rect, look);
    let laid = lay_in(ui.painter(), words, font(part::TEXT), look.quiet, rect.width() - size::icon() - 3.0 * part::M);
    let left = rect.center().x - (size::icon() + part::M + laid.size().x) / 2.0;
    let sign = Rect::from_center_size(pos2(left + size::icon() / 2.0, rect.center().y), Vec2::splat(size::icon()));
    let way = Way::of(rect);
    icon::paint(ui.painter(), way.rect(sign), icon, size::icon(), look.icon);
    let words = way.rect(Align2::LEFT_CENTER.anchor_size(pos2(sign.right() + part::M, rect.center().y), laid.size()));
    ui.painter().galley(words.min, laid, look.quiet);
    response
}
