//! Make Ligature on the canvas: which letters side by side can be joined, the commands that join them, the menu of a right
//! click, and what undo brings back (`docs/ui-canvas.md` › Ligatures). The section of Properties is
//! `places::properties::ligature`.
//!
//! The engine makes the glyph and its rule in one step. The feature of the line belongs to the text and is no step of the font,
//! so it goes on with that step here, and off again when the step is taken back.

use std::ops::Range;
use std::rc::Rc;
use std::sync::Arc;

use craft::ui::runtime::commands::CommandRef;
use craft::ui::runtime::env::Env;
use egui::{Response, Ui};
use glyphcraft_engine::cmd::ligature::{FEATURES, MAX_LETTERS};
use glyphcraft_engine::model::Shape;
use glyphcraft_textlayout::Item;
use serde_json::{Value, json};

use super::lay::{Letter, Line};
use super::outline::spot_at;
use super::texts::{Look, Spot, TextId};
use super::{Canvas, Edit, font_step, item, typing};
use crate::app::GlyphCraftApp;
use crate::places::PlaceCx;
use crate::places::kit::Icon;
use crate::places::kit::panel::{MenuRow, context_menu};
use crate::places::shared::doc::Doc;
use crate::places::shared::order::Kind;
use crate::shell::commands::{Module, UiCommand};

/// The question that makes one ([`crate::places::Place::answer`]).
pub const TAG: &str = "ligature";
/// The question that moves one to another feature.
pub const MOVED: &str = "ligatureFeature";

/// Joins the selected letters, or the held one with the next one.
pub const MAKE: &str = "places.makeLigature";
/// Joins the held letter with the one before it.
pub const WITH_PREVIOUS: &str = "places.makeLigatureWithPrevious";

/// Turns the linked parts of the held letter into outlines.
const DECOMPOSE: &str = "glyph.decomposeGlyph";

pub const MODULE: Module = Module { commands: COMMANDS, run };

const COMMANDS: &[UiCommand] = &[
    UiCommand {
        id: MAKE,
        label: "Make Ligature",
        menu: &["Glyph"],
        shortcut: None,
        params: "{} makes a ligature of the letters side by side that are selected in Edit: a range with Text, the pair with Kerning, else the held letter and the next one, or the one before it at the end of a line. The new glyph stands in their place and is held, and its feature goes on in this line. A ligature the font has is shown the same way. Refused when no such letters are selected and while Edit does not show",
    },
    UiCommand {
        id: WITH_PREVIOUS,
        label: "Make Ligature with Previous Letter",
        menu: &[],
        shortcut: None,
        params: "{} as places.makeLigature, of the held letter and the one before it",
    },
];

craft::ui::words! {
    /// The words about ligatures in Edit and in Properties.
    pub struct LigatureWords {
        ligature: "glyphcraftLigature.ligature" = "Ligature";
        make: "glyphcraftLigature.make" = "Make Ligature";
        /// The row of a menu; {letters} are those it joins.
        make_of: template "glyphcraftLigature.makeOf" = "Make Ligature {letters}";
        /// What a right click on a text opens.
        menu: "glyphcraftLigature.menu" = "Letters";
        from: "glyphcraftLigature.from" = "From";
        feature: "glyphcraftLigature.feature" = "Feature";
        in_line: "glyphcraftLigature.inLine" = "In line";
        select: "glyphcraftLigature.select" = "Select letters side by side";
        space: "glyphcraftLigature.space" = "A space can't be part of a ligature";
        accent: "glyphcraftLigature.accent" = "An accent alone can't be part of a ligature";
        lacks: "glyphcraftLigature.lacks" = "Add the missing letters first";
        many: "glyphcraftLigature.many" = "A ligature joins at most 16 letters";
    }
}

/// Why the selected letters make no ligature.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Why {
    Select,
    Space,
    Accent,
    Lacks,
    /// More than [`MAX_LETTERS`].
    Many,
}

impl Why {
    pub fn text(self, words: &LigatureWords) -> &str {
        match self {
            Why::Select => words.select.as_str(),
            Why::Space => words.space.as_str(),
            Why::Accent => words.accent.as_str(),
            Why::Lacks => words.lacks.as_str(),
            Why::Many => words.many.as_str(),
        }
    }
}

