//! The canvas of the part Outlines: each line of the pages above the same line in the traced letters. Its points are pixels of the
//! straight page, so 100 % shows a scan pixel for pixel.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use egui::{
    CursorIcon, Event, Key as Press, PointerButton, Pos2, Rect, Response, Sense, Shape as Mark, Stroke, StrokeKind, Ui, UiBuilder, Vec2, WidgetInfo,
    pos2, vec2,
};
use glyphcraft_canvas::lone::{self, LEAST, Lone, MOST, Spot};
use glyphcraft_geom::Affine;
use glyphcraft_kit::controls::escape;
use glyphcraft_kit::engine::model::Shape;
use glyphcraft_kit::letters::flatten;
use glyphcraft_kit::{Look, Tool, Value, Way, json, t};
use glyphcraft_scan::reading::Place;

use crate::drawings::{Drawing, Drawings};
use crate::numbers::Key;
use crate::page::parts;
use crate::pictures::{Kept, Part, part};
use crate::work::State;

/// The x-height on the screen at the start.
const X_HEIGHT: f64 = 40.0;
/// Paper beside the text and between the lines, in x-heights.
const ASIDE: f64 = 0.6;
const APART: f64 = 0.16;
/// How dark the original is behind a selected letter.
const BEHIND: f32 = 0.33;
/// How far beside a selected letter a drag still selects its nodes, and how near to a letter a click takes it.
const AROUND: f32 = 26.0;
const NEAR: f32 = 3.0;
/// Handles hide where the em is lower than this on the screen, and where more letters than this are selected.
const HANDLES_FROM: f64 = 100.0;
/// The nodes of the letters selected show when they usually stand at least this far apart, in points: closer ones cover the
/// letters.
const NODES_FROM: f64 = 6.0;
const HANDLES_IN: usize = 12;
/// One click of the Zoom tool.
const ZOOM: f64 = 1.5;
/// The wheel with ⌥: so many points zoom by e.
const WHEEL: f64 = 300.0;

#[derive(Clone, Copy, PartialEq)]
struct Camera {
    x: f64,
    y: f64,
    scale: f64,
}

/// A line of a page, and where it stands on the canvas.
struct Lined {
    sheet: u64,
    drawn: u64,
    scan: usize,
    line: usize,
    part: Part,
    x_height: f64,
    /// The top of the original, that of the traced letters, and the end.
    top: f64,
    traced: f64,
    end: f64,
}

/// A letter on the screen.
#[derive(Clone, Copy)]
struct Placed {
    place: Place,
    drawing: usize,
    origin: Pos2,
    /// Points for one unit.
    scale: f64,
    ink: Rect,
}

/// The letters selected: with their places, as one is selected where it stands, or all.
#[derive(Default)]
struct Chosen {
    all: bool,
    places: BTreeMap<Place, Key>,
}

impl Chosen {
    fn has(&self, place: Place) -> bool {
        self.all || self.places.contains_key(&place)
    }
}

pub struct Board {
    camera: Option<Camera>,
    lines: Vec<Lined>,
    lines_for: Option<(u64, bool)>,
    wide: f64,
    chosen: Chosen,
    /// The letter the tools work on.
    active: Option<(Place, Key)>,
    lone: Lone,
    pub tool: Tool,
    pans: bool,
    /// The press selected a letter, and the tool hears nothing of it.
    deaf: bool,
    strips: Kept<(u64, Part, u32)>,
    behind: Kept<u64>,
    /// The page to go to.
    reveal: Option<u64>,
    sight: Vec<Key>,
    version: Option<u64>,
}

impl Default for Board {
    fn default() -> Self {
        Board {
            camera: None,
            lines: Vec::new(),
            lines_for: None,
            wide: 1.0,
            chosen: Chosen::default(),
            active: None,
            lone: Lone::default(),
            tool: Tool::Select,
            pans: false,
            deaf: false,
            strips: Kept::new(80),
            behind: Kept::new(400),
            reveal: None,
            sight: Vec::new(),
            version: None,
        }
    }
}

/// What was done on the canvas.
#[derive(Default)]
pub struct Done {
    /// A letter that was changed by hand, and its shapes.
    pub by_hand: Option<(Key, Arc<Vec<Shape>>)>,
    pub said: Option<String>,
}

impl Board {
    pub fn go_to(&mut self, sheet: Option<u64>) {
        self.reveal = sheet;
    }

