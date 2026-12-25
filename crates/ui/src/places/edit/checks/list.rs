//! What the panel Checks shows: a row for each kind of fault, the worst first, with Fix and Ignore under the pointer. The
//! selected one shows its glyphs, and a press on a glyph goes there.

use std::collections::HashSet;
use std::sync::Arc;

use craft::ui::runtime::env::{Env, WordSet as _};
use craft_ext::ui::runtime::shown::{is_recent, passes};
use egui::{Align2, Rect, Ui, UiBuilder, pos2, vec2};
use glyphcraft_model::Font;

use super::found::{About, Kind, Letter};
use super::plain::PlainWords;
use super::{Act, Answer, At, Checks, ChecksWords, Shows, dents, found, now, tint};
use crate::app::plain_text;
use crate::app::tongue::Tongue;
use crate::places::PlaceCx;
use crate::places::kit::controls::focus_ring;
use crate::places::kit::panel::{self, HeadIcon, RowTurn, Section, Segment, Strip, StripPick};
use crate::places::kit::{self, Icon, Way, lay, press_on, say};
use crate::places::release::work::Checked;
use crate::places::shared::cell::{self, Cell};
use crate::places::tokens::{Look, bold, font, part, size};
use crate::shell::font_audit::run::Severity;

/// Most kinks the row of theirs shows.
const DENTS: usize = 40;

/// What a list was made from.
#[derive(Clone, Debug, PartialEq)]
pub struct ListKey {
    pub whole: Option<At>,
    pub files: Option<At>,
    pub shows: Shows,
    /// Only this letter.
    pub here: Option<Arc<str>>,
    pub ignored: bool,
}

/// A kind of fault with the letters that show, and the numbers of those.
pub struct Row {
    pub kind: Arc<Kind>,
    /// Places in [`Kind::letters`].
    pub letters: Vec<usize>,
    pub count: usize,
    pub fixable: usize,
}

/// The kinds that show: errors, warnings, then notes, and what is ignored at the end.
#[derive(Default)]
pub struct List {
    pub rows: Vec<Row>,
}

impl Row {
    fn of(kind: &Arc<Kind>, key: &ListKey) -> Option<Row> {
        if kind.about == About::Font {
            let shows = kind.count > 0 || (key.ignored && kind.ignored > 0);
            let row = Row { kind: Arc::clone(kind), letters: Vec::new(), count: kind.count, fixable: kind.fixable };
            return (shows && key.here.is_none()).then_some(row);
        }
        // A letter with open faults stands once, although others of its faults are ignored.
        let open = |letter: &Letter| !letter.ignored;
        let named: HashSet<&Arc<str>> = if key.ignored { kind.letters.iter().filter(|l| open(l)).map(|l| &l.name).collect() } else { HashSet::new() };
        let mut row = Row { kind: Arc::clone(kind), letters: Vec::new(), count: 0, fixable: 0 };
        for (i, letter) in kind.letters.iter().enumerate() {
            if key.here.as_ref().is_some_and(|here| letter.name != *here && letter.second.as_ref() != Some(here)) {
                continue;
            }
            if open(letter) {
                row.letters.push(i);
                row.count += letter.count;
                row.fixable += letter.fixable;
            } else if key.ignored && letter.ignored && (kind.about == About::Pairs || !named.contains(&letter.name)) {
                row.letters.push(i);
            }
        }
        (!row.letters.is_empty()).then_some(row)
    }

    /// Everything it shows is ignored.
    fn ignored(&self) -> bool {
        self.count == 0
    }

    fn shown(&self) -> impl Iterator<Item = (usize, &Letter)> {
        self.letters.iter().filter_map(move |i| Some((*i, self.kind.letters.get(*i)?)))
    }
}

impl List {
    pub fn of<'a>(kinds: impl Iterator<Item = &'a Arc<Kind>>, key: &ListKey) -> List {
        let mut rows: Vec<Row> = kinds.filter_map(|kind| Row::of(kind, key)).collect();
        rows.sort_by(|a, b| {
            let worse = a.ignored().cmp(&b.ignored()).then(b.kind.worst.cmp(&a.kind.worst)).then(b.kind.grade.cmp(&a.kind.grade));
            worse.then(b.count.cmp(&a.count))
        });
        List { rows }
    }
}

