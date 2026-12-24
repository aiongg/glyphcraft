//! The ready-made sets of letters, by script, for every place that lists them: Start begins a font with them, Glyphs shows
//! what the font has of them and adds the rest. They stand beside the languages ([`super::language_list`]).
//!
//! A set names every glyph it needs, joined forms, small capitals and alternates among them. A language names only
//! characters. Each set says in a line which languages it covers, or which signs it has ([`ReadySet::about`]).

use std::collections::HashSet;
use std::rc::Rc;
use std::sync::Arc;

use craft::ui::runtime::env::Env;
use egui::{Align2, Color32, Layout, Rect, Ui, pos2, vec2};
use glyphcraft_engine::language_list::folded;
use glyphcraft_engine::ready_letters::{self, Covers, Letter, of_set, once};
use glyphcraft_model::glyphdata::signs::{SIGNS, also_called};
use glyphcraft_model::glyphdata::{GlyphData, sets};

use crate::places::kit::{self, Icon, say};
use crate::places::tokens::{Look, bold, font, gap, size};

craft::ui::words! {
    /// The words of the lists of sets and languages.
    pub struct ReadyWords {
        sets: "glyphcraftReadySets.sets" = "Sets";
        languages: "glyphcraftReadySets.languages" = "Languages";
        /// The line about a set: how many languages it has every letter of, and a few of them.
        covers: template "glyphcraftReadySets.covers" = "{n} languages: {some}…";
        covers_joined: template "glyphcraftReadySets.coversJoined" = "{n} languages, with joined forms: {some}…";
        /// The same where all of them are named.
        few_joined: template "glyphcraftReadySets.fewJoined" = "{some}, with joined forms";
        /// The line about a set that has no language by itself.
        adds: "glyphcraftReadySets.adds" = "Adds to the other sets";
        more: "glyphcraftReadySets.more" = "More sets";
        /// What Search says beside a set, and beside a language.
        set: "glyphcraftReadySets.set" = "Set";
        language: "glyphcraftReadySets.language" = "Language";
    }
}

/// A set of letters that comes with the app.
#[derive(Clone, Debug, PartialEq)]
pub struct ReadySet {
    pub id: String,
    pub name: String,
    /// The glyph data's id of its script, and the script's name.
    pub script: String,
    pub script_name: String,
    /// The one a font of its script begins with.
    pub default: bool,
    pub letters: Vec<Letter>,
    /// The languages it has every letter of.
    pub covers: Covers,
    /// Forms of joined letters are among its letters.
    pub joined: bool,
    /// The characters among its letters that are not of its script: figures, punctuation, letters of other scripts.
    pub shared: HashSet<u32>,
}

/// Most signs the line about a set of signs shows.
const SHOWN: usize = 12;

impl ReadySet {
    /// Whether a search for `query`, which is [`folded`], finds it.
    pub fn finds(&self, query: &str) -> bool {
        let names = [&self.name, &self.script_name, &self.id];
        names.into_iter().any(|t| folded(t).contains(query)) || also_called(&self.id).iter().any(|t| t.starts_with(query))
    }

    /// Its letters are signs that every script uses.
    pub fn is_signs(&self) -> bool {
        self.script == SIGNS
    }

    /// It is known by its characters, not by the languages it covers: signs, or the letters A to Z of one case.
    pub fn is_plain(&self) -> bool {
        self.is_signs() || !also_called(&self.id).is_empty()
    }

    /// The line about it: the languages it covers, the number of them first, or its first signs.
    pub fn about(&self, words: &ReadyWords) -> String {
        if self.is_plain() {
            let signs = self.letters.iter().filter_map(|l| l.code.and_then(char::from_u32));
            let mut line = signs.take(SHOWN).map(String::from).collect::<Vec<String>>().join(" ");
            if self.letters.len() > SHOWN {
                line.push_str(" …");
            }
            return line;
        }
        let some = self.covers.some.join(", ");
        if some.is_empty() {
            return words.adds.as_str().to_string();
        }
        let named = ("some", some.as_str());
        if self.covers.count <= self.covers.some.len() {
            return if self.joined { words.few_joined.fill(&[named]) } else { some };
        }
        let line = if self.joined { &words.covers_joined } else { &words.covers };
        line.fill(&[("n", self.covers.count.to_string().as_str()), named])
    }
}

/// Whether `name` ends as the forms of joined letters do: `beh-ar.init`.
fn is_joined(name: &str) -> bool {
    name.rsplit_once('.').is_some_and(|(_, form)| matches!(form, "init" | "medi" | "fina"))
}

/// The sets with the names of the glyph data, read once per glyph data.
#[derive(Default)]
pub struct Ready {
    read: Option<(Arc<GlyphData>, Rc<Vec<ReadySet>>)>,
}

