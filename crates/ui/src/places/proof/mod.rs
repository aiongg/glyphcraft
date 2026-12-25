//! Proof: pages of the font as they come out on paper, to read and to print. A press on a letter leads to Edit with that
//! letter, to draw it or to space it, and Escape comes back to the same spot.
//!
//! | Module | Holds |
//! |---|---|
//! | [`kinds`] | what one chooses: the page, its text, the paper |
//! | [`texts`] | the sample texts, by language, for what the font has |
//! | [`text_file`] | a text from a file |
//! | [`templates`] | the settings kept under a name |
//! | [`pairs`] | the text of the page Kerning |
//! | [`page`] | the paper: paragraphs, their columns and lines, the letter one presses |
//! | [`styles`] | the styles that show below each other |
//! | [`set`] | a text set in the font with its features, at any weight |
//! | [`colors`] | the letters in their colors |
//! | [`lacking`] | the sign and the words for letters without a picture at a weight |
//! | [`effects`] | what a feature changes, shown in a few letters |
//! | [`pane`] | the right pane: the pages, the settings of the text and of the paper, the features |

pub mod colors;
pub mod effects;
pub mod kinds;
pub mod lacking;
pub mod page;
pub mod pairs;
pub mod pane;
pub mod set;
pub mod styles;
pub mod templates;
pub mod text_file;
pub mod texts;

use std::cell::Cell;
use std::collections::{BTreeMap, HashMap};
use std::rc::Rc;
use std::sync::Arc;

use craft::ui::runtime::commands::CommandRef;
use craft::ui::runtime::env::{Env, WordSet as _};
use egui::{Key, Response, Ui};
use glyphcraft_engine::HistoryEntry;
use glyphcraft_engine::interp_cache::SessionInterpExt as _;
use glyphcraft_model::Font;
use serde_json::{Map, Value, json};

use self::colors::Colors;
use self::effects::Effects;
pub use self::kinds::{Format, Page, Paper, To, Wording};
use self::page::{Block, Mark, Sheet};
use self::set::Shapers;
use self::styles::Styles;
use self::templates::Templates;
use self::text_file::{Landed, TextFile};
use super::features::due::Due;
use super::shared::mine::{Shelf, Texts};
use super::shared::pan::{self, Move, Off};
use super::shared::weights::Weight;
use super::shared::words::{AUTOMATIC, Drawn, Words};
use super::{Parts, Place, PlaceCx, PlaceDef, Press};
use crate::app::plain_text;

