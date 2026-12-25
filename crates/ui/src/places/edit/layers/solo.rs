//! Alt on an eye shows that row alone; again, what was on comes back.

use std::collections::HashSet;

use craft::ui::runtime::env::WordSet as _;
use glyphcraft_engine::cmd::{drawing_group, is_drawing_layer};
use glyphcraft_model::Glyph;
use serde_json::json;

use super::act::is_color;
use super::tree::{Key, versions};
use super::{Layers, PaneWords, batch, is_special, step};
use crate::places::PlaceCx;

/// What one eye switches.
#[derive(Clone, Debug, PartialEq)]
enum Eye {
    Special(String),
    Version(String),
    Color(String),
    Free(String),
    /// By the id of the entry.
    Behind(u64),
    Outline,
    Picture,
    Background,
}

impl Eye {
    fn in_background(&self) -> bool {
        matches!(self, Eye::Free(_) | Eye::Behind(_) | Eye::Outline | Eye::Picture | Eye::Background)
    }
}

/// The row whose eye was pressed: one with an eye of its own, or one over several.
#[derive(Clone, Debug, PartialEq)]
enum Of {
    One(Eye),
    Colors,
    Group(String),
}

/// Which row is shown alone, and what was on before.
pub(super) struct Solo {
    of: Of,
    before: Vec<(Eye, bool)>,
}

impl Solo {
    /// On another glyph only what is not about a layer of the one left is still to come back.
    pub(super) fn keep_window_wide(&mut self) {
        self.before.retain(|(eye, _)| matches!(eye, Eye::Behind(_) | Eye::Outline | Eye::Picture | Eye::Background));
    }

    /// The group `old` has the name `new`.
    pub(super) fn renamed(&mut self, old: &str, new: &str) {
        if matches!(&self.of, Of::Group(name) if name == old) {
            self.of = Of::Group(new.to_string());
        }
    }

    /// The layers `new` came just now: what was kept of one with such an id is about another.
    pub(super) fn forget(&mut self, new: &HashSet<&str>) {
        self.before
            .retain(|(eye, _)| !matches!(eye, Eye::Special(id) | Eye::Version(id) | Eye::Color(id) | Eye::Free(id) if new.contains(id.as_str())));
    }
}

impl Layers {
    /// Every eye of the glyph, open rows and closed ones, and whether it is on.
    fn eyes(&self, glyph: &Glyph, master: &str) -> Vec<(Eye, bool)> {
        let mut out = vec![(Eye::Background, self.background), (Eye::Outline, self.sketch), (Eye::Picture, self.picture)];
        let own = || glyph.layers.iter().filter(|l| l.master == master);
        out.extend(own().filter(|l| is_special(l)).map(|l| (Eye::Special(l.id.clone()), l.info.visible)));
        out.extend(versions(glyph, master).iter().map(|l| (Eye::Version(l.id.clone()), self.behind.compares(&l.id))));
        out.extend(own().filter(|l| is_color(l)).map(|l| (Eye::Color(l.id.clone()), !self.color.hides(&l.id))));
        out.extend(own().filter(|l| is_drawing_layer(l)).map(|l| (Eye::Free(l.id.clone()), !self.hidden.contains(&l.id))));
        out.extend(self.behind.entries.iter().map(|e| (Eye::Behind(e.id), e.on)));
        out
    }

    fn row_of(&self, key: &Key) -> Option<Of> {
        Some(match key {
            Key::Special(id) => Of::One(Eye::Special(id.clone())),
            Key::Version(id) => Of::One(Eye::Version(id.clone())),
            Key::Color(id) => Of::One(Eye::Color(id.clone())),
            Key::Free(id) => Of::One(Eye::Free(id.clone())),
            Key::Behind(at) => Of::One(Eye::Behind(self.behind.entries.get(*at)?.id)),
            Key::Outline => Of::One(Eye::Outline),
            Key::Picture => Of::One(Eye::Picture),
            Key::Background => Of::One(Eye::Background),
            Key::Colors => Of::Colors,
            Key::Group(name) => Of::Group(name.clone()),
            Key::Drawing | Key::Shape(..) => return None,
        })
    }

