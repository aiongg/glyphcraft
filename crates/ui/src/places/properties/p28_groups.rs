//! The kerning groups of glyphs: the fields of both sides with the members under them, and the list with search that
//! chooses a group (card P28). The forms of a glyph, a pair and several glyphs share them; it is no form of its own.
//!
//! What becomes of the kerning of a glyph that changes its group is in [`kern::groups`](crate::places::edit::kern::groups).

use std::cmp::Reverse;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;

use craft::ui::runtime::env::{Env, WordSet as _};
use egui::{Layout, Rect, Response, Ui, UiBuilder, pos2, vec2};
use glyphcraft_model::Font;
use glyphcraft_spacing::kerning::GroupSide;
use serde_json::{Value, json};

use crate::app::tongue::Tongue;
use crate::places::PlaceCx;
use crate::places::edit::kern::groups;
use crate::places::glyphs::fields::same;
use crate::places::kit::panel::{
    Button, FindPick, HeadIcon, MIXED, Row, RowTurn, Section, Strip, StripPick, empty, find_list, long_list, over_list, row, salted,
};
use crate::places::kit::{Icon, Way, way};
use crate::places::shared::cell::{self, Cell};
use crate::places::shared::doc::Doc;
use crate::places::shared::ink::Ink;
use crate::places::shared::line::Side;
use crate::places::shared::store::View;
use crate::places::tokens::{Look, part};

craft::ui::words! {
    /// The words of the kerning groups of glyphs.
    pub(crate) struct GroupFormWords {
        groups: "glyphcraftGroupForm.groups" = "Kerning groups";
        show_groups: "glyphcraftGroupForm.showGroups" = "Show Kerning Groups";
        left: "glyphcraftGroupForm.left" = "Left side";
        right: "glyphcraftGroupForm.right" = "Right side";
        of_left: "glyphcraftGroupForm.ofLeft" = "Group of the left side";
        of_right: "glyphcraftGroupForm.ofRight" = "Group of the right side";
        no_group: "glyphcraftGroupForm.noGroup" = "No Group";
        glyphs: count "glyphcraftGroupForm.glyphs" = "{n} glyph" | "{n} glyphs";
        /// The list one chooses a group from.
        find: "glyphcraftGroupForm.find" = "Find Group";
        no_results: "glyphcraftGroupForm.noResults" = "No Results";
        alike: "glyphcraftGroupForm.alike" = "Similar shape";
        new_with: template "glyphcraftGroupForm.newWith" = "New Group with {glyph}";
        new_with_glyphs: count "glyphcraftGroupForm.newWithGlyphs" = "New Group with {n} Glyph" | "New Group with {n} Glyphs";
        /// The undo step.
        moved: "glyphcraftGroupForm.moved" = "Move to Group";
    }
}

/// How far two sides may differ to have the same shape, in parts of the em, by the measure of `kerning.similarGlyphs`.
pub(crate) const ALIKE: f64 = glyphcraft_engine::cmd::GROUP_DIFFERENCE;
/// The room of the glyph a group goes by, in a row of the list.
pub(crate) const LEAD: f32 = 26.0;
/// Up to so many members show without a number of the others; of a larger group one fewer does.
const FEW: usize = 5;
/// Most members a row of the list names: no row has room for more.
const NAMED: usize = 40;

/// A kerning group of one side.
#[derive(Debug)]
pub(crate) struct Group {
    pub name: String,
    /// In the order of the font, after the one the group goes by: the glyph of its name, else its first.
    pub members: Vec<Arc<str>>,
}

impl Group {
    pub fn lead(&self) -> Option<&Arc<str>> {
        self.members.first()
    }

    /// Its name, where it is not that of the glyph it goes by.
    pub fn own_name(&self) -> Option<&str> {
        Some(self.name.as_str()).filter(|name| self.lead().is_none_or(|lead| **lead != **name))
    }
}