craft::ui::words! {
    /// The words of Proof.
    pub struct ProofWords {
        /// The place's name in the bar, and the tab of its pane.
        title: "glyphcraftProof.title" = "Proof";
        menu: "glyphcraftProof.menu" = "Panel Menu";
        template: "glyphcraftProof.template" = "Save as Template…";
        /// The kept templates stand beside each of these three.
        apply_template: "glyphcraftProof.applyTemplate" = "Apply Template";
        replace_template: "glyphcraftProof.replaceTemplate" = "Replace Template";
        delete_template: "glyphcraftProof.deleteTemplate" = "Delete Template";
        compare: "glyphcraftProof.compare" = "Compare with Other Font…";
        previous: "glyphcraftProof.previous" = "Previous Page";
        next: "glyphcraftProof.next" = "Next Page";
        /// Over Edit and its tool Spacing in the menu: where a press on a letter leads.
        opens: "glyphcraftProof.opens" = "Click Opens";
        text_page: "glyphcraftProof.textPage" = "Text page";
        waterfall: "glyphcraftProof.waterfall" = "Waterfall";
        glyphs: "glyphcraftProof.glyphs" = "Glyph table";
        all_styles: "glyphcraftProof.allStyles" = "All Instances";
        kerning: "glyphcraftProof.kerning" = "Kerning";
        languages: "glyphcraftProof.languages" = "Languages";
        text: "glyphcraftProof.text" = "Text";
        samples: "glyphcraftProof.samples" = "Sample texts";
        capitals: "glyphcraftProof.capitals" = "Uppercase and figures";
        letters: "glyphcraftProof.letters" = "Glyphs in words";
        own: "glyphcraftProof.own" = "My texts";
        /// Among My texts: one that is not written yet.
        new_text: "glyphcraftProof.newText" = "New Text";
        file: "glyphcraftProof.file" = "From File…";
        /// The kind of the files in the window of the system that asks for one, and what is said where there is no such window.
        text_files: "glyphcraftProof.textFiles" = "Text files";
        no_window: "glyphcraftProof.noWindow" = "No file window available";
        file_long: "glyphcraftProof.fileLong" = "Text too long: only the beginning shows";
        file_refused: template "glyphcraftProof.fileRefused" = "Text not read: {why}";
        /// `{file}` is the name of a file that is gone or holds something else by now.
        file_lost: template "glyphcraftProof.fileLost" = "Can’t read {file}: the sample text shows instead";
        language: "glyphcraftProof.language" = "Language";
        /// Before the word lists, in the place of the language while the text is Glyphs in words.
        words: "glyphcraftProof.words" = "Words";
        style: "glyphcraftProof.style" = "Instance";
        size: "glyphcraftProof.size" = "Size";
        lead: "glyphcraftProof.lead" = "Line spacing";
        text_field: "glyphcraftProof.textField" = "Text of the page";
        remove: "glyphcraftProof.remove" = "Delete Text";
        removed: "glyphcraftProof.removed" = "Text deleted. Press Undo to restore.";
        /// After Undo brought back a removed text over the one that was typed since.
        aside: "glyphcraftProof.aside" = "The text you typed since is set aside. Press Redo to restore, before you change anything else.";
        /// After a text went out of the font, where this computer has another one in its place.
        other_shows: "glyphcraftProof.otherShows" = "Your other text, kept on this computer, shows now";
        page: "glyphcraftProof.page" = "Page";
        format: "glyphcraftProof.format" = "Format";
        a4: "glyphcraftProof.a4" = "A4";
        a3: "glyphcraftProof.a3" = "A3";
        letter: "glyphcraftProof.letter" = "Letter";
        columns: "glyphcraftProof.columns" = "Columns";
        paper: "glyphcraftProof.paper" = "Paper";
        white: "glyphcraftProof.white" = "White";
        cream: "glyphcraftProof.cream" = "Cream";
        black: "glyphcraftProof.black" = "Black";
        color: "glyphcraftProof.color" = "Color";
        features: "glyphcraftProof.features" = "Features";
        no_features: "glyphcraftProof.noFeatures" = "No optional features";
        reading: "glyphcraftProof.reading" = "Reading features…";
        /// The features that change nothing on the page, folded.
        more: "glyphcraftProof.more" = "More";
        print: "glyphcraftProof.print" = "Print…";
        pdf: "glyphcraftProof.pdf" = "Save as PDF…";
        english: "glyphcraftProof.english" = "English";
        german: "glyphcraftProof.german" = "German";
        vietnamese: "glyphcraftProof.vietnamese" = "Vietnamese";
        greek: "glyphcraftProof.greek" = "Greek";
        russian: "glyphcraftProof.russian" = "Russian";
        hebrew: "glyphcraftProof.hebrew" = "Hebrew";
        arabic: "glyphcraftProof.arabic" = "Arabic";
        hindi: "glyphcraftProof.hindi" = "Hindi";
        french: "glyphcraftProof.french" = "French";
        turkish: "glyphcraftProof.turkish" = "Turkish";
        polish: "glyphcraftProof.polish" = "Polish";
        czech: "glyphcraftProof.czech" = "Czech";
        swedish: "glyphcraftProof.swedish" = "Swedish";
        finnish: "glyphcraftProof.finnish" = "Finnish";
        icelandic: "glyphcraftProof.icelandic" = "Icelandic";
        portuguese: "glyphcraftProof.portuguese" = "Portuguese";
        /// Below the last style of the page: the font has `{count}` that do not show.
        styles_more: template "glyphcraftProof.stylesMore" = "More instances: {count}";
        nothing: "glyphcraftProof.nothing" = "Empty Page";
        /// Over the page: `{letters}` are the letters with their weights, `j (Light, Medium)`.
        no_blend: template "glyphcraftProof.noBlend" = "Masters don’t match: {letters}";
        no_drawing: template "glyphcraftProof.noDrawing" = "No drawing: {letters}";
        cut: "glyphcraftProof.cut" = "Text too long: only the beginning is printed";
        /// `{what}` are the characters that neither the font nor the one the print has for names has.
        not_printed: template "glyphcraftProof.notPrinted" = "Not in print: {what}";
    }
}

pub const DEF: PlaceDef = PlaceDef { id: "proof", title, key: None, shows: true, make: || Box::new(Proof::default()) };

fn title(ui: &Ui) -> String {
    Env::of(ui).words::<ProofWords>().title.as_str().to_string()
}

