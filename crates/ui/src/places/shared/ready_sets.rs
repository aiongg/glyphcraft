//! The ready-made sets of letters, by script, for every place that lists them: Start begins a font with them, Glyphs shows
//! what the font has of them and adds the rest. They stand beside the languages ([`super::language_list`]).
//!
//! A set names every glyph it needs, joined forms, small capitals and alternates among them. A language names only
//! characters.

use std::collections::HashSet;
use std::rc::Rc;
use std::sync::Arc;

use craft::ui::runtime::env::Env;
use egui::{Align2, Ui, pos2, vec2};
use glyphcraft_engine::language_list::folded;
use glyphcraft_engine::ready_letters::{Letter, of_set, once};
use glyphcraft_model::glyphdata::{GlyphData, sets};

use crate::places::kit::{self, Icon, say};
use crate::places::tokens::{Look, bold, font, gap, size};

craft::ui::words! {
    /// The words of the lists of sets and languages.
    pub struct ReadyWords {
        sets: "glyphcraftReadySets.sets" = "Sets";
        /// Beside the title of the sets: joined forms and alternates are among their letters.
        with_forms: "glyphcraftReadySets.withForms" = "with forms";
        languages: "glyphcraftReadySets.languages" = "Languages";
        /// Beside the title of the languages: joined forms and conjuncts are not among their letters.
        no_forms: "glyphcraftReadySets.noForms" = "without forms";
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
}

impl ReadySet {
    /// Whether a search for `query`, which is [`folded`], finds it.
    fn finds(&self, query: &str) -> bool {
        [&self.name, &self.script_name, &self.id].into_iter().any(|t| folded(t).contains(query))
    }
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
        let ready = |set: &sets::GlyphSet| ReadySet {
            id: set.id.clone(),
            name: set.name.clone(),
            script: set.script.clone(),
            script_name: data.script_display_name(&set.script),
            default: set.default,
            letters: once(of_set(data, set).into_iter().filter(letter)),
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

/// The title over the sets, over the languages or over the sets of a script, as high as [`kit::row`]; `note` says what
/// their letters do or do not hold.
pub fn title(ui: &mut Ui, words: &str, note: &str) {
    let look = Look::of(ui);
    let rect = ui.allocate_space(vec2(ui.available_width(), size::row(32.0))).1;
    let head = say(ui, pos2(rect.left() + gap::L, rect.center().y), Align2::LEFT_CENTER, words, bold(size::TEXT), look.text);
    say(ui, pos2(head.right() + gap::S, rect.center().y), Align2::LEFT_CENTER, note, font(size::SMALL), look.quiet);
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
    use super::*;

    fn set(id: &str, script: &str, default: bool) -> ReadySet {
        ReadySet { id: id.into(), name: format!("Set {id}"), script: script.into(), script_name: script.to_uppercase(), default, letters: Vec::new() }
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
        let scripts: HashSet<&str> = sets.iter().map(|s| s.script.as_str()).collect();
        assert!(!scripts.is_empty());
        for script in scripts {
            assert_eq!(sets.iter().filter(|s| s.default && s.script == script).count(), 1, "{script}");
        }
        assert!(sets.iter().all(|s| !s.letters.is_empty()));
    }
}