    /// `from` with everything off but `of`. A row over several keeps what each of them was, and shows all where none was on.
    fn alone(&self, glyph: &Glyph, from: &[(Eye, bool)], of: &Of) -> Vec<(Eye, bool)> {
        let inside = |eye: &Eye| match of {
            Of::One(Eye::Background) => eye.in_background() && *eye != Eye::Background,
            Of::One(one) => eye == one,
            Of::Colors => matches!(eye, Eye::Color(_)),
            Of::Group(name) => match eye {
                Eye::Free(id) => glyph.layers.iter().any(|l| l.id == *id && drawing_group(l) == Some(name.as_str())),
                Eye::Behind(id) => self.behind.entries.iter().any(|e| e.id == *id && e.group.as_deref() == Some(name.as_str())),
                _ => false,
            },
        };
        let several = matches!(of, Of::One(Eye::Background) | Of::Colors | Of::Group(_));
        let none_on = !from.iter().any(|(eye, on)| *on && inside(eye));
        let background = matches!(of, Of::Group(_)) || matches!(of, Of::One(one) if one.in_background());
        // The other row of a layer that has two keeps what it was.
        let twin = |eye: &Eye| matches!((of, eye), (Of::One(Eye::Color(a)), Eye::Special(b)) | (Of::One(Eye::Special(a)), Eye::Color(b)) if a == b);
        from.iter()
            .map(|(eye, on)| {
                let on = if *eye == Eye::Background {
                    background
                } else if twin(eye) {
                    *on
                } else {
                    inside(eye) && (!several || none_on || *on)
                };
                (eye.clone(), on)
            })
            .collect()
    }

    /// Alt on the eye of the row `key`.
    pub(super) fn solo(&mut self, cx: &mut PlaceCx<'_>, glyph: &Glyph, master: &str, key: &Key) {
        let Some(of) = self.row_of(key) else { return };
        let now = self.eyes(glyph, master);
        // Still as that left it: nothing was switched by hand since. A range's eye is in the font, where Undo and a locked
        // glyph keep it otherwise, so it does not count.
        let held = self.solo.take().filter(|solo| {
            let want = self.alone(glyph, &solo.before, &solo.of);
            let mut window = want.iter().filter(|(eye, _)| !matches!(eye, Eye::Special(_)));
            window.all(|(eye, on)| now.iter().all(|(e, is)| e != eye || is == on))
        });
        let before = match held {
            Some(solo) if solo.of == of => return self.set_eyes(cx, glyph, &now, &solo.before),
            // From one row alone to another: what comes back is what was there before the first.
            Some(solo) => {
                let new = now.iter().filter(|(eye, _)| !solo.before.iter().any(|(e, _)| e == eye)).cloned();
                solo.before.iter().cloned().chain(new).collect()
            }
            None => now.clone(),
        };
        let want = self.alone(glyph, &before, &of);
        self.set_eyes(cx, glyph, &now, &want);
        self.solo = Some(Solo { of, before });
    }

    /// Switches every eye that `want` has otherwise than `now`. The font changes for ranges and intermediates alone, in one
    /// step.
    fn set_eyes(&mut self, cx: &mut PlaceCx<'_>, glyph: &Glyph, now: &[(Eye, bool)], want: &[(Eye, bool)]) {
        let mut steps = Vec::new();
        for (eye, on) in want {
            let on = *on;
            if !now.iter().any(|(e, is)| e == eye && *is != on) {
                continue;
            }
            match eye {
                Eye::Special(id) => steps.push(step("layers.toggleVisibility", json!({ "glyphs": [glyph.name], "layer": id, "visible": on }))),
                Eye::Version(id) => self.behind.compare(id, on),
                Eye::Color(id) => self.color.hide(id.clone(), !on),
                Eye::Free(id) if on => {
                    self.hidden.remove(id);
                }
                Eye::Free(id) => {
                    self.hidden.insert(id.clone());
                }
                Eye::Behind(id) => {
                    if let Some(entry) = self.behind.entries.iter_mut().find(|e| e.id == *id) {
                        entry.on = on;
                    }
                }
                Eye::Outline => self.sketch = on,
                Eye::Picture => self.picture = on,
                Eye::Background => self.background = on,
            }
        }
        batch(cx, PaneWords::english().show_layer.as_str(), steps);
    }
}
