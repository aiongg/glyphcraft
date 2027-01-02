//! The field in which one names a glyph: by a character, a name, plain words or a Unicode number, several names with spaces
//! between them. Under it stands what fits, each glyph with its picture. The first row is what was typed, where that names
//! glyphs; several words that also describe glyphs, such as `e acute`, have those glyphs first. The engine reads the words
//! (`glyph.find`).

use std::rc::Rc;

use craft::ui::contract::{Bind, Props as _, Show as _, ShowContainer as _, Sizing};
use craft::ui::popover::Popover;
use craft::ui::text::TextField;
use egui::{Align, Align2, FontId, Key, Layout, Pos2, Rect, ScrollArea, Sense, Ui, UiBuilder, vec2};
use glyphcraft_kit::controls::{fresh, icon_control, list_row, words, words_in};
use glyphcraft_kit::engine::model::LayerSide;
use glyphcraft_kit::engine::{DocState, Session};
use glyphcraft_kit::faces::stand_in;
use glyphcraft_kit::letters::Letters;
use glyphcraft_kit::state::{Desk, Stand, Tab};
use glyphcraft_kit::tongue::{self, Label, own, t, told, told_as};
use glyphcraft_kit::way::{self, Way};
use glyphcraft_kit::{Caret, Cx, Front, Look, Place, Tool, Value, count, fill, gap, json, plain, size};

use crate::asked::Asked;
use crate::blocks::{Drawn, GlyphRow, GlyphRows, GlyphState, whole_glyph};
use crate::fields::{self, Cursor};

/// The height of a row: two lines of words.
const ROW: f32 = 38.0;
/// The room of the list in a popover.
const POPOVER: egui::Vec2 = vec2(360.0, 300.0);
/// The most letters the engine reads.
const MOST: usize = 256;
/// The most rows under a field that takes more than names.
const SUGGESTED: usize = 3;
/// The rows a dialog opens with.
const SEEN: f32 = 5.0;
/// The words shown before anything is typed. The engine reads names and English words, so they are the same in every language.
const EXAMPLES: &str = "é, eacute, e acute, small a, 00E9";

/// A glyph that was chosen.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Named {
    pub name: String,
    pub in_font: bool,
}

/// One row of the list: a glyph, or all that were typed.
struct Row {
    glyphs: Vec<Named>,
    /// What it is, in English as the engine says it; empty for several glyphs.
    what: String,
    /// The character and its code, or when the font uses the glyph, in English.
    when: String,
    /// When the font uses it, in English, for a glyph without a code.
    used: String,
    code: String,
    character: Option<char>,
}

/// A glyph that fits words which are no name, for a field that takes more than names.
#[derive(Clone, Debug)]
pub struct Suggestion {
    pub name: String,
    /// What it is and when the font uses it, as it shows.
    pub about: String,
    pub code: String,
    pub character: Option<char>,
    pub in_font: bool,
}

impl Row {
    fn of(glyph: &Value) -> Option<Row> {
        let text = |key: &str| glyph.get(key).and_then(Value::as_str).unwrap_or_default().to_owned();
        let code = text("unicode");
        let character = u32::from_str_radix(&code, 16).ok().and_then(char::from_u32).filter(|c| !c.is_control() && !c.is_whitespace());
        let when = match character {
            // The code first: a letter written from right to left would turn the two around, an accent has nothing to stand on.
            Some(character) => format!("{code}  {character}"),
            None if code.is_empty() => first_large(&text("when")),
            None => code.clone(),
        };
        Some(Row { glyphs: vec![named(glyph)?], what: text("what"), when, used: text("when"), code, character })
    }

    /// What was typed: one glyph as any other row, several in one.
    fn typed(glyphs: &[Value]) -> Option<Row> {
        match glyphs {
            [] => None,
            [one] => Row::of(one),
            several => Some(Row {
                glyphs: several.iter().filter_map(named).collect(),
                what: String::new(),
                when: String::new(),
                used: String::new(),
                code: String::new(),
                character: None,
            }),
        }
    }