/// The glyphs `rows` show, each once, in their order. The ignored ones and those the font lacks are left out.
fn glyphs<'r>(rows: impl IntoIterator<Item = &'r Row>, font: &Font) -> Vec<Arc<str>> {
    let mut named: HashSet<&Arc<str>> = HashSet::new();
    let letters = rows.into_iter().flat_map(Row::shown).filter(|(_, letter)| !letter.ignored);
    let names = letters.flat_map(|(_, letter)| std::iter::once(&letter.name).chain(&letter.second));
    names.filter(|name| font.glyph(name).is_some() && named.insert(*name)).map(Arc::clone).collect()
}

/// Why there is no answer.
fn failure(of: &Checked<At, Answer>) -> Option<&str> {
    of.failure().or_else(|| of.last().and_then(|answer| answer.as_ref().err()).map(String::as_str))
}

/// The sign of something as bad as this.
fn sign(worst: Severity) -> Icon {
    match worst {
        Severity::Fail => Icon::Fault,
        Severity::Warn => Icon::Warning,
        Severity::Info => Icon::Info,
    }
}

impl Checks {
    /// The panel. `files`: in Release, where the faults of the files that would be written are looked at without being asked
    /// for, and where it stands outside the dock.
    pub fn show(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>, files: bool) {
        let words = Env::of(ui).words::<ChecksWords>();
        let opens = !self.shown.is_some_and(|shown| is_recent(ui.ctx(), shown));
        // Whoever follows the dot at the icon finds what it stands for.
        if !std::mem::take(&mut self.led) && opens && !files && self.troubles(cx) > 0 {
            self.shows = Shows::Glyph;
        }
        self.shown = Some(passes(ui.ctx()));
        self.words = Some(Arc::clone(&words));
        self.plain = Some(Env::of(ui).words::<PlainWords>());
        self.read_profiles(cx);
        if files {
            let rows = self.menu(&words);
            let id = ui.scope_id().with("checks.tabs");
            let (_, picked) = panel::tabs(ui, id, &[words.title.as_str()], 0, (words.menu.as_str(), &rows));
            if let Some(picked) = picked {
                self.picked(picked, cx);
            }
        }
        if self.shows == Shows::Files && self.asked.is_none() {
            self.asked = Some(now(cx));
        }
        self.keep(ui.ctx(), cx, files);
        let (key, list) = self.list(cx);
        self.attempt_alone(ui.ctx(), cx, &key, &list);
        let progress = cx.repairs().progress(cx.view.doc.id).or_else(|| self.whole.progress()).or_else(|| self.files.progress());
        let progress = progress.map(|progress| format!("{:.0} %", progress.part() * 100.0));
        let ready = self.tried(cx).is_some_and(|(_, ready)| ready);
        // The glyphs of the selected kind, else of all.
        let selected = list.rows.iter().find(|row| self.selected.as_ref() == Some(&row.kind.key()) && !row.letters.is_empty());
        let any = |row: &Row| row.shown().any(|(_, letter)| !letter.ignored);
        let grid = selected.map_or_else(|| list.rows.iter().any(any), any);

        let mut acts: Vec<Act> = Vec::new();
        let this = &*self;
        let ((), pressed) = panel::body_and_foot(
            ui,
            "checks",
            |ui| this.body(ui, cx, &words, &list, &mut acts),
            |ui| {
                let left = vec![HeadIcon::new("again", Icon::Refresh, words.again.as_str())];
                let right = vec![
                    HeadIcon::new("grid", Icon::Grid, words.in_grid.as_str()).off(!grid),
                    HeadIcon::new("all", Icon::Fix, words.fix_all.as_str()).off(!ready),
                ];
                let middle = ui.max_rect().center();
                if let Some(part_done) = &progress {
                    say(ui, middle, Align2::CENTER_CENTER, part_done, font(part::OVER_LIST), Look::of(ui).quiet);
                }
                panel::foot(ui, left, right)
            },
        );
        match pressed {
            Some("again") => {
                self.again(cx);
                ui.ctx().request_repaint();
            }
            Some("grid") => {
                let title = selected.map_or_else(|| ChecksWords::english().title.as_str().to_string(), |row| Self::english(&row.kind));
                let names = selected.map_or_else(|| glyphs(&list.rows, &cx.view.doc.font), |row| glyphs([row], &cx.view.doc.font));
                acts.push(Act::Grid(title, names));
            }
            Some("all") => {
                let tried = self.tried(cx).filter(|(_, ready)| *ready).map(|(tried, _)| tried.clone());
                acts.extend(tried.map(Act::FixAll));
            }
            _ => {}
        }
        for act in acts {
            self.act(act, cx);
        }
    }

    /// Whether what the list is about was looked at as it is now.
    fn settled(&self, cx: &PlaceCx<'_>) -> bool {
        if self.shows == Shows::Files { self.files.fresh(&now(cx)) } else { self.looked(cx) }
    }

