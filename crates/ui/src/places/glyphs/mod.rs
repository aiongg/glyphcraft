//! Glyphs: every letter of the font, and what it lacks. One finds letters here, marks them, says what they are, and
//! adds new ones.
//!
//! | Module | Holds |
//! |---|---|
//! | [`add`] | the dialog Add Glyphs |
//! | [`data`] | which letters a set shows, the states, the languages, what comes out when letters are added |
//! | [`dialog`] | the dialog that is open, and what the dialogs share |
//! | [`forms`] | the joined forms a font has under names of its own |
//! | [`fields`] | what one letter or many have in common, and the commands that change it for all of them |
//! | [`grid`] | the middle: letters in sections, laid out once, drawn where one looks |
//! | [`joins`] | how the font names letters that join, and which letters its rules put together from parts |
//! | [`left`] | the left pane: letters by kind, states, sets, languages |
//! | [`pane`] | what a letter is, as one says it, and the codes typed for it |
//! | [`menu`] | the menu of a right click, and letters like one |
//! | [`rules`] | the rows of rules that narrow the letters, and sets that fill themselves by them |
//! | [`table`] | the letters as a table: a row for each, its cells written where they stand |
//!
//! The menus of the app act on the letters selected in Font View. Glyphs writes its choice there and takes over what a
//! command selects.

pub mod add;
pub mod data;
pub(crate) mod dialog;
pub mod fields;
pub mod forms;
pub mod grid;
pub mod joins;
pub mod left;
pub mod menu;
pub mod new;
pub mod order;
pub mod pane;
pub mod rename;
pub mod rules;
pub mod table;

use std::collections::HashSet;
use std::rc::Rc;
use std::sync::Arc;

use craft::i18n::fmt;
use craft::ui::runtime::commands::CommandRef;
use craft::ui::runtime::env::{Env, WordSet as _};
use craft::ui::runtime::windows::WindowHost;
use egui::{Align, Align2, Key, Layout, PointerButton, Pos2, Rect, Response, Role, Sense, Ui, WidgetInfo, pos2};
use glyphcraft_engine::font_changes::FontChange;
use glyphcraft_engine::undo_steps::StepChange;
use glyphcraft_window::tabs::TabAct;
use serde_json::{Value, json};

use self::add::Source;
use self::data::{Known, Plan, Set, Showing, Sort, Wish};
use self::grid::{Caption, Grid, Hit, How, SIZES, Style, USUAL, Way};
use self::table::{Col, Extra, Table};
use super::frame::one;
use super::kit::panel::{self, Button, IconButton, List, MenuRow, Number, Segment, Slider, Turn};
use super::kit::{self, Icon};
use super::properties::{Of, Properties, Thing};
use super::shared::cell;
use super::shared::labels::{COLORS, LabelNames, without};
use super::shared::language_list::Finder;
use super::shared::letters::LetterWords;
use super::shared::mine::{self, Shelf};
use super::tokens::{Look, font, gap, part, size};
use super::{Place, PlaceCx, PlaceDef, Press, Seen, put};
use crate::app::GlyphCraftApp;
use crate::app::carry::{NO_GLYPH, Names};
use crate::app::notices::counted;
use crate::app::plain_text;
use crate::app::tongue::Tongue;

craft::ui::words! {
    /// The words of Glyphs.
    pub struct GlyphsWords {
        /// The place's name in the bar.
        title: "glyphcraftGlyphs.title" = "Glyphs";
        // The grid.
        nothing_missing: "glyphcraftGlyphs.nothingMissing" = "No missing glyphs";
        some_of: template "glyphcraftGlyphs.someOf" = "{has} of {of}";
        lacks: "glyphcraftGlyphs.lacks" = "not in the font";
        // The bar above the grid.
        grid: "glyphcraftGlyphs.grid" = "Grid";
        lines: "glyphcraftGlyphs.lines" = "Lines";
        table: "glyphcraftGlyphs.table" = "Table";
        display: "glyphcraftGlyphs.display" = "Display";
        sort_label: "glyphcraftGlyphs.sortLabel" = "Sort by";
        alphabet: "glyphcraftGlyphs.alphabet" = "Alphabet";
        unicode: "glyphcraftGlyphs.unicode" = "Unicode";
        by_name: "glyphcraftGlyphs.byName" = "Name";
        font_order: "glyphcraftGlyphs.fontOrder" = "Font order";
        accents_beside: "glyphcraftGlyphs.accentsBeside" = "Accents beside base";
        show_missing: "glyphcraftGlyphs.showMissing" = "Show missing glyphs";
        show_labels: "glyphcraftGlyphs.showLabels" = "Show label colors";
        below: "glyphcraftGlyphs.below" = "Below each glyph";
        sidebearings: "glyphcraftGlyphs.sidebearings" = "Sidebearings";
        glyph_size: "glyphcraftGlyphs.glyphSize" = "Glyph size";
        reset_size: "glyphcraftGlyphs.resetSize" = "Reset Size";
        add: "glyphcraftGlyphs.add" = "Add Glyphs…";
        add_one: "glyphcraftGlyphs.addOne" = "Add Glyph";
        add_missing: "glyphcraftGlyphs.addMissing" = "Add Missing Glyphs";
        make_all: "glyphcraftGlyphs.makeAll" = "Make {count} from Components";
        follow: "glyphcraftGlyphs.followLanguage" = "Add Language";
        missing_group: "glyphcraftGlyphs.missingGroup" = "Missing";
        present: "glyphcraftGlyphs.present" = "Present";
        remove_filter: "glyphcraftGlyphs.removeFilter" = "Remove Filter";
        change_set: "glyphcraftGlyphs.changeSet" = "Change Set…";
        remove_set: "glyphcraftGlyphs.removeSet" = "Delete Set";
        remove_folder: "glyphcraftGlyphs.removeFolder" = "Delete Folder";
        out_of_folder: "glyphcraftGlyphs.outOfFolder" = "Move Out of Folder";
        // The left pane.
        glyph_sets: "glyphcraftGlyphs.glyphSets" = "Glyph Sets";
        panel_menu: "glyphcraftGlyphs.panelMenu" = "Panel Menu";
        properties: "glyphcraftGlyphs.properties" = "Properties";
        glyph_sets_of: "glyphcraftGlyphs.glyphSetsOf" = "Glyph sets";
        all_sets: "glyphcraftGlyphs.allSets" = "Add Glyph Set…";
        new_set: "glyphcraftGlyphs.newSet" = "New Set…";
        new_smart_set: "glyphcraftGlyphs.newSmartSet" = "New Smart Set…";
        new_folder: "glyphcraftGlyphs.newFolder" = "New Folder";
        my_sets: "glyphcraftGlyphs.mySets" = "My sets";
        labels: "glyphcraftGlyphs.labels" = "Labels";
        label_head: "glyphcraftGlyphs.labelHead" = "Label";
        no_status: "glyphcraftGlyphs.noStatus" = "No Status";
        state: "glyphcraftGlyphs.state" = "Status";
        noted: "glyphcraftGlyphs.noted" = "With note";
        changed: "glyphcraftGlyphs.changed" = "Changed";
        changed_on: template "glyphcraftGlyphs.changedOn" = "Changed on {day}";
        off: "glyphcraftGlyphs.off" = "Not exported";
        empty: "glyphcraftGlyphs.empty" = "Empty";
        /// Letters with a side that no longer agrees with what it follows, and the button for them.
        stale: "glyphcraftGlyphs.stale" = "Sidebearings out of date";
        /// Letters whose masters don't match: some styles can't be calculated.
        unmatched: "glyphcraftGlyphs.unmatched" = "Instances unavailable";
        /// The set of the glyphs Checks found a fault in, and what stands over it while there is no answer.
        issues: "glyphcraftGlyphs.issues" = "With issues";
        checking: "glyphcraftGlyphs.checking" = "Checking…";
        not_checked: "glyphcraftGlyphs.notChecked" = "Not checked";
        set_right: count "glyphcraftGlyphs.setRight" = "Update {n} Glyph" | "Update {n} Glyphs";
        set_right_tip: "glyphcraftGlyphs.setRightTip" = "Every side goes back to what it follows. A glyph can get wider or narrower with it.";
        tags: "glyphcraftGlyphs.tags" = "Tags";
        languages: "glyphcraftGlyphs.languages" = "Languages";
        add_language: "glyphcraftGlyphs.addLanguage" = "Add Language…";
        remove_language: "glyphcraftGlyphs.removeLanguage" = "Remove Language";
        choose_languages: "glyphcraftGlyphs.chooseLanguages" = "Choose Languages…";
        // The right pane.
        name: "glyphcraftGlyphs.name" = "Name";
        code: "glyphcraftGlyphs.code" = "Unicode";
        bad_code: "glyphcraftGlyphs.badCode" = "Write a Unicode value as 00C4 or U+00C4, or type the character itself";
        code_taken: "glyphcraftGlyphs.codeTaken" = "Used by {letter}";
        no_name: "glyphcraftGlyphs.noName" = "A glyph needs a name";
        /// The font took the usual name of a letter for another one that was typed.
        usual_name: "glyphcraftGlyphs.usualName" = "Named {name}, the usual name of {typed}";
        left: "glyphcraftGlyphs.left" = "Left";
        width: "glyphcraftGlyphs.width" = "Width";
        right: "glyphcraftGlyphs.right" = "Right";
        left_group: "glyphcraftGlyphs.leftGroup" = "Left group";
        right_group: "glyphcraftGlyphs.rightGroup" = "Right group";
        top_group: "glyphcraftGlyphs.topGroup" = "Top group";
        bottom_group: "glyphcraftGlyphs.bottomGroup" = "Bottom group";
        bad_number: "glyphcraftGlyphs.badNumber" = "A number, or = and a glyph of this font";
        space_of: "glyphcraftGlyphs.spaceOf" = "Space of {letter}";
        /// Said when a side or a width follows that of a letter, and when a sum with letters in it cannot.
        follows: "glyphcraftGlyphs.follows" = "Follows {letter}";
        kept: "glyphcraftGlyphs.kept" = "Not linked, set to {value}";
        about: "glyphcraftGlyphs.about" = "Glyph";
        kind: "glyphcraftGlyphs.kind" = "Kind";
        capital: "glyphcraftGlyphs.capital" = "Uppercase";
        category: "glyphcraftGlyphs.category" = "Category";
        small: "glyphcraftGlyphs.small" = "Lowercase";
        letter: "glyphcraftGlyphs.letter" = "Glyph";
        figure: "glyphcraftGlyphs.figure" = "Figure";
        punctuation: "glyphcraftGlyphs.punctuation" = "Punctuation";
        symbol: "glyphcraftGlyphs.symbol" = "Symbol";
        accent: "glyphcraftGlyphs.accent" = "Mark";
        blank: "glyphcraftGlyphs.blank" = "Space";
        other: "glyphcraftGlyphs.other" = "Other";
        by_code: "glyphcraftGlyphs.byCode" = "From the name";
        script: "glyphcraftGlyphs.script" = "Script";
        in_files: "glyphcraftGlyphs.inFiles" = "Export";
        direction: "glyphcraftGlyphs.direction" = "Direction";
        sort_name: "glyphcraftGlyphs.sortName" = "Sort name";
        file_name: "glyphcraftGlyphs.fileName" = "Name in files";
        built_from: "glyphcraftGlyphs.builtFrom" = "Components";
        like: "glyphcraftGlyphs.like" = "Similar Glyphs";
        like_family: "glyphcraftGlyphs.likeFamily" = "With and without accents";
        like_part: "glyphcraftGlyphs.likePart" = "With the same component";
        like_shape: "glyphcraftGlyphs.likeShape" = "With a side of the same shape";
        like_alternates: "glyphcraftGlyphs.likeAlternates" = "Alternates";
        like_width: "glyphcraftGlyphs.likeWidth" = "With the same width";
        like_title: "glyphcraftGlyphs.likeTitle" = "Like {letter}";
        like_none: "glyphcraftGlyphs.likeNone" = "No similar glyphs";
        letters: count "glyphcraftGlyphs.letters" = "{n} glyph" | "{n} glyphs";
        /// The line under the grid, while glyphs are selected.
        selected_of: count "glyphcraftGlyphs.selectedOf" = "{selected} of {n} glyph selected" | "{selected} of {n} glyphs selected";
        /// Said at a side or a width of the master, while the glyph shows in its form for a range of weights.
        other_form: "glyphcraftGlyphs.otherForm" = "Value in {weight}. Shape on screen: {value}";
        open_line: "glyphcraftGlyphs.openLine" = "Open in One Line";
        change_them: "glyphcraftGlyphs.changeThem" = "Batch Edit…";
        make_set: "glyphcraftGlyphs.makeSet" = "New Set from Selection…";
        add_it: "glyphcraftGlyphs.addIt" = "Add to Font";
        /// The button under the letters, while the chosen ones are not in the font. Enter does the same.
        enter_adds: "glyphcraftGlyphs.enterAdds" = "Add {letter}";
        enter_adds_all: count "glyphcraftGlyphs.enterAddsAll" =
            "Add {n} Glyph" | "Add {n} Glyphs";
        was_added: "glyphcraftGlyphs.wasAdded" = "{letter} was added to the font";
        were_added: count "glyphcraftGlyphs.wereAdded" = "{n} glyph was added to the font" | "{n} glyphs were added to the font";
        // The table.
        note_head: "glyphcraftGlyphs.noteHead" = "Note";
        columns: "glyphcraftGlyphs.columns" = "Columns";
        /// The head of a column, which sorts by it.
        sort_by: template "glyphcraftGlyphs.sortByColumn" = "Sort by {column}";
        // The menu of a right click.
        menu: "glyphcraftGlyphs.menu" = "Glyph menu";
        open: "glyphcraftGlyphs.open" = "Open in Edit";
        space: "glyphcraftGlyphs.space" = "Open in Spacing";
        kern: "glyphcraftGlyphs.kern" = "Open in Kerning";
        mark: "glyphcraftGlyphs.mark" = "Label";
        rename: "glyphcraftGlyphs.rename" = "Rename…";
        duplicate: "glyphcraftGlyphs.duplicate" = "Duplicate";
        /// Another form of the letter, in a stylistic set.
        alternate: "glyphcraftGlyphs.alternate" = "Make Alternate";
        take_out: "glyphcraftGlyphs.takeOut" = "Remove from Font…";
        copy: "glyphcraftGlyphs.copy" = "Copy";
        paste: "glyphcraftGlyphs.paste" = "Paste";
        paste_special: "glyphcraftGlyphs.pasteSpecial" = "Paste Special…";
        copy_names: "glyphcraftGlyphs.copyNames" = "Copy Names";
        with_spaces: "glyphcraftGlyphs.withSpaces" = "Space separated";
        in_lines: "glyphcraftGlyphs.inLines" = "One per line";
        with_commas: "glyphcraftGlyphs.withCommas" = "Comma separated";
        with_slashes: "glyphcraftGlyphs.withSlashes" = "With slashes";
        as_list: "glyphcraftGlyphs.asList" = "Python list";
        as_codes: "glyphcraftGlyphs.asCodes" = "Unicode values";
    }
}