    /// The row as the list of a dialog has it.
    fn shown(&self) -> GlyphRow {
        GlyphRow {
            name: self.name(),
            code: self.code.clone(),
            character: self.character,
            state: self.missing().then_some(GlyphState::Missing),
            about: self.about(),
            ..GlyphRow::default()
        }
    }

    /// What it is, as it shows, or how many they are.
    fn what(&self) -> Label<'static> {
        match self.glyphs.len() {
            0 | 1 => told_as(&self.what),
            several => count!(several, "{n} glyph", "{n} glyphs"),
        }
    }

    /// What it is, and when the font uses it where no character does: `Small capital a, used by Small Capitals`.
    fn about(&self) -> String {
        about(self.what().shown(), &self.used)
    }

    fn name(&self) -> String {
        self.glyphs.iter().map(|glyph| glyph.name.as_str()).collect::<Vec<_>>().join(", ")
    }

    fn missing(&self) -> bool {
        self.glyphs.iter().any(|glyph| !glyph.in_font)
    }

    /// The picture, what it is, when the font uses it, and the name.
    fn paint(&self, ui: &Ui, rect: Rect, cx: &Cx<'_>, doc: &DocState, master: &str) {
        let look = Look::of(ui);
        let way = Way::of(rect);
        let (place, rest) = rect.split_left_right_at_x(rect.left() + rect.height());
        if let [one] = self.glyphs.as_slice() {
            picture(ui, way.rect(place.shrink(2.0)), cx.letters, doc, &one.name, master, self.character);
        }
        let (said, named) = rest.shrink2(vec2(gap::s(), 3.0)).split_left_right_at_fraction(0.62);
        let (large, small) = (FontId::proportional(size::WORDS), FontId::proportional(size::SMALL));
        let (first, second) = said.split_top_bottom_at_fraction(0.5);
        let first = if self.when.is_empty() { said } else { first };
        words_in(ui, way.rect(first), self.what(), large.clone(), look.text, Align2::LEFT_CENTER);
        // A computer can have no font for a script; the code stands alone then.
        let when = match self.character.filter(|character| !ui.fonts_mut(|fonts| fonts.has_glyph(&small, *character))) {
            Some(_) => own(self.when.split_whitespace().next().unwrap_or_default()),
            None if self.code.is_empty() => told_as(&self.when),
            None => own(&self.when),
        };
        words_in(ui, way.rect(second), when, small.clone(), look.quiet, Align2::LEFT_CENTER);
        let (first, second) = named.split_top_bottom_at_fraction(0.5);
        words_in(ui, way.rect(if self.missing() { first } else { named }), own(self.name()), large, look.quiet, Align2::RIGHT_CENTER);
        if self.missing() {
            words_in(ui, way.rect(second), "Add to Font", small, look.hold, Align2::RIGHT_CENTER);
        }
    }
}

/// `what` as it shows, and when the font uses the glyph, in English.
fn about(what: &str, used: &str) -> String {
    // It goes on behind a comma, so a small letter at its start stays.
    let used = match used.strip_prefix("for ") {
        Some(parts) => fill!("for {parts}", parts).shown().to_owned(),
        None => tongue::with(|tongue| tongue.message(used).into_owned()),
    };
    [what, &used].into_iter().filter(|words| !words.is_empty()).collect::<Vec<_>>().join(", ")
}

/// The gray words behind the name of a glyph, from the answer of `glyph.find` or `glyph.describe`, as they show.
pub fn about_glyph(glyph: &Value) -> String {
    let text = |key: &str| glyph.get(key).and_then(Value::as_str).unwrap_or_default();
    about(&told(text("what")), text("when"))
}

fn named(glyph: &Value) -> Option<Named> {
    let in_font = glyph.get("inFont").and_then(Value::as_bool).unwrap_or(false);
    Some(Named { name: glyph.get("name")?.as_str()?.to_owned(), in_font })
}

fn first_large(words: &str) -> String {
    let mut rest = words.chars();
    rest.next().map(|first| first.to_uppercase().chain(rest).collect()).unwrap_or_default()
}

