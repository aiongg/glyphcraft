//! Glyphs that break in calculated styles although their masters match, such as one with an outline that begins at another
//! node in one of them, and styles beyond the masters, whose shapes no master holds. They stop nothing: a row of its own for
//! each, between what stops the export and the other findings.

use std::sync::Arc;

use craft::ui::runtime::env::WordSet as _;
use egui::Ui;
use glyphcraft_engine::Session;
use glyphcraft_model::Font;
use serde_json::{Value, json};

use super::stops::{buttons, head, named, show_masters};
use super::{Files, FilesWords, Plan, list, text};
use crate::app::plain_text;
use crate::app::tongue::Tongue;
use crate::places::edit::checks::found::large;
use crate::places::kit::Icon;
use crate::places::kit::panel::{Button, Section};
use crate::places::release::parts;
use crate::places::release::work::Desk;
use crate::places::{PlaceCx, weights};

/// Most rows.
const ROWS: usize = 6;

/// A glyph that breaks.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Break {
    pub glyph: Arc<str>,
    /// The names of the styles it breaks in.
    pub styles: Vec<String>,
    /// What is wrong, as the engine calls it: `start`, `direction`, `order`.
    cause: String,
    /// The master at fault, by id.
    master: String,
    /// The steps of the batch that repairs it; none where the engine knows no repair.
    repair: Vec<Value>,
}

/// Styles that lie beyond the masters on the same axes.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Beyond {
    /// The styles, as [`super::label`] names them.
    pub styles: Vec<String>,
    /// The names of the axes.
    pub axes: String,
}

/// Those of `styles`, by their places among the font's instances, that lie beyond the masters, as the export finds them.
pub(super) fn beyond(session: &mut Session, desk: &Desk, styles: &[usize]) -> Vec<Beyond> {
    if styles.is_empty() || !session.font().is_ok_and(|font| font.masters.len() > 1) {
        return Vec::new();
    }
    let reply = desk.run(session, "font.instance.placement", &json!({ "instances": styles })).unwrap_or_default();
    let Ok(font) = session.font() else { return Vec::new() };
    let mut out: Vec<Beyond> = Vec::new();
    for entry in list(&reply, "instances") {
        let tags = super::texts(entry, "outside");
        let index = entry.get("index").and_then(Value::as_u64).and_then(|index| usize::try_from(index).ok());
        let Some((index, style)) = index.and_then(|index| Some((index, font.instances.get(index)?))).filter(|_| !tags.is_empty()) else { continue };
        let name = |tag: &String| font.axes.iter().find(|axis| axis.tag == *tag).map_or_else(|| tag.clone(), |axis| axis.name.clone());
        let (axes, style) = (tags.iter().map(name).collect::<Vec<_>>().join(", "), super::label(index, style));
        match out.iter_mut().find(|found| found.axes == axes) {
            Some(found) => found.styles.push(style),
            None => out.push(Beyond { styles: vec![style], axes }),
        }
    }
    out
}

/// The glyphs that break in `styles`, by their places among the font's instances; in every style for the variable font, `whole`.
/// `session` holds a copy of the font. A large font is not looked at, as in the panel Checks.
pub(super) fn find(session: &mut Session, desk: &Desk, styles: &[usize], whole: bool) -> Vec<Break> {
    if !session.font().is_ok_and(|font| font.masters.len() > 1 && !font.axes.is_empty() && !large(font)) {
        return Vec::new();
    }
    let reply = desk.run(session, "interpolation.checkCompatibility", &json!({ "startPoints": true })).unwrap_or_default();
    read(&reply, |index| whole || styles.contains(&index))
}