pub const DEF: PlaceDef = PlaceDef {
    id: "glyphs",
    title: |ui| Env::of(ui).words::<GlyphsWords>().title.as_str().to_string(),
    key: Some(Key::G),
    shows: true,
    make: || Box::new(Glyphs::default()),
};

/// How much one press of a key changes the size.
const ZOOM: f32 = 1.2;
/// A sign typed over the letters less than this many seconds after another one goes on with it, to a name or a word.
const GOES_ON: f64 = 1.0;
/// How many passes the own sets are read again for after something may have changed them: the command that changes them
/// runs after the pass that sent it.
const OWN_DUE: u8 = 3;
/// Most earlier choices kept for Undo to go back to.
const MAX_PAST: usize = 32;

/// The chosen letters, and the one the right pane shows.
type Choice = (Vec<Arc<str>>, Arc<str>);

/// An Undo or Redo that was asked for, and what was chosen when it was.
struct Stepped {
    redo: bool,
    /// The chosen letters the font had.
    had: Vec<Arc<str>>,
    /// All that was chosen, by the names of then.
    chosen: Choice,
    /// The step an Undo took back.
    step: Option<u64>,
    /// What was chosen as an Undo took back the step this Redo made again.
    comes: Option<Choice>,
}

/// The height of the row with the button that adds what Enter adds.
const ADDS: f32 = 48.0;
/// The height of the line under the grid.
const STATUS: f32 = 27.0;

/// The state of one instance of Glyphs.
pub struct Glyphs {
    properties: Properties,
    pub show: Showing,
    pub size: f32,
    pub caption: Caption,
    pub way: Way,
    /// The labels show their colors.
    colors: bool,
    /// The size before the drag of the slider that is going on.
    size_before: f32,
    grid: Grid,
    table: Table,
    known: Known,
    /// The chosen letters, in the order they were chosen, and the same for asking.
    picked: Vec<Arc<str>>,
    on: HashSet<Arc<str>>,
    /// The letter the right pane shows, which may be one the font lacks, and where it stood in the grid.
    lead: Arc<str>,
    lead_at: usize,
    /// Where a range starts.
    anchor: Arc<str>,
    /// What was chosen before, the latest last: an Undo or Redo that takes the chosen letters goes back to it.
    past: Vec<Choice>,
    /// What was chosen as an Undo took some of it out of the font, with the step it took back, the latest last: the Redo of
    /// that step chooses it again. By the names of then, which that Redo gives back.
    ahead: Vec<(u64, Choice)>,
    /// Undo or Redo was asked for.
    stepped: Option<Stepped>,
    /// What was chosen before the drag over the letters that is going on.
    band: Option<Vec<Arc<str>>>,
    /// The window's letter as last seen: another one came from outside.
    held: Arc<str>,
    /// Font View's selection as last written or read.
    told: Vec<String>,
    /// The font and the lay-out of the grid whose glyph set was last written to the window.
    told_set: Option<(u64, u64)>,
    /// Font View was the showing tab in the last pass: when it no longer is, a command opened a letter.
    showed: bool,
    doc: Option<u64>,
    /// What was asked for in the last pass.
    seen: Option<Showing>,
    /// Search or another place just sent the list that shows: it stays, whichever letter the window holds.
    sent: bool,
    /// The letters of that list to select, where all of them are to be.
    to_choose: Vec<Arc<str>>,
    /// The path of the set that is moving to the other shelf.
    moving: Option<Vec<String>>,
    /// The glyphs that were just added, to be chosen and brought into view.
    arrived: Vec<Arc<str>>,
    /// How many more passes read the own sets again, and whether a dialog was open.
    own_due: u8,
    dialog: bool,
    focus_find: bool,
    /// The left pane with the search field showed in the last pass.
    left_showed: bool,
    /// Properties shows in this pass.
    right_shows: bool,
    /// The search field has the keyboard, and Enter was pressed in it in this pass.
    in_find: bool,
    enter_find: bool,
    /// What was typed over the letters and when its last sign came, while another sign may go on with it.
    run: Option<(f64, String)>,
    /// The menu of a right click is open here.
    menu: Option<Pos2>,
    /// The dialog that is open, and whether another place just asked for it: it stays when another font shows.
    open: Option<dialog::Open>,
    asked: bool,
    /// The words of the button that adds the letters Enter would add, and where it stood last.
    enter_adds: Option<String>,
    adds_at: Option<egui::Rect>,
    /// That button is about the sign of the search and not about the chosen letters.
    adds_found: bool,
    /// The pointer went down on that button and is not up again.
    adds_held: bool,
    /// The languages the search of the left pane finds.
    found: Finder,
    /// The words of the last pass, for the answers that come between two.
    words: Option<Arc<GlyphsWords>>,
    /// The names of the labels the grid was laid out with.
    labels: Arc<LabelNames>,
}

impl Default for Glyphs {
    fn default() -> Self {
        Glyphs {
            properties: Properties::default(),
            show: Showing::default(),
            size: USUAL,
            caption: Caption::default(),
            way: Way::default(),
            colors: true,
            size_before: USUAL,
            grid: Grid::default(),
            table: Table::default(),
            known: Known::default(),
            picked: Vec::new(),
            on: HashSet::new(),
            lead: "".into(),
            lead_at: 0,
            anchor: "".into(),
            past: Vec::new(),
            ahead: Vec::new(),
            stepped: None,
            band: None,
            held: "".into(),
            told: Vec::new(),
            told_set: None,
            showed: false,
            doc: None,
            seen: None,
            sent: false,
            to_choose: Vec::new(),
            moving: None,
            arrived: Vec::new(),
            own_due: OWN_DUE,
            dialog: false,
            focus_find: false,
            left_showed: false,
            right_shows: false,
            in_find: false,
            enter_find: false,
            run: None,
            menu: None,
            open: None,
            asked: false,
            enter_adds: None,
            adds_at: None,
            adds_found: false,
            adds_held: false,
            found: Finder::default(),
            words: None,
            labels: Arc::default(),
        }
    }
}

/// `text` with `{name}` filled in.
fn fill(text: &str, name: &str, value: &str) -> String {
    craft::i18n::fmt(text, &[(name, value)])
}

/// The words of buttons that stand over the dialogs they open, in English.
pub fn dialog_titles() -> [String; 3] {
    let words = GlyphsWords::english();
    [&words.new_set, &words.make_set, &words.new_folder].map(|title| title.as_str().to_owned())
}

