//! 20.1.10 Glyph Info: what the font knows about the glyphs in hand, and one's own values. A value the app takes from the
//! glyph's name is gray; one's own is black, with an arrow that takes it back. Each entry is one step of Undo.

mod similar;

use std::rc::Rc;

use egui::{Align2, FontId, Rect, ScrollArea, vec2};
use glyphcraft_kit::controls::{fresh, icon_button, words_in};
use glyphcraft_kit::engine::model::{Font, Glyph};
use glyphcraft_kit::state::Direction;
use glyphcraft_kit::{Cx, Label, Look, Part, Ui, Value, count, gap, json, message, ours, own, plain, size, t, way};
use glyphcraft_widgets::blocks::{Tabs, line};
use glyphcraft_widgets::fields::{Combo, Cursor, Line, SEVERAL, SEVERAL_SHORT, page_height};
use glyphcraft_widgets::{Asked, Entered, Keyed, acting};

use crate::head::{self, GAP, Head, Letters, row, sign_wide, tall_row};

const ID: &str = "20.1.10";
/// The lines a note grows to.
const NOTE_LINES: usize = 3;
/// How many letters the head shows of several glyphs.
const SHOWN: usize = 3;
/// The room the menu's arrow and the edges take in a field with a menu.
const MENU: f32 = 30.0;
/// The width of a segment of case and direction where there is room.
const SEGMENT: f32 = 25.0;

const CATEGORIES: &[&str] = &["Letter", "Mark", "Number", "Punctuation", "Separator", "Symbol", "Space", "Other"];
const SUB_CATEGORIES: &[&str] = &[
    "Uppercase",
    "Lowercase",
    "Smallcaps",
    "Ligature",
    "Composition",
    "Nonspacing",
    "Spacing Combining",
    "Decimal Digit",
    "Fraction",
    "Dash",
    "Parenthesis",
    "Quote",
    "Math",
    "Currency",
    "Arrow",
];
const SCRIPTS: &[&str] =
    &["Latin", "Greek", "Cyrillic", "Armenian", "Georgian", "Hebrew", "Arabic", "Devanagari", "Bengali", "Thai", "Hangul", "Kana", "Han"];
const CASES: [&str; 5] = ["noCase", "upper", "lower", "smallCaps", "minor"];
const CASE_NAMES: [&str; 5] = ["No Case", "Uppercase", "Lowercase", "Small Capital", "Minor"];
const DIRECTIONS: [&str; 3] = ["LTR", "BIDI", "RTL"];
const DIRECTION_NAMES: [&str; 3] = ["Left to Right", "Both", "Right to Left"];
const DIRECTION_ICONS: [&str; 3] = ["pdir-ltr", "arrows-across", "pdir-rtl"];

/// The values the app has one of its own for, by the engine's names, and whether a glyph has one of the person's.
type Own = fn(&Glyph) -> bool;
const OWN: [(&str, Own); 7] = [
    ("script", |glyph| glyph.info.script.is_some()),
    ("category", |glyph| glyph.info.category.is_some()),
    ("subCategory", |glyph| glyph.info.sub_category.is_some()),
    ("case", |glyph| glyph.info.case.is_some()),
    ("direction", |glyph| glyph.info.direction.is_some()),
    ("productionName", |glyph| glyph.info.production.is_some()),
    ("sortName", |glyph| glyph.info.sort_name.is_some()),
];

#[derive(Default)]
pub struct GlyphInfo {
    asked: Asked,
    /// The *i* beside the codes is on.
    named: bool,
    name: Asked,
    /// Why the last code entered was not taken, and for which glyphs.
    refused: Option<(String, String)>,
    similar: similar::Similar,
    /// What the engine says about the vertical origin of the glyphs.
    spacing: Asked,
    /// The cursor is on its way into the first field.
    cursor: Option<Cursor>,
    /// What the glyphs differ in and one of them has a value of its own for, as long as they and the font are the same.
    own: Option<((u64, u64, String), [bool; OWN.len()])>,
}

/// A value as the engine has it for all the glyphs.
#[derive(Default)]
struct Known {
    text: String,
    mixed: bool,
    /// One of them has a value of its own.
    own: bool,
}

