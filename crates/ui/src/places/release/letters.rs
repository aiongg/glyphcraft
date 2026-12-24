//! Letters: the languages the font can write, and the letters a few more need.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use craft::ui::runtime::env::Env;
use egui::Ui;
use glyphcraft_engine::Session;
use serde_json::{Value, json};

use super::parts::{self, Stand};
use super::work::{Checked, Desk};
use crate::places::PlaceCx;
use crate::places::kit::{self, Chip, Icon};
use crate::places::shared::language_list::{Finder, Listing, Row};
use crate::places::shared::scripts::is_drawn;
use crate::places::tokens::{Look, font, gap, size};

craft::ui::words! {
    /// The words of the page Letters.
    pub struct LettersWords {
        title: "glyphcraftReleaseLetters.title" = "Letters";
        about: template "glyphcraftReleaseLetters.about" = "The font has {n} letters and signs.";
        /// After it, when some are left out.
        kept_out: template "glyphcraftReleaseLetters.keptOut" = "{n} of them stay out of the files.";
        empty: "glyphcraftReleaseLetters.empty" = "Still empty";
        empty_about: "glyphcraftReleaseLetters.emptyAbout" = "These letters have no drawing. People who type them see a blank. Press one to draw it.";
        state_empty: template "glyphcraftReleaseLetters.stateEmpty" = "Still empty: {n}";
        counting: "glyphcraftReleaseLetters.counting" = "Looking which languages it can write…";
        writes: "glyphcraftReleaseLetters.writes" = "Languages it can write";
        nearly: "glyphcraftReleaseLetters.nearly" = "Nearly there";
        nearly_about: "glyphcraftReleaseLetters.nearlyAbout" = "A few letters are missing. Press a language to see which.";
        lacks: template "glyphcraftReleaseLetters.lacks" = "{n} missing";
        none: "glyphcraftReleaseLetters.none" = "No language is complete yet.";
        add: "glyphcraftReleaseLetters.add" = "Add these letters";
        add_about: "glyphcraftReleaseLetters.addAbout" = "Letters with accents are put together from their parts where the font has them. The others are added empty, for you to draw.";
        more: template "glyphcraftReleaseLetters.more" = "and {n} more";
        state: template "glyphcraftReleaseLetters.state" = "Languages: {n}";
        state_unknown: "glyphcraftReleaseLetters.stateUnknown" = "Which languages it can write";
    }
}

/// How many letters a language that is nearly there lacks at most.
const FEW: u64 = 12;
/// Most languages and letters shown.
const NEARLY: usize = 200;
const WRITES: usize = 2_500;
const NAMES: usize = 200;
const EMPTY: usize = 60;

/// A language and how much of it the font has.
#[derive(Clone, Debug, PartialEq)]
struct Language {
    name: String,
    /// The engine's path of the entry.
    entry: Value,
    lacks: u64,
}

/// The languages the font writes, those that lack a few letters, both by name, and the letters without a drawing.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Languages {
    writes: Vec<String>,
    nearly: Vec<Language>,
    empty: Vec<Arc<str>>,
}

impl Languages {
    fn read(session: &mut Session, desk: &Desk) -> Result<Languages, String> {
        let reply = desk.run(session, "fontView.queryGlyphs", &json!({ "sidebar": true }))?;
        let mut out = Languages::default();
        let scripts = reply.get("sidebar").and_then(Value::as_array).into_iter().flatten().filter(|e| leads(e, "languages"));
        for language in scripts.flat_map(children).flat_map(children) {
            let count = |key: &str| language.get(key).and_then(Value::as_u64);
            let (Some(present), Some(expected)) = (count("present"), count("expected")) else { continue };
            let name = language.get("label").and_then(Value::as_str).unwrap_or_default().to_string();
            match expected.saturating_sub(present) {
                0 if expected > 0 => out.writes.push(name),
                lacks if present > 0 && lacks <= FEW => {
                    out.nearly.push(Language { name, entry: language.get("path").cloned().unwrap_or_default(), lacks });
                }
                _ => {}
            }
        }
        out.empty = empty(session);
        out.writes.sort();
        out.writes.dedup();
        out.nearly.sort_by(|a, b| a.name.cmp(&b.name));
        Ok(out)
    }
}

/// Characters that show nothing although their kind says they do: fillers, joiners of their own, a blank of Braille and the
/// signs that choose a variant.
const BLANK: [(u32, u32); 9] = [
    (0x034F, 0x034F),
    (0x115F, 0x1160),
    (0x17B4, 0x17B5),
    (0x180B, 0x180F),
    (0x2800, 0x2800),
    (0x3164, 0x3164),
    (0xFE00, 0xFE0F),
    (0xFFA0, 0xFFA0),
    (0xE0100, 0xE01EF),
];

