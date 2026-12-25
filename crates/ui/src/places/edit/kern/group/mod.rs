//! The kerning groups of a side: the tab Groups of the panel Kerning (card K2), and the large view of one group over the
//! canvas (cards K4 and K10).
//!
//! | Module | Holds |
//! |---|---|
//! | [`tab`] | the tab: the list, under it the members of the group, and the bottom row |
//! | [`list`] | the list of the groups with its search, and what glyphs are dropped on |
//! | [`large`] | the large view: its bar, its bottom row, and which part shows |
//! | [`members`] | the part Members: the glyphs in a grid, and similar ones of other groups |
//! | [`overlay`], [`pairs`] | the parts Overlay and Pairs |
//! | [`moving`] | which glyphs are selected or dragged, and what putting them into a group does |
//! | [`delete`], [`join`], [`shapes`], [`from_font`] | Delete Group, Join Groups, Groups from Shapes, Copy Groups from Font |
//!
//! The dialogs show over the place, whatever panel is open ([`Kern::group_dialogs`]).
//!
//! A side here is a side of the glyphs, not of a gap. What becomes of the kerning is in [`super::groups`].

pub mod delete;
pub mod from_font;
pub mod join;
pub mod large;
pub mod list;
pub mod members;
pub mod moving;
pub mod overlay;
pub mod pairs;
pub mod shapes;
pub mod tab;

use std::collections::HashSet;
use std::ops::RangeInclusive;
use std::rc::Rc;
use std::sync::Arc;

use craft::ui::runtime::env::{Env, WordSet as _};
use egui::{Key, Ui};
use glyphcraft_model::Font;
use glyphcraft_spacing::kerning::{Direction, Position, Side as Stored, facing};
use serde_json::{Value, json};

use self::moving::Dragged;
use super::super::Canvas;
use super::groups::{Families, Going, base_of};
use super::values::Pair;
use super::{Kern, KernToolWords};
use crate::app::tongue::Tongue;
use crate::places::properties::p28_groups::{Both, Group, Groups, Pick, group_side, lead_of};
use crate::places::shared::line::Side;
use crate::places::shared::order::Kind;
use crate::places::shared::store::View;
use crate::places::{PlaceCx, Press};

