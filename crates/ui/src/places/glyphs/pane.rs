//! The right pane of Glyphs: the letter large, what it is, its room, what it is built from and where it is used. For
//! several letters what one can do with all of them, for one the font lacks how to get it.

use std::rc::Rc;
use std::sync::Arc;

use craft::ui::contract::{Entry as Choice, Trigger};
use craft::ui::menu::Menu;
use craft::ui::runtime::commands::CommandRef;
use craft::ui::runtime::env::Env;
use egui::{Align, Align2, Id, Layout, Rect, Ui, pos2, vec2};
use glyphcraft_model::Font;
use serde_json::{Value, json};

use super::data::{Set, Shown, Wish};
use super::menu::{Like, parts_of, users_of};
use super::{Glyphs, GlyphsWords, fill, strings};
use crate::places::kit::{self, Chip, number, press, say};
use crate::places::shared::letters::{LetterWords, mark_of};
use crate::places::shared::line::Side;
use crate::places::shared::mine;
use crate::places::space::links::{self, Entered, Links};
use crate::places::tokens::{Look, bold, font, gap, size};
use crate::places::{PlaceCx, inset};

/// The height of the paper with the large letter, the letter on it, and where its baseline lies.
const PAPER: f32 = 236.0;
const LARGE: f32 = 190.0;
const BASE: f32 = 171.0;
/// Most letters shown in a section, and of a choice of several.
const CHIPS: usize = 14;
const CHOSEN: usize = 60;
/// Where the values of About begin.
const VALUES: f32 = 76.0;
/// Most codes one letter is given by typing.
const MAX_CODES: usize = 16;

/// What one can type over in the row with the name.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum What {
    Name,
    Code,
}

#[derive(Clone)]
struct Edit {
    what: What,
    glyph: Arc<str>,
    /// The field does not have the keyboard yet.
    fresh: bool,
}

/// What the pane shows of a letter that takes a look at the whole font.
struct About {
    kind: Option<KindOf>,
    script: String,
    parts: Vec<Arc<str>>,
    users: Vec<Arc<str>>,
}

/// The state of the pane.
#[derive(Default)]
pub struct Pane {
    edit: Option<Edit>,
    /// The field being typed in and the letters it was begun for: a press on another letter ends it, and what was typed
    /// still goes to these.
    typing: Option<(Id, Vec<Arc<str>>)>,
    about: Option<(Arc<Font>, Arc<str>, Rc<About>)>,
}

impl Pane {
    /// Opens the field over the name of the first of `names`.
    pub fn rename(&mut self, names: &[Arc<str>]) {
        self.edit = names.first().map(|n| Edit { what: What::Name, glyph: Arc::clone(n), fresh: true });
    }

    /// A field that shows `text`, called by the first of `label` and empty by the second. Gives what was entered, and
    /// for which letters.
    fn field(&mut self, ui: &mut Ui, rect: Rect, id: Id, label: (&str, &str), text: &str, now: &[Arc<str>]) -> Option<(String, Vec<Arc<str>>)> {
        let typed = kit::typed(ui, rect, id, label.0, text, label.1, false);
        let mine = self.typing.as_ref().is_some_and(|(at, _)| *at == id);
        if let Some(text) = typed.entered {
            let begun = self.typing.take_if(|_| mine).map(|(_, names)| names);
            return Some((text, begun.unwrap_or_else(|| now.to_vec())));
        }
        if typed.has_focus && !mine {
            self.typing = Some((id, now.to_vec()));
        } else if !typed.has_focus && mine {
            self.typing = None;
        }
        None
    }
}

/// What a letter is, as one says it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum KindOf {
    Capital,
    Small,
    Letter,
    Figure,
    Punctuation,
    Symbol,
    Mark,
    Other,
    /// What the glyph data says.
    ByName,
}

impl KindOf {
    const ALL: [KindOf; 9] = [
        KindOf::Capital,
        KindOf::Small,
        KindOf::Letter,
        KindOf::Figure,
        KindOf::Punctuation,
        KindOf::Symbol,
        KindOf::Mark,
        KindOf::Other,
        KindOf::ByName,
    ];

