//! The window: the parts Page, Letters and Outlines, the list of pages, the settings of a page, and the foot.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::{Arc, OnceLock};

use craft::theme::Variant;
use craft::ui::buttons::Button;
use craft::ui::contract::{Props as _, Show as _};
use egui::{Align, Align2, Event, FontId, Layout, Rect, ScrollArea, Sense, Stroke, StrokeKind, TextureHandle, Ui, UiBuilder, WidgetInfo, pos2, vec2};
use glyphcraft_kit::clip::{Awaited, await_paste, take_awaited};
use glyphcraft_kit::controls::{ask_paste, button, check, clip_free, fresh, icon_button, longer, words_in};
use glyphcraft_kit::engine::cmd::add_traced::glyph_of;
use glyphcraft_kit::engine::model::PageWork;
use glyphcraft_kit::engine::model::glyphdata::GlyphData;
use glyphcraft_kit::engine::page_work::{self, Numbers};
use glyphcraft_kit::{Cx, FilePick, Front, Label, Look, Part, Way, count, fill, gap, icons, size, t, told_as, way};
use glyphcraft_scan::Kind;
use glyphcraft_widgets::blocks::{Tabs, turning};
use glyphcraft_widgets::fields::Num;
use glyphcraft_widgets::files_in::{self, Back, Kept, SCANS, ToTrace};
use glyphcraft_widgets::page_tabs::page_tabs;
use glyphcraft_widgets::traced_numbers::{Number, SMALLEST_DOT, Shared, Shows, THRESHOLD};

use crate::add;
use crate::letters::{Letters, PLACE};
use crate::numbers::{Existing, Key, Outlines};
use crate::outlines::{self, Change};
use crate::page::{Page, count_doubtful};
use crate::past::{Held, Past};
use crate::read::Source;
use crate::rows::{Picks, THREADS};
use crate::work::{Bring, Job, Sheet, State, Work};

const PARTS: [&str; 3] = ["Page", "Letters", "Outlines"];
const SIDE: f32 = 20.0;
const TOP: f32 = 52.0;
const FOOT: f32 = 54.0;
const LIST: f32 = 104.0;
const RIGHT: f32 = 216.0;
const APART: f32 = 16.0;
/// The field of a number in the settings.
const NUMBER: f32 = 112.0;
/// From one row of the settings to the next.
const ROW: f32 = 39.0;
/// How long a number stands still before the page is read with it, in seconds.
const STILL: f64 = 0.25;

#[derive(Clone, Copy, Default, PartialEq)]
enum Shown {
    #[default]
    Page,
    Letters,
    Outlines,
}

pub fn glyph_data() -> Option<&'static GlyphData> {
    static DATA: OnceLock<Option<GlyphData>> = OnceLock::new();
    DATA.get_or_init(|| GlyphData::new().ok()).as_ref()
}

type Settings = (glyphcraft_scan::page::Settings, glyphcraft_scan::ink::Settings);

#[derive(Default)]
pub struct TracePages {
    font: u64,
    shown: Shown,
    state: State,
    picks: Picks,
    outlines: Outlines,
    sheet: Option<u64>,
    work: Work,
    past: Past,
    page: Page,
    letters: Letters,
    drawn: outlines::Part,
    small: Vec<(u64, TextureHandle)>,
    /// Settings that are still being changed, of a page, and since when.
    wanted: Option<(u64, Settings, f64)>,
    /// What went wrong, and in which group of jobs. It goes with the next thing that succeeds.
    fault: Option<(u64, String)>,
    pastes: bool,
    /// The glyphs go into the font once all are traced.
    adds: bool,
    /// What came of adding them.
    added: Rc<RefCell<Option<Result<(), String>>>>,
    /// The groups of jobs that bring pages the font keeps into an empty window, while nothing else was done; else none.
    opens: Vec<u64>,
    /// The pages whose work the font had when some were opened last.
    kept: Arc<Vec<Kept>>,
    /// The letter to go to once its page is there.
    back: Option<Back>,
    /// How many of the glyphs will be added, and what that was counted for.
    comes: Option<(Counted, usize)>,
}

/// The font with its revision, what is taken, the master, and what happens to the glyphs there are.
type Counted = (u64, u64, u64, Option<String>, Existing);

fn at(ui: &mut Ui, rect: Rect, name: &str, add: impl FnOnce(&mut Ui)) {
    ui.scope_builder(UiBuilder::new().max_rect(rect).id_salt(name).layout(way::from_start(Align::Center)), add);
}