impl Glyphs {
    fn style(&self) -> Style {
        // A status stands under the letters only in a font that has statuses of its own.
        let caption = Caption { status: self.caption.status && !self.known.facts.own.is_empty(), ..self.caption };
        Style { size: self.size, caption, way: self.way, turn: self.table.turn, colors: self.colors }
    }

    /// Brings what is known of the font, and the languages shown, in line with it.
    fn learn(&mut self, cx: &mut PlaceCx<'_>) {
        let chosen = cx.languages.now().map(<[String]>::to_vec);
        let shown = match &self.show.set {
            Set::Language(key) => Some(key.as_str()),
            _ => None,
        };
        self.known.refresh(cx, chosen.as_deref(), shown);
    }

    /// Shows `set`; what was searched for goes.
    fn show_set(&mut self, set: Set, ui: &Ui) {
        self.show.set = set;
        self.show.also.clear();
        self.show.find.clear();
        self.table.stop();
        ui.ctx().request_repaint();
    }

    /// Shows all letters, narrowed by nothing.
    fn show_every(&mut self) {
        self.show.set = Set::All;
        self.show.also.clear();
        self.show.find.clear();
    }

    /// Makes `names` the chosen letters, `lead` the one the right pane shows.
    fn choose(&mut self, names: Vec<Arc<str>>, lead: &Arc<str>, cx: &mut PlaceCx<'_>) {
        if names.len() > 1 {
            cx.hold_several(lead);
        } else {
            cx.hold(lead);
        }
        self.mark(names, lead, cx);
    }

    /// The letter the window holds is the chosen one here too. Nobody asked for it.
    fn take_over(&mut self, name: &Arc<str>, cx: &mut PlaceCx<'_>) {
        self.anchor = Arc::clone(name);
        self.mark(vec![Arc::clone(name)], name, cx);
    }

    fn mark(&mut self, names: Vec<Arc<str>>, lead: &Arc<str>, cx: &mut PlaceCx<'_>) {
        if !self.lead.is_empty() && self.lead != *lead {
            if self.past.len() >= MAX_PAST {
                self.past.remove(0);
            }
            let before = if self.picked.is_empty() { vec![Arc::clone(&self.lead)] } else { self.picked.clone() };
            self.past.push((before, Arc::clone(&self.lead)));
        }
        self.on = names.iter().cloned().collect();
        self.picked = names;
        self.lead = Arc::clone(lead);
        self.lead_at = self.grid.place_of(lead).unwrap_or(self.lead_at);
        self.held = Arc::clone(&cx.glyph);
        self.tell(cx);
    }

    fn choose_one(&mut self, name: &Arc<str>, cx: &mut PlaceCx<'_>) {
        self.anchor = Arc::clone(name);
        self.choose(vec![Arc::clone(name)], name, cx);
    }

    /// Chooses `name` although nobody picked it: the letter before is gone or is not in the list.
    fn fall_to(&mut self, name: &Arc<str>, cx: &mut PlaceCx<'_>) {
        cx.hold_own(name);
        self.take_over(name, cx);
    }

    /// Writes the choice where the menus read what they act on.
    fn tell(&mut self, cx: &mut PlaceCx<'_>) {
        let font = Arc::clone(&cx.view.doc.font);
        let real: Vec<String> = self.picked.iter().filter(|n| font.glyph(n).is_some()).map(|n| n.to_string()).collect();
        let app = cx.old_window();
        if app.view.tabs().selected() != real {
            app.tab(TabAct::Cells { anchor: real.last().cloned(), selected: real.clone() });
        }
        self.told = real;
    }

    /// Writes the glyph set that shows where Batch Edit reads it. A search only looks for something, so what it shows is no
    /// set.
    fn tell_set(&mut self, cx: &mut PlaceCx<'_>) {
        let now = (cx.view.doc.id, self.grid.version());
        if !self.show.find.trim().is_empty() || self.told_set.replace(now) == Some(now) {
            return;
        }
        let every = self.show.set == Set::All && self.show.also.is_empty();
        let names = (!every).then(|| self.grid.had());
        cx.old_window().tab(TabAct::Set(names));
    }

    /// The line under the grid: how many glyphs stand in it, and how many of them are selected.
    fn status(&self, ui: &mut Ui, row: Rect, cx: &PlaceCx<'_>, words: &GlyphsWords) {
        let look = Look::of(ui);
        ui.painter().rect_filled(row, 0.0, look.frame);
        ui.painter().hline(row.x_range(), row.top() + 0.5, look.rule());
        // Without this a click here would be one on the paper, which leaves a single glyph selected.
        let response = ui.interact(row, cx.slot.with("glyphs.status"), Sense::click_and_drag());
        let t = Tongue::of(ui);
        let all = self.grid.letters();
        let selected = self.picked.iter().filter(|name| self.grid.place_of(name).is_some()).count();
        let text = if selected == 0 {
            counted(&t, &words.letters, all)
        } else {
            fmt(&counted(&t, &words.selected_of, all), &[("selected", &t.count(selected))])
        };
        response.widget_info(|| WidgetInfo::labeled(Role::Label, true, &text));
        let way = kit::Way::of(row);
        let at = way.pos(pos2(row.left() + gap::S, row.center().y));
        kit::say(ui, at, way.anchor(Align2::LEFT_CENTER), &text, font(size::SMALL), look.quiet);
    }

    /// The chosen letters the font has; the one that is shown when none is chosen.
    fn real(&self, cx: &PlaceCx<'_>) -> Vec<Arc<str>> {
        let there = |n: &&Arc<str>| cx.view.doc.font.glyph(n).is_some();
        let list: Vec<Arc<str>> = self.picked.iter().filter(there).cloned().collect();
        if list.is_empty() && self.picked.is_empty() { std::iter::once(&self.lead).filter(there).cloned().collect() } else { list }
    }

    /// The chosen letters the font lacks.
    fn absent(&mut self, cx: &mut PlaceCx<'_>) -> Vec<Rc<Wish>> {
        let font = Arc::clone(&cx.view.doc.font);
        let names: Vec<Arc<str>> = self.picked.iter().filter(|n| font.glyph(n).is_none()).take(data::MAX_WISHES).cloned().collect();
        names.iter().filter_map(|n| self.wish(n, cx)).collect()
    }

    /// What is chosen, for Properties.
    fn thing(&mut self, cx: &mut PlaceCx<'_>) -> Thing {
        let (mut names, absent) = (self.real(cx), self.absent(cx));
        match (names.as_slice(), absent.as_slice()) {
            ([], []) => Thing::Master,
            ([name], []) => cx.view.doc.font.glyph(name).map_or(Thing::Master, |glyph| Thing::of_glyph(glyph)),
            ([], [wish]) if wish.parts.is_empty() => Thing::Missing(Arc::clone(&wish.name)),
            ([], [wish]) => Thing::MissingComposite(Arc::clone(&wish.name)),
            _ => {
                names.extend(absent.iter().map(|wish| Arc::clone(&wish.name)));
                Thing::Glyphs(names)
            }
        }
    }

    /// What is known of a letter the font lacks: from the grid, else from the glyph data.
    fn wish(&mut self, name: &Arc<str>, cx: &mut PlaceCx<'_>) -> Option<Rc<Wish>> {
        match self.grid.place_of(name).and_then(|i| self.grid.item(i)) {
            Some(data::Item::Lacks(wish)) => Some(Rc::clone(wish)),
            _ => self.known.wish_named(cx, name),
        }
    }

    /// Adds letters in one step. `tag` says what happens once they are there: `"made"` chooses them, `"open"` opens the
    /// first.
    pub(in crate::places) fn add_wishes(plan: &Plan, tag: &'static str, cx: &mut PlaceCx<'_>) {
        if !plan.wishes.is_empty() {
            let how = json!({ "text": plan.text(), "onExisting": "keep", "keepNames": plan.keeps_names(), "joins": true, "ligatures": true });
            cx.ask(tag, "glyph.addGlyphs", how);
        }
    }

    /// Adds letters the font lacks in one step ([`Known::plan_of`]). A single one that comes in empty opens then.
    pub(in crate::places) fn add_absent(known: &mut Known, wishes: Vec<Rc<Wish>>, cx: &mut PlaceCx<'_>) {
        let one = if let [one] = wishes.as_slice() { Some(Arc::clone(&one.name)) } else { None };
        let plan = known.plan_of(cx, wishes);
        let tag = if one.is_some_and(|name| !plan.built.contains(&name)) { "open" } else { "made" };
        Self::add_wishes(&plan, tag, cx);
    }

    /// [`Glyphs::add_wishes`] by the names of the letters ([`Known::plan_of`]).
    fn add_names(&mut self, names: &[Arc<str>], tag: &'static str, cx: &mut PlaceCx<'_>) {
        let wishes: Vec<Rc<Wish>> = names.iter().filter_map(|n| self.wish(n, cx)).collect();
        Self::add_wishes(&self.known.plan_of(cx, wishes), tag, cx);
    }

    /// Adds the missing letters in these cells of the grid.
    fn add_group(&mut self, cells: std::ops::Range<usize>, cx: &mut PlaceCx<'_>) {
        let lacks = cells.filter_map(|i| self.grid.item(i)).filter_map(|item| match item {
            data::Item::Lacks(wish) => Some(Rc::clone(wish)),
            data::Item::Has(_) => None,
        });
        let lacks: Vec<Rc<Wish>> = lacks.collect();
        // A ready-made set names the joined forms it has.
        let plan = Plan::of(if matches!(self.show.set, Set::Ready(_)) { lacks } else { self.known.with_forms(cx, lacks) });
        Self::add_wishes(&plan, "made", cx);
    }

    /// Opens the chosen letters to be drawn. Letters the font lacks are added instead ([`Glyphs::says_adds`]).
    fn open_chosen(&mut self, cx: &mut PlaceCx<'_>) {
        let names = self.real(cx);
        if names.is_empty() {
            let wishes = self.absent(cx);
            Self::add_absent(&mut self.known, wishes, cx);
            return;
        }
        self.open_letters(&names, cx);
    }

    /// The button does what Enter does: adds the sign of the search, else the chosen letters, and opens them.
    fn add_as_enter(&mut self, cx: &mut PlaceCx<'_>) {
        if self.adds_found {
            self.open_found(cx);
        } else {
            self.open_chosen(cx);
        }
    }

    /// Whether Enter adds the chosen letters, for which Properties has a button too. The sign of the search need not be chosen.
    fn adds_chosen(&self) -> bool {
        !self.in_find || self.sought_lacks().is_some_and(|wish| matches!(self.picked.as_slice(), [name] if *name == wish.name))
    }

