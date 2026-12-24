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

craft::ui::words! {
    /// The words of the button.
    pub struct BlendingWords {
        /// With the number of glyphs it repairs.
        fix: template "glyphcraftBlending.fix" = "Fix {n} Glyphs";
        fix_one: "glyphcraftBlending.fixOne" = "Fix 1 Glyph";
        /// The step in the history.
        step: "glyphcraftBlending.step" = "Fix";
        tip: "glyphcraftBlending.tip" = "Puts the shapes and first nodes of these glyphs in the same order in all weights, so that they blend. No outline changes.";
    }
}

/// What the button says for `n` glyphs.
fn name(ui: &Ui, n: usize) -> String {
    let words = Env::of(ui).words::<BlendingWords>();
    if n == 1 { words.fix_one.as_str().to_string() } else { words.fix.fill(&[("n", n.to_string().as_str())]) }
}

/// The parameters of the `audit.fix` that repairs `letters`. No copy of a drawing is kept: none is drawn anew.
pub fn call<'n>(letters: impl IntoIterator<Item = &'n Arc<str>>) -> Value {
    let letters: Vec<&str> = letters.into_iter().map(|name| &**name).collect();
    json!({ "checks": UNMATCHED, "glyphs": letters, "safeOnly": false, "keepOriginal": "none" })
}

/// The button that repairs `letters`, which the engine called matchable; none without letters. `ready`: they are those of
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
    repair(cx, words.step.as_str(), vec![call(letters)]);
    true
}

/// Runs `calls` of `audit.fix` as the one undo step `label`: beside the window, or at once where a macro takes them down.
pub fn repair(cx: &mut PlaceCx<'_>, label: &str, calls: Vec<Value>) {
    if !recorded(cx) {
        cx.repair(Pressed { label: label.to_string(), calls, ready: None });
    } else if let [call] = calls.as_slice() {
        cx.run("audit.fix", call.clone());
    } else {
        let steps: Vec<Value> = calls.iter().map(|call| json!({ "command": "audit.fix", "params": call })).collect();
        cx.run("command.batch", json!({ "label": label, "steps": steps }));
    }
}