/// Where the glyph `member` of the group `name` stands among those the group can go by: the glyph of that name first, the
/// others in the order of the font.
pub(crate) fn rank(doc: &Doc, name: &str, member: &str) -> (bool, usize) {
    (member != name, doc.order.at.get(member).copied().unwrap_or(usize::MAX))
}

/// The glyph the group `name` of the glyphs' side `side` goes by, wherever one glyph stands for the group: the first by
/// [`rank`]. `None` for a group without glyphs.
pub(crate) fn lead_of(doc: &Doc, side: GroupSide, name: &str) -> Option<Arc<str>> {
    let index = doc.kerning.as_ref()?;
    if index.group(name, side) == Some(name) {
        return Some(Arc::from(name));
    }
    index.members(side, name).min_by_key(|member| rank(doc, name, member)).map(Arc::from)
}

/// The groups of one side, in the order of the glyphs they go by, with the place of the group of each glyph.
#[derive(Debug, Default)]
pub(crate) struct OneSide {
    pub groups: Vec<Group>,
    of: HashMap<Arc<str>, usize>,
}

impl OneSide {
    fn read(doc: &Doc, side: GroupSide) -> OneSide {
        let mut members: HashMap<&str, Vec<Arc<str>>> = HashMap::new();
        for glyph in doc.font.glyphs.iter() {
            if let Some(group) = side.of(&glyph.kern_groups) {
                members.entry(group).or_default().push(Arc::from(glyph.name.as_str()));
            }
        }
        let place = |name: &Arc<str>| doc.order.at.get(name).copied().unwrap_or(usize::MAX);
        let mut groups: Vec<(usize, Group)> = members
            .into_iter()
            .map(|(name, mut members)| {
                members.sort_by_key(|member| rank(doc, name, member));
                (members.first().map_or(usize::MAX, place), Group { name: name.to_string(), members })
            })
            .collect();
        groups.sort_by(|a, b| (a.0, &a.1.name).cmp(&(b.0, &b.1.name)));
        let groups: Vec<Group> = groups.into_iter().map(|(_, group)| group).collect();
        let of = groups.iter().enumerate().flat_map(|(nth, group)| group.members.iter().map(move |member| (Arc::clone(member), nth))).collect();
        OneSide { groups, of }
    }

    /// The place of the group the glyph `name` is in.
    pub fn of(&self, name: &str) -> Option<usize> {
        self.of.get(name).copied()
    }

    /// The places of the groups that have what is searched: by the characters or the name of a member, or by their own
    /// name. One that has just that comes first.
    pub fn find(&self, doc: &Doc, find: &str) -> Vec<usize> {
        let mut chars = find.chars();
        let letter = chars.next().filter(|_| chars.next().is_none()).and_then(|c| doc.letter(c));
        let is = |member: &Arc<str>| Some(member) == letter || **member == *find;
        let begins = |group: &Group| group.name.starts_with(find) || group.members.iter().any(|member| member.starts_with(find));
        let mut found: Vec<(Reverse<bool>, usize)> = self
            .groups
            .iter()
            .enumerate()
            .map(|(nth, group)| (group, group.name == find || group.members.iter().any(is), nth))
            .filter(|(group, exact, _)| *exact || begins(group))
            .map(|(_, exact, nth)| (Reverse(exact), nth))
            .collect();
        found.sort_unstable();
        found.into_iter().map(|(_, nth)| nth).collect()
    }
}

/// The groups of both sides, as they are in one state of the font.
#[derive(Debug, Default)]
pub(crate) struct Both {
    left: OneSide,
    right: OneSide,
}

impl Both {
    fn read(doc: &Doc) -> Both {
        Both { left: OneSide::read(doc, GroupSide::Left), right: OneSide::read(doc, GroupSide::Right) }
    }

    pub fn of(&self, side: Side) -> &OneSide {
        match side {
            Side::Left => &self.left,
            Side::Right => &self.right,
        }
    }
}