/// What the rows are about.
struct Here<'a, 'c> {
    cx: &'a Cx<'c>,
    names: &'a [String],
    /// Stands for the names: what is typed into a field is for these glyphs.
    of: &'a str,
    fields: &'a Value,
    own: [bool; OWN.len()],
}

impl Here<'_, '_> {
    fn known(&self, key: &str) -> Known {
        let value = &self.fields[key];
        let mixed = value["mixed"].as_bool() == Some(true);
        let differs = || OWN.iter().zip(self.own).any(|((name, _), own)| *name == key && own);
        Known {
            text: value["text"].as_str().unwrap_or_default().to_owned(),
            mixed,
            own: if mixed { differs() } else { value["source"].as_str() == Some("stored") },
        }
    }

    /// Runs `command` for all of them with `more`.
    fn set(&self, command: &'static str, more: Value) {
        self.cx.enter(self.field(command), command, crate::target::with(json!({"glyphs": self.names}), more));
    }

    fn field(&self, command: &str) -> String {
        format!("{command} of {}", self.of)
    }

    fn refused(&self, ui: &mut Ui, command: &str) {
        message::refused(ui, self.cx, &self.field(command), sign_wide());
    }
}

impl Part for GlyphInfo {
    fn show(&mut self, ui: &mut Ui, cx: &Cx<'_>) {
        if cx.stand.cursor_in == Some(ID) && fresh(ui) {
            self.cursor = Some(Cursor::default());
            cx.desk(|_, stand| stand.cursor_in = None);
        }
        let Some(font) = cx.font() else { return };
        let names = acting::chosen(cx);
        if names.is_empty() {
            self.cursor = None;
            ui.label(egui::RichText::new(t("No glyph selected")).color(Look::of(ui).quiet));
            return;
        }
        ScrollArea::vertical().auto_shrink([false, true]).show(ui, |ui| self.glyphs(ui, cx, font, &names));
        self.cursor.take_if(|cursor| cursor.granted());
    }
}

impl GlyphInfo {
    fn glyphs(&mut self, ui: &mut Ui, cx: &Cx<'_>, font: &Font, names: &Rc<Vec<String>>) {
        ui.spacing_mut().item_spacing.y = GAP;
        // All glyphs of a large font can be selected: their names are not put together in every frame.
        let of = match cx.tab() {
            None if names.len() > SHOWN => format!("{} selected {}", names.len(), cx.stand.picked.version()),
            _ => names.join(" "),
        };
        let one = <&[String; 1]>::try_from(names.as_slice()).ok().map(|[name]| name.as_str());
        let finds = one.map(|glyph| self.similar.is_open(glyph));
        if head(ui, cx, names, finds)
            && let Some(glyph) = one
        {
            self.similar.turn(cx, glyph);
        }
        line(ui);
        if let Some(glyph) = one
            && self.similar.show(ui, cx, glyph)
        {
            line(ui);
        }
        let asked = Rc::clone(names);
        let answer = self.asked.get_about(ui, cx, "glyph.properties", of.clone(), || json!({"glyphs": *asked}));
        let Some(answer) = answer else { return };
        // The answer can be one frame old, for the glyphs that were selected before.
        let same = answer.value["glyphs"].as_array().is_some_and(|of| of.len() == names.len() && of.iter().zip(names.iter()).all(|(a, b)| a == b));
        if !same {
            ui.ctx().request_repaint();
        }
        let nothing = Value::Null;
        let fields = if same { &answer.value["fields"] } else { &nothing };
        let own = self.differing(cx, font, names, &of);
        let here = Here { cx, names: names.as_slice(), of: &of, fields, own };

        self.codes(ui, font, &here);
        let tags = &answer.value["tags"];
        let tags = (tags["mixed"].as_bool() != Some(true) || !same)
            .then(|| tags["value"].as_array().into_iter().flatten().filter_map(Value::as_str).filter(|_| same).collect::<Vec<_>>().join(", "));
        row(ui, "tag", "Tags", |ui| {
            let width = ui.available_width();
            if let Some(words) = Line::new("Tags", tags.as_deref()).gray("Tags").of(&of).show(ui, width) {
                let new: Vec<&str> = words.split(',').map(str::trim).filter(|tag| !tag.is_empty()).collect();
                here.set("glyph.setTags", json!({"tags": new}));
            }
        });
        here.refused(ui, "glyph.setTags");
        note(ui, &here);
        line(ui);

        script(ui, &here);
        category(ui, &here);
        case_and_direction(ui, &here);
        if cx.tab().is_some_and(|tab| tab.direction == Direction::TopToBottom) {
            self.vertical_origin(ui, font, &here);
        }
        if one.is_some() {
            name(ui, &here, "export", "Export Name", "productionName", "glyph.setProductionName");
            name(ui, &here, "sort", "Sort Name", "sortName", "glyph.setSortName");
        }
        ui.add_space(gap::xs());
    }

