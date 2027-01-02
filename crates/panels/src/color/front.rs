//! The top of Color: the fill and the stroke of the shapes selected in a color drawing, or of all of it, as two squares, what is in front
//! of them (nothing, one color, a gradient, the color of the text) and, for a gradient, its bar and the chosen color of
//! the bar. A color is one of the palette's; a new one is added to the palettes in the same step.

use craft::behavior::GesturePhase;
use craft::color_ui::ui::gradient::{ColorStop, GradientEditor, GradientStops, StopRef, StopRows, StopRules};
use craft::theme::Srgba;
use craft::ui::contract::Bind;
use egui::{Color32, CornerRadius, Mesh, Pos2, Rect, Sense, Shape as Paint, Stroke, StrokeKind, Ui, pos2, vec2};
use glyphcraft_kit::controls::{fresh, icon_button, words_in};
use glyphcraft_kit::engine::color::layers::{ColorLayerKind, kind};
use glyphcraft_kit::engine::color::paint::{colr_glyph_target, inherits_color, shows_color, takes_paint};
use glyphcraft_kit::engine::color::palette;
use glyphcraft_kit::engine::model::{Font, Layer, Shape};
use glyphcraft_kit::part::Live;
use glyphcraft_kit::{Ask, Cx, Label, Look, Now, Tool, Value, Way, fill, gap, icons, json, own, size, t, told_as, way};
use glyphcraft_widgets::Asked;
use glyphcraft_widgets::color_pick::{Picker, Rgba, hex, paint_swatch, parse};
use glyphcraft_widgets::fields::Num;
use glyphcraft_widgets::shape_menu;

use crate::layers::{batch, color_steps, show_drawing};

/// The palette index of the text's color.
const TEXT: u64 = 0xFFFF;
/// The width a stroke gets with its first color.
const FIRST_WIDTH: f64 = 10.0;
/// The most color stops of a gradient.
const MOST_STOPS: usize = 256;
const SEVERAL: &str = "Multiple Values";
/// The room of the two squares, and the side of each.
const PAIR: f32 = 52.0;
const SQUARE: f32 = 34.0;
/// A segment of a row of choices.
const SEGMENT: egui::Vec2 = egui::Vec2::new(28.0, 22.0);
/// The square of the chosen color of a gradient, its place and its opacity.
const STOP: f32 = 24.0;
const PLACE: f32 = 48.0;
const PERCENT: f32 = 78.0;
/// The stroke's width, which shares its row with two segments.
const WIDTH: f32 = 62.0;
/// How far the ends of the bar lie inside the room of the gradient editor.
const BAR_INSET: f32 = 7.0;

/// What a color goes to: the shapes selected in the color drawing that is open, or all of it while nothing is selected.
#[derive(Clone)]
pub(super) struct Selected {
    glyph: String,
    layer: String,
    shapes: Vec<usize>,
    /// The paths among them: a component has no stroke of its own.
    paths: Vec<usize>,
    colors: Colors,
    /// Nothing is selected: these are all the shapes.
    pub(super) whole: bool,
}

/// Where the colors of the components among some shapes come from.
#[derive(Clone, Default)]
struct Colors {
    /// The glyphs whose colors components show.
    from: Vec<String>,
    /// Every one of the shapes is such a component: there is no fill of theirs to show.
    all: bool,
    /// The components with a color of their own over their glyph's, and those glyphs.
    own: Vec<usize>,
    over: Vec<String>,
}

impl Colors {
    /// `drawn`: the layer is a color drawing, else the normal one, whose components keep nothing of their own.
    fn of(font: &Font, layer: &Layer, master: &str, shapes: &[usize], drawn: bool) -> Colors {
        let mut colors = Colors { all: !shapes.is_empty(), ..Colors::default() };
        for &at in shapes {
            let base = match layer.shapes.get(at) {
                Some(Shape::Component(part)) => {
                    font.glyph(&part.glyph).filter(|base| shows_color(font, base, master)).map(|base| (part, base.name.clone()))
                }
                _ => None,
            };
            let Some((part, name)) = base else {
                colors.all = false;
                continue;
            };
            let names = if !drawn || colr_glyph_target(font, part, master) {
                &mut colors.from
            } else {
                colors.all = false;
                colors.own.push(at);
                &mut colors.over
            };
            if !names.contains(&name) {
                names.push(name);
            }
        }
        colors
    }
}

/// A color drawing the letter hasn't got yet, which the first color makes.
pub(super) struct Lacking {
    glyph: String,
    /// The shapes selected in the normal drawing; none for all.
    shapes: Vec<usize>,
    /// The glyphs whose colors the letter shows as it is.
    from: Vec<String>,
}

/// Where a color goes.
pub(super) enum Goes {
    To(Selected),
    Lacks(Lacking),
    /// Nowhere, and what to do first.
    No(String),
}

const OPEN_COLOR: &str = "Open a color drawing in Layers";

impl Goes {
    pub(super) fn of(cx: &Cx<'_>) -> Goes {
        let no = |words: &str| Goes::No(words.to_owned());
        let open = cx.tab().filter(|_| cx.tool() != Tool::Text);
        let found = open.and_then(|tab| Some((tab, cx.font()?, cx.font()?.glyph(tab.open_letter()?)?, cx.layer()?)));
        let Some((tab, font, glyph, id)) = found else { return no("Open a letter first") };
        let Some(layer) = glyph.layers.iter().find(|layer| layer.id == id) else { return no("Open a letter first") };
        if cx.in_background() {
            return no(OPEN_COLOR);
        }
        match kind(layer) {
            Some(ColorLayerKind::FullColor) => {}
            Some(ColorLayerKind::Palette(_)) => return no("This drawing has one color: choose it in Layers"),
            Some(_) => return no(OPEN_COLOR),
            None => {
                let master = if layer.is_master_layer() { layer.id.as_str() } else { cx.master().unwrap_or_default() };
                if !layer.is_master_layer() || glyph.layers.iter().any(|own| own.master == master && kind(own).is_some()) {
                    return no(OPEN_COLOR);
                }
            }
        }
        let selection = &tab.selection;
        let mut picked: Vec<usize> = selection.shapes.iter().copied().chain(selection.points.iter().map(|point| point.0)).collect();
        picked.sort_unstable();
        picked.dedup();
        picked.retain(|at| *at < layer.shapes.len());
        let whole = picked.is_empty();
        if whole {
            picked = (0..layer.shapes.len()).collect();
        }
        let shapes: Vec<usize> = picked.into_iter().filter(|at| layer.shapes.get(*at).is_some_and(takes_paint)).collect();
        if shapes.is_empty() {
            return no(if whole { "Draw something first" } else { "Select a shape" });
        }
        if kind(layer).is_none() {
            let from = match inherits_color(font, glyph, &layer.master) {
                true => Colors::of(font, layer, &layer.master, &shapes, false).from,
                false => Vec::new(),
            };
            return Goes::Lacks(Lacking { glyph: glyph.name.clone(), shapes: if whole { Vec::new() } else { shapes }, from });
        }
        let paths = shapes.iter().copied().filter(|at| matches!(layer.shapes.get(*at), Some(Shape::Path(_)))).collect();
        let colors = Colors::of(font, layer, &layer.master, &shapes, true);
        Goes::To(Selected { glyph: glyph.name.clone(), layer: id.to_owned(), shapes, paths, colors, whole })
    }

