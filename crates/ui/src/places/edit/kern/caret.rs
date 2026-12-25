//! Kerning at the caret of the Text tool: Alt with an arrow moves the letter after the caret, with Shift by the larger step.
//! What it writes and how presses make one undo step is the Kerning tool's ([`Kern::press_at`]). The value stands under the
//! gap while one presses and a little longer.
//!
//! The keys of the engine's kerning commands work there too, each as its command says: more or less kerning, for the pair at
//! the caret or for the letter after the caret and the one beside it. The user may have given them other keys.

use craft::ui::runtime::env::Env;
use egui::{Align2, Key, Ui};
use glyphcraft_engine::shortcuts::Custom;

use super::super::lay::Line;
use super::super::texts::TextId;
use super::super::{Canvas, space, typing};
use super::paint::value_at;
use super::values::Pair;
use super::{Kern, KernToolWords, Target, pair_of, reading, signed, value};
use crate::canvas::text::input;
use crate::places::kit;
use crate::places::shared::line::Side;
use crate::places::tokens::{Look, bold, size};
use crate::places::{PlaceCx, Press};

craft::ui::words! {
    /// What a key does to the pair at the caret. Alt with an arrow moves a letter and the kerning commands change a value, so
    /// arrows that point the same way can do the opposite.
    pub struct KernKeyWords {
        wider: "glyphcraftKernKeys.wider" = "wider";
        closer: "glyphcraftKernKeys.closer" = "closer";
        /// `{name}` is the command, or the tool its key works in; `{does}` is one of the two above.
        named: template "glyphcraftKernKeys.named" = "{name}: {does}";
    }
}

/// How long the value stays after the last press, in seconds.
const STAYS: f64 = 1.5;

/// A caret between two letters: its text and its place among the items there.
type Caret = (TextId, usize);

/// Which pair of a caret a key kerns.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Which {
    /// The letters before and after the caret.
    Around,
    /// The letter after the caret and the one that follows it.
    After,
}

/// The pair that was kerned from the caret last.
pub(super) struct AtCaret {
    caret: Caret,
    which: Which,
    pair: Pair,
    /// When the last press came, in seconds.
    at: f64,
}

/// What the engine's kerning command `id` does: the side of the letter after the caret its pair is on, and by how many units
/// one press of its key changes the value; `None` for any other command.
fn kerned_by(id: &str) -> Option<(Side, f64)> {
    let (plain, units) = id.strip_suffix("By10").map_or((id, 1.0), |plain| (plain, 10.0));
    match plain {
        "kerning.increaseLeft" => Some((Side::Left, units)),
        "kerning.decreaseLeft" => Some((Side::Left, -units)),
        "kerning.increaseRight" => Some((Side::Right, units)),
        "kerning.decreaseRight" => Some((Side::Right, -units)),
        _ => None,
    }
}

/// Whether the key of the engine command `id` works at the caret of the Text tool.
pub fn has_key(custom: &Custom, id: &str) -> bool {
    kerned_by(id).is_some() && input::on_line_key(custom, id)
}

/// `name` with what the engine's kerning command `id` does to the pair, wider or closer; `None` for any other command.
pub fn named(words: &KernKeyWords, id: &str, name: &str) -> Option<String> {
    let (_, units) = kerned_by(id)?;
    let does = if units > 0.0 { &words.wider } else { &words.closer };
    Some(words.named.fill(&[("name", name), ("does", does.as_str())]).to_string())
}

/// The caret of the text in use; `None` while letters are selected.
fn caret_of(canvas: &Canvas) -> Option<Caret> {
    let text = canvas.texts().get(canvas.in_use()?)?;
    text.items.selection().is_empty().then(|| (text.id, text.items.cursor()))
}

/// The gap between the letter that ends before the item `at` of a line and the one that begins there; `None` at the ends of
/// the line, inside joined letters, and where two letters that follow each other do not stand side by side.
fn gap_at(line: &Line, at: usize) -> Option<usize> {
    let any_in = |from: usize, to: usize| {
        let mut letters = line.letters.iter().filter(|l| l.stands() && !l.is_around());
        letters.any(|l| from <= l.items.start && l.items.end <= to)
    };
    line.gaps.iter().position(|gap| {
        let (Some(a), Some(b)) = (line.letters.get(gap.left), line.letters.get(gap.right)) else { return false };
        let (first, second) = if a.items.start <= b.items.start { (a, b) } else { (b, a) };
        let around = first.is_around() || second.is_around();
        !around && first.items.end <= at && at <= second.items.start && !any_in(first.items.end, second.items.start)
    })
}