    /// Where the baseline of a column hangs, under the height: a number of the drawing one works in.
    fn vertical_origin(&mut self, ui: &mut Ui, font: &Font, here: &Here<'_, '_>) {
        const SET: &str = "spacing.setVerticalOrigin";
        let cx = here.cx;
        let (Some(first), Some(layer)) = (here.names.first(), cx.layer()) else { return };
        let question = || json!({"glyph": first, "layer": layer, "glyphs": here.names});
        let Some(answer) = self.spacing.get_about(ui, cx, "selection.describe", format!("{layer} {}", here.of), question) else { return };
        let glyph_box = answer.get("glyphBox").cloned().unwrap_or_default();
        let one = <&[String; 1]>::try_from(here.names).ok().and_then(|[name]| font.glyph(name));
        // One that the layer doesn't store is the master's.
        let standard = one.and_then(|glyph| glyph.layer(layer)).is_some_and(|layer| layer.info.vert_origin.is_none());
        let open = !glyph_box.is_null() && !one.is_some_and(|glyph| glyph.info.locked) && glyph_box.get("linked").is_none_or(Value::is_null);
        row(ui, "advance-height", "Vertical Origin", |ui| {
            let width = ui.available_width();
            match Keyed::of(&glyph_box, "vertOrigin").gray(standard).show(ui, "Vertical Origin", here.of, open, width) {
                Some(Entered::Set(value)) => here.set(SET, json!({"layer": layer, "value": value})),
                Some(Entered::By(amount)) => add_to_origins(cx, here.names.to_vec(), layer.to_owned(), amount),
                None => {}
            }
        });
        here.refused(ui, SET);
    }

    /// Which values one of several glyphs has of its own, worked out once.
    fn differing(&mut self, cx: &Cx<'_>, font: &Font, names: &[String], of: &str) -> [bool; OWN.len()] {
        let Some(doc) = cx.doc().filter(|_| names.len() > 1) else { return [false; OWN.len()] };
        if let Some((key, own)) = &self.own
            && (key.0, key.1, key.2.as_str()) == (doc.id, doc.revision, of)
        {
            return *own;
        }
        let mut own = [false; OWN.len()];
        for glyph in names.iter().filter_map(|name| font.glyph(name)) {
            for (own, (_, has)) in own.iter_mut().zip(OWN) {
                *own |= has(glyph);
            }
        }
        self.own = Some(((doc.id, doc.revision, of.to_owned()), own));
        own
    }

    fn codes(&mut self, ui: &mut Ui, font: &Font, here: &Here<'_, '_>) {
        const SET: &str = "glyph.setUnicodes";
        let known = here.known("unicode");
        let written = known.text.split_whitespace().collect::<Vec<_>>().join(", ");
        let first = known.text.split_whitespace().next().map(str::to_owned);
        row(ui, "unicode", "Unicode", |ui| {
            let width = (ui.available_width() - size::control() - GAP).max(size::control());
            let field = Line::new("Unicode", (!known.mixed).then_some(written.as_str())).gray("Unicode").of(here.of).cursor(self.cursor.clone());
            if let Some(words) = field.show(ui, width) {
                self.refused = None;
                match taken(font, here.names, &words) {
                    Some(why) => self.refused = Some((here.of.to_owned(), why)),
                    None => here.set(SET, json!({"unicodes": split(&words).collect::<Vec<_>>()})),
                }
            }
            if icon_button(ui, "info", "Character Name", first.is_some()) {
                self.named = !self.named;
            }
        });
        let look = Look::of(ui);
        if let Some((_, why)) = self.refused.as_ref().filter(|(of, _)| of == here.of) {
            message::under(ui, sign_wide(), why, look.warn);
        }
        here.refused(ui, SET);
        let Some(code) = first.filter(|_| self.named) else { return };
        let question = json!({"unicode": code});
        if let Some(answer) = self.name.get(ui, here.cx, "glyphData.lookup", &question).filter(|answer| *answer.asked == question) {
            let words = |key: &str| {
                let words = answer[key]["value"].as_str()?;
                // Unicode's name of the character is the same in every language.
                Some(if key == "description" { words.to_owned() } else { ours(words).shown().to_owned() })
            };
            let parts: Vec<String> = ["description", "category", "subCategory"].into_iter().filter_map(words).collect();
            let text = if parts.is_empty() { "No name known".to_owned() } else { parts.join(" · ") };
            message::under(ui, sign_wide(), &text, look.quiet);
        }
    }
}