    pub(super) fn selected(&self) -> Option<&Selected> {
        match self {
            Goes::To(selected) => Some(selected),
            _ => None,
        }
    }

    /// Why the controls are gray. `none`: the palette has no color yet.
    fn why(&self, none: bool) -> Option<&str> {
        match self {
            Goes::To(_) => None,
            Goes::Lacks(_) if none => Some("Add a color with + below, then click it: that makes a color drawing"),
            Goes::Lacks(_) => Some("Click a color below: it makes a color drawing"),
            Goes::No(why) => Some(why),
        }
    }
}

impl Lacking {
    /// Makes a color drawing in every master, as the menu of Layers does, fills it with the palette's color `row`, and
    /// opens the one of the master in hand.
    pub(super) fn fill(&self, cx: &Cx<'_>, row: usize) {
        let (Some(font), Some(master)) = (cx.font(), cx.master()) else { return };
        let Some(glyph) = font.glyph(&self.glyph) else { return };
        // Another master can be empty, drawn otherwise or have fewer colors: its drawing gets no color.
        let takes_color = |id: &str| {
            let Some(layer) = glyph.layer(id) else { return false };
            let takes = |shape: &Shape| takes_paint(shape);
            let shapes = match self.shapes.as_slice() {
                [] => layer.shapes.iter().any(takes),
                picked => picked.iter().all(|at| layer.shapes.get(*at).is_some_and(takes)),
            };
            shapes && palette::read(font, Some(id)).is_ok_and(|palettes| row < palettes.rows())
        };
        let filled: Vec<String> = font.masters.iter().map(|one| one.id.clone()).filter(|id| id == master || takes_color(id)).collect();
        let (steps, master) = (color_steps(font, glyph), master.to_owned());
        let (name, shapes) = (self.glyph.clone(), self.shapes.clone());
        cx.work(move |session, desk, stand| {
            // Two batches: after every command of its own the whole font is checked for what its file can't hold.
            let done = session.one_step("Color Letter", |session| {
                let made = session.execute("command.batch", &batch("Color Letter", &steps))?;
                let mut own = None;
                let mut fills = Vec::new();
                for made in made["results"].as_array().into_iter().flatten() {
                    let (Some(layer), Some(of)) = (made["layer"].as_str(), made["master"].as_str()) else { continue };
                    if !filled.iter().any(|id| id == of) {
                        continue;
                    }
                    let mut params = json!({"glyph": name, "layer": layer, "color": {"palette": row}});
                    if let Some(map) = params.as_object_mut().filter(|_| !shapes.is_empty()) {
                        map.insert("shapes".to_owned(), json!(shapes));
                    }
                    fills.push(("attributes.setFillColor", params));
                    if of == master {
                        own = Some(layer.to_owned());
                    }
                }
                session.execute("command.batch", &batch("Color Letter", &fills))?;
                Ok(own)
            });
            match done {
                Ok(Some(layer)) => {
                    show_drawing(desk, stand, &master, &layer, &shapes);
                    None
                }
                Ok(None) => None,
                Err(error) => Some(glyphcraft_kit::plain(&error)),
            }
        });
    }
}

impl Selected {
    /// `params` with the shapes they are about.
    fn on(&self, params: Value) -> Value {
        self.about(params, &self.shapes)
    }

    /// `params` with the paths among them: what has a stroke.
    fn on_paths(&self, params: Value) -> Value {
        self.about(params, &self.paths)
    }

    fn about(&self, mut params: Value, shapes: &[usize]) -> Value {
        if let Some(map) = params.as_object_mut() {
            map.insert("glyph".to_owned(), Value::from(self.glyph.as_str()));
            map.insert("layer".to_owned(), Value::from(self.layer.as_str()));
            map.insert("shapes".to_owned(), json!(shapes));
        }
        params
    }

    fn step(&self, command: &str, params: Value) -> Value {
        let params = if command.contains("Stroke") { self.on_paths(params) } else { self.on(params) };
        json!({"command": command, "params": params})
    }
}

/// The palette that shows, as it was when the pointer went down: a drag adds to the font at each step and takes it back
/// at the next.
pub(super) struct Palette<'a> {
    pub colors: &'a [Rgba],
    /// The name of each color, empty for none.
    pub names: &'a [String],
    /// The master whose own palettes these are.
    pub master: Option<&'a str>,
}

impl Palette<'_> {
    /// The place of `color`, and the step that adds it where the palettes haven't got it.
    fn place(&self, color: Rgba) -> (usize, Option<Value>) {
        if let Some(at) = self.colors.iter().position(|one| *one == color) {
            return (at, None);
        }
        let mut add = json!({"color": hex(color)});
        if let (Some(master), Some(map)) = (self.master, add.as_object_mut()) {
            map.insert("master".to_owned(), Value::from(master));
        }
        (self.colors.len(), Some(json!({"command": "colorPalette.addColor", "params": add})))
    }
}

/// What the answer says about the selection.
struct Told {
    /// Every shape is a component that shows its glyph's colors.
    inherited: bool,
    any_gradient: bool,
    shared: Value,
}

/// What fills or strokes.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    None,
    One,
    Gradient,
    Text,
}

impl Told {
    /// `None` for shapes that differ.
    fn fill(&self) -> Option<Kind> {
        if self.inherited {
            return None;
        }
        if self.any_gradient {
            return self.shared["gradientType"].as_str().map(|_| Kind::Gradient);
        }
        let (fill, clear) = (&self.shared["fill"], &self.shared["fillTransparent"]);
        if mixed(fill) || mixed(clear) {
            None
        } else if fill.is_null() || clear.as_bool() == Some(true) {
            Some(Kind::None)
        } else if fill["palette"].as_u64() == Some(TEXT) {
            Some(Kind::Text)
        } else {
            Some(Kind::One)
        }
    }

