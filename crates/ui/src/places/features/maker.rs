//! Making a rule, or changing one: what it does, its letters in slots one types into, ways to finish it that the font
//! offers, its language, and every letter of the font below to press. It is tried while one works on it ([`trial`]).
//!
//! [`trial`]: super::trial

use std::sync::Arc;

use craft::ui::runtime::commands::CommandRef;
use egui::{Align, Align2, Id, Key, Layout, Rect, Response, Ui, pos2, vec2};
use glyphcraft_textlayout::shaping::FeatureSetting;
use glyphcraft_textlayout::strings::{self, Reach, Shown};

use super::book::Part;
use super::draft::{Draft, Slot, What, is_name};
use super::fill;
use super::language;
use super::picture::Pen;
use super::rules::{Rules, paragraph, says_refused};
use super::trial::Want;
use super::words::{KINDS, RuleWords};
use crate::app::plain_text;
use crate::app::tongue::Tongue;
use crate::places::PlaceCx;
use crate::places::follow::Then;
use crate::places::kit::panel::{Button, Choice, List};
use crate::places::kit::{self, Icon, Way, lay_line, press, say, way};
use crate::places::proof::set::Setting;
use crate::places::shared::doc::Doc;
use crate::places::shared::language_list::Listing;
use crate::places::shared::store::View;
use crate::places::tokens::{Look, bold, font, gap, part, size};

/// The width of a slot, and of the arrow before what the letters become.
const SLOT: std::ops::RangeInclusive<f32> = 118.0..=300.0;
const ARROW: f32 = 30.0;
/// The heights of a slot: its caption, its field, its letters.
const CAPTION: f32 = 20.0;
const FIELD: f32 = 30.0;
const PICTURE: f32 = 42.0;
/// The size of the letters in a slot and in an offer.
const LETTERS: f32 = 28.0;
const SMALL_LETTERS: f32 = 20.0;
/// Letters of an offer.
const FEW: usize = 3;
/// Most endings and languages listed, and how wide the lists of kinds, endings and languages are.
const MOST: usize = 80;
const KIND: f32 = 200.0;
const ENDING: f32 = 240.0;
const LANGUAGE: f32 = 180.0;
/// The features that give a letter the form of its place in a word, and those before them.
const EARLY: [&[u8; 4]; 9] = [b"ccmp", b"locl", b"isol", b"init", b"medi", b"fina", b"med2", b"fin2", b"fin3"];
/// Most letters whose forms beside each other are looked for.
const JOINED: usize = 64;

/// What a press in the maker does.
enum Act {
    Turn(What, bool),
    Hold(Part, usize),
    Clear(Part, usize),
    More(Part),
    Read(Part, usize, String),
    Take(Vec<Arc<str>>),
    Ending(String),
    Add(Vec<Arc<str>>),
    Language(Option<language::Language>),
    Keep,
    Cancel,
}

/// The forms the letters of `text` have beside each other in a word, before the feature `tag` and the later ones act.
/// `None` when there is nothing to say: a font whose letters do not join, or letters that merge or part on the way.
pub fn formed(doc: &Doc, setting: &Setting, tag: &str, text: &str) -> Option<Vec<Arc<str>>> {
    let shaper = setting.shaper()?;
    let early = |tag: &[u8]| EARLY.iter().any(|e| e.as_slice() == tag);
    let joins = shaper.features().iter().any(|t| early(&t.to_be_bytes()) && !matches!(&t.to_be_bytes(), b"ccmp" | b"locl"));
    if !joins || early(tag.as_bytes()) || text.contains(['/', '@']) || text.contains(char::is_whitespace) {
        return None;
    }
    let count = text.chars().take(JOINED + 1).count();
    if !(2..=JOINED).contains(&count) || !text.chars().all(|c| doc.letter(c).is_some()) || is_name(doc, text) {
        return None;
    }
    let items: Vec<Reach> = text.chars().map(Reach::Glyph).collect();
    let late: Vec<FeatureSetting> =
        shaper.features().iter().filter(|t| !early(&t.to_be_bytes())).map(|t| FeatureSetting::global(*t, false)).collect();
    let as_drawn = |_: u16| -> Option<i32> { None };
    let em = f64::from(doc.font.units_per_em.max(1));
    let look = strings::Look { shaper: shaper.as_ref(), language: None, features: &late, advance: &as_drawn, units_per_em: em };
    let mut glyphs = strings::shape_string(&items, None, &look).glyphs;
    glyphs.sort_by_key(|g| g.item);
    let one_each = glyphs.len() == count && glyphs.iter().enumerate().all(|(i, g)| g.item == i);
    let name = |g: &strings::StringGlyph| match &g.shown {
        Shown::Glyph(name) if doc.font.glyph(name).is_some() => Some(Arc::clone(name)),
        _ => None,
    };
    if one_each { glyphs.iter().map(name).collect() } else { None }
}

