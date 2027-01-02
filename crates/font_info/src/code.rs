//! The editor for feature code: a monospaced field with colors, line numbers, completion, and what is wrong at its line.

use std::ops::Range;

use craft::i18n::Direction;
use craft::keymap::{Chord, Key as Pressed, Mods};
use craft::theme::Srgba;
use craft::ui::contract::{Bind, Props as _, Show as _, Sizing};
use craft::ui::runtime::env::{Env, with_env};
use craft::ui::runtime::focus::{self, FocusTarget};
use craft::ui::runtime::keys;
use craft::ui::text::TextField;
use craft_ext::ui::text::{FieldSelection as _, Highlight, HighlightText as _, TextSelection, field_layout, text_focused};
use egui::text::CCursor;
use egui::{Align, Align2, Color32, FontId, Galley, Layout, Rect, Response, ScrollArea, Sense, TextStyle, Ui, pos2, vec2};
use glyphcraft_kit::controls::fresh;
use glyphcraft_kit::engine::features::edit::{HighlightKind, highlight};
use glyphcraft_kit::{Cx, Look, gap, icons, json, size, t, told, told_as, way};

use crate::features::Key;
use crate::peek::Peek;
use crate::sheet::{Hand, Underway};
use crate::suggest::{Suggest, Taken};

/// A pause in typing after which the font has the code, in seconds.
const PAUSE: f64 = 0.6;
/// The most code an editing key rewrites, in bytes, and the most letters a bracket's partner is looked for in.
const MAX_EDIT: usize = 1 << 20;
const MAX_SCAN: usize = 100_000;
/// The most underlined places at once.
const MAX_LINES: usize = 1_000;

/// Something wrong with the code, or a warning.
#[derive(Clone, Debug, PartialEq)]
pub struct Fault {
    /// Where it is; `None` when it is about no entry.
    pub entry: Option<Key>,
    /// The included file it is in.
    pub file: Option<String>,
    pub error: bool,
    pub words: String,
    /// Bytes of the entry's code.
    pub range: Range<usize>,
    /// From 1; 0 without a place.
    pub line: u64,
    /// From 1.
    pub column: usize,
    /// What the first of its repairs does.
    pub fix: Option<String>,
}

/// What stands in the field.
#[derive(Clone, Copy)]
pub struct Shown<'a> {
    pub key: &'a Key,
    pub code: &'a str,
    /// Nobody types in it: the app writes it, or its file can't be changed.
    pub automatic: bool,
    /// For the text of an included file, which `key` names: the version of that text.
    pub file: Option<&'a str>,
    /// What is wrong with exactly this code.
    pub faults: &'a [&'a Fault],
    /// Places to mark, in bytes: what the search found.
    pub found: &'a [Range<usize>],
    /// The one of them that is selected stands out, also while the cursor is in the search field.
    pub here: bool,
}

/// A change of the text that an editing key makes: `replace` is selected in this frame, `insert` takes its place in the next,
/// and `select` is selected after it.
#[derive(Clone, Debug, PartialEq)]
struct Change {
    replace: TextSelection,
    insert: String,
    select: TextSelection,
}

struct Typed {
    font: u64,
    key: Key,
    text: String,
    since: f64,
    /// As [`Shown::file`].
    file: Option<String>,
}

struct Given {
    key: Key,
    in_file: bool,
    text: String,
    underway: Underway,
}

/// A place to go to.
struct Go {
    bytes: Range<usize>,
    /// The cursor goes there too, out of the field that has it.
    cursor: bool,
    /// How many frames it may still wait for the cursor.
    wait: u8,
}

