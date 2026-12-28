//! 23.3.2 Transform Metrics: other sides or another width for the selected letters. `+20` adds, `20` sets.

use glyphcraft_engine_core::field_text::parse_number;
use glyphcraft_kit::{Cx, Part, Room, RowDef, RowState, Ui, Value, gap, json, size};
use glyphcraft_spacing::{Field, WIDTH_RANGE, glyph_metric};
use glyphcraft_widgets::blocks::{Drawn, Letter, Stand, Tabs, TextPreview, ringed, warning};
use glyphcraft_widgets::fields::{self, Cursor, SEVERAL, trimmed};
use glyphcraft_widgets::form;

use super::preview::{Changes, Preview, Wish, sentence};
use super::{masters, masters_row};
use crate::shapes::{has_letters, letters};

pub const ROWS: [RowDef; 1] = [RowDef::new("glyph.transform-metrics", |cx| cx.open("23.3.2")).when(state).needs("Select one or more letters first")];

const COMMAND: &str = "glyph.transformMetrics";

fn state(cx: &Cx<'_>) -> RowState {
    if !has_letters(cx) { RowState::OFF } else { RowState::ON }
}

/// Where the difference of a width goes: its name, its picture, and the word of the command.
const SIDES: [(&str, &str, &str); 3] = [("Both Sides", "sides", "both"), ("Left", "side-left", "left"), ("Right", "side-right", "right")];

/// The most that is typed for a number; it can be a sum.
const MOST: usize = 64;
/// The most a side can be, and the most letters of the preview.
const SIDE_MOST: f64 = 32_767.0;
const LETTERS: usize = 6;

#[derive(Default)]
pub struct Transform {
    /// The width is changed, not the sides.
    wide: bool,
    left: String,
    right: String,
    width: String,
    cursor: Cursor,
    /// The place in [`SIDES`].
    side: usize,
    every_master: bool,
    preview: Preview,
}

/// What is typed for a side or a width.
#[derive(Clone, Copy)]
struct Typed {
    value: f64,
    /// It is added to what each letter has.
    relative: bool,
}

impl Typed {
    /// `None` while the field is empty. `=-20` sets a number below zero.
    fn read(text: &str, wide: bool) -> Result<Option<Typed>, String> {
        let text = text.trim().replace('−', "-");
        if text.is_empty() {
            return Ok(None);
        }
        let (text, set) = text.strip_prefix('=').map_or((text.as_str(), false), |rest| (rest.trim(), true));
        let value = parse_number(text).map_err(|_| "A number such as 60, +20 or −20".to_owned())?;
        let relative = !set && text.starts_with(['+', '-']);
        let (least, most) = if wide { (0.0, *WIDTH_RANGE.end()) } else { (-SIDE_MOST, SIDE_MOST) };
        if !value.is_finite() || value.abs() > most || (!relative && value < least) {
            return Err(format!("Between {least} and {most}"));
        }
        Ok(Some(Typed { value, relative }))
    }
}

impl Transform {
    /// The commands for what is typed; none while the fields are empty.
    fn wish(&self, cx: &Cx<'_>) -> Result<Wish, String> {
        let (names, masters) = (letters(cx), masters(cx, self.every_master));
        let common = json!({ "glyphs": names, "layers": masters, "keepLinked": true, "keepComposites": true });
        let step = |own: &[(&str, Value)]| {
            let mut params = common.clone();
            if let Some(params) = params.as_object_mut() {
                params.extend(own.iter().map(|(name, value)| ((*name).to_owned(), value.clone())));
            }
            (COMMAND, params)
        };
        let mut steps = Vec::new();
        if self.wide {
            if let Some(typed) = Typed::read(&self.width, true)? {
                self.widths_fit(cx, &names, &masters, typed)?;
                let side = SIDES.get(self.side).map_or("both", |(.., side)| *side);
                steps.push(step(&[("width", json!(typed.value)), ("relative", json!(typed.relative)), ("difference", json!(side))]));
            }
        } else {
            match (Typed::read(&self.left, false)?, Typed::read(&self.right, false)?) {
                (Some(left), Some(right)) if left.relative == right.relative => {
                    steps.push(step(&[("lsb", json!(left.value)), ("rsb", json!(right.value)), ("relative", json!(left.relative))]));
                }
                (left, right) => {
                    for (name, typed) in [("lsb", left), ("rsb", right)] {
                        if let Some(typed) = typed {
                            steps.push(step(&[(name, json!(typed.value)), ("relative", json!(typed.relative))]));
                        }
                    }
                }
            }
        }
        Ok(Wish { name: "Transform Metrics", steps, masters })
    }

    /// Says which letter would get a width it can't have.
    fn widths_fit(&self, cx: &Cx<'_>, names: &[String], masters: &[String], typed: Typed) -> Result<(), String> {
        let Some(font) = cx.font().filter(|_| typed.relative) else { return Ok(()) };
        let layers = |name: &String| font.glyph(name).into_iter().flat_map(|glyph| masters.iter().filter_map(|master| glyph.layer(master)));
        // The command leaves combining marks as they are, unless only such are selected.
        let some_width = names.iter().flat_map(layers).any(|layer| layer.width != 0.0);
        for glyph in names.iter().filter_map(|name| font.glyph(name)).filter(|glyph| !glyph.info.locked) {
            for layer in layers(&glyph.name.to_string()).filter(|layer| layer.width != 0.0 || !some_width) {
                let width = layer.width + typed.value;
                if !WIDTH_RANGE.contains(&width) {
                    return Err(format!("The width of {} would be {}", glyph.name, trimmed(width, 1)));
                }
            }
        }
        Ok(())
    }

