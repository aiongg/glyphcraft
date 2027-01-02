//! What Glyph Info and Properties are made of: a head with a picture on paper and the name of what the panel is about, and rows
//! with an icon in place of a label.

use egui::{Align, Rect, Sense, StrokeKind, pos2, vec2};
use glyphcraft_kit::controls::{Face, icon_toggle, words_as};
use glyphcraft_kit::{Cx, Label, Look, Ui, Way, gap, icons, own, size, way};

/// The side of the picture's paper.
pub const HIGH: f32 = 34.0;
/// The distance between the controls of a row, and the column of the icons before them.
pub const GAP: f32 = 6.0;
pub fn sign_wide() -> f32 {
    size::ICON + gap::s()
}
/// A field for a number.
pub const NUMBER: f32 = 62.0;

/// The head: `paint` fills the paper, `wide` points of it.
pub struct Head<'a> {
    /// As it shows.
    pub name: &'a str,
    pub wide: f32,
    /// It is never in the exported font: its name is in italics and has the color of such things.
    pub apart: bool,
    /// The magnifying glass at the end, and whether it is on.
    pub finds: Option<bool>,
}

impl<'a> Head<'a> {
    pub fn new(name: &'a str) -> Head<'a> {
        Head { name, wide: HIGH, apart: false, finds: None }
    }

    /// `true` when the magnifying glass was pressed.
    pub fn show(self, ui: &mut Ui, paint: impl FnOnce(&Ui, Rect)) -> bool {
        let look = Look::of(ui);
        ui.allocate_ui_with_layout(vec2(ui.available_width(), HIGH), way::from_start(Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = gap::s();
            let (paper, _) = ui.allocate_exact_size(vec2(self.wide.max(HIGH), HIGH), Sense::hover());
            ui.painter().rect(paper, size::RADIUS, look.paper, egui::Stroke::new(1.0, look.edge), StrokeKind::Inside);
            paint(ui, paper.shrink(2.0));
            let button = if self.finds.is_some() { size::control() + gap::s() } else { 0.0 };
            let (place, response) = ui.allocate_exact_size(vec2((ui.available_width() - button).max(1.0), size::control()), Sense::hover());
            let (face, color) = if self.apart { (Face::Italic, look.apart) } else { (Face::Plain, look.text) };
            words_as(ui, place, own(self.name), face, color);
            response.on_hover_text(self.name);
            self.finds.is_some_and(|on| icon_toggle(ui, "search", "Similar Glyphs", on))
        })
        .inner
    }
}

/// The em of a letter on the paper, the room between two, and how wide the paper gets for them.
const LETTER: f32 = 24.0;
const BETWEEN: f32 = 2.0;
const WIDEST: f32 = 84.0;

/// Letters of the font side by side, for the paper of a head.
pub struct Letters<'a> {
    layer: &'a str,
    /// Each with its width; those without a drawing are left out.
    shown: Vec<(&'a str, f32)>,
}

impl<'a> Letters<'a> {
    pub fn of(cx: &Cx<'_>, names: &[&'a str], layer: &'a str) -> Letters<'a> {
        let width = |name: &str| cx.doc().map_or(0.0, |doc| cx.letters.drawn_width(doc, name, layer, LETTER));
        Letters { layer, shown: names.iter().map(|name| (*name, width(name))).filter(|shown| shown.1 > 0.0).collect() }
    }

    fn wide(&self) -> f32 {
        (self.shown.iter().map(|shown| shown.1 + BETWEEN).sum::<f32>() - BETWEEN).max(1.0)
    }

    /// How wide the paper has to be.
    pub fn paper(&self) -> f32 {
        (self.wide() + 2.0 * gap::s()).min(WIDEST)
    }

    /// What is wider than the paper is drawn smaller.
    pub fn paint(&self, ui: &Ui, cx: &Cx<'_>, paper: Rect, ink: egui::Color32) {
        let Some(doc) = cx.doc() else { return };
        let part = ((paper.width() - gap::xs()) / self.wide()).min(1.0);
        let mut left = paper.center().x - self.wide() * part / 2.0;
        let painter = ui.painter().with_clip_rect(ui.clip_rect().intersect(paper));
        for (name, width) in &self.shown {
            let place = Rect::from_min_size(pos2(left, paper.top()), vec2(width * part, paper.height()));
            cx.letters.paint_middle(&painter, doc, name, self.layer, place, LETTER * part, ink);
            left += (width + BETWEEN) * part;
        }
    }
}

/// A row one control high with `icon` before it; `name` is the icon's tip. Where `add` begins, `ui.min_rect()` is the icon.
pub fn row<'l, R>(ui: &mut Ui, icon: &str, name: impl Into<Label<'l>>, add: impl FnOnce(&mut Ui) -> R) -> R {
    tall_row(ui, icon, name, size::control(), add)
}

/// A row `height` high; its icon stands beside the first line.
pub fn tall_row<'l, R>(ui: &mut Ui, icon: &str, name: impl Into<Label<'l>>, height: f32, add: impl FnOnce(&mut Ui) -> R) -> R {
    plain_row(ui, height, |ui| {
        ui.spacing_mut().item_spacing.x = 0.0;
        sign(ui, icon, name, sign_wide());
        ui.spacing_mut().item_spacing.x = GAP;
        add(ui)
    })
}

/// A row without an icon before it.
pub fn plain_row<R>(ui: &mut Ui, height: f32, add: impl FnOnce(&mut Ui) -> R) -> R {
    let align = if height > size::control() { Align::Min } else { Align::Center };
    ui.allocate_ui_with_layout(vec2(ui.available_width(), height), way::from_start(align), |ui| {
        ui.set_min_height(height);
        ui.spacing_mut().item_spacing.x = GAP;
        add(ui)
    })
    .inner
}

/// Things whose left and right are those of the drawing, in the order to add them to a row: the first stands left of the others in
/// every language.
pub fn from_left<T, const N: usize>(mut things: [T; N]) -> [T; N] {
    if way::from_right() {
        things.reverse();
    }
    things
}

/// An icon that stands for a name, at the start of `wide` points, and its place.
pub fn sign<'l>(ui: &mut Ui, icon: &str, name: impl Into<Label<'l>>, wide: f32) -> Rect {
    let (place, response) = ui.allocate_exact_size(vec2(wide, size::control()), Sense::hover());
    let at = Way::of(place).pos(pos2(place.left() + size::ICON / 2.0, place.center().y));
    icons::paint(ui.painter(), at, icon, size::ICON, Look::of(ui).icon);
    response.on_hover_text(name.into().shown());
    place
}