impl Ready {
    pub fn sets(&mut self, data: &Arc<GlyphData>) -> Rc<Vec<ReadySet>> {
        if let Some((_, sets)) = self.read.as_ref().filter(|(of, _)| Arc::ptr_eq(of, data)) {
            return Rc::clone(sets);
        }
        // Signs such as `.notdef` are in every font and no letters.
        let letter = |l: &Letter| !l.name.starts_with('.');
        let covers = ready_letters::covers();
        let ready = |set: &sets::GlyphSet| {
            let letters = once(of_set(data, set).into_iter().filter(letter));
            let foreign = |c: &u32| data.by_code_point(*c).and_then(|r| r.script).as_ref() != Some(&set.script);
            ReadySet {
                id: set.id.clone(),
                name: set.name.clone(),
                script: set.script.clone(),
                script_name: data.script_display_name(&set.script),
                default: set.default,
                covers: covers.get(&set.id).cloned().unwrap_or_default(),
                joined: letters.iter().any(|l| is_joined(&l.name)),
                shared: letters.iter().filter_map(|l| l.code).filter(foreign).collect(),
                letters,
            }
        };
        let list: Vec<ReadySet> = sets::builtin().map(|s| s.glyph_sets.iter().map(ready).collect()).unwrap_or_default();
        let list = Rc::new(list);
        self.read = Some((Arc::clone(data), Rc::clone(&list)));
        list
    }
}

/// A letter, a set or a language one can take: what a list of them returns.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Pick {
    /// A ready-made set, by its id.
    Set(String),
    /// A language, by its key (`latin/de`).
    Language(String),
    /// A set of the person's own, by its path.
    Own(Vec<String>),
}

/// A row of the list of sets. A set is its place in the list of [`Ready::sets`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SetRow {
    Set(usize),
    /// Opens and closes the sets below it: so many.
    More(usize),
    /// The title over the sets of one script: that of this set.
    Script(usize),
}

/// The rows of `sets`: those `usual` says at the top, the others behind "More sets" by script, the ones of `scripts` before
/// the rest. A search shows what it finds.
pub fn rows(sets: &[ReadySet], find: &str, open: bool, scripts: &HashSet<String>, usual: impl Fn(usize, &ReadySet) -> bool) -> Vec<SetRow> {
    let query = folded(find);
    let query = query.trim();
    if !query.is_empty() {
        return sets.iter().enumerate().filter(|(_, s)| s.finds(query)).map(|(at, _)| SetRow::Set(at)).collect();
    }
    let (top, mut rest): (Vec<(usize, &ReadySet)>, Vec<(usize, &ReadySet)>) = sets.iter().enumerate().partition(|(at, set)| usual(*at, set));
    let mut out: Vec<SetRow> = top.iter().map(|(at, _)| SetRow::Set(*at)).collect();
    if rest.is_empty() {
        return out;
    }
    if !out.is_empty() {
        out.push(SetRow::More(rest.len()));
    }
    if !open && !top.is_empty() {
        return out;
    }
    // Stable, so the sets of a script keep their order.
    rest.sort_by_key(|(_, set)| !scripts.contains(&set.script));
    let mut script = None;
    for (at, set) in rest {
        if script.replace(&set.script) != Some(&set.script) {
            out.push(SetRow::Script(at));
        }
        out.push(SetRow::Set(at));
    }
    out
}

/// The title over the sets, over the languages or over the sets of a script, as high as [`kit::row`].
pub fn title(ui: &mut Ui, words: &str) {
    let look = Look::of(ui);
    let rect = ui.allocate_space(vec2(ui.available_width(), size::row(32.0))).1;
    say(ui, pos2(rect.left() + gap::L, rect.center().y), Align2::LEFT_CENTER, words, bold(size::TEXT), look.text);
}

/// The height of the row of a set with its line, before [`size::row`].
pub const SET_ROW: f32 = 48.0;

/// Writes a set into its row `rect`, from `left`: its name with `end` at the right, and below them the line `about` it, which
/// has the whole width.
pub fn write(ui: &Ui, rect: Rect, left: f32, (name, end): (&str, &str), about: &str, colour: Color32) {
    let look = Look::of(ui);
    let (right, middle, apart) = (rect.right() - gap::S, rect.center().y, rect.height() * 0.19);
    let end = say(ui, pos2(right, middle - apart), Align2::RIGHT_CENTER, end, font(size::SMALL), look.quiet);
    kit::lay_line(ui, pos2(left, middle - apart), name, font(size::TEXT), colour, end.left() - gap::S - left);
    kit::lay_line(ui, pos2(left, middle + apart), about, font(size::SMALL), look.quiet, right - left);
}

/// Draws those of `count` rows that one sees, for a long list among other things in a scroll area. Each is `high`.
pub fn seen_rows(ui: &mut Ui, high: f32, count: usize, mut add: impl FnMut(&mut Ui, usize)) {
    let step = high + ui.spacing().item_spacing.y;
    let room = ui.allocate_space(vec2(ui.available_width(), step * count as f32)).1;
    let clip = ui.clip_rect();
    let row = |y: f32| ((y - room.top()) / step).clamp(0.0, count as f32);
    let (first, last) = (row(clip.top()).floor() as usize, row(clip.bottom()).ceil() as usize);
    let seen = Rect::from_x_y_ranges(room.x_range(), room.top() + first as f32 * step..=room.top() + last as f32 * step);
    let mut rows = ui.new_child(egui::UiBuilder::new().max_rect(seen).layout(Layout::top_down(egui::Align::Min)));
    for at in first..last {
        add(&mut rows, at);
    }
}