    fn read(category: Option<&str>, case: Option<&str>) -> KindOf {
        match (category, case) {
            (Some("Letter"), Some("upper")) => KindOf::Capital,
            (Some("Letter"), Some("lower")) => KindOf::Small,
            (Some("Letter"), _) => KindOf::Letter,
            (Some("Number"), _) => KindOf::Figure,
            (Some("Punctuation"), _) => KindOf::Punctuation,
            (Some("Symbol"), _) => KindOf::Symbol,
            (Some("Mark"), _) => KindOf::Mark,
            _ => KindOf::Other,
        }
    }

    /// The category and the case it is kept as.
    fn kept(self) -> (Value, Value) {
        let (category, case) = match self {
            KindOf::Capital => ("Letter", Some("upper")),
            KindOf::Small => ("Letter", Some("lower")),
            KindOf::Letter => ("Letter", Some("noCase")),
            KindOf::Figure => ("Number", None),
            KindOf::Punctuation => ("Punctuation", None),
            KindOf::Symbol => ("Symbol", None),
            KindOf::Mark => ("Mark", None),
            KindOf::Other => ("Other", None),
            KindOf::ByName => return (Value::Null, Value::Null),
        };
        (json!(category), json!(case))
    }

    fn words(self, words: &GlyphsWords) -> &str {
        match self {
            KindOf::Capital => words.capital.as_str(),
            KindOf::Small => words.small.as_str(),
            KindOf::Letter => words.letter.as_str(),
            KindOf::Figure => words.figure.as_str(),
            KindOf::Punctuation => words.punctuation.as_str(),
            KindOf::Symbol => words.symbol.as_str(),
            KindOf::Mark => words.accent.as_str(),
            KindOf::Other => words.other.as_str(),
            KindOf::ByName => words.by_code.as_str(),
        }
    }
}

/// The codes in `text`: `00C4`, `U+00C4` or the letter itself, several with spaces or commas between them. No text is no
/// code; `None` for anything else.
fn codes_of(text: &str) -> Option<Vec<u32>> {
    let mut out = Vec::new();
    for word in text.split([' ', ',']).filter(|w| !w.is_empty()) {
        let mut chars = word.chars();
        let code = if let (Some(c), None) = (chars.next(), chars.next()) {
            u32::from(c)
        } else {
            let hex = word.strip_prefix("U+").or_else(|| word.strip_prefix("u+")).unwrap_or(word);
            let hex = Some(hex).filter(|h| (4..=6).contains(&h.len()) && h.chars().all(|c| c.is_ascii_hexdigit()))?;
            u32::from_str_radix(hex, 16).ok().filter(|c| char::from_u32(*c).is_some())?
        };
        if !out.contains(&code) {
            out.push(code);
        }
    }
    (out.len() <= MAX_CODES).then_some(out)
}

fn step(command: &str, params: Value) -> Value {
    json!({ "command": command, "params": params })
}

fn batch(label: &str, steps: &[Value]) -> CommandRef {
    CommandRef::with_params("command.batch", json!({ "label": label, "steps": steps }))
}

fn steps_of(command: &CommandRef) -> Vec<Value> {
    command.params.get("steps").and_then(Value::as_array).cloned().unwrap_or_default()
}

/// A wide button with the gap above it.
fn wide(ui: &mut Ui, words: &str) -> bool {
    ui.add_space(gap::S);
    kit::button(ui, words, true, true).clicked()
}

/// A row with a quiet title; returns the room for its value.
fn row(ui: &mut Ui, title: &str) -> Rect {
    let rect = ui.allocate_space(vec2(ui.available_width(), size::control())).1;
    say(ui, rect.left_center(), Align2::LEFT_CENTER, title, font(size::SMALL), Look::of(ui).quiet);
    Rect::from_min_max(pos2(rect.left() + VALUES, rect.top()), rect.max)
}

fn paper(ui: &mut Ui) -> Rect {
    let look = Look::of(ui);
    let rect = ui.allocate_space(vec2(ui.available_width(), PAPER)).1;
    ui.painter().rect_filled(rect, 0.0, look.paper);
    ui.painter().hline(rect.x_range(), rect.bottom() - 0.5, look.rule());
    rect
}