/// Letters side by side on one line, as they show and in the order one reads.
#[derive(Clone, Debug, PartialEq)]
pub struct Span {
    pub text: TextId,
    pub row: usize,
    pub items: Range<usize>,
    pub letters: Vec<Arc<str>>,
}

impl Span {
    fn of(doc: &Doc, line: &Line, items: Range<usize>) -> Result<Span, Why> {
        let taken = |l: &&Letter| !l.is_around() && l.items.start < items.end && l.items.end > items.start;
        let mut some: Vec<&Letter> = line.letters.iter().filter(taken).collect();
        if some.iter().any(|l| l.missing.is_some() || l.name.is_empty()) {
            return Err(Why::Lacks);
        }
        // One that hangs on no letter is an accent alone too.
        let mark = |l: &&Letter| l.on.is_some() || doc.order.entry(&l.name).is_some_and(|entry| entry.kind == Kind::Mark);
        if some.iter().any(mark) {
            return Err(Why::Accent);
        }
        if some.first().is_some_and(|l| l.to_left) {
            some.reverse();
        }
        // Letters of one item stay in their order.
        some.sort_by_key(|l| l.items.start);
        let spaces = |l: &&Letter| {
            let glyph = doc.font.glyph(&l.name);
            glyph.is_some_and(|g| g.unicodes.iter().any(|code| char::from_u32(*code).is_some_and(char::is_whitespace)))
        };
        if some.iter().any(spaces) {
            return Err(Why::Space);
        }
        let (Some(first), Some(last)) = (some.first(), some.last()) else { return Err(Why::Select) };
        let items = first.items.start..last.items.end;
        Ok(Span { text: line.text, row: line.row, items, letters: some.iter().map(|l| Arc::clone(&l.name)).collect() })
    }

    fn joins(self) -> Result<Span, Why> {
        match self.letters.len() {
            0 | 1 => Err(Why::Select),
            2..=MAX_LETTERS => Ok(self),
            _ => Err(Why::Many),
        }
    }
}

/// What the menus outside the canvas say of the two commands.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Offers {
    /// The row of [`MAKE`], with the letters it joins.
    make: Option<String>,
    /// The row of [`WITH_PREVIOUS`], where [`MAKE`] takes the next letter.
    previous: Option<String>,
}

/// The row of the command `id` in the right click on a letter; `None` where there is nothing to join.
pub fn row(app: &GlyphCraftApp, id: &str) -> Option<String> {
    app.places.as_ref().filter(|places| places.docks())?;
    let offers = &app.view.ligatures;
    match id {
        MAKE => offers.make.clone(),
        WITH_PREVIOUS => offers.previous.clone(),
        _ => None,
    }
}

/// Why the row of [`MAKE`] in a menu is off.
pub fn lacks(app: &GlyphCraftApp) -> Option<&'static str> {
    if !app.places.as_ref().is_some_and(|places| places.docks()) {
        return Some("select letters side by side in Edit first");
    }
    app.view.ligatures.make.is_none().then_some("select letters side by side first")
}

fn run(app: &mut GlyphCraftApp, command: &craft::ui::runtime::commands::CommandRef) -> Result<(), String> {
    let with = match command.id.as_str() {
        MAKE => "next",
        WITH_PREVIOUS => "previous",
        other => return Err(format!("unknown command {other}")),
    };
    crate::places::commands::in_edit(app, &json!({ "ligature": with }))
}

/// The letters one asked to join, until the engine has done it.
struct Asked {
    span: Span,
    before: Before,
    /// The font's newest step.
    step: u64,
}

/// What stood in a line before its letters were joined, or changed into another form.
pub(super) struct Before {
    pub button: &'static str,
    pub held: Option<Spot>,
    /// The caret and the other end of the range of letters.
    pub range: Option<(usize, usize)>,
    pub features: Vec<String>,
}

/// Most ligatures and alternates whose undo gives a line its letters back.
const MAX_MADE: usize = 100;

