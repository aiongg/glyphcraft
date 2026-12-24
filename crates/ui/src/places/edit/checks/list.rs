//! What the panel Checks shows: the head with what the font is for, then the faults by the place that repairs them, each
//! with its letters as pictures. A press on a letter goes there; a right click has the rest.

use std::collections::HashSet;
use std::sync::Arc;

use craft::ui::contract::{Entry, Trigger};
use craft::ui::menu::Menu;
use craft::ui::runtime::commands::CommandRef;
use craft::ui::runtime::env::Env;
use craft_ext::ui::runtime::shown::passes;
use egui::{Align, Align2, Layout, Rect, Response, ScrollArea, Ui, UiBuilder, Vec2, pos2, vec2};
use serde_json::json;

use super::found::{About, Grade, Kind, Letter, Profiles, Repair};
use super::plain::PlainWords;
use super::{Act, Answer, At, Checks, ChecksWords, blending, found, now, tint};
use crate::places::kit::text::lay_in;
use crate::places::kit::{self, Chip, Icon, lay, press_on, say};
use crate::places::release::parts::{beside, note};
use crate::places::release::work::Checked;
use crate::places::shared::cell::{self, Cell};
use crate::places::shared::ink::Ink;
use crate::places::shared::store::View;
use crate::places::tokens::{Look, bold, font, gap, size};
use crate::places::{PlaceCx, inset};
use crate::shell::dock::PanelId;
use crate::shell::font_audit::run::Severity;

/// The size of the letters of a fault, in points per em.
const LETTER: f32 = 28.0;
/// Letters a kind shows, and once somebody opened it; Glyphs shows them all.
const FEW: usize = 12;
const MANY: usize = 400;
/// Most characters of a message in a tooltip.
const MESSAGE: usize = 300;

/// What a list was made from.
#[derive(Clone, Debug, PartialEq)]
pub struct ListKey {
    pub whole: Option<At>,
    pub files: Option<At>,
    /// Only this letter.
    pub here: Option<Arc<str>>,
    pub ignored: bool,
    /// Faults always show. Of the details those this bad; [`Severity::Fail`]: none.
    pub least: Severity,
}

impl ListKey {
    fn wants(&self, kind: &Kind, worst: Severity) -> bool {
        kind.fault() || (self.least != Severity::Fail && worst >= self.least)
    }
}

/// A kind of fault with the letters that show, and the numbers of those.
pub struct Row {
    pub kind: Arc<Kind>,
    /// Places in [`Kind::letters`].
    pub letters: Vec<usize>,
    pub count: usize,
    pub fixable: usize,
}

/// The kinds that show: the faults by the place that repairs them, what stops the files first, then the details.
#[derive(Default)]
pub struct List {
    pub groups: Vec<(Repair, Vec<Row>)>,
    pub details: Vec<Row>,
}

impl Row {
    fn of(kind: &Arc<Kind>, key: &ListKey) -> Option<Row> {
        if kind.about == About::Font {
            let shows = (kind.count > 0 && key.wants(kind, kind.worst)) || (key.ignored && kind.ignored > 0);
            let row = Row { kind: Arc::clone(kind), letters: Vec::new(), count: kind.count, fixable: kind.fixable };
            return (shows && key.here.is_none()).then_some(row);
        }
        // A letter with open faults stands once, although others of its faults are ignored.
        let open = |letter: &Letter| !letter.ignored && key.wants(kind, letter.worst);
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
}

impl List {
    pub fn of<'a>(kinds: impl Iterator<Item = &'a Arc<Kind>>, key: &ListKey) -> List {
        let mut rows: Vec<Row> = kinds.filter_map(|kind| Row::of(kind, key)).collect();
        // Those of the files come after those of the font; the worst stand first among both.
        rows.sort_by(|a, b| {
            let worse = a.ignored().cmp(&b.ignored()).then(b.kind.grade.cmp(&a.kind.grade)).then(b.kind.worst.cmp(&a.kind.worst));
            worse.then(b.count.cmp(&a.count))
        });
        let (rows, details): (Vec<Row>, Vec<Row>) = rows.into_iter().partition(|row| row.kind.fault());
        let mut groups: Vec<(Repair, Vec<Row>)> = Repair::ALL.into_iter().map(|repair| (repair, Vec::new())).collect();
        for row in rows {
            if let Some((_, group)) = groups.iter_mut().find(|(repair, _)| *repair == row.kind.repair) {
                group.push(row);
            }
        }
        groups.retain(|(_, rows)| !rows.is_empty());
        // A stable sort: places with equally bad faults keep their order.
        groups.sort_by_key(|(_, rows)| std::cmp::Reverse(rows.iter().filter(|row| !row.ignored()).map(|row| row.kind.grade).max()));
        List { groups, details }
    }