/// The dots at the right end of `rect`; returns the mark that was pressed. `now` is `None` where letters differ.
fn dots(ui: &mut Ui, rect: Rect, now: Option<Option<usize>>) -> Option<Option<usize>> {
    let look = Look::of(ui);
    let words = Env::of(ui).words::<LetterWords>();
    let mut set = None;
    kit::part(ui, rect, "marks", Layout::left_to_right(Align::Center), |ui| {
        if kit::dot(ui, words.no_mark.as_str(), None, now == Some(None)) {
            set = Some(None);
        }
        for (i, colour) in look.marks.iter().enumerate() {
            if kit::dot(ui, words.mark(i), Some(*colour), now == Some(Some(i))) {
                set = Some(Some(i));
            }
        }
    });
    set
}

/// A row for a name, and the room of the dots at its end.
fn name_room(ui: &mut Ui) -> (Rect, Rect) {
    let rect = ui.allocate_space(vec2(ui.available_width(), size::control())).1;
    let at = rect.right() - 80.0;
    (Rect::from_min_max(rect.min, pos2(at - gap::XS, rect.bottom())), Rect::from_min_max(pos2(at, rect.top()), rect.max))
}

/// Words one can press to type over them; returns where they end and whether they were pressed.
fn typed_over(ui: &Ui, x: f32, room: Rect, id: Id, name: &str, words: &str, title: bool) -> (f32, bool) {
    let look = Look::of(ui);
    let (face, colour) = if title { (bold(size::TITLE), look.text) } else { (font(size::SMALL), look.quiet) };
    let galley = kit::text::lay_in(ui.painter(), words, face, colour, room.right() - x);
    let rect = Rect::from_min_size(pos2(x - gap::XS, room.top() + 2.0), vec2(galley.size().x + gap::S, room.height() - 4.0));
    let response = press(ui, rect, id, &format!("{name} {words}"), true);
    if response.hovered() {
        ui.painter().rect_filled(rect, look.radius_chip, look.hover);
    }
    ui.painter().galley(Align2::LEFT_CENTER.anchor_size(pos2(x, room.center().y), galley.size()).min, galley, colour);
    (rect.right(), response.on_hover_text(name).clicked())
}

impl Glyphs {
    pub(super) fn about(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>) {
        let words = Env::of(ui).words::<GlyphsWords>();
        let real = self.real(cx);
        let absent = self.absent(cx);
        if real.len() + absent.len() > 1 {
            self.several(ui, cx, &real, &absent, &words);
        } else if let Some(name) = real.first() {
            self.one(ui, cx, name, &words);
        } else if let Some(wish) = absent.first() {
            self.lacking(ui, cx, wish, &words);
        }
    }

    // ── One letter ──

    fn one(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>, name: &Arc<str>, words: &GlyphsWords) {
        let look = Look::of(ui);
        let rect = paper(ui);
        let drawn = cx.view.get(name);
        let scale = LARGE / (cx.view.em() as f32 * 1.14);
        // A wide letter is drawn smaller, so that it fits.
        let fits = (rect.width() - 2.0 * gap::L) / (drawn.width as f32 * scale).max(1.0);
        let scale = scale * fits.min(1.0);
        if drawn.bounds.is_some() {
            let at = pos2(rect.center().x - drawn.width as f32 * scale / 2.0, rect.top() + BASE);
            cx.ink.letter(&ui.painter().with_clip_rect(ui.clip_rect().intersect(rect)), &drawn, at, scale, look.ink);
        } else {
            let code = cx.view.doc.font.glyph(name).and_then(|g| g.unicodes.first().copied());
            let sign = super::data::sign(code).unwrap_or_default();
            say(ui, rect.center(), Align2::CENTER_CENTER, &sign, font(LARGE * 0.6), look.pale);
        }
        ui.add_space(gap::M);
        self.name_row(ui, cx, name, words);
        ui.add_space(gap::S);
        self.room(ui, cx, name, words);
        let about = self.known_of(name, cx);
        self.facts(ui, cx, name, &about, words);
        self.kin(ui, cx, name, &about, words);
    }