/// The letters that become part of the files without a drawing in any weight, in the order of the font, although people
/// who type them expect to see something: no spaces, no controls, no signs of private use.
pub fn empty(session: &Session) -> Vec<Arc<str>> {
    let (Ok(font), Ok(data)) = (session.font(), session.glyph_data()) else { return Vec::new() };
    let shows = |code: &u32| {
        let kind = data.general_category(*code);
        // Z: spaces and ends of lines; C: controls, formats, private use, unassigned.
        !kind.as_str().starts_with(['Z', 'C']) && !BLANK.iter().any(|(from, to)| (from..=to).contains(&code))
    };
    let blank = font.glyphs.iter().filter(|g| g.export && !is_drawn(g) && g.unicodes.iter().any(shows));
    blank.map(|g| Arc::from(g.name.as_str())).collect()
}

/// Whether the path of `entry` begins with `first`.
fn leads(entry: &Value, first: &str) -> bool {
    entry.get("path").and_then(|p| p.get(0)).and_then(Value::as_str) == Some(first)
}

fn children(entry: &Value) -> impl Iterator<Item = &Value> {
    entry.get("children").and_then(Value::as_array).into_iter().flatten()
}

/// The two lists of the page in the order of [`Listing`]: what each leaves out, and where a language stands in
/// [`Languages`].
struct Sorted {
    of: (u64, u64),
    list: Arc<Listing>,
    not_written: Arc<HashSet<usize>>,
    not_nearly: Arc<HashSet<usize>>,
    nearly: HashMap<usize, usize>,
}

impl Sorted {
    fn new(of: (u64, u64), list: Arc<Listing>, languages: &Languages) -> Sorted {
        // The engine names a language by its English name, which only one has.
        let places: HashMap<&str, usize> = list.all.iter().enumerate().map(|(at, l)| (l.name.as_str(), at)).collect();
        let nearly: HashMap<usize, usize> =
            languages.nearly.iter().enumerate().filter_map(|(i, l)| Some((*places.get(l.name.as_str())?, i))).collect();
        let written: HashSet<usize> = languages.writes.iter().filter_map(|name| places.get(name.as_str()).copied()).collect();
        let not_written = Arc::new((0..list.all.len()).filter(|at| !written.contains(at)).collect());
        let not_nearly = Arc::new((0..list.all.len()).filter(|at| !nearly.contains_key(at)).collect());
        Sorted { of, list, not_written, not_nearly, nearly }
    }
}

/// The page and what it keeps.
#[derive(Default)]
pub struct Letters {
    known: Checked<(u64, u64), Result<Languages, String>>,
    sorted: Option<Sorted>,
    /// The rows of the languages it writes, and of those that are nearly there.
    writes: Finder,
    nearly: Finder,
    /// The entry of the language one looks at, and the letters it lacks.
    open: Option<(Value, Vec<String>)>,
}

impl Letters {
    fn languages(&self) -> Option<&Languages> {
        self.known.last().and_then(|l| l.as_ref().ok())
    }

    pub fn stand(&self, words: &LettersWords) -> (String, Stand) {
        match self.languages() {
            Some(l) if !l.empty.is_empty() => (words.state_empty.fill(&[("n", l.empty.len().to_string().as_str())]), Stand::Open),
            Some(l) => {
                let stand = if l.writes.is_empty() { Stand::Open } else { Stand::Done };
                (words.state.fill(&[("n", l.writes.len().to_string().as_str())]), stand)
            }
            None => (words.state_unknown.as_str().to_string(), Stand::Unknown),
        }
    }

