//! The rows of the tree: what the glyph has, from the drawing that is exported at the top to the background at the bottom.

use std::rc::Rc;
use std::sync::Arc;

use craft::ui::runtime::env::Env;
use egui::{Color32, Rect, Ui, pos2, vec2};
use glyphcraft_engine::cmd::stroke::shown_layer_outline;
use glyphcraft_engine::cmd::{drawing_group, is_drawing_layer};
use glyphcraft_engine::interp::Designspace;
use glyphcraft_engine::interp::sources::{SourceUse, source_use};
use glyphcraft_model::{Font, Glyph, Layer, Master, Shape, fc_keys};

use super::special::{self, Reach};
use super::{Layers, PaneWords, behind, is_special, is_version, name_of, own_color, peek, shown};
use crate::app::tongue::Tongue;
use crate::places::PlaceCx;
use crate::places::edit::color::{ColorWords, Paint, gaps, name_of as color_name};
use crate::places::kit::Icon;
use crate::places::kit::panel::{self, Edge, HeadIcon, LayerRow, LayerTurn};
use crate::places::shared::store::{Drawn, Parts};
use crate::places::tokens::{Look, part};
use crate::places::used::{self, Thing};

/// The most layers of a glyph, as the commands that add one have it: each has a row.
const LAYERS: usize = 4096;
/// Most shapes of one drawing with rows, and drawings whose shapes are kept.
const SHAPES: usize = 64;
const KEPT: usize = 32;
/// Seconds a closed row is dragged over until it opens.
const SPRING: f64 = 0.6;

/// What a row stands for.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(super) enum Key {
    /// The drawing that is exported.
    Drawing,
    Version(String),
    /// A range or intermediate drawing.
    Special(String),
    Colors,
    Color(String),
    Background,
    /// A group of the background, by its name.
    Group(String),
    /// A layer to draw on.
    Free(String),
    /// A glyph or a style behind, by its place in the list.
    Behind(usize),
    /// The outline in the layer's background.
    Outline,
    Picture,
    /// A path or component of the drawing of a layer.
    Shape(String, usize),
}

pub(super) enum Thumb {
    Icon(Icon),
    Drawn(Rc<Drawn>, Option<Color32>),
    /// A glyph of another font, and how much it is scaled to this font's em.
    Scaled(Rc<Drawn>, f64, Color32),
    /// A path in the drawing it belongs to.
    Path {
        path: Rc<Drawn>,
        whole: Rc<Drawn>,
    },
    None,
}

pub(super) struct Item {
    pub key: Key,
    pub depth: usize,
    /// `Some` for a row that holds others: whether they show.
    pub fold: Option<bool>,
    pub name: String,
    pub value: String,
    pub eye: Option<bool>,
    /// It stands in something that is hidden.
    pub hidden: bool,
    pub lock: Option<bool>,
    pub thumb: Thumb,
    pub renames: bool,
    /// The key that shows and hides it.
    pub key_name: &'static str,
    /// A sign that can be pressed: its id among the rows of the menu, and its name.
    pub sign: Option<(&'static str, Icon, String)>,
    /// What the pointer is told about the row in place of its name.
    pub told: String,
    /// Whether the drawing has a part in what is calculated between the masters; `None` for a row that never has.
    pub between: Option<SourceUse>,
}

impl Item {
    fn new(key: Key, depth: usize, name: impl Into<String>) -> Item {
        Item {
            key,
            depth,
            fold: None,
            name: name.into(),
            value: String::new(),
            eye: None,
            hidden: false,
            lock: None,
            thumb: Thumb::None,
            renames: false,
            key_name: "",
            sign: None,
            told: String::new(),
            between: None,
        }
    }

    fn with_between(mut self, between: Option<SourceUse>, words: &PaneWords) -> Item {
        self.between = between;
        if self.is_left_out() {
            self.told = words.not_between.as_str().to_string();
        }
        self
    }

