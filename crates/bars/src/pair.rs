//! 19.2.3 With the Text tool: the pair beside the cursor, its groups and its kerning value.

use glyphcraft_kit::controls::{caption, number, pick, text};
use glyphcraft_kit::{Cx, Part, Ui, gap};
use glyphcraft_spacing::kerning::{Direction, KernIndex};

const NAME: f32 = 90.0;
const NUMBER: f32 = 60.0;
const MODE: f32 = 150.0;

#[derive(Default)]
pub struct Pair {
    /// The kerning of the font with this id and revision.
    index: Option<((u64, u64), KernIndex)>,
}

impl Part for Pair {
    fn show(&mut self, ui: &mut Ui, cx: &Cx<'_>) {
        let (mut left, mut right) = (None, None);
        if let Some(tab) = cx.tab() {
            let caret = tab.caret();
            let letters = tab.lines().get(caret.line).map(|line| line.letters.as_slice()).unwrap_or_default();
            left = caret.at.checked_sub(1).and_then(|at| letters.get(at)).cloned();
            right = letters.get(caret.at).cloned();
        }
        if let Some(doc) = cx.doc()
            && self.index.as_ref().is_none_or(|(of, _)| *of != (doc.id, doc.revision))
        {
            self.index = Some(((doc.id, doc.revision), KernIndex::new(&doc.font)));
        }
        let value = left.as_deref().zip(right.as_deref()).zip(cx.master()).and_then(|((left, right), master)| {
            let (_, index) = self.index.as_ref()?;
            index.lookup(Direction::Ltr, master, left, right).ok().flatten().map(|applied| applied.value)
        });
        caption(ui, "Pair");
        text(ui, "Left Letter", left.as_deref().unwrap_or(""), false, NAME);
        number(ui, "Kerning", value, false, NUMBER);
        text(ui, "Right Letter", right.as_deref().unwrap_or(""), false, NAME);
        ui.add_space(gap::S);
        let modes = ["Kerning & Spacing", "Kerning", "Spacing", "Context Kerning"].map(str::to_owned);
        pick(ui, "Mode", 0, &modes, MODE);
    }
}