#[derive(Default)]
pub struct Code {
    typed: Option<Typed>,
    /// What was given to the font last, for each entry or file: it stands in the field until the font has it.
    given: Vec<Given>,
    change: Option<Change>,
    /// The list of names that fit at the cursor.
    suggest: Suggest,
    /// Where the repair buttons were drawn. A press on one is not a new place for the cursor.
    repairs: Vec<Rect>,
    /// The code and the selection before a repair, which leaves the cursor where it was.
    kept: Option<(String, TextSelection)>,
    /// The code whose colors are kept, with them.
    colored: Option<(String, Vec<(Range<usize>, HighlightKind)>)>,
    /// Bytes to select and to show.
    go: Option<Go>,
    seen: Option<TextSelection>,
    /// ⌘F was pressed.
    find: bool,
    /// A name of the list is being put in.
    taken: bool,
    /// The height of a line of the field, learnt from how it is drawn.
    line: Option<f32>,
    /// What the name stands for that was clicked with ⌥.
    peek: Peek,
}

impl Code {
    /// Whether something was typed that the font doesn't have yet.
    pub fn is_typing(&self) -> bool {
        self.typed.is_some()
    }

    /// Gives the font what was typed. Call it before anything else changes the entries.
    pub fn save(&mut self, cx: &Cx<'_>, hand: &Hand) {
        if let Some(Typed { font, key, text, file, .. }) = self.typed.take() {
            let in_file = file.is_some();
            let underway = match file {
                Some(version) => {
                    let params = json!({"include": key.name, "code": text, "version": version, "document": font});
                    hand.typed(cx, "font.features.setIncluded", params)
                }
                None => hand.typed(cx, "font.features.setCode", key.with(&[("code", json!(text)), ("document", json!(font))])),
            };
            self.given.retain(|given| (&given.key, given.in_file) != (&key, in_file));
            self.given.push(Given { key, in_file, text, underway });
        }
    }

    /// Whether ⌘F was pressed in the code since the last call.
    pub fn wants_find(&mut self) -> bool {
        std::mem::take(&mut self.find)
    }

    /// Selects a place in the code and shows it.
    /// With `cursor`, one can type there at once.
    pub fn go_to(&mut self, bytes: Range<usize>, cursor: bool) {
        self.go = Some(Go { bytes, cursor, wait: 10 });
    }

    /// The last selection, in letters of the code.
    pub fn selection(&self) -> Option<Range<usize>> {
        self.seen.map(TextSelection::range)
    }

    /// Shows the code in the height there is. Gives the fault whose repair was asked for.
    pub fn show(&mut self, ui: &mut Ui, cx: &Cx<'_>, hand: &Hand, shown: &Shown<'_>, height: f32) -> Option<Fault> {
        if self.typed.as_ref().is_some_and(|typed| typed.key != *shown.key || typed.file.is_some() != shown.file.is_some()) {
            self.save(cx, hand);
        }
        self.given.retain(|given| given.underway.is_on());
        let given = self.given.iter().find(|given| (&given.key, given.in_file) == (shown.key, shown.file.is_some())).map(|given| given.text.clone());
        let shown = match given.as_deref().filter(|given| *given != shown.code) {
            // What was found is about the code the font has.
            Some(code) => &Shown { code, faults: &[], found: &[], ..*shown },
            None => shown,
        };
        let mut fix = None;
        let area = ScrollArea::vertical().id_salt(("code", shown.key)).auto_shrink(false).max_height(height).min_scrolled_height(height);
        // Code begins at the left in every language, and its numbers and what is said at a line stand by it.
        way::as_it_is(|| {
            ui.with_layout(Layout::top_down(Align::Min), |ui| {
                area.show(ui, |ui| fix = self.field(ui, cx, hand, shown, height));
            });
        });
        self.peek.show(ui, cx);
        fix
    }