    /// The faults, without the details.
    pub fn rows(&self) -> impl Iterator<Item = &Row> {
        self.groups.iter().flat_map(|(_, rows)| rows)
    }
}

/// What the menu of the head does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum More {
    Ignored,
    Least(Severity),
    Files,
    Profile,
    Report,
}

/// What a right click offers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Pick {
    Go,
    Fix,
    FixAll,
    Ignore,
    IgnoreAll,
    Unignore,
    UnignoreAll,
    Letters,
}

fn place_name(words: &ChecksWords, repair: Repair) -> &str {
    match repair {
        Repair::Drawing => words.drawing.as_str(),
        Repair::Spacing => words.spacing.as_str(),
        Repair::Kerning => words.kerning.as_str(),
        Repair::Marks => words.marks.as_str(),
        Repair::Features => words.features.as_str(),
        Repair::Weights => words.weights.as_str(),
        Repair::Letters => words.letters.as_str(),
        Repair::Files => words.files.as_str(),
    }
}

fn profile_name(words: &ChecksWords, id: &str, label: Option<&String>) -> String {
    let own = match id {
        "outlines" => words.outlines.as_str(),
        "opentype" => words.opentype.as_str(),
        "universal" => words.universal.as_str(),
        "strict" => words.strict.as_str(),
        "legibility" => words.legibility.as_str(),
        other => other,
    };
    label.map_or(own, String::as_str).to_string()
}

/// Why there is no answer.
fn failure(of: &Checked<At, Answer>) -> Option<&str> {
    of.failure().or_else(|| of.last().and_then(|answer| answer.as_ref().err()).map(String::as_str))
}

impl Checks {
    /// Whether the audit report shows where the list was ([`Checks::report`]).
    pub fn reports(&self) -> bool {
        self.report
    }

    /// Shows the list again in place of the audit report.
    pub fn close_report(&mut self) {
        self.report = false;
    }

    /// The audit report in the room of the list, with a way back.
    pub fn report(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>) {
        let words = Env::of(ui).words::<ChecksWords>();
        self.keep(ui.ctx(), cx, true);
        ui.add_space(gap::S);
        inset(ui, gap::S, |ui| {
            if kit::button(ui, words.back.as_str(), false, true).clicked() {
                self.report = false;
            }
        });
        ui.add_space(gap::S);
        cx.old_panel(ui, PanelId::FontAudit);
    }