    /// What Enter adds where the keyboard is: over the letters the chosen ones, when the font lacks them all, and in the
    /// search field the sign it has ([`Glyphs::open_found`]). In any other field (`typing`) Enter adds nothing.
    fn says_adds(&mut self, typing: bool, cx: &mut PlaceCx<'_>, words: &GlyphsWords) -> Option<String> {
        let line = |wish: &Wish, cx: &PlaceCx<'_>| {
            let doc = &cx.view.doc;
            let sign = wish.code.and_then(char::from_u32).and_then(|c| cell::sign_of(doc, doc.data.as_deref(), c));
            fill(words.enter_adds.as_str(), "letter", sign.as_deref().unwrap_or(&wish.name))
        };
        if self.in_find {
            return self.sought_lacks().map(|wish| line(&wish, cx));
        }
        if typing {
            return None;
        }
        let font = Arc::clone(&cx.view.doc.font);
        if self.picked.iter().any(|n| font.glyph(n).is_some()) {
            return None;
        }
        match self.picked.as_slice() {
            [] => None,
            [name] => self.wish(&Arc::clone(name), cx).map(|wish| line(&wish, cx)),
            more => Some(counted(&cx.app.tongue, &words.enter_adds_all, more.len().min(data::MAX_WISHES))),
        }
    }

    fn say_added(&self, reply: &Value, cx: &mut PlaceCx<'_>) {
        if let Some(words) = &self.words {
            Self::tell_added(words, reply, cx);
        }
    }

    /// Says which letters came into the font, with a button that takes them out again. When some were left out the notice
    /// of the command stands: it says why.
    pub(in crate::places) fn tell_added(words: &GlyphsWords, reply: &Value, cx: &mut PlaceCx<'_>) {
        if reply.get("skipped").and_then(Value::as_array).is_some_and(|skipped| !skipped.is_empty()) {
            return;
        }
        let added = reply.get("added").and_then(Value::as_array).map(Vec::as_slice).unwrap_or_default();
        let mut line = match added {
            [] => return,
            [one] => fill(words.was_added.as_str(), "letter", one.as_str().unwrap_or_default()),
            more => counted(&cx.app.tongue, &words.were_added, more.len()),
        };
        // Such as a feature that does not lead to the new joined forms, or what a save in the font's format leaves out.
        if let Some(warning) = crate::app::notices::written(&cx.app.tongue, None, "glyph.addGlyphs", reply) {
            line = format!("{line}. {}", plain_text::notice(&cx.app.tongue, &warning, Some(&cx.view.doc.font)));
        }
        cx.say_undo(line);
    }

    /// Opens letters of the font, several side by side.
    fn open_letters(&mut self, names: &[Arc<str>], cx: &mut PlaceCx<'_>) {
        self.showed = false;
        cx.open_in_edit(Seen { letters: names.to_vec(), ..Seen::default() });
    }

    fn set_mark(&mut self, mark: Option<usize>, cx: &mut PlaceCx<'_>) {
        let names = self.real(cx);
        let glyphs = without(&cx.view.doc.font, &names, mark);
        if !glyphs.is_empty() {
            let label = mark.and_then(|m| COLORS.get(m)).map_or(Value::Null, |(_, color)| json!(color));
            cx.run("glyph.setColorLabel", json!({ "glyphs": glyphs, "color": label }));
        }
    }

    fn set_export(&mut self, export: bool, cx: &mut PlaceCx<'_>) {
        let names = self.real(cx);
        if !names.is_empty() {
            cx.run("glyph.setExport", json!({ "glyphs": strings(&names), "export": export }));
        }
    }

    /// Opens Edit with the panel Batch Edit, which is for the chosen letters while the one that is held is among them.
    fn change(&self, cx: &mut PlaceCx<'_>) {
        cx.open_in_edit(super::Seen { batch: true, ..super::Seen::letter(&cx.glyph) });
        cx.fire(CommandRef::with_params("window.togglePanel", json!({ "panel": super::edit::panels::batch::DEF.id, "show": true })));
    }

    /// Makes a set of the chosen letters, those the font lacks among them. `button`: the words that were pressed, in English.
    fn make_set(&mut self, button: &str, cx: &mut PlaceCx<'_>) {
        let names = if self.picked.is_empty() { self.real(cx) } else { self.picked.clone() };
        Self::make_set_of(&names, None, button, cx);
    }

    /// Asks for the name of a new set with the letters `names`; `name` stands there already, and the words of the
    /// `button`, in English and one of [`dialog_titles`], over it. The set is kept on this computer.
    pub(in crate::places) fn make_set_of(names: &[Arc<str>], name: Option<&str>, button: &str, cx: &mut PlaceCx<'_>) {
        let mut params = json!({ "glyphs": strings(names).join(" ") });
        if let Some(name) = name {
            put(&mut params, "name", json!(name));
        }
        cx.run("dialog.open", json!({ "command": "fontView.addListFilter", "params": params, "title": button }));
    }

    /// Moves the own set at `path` to the shelf `to`; it stays the one that shows.
    fn move_set(&mut self, path: &[String], to: Shelf, cx: &mut PlaceCx<'_>) {
        // What the computer keeps changes without the font, so it is read before it decides whether a copy is needed.
        self.known.read_own(cx);
        if let Some((steps, there)) = self.known.moved(path) {
            self.moving = Some(there);
            cx.ask("moved", "command.batch", json!({ "label": mine::step(to), "steps": steps }));
        }
    }

    /// Font View stands behind Glyphs, so the menus act on what is chosen here, at the held weight. `false` when a
    /// command opened a letter: that goes to Edit. Beside Edit the old window shows Edit's letter, and Font View comes
    /// only while commands run (`frame::take_old_window`).
    fn stand_in(&mut self, cx: &mut PlaceCx<'_>) -> bool {
        if !cx.active || cx.other == Some(super::edit::DEF.id) {
            // A letter that opens there meanwhile is not one a command opened from here.
            self.showed = false;
            return true;
        }
        let master = cx.view.weight().and_then(|w| w.nearest()).map(str::to_string);
        let app = cx.old_window();
        if !app.view.tabs().font_view_shows() {
            let opened = app.view.tab().glyph.clone().filter(|_| self.showed);
            self.showed = false;
            if let Some(glyph) = opened {
                self.open_letters(&[glyph.into()], cx);
                return false;
            }
        }
        self.showed = true;
        take_menus(app, master.as_deref());
        true
    }

    fn carry_names(&mut self, names: &Names<'_>) {
        let lists = [&mut self.picked, &mut self.to_choose, &mut self.arrived].into_iter().flatten();
        let ones = [&mut self.lead, &mut self.anchor, &mut self.held].into_iter();
        lists.chain(ones).chain(self.band.iter_mut().flatten()).chain(&mut self.grid.reveal).for_each(|name| names.shared(name));
        // What Undo and Redo go back to ([`Glyphs::step_back`]), which passes over what is no glyph any more.
        self.stepped.iter_mut().flat_map(|stepped| &mut stepped.had).for_each(|name| names.shared(name));
        for (before, lead) in &mut self.past {
            before.iter_mut().chain([lead]).for_each(|name| names.shared(name));
        }
        for list in [&mut self.picked, &mut self.to_choose, &mut self.arrived] {
            list.retain(|name| &**name != NO_GLYPH);
        }
        self.on = self.picked.iter().cloned().collect();
        names.list(&mut self.told);
        // The list as last seen too: it is the same list.
        for show in std::iter::once(&mut self.show).chain(&mut self.seen) {
            if let Set::Shown(shown) = &mut show.set {
                Rc::make_mut(shown).names.iter_mut().for_each(|name| names.shared(name));
            }
        }
        self.table.carry(names);
        self.grid.carry_moving(names);
    }

    /// Another font shows: nothing of the last one stays chosen.
    fn begin(&mut self, cx: &mut PlaceCx<'_>) {
        let id = cx.view.doc.id;
        let asked = std::mem::take(&mut self.asked);
        if self.doc.replace(id) == Some(id) {
            return;
        }
        self.told = cx.old_window().view.tabs().selected().to_vec();
        self.showed = false;
        self.held = "".into();
        self.lead = "".into();
        self.picked.clear();
        self.on.clear();
        self.past.clear();
        self.ahead.clear();
        self.stepped = None;
        self.show.find.clear();
        self.show.also.clear();
        if !self.sent && !matches!(self.show.set, Set::All | Set::Kind(_) | Set::Missing) {
            self.show.set = Set::All;
        }
        self.table.stop();
        self.seen = None;
        if !asked {
            self.open = None;
        }
        self.own_due = OWN_DUE;
    }

    fn lay(&mut self, width: f32, cx: &mut PlaceCx<'_>, words: &GlyphsWords, kinds: &LetterWords) {
        let in_table = self.way == Way::Table;
        let mut show = self.show.clone();
        if in_table {
            self.table.learn(cx);
            self.table.rank(cx);
            // The heads sort the table.
            show.sort = Sort::Alphabet;
            show.beside = false;
        }
        let style = self.style();
        let (known, table) = (&mut self.known, &self.table);
        let epoch = known.epoch;
        self.grid.lay_out(cx, width, &style, &show, epoch, |cx| {
            let sections = known.sections(cx, &show, words, kinds);
            if in_table { table.arrange(sections) } else { sections }
        });
    }

    /// Brings `name` into view, among all letters when the set does not show it.
    fn reveal(&mut self, name: &Arc<str>, width: f32, cx: &mut PlaceCx<'_>, words: &GlyphsWords, kinds: &LetterWords) {
        if self.grid.place_of(name).is_none() {
            self.show_every();
            self.lay(width, cx, words, kinds);
        }
        self.grid.reveal = Some(Arc::clone(name));
    }

    /// After a Redo that brought back what was chosen as an Undo took it: chooses that. After an Undo or Redo that took chosen
    /// letters out of the font: chooses those of them that are left, or what was chosen before. `false` when the step did
    /// neither, or nothing chosen before is left.
    fn step_back(&mut self, width: f32, cx: &mut PlaceCx<'_>, words: &GlyphsWords, kinds: &LetterWords) -> bool {
        let Some(Stepped { redo, had, chosen, step, comes }) = self.stepped.take() else { return false };
        let font = Arc::clone(&cx.view.doc.font);
        let there = |n: &Arc<str>| font.glyph(n).is_some();
        if let Some((names, lead)) = comes.filter(|(names, lead)| there(lead) && names.iter().all(there)) {
            self.reveal(&lead, width, cx, words, kinds);
            self.anchor = Arc::clone(&lead);
            self.choose(names, &lead, cx);
            return true;
        }
        if had.iter().all(there) {
            return false;
        }
        if let Some(step) = step.filter(|_| !redo) {
            if self.ahead.len() >= MAX_PAST {
                self.ahead.remove(0);
            }
            self.ahead.push((step, chosen));
        }
        let mut names: Vec<Arc<str>> = had.into_iter().filter(|n| there(n)).collect();
        let mut lead = names.first().cloned();
        while names.is_empty() {
            let Some((before, led)) = self.past.pop() else { return false };
            // Another letter can have the name of a removed one now.
            let mut seen = HashSet::new();
            names = before.into_iter().filter(|n| there(n) && seen.insert(Arc::clone(n))).collect();
            lead = if names.contains(&led) { Some(led) } else { names.first().cloned() };
        }
        let Some(lead) = lead else { return false };
        self.reveal(&lead, width, cx, words, kinds);
        self.anchor = Arc::clone(&lead);
        self.choose(names, &lead, cx);
        true
    }

    /// Takes over what was chosen elsewhere: the letter of the window, or the selection a command made.
    fn follow(&mut self, width: f32, cx: &mut PlaceCx<'_>, words: &GlyphsWords, kinds: &LetterWords) {
        if self.step_back(width, cx, words, kinds) {
            return;
        }
        let arrived = std::mem::take(&mut self.arrived);
        if let Some(first) = arrived.first().cloned() {
            // Laid for the font as it is now, so that only a set that hides the glyph is cleared.
            self.lay(width, cx, words, kinds);
            self.reveal(&first, width, cx, words, kinds);
            self.choose(arrived, &first, cx);
            return;
        }
        let focus = Arc::clone(&cx.glyph);
        let to_choose = std::mem::take(&mut self.to_choose);
        if let Some(first) = to_choose.first().cloned().filter(|_| self.sent) {
            self.anchor = Arc::clone(&first);
            self.choose(to_choose, &first, cx);
            return;
        }
        if self.sent {
            // The letter is taken over without leaving the list; [`Glyphs::enter_set`] goes to one the list has.
            if focus.is_empty() {
                self.tell(cx);
            } else {
                self.take_over(&focus, cx);
            }
            return;
        }
        if !self.held.is_empty() && cx.view.doc.font.glyph(&self.held).is_none() {
            // The letter was taken out: the one that stands in its place now is chosen.
            let at = self.lead_at.min(self.grid.len().saturating_sub(1));
            match self.grid.item(at).map(|i| Arc::clone(i.name())) {
                Some(next) => self.fall_to(&next, cx),
                None => self.held = focus,
            }
        } else if focus != self.held {
            self.take_over(&focus, cx);
            self.reveal(&focus, width, cx, words, kinds);
            self.lead_at = self.grid.place_of(&focus).unwrap_or(0);
        } else if let Some(at) = self.grid.place_of(&focus) {
            // Other letters show, or stand in another order.
            self.lead_at = at;
        }
        let selected = cx.old_window().view.tabs().selected().to_vec();
        if selected == self.told {
            return;
        }
        let names: Vec<Arc<str>> = selected.iter().map(|n| Arc::from(n.as_str())).collect();
        self.told = selected;
        if let Some(first) = names.first()
            && !names.iter().any(|n| self.grid.place_of(n).is_some())
        {
            self.reveal(first, width, cx, words, kinds);
        }
        let there: Vec<Arc<str>> = names.into_iter().filter(|n| self.grid.place_of(n).is_some()).collect();
        let Some(first) = there.first().cloned() else {
            self.picked.clear();
            self.on.clear();
            return;
        };
        let lead = if there.contains(&self.lead) {
            Arc::clone(&self.lead)
        } else {
            self.grid.reveal = Some(Arc::clone(&first));
            first
        };
        self.anchor = Arc::clone(&lead);
        self.choose(there, &lead, cx);
    }

    /// A set, a search or rules that do not show the letter one holds choose their first.
    fn enter_set(&mut self, cx: &mut PlaceCx<'_>) {
        let now = Showing { find: self.show.find.trim().to_string(), ..self.show.clone() };
        let sent = std::mem::take(&mut self.sent);
        if self.seen.as_ref() == Some(&now) && !sent {
            return;
        }
        let other = sent || self.seen.as_ref().is_some_and(|seen| seen.set != now.set || seen.also != now.also);
        let first = self.seen.replace(now).is_none() && !sent;
        if sent {
            // The letter held here before may be another one.
            self.grid.reveal = None;
        }
        if other && matches!(self.grid.item(0), Some(data::Item::Lacks(_))) && self.grid.place_of(&self.lead).is_some() {
            // What the font lacks is what one came for.
            self.grid.reveal = None;
            self.grid.top = true;
        } else if first || self.grid.place_of(&self.lead).is_some() {
            self.grid.reveal.get_or_insert_with(|| Arc::clone(&self.lead));
        } else if let Some(name) = self.grid.item(0).map(|i| Arc::clone(i.name())) {
            self.fall_to(&name, cx);
            self.grid.reveal = Some(name);
        } else if cx.view.doc.font.glyph(&self.lead).is_none() {
            // Nothing shows: a letter the font lacks is chosen only while one sees it.
            let held = Arc::clone(&self.held);
            let there = cx.view.doc.font.glyph(&held).is_some();
            self.anchor = Arc::clone(&held);
            cx.hold_own(&held);
            self.mark(there.then(|| Arc::clone(&held)).into_iter().collect(), &held, cx);
        }
    }

    fn act(&mut self, mut hits: Vec<Hit>, cx: &mut PlaceCx<'_>, words: &GlyphsWords) {
        // What was typed goes to the letters it was typed for before the same press chooses another one.
        hits.sort_by_key(|h| !matches!(h, Hit::Wrote(..)));
        if !hits.iter().any(|h| matches!(h, Hit::Band(..))) {
            self.band = None;
        }
        for hit in hits {
            match hit {
                Hit::Press(i, how) => self.press(i, how, cx),
                Hit::Cell(i, col, how) => self.press_cell(i, col, how, cx),
                Hit::Wrote(i, text, to) => self.wrote(i, text, to, cx, words),
                Hit::Choices(col, at) => self.open_choices(col, at),
                Hit::Sort(col) => self.sort_by(col),
                Hit::Zoom(by) => self.size = (self.size * by).clamp(*SIZES.start(), *SIZES.end()),
                Hit::Add(i) => {
                    if let Some(name) = self.grid.item(i).map(|t| Arc::clone(t.name())) {
                        self.add_names(&[name], "made", cx);
                    }
                }
                Hit::AddAll(cells) => self.add_group(cells, cx),
                Hit::Columns(at) => self.choose_columns(at),
                Hit::Open(i) => {
                    if let Some(name) = self.grid.item(i).map(|t| Arc::clone(t.name())) {
                        self.choose_one(&name, cx);
                        self.open_chosen(cx);
                    }
                }
                Hit::Menu(i, at) => {
                    if let Some(name) = self.grid.item(i).map(|t| Arc::clone(t.name()))
                        && !self.on.contains(&name)
                    {
                        self.choose_one(&name, cx);
                    }
                    self.menu = Some(at);
                }
                Hit::Move(names, side, beside) => cx.run("glyph.reorder", json!({ "glyphs": strings(&names), (side): &*beside })),
                Hit::Band(cells, adds) => {
                    let picked = &self.picked;
                    let mut names = self.band.get_or_insert_with(|| if adds { picked.clone() } else { Vec::new() }).clone();
                    let mut seen: HashSet<Arc<str>> = names.iter().cloned().collect();
                    let touched = cells.iter().filter_map(|i| self.grid.item(*i)).map(|t| Arc::clone(t.name()));
                    names.extend(touched.filter(|n| seen.insert(Arc::clone(n))));
                    if names.is_empty() {
                        names.push(Arc::clone(&self.lead));
                    }
                    if names != self.picked
                        && let Some(last) = names.last().cloned()
                    {
                        self.anchor = names.first().cloned().unwrap_or_else(|| Arc::clone(&last));
                        self.choose(names, &last, cx);
                    }
                }
            }
        }
    }

    fn press(&mut self, i: usize, how: How, cx: &mut PlaceCx<'_>) {
        let Some(name) = self.grid.item(i).map(|t| Arc::clone(t.name())) else { return };
        match how {
            How::Alone => self.choose_one(&name, cx),
            How::Toggle => {
                self.anchor = Arc::clone(&name);
                let mut names = self.picked.clone();
                if self.on.contains(&name) && names.len() > 1 {
                    names.retain(|n| *n != name);
                } else if !self.on.contains(&name) {
                    names.push(name);
                }
                if let Some(last) = names.last().cloned() {
                    self.choose(names, &last, cx);
                }
            }
            How::Range => {
                let from = self.grid.place_of(&self.anchor).unwrap_or(i);
                let mut seen = HashSet::new();
                let names = self.grid.between(from, i).map(|t| Arc::clone(t.name())).filter(|n| seen.insert(Arc::clone(n))).collect();
                self.choose(names, &name, cx);
            }
        }
    }

    /// Takes the sign `c`, typed over the letters at the time `now`. Alone it jumps to its letter. One that comes soon after
    /// another makes a name or a word of them: they go into the search field, which takes what follows. Without the left
    /// pane there is no field, and the letters are narrowed all the same.
    fn sign(&mut self, c: char, now: f64, cx: &mut PlaceCx<'_>) {
        let mut run = self.goes_on(now).unwrap_or_default();
        run.push(c);
        if run.chars().nth(1).is_some() {
            self.show.find.clone_from(&run);
            self.focus_find = true;
        } else {
            self.jump(c, cx);
        }
        self.run = Some((now, run));
    }

    /// Takes what was typed so far when a sign at the time `now` still goes on with it.
    fn goes_on(&mut self, now: f64) -> Option<String> {
        self.run.take().filter(|(then, _)| now - then < GOES_ON).map(|(_, run)| run)
    }

    /// Goes to the letter for `c`, or shows it pale so it can be added.
    fn jump(&mut self, c: char, cx: &mut PlaceCx<'_>) {
        match cx.view.doc.letter(c).cloned() {
            Some(name) => self.go_to(&name, cx),
            None => self.show.find = c.to_string(),
        }
    }

    /// Chooses `name` and brings it into view, among all letters when the set does not show it.
    fn go_to(&mut self, name: &Arc<str>, cx: &mut PlaceCx<'_>) {
        if self.grid.place_of(name).is_none() {
            self.show_every();
        }
        self.choose_one(name, cx);
        self.grid.reveal = Some(Arc::clone(name));
    }

    fn zoom(&mut self, by: f32) {
        self.resize(self.size * by);
    }

    /// A new size; the chosen letter keeps its height while it is in view.
    fn resize(&mut self, size: f32) {
        if size.is_finite() {
            self.grid.keep(&self.lead);
            self.size = size.clamp(*SIZES.start(), *SIZES.end());
        }
    }

    /// What a set is called on the chip above the grid: a language and a ready-made set in the language of `t`.
    fn set_name(&self, set: &Set, words: &GlyphsWords, kinds: &LetterWords, labels: &LabelNames, t: &Tongue) -> String {
        match set {
            Set::All => kinds.all.as_str().to_string(),
            Set::Kind(kind) => kinds.kind(*kind).to_string(),
            Set::Missing => words.missing_group.as_str().to_string(),
            Set::Mark(mark) => labels.label(*mark).to_string(),
            Set::Noted => words.noted.as_str().to_string(),
            Set::Changed => words.changed.as_str().to_string(),
            Set::Off => words.off.as_str().to_string(),
            Set::Empty => words.empty.as_str().to_string(),
            Set::Stale => words.stale.as_str().to_string(),
            Set::Unmatched => words.unmatched.as_str().to_string(),
            Set::Issues => words.issues.as_str().to_string(),
            Set::Language(key) => self.known.covers.iter().find(|c| c.key == *key).map_or_else(|| key.clone(), |c| c.called(t).into_owned()),
            Set::Ready(id) => self.known.sets_have.iter().find(|one| one.id == *id).map_or_else(|| id.clone(), |one| t.name(&one.name).into_owned()),
            Set::Own(path) => self.known.own.iter().find(|o| o.path == *path).map(|o| o.name.clone()).unwrap_or_default(),
            Set::Shown(shown) => t.message(&shown.title).into_owned(),
            Set::Tag(tag) => tag.clone(),
            Set::Status(code) => self.known.facts.own.iter().find(|(def, _)| def.code == *code).map(|(def, _)| def.name.clone()).unwrap_or_default(),
        }
    }

    /// The popover behind Display.
    fn display(&mut self, ui: &mut Ui, words: &GlyphsWords) {
        let button = Button::new(words.display.as_str()).icon(Icon::Display);
        // Room for the chevron of what opens something.
        let wide = button.width(ui) + part::CHEVRON_ROOM;
        let rect = ui.allocate_space(egui::vec2(wide, part::field())).1;
        let opener = button.show(ui, rect);
        let chevron = egui::Rect::from_center_size(pos2(rect.right() - part::L, rect.center().y), egui::Vec2::splat(part::CHEVRON));
        kit::icon::paint(ui.painter(), kit::Way::of(rect).rect(chevron), Icon::Down, part::CHEVRON, Look::of(ui).quiet);
        let sorts = [
            panel::Choice::new(Sort::Alphabet, words.alphabet.as_str()),
            panel::Choice::new(Sort::Unicode, words.unicode.as_str()),
            panel::Choice::new(Sort::Name, words.by_name.as_str()),
            panel::Choice::new(Sort::Font, words.font_order.as_str()),
        ];
        let (sort, beside, missing, colors, caption) = (self.show.sort, self.show.beside, !self.show.hide_missing, self.colors, self.caption);
        // The heads sort the table, and its columns say what stands under the letters elsewhere.
        let (table, lines) = (self.way == Way::Table, self.way == Way::Lines);
        let statuses = !self.known.facts.own.is_empty();
        let turned = panel::popover(ui, &opener, words.display.as_str(), part::POPOVER, |ui| {
            let mut turned = (sort, beside, missing, colors, caption);
            let field = panel::row(ui, words.sort_label.as_str());
            if let Some(to) = List::new(words.sort_label.as_str(), Some(&sort), &sorts).off(table).show(ui, field) {
                turned.0 = to;
            }
            if let Some(to) = panel::switch(ui, words.accents_beside.as_str(), Some(beside), table) {
                turned.1 = to;
            }
            if let Some(to) = panel::switch(ui, words.show_missing.as_str(), Some(missing), false) {
                turned.2 = to;
            }
            if let Some(to) = panel::switch(ui, words.show_labels.as_str(), Some(colors), false) {
                turned.3 = to;
            }
            let head = ui.allocate_space(egui::vec2(ui.available_width(), part::check())).1;
            kit::lay_line(ui, head.left_center(), words.below.as_str(), font(part::TEXT), Look::of(ui).quiet, head.width());
            let off = table || lines;
            if let Some(on) = panel::check(ui, words.name.as_str(), Some(caption.name), off) {
                turned.4.name = on;
            }
            if let Some(on) = panel::check(ui, words.unicode.as_str(), Some(caption.code), off) {
                turned.4.code = on;
            }
            if let Some(on) = panel::check(ui, words.width.as_str(), Some(caption.width), off) {
                turned.4.width = on;
            }
            if let Some(on) = panel::check(ui, words.sidebearings.as_str(), Some(caption.sides), off) {
                turned.4.sides = on;
            }
            if statuses && let Some(on) = panel::check(ui, words.state.as_str(), Some(caption.status), off) {
                turned.4.status = on;
            }
            turned
        });
        if let Some(turned) = turned
            && turned != (sort, beside, missing, colors, caption)
        {
            (self.show.sort, self.show.beside, self.colors, self.caption) = (turned.0, turned.1, turned.3, turned.4);
            self.show.hide_missing = !turned.2;
            self.grid.reveal = Some(Arc::clone(&self.lead));
            ui.ctx().request_repaint();
        }
    }

    /// What narrows the grid, each with a cross: the one way back. The chips end at `end`, counted from the left of the row.
    fn chips(&mut self, ui: &mut Ui, end: f32, words: &GlyphsWords) {
        let (kinds, labels, t) = (Env::of(ui).words::<LetterWords>(), LabelNames::of(ui), Tongue::of(ui));
        let mut sets: Vec<Set> = Vec::new();
        if self.show.set != Set::All {
            sets.push(self.show.set.clone());
        }
        sets.extend(self.show.also.iter().cloned());
        let way = kit::Way::of(ui.max_rect());
        let line = way.rect(ui.available_rect_before_wrap());
        let room = egui::vec2((end - line.left()).max(0.0), part::chip());
        if sets.is_empty() || room.x <= 0.0 {
            return;
        }
        let rect = way.rect(egui::Rect::from_min_size(pos2(line.left(), line.center().y - room.y / 2.0), room));
        let names: Vec<String> = sets.iter().map(|set| self.set_name(set, words, &kinds, &labels, &t)).collect();
        // One line that scrolls: every chip can be reached and taken off.
        let text = Look::of(ui).text;
        let wide: f32 = names.iter().map(|name| kit::lay(ui.painter(), name, font(part::TEXT), text).size().x.ceil() + CHIP_ROOM).sum();
        let done = kit::part(ui, rect, "chips", Layout::top_down(Align::Min), |ui| {
            kit::way::scroll_row(ui, "chips", |ui| {
                let all = ui.allocate_space(egui::vec2(wide.max(room.x), part::chip())).1;
                kit::part(ui, all, "row", Layout::top_down(Align::Min), |ui| panel::tags(ui, &names, "", words.remove_filter.as_str()))
            })
        });
        let Some(panel::Tag::Remove(nth)) = done else { return };
        match sets.get(nth) {
            Some(set) if self.show.set == *set => {
                self.show.set = if self.show.also.is_empty() { Set::All } else { self.show.also.remove(0) };
            }
            Some(set) => self.show.also.retain(|one| one != set),
            None => {}
        }
        ui.ctx().request_repaint();
    }
}