/// A ligature a step made, or an alternate ([`super::alternate`]).
pub(super) struct Made {
    pub font: u64,
    pub span: Span,
    /// What stood in the line at `span`.
    pub items: Vec<Item>,
    /// The letters that took its place, where a ligature or an alternate of the span stood in the line by itself.
    pub instead: Option<Vec<Item>>,
    pub before: Before,
    pub step: u64,
    /// The features of the line with that of the new glyph.
    pub features: Vec<String>,
    /// The step is taken back.
    pub undone: bool,
}

impl Made {
    /// What the line holds while the ligature shows.
    fn shown(&self) -> &[Item] {
        self.instead.as_deref().unwrap_or(&self.items)
    }
}

/// What Edit keeps of all this.
#[derive(Default)]
pub struct Ligatures {
    asked: Option<Asked>,
    /// The last right click with a tool that draws was on a letter, whose menu may still be open.
    menu: bool,
    /// The last ones, oldest first.
    pub(super) made: Vec<Made>,
    /// The alternate in a line that is not laid out with it yet.
    pub(super) doubt: Option<super::alternate::Doubt>,
}

impl Canvas {
    fn line_of(&self, text: TextId, row: usize) -> Option<&Line> {
        self.laid.lines.iter().find(|line| line.text == text && line.row == row)
    }

    /// The letters of `items` of a text, where they are on one line.
    pub fn span(&self, doc: &Doc, id: TextId, items: Range<usize>) -> Result<Span, Why> {
        let text = self.texts().get(id).ok_or(Why::Select)?;
        let row = text.row_of(items.start);
        if items.is_empty() || text.row_of(items.end) != row {
            return Err(Why::Select);
        }
        Span::of(doc, self.line_of(id, row).ok_or(Why::Select)?, items)
    }

    /// How the letters of `span` are called in a menu: `tto`, or their names where one has no character. A ligature goes by the
    /// letters it joins.
    fn called(&self, doc: &Doc, span: &Span) -> String {
        let line = self.line_of(span.text, span.row);
        let items = self.texts().get(span.text).map_or(&[][..], |text| text.items.items());
        // The letters that stand in the text where the line shows `name`.
        let typed = |name: &Arc<str>| -> Option<Vec<Arc<str>>> {
            let there = |l: &&Letter| l.name == *name && l.items.start >= span.items.start && l.items.end <= span.items.end;
            let letter = line?.letters.iter().find(there)?;
            let name_of = |item: &Item| if let Item::Glyph { name, .. } = item { Some(Arc::clone(name)) } else { None };
            items.get(letter.items.clone())?.iter().map(name_of).collect()
        };
        let by_name = |name: &str| name.split('.').next().unwrap_or_default().split('_').map(Arc::from).collect::<Vec<Arc<str>>>();
        let is_one = |text: &String| text.chars().count() == 1;
        let characters = |letters: Vec<Arc<str>>| {
            let some: Vec<String> = letters.iter().map(|name| doc.show(name)).collect();
            (some.len() > 1 && some.iter().all(is_one)).then(|| some.concat())
        };
        let mut short = true;
        let mut shown = Vec::new();
        for name in &span.letters {
            let whole = doc.show(name);
            let one = Some(whole.clone()).filter(is_one).or_else(|| typed(name).and_then(characters)).or_else(|| characters(by_name(name)));
            short &= one.is_some();
            shown.push(one.unwrap_or(whole));
        }
        shown.join(if short { "" } else { " " })
    }

    /// The held letter with the one after it in the order one reads, and with the one before it.
    fn beside(&self, doc: &Doc) -> [Option<Span>; 2] {
        let Some((line, held)) = self.held().filter(|(_, letter)| letter.on.is_none()) else { return [None, None] };
        let stands = |l: &&Letter| l.on.is_none() && !l.is_around();
        let next = line.letters.iter().filter(stands).find(|l| l.items.start == held.items.end);
        let previous = line.letters.iter().filter(stands).find(|l| l.items.end == held.items.start);
        let with = |items: Range<usize>| Span::of(doc, line, items).and_then(Span::joins).ok();
        [next.and_then(|l| with(held.items.start..l.items.end)), previous.and_then(|l| with(l.items.start..held.items.end))]
    }