/// Reads the reply of `interpolation.checkCompatibility`: of each glyph the first of its `causes` that stops nothing and has
/// `breaks` in the styles `made` is true of. Without that data there is no row.
fn read(reply: &Value, made: impl Fn(usize) -> bool) -> Vec<Break> {
    let index = |style: &Value| style.get("index").and_then(Value::as_u64).and_then(|index| usize::try_from(index).ok());
    let one = |report: &Value| {
        let of = |cause: &Value| {
            let styles = list(cause, "breaks").filter(|style| index(style).is_some_and(&made)).map(|style| text(style, "name"));
            Break {
                glyph: text(report, "glyph").into(),
                styles: styles.collect(),
                cause: text(cause, "cause"),
                master: text(cause, "layer"),
                repair: list(cause, "repair").cloned().collect(),
            }
        };
        let harmless = |cause: &&Value| cause.get("stops").and_then(Value::as_bool) == Some(false);
        list(report, "causes").filter(harmless).map(of).find(|found| !found.styles.is_empty())
    };
    list(reply, "glyphs").filter_map(one).collect()
}

/// Whether `warning` of an export says that one of `glyphs` breaks, which a row says already.
pub(super) fn told(warning: &str, glyphs: &[Arc<str>]) -> bool {
    let named = warning.strip_prefix("glyph `").and_then(|rest| rest.split_once('`'));
    let breaks = |does: &str| [" folds between its masters", " turns inside out between its masters"].iter().any(|how| does.starts_with(how));
    named.is_some_and(|(glyph, does)| breaks(does) && glyphs.iter().any(|name| **name == *glyph))
}

/// A warning of one line, or one with a list below its first line: the first `shown` of the list.
pub(super) fn loss(ui: &mut Ui, warning: &str, shown: usize, words: &FilesWords) {
    let (first, list) = warning.split_once('\n').unwrap_or((warning, ""));
    let t = Tongue::of(ui);
    head(ui, Icon::Warning, &plain_text::refusal(&t, first, None));
    list.lines().take(shown).for_each(|line| parts::note(ui, &plain_text::reason(&t, line, None)));
    let more = list.lines().count().saturating_sub(shown);
    if more > 0 {
        parts::note(ui, &words.more.fill(&[("n", t.count(more).as_str())]));
    }
}

impl Plan {
    /// The names of the glyphs that break.
    pub(super) fn breaking(&self) -> Vec<Arc<str>> {
        self.breaks.iter().map(|found| Arc::clone(&found.glyph)).collect()
    }

    /// What to look at in the files of `style`: that it lies beyond the masters.
    pub(super) fn warns(&self, style: &str, words: &FilesWords) -> Option<String> {
        let found = self.beyond.iter().find(|found| found.styles.iter().any(|name| name == style))?;
        Some(words.beyond_one.fill(&[("axes", found.axes.as_str())]))
    }
}

impl Files {
    /// A row for the styles beyond the masters, for the rules that go with the letters they need and for each glyph that
    /// breaks; nothing without any. Whether it shows.
    pub(super) fn breaks_section(&self, ui: &mut Ui, cx: &mut PlaceCx<'_>, words: &FilesWords) -> bool {
        let any = |plan: &&Plan| !(plan.breaks.is_empty() && plan.beyond.is_empty() && plan.rules.is_empty());
        let Some(plan) = self.plan.last().filter(any) else { return false };
        let ready = self.plan.fresh(&self.question(cx)) && !cx.repairs().busy(cx.view.doc.id);
        let all = plan.breaking();
        Section::new("export.breaks", words.warnings.as_str()).count(all.len() + plan.beyond.len() + plan.rules.len()).show(ui, cx, |ui, cx| {
            for (nth, found) in plan.beyond.iter().take(ROWS).enumerate() {
                ui.push_id(("beyond", nth), |ui| {
                    head(ui, Icon::Warning, &words.beyond.fill(&[("styles", found.styles.join(", ").as_str()), ("axes", found.axes.as_str())]));
                    if buttons(ui, &[(Button::new(words.show_cause.as_str()), "")]).is_some() {
                        cx.go(weights::DEF.id, json!({ "view": "styles" }));
                    }
                });
            }
            for (nth, rules) in plan.rules.iter().enumerate() {
                ui.push_id(("rules", nth), |ui| loss(ui, rules, usize::MAX, words));
            }
            for (nth, found) in plan.breaks.iter().take(ROWS).enumerate() {
                ui.push_id(("break", nth), |ui| found.show(ui, cx, &all, words, ready));
            }
            if all.len() > ROWS {
                parts::note(ui, &words.more.fill(&[("n", Tongue::of(ui).count(all.len() - ROWS).as_str())]));
            }
        });
        true
    }
}

