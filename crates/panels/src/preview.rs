//! 20.1.8 Preview: the line one works in, filled, at a master, an instance or where the axis sliders stand. What is chosen
//! here changes the panel alone, never the font.

use std::collections::{BTreeSet, HashMap};
use std::f32::consts::TAU;
use std::rc::Rc;

use egui::{Color32, Pos2, ScrollArea, Sense, pos2, vec2};
use glyphcraft_kit::controls::{Slide, field_row, icon_toggle, pick, slider};
use glyphcraft_kit::engine::DocState;
use glyphcraft_kit::letters::{BezPath, fill};
use glyphcraft_kit::{Cx, Look, Part, Ui, Value, gap, json, size};
use glyphcraft_widgets::Asked;
use glyphcraft_widgets::color_letters::{ColorLetters, Way};
use kurbo::Affine;

/// The most letters shown.
const MOST_LETTERS: usize = 200;
/// The em of the letters in points: at most, and the smallest before the line breaks.
const LARGE: f32 = 96.0;
const SMALL: f32 = 44.0;
/// The smallest em for a word that is wider than the panel.
const LEAST: f32 = 20.0;
/// How far a blurred letter spreads, as a share of the em.
const BLUR: f32 = 0.022;
/// How much of its color each of the copies has that a blurred letter is made of.
const FAINT: f32 = 0.13;

/// One letter of the line, in font units.
struct Item {
    glyph: String,
    x: f64,
    advance: f64,
    /// The master it is shown in.
    master: String,
}

#[derive(Default)]
pub struct Preview {
    /// 0 the master of the line, then the instances, then the axis sliders.
    shows: usize,
    /// Where each slider stands.
    sliders: Vec<f64>,
    swapped: bool,
    turned: bool,
    blurred: bool,
    /// The palette of the color letters.
    palette: usize,
    palettes: Asked,
    colors: ColorLetters,
    line: Asked,
    outlines: Asked,
    from: Option<Rc<Value>>,
    paths: HashMap<String, BezPath>,
}

impl Part for Preview {
    fn show(&mut self, ui: &mut Ui, cx: &Cx<'_>) {
        let Some((doc, current)) = cx.doc().zip(cx.master()) else { return };
        // The Glyphs view has no line: the one of the tab opened last stands in.
        let Some(tab) = cx.tab().or_else(|| cx.desk.tabs().last()).filter(|tab| !tab.is_empty()) else {
            ui.label(egui::RichText::new("Press T and type").color(Look::of(ui).quiet));
            return;
        };
        let line = tab.lines().get(tab.line_now()).filter(|line| !line.letters.is_empty());
        let Some(line) = line.or_else(|| tab.lines().iter().find(|line| !line.letters.is_empty())) else { return };
        let master = line.master.as_deref().filter(|id| doc.font.master(id).is_ok()).unwrap_or(current);
        let letters: Vec<&str> = line.letters.iter().take(MOST_LETTERS).map(String::as_str).collect();

        ui.spacing_mut().item_spacing = vec2(gap::XS, gap::S);
        let instances: Vec<(usize, &str)> = doc
            .font
            .instances
            .iter()
            .enumerate()
            .filter(|(_, instance)| instance.visible)
            .map(|(at, instance)| (at, instance.name.as_str()))
            .collect();
        let has_axes = !doc.font.axes.is_empty();
        self.controls(ui, doc, &instances, has_axes);
        let sliding = has_axes && self.shows == instances.len() + 1;
        if sliding {
            self.axes(ui, doc, master);
        }
        let question = match self.shows.checked_sub(1).and_then(|at| instances.get(at)) {
            Some((instance, _)) => json!({"glyphs": letters, "target": "instance", "instance": instance}),
            None if sliding => {
                let location: HashMap<&str, f64> = doc.font.axes.iter().zip(&self.sliders).map(|(axis, value)| (axis.tag.as_str(), *value)).collect();
                json!({"glyphs": letters, "target": "location", "location": location})
            }
            None => {
                // A letter may be shown in another master than its line.
                let masters: Vec<Option<&String>> = (0..letters.len()).map(|at| line.own.get(&at).filter(|id| doc.font.master(id).is_ok())).collect();
                json!({"glyphs": letters, "target": "master", "master": master, "masters": masters})
            }
        };
        let Some(answer) = self.line.get(ui, cx, "preview.line", &question) else { return };
        let items: Vec<Item> = answer["items"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|item| {
                Some(Item {
                    glyph: item["glyph"].as_str()?.to_owned(),
                    x: item["x"].as_f64()?,
                    advance: item["advance"].as_f64()?,
                    master: item["source"].as_str().unwrap_or(master).to_owned(),
                })
            })
            .collect();
        // A master's letters are kept by the window; those between masters are asked for.
        let own = answer["target"].as_str() == Some("master");
        if !own {
            self.read(ui, cx, &items, &answer["location"]);
        }
        if own {
            self.choose_palette(ui, cx, master);
        }
        let rtl = answer["direction"].as_str() == Some("rtl");
        self.paint(ui, cx, doc, own, rtl, &items);
    }
}