    fn known_of(&mut self, name: &Arc<str>, cx: &mut PlaceCx<'_>) -> Rc<About> {
        let font = Arc::clone(&cx.view.doc.font);
        if let Some((seen, of, about)) = &self.pane.about
            && Arc::ptr_eq(seen, &font)
            && of == name
        {
            return Rc::clone(about);
        }
        let glyph = font.glyph(name);
        let props = cx.old_window().session.effective_props().ok();
        let props = glyph.and_then(|g| props.as_ref().and_then(|p| p.get(g)));
        let script = props.and_then(|p| p.script.value.clone()).unwrap_or_default();
        let mut letters = script.chars();
        let script = letters.next().map(|c| c.to_uppercase().chain(letters).collect()).unwrap_or_default();
        let parts = glyph.map(|g| parts_of(g)).unwrap_or_default();
        let about = Rc::new(About {
            kind: props.map(|p| KindOf::read(p.category.value.as_deref(), p.case.value.as_deref())),
            script,
            parts: parts.into_iter().filter(|p| font.glyph(p).is_some()).map(Arc::from).collect(),
            users: users_of(&font, &[&**name]),
        });
        self.pane.about = Some((Arc::clone(&font), Arc::clone(name), Rc::clone(&about)));
        about
    }

    /// The name, the code and the marks. A press on the name or the code types over it.
    fn name_row(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>, shown: &Arc<str>, words: &GlyphsWords) {
        let edit = self.pane.edit.clone();
        // What is typed belongs to the letter it was begun for, even when another one is chosen meanwhile.
        let name = edit.as_ref().map_or_else(|| Arc::clone(shown), |e| Arc::clone(&e.glyph));
        let font_now = Arc::clone(&cx.view.doc.font);
        let codes = font_now.glyph(&name).map(|g| g.unicodes.clone()).unwrap_or_default();
        let now = font_now.glyph(shown).and_then(|g| mark_of(g.info.color.as_ref()));
        let mut set = None;
        inset(ui, gap::L, |ui| {
            let (room, marks) = name_room(ui);
            if let Some(Edit { what, fresh, .. }) = edit {
                let text = match what {
                    What::Name => name.to_string(),
                    What::Code => codes.iter().map(|c| format!("{c:04X}")).collect::<Vec<_>>().join(" "),
                };
                let label = if what == What::Name { words.name.as_str() } else { words.code.as_str() };
                let typed = kit::typed(ui, room, cx.slot.with(("edit", what)), label, &text, label, fresh);
                if typed.has_focus {
                    if let Some(edit) = &mut self.pane.edit {
                        edit.fresh = false;
                    }
                } else if !fresh {
                    self.pane.edit = None;
                }
                if let Some(text) = typed.entered {
                    self.pane.edit = None;
                    match what {
                        What::Name if text.trim().is_empty() => {}
                        What::Name => cx.ask("renamed", "glyph.rename", json!({ "glyph": &*name, "newName": text.trim() })),
                        What::Code => Self::recode(&name, &text, cx, words),
                    }
                }
            } else {
                let code = match codes.as_slice() {
                    [] => words.no_code.as_str().to_string(),
                    [one] => format!("U+{one:04X}"),
                    [first, more @ ..] => format!("U+{first:04X} +{}", more.len()),
                };
                let short = Rect::from_min_max(room.min, pos2(room.right() - 64.0, room.bottom()));
                let id = |what: What| cx.slot.with(("type over", what));
                let (end, rename) = typed_over(ui, room.left(), short, id(What::Name), words.name.as_str(), &name, true);
                let (_, recode) = typed_over(ui, end + gap::S, room, id(What::Code), words.code.as_str(), &code, false);
                if rename || recode {
                    let what = if rename { What::Name } else { What::Code };
                    self.pane.edit = Some(Edit { what, glyph: Arc::clone(&name), fresh: true });
                    ui.ctx().request_repaint();
                }
            }
            set = dots(ui, marks, Some(now));
        });
        if let Some(mark) = set {
            self.set_mark(mark, cx);
        }
    }