/// Sets each glyph to its own vertical origin plus `amount`, as one step.
fn add_to_origins(cx: &Cx<'_>, names: Vec<String>, layer: String, amount: f64) {
    cx.work(move |session, _, _| {
        let steps: Vec<Value> = names
            .iter()
            .filter_map(|name| {
                let answer = session.query("selection.describe", &json!({"glyph": name, "layer": layer, "glyphs": [name]})).ok()?;
                let now = answer.get("glyphBox")?.get("fields")?.get("vertOrigin")?.get("value")?.as_f64()?;
                Some(json!({"command": "spacing.setVerticalOrigin", "params": {"glyphs": [name], "layer": layer, "value": now + amount}}))
            })
            .collect();
        if steps.is_empty() {
            return None;
        }
        session.execute("command.batch", &json!({"label": "Vertical Origin", "steps": steps})).err().map(|e| plain(&e))
    });
}

/// The letter and its name, or a few of several and their number.
fn head(ui: &mut Ui, cx: &Cx<'_>, names: &[String], finds: Option<bool>) -> bool {
    let Some(master) = cx.master() else { return false };
    // In a letter that is open the drawing one works in counts.
    let layer = if cx.tab().is_some() && names.len() == 1 && cx.letter() == names.first().map(String::as_str) { cx.layer() } else { None };
    let master = layer.unwrap_or(master);
    let shown: Vec<&str> = names.iter().take(SHOWN).map(String::as_str).collect();
    let letters = Letters::of(cx, &shown, master);
    let words = match names {
        [name] => name.clone(),
        _ => count!(names.len(), "{n} glyph", "{n} glyphs").shown().to_owned(),
    };
    Head { finds, wide: letters.paper(), ..Head::new(&words) }.show(ui, |ui, paper| letters.paint(ui, cx, paper, Look::of(ui).ink))
}

/// One line that grows with its text, then scrolls.
fn note(ui: &mut Ui, here: &Here<'_, '_>) {
    let known = here.known("note");
    let width = (ui.available_width() - sign_wide()).max(1.0);
    let font = FontId::proportional(size::WORDS);
    let rows = ui.painter().layout(known.text.clone(), font, Look::of(ui).text, (width - 2.0 * gap::s() - GAP).max(1.0)).rows.len();
    let lines = rows.clamp(1, NOTE_LINES);
    let field = Line::new("Note", (!known.mixed).then_some(known.text.as_str())).gray("Note").of(here.of);
    // A text of one line stays a field of several once it has more, so that it can be read and written on.
    let field = if lines > 1 { field.lines(lines) } else { field.most(65_535) };
    tall_row(ui, "tool-note", "Note", page_height(lines), |ui| {
        if let Some(words) = field.show(ui, width) {
            here.set("glyph.setNote", json!({"note": words}));
        }
    });
    here.refused(ui, "glyph.setNote");
}