    fn thin(&self) -> bool {
        let width = &self.shared["strokeWidth"];
        !mixed(width) && width.as_f64().is_none_or(|width| width <= 0.0)
    }

    fn stroke(&self) -> Option<Kind> {
        let (color, clear) = (&self.shared["strokeColor"], &self.shared["strokeTransparent"]);
        if self.thin() || clear.as_bool() == Some(true) || color.is_null() {
            Some(Kind::None)
        } else if mixed(color) || mixed(clear) {
            None
        } else {
            Some(Kind::One)
        }
    }

    fn stops(&self) -> Option<&Vec<Value>> {
        self.shared["gradientStops"].as_array()
    }
}

fn mixed(value: &Value) -> bool {
    value["mixed"].as_bool() == Some(true)
}

/// A color as the commands take it: `resolved` is the answer's own.
fn written(color: &Value) -> Value {
    match color["palette"].as_u64() {
        Some(index) => json!({"palette": index, "alpha": color["alpha"].as_f64().unwrap_or(1.0)}),
        None => color.clone(),
    }
}

#[derive(Default, Clone, Copy, PartialEq)]
enum Open {
    #[default]
    None,
    Front,
    Stop(usize),
}

#[derive(Default)]
pub(super) struct Front {
    asked: Asked,
    picker: Picker,
    open: Open,
    /// The stroke is in front, not the fill.
    stroke: bool,
    /// The chosen color of the gradient's bar.
    stop: usize,
    /// The gradient during a drag on its bar: the stops at the press, and what the bar holds.
    bar: Option<(Vec<Value>, GradientStops)>,
    /// The stops that all selected paths share, as they were when the panel was drawn last.
    stops: Option<Vec<Value>>,
    /// Whether any of the shapes has a gradient, which goes when they all get one color.
    any_gradient: bool,
    /// Where the bar lay when it was drawn last.
    bar_place: Option<Rect>,
    /// Whether the stroke was without a width when the pointer went down: each step of a drag replaces the one before,
    /// so every one of them has to give the width.
    widthless: bool,
}

/// "From A", a click on a name going to that glyph, and for components with a color of their own the way back.
fn sources(ui: &mut Ui, cx: &Cx<'_>, goes: &Goes) {
    let (from, own) = match goes {
        Goes::To(on) => (&on.colors.from, Some(on)),
        Goes::Lacks(lacking) => (&lacking.from, None),
        Goes::No(_) => return,
    };
    if !from.is_empty() {
        ui.horizontal_wrapped(|ui| {
            ui.label(t("From"));
            for name in from {
                if ui.link(name.as_str()).on_hover_text(fill!("Open “{name}”", name).shown()).clicked()
                    && fresh(ui)
                    && let Some(master) = cx.master()
                {
                    shape_menu::open(cx, vec![name.clone()], master.to_owned());
                }
            }
        });
    }
    let Some(on) = own.filter(|on| !on.colors.own.is_empty()) else { return };
    if ui.button(fill!("Use Colors of {names}", names = on.colors.over.join(", ")).shown().to_owned()).clicked() && fresh(ui) {
        let params = json!({"attribute": "color"});
        cx.run("attributes.removeAttribute", on.about(params, &on.colors.own));
    }
}