/// The name of a language of [`texts`].
fn language<'w>(words: &'w ProofWords, id: &str) -> &'w str {
    let name = match id {
        "en" => &words.english,
        "de" => &words.german,
        "vi" => &words.vietnamese,
        "el" => &words.greek,
        "ru" => &words.russian,
        "he" => &words.hebrew,
        "ar" => &words.arabic,
        "hi" => &words.hindi,
        "fr" => &words.french,
        "tr" => &words.turkish,
        "pl" => &words.polish,
        "cs" => &words.czech,
        "sv" => &words.swedish,
        "fi" => &words.finnish,
        "is" => &words.icelandic,
        "pt" => &words.portuguese,
        _ => return "",
    };
    name.as_str()
}

/// How far one zooms out and in from the size at which the paper fits.
const ZOOM: std::ops::RangeInclusive<f32> = 0.25..=6.0;
/// The size of the text in points, and the line spacing in percent of it.
const POINTS: std::ops::RangeInclusive<f64> = 4.0..=300.0;
const LEAD: std::ops::RangeInclusive<f64> = 80.0..=300.0;
const USUAL_LEAD: f64 = 140.0;
/// Most features kept switched.
const MAX_SWITCHED: usize = 200;
/// How many passes a wish for the keyboard lasts when its field does not show.
const WISH: u8 = 6;
/// The name one's own text is kept under, and those of all texts a computer or a font may keep. The others were typed on
/// pages that had a text each; they show under My texts too, where they are kept.
const OWN: &str = "own";
const KEPT: [&str; 5] = [OWN, "story", "languages", "capitals", "sizes"];

/// Most removed texts that Undo brings back.
const MOST_REMOVED: usize = 20;

/// A text Remove Text took from this computer. Undo puts it back and Redo takes it again, whatever was typed or done since.
/// What was typed in its place meanwhile is set aside by Undo, which says so, and is there again with Redo. It has no other
/// way back: with a new text or another Remove Text nothing is left to redo, and it is gone.
struct Removed {
    key: &'static str,
    text: String,
    /// What this computer has under `key` while the text is gone, once the text is back.
    other: Option<String>,
    gone: bool,
    by: By,
}

/// What takes a removed text away and brings it back.
enum By {
    /// Undo and Redo in Proof, in turn with the steps of the font: the text went, or came back, at this point.
    Proof(Point),
    /// The step of the font `doc` that took the same text out of it, asked for at the revision `since`. `None` until the
    /// step is made. A step keeps the very same name through Undo, Redo, saving and the trimming of the history.
    Font { doc: u64, since: u64, step: Option<Arc<str>> },
}

/// Where the history of the font that shows stands.
#[derive(Default)]
struct Point {
    doc: u64,
    /// Rises with every change, in whatever font.
    revision: u64,
    /// The name of the step Undo takes back, and the revision it was made at; the revision at which the one was undone that
    /// Redo makes again.
    undo: Option<(Arc<str>, u64)>,
    redo: Option<u64>,
}

impl Point {
    fn now(cx: &mut PlaceCx<'_>) -> Point {
        let Some(doc) = cx.old_window().session.active() else { return Point::default() };
        let undo = doc.history.undo.last().map(|step| (Arc::clone(&step.label), step.revision));
        Point { doc: doc.id, revision: doc.revision, undo, redo: doc.history.redo.last().map(|step| step.revision) }
    }

    fn last(&self) -> Option<&Arc<str>> {
        self.undo.as_ref().map(|(name, _)| name)
    }

    /// Whether the font has the same steps behind it as at `other`.
    fn follows_the_same(&self, other: &Point) -> bool {
        self.doc == other.doc && same_step(self.last(), other.last())
    }
}

fn same_step(a: Option<&Arc<str>>, b: Option<&Arc<str>>) -> bool {
    match (a, b) {
        (Some(a), Some(b)) => Arc::ptr_eq(a, b),
        (None, None) => true,
        _ => false,
    }
}

impl Removed {
    /// Undo: the text stands on this computer again. Whether another one with words in it is set aside for it.
    fn put_back(&mut self, own: &mut BTreeMap<String, String>) -> bool {
        self.other = own.insert(self.key.to_string(), self.text.clone());
        self.gone = false;
        self.other.as_ref().is_some_and(|other| *other != self.text && !other.trim().is_empty())
    }

    /// Redo: it goes again, unless another one was typed over it since.
    fn take(&mut self, own: &mut BTreeMap<String, String>) {
        if self.stands(own) {
            match self.other.take() {
                Some(other) => own.insert(self.key.to_string(), other),
                None => own.remove(self.key),
            };
        }
        self.gone = true;
    }

    fn stands(&self, own: &BTreeMap<String, String>) -> bool {
        own.get(self.key) == Some(&self.text)
    }
}

/// What the paragraphs of a page were made of.
#[derive(PartialEq)]
struct MadeKey {
    page: Page,
    wording: Wording,
    points: f64,
    text: String,
    /// The font as it was, and the drawing whose pairs show.
    kerning: Option<(u64, u64, String)>,
}