    /// The drawings seen last.
    pub fn sight(&self) -> &[Key] {
        &self.sight
    }

    pub fn is_busy(&self) -> bool {
        self.lone.is_busy()
    }

    pub fn select_all(&mut self, on: bool) {
        self.chosen = Chosen { all: on, places: BTreeMap::new() };
        if !on {
            self.active = None;
        }
    }

    pub fn selected(&self, drawings: &Drawings) -> Vec<Key> {
        if self.chosen.all {
            return drawings.list.iter().map(|drawing| drawing.key.clone()).collect();
        }
        let keys: BTreeSet<&Key> = self.chosen.places.values().collect();
        keys.into_iter().cloned().collect()
    }

    pub fn percent(&self) -> f64 {
        self.camera.map_or(100.0, |camera| camera.scale * 100.0)
    }

    /// Lets go of what the tools hold: the letters are others now.
    pub fn forget(&mut self) {
        self.lone.leave();
    }

    /// Takes back or repeats a node of the path that is being drawn. `false`: none is.
    pub fn step(&mut self, back: bool, drawings: &mut Drawings) -> bool {
        if self.tool != Tool::Pen || !self.lone.is_busy() {
            return false;
        }
        let drawn = |(place, _): &(Place, _)| {
            let drawing = drawings.shown.get(place).and_then(|at| drawings.list.get(*at));
            drawing.is_some_and(|drawing| drawings.changed(drawing).is_some())
        };
        if back && !self.active.as_ref().is_some_and(drawn) {
            return false;
        }
        drawings.session.execute(if back { "edit.undo" } else { "edit.redo" }, &json!({})).is_ok()
    }

    /// The places of letters are others after a repair; what is still the same drawing stays selected.
    fn follow(&mut self, state: &State, drawings: &Drawings) {
        if self.version == Some(state.version) {
            return;
        }
        self.version = Some(state.version);
        let same = |place: &Place, key: &Key| drawings.shown.get(place).and_then(|at| drawings.list.get(*at)).is_some_and(|own| own.key == *key);
        self.chosen.places.retain(|place, key| same(place, key));
        self.active.take_if(|(place, key)| !same(place, key));
    }

    fn lay(&mut self, state: &State, originals: bool, room: Rect) {
        if self.lines_for == Some((state.version, originals)) {
            return;
        }
        // The line at the top stays there when the originals come or go.
        let before = self.camera.and_then(|camera| self.lines.iter().find(|line| line.end > camera.y).map(|line| (line.sheet, line.line)));
        self.lines_for = Some((state.version, originals));
        self.lines.clear();
        self.wide = 1.0;
        let (mut top, mut least) = (0.0, f64::MAX);
        for (scan, sheet) in state.sheets.iter().enumerate() {
            let Some(page) = state.reading.page(scan) else { continue };
            let (all, x_height) = parts(sheet, (page.ink.width(), page.ink.height()), ASIDE);
            least = least.min(x_height);
            // A line without text gives no letters.
            let has_letters = |line: usize| sheet.lines.get(line).is_some_and(|line| !line.letters.is_empty());
            for (line, part) in all.into_iter().filter(|(line, _)| has_letters(*line)) {
                let high = f64::from(part.bottom - part.top);
                let (own, traced) = (top + APART * x_height, top + APART * x_height + if originals { high } else { 0.0 });
                let end = traced + high + APART * x_height;
                let x_height = sheet.lines.get(line).map_or(x_height, |line| line.x_height);
                self.lines.push(Lined { sheet: sheet.id, drawn: sheet.drawn, scan, line, part, x_height, top: own, traced, end });
                self.wide = self.wide.max(f64::from(part.right - part.left));
                top = end;
            }
        }
        if let Some(camera) = &mut self.camera {
            if let Some(line) = before.and_then(|own| self.lines.iter().find(|line| (line.sheet, line.line) == own)) {
                camera.y = line.top;
            }
        } else if !self.lines.is_empty() {
            let scale = (X_HEIGHT / least.max(1.0)).max(f64::from(room.width()) / self.wide).clamp(LEAST, MOST);
            self.camera = Some(Camera { x: 0.0, y: 0.0, scale });
        }
    }