/// What was picked in [`Groups::choose`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Pick {
    /// The group of this name.
    Into(String),
    /// No group.
    Out,
    /// A new group of the glyphs.
    New,
}

/// What was pressed in [`Groups::section`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Went {
    /// A member: the window goes to it.
    Glyph(Arc<str>),
    /// The icon in the head: the groups of the font.
    Groups,
}

/// The group of the most similar shape, with the font, the glyph and the side it was looked for.
type Near = (Arc<Font>, Arc<str>, Side, Option<usize>);

/// What the fields of the groups keep from pass to pass.
#[derive(Default)]
pub(crate) struct Groups {
    all: Option<(Arc<Font>, Rc<Both>)>,
    near: Option<Near>,
    /// The side and the glyphs all members show of.
    whole: Vec<(Side, Vec<Arc<str>>)>,
}

pub(crate) fn group_side(side: Side) -> GroupSide {
    match side {
        Side::Left => GroupSide::Left,
        Side::Right => GroupSide::Right,
    }
}

/// Draws the glyph `name` in the middle of `rect`, `high` points per em.
pub(crate) fn picture(ui: &Ui, view: &View, ink: &Ink, name: &str, (rect, high): (Rect, f32)) {
    let scale = high / view.em() as f32;
    let base = rect.center().y + high * 0.35;
    let look = Look::of(ui);
    cell::letter(ui.painter(), look, view, ink, name, Cell { room: rect, base, scale }, look.ink);
}

/// Draws `add` from where one begins to read in `rect`, a room that a row of the form has taken, and takes the room it needs
/// below it.
pub(crate) fn down_from<R>(ui: &mut Ui, rect: Rect, add: impl FnOnce(&mut Ui) -> R) -> R {
    let room = Rect::from_min_max(rect.min, pos2(rect.right(), ui.max_rect().bottom().max(rect.bottom())));
    let mut child = ui.new_child(UiBuilder::new().max_rect(room).layout(way::layout(Layout::top_down(egui::Align::Min))));
    let out = add(&mut child);
    let more = child.min_rect().bottom() - rect.bottom() - ui.spacing().item_spacing.y;
    if more > 0.0 {
        ui.allocate_space(vec2(ui.available_width(), more));
    }
    out
}

impl Groups {
    /// The groups of the font. While a change is under way they stay as they were.
    pub fn all(&mut self, cx: &PlaceCx<'_>) -> Rc<Both> {
        let doc = &cx.view.doc;
        if let Some((font, all)) = &self.all
            && (Arc::ptr_eq(font, &doc.font) || cx.changing())
        {
            return Rc::clone(all);
        }
        let all = Rc::new(Both::read(doc));
        self.all = Some((Arc::clone(&doc.font), Rc::clone(&all)));
        all
    }

    /// The place of the group whose shape on `side` is the most similar to that of `glyph`, by the glyphs the groups go by.
    fn nearest(&mut self, cx: &mut PlaceCx<'_>, all: &OneSide, glyph: &Arc<str>, side: Side) -> Option<usize> {
        let font = Arc::clone(&cx.view.doc.font);
        if let Some((of, name, on, near)) = &self.near
            && Arc::ptr_eq(of, &font)
            && name == glyph
            && *on == side
        {
            return *near;
        }
        let leads: Vec<&str> = all.groups.iter().filter_map(Group::lead).filter(|lead| *lead != glyph).map(|lead| &**lead).collect();
        let near = if leads.is_empty() {
            None
        } else {
            let most = ALIKE * cx.view.em();
            let params = json!({ "glyph": &**glyph, "side": group_side(side).name(), "maxDifference": most, "glyphs": leads });
            let reply = cx.query("kerning.similarGlyphs", &params).unwrap_or_default();
            reply.pointer("/glyphs/0/glyph").and_then(Value::as_str).and_then(|name| all.of(name))
        };
        self.near = Some((font, Arc::clone(glyph), side, near));
        near
    }