/// The field and its list, with what is typed and chosen.
#[derive(Default)]
pub struct NameField {
    typed: String,
    cursor: Cursor,
    /// Only glyphs of the font are offered.
    in_font: bool,
    /// A glyph that isn't offered.
    but: Option<String>,
    asked: Asked,
    /// The answer the rows were made of.
    of: Option<Rc<Value>>,
    /// The words the rows are for.
    words: String,
    rows: Vec<Row>,
    /// The row that is what was typed, where that names glyphs.
    typed_at: Option<usize>,
    /// The glyphs typed before the word the rows are for.
    before: Vec<Named>,
    chosen: usize,
}

impl NameField {
    /// A field that offers only what the font has.
    pub fn in_font() -> NameField {
        NameField { in_font: true, ..NameField::default() }
    }

    /// Empties the field and asks for the cursor, for the next glyph.
    pub fn again(&mut self) {
        self.typed.clear();
        self.cursor = Cursor::default();
    }

    /// Offers every glyph but `name`, as a letter can't be a part of itself.
    pub fn leave_out(&mut self, name: Option<String>) {
        if self.but != name {
            self.of = None;
            self.but = name;
        }
    }

    /// The glyphs that are taken now, in their order; none while the list is still for other words.
    pub fn named(&self) -> Vec<Named> {
        if self.words != self.typed.trim() {
            return Vec::new();
        }
        let Some(row) = self.rows.get(self.chosen) else { return Vec::new() };
        self.before.iter().chain(&row.glyphs).cloned().collect()
    }

    /// Whether the font lacks one of the glyphs that are taken now.
    pub fn adds(&self) -> bool {
        self.named().iter().any(|glyph| !glyph.in_font)
    }

    /// Draws the field and the list that fills the rest of a dialog; `true` when a row was double-clicked.
    pub fn show(&mut self, ui: &mut Ui, cx: &Cx<'_>) -> bool {
        let gray = if self.in_font { "Find Glyph".into() } else { own(EXAMPLES) };
        fields::finding(ui, "Name field", &mut self.typed, gray, &self.cursor, ui.available_width());
        self.read(ui, cx);
        ui.add_space(gap::l());
        let moved = self.keys(ui);
        let rows: Vec<GlyphRow> = self.rows.iter().map(Row::shown).collect();
        let none = !self.typed.trim().is_empty() && self.of.is_some();
        let list = GlyphRows::new(&rows).seen(SEEN).empty(if none { "No glyph found" } else { "" });
        let Some(picked) = list.pick(ui, Drawn::of(cx), self.chosen, moved) else { return false };
        self.chosen = picked.at;
        picked.twice
    }

    /// Reads the words of another field, one that takes more than names, and keeps those rows that are no names in it.
    pub fn follow(&mut self, ui: &Ui, cx: &Cx<'_>, typed: &str) {
        if self.typed != typed {
            typed.clone_into(&mut self.typed);
        }
        self.read(ui, cx);
    }

    /// The glyph several plain words describe best, such as `small a`; `None` when they are names or describe nothing.
    pub fn described(&self) -> Option<&str> {
        let plain = self.typed_at.is_none() && self.before.is_empty() && self.typed.split_whitespace().nth(1).is_some();
        let row = self.rows.first().filter(|_| plain && self.words == self.typed.trim())?;
        row.glyphs.first().map(|glyph| glyph.name.as_str())
    }

    /// The first glyphs that fit the words read with [`NameField::follow`], besides those they name.
    pub fn suggestions(&self) -> Vec<Suggestion> {
        let others = self.rows.iter().enumerate().filter(|(at, _)| Some(*at) != self.typed_at);
        let rows = others.skip(usize::from(self.described().is_some())).map(|(_, row)| row).take(SUGGESTED);
        rows.map(|row| Suggestion { name: row.name(), about: row.about(), code: row.code.clone(), character: row.character, in_font: !row.missing() })
            .collect()
    }

    /// The text with the name of a suggestion in the place of the words that found it.
    pub fn with(&self, suggestion: &str) -> String {
        let before = self.before.iter().map(|glyph| glyph.name.as_str());
        before.chain([suggestion]).collect::<Vec<_>>().join(" ")
    }

