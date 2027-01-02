//! The text under the rule: the person's own, typed there, set as a new tab sets it, with the features of a copy of the font.
//! Where a glyph is another one than without `calt`, the original stands pale behind it.

use std::collections::HashMap;

use egui::{Align2, Color32, Event, FontId, Key, Modifiers, Rect, Sense, Stroke, Ui, UiBuilder, pos2, vec2};
use glyphcraft_kit::controls::{fresh, icon_toggle, words_in};
use glyphcraft_kit::engine::Session;
use glyphcraft_kit::engine::prelude::SessionFeaturesExt as _;
use glyphcraft_kit::engine::preview_shapers::{PreviewPlace, full_shaper};
use glyphcraft_kit::state::Features;
use glyphcraft_kit::{Cx, Look, gap, icons, json, plain, size, t, told_as};
use glyphcraft_textlayout::{Direction, Item, Options, Shaping, Text, layout, parse, tag};
use glyphcraft_widgets::Beside;
use glyphcraft_widgets::fields::Num;

use crate::change::FEATURE;
use crate::draw::Pen;
use crate::model::{END, Member, Rule, character};

pub const HIGH: f32 = 92.0;
/// The smallest and the largest size of the letters, in points.
const SIZES: std::ops::RangeInclusive<f64> = 8.0..=300.0;
pub const FOOT: f32 = 34.0;
/// The most letters the text holds.
const MOST: usize = 300;
/// The most changes of a rule that the text shows by itself.
const SHOWN: usize = 3;

/// One glyph of the line: the letter of the text it is of and where it stands, in font units.
type Placed = (usize, String, [f64; 2]);

#[derive(Default)]
pub struct Set {
    now: Vec<Placed>,
    original: Vec<Placed>,
    /// Where each letter of the text begins and ends.
    places: Vec<(f64, f64)>,
    from: f64,
    to: f64,
}

pub struct Words {
    /// What the person typed; the text shows the chosen rule until then.
    typed: Option<String>,
    /// In characters.
    caret: usize,
    behind: bool,
    /// The keys type into the text. It is not egui's focus: the shell takes that from all but its fields.
    focused: bool,
    points: f64,
    set: Beside<Set>,
}

impl Default for Words {
    fn default() -> Words {
        Words { typed: None, caret: 0, behind: true, focused: false, points: 44.0, set: Beside::default() }
    }
}

/// A glyph as it is typed: its character, or `/name `. An initial or medial form is typed as its letter, joined so that it
/// takes the form.
fn written(pen: Pen<'_>, name: &str) -> String {
    let joined = if name.ends_with(".init") {
        2
    } else if name.ends_with(".medi") {
        3
    } else {
        0
    };
    if let Some(c) = character(&pen.doc.font, name).filter(|_| joined > 0) {
        return std::iter::repeat_n(c, joined).collect();
    }
    let code = pen.doc.font.glyph(name).and_then(|glyph| glyph.unicodes.first().copied()).and_then(char::from_u32);
    match code {
        Some('/') => "//".to_owned(),
        Some(c) if !c.is_control() => c.to_string(),
        _ => format!("/{name} "),
    }
}

/// The letter that stands for one side of a rule.
fn beside(pen: Pen<'_>, members: &[Member]) -> String {
    let Some(member) = members.iter().find(|m| !m.glyphs.is_empty()) else { return String::new() };
    let wanted = match member.group.as_str() {
        "Uppercase" => Some('H'),
        "Lowercase" => Some('n'),
        "Figures" => Some('1'),
        _ => None,
    };
    let found = wanted.and_then(|c| pen.doc.font.glyphs.iter().find(|g| g.unicodes.first() == Some(&u32::from(c))));
    match found {
        Some(glyph) => written(pen, &glyph.name),
        None => member.glyphs.first().map(|name| written(pen, name)).unwrap_or_default(),
    }
}

/// A text that shows the rule.
fn sample(pen: Pen<'_>, rule: &Rule) -> String {
    if !rule.fits {
        return rule.places.iter().flatten().filter_map(|place| place.first()).map(|name| written(pen, name)).collect();
    }
    let side = |shown: bool, members: &[Member]| if shown { beside(pen, members) } else { String::new() };
    let (mut left, right) = (side(rule.form.has_before(), &rule.before), side(rule.form.has_after(), &rule.after));
    if left.is_empty() && right.is_empty() && rule.after.iter().any(|m| m.text == END) {
        left = "o".to_owned();
    }
    let words: Vec<String> = rule.changes.iter().take(SHOWN).map(|(from, _)| format!("{left}{}{right}", written(pen, from))).collect();
    words.join(" ")
}