/// The paragraphs of a page.
struct Made {
    key: MadeKey,
    /// What was drawn of the font.
    words: Rc<Drawn>,
    blocks: Rc<Vec<Block>>,
}

/// The sample texts for what is drawn of the font.
struct Samples {
    drawn: Rc<Drawn>,
    /// The languages the font can set.
    readable: Vec<&'static str>,
    texts: HashMap<(Wording, Option<&'static str>), String>,
}

/// The state of one instance of Proof.
pub struct Proof {
    page: Page,
    wording: Wording,
    /// What one's own text begins as: the text that showed before.
    before: Wording,
    /// The language of the sample text; `None` for the usual one of the font's main script.
    language: Option<&'static str>,
    /// Which of My texts shows, by its name in [`KEPT`]; `None` until one chose.
    mine: Option<&'static str>,
    /// The texts one typed on this computer, and the ones the font keeps.
    own: BTreeMap<String, String>,
    kept: Texts,
    /// The file one chose a text from.
    file: TextFile,
    /// The templates on this computer, and the place of the one that was picked in the menu.
    templates: Templates,
    picked: Rc<Cell<Option<usize>>>,
    /// The texts taken from this computer, the last one at the end.
    removed: Vec<Removed>,
    /// Whether Undo and Redo are about one of them now, whatever the font has to undo or to redo.
    undoes: bool,
    redoes: bool,
    /// Undo set a text aside since the last pass.
    aside: bool,
    /// The list the words come from.
    words: Words,
    samples: Option<Samples>,
    zoom: f32,
    /// The size of the text in points and the columns of the pages where one set them; see [`Proof::points`].
    points: BTreeMap<Page, f64>,
    columns: BTreeMap<Page, usize>,
    /// The line spacing in percent of the size.
    lead: f64,
    format: Format,
    paper: Paper,
    /// The value a number had before the drag that is under way.
    from: Option<f64>,
    colors: Colors,
    to: To,
    /// The features switched on or off; the others are as applications have them.
    features: BTreeMap<String, bool>,
    /// The features that change nothing on the page show as well.
    more: bool,
    /// The field of the text wants the keyboard: for so many passes.
    wish: u8,
    /// Print was asked for by its key or from the menu.
    prints: bool,
    /// The letter one pressed last.
    mark: Option<Mark>,
    shapers: Shapers,
    styles: Styles,
    effects: Effects,
    /// The automatic features whose code no longer fits the font.
    due: Due,
    made: Option<Made>,
    sheet: Option<Sheet>,
}

impl Default for Proof {
    fn default() -> Self {
        Proof {
            page: Page::default(),
            wording: Wording::default(),
            before: Wording::default(),
            language: None,
            mine: None,
            own: BTreeMap::new(),
            kept: Texts::new("proof.texts", texts::MAX_TEXT),
            file: TextFile::default(),
            templates: Templates::new(),
            picked: Rc::default(),
            removed: Vec::new(),
            undoes: false,
            redoes: false,
            aside: false,
            words: Words::default(),
            samples: None,
            zoom: 1.0,
            points: BTreeMap::new(),
            columns: BTreeMap::new(),
            lead: USUAL_LEAD,
            format: Format::default(),
            paper: Paper::default(),
            from: None,
            colors: Colors::default(),
            to: To::default(),
            features: BTreeMap::new(),
            more: false,
            wish: 0,
            prints: false,
            mark: None,
            shapers: Shapers::default(),
            styles: Styles::default(),
            effects: Effects::default(),
            due: Due::default(),
            made: None,
            sheet: None,
        }
    }
}

impl Proof {
    /// The size of the text of the page that shows, in points. Each page has its own.
    fn points(&self) -> f64 {
        self.points.get(&self.page).copied().unwrap_or_else(|| self.page.usual_points())
    }

    /// The columns of the page that shows. Each page has its own.
    fn columns(&self) -> usize {
        self.columns.get(&self.page).copied().unwrap_or_else(|| self.page.columns().0)
    }

    /// The text the page reads. One's own is the text that showed before until one types.
    fn text(&mut self, cx: &PlaceCx<'_>) -> String {
        let mut wording = self.wording;
        if wording == Wording::Own {
            let key = self.mine(&cx.view.doc.font);
            if let Some(typed) = self.typed(&cx.view.doc.font, key) {
                return typed;
            }
            wording = self.before;
        }
        match self.file.text().filter(|_| wording == Wording::File) {
            Some(text) => text.to_string(),
            None => self.sample(cx, wording),
        }
    }