craft::ui::words! {
    /// The words of the kerning groups.
    pub struct GroupWords {
        left_side: "glyphcraftKernGroups.leftSide" = "Left side";
        right_side: "glyphcraftKernGroups.rightSide" = "Right side";
        find: "glyphcraftKernGroups.find" = "Find group or glyph";
        no_results: "glyphcraftKernGroups.noResults" = "No Results";
        no_group: "glyphcraftKernGroups.noGroup" = "No Group";
        /// Also the undo step.
        new_group: "glyphcraftKernGroups.newGroup" = "New Group";
        new_group_with: count "glyphcraftKernGroups.newGroupWith" = "New Group with {n} Glyph" | "New Group with {n} Glyphs";
        /// Over the glyphs a new group can begin with.
        first_glyph: "glyphcraftKernGroups.firstGlyph" = "First glyph of the group";
        glyphs: count "glyphcraftKernGroups.glyphs" = "{n} glyph" | "{n} glyphs";
        open_large: "glyphcraftKernGroups.openLarge" = "Open Large View";
        close_large: "glyphcraftKernGroups.closeLarge" = "Close Large View";
        /// Also the undo step.
        add_glyph: "glyphcraftKernGroups.addGlyph" = "Add Glyph to Group";
        find_glyph: "glyphcraftKernGroups.findGlyph" = "Find glyph";
        /// Also the undo step.
        remove: "glyphcraftKernGroups.remove" = "Remove Glyph from Group";
        move_to: "glyphcraftKernGroups.moveTo" = "Move to Group…";
        /// The undo step.
        moved: "glyphcraftKernGroups.moved" = "Move to Group";
        from_shapes: "glyphcraftKernGroups.fromShapes" = "Groups from Shapes…";
        /// The dialog and its undo step, as the next two.
        shaped: "glyphcraftKernGroups.shaped" = "Groups from Shapes";
        join: "glyphcraftKernGroups.join" = "Join Groups…";
        joined: "glyphcraftKernGroups.joined" = "Join Groups";
        delete: "glyphcraftKernGroups.delete" = "Delete Group…";
        deleted: "glyphcraftKernGroups.deleted" = "Delete Group";
        cancel: "glyphcraftKernGroups.cancel" = "Cancel";
        rename: "glyphcraftKernGroups.rename" = "Rename Group";
        show_in_grid: "glyphcraftKernGroups.showInGrid" = "Show in Grid";
        add_line: "glyphcraftKernGroups.addLine" = "Add Line with Group Members";
        /// Also the undo step.
        other_side: "glyphcraftKernGroups.otherSide" = "Copy to Other Side";
        group_menu: "glyphcraftKernGroups.groupMenu" = "Group";
        group_name: "glyphcraftKernGroups.groupName" = "Group name";
        members: "glyphcraftKernGroups.members" = "Members";
        overlay: "glyphcraftKernGroups.overlay" = "Overlay";
        pairs: "glyphcraftKernGroups.pairs" = "Pairs";
        glyph_size: "glyphcraftKernGroups.glyphSize" = "Glyph size";
        reset: "glyphcraftKernGroups.reset" = "Reset";
        with_accents: "glyphcraftKernGroups.withAccents" = "Accented forms with base";
        selected: count "glyphcraftKernGroups.selected" = "{n} selected" | "{n} selected";
        similar: "glyphcraftKernGroups.similar" = "Similar, in other groups";
        /// Under a glyph of another group. `{group}` is the name of that group.
        in_group: "glyphcraftKernGroups.inGroup" = "Group {group}";
        /// Over the members with how far each is from the glyph the group goes by.
        difference_from: "glyphcraftKernGroups.differenceFrom" = "Difference from {glyph}";
        no_pairs: "glyphcraftKernGroups.noPairs" = "No Pairs";
        show_exceptions: "glyphcraftKernGroups.showExceptions" = "Show Exceptions";
        hide_exceptions: "glyphcraftKernGroups.hideExceptions" = "Hide Exceptions";
    }
}

/// How many glyphs, in words.
fn count(t: &Tongue, words: &GroupWords, many: usize) -> String {
    words.glyphs.text(many as u64, &t.count(many))
}

/// The size of the glyphs in the large view: as it opens, and the least and the largest.
const SIZE: f64 = 56.0;
const SIZES: RangeInclusive<f64> = 24.0..=200.0;
/// How long a change of the font may take to come back, in seconds, for the group it made to be chosen.
const COMING: f64 = 2.0;

/// The part of the large view that shows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Part {
    #[default]
    Members,
    Overlay,
    Pairs,
}

/// What a control of the groups asks for that goes beyond the list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Act {
    Large,
    Rename,
    Grid,
    /// A line with every member; beside this glyph, or beside the one it is kerned with most.
    Line(Option<Arc<str>>),
    OtherSide,
    Join,
    Delete,
    Shapes,
}

/// The dialog that is open.
enum Open {
    Delete(Box<delete::Deleting>),
    Join(Box<join::Joining>),
    Shapes(Box<shapes::Shaping>),
    Copy(Box<from_font::Copying>),
}

/// The tags of the replies of the engine to the dialogs.
pub const TAGS: [&str; 3] = [delete::TAG, join::TAG, shapes::TAG];

/// A glyph whose group is to be chosen.
struct Wanted {
    glyph: Arc<str>,
    /// The glyph is selected in it.
    selects: bool,
    /// Only once the font is another one than this, before that time.
    after: Option<(Arc<Font>, f64)>,
}

/// The glyphs of a group, and what they were read for.
struct Kept {
    font: Arc<Font>,
    side: Side,
    group: String,
    names: Rc<Vec<Arc<str>>>,
}

