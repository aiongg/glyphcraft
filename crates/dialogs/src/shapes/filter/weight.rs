//! The rows of Change Weight above *Keep*: Light and Bold of a Regular, and how thick the thick and the thin strokes are to be.
//! For one master a field holds the thickness that is wanted, beside that of now; for all masters the units to add.

use egui::{Align2, FontId, Rect, Sense, Ui, vec2};
use glyphcraft_kit::controls::icon_toggle;
use glyphcraft_kit::{Look, Value, icons, json, size};
use glyphcraft_widgets::blocks::{Tabs, warning};
use glyphcraft_widgets::fields::{Cursor, Num};
use glyphcraft_widgets::form;
use serde_json::Map;

use super::kinds::{ADD_THICK, ADD_THIN, THICK, THIN, Values};

/// The thickest a stroke is asked to be, and the most that is added.
pub const MOST: f64 = 2_000.0;
/// The choice of Light or Bold that filled the numbers. It isn't kept with the steps.
const PRESET: &str = "preset";

/// What the engine says about the strokes of the master in view.
#[derive(Clone, Copy, Default, PartialEq)]
pub struct Measured {
    /// Thick and thin, now; `None` where there is nothing to measure.
    pub now: Option<(f64, f64)>,
    /// Those of a Light and a Bold, for a Regular only.
    pub light: Option<(f64, f64)>,
    pub bold: Option<(f64, f64)>,
    /// The thin strokes that go with the thick ones asked for.
    pub thin_for: Option<f64>,
}

impl Measured {
    /// Reads the answer of `filter.strokeThickness` about one master.
    pub fn read(answer: &Value) -> Measured {
        let Some(master) = answer.get("masters").and_then(|masters| masters.get(0)) else { return Measured::default() };
        let pair = |of: &Value| Some((of.get("thick")?.as_f64()?, of.get("thin")?.as_f64()?));
        Measured {
            now: pair(master),
            light: master.get("light").and_then(pair),
            bold: master.get("bold").and_then(pair),
            thin_for: master.get("thinFor").and_then(Value::as_f64),
        }
    }
}

/// Whether the numbers are units to add: those that were typed say so, and without any it is nn.
pub fn adds(values: &Values, all: bool) -> bool {
    let has = |keys: [&str; 2]| keys.iter().any(|key| values.contains_key(key));
    has([ADD_THICK, ADD_THIN]) || (all && !has([THICK, THIN]))
}

/// Whether a number was typed or filled in. Without one nothing changes.
pub fn typed(values: &Values) -> bool {
    [THICK, THIN, ADD_THICK, ADD_THIN].iter().any(|key| values.contains_key(key))
}

/// Takes the numbers away: they mean something else once nn changes.
pub fn clear(values: &mut Values) {
    for key in [THICK, THIN, ADD_THICK, ADD_THIN, PRESET] {
        values.remove(key);
    }
}

/// The keys of the numbers for the thick and the thin strokes.
pub fn keys(add: bool) -> [&'static str; 2] {
    if add { [ADD_THICK, ADD_THIN] } else { [THICK, THIN] }
}

/// The question whose answer is [`Measured`].
pub fn question(values: &Values, all: bool, master: &str, glyph: Option<&str>) -> Value {
    let add = adds(values, all);
    let mut question = Map::from_iter([("masters".to_owned(), json!([master]))]);
    if let Some(glyph) = glyph {
        question.insert("glyph".to_owned(), json!(glyph));
    }
    let [thick, _] = keys(add);
    if let Some(wanted) = values.get(thick) {
        question.insert(if add { "addThick" } else { "thick" }.to_owned(), wanted.clone());
    }
    Value::Object(question)
}

