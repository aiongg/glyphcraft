//! The right pane of Proof (card Q1): the pages, the settings of the text and of the paper, the features, and at the bottom
//! Print and Save as PDF.

use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use craft::host::PickRequest;
use craft::ui::runtime::commands::CommandRef;
use craft::ui::runtime::env::{Env, WordSet as _};
use egui::{Align, Align2, Color32, Layout, Rect, Ui, pos2, vec2};
use glyphcraft_engine::interp_cache::SessionInterpExt as _;
use serde_json::json;

use super::effects::{self, Sample};
use super::{Format, LEAD, POINTS, Page, Paper, Proof, ProofWords, To, Wording, language, styles, templates, text_file, texts};
use crate::app::tongue::Tongue;
use crate::places::PlaceCx;
use crate::places::compare::DISK;
use crate::places::kit::panel::{
    self, Button, Choice, Feature, FeatureWords, List, MenuRow, Number, Row, Section, Segment, Text, Turn, feature_chips, features,
};
use crate::places::kit::{self, Icon, Way, say};
use crate::places::shared::ink::Ink;
use crate::places::shared::mine::Shelf;
use crate::places::shared::store::View;
use crate::places::tokens::{Look, font, part, size};

/// The lines of the field of the text.
const LINES: usize = 5;
/// Most characters of the first words that name one of My texts.
const BEGINS: usize = 40;
/// The size of the letters of a feature's example, and the room it has.
const LETTERS: f32 = 18.0;
const EXAMPLE: f32 = 72.0;
/// The usual sizes of a text, in points, and its usual line spacings, in percent.
const SIZES: [f64; 9] = [8.0, 9.0, 10.0, 12.0, 14.0, 16.0, 18.0, 20.0, 24.0];
const LEADS: [f64; 4] = [100.0, 120.0, 140.0, 160.0];

/// The knob and track of a switch, in `rect`.
pub fn track(ui: &Ui, rect: Rect, on: bool) {
    let look = Look::of(ui);
    ui.painter().rect_filled(rect, rect.height() / 2.0, if on { look.hold } else { look.track });
    let radius = rect.height() / 2.0;
    let knob = pos2(if on { rect.right() - radius } else { rect.left() + radius }, rect.center().y);
    ui.painter().circle_filled(Way::of(rect).pos(knob), radius - 2.0, look.paper);
}

/// The size of [`track`].
pub const TRACK: egui::Vec2 = vec2(26.0, 16.0);

/// Draws an example at the end of `room` one begins to read at, no wider than the room: the letters before a feature and,
/// after an arrow, what they become. The letters of each side stand as the font sets them.
pub fn example(ui: &Ui, view: &View, ink: &Ink, sample: &Sample, room: Rect, letters: f32, colour: Color32) {
    let (at, most, way) = (room.left_center(), room.width(), Way::of(room));
    let arrow = if sample.after.is_empty() { 0.0 } else { 26.0 };
    let one = letters / view.em() as f32;
    let [before, after] = sample.standing(&view.doc.order);
    let wide = effects::width(view, &before, one) + effects::width(view, &after, one);
    // Wide letters are drawn smaller, so that both sides show.
    let scale = one * ((most - arrow) / wide.max(1.0)).clamp(0.2, 1.0);
    let y = at.y + letters * 0.33;
    let painter = ui.painter().clone();
    // Where letters that begin at `x`, counted from the left, begin on the screen.
    let begins = |x: f32, names: &[Arc<str>]| if way.turns() { way.x(x) - effects::width(view, names, scale) } else { x };
    let first = begins(at.x, &before);
    let end = effects::draw(&painter, view, ink, &before, (first, y), scale, colour);
    if sample.after.is_empty() {
        return;
    }
    let (x, sign) = if way.turns() { (way.x(first), "←") } else { (end, "→") };
    say(ui, way.pos(pos2(x + arrow / 2.0, at.y)), Align2::CENTER_CENTER, sign, font(size::SMALL), colour);
    effects::draw(&painter, view, ink, &after, (begins(x + arrow, &after), y), scale, colour);
}