/// The line as the features of the session's font set it, with `calt`.
fn shaped(session: &mut Session, master: &str, items: &[Item], rtl: bool) -> Result<Set, String> {
    session.execute("font.features.compile", &json!({})).map_err(|e| plain(&e))?;
    let state = session.feature_state();
    let shaper = match state.as_ref().and_then(|state| state.preview.as_ref()) {
        // With the places of accents, which a compile of the substitutions alone leaves out.
        Some(_) => Some(full_shaper(session, &PreviewPlace::Master(master.to_owned())).map_err(|e| plain(&e))??),
        None => {
            let wrong = state.as_ref().and_then(|state| state.diagnostics.iter().find(|found| found.diagnostic.is_error()));
            if let Some(wrong) = wrong {
                return Err(format!("The feature code has an error: {}", wrong.diagnostic.message));
            }
            None
        }
    };
    let mut active: Vec<_> = Features::default().on.iter().filter_map(|on| tag(on)).collect();
    if let Some(own) = tag(FEATURE).filter(|own| !active.contains(own)) {
        active.push(own);
    }
    let mut text = Text::new();
    text.insert(0, items.to_vec()).map_err(|e| e.to_string())?;
    let options = Options {
        direction: if rtl { Direction::Rtl } else { Direction::Ltr },
        bidi: true,
        cursive: true,
        single_line: true,
        shaping: shaper.as_ref().map(|shaper| Shaping { shaper: shaper.as_ref(), active: &active, localized: None }),
        ..Options::default()
    };
    let font = session.font().map_err(|e| plain(&e))?;
    let laid = layout(font, master, &text, &options).map_err(|e| e.to_string())?;
    let mut set = Set { from: f64::INFINITY, to: f64::NEG_INFINITY, ..Set::default() };
    for (at, placed) in laid.placed.iter().enumerate() {
        set.from = set.from.min(placed.x);
        set.to = set.to.max(placed.x + placed.advance);
        set.places.push((placed.x, placed.x + placed.advance));
        set.now.extend(placed.glyph.iter().map(|glyph| (at, glyph.to_string(), [placed.x, placed.y])));
        set.now.extend(placed.extra.iter().map(|(glyph, x, y)| (at, glyph.to_string(), [*x, *y])));
    }
    if set.from > set.to {
        (set.from, set.to) = (0.0, 0.0);
    }
    Ok(set)
}

/// The line with the rules and as it is without `calt`.
fn both(session: &mut Session, master: &str, typed: &str, rtl: bool) -> Result<Set, String> {
    let items = parse(session.font().map_err(|e| plain(&e))?, typed, MOST * 4).map_err(|e| e.to_string())?;
    let mut set = shaped(session, master, &items, rtl)?;
    let features = &session.font().map_err(|e| plain(&e))?.features.features;
    let own = features.iter().enumerate().filter(|(_, snippet)| snippet.name == FEATURE);
    let own: Vec<usize> = own.map(|(index, _)| index).collect();
    for index in own {
        let entries = json!({"entries": [{"kind": "feature", "name": FEATURE, "index": index}], "disabled": true});
        session.execute("font.features.setDisabled", &entries).map_err(|e| plain(&e))?;
    }
    set.original = shaped(session, master, &items, rtl)?.now;
    Ok(set)
}

fn byte_of(text: &str, at: usize) -> usize {
    text.char_indices().nth(at).map_or(text.len(), |(byte, _)| byte)
}

