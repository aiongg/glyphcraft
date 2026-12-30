//! A list a problem leads to: the empty glyphs, or the kerning pairs left out. It stands in the place of the page.

use craft::ui::sections::{DialogRole, FooterBar, FooterButton};
use egui::{Rect, Sense, Ui, vec2};
use glyphcraft_kit::controls::{Face, or_return, words_as};
use glyphcraft_kit::engine::lost_kerning::{pairs_left_out, tells_pairs_left_out};
use glyphcraft_kit::engine::model::Font;
use glyphcraft_kit::{Cx, Look, gap, size};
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

impl Listed {
    pub fn empty(font: &Font, glyphs: &[String]) -> Listed {
        let one = |name: &String| ProblemRow { bare: true, ..row(font, false, Some(name), "", "", "") };
        Listed { title: empty_words(glyphs.len()), rows: glyphs.iter().map(one).collect() }
    }

    /// The pairs of the warning `words`, under the glyph or group each of them lacks; `None` when it is another warning.
    pub fn kerning(font: &Font, words: &str) -> Option<Listed> {
        if !tells_pairs_left_out(words) {
            return None;
        }
        let (missing, more) = pairs_left_out(words);
        let mut rows = Vec::new();
        for (missing, pairs) in missing {
            let glyph = Some(missing).filter(|name| font.glyph(name).is_some());
            let why = if glyph.is_some() { "Not exported" } else { "No glyph exported" };
            rows.push(row(font, false, glyph, missing, why, ""));
            rows.extend(pairs.into_iter().map(|pair| ProblemRow { bare: true, name: pair.to_owned(), ..ProblemRow::default() }));
        }
        if more > 0 {
            rows.push(ProblemRow { bare: true, words: format!("+{more}"), ..ProblemRow::default() });
        }
        let title = words.lines().next().and_then(|line| line.split_once(':')).map(|(title, _)| title.to_owned()).unwrap_or_default();
        Some(Listed { title, rows })
    }
}

impl Export {
    /// The list; gives whether it stays.
    pub(super) fn list(&self, ui: &mut Ui, cx: &Cx<'_>, listed: &Listed) -> bool {
        let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), size::CONTROL), Sense::hover());
        words_as(ui, Rect::from_min_max(rect.min, rect.max), &listed.title, Face::Bold, Look::of(ui).text);
        ui.add_space(gap::M);
        if let Some(ProblemHit::Open(at)) = ProblemRows::new(&listed.rows).seen(SEEN).show(ui, Drawn::of(cx))
            && let Some(name) = listed.rows.get(at).and_then(|row| row.glyph.as_deref())
        {
            self.opened.glyph(cx, name);
        }
        ui.add_space(gap::L);
        let picked = FooterBar::buttons([FooterButton::new("Back", DialogRole::Accept)]).show_footer(ui).picked;
        or_return(ui, picked, Some(0)).is_none()
    }
}