impl TracePages {
    fn held(&self) -> Held {
        Held { state: self.state.clone(), picks: self.picks.clone(), outlines: self.outlines.clone(), sheet: self.sheet }
    }

    fn add(&mut self, cx: &Cx<'_>, ToTrace { files, back, kept, .. }: ToTrace) {
        let empty = self.state.sheets.is_empty() && self.work.is_idle();
        let (mut sources, mut lost): (Vec<Source>, Vec<&Kept>) =
            (files.into_iter().map(|file| Source { file, index: 0, held: None }).collect(), Vec::new());
        let only = back.is_some();
        if let Some(back) = &back {
            self.shown = Shown::Page;
            let own = Source::of(&back.page);
            if !self.state.sheets.iter().any(|sheet| sheet.source.is(&own)) {
                // The pages it was read with: the averages are made of all of them.
                let with = |page: &&Kept| back.page.set.is_some() && page.set == back.page.set && !Source::of(page).is(&own);
                sources.push(own.clone());
                for page in kept.iter().filter(with) {
                    let source = Source::of(page);
                    if !page.there {
                        lost.push(page);
                    } else if !self.state.sheets.iter().map(|sheet| &*sheet.source).chain(&sources).any(|there| there.is(&source)) {
                        sources.push(source);
                    }
                }
            }
        }
        if empty && let Some(back) = &back {
            (self.picks, self.past) = (Picks::default(), Past::default());
            self.outlines = Outlines::default();
            self.outlines.master = Some(back.master.clone());
        }
        self.back = back.or(self.back.take());
        self.kept = Arc::clone(&kept);
        if sources.is_empty() {
            return;
        }
        let bring = Bring { kept: Arc::clone(&kept), only };
        let heights = cx.font().zip(cx.master()).and_then(|(font, master)| page_work::heights(font, master));
        let group = self.work.group();
        if empty || !only {
            self.opens.clear();
        }
        if only && (empty || !self.opens.is_empty()) {
            self.opens.push(group);
        }
        self.fault = lost.first().map(|page| (group, files_in::missing(page)));
        for source in sources {
            self.work.ask_in(Job::Add(source, heights, bring.clone()), group);
        }
    }

    /// Goes to the letter a page was opened for, once all pages are there.
    fn go_back(&mut self) {
        if !self.work.is_idle() {
            return;
        }
        let Some(back) = self.back.take() else { return };
        let own = Source::of(&back.page);
        let Some(sheet) = self.state.sheets.iter().find(|sheet| sheet.source.is(&own)) else { return };
        self.sheet = Some(sheet.id);
        let size = self.state.place(sheet.id).and_then(|scan| self.state.reading.size(scan));
        if let Some((at, size)) = back.at.zip(size) {
            self.page.go_to(&self.state, sheet, page_work::place(at, size));
        }
    }

    /// What the font has for the letters that is not in the reading, also of pages that were read together with these and are not open.
    fn numbers(&self) -> Numbers {
        let mut numbers = self.picks.numbers(&self.state);
        let sheets = &self.state.sheets;
        let together = |page: &&Kept| page.set.is_some() && sheets.iter().any(|sheet| sheet.set == page.set);
        for page in self.kept.iter().filter(together) {
            let source = Source::of(page);
            if !sheets.iter().any(|sheet| sheet.source.is(&source)) {
                numbers.elsewhere(&page.work);
            }
        }
        for (scan, sheet) in sheets.iter().enumerate() {
            if let Some(work) = &sheet.work {
                numbers.leave(&self.state.reading, scan, work);
            }
        }
        numbers
    }

    /// Takes in what was chosen and set with a page the font keeps, which was just read.
    fn bring(&mut self, sheet: u64, work: &PageWork) {
        let Some(size) = self.state.place(sheet).and_then(|scan| self.state.reading.size(scan)) else { return };
        self.picks = self.picks.with_page(sheet, size, work);
        self.outlines.bring(work, sheet, size, self.state.sheets.len() == 1);
    }

