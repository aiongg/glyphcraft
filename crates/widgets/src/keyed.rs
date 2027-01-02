//! A field for a left side, a right side or a width: it holds a number, or a link to another letter such as `=n`.

use craft::ui::contract::{Bind, Props as _, Show as _, Sizing};
use craft::ui::primitives::{ColorRange, RangeInk};
use craft::ui::text::TextField;
use craft_ext::ui::text::{ArrowSteps, StepKeys as _};
use egui::Ui;
use glyphcraft_engine_core::field_text::{KeyedValue, commit_key_or_number, parse_number};
use glyphcraft_geom::Several;
use glyphcraft_kit::field::{self, Holds, INSET};
use glyphcraft_kit::scrub::{self, Count, Drag};
use glyphcraft_kit::several;
use glyphcraft_kit::tongue::{Label, t, told};
use glyphcraft_kit::{Now, Value, fill, gap, size, way};

use crate::fields::{EXACT, Rest, SEVERAL, SEVERAL_SHORT, room, trimmed};

/// How wide the room for the arrows is before the text, `scrub::ROOM_WORDS` in the font of a field.
const ROOM_WIDE: f32 = 13.0;
/// The most letters of a link.
const MOST: usize = 256;

/// What a person entered.
#[derive(Clone, Debug, PartialEq)]
pub enum Entered {
    /// The `value` of the command that sets the field: a number or a link.
    Set(Value),
    /// By how much each of several letters changes.
    By(f64),
}

/// One field of an answer of `selection.describe`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Keyed {
    now: KeyedValue,
    message: Option<String>,
    /// The link gives another number than the one in use, until Update Metrics.
    waits: bool,
    /// Several letters are shown.
    several: bool,
    /// They differ in this field.
    mixed: bool,
    /// How far apart their numbers are.
    range: Option<Several>,
    icon: Option<&'static str>,
    /// The number counts although nothing in the font says it.
    gray: bool,
}

impl Keyed {
    /// Reads `field` (`left`, `right`, `width`) of the `glyphBox` of an answer.
    pub fn of(glyph_box: &Value, field: &str) -> Keyed {
        let read = glyph_box.get("fields").and_then(|fields| fields.get(field));
        let words = |key: &str| read.and_then(|read| read.get(key)).and_then(Value::as_str).map(str::to_owned);
        let names = |key: &str| glyph_box.get(key).and_then(Value::as_array).map(Vec::as_slice).unwrap_or_default();
        Keyed {
            now: KeyedValue {
                value: read.and_then(|read| read.get("value")).and_then(Value::as_f64),
                key: words("key"),
                derived: words("state").as_deref() == Some("auto"),
            },
            message: words("message"),
            waits: words("state").as_deref() == Some("outOfSync"),
            several: names("glyphs").len() > 1,
            mixed: names("mixed").iter().any(|name| name.as_str() == Some(field)),
            range: glyph_box.get("ranges").and_then(|ranges| ranges.get(field)).and_then(|range| Now::told(None, range).several()),
            icon: None,
            gray: false,
        }
    }

    /// A number that counts without being stored: it shows in gray.
    pub fn gray(self, gray: bool) -> Keyed {
        Keyed { gray, ..self }
    }

    /// An icon of the app left of the field.
    pub fn icon(self, icon: &'static str) -> Keyed {
        Keyed { icon: Some(icon), ..self }
    }

    /// The link alone, and what the field shows: `80`, `=n (80)`, `auto (80)`.
    fn shown(&self, decimals: usize) -> (String, String) {
        let number = self.now.value.map(|value| trimmed(value, decimals)).unwrap_or_default();
        let link = match &self.now.key {
            Some(key) => key.clone(),
            None if self.now.derived => t("auto").to_owned(),
            None => return (number.clone(), number),
        };
        let whole = if number.is_empty() { link.clone() } else { format!("{link} ({number})") };
        (link, whole)
    }

    /// What a drag on the icon starts from. A link stays: a drag would take it away unasked.
    fn drag(&self, enabled: bool) -> Option<Drag> {
        let value = self.now.value.filter(|value| enabled && !self.mixed && self.icon.is_some() && self.now.key.is_none() && value.is_finite())?;
        Some(Drag { value, least: f64::MIN, most: f64::MAX, tenths: true, fraction: false, grows: false })
    }

    /// What the arrows start from: the number, or for several letters the sum of the steps. A link stays, as with a drag.
    fn steps(&self, enabled: bool) -> Option<Drag> {
        let value = match self.now.value {
            _ if !enabled || self.now.key.is_some() => return None,
            _ if self.several => 0.0,
            value => value.filter(|value| value.is_finite())?,
        };
        Some(Drag { value, least: f64::MIN, most: f64::MAX, tenths: false, fraction: true, grows: false })
    }