/// [`example`] in the hint of a feature's chip, in the colour of the hint's words: the page's ink does not show there.
pub fn hint_picture(ui: &mut Ui, view: &View, ink: &Ink, sample: &Sample) {
    let room = ui.allocate_space(vec2(EXAMPLE, LETTERS * 1.6)).1;
    let colour = ui.visuals().text_color();
    example(ui, view, ink, sample, room, LETTERS, colour);
}

/// Follows `turn` in a number that is no part of the font. `from` keeps what it was, for a drag that is given up.
fn turned(value: &mut f64, from: &mut Option<f64>, turn: Option<Turn<f64>>) {
    match turn {
        None => {}
        Some(Turn::Begin) => *from = Some(*value),
        Some(Turn::To(to) | Turn::Done(to) | Turn::Put(to)) => *value = to,
        Some(Turn::Back) => *value = from.take().unwrap_or(*value),
    }
}

/// The bottom row. Gives the place of the button that was pressed: Print, Save as PDF.
fn foot(ui: &mut Ui, words: &ProofWords) -> Option<usize> {
    let line = ui.available_rect_before_wrap();
    let wide = ((line.width() - 3.0 * part::S) / 2.0).max(0.0);
    let first = Rect::from_min_size(pos2(line.left() + part::S, line.center().y - part::field() / 2.0), vec2(wide, part::field()));
    let second = first.translate(vec2(wide + part::S, 0.0));
    let way = Way::of(line);
    let print = Button::new(words.print.as_str()).icon(Icon::Print).key("Ctrl P").show(ui, way.rect(first)).clicked();
    let pdf = Button::new(words.pdf.as_str()).show(ui, way.rect(second)).clicked();
    if print { Some(0) } else { pdf.then_some(1) }
}

impl Proof {
    pub(super) fn pane(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>) {
        let words = Env::of(ui).words::<ProofWords>();
        let all = ui.max_rect();
        kit::part(ui, all, "proof.pane", Layout::top_down(Align::Min), |ui| {
            let mut rows = vec![MenuRow::new("template", words.template.as_str())];
            let names: Vec<String> = self.templates.keys().cloned().collect();
            if !names.is_empty() {
                // Each goes by the parameter of the command that has the name.
                let beside = |id, title: &str| MenuRow::Sub { id, words: title.to_string(), rows: names.clone(), chosen: Rc::clone(&self.picked) };
                rows.push(beside(templates::TAKE, words.apply_template.as_str()));
                rows.push(beside(templates::KEEP, words.replace_template.as_str()));
                rows.push(beside(templates::DELETE, words.delete_template.as_str()));
                rows.push(MenuRow::Line);
            }
            rows.extend([
                MenuRow::new("compare", words.compare.as_str()),
                features::codes_row(ui, features::codes(cx)),
                MenuRow::Line,
                MenuRow::new("previous", words.previous.as_str()).key("↑").off(self.page == Page::Text),
                MenuRow::new("next", words.next.as_str()).key("↓").off(self.page == Page::Languages),
                MenuRow::Line,
                MenuRow::Head(words.opens.as_str().to_string()),
            ]);
            rows.extend(To::ALL.map(|to| MenuRow::new(to.id(), to.title(ui)).on(to == self.to)));
            let id = ui.scope_id().with("proof.tabs");
            let (_, picked) = panel::tabs(ui, id, &[words.title.as_str()], 0, (words.menu.as_str(), rows.as_slice()));
            match picked {
                Some("template") => cx.fire(CommandRef::with_params(templates::COMMAND, json!({ "second": cx.second }))),
                Some(what @ (templates::TAKE | templates::KEEP | templates::DELETE)) => {
                    if let Some(name) = self.picked.take().and_then(|nth| names.get(nth)) {
                        cx.fire(CommandRef::with_params(templates::COMMAND, json!({ "second": cx.second, (what): name })));
                    }
                }
                Some("compare") => cx.fire(crate::places::edit::panels::compare::command()),
                Some(features::CODES_ROW) => features::switch_codes(cx),
                Some("previous") => self.next_page(-1),
                Some("next") => self.next_page(1),
                Some(picked) => self.to = To::ALL.into_iter().find(|to| to.id() == picked).unwrap_or(self.to),
                None => {}
            }
            let (_, pressed) = panel::body_and_foot(ui, "proof", |ui| self.settings(ui, cx, &words), |ui| foot(ui, &words));
            if let Some(nth) = pressed {
                self.print(ui, cx, nth == 1);
            }
        });
    }