/// The glyphs without a group, with the font and the side they were read for.
type Free = (Arc<Font>, Side, Rc<Vec<Arc<str>>>);

/// What the list and the large view share.
pub struct Page {
    /// The large view lies over the canvas.
    pub(super) open: bool,
    pub(super) groups: Groups,
    pub(super) side: Side,
    find: String,
    /// The names of the chosen groups; the last one shows. Without any the glyphs without a group show.
    chosen: Vec<String>,
    begun: bool,
    /// The list is to scroll to the group that shows.
    reveal: bool,
    wanted: Option<Wanted>,
    kept: Option<Kept>,
    /// The glyphs without a group.
    free: Option<Free>,
    /// The selected ones of the glyphs that show; the first is where Shift counts from.
    glyphs: Vec<Arc<str>>,
    /// Accented forms go with their letter unless they are in another group than it, and which those are.
    accents: bool,
    families: Option<(Arc<Font>, Families)>,
    dragged: Option<Dragged>,
    /// When Escape ended a drag last: it does nothing else then.
    escaped: Option<f64>,
    part: Part,
    size: f64,
    /// The size before the slider was dragged.
    sized: f64,
    /// The field of the name wants the keyboard.
    naming: bool,
    near: Option<members::Near>,
    overlay: overlay::State,
    pairs: pairs::State,
    /// What the popovers for a glyph to add and for the first glyph of a new group hold: what is searched, and whether
    /// the field had the keyboard.
    adding: (String, bool),
    beginning: (String, bool),
    /// The popover of New Group has made its group, and the next glyphs go into it.
    growing: bool,
    /// What that popover says of the glyph chosen last, which is in a group already: its name and that of the group.
    grouped: Option<String>,
    /// The height the members took under the list.
    low: f32,
    dialog: Option<Open>,
}

impl Default for Page {
    fn default() -> Self {
        Page {
            open: false,
            groups: Groups::default(),
            side: Side::Left,
            find: String::new(),
            chosen: Vec::new(),
            begun: false,
            reveal: true,
            wanted: None,
            kept: None,
            free: None,
            glyphs: Vec::new(),
            accents: true,
            families: None,
            dragged: None,
            escaped: None,
            part: Part::Members,
            size: SIZE,
            sized: SIZE,
            naming: false,
            near: None,
            overlay: overlay::State::default(),
            pairs: pairs::State::default(),
            adding: Default::default(),
            beginning: (String::new(), false),
            growing: false,
            grouped: None,
            low: tab::LOW,
            dialog: None,
        }
    }
}

impl Page {
    /// Another font is in front, which may have the same groups and glyphs: what is chosen, asked or dragged was of the one
    /// before.
    pub(super) fn another_font(&mut self) {
        self.choose(None);
        // The group of the held glyph shows first.
        self.begun = false;
        (self.wanted, self.dragged, self.dialog) = (None, None, None);
        (self.naming, self.growing) = (false, false);
        (self.adding, self.beginning) = (Default::default(), Default::default());
        self.pairs = pairs::State::default();
    }

    /// The name of the group that shows; `None` for the glyphs without one.
    pub(super) fn shown(&self) -> Option<&str> {
        self.chosen.last().map(String::as_str)
    }