    /// The list. `files`: in Release, with the faults of the files that would be written.
    pub fn show(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>, files: bool) {
        let words = Env::of(ui).words::<ChecksWords>();
        self.shown = Some(passes(ui.ctx()));
        self.words = Some(Arc::clone(&words));
        self.plain = Some(Env::of(ui).words::<PlainWords>());
        self.keep(ui.ctx(), cx, files);
        let (key, list) = self.list(cx);
        self.attempt_alone(ui.ctx(), cx, &key, &list);
        let laid = (ui.available_width(), key);
        if self.laid.as_ref() != Some(&laid) {
            self.heights.clear();
            self.laid = Some(laid);
        }
        let mut acts: Vec<Act> = Vec::new();
        self.head(ui, cx, &words, &list, files, &mut acts);
        ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            ui.spacing_mut().item_spacing = Vec2::ZERO;
            for (repair, rows) in &list.groups {
                let count = rows.iter().map(|row| row.count).sum();
                cx.section(ui, repair.id(), place_name(&words, *repair), Some(count), false, |ui, cx| {
                    for row in rows {
                        self.row(ui, cx, &words, row, &mut acts);
                    }
                });
            }
            let empty = self.empty(cx).len();
            if empty > 0 && !self.here {
                let text = if empty == 1 { words.empty_one.as_str().to_string() } else { words.empty.fill(&[("n", empty.to_string().as_str())]) };
                inset(ui, gap::L, |ui| {
                    ui.add_space(gap::M);
                    if quiet(ui, &text).clicked() {
                        acts.push(Act::Empty(text));
                    }
                });
            }
            if !list.details.is_empty() {
                let count = list.details.iter().map(|row| row.count).sum();
                cx.folded_count(ui, "checks.details", words.details.as_str(), Some(count), |ui, cx| {
                    for row in &list.details {
                        self.row(ui, cx, &words, row, &mut acts);
                    }
                });
            }
            ui.add_space(gap::L);
        });
        for act in acts {
            self.act(act, cx);
        }
    }

    /// What the font is for, the menu, whether the list is about the font or the held letter, and the button that repairs
    /// what can be repaired without a look.
    fn head(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>, words: &ChecksWords, list: &List, files: bool, acts: &mut Vec<Act>) {
        let look = Look::of(ui);
        let Profiles { all: profiles, chosen: profile } = self.profiles(cx);
        inset(ui, gap::S, |ui| {
            ui.add_space(gap::S);
            beside(ui, "checks.for", |ui| {
                let wide = (ui.available_width() - size::icon_button() - gap::S).max(size::icon_button());
                let entries: Vec<Entry<String>> =
                    profiles.iter().map(|(id, label)| Entry::new(id.clone(), profile_name(words, id, label.as_ref()))).collect();
                if let Some(picked) = kit::pick(ui, words.profile.as_str(), &profile, &entries, wide).filter(|picked| *picked != profile) {
                    cx.run("audit.profile.setDefault", json!({ "profile": picked }));
                }
                self.menu(ui, cx, words, files, acts);
            });
            beside(ui, "checks.where", |ui| {
                let held = cx.view.doc.show(&cx.focus.glyph);
                let choices = [(false, words.font.as_str(), ""), (true, words.letter.as_str(), held.as_str())];
                if let Some(here) = kit::segments(ui, self.here, &choices) {
                    self.here = here;
                }
                let progress = cx.repairs().progress(cx.view.doc.id).or_else(|| self.whole.progress()).or_else(|| self.files.progress());
                if let Some(progress) = progress {
                    let part = format!("{:.0} %", progress.part() * 100.0);
                    let at = ui.max_rect();
                    say(ui, pos2(at.right() - gap::XS, at.center().y), Align2::RIGHT_CENTER, &part, font(size::SMALL), look.quiet);
                }
            });
            let at = now(cx);
            if !self.here && self.agreed != Some(at) && !self.whole.fresh(&at) && found::large(&cx.view.doc.font) {
                ui.add_space(gap::S);
                note(ui, words.large.as_str());
                ui.add_space(gap::S);
                if kit::button(ui, words.check_now.as_str(), true, true).clicked() {
                    self.agreed = Some(at);
                    ui.ctx().request_repaint();
                }
            }
            // Pale and without a number while the font has changed since: it may be another one soon.
            if let Some((tried, ready)) = self.tried(cx) {
                ui.add_space(gap::S);
                let name = if ready { format!("{} {}", words.fix_all.as_str(), tried.fewer) } else { words.fix_all.as_str().to_string() };
                if kit::button(ui, &name, true, ready).clicked() {
                    acts.push(Act::FixAll(tried.clone()));
                }
            }
            let unmade = !self.unmade(cx).is_empty();
            if unmade || (files && list.rows().any(|row| row.kind.grade == Grade::Stop && row.count > 0)) {
                let name = if unmade { words.unmade.as_str() } else { words.stops.as_str() };
                let row = kit::row(ui, Some(Icon::Warning), name, "", false);
                let why: Vec<String> = self.unmade(cx).iter().map(|why| why.chars().take(MESSAGE).collect()).collect();
                if row.on_hover_text(why.join("\n")).clicked() {
                    acts.push(Act::Files);
                }
            }
            if let Some(why) = failure(&self.whole).or_else(|| failure(&self.files)) {
                let line = ui.allocate_space(vec2(ui.available_width(), size::line(20.0))).1;
                let galley = lay_in(ui.painter(), why, font(size::SMALL), look.bad, line.width());
                ui.painter().galley(line.left_top(), galley, look.bad);
            } else if list.groups.is_empty() && self.looked(cx) && self.asked.is_none_or(|asked| self.files.fresh(&asked)) && !unmade {
                ui.add_space(gap::S);
                kit::sign(ui, Icon::Check, words.none.as_str(), words.none.as_str(), look.good);
            }
        });
    }

    fn menu(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>, words: &ChecksWords, files: bool, acts: &mut Vec<Act>) {
        let response = kit::icon_button(ui, Icon::Dots, words.more.as_str(), "", None, true);
        let entry = |act: More, text: &str| Entry::new(act, text.to_string());
        let least = |least: Severity, text: &str| entry(More::Least(least), text).checked(self.least == least);
        let choices = [
            entry(More::Ignored, words.show_ignored.as_str()).checked(self.ignored),
            Entry::separator(),
            least(Severity::Info, words.everything.as_str()),
            least(Severity::Warn, words.warnings.as_str()),
            least(Severity::Fail, words.faults_only.as_str()),
            Entry::separator(),
            entry(More::Files, words.check_files.as_str()),
            entry(More::Profile, words.edit_profile.as_str()),
            entry(More::Report, words.report.as_str()),
        ];
        match kit::picked(Menu::new(words.more.as_str().to_string()).opened_by(&response, Trigger::Click).pick(ui, &choices).picked, ui) {
            Some(More::Ignored) => self.ignored = !self.ignored,
            Some(More::Least(least)) => self.least = least,
            Some(More::Files) => (self.asked, self.agreed) = (Some(now(cx)), Some(now(cx))),
            Some(More::Profile) => cx.fire(CommandRef::new("audit.editProfile")),
            // Its window belongs to Edit; in Release it takes the room of the list.
            Some(More::Report) if files => acts.push(Act::Report),
            Some(More::Report) => cx.run("window.togglePanel", json!({ "panel": "edit.audit" })),
            None => {}
        }
    }

    /// A kind of fault. One out of sight takes the room it had.
    fn row(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>, words: &ChecksWords, row: &Row, acts: &mut Vec<Act>) {
        let key = row.kind.key();
        let (top, clip) = (ui.cursor().top(), ui.clip_rect());
        if let Some(high) = self.heights.get(&key)
            && (top + high < clip.top() || top > clip.bottom())
        {
            ui.allocate_space(vec2(ui.available_width(), *high));
            return;
        }
        ui.push_id(("fault", &key), |ui| {
            self.kind(ui, words, row, acts);
            if let Some(why) = self.left_out(row, words, cx) {
                let look = Look::of(ui);
                let left = size::icon() + gap::S;
                let wide = ui.available_width();
                let galley = ui.painter().layout(why.to_string(), font(size::SMALL), look.quiet, wide - left);
                let rect = ui.allocate_space(vec2(wide, galley.size().y + gap::XS)).1;
                ui.painter().galley(rect.min + vec2(left, 0.0), galley, look.quiet);
            }
            if !row.letters.is_empty() {
                self.letters(ui, cx, words, row, acts);
            }
        });
        self.heights.insert(key, ui.cursor().top() - top);
    }

    /// The line of a kind: how bad it is, what it is called, how many there are, and the button that repairs them.
    fn kind(&self, ui: &mut Ui, words: &ChecksWords, row: &Row, acts: &mut Vec<Act>) {
        let look = Look::of(ui);
        let kind = &row.kind;
        let label = self.label(kind);
        let ready = !self.waits(kind, None);
        let rect = ui.allocate_space(vec2(ui.available_width(), size::row(28.0))).1;
        let open = self.open.contains(&kind.key());
        let name = if row.count == 0 { label.to_string() } else { format!("{label}: {}", row.count) };
        let response = press_on(ui, rect, ui.scope_id().with("kind"), &name, true, open);
        if response.hovered() {
            ui.painter().rect_filled(rect, look.radius, look.hover);
        }
        kit::controls::focus_ring(ui, &response, rect, look);
        let mut right = rect.right() - gap::XS;
        let fixable = self.fixable(row);
        if fixable > 0 {
            let text = if blending::UNMATCHED.contains(&kind.check.as_str()) { blending::name(ui, fixable) } else { words.fix.as_str().to_string() };
            let wide = lay(ui.painter(), &text, bold(size::SMALL), look.hold).size().x + 2.0 * gap::S;
            let at = Rect::from_min_max(pos2(right - wide, rect.top() + 2.0), pos2(right, rect.bottom() - 2.0));
            let fix = kit::press(ui, at, ui.scope_id().with("fix"), &format!("{text}, {label}"), ready);
            if ready && fix.hovered() {
                ui.painter().rect_filled(at, look.radius, look.soft);
            }
            kit::controls::focus_ring(ui, &fix, at, look);
            say(ui, at.center(), Align2::CENTER_CENTER, &text, bold(size::SMALL), if ready { look.hold } else { look.pale });
            if fix.clicked() {
                acts.push(self.fix(row));
            }
            right = at.left() - gap::XS;
        }
        if row.count > 0 {
            let at = say(ui, pos2(right, rect.center().y), Align2::RIGHT_CENTER, &row.count.to_string(), font(size::SMALL), look.quiet);
            right = at.left() - gap::S;
        }
        let colour = if row.ignored() { look.pale } else { tint(look, kind.worst) };
        let sign = kit::mark(ui, pos2(rect.left(), rect.center().y), Icon::Warning, "", colour);
        let left = sign.right() + gap::S;
        let text = if row.ignored() || !ready { look.pale } else { look.text };
        kit::text::lay_line(ui, pos2(left, rect.center().y), label, font(size::TEXT), text, right - left);
        let mut choices = Vec::new();
        if fixable > 0 && ready {
            choices.push(Entry::new(Pick::FixAll, words.fix.as_str().to_string()));
        }
        if row.count > 0 {
            choices.push(Entry::new(Pick::IgnoreAll, words.ignore_all.as_str().to_string()));
        }
        if kind.ignored > 0 {
            choices.push(Entry::new(Pick::UnignoreAll, words.unignore_all.as_str().to_string()));
        }
        if kind.about == About::Letters {
            choices.push(Entry::new(Pick::Letters, words.show_letters.as_str().to_string()));
        } else {
            choices.push(Entry::new(Pick::Go, words.go.as_str().to_string()));
        }
        let picked = Menu::context(label.to_string(), &response).pick(ui, &choices).picked;
        self.picked(picked, row, None, acts);
        // The engine's words, with the names of tables, come after what one sees and does.
        let mut tip = self.plain.as_ref().and_then(|plain| plain.of(kind)).map(|[_, what]| format!("{what}\n")).unwrap_or_default();
        tip.push_str(&kind.description);
        for said in &kind.said {
            tip.push('\n');
            tip.extend(said.chars().take(MESSAGE));
        }
        if response.on_hover_text(tip.trim()).clicked() {
            acts.push(match kind.about {
                About::Font => Act::Go(Arc::clone(kind), None),
                _ => Act::Open(kind.key()),
            });
        }
    }

    /// The letters or pairs of a kind, as pictures in rows.
    fn letters(&self, ui: &mut Ui, cx: &PlaceCx<'_>, words: &ChecksWords, row: &Row, acts: &mut Vec<Act>) {
        let look = Look::of(ui);
        let kind = &row.kind;
        let many = self.open.contains(&kind.key());
        let room = ui.max_rect();
        let area = Rect::from_min_max(pos2(room.left(), ui.cursor().top()), pos2(room.right(), f32::INFINITY));
        let layout = Layout::left_to_right(Align::Min).with_main_wrap(true);
        let mut child = ui.new_child(UiBuilder::new().max_rect(area).layout(layout).id_salt("letters"));
        child.spacing_mut().item_spacing = vec2(2.0, 2.0);
        let shown = if many { MANY } else { FEW };
        for (i, letter) in row.letters.iter().take(shown).filter_map(|i| Some((*i, kind.letters.get(*i)?))) {
            let gone = letter.ignored || self.waits(kind, Some(&letter.name));
            let said: String = letter.said.chars().take(MESSAGE).collect();
            let response = match &letter.second {
                None => {
                    let chip = Chip {
                        name: Arc::clone(&letter.name),
                        held: letter.name == cx.focus.glyph,
                        gone,
                        tip: format!("{}: {said}", cx.view.doc.show(&letter.name)),
                        ..Chip::default()
                    };
                    kit::chip(&mut child, &cx.view, cx.ink, &chip, LETTER)
                }
                Some(second) => pair(&mut child, &cx.view, cx.ink, [&letter.name, second], &said, gone),
            };
            let mut choices = vec![Entry::new(Pick::Go, words.go.as_str().to_string())];
            // A repair and an entry of the ignored name a letter; of pairs they take the whole kind.
            let single = kind.about == About::Letters;
            let repaired = self
                .alone(kind)
                .is_none_or(|(alone, _)| alone.font.is_some() && alone.letters.as_ref().is_none_or(|letters| letters.contains(&*letter.name)));
            if single && letter.fixable > 0 && repaired && !gone {
                choices.push(Entry::new(Pick::Fix, words.fix.as_str().to_string()));
            }
            if single {
                choices.push(match letter.ignored {
                    true => Entry::new(Pick::Unignore, words.unignore.as_str().to_string()),
                    false => Entry::new(Pick::Ignore, words.ignore.as_str().to_string()),
                });
            }
            if row.count > 0 {
                choices.push(Entry::new(Pick::IgnoreAll, words.ignore_all.as_str().to_string()));
            }
            let picked = Menu::context(letter.name.to_string(), &response).pick(&mut child, &choices).picked;
            self.picked(picked, row, Some(i), acts);
            if response.clicked() {
                acts.push(Act::Go(Arc::clone(kind), Some(i)));
            }
        }
        let rest = row.letters.len().saturating_sub(shown);
        if rest > 0 {
            let text = format!("+{rest}");
            let wide = lay(child.painter(), &text, font(size::SMALL), look.hold).size().x + 2.0 * gap::S;
            let at = child.allocate_space(vec2(wide, LETTER + 2.0)).1;
            let response = kit::press(&child, at, child.scope_id().with("rest"), &format!("{text}, {}", self.label(kind)), true);
            kit::controls::focus_ring(&child, &response, at, look);
            say(&child, at.center(), Align2::CENTER_CENTER, &text, font(size::SMALL), look.hold);
            if response.clicked() {
                // Once open it has room for no more: Glyphs shows them all.
                acts.push(match many && kind.about == About::Letters {
                    true => Act::Letters(Arc::clone(kind)),
                    false => Act::Open(kind.key()),
                });
            }
        }
        let used = child.min_rect().height() + gap::XS;
        ui.allocate_space(vec2(ui.available_width(), used));
    }

    fn picked(&self, picked: Option<Pick>, row: &Row, letter: Option<usize>, acts: &mut Vec<Act>) {
        let kind = || Arc::clone(&row.kind);
        acts.extend(picked.map(|picked| match picked {
            Pick::Go => Act::Go(kind(), letter),
            Pick::Fix => Act::Fix(kind(), letter.map(|i| vec![i])),
            Pick::FixAll => self.fix(row),
            Pick::Ignore => Act::Ignore(kind(), letter),
            Pick::IgnoreAll => Act::Ignore(kind(), None),
            Pick::Unignore => Act::Unignore(kind(), letter),
            Pick::UnignoreAll => Act::Unignore(kind(), None),
            Pick::Letters => Act::Letters(kind()),
        }));
    }

    /// Repairs what the row shows.
    fn fix(&self, row: &Row) -> Act {
        Act::Fix(Arc::clone(&row.kind), (row.kind.about == About::Letters).then(|| row.letters.clone()))
    }
}