    fn is_left_out(&self) -> bool {
        self.between.is_some_and(|between| !between.active)
    }
}

/// Every row under one whose eye is off is hidden with it, whatever it would be by itself. A row that is `drawn` on the canvas
/// hides nothing: what it holds is to be seen there.
fn hide_under(rows: &mut [Item], drawn: impl Fn(&Key) -> bool) {
    let mut under: Option<usize> = None;
    for row in rows {
        under = under.filter(|depth| row.depth > *depth);
        if under.is_some() {
            row.hidden = true;
            row.eye = row.eye.map(|_| false);
        } else if row.eye == Some(false) && !drawn(&row.key) {
            under = Some(row.depth);
        }
    }
}

/// The pictures of the shapes of one drawing.
struct Shapes {
    glyph: Arc<Glyph>,
    /// The glyph and all it is made of: a component shows its base as that was.
    made_of: Parts,
    /// The masters and the em: parts that have a style or follow their own axes are drawn by them.
    masters: Arc<Vec<Master>>,
    em: u16,
    layer: String,
    drawn: Vec<Rc<Drawn>>,
}

#[derive(Default)]
pub(super) struct Pictures(Vec<Rc<Shapes>>);

impl Pictures {
    /// The pictures of the shapes of `layer`, each alone.
    fn of(&mut self, font: &Font, glyph: &Arc<Glyph>, layer: &Layer) -> Rc<Shapes> {
        let same = |k: &&Rc<Shapes>| {
            Arc::ptr_eq(&k.glyph, glyph)
                && k.layer == layer.id
                && k.made_of.stand_in(font)
                && Arc::ptr_eq(&k.masters, &font.masters)
                && k.em == font.units_per_em
        };
        if let Some(kept) = self.0.iter().find(same) {
            return Rc::clone(kept);
        }
        let drawn = layer
            .shapes
            .iter()
            .take(SHAPES)
            .map(|shape| {
                let (mut alone, mut shape) = (layer.clone(), shape.clone());
                // A shape that cuts out shows as what it cuts.
                match &mut shape {
                    Shape::Path(p) => p.info.attrs.mask = None,
                    Shape::Component(c) => c.info.attrs.mask = None,
                    _ => {}
                }
                alone.shapes = vec![shape];
                Rc::new(Drawn::new(shown_layer_outline(font, glyph, &alone).unwrap_or_default(), layer.width))
            })
            .collect();
        let (masters, em) = (Arc::clone(&font.masters), font.units_per_em);
        let made = Rc::new(Shapes { glyph: Arc::clone(glyph), made_of: Parts::of(font, glyph), masters, em, layer: layer.id.clone(), drawn });
        if self.0.len() >= KEPT {
            self.0.drain(..KEPT / 2);
        }
        self.0.push(Rc::clone(&made));
        made
    }
}

/// Whether everything in `layer` is locked; `None` for an empty drawing, which has nothing to lock.
pub(super) fn locked(layer: &Layer) -> Option<bool> {
    let mut any = false;
    let mut all = true;
    for shape in &layer.shapes {
        let locked = match shape {
            Shape::Path(p) => p.info.locked,
            Shape::Component(c) => c.info.locked,
            _ => continue,
        };
        any = true;
        all &= locked;
    }
    any.then_some(all)
}

/// The kept versions of the drawing of `master`, the newest first.
pub(super) fn versions<'a>(glyph: &'a Glyph, master: &str) -> Vec<&'a Layer> {
    glyph.layers.iter().filter(|l| l.master == master && is_version(l)).rev().take(LAYERS).collect()
}

impl Layers {
    /// Whether the rows of `key` show. The drawing, the colors and the background begin open, versions shut.
    fn open(&self, key: &Key) -> bool {
        matches!(key, Key::Drawing | Key::Colors | Key::Background | Key::Group(_)) != self.turned.contains(key)
    }

    #[allow(clippy::too_many_arguments)]
    fn shapes(&mut self, out: &mut Vec<Item>, cx: &PlaceCx<'_>, font: &Arc<Font>, glyph: &Arc<Glyph>, layer: &Layer, words: &PaneWords) {
        let pictures = self.pictures.of(font, glyph, layer);
        let whole = self.behind.outline(font, &glyph.name, &layer.id);
        let mut paths = 0;
        for (i, shape) in layer.shapes.iter().take(SHAPES).enumerate() {
            let (name, locked, renames) = match shape {
                Shape::Path(path) => {
                    paths += 1;
                    let given = path.extra.get(glyphcraft_model::Family::Native, fc_keys::CONTOUR_NAME).and_then(|v| v.as_str());
                    let name = given.map_or_else(|| words.path.fill(&[("number", paths.to_string().as_str())]), str::to_string);
                    (name, Some(path.info.locked), true)
                }
                Shape::Component(c) => (cx.view.doc.show(&c.glyph), Some(c.info.locked), false),
                Shape::Image(_) => (words.image.as_str().to_string(), None, false),
                Shape::Raw(_) => continue,
            };
            let mut item = Item::new(Key::Shape(layer.id.clone(), i), 1, name);
            item.lock = locked;
            item.renames = renames;
            if let Shape::Component(c) = shape {
                item.sign = Some(("users", Icon::Grid, words.show_users.fill(&[("glyph", cx.view.doc.show(&c.glyph).as_str())])));
            }
            item.thumb = match (pictures.drawn.get(i), &whole) {
                (Some(path), Some(whole)) if matches!(shape, Shape::Path(_)) => Thumb::Path { path: Rc::clone(path), whole: Rc::clone(whole) },
                (Some(drawn), _) => Thumb::Drawn(Rc::clone(drawn), None),
                _ => Thumb::None,
            };
            out.push(item);
        }
    }

