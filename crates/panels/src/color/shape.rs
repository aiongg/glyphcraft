//! The shapes selected in a color drawing: what fills them, the gradient, the stroke and the opacity. A color that is
//! chosen here is one of the palette's; a new one is added to the palette in the same step.

use craft::behavior::GesturePhase;
use craft::color_ui::ui::gradient::{ColorStop, GradientEditor, GradientStops, StopRef, StopRows, StopRules};
use craft::theme::Srgba;
use craft::ui::contract::Bind;
use egui::{Sense, Stroke, StrokeKind, Ui, vec2};
use glyphcraft_kit::controls::{Slide, field_row, fresh, number, pick, slider};
use glyphcraft_kit::engine::model::Shape;
use glyphcraft_kit::menu::{context_menu, menu_row};
use glyphcraft_kit::part::Live;
use glyphcraft_kit::{Ask, Cx, Look, Tool, Value, json, size};
use glyphcraft_widgets::Asked;
use glyphcraft_widgets::color_pick::{Picker, Rgba, hex, paint_swatch, parse};

/// The palette index of the text's color.
const TEXT: u64 = 0xFFFF;
/// The width a stroke gets with its first color.
const FIRST_WIDTH: f64 = 10.0;
/// The most color stops of a gradient.
const MOST_STOPS: usize = 256;
const FILLS: [&str; 3] = ["Color", "Gradient", "Text Color"];
const KINDS: [(&str, &str); 3] = [("linear", "Linear"), ("radial", "Radial"), ("conic", "Around a Point")];
const SEVERAL: &str = "Several Values";

/// The paths selected in the color drawing that is open.
pub(super) struct Selected {
    glyph: String,
    layer: String,
    shapes: Vec<usize>,
}

impl Selected {
    pub(super) fn of(cx: &Cx<'_>) -> Option<Selected> {
        let tab = cx.tab().filter(|_| cx.tool() != Tool::Text)?;
        let glyph = cx.font()?.glyph(tab.open_letter()?)?;
        let id = cx.layer()?;
        let layer = glyph.layers.iter().find(|layer| layer.id == id).filter(|layer| layer.info.attrs.full_color)?;
        let selection = &tab.selection;
        let mut shapes: Vec<usize> = selection.shapes.iter().copied().chain(selection.points.iter().map(|point| point.0)).collect();
        shapes.sort_unstable();
        shapes.dedup();
        shapes.retain(|at| matches!(layer.shapes.get(*at), Some(Shape::Path(_))));
        (!shapes.is_empty()).then(|| Selected { glyph: glyph.name.clone(), layer: id.to_owned(), shapes })
    }

    /// `params` with the paths they are about.
    fn on(&self, mut params: Value) -> Value {
        if let Some(map) = params.as_object_mut() {
            map.insert("glyph".to_owned(), Value::from(self.glyph.as_str()));
            map.insert("layer".to_owned(), Value::from(self.layer.as_str()));
            map.insert("shapes".to_owned(), json!(self.shapes));
        }
        params
    }

    fn step(&self, command: &str, params: Value) -> Value {
        json!({"command": command, "params": self.on(params)})
    }
}

/// The palette that new colors go into, as it was when the pointer went down: a drag adds to the font at each step and
/// takes it back at the next.
pub(super) struct Palette<'a> {
    pub colors: &'a [Rgba],
    /// The master whose own palettes these are.
    pub master: Option<&'a str>,
}

impl Palette<'_> {
    /// The command that gives the paths the color `color` with `command`, after `first`: by its place in the palette, to
    /// which it is added when it isn't in it.
    fn paint(&self, on: &Selected, label: &str, command: &str, color: Rgba, mut first: Vec<Value>) -> (&'static str, Value) {
        let at = self.colors.iter().position(|one| *one == color).unwrap_or_else(|| {
            let mut add = json!({"color": hex(color)});
            if let (Some(master), Some(map)) = (self.master, add.as_object_mut()) {
                map.insert("master".to_owned(), Value::from(master));
            }
            first.push(json!({"command": "colorPalette.addColor", "params": add}));
            self.colors.len()
        });
        first.push(on.step(command, json!({"color": {"palette": at}})));
        ("command.batch", json!({"label": label, "steps": first}))
    }
}

/// Gives the selected paths the palette's color `at`, in place of a gradient they may have.
pub(super) fn use_swatch(cx: &Cx<'_>, on: &Selected, at: usize) {
    let params = on.on(json!({}));
    let at = json!({"palette": at});
    let on = Selected { glyph: on.glyph.clone(), layer: on.layer.clone(), shapes: on.shapes.clone() };
    cx.work(move |session, _, _| {
        let done = session.one_step("Set Fill Color", |session| {
            if session.query("attributes.describe", &params)?["anyGradient"].as_bool() == Some(true) {
                session.execute("attributes.removeGradient", &params)?;
            }
            session.execute("attributes.setFillColor", &on.on(json!({"color": at})))
        });
        done.err().map(|error| glyphcraft_kit::plain(&error))
    });
}