    /// The group that shows.
    pub(super) fn group<'b>(&self, all: &'b Both) -> Option<&'b Group> {
        let shown = self.shown()?;
        all.of(self.side).groups.iter().find(|group| group.name == shown)
    }

    fn choose(&mut self, group: Option<String>) {
        self.chosen = group.into_iter().collect();
        self.glyphs.clear();
        self.reveal = true;
        self.begun = true;
    }

    /// Chooses the group that `glyph` has on the side `side`, with the glyph selected.
    pub(super) fn want(&mut self, glyph: &str, side: Side) {
        self.side = side;
        self.find.clear();
        self.wanted = Some(Wanted { glyph: glyph.into(), selects: true, after: None });
    }

    /// Chooses the group of `glyph` once the change that was sent is in the font.
    fn want_after(&mut self, glyph: &Arc<str>, cx: &PlaceCx<'_>) {
        let after = Some((Arc::clone(&cx.view.doc.font), cx.now() + COMING));
        self.wanted = Some(Wanted { glyph: Arc::clone(glyph), selects: false, after });
    }

    /// The other side of the glyphs. The group is the one the same glyph has there.
    fn turn(&mut self, side: Side, all: &Both) {
        let glyph = self.glyphs.first().or_else(|| self.group(all).and_then(Group::lead)).cloned();
        let selected = self.glyphs.first().cloned();
        self.side = side;
        let there = all.of(side);
        let group = glyph.as_ref().and_then(|glyph| there.of(glyph)).or(if glyph.is_some() { None } else { Some(0) });
        self.choose(group.and_then(|nth| there.groups.get(nth)).map(|group| group.name.clone()));
        self.glyphs.extend(selected);
    }

    /// Brings what is chosen in line with the font. Call it first in every pass.
    pub(super) fn settle(&mut self, ui: &Ui, cx: &mut PlaceCx<'_>) -> Rc<Both> {
        let all = self.groups.all(cx);
        if let Some(wanted) = self.wanted.take() {
            let waits = wanted.after.as_ref().map(|(font, until)| (Arc::ptr_eq(font, &cx.view.doc.font), cx.now() < *until));
            match waits {
                Some((true, true)) => self.wanted = Some(wanted),
                Some((true, false)) => {}
                _ => {
                    let there = all.of(self.side);
                    let group = there.of(&wanted.glyph).and_then(|nth| there.groups.get(nth)).map(|group| group.name.clone());
                    self.choose(group);
                    if wanted.selects {
                        self.glyphs = vec![wanted.glyph];
                    }
                }
            }
        }
        let there = all.of(self.side);
        let had = !self.chosen.is_empty();
        self.chosen.retain(|name| there.groups.iter().any(|group| group.name == *name));
        if !self.begun || (had && self.chosen.is_empty()) {
            let held = there.of(&cx.glyph).filter(|_| !self.begun).unwrap_or(0);
            self.choose(there.groups.get(held).map(|group| group.name.clone()));
        }
        let shown = self.shown().map(str::to_string);
        let doc = &cx.view.doc;
        self.glyphs.retain(|glyph| {
            let group = there.of(glyph).and_then(|nth| there.groups.get(nth)).map(|group| group.name.as_str());
            group == shown.as_deref() && doc.font.glyph(glyph).is_some()
        });
        self.end_drag(ui, cx);
        all
    }

    /// The glyphs that show: those of the group, the one it goes by first and accented forms after their letter; or those
    /// without a group.
    pub(super) fn names(&mut self, all: &Both, view: &View) -> Rc<Vec<Arc<str>>> {
        let font = &view.doc.font;
        let Some(group) = self.group(all) else { return self.loose(all, view) };
        if let Some(kept) = self.kept.as_ref().filter(|kept| kept.group == group.name && kept.side == self.side && Arc::ptr_eq(&kept.font, font)) {
            return Rc::clone(&kept.names);
        }
        let names = Rc::new(by_letter(view, group));
        self.kept = Some(Kept { font: Arc::clone(font), side: self.side, group: group.name.clone(), names: Rc::clone(&names) });
        names
    }

    /// The glyphs without a group on the side, in the order of the font's list. Marks and spaces are left out: they have
    /// none.
    fn loose(&mut self, all: &Both, view: &View) -> Rc<Vec<Arc<str>>> {
        let font = &view.doc.font;
        if let Some((_, _, names)) = self.free.as_ref().filter(|(of, side, _)| *side == self.side && Arc::ptr_eq(of, font)) {
            return Rc::clone(names);
        }
        let there = all.of(self.side);
        let entries = view.doc.order.entries.iter().filter(|entry| !matches!(entry.kind, Kind::Mark | Kind::Blank | Kind::Other));
        let names = Rc::new(entries.filter(|entry| there.of(&entry.name).is_none()).map(|entry| Arc::clone(&entry.name)).collect::<Vec<_>>());
        self.free = Some((Arc::clone(font), self.side, Rc::clone(&names)));
        names
    }
}

