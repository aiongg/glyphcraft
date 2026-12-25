//! What the export refuses: one row for each cause in the panel Export, with the button that repairs it and the one that
//! leads to it.

use std::sync::Arc;

use craft::ui::runtime::env::Env;
use egui::{Align2, Rect, Sense, Ui, Vec2, pos2, vec2};
use glyphcraft_model::{Font, Glyph, Shape};
use serde_json::{Value, json};

use super::{FOLDERS, Files, FilesWords, Plan, list, listed, text};
use crate::app::plain_text;
use crate::app::tongue::Tongue;
use crate::places::edit::checks::blending::{self, BlendingWords};
use crate::places::kit::panel::{self, Button, Section};
use crate::places::kit::{self, Chip, Icon, Way, say};
use crate::places::release::parts;
use crate::places::shared::doc::Doc;
use crate::places::tokens::{Look, font, part, size};
use crate::places::{PlaceCx, Seen, features, weights};
use crate::shell::font_info_tabs::{EntryKey, show_code};

/// The check that finds the styles of [`Plan::beyond`].
const BEYOND: &str = "check.variations.instanceOutsideAxisRange";
/// Most causes listed, and most glyphs a cause shows.
const ROWS: usize = 12;
const GLYPHS: usize = 6;
/// The size of the glyphs.
const GLYPH: f32 = 22.0;

/// Something that stops files from being written.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Blocker {
    /// The letter whose drawings do not match.
    pub letter: Option<Arc<str>>,
    pub message: String,
    /// The styles it was found in; none where the engine names none.
    pub styles: Vec<String>,
    /// It stops the file of all weights; else the files of single styles.
    pub whole: bool,
    /// Of the variable fonts it stops only those it was found in, which the plan lists as left out.
    pub alone: bool,
    /// Where one repairs it, unless it is a letter whose drawings do not match.
    pub lead: Option<Lead>,
}

impl Blocker {
    /// Reads an error of `file.exportCheck`. `None` for what the files are written with all the same.
    pub fn read(error: &Value, whole: bool) -> Option<Blocker> {
        let kind = error.get("kind").and_then(Value::as_str).unwrap_or_default();
        let glyph = || error.get("glyph").and_then(Value::as_str).map(Arc::<str>::from);
        let (letter, lead) = match kind {
            // The compiler writes a valid name in its place and says so.
            "glyphName" => return None,
            "incompatible" => (glyph(), None),
            "features" => (None, Some(Lead::Code(error.get("entry").and_then(EntryKey::from_json)))),
            "axis" => (None, Some(Lead::Axes)),
            // One code on two letters: either of them can lose it.
            "codepoint" => (None, Some(Lead::Letters(super::texts(error, "glyphs").into_iter().map(Arc::from).collect()))),
            _ => (None, glyph().map(|name| Lead::Letters(vec![name]))),
        };
        let alone = matches!(kind, "axis" | "codepoint");
        Some(Blocker { letter, message: text(error, "message"), styles: super::texts(error, "instances"), whole, alone, lead })
    }

    /// Whether it stops the files of the single style `style`, whatever its letters are.
    pub fn halts(&self, style: &str) -> bool {
        !self.whole && self.letter.is_none() && (self.styles.is_empty() || self.styles.iter().any(|name| name == style))
    }
}

/// The place that repairs a cause.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Lead {
    /// The letters, in Edit.
    Letters(Vec<Arc<str>>),
    /// The feature code, at this entry where the engine names one.
    Code(Option<EntryKey>),
    /// The axes, in Masters.
    Axes,
}

impl Lead {
    fn go(&self, cx: &mut PlaceCx<'_>) {
        match self {
            Lead::Letters(names) => cx.open_in_edit(Seen { letters: names.clone(), ..Seen::default() }),
            Lead::Axes => cx.go(weights::DEF.id, json!({ "view": "axes" })),
            Lead::Code(entry) => {
                let entry = entry.as_ref().and_then(|entry| entry.resolve(&cx.view.doc.font.features));
                cx.go(features::DEF.id, json!({}));
                if let Some(entry) = entry {
                    show_code(cx.old_window(), entry, None);
                }
            }
        }
    }
}

/// Why a file is not written.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Why {
    /// The drawings of these letters do not match.
    Letters(Vec<Arc<str>>),
    Text(String),
}

