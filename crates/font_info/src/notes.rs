//! 22.1.5 Notes: text about the font, which stays in the font and never goes into an export. Its Markdown is colored.

use std::ops::Range;

use craft::ui::contract::{Bind, Props as _, Show as _, Sizing};
use craft::ui::text::TextField;
use craft_ext::ui::text::{Highlight, HighlightText as _};
use egui::{FontId, Ui, UiBuilder};
use glyphcraft_kit::{Cx, Look, gap, json, size, t};

use crate::page::AROUND;
use crate::sheet::{Hand, Underway};

/// The longest note, in bytes, that is colored, and the most colored pieces of one.
const MAX_HIGHLIGHTED: usize = 256 * 1024;
const MAX_SPANS: usize = 10_000;
/// The longest note the field takes, in letters.
const MOST: usize = 1024 * 1024;
/// A pause in typing after which the font has the text, in seconds.
const PAUSE: f64 = 0.7;
/// What the edge of the field takes of its height.
const EDGE: f32 = 10.0;

#[derive(Default)]
pub struct Notes {
    /// What was typed and isn't in the font yet, and when.
    typed: Option<(String, f64)>,
    /// What was given to the font last: it stands in the field until the font has it.
    given: Option<(String, Underway)>,
}

impl Notes {
    /// Whether something was typed that the font doesn't have yet.
    pub fn is_typing(&self) -> bool {
        self.typed.is_some()
    }

    /// Gives the font what was typed, before the page or the window goes.
    pub fn save(&mut self, cx: &Cx<'_>, hand: &Hand) {
        let Some((text, _)) = self.typed.take() else { return };
        self.given.take_if(|(_, underway)| !underway.is_on());
        let now = self.given.as_ref().map(|(text, _)| text).or(cx.font().map(|font| &font.note));
        if now.is_some_and(|now| *now != text) {
            let underway = hand.typed(cx, "font.note.set", json!({"text": text}));
            self.given = Some((text, underway));
        }
    }

    pub fn show(&mut self, ui: &mut Ui, cx: &Cx<'_>, hand: &Hand) {
        let Some(font) = cx.font() else { return };
        self.given.take_if(|(_, underway)| !underway.is_on());
        // The field alone, with the room of a page around it.
        let room = ui.available_rect_before_wrap().shrink(AROUND - gap::m());
        let ui = &mut ui.new_child(UiBuilder::new().id_salt("notes").max_rect(room));
        let line = ui.fonts_mut(|fonts| fonts.row_height(&FontId::proportional(size::WORDS))).ceil().max(1.0);
        let lines = ((ui.available_height() - EDGE) / line).floor().max(4.0) as usize;
        let out = TextField::new(t("Font Note"), Bind::given(self.given.as_ref().map_or(&font.note, |(text, _)| text).clone()))
            .sizing(Sizing::FillWidth)
            .lines(lines)
            .max_lines(lines)
            .limit(MOST)
            .escape_keeps()
            .id_salt("Font Note")
            .show(ui);
        let look = Look::of(ui);
        out.highlight_text(ui, |text| {
            let colored = highlight(text).into_iter().map(|(range, form)| match form {
                Form::Heading | Form::Bold => Highlight::ink(range, look.hold),
                Form::Italic => Highlight::underline(range, look.quiet),
                Form::Link => Highlight { underline: Some(look.hold), ..Highlight::ink(range, look.hold) },
                Form::Mark => Highlight::ink(range, look.quiet),
            });
            colored.collect()
        });
        let now = ui.input(|input| input.time);
        if let Some(text) = out.events.value() {
            self.typed = Some((text.clone(), now));
        }
        let left = out.events.committed().is_some();
        let Some((_, since)) = &self.typed else { return };
        let wait = PAUSE - (now - since);
        if wait > 0.0 && !left {
            ui.ctx().request_repaint_after_secs(wait as f32);
        } else {
            self.save(cx, hand);
        }
    }
}

/// What a span of a note is in Markdown.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Form {
    Heading,
    Bold,
    Italic,
    /// A link's text or address.
    Link,
    /// The Markdown characters themselves.
    Mark,
}

/// The Markdown spans of `text`, in order, none overlapping: headings of one to six number signs, bold, italic, inline
/// links and autolinks, each within its line. None for a text past [`MAX_HIGHLIGHTED`] bytes.
pub fn highlight(text: &str) -> Vec<(Range<usize>, Form)> {
    let mut out = Vec::new();
    if text.len() > MAX_HIGHLIGHTED {
        return out;
    }
    let mut start = 0;
    for line in text.split_inclusive('\n') {
        if out.len() >= MAX_SPANS {
            break;
        }
        let body = line.trim_end_matches(['\n', '\r']);
        line_spans(body, start, &mut out);
        start += line.len();
    }
    out
}