    /// The same in a popover, with a list of a fixed height; `true` also when Return was pressed.
    fn show_in_popover(&mut self, ui: &mut Ui, cx: &Cx<'_>) -> bool {
        ui.set_width(POPOVER.x);
        let field = TextField::search(t("Name field").to_owned(), Bind::bound(&mut self.typed))
            .placeholder(t("Find Glyph").to_owned())
            .id_salt("Name field")
            .sizing(Sizing::FillWidth)
            .limit(MOST)
            .default_stop()
            .show(ui);
        glyphcraft_kit::controls::holds_nothing(ui, field.response.id);
        self.read(ui, cx);
        ui.add_space(gap::s());
        let moved = self.keys(ui);
        let (area, _) = ui.allocate_exact_size(POPOVER, Sense::hover());
        let mut inner = ui.new_child(UiBuilder::new().id_salt("list").max_rect(area).layout(way::layout(Layout::top_down(Align::Min))));
        let taken = self.has_words(&mut inner) && self.list(&mut inner, cx, ScrollArea::vertical().auto_shrink(false), size::row(ROW), moved);
        (taken || field.submitted) && !self.named().is_empty()
    }

    /// Whether there are rows; otherwise says why not.
    fn has_words(&self, ui: &mut Ui) -> bool {
        let said = if self.typed.trim().is_empty() {
            own(EXAMPLES)
        } else if self.rows.is_empty() && self.of.is_some() {
            "No glyph found".into()
        } else {
            return !self.rows.is_empty();
        };
        let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), size::control()), Sense::hover());
        words(ui, rect.shrink2(vec2(gap::s(), 0.0)), said, Look::of(ui).quiet);
        false
    }

    /// Asks for what fits the words, and makes the rows when the answer is another.
    fn read(&mut self, ui: &Ui, cx: &Cx<'_>) {
        let typed = self.typed.trim();
        if typed.is_empty() {
            (self.of, self.chosen) = (None, 0);
            self.words.clear();
            self.rows.clear();
            self.before.clear();
            self.typed_at = None;
            return;
        }
        // The engine takes bytes, the field letters.
        let mut end = typed.len().min(MOST);
        while !typed.is_char_boundary(end) {
            end = end.saturating_sub(1);
        }
        let query = typed.get(..end).unwrap_or_default();
        let Some(answer) = self.asked.get(ui, cx, "glyph.find", &json!({ "query": query, "inFont": self.in_font })) else { return };
        if self.of.as_ref().is_some_and(|of| Rc::ptr_eq(of, &answer.value)) {
            return;
        }
        let list = |key: &str| answer.get(key).and_then(Value::as_array).map_or(&[][..], Vec::as_slice);
        self.before = list("before").iter().filter_map(named).collect();
        let typed_row = Row::typed(list("typed"));
        self.rows = list("results").iter().filter_map(Row::of).collect();
        if let Some(but) = &self.but {
            self.rows.retain(|row| row.glyphs.iter().all(|glyph| glyph.name != *but));
        }
        self.typed_at = typed_row.map(|row| {
            let at = if row.glyphs.len() > 1 { self.rows.len() } else { 0 };
            self.rows.insert(at, row);
            at
        });
        if answer.asked.get("query").and_then(Value::as_str) == Some(query) {
            typed.clone_into(&mut self.words);
        }
        self.chosen = 0;
        self.of = Some(answer.value);
    }

    /// The arrow keys move in the list while the cursor stays in the field; `true` when they did.
    fn keys(&mut self, ui: &Ui) -> bool {
        if !fresh(ui) {
            return false;
        }
        let (down, up) = ui.input(|input| (input.key_pressed(Key::ArrowDown), input.key_pressed(Key::ArrowUp)));
        if down {
            self.chosen = self.chosen.saturating_add(1).min(self.rows.len().saturating_sub(1));
        }
        if up {
            self.chosen = self.chosen.saturating_sub(1);
        }
        down || up
    }

    fn list(&mut self, ui: &mut Ui, cx: &Cx<'_>, list: ScrollArea, height: f32, moved: bool) -> bool {
        let Some((doc, master)) = cx.doc().zip(cx.master()) else { return false };
        let mut taken = false;
        ui.spacing_mut().item_spacing.y = 0.0;
        list.show(ui, |ui| {
            for (at, row) in self.rows.iter().enumerate() {
                let (rect, response) = list_row(ui, ("found", at), at == self.chosen, height);
                let name = row.name();
                response.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, at == self.chosen, &name));
                if moved && at == self.chosen {
                    response.scroll_to_me(None);
                }
                if response.clicked() {
                    self.chosen = at;
                }
                taken |= response.double_clicked();
                if !ui.is_rect_visible(rect) {
                    continue;
                }
                row.paint(ui, rect, cx, doc, master);
            }
        });
        taken
    }
}