    /// The held letter among those of its line, in the order one reads, without the marks on letters. One the font lacks has an
    /// empty name.
    pub fn held_among(&self) -> Option<(Vec<Arc<str>>, usize)> {
        let (line, held) = self.held()?;
        let mut some: Vec<&Letter> = line.letters.iter().filter(|l| l.on.is_none() && !l.is_around()).collect();
        if held.to_left {
            some.reverse();
        }
        some.sort_by_key(|l| l.items.start);
        let at = some.iter().position(|l| std::ptr::eq(*l, held))?;
        Some((some.iter().map(|l| Arc::clone(&l.name)).collect(), at))
    }

    /// Whether the held letter has linked parts in some master.
    fn held_is_built(&self, doc: &Doc) -> bool {
        let glyph = self.held().and_then(|(_, letter)| doc.font.glyph(&letter.name));
        glyph.is_some_and(|glyph| glyph.layers.iter().any(|layer| layer.shapes.iter().any(|shape| matches!(shape, Shape::Component(_)))))
    }

    /// The text and the line of the held letter.
    pub fn held_row(&self) -> Option<(TextId, usize)> {
        self.held().map(|(line, _)| (line.text, line.row))
    }

    /// The features of a line of a text.
    pub fn features_of(&self, (text, row): (TextId, usize)) -> &[String] {
        self.texts().get(text).map_or(&[], |text| text.features_of(row))
    }

    /// Gives a line other features. What one has in hand stays where it is on the screen.
    pub fn set_features(&mut self, id: TextId, row: usize, features: Vec<String>, cx: &mut PlaceCx<'_>) {
        self.look(id, Look::Features(row, features), cx);
    }

    /// Gives the line of the held letter other features, which may join that letter with others, take it apart or give it another
    /// form: the place before it stays.
    pub fn switch_features(&mut self, (id, row): (TextId, usize), features: Vec<String>, cx: &mut PlaceCx<'_>) {
        let before = self.held().filter(|(line, _)| (line.text, line.row) == (id, row)).map(|(_, letter)| letter.items.start);
        if let Some(start) = before {
            self.stay_before((id, row), start);
        }
        self.set_features(id, row, features, cx);
    }

    /// Whether `items` stand from the item `start` of a text on, in its line `row`.
    fn stands(&self, (id, row): (TextId, usize), start: usize, items: &[Item]) -> bool {
        let there =
            |text: &super::texts::Text| text.row_of(start) == row && text.items.items().get(start..).is_some_and(|rest| rest.starts_with(items));
        self.texts().get(id).is_some_and(there)
    }

    /// Puts `new` in the place of the items `range` of a text. It belongs to a step of the font and is none of the texts.
    pub(super) fn put_instead(&mut self, id: TextId, range: Range<usize>, new: Vec<Item>, cx: &mut PlaceCx<'_>) {
        self.look(id, Look::Instead(range, new), cx);
    }

    /// A ligature that was put at the place `item` of a text has its feature on in that line.
    pub(super) fn brings(&mut self, id: TextId, item: usize, name: &str, cx: &mut PlaceCx<'_>) {
        let reply = cx.query("glyph.ligature", &json!({ "glyph": name })).unwrap_or_default();
        let Some(tag) = reply.get("ligature").and_then(|it| it.get("feature")).and_then(Value::as_str) else { return };
        // A fraction is made by frac, which would change every figure of the line.
        if !FEATURES.contains(&tag) {
            return;
        }
        let Some(row) = self.texts().get(id).map(|text| text.row_of(item)) else { return };
        let now = self.features_of((id, row)).to_vec();
        if !is_on(&now, tag) {
            self.set_features(id, row, with(&now, tag, true), cx);
        }
    }

    /// Switches `tag` on in the line of the held letter.
    pub fn feature_on(&mut self, tag: &str, cx: &mut PlaceCx<'_>) {
        let Some((id, row)) = self.held().map(|(line, _)| (line.text, line.row)) else { return };
        let Some(now) = self.texts().get(id).map(|text| text.features_of(row).to_vec()) else { return };
        if !is_on(&now, tag) {
            self.set_features(id, row, with(&now, tag, true), cx);
        }
    }
}