/// A field with a menu for a value the app has one of its own for. `Some(None)` when it was emptied. The `usual` values show in the
/// language of the window and are given back in English; another one a person typed stays as it was typed.
fn menu(ui: &mut Ui, name: &'static str, known: &Known, usual: &[&'static str], width: f32) -> Option<Option<String>> {
    let names: Vec<String> = usual.iter().map(|&words| t(words).to_owned()).collect();
    let gray: Label<'_> = match (known.mixed, known.text.is_empty()) {
        (true, _) if width < MENU + wide(ui, t(SEVERAL)) => SEVERAL_SHORT.into(),
        (true, _) => SEVERAL.into(),
        (false, true) => "None".into(),
        (false, false) => ours(&known.text),
    };
    let own = if known.own && !known.mixed { known.text.as_str() } else { "" };
    let shown = usual.iter().zip(&names).find(|(words, _)| **words == own).map_or(own, |(_, name)| name.as_str());
    let entered = Combo::new(name, Some(shown), &names).gray(gray).show(ui, width)?;
    let entered = entered.trim();
    let english = names.iter().zip(usual).find(|(name, _)| *name == entered).map_or(entered, |(_, words)| *words);
    (entered != shown).then(|| (!english.is_empty()).then(|| english.to_owned()))
}

fn wide(ui: &Ui, words: &str) -> f32 {
    ui.painter().layout_no_wrap(words.to_owned(), FontId::proportional(size::WORDS), Look::of(ui).text).size().x.ceil()
}

/// The arrow after one's own value of `name`; two of them can stand in one row.
fn takes_back(ui: &mut Ui, name: &str, own: bool) -> bool {
    own && ui.push_id(name, |ui| icon_button(ui, "reset", "Take Back", true)).inner
}

/// The room the arrow needs.
fn arrow(own: bool) -> f32 {
    if own { size::control() + GAP } else { 0.0 }
}

fn script(ui: &mut Ui, here: &Here<'_, '_>) {
    const SET: &str = "glyph.setScript";
    let mut known = here.known("script");
    // The engine's name of a script is written small.
    let mut letters = known.text.chars();
    known.text = letters.next().map(|first| first.to_uppercase().chain(letters).collect()).unwrap_or_default();
    row(ui, "language", "Script", |ui| {
        let width = ui.available_width() - arrow(known.own);
        if let Some(new) = menu(ui, "Script", &known, SCRIPTS, width) {
            here.set(SET, json!({"script": new.map(|new| new.to_lowercase())}));
        }
        if takes_back(ui, "script", known.own) {
            here.set(SET, json!({"script": null}));
        }
    });
    here.refused(ui, SET);
}

/// Each of the two gets the room its word needs; one arrow takes back both.
fn category(ui: &mut Ui, here: &Here<'_, '_>) {
    const SET: &str = "glyph.setCategory";
    let (main, sub) = (here.known("category"), here.known("subCategory"));
    let own = main.own || sub.own;
    row(ui, "panel-glyphs", "Category", |ui| {
        let room = ui.available_width() - arrow(own) - GAP;
        let needs = |known: &Known| {
            let words = if known.mixed { wide(ui, t(SEVERAL_SHORT)) } else { wide(ui, &ours(&known.text)).max(wide(ui, t("None"))) };
            MENU + words
        };
        let half = room / 2.0;
        let first =
            if needs(&sub) > half { (room - needs(&sub)).max(needs(&main).min(half)) } else { half.max(needs(&main).min(room - needs(&sub))) };
        if let Some(new) = menu(ui, "Category", &main, CATEGORIES, first) {
            here.set(SET, json!({"category": new}));
        }
        if let Some(new) = menu(ui, "Subcategory", &sub, SUB_CATEGORIES, room - first) {
            here.set(SET, json!({"subCategory": new}));
        }
        if takes_back(ui, "category", own) {
            here.set(SET, json!({"category": null, "subCategory": null}));
        }
    });
    here.refused(ui, SET);
}