    /// What stands in an empty field: the number all letters have.
    fn gray(&self, cx: &Cx<'_>, field: Field) -> String {
        let Some(font) = cx.font() else { return String::new() };
        let masters = masters(cx, self.every_master);
        let mut numbers = letters(cx)
            .iter()
            .filter_map(|name| font.glyph(name))
            .flat_map(|glyph| masters.iter().filter_map(move |master| Some((glyph, glyph.layer(master)?))))
            .filter_map(|(glyph, layer)| glyph_metric(font, glyph, layer, field).ok().flatten())
            .map(|number| trimmed(number, 1))
            .collect::<Vec<_>>();
        numbers.dedup();
        match &*numbers {
            [one] => one.clone(),
            [] => String::new(),
            _ => SEVERAL.to_owned(),
        }
    }

    fn fields(&mut self, ui: &mut Ui, cx: &Cx<'_>) {
        let grays = if self.wide { [String::new(), self.gray(cx, Field::Width)] } else { [self.gray(cx, Field::Left), self.gray(cx, Field::Right)] };
        let [first, second] = &grays;
        let cursor = Some(&self.cursor);
        if self.wide {
            typed(ui, "arrows-across", "Width", &mut self.width, second, cursor, true);
            form::row(ui, "Add at", |ui| {
                let names = SIDES.map(|(name, ..)| name);
                if let Some(side) = Tabs::new("Add at", &names, self.side).icons(&SIDES.map(|(_, icon, _)| icon)).show(ui) {
                    self.side = side;
                    ui.ctx().request_repaint();
                }
            });
        } else {
            typed(ui, "side-left", "Left", &mut self.left, first, cursor, false);
            typed(ui, "side-right", "Right", &mut self.right, second, None, false);
        }
    }
}

/// A row with a number, with a red ring and the reason while it can't be.
fn typed(ui: &mut Ui, icon: &str, name: &str, words: &mut String, gray: &str, cursor: Option<&Cursor>, wide: bool) {
    form::signed_row(ui, icon, name, |ui| {
        let problem = Typed::read(words, wide).err();
        ringed(ui, problem.is_some(), |ui| fields::typing(ui, name, words, gray, MOST, cursor, size::FIELD));
        if let Some(problem) = problem {
            warning(ui, &problem);
        }
    });
}

/// The selected letters between two H, as they stand in the master in view and as they will.
fn line(cx: &Cx<'_>, changes: Option<&Changes>) -> Vec<Letter> {
    let Some((font, master)) = cx.font().zip(cx.master()) else { return Vec::new() };
    let stand = |name: &str| font.glyph(name)?.layer(master).map(|layer| Stand { moved: 0.0, width: layer.width });
    let own = letters(cx).into_iter().take(LETTERS);
    let beside = stand("H").map(|_| "H".to_owned());
    let names = beside.clone().into_iter().chain(own).chain(beside);
    names
        .filter_map(|name| {
            let was = stand(&name)?;
            let then = changes.and_then(|changes| changes.stand(&name, master)).unwrap_or(was);
            Some(Letter { name, was, then })
        })
        .collect()
}

impl Part for Transform {
    fn room(&self) -> Room {
        Room::Size([400.0, 480.0])
    }

    fn show(&mut self, ui: &mut Ui, cx: &Cx<'_>) {
        form::row(ui, "Change", |ui| {
            if let Some(at) = Tabs::new("Change", &["Sidebearings", "Width"], usize::from(self.wide)).fitted().show(ui) {
                self.wide = at == 1;
                self.cursor = Cursor::default();
                ui.ctx().request_repaint();
            }
        });
        self.fields(ui, cx);
        let wish = self.wish(cx);
        let mut said = Vec::new();
        let mut seen = None;
        match &wish {
            // What can't be read is said beside its field.
            Err(problem) if Typed::read(&self.width, true).is_ok() && self.wide => said.push(problem.clone()),
            Err(_) => {}
            Ok(wish) if wish.steps.is_empty() => {}
            Ok(wish) => {
                seen = self.preview.work(ui, cx, wish);
                match seen.as_deref() {
                    Some(Ok(changes)) => said.clone_from(&changes.said),
                    Some(Err(problem)) => said.push(sentence(problem)),
                    None => {}
                }
            }
        }
        masters_row(ui, cx, &mut self.every_master, &said);
        ui.add_space(gap::S);
        let changes = seen.as_deref().and_then(|seen| seen.as_ref().ok());
        TextPreview::new(&line(cx, changes)).show(ui, Drawn::of(cx));
    }

    fn ready(&self, button: &str, cx: &Cx<'_>) -> bool {
        button != "Change" || self.wish(cx).is_ok_and(|wish| !wish.steps.is_empty() && self.preview.ready(cx, &wish))
    }

    fn press(&mut self, button: &str, cx: &Cx<'_>) -> bool {
        button != "Change" || self.wish(cx).is_ok_and(|wish| !wish.steps.is_empty() && self.preview.make(cx, wish))
    }
}