/// The tag of a feature as a text holds it: `-liga`, `aalt=2`.
fn tag_of(feature: &str) -> &str {
    feature.strip_prefix('-').unwrap_or(feature).split('=').next().unwrap_or_default()
}

/// Whether `tag` is on in a text with these features.
pub fn is_on(features: &[String], tag: &str) -> bool {
    match features.iter().rev().find(|feature| tag_of(feature) == tag) {
        Some(feature) => !feature.starts_with('-') && !feature.ends_with("=0"),
        None => crate::places::proof::effects::default_on(tag),
    }
}

/// `features` with `tag` on or off. What is as it would be by itself is not written down.
pub fn with(features: &[String], tag: &str, on: bool) -> Vec<String> {
    let mut out: Vec<String> = features.iter().filter(|feature| tag_of(feature) != tag).cloned().collect();
    if on != crate::places::proof::effects::default_on(tag) {
        out.push(if on { tag.to_string() } else { format!("-{tag}") });
    }
    out
}

impl Edit {
    /// The letters [`MAKE`] joins, and those of [`WITH_PREVIOUS`] where these are others.
    fn to_join(&self, doc: &Doc) -> (Result<Span, Why>, Option<Span>) {
        if let Some((text, items)) = self.tool_on().and_then(|tool| tool.letters(&self.canvas)) {
            return (self.canvas.span(doc, text, items).and_then(Span::joins), None);
        }
        if !self.draws_letters() {
            return (Err(Why::Select), None);
        }
        match self.canvas.beside(doc) {
            [Some(next), previous] => (Ok(next), previous),
            [None, Some(previous)] => (Ok(previous), None),
            [None, None] => (Err(Why::Select), None),
        }
    }

    /// Tells the menus what there is to join.
    pub(super) fn offer_ligatures(&self, ui: &Ui, cx: &mut PlaceCx<'_>) {
        let doc = Rc::clone(&cx.view.doc);
        let (make, previous) = self.to_join(&doc);
        let words = Env::of(ui).words::<LigatureWords>();
        let row = |span: &Span| words.make_of.fill(&[("letters", &self.canvas.called(&doc, span))]);
        let offers = Offers { make: make.ok().as_ref().map(row), previous: previous.as_ref().map(row) };
        let now = &mut cx.old_window().view.ligatures;
        if *now != offers {
            *now = offers;
        }
    }

    /// The menu of a right click on letters. With a tool that draws, the drawing has a menu of its own (`draws`); this one is for
    /// the letters it can't draw, such as those that are too small, and the right click holds the letter as a click does.
    pub(super) fn letters_menu(&mut self, ui: &mut Ui, paper: &Response, draws: bool, cx: &mut PlaceCx<'_>) {
        if self.draws_letters() {
            // A letter that is large enough is drawn from the next pass on: its menu stays open all the same.
            // The menu hangs on any right click over the canvas, so one on the drawing or on another menu ends it.
            if paper.secondary_clicked() || ui.input(|i| i.pointer.secondary_released()) {
                self.ligatures.menu = paper.secondary_clicked() && !draws && self.hold_under_pointer(ui, cx);
            }
            if !self.ligatures.menu {
                return;
            }
        } else if !self.tool_on().is_some_and(|tool| tool.takes_letters()) {
            return;
        }
        let doc = Rc::clone(&cx.view.doc);
        let words = Env::of(ui).words::<LigatureWords>();
        let named = |id, span: &Span| MenuRow::new(id, words.make_of.fill(&[("letters", &self.canvas.called(&doc, span))])).icon(Icon::Joined);
        let (make, previous) = self.to_join(&doc);
        let make = match &make {
            Ok(span) => named(MAKE, span),
            Err(why) => MenuRow::new(MAKE, words.make.as_str()).off_for(Some(why.text(&words).to_string())).icon(Icon::Joined),
        };
        let decompose = (self.draws_letters() && self.canvas.held_is_built(&doc))
            .then(|| MenuRow::new(DECOMPOSE, cx.old_window().tongue.command(DECOMPOSE, "Decompose Glyph")).icon(Icon::Decompose));
        let previous = previous.as_ref().map(|span| named(WITH_PREVIOUS, span));
        let rows: Vec<MenuRow> = std::iter::once(make).chain(previous).chain(decompose).collect();
        match context_menu(ui, paper, words.menu.as_str(), &rows) {
            Some(MAKE) => self.make_ligature("next", cx),
            Some(WITH_PREVIOUS) => self.make_ligature("previous", cx),
            Some(DECOMPOSE) => cx.fire(CommandRef::new(DECOMPOSE)),
            _ => {}
        }
    }