    /// The rows, from the top.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn items(
        &mut self,
        ui: &Ui,
        cx: &mut PlaceCx<'_>,
        font: &Arc<Font>,
        glyph: &Arc<Glyph>,
        master: &str,
        reaches: &[Reach],
        words: &PaneWords,
    ) -> Vec<Item> {
        let mut out = Vec::new();
        let held = Arc::clone(&cx.glyph);
        let Some(own) = glyph.layer(master) else { return out };
        let space = if reaches.is_empty() { None } else { Designspace::new(font).ok() };
        let between = |layer: &Layer| source_use(font, space.as_ref()?, glyph, layer);

        let mut top = Item::new(Key::Drawing, 0, cx.view.doc.show(&held));
        top.fold = (!own.shapes.is_empty()).then(|| self.open(&Key::Drawing));
        top.lock = locked(own);
        top.thumb = self.behind.outline(font, &held, master).map_or(Thumb::None, |d| Thumb::Drawn(d, None));
        // In a color glyph the drawing is what an app without color fonts shows.
        if glyph.layers.iter().any(super::act::is_color) {
            top.value = words.fallback.as_str().to_string();
            top.told = words.fallback_told.as_str().to_string();
        }
        let open = top.fold == Some(true);
        out.push(top.with_between(between(own), words));
        if open {
            self.shapes(&mut out, cx, font, glyph, own, words);
        }

        for layer in glyph.layers.iter().filter(|l| l.master == master && is_special(l)).take(LAYERS) {
            let (name, value) = special::name(font, reaches, layer, words);
            let mut item = Item::new(Key::Special(layer.id.clone()), 0, name);
            item.value = value;
            item.eye = Some(layer.info.visible);
            item.lock = locked(layer);
            item.thumb = self.behind.outline(font, &held, &layer.id).map_or(Thumb::None, |d| Thumb::Drawn(d, None));
            out.push(item.with_between(between(layer), words));
        }

        for layer in versions(glyph, master) {
            let key = Key::Version(layer.id.clone());
            let name = name_of(layer);
            let name = if name.is_empty() { words.version.fill(&[("when", "?")]) } else { name.to_string() };
            let mut item = Item::new(key.clone(), 0, name);
            item.fold = (!layer.shapes.is_empty()).then(|| self.open(&key));
            item.eye = Some(self.behind.compares(&layer.id));
            item.lock = locked(layer);
            item.renames = true;
            item.thumb = self.behind.outline(font, &held, &layer.id).map_or(Thumb::None, |d| Thumb::Drawn(d, None));
            let open = item.fold == Some(true);
            out.push(item);
            if open {
                self.shapes(&mut out, cx, font, glyph, layer, words);
            }
        }

        self.color_items(ui, cx, &mut out);
        self.background_items(ui, cx, font, glyph, master, words, &mut out);
        let on_canvas = shown(font, cx, glyph).unwrap_or_default();
        hide_under(&mut out, |key| super::act::layer_of(key, master) == Some(on_canvas.as_str()));
        out
    }

    fn color_items(&mut self, ui: &Ui, cx: &mut PlaceCx<'_>, out: &mut Vec<Item>) {
        let look = Look::of(ui);
        let Some(here) = self.color.here(cx, look) else { return };
        let layers = here.layers();
        let gaps = gaps(&here.font, &here.glyph);
        if layers.is_empty() && gaps.is_empty() {
            return;
        }
        let words = Env::of(ui).words::<ColorWords>();
        let title = Env::of(ui).words::<PaneWords>();
        let mut group = Item::new(Key::Colors, 0, title.color.as_str());
        group.fold = (!layers.is_empty()).then(|| self.open(&Key::Colors));
        group.eye = group.fold.map(|_| layers.iter().any(|(l, _)| !self.color.hides(&l.id)));
        // The masters that lack color layers another one has.
        group.value = gaps.iter().map(|gap| format!("{}: +{}", gap.weight, gap.missing)).collect::<Vec<_>>().join(", ");
        if gaps.iter().any(|gap| !gap.steps.is_empty()) {
            group.sign = Some(("missing", Icon::Warning, title.add_missing.as_str().to_string()));
        }
        group.thumb = Thumb::Icon(Icon::ColorLayer);
        let open = group.fold == Some(true);
        out.push(group);
        if !open {
            return;
        }
        // Painted first at the bottom.
        for (i, (layer, kind)) in layers.iter().enumerate().rev() {
            let color = Paint::of_layer(kind).and_then(|p| here.scheme.shade(p, look.ink));
            let mut item = Item::new(Key::Color(layer.id.clone()), 1, color_name(&words, i, kind));
            item.eye = Some(!self.color.hides(&layer.id));
            item.lock = locked(layer);
            item.thumb = self.behind.outline(&here.font, &here.name, &layer.id).map_or(Thumb::None, |d| Thumb::Drawn(d, color));
            out.push(item);
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn background_items(
        &mut self,
        ui: &Ui,
        cx: &mut PlaceCx<'_>,
        font: &Arc<Font>,
        glyph: &Arc<Glyph>,
        master: &str,
        words: &PaneWords,
        out: &mut Vec<Item>,
    ) {
        let look = Look::of(ui);
        let held = Arc::clone(&cx.glyph);
        let mut inside: Vec<(Option<String>, Item)> = Vec::new();
        for layer in glyph.layers.iter().filter(|l| l.master == master && is_drawing_layer(l)).rev() {
            let mut item = Item::new(Key::Free(layer.id.clone()), 1, name_of(layer));
            item.eye = Some(!self.hidden.contains(&layer.id));
            item.lock = locked(layer);
            item.renames = true;
            item.thumb = self.behind.outline(font, &held, &layer.id).map_or(Thumb::None, |d| Thumb::Drawn(d, Some(own_color(look))));
            inside.push((drawing_group(layer).map(str::to_string), item));
        }
        let kin = peek::kin(cx);
        for (i, entry) in self.behind.entries.clone().iter().enumerate() {
            let what = match &entry.from {
                behind::Source::Here => String::new(),
                behind::Source::Style(name) => name.to_string(),
                behind::Source::Saved => super::take::saved_name(cx, words).to_string(),
                behind::Source::Open(id) => {
                    cx.old_window().session.documents().iter().find(|d| d.id == *id).map(|d| d.title.clone()).unwrap_or_default()
                }
                behind::Source::File(path) => behind::file_name(path).to_string(),
            };
            let letter = entry.letter.as_ref().map(|l| cx.view.doc.show(l));
            let (name, value) = match letter {
                Some(letter) => (letter, what),
                None => (what, String::new()),
            };
            let mut item = Item::new(Key::Behind(i), 1, name);
            item.value = value;
            item.eye = Some(entry.on);
            item.key_name = self.key_of(i, &kin);
            item.thumb = match self.behind.resolve(cx, entry) {
                Ok((drawn, ratio, _)) => Thumb::Scaled(drawn, ratio, behind::color(entry.tint, look)),
                Err(_) => Thumb::Icon(Icon::Warning),
            };
            inside.push((entry.group.as_ref().map(|g| g.to_string()), item));
        }
        let Some(own) = glyph.layer(master) else { return };
        if own.info.background.as_ref().is_some_and(|b| !b.shapes.is_empty() || !b.anchors.is_empty()) {
            let mut item = Item::new(Key::Outline, 1, words.outline.as_str());
            item.eye = Some(self.sketch);
            item.thumb = self.behind.sketch(font, &held, master).map_or(Thumb::None, |d| Thumb::Drawn(d, None));
            inside.push((None, item));
        }
        // The picture of the drawing on the canvas.
        let on = shown(font, cx, glyph).unwrap_or_default();
        if let Some(image) = glyph.layers.iter().find(|l| l.id == on).and_then(|l| l.info.image.as_ref()) {
            let mut item = Item::new(Key::Picture, 1, words.picture.as_str());
            item.eye = Some(self.picture);
            item.lock = Some(image.locked);
            item.thumb = Thumb::Icon(Icon::Picture);
            inside.push((None, item));
        }
        if inside.is_empty() {
            return;
        }
        let mut group = Item::new(Key::Background, 0, words.background.as_str());
        group.fold = Some(self.open(&Key::Background));
        group.eye = Some(self.background);
        group.thumb = Thumb::Icon(Icon::Behind);
        let open = group.fold == Some(true);
        out.push(group);
        if !open {
            return;
        }
        // A group stands where its first row would.
        let mut done: Vec<String> = Vec::new();
        let mut waiting: Vec<(Option<String>, Option<Item>)> = inside.into_iter().map(|(g, i)| (g, Some(i))).collect();
        for at in 0..waiting.len() {
            let Some((group, slot)) = waiting.get_mut(at) else { break };
            let Some(name) = group.clone() else {
                out.extend(slot.take());
                continue;
            };
            if done.contains(&name) {
                continue;
            }
            done.push(name.clone());
            let key = Key::Group(name.clone());
            let shown = self.open(&key);
            let mut members: Vec<Item> = waiting.iter_mut().filter(|(g, _)| g.as_deref() == Some(&*name)).filter_map(|(_, i)| i.take()).collect();
            let mut head = Item::new(key, 1, name);
            head.fold = Some(shown);
            head.eye = Some(members.iter().any(|m| m.eye == Some(true)));
            head.lock = members.iter().any(|m| m.lock.is_some()).then(|| members.iter().all(|m| m.lock != Some(false)));
            head.thumb = Thumb::Icon(Icon::Folder);
            head.renames = true;
            out.push(head);
            if shown {
                members.iter_mut().for_each(|m| m.depth += 1);
                out.extend(members);
            }
        }
    }

    /// Shows the tree and does what was done with its rows.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn tree(
        &mut self,
        ui: &mut Ui,
        cx: &mut PlaceCx<'_>,
        font: &Arc<Font>,
        glyph: &Arc<Glyph>,
        master: &str,
        reaches: &[Reach],
        words: &PaneWords,
    ) {
        let t = Tongue::of(ui);
        let items = self.items(ui, cx, font, glyph, master, reaches, words);
        let lit = self.lit(cx, font, glyph, master);
        let on_canvas = shown(font, cx, glyph).unwrap_or_default();
        let pointer = ui.input(|i| i.pointer.interact_pos());
        let released = ui.input(|i| i.pointer.any_released());
        // Alt: what is dragged is copied, and an eye shows its row alone.
        let alt = ui.input(|i| i.modifiers.alt);
        let ink = cx.ink;
        let em = cx.view.em() as f32;
        let mut done = Vec::new();
        let mut menus = Vec::new();
        let mut drop = None;
        let mut closed = None;
        panel::list(ui, |ui| {
            for item in &items {
                let rect = Rect::from_min_size(ui.cursor().min, vec2(ui.available_width(), part::layer()));
                // Where what is dragged would go, if the pointer is here.
                let over = self.dragged.as_ref().zip(pointer).filter(|(_, at)| rect.contains(*at));
                let edge = over.and_then(|(from, at)| {
                    let at = Edge::at(rect, at.y, matches!(item.key, Key::Background | Key::Group(_)));
                    super::act::lands(glyph, master, from, &item.key, at, alt)
                });
                if item.fold == Some(false) && over.is_some_and(|(from, _)| super::act::holds(from, &item.key)) {
                    closed = Some(item.key.clone());
                }
                let letter = |ui: &Ui, rect: Rect, drawn: &Drawn, ratio: f64, color: Color32| {
                    let scale = rect.height() / (em.max(1.0) * 1.25) * ratio as f32;
                    let origin = pos2(rect.center().x - drawn.width as f32 * scale / 2.0, rect.top() + rect.height() * 0.74);
                    ink.letter(&ui.painter().with_clip_rect(rect), drawn, origin, scale, color);
                };
                let paint = |ui: &Ui, rect: Rect| match &item.thumb {
                    Thumb::Drawn(drawn, color) => letter(ui, rect, drawn, 1.0, color.unwrap_or_else(|| Look::of(ui).ink)),
                    Thumb::Scaled(drawn, ratio, color) => letter(ui, rect, drawn, *ratio, *color),
                    Thumb::Path { path, whole } => {
                        letter(ui, rect, whole, 1.0, Look::of(ui).pale);
                        letter(ui, rect, path, 1.0, Look::of(ui).ink);
                    }
                    Thumb::Icon(icon) => {
                        crate::places::kit::icon::paint(ui.painter(), rect, *icon, crate::places::tokens::size::icon(), Look::of(ui).icon)
                    }
                    Thumb::None => {}
                };
                let mut row = LayerRow::new(&item.key, &item.name)
                    .depth(item.depth)
                    .value(&item.value)
                    .key(item.key_name)
                    .on(lit.contains(&item.key))
                    .hidden(item.hidden)
                    .drawn(super::act::layer_of(&item.key, master) == Some(on_canvas.as_str()))
                    .renaming(self.renaming.as_ref() == Some(&item.key))
                    .drop(edge)
                    .dragged(self.dragged.as_ref() == Some(&item.key))
                    .thumb(&paint);
                if let Some(open) = item.fold {
                    row = row.fold(open);
                }
                if let Some(on) = item.eye {
                    row = row.eye(on, if on { words.hide_layer.as_str() } else { words.show_layer.as_str() });
                }
                if let Some(on) = item.lock {
                    row = row.lock(on, if on { words.unlock_layer.as_str() } else { words.lock_layer.as_str() });
                }
                if let Some((id, icon, name)) = &item.sign {
                    row = row.icons(vec![HeadIcon::new(id, *icon, name)]);
                }
                if item.key == Key::Drawing {
                    row = row.export(true, words.exported.as_str());
                }
                row = row.told(&item.told).unused(item.is_left_out());
                let (response, turn) = row.show(ui);
                if response.drag_started() && self.renaming.is_none() {
                    self.dragged = Some(item.key.clone());
                }
                if let Some(edge) = edge
                    && released
                {
                    drop = self.dragged.clone().map(|from| (from, item.key.clone(), edge));
                }
                if let Some(turn) = turn {
                    done.push((item.key.clone(), item.renames, turn));
                }
                if response.secondary_clicked() {
                    if matches!(item.key, Key::Shape(..)) {
                        // What is lit is picked. Another row is pressed first, so that the canvas selects it.
                        if !lit.contains(&item.key) {
                            done.push((item.key.clone(), item.renames, LayerTurn::Press(Default::default())));
                        } else if self.rows.is_empty() {
                            self.shapes = lit.clone();
                        }
                    } else if !self.rows.contains(&item.key) {
                        self.rows = vec![item.key.clone()];
                        // The menu of the drawing's row is for what the canvas selects. Another row takes the selection's place.
                        if item.key != Key::Drawing && !cx.old_window().view.selected().selection.is_empty() {
                            super::act::select(cx, glyphcraft_tools::Selection::new());
                        }
                    }
                    used::picks(ui.ctx(), Thing::of(self.pressed()));
                }
                let rows = self.row_menu(cx, glyph, master, &item.key, item, words, &t);
                if let Some(picked) = panel::context_menu(ui, &response, &item.name, &rows) {
                    menus.push((item.key.clone(), picked));
                }
            }
        });
        if alt && self.dragged.is_some() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::Copy);
        }
        if released {
            self.dragged = None;
            closed = None;
        }
        self.spring_open(ui, closed);
        for (key, renames, turn) in done {
            match turn {
                LayerTurn::Press(keys) => {
                    self.press(cx, glyph, master, &items, key, keys);
                    used::picks(ui.ctx(), Thing::of(self.pressed()));
                }
                LayerTurn::Open if renames => self.renaming = Some(key),
                // The second press of a quick pair, on the row that the first one picked.
                LayerTurn::Open => used::picks(ui.ctx(), Thing::of(self.pressed())),
                LayerTurn::Fold => {
                    if !self.turned.remove(&key) {
                        self.turned.insert(key);
                    }
                }
                LayerTurn::Eye(_) if alt => self.solo(cx, glyph, master, &key),
                LayerTurn::Eye(on) => self.eye(cx, glyph, &key, on),
                LayerTurn::Lock(on) => self.lock(cx, glyph, master, &key, on),
                LayerTurn::Export(_) => {}
                LayerTurn::Rename(name) => {
                    self.renaming = None;
                    self.rename(cx, glyph, &key, &name);
                }
                LayerTurn::RenameEnd => self.renaming = None,
                // An icon does what the row of the menu with its id does.
                LayerTurn::Icon(id) => menus.push((key, id)),
            }
        }
        for (key, picked) in menus {
            self.row_picked(ui, cx, glyph, master, &key, picked);
        }
        if let Some((from, to, edge)) = drop {
            self.drop_row(ui, cx, glyph, master, &from, &to, edge, alt);
        }
    }

    /// Opens the closed row `over` once something has been dragged over it for a moment.
    fn spring_open(&mut self, ui: &Ui, over: Option<Key>) {
        let now = ui.input(|i| i.time);
        let Some(key) = over else {
            self.spring = None;
            return;
        };
        let since = self.spring.as_ref().filter(|(held, _)| *held == key).map_or(now, |(_, since)| *since);
        let left = SPRING - (now - since);
        if left > 0.0 {
            self.spring = Some((key, since));
            ui.ctx().request_repaint_after(std::time::Duration::from_secs_f64(left));
            return;
        }
        self.spring = None;
        // Closed is one way of the two it can be: the other one is it turned.
        if !self.turned.remove(&key) {
            self.turned.insert(key);
        }
        ui.ctx().request_repaint();
    }

    /// The rows pressed last, else those of paths: the canvas lights these, once it shows their drawing.
    pub(super) fn pressed(&self) -> Vec<Key> {
        if self.rows.is_empty() { self.shapes.clone() } else { self.rows.clone() }
    }

    /// The rows one pressed in the panel, which the key Delete is for, while they are `lit`.
    pub(super) fn picked(&self, lit: &[Key]) -> Vec<Key> {
        let mut rows = self.pressed();
        rows.retain(|row| lit.contains(row));
        rows
    }

    /// The rows that show as selected: those pressed, else what is selected on the canvas, else the locked shape whose
    /// row was pressed, which the canvas doesn't select, else the drawing shown.
    pub(super) fn lit(&self, cx: &mut PlaceCx<'_>, font: &Font, glyph: &Glyph, master: &str) -> Vec<Key> {
        let shown = shown(font, cx, glyph).unwrap_or_default();
        let selection = &cx.old_window().view.selected().selection;
        let mut shapes: Vec<usize> = selection.shapes.iter().copied().chain(selection.points.iter().map(|(s, _)| *s)).collect();
        shapes.sort_unstable();
        shapes.dedup();
        if !self.rows.is_empty() {
            return self.rows.clone();
        }
        // What is selected in the sketch is none of the drawing's paths.
        if !shapes.is_empty() && !cx.old_window().view.edits_background() {
            return shapes.into_iter().map(|s| Key::Shape(shown.clone(), s)).collect();
        }
        if let Some(key) = self.shapes.first()
            && matches!(key, Key::Shape(on, _) if *on == shown)
            && super::act::is_locked(glyph, master, &shown, key)
        {
            return vec![key.clone()];
        }
        if cx.old_window().view.edits_background() {
            return vec![Key::Outline];
        }
        if shown == master {
            return vec![Key::Drawing];
        }
        let on = glyph.layers.iter().find(|l| l.id == shown);
        vec![match on {
            Some(l) if is_drawing_layer(l) => Key::Free(shown),
            Some(l) if is_special(l) => Key::Special(shown),
            Some(l) if is_version(l) => Key::Version(shown),
            _ => Key::Color(shown),
        }]
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use glyphcraft_model::{Component, GlyphTable};

    use super::*;

    #[test]
    fn a_picture_of_a_component_is_made_anew_once_its_base_changes() {
        let base = Glyph { layers: vec![Layer::new("m", 500.0)], ..Glyph::new("a") };
        let mut layer = Layer::new("m", 500.0);
        layer.shapes = vec![Shape::Component(Component::new("a", 0.0, 0.0))];
        let part = Glyph { layers: vec![layer.clone()], ..Glyph::new("b") };
        let mut font = Font { glyphs: GlyphTable::from_glyphs(vec![Arc::new(base), Arc::new(part)]), ..Font::new("Parts") };
        let mut pictures = Pictures::default();
        let glyph = Arc::clone(font.glyphs.as_arcs().last().unwrap());
        let first = pictures.of(&font, &glyph, &layer);
        assert!(Rc::ptr_eq(&first, &pictures.of(&font, &glyph, &layer)));
        font.glyph_mut("a").unwrap().layers[0].width += 10.0;
        assert!(!Rc::ptr_eq(&first, &pictures.of(&font, &glyph, &layer)));
    }
}