/// A button with words, as the next thing of a row; whether it was pressed.
fn press_words(ui: &mut Ui, button: Button<'_>) -> bool {
    let wide = button.width(ui).min(ui.available_width().max(40.0));
    let rect = ui.allocate_space(vec2(wide, part::field())).1;
    button.show(ui, rect).clicked()
}

/// The room of a list `wide` points wide, as the next thing of a row.
fn list_room(ui: &mut Ui, wide: f32) -> Rect {
    let wide = wide.min(ui.available_width().max(40.0));
    ui.allocate_space(vec2(wide, part::field())).1
}

/// The words before what a row of offers begins with.
fn caption_of(ui: &mut Ui, words: &str, height: f32) {
    let look = Look::of(ui);
    let wide = kit::lay(ui.painter(), words, font(size::SMALL), look.quiet).size().x;
    let at = ui.allocate_space(vec2(wide, height)).1;
    say(ui, at.left_center(), Align2::LEFT_CENTER, words, font(size::SMALL), look.quiet);
}

/// `letters` to press, with `label` behind them. `None` where the row has no room for them.
fn offer(ui: &mut Ui, view: &View, cx: &PlaceCx<'_>, (id, name): (Id, &str), letters: &[Arc<str>], label: &str, on: bool) -> Option<Response> {
    let look = Look::of(ui);
    let scale = SMALL_LETTERS / view.em() as f32;
    let few: f32 = letters.iter().take(FEW).map(|n| (view.get(n).width as f32 * scale).max(8.0) + 3.0).sum();
    let words = kit::lay(ui.painter(), label, font(size::SMALL), look.quiet).size().x;
    let more = if letters.len() > FEW { 28.0 } else { 0.0 };
    let width = few + more + words + 3.0 * gap::S;
    if width > ui.available_width() {
        return None;
    }
    let rect = ui.allocate_space(vec2(width, size::control() + 4.0)).1;
    let response = kit::press_on(ui, rect, id, name, true, on);
    let ground = if on || response.hovered() { look.soft } else { look.paper };
    ui.painter().rect(rect, look.radius, ground, look.control_edge(response.hovered()), egui::StrokeKind::Inside);
    let pen = Pen { painter: ui.painter().with_clip_rect(ui.clip_rect().intersect(rect)), view, ink: cx.ink, look, size: SMALL_LETTERS };
    let set = super::book::Set { text: String::new(), class: None, count: letters.len(), glyphs: letters.to_vec() };
    let y = rect.center().y;
    let from = pen.begin(rect.shrink2(vec2(gap::S, 0.0)), |pen| pen.set(&set, (0.0, y), FEW, look.ink));
    let end = pen.set(&set, (from, y), FEW, look.ink);
    let way = Way::of(rect);
    let after = way.pos(pos2(rect.left() + gap::S + end + gap::S, y));
    say(ui, after, way.anchor(Align2::LEFT_CENTER), label, font(size::SMALL), look.quiet);
    Some(response.on_hover_text(name))
}

