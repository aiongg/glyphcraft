//! Join Groups (card K6).

use serde_json::json;

use super::super::{Kern, values};
use super::GroupWords;
use crate::places::PlaceCx;
use crate::places::properties::p28_groups::group_side;

/// Join Groups was asked for the chosen groups: the first one stays, and what the others have by a value of their own stays
/// as exceptions.
pub(super) fn ask(kern: &mut Kern, cx: &mut PlaceCx<'_>, words: &GroupWords) {
    let side = group_side(kern.group.side).name();
    let Some((into, others)) = kern.group.chosen.split_first() else { return };
    let join = |from: &String| {
        let params = json!({ "side": side, "into": into, "from": from, "keepOthers": true });
        json!({ "command": "kerning.joinGroups", "params": params })
    };
    let steps: Vec<_> = others.iter().map(join).collect();
    if !steps.is_empty() {
        cx.edit(values::batch(words.joined.as_str(), steps));
    }
}
