//! The right pane of Glyphs: the letter large, its room and groups, what it is, what it is built from and where it is
//! used. Several letters have the same fields, with a dash where they differ, and what one can do with all of them. For a
//! letter the font lacks it says how to get it.

use std::rc::Rc;
use std::sync::Arc;

use craft::ui::contract::{Entry as Choice, Trigger};
use craft::ui::menu::Menu;
use craft::ui::runtime::commands::CommandRef;
use craft::ui::runtime::env::Env;
use egui::{Align, Align2, Id, Layout, Rect, Ui, pos2, vec2};
use glyphcraft_model::Font;
use glyphcraft_spacing::Field;
use serde_json::{Value, json};

use super::data::{Set, Shown, Wish};
use super::fields::{self, Common, DIFFER, batch, step};
use super::menu::{Like, parts_of, users_of};
use super::{Glyphs, GlyphsWords, fill, strings};
use crate::places::kit::{self, Chip, number, press, say};
use crate::places::shared::letters::{LetterWords, mark_of};
use crate::places::shared::line::Side;
use crate::places::shared::mine;
use crate::places::shared::{cell, heading};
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
/// Which way letters are read, as the font keeps it.
pub const DIRECTIONS: [&str; 5] = ["LTR", "RTL", "BIDI", "VTR", "VTL"];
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
    parts: Vec<Arc<str>>,
    users: Vec<Arc<str>>,
}

/// What letters have in common, with the font and the letters it was read from.
type CommonFor = (Arc<Font>, Vec<Arc<str>>, Rc<Common>);

/// The room of letters, with the font, the letters and the weight it was read at.
type RoomFor = (Arc<Font>, Vec<Arc<str>>, usize, [Option<f64>; 3]);

/// The state of the pane.
#[derive(Default)]
pub struct Pane {
    edit: Option<Edit>,
    /// The field being typed in and the letters it was begun for: a press on another letter ends it, and what was typed
    /// still goes to these.
    typing: Option<(Id, Vec<Arc<str>>)>,
    about: Option<(Arc<Font>, Arc<str>, Rc<About>)>,
    /// What the chosen letters have in common.
    common: Option<CommonFor>,
    /// Their room at a drawn weight, which no later pass changes.
    room: Option<RoomFor>,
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
pub enum KindOf {
    Capital,
    Small,
    Letter,
    Figure,
    Punctuation,
    Symbol,
    Mark,
    Space,
    Other,
    /// What the glyph data says.
    ByName,
}

impl KindOf {
    pub const ALL: [KindOf; 10] = [
        KindOf::Capital,
        KindOf::Small,
        KindOf::Letter,
        KindOf::Figure,
        KindOf::Punctuation,
        KindOf::Symbol,
        KindOf::Mark,
        KindOf::Space,
        KindOf::Other,
        KindOf::ByName,
    ];

    pub fn read(category: Option<&str>, case: Option<&str>) -> KindOf {
        match (category, case) {
            (Some("Letter"), Some("upper")) => KindOf::Capital,
            (Some("Letter"), Some("lower")) => KindOf::Small,
            (Some("Letter"), _) => KindOf::Letter,
            (Some("Number"), _) => KindOf::Figure,
            (Some("Punctuation"), _) => KindOf::Punctuation,
            (Some("Symbol"), _) => KindOf::Symbol,
            (Some("Mark"), _) => KindOf::Mark,
            (Some("Separator" | "Space"), _) => KindOf::Space,
            _ => KindOf::Other,
        }
    }

    /// The category and the case it is kept as.
    pub fn kept(self) -> (Value, Value) {
        let (category, case) = match self {
            KindOf::Capital => ("Letter", Some("upper")),
            KindOf::Small => ("Letter", Some("lower")),
            KindOf::Letter => ("Letter", Some("noCase")),
            KindOf::Figure => ("Number", None),
            KindOf::Punctuation => ("Punctuation", None),
            KindOf::Symbol => ("Symbol", None),
            KindOf::Mark => ("Mark", None),
            KindOf::Space => ("Separator", None),
            KindOf::Other => ("Other", None),
            KindOf::ByName => return (Value::Null, Value::Null),
        };
        (json!(category), json!(case))
    }