    fn field(&mut self, ui: &mut Ui, cx: &Cx<'_>, hand: &Hand, shown: &Shown<'_>, height: f32) -> Option<Fault> {
        let font = TextStyle::Monospace.resolve(ui.style());
        let line = self.line.unwrap_or_else(|| 1.5 * ui.ctx().fonts_mut(|fonts| fonts.row_height(&font))).max(1.0);
        let lines = ((height - 2.0) / line).floor().clamp(3.0, 500.0) as usize;
        let numbers = numbers_width(ui, shown.code, &font);
        let change = self.change.take().filter(|_| !shown.automatic);
        let mut field = TextField::new(t("Feature Code"), Bind::given(shown.code.to_owned()))
            .mono()
            .lines(lines)
            .sizing(Sizing::FillWidth)
            .limit(None)
            .escape_keeps()
            .read_only(shown.automatic)
            .id_salt(("code", shown.key));
        if let Some(change) = &change {
            field = field.replace_selection(change.insert.clone());
        }
        // craft's field begins where the window does, whatever the layout says.
        let out = with_env(
            ui,
            |set| set.direction = Some(Direction::Ltr),
            |ui| {
                ui.horizontal_top(|ui| {
                    ui.spacing_mut().item_spacing.x = 0.0;
                    ui.add_space(numbers);
                    field.show(ui)
                })
                .inner
            },
        );
        if let Some(change) = &change {
            out.select(ui.ctx(), change.select);
        }

        let now = ui.input(|input| input.time);
        if let Some(text) = out.events.value().filter(|_| !shown.automatic) {
            let font = cx.doc().map_or(0, |doc| doc.id);
            // The change began from the text that stood there before the first letter of it.
            let began = self.typed.take().and_then(|typed| typed.file);
            let file = shown.file.map(|version| began.unwrap_or_else(|| version.to_owned()));
            self.typed = Some(Typed { font, key: shown.key.clone(), text: text.clone(), since: now, file });
        }
        let left = out.events.committed().is_some();
        if let Some(typed) = &self.typed {
            let wait = PAUSE - (now - typed.since);
            if typed.text == shown.code {
                self.typed = None;
            } else if wait <= 0.0 || left {
                self.save(cx, hand);
            } else {
                ui.ctx().request_repaint_after_secs(wait as f32);
            }
        }

        let focused = text_focused(ui.ctx(), out.response.id);
        let look = Look::of(ui);
        let caret = out.selection(ui.ctx()).filter(|at| focused && at.is_empty()).map(|at| at.caret);
        // The names that fit are asked for by entry, which a file is not.
        let typed = out.events.value().filter(|_| !shown.automatic && shown.file.is_none());
        let inks = Inks::of(ui);
        let seen = self.seen;
        let mut drawn: Option<String> = None;
        let colored = &mut self.colored;
        out.highlight_text(ui, |text| {
            drawn = Some(text.to_owned());
            if colored.as_ref().is_none_or(|(of, _)| of != text) {
                *colored = Some((text.to_owned(), highlight(text).into_iter().map(|part| (part.range, part.kind)).collect()));
            }
            let mut runs: Vec<Highlight> = Vec::new();
            if let Some((_, parts)) = colored.as_ref() {
                runs.extend(parts.iter().map(|(range, kind)| Highlight::ink(range.clone(), inks.of_kind(*kind))));
            }
            if text == shown.code {
                let here = seen.filter(|_| shown.here).map(TextSelection::range);
                let here = here.map(|at| byte_of(text, at.start)..byte_of(text, at.end));
                let ground = |range: &Range<usize>| if here.as_ref() == Some(range) { look.side } else { look.soft };
                runs.extend(shown.found.iter().map(|range| Highlight::background(range.clone(), ground(range))));
                for fault in shown.faults.iter().take(MAX_LINES) {
                    runs.push(Highlight::underline(fault.range.clone(), if fault.error { look.bad } else { look.warn }));
                }
            }
            if let Some(caret) = caret {
                runs.extend(brackets(text, caret).into_iter().map(|at| Highlight::underline(at..at.saturating_add(1), look.hold)));
            }
            runs
        });
        // A frame that egui draws again has no text to read.
        let text = drawn.filter(|_| !ui.ctx().will_discard()).unwrap_or_else(|| shown.code.to_owned());
        if focused {
            let find = Chord::new(Mods { cmd: true, ..Mods::NONE }, Pressed::F);
            keys::claim(ui.ctx(), out.response.id, find);
            self.find |= keys::take_claimed(ui.ctx(), out.response.id, find);
        }
        if let Some((_, at)) = self.kept.take_if(|(code, _)| *code != shown.code).map(|(code, at)| (at, moved(&code, shown.code, at))) {
            out.response.select(ui.ctx(), at);
        }
        let byte = caret.map(|at| byte_of(&text, at));
        if let Some(value) = typed.filter(|_| !std::mem::take(&mut self.taken)) {
            match byte.filter(|byte| *value == text && begins_a_name(&text, *byte)) {
                Some(byte) => self.suggest.ask(cx, ui.ctx(), shown.key, &text, byte),
                None => self.suggest.close(),
            }
        }
        let mut taken = self.suggest.keys(ui, out.response.id, &text, byte);
        if let Some((pos, galley)) = field_layout(ui, &out.response) {
            let at = caret.or_else(|| self.seen.map(|seen| seen.caret)).unwrap_or(0);
            taken = taken.or(self.suggest.show(ui, &out.response, Suggest::cursor(pos, &galley, at)));
        }
        if let Some(name) = taken {
            self.take_name(ui, &out.response, &text, name);
        } else if focused && !shown.automatic {
            self.editing_keys(ui, &out.response, &text);
        }
        self.follow(ui, &out.response, &text);
        if let Some(at) = ui.input(|input| input.pointer.interact_pos().filter(|_| input.modifiers.alt && input.pointer.primary_clicked()))
            && ui.clip_rect().intersect(out.response.rect).contains(at)
            && fresh(ui)
            && let Some((pos, galley)) = field_layout(ui, &out.response)
        {
            let byte = byte_of(&text, galley.cursor_from_pos(at - pos).index.0);
            // Between two parts the cursor belongs to both: a name comes before the sign beside it.
            let mut parts = highlight(&text).into_iter().filter(|part| part.range.start <= byte && byte <= part.range.end);
            let _ = parts.any(|part| text.get(part.range).is_some_and(|word| self.peek.look(ui, cx, part.kind, word, at)));
        }
        let fix = if text == shown.code { shown.faults } else { &[] };
        self.margin(ui, &out.response, numbers, &font, fix, lines)
    }