/// The members of `group`, the one it goes by first and accented forms after their letter.
fn by_letter(view: &View, group: &Group) -> Vec<Arc<str>> {
    let doc = &view.doc;
    let place = |name: &str| doc.order.at.get(name).copied().unwrap_or(usize::MAX);
    let members: HashSet<&Arc<str>> = group.members.iter().collect();
    let letter = |name: &Arc<str>| base_of(doc, name).filter(|base| members.contains(base)).unwrap_or_else(|| Arc::clone(name));
    let first = group.lead().map(letter);
    let mut names = group.members.clone();
    names.sort_by_cached_key(|name| {
        let letter = letter(name);
        (Some(&letter) != first.as_ref(), place(&letter), letter != *name, place(name))
    });
    names
}

/// The glyph on the other side of the pair of `group` with the largest value, in the drawing nearest to the weight of
/// `view`.
fn partner(view: &View, side: Side, group: &str) -> Option<Arc<str>> {
    let (font, own) = (&view.doc.font, group_side(side));
    let master = view.weight()?.nearest()?;
    let mut most: Option<(f64, Stored)> = None;
    for direction in [Direction::Ltr, Direction::Rtl] {
        let first = facing(direction, Position::First) == own;
        for table in direction.table(&font.kerning).0.iter().filter(|table| table.master == master) {
            for row in &table.firsts {
                for (second, value) in &row.seconds {
                    let (this, other) = if first { (&row.first, second) } else { (second, &row.first) };
                    let this = Stored::from_stored(this);
                    if this.is_group() && this.name() == group && most.as_ref().is_none_or(|(most, _)| value.abs() > *most) {
                        most = Some((value.abs(), Stored::from_stored(other)));
                    }
                }
            }
        }
    }
    let (_, other) = most?;
    if other.is_group() {
        let across = group_side(side.other());
        return lead_of(&view.doc, across, other.name());
    }
    font.glyph(other.name()).map(|glyph| Arc::from(glyph.name.as_str()))
}

impl Kern {
    /// Whether the large view of the groups lies over the canvas.
    pub fn large(&self) -> bool {
        self.group.open
    }

    pub fn close_large(&mut self) {
        self.group.open = false;
        self.group.dragged = None;
        self.group.naming = false;
    }

    /// Escape over the large view: a drag ends, else the view closes. A dialog takes it for itself.
    pub fn leave_large(&mut self, cx: &PlaceCx<'_>) {
        if self.group.dialog.is_none() && self.group.dragged.take().is_none() && self.group.escaped != Some(cx.now()) {
            self.close_large();
        }
    }

    /// A key while the large view is open, which has them all. `true` when it had use for it.
    pub fn large_key(&mut self, press: Press, cx: &mut PlaceCx<'_>) -> bool {
        if self.group.dialog.is_some() {
            return true;
        }
        match press.key {
            Key::Escape => {
                self.leave_large(cx);
                true
            }
            Key::Delete | Key::Backspace if !(press.mods.command || press.mods.ctrl) => {
                if !press.repeat && self.group.shown().is_some() {
                    self.group.put_selected(&Pick::Out, cx);
                }
                true
            }
            _ => false,
        }
    }

    /// Selects every glyph that shows in the large view.
    pub fn select_group(&mut self, cx: &PlaceCx<'_>) {
        let all = self.group.groups.all(cx);
        self.group.glyphs = self.group.names(&all, &cx.view).to_vec();
    }