    pub fn words(self, words: &GlyphsWords) -> &str {
        match self {
            KindOf::Capital => words.capital.as_str(),
            KindOf::Small => words.small.as_str(),
            KindOf::Letter => words.letter.as_str(),
            KindOf::Figure => words.figure.as_str(),
            KindOf::Punctuation => words.punctuation.as_str(),
            KindOf::Symbol => words.symbol.as_str(),
            KindOf::Mark => words.accent.as_str(),
            KindOf::Space => words.blank.as_str(),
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

/// A wide button with the gap above it.
fn wide(ui: &mut Ui, words: &str) -> bool {
    ui.add_space(gap::S);
    kit::button(ui, words, true, true).clicked()
}

/// A choice among `list` with nothing in particular picked where the letters differ. Returns the one picked.
fn pick_of<T: Copy + PartialEq + Send + Sync + 'static>(ui: &mut Ui, rect: Rect, name: &str, now: Option<T>, list: &[(T, String)]) -> Option<T> {
    let mut choices: Vec<Choice<Option<T>>> = Vec::new();
    if now.is_none() {
        choices.push(Choice::new(None, DIFFER.to_string()));
    }
    choices.extend(list.iter().map(|(value, words)| Choice::new(Some(*value), words.clone())));
    let at = rect.translate(vec2(-gap::S, 0.0));
    kit::part(ui, at, name, Layout::left_to_right(Align::Center), |ui| kit::pick(ui, name, &now, &choices, rect.width())).flatten()
}

/// What a field shows, and what stands there while it is empty.
fn shown_in<'a>(value: Option<&'a String>, hint: &'a str) -> (&'a str, &'a str) {
    value.map_or(("", DIFFER), |v| (v.as_str(), hint))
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
        if drawn.bounds.is_some() {
            let (at, scale) = cell::stand(&drawn, cell::Cell { room: rect.shrink(gap::L), base: rect.top() + BASE, scale }, gap::S);
            cx.ink.letter(&ui.painter().with_clip_rect(ui.clip_rect().intersect(rect)), &drawn, at, scale, look.ink);
        } else if cell::is_blank(&cx.view, name) {
            cell::blank(ui.painter(), look, &cx.view, name, rect.shrink(gap::L), false);
        } else {
            let code = cx.view.doc.font.glyph(name).and_then(|g| g.unicodes.first().copied());
            let sign = super::data::sign(code).unwrap_or_default();
            say(ui, rect.center(), Align2::CENTER_CENTER, &sign, font(LARGE * 0.6), look.pale);
        }
        ui.add_space(gap::M);
        self.name_row(ui, cx, name, words);
        ui.add_space(gap::S);
        let one = [Arc::clone(name)];
        self.room(ui, cx, &one, words);
        self.facts(ui, cx, &one, words);
        let about = self.known_of(name, cx);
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
        let parts = glyph.map(|g| parts_of(g)).unwrap_or_default();
        let about = Rc::new(About {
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
            let (room, marks) = heading::rooms(ui, size::control());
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
                        What::Name if text.trim().is_empty() => cx.say(words.no_name.as_str()),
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
    pub(super) fn recode(name: &Arc<str>, text: &str, cx: &mut PlaceCx<'_>, words: &GlyphsWords) {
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

    /// What the chosen letters have in common, worked out when they or the font change.
    fn common(&mut self, names: &[Arc<str>], cx: &mut PlaceCx<'_>) -> Rc<Common> {
        let font = Arc::clone(&cx.view.doc.font);
        if let Some((seen, of, common)) = &self.pane.common
            && Arc::ptr_eq(seen, &font)
            && of.as_slice() == names
        {
            return Rc::clone(common);
        }
        let common = Rc::new(Common::of(names, cx));
        self.pane.common = Some((font, names.to_vec(), Rc::clone(&common)));
        common
    }

    /// The left side, the width and the right side the letters share.
    fn shared_room(&mut self, names: &[Arc<str>], cx: &PlaceCx<'_>) -> [Option<f64>; 3] {
        let font = Arc::clone(&cx.view.doc.font);
        let weight = cx.view.weight;
        if let Some((seen, of, at, room)) = &self.pane.room
            && Arc::ptr_eq(seen, &font)
            && *at == weight
            && of.as_slice() == names
        {
            return *room;
        }
        let room = fields::room_of(names, cx);
        // Between two drawings the outlines come a pass later.
        let done = cx.view.weight().is_some_and(|w| w.drawn.is_some());
        self.pane.room = done.then(|| (font, names.to_vec(), weight, room));
        room
    }

    /// The sides, the width and the kerning groups, each a field.
    fn room(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>, names: &[Arc<str>], words: &GlyphsWords) {
        let look = Look::of(ui);
        let common = self.common(names, cx);
        let [left, width, right] = self.shared_room(names, cx).map(|v| v.map(number));
        let [left_group, right_group] = &common.groups;
        let rows = [
            vec![(words.left.as_str(), &left, ""), (words.width.as_str(), &width, ""), (words.right.as_str(), &right, "")],
            vec![(words.left_group.as_str(), left_group, ""), (words.right_group.as_str(), right_group, "")],
        ];
        inset(ui, gap::L, |ui| {
            for (y, row) in rows.iter().enumerate() {
                let rect = ui.allocate_space(vec2(ui.available_width(), 20.0 + size::control())).1;
                let count = row.len() as f32;
                let column = ((rect.width() - (count - 1.0) * gap::S) / count).max(1.0);
                for (i, &(title, value, hint)) in row.iter().enumerate() {
                    let x = rect.left() + i as f32 * (column + gap::S);
                    kit::lay_line(ui, pos2(x, rect.top() + 9.0), title, font(size::SMALL), look.quiet, column);
                    let field = Rect::from_min_size(pos2(x, rect.top() + 20.0), vec2(column, size::control()));
                    let (text, hint) = shown_in(value.as_ref(), hint);
                    let entered = self.pane.field(ui, field, cx.slot.with(("room", title)), (title, hint), text, names);
                    if let Some((text, to)) = entered {
                        match (y, i) {
                            (0, 0) => fields::set_room(&to, Field::Left, &text, cx, words),
                            (0, 1) => fields::set_room(&to, Field::Width, &text, cx, words),
                            (0, _) => fields::set_room(&to, Field::Right, &text, cx, words),
                            (_, 0) => fields::set_group(&to, Side::Left, &text, cx),
                            _ => fields::set_group(&to, Side::Right, &text, cx),
                        }
                    }
                }
            }
            let stale = Rc::clone(&self.known.stale);
            let stale: Vec<Arc<str>> = names.iter().filter(|n| stale.contains(*n)).cloned().collect();
            if !stale.is_empty() {
                ui.add_space(gap::S);
                let button = kit::button(ui, &fill(words.set_right.as_str(), "count", &stale.len().to_string()), true, true);
                if button.on_hover_text(words.set_right_tip.as_str()).clicked() {
                    self.set_right(&stale, cx);
                }
            }
        });
    }

    /// Brings the sides of the letters in line with what they follow, at every weight.
    pub(super) fn set_right(&mut self, names: &[Arc<str>], cx: &mut PlaceCx<'_>) {
        cx.run("glyph.updateMetricsForAllMasters", json!({ "glyphs": strings(names) }));
    }

    fn facts(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>, names: &[Arc<str>], words: &GlyphsWords) {
        let common = self.common(names, cx);
        cx.section(ui, "about", words.about.as_str(), None, false, |ui, cx| {
            let kinds: Vec<(KindOf, String)> = KindOf::ALL.into_iter().map(|k| (k, k.words(words).to_string())).collect();
            let rect = row(ui, words.kind.as_str());
            if let Some(kind) = pick_of(ui, rect, words.kind.as_str(), common.kind, &kinds)
                && common.kind != Some(kind)
            {
                fields::set_kind(names, kind, cx, words);
            }
            let rect = row(ui, words.script.as_str());
            let (text, hint) = shown_in(common.script.as_ref(), "");
            if let Some((text, to)) = self.pane.field(ui, rect, cx.slot.with("script"), (words.script.as_str(), hint), text, names) {
                fields::set_script(&to, &text, cx);
            }
            if in_files(ui, words, common.export) {
                cx.run("glyph.setExport", json!({ "glyphs": strings(names), "export": common.export != Some(true) }));
            }
            ui.add_space(gap::XS);
            let rect = ui.allocate_space(vec2(ui.available_width(), size::row(30.0))).1;
            let note = common.note.as_ref().map(|n| n.replace(['\n', '\r'], " "));
            let hint = words.note.as_str();
            let (text, under) = shown_in(note.as_ref(), hint);
            if let Some((text, to)) = self.pane.field(ui, rect, cx.slot.with("note"), (hint, under), text, names) {
                cx.run("glyph.setNote", json!({ "glyphs": strings(&to), "note": text.trim() }));
            }
        });
        self.tags(ui, cx, names, &common, words);
        cx.folded_section(ui, "glyphs.more", words.more_facts.as_str(), |ui, cx| {
            let ways: Vec<(Option<usize>, String)> =
                DIRECTIONS.iter().enumerate().map(|(i, d)| (Some(i), (*d).to_string())).chain([(None, words.by_code.as_str().to_string())]).collect();
            let now = common.direction.as_ref().map(|d| DIRECTIONS.iter().position(|w| w == d));
            let rect = row(ui, words.direction.as_str());
            if let Some(way) = pick_of(ui, rect, words.direction.as_str(), now, &ways) {
                let text = way.and_then(|i| DIRECTIONS.get(i)).copied().unwrap_or_default();
                fields::set_cell(names, "direction", text, cx);
            }
            let texts = [("sortName", words.sort_name.as_str(), &common.sort_name), ("productionName", words.file_name.as_str(), &common.file_name)];
            for (column, title, value) in texts {
                let rect = row(ui, title);
                let (text, hint) = shown_in(value.as_ref(), "");
                if let Some((text, to)) = self.pane.field(ui, rect, cx.slot.with(column), (title, hint), text, names) {
                    fields::set_cell(&to, column, &text, cx);
                }
            }
        });
    }

    /// The tags of the letters, each with how many have it where not all do. A press gives one to all of them, or takes it
    /// from all when they have it.
    fn tags(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>, names: &[Arc<str>], common: &Common, words: &GlyphsWords) {
        let count = (!common.tags.is_empty()).then_some(common.tags.len());
        cx.section(ui, "glyphs.tags", words.tags.as_str(), count, false, |ui, cx| {
            for (tag, has) in &common.tags {
                let all = *has == names.len();
                let end = if all { String::new() } else { format!("{has} / {}", names.len()) };
                if kit::row(ui, all.then_some(kit::Icon::Check), tag, &end, false).clicked() {
                    if all {
                        cx.run("glyph.removeTag", json!({ "glyphs": strings(names), "tag": tag }));
                    } else {
                        fields::add_tags(names, tag, cx);
                    }
                }
            }
            let rect = ui.allocate_space(vec2(ui.available_width(), size::row(30.0))).1;
            let hint = words.add_tag.as_str();
            if let Some((text, to)) = self.pane.field(ui, rect, cx.slot.with("tag"), (hint, hint), "", names) {
                fields::add_tags(&to, &text, cx);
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
            how = kit::picked(Menu::new(words.like.as_str().to_string()).opened_by(&response, Trigger::Click).pick(ui, &choices).picked, ui);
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
            let (room, marks) = heading::rooms(ui, size::control());
            // What one changes goes to the letters the font has: they are counted apart from those it lacks.
            let count = match (real.len(), absent.len()) {
                (has, 0) => has.to_string(),
                (0, lacks) => lacks.to_string(),
                (has, lacks) => format!("{has} + {lacks}"),
            };
            let count = fill(words.letters.as_str(), "count", &count);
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
        if !real.is_empty() {
            self.room(ui, cx, real, words);
            self.facts(ui, cx, real, words);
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
                self.make_set(words.make_set.as_str(), cx);
            }
            if let Some(to) = mine::choice(ui, self.sets_in) {
                self.sets_in = to;
            }
            if wide(ui, words.replace_names.as_str()) {
                cx.fire(CommandRef::new("edit.findAndReplace"));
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
            let (does, tag) = if wish.made { (words.make.as_str(), "made") } else { (words.draw.as_str(), "open") };
            if wide(ui, does) {
                self.add_names(&[Arc::clone(&wish.name)], tag, cx);
            }
        });
        if let Some(to) = go {
            self.go_to(&to, cx);
        }
    }
}

/// The switch that puts letters into the finished files; its words stand in line with the rows above. A dash stands
/// before it where some go there and some don't.
fn in_files(ui: &mut Ui, words: &GlyphsWords, on: Option<bool>) -> bool {
    let rect = ui.allocate_space(vec2(ui.available_width(), size::row(32.0))).1;
    let rect = rect.expand2(vec2(gap::S, 0.0));
    if on.is_none() {
        let at = pos2(rect.right() - gap::S - 26.0 - gap::S, rect.center().y);
        say(ui, at, Align2::RIGHT_CENTER, DIFFER, font(size::TEXT), Look::of(ui).quiet);
    }
    kit::part(ui, rect, "in files", Layout::top_down(Align::Min), |ui| kit::switch(ui, words.in_files.as_str(), on == Some(true)))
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