impl Why {
    /// It in words.
    pub fn says(&self, t: &Tongue, doc: &Doc, plan: &Plan, words: &FilesWords) -> String {
        let letters = match self {
            Why::Letters(letters) => letters,
            Why::Text(text) => return plain_text::refusal(t, text, None),
        };
        let one = |(masters, letters): (Vec<String>, Vec<Arc<str>>)| {
            let (glyphs, masters) = (listed(t, doc, &letters, words), named(&doc.font, &masters));
            let of = [("glyphs", glyphs.as_str()), ("masters", masters.as_str())];
            match (letters.len(), masters.is_empty()) {
                (1, false) => words.unmatched_one.fill(&of),
                (_, false) => words.unmatched.fill(&of),
                (1, true) => words.unmatched_one_bare.fill(&of),
                (_, true) => words.unmatched_bare.fill(&of),
            }
        };
        let parts: Vec<String> = plan.by_master(letters).into_iter().map(one).collect();
        words.cant.fill(&[("what", parts.join("; ").as_str())])
    }
}

/// The names of the masters `ids` as one line.
pub(super) fn named(font: &Font, ids: &[String]) -> String {
    let name = |id: &String| font.masters.iter().find(|master| master.id == *id).map(|master| master.name.as_str());
    ids.iter().filter_map(name).collect::<Vec<_>>().join(", ")
}

/// The masters, by id, that keep the drawings of `glyph` from matching, as `reply` of `interpolation.checkCompatibility` tells
/// of them: those without a drawing where others have one, else those that differ from most of the others, else every one that
/// differs from another.
pub(super) fn at_fault(glyph: &Glyph, reply: &Value) -> Vec<String> {
    let scope = super::texts(reply, "masters");
    let master = |id: &str| glyph.layers.iter().find(|layer| layer.id == id).map(|layer| layer.master.clone());
    let own: Vec<_> = glyph.layers.iter().filter(|layer| layer.is_master_layer() && scope.contains(&layer.master)).collect();
    let bare = |shapes: &[Shape]| shapes.iter().all(|shape| matches!(shape, Shape::Image(_)));
    let empty: Vec<String> = own.iter().filter(|layer| bare(&layer.shapes)).map(|layer| layer.master.clone()).collect();
    if !empty.is_empty() && empty.len() < own.len() {
        return empty;
    }
    let report = list(reply, "glyphs").find(|one| one.get("glyph").and_then(Value::as_str) == Some(glyph.name.as_str()));
    // The engine tells of each drawing that differs from the largest number of those that match.
    let (mut like, mut other): (Vec<String>, Vec<String>) = (Vec::new(), Vec::new());
    for one in report.into_iter().flat_map(|report| list(report, "mismatches")) {
        for (into, key) in [(&mut like, "layerA"), (&mut other, "layerB")] {
            if let Some(id) = one.get(key).and_then(Value::as_str).and_then(master).filter(|id| !into.contains(id)) {
                into.push(id);
            }
        }
    }
    if own.len().saturating_sub(other.len()) > other.len() {
        return other;
    }
    let all: Vec<String> = like.into_iter().chain(other).collect();
    glyph.layers.iter().map(|layer| &layer.id).filter(|id| all.contains(id)).cloned().collect()
}

/// A row of the section.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Cause {
    /// The drawings of `letters` do not match, by the masters `at_fault`; `fix` are those the app can repair.
    Masters {
        at_fault: Vec<String>,
        letters: Vec<Arc<str>>,
        fix: Vec<Arc<str>>,
    },
    Other {
        message: String,
        lead: Option<Lead>,
    },
}

impl Plan {
    /// `letters` by the masters at fault.
    pub(super) fn by_master(&self, letters: &[Arc<str>]) -> Vec<(Vec<String>, Vec<Arc<str>>)> {
        let mut out: Vec<(Vec<String>, Vec<Arc<str>>)> = Vec::new();
        for letter in letters {
            let masters = self.at_fault.get(letter).cloned().unwrap_or_default();
            match out.iter_mut().find(|(of, _)| *of == masters) {
                Some((_, all)) => all.push(Arc::clone(letter)),
                None => out.push((masters, vec![Arc::clone(letter)])),
            }
        }
        out
    }