/// The spans of the line `line`, which starts at byte `at` of the note.
fn line_spans(line: &str, at: usize, out: &mut Vec<(Range<usize>, Form)>) {
    let signs = line.bytes().take_while(|b| *b == b'#').count();
    if (1..=6).contains(&signs) && line.get(signs..).is_some_and(|rest| rest.is_empty() || rest.starts_with(' ')) {
        out.push((at..at + signs, Form::Mark));
        if line.len() > signs {
            out.push((at + signs..at + line.len(), Form::Heading));
        }
        return;
    }
    let mut i = 0;
    // Each search for a closing mark that failed, so a line of opening marks alone is read once.
    let mut none_after: [bool; 5] = [false; 5];
    while i < line.len() && out.len() < MAX_SPANS {
        let Some(rest) = line.get(i..) else { break };
        let before = line.get(..i).and_then(|s| s.chars().next_back());
        if let Some(len) = span(rest, before, &mut none_after, at + i, out) {
            i += len;
        } else {
            i += rest.chars().next().map_or(1, char::len_utf8);
        }
    }
}

/// The span `rest` starts with, pushed to `out` as spans at byte `at`; its length in bytes.
fn span(rest: &str, before: Option<char>, none_after: &mut [bool; 5], at: usize, out: &mut Vec<(Range<usize>, Form)>) -> Option<usize> {
    for (slot, (mark, form)) in [("**", Form::Bold), ("__", Form::Bold), ("*", Form::Italic), ("_", Form::Italic)].into_iter().enumerate() {
        if none_after.get(slot).copied().unwrap_or(false) || !rest.starts_with(mark) {
            continue;
        }
        let inner = rest.get(mark.len()..)?;
        if mark.starts_with('_') && before.is_some_and(char::is_alphanumeric) {
            continue;
        }
        if inner.starts_with(char::is_whitespace) || inner.is_empty() {
            continue;
        }
        let Some(end) = inner.find(mark).filter(|end| *end > 0) else {
            if let Some(none) = none_after.get_mut(slot) {
                *none = !inner.contains(mark);
            }
            continue;
        };
        let after = inner.get(end + mark.len()..).and_then(|s| s.chars().next());
        if mark.starts_with('_') && after.is_some_and(char::is_alphanumeric) || inner.get(..end).is_some_and(|s| s.ends_with(char::is_whitespace)) {
            continue;
        }
        let (a, b) = (at + mark.len(), at + mark.len() + end);
        out.push((at..a, Form::Mark));
        out.push((a..b, form));
        out.push((b..b + mark.len(), Form::Mark));
        return Some(end + 2 * mark.len());
    }
    if let Some(none) = none_after.get_mut(4)
        && !*none
        && rest.starts_with('[')
    {
        // The text holds no bracket, so a run of opening brackets is not searched to the line's end from each.
        let mid = rest.get(1..).and_then(|t| t.find(['[', ']'])).map(|n| n + 1);
        let mid = mid.filter(|mid| *mid > 1 && rest.get(*mid..).is_some_and(|t| t.starts_with("](")));
        match mid.map(|mid| (mid, rest.get(mid + 2..).and_then(|t| t.find(')')))) {
            Some((mid, Some(close))) => {
                let close = mid + 2 + close;
                out.push((at..at + 1, Form::Mark));
                out.push((at + 1..at + mid, Form::Link));
                out.push((at + mid..at + mid + 2, Form::Mark));
                out.push((at + mid + 2..at + close, Form::Link));
                out.push((at + close..at + close + 1, Form::Mark));
                return Some(close + 1);
            }
            Some((_, None)) => *none = true,
            None => {}
        }
    }
    let address = rest.strip_prefix('<')?;
    if !["http://", "https://", "mailto:"].iter().any(|s| address.starts_with(s)) {
        return None;
    }
    let end = address.find(['>', ' ', '<']).filter(|end| address.get(*end..).is_some_and(|s| s.starts_with('>')))?;
    out.push((at..at + 1, Form::Mark));
    out.push((at + 1..at + 1 + end, Form::Link));
    out.push((at + 1 + end..at + 2 + end, Form::Mark));
    Some(end + 2)
}