    /// Puts a name of the list in place of what was typed of it.
    fn take_name(&mut self, ui: &Ui, field: &Response, text: &str, taken: Taken) {
        let (from, to) = (letters_before(text, taken.replace.start), letters_before(text, taken.replace.end));
        let after = from.saturating_add(taken.name.chars().count());
        let replace = TextSelection::new(from, to);
        if taken.clicked {
            let _ = focus::request(ui.ctx(), FocusTarget::Id(field.id));
        }
        field.select(ui.ctx(), replace);
        self.change = Some(Change { replace, insert: taken.name, select: TextSelection::caret_at(after) });
        self.taken = true;
        ui.ctx().request_repaint();
    }

    /// Keeps the cursor where it is while the code is changed for the person, as by a repair.
    pub fn keep_cursor(&mut self, code: &str) {
        self.kept = self.seen.map(|at| (code.to_owned(), at));
    }

    /// ⌘/ comments lines out, ⌘] and ⌘[ or Tab move them in and out, Return keeps the indentation.
    fn editing_keys(&mut self, ui: &Ui, field: &Response, text: &str) {
        let ctx = ui.ctx();
        let command = |key| Chord::new(Mods { cmd: true, ..Mods::NONE }, key);
        let Some(at) = field.selection(ctx) else { return };
        let mut chords = vec![command(Pressed::Slash), command(Pressed::CloseBracket), command(Pressed::OpenBracket), Chord::plain(Pressed::Enter)];
        if spans_lines(text, at) {
            chords.extend([Chord::plain(Pressed::Tab), Chord::new(Mods::SHIFT, Pressed::Tab)]);
        }
        chords.iter().for_each(|chord| keys::claim(ctx, field.id, *chord));
        let pressed = chords.iter().position(|chord| keys::take_claimed(ctx, field.id, *chord));
        let change = match pressed {
            Some(0) => toggle_comments(text, at),
            Some(1 | 4) => indent(text, at, true),
            Some(2 | 5) => indent(text, at, false),
            Some(3) => Some(new_line(text, at)),
            _ => None,
        };
        if let Some(change) = change {
            field.select(ctx, change.replace);
            self.change = Some(change);
            ctx.request_repaint();
        }
    }