    /// Goes on with the reading of the text file, and says what came of it. While it cannot be read a sample shows.
    fn follow_file(&mut self, cx: &mut PlaceCx<'_>, words: &ProofWords) {
        let shows = self.wording == Wording::File;
        match self.file.step(shows, cx) {
            Some(Landed::There { picked, whole }) => {
                if picked {
                    if !self.page.reads() {
                        self.turn_to(Page::Text);
                    }
                    (self.wording, self.mark) = (Wording::File, None);
                }
                if !whole && (picked || shows) {
                    cx.say(words.file_long.as_str());
                }
            }
            Some(Landed::Refused(why)) => {
                let why = plain_text::reason(&cx.app.tongue, &why, None);
                cx.say(words.file_refused.fill(&[("why", why.as_str())]));
            }
            Some(Landed::Lost(file)) if shows => {
                self.wording = Wording::Sample;
                cx.say(words.file_lost.fill(&[("file", file.as_str())]));
            }
            // A state can say that a file shows, and not which one.
            None if shows && self.file.name().is_none() => self.wording = Wording::Sample,
            _ => {}
        }
    }

    /// The text kept as `key`: the font's before the computer's.
    fn typed(&mut self, font: &Font, key: &str) -> Option<String> {
        self.kept.get(font, key).or_else(|| self.own.get(key).cloned())
    }

    /// Which of My texts shows: the one that was chosen while it is there, else the first one with words in it.
    fn mine(&mut self, font: &Font) -> &'static str {
        if let Some(key) = self.mine
            && (key == OWN || self.typed(font, key).is_some())
        {
            return key;
        }
        let written = |key: &&'static str| self.typed(font, key).is_some_and(|text| !text.trim().is_empty());
        KEPT.into_iter().find(written).unwrap_or(OWN)
    }