    /// Holds the letter under the pointer. `false` where there is none.
    fn hold_under_pointer(&mut self, ui: &Ui, cx: &mut PlaceCx<'_>) -> bool {
        let Some(at) = ui.input(|i| i.pointer.latest_pos()) else { return false };
        if self.canvas.is_covered(at) || self.canvas.is_beside(at) {
            return false;
        }
        let Some(spot) = self.canvas.hit(at).and_then(|hit| spot_at(&hit, &self.canvas, true)) else { return false };
        if self.canvas.held_spot() != Some(spot) {
            self.canvas.hold_pressed(spot, cx);
        }
        true
    }

    /// Asks the engine for the ligature of the selected letters.
    pub(super) fn make_ligature(&mut self, which: &str, cx: &mut PlaceCx<'_>) {
        let doc = Rc::clone(&cx.view.doc);
        let (make, previous) = self.to_join(&doc);
        let words = cx.old_window().tongue.words::<LigatureWords>();
        let span = if which == "previous" { previous.map_or(make, Ok) } else { make };
        let span = match span {
            Ok(span) => span,
            Err(why) => return cx.say(why.text(&words).to_string()),
        };
        self.join(span, cx);
    }

    /// Asks the engine for the ligature of `span`.
    fn join(&mut self, span: Span, cx: &mut PlaceCx<'_>) {
        let Some(text) = self.canvas.texts().get(span.text) else { return };
        let selected = text.items.selection();
        let caret = text.items.cursor();
        let range = (!selected.is_empty() && self.tool_on().is_some_and(|tool| tool.types()))
            .then_some((caret, if caret == selected.start { selected.end } else { selected.start }));
        let before = Before { button: self.button, held: self.canvas.held_spot(), range, features: text.features_of(span.row).to_vec() };
        let step = font_step(cx);
        let letters: Vec<&str> = span.letters.iter().map(|name| &**name).collect();
        cx.ask(TAG, "glyph.makeLigature", json!({ "letters": letters }));
        self.ligatures.asked = Some(Asked { span, before, step });
    }

