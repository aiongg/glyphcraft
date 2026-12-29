//! The selected glyphs that the search or the sidebar hides. They leave the selection, so that no command changes a glyph one
//! doesn't see, and come back when they are shown again, unless something else was selected since.

use std::collections::BTreeSet;
use std::sync::Arc;

use glyphcraft_kit::Cx;
use glyphcraft_kit::state::Picked;

use crate::shown::List;

#[derive(Default)]
pub(crate) struct Aside {
    names: BTreeSet<String>,
    /// The font and the selection they were taken out of. With another one they are forgotten.
    of: (u64, u64),
    /// The list and the selection looked at last: a large font is not gone through in every frame.
    seen: Option<(Arc<List>, u64)>,
}

impl Aside {
    /// Takes what `list`, the answer to the present question, hides out of the selection, and puts back what it shows again.
    pub fn settle(&mut self, cx: &Cx<'_>, list: &Arc<List>) {
        let (Some(doc), Some(font)) = (cx.doc(), cx.font()) else { return };
        let picked = &cx.stand.picked;
        if self.of != (doc.id, picked.version()) {
            self.names.clear();
        }
        if self.seen.as_ref().is_some_and(|(seen, version)| Arc::ptr_eq(seen, list) && *version == picked.version()) {
            return;
        }
        self.seen = Some((Arc::clone(list), picked.version()));
        let Some((kept, aside)) = split(picked, &self.names, |name| list.place(name).is_some(), |name| font.glyph(name).is_some()) else {
            return;
        };
        let (before, kept) = (picked.version(), Picked::from(kept));
        (self.names, self.of) = (aside, (doc.id, kept.version()));
        cx.desk(move |_, stand| {
            if stand.picked.version() == before {
                stand.picked = kept;
            }
        });
    }
}

/// What stays selected and what is set aside, of the `picked` glyphs and those set `aside` before; `None` when nothing changes.
/// A name the font lacks says nothing about the filter: it stays where it is.
fn split(
    picked: &BTreeSet<String>,
    aside: &BTreeSet<String>,
    shown: impl Fn(&str) -> bool,
    known: impl Fn(&str) -> bool,
) -> Option<(BTreeSet<String>, BTreeSet<String>)> {
    let hidden = |name: &&String| known(name) && !shown(name);
    let back = |name: &&String| shown(name);
    if !picked.iter().any(|name| hidden(&name)) && !aside.iter().any(|name| back(&name)) {
        return None;
    }
    let kept = picked.iter().filter(|name| !hidden(name)).chain(aside.iter().filter(back)).cloned().collect();
    let left = picked.iter().filter(hidden).chain(aside.iter().filter(|name| !back(name))).cloned().collect();
    Some((kept, left))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn set(names: &[&str]) -> BTreeSet<String> {
        names.iter().map(|name| (*name).to_owned()).collect()
    }

    /// Red when a glyph that a filter hides stays selected: Delete would take it out of the font unseen.
    #[test]
    fn a_hidden_glyph_leaves_the_selection_and_comes_back() {
        let known = |name: &str| name != "gone";
        let marks = |name: &str| ["period", "comma"].contains(&name);
        let (kept, aside) = split(&set(&["Q", "comma", "gone"]), &set(&[]), marks, known).unwrap();
        assert_eq!((&kept, &aside), (&set(&["comma", "gone"]), &set(&["Q"])));
        assert!(split(&kept, &aside, marks, known).is_none());
        let (kept, aside) = split(&kept, &aside, known, known).unwrap();
        assert_eq!((kept, aside), (set(&["Q", "comma", "gone"]), set(&[])));
    }
}