    /// My texts with their names, each once: [`OWN`], also before it is written, the one that shows, and all others with words
    /// in them.
    fn all_mine(&mut self, font: &Font) -> Vec<(&'static str, String)> {
        let now = self.mine(font);
        let mut all: Vec<(&'static str, String)> = Vec::new();
        for key in KEPT {
            let text = self.typed(font, key).unwrap_or_default();
            let new = !text.trim().is_empty() && all.iter().all(|(_, other)| *other != text);
            if new || key == OWN || key == now {
                all.push((key, text));
            }
        }
        all
    }

    /// Removes the text `key`, which reads `shown`: out of the font when the font keeps it, else from this computer. The same
    /// text in both goes from both. Another one that this computer has in its place stays, and shows from now on.
    fn remove(&mut self, cx: &mut PlaceCx<'_>, key: &'static str, shown: &str, words: &ProofWords) {
        let in_font = self.kept.shelf(&cx.view.doc.font, key) == Shelf::Font;
        let own = if !in_font || self.own.get(key).is_some_and(|own| own == shown) { self.own.remove(key) } else { None };
        if let Some(text) = own {
            let now = Point::now(cx);
            let by = if in_font { By::Font { doc: now.doc, since: now.revision, step: None } } else { By::Proof(now) };
            // As with every new step, Redo has nothing left of what was undone before it.
            self.removed.retain(|one| one.gone || matches!(one.by, By::Font { .. }));
            self.removed.push(Removed { key, text, other: None, gone: true, by });
            if self.removed.len() > MOST_REMOVED {
                self.removed.remove(0);
            }
        }
        if in_font {
            self.kept.keep(cx, key, None, ProofWords::english().remove.as_str());
        } else {
            cx.say(words.removed.as_str());
        }
        let other = self.own.contains_key(key);
        if other {
            cx.say(words.other_shows.as_str());
        }
        self.mine = Some(if other { key } else { OWN });
        self.mark = None;
    }

    /// The removed text Undo brings back now, by its place among them: the last one, once no step of the font is younger.
    fn next_back(&self, now: &Point) -> Option<usize> {
        let at = self.removed.iter().rposition(|one| one.gone && matches!(one.by, By::Proof(_)))?;
        let By::Proof(went) = &self.removed.get(at)?.by else { return None };
        now.undo.as_ref().is_none_or(|(_, made)| *made < went.revision).then_some(at)
    }

    /// The one Redo takes away again now: the one that came back last, while the font has the steps it had then and nothing
    /// was undone after it.
    fn next_gone(&self, now: &Point) -> Option<usize> {
        let back = self.removed.iter().enumerate().filter_map(|(at, one)| match &one.by {
            By::Proof(came) if !one.gone && one.stands(&self.own) => Some((at, came)),
            _ => None,
        });
        let next = back.filter(|(_, came)| came.follows_the_same(now) && now.redo.is_none_or(|undone| undone < came.revision));
        next.min_by_key(|(_, came)| std::cmp::Reverse(came.revision)).map(|(at, _)| at)
    }

    /// Keeps up with the font's steps: a text that went out of the font and this computer at once is back here while the
    /// font has it back, and gone while the font's is.
    fn follow_removed(&mut self, cx: &mut PlaceCx<'_>) {
        let now = Point::now(cx);
        let Proof { removed, own, kept, mine, aside, .. } = self;
        if let Some(doc) = cx.old_window().session.active().filter(|_| !removed.is_empty()) {
            for one in removed.iter_mut() {
                let By::Font { doc: of, since, step } = &mut one.by else { continue };
                if *of != doc.id {
                    continue;
                }
                // A removal that was refused leaves the text, and has no step.
                if step.is_none() && kept.get(&doc.font, one.key).is_none() {
                    // The removal's own step is the first of its name since it was asked for: others can be newer by now.
                    let words = ProofWords::english();
                    let removal = |entry: &&HistoryEntry| entry.revision >= *since && *entry.label == *words.remove.as_str();
                    *step = doc.history.undo.iter().find(removal).map(|entry| Arc::clone(&entry.label));
                }
                let Some(step) = step else { continue };
                let among = |steps: &[HistoryEntry]| steps.iter().rev().any(|entry| Arc::ptr_eq(&entry.label, step));
                let undone = !among(&doc.history.undo) && among(&doc.history.redo);
                let made = among(&doc.history.undo);
                if undone && one.gone {
                    *aside |= one.put_back(own);
                    *mine = Some(one.key);
                } else if made && !one.gone {
                    one.take(own);
                }
            }
        }
        (self.undoes, self.redoes) = (self.next_back(&now).is_some(), self.next_gone(&now).is_some());
    }

    /// The sample texts, for what is drawn of the font now.
    fn samples(&mut self, cx: &PlaceCx<'_>) -> &mut Samples {
        let drawn = self.words.drawn(cx);
        let old = self.samples.take().filter(|samples| Rc::ptr_eq(&samples.drawn, &drawn));
        self.samples.insert(old.unwrap_or_else(|| Samples { readable: texts::readable(&drawn), drawn, texts: HashMap::new() }))
    }

    fn sample(&mut self, cx: &PlaceCx<'_>, wording: Wording) -> String {
        let (doc, language) = (&cx.view.doc, self.language);
        let samples = self.samples(cx);
        let drawn = Rc::clone(&samples.drawn);
        let make = || match (wording, language) {
            (Wording::Capitals, _) => texts::sample(doc, &drawn, texts::CAPITALS),
            (_, Some(id)) => texts::sample_in(doc, &drawn, id),
            (_, None) => texts::first(doc, Page::Text, &drawn),
        };
        samples.texts.entry((wording, language)).or_insert_with(make).clone()
    }

    fn turn_to(&mut self, page: Page) {
        if self.page != page {
            self.page = page;
            self.mark = None;
        }
    }

    /// The page before or after the one that shows.
    fn next_page(&mut self, by: isize) {
        let now = Page::ALL.iter().position(|p| *p == self.page).unwrap_or(0);
        if let Some(page) = now.checked_add_signed(by).and_then(|i| Page::ALL.get(i).copied()) {
            self.turn_to(page);
        }
    }

    /// Reads another text; the field of one's own takes the keyboard.
    fn take(&mut self, wording: Wording) {
        if wording == Wording::Own {
            if self.wording != Wording::Own {
                self.before = if self.wording == Wording::Letters { Wording::Sample } else { self.wording };
            }
            self.wish = WISH;
        }
        self.wording = wording;
        self.mark = None;
        if wording == Wording::File {
            // It may have changed since.
            self.file.again();
        } else {
            self.file.let_go();
        }
    }

    /// Takes the settings of a template. An instance the font lacks leaves the held one, and a switch of a feature it lacks
    /// waits for a font that has it.
    fn apply(&mut self, template: &Value, cx: &mut PlaceCx<'_>) {
        self.file.let_go();
        // What a template leaves out is as at first.
        (self.page, self.wording, self.format, self.paper) = (Page::default(), Wording::default(), Format::default(), Paper::default());
        (self.language, self.mine, self.from, self.mark) = (None, None, None, None);
        (self.lead, self.colors.black) = (USUAL_LEAD, false);
        self.points.clear();
        self.columns.clear();
        self.features.clear();
        self.words.choose(AUTOMATIC);
        self.restore(template);
        let Some(name) = template.get("instance").and_then(Value::as_str) else { return };
        let doc = Rc::clone(&cx.view.doc);
        let all = self.styles.of(&doc, || cx.old_window().session.designspace().ok());
        if let Some(style) = all.list.iter().take(all.named).find(|style| style.name == name) {
            cx.move_to(styles::stand(&doc, style));
        }
    }

    /// Opens the Print dialog with the page that shows, or with `file` asks where to save it as a PDF file.
    fn print(&mut self, ui: &Ui, cx: &mut PlaceCx<'_>, file: bool) {
        let words = Env::of(ui).words::<ProofWords>();
        let color = self.colors.some(&cx.view.doc.font) && !self.colors.black;
        let Some(page) = self.printed(&cx.view, &words) else {
            cx.say(words.nothing.as_str());
            return;
        };
        let mut params = json!({
            "layout": "placed",
            "placed": page.placed,
            "paper": self.format.id(),
            "landscape": false,
            "color": color,
        });
        if let Some(params) = params.as_object_mut() {
            if file {
                params.insert("saveAs".into(), json!(true));
            }
            // The style the other layouts of the dialog begin with. A weight nobody drew may be one of the font's instances.
            let font = &cx.view.doc.font;
            match cx.view.weight() {
                Some(Weight { drawn: Some(master), .. }) => _ = params.insert("master".into(), json!(master)),
                Some(Weight { name, .. }) if font.instances.iter().any(|i| i.kind.is_none() && i.name == *name) => {
                    params.insert("instance".into(), json!(name));
                }
                _ => {}
            }
        }
        if !page.whole {
            cx.say(words.cut.as_str());
        } else if !page.missing.is_empty() {
            cx.say(words.not_printed.fill(&[("what", page.missing.as_str())]));
        }
        cx.fire(CommandRef::with_params(crate::dialogs::print::ID, params));
    }
}

impl Place for Proof {
    fn another_font(&mut self) {
        self.mark = None;
    }