    /// Gives `name` the codes in `text`. A letter that had one of them loses it, in the same step.
    fn recode(name: &Arc<str>, text: &str, cx: &mut PlaceCx<'_>, words: &GlyphsWords) {
        let Some(codes) = codes_of(text) else {
            cx.say(words.bad_code.as_str());
            return;
        };
        let doc = Rc::clone(&cx.view.doc);
        let mut steps = Vec::new();
        let mut lost = Vec::new();
        for glyph in doc.font.glyphs.iter().filter(|g| *g.name != **name && g.unicodes.iter().any(|c| codes.contains(c))) {
            let left: Vec<u32> = glyph.unicodes.iter().copied().filter(|c| !codes.contains(c)).collect();
            steps.push(step("glyph.setUnicodes", json!({ "glyphs": [glyph.name], "unicodes": left })));
            lost.push(glyph.name.clone());
        }
        steps.push(step("glyph.setUnicodes", json!({ "glyphs": [&**name], "unicodes": codes })));
        cx.edit(batch(words.code.as_str(), &steps));
        if !lost.is_empty() {
            cx.say(fill(words.code_taken.as_str(), "letter", &lost.join(", ")));
        }
    }

    /// The sides and the width, each a field.
    fn room(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>, name: &Arc<str>, words: &GlyphsWords) {
        let look = Look::of(ui);
        let drawn = cx.view.get(name);
        let values = [
            (words.left.as_str(), drawn.left(), Some(Side::Left)),
            (words.width.as_str(), drawn.width, None),
            (words.right.as_str(), drawn.right(), Some(Side::Right)),
        ];
        inset(ui, gap::L, |ui| {
            let rect = ui.allocate_space(vec2(ui.available_width(), 20.0 + size::control())).1;
            let column = (rect.width() - 2.0 * gap::S) / 3.0;
            for (i, (title, value, side)) in values.into_iter().enumerate() {
                let x = rect.left() + i as f32 * (column + gap::S);
                say(ui, pos2(x, rect.top() + 9.0), Align2::LEFT_CENTER, title, font(size::SMALL), look.quiet);
                let field = Rect::from_min_size(pos2(x, rect.top() + 20.0), vec2(column, size::control()));
                let now = [Arc::clone(name)];
                // Between two drawings the numbers have fractions nobody set.
                let text = number(value.round());
                let entered = self.pane.field(ui, field, cx.slot.with(("room", title)), (title, ""), &text, &now);
                if let Some((text, to)) = entered
                    && let Some(to) = to.first()
                {
                    match side {
                        Some(side) => Self::set_side(to, side, &text, cx, words),
                        None => Self::set_width(to, &text, cx, words),
                    }
                }
            }
        });
    }

    /// What was typed for a side: a number moves it and what follows it, `= n` lets it follow a letter.
    fn set_side(name: &Arc<str>, side: Side, text: &str, cx: &mut PlaceCx<'_>, words: &GlyphsWords) {
        let doc = Rc::clone(&cx.view.doc);
        let letter = |n: &str| {
            let one = n.chars().next().filter(|_| n.chars().count() == 1).and_then(|c| doc.letter(c)).cloned();
            one.or_else(|| doc.font.glyph(n).map(|g| g.name.as_str().into()))
        };
        let Some(weight) = cx.view.weight().cloned() else { return };
        let label = fill(words.space_of.as_str(), "letter", &doc.show(name));
        let all = Links::read(&doc.font);
        match links::read(text, side, letter) {
            None => cx.say(words.bad_number.as_str()),
            Some(Entered::Value(value)) => {
                let drawn = cx.view.get(name);
                let delta = value - if side == Side::Left { drawn.left() } else { drawn.right() };
                if all.of(name, side).is_none() {
                    if delta.abs() > 1e-6 {
                        cx.edit(links::shift(&doc.font, &all, &weight, name, side, delta, &label));
                    }
                    return;
                }
                // A number takes the side off what it followed.
                let now = |n: &str, master: &str, side: Side| {
                    let glyph = doc.font.glyph(n)?;
                    glyphcraft_spacing::glyph_metric(&doc.font, glyph, glyph.layer(master)?, links::field(side)).ok().flatten()
                };
                let mut steps = steps_of(&links::release(&doc.font, &[(Arc::clone(name), side)], now, &label));
                steps.extend(steps_of(&links::shift(&doc.font, &Links::default(), &weight, name, side, delta, &label)));
                cx.edit(batch(&label, &steps));
            }
            Some(Entered::Follow(to, extra)) => {
                let me = (Arc::clone(name), side);
                if to == me || all.following(name, side).contains(&to) {
                    cx.say(words.bad_number.as_str());
                } else {
                    cx.edit(links::follow(&doc.font, &all, &[(me, extra)], &to, &label));
                }
            }
        }
    }