    /// Takes in what the work beside the window has made.
    fn arrive(&mut self, ui: &Ui) {
        while let Some(done) = self.work.go_on(ui, &self.state) {
            match done.result {
                Ok((state, show)) => {
                    if state.version == self.state.version {
                        // Nothing came of it, which is no step of Undo.
                        if let Some(note) = done.note {
                            self.fault = Some((done.group, note));
                        }
                        continue;
                    }
                    let opened = self.opens.contains(&done.group);
                    let first = if opened { self.state.sheets.is_empty() } else { self.past.last_group() != Some(done.group) };
                    // Of files added together, the ones that can be read leave the message about another.
                    self.fault.take_if(|(group, _)| *group != done.group);
                    if !opened {
                        self.opens.clear();
                    }
                    if let Some(note) = done.note {
                        self.fault = Some((done.group, note));
                    }
                    if !opened {
                        self.past.note(self.held(), done.group, done.job.is_heavy());
                    }
                    let kept = matches!(done.job, Job::Type(..));
                    match &done.job {
                        Job::Type(sheet, ..) => self.page.follow(*sheet, &self.state, &state),
                        _ => self.page.forget(),
                    }
                    self.state = state;
                    // Of files added together, the first page is shown.
                    let shows = first || !matches!(done.job, Job::Add(..));
                    if let Some(sheet) = show.filter(|_| shows && !kept) {
                        self.sheet = Some(sheet);
                    }
                    if let (Job::Add(source, _, bring), Some(sheet)) = (&done.job, show)
                        && let Some(page) = bring.of(source).cloned()
                    {
                        self.bring(sheet, &page.work);
                    }
                }
                Err(why) if why.is_empty() => self.page.forget(),
                Err(why) => {
                    self.fault = Some((done.group, why));
                    self.page.forget();
                }
            }
        }
        if self.sheet.is_none_or(|sheet| self.state.place(sheet).is_none()) {
            self.sheet = self.state.sheets.first().map(|sheet| sheet.id);
        }
        self.go_back();
    }

    fn pick_scans(cx: &Cx<'_>) {
        let kinds = vec![(t("Scans").to_owned(), SCANS.to_vec())];
        cx.pick_files(FilePick { title: t("Add Pages").to_owned(), kinds, ..FilePick::default() }, files_in::trace);
    }

    fn list(&mut self, ui: &mut Ui, cx: &Cx<'_>, rect: Rect) {
        let look = Look::of(ui);
        let to_come = self.work.to_come();
        let reads = self.work.adds();
        self.small.retain(|(id, _)| self.state.sheets.iter().any(|sheet| sheet.id == *id));
        let mut child = ui.new_child(UiBuilder::new().max_rect(rect).id_salt("pages"));
        child.set_clip_rect(rect.expand(3.0).intersect(ui.clip_rect()));
        ScrollArea::vertical().id_salt("pages").auto_shrink(false).show(&mut child, |ui| {
            ui.spacing_mut().item_spacing.y = 10.0;
            let wide = LIST - 6.0;
            for sheet in &self.state.sheets {
                let [w, h] = sheet.small.size;
                let high = (wide * h as f32 / w.max(1) as f32).clamp(24.0, 1.6 * wide);
                let (place, own) = ui.allocate_exact_size(vec2(LIST, high + 4.0), Sense::click());
                let place = Rect::from_center_size(place.center(), vec2(wide, high));
                let name = sheet.source.label();
                own.widget_info(|| WidgetInfo::selected(egui::Role::Button, true, Some(sheet.id) == self.sheet, name.shown()));
                if ui.is_rect_visible(place) {
                    let texture = match self.small.iter().find(|(id, _)| *id == sheet.id) {
                        Some((_, texture)) => texture.clone(),
                        None => {
                            let texture = ui.ctx().load_texture("page", sheet.small.as_ref().clone(), egui::TextureOptions::LINEAR);
                            self.small.push((sheet.id, texture.clone()));
                            texture
                        }
                    };
                    egui::Image::new(&texture).corner_radius(4.0).fit_to_exact_size(place.size()).paint_at(ui, place);
                    let chosen = Some(sheet.id) == self.sheet;
                    let edge = if chosen { Stroke::new(2.0, look.hold) } else { Stroke::new(1.0, look.edge) };
                    ui.painter().rect_stroke(place, 4.0, edge, StrokeKind::Outside);
                    if self.work.is_busy(ui, sheet.id) {
                        ui.painter().circle_filled(place.center(), 14.0, look.pane);
                        turning(ui, place.center());
                    }
                }
                if own.on_hover_text(name.shown()).clicked() {
                    self.sheet = Some(sheet.id);
                }
            }
            for (at, name) in to_come.iter().enumerate() {
                let (place, own) = ui.allocate_exact_size(vec2(LIST, 1.3 * wide), Sense::hover());
                let place = Rect::from_center_size(place.center(), vec2(wide, 1.3 * wide - 4.0));
                own.widget_info(|| WidgetInfo::labeled(egui::Role::Image, true, name.shown()));
                ui.painter().rect(place, 4.0, look.paper, Stroke::new(1.0, look.edge), StrokeKind::Outside);
                if at == 0 && reads {
                    turning(ui, place.center());
                }
                own.on_hover_text(name.shown());
            }
            let (row, _) = ui.allocate_exact_size(vec2(LIST, size::control()), Sense::hover());
            let middle = Rect::from_center_size(row.center(), vec2(2.0 * size::control() + gap::xs(), size::control()));
            at_buttons(ui, middle, |ui| {
                if icon_button(ui, "plus", "Add Pages…", true) {
                    Self::pick_scans(cx);
                }
                if icon_button(ui, "trash", "Remove Page", self.sheet.is_some())
                    && let Some(sheet) = self.sheet
                {
                    self.work.ask(Job::Remove(sheet));
                }
            });
        });
    }