    fn parts(&self, _: &PlaceCx<'_>) -> Parts {
        Parts { right: true, ..Parts::NONE }
    }

    fn right_panel(&self) -> Option<f32> {
        Some(crate::places::tokens::size::RIGHT)
    }

    fn middle(&mut self, ui: &mut Ui, canvas: &Response, cx: &mut PlaceCx<'_>) {
        self.wish = self.wish.saturating_sub(1);
        self.follow_removed(cx);
        if std::mem::take(&mut self.aside) {
            cx.say(Env::of(ui).words::<ProofWords>().aside.as_str());
        }
        self.follow_file(cx, &Env::of(ui).words::<ProofWords>());
        if let Some(by) = pan::pinch(ui, canvas.rect) {
            self.zoom = (self.zoom * by).clamp(*ZOOM.start(), *ZOOM.end());
        }
        self.paper(ui, canvas, cx);
        if std::mem::take(&mut self.prints) {
            self.print(ui, cx, false);
        }
    }

    fn right(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>) {
        self.pane(ui, cx);
    }

    fn key(&mut self, _: &Ui, press: Press, _: &mut PlaceCx<'_>) -> bool {
        if press.mods.any() {
            return false;
        }
        match press.key {
            Key::T if self.page.reads() => self.take(Wording::Own),
            Key::ArrowUp => self.next_page(-1),
            Key::ArrowDown => self.next_page(1),
            _ => return false,
        }
        true
    }

    fn print_page(&mut self) -> bool {
        self.prints = true;
        true
    }

    fn view(&mut self, what: Move, _: &mut PlaceCx<'_>) -> Result<(), Off> {
        if matches!(what, Move::To(_)) {
            return Err(Off::NoView);
        }
        self.zoom = what.factor().map_or(1.0, |by| (self.zoom * by).clamp(*ZOOM.start(), *ZOOM.end()));
        Ok(())
    }

    fn undo(&mut self, redo: bool, cx: &mut PlaceCx<'_>) -> bool {
        self.follow_removed(cx);
        let now = Point::now(cx);
        let Some(at) = (if redo { self.next_gone(&now) } else { self.next_back(&now) }) else { return false };
        let Some(one) = self.removed.get_mut(at) else { return false };
        if redo {
            one.take(&mut self.own);
        } else {
            self.aside |= one.put_back(&mut self.own);
        }
        one.by = By::Proof(now);
        self.mine = Some(if self.own.contains_key(one.key) { one.key } else { OWN });
        self.mark = None;
        true
    }

    fn undoes(&self) -> bool {
        self.undoes
    }

    fn redoes(&self) -> bool {
        self.redoes
    }

    fn settle(&mut self) {
        self.kept.settle();
    }