    /// What was typed for the width: a number at the held weight, or `= n` at every weight.
    fn set_width(name: &Arc<str>, text: &str, cx: &mut PlaceCx<'_>, words: &GlyphsWords) {
        let doc = Rc::clone(&cx.view.doc);
        let (Some(weight), Some(glyph)) = (cx.view.weight().cloned(), doc.font.glyph(name)) else { return };
        let set = |master: &str, value: Value| step("spacing.setWidth", json!({ "glyphs": [&**name], "layer": master, "value": value }));
        let steps: Vec<Value> = match links::read(text, Side::Left, |_| None) {
            Some(Entered::Value(value)) => {
                // A weight between drawings moves each drawing it is made of by as much.
                let delta = value - cx.view.get(name).width;
                let wide = |master: &str| glyph.layer(master).map(|l| l.width + delta);
                weight.sources().filter_map(|m| wide(m).map(|w| set(m, json!(w.max(0.0))))).collect()
            }
            _ if text.trim().starts_with('=') => {
                let masters = doc.font.masters.iter().filter(|m| glyph.layer(&m.id).is_some());
                masters.map(|m| set(&m.id, json!(text.split_whitespace().collect::<String>()))).collect()
            }
            _ => {
                cx.say(words.bad_number.as_str());
                return;
            }
        };
        cx.edit(batch(&fill(words.space_of.as_str(), "letter", &doc.show(name)), &steps));
    }

    fn facts(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>, name: &Arc<str>, about: &About, words: &GlyphsWords) {
        let glyph = cx.view.doc.font.glyph(name).cloned();
        let Some(glyph) = glyph else { return };
        cx.section(ui, "about", words.about.as_str(), None, false, |ui, cx| {
            let kind = row(ui, words.kind.as_str());
            let choices: Vec<Choice<KindOf>> = KindOf::ALL.into_iter().map(|k| Choice::new(k, k.words(words).to_string())).collect();
            let now = about.kind.unwrap_or(KindOf::Other);
            let picked = kit::part(ui, kind.translate(vec2(-gap::S, 0.0)), "kind", Layout::left_to_right(Align::Center), |ui| {
                kit::pick(ui, words.kind.as_str(), &now, &choices, kind.width())
            });
            if let Some(kind) = picked {
                let (category, case) = kind.kept();
                let steps = [
                    step("glyph.setCategory", json!({ "glyphs": [&**name], "category": category })),
                    step("glyph.setCase", json!({ "glyphs": [&**name], "case": case })),
                ];
                cx.edit(batch(words.kind.as_str(), &steps));
            }
            if !about.script.is_empty() {
                let value = row(ui, words.script.as_str());
                kit::lay_line(ui, value.left_center(), &about.script, bold(size::TEXT), Look::of(ui).text, value.width());
            }
            if in_files(ui, words, glyph.export) {
                cx.run("glyph.setExport", json!({ "glyphs": [&**name], "export": !glyph.export }));
            }
            ui.add_space(gap::XS);
            let rect = ui.allocate_space(vec2(ui.available_width(), size::row(30.0))).1;
            let text = glyph.info.note.replace(['\n', '\r'], " ");
            let hint = words.note.as_str();
            let entered = self.pane.field(ui, rect, cx.slot.with("note"), (hint, hint), &text, &[Arc::clone(name)]);
            if let Some((text, to)) = entered {
                cx.run("glyph.setNote", json!({ "glyphs": strings(&to), "note": text.trim() }));
            }
        });
    }

