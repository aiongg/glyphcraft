//! The tab Groups of the panel Kerning (card K2): the list of the groups, and under it the members of the one that shows.
//! While the large view is open it has the members, and the list the whole tab.

use craft::ui::runtime::env::Env;
use egui::{Rect, ScrollArea, Ui, pos2, vec2};

use super::super::super::Canvas;
use super::super::Kern;
use super::super::panel::room;
use super::{Act, GroupWords, Page, count};
use crate::places::PlaceCx;
use crate::places::kit::panel::{IconButton, Section, Strip, StripPick};
use crate::places::kit::text::{lay, lay_in};
use crate::places::kit::way::line_from_right;
use crate::places::kit::{self, Icon, Way};
use crate::places::properties::p28_groups::{Both, Pick};
use crate::places::tokens::{Look, bold, part};
use crate::places::used::{self, Thing};

/// The highest the members get under the list, and the height of the line with the name of their group.
pub(super) const LOW: f32 = 170.0;
const HEAD: f32 = 36.0;

/// The tab, over the whole room of `ui`.
pub fn show(kern: &mut Kern, ui: &mut Ui, canvas: &mut Canvas, cx: &mut PlaceCx<'_>) {
    let words = Env::of(ui).words::<GroupWords>();
    let all = kern.group.settle(ui, cx);
    let whole = ui.available_rect_before_wrap();
    let low = if kern.group.open { 0.0 } else { (HEAD + kern.group.low).min(whole.height() / 2.0) };
    let foot = (whole.bottom() - part::foot()).max(whole.top());
    // The members stand between the list and its bottom row.
    let members = Rect::from_min_max(pos2(whole.left(), (foot - low).max(whole.top())), pos2(whole.right(), foot));
    let act = (low > 0.0).then(|| room(ui, members, "kern.groups.members", |ui| kern.group.members(ui, &all, cx, &words))).flatten();
    let act = kern.group_list(ui, whole, low, &all, cx, &words).or(act);
    if let Some(act) = act {
        kern.act_on_group(act, ui, canvas, cx);
    }
}

impl Page {
    /// The selected glyphs of the group that shows, for the key Delete.
    fn glyphs_thing(&self) -> Thing {
        Thing::of(("glyphs", self.side, self.shown(), &self.glyphs))
    }

    /// The name and the number of the glyphs of the group, what opens it large, adds a glyph and takes one out, and the
    /// glyphs.
    fn members(&mut self, ui: &mut Ui, all: &Both, cx: &mut PlaceCx<'_>, words: &GroupWords) -> Option<Act> {
        let look = &Look::of(ui);
        let view = cx.view.clone();
        let names = self.names(all, &view);
        let line = ui.allocate_space(vec2(ui.available_width(), HEAD)).1;
        ui.painter().hline(line.x_range(), line.top() + 0.5, look.rule());
        let side = part::slot();
        let way = Way::of(line);
        let square = |nth: f32| Rect::from_min_size(pos2(line.right() - part::S - nth * side, line.center().y - side / 2.0), vec2(side, side));
        let group = self.shown().map(str::to_string);
        let large = IconButton::new(Icon::Expand, words.open_large.as_str()).show(ui, way.rect(square(3.0))).clicked();
        let adds = IconButton::new(Icon::Plus, words.add_glyph.as_str()).off(group.is_none()).show(ui, way.rect(square(2.0)));
        self.add(ui, &adds, all, cx, words);
        let none = self.glyphs.is_empty() || group.is_none();
        let removes =
            IconButton::new(Icon::Trash, words.remove.as_str()).key("Del").off(none).deletes(ui, way.rect(square(1.0)), || self.glyphs_thing());

        // Of a name that is too long the end goes, never the number.
        let many = match &group {
            Some(_) => count(&cx.app.tongue, words, names.len()),
            None => cx.app.tongue.count(names.len()),
        };
        // A number alone is set from the left. After a name at its right its comma stands at the right end.
        let many = if way.turns() && !line_from_right(&many) { format!("{many} ,") } else { format!(", {many}") };
        let (left, face) = (line.left() + part::SIDE, bold(part::TEXT));
        let many = lay(ui.painter(), &many, face.clone(), look.text);
        let most = square(3.0).left() - part::S - left - many.size().x;
        let name = lay_in(ui.painter(), group.as_deref().unwrap_or(words.no_group.as_str()), face, look.text, most.max(0.0));
        let top = line.center().y - name.size().y / 2.0;
        let end = left + name.size().x;
        for (from, galley) in [(left, name), (end, many)] {
            let at = way.rect(Rect::from_min_size(pos2(from, top), galley.size())).min;
            ui.painter().galley(at, galley, look.text);
        }

        let mut act = large.then_some(Act::Large);
        kit::bare_scroll(ui);
        let high = ui.available_height();
        let scroll = ScrollArea::vertical().id_salt(("kern group members", &group)).max_height(high).auto_shrink([false, true]);
        let shown = scroll.show(ui, |ui| {
            Section::bare(ui, "kern.groups.strip", |ui| Strip::new("members", &names).held(&self.glyphs).wrap().show_dragged(ui, &view, cx.ink))
        });
        // Next to nothing below the glyphs of a small group, so that the list has the room.
        let low = (shown.content_size.y - part::L + part::M).min(LOW);
        if (low - self.low).abs() > 0.5 {
            self.low = low;
            ui.ctx().request_repaint();
        }
        let (pick, dragged) = shown.inner;
        match pick {
            Some(StripPick::Glyph(name)) => {
                self.press(&name, ui.input(|i| i.modifiers), &names);
                if !self.glyphs.is_empty() {
                    used::picks(ui.ctx(), self.glyphs_thing());
                }
            }
            Some(StripPick::More) => act = Some(Act::Large),
            None => {}
        }
        if let Some(name) = dragged {
            self.drag(&name, &view);
        }
        if removes {
            self.put_selected(&Pick::Out, cx);
        }
        act
    }
}