    /// Keeps the cursor in view, and goes to a place that was asked for.
    fn follow(&mut self, ui: &mut Ui, field: &Response, text: &str) {
        let Some((pos, galley)) = field_layout(ui, field) else {
            if self.go.is_some() {
                ui.ctx().request_repaint();
            }
            return;
        };
        let place = |at: usize| galley.pos_from_cursor(CCursor::new(at)).translate(pos.to_vec2()).expand2(vec2(0.0, size::control()));
        if let Some(mut go) = self.go.take() {
            let (from, to) = (letters_before(text, go.bytes.start), letters_before(text, go.bytes.end));
            field.select(ui.ctx(), TextSelection::new(from, to));
            ui.scroll_to_rect(place(from), Some(egui::Align::Center));
            // The field sets a selection of its own when it gets the cursor, so this one is set again after that.
            if go.cursor && !text_focused(ui.ctx(), field.id) && go.wait > 0 {
                let _ = focus::request(ui.ctx(), FocusTarget::Id(field.id));
                go.wait = go.wait.saturating_sub(1);
                self.go = Some(go);
                ui.ctx().request_repaint();
            }
        }
        let pointer = ui.input(|input| input.pointer.latest_pos());
        if pointer.is_some_and(|at| self.repairs.iter().any(|button| button.contains(at))) {
            return;
        }
        let now = field.last_selection(ui.ctx());
        if let Some(at) = now.filter(|now| self.seen.is_some_and(|seen| seen != *now)) {
            ui.scroll_to_rect(place(at.caret), None);
        }
        self.seen = now;
    }