    fn held_in(&self, camera: Camera, room: Rect) -> Camera {
        let end = self.lines.last().map_or(0.0, |line| line.end);
        let most = |all: f64, room: f32| (all - f64::from(room) / camera.scale).max(0.0);
        Camera { x: camera.x.clamp(0.0, most(self.wide, room.width())), y: camera.y.clamp(0.0, most(end, room.height())), ..camera }
    }

    fn zoom_at(&self, camera: Camera, scale: f64, at: Vec2) -> Camera {
        let to = if scale.is_finite() { scale.clamp(LEAST, MOST) } else { camera.scale };
        let kept = |from: f64, at: f32| from + f64::from(at) * (1.0 / camera.scale - 1.0 / to);
        Camera { x: kept(camera.x, at.x), y: kept(camera.y, at.y), scale: to }
    }

    /// Sets the zoom around the letter the tools work on, or the middle.
    pub fn zoom_to(&mut self, percent: f64, room: Rect) {
        let Some(camera) = self.camera else { return };
        self.camera = Some(self.zoom_at(camera, percent / 100.0, room.size() / 2.0));
    }

    fn frame(&mut self, (x0, y0): (f64, f64), (x1, y1): (f64, f64), room: Rect, fill: f64) {
        let by = (f64::from(room.width()) / (x1 - x0).max(1e-6)).min(f64::from(room.height()) / (y1 - y0).max(1e-6)) * fill;
        let scale = by.clamp(LEAST, MOST);
        let from = |low: f64, high: f64, room: f32| (low + high) / 2.0 - f64::from(room) / scale / 2.0;
        self.camera = Some(Camera { x: from(x0, x1, room.width()), y: from(y0, y1, room.height()), scale });
    }

    /// The line of the letter the tools work on, or the one in the middle, as wide as there is room.
    pub fn fit_line(&mut self, room: Rect) {
        let Some(camera) = self.camera else { return };
        let middle = camera.y + f64::from(room.height()) / camera.scale / 2.0;
        let active = self.active.as_ref().map(|((scan, line, _), _)| (*scan, *line));
        let line = self.lines.iter().find(|line| Some((line.scan, line.line)) == active);
        let Some(line) = line.or_else(|| self.lines.iter().find(|line| line.end > middle)).or(self.lines.last()) else { return };
        let (from, to) = ((0.0, line.top), (f64::from(line.part.right - line.part.left), line.end));
        self.frame(from, to, room, 1.0);
    }

    /// The letter the tools work on, or the first one selected, with its original above it.
    pub fn fit_letter(&mut self, state: &State, room: Rect) {
        let place = self.active.as_ref().map(|(place, _)| *place).or_else(|| self.chosen.places.keys().next().copied());
        let first = || self.lines.first().map(|line| (line.scan, line.line, 0));
        let Some(place) = place.or_else(first) else { return };
        let (Some(line), Some(letter)) = (self.lines.iter().find(|line| (line.scan, line.line) == (place.0, place.1)), state.letter(place)) else {
            return;
        };
        let (left, own) = (f64::from(line.part.left), letter.bounds);
        let from = (own.x0 - left, line.top);
        self.frame(from, (own.x1 - left, line.end), room, 0.96);
    }

    fn origin(&self, camera: Camera, room: Rect, x: f64, y: f64) -> Pos2 {
        room.min + vec2(((x - camera.x) * camera.scale) as f32, ((y - camera.y) * camera.scale) as f32)
    }

    fn placed(&self, state: &State, drawings: &Drawings, line: &Lined, (camera, room): (Camera, Rect), x_height: f64) -> Vec<Placed> {
        let Some(sheet) = state.sheets.get(line.scan) else { return Vec::new() };
        let (Some(own), Ok(doc)) = (sheet.lines.get(line.line), drawings.session.doc()) else { return Vec::new() };
        let scale = line.x_height / x_height * camera.scale;
        let one = |(at, letter): (usize, &glyphcraft_scan::reading::Letter)| {
            let place = (line.scan, line.line, at);
            let drawing = *drawings.shown.get(&place)?;
            let x = letter.anchor.x - f64::from(line.part.left);
            let origin = self.origin(camera, room, x, line.traced + letter.anchor.y - f64::from(line.part.top));
            let path = drawings.letters.outline(doc, &drawings.list.get(drawing)?.glyph, &drawings.master)?;
            let bounds = glyphcraft_geom::Shape::bounding_box(&*path);
            let to = |x: f64, y: f64| origin + vec2((x * scale) as f32, (-y * scale) as f32);
            Some(Placed { place, drawing, origin, scale, ink: Rect::from_two_pos(to(bounds.x0, bounds.y0), to(bounds.x1, bounds.y1)) })
        };
        own.letters.iter().enumerate().filter_map(one).collect()
    }