    /// Print or Handwriting, over both parts.
    fn kinds(&mut self, ui: &mut Ui, rect: Rect) {
        let kind = self.work.kind().unwrap_or(self.state.reading.kind());
        at(ui, rect, "kind", |ui| {
            if let Some(picked) = Tabs::new("Kind", &["Print", "Handwriting"], usize::from(kind == Kind::Handwriting)).show(ui) {
                self.work.ask(Job::Kind(if picked == 0 { Kind::Print } else { Kind::Handwriting }));
            }
        });
    }

    fn settings(&mut self, ui: &mut Ui, rect: Rect, sheet: &Sheet) {
        let (look, way) = (Look::of(ui), Way::of(rect));
        let words = FontId::proportional(size::WORDS);
        let row = |at: f32| Rect::from_min_size(rect.min + vec2(0.0, at), vec2(rect.width(), size::control() + 2.0));
        // The field of a number in its row, and the name before it.
        let field = |row: Rect| way.rect(row.with_min_x(rect.right() - NUMBER));
        let named = |row: Rect| way.rect(row.with_max_x(rect.right() - NUMBER - gap::xs()));
        let label = |ui: &Ui, row: Rect, name: &'static str| words_in(ui, row, name, words.clone(), look.text, Align2::LEFT_CENTER);
        let value = |ui: &Ui, row: Rect, value: Label<'_>, colour| words_in(ui, row, value, words.clone(), colour, Align2::RIGHT_CENTER);
        self.kinds(ui, row(0.0));

        let mut top = 2.0;
        let scan = self.state.place(sheet.id).unwrap_or(0);
        let own = self.state.reading.settings(scan).unwrap_or_default();
        let (page, ink) = (self.state.reading.page(scan), self.state.reading.ink(scan));
        let wanted = self.wanted.as_ref().filter(|(of, ..)| *of == sheet.id).map(|(_, settings, _)| *settings);
        let mut now = wanted.or_else(|| self.work.settings(sheet.id)).unwrap_or(own);
        let before = now;
        let angle = now.0.angle.or(page.map(|page| page.angle)).unwrap_or(0.0);
        let threshold = 100.0 * now.1.threshold.or(ink.map(|ink| ink.threshold)).unwrap_or(0.5);
        let dot = now.1.smallest_dot.or(ink.map(|ink| ink.smallest_dot)).unwrap_or(0.0);
        let of = sheet.id.to_string();
        let number = |ui: &mut Ui, top: &mut f32, name: &'static str, num: Num<'_>| {
            *top += size::row(ROW);
            label(ui, named(row(*top)), name);
            let mut entered = None;
            at(ui, field(row(*top)), name, |ui| entered = num.of(&of).show(ui, NUMBER));
            entered
        };
        if let Some(angle) = number(ui, &mut top, "Angle", Num::new("Angle", angle).icon("angle").unit("°").decimals(1).between(-180.0, 180.0)) {
            now.0.angle = Some(angle);
        }
        top += size::row(ROW);
        at(ui, row(top), "invert", |ui| {
            if let Some(on) = check(ui, "Invert", now.0.invert == Some(true)) {
                now.0.invert = Some(on);
            }
        });
        let mut shared = |ui: &mut Ui, number: &Number, value: f64| {
            top += size::row(ROW);
            label(ui, named(row(top)), number.label);
            let mut entered = None;
            let shows = Shows { enabled: true, live: false, of: &of, width: NUMBER, cursor: None };
            at(ui, field(row(top)), number.name, |ui| entered = number.show(ui, Shared::One(value), &shows));
            entered.flatten()
        };
        if let Some(threshold) = shared(ui, &THRESHOLD, threshold) {
            now.1.threshold = Some(threshold / 100.0);
        }
        if let Some(dot) = shared(ui, &SMALLEST_DOT, dot) {
            now.1.smallest_dot = Some(dot);
        }
        if now != before {
            self.wanted = Some((sheet.id, now, ui.input(|input| input.time)));
        }

        top += size::row(ROW) - 6.0;
        ui.painter().hline(rect.x_range(), rect.top() + top, look.rule());
        top += 14.0;
        label(ui, row(top), "Letters");
        let letters: usize = sheet.lines.iter().map(|line| line.letters.len()).sum();
        value(ui, row(top), glyphcraft_kit::own(letters.to_string()), look.text);
        top += size::row(ROW);
        label(ui, row(top), "Typed");
        let typed = sheet.lines.iter().filter(|line| line.typed.is_some()).count();
        // A line whose ink was all taken out stays as an empty one.
        let lines = sheet.lines.iter().filter(|line| line.typed.is_some() || line.bounds.area() > 0.0).count();
        value(ui, row(top), count!(lines, "{typed} of {n} line", "{typed} of {n} lines", typed), look.quiet);
        let doubtful = count_doubtful(sheet);
        if doubtful > 0 {
            top += size::row(ROW);
            let place = row(top);
            let buttons = place.with_min_x(place.right() - 2.0 * size::control() - gap::xs());
            icons::paint(ui.painter(), way.pos(pos2(place.left() + 8.0, place.center().y)), "warning", size::ICON, look.warn);
            let said = way.rect(place.with_min_x(place.left() + 23.0).with_max_x(buttons.left() - gap::xs()));
            words_in(ui, said, count!(doubtful, "{n} doubtful", "{n} doubtful"), words.clone(), look.warn, Align2::LEFT_CENTER);
            at_buttons(ui, way.rect(buttons), |ui| {
                if icon_button(ui, "move-up", "Previous Doubtful Letter", true) {
                    self.page.next_doubtful(sheet, true);
                }
                if icon_button(ui, "move-down", "Next Doubtful Letter", true) {
                    self.page.next_doubtful(sheet, false);
                }
            });
        }
        top += size::row(ROW);
        ui.scope_builder(UiBuilder::new().max_rect(row(top)).id_salt("paste").layout(Layout::top_down_justified(Align::Center)), |ui| {
            if button(ui, "Paste Text") {
                self.pastes = true;
                ask_paste(ui.ctx());
            }
        });
    }