    fn settings(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>, words: &ProofWords) {
        ui.add_space(part::S);
        Section::bare(ui, "proof.pages", |ui| {
            panel::list(ui, |ui| {
                for page in Page::ALL {
                    if Row::new(page.id(), page.name(words)).on(page == self.page).show(ui).1.is_some() {
                        self.turn_to(page);
                    }
                }
            });
        });
        Section::new("proof.text", words.text.as_str()).show(ui, cx, |ui, cx| self.text_form(ui, cx, words));
        Section::new("proof.page", words.page.as_str()).show(ui, cx, |ui, cx| self.page_form(ui, cx, words));
        // The head shows "Update All Features" also while the section is folded.
        if let Some(wait) = self.due.step(cx) {
            ui.ctx().request_repaint_after(Duration::from_secs_f64(wait.clamp(0.05, 5.0)));
        }
        let names = Env::of(ui).words::<FeatureWords>();
        let section = Section::new("proof.features", words.features.as_str()).shut();
        let section = features::head(section, &names, !self.features.is_empty(), !self.due.list().is_empty());
        let pressed = section.show(ui, cx, |ui, cx| self.switches(ui, cx, words));
        if features::head_pressed(cx, pressed) {
            self.features.clear();
        }
    }

    fn text_form(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>, words: &ProofWords) {
        let reads = self.page.reads();
        // Every glyph with its words makes a page of its own, and no line or style.
        let of = |wording: Wording| {
            let choice = Choice::new(Some(wording), wording.name(words)).off(wording == Wording::Letters && self.page != Page::Text);
            if wording == Wording::Own { choice.key("T") } else { choice }
        };
        let mut choices: Vec<Choice<Option<Wording>>> = Wording::ALL.into_iter().filter(|wording| *wording != Wording::File).map(of).collect();
        // The file that was chosen last goes by its name.
        choices.extend(self.file.name().map(|name| Choice::new(Some(Wording::File), name)));
        choices.push(Choice::new(None, words.file.as_str()).off(!DISK));
        let rect = panel::row(ui, words.text.as_str());
        let now = Some(self.wording);
        match List::new(words.text.as_str(), Some(&now), &choices).off(!reads).show(ui, rect) {
            Some(Some(wording)) => self.take(wording),
            Some(None) => {
                let title = words.file.as_str().trim_end_matches('…');
                let request = PickRequest::open("text").title(title).filter(words.text_files.as_str(), &text_file::ENDINGS);
                cx.pick_for(request, ProofWords::english().no_window.as_str(), "path", json!({}));
            }
            None => {}
        }

        if self.page == Page::Text && self.wording == Wording::Letters {
            let rect = panel::row(ui, words.words.as_str());
            if self.words.picker(ui, cx, rect) {
                self.mark = None;
            }
        } else {
            self.languages(ui, cx, words, reads && matches!(self.wording, Wording::Sample | Wording::Letters));
        }
        self.style(ui, cx, words);

        let ([first, second], _) = panel::pair(ui);
        let mut points = self.points();
        let sized = Number::new(words.size.as_str(), Some(points)).icon(Icon::Size).unit("pt").common(&SIZES).range(POINTS);
        let turn = sized.off(!self.page.sized()).show(ui, first);
        if turn.is_some() {
            turned(&mut points, &mut self.from, turn);
            self.points.insert(self.page, points);
        }
        let lead = Number::new(words.lead.as_str(), Some(self.lead)).icon(Icon::LineSpacing).unit("%").common(&LEADS).range(LEAD).decimals(0);
        turned(&mut self.lead, &mut self.from, lead.off(self.page == Page::Glyphs).show(ui, second));

        if reads && self.wording == Wording::Own {
            self.text_field(ui, cx, words);
        }
    }

