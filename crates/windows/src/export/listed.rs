//! A list a problem leads to: the glyphs it names, the marks without a place, or the kerning pairs left out. It stands in the place of the page.

use std::collections::BTreeMap;

use craft::ui::sections::{DialogRole, FooterBar, FooterButton};
use egui::{Rect, Sense, Ui, vec2};
use glyphcraft_kit::controls::{Face, or_return, words_as};
use glyphcraft_kit::engine::lost_kerning::{pairs_left_out, tells_pairs_apart, tells_pairs_left_out};
use glyphcraft_kit::engine::model::Font;
use glyphcraft_kit::{Cx, Look, Value, gap, size, unsorted};
use glyphcraft_widgets::blocks::{Drawn, ProblemHit, ProblemRow, ProblemRows};

use super::Export;
use super::problems::row;

/// How many rows are seen at once.
const SEEN: usize = 9;

pub struct Listed {
    title: String,
    rows: Vec<ProblemRow>,
}

/// `12 empty glyphs`.
pub fn empty_words(count: usize) -> String {
    format!("{count} empty glyph{}", if count == 1 { "" } else { "s" })
}

/// `3 marks without a place`.
pub fn marks_words(count: usize) -> String {
    format!("{count} mark{} without a place", if count == 1 { "" } else { "s" })
}

/// The kerning pairs left out of the fonts of an export, each once however many styles lack it.
#[derive(Default)]
pub struct Lost<'w> {
    /// By the glyph or group that isn't exported, or the first of two in different files.
    pairs: BTreeMap<&'w str, Vec<&'w str>>,
    /// How many are not named.
    more: usize,
    /// Every glyph is exported, but those of a pair are in different files of a split font.
    pub apart: bool,
}

impl<'w> Lost<'w> {
    /// Those of all `warnings` that list pairs of glyphs that aren't exported; `None` when none does.
    pub fn of(warnings: impl Iterator<Item = &'w str>) -> Option<Lost<'w>> {
        Self::read(warnings.filter(|warning| tells_pairs_left_out(warning)))
    }

    /// Those of all `warnings` that list pairs of glyphs in different files; `None` when none does.
    pub fn apart(warnings: impl Iterator<Item = &'w str>) -> Option<Lost<'w>> {
        Some(Lost { apart: true, ..Self::read(warnings.filter(|warning| tells_pairs_apart(warning)))? })
    }

    fn read(warnings: impl Iterator<Item = &'w str>) -> Option<Lost<'w>> {
        let mut out: Option<Lost<'w>> = None;
        for warning in warnings {
            let out = out.get_or_insert_default();
            let (missing, more) = pairs_left_out(warning);
            out.more = out.more.max(more);
            for (missing, pairs) in missing {
                out.pairs.entry(missing).or_default().extend(pairs);
            }
        }
        for pairs in out.iter_mut().flat_map(|out| out.pairs.values_mut()) {
            pairs.sort_unstable();
            pairs.dedup();
        }
        out
    }

    /// `12 kerning pairs left out`.
    pub fn words(&self) -> String {
        let count = self.more.saturating_add(self.pairs.values().map(Vec::len).sum());
        format!("{count} kerning pair{} left out", if count == 1 { "" } else { "s" })
    }
}

impl Listed {
    pub fn empty(font: &Font, glyphs: &[String]) -> Listed {
        Listed::glyphs(font, empty_words(glyphs.len()), glyphs)
    }

    /// One row for each glyph.
    pub fn glyphs(font: &Font, title: String, glyphs: &[String]) -> Listed {
        let one = |name: &String| ProblemRow { bare: true, ..row(font, false, Some(name), "", "", "") };
        Listed { title, rows: glyphs.iter().map(one).collect() }
    }

    /// One row for each letter and mark of `marks`, as the check of the export gives them.
    pub fn marks(font: &Font, marks: &[Value]) -> Listed {
        let one = |entry: &Value| {
            let word = |key: &str| entry.get(key).and_then(Value::as_str).unwrap_or_default();
            let missing = format!("{}: no {} on {}", word("mark"), word("anchor"), word("on"));
            row(font, false, Some(word("glyph")), "", &missing, "")
        };
        Listed { title: marks_words(marks.len()), rows: marks.iter().map(one).collect() }
    }

    /// The pairs of `lost`, under the glyph or group each of them lacks, or under the first of two in different files.
    pub fn kerning(font: &Font, lost: &Lost<'_>) -> Listed {
        let mut rows = Vec::new();
        for (missing, pairs) in &lost.pairs {
            let missing = *missing;
            let glyph = Some(missing).filter(|name| font.glyph(name).is_some());
            let why = match glyph {
                _ if lost.apart => "In different files",
                Some(_) => "Not exported",
                None => "No glyph exported",
            };
            rows.push(row(font, false, glyph, missing, why, ""));
            rows.extend(pairs.iter().map(|pair| ProblemRow { bare: true, name: (*pair).to_owned(), ..ProblemRow::default() }));
        }
        if lost.more > 0 {
            rows.push(ProblemRow { bare: true, words: format!("+{}", lost.more), ..ProblemRow::default() });
        }
        Listed { title: lost.words(), rows }
    }
}

impl Export {
    /// The list; gives whether it stays.
    pub(super) fn list(&self, ui: &mut Ui, cx: &Cx<'_>, listed: &Listed) -> bool {
        let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), size::control()), Sense::hover());
        words_as(ui, Rect::from_min_max(rect.min, rect.max), unsorted(&listed.title), Face::Bold, Look::of(ui).text);
        ui.add_space(gap::m());
        if let Some(ProblemHit::Open(at)) = ProblemRows::new(&listed.rows).seen(SEEN).show(ui, Drawn::of(cx))
            && let Some(name) = listed.rows.get(at).and_then(|row| row.glyph.as_deref())
        {
            self.opened.glyph(cx, name);
        }
        ui.add_space(gap::l());
        let picked = FooterBar::buttons([FooterButton::new("Back", DialogRole::Accept)]).show_footer(ui).picked;
        or_return(ui, picked, Some(0)).is_none()
    }
}