/// The pair of a caret, in its line.
fn target_at(canvas: &Canvas, (text, caret): Caret, which: Which) -> Option<Target> {
    let at = typing::caret_line(canvas, text, caret)?;
    let line = canvas.laid.lines.get(at)?;
    let item = match which {
        Which::Around => caret,
        Which::After => line.letters.get(line.find(caret)?)?.items.end,
    };
    let gap = gap_at(line, item)?;
    Some(Target { line: at, gap, pair: pair_of(line, gap)?, view: line.view.clone() })
}

impl Kern {
    /// A key while the Text tool is on. `true` when it is one that kerns, also where there is no pair to kern.
    pub fn caret_key(&mut self, ui: &Ui, press: Press, canvas: &Canvas, cx: &mut PlaceCx<'_>) -> bool {
        // A key the user gave to a command counts before the arrows.
        let command = space::line_command(press, cx).and_then(kerned_by);
        let arrow = matches!(press.key, Key::ArrowLeft | Key::ArrowRight) && press.mods.alt && !press.mods.command && !press.mods.ctrl;
        if command.is_none() && !arrow {
            return false;
        }
        let Some(caret) = caret_of(canvas) else { return true };
        let line = typing::caret_line(canvas, caret.0, caret.1).and_then(|at| canvas.laid.lines.get(at));
        let to_left = line.is_some_and(|line| line.to_left);
        // In a line from right to left the pair at the caret is the one on the right of the letter after it.
        let which = if command.is_some_and(|(side, _)| (side == Side::Left) == to_left) { Which::After } else { Which::Around };
        let target = target_at(canvas, caret, which).filter(|t| reading::reads(&t.view, &t.pair).is_some());
        let Some(target) = target else { return true };
        let words = Env::of(ui).words::<KernToolWords>();
        if Self::open_here(&target.view, cx, &words) {
            let by = command.map_or_else(|| Self::pointed(press, &target), |(_, by)| by);
            self.press_at(&target, by, cx, &words);
            self.caret = Some(AtCaret { caret, which, pair: target.pair, at: cx.now() });
        }
        true
    }

    /// The pair that was kerned from the caret last, while the caret is where it was.
    fn at_caret(&self, canvas: &Canvas) -> Option<Target> {
        let last = self.caret.as_ref().filter(|last| caret_of(canvas) == Some(last.caret))?;
        target_at(canvas, last.caret, last.which).filter(|t| t.pair == last.pair)
    }

    /// Every pass while the Text tool is on: a run of presses ends some time after the last one, or once the caret goes on.
    pub fn caret_pass(&mut self, ui: &Ui, canvas: &Canvas, cx: &mut PlaceCx<'_>) {
        let Some(last) = &self.caret else { return };
        let left = last.at + STAYS - cx.now();
        // Until the texts are shaped other letters may stand there.
        let gone = caret_of(canvas) != Some(last.caret) || (canvas.whole && self.at_caret(canvas).is_none());
        if gone && self.change.is_some() {
            self.finish(cx);
        }
        self.end_run(ui, cx);
        if gone || left <= 0.0 {
            self.caret = None;
        } else {
            ui.ctx().request_repaint_after(std::time::Duration::from_secs_f64(left + 0.01));
        }
    }

    /// Writes the value under the gap that is kerned from the caret.
    pub fn caret_value(&self, ui: &Ui, canvas: &Canvas) {
        let Some(t) = self.at_caret(canvas) else { return };
        let Some((line, gap)) = canvas.laid.lines.get(t.line).and_then(|line| Some((line, line.gaps.get(t.gap)?))) else { return };
        let text = signed(value(&t.view, &t.pair));
        kit::say(ui, value_at(canvas, line, gap), Align2::CENTER_CENTER, &text, bold(size::CAPTION), Look::of(ui).hold);
    }
}