    /// Does what a control of the groups asked for.
    pub(super) fn act_on_group(&mut self, act: Act, ui: &Ui, canvas: &mut Canvas, cx: &mut PlaceCx<'_>) {
        self.finish(cx);
        let all = self.group.groups.all(cx);
        match act {
            // The large view lies over the canvas, and the keys go there.
            Act::Large => {
                cx.uses_middle(ui.ctx());
                self.group.open = true;
            }
            Act::Rename => {
                cx.uses_middle(ui.ctx());
                self.group.open = true;
                self.group.naming = true;
            }
            Act::Grid => {
                let title = self.group.shown().map_or_else(|| GroupWords::english().no_group.as_str().to_string(), str::to_string);
                let names = self.group.names(&all, &cx.view.clone());
                let names: Vec<&str> = names.iter().map(|name| &**name).collect();
                cx.go("glyphs", json!({ "show": { "title": title, "names": names } }));
            }
            Act::Line(beside) => self.line_of_group(beside, ui, canvas, cx),
            Act::OtherSide => {
                let Some(members) = self.group.group(&all).map(|group| group.members.clone()) else { return };
                self.group.side = self.group.side.other();
                self.group.put(&Going::alone(&members), &Pick::New, GroupWords::english().other_side.as_str(), cx);
            }
            Act::Join => join::ask(self, cx),
            Act::Delete => delete::ask(self, cx),
            Act::Shapes => shapes::ask(self, cx),
        }
    }

    /// Shows the dialog of the groups that is open. Call it in every pass.
    pub fn group_dialogs(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>) {
        let Some(open) = self.group.dialog.take() else { return };
        let words = Env::of(ui).words::<GroupWords>();
        self.group.dialog = match open {
            Open::Delete(deleting) => delete::show(ui, deleting, cx, &words).map(Open::Delete),
            Open::Join(joining) => join::show(ui, joining, cx, &words).map(Open::Join),
            Open::Shapes(shaping) => shapes::show(&mut self.group, ui, shaping, cx, &words).map(Open::Shapes),
            Open::Copy(copying) => from_font::show(ui, copying, cx, &words).map(Open::Copy),
        };
        if self.group.dialog.is_none() {
            ui.ctx().request_repaint();
        }
    }

    /// The engine answered what the dialog asked under `tag`, one of [`TAGS`].
    pub fn group_answer(&mut self, tag: &str, out: &Result<Value, String>, cx: &PlaceCx<'_>) {
        match &mut self.group.dialog {
            Some(Open::Delete(deleting)) if tag == delete::TAG => deleting.answered(out),
            Some(Open::Join(joining)) if tag == join::TAG => joining.answered(out, &cx.view),
            Some(Open::Shapes(shaping)) if tag == shapes::TAG => shaping.answered(out, &cx.view),
            _ => {}
        }
    }

    /// A new line with every member of the group that shows beside `beside`, else beside the glyph the group is kerned with
    /// most, else beside an H.
    fn line_of_group(&mut self, beside: Option<Arc<str>>, ui: &Ui, canvas: &mut Canvas, cx: &mut PlaceCx<'_>) {
        let view = cx.view.clone();
        let all = self.group.groups.all(cx);
        let Some(group) = self.group.group(&all) else { return };
        let side = self.group.side;
        let beside = beside.or_else(|| partner(&view, side, &group.name)).or_else(|| view.doc.letter('H').cloned());
        let Some(beside) = beside.or_else(|| group.lead().cloned()) else { return };
        let pair = |member: &Arc<str>| -> Pair {
            match side {
                Side::Left => (Arc::clone(&beside), Arc::clone(member)),
                Side::Right => (Arc::clone(member), Arc::clone(&beside)),
            }
        };
        let pairs: Vec<Pair> = by_letter(&view, group).iter().map(pair).collect();
        self.close_large();
        self.line_of_pairs(&view, &pairs, canvas, cx, &Env::of(ui).words::<KernToolWords>());
    }
}