impl Front {
    /// Draws the top of the panel. Gives the place in the palette of the color in front.
    pub(super) fn show(&mut self, ui: &mut Ui, cx: &Cx<'_>, goes: &Goes, palette: &Palette<'_>) -> Option<usize> {
        let on = goes.selected();
        let answer = on.and_then(|on| self.asked.get(ui, cx, "attributes.describe", &on.on(json!({}))));
        let told = answer.map(|answer| Told {
            inherited: on.is_some_and(|on| on.colors.all),
            any_gradient: answer.value["anyGradient"].as_bool() == Some(true),
            shared: answer.value["shared"].clone(),
        });
        self.bar_place = None;
        self.any_gradient = told.as_ref().is_some_and(|told| told.any_gradient);
        self.stops = told.as_ref().and_then(|told| told.stops().cloned());
        let selection = on.zip(told.as_ref());
        let why = goes.why(palette.colors.is_empty());
        if !ui.input(|input| input.pointer.any_down()) {
            self.widthless = told.as_ref().is_some_and(Told::thin);
        }
        egui::Frame::NONE.inner_margin(gap::m()).show(ui, |ui| {
            ui.spacing_mut().item_spacing = vec2(gap::s(), gap::s());
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = gap::m();
                self.pair(ui, cx, selection, palette, why);
                ui.with_layout(way::layout(egui::Layout::top_down(egui::Align::Min)), |ui| {
                    ui.spacing_mut().item_spacing = vec2(gap::xs(), gap::s());
                    // The same height whatever the color says, so the list below stays where it is.
                    ui.set_min_height(SEGMENT.y + 4.0 + 2.0 * (size::control() + gap::s()));
                    self.kinds(ui, cx, selection, palette, why);
                    let Some((on, told)) = selection else { return };
                    if !self.stroke && told.fill() == Some(Kind::Gradient) {
                        gradient_kinds(ui, cx, on, told);
                    } else {
                        self.name_and_opacity(ui, cx, on, told, palette);
                    }
                });
            });
            sources(ui, cx, goes);
            if let Some((on, told)) = selection
                && !self.stroke
                && told.any_gradient
            {
                self.gradient(ui, cx, on, told, palette);
            }
        });
        let (_, told) = selection?;
        let color = if self.stroke {
            &told.shared["strokeColor"]
        } else if told.fill() == Some(Kind::Gradient) {
            &told.stops()?.get(self.stop)?["color"]
        } else {
            &told.shared["fill"]
        };
        let kind = if self.stroke { told.stroke() } else { told.fill() };
        let index = color["palette"].as_u64().filter(|_| kind != Some(Kind::None))?;
        usize::try_from(index).ok().filter(|at| *at < palette.colors.len())
    }

    /// The color of `value` in the palette that shows.
    fn shown(ui: &Ui, palette: &Palette<'_>, color: &Value) -> Option<Rgba> {
        if let Some(written) = color.as_str() {
            return Some(parse(written));
        }
        let index = color["palette"].as_u64()?;
        let in_palette = usize::try_from(index).ok().and_then(|at| palette.colors.get(at).copied());
        let [r, g, b, a] = match in_palette {
            _ if index == TEXT => Look::of(ui).ink.to_srgba_unmultiplied(),
            Some(color) => color,
            // During a drag the answer can name a color that the held palette hasn't got.
            None => parse(color["resolved"].as_str()?),
        };
        let alpha = color["alpha"].as_f64().unwrap_or(1.0).clamp(0.0, 1.0);
        Some([r, g, b, (f64::from(a) * alpha).round() as u8])
    }

    /// The two squares. A click brings one to the front; one in front with one color opens the picker.
    fn pair(&mut self, ui: &mut Ui, cx: &Cx<'_>, selection: Option<(&Selected, &Told)>, palette: &Palette<'_>, why: Option<&str>) {
        let (area, _) = ui.allocate_exact_size(vec2(PAIR, PAIR), Sense::hover());
        let way = Way::of(area);
        let fill = way.rect(Rect::from_min_size(area.min, vec2(SQUARE, SQUARE)));
        let stroke = way.rect(Rect::from_min_size(area.max - vec2(SQUARE, SQUARE), vec2(SQUARE, SQUARE)));
        let look = Look::of(ui);
        let sense = if selection.is_some() { Sense::click() } else { Sense::hover() };
        // The square in front is taken last, so that a click where both lie is its.
        let order = if self.stroke { [false, true] } else { [true, false] };
        let mut front = None;
        for is_stroke in order {
            let rect = if is_stroke { stroke } else { fill };
            let name = if is_stroke { "Stroke" } else { "Fill" };
            let response = ui.interact(rect, ui.scope_id().with(name), sense);
            response.widget_info(|| egui::WidgetInfo::selected(egui::Role::RadioButton, selection.is_some(), self.stroke == is_stroke, t(name)));
            ui.painter().rect_filled(rect.expand(1.5), size::RADIUS, look.pane);
            match selection {
                Some((_, told)) => self.square(ui, told, palette, rect, is_stroke),
                None => {
                    ui.painter().rect_filled(rect, size::RADIUS, look.band);
                }
            }
            if is_stroke {
                let hole = rect.shrink(9.0);
                ui.painter().rect(hole, 2.0, look.pane, Stroke::new(1.0, look.edge), StrokeKind::Inside);
            }
            ui.painter().rect_stroke(rect, size::RADIUS, Stroke::new(1.0, look.quiet.gamma_multiply(0.5)), StrokeKind::Inside);
            let response = response.on_hover_text(hint(name, why.or(no_stroke(selection).filter(|_| is_stroke))));
            if self.stroke == is_stroke {
                front = Some(response);
            } else if response.clicked() && fresh(ui) {
                (self.stroke, self.open) = (is_stroke, Open::None);
            }
        }
        let (Some(response), Some((on, told))) = (front, selection) else { return };
        if self.stroke && on.paths.is_empty() {
            return;
        }
        let (kind, color) = match self.stroke {
            true => (told.stroke(), &told.shared["strokeColor"]),
            false => (told.fill(), &told.shared["fill"]),
        };
        if response.clicked() && fresh(ui) && matches!(kind, Some(Kind::One | Kind::None) | None) && !told.any_gradient {
            self.open = Open::Front;
        }
        if self.open != Open::Front {
            return;
        }
        let color = Self::shown(ui, palette, color).filter(|_| kind == Some(Kind::One)).unwrap_or([0, 0, 0, 255]);
        let is_stroke = self.stroke;
        let widthless = self.widthless;
        let set = |color: Rgba| {
            let (at, add) = palette.place(color);
            let mut steps: Vec<Value> = add.into_iter().collect();
            let (command, label) = match is_stroke {
                true => ("attributes.setStrokeColor", "Set Stroke Color"),
                false => ("attributes.setFillColor", "Set Fill Color"),
            };
            if is_stroke && widthless {
                steps.push(on.step("attributes.setStrokeWidth", json!({"width": FIRST_WIDTH})));
            }
            steps.push(on.step(command, json!({"color": {"palette": at}})));
            ("command.batch", json!({"label": label, "steps": steps}))
        };
        let mut stays = true;
        self.picker.show(ui, cx, &response, &mut stays, color, &set);
        if !stays {
            self.open = Open::None;
        }
    }

    /// What a square is painted with.
    fn square(&self, ui: &Ui, told: &Told, palette: &Palette<'_>, rect: Rect, stroke: bool) {
        let (kind, color) = match stroke {
            true => (told.stroke(), &told.shared["strokeColor"]),
            false => (told.fill(), &told.shared["fill"]),
        };
        match kind {
            Some(Kind::None) => paint_none(ui, rect),
            Some(Kind::Gradient) => {
                let stops: Vec<(f32, Color32)> = told
                    .stops()
                    .into_iter()
                    .flatten()
                    .take(MOST_STOPS)
                    .map(|stop| {
                        let [r, g, b, a] = Self::shown(ui, palette, &stop["color"]).unwrap_or([0, 0, 0, 255]);
                        (stop["offset"].as_f64().unwrap_or(0.0).clamp(0.0, 1.0) as f32, Color32::from_rgba_unmultiplied(r, g, b, a))
                    })
                    .collect();
                paint_ramp(ui.painter(), rect.shrink(1.0), size::RADIUS - 1.0, &stops);
            }
            Some(Kind::One | Kind::Text) => {
                if let Some(color) = Self::shown(ui, palette, color) {
                    let color = if stroke == self.stroke && self.open == Open::Front { self.picker.painted(color) } else { color };
                    paint_swatch(ui, rect, color);
                }
            }
            None if told.inherited && !stroke => {
                ui.painter().rect_filled(rect, size::RADIUS, Look::of(ui).band);
            }
            None => {
                ui.painter().rect_filled(rect, size::RADIUS, Look::of(ui).band);
                words_in(ui, rect, "?", egui::FontId::proportional(size::WORDS), Look::of(ui).quiet, egui::Align2::CENTER_CENTER);
            }
        }
    }

    /// None, one color, gradient, the color of the text; for the stroke the first two, and its width at the end.
    fn kinds(&mut self, ui: &mut Ui, cx: &Cx<'_>, selection: Option<(&Selected, &Told)>, palette: &Palette<'_>, why: Option<&str>) {
        let why = why.or(no_stroke(selection).filter(|_| self.stroke));
        const ALL: [(Kind, &str); 4] = [(Kind::None, "None"), (Kind::One, "One Color"), (Kind::Gradient, "Gradient"), (Kind::Text, "Text Color")];
        let count = if self.stroke { 2 } else { ALL.len() };
        let shown = ALL.get(..count).unwrap_or_default();
        let now = selection.and_then(|(_, told)| if self.stroke { told.stroke() } else { told.fill() });
        ui.horizontal(|ui| {
            let names: Vec<&str> = shown.iter().map(|(_, name)| *name).collect();
            let at = shown.iter().position(|(kind, _)| Some(*kind) == now);
            let picked = segments(ui, &names, at, why, |ui, at, rect| {
                let look = Look::of(ui);
                let mark = Rect::from_center_size(rect.center(), vec2(14.0, 14.0));
                match shown.get(at).map(|(kind, _)| *kind) {
                    Some(Kind::None) => paint_none(ui, mark),
                    Some(Kind::One) => icons::paint(ui.painter(), rect.center(), "fill", size::ICON, look.icon),
                    Some(Kind::Gradient) => paint_kind(ui, mark, "linear"),
                    Some(Kind::Text) => icons::paint(ui.painter(), rect.center(), "tool-type", size::ICON, look.icon),
                    None => {}
                }
            });
            if let (Some((on, told)), Some((to, _))) = (selection, picked.and_then(|at| shown.get(at)))
                && Some(*to) != now
            {
                if self.stroke {
                    self.to_stroke(cx, on, told, palette, *to);
                } else {
                    self.to_fill(cx, on, told, palette, *to);
                }
            }
            if self.stroke
                && let Some((on, told)) = selection.filter(|(on, _)| !on.paths.is_empty())
            {
                ui.with_layout(way::from_end(egui::Align::Center), |ui| {
                    let width = &told.shared["strokeWidth"];
                    let now = Now::told(width.as_f64().or(Some(0.0).filter(|_| told.thin())), &width["range"]);
                    if let Some(width) = Num::now("Stroke Width", now).icon("stroke-width").between(0.0, 10_000.0).show(ui, WIDTH) {
                        cx.run("attributes.setStrokeWidth", on.on_paths(json!({"width": width.clamp(0.0, 10_000.0)})));
                    }
                });
            }
        });
    }

    fn to_fill(&mut self, cx: &Cx<'_>, on: &Selected, told: &Told, palette: &Palette<'_>, to: Kind) {
        let mut steps = Vec::new();
        if told.any_gradient && to != Kind::Gradient {
            steps.push(on.step("attributes.removeGradient", json!({})));
        }
        // The color a fill or a gradient starts from: the first of the palette.
        let first = |steps: &mut Vec<Value>| {
            let color = palette.colors.first().copied().unwrap_or([0, 0, 0, 255]);
            let (at, add) = palette.place(color);
            steps.extend(add);
            steps.push(on.step("attributes.setFillColor", json!({"color": {"palette": at}})));
        };
        match to {
            Kind::None => steps.push(on.step("attributes.removeFill", json!({}))),
            // A fill that was under a gradient comes back with it.
            Kind::One if !told.any_gradient => first(&mut steps),
            Kind::One => {}
            Kind::Gradient => {
                if matches!(told.fill(), Some(Kind::None | Kind::Text)) {
                    first(&mut steps);
                }
                steps.push(on.step("attributes.addGradient", json!({})));
            }
            Kind::Text => steps.push(on.step("attributes.setFillColor", json!({"color": {"palette": TEXT}}))),
        }
        (self.open, self.stop) = (Open::None, 0);
        cx.run("command.batch", json!({"label": "Change Fill", "steps": steps}));
    }

    fn to_stroke(&mut self, cx: &Cx<'_>, on: &Selected, told: &Told, palette: &Palette<'_>, to: Kind) {
        self.open = Open::None;
        if to == Kind::None {
            cx.run("attributes.removeStroke", on.on_paths(json!({})));
            return;
        }
        let (at, add) = palette.place(palette.colors.first().copied().unwrap_or([0, 0, 0, 255]));
        let mut steps: Vec<Value> = add.into_iter().collect();
        if told.thin() {
            steps.push(on.step("attributes.setStrokeWidth", json!({"width": FIRST_WIDTH})));
        }
        steps.push(on.step("attributes.setStrokeColor", json!({"color": {"palette": at}})));
        cx.run("command.batch", json!({"label": "Set Stroke Color", "steps": steps}));
    }

    /// The name of the color in front, and its opacity.
    fn name_and_opacity(&self, ui: &mut Ui, cx: &Cx<'_>, on: &Selected, told: &Told, palette: &Palette<'_>) {
        let (kind, color, command) = match self.stroke {
            true => (told.stroke(), &told.shared["strokeColor"], "attributes.setStrokeColor"),
            false => (told.fill(), &told.shared["fill"], "attributes.setFillColor"),
        };
        // Components that show their glyph's colors have no fill to name.
        if kind == Some(Kind::None) || (told.inherited && !self.stroke) {
            return;
        }
        let shown = Self::shown(ui, palette, color);
        let name = match kind {
            None => Label::from(SEVERAL),
            Some(Kind::Text) => Label::from("Text Color"),
            _ => {
                let at = color["palette"].as_u64().and_then(|at| usize::try_from(at).ok());
                let named = at.and_then(|at| palette.names.get(at)).filter(|name| !name.is_empty()).cloned();
                let name = named.or_else(|| shown.map(hex)).unwrap_or_default();
                // The opacity has its own field: an opaque color's code needs no end.
                match name.strip_suffix("FF").filter(|short| short.len() == 7 && short.starts_with('#')) {
                    Some(short) => own(short.to_owned()),
                    None => own(name),
                }
            }
        };
        let words = |ui: &mut Ui| {
            let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), size::control()), Sense::hover());
            words_in(ui, rect, &name, egui::FontId::proportional(size::WORDS), Look::of(ui).text, egui::Align2::LEFT_CENTER);
        };
        let opacity = |ui: &mut Ui| {
            // A palette color's own opacity counts too: the field shows and sets the shape's share.
            let share = color["alpha"].as_f64().map(|alpha| alpha * 100.0);
            let percent = share.or_else(|| shown.map(|color| f64::from(color[3]) / 2.55)).map(f64::round);
            if kind.is_some()
                && let Some(percent) = Num::shared("Opacity", percent).icon("opacity").decimals(0).between(0.0, 100.0).unit("%").show(ui, PERCENT)
            {
                let share = (percent / 100.0).clamp(0.0, 1.0);
                let color = match color["palette"].as_u64() {
                    Some(index) => json!({"palette": index, "alpha": share}),
                    None => {
                        let [r, g, b, _] = shown.unwrap_or([0, 0, 0, 255]);
                        Value::from(hex([r, g, b, (share * 255.0).round() as u8]))
                    }
                };
                let params = json!({"color": color});
                cx.run(command, if self.stroke { on.on_paths(params) } else { on.on(params) });
            }
        };
        // Where the name or code would be cut beside the field, the field stands below it.
        let wide = ui.painter().layout_no_wrap(name.shown().to_owned(), egui::FontId::proportional(size::WORDS), Look::of(ui).text).size().x;
        if wide + PERCENT + ui.spacing().item_spacing.x > ui.available_width() {
            ui.horizontal(words);
            ui.horizontal(opacity);
        } else {
            ui.horizontal(|ui| {
                ui.with_layout(way::from_end(egui::Align::Center), |ui| {
                    opacity(ui);
                    words(ui);
                });
            });
        }
    }

    /// The bar with the colors of the gradient, and below it the chosen color, its place and its opacity.
    fn gradient(&mut self, ui: &mut Ui, cx: &Cx<'_>, on: &Selected, told: &Told, palette: &Palette<'_>) {
        // Paths with different colors have no bar in common.
        let Some(stops) = told.stops() else { return };
        let old: Vec<Value> = self.bar.as_ref().map_or_else(|| stops.clone(), |(old, _)| old.clone());
        let held = self.bar.as_ref().map_or_else(|| stops_shown(ui, &old, palette), |(_, held)| held.clone());
        let bar = GradientEditor::new(t("Gradient Colors"), Bind::given(held))
            .rules(StopRules::new(StopRows::Combined).stops(2, MOST_STOPS))
            .midpoints(false)
            .fields(false)
            .show(ui);
        self.bar_place = Some(bar.edit.response.rect);
        for event in bar.edit.events.iter() {
            let set = |new: &GradientStops| on.on(json!({"stops": stops_written(ui, &old, new, palette)}));
            let live = |live| cx.ask(Ask::Live(live));
            match (event.phase(), event.value()) {
                (None, Some(new)) => cx.run("attributes.setGradientStops", set(new)),
                (Some(GesturePhase::Begin), _) => live(Live::Begin("Change Gradient".to_owned())),
                (Some(GesturePhase::Update), Some(new)) => {
                    live(Live::Preview("attributes.setGradientStops".to_owned(), set(new)));
                    self.bar = Some((old.clone(), new.clone()));
                }
                (Some(GesturePhase::Commit), new) => {
                    if let Some(new) = new {
                        live(Live::Preview("attributes.setGradientStops".to_owned(), set(new)));
                    }
                    live(Live::Commit);
                }
                (Some(GesturePhase::Cancel), _) => live(Live::Cancel),
                _ => {}
            }
        }
        if !ui.input(|input| input.pointer.any_down()) {
            self.bar = None;
        }
        if let Some(StopRef::Color(at)) = bar.selected {
            self.stop = at;
        }
        self.stop = self.stop.min(stops.len().saturating_sub(1));
        let at = self.stop;
        let Some(stop) = stops.get(at) else { return };
        let color = Self::shown(ui, palette, &stop["color"]).unwrap_or([0, 0, 0, 255]);
        let offset = stop["offset"].as_f64().unwrap_or(0.0);
        let changed = |change: &dyn Fn(&mut Value)| {
            let mut new: Vec<Value> = stops.iter().map(|stop| json!({"offset": stop["offset"], "color": written(&stop["color"])})).collect();
            if let Some(stop) = new.get_mut(at) {
                change(stop);
            }
            new.sort_by(|a, b| a["offset"].as_f64().unwrap_or(0.0).total_cmp(&b["offset"].as_f64().unwrap_or(0.0)));
            new
        };
        let run = |new: Vec<Value>| cx.run("attributes.setGradientStops", on.on(json!({"stops": new})));
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = gap::xs();
            let (rect, response) = ui.allocate_exact_size(vec2(STOP, STOP), Sense::click());
            response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, t("Color of the Gradient")));
            paint_swatch(ui, rect, if self.open == Open::Stop(at) { self.picker.painted(color) } else { color });
            ui.painter().rect_stroke(rect, size::RADIUS, Stroke::new(1.0, Look::of(ui).quiet.gamma_multiply(0.5)), StrokeKind::Inside);
            // The bar asks for the picker with a double click on one of its colors.
            if (response.clicked() && fresh(ui)) || bar.color_requested.is_some() {
                self.open = Open::Stop(at);
            }
            if self.open == Open::Stop(at) {
                let set = |color: Rgba| {
                    let (index, add) = palette.place(color);
                    let mut steps: Vec<Value> = add.into_iter().collect();
                    let new = changed(&|stop| stop["color"] = json!({"palette": index}));
                    steps.push(on.step("attributes.setGradientStops", json!({"stops": new})));
                    ("command.batch", json!({"label": "Change Gradient", "steps": steps}))
                };
                let mut stays = true;
                self.picker.show(ui, cx, &response, &mut stays, color, &set);
                if !stays {
                    self.open = Open::None;
                }
            }
            ui.add_space(gap::xs());
            // Up to its neighbors: beyond them it would be another color of the list.
            let near = |at: Option<usize>, end: f64| {
                at.and_then(|at| stops.get(at)).and_then(|stop| stop["offset"].as_f64()).map_or(end, |offset| (offset * 100.0).round())
            };
            let (least, most) = (near(at.checked_sub(1), 0.0), near(at.checked_add(1), 100.0));
            let place = sign(ui, "arrows-across");
            let field = Num::new("Place", (offset * 100.0).round()).held(place).between(least, most.max(least));
            if let Some(place) = field.decimals(0).unit("%").show(ui, PLACE) {
                run(changed(&|stop| stop["offset"] = json!((place / 100.0).clamp(0.0, 1.0))));
            }
            let opacity = sign(ui, "opacity");
            let share = stop["color"]["alpha"].as_f64().unwrap_or_else(|| f64::from(color[3]) / 255.0);
            let field = Num::new("Opacity of the Color", (share * 100.0).round()).held(opacity).between(0.0, 100.0);
            if let Some(percent) = field.decimals(0).unit("%").show(ui, PLACE) {
                let share = (percent / 100.0).clamp(0.0, 1.0);
                run(changed(&|stop| match stop["color"]["palette"].as_u64() {
                    Some(index) => stop["color"] = json!({"palette": index, "alpha": share}),
                    None => stop["color"] = Value::from(hex([color[0], color[1], color[2], (share * 255.0).round() as u8])),
                }));
            }
            ui.with_layout(way::from_end(egui::Align::Center), |ui| {
                if icon_button(ui, "trash", "Remove from Gradient", stops.len() > 2) {
                    let mut new = changed(&|_| {});
                    if at < new.len() {
                        new.remove(at);
                    }
                    run(new);
                }
            });
        });
    }

    /// Where a color of the list that is let go on the bar goes, 0 to 1.
    pub(super) fn on_bar(&self, at: Pos2) -> Option<f64> {
        let bar = self.bar_place?;
        let width = (bar.width() - 2.0 * BAR_INSET).max(1.0);
        bar.expand(4.0).contains(at).then(|| f64::from((at.x - bar.left() - BAR_INSET) / width).clamp(0.0, 1.0))
    }

    /// Adds the palette's color `row` to the gradient at `offset`.
    pub(super) fn drop_color(&mut self, cx: &Cx<'_>, on: &Selected, offset: f64, row: usize) {
        let Some(stops) = &self.stops else { return };
        if stops.len() >= MOST_STOPS {
            return;
        }
        let mut new: Vec<Value> = stops.iter().map(|stop| json!({"offset": stop["offset"], "color": written(&stop["color"])})).collect();
        let at = new.iter().position(|stop| stop["offset"].as_f64().unwrap_or(0.0) > offset).unwrap_or(new.len());
        new.insert(at, json!({"offset": offset, "color": {"palette": row}}));
        self.stop = at;
        cx.run("attributes.setGradientStops", on.on(json!({"stops": new})));
    }

    /// Gives the color in front the palette's color `row`: the fill or the stroke, or the chosen color of the gradient. `add`
    /// is the step that puts the color into the palettes first.
    pub(super) fn use_color(&self, cx: &Cx<'_>, on: &Selected, row: usize, add: Option<Value>) {
        let color = json!({"palette": row});
        let mut steps: Vec<Value> = add.into_iter().collect();
        let label = if self.stroke {
            if on.paths.is_empty() {
                cx.say(NO_STROKE);
                return;
            }
            if self.widthless {
                steps.push(on.step("attributes.setStrokeWidth", json!({"width": FIRST_WIDTH})));
            }
            steps.push(on.step("attributes.setStrokeColor", json!({"color": color})));
            "Set Stroke Color"
        } else if let Some(mut stops) = self.stops.clone() {
            for (index, stop) in stops.iter_mut().enumerate() {
                let new = if index == self.stop { color.clone() } else { written(&stop["color"]) };
                *stop = json!({"offset": stop["offset"], "color": new});
            }
            steps.push(on.step("attributes.setGradientStops", json!({"stops": stops})));
            "Set Gradient Stops"
        } else {
            // Shapes of which only some have a gradient lose it in the same step.
            if self.any_gradient {
                steps.push(on.step("attributes.removeGradient", json!({})));
            }
            steps.push(on.step("attributes.setFillColor", json!({"color": color})));
            "Set Fill Color"
        };
        cx.run("command.batch", json!({"label": label, "steps": steps}));
    }
}