#[derive(Default, PartialEq)]
enum Open {
    #[default]
    None,
    Fill,
    Stroke,
    Stop(usize),
}

#[derive(Default)]
pub(super) struct Shapes {
    asked: Asked,
    picker: Picker,
    open: Open,
    /// The gradient during a drag on its bar: the stops at the press, and what the bar holds.
    bar: Option<(Vec<Value>, GradientStops)>,
    /// Whether the stroke was without a width when the pointer went down: each step of a drag replaces the one before,
    /// so every one of them has to give the width.
    widthless: bool,
}

impl Shapes {
    pub(super) fn show(&mut self, ui: &mut Ui, cx: &Cx<'_>, on: &Selected, palette: &Palette<'_>) {
        let Some(answer) = self.asked.get(ui, cx, "attributes.describe", &on.on(json!({}))) else { return };
        let shared = &answer.value["shared"];
        let mixed = |value: &Value| value["mixed"].as_bool() == Some(true);
        let any_gradient = answer.value["anyGradient"].as_bool() == Some(true);
        let fill = &shared["fill"];
        let text_fill = fill["palette"].as_u64() == Some(TEXT);
        let kind = shared["gradientType"].as_str();
        let now = match (any_gradient, kind) {
            (true, Some(_)) => Some(1),
            (true, None) => None,
            _ if mixed(fill) => None,
            _ => Some(if text_fill { 2 } else { 0 }),
        };
        let text = Look::of(ui).text.to_srgba_unmultiplied();
        let shown = |color: &Value| -> Option<Rgba> {
            if let Some(written) = color.as_str() {
                return Some(parse(written));
            }
            let index = color["palette"].as_u64()?;
            // What the font gives for the place, its share of opacity counted. During a drag it can name a color that the
            // held palette hasn't got.
            if let Some(resolved) = color["resolved"].as_str() {
                return Some(parse(resolved));
            }
            let [r, g, b, a] = if index == TEXT { text } else { *palette.colors.get(usize::try_from(index).ok()?)? };
            let alpha = color["alpha"].as_f64().unwrap_or(1.0).clamp(0.0, 1.0);
            Some([r, g, b, (f64::from(a) * alpha).round() as u8])
        };

        // Fill: its color and what kind of fill it is.
        field_row(ui, "Fill", |ui| {
            if now == Some(0) {
                let color = shown(fill);
                let set = |color| palette.paint(on, "Set Fill Color", "attributes.setFillColor", color, Vec::new());
                self.swatch(ui, cx, Open::Fill, "Fill Color", color, &set);
            }
            let mut choices: Vec<String> = FILLS.iter().map(|name| (*name).to_owned()).collect();
            let at = now.unwrap_or_else(|| {
                choices.push(SEVERAL.to_owned());
                FILLS.len()
            });
            let Some(to) = pick(ui, "Fill Kind", at, &choices, ui.available_width()).filter(|to| Some(*to) != now) else { return };
            let mut steps = Vec::new();
            if any_gradient && to != 1 {
                steps.push(on.step("attributes.removeGradient", json!({})));
            }
            match to {
                0 if text_fill => {
                    let first = palette.colors.first().copied().unwrap_or([128, 128, 128, 255]);
                    let (command, params) = palette.paint(on, "Set Fill Color", "attributes.setFillColor", first, steps);
                    return cx.run(command, params);
                }
                1 => steps.push(on.step("attributes.addGradient", json!({}))),
                2 => steps.push(on.step("attributes.setFillColor", json!({"color": {"palette": TEXT}}))),
                _ => {}
            }
            if !steps.is_empty() {
                cx.run("command.batch", json!({"label": "Change Fill", "steps": steps}));
            }
        });

        if any_gradient {
            self.gradient(ui, cx, on, palette, shared, &shown);
        }

        // The stroke: its color, and the width that makes it show.
        let width = shared["strokeWidth"].as_f64();
        let thin = width.is_none_or(|width| width <= 0.0) && !mixed(&shared["strokeWidth"]);
        if !ui.input(|input| input.pointer.any_down()) {
            self.widthless = thin;
        }
        let widthless = self.widthless;
        field_row(ui, "Stroke Color", |ui| {
            let none = thin || shared["strokeTransparent"].as_bool() == Some(true);
            let color = shown(&shared["strokeColor"]).filter(|_| !none);
            let set = |color| {
                let first = if widthless { vec![on.step("attributes.setStrokeWidth", json!({"width": FIRST_WIDTH}))] } else { Vec::new() };
                palette.paint(on, "Set Stroke Color", "attributes.setStrokeColor", color, first)
            };
            let response = self.swatch(ui, cx, Open::Stroke, "Stroke Color", color, &set);
            context_menu(ui, &response, "Stroke", |ui| {
                if menu_row(ui, "Remove Stroke", !thin) {
                    cx.run("attributes.removeStroke", on.on(json!({})));
                }
            });
            if let Some(width) = number(ui, "Stroke Width", width.or(Some(0.0).filter(|_| thin)), true, ui.available_width()) {
                cx.run("attributes.setStrokeWidth", on.on(json!({"width": width.clamp(0.0, 10_000.0)})));
            }
        });

        // Opacity: of the color that fills.
        let solid = now == Some(0) || now == Some(2);
        let opacity = shown(fill).filter(|_| solid).map_or(100.0, |color| (f64::from(color[3]) / 2.55).round());
        let set = |percent: f64| {
            let share = (percent / 100.0).clamp(0.0, 1.0);
            let color = match fill["palette"].as_u64() {
                Some(index) => json!({"palette": index, "alpha": share}),
                None => {
                    let [r, g, b, _] = shown(fill).unwrap_or([0, 0, 0, 255]);
                    Value::from(hex([r, g, b, (share * 255.0).round() as u8]))
                }
            };
            on.on(json!({"color": color}))
        };
        // A palette color's own opacity counts too: the slider shows and sets the shape's share.
        let share = fill["alpha"].as_f64().map(|alpha| (alpha * 100.0).round());
        for slide in slider(ui, "Opacity", share.unwrap_or(opacity), 0.0..=100.0, solid) {
            let live = |live| cx.ask(Ask::Live(live));
            match slide {
                Slide::Begin => live(Live::Begin("Set Opacity".to_owned())),
                Slide::To(percent) => live(Live::Preview("attributes.setFillColor".to_owned(), set(percent))),
                Slide::End => live(Live::Commit),
                Slide::Cancel => live(Live::Cancel),
                Slide::Set(percent) => cx.run("attributes.setFillColor", set(percent)),
            }
        }
    }