impl Rules {
    /// Draws the rule one makes or changes in `room`, for the feature `tag`. `setting` is what texts are set with now.
    pub fn maker(&mut self, ui: &mut Ui, room: Rect, tag: &str, setting: &Setting, cx: &mut PlaceCx<'_>, words: &RuleWords) {
        let look = Look::of(ui);
        let view = cx.view.clone();
        let Some(mut draft) = self.draft.take() else { return };
        for part in Part::ALL {
            for slot in draft.slots_mut(part).iter_mut().filter(|s| s.run && s.fixed.is_none()) {
                if slot.formed.as_ref().is_none_or(|(text, _)| *text != slot.text) {
                    let letters = formed(&view.doc, setting, tag, &slot.text);
                    slot.formed = letters.map(|letters| (slot.text.clone(), letters));
                }
            }
        }
        let mut act = None;
        let mut rest = room;
        kit::part(ui, room, "maker", Layout::top_down(Align::Min), |ui| {
            act = self.kinds(ui, &draft, words);
            ui.add_space(gap::S);
            act = self.slots(ui, &mut draft, &view, cx, words).or(act.take());
            ui.add_space(gap::S);
            act = self.offers(ui, &draft, &view, cx, words).or(act.take());
            ui.add_space(gap::S);
            act = self.last_row(ui, &draft, &view.doc, tag, cx, words).or(act.take());
            ui.add_space(gap::S);
            rest = Rect::from_min_max(pos2(room.left(), ui.cursor().top().min(room.bottom())), room.max);
        });
        ui.painter().hline(rest.x_range(), rest.top().round() + 0.5, look.rule());
        let grid = Rect::from_min_max(rest.min + vec2(0.0, 1.0), rest.max);
        if grid.height() > 60.0 {
            let held = Arc::clone(&cx.glyph);
            let picked = kit::part(ui, grid, "letters to pick", Layout::top_down(Align::Min), |ui| self.letters.show(ui, &view, cx.ink, &held, None));
            if let Some(name) = picked {
                act = Some(Act::Add(vec![name]));
            }
        }
        self.draft = Some(draft);
        if let Some(act) = act {
            self.act(act, &view.doc, cx);
        }
    }

    fn act(&mut self, act: Act, doc: &Doc, cx: &mut PlaceCx<'_>) {
        let (part, at) = self.held;
        let Some(draft) = &mut self.draft else { return };
        // What was refused is about the rule as it was.
        self.refused = None;
        match act {
            Act::Turn(what, beside) => {
                draft.turn(what, beside);
                self.held = draft.free().unwrap_or((Part::Input, 0));
                self.wish = super::WISH;
            }
            Act::Hold(part, at) => {
                self.held = (part, at);
                self.wish = super::WISH;
            }
            Act::Clear(part, at) => {
                if let Some(slot) = draft.slots_mut(part).get_mut(at) {
                    *slot = Slot { run: slot.run, one: slot.one, ..Slot::default() };
                }
                self.held = (part, at);
                self.wish = super::WISH;
            }
            Act::More(part) => {
                // A letter further on stands at the outer end.
                let slots = draft.slots_mut(part);
                let at = if part == Part::Before { 0 } else { slots.len() };
                slots.insert(at, Slot::default());
                self.held = (part, at);
                self.wish = super::WISH;
            }
            Act::Read(part, at, text) => {
                if let Some(slot) = draft.slots_mut(part).get_mut(at) {
                    slot.text = text;
                }
                self.held = (part, at);
                self.wish = super::WISH;
            }
            Act::Take(names) => draft.take(doc, &names),
            Act::Ending(ending) => {
                let (letters, forms) = self.endings.all(doc, &ending);
                if !letters.is_empty() {
                    draft.turn(What::Form, draft.beside);
                    draft.input = vec![Slot::of(doc, &letters, false)];
                    draft.results = vec![Slot::of(doc, &forms, false)];
                }
            }
            Act::Add(names) => {
                if let Some(slot) = draft.slots_mut(part).get_mut(at) {
                    for name in names {
                        slot.add(doc, &name);
                    }
                }
            }
            Act::Language(language) => draft.language = language,
            Act::Keep => {
                if let Some(want) = &self.want {
                    cx.run_then("rule kept", CommandRef::with_params(want.command, want.params.clone()), Then::Rule);
                }
            }
            Act::Cancel => self.cancel(),
        }
    }