    pub fn page(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>) {
        let words = Env::of(ui).words::<LettersWords>();
        let key = (cx.view.doc.id, cx.view.doc.revision);
        self.known.keep(cx, ui.ctx(), &key, "release languages", Languages::read);
        let list = cx.language_list();
        if let Some((of, Ok(languages))) = self.known.known()
            && self.sorted.as_ref().is_none_or(|s| s.of != *of || !Arc::ptr_eq(&s.list, &list))
        {
            self.sorted = Some(Sorted::new(*of, list, languages));
        }
        parts::page(ui, words.title.as_str(), |ui| {
            let look = Look::of(ui);
            // As many as Glyphs shows: signs such as `.notdef` are no letters.
            let order = &cx.view.doc.order;
            let mut about = words.about.fill(&[("n", order.entries.len().to_string().as_str())]);
            let kept_out = cx.view.doc.font.glyphs.iter().filter(|g| !g.export && order.entry(&g.name).is_some()).count();
            if kept_out > 0 {
                about.push(' ');
                about.push_str(&words.kept_out.fill(&[("n", kept_out.to_string().as_str())]));
            }
            parts::note(ui, about.as_str());
            let (Some(languages), Some(sorted)) = (self.known.last().and_then(|l| l.as_ref().ok()), &self.sorted) else {
                ui.add_space(gap::S);
                match self.known.last() {
                    Some(Err(why)) => parts::lines(ui, why, font(size::TEXT), look.bad),
                    _ => parts::lines(ui, words.counting.as_str(), font(size::TEXT), look.quiet),
                };
                return;
            };
            if !languages.empty.is_empty() {
                parts::head(ui, words.empty.as_str());
                parts::note(ui, words.empty_about.as_str());
                ui.add_space(gap::XS);
                let chip = |name: &Arc<str>| Chip {
                    name: Arc::clone(name),
                    under: cx.view.doc.show(name),
                    loose: true,
                    tip: name.to_string(),
                    ..Chip::default()
                };
                let chips: Vec<Chip> = languages.empty.iter().take(EMPTY).map(chip).collect();
                if let Some(name) = kit::chips(ui, "release.empty", &cx.view, cx.ink, &chips, 24.0, |_| ()) {
                    cx.go(crate::places::draw::DEF.id, json!({ "glyph": &*name }));
                }
                more(ui, languages.empty.len(), EMPTY, &words);
            }
            if !languages.nearly.is_empty() {
                parts::head(ui, words.nearly.as_str());
                parts::note(ui, words.nearly_about.as_str());
                ui.add_space(gap::XS);
                let mut pressed = None;
                let rows = self.nearly.rows(&sorted.list, "", None, Some(&sorted.not_nearly));
                for row in rows.iter().take(NEARLY) {
                    let language = match row {
                        Row::Language(at) => sorted.nearly.get(at).and_then(|i| languages.nearly.get(*i)),
                        Row::More(count) => {
                            ui.push_id("nearly", |ui| self.nearly.more(ui, *count));
                            None
                        }
                        Row::LeftOut(_) => None,
                    };
                    let Some(language) = language else { continue };
                    let open = self.open.as_ref().filter(|o| o.0 == language.entry);
                    let lacks = words.lacks.fill(&[("n", language.lacks.to_string().as_str())]);
                    let icon = if open.is_some() { Icon::Down } else { Icon::Fold };
                    if kit::row(ui, Some(icon), &language.name, &lacks, open.is_some()).clicked() {
                        pressed = Some(if open.is_some() { None } else { Some(language.clone()) });
                    }
                    if let Some((_, names)) = open {
                        lacking(ui, cx, names, &words);
                    }
                }
                more(ui, rows.len(), NEARLY, &words);
                if let Some(pressed) = pressed {
                    self.open = pressed.map(|language| {
                        let reply = cx.query("fontView.listMissingGlyphs", &json!({ "entry": language.entry }));
                        let names = reply.map(|r| names(&r)).unwrap_or_else(|why| {
                            cx.say(why);
                            Vec::new()
                        });
                        (language.entry, names)
                    });
                }
            }
            parts::head(ui, words.writes.as_str());
            if languages.writes.is_empty() {
                parts::note(ui, words.none.as_str());
                return;
            }
            let rows = self.writes.rows(&sorted.list, "", None, Some(&sorted.not_written));
            let mut names: Vec<&str> = Vec::new();
            for row in rows.iter().take(WRITES) {
                match row {
                    Row::Language(at) => names.extend(sorted.list.all.get(*at).map(|l| l.name.as_str())),
                    Row::More(count) => {
                        parts::lines(ui, &std::mem::take(&mut names).join(", "), font(size::TEXT), look.text);
                        ui.push_id("writes", |ui| self.writes.more(ui, *count));
                    }
                    Row::LeftOut(_) => {}
                }
            }
            if !names.is_empty() {
                parts::lines(ui, &names.join(", "), font(size::TEXT), look.text);
            }
            more(ui, rows.len(), WRITES, &words);
        });
    }
}

fn names(reply: &Value) -> Vec<String> {
    let all = reply.get("missing").and_then(Value::as_array).into_iter().flatten();
    all.filter_map(Value::as_str).take(NAMES).map(str::to_string).collect()
}

fn more(ui: &mut Ui, count: usize, shown: usize, words: &LettersWords) {
    if count > shown {
        parts::note(ui, words.more.fill(&[("n", (count - shown).to_string().as_str())]).as_str());
    }
}

/// The letters a language lacks, and adding them.
fn lacking(ui: &mut Ui, cx: &mut PlaceCx<'_>, names: &[String], words: &LettersWords) {
    if names.is_empty() {
        return;
    }
    crate::places::inset(ui, gap::XL + gap::S, |ui| {
        ui.add_space(gap::XS);
        parts::lines(ui, &names.join("  "), font(size::TEXT), Look::of(ui).text);
        ui.add_space(gap::S);
        if kit::button(ui, words.add.as_str(), false, true).clicked() {
            // This command puts composites together; the one of the sidebar's entries adds every letter empty.
            cx.run("glyph.addGlyphs", json!({ "text": names.join(" ") }));
        }
        ui.add_space(gap::XS);
        parts::note(ui, words.add_about.as_str());
        ui.add_space(gap::M);
    });
}