    /// How many glyphs will be added: a letter the font has is none of them while it keeps its own.
    fn comes(&mut self, cx: &Cx<'_>) -> usize {
        if self.state.sheets.is_empty() {
            return 0;
        }
        let rows = &self.letters.rows;
        let Some(doc) = cx.doc().filter(|_| self.outlines.existing == Existing::Keep) else { return rows.count() };
        let master = outlines::master(cx, &self.outlines);
        let of = (doc.id, doc.revision, rows.turn(), master.map(str::to_owned), self.outlines.existing);
        if let Some((_, count)) = self.comes.as_ref().filter(|(own, _)| *own == of) {
            return *count;
        }
        let kept = |name: &str| {
            let (Some(data), Some(master)) = (glyph_data(), master) else { return false };
            let (glyph, _) = glyph_of(&doc.font, data, name);
            doc.font.glyph(&glyph).and_then(|glyph| glyph.layer(master)).is_some_and(|layer| !layer.shapes.is_empty())
        };
        let count = rows.count_of(|name| !kept(name));
        self.comes = Some((of, count));
        count
    }

    fn foot(&mut self, ui: &mut Ui, cx: &Cx<'_>, rect: Rect) {
        let (look, way) = (Look::of(ui), Way::of(rect));
        if self.shown == Shown::Outlines || self.adds {
        } else if self.shown == Shown::Page && self.work.is_idle() {
            self.letters.rows.go_ahead(ui, &self.state, &self.picks);
        } else {
            self.letters.rows.count_up(&self.state, &self.picks);
        }
        let count = self.comes(cx);
        let buttons = ui.scope_builder(UiBuilder::new().max_rect(rect).id_salt("foot").layout(way::from_end(Align::Center)), |ui| {
            ui.spacing_mut().item_spacing.x = gap::s();
            let words = match count {
                0 => t("Add Glyphs").to_owned(),
                count => count!(count, "Add {n} Glyph", "Add {n} Glyphs").shown().to_owned(),
            };
            if Button::new(words).variant(Variant::PRIMARY).enabled(count > 0 && !self.adds && self.work.is_idle()).show(ui).clicked() && fresh(ui) {
                (self.adds, self.fault) = (true, None);
                ui.ctx().request_repaint();
            }
            if button(ui, "Cancel") {
                if self.adds {
                    self.adds = false;
                } else {
                    cx.close(crate::WINDOW);
                }
            }
            if self.adds {
                let (place, _) = ui.allocate_exact_size(vec2(size::control(), size::control()), Sense::hover());
                turning(ui, place.center());
                let words = fill!("{number} of {of}", number = self.drawn.drawings.done(&self.outlines), of = self.letters.rows.count());
                ui.label(egui::RichText::new(words.shown()).size(size::WORDS).color(look.quiet));
            }
        });
        if let Some((_, fault)) = &self.fault {
            let end = (rect.right() - 280.0).min(way.rect(buttons.response.rect).left() - gap::m());
            let place = rect.with_max_x(end);
            icons::paint(ui.painter(), way.pos(pos2(place.left() + 8.0, place.center().y)), "warning", size::ICON, look.warn);
            let words = way.rect(place.with_min_x(place.left() + 23.0));
            words_in(ui, words, told_as(fault), FontId::proportional(size::WORDS), look.text, Align2::LEFT_CENTER);
        }
    }