    pub fn show(&mut self, ui: &mut Ui, room: Rect, state: &State, drawings: &mut Drawings, x_height: f64, originals: bool) -> Done {
        let look = Look::of(ui);
        self.lay(state, originals, room);
        self.follow(state, drawings);
        if let Some(sheet) = self.reveal.take()
            && let Some(top) = self.lines.iter().find(|line| line.sheet == sheet).map(|line| line.top)
            && let Some(camera) = &mut self.camera
        {
            camera.y = top;
        }
        let mut child = ui.new_child(UiBuilder::new().max_rect(room).id_salt("board"));
        child.set_clip_rect(room.intersect(ui.clip_rect()));
        let ui = &mut child;
        let own = ui.interact(room, ui.scope_id().with("board"), Sense::click_and_drag());
        own.widget_info(|| WidgetInfo::labeled(egui::Role::Image, true, t("Outlines")));
        let Some(mut camera) = self.camera else { return Done::default() };
        self.pans = lone::pans(ui, &own, self.tool, self.pans);
        camera = self.held_in(self.moved(ui, &own, camera, room), room);
        self.camera = Some(camera);

        let seen = |line: &&Lined| {
            let top = |y: f64| (y - camera.y) * camera.scale;
            // A long letter reaches over its line.
            top(line.end) > -40.0 && top(line.top) < f64::from(room.height()) + 40.0
        };
        let lines: Vec<(&Lined, Vec<Placed>)> =
            self.lines.iter().filter(seen).map(|line| (line, self.placed(state, drawings, line, (camera, room), x_height))).collect();
        let inside = |placed: &&Placed| placed.ink.expand(AROUND).intersects(room);
        let all: Vec<Placed> = lines.iter().flat_map(|(_, letters)| letters.iter().filter(inside)).copied().collect();
        let sight: BTreeSet<&Key> = lines
            .iter()
            .flat_map(|(line, _)| {
                (0..state.sheets.get(line.scan).and_then(|sheet| sheet.lines.get(line.line)).map_or(0, |own| own.letters.len()))
                    .map(|at| (line.scan, line.line, at))
            })
            .filter_map(|place| Some(&drawings.list.get(*drawings.shown.get(&place)?)?.key))
            .collect();
        self.sight = sight.into_iter().cloned().collect();

        // The original of each line, and a rule below.
        let mut pictures = Vec::new();
        for (line, _) in &lines {
            let Some(page) = state.reading.page(line.scan).filter(|_| originals) else { continue };
            pictures.push((self.origin(camera, room, 0.0, line.top), line.drawn, line.part, &page.ink));
        }
        for (line, _) in &lines {
            let y = self.origin(camera, room, 0.0, line.end).y;
            ui.painter().hline(room.x_range(), y, look.rule());
        }
        for (at, drawn, of, ink) in pictures {
            let step = (1.0 / (camera.scale * f64::from(ui.ctx().pixels_per_point()))).floor().max(1.0) as u32;
            let texture = self.strips.get(ui, &(drawn, of, step), || part(ink, of, step));
            let [w, h] = texture.size();
            let long = |pixels: usize| (pixels as f64 * f64::from(step) * camera.scale) as f32;
            let place = Rect::from_min_size(at, vec2(long(w), long(h)));
            let whole = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
            ui.painter().image(texture.id(), place, whole, look.ink);
        }

        self.press(ui, &own, &all, drawings);
        let mut done = Done::default();
        let worked = self.active.as_ref().and_then(|(place, _)| all.iter().find(|placed| placed.place == *place)).copied();
        let many = self.chosen.all || self.chosen.places.len() > HANDLES_IN;
        let small = |placed: &Placed| many || placed.scale * 1000.0 < HANDLES_FROM;
        let master = drawings.master.clone();
        if let Some(placed) = worked
            && let Some(drawing) = drawings.list.get(placed.drawing).cloned()
        {
            let spot = Spot { glyph: &drawing.glyph, master: &master, origin: placed.origin, scale: placed.scale, small: small(&placed) };
            let quiet = self.pans || self.deaf;
            done.said = self.lone.take(ui, &own, &mut drawings.session, self.tool, &spot, room, quiet);
            if !self.lone.is_busy()
                && let Some(shapes) = drawings.changed(&drawing)
            {
                drawings.keep(&drawing.key, Arc::clone(&shapes));
                done.by_hand = Some((drawing.key.clone(), shapes));
            }
        }
        if !ui.input(|input| input.pointer.primary_down()) {
            self.deaf = false;
        }

        // Black letters first, so that the nodes of a selected one lie over its neighbours.
        let Ok(doc) = drawings.session.doc() else { return done };
        for placed in all.iter().filter(|placed| !self.chosen.has(placed.place)) {
            let Some(drawing) = drawings.list.get(placed.drawing) else { continue };
            drawings.letters.paint(ui.painter(), doc, &drawing.glyph, &master, placed.origin, placed.scale as f32, look.ink);
        }
        let chosen: Vec<(Placed, Drawing)> = all
            .iter()
            .filter(|placed| self.chosen.has(placed.place))
            .filter_map(|placed| Some((*placed, drawings.list.get(placed.drawing)?.clone())))
            .collect();
        for (placed, drawing) in &chosen {
            self.under(ui, drawings, *placed, drawing, x_height, &look);
        }
        for (placed, drawing) in &chosen {
            let Some(path) = drawings.session.doc().ok().and_then(|doc| drawings.letters.outline(doc, &drawing.glyph, &master)) else { continue };
            let to = Affine::new([placed.scale, 0.0, 0.0, -placed.scale, f64::from(placed.origin.x), f64::from(placed.origin.y)]);
            ui.painter().extend(flatten(&path, to).into_iter().map(|way| Mark::line(way, Stroke::new(1.0, look.ink))));
        }
        // All of them or none, so that a letter without nodes doesn't look like one that isn't selected.
        let mut apart: Vec<f64> = chosen.iter().map(|(placed, drawing)| drawings.node_distance(drawing) * placed.scale).collect();
        apart.sort_by(f64::total_cmp);
        let covered = apart.get(apart.len() / 2).is_some_and(|apart| *apart < NODES_FROM);
        let mut last = None;
        for (placed, drawing) in &chosen {
            if worked.is_some_and(|worked| worked.place == placed.place) {
                last = Some((*placed, drawing));
                continue;
            }
            if covered {
                continue;
            }
            let spot = Spot { glyph: &drawing.glyph, master: &master, origin: placed.origin, scale: placed.scale, small: small(placed) };
            lone::nodes(ui, &drawings.session, &spot, &look);
        }
        if let Some((placed, drawing)) = last {
            let spot = Spot { glyph: &drawing.glyph, master: &master, origin: placed.origin, scale: placed.scale, small: small(&placed) };
            let beside: Vec<Value> = all
                .iter()
                .filter(|other| (other.place.0, other.place.1) == (placed.place.0, placed.place.1))
                .filter_map(|other| {
                    let x = f64::from(other.origin.x - placed.origin.x) / placed.scale;
                    let y = f64::from(placed.origin.y - other.origin.y) / placed.scale;
                    Some(json!({ "glyph": drawings.list.get(other.drawing)?.glyph, "layer": master, "x": x, "y": y }))
                })
                .collect();
            self.lone.paint(ui, &mut drawings.session, &spot, self.tool, &look, &|| beside.clone());
        }
        if self.tool == Tool::Zoom && !self.pans && own.dragged_by(PointerButton::Primary) {
            lone::zoom_frame(ui, room, &look);
        }
        done
    }