/// Two rows of small buttons side by side. They get narrower while an arrow stands beside them.
fn case_and_direction(ui: &mut Ui, here: &Here<'_, '_>) {
    let (case, direction) = (here.known("case"), here.known("direction"));
    let place = |values: &[&str], known: &Known, empty: Option<usize>| match known.mixed {
        true => None,
        false if known.text.is_empty() => empty,
        false => values.iter().position(|value| *value == known.text),
    };
    head::plain_row(ui, size::control(), |ui| {
        ui.spacing_mut().item_spacing.x = 0.0;
        let arrows = [case.own, direction.own].into_iter().filter(|own| *own).count() as f32 * size::control();
        let room = ui.available_width();
        // Each track is 4 points wider than its segments.
        let each = ((room - arrows - GAP - 8.0) / (CASES.len() + DIRECTIONS.len()) as f32).floor().clamp(size::ICON, SEGMENT);
        let tabs = Tabs::new("Case", &CASE_NAMES, place(&CASES, &case, Some(0))).drawn(&letter).each(each).derived(!case.own);
        if let Some(value) = tabs.show(ui).and_then(|at| CASES.get(at)) {
            here.set("glyph.setCase", json!({"case": value}));
        }
        if takes_back(ui, "case", case.own) {
            here.set("glyph.setCase", json!({"case": null}));
        }
        let rest = each * DIRECTIONS.len() as f32 + 4.0 + if direction.own { size::control() } else { 0.0 };
        ui.add_space((ui.available_width() - rest).max(0.0));
        let tabs = Tabs::new("Direction", &DIRECTION_NAMES, place(&DIRECTIONS, &direction, None)).icons(&DIRECTION_ICONS);
        let tabs = tabs.each(each).derived(!direction.own);
        // Left to right stands at the left: the icons are arrows to these sides.
        if let Some(value) = way::as_it_is(|| tabs.show(ui)).and_then(|at| DIRECTIONS.get(at)) {
            here.set("glyph.setDirection", json!({"direction": value}));
        }
        if takes_back(ui, "direction", direction.own) {
            here.set("glyph.setDirection", json!({"direction": null}));
        }
    });
}

/// The picture of a case: a dash, A, a, a small A, a raised a.
fn letter(ui: &Ui, at: usize, place: Rect, ink: egui::Color32) {
    let (words, high, up) = match at {
        1 => ("A", 16.0, 0.0),
        2 => ("a", 16.0, 0.0),
        3 => ("A", 12.0, -1.0),
        4 => ("a", 11.0, 4.0),
        _ => ("–", 14.0, 0.0),
    };
    words_in(ui, place.translate(vec2(0.0, -up)), own(words), FontId::proportional(high), ink, Align2::CENTER_CENTER);
}

/// A name the app makes from the glyph's own.
fn name(ui: &mut Ui, here: &Here<'_, '_>, icon: &str, label: &'static str, key: &str, command: &'static str) {
    let known = here.known(key);
    // Without a name to sort by, the glyph is sorted by its own.
    let gray = if known.text.is_empty() { here.names.first().map_or_else(|| label.into(), own) } else { own(&known.text) };
    let own = if known.own { known.text.as_str() } else { "" };
    let set = |value: Option<&str>| here.set(command, crate::target::with(json!({}), Value::from_iter([(key.to_owned(), json!(value))])));
    row(ui, icon, label, |ui| {
        let width = ui.available_width() - arrow(known.own);
        if let Some(words) = Line::new(label, Some(own)).gray(gray).of(here.of).show(ui, width) {
            let words = words.trim();
            if words != own {
                set((!words.is_empty()).then_some(words));
            }
        }
        if takes_back(ui, label, known.own) {
            set(None);
        }
    });
    here.refused(ui, command);
}

/// The codes as they were typed.
fn split(words: &str) -> impl Iterator<Item = &str> {
    words.split([',', ' ']).filter(|code| !code.is_empty())
}

/// Why the codes are not taken: one belongs to another glyph, or would belong to several. What is no code at all is left
/// for the engine to refuse.
fn taken(font: &Font, names: &[String], words: &str) -> Option<String> {
    let codes: Vec<u32> = split(words).filter_map(code).collect();
    if names.len() > 1 && !codes.is_empty() {
        return Some("A code can belong to one glyph only".to_owned());
    }
    codes.into_iter().find_map(|code| {
        let other = font.glyphs.iter().find(|glyph| !names.contains(&glyph.name) && glyph.unicodes.contains(&code))?;
        Some(format!("U+{code:04X} belongs to {}", other.name))
    })
}

/// A code as typed: hex digits, with or without `U+`.
fn code(words: &str) -> Option<u32> {
    let digits = words.strip_prefix("U+").or_else(|| words.strip_prefix("u+")).unwrap_or(words);
    u32::from_str_radix(digits, 16).ok()
}