    /// What the list is about, and the list.
    fn body(&self, ui: &mut Ui, cx: &PlaceCx<'_>, words: &ChecksWords, list: &List, acts: &mut Vec<Act>) {
        let look = Look::of(ui);
        if let Some(why) = failure(if self.shows == Shows::Files { &self.files } else { &self.whole }) {
            panel::banner(ui, Icon::Fault, &plain_text::refusal(&Tongue::of(ui), why, None), Vec::new());
        }
        ui.add_space(part::M);
        Section::bare(ui, "checks.list", |ui| {
            let rect = panel::one(ui);
            let choices = [
                Segment::words(Shows::Font, words.font.as_str()),
                Segment::words(Shows::Glyph, words.letter.as_str()),
                Segment::words(Shows::Files, words.files.as_str()),
            ];
            acts.extend(panel::segments(ui, rect, Some(self.shows), &choices).map(Act::Show));
            panel::list(ui, |ui| {
                let unmade = !self.here() && !self.unmade(cx).is_empty();
                if unmade {
                    let paint = |ui: &Ui, rect: Rect| {
                        kit::mark(ui, rect.left_center(), Icon::Fault, "", look.bad);
                    };
                    let (_, turn) = panel::Row::new("checks.unmade", words.unmade.as_str()).paint(size::icon(), &paint).show(ui);
                    acts.extend(turn.map(|_| Act::Stops));
                }
                for row in &list.rows {
                    self.row(ui, cx, words, row, acts);
                }
                let empty = self.empty(cx);
                if self.shows == Shows::Font && !empty.is_empty() {
                    let (count, title) = (Tongue::of(ui).count(empty.len()), words.empty.as_str());
                    let paint = |ui: &Ui, rect: Rect| {
                        kit::mark(ui, rect.left_center(), sign(Severity::Info), "", tint(look, Severity::Info));
                    };
                    let (_, turn) = panel::Row::new("checks.empty", title).paint(size::icon(), &paint).quiet(&count).show(ui);
                    acts.extend(turn.map(|_| Act::Grid(ChecksWords::english().empty.as_str().to_string(), empty.to_vec())));
                }
                let waits = !self.here() && !self.settled(cx) && self.agreed != Some(now(cx)) && found::large(&cx.view.doc.font);
                if waits {
                    panel::empty(ui, words.not_checked.as_str());
                } else if list.rows.is_empty() && !unmade && self.settled(cx) {
                    panel::empty(ui, words.none.as_str());
                }
            });
        });
    }

    /// The row of a kind, and its glyphs while it is selected.
    fn row(&self, ui: &mut Ui, cx: &PlaceCx<'_>, words: &ChecksWords, row: &Row, acts: &mut Vec<Act>) {
        let kind = &row.kind;
        let key = kind.key();
        let selected = self.selected.as_ref() == Some(&key) && !row.letters.is_empty();
        // In a list about one letter the buttons are about that letter alone. An entry of the ignored names no pair.
        let (one, pairs) = (self.here(), kind.about == About::Pairs);
        let letter = if one && !pairs { row.letters.first().copied() } else { None };
        let mut icons = Vec::new();
        if self.fixable(row) > 0 {
            icons.push(HeadIcon::new("fix", Icon::Fix, words.fix.as_str()));
        }
        if !row.ignored() {
            // The engine keeps no ignore list for a check of the window.
            let own = kind.check == super::unattached::CHECK;
            icons.push(HeadIcon::new("ignore", Icon::Close, words.ignore.as_str()).off(one && pairs || own));
        }
        if self.ignored && kind.ignored > 0 {
            icons.push(HeadIcon::new("unignore", Icon::Reset, words.unignore.as_str()).off(one && pairs));
        }
        let (icon, colour) = (sign(kind.worst), tint(Look::of(ui), kind.worst));
        let paint = |ui: &Ui, rect: Rect| {
            kit::mark(ui, rect.left_center(), icon, "", colour);
        };
        let count = if row.count > 0 { Tongue::of(ui).count(row.count) } else { String::new() };
        let t = Tongue::of(ui);
        let label = self.label(kind, &t);
        let line = panel::Row::new(("fault", &key), &label).paint(size::icon(), &paint).quiet(&count).icons(icons);
        let line = line.on(selected).off(self.pending(row));
        let (response, turn) = if row.ignored() {
            ui.push_id(("checks.ignored", &key), |ui| {
                ui.multiply_opacity(part::HIDDEN);
                line.show(ui)
            })
            .inner
        } else {
            line.show(ui)
        };
        if let Some(why) = self.unfixed(row, words) {
            response.on_hover_text(why);
        }
        if selected && row.shown().any(|(_, letter)| !letter.dents.is_empty()) {
            self.dents(ui, cx, words, row, acts);
        } else if selected {
            self.strip(ui, cx, row, acts);
        }
        let of = || Arc::clone(kind);
        acts.extend(turn.and_then(|turn| match turn {
            RowTurn::Icon("fix") => Some(Act::Fix(of(), (kind.about == About::Letters).then(|| row.letters.clone()))),
            RowTurn::Icon("ignore") => Some(Act::Ignore(of(), letter)),
            RowTurn::Icon("unignore") => Some(Act::Unignore(of(), letter)),
            RowTurn::Press(_) | RowTurn::Open if kind.about == About::Font => Some(Act::Go(of(), None)),
            RowTurn::Press(_) | RowTurn::Open => Some(Act::Select(key)),
            _ => None,
        }));
    }