    /// The original of a selected letter, pale, where it lies under the outline.
    fn under(&mut self, ui: &Ui, drawings: &Drawings, placed: Placed, drawing: &Drawing, x_height: f64, look: &Look) {
        let Some((key, pictures)) = drawings.pictures(drawing) else { return };
        let written = &pictures.written;
        let (w, h) = (written.picture.width(), written.picture.height());
        let whole = Part { left: 0, top: 0, right: w, bottom: h };
        let texture = self.behind.get(ui, &key, || part(&written.picture, whole, 1));
        let by = written.units_per_pixel(x_height) * placed.scale;
        let left = placed.origin.x - (written.anchor.x * by) as f32;
        let bottom = placed.origin.y + (written.anchor.y * by) as f32;
        let size = vec2((f64::from(w) * by) as f32, (f64::from(h) * by) as f32);
        let place = Rect::from_min_size(pos2(left, bottom - size.y), size);
        let all = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
        ui.painter().image(texture.id(), place, all, look.ink.gamma_multiply(BEHIND));
    }

    /// The wheel, the hand and the Zoom tool.
    fn moved(&self, ui: &Ui, own: &Response, mut camera: Camera, room: Rect) -> Camera {
        if let Some(at) = own.hover_pos() {
            let (scroll, zoom, alt) = ui.input(|input| (input.smooth_scroll_delta(), f64::from(input.zoom_delta()), input.modifiers.alt));
            let wheel = f64::from(scroll.x + scroll.y);
            let zoom = if alt && wheel != 0.0 { (wheel / WHEEL).exp() } else { zoom };
            if zoom != 1.0 && zoom.is_finite() && zoom > 0.0 {
                camera = self.zoom_at(camera, camera.scale * zoom, at - room.min);
            } else {
                camera.x -= f64::from(scroll.x) / camera.scale;
                camera.y -= f64::from(scroll.y) / camera.scale;
            }
        }
        let hand = (self.pans || self.tool == Tool::Hand) && own.dragged_by(PointerButton::Primary);
        if hand || own.dragged_by(PointerButton::Middle) {
            camera.x -= f64::from(own.drag_delta().x) / camera.scale;
            camera.y -= f64::from(own.drag_delta().y) / camera.scale;
        }
        if self.tool == Tool::Zoom && !self.pans {
            let alt = ui.input(|input| input.modifiers.alt);
            if own.hovered() {
                ui.set_cursor_icon(if alt { CursorIcon::ZoomOut } else { CursorIcon::ZoomIn });
            }
            let framed = own.drag_stopped().then(|| lone::zoom_frame(ui, room, &Look::of(ui))).flatten();
            if let Some(frame) = framed {
                let by = f64::from((room.width() / frame.width().max(1.0)).min(room.height() / frame.height().max(1.0)));
                let scale = (camera.scale * by).clamp(LEAST, MOST);
                let from = |low: f64, at: f32, room: f32| low + f64::from(at) / camera.scale - f64::from(room) / scale / 2.0;
                let middle = frame.center() - room.min;
                camera = Camera { x: from(camera.x, middle.x, room.width()), y: from(camera.y, middle.y, room.height()), scale };
            } else if own.clicked()
                && let Some(at) = own.interact_pointer_pos()
            {
                camera = self.zoom_at(camera, camera.scale * if alt { 1.0 / ZOOM } else { ZOOM }, at - room.min);
            }
        }
        camera
    }