fn strings(names: &[Arc<str>]) -> Vec<String> {
    names.iter().map(|n| n.to_string()).collect()
}

/// The character a key finds: what the system says was typed, else the letter in the key's own name.
fn sign_of(press: Press) -> Option<char> {
    if press.text.is_some() {
        return press.text.filter(|c| findable(*c));
    }
    let name = press.key.symbol_or_name();
    let mut chars = name.chars();
    let c = chars.next().filter(|c| c.is_alphabetic() && chars.next().is_none())?;
    if press.mods.shift { Some(c) } else { c.to_lowercase().next() }
}

/// Whether typing `c` over the grid finds it. The figures are the weights and the backslash the panes.
fn findable(c: char) -> bool {
    !(c.is_whitespace() || c.is_control() || c.is_ascii_digit() || c == '\\')
}

/// Whether `key` does nothing by itself: Shift and its like come as keys too.
fn modifies(key: Key) -> bool {
    matches!(key, Key::ShiftLeft | Key::ShiftRight | Key::ControlLeft | Key::ControlRight | Key::AltLeft | Key::AltRight)
}

/// Whether `c` goes on with a name or a word that is being typed. The figures do; `+`, `/` and `,` keep their own work.
fn goes_in_name(c: char) -> bool {
    c.is_ascii_digit() || (findable(c) && !matches!(c, '+' | '/' | ','))
}