    /// Whether what one pressed for in `row` is under way.
    fn pending(&self, row: &Row) -> bool {
        // One letter stands for all: those a button names go together, and a list can have thousands.
        let open = |fixable: bool| row.shown().map(|(_, letter)| letter).find(|letter| !letter.ignored && (!fixable || letter.fixable > 0));
        self.waits(&row.kind, None) || [open(false), open(true)].into_iter().flatten().any(|letter| self.waits(&row.kind, Some(&letter.name)))
    }

    /// The kinks of the selected row, under its name: a line for each, with its glyph and the two drawings it is between.
    fn dents(&self, ui: &mut Ui, cx: &PlaceCx<'_>, words: &ChecksWords, row: &Row, acts: &mut Vec<Act>) {
        let (doc, ink) = (&cx.view.doc, cx.ink);
        let all = || row.shown().flat_map(|(i, letter)| letter.dents.iter().enumerate().map(move |(nth, dent)| (i, nth, letter, dent)));
        // The picture stands under the name of the row.
        let indent = size::icon() + part::S;
        for (i, nth, letter, dent) in all().take(DENTS) {
            let glyph = doc.font.glyph(&letter.name).map(|glyph| &**glyph);
            let [one, other] = dent.between.each_ref().map(|id| dents::called(doc, glyph, id));
            let between = format!("{one} – {other}");
            let paint = |ui: &Ui, room: Rect| {
                let inner = Way::of(room).rect(room.with_min_x(room.left() + indent));
                let (look, room) = (Look::of(ui), inner.shrink2(vec2(0.0, part::XS)));
                cell::fitted(ui.painter(), look, &cx.view, ink, &letter.name, (room, room.height() / cx.view.em() as f32), look.ink);
            };
            let line = panel::Row::new(("checks.dent", i, nth), &letter.name).paint(indent + part::PICTURE, &paint).quiet(&between);
            let (response, turn) = line.show(ui);
            response.on_hover_text(words.kink.fill(&[("one", one.as_str()), ("other", other.as_str())]));
            acts.extend(turn.map(|_| Act::Dent(Arc::clone(&row.kind), i, nth)));
        }
        let more = all().count().saturating_sub(DENTS);
        if more > 0 {
            let (_, turn) = panel::Row::new("checks.dents.more", &format!("+{more}")).paint(indent, &|_, _| ()).show(ui);
            acts.extend(turn.map(|_| Act::Grid(Self::english(&row.kind), glyphs([row], &doc.font))));
        }
    }

    /// The glyphs or the pairs of the selected row, under its name.
    fn strip(&self, ui: &mut Ui, cx: &PlaceCx<'_>, row: &Row, acts: &mut Vec<Act>) {
        let room = ui.available_rect_before_wrap();
        let corner = pos2(room.left() + size::icon() + part::S, room.top() + part::XS);
        let under = Way::of(room).rect(Rect::from_min_max(corner, room.max));
        let mut child = ui.new_child(UiBuilder::new().max_rect(under).id_salt(("checks.strip", row.kind.key())));
        let more = || Act::Grid(Self::english(&row.kind), glyphs([row], &cx.view.doc.font));
        if row.kind.about == About::Pairs {
            acts.extend(pairs(&mut child, cx, row).map(|pick| pick.map_or_else(more, |i| Act::Go(Arc::clone(&row.kind), Some(i)))));
        } else {
            let names: Vec<Arc<str>> = row.shown().map(|(_, letter)| Arc::clone(&letter.name)).collect();
            let pick = Strip::new("checks.glyphs", &names).on(Some(&cx.glyph)).show(&mut child, &cx.view, cx.ink);
            acts.extend(pick.and_then(|pick| match pick {
                StripPick::Glyph(name) => {
                    let (i, _) = row.shown().find(|(_, letter)| letter.name == name)?;
                    Some(Act::Go(Arc::clone(&row.kind), Some(i)))
                }
                StripPick::More => Some(more()),
            }));
        }
        let used = child.min_rect().bottom() - room.top();
        ui.allocate_space(vec2(room.width(), used + part::M));
    }
}