impl Preview {
    /// What is shown, and the three ways to look at it.
    fn controls(&mut self, ui: &mut Ui, doc: &DocState, instances: &[(usize, &str)], has_axes: bool) {
        let mut choices = vec!["Master".to_owned()];
        choices.extend(instances.iter().map(|(_, name)| (*name).to_owned()));
        if has_axes {
            choices.push("Axis Sliders".to_owned());
        }
        if self.shows >= choices.len() {
            self.shows = 0;
        }
        // Sliders of another font's axes; `axes` sets them anew.
        if self.sliders.len() != doc.font.axes.len() {
            self.sliders.clear();
        }
        ui.horizontal(|ui| {
            let width = (ui.available_width() - 3.0 * (size::CONTROL + gap::XS)).max(size::CONTROL);
            if let Some(shows) = pick(ui, "Preview Shows", self.shows, &choices, width) {
                self.shows = shows;
            }
            if icon_toggle(ui, "swap", "Swap Black and White", self.swapped) {
                self.swapped = !self.swapped;
            }
            if icon_toggle(ui, "upside-down", "Upside Down", self.turned) {
                self.turned = !self.turned;
            }
            if icon_toggle(ui, "blur", "Blur", self.blurred) {
                self.blurred = !self.blurred;
            }
        });
    }

    /// Which palette the color letters take their colors from, in a font with several. Letters between the masters are in one
    /// color.
    fn choose_palette(&mut self, ui: &mut Ui, cx: &Cx<'_>, master: &str) {
        let Some(answer) = self.palettes.get(ui, cx, "colorPalette.list", &json!({"master": master})) else { return };
        let named = |(at, info): (usize, &Value)| info["name"].as_str().map_or_else(|| format!("Palette {}", at + 1), str::to_owned);
        let names: Vec<String> = answer["info"].as_array().into_iter().flatten().enumerate().map(named).collect();
        self.palette = self.palette.min(names.len().saturating_sub(1));
        if names.len() > 1
            && let Some(palette) = field_row(ui, "Palette", |ui| pick(ui, "Palette", self.palette, &names, ui.available_width()))
        {
            self.palette = palette;
        }
    }

    /// A slider for each axis, from the smallest to the largest value of the masters.
    fn axes(&mut self, ui: &mut Ui, doc: &DocState, master: &str) {
        let at_master = doc.font.master(master).ok().map(|master| master.location.in_order(&doc.font.axes).into_owned());
        if self.sliders.len() != doc.font.axes.len() {
            self.sliders = at_master.unwrap_or_default();
            self.sliders.resize(doc.font.axes.len(), 0.0);
        }
        let places: Vec<Vec<f64>> = doc.font.masters.iter().map(|master| master.location.in_order(&doc.font.axes).into_owned()).collect();
        for (at, (axis, value)) in doc.font.axes.iter().zip(&mut self.sliders).enumerate() {
            if axis.hidden {
                continue;
            }
            let values = places.iter().filter_map(|place| place.get(at).copied()).filter(|value| value.is_finite());
            let (low, high) = values.fold((f64::INFINITY, f64::NEG_INFINITY), |(low, high), value| (low.min(value), high.max(value)));
            if low >= high {
                continue;
            }
            for slide in slider(ui, &axis.name, *value, low..=high, true) {
                match slide {
                    // A drag gives whole numbers where the axis is long enough; a typed value stays.
                    Slide::To(to) => *value = if high - low >= 10.0 { to.round() } else { to }.clamp(low, high),
                    Slide::Set(to) => *value = to.clamp(low, high),
                    _ => {}
                }
            }
        }
    }

    /// Asks for the outlines between masters, and reads them.
    fn read(&mut self, ui: &Ui, cx: &Cx<'_>, items: &[Item], location: &Value) {
        let names: BTreeSet<&str> = items.iter().map(|item| item.glyph.as_str()).collect();
        if names.is_empty() || !location.is_object() {
            return;
        }
        let question = json!({"glyphs": names, "location": location});
        let Some(answer) = self.outlines.get(ui, cx, "font.glyphOutlines", &question) else { return };
        if self.from.as_ref().is_some_and(|from| Rc::ptr_eq(from, &answer.value)) {
            return;
        }
        let glyphs = answer["glyphs"].as_array().into_iter().flatten();
        self.paths =
            glyphs.filter_map(|glyph| Some((glyph["name"].as_str()?.to_owned(), BezPath::from_svg(glyph["outline"].as_str()?).ok()?))).collect();
        self.from = Some(answer.value);
    }