    /// The numbers of the lines, a sign at each faulty one, and behind its text what is wrong.
    fn margin(&mut self, ui: &mut Ui, field: &Response, width: f32, font: &FontId, faults: &[&Fault], lines: usize) -> Option<Fault> {
        self.repairs.clear();
        let (pos, galley) = field_layout(ui, field)?;
        if galley.rows.len() < lines {
            let line = field.rect.height() / lines as f32;
            if line.is_finite() && line >= 1.0 && self.line.is_none_or(|known| (known - line).abs() > 0.01) {
                self.line = Some(line);
                ui.ctx().request_repaint();
            }
        }
        let look = Look::of(ui);
        let small = FontId::proportional(size::SMALL);
        let font = galley.job.sections.first().map_or(font, |part| &part.format.font_id);
        let margin = Rect::from_min_max(pos2(field.rect.left() - width, field.rect.top()), field.rect.left_bottom());
        let clip = ui.clip_rect();
        let mut wanted = None;
        for row in line_places(&galley) {
            let (top, bottom) = (pos.y + row.top, pos.y + row.bottom);
            if bottom < clip.top() {
                continue;
            }
            if top > clip.bottom() {
                break;
            }
            ui.painter().text(pos2(margin.right() - gap::s(), top), Align2::RIGHT_TOP, row.line, font.clone(), look.quiet);
            let here: Vec<&Fault> = faults.iter().filter(|fault| fault.line == row.line).copied().collect();
            let Some(worst) = here.iter().find(|fault| fault.error).or(here.first()) else { continue };
            let ink = if worst.error { look.bad } else { look.warn };
            let sign = Rect::from_min_max(pos2(margin.left(), top), pos2(margin.left() + size::ICON, bottom));
            icons::paint(ui.painter(), sign.center(), if worst.error { "error" } else { "warning" }, size::ICON, ink);
            let all: Vec<&str> = here.iter().map(|fault| fault.words.as_str()).collect();
            ui.interact(sign, field.id.with(("sign", row.line)), Sense::hover()).on_hover_text(told(&all.join("\n")));
            // The message stands under its line where no code is there, else behind the line.
            let below = text_of_line(&galley, row.line.saturating_add(1)).is_empty();
            let high = bottom - top;
            let room = if below {
                Rect::from_min_max(pos2(pos.x, bottom + 2.0), pos2(field.rect.right() - gap::s(), bottom + high + 6.0))
            } else {
                Rect::from_min_max(
                    pos2((pos.x + row.end + gap::l()).min(field.rect.right() - gap::s()), top),
                    pos2(field.rect.right() - gap::s(), bottom),
                )
            };
            if room.width() <= 40.0 {
                continue;
            }
            ui.painter().rect_filled(room, size::RADIUS, ink.gamma_multiply(0.1));
            let message = ui.interact(room, field.id.with(("said", row.line)), Sense::hover());
            message.on_hover_text(told(&all.join("\n")));
            let mut inside = room.shrink2(vec2(gap::s(), 0.0));
            if let Some(repair) = here.iter().find(|fault| fault.fix.is_some()) {
                let title = told(repair.fix.as_deref().unwrap_or_default()).replace('`', "");
                let mut words = ui.painter().layout_no_wrap(title.clone(), small.clone(), look.hold);
                if words.size().x > 0.5 * inside.width() {
                    words = ui.painter().layout_no_wrap(t("Fix").to_owned(), small.clone(), look.hold);
                }
                let place = Rect::from_min_max(
                    pos2(inside.right() - words.size().x - 2.0 * gap::s(), room.top() + 1.0),
                    pos2(inside.right(), room.bottom() - 1.0),
                );
                self.repairs.push(place);
                let button = ui.interact(place, field.id.with(("fix", row.line)), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
                button.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, t("Fix")));
                ui.painter().rect(
                    place,
                    size::RADIUS,
                    if button.hovered() { look.hover } else { look.paper },
                    egui::Stroke::new(1.0, look.edge),
                    egui::StrokeKind::Inside,
                );
                ui.painter().galley(place.center() - 0.5 * words.size(), words, look.hold);
                if button.on_hover_text(title).clicked() {
                    wanted = Some((*repair).clone());
                }
                inside.max.x = place.left() - gap::s();
            }
            glyphcraft_kit::controls::words_in(ui, inside, told_as(&worst.words), small.clone(), ink, Align2::LEFT_CENTER);
        }
        wanted
    }
}

/// The colors of code, from the theme.
struct Inks {
    look: Look,
    series: Vec<Color32>,
}

impl Inks {
    fn of(ui: &Ui) -> Inks {
        let series = Env::of(ui).tokens.color.data.series.iter().map(|color| Color32::from(Srgba::from(*color))).collect();
        Inks { look: Look::of(ui), series }
    }

    fn of_kind(&self, kind: HighlightKind) -> Color32 {
        let series = |at: usize| self.series.get(at).copied().unwrap_or(self.look.text);
        match kind {
            HighlightKind::Keyword | HighlightKind::Tag => self.look.hold,
            HighlightKind::GlyphName => self.look.text,
            HighlightKind::ClassName => series(5),
            HighlightKind::LookupName => series(1),
            HighlightKind::Number => series(7),
            HighlightKind::String => series(2),
            HighlightKind::Token => series(3),
            HighlightKind::Comment | HighlightKind::Punctuation => self.look.quiet,
        }
    }
}