/// A gray line one can press.
fn quiet(ui: &mut Ui, text: &str) -> Response {
    let look = Look::of(ui);
    let rect = ui.allocate_space(vec2(ui.available_width(), size::row(28.0))).1;
    let response = press_on(ui, rect, ui.scope_id().with("quiet"), text, true, false);
    if response.hovered() {
        ui.painter().rect_filled(rect, look.radius, look.hover);
    }
    kit::controls::focus_ring(ui, &response, rect, look);
    kit::text::lay_line(ui, pos2(rect.left(), rect.center().y), text, font(size::TEXT), look.quiet, rect.width());
    response
}

/// Two letters beside each other, or their names when one of them is a group.
fn pair(ui: &mut Ui, view: &View, ink: &Ink, [first, second]: [&Arc<str>; 2], said: &str, gone: bool) -> Response {
    let look = Look::of(ui);
    let colour = if gone { look.pale } else { look.ink };
    let name = format!("{first} {second}: {said}");
    let id = ui.scope_id().with(("pair", first, second));
    if [first, second].iter().any(|name| view.doc.font.glyph(name).is_none()) {
        let galley = lay(ui.painter(), &format!("{first} {second}"), font(size::SMALL), colour);
        let rect = ui.allocate_space(vec2(galley.size().x + 10.0, LETTER + 2.0)).1;
        let response = press_on(ui, rect, id, &name, true, false);
        ui.painter().rect_filled(rect, look.radius_chip, if response.hovered() { look.hover } else { look.pane });
        ui.painter().galley(Align2::CENTER_CENTER.anchor_size(rect.center(), galley.size()).min, galley, colour);
        return response.on_hover_text(name);
    }
    let large = LETTER / 1.14;
    let scale = large / view.em() as f32;
    let wide = [first, second].map(|name| cell::width(ui.painter(), look, view, name, large, scale));
    let rect = ui.allocate_space(vec2(wide.iter().sum::<f32>() + 10.0, LETTER + 2.0)).1;
    let response = press_on(ui, rect, id, &name, true, false);
    if response.hovered() {
        ui.painter().rect_filled(rect, look.radius_chip, look.hover);
    }
    kit::controls::focus_ring(ui, &response, rect, look);
    let mut x = rect.left() + 5.0;
    for (name, wide) in [first, second].into_iter().zip(wide) {
        let room = Rect::from_min_size(pos2(x, rect.top()), vec2(wide, rect.height()));
        cell::letter(ui.painter(), look, view, ink, name, Cell { room, base: rect.top() + LETTER * 0.72, scale }, colour);
        x += wide;
    }
    response.on_hover_text(name)
}