    /// What the letter is built from, where it is used, and letters like it.
    fn kin(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>, name: &Arc<str>, about: &About, words: &GlyphsWords) {
        let mut go = None;
        let mut show = false;
        for (id, title, list) in [("parts", words.built_from.as_str(), &about.parts), ("users", words.used_in.as_str(), &about.users)] {
            if list.is_empty() {
                continue;
            }
            cx.section(ui, id, title, Some(list.len()), false, |ui, cx| {
                let chips: Vec<Chip> = list.iter().take(CHIPS).map(|n| Chip { name: Arc::clone(n), ..Chip::default() }).collect();
                go = go.take().or(kit::chips(ui, id, &cx.view, cx.ink, &chips, 32.0, |_| ()));
                if id == "users" && list.len() > 1 {
                    show = wide(ui, words.in_grid.as_str());
                }
            });
        }
        if let Some(to) = go {
            self.go_to(&to, cx);
        }
        if show {
            let title = fill(words.used_title.as_str(), "letter", &cx.view.doc.show(name));
            let names = std::iter::once(name).chain(&about.users).cloned().collect();
            self.show_set(Set::Shown(Rc::new(Shown { title, names })), ui);
        }
        let mut how = None;
        inset(ui, gap::L, |ui| {
            ui.add_space(gap::L);
            let response = kit::button(ui, words.like.as_str(), true, true);
            let choices: Vec<Choice<Like>> = Like::ALL.into_iter().map(|l| Choice::new(l, l.words(words).to_string())).collect();
            how = Menu::new(words.like.as_str().to_string()).opened_by(&response, Trigger::Click).pick(ui, &choices).picked;
        });
        if let Some(how) = how {
            self.show_like(name, how, ui, cx, words);
        }
    }

    // ── Several letters ──

    fn several(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>, real: &[Arc<str>], absent: &[Rc<Wish>], words: &GlyphsWords) {
        let look = Look::of(ui);
        let doc = Rc::clone(&cx.view.doc);
        let mark = |n: &Arc<str>| doc.font.glyph(n).and_then(|g| mark_of(g.info.color.as_ref()));
        let first = real.first().map(mark);
        let now = first.filter(|m| real.iter().all(|n| mark(n) == *m));
        let mut set = None;
        ui.add_space(gap::M);
        inset(ui, gap::L, |ui| {
            let (room, marks) = name_room(ui);
            let count = fill(words.letters.as_str(), "count", &(real.len() + absent.len()).to_string());
            say(ui, room.left_center(), Align2::LEFT_CENTER, &count, bold(size::TITLE), look.text);
            if !real.is_empty() {
                set = dots(ui, marks, now);
            }
        });
        if let Some(mark) = set {
            self.set_mark(mark, cx);
        }
        let mut go = None;
        inset(ui, gap::L, |ui| {
            ui.add_space(gap::S);
            let chips: Vec<Chip> = real.iter().take(CHOSEN).map(|n| Chip { name: Arc::clone(n), ..Chip::default() }).collect();
            go = kit::chips(ui, "chosen", &cx.view, cx.ink, &chips, 34.0, |ui| {
                if real.len() > CHOSEN {
                    let more = format!("+{}", real.len() - CHOSEN);
                    let rect = ui.allocate_space(vec2(40.0, 36.0)).1;
                    say(ui, rect.center(), Align2::CENTER_CENTER, &more, font(size::SMALL), look.quiet);
                }
            });
        });
        if let Some(to) = go {
            self.go_to(&to, cx);
        }
        let (made, drawn): (Vec<&Rc<Wish>>, Vec<&Rc<Wish>>) = absent.iter().partition(|w| w.made);
        let names = |list: &[&Rc<Wish>]| -> Vec<Arc<str>> { list.iter().map(|w| Arc::clone(&w.name)).collect() };
        inset(ui, gap::L, |ui| {
            if !made.is_empty() && wide(ui, &fill(words.make_all.as_str(), "count", &made.len().to_string())) {
                self.add_names(&names(&made), "made", cx);
            }
            if !drawn.is_empty() && wide(ui, &fill(words.add_empty.as_str(), "count", &drawn.len().to_string())) {
                self.add_names(&names(&drawn), "made", cx);
            }
            if real.is_empty() {
                return;
            }
            if wide(ui, words.open_line.as_str()) {
                self.open_chosen(cx);
            }
            if wide(ui, words.change_them.as_str()) {
                self.change(cx);
            }
            if wide(ui, words.make_set.as_str()) {
                self.make_set(cx);
            }
            if let Some(to) = mine::choice(ui, self.sets_in) {
                self.sets_in = to;
            }
            if wide(ui, words.replace_names.as_str()) {
                cx.fire(CommandRef::new("edit.findAndReplace"));
            }
            let exports = real.iter().any(|n| doc.font.glyph(n).is_some_and(|g| g.export));
            if wide(ui, if exports { words.leave_out.as_str() } else { words.take_in.as_str() }) {
                self.set_export(!exports, cx);
            }
            if wide(ui, words.take_out.as_str()) {
                cx.fire(CommandRef::new("glyph.removeGlyph"));
            }
        });
    }