/// A line of the code as it is laid out: its number, and where its first row and the end of its last one are.
struct Place {
    line: u64,
    top: f32,
    bottom: f32,
    end: f32,
}

fn line_places(galley: &Galley) -> Vec<Place> {
    let mut places: Vec<Place> = Vec::new();
    let mut starts = true;
    for row in &galley.rows {
        let rect = row.rect();
        if starts {
            let line = places.last().map_or(1, |last| last.line.saturating_add(1));
            places.push(Place { line, top: rect.top(), bottom: rect.bottom(), end: rect.right() });
        } else if let Some(last) = places.last_mut() {
            last.end = rect.right();
        }
        starts = row.ends_with_newline;
    }
    places
}

/// What stands in the line `line` of the code as it is laid out, from 1.
fn text_of_line(galley: &Galley, line: u64) -> &str {
    let at = usize::try_from(line.saturating_sub(1)).unwrap_or(usize::MAX);
    galley.job.text.split('\n').nth(at).unwrap_or_default().trim()
}

/// The room of the signs and of the highest number.
fn numbers_width(ui: &Ui, text: &str, font: &FontId) -> f32 {
    let lines = text.bytes().filter(|byte| *byte == b'\n').count().saturating_add(1);
    let digits = lines.to_string().len().max(2);
    size::ICON + gap::s() + ui.ctx().fonts_mut(|fonts| fonts.glyph_width(font, '0')) * digits as f32 + gap::s()
}

/// Where the selection `at` of `before` is in `after`, which differs in one place or more.
fn moved(before: &str, after: &str, at: TextSelection) -> TextSelection {
    let same = before.chars().zip(after.chars()).take_while(|(a, b)| a == b).count();
    let (old, new) = (before.chars().count(), after.chars().count());
    let shift = |letter: usize| if letter <= same { letter } else { letter.saturating_add(new).saturating_sub(old).max(same) };
    let range = at.range();
    TextSelection::new(shift(range.start), shift(range.end))
}

/// Whether the letter before byte `at` can belong to a name.
fn begins_a_name(text: &str, at: usize) -> bool {
    text.get(..at)
        .and_then(|before| before.chars().next_back())
        .is_some_and(|c| c.is_alphanumeric() || matches!(c, '_' | '.' | '-' | '@' | '$' | '{'))
}

/// The byte where the letter `at` begins, or the end.
pub fn byte_of(text: &str, at: usize) -> usize {
    text.char_indices().nth(at).map_or(text.len(), |(byte, _)| byte)
}

fn letters_before(text: &str, byte: usize) -> usize {
    text.char_indices().take_while(|(at, _)| *at < byte).count()
}

fn spans_lines(text: &str, at: TextSelection) -> bool {
    let range = at.range();
    text.get(byte_of(text, range.start)..byte_of(text, range.end)).is_some_and(|inside| inside.contains('\n'))
}

/// Rewrites the whole lines that `at` touches. A selection that ends at the start of a line leaves that line out.
fn rewrite(text: &str, at: TextSelection, new: impl Fn(&str) -> String) -> Option<Change> {
    let range = at.range();
    let (from, mut to) = (byte_of(text, range.start), byte_of(text, range.end));
    if to > from && text.get(..to).is_some_and(|before| before.ends_with('\n')) {
        to = to.saturating_sub(1);
    }
    let start = text.get(..from).and_then(|before| before.rfind('\n')).map_or(0, |at| at.saturating_add(1));
    let end = text.get(to..).and_then(|after| after.find('\n')).map_or(text.len(), |at| to.saturating_add(at));
    let block = text.get(start..end).filter(|block| block.len() <= MAX_EDIT)?;
    let insert = block.split('\n').map(new).collect::<Vec<_>>().join("\n");
    if insert == block {
        return None;
    }
    let first = letters_before(text, start);
    let (old, now) = (block.chars().count(), insert.chars().count());
    let select = if at.is_empty() {
        TextSelection::caret_at(at.caret.saturating_add(now).saturating_sub(old).max(first))
    } else {
        TextSelection::new(first, first.saturating_add(now))
    };
    Some(Change { replace: TextSelection::new(first, first.saturating_add(old)), insert, select })
}