/// The rows. `floors` are the lowest numbers at which a letter still changes.
pub fn show(ui: &mut Ui, values: &mut Values, measured: Measured, all: bool, floors: [Option<f64>; 2], cursor: Option<Cursor>) {
    let add = adds(values, all);
    let keys = keys(add);
    let now = measured.now;
    let own_thin = values.contains_key(keys[1]);

    let usable = !add && !all && measured.light.is_some() && measured.bold.is_some();
    let chosen = values.get(PRESET).and_then(Value::as_str).and_then(|preset| ["light", "bold"].iter().position(|one| *one == preset));
    let taken = form::row(ui, "Weight", |ui| {
        ui.add_enabled_ui(usable, |ui| Tabs::new("Weight", &["Light", "Bold"], chosen.filter(|_| usable)).fitted().show(ui)).inner
    });
    if let Some(at) = taken
        && let Some((thick, thin)) = [measured.light, measured.bold].get(at).copied().flatten()
    {
        values.insert(THICK, json!(thick));
        if own_thin {
            values.insert(THIN, json!(thin));
        }
        values.insert(PRESET, json!(["light", "bold"].get(at)));
    }

    // What a field shows while nothing is typed into it.
    let typed_thick = values.get(keys[0]).and_then(Value::as_f64);
    let followed = typed_thick.and(measured.thin_for).zip(now).map(|(thin, (_, was))| if add { thin - was } else { thin });
    let first = now.map(|(thick, thin)| if add { [0.0, 0.0] } else { [thick, thin] });
    let shown =
        [typed_thick.or(first.map(|[thick, _]| thick)), values.get(keys[1]).and_then(Value::as_f64).or(followed).or(first.map(|[_, thin]| thin))];

    let rows = [("Strokes", "stroke-thick", "Thick Strokes"), ("", "stroke-thin", "Thin Strokes")];
    for (at, (name, icon, tip)) in rows.into_iter().enumerate() {
        let was = now.map(|(thick, thin)| if at == 0 { thick } else { thin });
        // A stroke stops thinning at about half its thickness.
        let least = was.map_or(1.0, |was| if add { -(was / 2.0).floor() } else { (was / 2.0).ceil() });
        let floor = floors.get(at).copied().flatten();
        let least = floor.map_or(least, |floor| least.max(floor));
        let value = shown.get(at).copied().flatten().map(|value| value.clamp(least, MOST));
        let entered = form::row(ui, name, |ui| {
            let sign = picture(ui, icon, tip, was.is_some());
            if !add {
                number_now(ui, was);
            }
            let number = Num::maybe(tip, value).held(sign).enabled(was.is_some()).between(least, MOST);
            let number = if add { number.signed() } else { number };
            let number = number.cursor(cursor.clone().filter(|_| at == 0));
            let entered = number.live(ui, size::FIELD).map(|value| value.clamp(least, MOST));
            if at == 1 {
                let (icon, tip) = if own_thin { ("link-broken", "Use the Same Number") } else { ("link", "Use Its Own Number") };
                if icon_toggle(ui, icon, tip, !own_thin) {
                    match value.filter(|_| !own_thin) {
                        Some(value) => values.insert(keys[1], json!(value)),
                        None => values.remove(keys[1]),
                    };
                    return None;
                }
            }
            if let Some(floor) = floor.filter(|floor| value.is_some_and(|value| value <= *floor)) {
                let minus = if floor < 0.0 { "\u{2212}" } else { "" };
                warning(ui, &format!("Lowest: {minus}{}", floor.abs()));
            }
            entered
        });
        if let Some((entered, key)) = entered.zip(keys.get(at)) {
            values.insert(key, json!(entered));
            values.remove(PRESET);
        }
    }
}

/// The picture of a stroke before its row.
fn picture(ui: &mut Ui, icon: &str, tip: &str, enabled: bool) -> Rect {
    let (place, response) = ui.allocate_exact_size(vec2(size::ICON, size::control()), Sense::hover());
    let look = Look::of(ui);
    let ink = if enabled { look.icon } else { look.quiet.gamma_multiply(0.6) };
    icons::paint(ui.painter(), place.center(), icon, size::ICON, ink);
    response.on_hover_text(tip);
    place
}

/// How thick the stroke is now, and the arrow to what is wanted.
fn number_now(ui: &mut Ui, now: Option<f64>) {
    let look = Look::of(ui);
    let (place, _) = ui.allocate_exact_size(vec2(2.0 * size::ICON, size::control()), Sense::hover());
    let words = now.map_or_else(|| "\u{2014}".to_owned(), |now| format!("{now}"));
    ui.painter().text(place.left_center(), Align2::LEFT_CENTER, words, FontId::proportional(size::WORDS), look.quiet);
    let (arrow, _) = ui.allocate_exact_size(vec2(size::ICON, size::control()), Sense::hover());
    icons::paint(ui.painter(), arrow.center(), "becomes", size::ICON, look.quiet);
}