    // ── A letter the font lacks ──

    fn lacking(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>, wish: &Rc<Wish>, words: &GlyphsWords) {
        let look = Look::of(ui);
        let rect = paper(ui);
        say(ui, rect.center(), Align2::CENTER_CENTER, &wish.sign(), font(LARGE * 0.6), look.pale);
        ui.add_space(gap::M);
        let mut go = None;
        inset(ui, gap::L, |ui| {
            let rect = ui.allocate_space(vec2(ui.available_width(), size::control())).1;
            let name = say(ui, rect.left_center(), Align2::LEFT_CENTER, &wish.name, bold(size::TITLE), look.text);
            let code = wish.code.map(|c| format!("U+{c:04X}")).unwrap_or_default();
            say(ui, pos2(name.right() + gap::M, rect.center().y), Align2::LEFT_CENTER, &code, font(size::SMALL), look.quiet);
            let rect = ui.allocate_space(vec2(ui.available_width(), size::control())).1;
            say(ui, rect.left_center(), Align2::LEFT_CENTER, words.absent.as_str(), font(size::TEXT), look.quiet);
            let there = wish.parts.iter().filter(|p| cx.view.doc.font.glyph(p).is_some());
            let chips: Vec<Chip> = there.take(CHIPS).map(|n| Chip { name: Arc::clone(n), ..Chip::default() }).collect();
            if !chips.is_empty() {
                go = kit::chips(ui, "made of", &cx.view, cx.ink, &chips, 34.0, |_| ());
            }
            let (does, tag) = if wish.made { (words.make.as_str(), "made") } else { (words.draw.as_str(), "draw") };
            if wide(ui, does) {
                self.add_names(&[Arc::clone(&wish.name)], tag, cx);
            }
        });
        if let Some(to) = go {
            self.go_to(&to, cx);
        }
    }
}

/// The switch that puts a letter into the finished files; its words stand in line with the rows above.
fn in_files(ui: &mut Ui, words: &GlyphsWords, on: bool) -> bool {
    let rect = ui.allocate_space(vec2(ui.available_width(), size::row(32.0))).1;
    let rect = rect.expand2(vec2(gap::S, 0.0));
    kit::part(ui, rect, "in files", Layout::top_down(Align::Min), |ui| kit::switch(ui, words.in_files.as_str(), on))
}

#[cfg(test)]
mod tests {
    use super::codes_of;

    #[test]
    fn a_code_is_hex_or_the_letter_itself() {
        for (text, codes) in [
            ("00C4", Some(vec![0xC4])),
            ("U+1E9E", Some(vec![0x1E9E])),
            ("Ä", Some(vec![0xC4])),
            ("0041, 0391 0041", Some(vec![0x41, 0x391])),
            ("", Some(vec![])),
            ("C4", None),
            ("D800", None),
            ("hello", None),
        ] {
            assert_eq!(codes_of(text), codes, "{text}");
        }
    }
}