/// The room of the slider for the size with its field and reset.
const SLIDER: f32 = 220.0;
/// Below this width of its room the slider is left out, beside another place in a small window: the keys and the wheel stay.
const SLIDER_LEAST: f32 = 120.0;
/// What a chip takes beside its words: its padding, its cross and the gap after it.
const CHIP_ROOM: f32 = 40.0;
/// The common sizes behind the field.
const COMMON: [f64; 6] = [24.0, 36.0, 48.0, 72.0, 96.0, 144.0];

impl Place for Glyphs {
    fn carry(&mut self, change: &FontChange) {
        self.properties.carry(change);
        if self.doc == Some(change.document)
            && let Some(names) = Names::of(change)
            && !names.same_glyphs()
        {
            self.carry_names(&names);
        }
        if self.doc != Some(change.document) {
            return;
        }
        for step in &change.steps {
            match *step {
                // Of several, the first one taken back is the one that led to what was chosen.
                StepChange::Undone(step) => {
                    if let Some(stepped) = &mut self.stepped {
                        stepped.step.get_or_insert(step);
                    }
                }
                // Also one that was asked for in another place, which leaves the choice here alone.
                StepChange::Redone(step) => {
                    if let Some(at) = self.ahead.iter().position(|(undone, _)| *undone == step) {
                        let (_, choice) = self.ahead.remove(at);
                        if let Some(stepped) = &mut self.stepped {
                            stepped.comes = Some(choice);
                        }
                    }
                }
                // A new step leaves nothing to redo.
                StepChange::Made(_) => self.ahead.clear(),
                StepChange::FoldedInto(_) | StepChange::Withdrawn(_) => {}
            }
        }
    }

    /// The rest goes when the font shows here ([`Glyphs::begin`]).
    fn another_font(&mut self) {
        self.properties = Properties::default();
        (self.menu, self.band, self.grid.moving) = (None, None, None);
    }