    /// The list of the groups of `side` that a press on `opener` opens, called `name`: a search, the group of the most
    /// similar shape, No Group, every group with its members, and a new group. `glyphs` are those it is chosen for; the
    /// search for the shape goes by the first. `now` is the place of the group they are in: `None` where they differ.
    pub fn choose(
        &mut self,
        ui: &mut Ui,
        opener: &Response,
        name: &str,
        cx: &mut PlaceCx<'_>,
        (glyphs, side, now): (&[Arc<str>], Side, Option<Option<usize>>),
    ) -> Option<Pick> {
        let all = self.all(cx);
        let all = all.of(side);
        let (view, ink) = (cx.view.clone(), cx.ink);
        let words = Env::of(ui).words::<GroupFormWords>();
        let new = match glyphs {
            [one] => words.new_with.fill(&[("glyph", &view.doc.show(one))]),
            many => words.new_with_glyphs.text(many.len() as u64, &cx.app.tongue.count(many.len())),
        };
        let rows = |ui: &mut Ui, find: &str| {
            let find = find.trim();
            let (mut picked, mut high) = (None, part::FIND_HEIGHT);
            let near = glyphs.first().filter(|_| find.is_empty()).and_then(|glyph| self.nearest(cx, all, glyph, side));
            if let Some(group) = near.filter(|nth| now != Some(Some(*nth))).and_then(|nth| all.groups.get(nth)) {
                over_list(ui, words.alike.as_str(), "");
                if group_row(ui, &view, ink, group, ("near", false)) {
                    picked = Some(Pick::Into(group.name.clone()));
                }
                high -= part::over_list() + part::row();
            }
            let seen: Vec<Option<usize>> = if find.is_empty() {
                std::iter::once(None).chain((0..all.groups.len()).map(Some)).collect()
            } else {
                all.find(&view.doc, find).into_iter().map(Some).collect()
            };
            if seen.is_empty() {
                empty(ui, words.no_results.as_str());
            }
            long_list(ui, ("groups", side == Side::Left), high, seen.len(), |ui, nth| match seen.get(nth).copied().flatten() {
                Some(nth) => {
                    if let Some(group) = all.groups.get(nth)
                        && group_row(ui, &view, ink, group, ("group", now == Some(Some(nth))))
                    {
                        picked = Some(Pick::Into(group.name.clone()));
                    }
                }
                None => {
                    let none = |_: &Ui, _: Rect| {};
                    let row = Row::new("no group", words.no_group.as_str()).paint(LEAD, &none).on(now == Some(None)).plain();
                    if matches!(row.show(ui).1, Some(RowTurn::Press(_) | RowTurn::Open)) {
                        picked = Some(Pick::Out);
                    }
                }
            });
            picked
        };
        match find_list(ui, opener, name, words.find.as_str(), rows, Some(&new))? {
            FindPick::Row(pick) => Some(pick),
            FindPick::Foot(_) => Some(Pick::New),
        }
    }

    /// The field of the group of `side` in `rect`, which opens the list. Gives what was picked there.
    pub fn field(&mut self, ui: &mut Ui, rect: Rect, cx: &mut PlaceCx<'_>, glyphs: &[Arc<str>], side: Side) -> Option<Pick> {
        let all = self.all(cx);
        let groups = all.of(side);
        let now = same(glyphs.iter().map(|glyph| groups.of(glyph)));
        let group = now.flatten().and_then(|nth| groups.groups.get(nth));
        let words = Env::of(ui).words::<GroupFormWords>();
        let shown = match (now, group.map(|group| group.members.len())) {
            (None, _) => MIXED.to_string(),
            (_, None) => words.no_group.as_str().to_string(),
            (_, Some(count)) => words.glyphs.text(count as u64, &cx.app.tongue.count(count)),
        };
        let name = if side == Side::Left { words.of_left.as_str() } else { words.of_right.as_str() };
        let lead = group.and_then(Group::lead);
        salted(ui, ("kerning group", side == Side::Left), |ui| {
            let opener = Button::new(&shown).list(if lead.is_some() { part::SIGN } else { 0.0 }).show(ui, rect).on_hover_text(name);
            if let Some(lead) = lead {
                let at = Rect::from_min_size(rect.min + vec2(part::INSET, 0.0), vec2(part::SIGN, rect.height()));
                picture(ui, &cx.view, cx.ink, lead, (Way::of(rect).rect(at), part::STRIP_GLYPH));
            }
            self.choose(ui, &opener, name, cx, (glyphs, side, now))
        })
    }