fn indentation(line: &str) -> (&str, &str) {
    let body = line.trim_start_matches([' ', '\t']);
    line.split_at_checked(line.len().saturating_sub(body.len())).unwrap_or(("", line))
}

fn indent(text: &str, at: TextSelection, more: bool) -> Option<Change> {
    const SPACES: usize = 4;
    rewrite(text, at, |line| {
        if more {
            return if line.is_empty() { String::new() } else { format!("\t{line}") };
        }
        let spaces = line.len().saturating_sub(line.trim_start_matches(' ').len()).min(SPACES);
        line.strip_prefix('\t').or_else(|| line.get(spaces..)).unwrap_or(line).to_owned()
    })
}

/// Puts `#` before the lines, or takes it away when all of them have one.
fn toggle_comments(text: &str, at: TextSelection) -> Option<Change> {
    let touched = rewrite(text, at, |line| format!("{line}#"))?;
    let range = touched.replace.range();
    let block = text.get(byte_of(text, range.start)..byte_of(text, range.end))?;
    let all = block.split('\n').filter(|line| !line.trim().is_empty()).all(|line| line.trim_start().starts_with('#'));
    rewrite(text, at, |line| {
        let (lead, body) = indentation(line);
        if body.is_empty() {
            line.to_owned()
        } else if all {
            let rest = body.strip_prefix('#').unwrap_or(body);
            format!("{lead}{}", rest.strip_prefix(' ').unwrap_or(rest))
        } else {
            format!("{lead}# {body}")
        }
    })
}

fn new_line(text: &str, at: TextSelection) -> Change {
    let range = at.range();
    let from = byte_of(text, range.start);
    let start = text.get(..from).and_then(|before| before.rfind('\n')).map_or(0, |at| at.saturating_add(1));
    let insert = format!("\n{}", indentation(text.get(start..from).unwrap_or_default()).0);
    let caret = range.start.saturating_add(insert.chars().count());
    Change { replace: at, insert, select: TextSelection::caret_at(caret) }
}

/// The bytes of the bracket beside the letter `caret`, the one before it first, and of its partner.
fn brackets(text: &str, caret: usize) -> Vec<usize> {
    let at = byte_of(text, caret);
    let before = text.get(..at).and_then(|before| before.char_indices().next_back());
    let after = text.get(at..).and_then(|after| after.chars().next()).map(|c| (at, c));
    [before, after].into_iter().flatten().find_map(|(byte, c)| Some(vec![byte, partner(text, byte, c)?])).unwrap_or_default()
}

fn partner(text: &str, at: usize, c: char) -> Option<usize> {
    const PAIRS: [(char, char); 3] = [('(', ')'), ('[', ']'), ('{', '}')];
    let (open, close) = PAIRS.into_iter().find(|(open, close)| c == *open || c == *close)?;
    let (same, other) = if c == open { (open, close) } else { (close, open) };
    let mut depth = 0_usize;
    let mut ends = |found: char| {
        if found == same {
            depth = depth.saturating_add(1);
        } else if found == other {
            depth = depth.saturating_sub(1);
            return depth == 0;
        }
        false
    };
    if c == open {
        text.get(at..)?.char_indices().take(MAX_SCAN).find(|(_, found)| ends(*found)).map(|(byte, _)| at.saturating_add(byte))
    } else {
        text.get(..at.saturating_add(c.len_utf8()))?.char_indices().rev().take(MAX_SCAN).find(|(_, found)| ends(*found)).map(|(byte, _)| byte)
    }
}