impl Words {
    /// The text in `rect` and its buttons in `foot`.
    pub fn show(&mut self, ui: &mut Ui, cx: &Cx<'_>, rect: Rect, foot: Rect, rule: Option<&Rule>, pen: Pen<'_>) {
        let look = Look::of(ui);
        ui.painter().rect_filled(rect, 0.0, look.paper);
        self.foot(ui, foot);
        let mut words = self.typed.clone().unwrap_or_else(|| rule.map(|rule| sample(pen, rule)).unwrap_or_default());
        let rtl = rule.is_some_and(|rule| rule.is_rtl(&pen.doc.font));
        let id = ui.scope_id().with("words");
        let response = ui.interact(rect, id, Sense::click());
        response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::TextInput, true, t("Text")));
        if response.clicked() {
            self.focused = true;
        }
        let pressed_away = ui.input(|input| input.pointer.any_pressed() && input.pointer.interact_pos().is_some_and(|at| !rect.contains(at)));
        if pressed_away || ui.memory(|memory| memory.focused().is_some_and(|other| other != id)) {
            self.focused = false;
        }
        let focused = self.focused;
        glyphcraft_kit::part::take_all_keys(focused && ui.input(|input| input.focused));
        let mut length = words.chars().count();
        self.caret = self.caret.min(length);
        if focused && fresh(ui) {
            length = self.keys(ui, &mut words, rtl);
        }

        let about = format!("{rtl} {} {words}", pen.master);
        let (master, typed) = (pen.master.to_owned(), words.clone());
        let found = self.set.get(ui, cx, &about, move |session| both(session, &master, &typed, rtl)).or_else(|| self.set.last(cx));
        let room = rect.shrink2(vec2(gap::l() + gap::xs(), 0.0));
        let set = match found.as_deref() {
            Some(Ok(set)) => set,
            Some(Err(problem)) => {
                words_in(ui, room, told_as(problem), FontId::proportional(size::WORDS), look.quiet, Align2::LEFT_CENTER);
                return;
            }
            None => return,
        };
        let upm = f64::from(pen.doc.font.units_per_em.max(1));
        let wide = (set.to - set.from).max(0.0);
        let scale = (self.points / upm).min(f64::from(room.width()) / wide.max(1.0)) as f32;
        let start = if rtl { room.right() - wide as f32 * scale } else { room.left() };
        let x = |at: f64| start + (at - set.from) as f32 * scale;
        let line = rect.center().y + scale * upm as f32 * 0.3;
        let painter = ui.painter().with_clip_rect(rect);
        let draw = |glyph: &str, [along, up]: [f64; 2], color: Color32| {
            let at = pos2(x(along), line - up as f32 * scale);
            pen.cx.letters.paint(&painter, pen.doc, glyph, pen.master, at, scale, color);
        };
        if self.behind {
            let mut originals: HashMap<usize, Vec<&str>> = HashMap::new();
            for (item, glyph, _) in &set.original {
                originals.entry(*item).or_default().push(glyph);
            }
            for (item, glyph, at) in &set.now {
                if let Some(before) = originals.get(item).filter(|before| !before.contains(&glyph.as_str())) {
                    for name in before {
                        draw(name, *at, look.pale);
                    }
                }
            }
        }
        for (_, glyph, at) in &set.now {
            draw(glyph, *at, look.ink);
        }

        // The place in the line before each of its letters, and behind the last.
        let items_before = |chars: usize| {
            let head = words.get(..byte_of(&words, chars)).unwrap_or(&words);
            parse(&pen.doc.font, head, MOST * 4).map_or(0, |items| items.len())
        };
        let edge = |item: usize| match set.places.get(item) {
            Some((left, right)) => x(if rtl { *right } else { *left }),
            None => set.places.last().map_or(start, |(left, right)| x(if rtl { *left } else { *right })),
        };
        if let Some(at) = response.clicked().then(|| response.interact_pointer_pos()).flatten() {
            let nearest = (0..=length).map(|chars| (chars, (edge(items_before(chars)) - at.x).abs()));
            self.caret = nearest.min_by(|a, b| a.1.total_cmp(&b.1)).map_or(length, |(chars, _)| chars);
        }
        if focused {
            let caret = edge(items_before(self.caret));
            let high = scale * upm as f32;
            ui.painter().with_clip_rect(rect).vline(caret, line - high * 0.8..=line + high * 0.25, Stroke::new(1.0, look.hold));
        }
    }

    /// What was typed since the last frame. Gives the length of the text.
    fn keys(&mut self, ui: &Ui, words: &mut String, rtl: bool) -> usize {
        let mut added = String::new();
        ui.input(|input| {
            for event in &input.events {
                if let Event::Text(text) | Event::Paste(text) = event {
                    added.extend(text.chars().filter(|c| !c.is_control()));
                }
            }
        });
        let pressed = |key| ui.input_mut(|input| input.consume_key(Modifiers::NONE, key));
        let (left, right, home, end) = (pressed(Key::ArrowLeft), pressed(Key::ArrowRight), pressed(Key::Home), pressed(Key::End));
        let (back, forward) = (pressed(Key::Backspace), pressed(Key::Delete));
        let mut changed = false;
        let mut length = words.chars().count();
        if !added.is_empty() && length < MOST {
            let added: String = added.chars().take(MOST - length).collect();
            words.insert_str(byte_of(words, self.caret), &added);
            self.caret += added.chars().count();
            changed = true;
        }
        if back && self.caret > 0 {
            self.caret -= 1;
            let at = byte_of(words, self.caret);
            if at < words.len() {
                words.remove(at);
                changed = true;
            }
        }
        if forward {
            let at = byte_of(words, self.caret);
            if at < words.len() {
                words.remove(at);
                changed = true;
            }
        }
        length = words.chars().count();
        let (back_a_letter, on) = if rtl { (right, left) } else { (left, right) };
        if back_a_letter {
            self.caret = self.caret.saturating_sub(1);
        }
        if on {
            self.caret = (self.caret + 1).min(length);
        }
        if home {
            self.caret = 0;
        }
        if end {
            self.caret = length;
        }
        if changed {
            self.typed = Some(words.clone());
        }
        length
    }

    fn foot(&mut self, ui: &mut Ui, rect: Rect) {
        let look = Look::of(ui);
        ui.painter().rect_filled(rect, 0.0, look.pane);
        ui.painter().hline(rect.x_range(), rect.top() + 0.5, look.rule());
        let inner = rect.shrink2(vec2(gap::m(), (rect.height() - size::control()) / 2.0));
        ui.scope_builder(UiBuilder::new().max_rect(inner), |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = gap::m();
                if icon_toggle(ui, "letter-behind", "Show Original", self.behind) && fresh(ui) {
                    self.behind = !self.behind;
                }
                let (sign, _) = ui.allocate_exact_size(vec2(size::ICON, size::control()), Sense::hover());
                icons::paint(ui.painter(), sign.center(), "font-size", size::ICON, look.icon);
                ui.spacing_mut().item_spacing.x = gap::xs();
                if let Some(points) = Num::new("Size", self.points).held(sign).between(*SIZES.start(), *SIZES.end()).show(ui, 72.0) {
                    self.points = points.clamp(*SIZES.start(), *SIZES.end());
                }
            });
        });
    }
}