    fn paint(&self, ui: &mut Ui, cx: &Cx<'_>, doc: &DocState, own: bool, rtl: bool, items: &[Item]) {
        let look = Look::of(ui);
        let (ground, ink) = if self.swapped { (look.ink, look.paper) } else { (look.paper, look.ink) };
        let room = ui.available_rect_before_wrap();
        ui.painter().rect_filled(room, size::RADIUS, ground);
        let upm = f32::from(doc.font.units_per_em.max(1));
        let inner = (room.width() - 2.0 * gap::M).max(1.0);
        let length = items.iter().map(|item| item.x + item.advance).fold(0.0, f64::max).max(1.0) as f32;
        // As large as the line fits, down to the size at which it is broken: between words, so a long word makes the
        // letters smaller still. A line from the right is never broken.
        let smallest = if rtl { 0.0 } else { (inner / longest_word(items).max(1.0) as f32).clamp(LEAST / upm, SMALL / upm) };
        let scale = (inner / length).clamp(smallest, LARGE / upm);
        let rows = if rtl { vec![0..items.len()] } else { broken(items, f64::from(inner / scale)) };
        let height = upm * 1.3 * scale;
        let tall = (height * rows.len() as f32 + 2.0 * gap::M).max(room.height());
        ScrollArea::vertical().id_salt("preview").auto_shrink(false).show(ui, |ui| {
            let (all, _) = ui.allocate_exact_size(vec2(room.width(), tall), Sense::hover());
            let painter = ui.painter();
            for (row, range) in rows.iter().enumerate() {
                let start = items.get(range.start).map_or(0.0, |item| item.x);
                let baseline = all.top() + gap::M + height * row as f32 + upm * 0.95 * scale;
                for item in items.get(range.clone()).unwrap_or_default() {
                    let mut at = pos2(all.left() + gap::M + (item.x - start) as f32 * scale, baseline);
                    if self.turned {
                        at = pos2(2.0 * all.center().x - at.x, 2.0 * all.center().y - at.y);
                    }
                    self.letter(painter, cx, doc, &item.master, own, &item.glyph, at, scale, ink);
                }
            }
        });
    }

    #[allow(clippy::too_many_arguments)]
    fn letter(&self, painter: &egui::Painter, cx: &Cx<'_>, doc: &DocState, master: &str, own: bool, glyph: &str, at: Pos2, scale: f32, ink: Color32) {
        if !painter.clip_rect().expand(upm_points(doc, scale)).contains(at) {
            return;
        }
        // A blurred letter is made of faint copies around its place, so that its edges run out.
        let copies: Vec<(Pos2, f32)> = match self.blurred {
            true => around(at, upm_points(doc, scale) * BLUR).map(|at| (at, FAINT)).collect(),
            false => vec![(at, 1.0)],
        };
        let way = Way { palette: self.palette, text: ink, upside_down: self.turned };
        if own && self.colors.paint(painter, doc, (glyph, master), scale, &way, &copies) {
            return;
        }
        if own && !self.turned && !self.blurred {
            cx.letters.paint(painter, doc, glyph, master, at, scale, ink);
            return;
        }
        let kept = own.then(|| cx.letters.outline(doc, glyph, master)).flatten();
        let Some(path) = kept.as_deref().or_else(|| self.paths.get(glyph)) else { return };
        let turned;
        let path = if self.turned {
            turned = Affine::scale(-1.0) * path.clone();
            &turned
        } else {
            path
        };
        for (at, share) in copies {
            fill(painter, path, at, scale, if self.blurred { ink.gamma_multiply(share) } else { ink });
        }
    }
}

/// `at`, and twelve places around it, near and far in turn.
fn around(at: Pos2, spread: f32) -> impl Iterator<Item = Pos2> {
    let ring = (0..12).map(move |step| {
        let angle = TAU * step as f32 / 12.0;
        let far = if step % 2 == 0 { spread } else { spread / 2.0 };
        at + vec2(angle.cos(), angle.sin()) * far
    });
    std::iter::once(at).chain(ring)
}

/// The em in points.
fn upm_points(doc: &DocState, scale: f32) -> f32 {
    f32::from(doc.font.units_per_em.max(1)) * scale
}

/// The length of the longest stretch without a space, in font units.
fn longest_word(items: &[Item]) -> f64 {
    let words = items.split(|item| item.glyph == "space");
    words.filter_map(|word| Some(word.last()?.x + word.last()?.advance - word.first()?.x)).fold(0.0, f64::max)
}

/// The line broken into rows no longer than `room` font units, after a space where a row has one.
fn broken(items: &[Item], room: f64) -> Vec<std::ops::Range<usize>> {
    let mut rows = Vec::new();
    let mut from = 0;
    let mut space = None;
    for (at, item) in items.iter().enumerate() {
        let start = items.get(from).map_or(0.0, |first| first.x);
        if at > from && item.x + item.advance - start > room {
            let end = space.filter(|end| *end > from).unwrap_or(at);
            rows.push(from..end);
            from = end;
            space = None;
        }
        if item.glyph == "space" {
            space = Some(at + 1);
        }
    }
    rows.push(from..items.len());
    rows
}