    fn open(&mut self, at: &Value, cx: &mut PlaceCx<'_>) {
        if let Some(template) = at.get("template").filter(|template| template.is_object()) {
            self.apply(template, cx);
        }
        if let Some(path) = at.get("path").and_then(Value::as_str).and_then(|path| text_file::path(path).ok()) {
            self.file.choose(path);
        }
    }

    fn save(&self) -> Value {
        json!({
            "page": self.page.id(),
            "text": self.wording.id(),
            "file": self.file.kept(),
            "language": self.language,
            "mine": self.mine,
            "zoom": self.zoom,
            "points": self.points.iter().map(|(page, points)| (page.id().to_string(), json!(points))).collect::<Map<_, _>>(),
            "lead": self.lead,
            "format": self.format.id(),
            "columns": self.columns.iter().map(|(page, columns)| (page.id().to_string(), json!(columns))).collect::<Map<_, _>>(),
            "paper": self.paper.id(),
            "black": self.colors.black,
            "leadsTo": self.to.id(),
            "words": self.words.choice(),
            "features": self.features,
        })
    }

    fn restore(&mut self, state: &Value) {
        let named = |name: &str, id: &str| state.get(name).and_then(Value::as_str) == Some(id);
        let number = |name: &str| state.get(name).and_then(Value::as_f64).filter(|v| v.is_finite());
        self.page = Page::ALL.into_iter().find(|page| named("page", page.id())).unwrap_or(self.page);
        self.wording = Wording::ALL.into_iter().find(|wording| named("text", wording.id())).unwrap_or(self.wording);
        self.format = Format::ALL.into_iter().find(|format| named("format", format.id())).unwrap_or(self.format);
        self.paper = Paper::ALL.into_iter().find(|paper| named("paper", paper.id())).unwrap_or(self.paper);
        self.to = To::ALL.into_iter().find(|to| named("leadsTo", to.id())).unwrap_or(self.to);
        self.language = texts::TONGUES.iter().map(|tongue| tongue.id).find(|id| named("language", id)).or(self.language);
        self.mine = KEPT.into_iter().find(|key| named("mine", key)).or(self.mine);
        if let Some(path) = state.get("file").and_then(Value::as_str).and_then(|path| text_file::path(path).ok()) {
            self.file.keep(path);
        }
        if let Some(list) = state.get("words").and_then(Value::as_str) {
            self.words.choose(list);
        }
        self.zoom = number("zoom").map_or(self.zoom, |v| (v as f32).clamp(*ZOOM.start(), *ZOOM.end()));
        // A number alone is that of the page that shows.
        let of_page = |name: &str, page: Page| {
            let value = state.get(name)?;
            let value = if page == self.page && value.is_number() { Some(value) } else { value.get(page.id()) };
            value?.as_f64().filter(|v| v.is_finite())
        };
        let points = Page::ALL.into_iter().filter_map(|page| Some((page, of_page("points", page)?.clamp(*POINTS.start(), *POINTS.end()))));
        let points: Vec<(Page, f64)> = points.collect();
        let columns = Page::ALL.into_iter().filter(|page| page.has_columns()).filter_map(|page| {
            let (least, most) = page.columns().1.into_inner();
            Some((page, (of_page("columns", page)? as usize).clamp(least, most)))
        });
        let columns: Vec<(Page, usize)> = columns.collect();
        self.points.extend(points);
        self.columns.extend(columns);
        self.lead = number("lead").map_or(self.lead, |v| v.clamp(*LEAD.start(), *LEAD.end()));
        self.colors.black = state.get("black").and_then(Value::as_bool).unwrap_or(self.colors.black);
        if let Some(features) = state.get("features").and_then(Value::as_object) {
            let read = features.iter().filter(|(tag, _)| tag.len() == 4 && tag.is_ascii()).filter_map(|(tag, on)| Some((tag.clone(), on.as_bool()?)));
            self.features = read.take(MAX_SWITCHED).collect();
        }
    }

    fn work(&self) -> Vec<(&'static str, Value)> {
        vec![("proof.texts", json!(self.own)), (templates::PART, Value::Object(self.templates.clone()))]
    }

    fn take_work(&mut self, part: &str, value: &Value) {
        if let Some(own) = value.as_object().filter(|_| part == "proof.texts") {
            let known = own.iter().filter(|(id, _)| KEPT.contains(&id.as_str()));
            let read = known.filter_map(|(id, text)| Some((id.clone(), text.as_str()?.chars().take(texts::MAX_TEXT).collect::<String>())));
            self.own = read.collect();
        }
        if part == templates::PART {
            self.templates = templates::read(value);
        }
    }

    fn returns(&self) -> bool {
        true
    }
}

#[cfg(test)]
mod tests;