/// Draws the row of [`SetRow::More`], as high as [`kit::row`]; a press opens or closes the others.
pub fn more(ui: &mut Ui, open: &mut bool, count: usize) {
    let words = Env::of(ui).words::<ReadyWords>();
    let icon = if *open { Icon::Down } else { Icon::Fold };
    if kit::row(ui, Some(icon), words.more.as_str(), &count.to_string(), false).clicked() {
        *open = !*open;
        ui.ctx().request_repaint();
    }
}

/// How much of a set or a language is drawn: `84 / 312`, or `312` once all of it is.
pub fn share(drawn: usize, all: usize) -> String {
    if drawn >= all { all.to_string() } else { format!("{drawn} / {all}") }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::indexing_slicing)]
mod tests {
    use craft::ui::runtime::env::WordSet as _;

    use super::*;

    fn blank() -> ReadySet {
        ReadySet {
            id: String::new(),
            name: String::new(),
            script: String::new(),
            script_name: String::new(),
            default: false,
            letters: Vec::new(),
            covers: Covers::default(),
            joined: false,
            shared: HashSet::new(),
        }
    }

    fn set(id: &str, script: &str, default: bool) -> ReadySet {
        ReadySet { id: id.into(), name: format!("Set {id}"), script: script.into(), script_name: script.to_uppercase(), default, ..blank() }
    }

    #[test]
    fn the_usual_sets_stand_at_the_top_and_the_others_by_script() {
        let sets = [set("a1", "a", true), set("a2", "a", false), set("b1", "b", true), set("b2", "b", false)];
        let of_b = HashSet::from(["b".to_string()]);
        let usual = |_: usize, s: &ReadySet| s.default && s.script == "b";
        assert_eq!(rows(&sets, "", false, &of_b, usual), [SetRow::Set(2), SetRow::More(3)]);
        let open = rows(&sets, "", true, &of_b, usual);
        assert_eq!(open[2..], [SetRow::Script(3), SetRow::Set(3), SetRow::Script(0), SetRow::Set(0), SetRow::Set(1)], "the font's script first");
        assert_eq!(rows(&sets, "", false, &of_b, |_, _| false).len(), 6, "with nothing at the top all show");
        assert_eq!(rows(&sets, "", false, &of_b, |_, _| true).len(), 4);
        assert_eq!(rows(&sets, "SET A", false, &of_b, usual), [SetRow::Set(0), SetRow::Set(1)]);
        assert_eq!(rows(&sets, "b2", false, &of_b, usual), [SetRow::Set(3)]);
    }

    #[test]
    fn every_script_with_sets_has_one_to_begin_with() {
        let data = Arc::new(GlyphData::new().unwrap());
        let sets = Ready::default().sets(&data);
        let scripts: HashSet<&str> = sets.iter().filter(|s| !s.is_signs()).map(|s| s.script.as_str()).collect();
        assert!(!scripts.is_empty());
        for script in scripts {
            assert_eq!(sets.iter().filter(|s| s.default && s.script == script).count(), 1, "{script}");
        }
        assert!(sets.iter().all(|s| !s.letters.is_empty()));
    }

    #[test]
    fn a_set_says_which_languages_or_signs_it_has() {
        let data = Arc::new(GlyphData::new().unwrap());
        let sets = Ready::default().sets(&data);
        let words = ReadyWords::english();
        let about = |id: &str| sets.iter().find(|s| s.id == id).unwrap().about(&words);
        assert_eq!(about("latin-western-europe"), "32 languages: English, Spanish, French, Portuguese…");
        assert_eq!(about("greek-core"), "Greek");
        assert_eq!(about("latin-plus"), "Adds to the other sets");
        assert_eq!(about("signs-figures"), "0 1 2 3 4 5 6 7 8 9");
        assert_eq!(about("latin-capitals"), "A B C D E F G H I J K L …");
        assert!(about("arabic-core").contains("with joined forms"), "{}", about("arabic-core"));
        assert!(!about("cyrillic-core").contains("joined"), "{}", about("cyrillic-core"));
    }

    #[test]
    fn common_words_for_signs_find_their_set() {
        let data = Arc::new(GlyphData::new().unwrap());
        let sets = Ready::default().sets(&data);
        let none = HashSet::new();
        for (typed, id) in [
            ("figures", "signs-figures"),
            ("Numbers", "signs-figures"),
            ("punctuation", "signs-punctuation"),
            ("quotes", "signs-punctuation"),
            ("currency", "signs-currency"),
            ("arrows", "signs-arrows"),
            ("math", "signs-mathematics"),
            ("fractions", "signs-fractions"),
            ("western europe", "latin-western-europe"),
            ("capital", "latin-capitals"),
            ("Uppercase", "latin-capitals"),
            ("lowercase", "latin-small-letters"),
        ] {
            let found = rows(&sets, typed, false, &none, |_, _| false);
            assert!(found.iter().any(|r| matches!(r, SetRow::Set(at) if sets[*at].id == id)), "{typed}: {found:?}");
        }
    }
}