/// A magnifier beside a field that takes the name of one glyph of the font: it opens the name field in a popover.
#[derive(Default)]
pub struct NameButton {
    open: Option<(Pos2, NameField)>,
}

impl NameButton {
    /// Draws the button, and the popover while it is open; gives the name that was taken.
    pub fn show(&mut self, ui: &mut Ui, cx: &Cx<'_>, enabled: bool) -> Option<String> {
        self.show_as(ui, cx, "search", "Find Glyph", enabled)
    }

    /// The same behind another button, such as **+**.
    pub fn show_as<'l>(&mut self, ui: &mut Ui, cx: &Cx<'_>, icon: &str, tip: impl Into<Label<'l>>, enabled: bool) -> Option<String> {
        let button = icon_control(ui, icon, tip, enabled);
        if button.clicked() {
            self.open = Some((Way::of(button.rect).pos(button.rect.left_bottom()) + vec2(0.0, gap::xs()), NameField::in_font()));
        }
        let (at, field) = self.open.as_mut()?;
        let (mut open, mut taken) = (true, false);
        let _ = Popover::new(t("Find Glyph").to_owned(), Bind::bound(&mut open)).at_point(*at).id_salt("name-field").show(ui, |ui, _| {
            taken |= field.show_in_popover(ui, cx);
        });
        let name = Some(taken).filter(|taken| *taken).and_then(|_| field.named().into_iter().next()).map(|glyph| glyph.name);
        if taken || !open {
            self.open = None;
        }
        name
    }
}

/// The small picture of a glyph in a list: its drawing, or its character in gray while it has none.
pub fn picture(ui: &Ui, place: Rect, letters: &Letters, doc: &DocState, glyph: &str, master: &str, character: Option<char>) {
    let look = Look::of(ui);
    let empty = letters.outline(doc, glyph, master).is_none_or(|path| path.elements().is_empty());
    match character.filter(|_| empty) {
        Some(character) => {
            stand_in(ui, place, place.height() * 0.6, character, look.pale, Some(&doc.font));
        }
        None => whole_glyph(ui.painter(), Drawn { letters, doc, master }, glyph, place, look.ink),
    }
}

/// Adds `glyphs`, the names of glyphs of the font, to the drawing of the open background: the zero point of the first at `at`,
/// the others beside it, `after` being the glyph before them. They are selected then. The reply of the command.
pub fn add_behind(
    session: &mut Session,
    desk: &mut Desk,
    stand: &Stand,
    into: &Behind,
    glyphs: &[String],
    at: [f64; 2],
    after: Option<&str>,
) -> Result<Value, String> {
    let mut params = json!({ "glyph": into.glyph, "layer": into.layer, "components": glyphs, "at": at, "after": after });
    into.side(&mut params);
    let reply = session.execute("glyph.addComponent", &params).map_err(|e| plain(&e))?;
    if let Front::Tab(id) = stand.front
        && let Some(tab) = desk.tab_mut(id)
    {
        tab.selection.clear();
        let shapes = reply.get("shapes").and_then(Value::as_array).into_iter().flatten();
        tab.selection.shapes.extend(shapes.filter_map(Value::as_u64).filter_map(|at| usize::try_from(at).ok()));
    }
    Ok(reply)
}

/// The background that is open: whose letter, which layer, and whether it is the one the layer holds or the mask of
/// a picture.
#[derive(Clone)]
pub struct Behind {
    pub glyph: String,
    pub layer: String,
    pub side: LayerSide,
}

