//! Delete Group (card K5).

use serde_json::json;

use super::super::{Kern, values};
use super::GroupWords;
use crate::places::PlaceCx;
use crate::places::properties::p28_groups::group_side;

/// Delete Group was asked for the group that shows. Every two glyphs keep their kerning.
pub(super) fn ask(kern: &mut Kern, cx: &mut PlaceCx<'_>, words: &GroupWords) {
    let Some(group) = kern.group.shown() else { return };
    let params = json!({ "side": group_side(kern.group.side).name(), "group": group, "keepKerning": true });
    cx.edit(values::batch(words.deleted.as_str(), vec![json!({ "command": "kerning.deleteGroup", "params": params })]));
}