/// Linear, radial, around a point, and the button that turns the gradient round.
fn gradient_kinds(ui: &mut Ui, cx: &Cx<'_>, on: &Selected, told: &Told) {
    const KINDS: [(&str, &str); 3] = [("linear", "Linear"), ("radial", "Radial"), ("conic", "Around a Point")];
    let now = KINDS.iter().position(|(kind, _)| Some(*kind) == told.shared["gradientType"].as_str());
    ui.horizontal(|ui| {
        let picked = segments(ui, &KINDS.map(|(_, name)| name), now, None, |ui, at, rect| {
            if let Some((kind, _)) = KINDS.get(at) {
                paint_kind(ui, Rect::from_center_size(rect.center(), vec2(14.0, 14.0)), kind);
            }
        });
        if let Some((kind, _)) = picked.filter(|at| Some(*at) != now).and_then(|at| KINDS.get(at)) {
            cx.run("attributes.setGradientType", on.on(json!({"type": kind})));
        }
        ui.with_layout(way::from_end(egui::Align::Center), |ui| {
            if icon_button(ui, "swap", "Reverse", told.stops().is_some())
                && let Some(stops) = told.stops()
            {
                let back: Vec<Value> = stops
                    .iter()
                    .rev()
                    .map(|stop| json!({"offset": 1.0 - stop["offset"].as_f64().unwrap_or(0.0), "color": written(&stop["color"])}))
                    .collect();
                cx.run("attributes.setGradientStops", on.on(json!({"stops": back})));
            }
        });
    });
}