    /// The language of the sample text; those the font has too few letters for are off.
    fn languages(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>, words: &ProofWords, on: bool) {
        let samples = self.samples(cx);
        let usual = samples.drawn.main.and_then(texts::usual_in);
        let of = |tongue: &texts::Tongue| Choice::new(tongue.id, language(words, tongue.id)).off(!samples.readable.contains(&tongue.id));
        let choices: Vec<Choice<&'static str>> = texts::TONGUES.iter().map(of).collect();
        let now = self.language.or(usual);
        let rect = panel::row(ui, words.language.as_str());
        if let Some(id) = List::new(words.language.as_str(), now.as_ref(), &choices).off(!on).show(ui, rect) {
            self.language = Some(id);
            self.mark = None;
        }
    }

    /// The held style, of every width, slant and size the font has.
    fn style(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>, words: &ProofWords) {
        let doc = Rc::clone(&cx.view.doc);
        let all = self.styles.of(&doc, || cx.old_window().session.designspace().ok());
        let now = styles::held(&doc, &all, cx.view.weight);
        let choices: Vec<Choice<usize>> = all.list.iter().enumerate().map(|(nth, style)| Choice::new(nth, style.name.as_str())).collect();
        let rect = panel::row(ui, words.style.as_str());
        let picked = List::new(words.style.as_str(), now.as_ref(), &choices).off(self.page == Page::Styles).show(ui, rect);
        if let Some(style) = picked.and_then(|nth| all.list.get(nth)) {
            cx.move_to(styles::stand(&doc, style));
            self.mark = None;
        }
    }

    fn page_form(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>, words: &ProofWords) {
        let formats = Format::ALL.map(|format| Choice::new(format, format.name(words)));
        let rect = panel::row(ui, words.format.as_str());
        if let Some(format) = List::new(words.format.as_str(), Some(&self.format), &formats).show(ui, rect) {
            self.format = format;
        }

        let rect = panel::row(ui, words.columns.as_str());
        let mut columns = self.columns() as f64;
        let (least, most) = self.page.columns().1.into_inner();
        let range = least as f64..=most as f64;
        let field = Number::new(words.columns.as_str(), Some(columns)).range(range).decimals(0).off(!self.page.has_columns());
        let turn = field.show(ui, rect);
        if turn.is_some() {
            turned(&mut columns, &mut self.from, turn);
            self.columns.insert(self.page, (columns.round() as usize).clamp(least, most));
        }

        let papers = Paper::ALL.map(|paper| Segment::words(paper, paper.name(words)));
        let rect = panel::row(ui, words.paper.as_str());
        if let Some(paper) = panel::segments(ui, rect, Some(self.paper), &papers) {
            self.paper = paper;
        }
        if self.colors.some(&cx.view.doc.font)
            && let Some(color) = panel::switch(ui, words.color.as_str(), Some(!self.colors.black), false)
        {
            self.colors.black = !color;
        }
    }

    /// Which of My texts shows, when there are several.
    fn mine_list(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>, words: &ProofWords) {
        let font_now = Arc::clone(&cx.view.doc.font);
        let all = self.all_mine(&font_now);
        if all.len() < 2 {
            return;
        }
        let now = self.mine(&font_now);
        let of = |(key, text): &(&'static str, String)| {
            let begins = texts::beginning(text, BEGINS);
            Choice::new(*key, if begins.is_empty() { words.new_text.as_str().to_string() } else { begins })
        };
        let choices: Vec<Choice<&'static str>> = all.iter().map(of).collect();
        let rect = panel::row(ui, words.own.as_str());
        if let Some(key) = List::new(words.own.as_str(), Some(&now), &choices).show(ui, rect) {
            self.kept.rest(cx);
            self.mine = Some(key);
            self.mark = None;
        }
    }