impl Break {
    /// It in words.
    fn says(&self, glyph: &str, font: &Font, words: &FilesWords) -> String {
        let (styles, master) = (self.styles.join(", "), named(font, std::slice::from_ref(&self.master)));
        let of = [("glyph", glyph), ("styles", styles.as_str()), ("master", master.as_str())];
        if master.is_empty() { words.breaks_bare.fill(&of) } else { words.breaks.fill(&of) }
    }

    /// Draws it. `all`: every glyph that breaks. `ready`: it is known of the font as it is now.
    fn show(&self, ui: &mut Ui, cx: &mut PlaceCx<'_>, all: &[Arc<str>], words: &FilesWords, ready: bool) {
        let says = self.says(&cx.view.doc.show(&self.glyph), &cx.view.doc.font, words);
        head(ui, Icon::Warning, &says);
        // The undo step has the English name of the button.
        let english = FilesWords::english();
        let fix = match self.cause.as_str() {
            "start" => Some((&words.fix_start, &english.fix_start)),
            "direction" => Some((&words.fix_direction, &english.fix_direction)),
            "order" => Some((&words.fix_order, &english.fix_order)),
            _ => None,
        };
        let fix = fix.filter(|_| !self.repair.is_empty());
        let mut row = vec![(Button::new(words.show_cause.as_str()), "")];
        if let Some((fix, _)) = fix {
            row.insert(0, (Button::new(fix.as_str()).off(!ready), ""));
        }
        match (buttons(ui, &row), fix) {
            (Some(0), Some((_, step))) => cx.run("command.batch", json!({ "label": step.as_str(), "steps": self.repair })),
            (Some(_), _) => show_masters(cx, &self.glyph, all, std::slice::from_ref(&self.master)),
            (None, _) => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_glyph_that_breaks_in_a_style_of_the_export_is_a_row_with_its_repair() {
        let steps = json!([{ "command": "path.makeNodeFirst", "params": { "glyph": "exclamdown", "layer": "m02", "points": [[1, 2]] } }]);
        let cause = |kind: &str, stops: bool, breaks: Value| {
            let repair = &steps;
            json!({ "cause": kind, "layer": "m02", "against": "m01", "stops": stops, "shape": 1, "repair": repair, "breaks": breaks })
        };
        let light = json!([{ "index": 1, "name": "Light", "lost": 0.4 }, { "index": 4, "name": "Bold", "lost": 0.1 }]);
        let reply = json!({ "glyphs": [
            { "glyph": "exclamdown", "causes": [cause("order", false, json!([])), cause("start", false, light.clone())] },
            // One that stops the export is told of there.
            { "glyph": "a", "causes": [cause("start", true, light)] },
            // It begins elsewhere and no style suffers.
            { "glyph": "b", "causes": [{ "cause": "start", "layer": "m02", "stops": false }] },
            { "glyph": "c" },
        ] });
        let row = |styles: &[&str]| Break {
            glyph: "exclamdown".into(),
            styles: styles.iter().map(|name| name.to_string()).collect(),
            cause: "start".into(),
            master: "m02".into(),
            repair: steps.as_array().cloned().unwrap_or_default(),
        };
        assert_eq!(read(&reply, |index| index == 1), [row(&["Light"])]);
        assert_eq!(read(&reply, |_| true), [row(&["Light", "Bold"])]);
        assert!(read(&reply, |index| index == 2).is_empty());
    }

    /// The line under the last export goes for a glyph that has a row, and for no other.
    #[test]
    fn a_warning_that_a_row_says_already_is_not_told_twice() {
        let line = |glyph: &str| format!("glyph `{glyph}` folds between its masters: path 1 begins at another node");
        let rows = [Arc::from("exclamdown")];
        assert!(told(&line("exclamdown"), &rows) && !told(&line("a"), &rows));
        assert!(!told("glyph `exclamdown`: 1 open path was left out", &rows));
    }
}