    /// Goes on with the outlines while they are shown or go into the font, and adds them when all are there.
    fn trace(&mut self, ui: &Ui, cx: &Cx<'_>) {
        if let Some(added) = self.added.borrow_mut().take() {
            self.adds = false;
            match added {
                Ok(()) => {
                    self.work.stop_all();
                    self.drawn.drawings.stop();
                    // Nothing is left to ask about: the window closes at once.
                    (self.state, self.past) = (State::default(), Past::default());
                    cx.close(crate::WINDOW);
                    return;
                }
                Err(why) => self.fault = Some((0, why)),
            }
        }
        if self.shown != Shown::Outlines && !self.adds {
            return;
        }
        let sight: Vec<Key> = if self.shown == Shown::Outlines { self.drawn.board.sight().to_vec() } else { Vec::new() };
        let mut first: Vec<&str> = sight.iter().map(|key| key.name.as_str()).collect();
        first.dedup();
        self.letters.rows.go_on(ui, &self.state, &self.picks, &first, THREADS);
        let height = outlines::x_height(cx, &self.outlines);
        self.drawn.drawings.go_on(ui, &self.state, &self.letters.rows, &self.outlines, height, &sight);
        if self.adds && self.work.is_idle() && self.drawn.drawings.is_ready(&self.state, &self.letters.rows, &self.outlines) {
            self.adds = false;
            let numbers = self.numbers();
            let params = add::params(&self.state, &self.drawn.drawings, &self.outlines, &numbers, outlines::master(cx, &self.outlines), height);
            let (added, ctx) = (Rc::clone(&self.added), ui.ctx().clone());
            cx.work(move |session, _, stand| {
                let mut lost = None;
                let result = add::run(session, &params).map(|(names, not_kept)| {
                    lost = not_kept;
                    stand.picked = names.into_iter().collect();
                    stand.front = Front::Glyphs;
                    // A filter that hides them is let go of.
                    stand.overview.wish = Some("view.show-in-glyphs-view");
                });
                *added.borrow_mut() = Some(result);
                ctx.request_repaint();
                lost
            });
        }
    }