/// The pairs of a row beside each other, as [`Strip`] shows glyphs: each as its two letters, or by its names when one of them
/// is a group. Gives the place in [`Kind::letters`] of the one that was pressed, and `None` in it for the number of the others.
fn pairs(ui: &mut Ui, cx: &PlaceCx<'_>, row: &Row) -> Option<Option<usize>> {
    let (look, view) = (Look::of(ui), &cx.view);
    let scale = part::STRIP_GLYPH / view.em() as f32;
    let high = part::strip();
    let area = ui.available_rect_before_wrap().expand2(vec2(part::XS, 0.0));
    let way = Way::of(area);
    let face = font(part::OVER_LIST);
    let number = |left: usize| format!("+{left}");
    let number_wide =
        |left: usize| (lay(ui.painter(), &number(left), bold(part::OVER_LIST), look.quiet).size().x.ceil() + 2.0 * part::XS).max(part::STRIP_LEAST);
    let kept = number_wide(row.letters.len());
    // The place in the list, the two names, their widths as cells, the title and the room.
    type Stand<'a> = (usize, [&'a Arc<str>; 2], Option<[f32; 2]>, String, Rect);
    let mut stand: Vec<Stand<'_>> = Vec::new();
    let mut left = area.left();
    for (nth, (i, letter)) in row.shown().enumerate() {
        let Some(second) = &letter.second else { continue };
        let names = [&letter.name, second];
        let title = format!("{} {second}", letter.name);
        let drawn = names.iter().all(|name| view.doc.font.glyph(name).is_some());
        let wides = drawn.then(|| names.map(|name| cell::width(ui.painter(), look, view, name, part::STRIP_GLYPH, scale)));
        let wide = wides.map_or_else(|| lay(ui.painter(), &title, face.clone(), look.ink).size().x, |wides| wides.iter().sum());
        let wide = (wide + 2.0 * part::XS).ceil().max(part::STRIP_LEAST).min(area.width());
        let after = if nth + 1 == row.letters.len() { 0.0 } else { kept };
        if !stand.is_empty() && left + wide + after > area.right() {
            break;
        }
        stand.push((i, names, wides, title, way.rect(Rect::from_min_size(pos2(left, area.top()), vec2(wide, high)))));
        left += wide;
    }
    let rest = row.letters.len().saturating_sub(stand.len());
    let more = way.rect(Rect::from_min_size(pos2(left, area.top()), vec2(number_wide(rest), high)));
    ui.allocate_space(vec2(ui.available_width(), high));

    let mut pick = None;
    for (i, names, wides, title, rect) in stand {
        let response = press_on(ui, rect, ui.scope_id().with(("checks.pair", i)), &title, true, false);
        if response.hovered() {
            ui.painter().rect_filled(rect, look.radius_chip, look.hover);
        }
        focus_ring(ui, &response, rect, look);
        if let Some(wides) = wides {
            // The first letter of a pair is the left one in every language.
            let mut x = rect.left() + part::XS;
            for (name, wide) in names.into_iter().zip(wides) {
                let room = Rect::from_min_size(pos2(x, rect.top()), vec2(wide, high));
                let base = rect.center().y + part::STRIP_GLYPH * 0.35;
                cell::letter(ui.painter(), look, view, cx.ink, name, Cell { room, base, scale }, look.ink);
                x += wide;
            }
        } else {
            say(ui, rect.center(), Align2::CENTER_CENTER, &title, face.clone(), look.ink);
        }
        if response.on_hover_text(title).clicked() {
            pick = Some(Some(i));
        }
    }
    if rest > 0 {
        let response = press_on(ui, more, ui.scope_id().with("checks.pairs.more"), &number(rest), true, false);
        if response.hovered() {
            ui.painter().rect_filled(more, look.radius_chip, look.hover);
        }
        focus_ring(ui, &response, more, look);
        say(ui, more.center(), Align2::CENTER_CENTER, &number(rest), bold(part::OVER_LIST), look.quiet);
        if response.clicked() {
            pick = Some(None);
        }
    }
    pick
}