    /// One's own text, where it is kept, and the button that removes it. Without one the sample it began as shows.
    fn text_field(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>, words: &ProofWords) {
        self.mine_list(ui, cx, words);
        let font_now = Arc::clone(&cx.view.doc.font);
        let key = self.mine(&font_now);
        let before = self.text(cx);
        let mut text = before.clone();
        let take = self.wish > 0;
        // Each text has a field of its own: what one takes back in one is not put into another.
        let typed = ui.push_id(key, |ui| {
            let rect = panel::long(ui, LINES);
            Text::new(words.text_field.as_str(), None).lines(LINES).limit(texts::MAX_TEXT).take(take).live(ui, rect, &mut text)
        });
        if typed.inner.has_focus {
            self.wish = 0;
        } else if text == before {
            self.kept.rest(cx);
        }
        if text != before {
            self.file.let_go();
            // An emptied text stays the one that shows.
            self.mine = Some(key);
            let in_font = self.kept.shelf(&font_now, key) == Shelf::Font;
            // The same text on this computer goes along.
            if !in_font || self.own.get(key) == Some(&before) {
                self.own.insert(key.to_string(), text.clone());
            }
            if in_font {
                self.kept.typed(cx, key, &text, ProofWords::english().text.as_str());
            }
            self.mark = None;
        }
        let mine = self.own.contains_key(key);
        if !mine && self.kept.shelf(&font_now, key) == Shelf::Computer {
            return;
        }
        if let Some(own) = self.kept.choice(ui, cx, key, &text, mine) {
            self.own.insert(key.to_string(), own);
        }
        if panel::buttons(ui, &[Button::new(words.remove.as_str())]).is_some() {
            self.remove(cx, key, &text, words);
        }
    }

    /// The features a reader switches: first those that change something on this page.
    fn switches(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>, words: &ProofWords) {
        let t = Tongue::of(ui);
        let weight = cx.view.weight;
        let setting = self.shapers.of(cx, weight);
        let Some(shaper) = setting.shaper() else {
            panel::empty(ui, if setting.error.is_some() { words.no_features.as_str() } else { words.reading.as_str() });
            return;
        };
        let mut tags: Vec<String> = shaper.features().iter().map(|t| t.to_string()).filter(|t| effects::optional(t)).collect();
        tags.sort();
        tags.dedup();
        if tags.is_empty() {
            panel::empty(ui, words.no_features.as_str());
            return;
        }
        let blocks = self.blocks(cx);
        let text: Vec<&str> = blocks.iter().map(|b| b.text.as_str()).collect();
        if self.effects.step(&cx.view, &setting, &text.join(" "), &tags) || self.effects.by_rules(cx) {
            ui.ctx().request_repaint();
        }
        let ink = cx.ink;
        let view = cx.view.clone();
        let chips = tags.iter().map(|tag| Feature {
            tag,
            own: effects::own_name(&view.doc, tag),
            on: self.features.get(tag).copied().unwrap_or(effects::default_on(tag)),
            stale: self.due.feature(tag),
        });
        let (first, rest): (Vec<_>, Vec<_>) =
            chips.partition(|one| self.effects.of(one.tag).is_some_and(|s| s.here) || self.features.contains_key(one.tag));
        let folds = !first.is_empty() && !rest.is_empty();
        let picture = |ui: &mut Ui, tag: &str| {
            if let Some(sample) = self.effects.of(tag) {
                hint_picture(ui, &view, ink, sample);
            }
        };
        let mut fold = false;
        let mut switched = feature_chips(ui, cx, &first, &picture).switch.map(str::to_string);
        if folds {
            panel::list(ui, |ui| {
                let (icon, count) = (if self.more { Icon::Down } else { Icon::Fold }, t.count(rest.len()));
                fold = Row::new("more", words.more.as_str()).icon(icon).quiet(&count).show(ui).1.is_some();
            });
        }
        if self.more || !folds {
            switched = switched.or(feature_chips(ui, cx, &rest, &picture).switch.map(str::to_string));
        }
        if fold {
            self.more = !self.more;
        }
        if let Some(tag) = switched {
            let on = !self.features.get(&tag).copied().unwrap_or(effects::default_on(&tag));
            // What applications do by themselves needs no switch of its own.
            if on == effects::default_on(&tag) {
                self.features.remove(&tag);
            } else {
                self.features.insert(tag, on);
            }
        }
    }
}