    /// What a press selects, and which letter the tool works on from now on.
    fn press(&mut self, ui: &Ui, own: &Response, all: &[Placed], drawings: &Drawings) {
        if !ui.ctx().egui_wants_keyboard_input() {
            let every = ui.input(|input| {
                let all = |event: &Event| matches!(event, Event::Key { key: Press::A, pressed: true, modifiers, .. } if modifiers.command && !modifiers.shift && !modifiers.alt);
                input.events.iter().any(all)
            });
            if every {
                self.select_all(true);
            } else if !self.lone.is_busy() && escape(ui) {
                self.select_all(false);
            }
        }
        let draws = matches!(self.tool, Tool::Select | Tool::Pen | Tool::Knife | Tool::Measure);
        let (pressed, shift) = ui.input(|input| {
            (input.pointer.button_pressed(PointerButton::Primary).then(|| input.pointer.press_origin()).flatten(), input.modifiers.shift)
        });
        let on_board = own.is_pointer_button_down_on() || own.clicked() || own.drag_stopped();
        let Some(at) = pressed.filter(|_| on_board && draws && !self.pans) else { return };
        // A path that isn't finished goes on in its letter.
        if self.lone.is_busy() {
            return;
        }
        let area = |placed: &&Placed| placed.ink.area();
        let under = all.iter().filter(|placed| placed.ink.expand(NEAR).contains(at)).min_by(|one, other| area(one).total_cmp(&area(other)));
        let of = |placed: &Placed| drawings.list.get(placed.drawing).map(|drawing| drawing.key.clone());
        let worked = self.active.as_ref().and_then(|(place, _)| all.iter().find(|placed| placed.place == *place));
        let touches = |placed: &Placed| {
            drawings.list.get(placed.drawing).is_some_and(|drawing| {
                let spot = Spot { glyph: &drawing.glyph, master: &drawings.master, origin: placed.origin, scale: placed.scale, small: false };
                Lone::touches(&drawings.session, &spot, at)
            })
        };
        if worked.is_some_and(|placed| self.chosen.has(placed.place) && touches(placed)) {
            return;
        }
        let near = |of: &dyn Fn(&Placed) -> bool| {
            let own = all.iter().filter(|placed| of(placed)).map(|placed| (placed.ink.distance_sq_to_pos(at), placed));
            own.min_by(|(one, _), (other, _)| one.total_cmp(other))
        };
        if self.tool == Tool::Select {
            match under {
                Some(placed) if shift => {
                    let Some(key) = of(placed) else { return };
                    if self.chosen.has(placed.place) {
                        // All others stay selected.
                        if std::mem::take(&mut self.chosen.all) {
                            let every = drawings.shown.iter().filter_map(|(place, at)| Some((*place, drawings.list.get(*at)?.key.clone())));
                            self.chosen.places = every.collect();
                        }
                        self.chosen.places.retain(|_, own| *own != key);
                        self.active.take_if(|(_, own)| *own == key);
                    } else {
                        self.chosen.places.insert(placed.place, key.clone());
                        self.active = Some((placed.place, key));
                    }
                    self.deaf = true;
                }
                Some(placed) => {
                    let had = self.chosen.has(placed.place);
                    let Some(key) = of(placed) else { return };
                    if !had {
                        self.chosen = Chosen { all: false, places: BTreeMap::from([(placed.place, key.clone())]) };
                        self.deaf = true;
                    }
                    self.active = Some((placed.place, key));
                }
                None => match near(&|placed| self.chosen.has(placed.place)).filter(|(far, _)| *far <= AROUND * AROUND) {
                    Some((_, placed)) => self.active = of(placed).map(|key| (placed.place, key)),
                    None if shift => self.deaf = true,
                    None => {
                        self.select_all(false);
                        self.deaf = true;
                    }
                },
            }
            return;
        }
        let selected = near(&|placed| self.chosen.has(placed.place)).filter(|(far, _)| *far <= AROUND * AROUND).map(|(_, placed)| placed);
        let Some(placed) = under.or(selected).or_else(|| near(&|_| true).map(|(_, placed)| placed)) else { return };
        let Some(key) = of(placed) else { return };
        if !self.chosen.has(placed.place) {
            self.chosen = Chosen { all: false, places: BTreeMap::from([(placed.place, key.clone())]) };
        }
        self.active = Some((placed.place, key));
    }
}