    fn options(&mut self, ui: &mut Ui, _: &mut PlaceCx<'_>) {
        let words = Env::of(ui).words::<GlyphsWords>();
        ui.spacing_mut().item_spacing.x = part::S;
        let ways = [
            Segment::icon(Way::Grid, Icon::Grid, words.grid.as_str()),
            Segment::icon(Way::Lines, Icon::ViewLines, words.lines.as_str()),
            Segment::icon(Way::Table, Icon::ViewTable, words.table.as_str()),
        ];
        let rect = ui.allocate_space(egui::vec2(96.0, part::field())).1;
        if let Some(way) = panel::segments(ui, rect, Some(self.way), &ways) {
            self.way = way;
            self.table.stop();
            self.grid.reveal = Some(Arc::clone(&self.lead));
        }
        self.display(ui, &words);
        // The chips take what the slider and the plus leave.
        let right = ui.max_rect().right() - SLIDER - part::slot() - 4.0 * part::S;
        self.chips(ui, right, &words);
        ui.with_layout(kit::from_end(Align::Center), |ui| {
            let side = part::slot();
            let at = ui.allocate_space(egui::vec2(side, side)).1;
            if IconButton::new(Icon::Plus, words.add.as_str()).key("+").show(ui, at).clicked() {
                self.open_add(Source::Type);
            }
            ui.add_space(part::S);
            if ui.available_width() < SLIDER_LEAST {
                return;
            }
            let rect = ui.allocate_space(egui::vec2(SLIDER.min(ui.available_width()), part::field())).1;
            let number = Number::new(words.glyph_size.as_str(), Some(f64::from(self.size)))
                .range(f64::from(*SIZES.start())..=f64::from(*SIZES.end()))
                .unit("pt")
                .decimals(0)
                .common(&COMMON)
                // The rows of the table have one size.
                .off(self.way == Way::Table);
            let turn = Slider::new(number).usual(f64::from(USUAL), words.reset_size.as_str()).log().show_in(ui, rect);
            match turn {
                Some(Turn::Begin) => self.size_before = self.size,
                Some(Turn::To(size) | Turn::Done(size) | Turn::Put(size)) => self.resize(size as f32),
                Some(Turn::Back) => self.resize(self.size_before),
                None => {}
            }
        });
    }

    fn left(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>) {
        self.sets(ui, cx);
    }

    fn middle(&mut self, ui: &mut Ui, canvas: &Response, cx: &mut PlaceCx<'_>) {
        // A field that does not show would take the keyboard whenever its pane comes back.
        let left_showed = std::mem::take(&mut self.left_showed);
        self.focus_find &= left_showed;
        self.in_find &= left_showed;
        let enter_find = std::mem::take(&mut self.enter_find) && left_showed;
        if ui.input(|i| i.pointer.any_pressed()) {
            self.run = None;
        }
        let words = Env::of(ui).words::<GlyphsWords>();
        let kinds = Env::of(ui).words::<LetterWords>();
        if self.labels != cx.app.labels {
            // The sections have the names in their titles.
            self.labels = Arc::clone(&cx.app.labels);
            self.known.epoch += 1;
        }
        self.words = Some(Arc::clone(&words));
        self.begin(cx);
        if !self.stand_in(cx) {
            return;
        }
        self.learn(cx);
        let waited = self.known.checking && self.known.issues.is_none();
        self.known.check_issues(cx);
        if waited && !self.known.checking && self.show.set == Set::Issues {
            // The first answer came: the set is entered now ([`Glyphs::enter_set`]).
            self.seen = Some(Showing::default());
        }
        let dialog = crate::dialogs::windows::modal_open(ui.ctx());
        if std::mem::replace(&mut self.dialog, dialog) && !dialog {
            self.own_due = OWN_DUE;
        }
        // A drag in the place beside changes the font in every pass: what takes a look at all letters waits for its end.
        let rests = !ui.input(|i| i.pointer.any_down());
        if rests {
            self.known.check_links(cx);
            if self.known.check_masters(cx) {
                ui.ctx().request_repaint();
            }
        }
        let before = Rc::clone(&self.known.own);
        if self.known.own_is_old(cx) || (rests && self.known.own_is_stale(cx)) {
            self.known.read_own(cx);
        }
        if self.own_due > 0 {
            self.own_due -= 1;
            self.known.read_own(cx);
            ui.ctx().request_repaint();
        }
        // A set that got another name, or stands in a folder that did, goes on showing.
        for set in std::iter::once(&mut self.show.set).chain(&mut self.show.also) {
            if let Set::Own(path) = set
                && let Some(now) = data::renamed(&before, &self.known.own, path)
            {
                *path = now;
            }
        }
        if !self.known.has(&self.show.set) {
            self.show.set = Set::All;
        }
        let known = &self.known;
        self.show.also.retain(|set| known.has(set));
        let width = ui.available_width();
        self.lay(width, cx, &words, &kinds);
        self.follow(width, cx, &words, &kinds);
        self.enter_set(cx);
        if enter_find {
            self.open_found(cx);
        }
        self.dialogs(ui, cx, &words);
        let style = self.style();
        let (stale, unmatched) = (Rc::clone(&self.known.stale), Rc::clone(&self.known.unmatched));
        // The button stands under the last letters, or under what one sees of a long list. A press on it takes the keyboard from
        // the search field: until the pointer is up it stays the one that was pressed.
        let (pressed, up) = ui.input(|i| {
            let at = if i.pointer.primary_pressed() { i.pointer.interact_pos() } else { None };
            (at, !i.pointer.primary_down() && !i.pointer.primary_released())
        });
        self.adds_held = !up && (self.adds_held || pressed.zip(self.adds_at).is_some_and(|(at, button)| button.contains(at)));
        if !self.adds_held || self.enter_adds.is_none() {
            self.adds_found = self.in_find;
            let says = self.says_adds(WindowHost::of(ui.ctx()).typing(), cx, &words);
            self.enter_adds = says.filter(|_| !(self.right_shows && self.adds_chosen()));
        }
        let labels = Arc::clone(&cx.app.labels);
        let extra = Extra { table: &self.table, labels: &labels, stale: &stale, unmatched: &unmatched };
        let room = ui.available_rect_before_wrap();
        let told = room.with_min_y((room.bottom() - STATUS).max(room.top()));
        let whole = room.with_max_y(told.top());
        let foot = if self.enter_adds.is_some() { ADDS } else { 0.0 };
        let paper = whole.with_max_y((whole.bottom() - foot).max(whole.top()));
        let hits = kit::part(ui, paper, "letters", Layout::top_down(Align::Min), |ui| {
            self.grid.show(ui, canvas, cx, &style, (&self.on, &self.lead), &extra, &words)
        });
        let last = self.adds_at.take();
        if let Some(line) = self.enter_adds.clone() {
            let top = (paper.top() + self.grid.end()).min(paper.bottom());
            let wide = whole.width() - 2.0 * grid::SIDE;
            let room = egui::Rect::from_min_size(pos2(whole.left() + grid::SIDE + gap::XS, top), egui::vec2(wide, ADDS));
            let room = kit::Way::of(whole).rect(room);
            // A press that is held or goes away from the button would be a drag for the letters behind it, and choose others.
            if let Some(last) = last {
                ui.interact(last, cx.slot.with("glyphs.adds.behind"), Sense::drag());
            }
            let cut = kit::lay(ui.painter(), &line, font(size::TEXT), Look::of(ui).text).size().x + 2.0 * gap::M > room.width();
            let button = kit::part(ui, room, "adds", Layout::left_to_right(Align::Center), |ui| kit::button(ui, &line, cut, true));
            let button = if cut { button.on_hover_text(&line) } else { button };
            self.adds_at = Some(button.rect);
            if button.clicked() {
                self.add_as_enter(cx);
            }
        }
        self.act(hits, cx, &words);
        self.tell_set(cx);
        self.status(ui, told, cx, &words);
        self.table.tend(&cx.view.doc.font);
        // With the pointer: Enter and Space on the paper that has the keyboard count as a click too.
        if canvas.clicked_by(PointerButton::Primary) {
            let lead = Arc::clone(&self.lead);
            self.choose_one(&lead, cx);
        }
        self.letter_menu(ui, canvas, cx, &words);
        self.table_menus(ui, canvas, cx, &words);
    }

    fn right_shows(&mut self, shows: bool) {
        self.right_shows = shows;
    }

    fn right(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>) {
        let words = Env::of(ui).words::<GlyphsWords>();
        let names = self.real(cx);
        let row = |id: &'static str, words: &str| MenuRow::new(id, words).off(names.is_empty());
        let [fold, open] = panel::fold_rows(ui);
        let menu = [
            fold,
            open,
            MenuRow::Line,
            row("rename", words.rename.as_str()),
            row("batch", words.change_them.as_str()),
            MenuRow::Line,
            row("duplicate", words.duplicate.as_str()),
            row("alternate", words.alternate.as_str()),
        ];
        let id = cx.slot.with("glyphs.properties");
        let (_, picked) = panel::tabs(ui, id, &[words.properties.as_str()], 0, (words.panel_menu.as_str(), &menu));
        match picked {
            Some("rename") => self.rename(names, cx),
            Some("batch") => self.change(cx),
            Some("duplicate") => cx.run("glyph.duplicateGlyph", json!({ "glyphs": strings(&names) })),
            Some("alternate") => cx.run("glyph.makeAlternate", json!({ "glyphs": strings(&names) })),
            Some(row) => {
                panel::fold_picked(row, cx);
            }
            None => {}
        }
        let thing = self.thing(cx);
        let mut of = Of::new(&thing);
        self.properties.show_in_pane(ui, &mut of, cx);
        cx.folding = None;
        if let Some(name) = of.to {
            self.choose_one(&name, cx);
            self.grid.reveal = Some(name);
            ui.ctx().request_repaint();
        }
        if self.properties.wants_rename() {
            let names = self.real(cx);
            self.rename(names, cx);
            ui.ctx().request_repaint();
        }
    }