    /// Everything that stops files, each cause once.
    pub(super) fn causes(&self) -> Vec<Cause> {
        let of_masters = |(at_fault, letters): (Vec<String>, Vec<Arc<str>>)| {
            let fix = letters.iter().filter(|name| self.matchable.contains(*name)).cloned().collect();
            Cause::Masters { at_fault, letters, fix }
        };
        let mut out: Vec<Cause> = self.by_master(&self.letters()).into_iter().map(of_masters).collect();
        for blocker in self.blockers.iter().filter(|blocker| blocker.letter.is_none()) {
            let cause = Cause::Other { message: blocker.message.clone(), lead: blocker.lead.clone() };
            if !out.contains(&cause) {
                out.push(cause);
            }
        }
        out
    }

    /// Whether the fault that `check` finds, in `letter` or in the font, has a row: it stops files, or breaks styles.
    pub(super) fn stopped_by(&self, check: &str, letter: Option<&str>) -> bool {
        let of = |lead: fn(&Lead) -> bool| self.blockers.iter().any(|blocker| blocker.lead.as_ref().is_some_and(lead));
        match check {
            "check.layout.undefinedGlyphInFeatures" => of(|lead| matches!(lead, Lead::Code(_))),
            "check.glyphset.duplicateCodepoint" => of(|lead| matches!(lead, Lead::Letters(_))),
            BEYOND => !self.beyond.is_empty(),
            _ => {
                check.starts_with("check.variations.")
                    && letter.is_some_and(|letter| self.at_fault.contains_key(letter) || self.breaks.iter().any(|found| *found.glyph == *letter))
            }
        }
    }
}

impl Files {
    /// Whether the fault that `check` finds, in `letter` or in the font, has a row over the other findings.
    pub fn stopped_by(&self, check: &str, letter: Option<&str>) -> bool {
        self.plan.last().is_some_and(|plan| plan.stopped_by(check, letter))
    }

    /// Whether something stops files from being written, as far as it is known.
    pub fn stopped(&self) -> bool {
        self.plan.last().is_some_and(|plan| !plan.blockers.is_empty())
    }

    /// The section "Stops the Export"; nothing where nothing does. Whether it shows.
    pub(super) fn stops_section(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>, words: &FilesWords) -> bool {
        let fresh = self.plan.fresh(&self.question(cx));
        let causes = self.plan.last().map(Plan::causes).unwrap_or_default();
        let no_folder = FOLDERS && self.folder.is_none();
        let count = causes.len() + usize::from(no_folder);
        if count == 0 {
            return false;
        }
        let mut choose = false;
        let old = !fresh && self.running.is_none() && !causes.is_empty();
        let title = if old { &words.stops_checking } else { &words.stops };
        Section::new("export.stops", title.as_str()).count(count).show(ui, cx, |ui, cx| {
            for (nth, cause) in causes.iter().take(ROWS).enumerate() {
                ui.push_id(("cause", nth), |ui| cause.show(ui, cx, words, fresh));
            }
            if causes.len() > ROWS {
                parts::note(ui, &words.more.fill(&[("n", Tongue::of(ui).count(causes.len() - ROWS).as_str())]));
            }
            if no_folder {
                ui.push_id("folder", |ui| {
                    head(ui, Icon::Fault, words.no_folder.as_str());
                    choose = buttons(ui, &[(Button::new(words.choose.as_str()), "")]).is_some();
                });
            }
        });
        if choose {
            self.pick(ui, cx, false);
        }
        true
    }
}