    /// Keeps the rule, when nothing is missing; whether there was one to keep.
    pub fn keep(&mut self, cx: &mut PlaceCx<'_>) -> bool {
        // Only as it was tried with the font as it is: the rule's editor may not have shown since.
        let now = (cx.view.doc.id, cx.view.doc.revision, cx.view.doc.includes);
        let Some(want) = self.want.as_ref().filter(|want| self.draft.is_some() && want.doc == now) else { return false };
        cx.run_then("rule kept", CommandRef::with_params(want.command, want.params.clone()), Then::Rule);
        true
    }

    /// What the rule does.
    fn kinds(&self, ui: &mut Ui, draft: &Draft, words: &RuleWords) -> Option<Act> {
        let look = Look::of(ui);
        let now = match draft.what {
            What::Form | What::Not => (draft.what, draft.beside),
            what => (what, false),
        };
        if draft.change.is_some() {
            // The command that changes a rule leaves its kind as it is.
            let rect = ui.allocate_space(vec2(ui.available_width(), size::control())).1;
            let way = Way::of(rect);
            say(ui, way.pos(rect.left_center()), way.anchor(Align2::LEFT_CENTER), words.kind(now), bold(size::TEXT), look.text);
            return None;
        }
        let kinds: Vec<Choice<(What, bool)>> = KINDS.iter().map(|k| Choice::new(*k, words.kind(*k))).collect();
        let rect = list_room(ui, KIND);
        let picked = List::new(words.what.as_str(), Some(&now), &kinds).show(ui, rect);
        picked.map(|(what, beside)| Act::Turn(what, beside))
    }

