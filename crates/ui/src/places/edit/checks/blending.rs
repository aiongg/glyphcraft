//! Letters whose shapes and first points stand in another order from weight to weight, so that they don't blend: one
//! button with one number, wherever they are told of.
//!
//! The engine says which letters that repairs: `matchable` in the reply of `interpolation.checkCompatibility`, and the
//! results of [`UNMATCHED`] that have a fix. The others need somebody who draws, and get no button.

use std::sync::Arc;

use craft::ui::runtime::env::Env;
use egui::Ui;
use serde_json::{Value, json};

use super::recorded;
use super::repairs::Pressed;
use crate::places::PlaceCx;
use crate::places::kit;

/// The checks that find such letters. Which of them does depends on how the shapes differ, so a repair names them all.
pub const UNMATCHED: [&str; 3] = ["check.variations.nodeCount", "check.variations.nodeTypeMismatch", "check.variations.componentMismatch"];

/// The check that finds the letters whose paths run the other way round in some weight, which the engine calls `opposite`.
/// It finds others that only begin elsewhere, so a repair names it for the letters it is told of.
const OPPOSITE: &str = "check.variations.wrongStartPoint";

craft::ui::words! {
    /// The words of the button.
    pub struct BlendingWords {
        /// With the number of letters it repairs.
        fix: template "glyphcraftBlending.fix" = "Fix {n}";
        /// The step in the history.
        step: "glyphcraftBlending.step" = "Fix";
        tip: "glyphcraftBlending.tip" = "Puts the shapes and first points of these letters in the same order in all weights, so that they blend. No outline changes.";
    }
}

/// What the button says for `n` letters.
pub fn name(ui: &Ui, n: usize) -> String {
    Env::of(ui).words::<BlendingWords>().fix.fill(&[("n", n.to_string().as_str())])
}

/// The parameters of the `audit.fix` that repairs `letters`. No copy of a drawing is kept: none is drawn anew.
pub fn call<'n>(letters: impl IntoIterator<Item = &'n Arc<str>>) -> Value {
    fix_of(&UNMATCHED, letters)
}

fn fix_of<'n>(checks: &[&str], letters: impl IntoIterator<Item = &'n Arc<str>>) -> Value {
    let letters: Vec<&str> = letters.into_iter().map(|name| &**name).collect();
    json!({ "checks": checks, "glyphs": letters, "safeOnly": false, "keepOriginal": "none" })
}

/// [`call`] for `letters` of which some run the other way round.
fn call_of_all(letters: &[Arc<str>]) -> Value {
    let checks: Vec<&str> = UNMATCHED.into_iter().chain([OPPOSITE]).collect();
    fix_of(&checks, letters)
}

/// The button that repairs `letters`, which the engine called matchable or `opposite`; none without letters. `ready`: they are those of
/// the font as it is now. Whether it was pressed.
pub fn button(ui: &mut Ui, cx: &mut PlaceCx<'_>, letters: &[Arc<str>], wide: bool, ready: bool) -> bool {
    if letters.is_empty() {
        return false;
    }
    let words = Env::of(ui).words::<BlendingWords>();
    let ready = ready && !cx.repairs().busy(cx.view.doc.id);
    if !kit::button(ui, &name(ui, letters.len()), wide, ready).on_hover_text(words.tip.as_str()).clicked() {
        return false;
    }
    let call = call_of_all(letters);
    if recorded(cx) {
        cx.run("audit.fix", call);
    } else {
        cx.repair(Pressed { label: words.step.as_str().to_string(), calls: vec![call], ready: None });
    }
    true
}