impl Cause {
    /// Draws it. `fresh`: it is known of the font as it is now.
    fn show(&self, ui: &mut Ui, cx: &mut PlaceCx<'_>, words: &FilesWords, fresh: bool) {
        match self {
            Cause::Masters { at_fault, letters, fix } => {
                let masters = named(&cx.view.doc.font, at_fault);
                let says =
                    if masters.is_empty() { words.masters_bare.as_str().to_string() } else { words.masters.fill(&[("masters", masters.as_str())]) };
                head(ui, Icon::Fault, &says);
                if let Some(name) = glyphs(ui, cx, letters, words) {
                    cx.open_in_edit(Seen::letter(&name));
                }
                let ready = fresh && !cx.repairs().busy(cx.view.doc.id);
                let (name, tip) = (blending::name(ui, fix.len()), Env::of(ui).words::<BlendingWords>());
                let mut row = vec![(Button::new(words.show_cause.as_str()), "")];
                if !fix.is_empty() {
                    row.insert(0, (Button::new(&name).off(!ready), tip.tip.as_str()));
                }
                match buttons(ui, &row) {
                    Some(0) if !fix.is_empty() => blending::fix(cx, fix),
                    Some(_) => {
                        if let Some(first) = letters.first() {
                            show_masters(cx, first, letters, at_fault);
                        }
                    }
                    None => {}
                }
            }
            Cause::Other { message, lead } => {
                head(ui, Icon::Fault, &plain_text::refusal(&Tongue::of(ui), message, None));
                // A way to each of several letters; "Show" leads to all of them.
                if let Some(Lead::Letters(letters)) = lead
                    && letters.len() > 1
                    && let Some(name) = glyphs(ui, cx, letters, words)
                {
                    cx.open_in_edit(Seen::letter(&name));
                }
                if let Some(lead) = lead
                    && buttons(ui, &[(Button::new(words.show_cause.as_str()), "")]).is_some()
                {
                    lead.go(cx);
                }
            }
        }
    }
}

/// Leads to Compatibility in Masters: `letters` listed there, `held` among them held, and the master at fault marked. None is
/// marked where several may be at fault.
pub(super) fn show_masters(cx: &mut PlaceCx<'_>, held: &Arc<str>, letters: &[Arc<str>], at_fault: &[String]) {
    let names: Vec<&str> = letters.iter().map(|name| &**name).collect();
    let mut at = json!({ "view": "masters", "glyph": &**held, "problems": names });
    if let ([master], Some(at)) = (at_fault, at.as_object_mut()) {
        at.insert("master".into(), json!(master));
    }
    cx.go(weights::DEF.id, at);
}

/// The sign of an error or a warning and `words`, over as many lines as they need. A screen reader reads them. Each needs a
/// scope of ids of its own.
pub(super) fn head(ui: &mut Ui, sign: Icon, words: &str) {
    let look = Look::of(ui);
    let (colour, ink) = if sign == Icon::Fault { (look.bad, look.bad) } else { (look.warn, look.text) };
    let lead = size::icon() + part::S;
    let galley = kit::lay_lines(ui.painter(), words, font(part::TEXT), ink, (ui.available_width() - lead).max(0.0));
    let rect = ui.allocate_space(vec2(ui.available_width(), galley.size().y.max(size::icon()))).1;
    let way = Way::of(rect);
    kit::icon::paint(ui.painter(), way.rect(Rect::from_min_size(rect.min, Vec2::splat(size::icon()))), sign, size::icon(), colour);
    ui.painter().galley(way.rect(Rect::from_min_size(rect.min + vec2(lead, 0.0), galley.size())).min, galley, ink);
    let response = ui.interact(rect, ui.scope_id().with("stops"), Sense::hover());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, words));
}

/// The first of `letters` and how many more there are. Gives the one that was pressed.
fn glyphs(ui: &mut Ui, cx: &PlaceCx<'_>, letters: &[Arc<str>], words: &FilesWords) -> Option<Arc<str>> {
    let look = Look::of(ui);
    let chip = |name: &Arc<str>| Chip { name: Arc::clone(name), tip: name.to_string(), ..Chip::default() };
    let chips: Vec<Chip> = letters.iter().take(GLYPHS).map(chip).collect();
    kit::chips(ui, "export.stops", &cx.view, cx.ink, &chips, GLYPH, |ui| {
        if letters.len() > GLYPHS {
            let more = words.more.fill(&[("n", Tongue::of(ui).count(letters.len() - GLYPHS).as_str())]);
            let room = ui.allocate_space(vec2(48.0, GLYPH)).1;
            let way = Way::of(room);
            say(ui, way.pos(room.left_center()), way.anchor(Align2::LEFT_CENTER), &more, font(part::TEXT), look.quiet);
        }
    })
}