    fn paste(&mut self, ui: &Ui) {
        // Several lines are for the whole page, also in the field of its first line; later they go into the field.
        let sheet = self.sheet.and_then(|id| self.state.sheets.iter().find(|sheet| sheet.id == id));
        let untyped = sheet.is_some_and(|sheet| sheet.lines.iter().all(|line| line.typed.is_none()) && self.work.typed(sheet.id).is_empty());
        if untyped && self.shown == Shown::Page && self.page.is_in_empty_line() && fresh(ui) {
            await_paste(ui, Awaited::Lines);
        }
        let text = take_awaited(ui, Awaited::Lines).or_else(|| {
            if self.page.is_typing() || !(self.pastes || clip_free(ui)) {
                return None;
            }
            ui.input_mut(|input| {
                let at = input.events.iter().position(|event| matches!(event, Event::Paste(_)))?;
                match input.events.remove(at) {
                    Event::Paste(text) => Some(text),
                    _ => None,
                }
            })
        });
        let Some(text) = text else { return };
        self.pastes = false;
        if let Some(sheet) = self.sheet.filter(|_| self.shown == Shown::Page && !text.trim().is_empty()) {
            self.page.forget();
            self.work.ask(Job::Paste(sheet, text));
        }
    }
}

fn at_buttons(ui: &mut Ui, rect: Rect, add: impl FnOnce(&mut Ui)) {
    ui.scope_builder(UiBuilder::new().max_rect(rect).id_salt("buttons").layout(way::from_start(Align::Center)), |ui| {
        ui.spacing_mut().item_spacing.x = gap::xs();
        add(ui);
    });
}

impl Part for TracePages {
    fn show(&mut self, ui: &mut Ui, cx: &Cx<'_>) {
        let look = Look::of(ui);
        let rect = ui.available_rect_before_wrap();
        ui.allocate_rect(rect, Sense::hover());
        ui.painter().rect_filled(rect, 0.0, look.pane);
        let Some(doc) = cx.doc() else { return };
        if self.font != doc.id {
            self.work.stop_all();
            *self = TracePages { font: doc.id, ..TracePages::default() };
        }
        files_in::trace(cx, ui.input(|input| input.raw.dropped_files.iter().map(|file| file.path().to_path_buf()).collect()));
        for asked in files_in::take_scans(self.font) {
            self.add(cx, asked);
        }
        self.arrive(ui);
        self.paste(ui);
        if let Some((sheet, settings, since)) = self.wanted {
            let still = ui.input(|input| input.time) - since;
            if still >= STILL {
                self.wanted = None;
                self.work.ask(Job::Set(sheet, settings.0, settings.1));
                self.arrive(ui);
            } else {
                ui.ctx().request_repaint_after_secs((STILL - still) as f32);
            }
        }
        if ui.input(|input| !input.raw.hovered_files.is_empty()) {
            ui.painter().rect(rect, 0.0, look.hold.gamma_multiply(0.08), Stroke::new(2.0, look.hold), StrokeKind::Inside);
        }

        let body = Rect::from_min_max(rect.min + vec2(SIDE, size::row(TOP)), rect.max - vec2(SIDE, size::row(FOOT)));
        if self.state.sheets.is_empty() && self.work.is_idle() {
            let middle = body.center();
            let words = Rect::from_center_size(middle - vec2(0.0, 20.0), vec2(body.width(), 20.0));
            words_in(ui, words, "No Pages", FontId::proportional(size::TITLE), look.quiet, Align2::CENTER_CENTER);
            let wide = 110.0 + longer(ui, &["Add Pages…".into()]);
            let place = Rect::from_center_size(middle + vec2(0.0, 12.0), vec2(wide, size::control()));
            ui.scope_builder(UiBuilder::new().max_rect(place).layout(Layout::top_down(Align::Center)), |ui| {
                if Button::new(t("Add Pages…").to_owned()).variant(Variant::PRIMARY).show(ui).clicked() && fresh(ui) {
                    Self::pick_scans(cx);
                }
            });
            self.foot(
                ui,
                cx,
                Rect::from_min_max(pos2(body.left(), body.bottom() + 14.0), pos2(body.right(), body.bottom() + 14.0 + size::control())),
            );
            return;
        }

        let tabs = Rect::from_min_size(rect.min + vec2(SIDE, 14.0), vec2(rect.width() - 2.0 * SIDE, size::control()));
        let mut pressed = None;
        ui.scope_builder(UiBuilder::new().max_rect(tabs).id_salt("parts"), |ui| {
            pressed = page_tabs(ui, &PARTS, self.shown as usize);
        });
        match pressed {
            Some(0) => self.shown = Shown::Page,
            Some(1) => self.shown = Shown::Letters,
            Some(2) if self.shown != Shown::Outlines => {
                self.shown = Shown::Outlines;
                self.drawn.board.go_to(self.sheet);
            }
            _ => {}
        }

        let (way, end) = (Way::of(body), body.right() - RIGHT - APART);
        let right = way.rect(body.with_min_x(body.right() - RIGHT));
        let middle = way.rect(body.with_max_x(end));
        let framed = |ui: &Ui, place: Rect| ui.painter().rect(place, size::RADIUS, look.paper, Stroke::new(1.0, look.edge), StrokeKind::Inside);
        let sheet = self.sheet.and_then(|id| self.state.place(id)).and_then(|at| self.state.sheets.get(at)).cloned();
        match self.shown {
            Shown::Page => {
                self.list(ui, cx, way.rect(body.with_max_x(body.left() + LIST)));
                let middle = way.rect(body.with_min_x(body.left() + LIST + APART).with_max_x(end));
                framed(ui, middle);
                if let Some(sheet) = &sheet {
                    let state = self.state.clone();
                    self.page.show(ui, middle.shrink(1.0), &state, sheet, &mut self.work);
                    self.settings(ui, right, sheet);
                }
            }
            Shown::Letters => {
                framed(ui, middle);
                if let Some(picks) = self.letters.show(ui, middle.shrink(1.0), &self.state, &self.picks) {
                    let group = self.work.group();
                    self.past.note(self.held(), group, false);
                    self.picks = picks;
                    self.fault = None;
                    self.opens.clear();
                }
                self.kinds(ui, Rect::from_min_size(right.min, vec2(RIGHT, size::control() + 2.0)));
                ui.painter().hline(right.x_range(), right.top() + 41.0, look.rule());
                self.letters.show_place(ui, Rect::from_min_size(right.min + vec2(0.0, 56.0), vec2(RIGHT, PLACE)), &self.state);
            }
            Shown::Outlines => {
                if let Some(Change { outlines, more }) = self.drawn.show(ui, cx, middle, right, &self.state, &self.outlines) {
                    let group = if more { self.past.last_group() } else { None }.unwrap_or_else(|| self.work.group());
                    self.past.note(self.held(), group, false);
                    self.outlines = outlines;
                    self.fault = None;
                    self.opens.clear();
                    ui.ctx().request_repaint();
                }
            }
        }
        if self.shown != Shown::Page && self.state.examples.is_empty() {
            words_in(ui, middle, "No Letters", FontId::proportional(size::TITLE), look.quiet, Align2::CENTER_CENTER);
        }
        self.trace(ui, cx);
        self.foot(ui, cx, Rect::from_min_max(pos2(body.left(), body.bottom() + 14.0), pos2(body.right(), body.bottom() + 14.0 + size::control())));
        // What was just asked for starts now.
        self.arrive(ui);
    }