    fn caption<'w>(draft: &Draft, part: Part, at: usize, words: &'w RuleWords) -> &'w str {
        match part {
            Part::Before if at + 1 < draft.before.len() => words.before_more.as_str(),
            Part::Before => words.before.as_str(),
            Part::After if at > 0 => words.after_more.as_str(),
            Part::After => words.after.as_str(),
            Part::Input if draft.what == What::Not => words.stay.as_str(),
            Part::Input => words.letters.as_str(),
            Part::Results if draft.what == What::Choice => words.one_of.as_str(),
            Part::Results => words.becomes.as_str(),
        }
    }

    /// The places of the rule in the order they are read, and what the letters become at the end.
    fn slots(&mut self, ui: &mut Ui, draft: &mut Draft, view: &View, cx: &PlaceCx<'_>, words: &RuleWords) -> Option<Act> {
        let mut order: Vec<(Part, usize)> = Vec::new();
        for part in draft.parts().into_iter().filter(|p| *p != Part::Results) {
            order.extend((0..draft.slots(part).len()).map(|at| (part, at)));
        }
        // The places stand as the letters do in a text, and the row turns as a whole.
        if draft.to_left != way::from_right() {
            order.reverse();
        }
        let results = if draft.what == What::Not { 0 } else { draft.results.len() };
        order.extend((0..results).map(|at| (Part::Results, if way::from_right() { results - 1 - at } else { at })));
        let arrow = if results > 0 { ARROW } else { 0.0 };
        let count = order.len().max(1) as f32;
        let width = ((ui.available_width() - arrow - gap::S * (count - 1.0)) / count).clamp(*SLOT.start(), *SLOT.end());
        let height = CAPTION + size::row(FIELD) + PICTURE;
        let mut act = None;
        let mut typing = false;
        let scroll = egui::ScrollArea::horizontal().id_salt("slots").auto_shrink([false, true]).max_height(height);
        // It begins at the end where one begins to read. egui scrolls to what goes over the right end of its layout only.
        let scroll = scroll.stick_to_right(way::from_right());
        let least = if way::from_right() { ui.available_width() } else { 0.0 };
        let show = |ui: &mut Ui| {
            let look = Look::of(ui);
            let all = ui.allocate_space(vec2((width * count + gap::S * (count - 1.0) + arrow).max(least), height)).1;
            let way = Way::of(all);
            let mut x = all.left();
            for (i, (part, at)) in order.iter().copied().enumerate() {
                if part == Part::Results && i + results == order.len() {
                    let middle = pos2(x + arrow / 2.0 - gap::S / 2.0, all.top() + CAPTION + size::row(FIELD) / 2.0);
                    let at = Rect::from_center_size(middle, egui::Vec2::splat(size::icon()));
                    kit::icon::paint(ui.painter(), way.rect(at), Icon::Becomes, size::icon(), look.icon);
                    x += arrow;
                }
                let rect = Rect::from_min_size(pos2(x, all.top()), vec2(width, height));
                x += width + gap::S;
                let (found, has) = self.slot(ui, way.rect(rect), draft, (part, at), view, cx, words);
                act = found.or(act.take());
                typing |= has;
            }
        };
        // In a layout of its own both ways: the fields have the same ids and keep the keyboard when the window turns.
        ui.with_layout(Layout::top_down(Align::Min), |ui| scroll.show(ui, show));
        let enter = ui.input(|i| i.key_pressed(Key::Enter));
        if enter && (typing || self.typing) && self.want.is_some() {
            act = Some(Act::Keep);
        }
        self.typing = typing;
        act
    }

    /// One slot; what was pressed there, and whether its field has the keyboard.
    #[allow(clippy::too_many_arguments)]
    fn slot(
        &mut self,
        ui: &mut Ui,
        rect: Rect,
        draft: &mut Draft,
        (part, at): (Part, usize),
        view: &View,
        cx: &PlaceCx<'_>,
        words: &RuleWords,
    ) -> (Option<Act>, bool) {
        let look = Look::of(ui);
        let caption = Rules::caption(draft, part, at, words);
        let held = self.held == (part, at);
        let to_left = draft.to_left;
        let outer = match part {
            Part::Before => at == 0,
            Part::After => at + 1 == draft.after.len(),
            _ => false,
        };
        let more = outer && draft.slots(part).len() < super::draft::MOST_BESIDE;
        let Some(slot) = draft.slots_mut(part).get_mut(at) else { return (None, false) };
        let (mut act, mut has) = (None, false);
        let top = Rect::from_min_size(rect.min, vec2(rect.width(), CAPTION));
        let field = Rect::from_min_size(pos2(rect.left(), top.bottom()), vec2(rect.width(), size::row(FIELD)));
        let below = Rect::from_min_max(pos2(rect.left(), field.bottom()), rect.max);
        let colour = if held { look.hold } else { look.quiet };
        let way = Way::of(rect);
        let wide = top.width() - if more { size::icon_button() } else { 0.0 };
        let from = way.rect(Rect::from_min_max(top.min, pos2(top.left() + wide, top.bottom()))).left_center();
        lay_line(ui, from, caption, font(size::SMALL), colour, wide);
        let id = ui.scope_id().with(("slot", part, at));
        if more {
            let end = way.rect(Rect::from_min_max(pos2(top.right() - 22.0, top.top()), top.max));
            let response = press(ui, end, id.with("more"), &kit::named(ui, words.more_beside.as_str(), caption), true);
            let ink = if response.hovered() { look.hold } else { look.quiet };
            kit::icon::paint(ui.painter(), end, Icon::Plus, size::icon(), ink);
            if response.on_hover_text(words.more_beside.as_str()).clicked() {
                act = Some(Act::More(part));
            }
        }
        if let Some(fixed) = &slot.fixed {
            ui.painter().rect_filled(field, look.radius, look.hover);
            let wide = field.width() - 36.0;
            let left = field.left() + gap::S;
            let from = way.rect(Rect::from_min_max(pos2(left, field.top()), pos2(left + wide, field.bottom()))).left_center();
            lay_line(ui, from, &fixed.set.says(), font(size::TEXT), look.text, wide);
            let end = way.rect(Rect::from_min_max(pos2(field.right() - 28.0, field.top()), field.max));
            let response = press(ui, end, id.with("clear"), &kit::named(ui, words.clear.as_str(), caption), true);
            kit::icon::paint(ui.painter(), end, Icon::Close, size::icon(), if response.hovered() { look.hold } else { look.quiet });
            if response.on_hover_text(words.clear.as_str()).clicked() {
                act = Some(Act::Clear(part, at));
            }
        } else {
            let typed = kit::find(ui, field, cx.slot.with(("rule slot", part, at)), caption, &mut slot.text, held && self.wish > 0);
            has = typed.has_focus;
            if has {
                self.wish = 0;
                self.held = (part, at);
            }
        }
        let response = press(ui, below, id, &fill(words.letters_of.as_str(), "place", caption), true);
        if response.on_hover_text(words.type_tip.as_str()).clicked() {
            act = Some(Act::Hold(part, at));
        }
        let pen = Pen { painter: ui.painter().with_clip_rect(ui.clip_rect().intersect(below)), view, ink: cx.ink, look, size: LETTERS };
        let run = slot.run;
        pen.sets(&slot.shown(&view.doc), to_left && run, below.shrink2(vec2(gap::XS, 0.0)), 5, look.ink);
        (act, has)
    }

    /// Ways to finish the rule with letters the font has.
    fn offers(&self, ui: &mut Ui, draft: &Draft, view: &View, cx: &PlaceCx<'_>, words: &RuleWords) -> Option<Act> {
        let doc = &view.doc;
        let mut act = None;
        let height = size::control() + 4.0;
        let row = ui.allocate_space(vec2(ui.available_width(), height)).1;
        kit::part(ui, row, "offers", Layout::left_to_right(Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = gap::S;
            let empty = draft.input.iter().all(Slot::is_empty);
            if draft.what == What::Form && draft.change.is_none() && !self.endings.list.is_empty() && empty {
                let mut choices = vec![Choice::new(String::new(), words.endings.as_str().to_string())];
                let endings = self.endings.list.iter().take(MOST);
                choices.extend(endings.map(|(ending, count)| Choice::new(ending.clone(), format!("{ending}  {count}"))));
                let rect = list_room(ui, ENDING);
                if let Some(ending) = List::new(words.endings.as_str(), Some(&String::new()), &choices).show(ui, rect).filter(|e| !e.is_empty()) {
                    act = Some(Act::Ending(ending));
                }
                return;
            }
            let (part, at) = self.held;
            let forms = draft.joined_forms(doc, part, at);
            if part != Part::Results && !forms.is_empty() && press_words(ui, Button::new(words.joined_forms.as_str())) {
                act = Some(Act::Add(forms));
            }
            if let Some(other) = draft.slots(part).get(at).and_then(|slot| slot.other_reading(doc)) {
                caption_of(ui, words.either.as_str(), height);
                let name = fill(words.or_read.as_str(), "reading", &other.says);
                let id = ui.scope_id().with("other reading");
                if offer(ui, view, cx, (id, &name), &other.letters, &other.says, false).is_some_and(|r| r.clicked()) {
                    act = Some(Act::Read(part, at, other.text));
                }
            }
            let offers = draft.offers(doc, &self.endings);
            if offers.is_empty() {
                return;
            }
            caption_of(ui, words.offers.as_str(), height);
            let have: Vec<Arc<str>> = draft.results.iter().flat_map(|s| s.letters(doc)).collect();
            for (i, found) in offers.into_iter().enumerate() {
                let names: Vec<&str> = found.results.iter().take(FEW).map(|n| &**n).collect();
                let name = kit::named(ui, words.becomes.as_str(), &names.join(" "));
                let id = ui.scope_id().with(("offer", i));
                let Some(response) = offer(ui, view, cx, (id, &name), &found.results, &found.label, have == found.results) else { break };
                if response.clicked() {
                    act = Some(Act::Take(found.results));
                }
            }
        });
        act
    }

    /// The language, the letters beside, what is missing or came of the trial, and the two ends.
    fn last_row(&mut self, ui: &mut Ui, draft: &Draft, doc: &Doc, tag: &str, cx: &mut PlaceCx<'_>, words: &RuleWords) -> Option<Act> {
        let look = Look::of(ui);
        let mut act = None;
        let command = draft.command(doc, tag);
        self.want = command.as_ref().ok().map(|(name, params)| Want {
            doc: (doc.id, doc.revision, doc.includes),
            weight: cx.view.at(cx.view.weight).key(),
            command: name,
            params: params.clone(),
        });
        let mut refused = None;
        let mut warned: Vec<String> = Vec::new();
        let mut says = (String::new(), look.quiet);
        match (&command, &self.want) {
            (Err(lack), _) => says.0 = words.lack(lack),
            (Ok(_), Some(want)) => {
                // The line beside the code shows it, with the letters of the finished font.
                if let Some(wake) = cx.finished(|cx| self.trials.step(want, cx)) {
                    ui.ctx().request_repaint_after(std::time::Duration::from_secs_f64(wake.clamp(0.01, 1.0)));
                }
                match self.trials.of(want).map(|t| &t.said) {
                    None => says.0 = words.trying.as_str().to_string(),
                    Some(Ok(warnings)) => {
                        says.0 = if draft.takes_over { words.generated.as_str().to_string() } else { String::new() };
                        warned.extend(warnings.iter().cloned());
                    }
                    Some(Err(message)) => refused = Some(words.refusal(message, &cx.app.tongue)),
                }
            }
            (Ok(_), None) => {}
        }
        // The answer to a press counts for more than the trial before it.
        if let Some(answer) = &self.refused {
            refused = Some(says_refused(answer, words, &cx.app.tongue));
        }
        ui.allocate_ui_with_layout(vec2(ui.available_width(), size::control() + 2.0), kit::from_start(Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = gap::S;
            let keep = if draft.change.is_some() { &words.keep_change } else { &words.keep };
            if press_words(ui, Button::new(keep.as_str()).main().key("Enter").off(command.is_err() || refused.is_some())) {
                act = Some(Act::Keep);
            }
            if press_words(ui, Button::new(words.cancel.as_str()).key("Esc")) {
                act = Some(Act::Cancel);
            }
            let can_look = matches!(draft.what, What::Join | What::Split | What::Choice) && !draft.beside;
            if can_look && press_words(ui, Button::new(words.beside.as_str())) {
                act = Some(Act::Turn(draft.what, true));
            }
            act = self.pick_language(ui, draft, &cx.language_list(), words).or(act.take());
            if refused.is_none() {
                let room = ui.available_rect_before_wrap();
                lay_line(ui, room.left_center(), &says.0, font(size::TEXT), says.1, room.width());
            }
        });
        if let Some(refused) = &refused {
            ui.add_space(gap::XS);
            paragraph(ui, refused, look.bad);
        }
        for warning in &warned {
            ui.add_space(gap::XS);
            paragraph(ui, &plain_text::refusal(&cx.app.tongue, warning, None), look.warn);
        }
        act
    }

    /// For which language the rule is: one that the font names, else every one. A rule that is changed keeps its own.
    /// Whole scripts stand first, then the languages as in every list of them: the usual ones, then the rest by name.
    fn pick_language(&self, ui: &mut Ui, draft: &Draft, order: &Listing, words: &RuleWords) -> Option<Act> {
        let (look, t) = (Look::of(ui), Tongue::of(ui));
        let list = &self.languages.list;
        if draft.change.is_some() {
            let says = language::name_in(&t, words, draft.language.as_ref()?, list);
            let wide = kit::lay(ui.painter(), &says, font(size::TEXT), look.quiet).size().x;
            let rect = ui.allocate_space(vec2(wide, size::control())).1;
            say(ui, rect.left_center(), Align2::LEFT_CENTER, &says, font(size::TEXT), look.quiet);
            return None;
        }
        if list.is_empty() && draft.language.is_none() {
            return None;
        }
        let place = |(_, tag): &language::Language| {
            let usual = glyphcraft_engine::language_name(tag).and_then(|name| order.usual_name(name));
            (!tag.is_empty(), usual.is_none(), usual)
        };
        let named = list.iter().take(MOST).map(|l| (place(l), language::name_in(&t, words, l, list), l.clone()));
        let mut named: Vec<_> = named.collect();
        named.sort();
        let mut choices = vec![Choice::new(None, words.everywhere.as_str().to_string())];
        choices.extend(named.into_iter().map(|(_, name, language)| Choice::new(Some(language), name)));
        // One that Properties adds is none the code names yet.
        if let Some(new) = draft.language.as_ref().filter(|l| !list.contains(l)) {
            choices.push(Choice::new(Some(new.clone()), language::name_in(&t, words, new, list)));
        }
        let rect = list_room(ui, LANGUAGE);
        List::new(words.language.as_str(), Some(&draft.language), &choices).show(ui, rect).map(Act::Language)
    }
}