    /// A swatch of the selection that a click opens the picker of. `None` as `color` is none, or several.
    fn swatch(
        &mut self,
        ui: &mut Ui,
        cx: &Cx<'_>,
        which: Open,
        name: &str,
        color: Option<Rgba>,
        set: &dyn Fn(Rgba) -> (&'static str, Value),
    ) -> egui::Response {
        let (rect, response) = ui.allocate_exact_size(vec2(size::CONTROL, size::CONTROL), Sense::click());
        let open = self.open == which;
        let look = Look::of(ui);
        match color.map(|color| if open { self.picker.painted(color) } else { color }) {
            Some(color) => paint_swatch(ui, rect, color),
            None => {
                ui.painter().line_segment([rect.left_bottom(), rect.right_top()], Stroke::new(1.0, look.quiet));
            }
        }
        ui.painter().rect_stroke(rect, size::RADIUS, Stroke::new(1.0, look.quiet.gamma_multiply(0.5)), StrokeKind::Inside);
        let response = response.on_hover_text(name);
        if response.clicked() && fresh(ui) {
            self.open = which;
        } else if open {
            let mut stays = true;
            self.picker.show(ui, cx, &response, &mut stays, color.unwrap_or([0, 0, 0, 255]), set);
            if !stays {
                self.open = Open::None;
            }
        }
        response
    }

    /// The kind of the gradient and the bar with its colors.
    fn gradient(&mut self, ui: &mut Ui, cx: &Cx<'_>, on: &Selected, palette: &Palette<'_>, shared: &Value, shown: &dyn Fn(&Value) -> Option<Rgba>) {
        let now = KINDS.iter().position(|(kind, _)| Some(*kind) == shared["gradientType"].as_str());
        field_row(ui, "Gradient", |ui| {
            let mut choices: Vec<String> = KINDS.iter().map(|(_, name)| (*name).to_owned()).collect();
            let at = now.unwrap_or_else(|| {
                choices.push(SEVERAL.to_owned());
                KINDS.len()
            });
            let to = pick(ui, "Gradient Kind", at, &choices, ui.available_width()).filter(|to| Some(*to) != now);
            if let Some((kind, _)) = to.and_then(|to| KINDS.get(to)) {
                cx.run("attributes.setGradientType", on.on(json!({"type": kind})));
            }
        });
        // Paths with different colors have no bar in common.
        let Some(stops) = shared["gradientStops"].as_array() else { return };
        let old: Vec<Value> = self.bar.as_ref().map_or_else(|| stops.clone(), |(old, _)| old.clone());
        let held = self.bar.as_ref().map_or_else(|| stops_shown(&old, shown), |(_, held)| held.clone());
        let bar = GradientEditor::new("Gradient Colors", Bind::given(held))
            .rules(StopRules::new(StopRows::Combined).stops(2, MOST_STOPS))
            .midpoints(false)
            .fields(false)
            .show(ui);
        let set = |new: &GradientStops| on.on(json!({"stops": stops_written(&old, new, shown)}));
        for event in bar.edit.events.iter() {
            let live = |live| cx.ask(Ask::Live(live));
            let preview = |new: &GradientStops| live(Live::Preview("attributes.setGradientStops".to_owned(), set(new)));
            match (event.phase(), event.value()) {
                (None, Some(new)) => cx.run("attributes.setGradientStops", set(new)),
                (Some(GesturePhase::Begin), _) => live(Live::Begin("Change Gradient".to_owned())),
                (Some(GesturePhase::Update), Some(new)) => {
                    self.bar = Some((old.clone(), new.clone()));
                    preview(new);
                }
                (Some(GesturePhase::Commit), new) => {
                    if let Some(new) = new {
                        preview(new);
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
        // The picker of a stop: the bar asks for it, and it goes with the stop chosen there.
        if bar.color_requested.is_some()
            && let Some(StopRef::Color(at)) = bar.selected
        {
            self.open = Open::Stop(at);
        }
        let Open::Stop(at) = self.open else { return };
        let Some(color) = stops.get(at).and_then(|stop| shown(&stop["color"])) else {
            self.open = Open::None;
            return;
        };
        let set = |color: Rgba| {
            let mut new: Vec<Value> = stops.clone();
            let index = palette.colors.iter().position(|one| *one == color);
            if let Some(stop) = new.get_mut(at) {
                stop["color"] = json!({"palette": index.unwrap_or(palette.colors.len())});
            }
            let mut steps = Vec::new();
            if index.is_none() {
                let mut add = json!({"color": hex(color)});
                if let (Some(master), Some(map)) = (palette.master, add.as_object_mut()) {
                    map.insert("master".to_owned(), Value::from(master));
                }
                steps.push(json!({"command": "colorPalette.addColor", "params": add}));
            }
            steps.push(on.step("attributes.setGradientStops", json!({"stops": new})));
            ("command.batch", json!({"label": "Change Gradient", "steps": steps}))
        };
        let mut stays = true;
        self.picker.show(ui, cx, &bar.edit.response, &mut stays, color, &set);
        if !stays {
            self.open = Open::None;
        }
    }
}

/// The stops of the answer as the bar's, each tagged with its place plus one so that an edit can be traced back.
fn stops_shown(stops: &[Value], shown: &dyn Fn(&Value) -> Option<Rgba>) -> GradientStops {
    let stop = |(at, stop): (usize, &Value)| {
        let [r, g, b, a] = shown(&stop["color"]).unwrap_or([0, 0, 0, 255]).map(|part| f32::from(part) / 255.0);
        let mut out = ColorStop::new(stop["offset"].as_f64().unwrap_or(0.0).clamp(0.0, 1.0) as f32, Srgba::new(r, g, b, a));
        out.tag = at as u64 + 1;
        out
    };
    GradientStops::new(stops.iter().enumerate().map(stop).collect())
}

/// What the bar holds as the command takes it. A stop whose color was not touched keeps what the font has, its place in
/// the palette among it.
fn stops_written(old: &[Value], new: &GradientStops, shown: &dyn Fn(&Value) -> Option<Rgba>) -> Value {
    let stop = |stop: &ColorStop| {
        let color = [stop.color.r, stop.color.g, stop.color.b, stop.color.a].map(|part| (part.clamp(0.0, 1.0) * 255.0).round() as u8);
        let before = stop.tag.checked_sub(1).and_then(|at| old.get(usize::try_from(at).ok()?));
        let written = before.map(|before| &before["color"]).filter(|before| shown(before) == Some(color));
        let written = match written {
            // `resolved` is the answer's own; the command takes the palette's place alone.
            Some(before) if before["palette"].is_u64() => json!({"palette": before["palette"], "alpha": before["alpha"]}),
            Some(before) => before.clone(),
            None => Value::from(hex(color)),
        };
        json!({"offset": f64::from(stop.location).clamp(0.0, 1.0), "color": written})
    };
    Value::Array(new.color.iter().take(MOST_STOPS).map(stop).collect())
}