impl Behind {
    pub fn open(cx: &Cx<'_>) -> Option<Behind> {
        cx.tab()?.open_place()?;
        cx.background_open().then(|| Some(Behind { glyph: cx.letter()?.to_owned(), layer: cx.layer()?.to_owned(), side: cx.side() }))?
    }

    /// Says in the parameters of a command which side it is about.
    pub fn side(&self, params: &mut Value) {
        if let Some(map) = params.as_object_mut().filter(|_| !self.side.is_outline()) {
            map.insert("side".to_owned(), json!(self.side.as_str()));
        }
    }
}

/// Puts glyphs into the open background, those the font lacks into the font first. `at` is where the first one's zero point goes.
pub fn put_behind(cx: &Cx<'_>, glyphs: Vec<Named>, at: [f64; 2]) {
    let Some(into) = Behind::open(cx) else { return };
    cx.work(move |session, desk, stand| {
        let missing: Vec<&str> = glyphs.iter().filter(|glyph| !glyph.in_font).map(|glyph| glyph.name.as_str()).collect();
        if !missing.is_empty()
            && let Err(e) = session.execute("glyph.addGlyphs", &json!({ "text": missing.join(" "), "onExisting": "keep" }))
        {
            return Some(plain(&e));
        }
        let names: Vec<String> = glyphs.into_iter().map(|glyph| glyph.name).collect();
        add_behind(session, desk, stand, &into, &names, at, None).err()
    });
}

/// Puts glyphs into the line: at the cursor while one types, else the first in the place of the open letter and the others
/// after it. Those the font lacks are added to it first.
pub fn put(cx: &Cx<'_>, glyphs: Vec<Named>) {
    enter_line(cx, glyphs, true);
}

/// The same behind what [`put`] put there last: at the cursor also while one draws, so that the open letter stays.
pub fn put_next(cx: &Cx<'_>, glyphs: Vec<Named>) {
    enter_line(cx, glyphs, false);
}

fn enter_line(cx: &Cx<'_>, glyphs: Vec<Named>, in_place: bool) {
    if cx.tab().is_some_and(|tab| tab.open_place().is_some()) && cx.background_open() {
        put_behind(cx, glyphs, [0.0, 0.0]);
        return;
    }
    let typing = cx.tool() == Tool::Text;
    cx.work(move |session, desk, stand| {
        let missing: Vec<&str> = glyphs.iter().filter(|glyph| !glyph.in_font).map(|glyph| glyph.name.as_str()).collect();
        if !missing.is_empty()
            && let Err(e) = session.execute("glyph.addGlyphs", &json!({ "text": missing.join(" "), "onExisting": "keep" }))
        {
            return Some(plain(&e));
        }
        let Front::Tab(id) = stand.front else { return None };
        let tab = desk.tab_mut(id)?;
        let open = tab.open_place().filter(|_| !typing && in_place);
        if missing.is_empty() && open.is_some() {
            // One step, also with several glyphs.
            tab.exchange(|tab| put_in(tab, open, glyphs));
        } else {
            put_in(tab, open, glyphs);
        }
        None
    });
}

/// The first of `glyphs` in the place of the letter `open`, the others behind it; without one, all at the cursor.
fn put_in(tab: &mut Tab, open: Option<Place>, glyphs: Vec<Named>) {
    let mut rest = glyphs.into_iter();
    if let Some(open) = open
        && let Some(first) = rest.next()
    {
        // Undo that takes the glyph out of the font puts the letter back that stood here.
        tab.replace(open, first.name, !first.in_font);
        tab.set_caret(Caret { line: open.line, at: open.letter.saturating_add(1) });
    }
    for glyph in rest {
        let at = tab.caret();
        if glyph.in_font {
            tab.insert([glyph.name]);
        } else {
            // Undo takes the glyph out of the font and out of the line.
            tab.insert_added(Place { line: at.line, letter: at.at }, glyph.name);
            tab.set_caret(Caret { at: at.at.saturating_add(1), ..at });
        }
    }
    // A tab without an open letter opens one.
    tab.insert([]);
}