    /// The members of the group the `glyphs` share on `side`, close under its `field`: four and the number of the others,
    /// which shows them all. Gives the one that was pressed.
    fn members(&mut self, ui: &mut Ui, field: Rect, cx: &PlaceCx<'_>, glyphs: &[Arc<str>], side: Side) -> Option<Arc<str>> {
        let all = self.all(cx);
        let groups = all.of(side);
        let now = same(glyphs.iter().map(|glyph| groups.of(glyph))).flatten()?;
        let members = &groups.groups.get(now)?.members;
        let held = match glyphs {
            [one] => Some(one),
            _ => None,
        };
        let whole = self.whole.iter().any(|(on, of)| *on == side && of == glyphs);
        let names: Vec<Arc<str>> = held.into_iter().chain(members.iter().filter(|member| Some(*member) != held)).cloned().collect();
        // Nearer than the next row of the form stands. The row that is taken ends a gap above what comes next.
        let next = ui.available_rect_before_wrap();
        let taken = next.top() - ui.spacing().item_spacing.y;
        let way = Way::of(next);
        let line = way.rect(Rect::from_min_max(pos2(way.rect(field).left(), field.bottom() + part::XS), pos2(next.right(), taken)));
        let strip = Strip::new(("members", side == Side::Left), &names).on(held.map(|held| &**held));
        let strip = match (whole, names.len() > FEW) {
            (true, _) => strip.wrap(),
            (_, true) => strip.most(FEW - 1),
            _ => strip,
        };
        match down_from(ui, line, |ui| strip.show(ui, &cx.view, cx.ink))? {
            StripPick::Glyph(name) => Some(name),
            StripPick::More => {
                self.whole.retain(|(on, _)| *on != side);
                self.whole.push((side, glyphs.to_vec()));
                None
            }
        }
    }

    /// The section Kerning groups of `glyphs`: a field for each side, and the members of the group under it.
    pub fn section(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>, glyphs: &[Arc<str>]) -> Option<Went> {
        let mut went = None;
        let words = Env::of(ui).words::<GroupFormWords>();
        let icon = HeadIcon::new("groups", Icon::KernGroup, words.show_groups.as_str());
        let pressed = Section::new("glyph.groups", words.groups.as_str()).icon(icon).show(ui, cx, |ui, cx| {
            for (side, name) in [(Side::Left, &words.left), (Side::Right, &words.right)] {
                let rect = row(ui, name.as_str());
                if let Some(pick) = self.field(ui, rect, cx, glyphs, side) {
                    put(cx, glyphs, side, &pick);
                }
                if let Some(name) = self.members(ui, rect, cx, glyphs, side) {
                    went = Some(Went::Glyph(name));
                }
            }
        });
        if pressed == Some("groups") { Some(Went::Groups) } else { went }
    }
}

/// The members of `group` beside the one it goes by; that one where it is alone.
fn beside(group: &Group) -> &[Arc<str>] {
    match group.members.as_slice() {
        [_, others @ ..] if !others.is_empty() => others,
        all => all,
    }
}

/// [`beside`] as the row of `group` is called.
pub(crate) fn others(view: &View, group: &Group) -> String {
    beside(group).iter().take(NAMED).map(|member| view.doc.show(member)).collect::<Vec<_>>().join(" ")
}