    /// The engine made the ligature, or found it: it stands in the place of its letters and is held.
    pub(super) fn ligature_answer(&mut self, out: &Result<Value, String>, cx: &mut PlaceCx<'_>) {
        let Some(Asked { span, before, step: asked }) = self.ligatures.asked.take() else { return };
        // A refusal shows at the bottom of the window.
        let Ok(reply) = out else { return };
        let Some(tag) = reply.get("feature").and_then(Value::as_str) else { return };
        let items = self.canvas.texts().get(span.text).and_then(|text| text.items.items().get(span.items.clone())).map(<[Item]>::to_vec);
        let Some(items) = items else { return };
        let features = if is_on(&before.features, tag) { before.features.clone() } else { with(&before.features, tag, true) };
        let step = font_step(cx);
        let letters: Vec<&str> = reply.get("letters").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str).collect();
        // A ligature that stands in the line by itself is no letter to the rule: its letters take its place.
        let apart = |it: &Item| matches!(it, Item::Glyph { name, .. } if span.letters.contains(name) && !letters.contains(&&**name));
        let instead = items.iter().any(apart).then(|| {
            let doc = Rc::clone(&cx.view.doc);
            letters.iter().map(|name| item(&doc, &Arc::from(*name))).collect::<Vec<Item>>()
        });
        let made = Made { font: cx.view.doc.id, span, items, instead, before, step, features, undone: false };
        self.canvas.stay_before((made.span.text, made.span.row), made.span.items.start);
        if let Some(new) = made.instead.clone() {
            let (id, range) = (made.span.text, made.span.items.clone());
            if made.step == asked {
                // Without a step of the font it is one of the texts.
                self.canvas.write(id, range, new, cx);
                self.canvas.rest(cx);
            } else {
                self.canvas.put_instead(id, range, new, cx);
            }
        }
        self.show_ligature(&made, cx);
        // Without a step of the font there is nothing to take back: the feature is switched off in Properties.
        if made.step != asked {
            self.keep_made(made);
        }
    }

    /// Has undo and redo of the step of `made` change its line too.
    pub(super) fn keep_made(&mut self, made: Made) {
        // What was undone before a new step does not come back.
        let kept = &mut self.ligatures.made;
        kept.retain(|other| other.font != made.font || !other.undone);
        if kept.len() >= MAX_MADE {
            kept.remove(0);
        }
        kept.push(made);
    }

    /// The feature of a ligature changed: that one goes on in the line, so that the glyph stays in view.
    pub(super) fn ligature_moved(&mut self, out: &Result<Value, String>, cx: &mut PlaceCx<'_>) {
        if let Some(tag) = out.as_ref().ok().and_then(|reply| reply.get("feature")).and_then(Value::as_str) {
            self.canvas.feature_on(tag, cx);
        }
    }

    pub(super) fn show_ligature(&mut self, made: &Made, cx: &mut PlaceCx<'_>) {
        let Span { text, row, items, .. } = &made.span;
        self.canvas.stay_before((*text, *row), items.start);
        self.canvas.set_features(*text, *row, made.features.clone(), cx);
        if !self.draws_letters() {
            self.choose("select", cx);
        }
        self.canvas.lay(cx);
        self.canvas.hold(Spot { text: *text, item: items.start, nth: 0 }, cx);
    }

    /// Undo of the step that made a ligature gives back the selected letters, the tool and the features of the line; redo shows
    /// the ligature again. `pass`: this one of the main window.
    pub(super) fn follow_ligature(&mut self, pass: u64, cx: &mut PlaceCx<'_>) {
        if self.ligatures.made.is_empty() || cx.changing() {
            return;
        }
        let (font, now) = (cx.view.doc.id, font_step(cx));
        let turned = |made: &Made| made.font == font && if made.undone { now == made.step } else { now < made.step };
        let mut again = false;
        // Of several steps that were taken back at once, the last one first.
        while let Some(at) = self.ligatures.made.iter().rposition(turned) {
            let mut made = self.ligatures.made.remove(at);
            made.undone = !made.undone;
            if self.turn_ligature(&made, cx) {
                again |= !made.undone;
                self.ligatures.made.insert(at, made);
            }
        }
        if again {
            self.canvas.undone_in_line(pass);
        }
    }

    /// Puts the line of `made` as it is with the ligature, or as it was before it once its step is undone. `false` where the line
    /// was written in since.
    pub(super) fn turn_ligature(&mut self, made: &Made, cx: &mut PlaceCx<'_>) -> bool {
        let (id, row, start) = (made.span.text, made.span.row, made.span.items.start);
        // A line that was written in since has other letters there.
        let (now, then) = if made.undone { (made.shown(), &*made.items) } else { (&*made.items, made.shown()) };
        if !self.canvas.stands((id, row), start, now) {
            return false;
        }
        self.canvas.stay_before((id, row), start);
        if made.instead.is_some() {
            self.canvas.put_instead(id, start..start.saturating_add(now.len()), then.to_vec(), cx);
        }
        if !made.undone {
            self.show_ligature(made, cx);
        } else {
            let features = self.canvas.texts().get(id).map(|text| text.features_of(row).to_vec());
            if features.as_ref() == Some(&made.features) {
                self.canvas.set_features(id, row, made.before.features.clone(), cx);
            }
            if self.button != made.before.button && self.draws_letters() {
                self.choose(made.before.button, cx);
            }
            self.canvas.lay(cx);
            match (made.before.range, made.before.held) {
                (Some((caret, anchor)), _) if self.tool_on().is_some_and(|tool| tool.types()) => {
                    typing::put(&mut self.canvas, cx, id, anchor, caret);
                }
                (_, Some(held)) => self.canvas.hold(held, cx),
                _ => {}
            }
        }
        true
    }
}