/// The frame of the canvas with its tools at the start and its foot.
pub fn frame(ui: &Ui, rect: Rect, rail: Rect, foot: Rect, look: &Look) {
    let way = Way::of(rect);
    let end = way.rect(rail).right();
    let paper = Rect::from_min_max(pos2(end, rect.top() + 1.0), pos2(rect.right() - 1.0, foot.top()));
    ui.painter().rect(rect, glyphcraft_kit::size::RADIUS, look.pane, Stroke::new(1.0, look.edge), StrokeKind::Inside);
    ui.painter().rect_filled(way.rect(paper), 0.0, look.paper);
    ui.painter().vline(way.x(end), rail.y_range(), Stroke::new(1.0, look.edge));
    ui.painter().hline(foot.x_range(), foot.top(), Stroke::new(1.0, look.edge));
}

/// The round corner at the top, away from the tools, over the lines that run through it.
pub fn corner(ui: &Ui, rect: Rect, look: &Look) {
    let round = glyphcraft_kit::size::RADIUS;
    let way = Way::of(rect);
    let middle = rect.right_top() + vec2(-round, round);
    let arc = (0..=8_u8).map(|step| {
        let turn = std::f32::consts::FRAC_PI_2 * f32::from(step) / 8.0;
        way.pos(middle + round * vec2(turn.sin(), -turn.cos()))
    });
    let outside = std::iter::once(way.pos(rect.right_top())).chain(arc).collect();
    ui.painter().add(egui::Shape::convex_polygon(outside, look.pane, Stroke::NONE));
    ui.painter().rect_stroke(rect, round, Stroke::new(1.0, look.edge), StrokeKind::Inside);
}