/// Buttons beside each other from where one begins to read, each as wide as its words, with its tooltip. Gives the place of
/// the one that was pressed.
pub(super) fn buttons(ui: &mut Ui, all: &[(Button<'_>, &str)]) -> Option<usize> {
    let row = panel::one(ui);
    let (mut left, mut pressed) = (row.left(), None);
    for (nth, (button, tip)) in all.iter().enumerate() {
        let at = Rect::from_min_size(pos2(left, row.top()), vec2(button.width(ui), row.height()));
        left = at.right() + part::S;
        let mut response = button.show(ui, Way::of(row).rect(at));
        if !tip.is_empty() {
            response = response.on_hover_text(*tip);
        }
        if response.clicked() {
            pressed = Some(nth);
        }
    }
    pressed
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use glyphcraft_model::{Layer, Path};

    use super::*;

    /// A glyph drawn in the masters `drawn`, and empty in `empty`.
    fn glyph(drawn: &[&str], empty: &[&str]) -> Glyph {
        let layer = |id: &&str| Layer::new(*id, 500.0);
        let mut glyph = Glyph::new("j");
        glyph.layers = drawn.iter().chain(empty).map(layer).collect();
        for layer in glyph.layers.iter_mut().take(drawn.len()) {
            layer.shapes.push(Shape::Path(Path::new(true, Vec::new())));
        }
        glyph
    }

    fn told(masters: &[&str], differ: &[(&str, &str)]) -> Value {
        let differ: Vec<Value> = differ.iter().map(|(a, b)| json!({ "layerA": a, "layerB": b, "kind": "nodeCount" })).collect();
        json!({ "masters": masters, "glyphs": [{ "glyph": "j", "mismatches": differ }] })
    }

    #[test]
    fn the_master_that_differs_from_most_others_is_at_fault() {
        let three = ["light", "regular", "bold"];
        let of = |differ: &[(&str, &str)]| at_fault(&glyph(&three, &[]), &told(&three, differ));
        assert_eq!(of(&[("regular", "light")]), ["light"]);
        // No two of them match.
        assert_eq!(of(&[("light", "regular"), ("light", "bold")]), three);
        // Of two nobody can say which one it is, unless one has nothing in it.
        let two = ["light", "bold"];
        assert_eq!(at_fault(&glyph(&two, &[]), &told(&two, &[("light", "bold")])), two);
        assert_eq!(at_fault(&glyph(&["bold"], &["light"]), &told(&two, &[("light", "bold")])), ["light"]);
    }

    /// One code on two letters leads to both, and stops the styles that hold them.
    #[test]
    fn a_code_on_two_letters_leads_to_both_and_halts_only_the_styles_with_them() {
        let error = json!({
            "kind": "codepoint", "message": "U+0078 is mapped to both `x` and `y`", "codepoint": 0x78, "glyph": "y",
            "glyphs": ["x", "y"], "instances": ["Bold"],
        });
        let blocker = Blocker::read(&error, false).unwrap();
        assert_eq!(blocker.lead, Some(Lead::Letters(vec!["x".into(), "y".into()])));
        assert!(blocker.halts("Bold") && !blocker.halts("Light"));
        assert!(Blocker::read(&error, true).unwrap().alone, "a variable font without them is written");
    }

    #[test]
    fn letters_with_the_same_master_at_fault_are_one_cause() {
        let blocker = |name: &str, whole: bool| Blocker { letter: Some(name.into()), whole, ..Blocker::default() };
        let mut plan = Plan { blockers: vec![blocker("a", false), blocker("a", true), blocker("e", true), blocker("j", true)], ..Plan::default() };
        for (name, master) in [("a", "light"), ("e", "light"), ("j", "bold")] {
            plan.at_fault.insert(name.into(), vec![master.into()]);
        }
        plan.matchable.insert("e".into());
        for whole in [false, true] {
            plan.blockers.push(Blocker { message: "no memory".into(), whole, ..Blocker::default() });
        }
        let masters = |at_fault: &str, letters: &[&str], fix: &[&str]| Cause::Masters {
            at_fault: vec![at_fault.into()],
            letters: letters.iter().map(|name| Arc::from(*name)).collect(),
            fix: fix.iter().map(|name| Arc::from(*name)).collect(),
        };
        let other = Cause::Other { message: "no memory".into(), lead: None };
        assert_eq!(plan.causes(), [masters("light", &["a", "e"], &["e"]), masters("bold", &["j"], &[]), other]);
        // What the section lists is not among the other findings.
        assert!(plan.stopped_by("check.variations.nodeCount", Some("a")) && !plan.stopped_by("check.variations.nodeCount", Some("n")));
        assert!(!plan.stopped_by("check.outlines.openPath", Some("a")), "an open path stops nothing");
    }
}