/// Draws [`beside`] in the row of `group`, in the font one edits.
pub(crate) fn draw_others(ui: &Ui, view: &View, ink: &Ink, group: &Group, room: Rect) {
    draw_row(ui, view, ink, beside(group).iter().map(|member| &**member), room);
}

/// Draws the glyphs `names` in `room` of a row, as many as fit.
pub(crate) fn draw_row<'n>(ui: &Ui, view: &View, ink: &Ink, names: impl IntoIterator<Item = &'n str>, room: Rect) {
    let look = Look::of(ui);
    cell::row(ui.painter(), look, view, ink, names, (room, part::ROW_GLYPH), look.quiet);
}

/// A row of the list: the glyph the group goes by, the others and how many there are. Whether it was pressed.
fn group_row(ui: &mut Ui, view: &View, ink: &Ink, group: &Group, (at, on): (&'static str, bool)) -> bool {
    let Some(lead) = group.lead() else { return false };
    let name = others(view, group);
    let count = Tongue::of(ui).count(group.members.len());
    let paint = |ui: &Ui, rect: Rect| picture(ui, view, ink, lead, (rect, part::STRIP_GLYPH));
    let drawn = |ui: &Ui, room: Rect| draw_others(ui, view, ink, group, room);
    let row = Row::new((at, &group.name), &name).paint(LEAD, &paint).drawn(&drawn).quiet(&count).on(on).plain();
    matches!(row.show(ui).1, Some(RowTurn::Press(_) | RowTurn::Open))
}

/// Puts `glyphs` into the group that was picked for `side`, as one undo step.
pub(crate) fn put(cx: &mut PlaceCx<'_>, glyphs: &[Arc<str>], side: Side, pick: &Pick) {
    if let Some(change) = groups::moved(&cx.view, group_side(side), glyphs, pick, GroupFormWords::english().moved.as_str()) {
        change.make(cx);
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::indexing_slicing)]

    use glyphcraft_engine::Session;

    use super::*;

    #[test]
    fn a_group_among_hundreds_is_found_by_any_member_and_by_its_name() {
        let mut s = Session::with_document();
        s.edit("groups", |font| {
            for nth in 0..400 {
                for name in [format!("g{nth}.b"), format!("g{nth}")] {
                    font.add_glyph(&name, vec![], 500.0)?;
                    font.glyph_mut(&name)?.kern_groups.left = Some(format!("g{nth}"));
                }
            }
            font.glyph_mut("o")?.kern_groups.left = Some("g7".into());
            // A capital stands before the small letters in the list, and here after them in the font.
            font.add_glyph("Lambda", vec![0x39B], 500.0)?;
            for name in ["o", "Lambda"] {
                font.glyph_mut(name)?.kern_groups.right = Some("round".into());
            }
            Ok(())
        })
        .unwrap();
        let doc = Doc::read(&mut s, None).unwrap();
        let both = Both::read(&doc);
        let left = both.of(Side::Left);
        assert_eq!((left.groups.len(), both.of(Side::Right).groups.len()), (400, 1));
        let names = |find: &str| left.find(&doc, find).into_iter().map(|nth| left.groups[nth].name.as_str()).collect::<Vec<_>>();
        assert_eq!(names("g399.b"), ["g399"]);
        assert_eq!(names("o"), ["g7"], "by the character of a member");
        assert_eq!(names("g39").first(), Some(&"g39"), "the one that has just that name comes first");
        assert_eq!(names("g39").len(), 11);
        assert!(names("nothing").is_empty());
        let group = &left.groups[left.of("o").unwrap()];
        assert_eq!(group.lead().map(|lead| &**lead), Some("g7"), "it goes by the glyph of its name");
        assert_eq!(group.members.len(), 3);
        for side in [Side::Left, Side::Right] {
            for group in &both.of(side).groups {
                assert_eq!(lead_of(&doc, group_side(side), &group.name).as_ref(), group.lead(), "{}: one glyph everywhere", group.name);
            }
        }
    }
}