    fn key(&mut self, ui: &Ui, press: Press, cx: &mut PlaceCx<'_>) -> bool {
        if modifies(press.key) {
            // On its way to the next sign of a name.
            return false;
        }
        // Option and AltGr write signs: what is typed with them counts, unless it is the key's own letter.
        let sign = press.text.is_some_and(|c| !c.is_ascii_alphanumeric());
        if press.mods.command || ((press.mods.ctrl || press.mods.alt) && !sign) {
            self.run = None;
            return false;
        }
        if self.grid.holds_keys(press.key, cx.now()) {
            ui.ctx().request_repaint();
            return true;
        }
        // Shift makes other signs of the keys that zoom, add and search.
        let types = |c: char| press.text.is_none_or(|text| text == c);
        if self.open.is_some() {
            // A dialog in a window of its own is answered before the place goes on.
            if press.key == Key::Escape {
                self.open = None;
                ui.ctx().request_repaint();
            }
            return true;
        }
        let now = ui.input(|i| i.time);
        if !press.repeat
            && let Some(run) = self.goes_on(now)
            && let Some(c) = press.text.or_else(|| sign_of(press)).filter(|c| goes_in_name(*c))
        {
            self.run = Some((now, run));
            self.sign(c, now, cx);
            ui.ctx().request_repaint();
            return true;
        }
        let in_table = self.way == Way::Table;
        match press.key {
            Key::ArrowLeft | Key::ArrowRight if in_table && !press.mods.shift => {
                self.table.go(press.key);
                self.grid.reveal_column = true;
            }
            Key::Enter if in_table && self.table.at != Col::Letter && !self.real(cx).is_empty() => {
                if !press.repeat {
                    self.write_cell(cx);
                    self.grid.reveal = Some(Arc::clone(&self.lead));
                }
            }
            Key::ArrowLeft | Key::ArrowRight | Key::ArrowUp | Key::ArrowDown | Key::PageUp | Key::PageDown | Key::Home | Key::End => {
                let to = match self.grid.place_of(&self.lead) {
                    Some(from) => self.grid.step(from, press.key),
                    None => Some(0),
                };
                if let Some(to) = to {
                    self.press(to, if press.mods.shift { How::Range } else { How::Alone }, cx);
                    self.grid.reveal = Some(Arc::clone(&self.lead));
                }
            }
            Key::Enter if !press.repeat => self.open_chosen(cx),
            Key::Delete | Key::Backspace if !press.repeat => {
                if !self.real(cx).is_empty() {
                    cx.fire(CommandRef::new("glyph.removeGlyph"));
                }
            }
            Key::F2 => {
                let names = self.real(cx);
                self.rename(names, cx);
            }
            Key::Insert => self.open_add(Source::Type),
            Key::Plus if types('+') => self.open_add(Source::Type),
            Key::Slash if types('/') => self.focus_find = true,
            Key::Comma if types(',') => self.zoom(1.0 / ZOOM),
            Key::Period if types('.') => self.zoom(ZOOM),
            Key::Escape if !self.show.find.is_empty() => self.show.find.clear(),
            Key::Escape if !self.show.also.is_empty() => self.show.also.clear(),
            Key::Escape if self.show.set != Set::All => self.show.set = Set::All,
            Key::Escape if self.picked.len() > 1 => {
                let lead = Arc::clone(&self.lead);
                self.choose_one(&lead, cx);
            }
            _ => match sign_of(press) {
                // A held key stays at its letter.
                Some(_) if press.repeat => {}
                Some(c) => self.sign(c, now, cx),
                None => return false,
            },
        }
        if press.key != Key::Escape {
            cx.uses_middle(ui.ctx());
        }
        ui.ctx().request_repaint();
        true
    }

    fn close_page(&mut self, _: &mut PlaceCx<'_>) -> bool {
        self.open.take().is_some()
    }

    fn typed(&mut self, ui: &Ui, text: &str, _: bool, cx: &mut PlaceCx<'_>) -> bool {
        let Some(typed) = one(text) else { return false };
        let now = ui.input(|i| i.time);
        let run = self.goes_on(now);
        let finds = self.open.is_none() && if run.is_some() { goes_in_name(typed) } else { findable(typed) };
        if finds {
            self.run = run.map(|run| (now, run));
            self.sign(typed, now, cx);
            ui.ctx().request_repaint();
        }
        finds
    }

    /// The step is the font's: Glyphs only notes what was chosen before it is taken.
    fn undo(&mut self, redo: bool, cx: &mut PlaceCx<'_>) -> bool {
        let font = Arc::clone(&cx.view.doc.font);
        let chosen = self.picked.iter().chain([&self.lead, &self.held]).filter(|n| font.glyph(n).is_some());
        let mut had: Vec<Arc<str>> = Vec::new();
        let mut seen = HashSet::new();
        had.extend(chosen.filter(|n| seen.insert(Arc::clone(n))).cloned());
        let picked = if self.picked.is_empty() { vec![Arc::clone(&self.lead)] } else { self.picked.clone() };
        self.stepped = Some(Stepped { redo, had, chosen: (picked, Arc::clone(&self.lead)), step: None, comes: None });
        false
    }

    fn open(&mut self, at: &Value, _: &mut PlaceCx<'_>) {
        self.showed = false;
        if !self.lead.is_empty() {
            self.grid.reveal = Some(Arc::clone(&self.lead));
        }
        // Letters that came into the font from outside the places: `{"choose": [names]}` chooses them.
        if let Some(names) = at.get("choose").and_then(Value::as_array) {
            self.arrived = names.iter().filter_map(Value::as_str).map(Arc::from).collect();
        }
        // `{"add": true}` opens Add Glyphs, `"languages"`, `"sets"` and `"font"` at that tab of it. With `"font"` the glyphs
        // can come from the font file at `path`.
        self.asked = at.get("add").is_some();
        match at.get("add") {
            Some(Value::Bool(true)) => self.open_add(Source::Type),
            Some(Value::String(tab)) if tab == "languages" => self.open_add(Source::Languages),
            Some(Value::String(tab)) if tab == "sets" => self.open_add(Source::Sets),
            Some(Value::String(tab)) if tab == "font" => self.open_from_font(at.get("path").and_then(Value::as_str)),
            _ => {}
        }
        // Search sends a list by its id: `{"set": "latin-core"}`, `{"language": "latin/de"}`, or an own set by its path,
        // `{"own": ["filters", "Mine"]}`. One that is not there gives way to all letters.
        let text = |key: &str| at.get(key).and_then(Value::as_str).map(str::to_string);
        let path = || at.get("own").and_then(Value::as_array).map(|p| p.iter().filter_map(Value::as_str).map(str::to_string).collect());
        if let Some(set) = text("set").map(Set::Ready).or_else(|| text("language").map(Set::Language)).or_else(|| path().map(Set::Own)) {
            self.show_every();
            self.show.set = set;
            self.sent = true;
        }
        // Other places send lists: `{"show": {"title": "…", "names": […]}}`, with `"selected": true` to select all in it. The
        // title is English.
        if let Some(show) = at.get("show") {
            let names = show.get("names").and_then(Value::as_array).into_iter().flatten();
            let names: Vec<Arc<str>> = names.filter_map(Value::as_str).map(Arc::from).collect();
            let title = show.get("title").and_then(Value::as_str).unwrap_or_default().to_string();
            self.to_choose = if show.get("selected") == Some(&Value::Bool(true)) { names.clone() } else { Vec::new() };
            self.show_every();
            self.show.set = Set::Shown(Rc::new(data::Shown { title, names }));
            self.sent = true;
        }
    }

    fn answer(&mut self, tag: &'static str, out: &Result<Value, String>, cx: &mut PlaceCx<'_>) {
        self.own_due = OWN_DUE;
        let moving = self.moving.take_if(|_| tag == "moved");
        // A changed set that moves to the other shelf keeps its dialog until the answer: refused, the rules are still there.
        if tag == "dialog" || (tag == "moved" && matches!(self.open, Some(dialog::Open::Smart(_)))) {
            self.dialog_answer(out, cx);
        }
        let Ok(reply) = out else { return };
        match tag {
            "moved" => {
                self.known.read_own(cx);
                if let Some(path) = moving {
                    self.show.set = Set::Own(path);
                }
            }
            "renamed" | "named" => {
                let text = |key: &str| reply.get(key).and_then(Value::as_str);
                let (Some(name), Some(typed)) = (text("glyph"), text("typed")) else { return };
                if tag == "renamed" {
                    self.table.renamed(&self.lead, name);
                    self.choose_one(&name.into(), cx);
                    self.grid.reveal = Some(Arc::clone(&self.lead));
                }
                if name != typed
                    && let Some(words) = &self.words
                {
                    let usual = fill(&fill(words.usual_name.as_str(), "name", name), "typed", typed);
                    // This stands in the place of the command's own notice.
                    let said = match cx.app.notice("glyph.rename", reply) {
                        Some(told) => format!("{usual} · {}", told.shown),
                        None => usual,
                    };
                    cx.say(said);
                }
            }
            "made" => {
                self.say_added(reply, cx);
                self.arrived = reply.get("added").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str).map(Arc::from).collect();
            }
            "open" => {
                self.say_added(reply, cx);
                let added: Vec<&str> = reply.get("added").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str).collect();
                // Of a letter and its joined forms the letter opens.
                let is_form = |name: &&str| added.iter().any(|base| name.strip_prefix(base).is_some_and(|rest| rest.starts_with('.')));
                if let Some(name) = added.iter().copied().find(|n| !is_form(n)) {
                    self.open_letters(&[name.into()], cx);
                }
            }
            _ => {}
        }
    }

    fn save(&self) -> Value {
        let way = match self.way {
            Way::Grid => "grid",
            Way::Lines => "lines",
            Way::Table => "table",
        };
        let sort = match self.show.sort {
            Sort::Alphabet => "alphabet",
            Sort::Unicode => "unicode",
            Sort::Name => "name",
            Sort::Font => "font",
        };
        let caption = self.caption;
        json!({
            "points": self.size,
            "below": { "name": caption.name, "code": caption.code, "width": caption.width, "sides": caption.sides, "status": caption.status },
            "sort": sort,
            "beside": self.show.beside,
            "hideMissing": self.show.hide_missing,
            "labelColors": self.colors,
            "way": way,
            "table": self.table.save(),
        })
    }

    fn restore(&mut self, state: &Value) {
        if let Some(size) = state.get("points").and_then(Value::as_f64).filter(|s| s.is_finite()) {
            self.size = (size as f32).clamp(*SIZES.start(), *SIZES.end());
        }
        let below = |key: &str, else_: bool| state.get("below").and_then(|b| b.get(key)).and_then(Value::as_bool).unwrap_or(else_);
        let (name, code, width) = (below("name", true), below("code", false), below("width", false));
        self.caption = Caption { name, code, width, sides: below("sides", false), status: below("status", false) };
        let on = |key: &str| state.get(key).and_then(Value::as_bool).unwrap_or(false);
        self.show.sort = match state.get("sort").and_then(Value::as_str) {
            Some("unicode") => Sort::Unicode,
            Some("name") => Sort::Name,
            Some("font") => Sort::Font,
            _ => Sort::Alphabet,
        };
        self.show.beside = on("beside");
        self.show.hide_missing = on("hideMissing");
        self.colors = state.get("labelColors").and_then(Value::as_bool).unwrap_or(true);
        self.way = match state.get("way").and_then(Value::as_str) {
            Some("table") => Way::Table,
            Some("lines") => Way::Lines,
            _ => Way::Grid,
        };
        if let Some(table) = state.get("table") {
            self.table.restore(table);
        }
    }

    fn points_itself(&self) -> bool {
        true
    }
}

/// Puts Font View in front in the old window, at the master `master`: commands of the menus act on what is chosen there.
pub(super) fn take_menus(app: &mut GlyphCraftApp, master: Option<&str>) {
    if !app.view.tabs().font_view_shows() {
        crate::shell::tabs::show(app, None);
    }
    if master.is_some() && app.view.tab().master.as_deref() != master {
        if let Err(error) = crate::shell::masters::select_master(app, &json!({ "master": master })) {
            log::warn!("{error}");
        }
        app.view_changed();
    }
    crate::places::frame::old_window::note(app);
}

#[cfg(test)]
mod dialog_tests;
#[cfg(test)]
mod tests;