const NO_STROKE: &str = "A component has no stroke of its own";

/// Why there is no stroke to set: only components are meant.
fn no_stroke(selection: Option<(&Selected, &Told)>) -> Option<&'static str> {
    selection.is_some_and(|(on, _)| on.paths.is_empty()).then_some(NO_STROKE)
}

/// The name of a button of the fill and the stroke, and why it can't be used.
fn hint(name: &'static str, why: Option<&str>) -> String {
    let name = Label::from(name);
    why.map_or_else(|| name.shown().to_owned(), |why| fill!("{name}. {why}.", name, why = told_as(why)).shown().to_owned())
}

/// A row of choices with a drawing each, on a gray track; gives the one that was clicked. `now` is none when the things it
/// stands for differ, `why` says why none can be chosen.
fn segments(ui: &mut Ui, names: &[&'static str], now: Option<usize>, why: Option<&str>, paint: impl Fn(&Ui, usize, Rect)) -> Option<usize> {
    let (look, enabled) = (Look::of(ui), why.is_none());
    let width = SEGMENT.x * names.len() as f32 + 4.0;
    let (track, _) = ui.allocate_exact_size(vec2(width, SEGMENT.y + 4.0), Sense::hover());
    ui.painter().rect_filled(track, size::RADIUS, look.band);
    let mut picked = None;
    let way = Way::of(track);
    for (at, name) in names.iter().copied().enumerate() {
        let rect = way.rect(Rect::from_min_size(track.min + vec2(2.0 + at as f32 * SEGMENT.x, 2.0), SEGMENT));
        let sense = if enabled { Sense::click() } else { Sense::hover() };
        let response = ui.interact(rect, ui.scope_id().with(("segment", name)), sense);
        let on = now == Some(at);
        response.widget_info(|| egui::WidgetInfo::selected(egui::Role::RadioButton, enabled, on, t(name)));
        if on {
            ui.painter().rect(rect, size::RADIUS, look.paper, Stroke::new(1.0, look.edge), StrokeKind::Inside);
        } else if enabled && response.hovered() {
            ui.painter().rect_filled(rect, size::RADIUS, look.hover);
        }
        paint(ui, at, rect);
        if !enabled {
            ui.painter().rect_filled(rect, size::RADIUS, look.pane.gamma_multiply(0.6));
        }
        if response.on_hover_text(hint(name, why)).clicked() && enabled && fresh(ui) {
            picked = Some(at);
        }
    }
    picked
}

/// An icon before a field, and its place.
fn sign(ui: &mut Ui, icon: &str) -> Rect {
    let (rect, _) = ui.allocate_exact_size(vec2(size::ICON, size::control()), Sense::hover());
    icons::paint(ui.painter(), rect.center(), icon, size::ICON, Look::of(ui).icon);
    rect
}

/// No color: white with a red stroke through it.
pub(crate) fn paint_none(ui: &Ui, rect: Rect) {
    ui.painter().rect(rect, 3.0, Color32::WHITE, Stroke::new(1.0, Look::of(ui).edge), StrokeKind::Inside);
    let inner = rect.shrink(1.5);
    let width = (rect.width() / 10.0).max(1.5);
    ui.painter().line_segment([inner.left_bottom(), inner.right_top()], Stroke::new(width, Color32::from_rgb(0xC6, 0x28, 0x28)));
}

/// A ramp from left to right through `stops`, whose ends are held to the sides, with round corners.
pub(crate) fn paint_ramp(painter: &egui::Painter, rect: Rect, radius: f32, stops: &[(f32, Color32)]) {
    let (Some(first), Some(last)) = (stops.first(), stops.last()) else { return };
    let marks = std::iter::once((0.0, first.1)).chain(stops.iter().copied()).chain(std::iter::once((1.0, last.1)));
    // Where the mesh needs a step for the corners to be round, as shares of the width.
    let share = radius / rect.width().max(1.0);
    let corners: Vec<f32> = [0.0, 0.1, 0.3, 0.6].iter().map(|part| part * share).chain([share]).collect();
    let corners: Vec<f32> = corners.iter().copied().chain(corners.iter().rev().map(|at| 1.0 - at)).collect();
    let mut mesh = Mesh::default();
    let mut vertex = |at: f32, color: Color32| {
        let x = rect.left() + rect.width() * at;
        let out = (radius - (x - rect.left()).min(rect.right() - x)).clamp(0.0, radius);
        let inset = radius - (radius * radius - out * out).max(0.0).sqrt();
        let base = u32::try_from(mesh.vertices.len()).unwrap_or(0);
        mesh.colored_vertex(pos2(x, rect.top() + inset), color);
        mesh.colored_vertex(pos2(x, rect.bottom() - inset), color);
        if base >= 2 {
            mesh.add_triangle(base - 2, base - 1, base);
            mesh.add_triangle(base - 1, base + 1, base);
        }
    };
    let mut before: Option<(f32, Color32)> = None;
    for (at, color) in marks {
        if let Some((from, start)) = before {
            for step in corners.iter().copied().filter(|step| *step > from && *step < at) {
                vertex(step, start.lerp_to_gamma(color, (step - from) / (at - from)));
            }
        }
        vertex(at, color);
        before = Some((at, color));
    }
    painter.add(Paint::mesh(mesh));
}

/// The small picture of a kind of gradient.
fn paint_kind(ui: &Ui, rect: Rect, kind: &str) {
    let (dark, light) = (Color32::from_rgb(0x3B, 0x40, 0x46), Color32::WHITE);
    let painter = ui.painter();
    match kind {
        "linear" => paint_ramp(painter, rect, 3.0, &[(0.0, dark), (1.0, light)]),
        "radial" => {
            painter.rect_filled(rect, CornerRadius::same(3), light);
            for step in 0..6 {
                let share = step as f32 / 6.0;
                painter.circle_filled(rect.center(), rect.width() / 2.0 * (1.0 - share), light.lerp_to_gamma(dark, share));
            }
        }
        _ => {
            const SLICES: u32 = 24;
            let mut mesh = Mesh::default();
            let center = rect.center();
            let half = rect.width() / 2.0;
            // The point of the square's edge in the direction of `share` of a turn, from the top.
            let edge = |share: f32| -> Pos2 {
                let (sin, cos) = (share * std::f32::consts::TAU).sin_cos();
                let reach = half / sin.abs().max(cos.abs()).max(0.001);
                center + vec2(sin * reach, -cos * reach)
            };
            for slice in 0..SLICES {
                let (from, to) = (slice as f32 / SLICES as f32, (slice + 1) as f32 / SLICES as f32);
                let base = slice * 3;
                mesh.colored_vertex(center, dark.lerp_to_gamma(light, from));
                mesh.colored_vertex(edge(from), dark.lerp_to_gamma(light, from));
                mesh.colored_vertex(edge(to), dark.lerp_to_gamma(light, to));
                mesh.add_triangle(base, base + 1, base + 2);
            }
            painter.add(Paint::mesh(mesh));
        }
    }
    painter.rect_stroke(rect, CornerRadius::same(3), Stroke::new(1.0, Look::of(ui).edge), StrokeKind::Inside);
}

/// The stops of the answer as the bar's, each tagged with its place plus one so that an edit can be traced back.
fn stops_shown(ui: &Ui, stops: &[Value], palette: &Palette<'_>) -> GradientStops {
    let stop = |(at, stop): (usize, &Value)| {
        let [r, g, b, a] = Front::shown(ui, palette, &stop["color"]).unwrap_or([0, 0, 0, 255]).map(|part| f32::from(part) / 255.0);
        let mut out = ColorStop::new(stop["offset"].as_f64().unwrap_or(0.0).clamp(0.0, 1.0) as f32, Srgba::new(r, g, b, a));
        out.tag = at as u64 + 1;
        out
    };
    GradientStops::new(stops.iter().enumerate().map(stop).collect())
}

/// What the bar holds as the command takes it. A stop whose color was not touched keeps what the font has, its place in
/// the palette among it.
fn stops_written(ui: &Ui, old: &[Value], new: &GradientStops, palette: &Palette<'_>) -> Value {
    let stop = |stop: &ColorStop| {
        let color = [stop.color.r, stop.color.g, stop.color.b, stop.color.a].map(|part| (part.clamp(0.0, 1.0) * 255.0).round() as u8);
        let before = stop.tag.checked_sub(1).and_then(|at| old.get(usize::try_from(at).ok()?));
        let before = before.map(|before| &before["color"]).filter(|before| Front::shown(ui, palette, before) == Some(color));
        let written = before.map_or_else(|| Value::from(hex(color)), written);
        json!({"offset": f64::from(stop.location).clamp(0.0, 1.0), "color": written})
    };
    Value::Array(new.color.iter().take(MOST_STOPS).map(stop).collect())
}