    /// The field. ↑, ↓ and its arrows change a number by 1, with ⇧ by 10, and a drag on the icon by as much as it is long. `of` names the letters it is about: what was typed for them
    /// is given before others are shown.
    pub fn show<'l>(&self, ui: &mut Ui, name: impl Into<Label<'l>>, of: &str, enabled: bool, width: f32) -> Option<Entered> {
        let name = name.into();
        let holds = self.mixed || self.now.value.is_some() || self.now.key.is_some() || self.now.derived;
        let (link, exact) = self.shown(EXACT);
        let (_, short) = self.shown(1);
        let rest = Rest::of(ui, name.english());
        let (id, drag) = (ui.scope_id().with((name.english(), "drag")), self.drag(enabled));
        let steps = self.steps(enabled);
        // Several letters each change by what the arrows count; a drag on the icon sets them all.
        let by_step = self.several && ui.data(|data| data.get_temp::<bool>(id.with("by"))).unwrap_or(false);
        let (held, dragged) = scrub::moved(ui, id, if by_step { steps } else { drag.or(steps) });
        let held = held.and_then(|number| match (by_step, self.now.value) {
            (false, _) => Some(trimmed(number, 1)),
            (true, Some(now)) if !self.mixed => Some(trimmed(now + number, 1)),
            _ => None,
        });
        let shown = held.as_ref().unwrap_or(if rest.edited(ui) { &exact } else { &short });
        let tip = match &self.message {
            Some(message) => fill!("{name}: {text}", name, text = told(message)).shown().to_owned(),
            None if self.mixed => match self.range {
                Some(range) => several::hint(&name, range, EXACT, ""),
                None => fill!("{name}: {text}", name, text = Label::from(SEVERAL)).shown().to_owned(),
            },
            None if self.now.key.is_some() || self.now.derived || short != exact => {
                fill!("{name}: {numbers}", name, numbers = exact).shown().to_owned()
            }
            None => name.shown().to_owned(),
        };
        let mut field = TextField::new(name.shown().to_owned(), Bind::given(shown.clone()))
            .enabled(enabled && holds)
            .sizing(Sizing::FillWidth)
            .select_on_focus()
            .limit(MOST)
            .edit_target(of)
            .tooltip(tip.clone())
            .id_salt(name.english().to_owned());
        field = field.prefix(scrub::ROOM_WORDS.to_owned());
        if (self.waits || self.gray) && !rest.edited(ui) {
            let ink = if self.waits { RangeInk::Warn } else { RangeInk::Muted };
            field = field.color_ranges(move |text| vec![ColorRange::new(0..text.len(), ink)]);
        }
        if self.mixed {
            let room = width - self.icon.map_or(0.0, |_| size::ICON + gap::xs()) - ROOM_WIDE - 2.0 * INSET;
            let range = self.range.map(|range| several::in_field(ui, range, 1, "", room));
            field = field.placeholder(range.unwrap_or_else(|| t(SEVERAL_SHORT).to_owned()));
        }
        let (mark, frame, edit) = room(ui, width, size::control(), |ui| {
            let spacing = std::mem::replace(&mut ui.spacing_mut().item_spacing.x, 0.0);
            let mark = self.icon.map(|icon| scrub::mark(ui, Some(icon), None, enabled && holds));
            ui.spacing_mut().item_spacing.x = spacing;
            let width = width - mark.map_or(0.0, |mark| mark.width());
            let frame = egui::Rect::from_min_size(way::next(ui), egui::vec2(width.max(1.0), size::control()));
            (mark, frame, room(ui, width, size::control(), |ui| field.show(ui)))
        });
        rest.keep(ui, &edit.response);
        if enabled && holds {
            field::kept(ui, &edit.response, Holds::Number);
        }
        if let Some(mark) = mark {
            scrub::grip(ui, mark, id, &tip, drag, Some(edit.response.id));
        }
        // While several change by step, the field holds the sum of the steps, from 0.
        let pressed_before = scrub::holds(ui, id);
        scrub::arrows(ui, frame, id, steps, Count::Adds, self.several, Some(edit.response.id));
        if !pressed_before && scrub::holds(ui, id) {
            ui.data_mut(|data| data.insert_temp(id.with("by"), self.several));
        } else if !scrub::holds(ui, id) {
            ui.data_mut(|data| data.remove::<bool>(id.with("by")));
        }
        if let Some(number) = dragged {
            return Some(if by_step { Entered::By(number) } else { Entered::Set(Value::from(number)) });
        }
        glyphcraft_kit::controls::given_by(ui, edit.response.id, of, &edit.events.committed());
        if let Some(text) = edit.events.committed()
            && *text != short
            && *text != exact
        {
            return self.entered(text, &link, &exact);
        }
        let plain = self.now.key.is_none();
        let by = if enabled && plain { edit.arrow_steps(ui, ArrowSteps::UNITS) } else { None }?;
        if self.several {
            return Some(Entered::By(by));
        }
        self.now.value.map(|value| Entered::Set(Value::from(value + by)))
    }

    fn entered(&self, text: &str, link: &str, shown: &str) -> Option<Entered> {
        let mut text = text.trim();
        // Who changes the link leaves the number behind it standing: `=n+5 (80)`.
        if let Some(number) = shown.strip_prefix(link).filter(|number| !number.is_empty()) {
            text = text.strip_suffix(number).unwrap_or(text).trim_end();
            if text == link {
                return None;
            }
        }
        if self.several
            && let Some(by) = text.strip_prefix('+').and_then(|by| parse_number(by).ok())
        {
            return Some(Entered::By(by));
        }
        commit_key_or_number(text, &self.now).map(Entered::Set)
    }
}