    /// Always: one step too many must not change the font, which this window doesn't show.
    fn has_step(&self, _back: bool, _cx: &Cx<'_>) -> bool {
        true
    }

    fn step(&mut self, back: bool, _cx: &Cx<'_>) {
        (self.wanted, self.fault, self.adds) = (None, None, false);
        // The nodes of a path that isn't finished go first.
        if self.shown == Shown::Outlines && self.drawn.board.step(back, &mut self.drawn.drawings) {
            return;
        }
        if back && self.shown == Shown::Outlines && self.drawn.board.is_busy() {
            self.drawn.board.forget();
            return;
        }
        if back {
            if let Some(group) = self.work.take_back() {
                self.page.forget();
                // Some files of the group may be read already.
                if self.past.last_group() != Some(group) {
                    return;
                }
            }
        } else if !self.work.is_idle() {
            return;
        }
        let now = self.held();
        if let Some(Held { state, picks, outlines, sheet }) = self.past.go(back, now) {
            // The page that changed, on the side where it is there.
            let still = self.sheet.filter(|own| state.place(*own).is_some());
            (self.state, self.picks, self.outlines) = (state, picks, outlines);
            self.sheet = sheet.or(still);
            self.page.forget();
        }
    }

    fn asks_to_close(&self) -> Option<Label<'static>> {
        let has = self.opens.is_empty() && (!self.state.sheets.is_empty() || !self.work.is_idle() || !self.past.is_empty());
        has.then(|| Label::from("Close Trace Pages?"))
    }

    fn held_texts(&self) -> Vec<String> {
        if self.asks_to_close().is_some() { vec!["Trace Pages".to_owned()] } else { Vec::new() }
    }

    fn closed(&mut self, _cx: &Cx<'_>) {
        self.work.stop_all();
        self.drawn.drawings.stop();
    }
}
