//! Typing with the Text tool: letters, Return, Backspace and the arrows, at the text cursor.

use egui::{Event, Key, Ui};
use glyphcraft_kit::engine::model::Font;
use glyphcraft_kit::{Caret, View};

use crate::Page;

/// The most characters taken at once: a longer text is pasted by mistake.
const MOST: usize = 20_000;

enum Typed {
    Letters(Vec<String>),
    Line,
    Back,
    Forward,
    Step(isize),
    /// A line up or down.
    Up(bool),
    /// The start or the end of the line.
    End(bool),
}

pub(crate) fn take(ui: &Ui, page: &Page<'_>) {
    let Some(font) = page.cx.font() else { return };
    if ui.ctx().egui_wants_keyboard_input() {
        return;
    }
    let mut typed = Vec::new();
    let mut missing = String::new();
    ui.input(|input| {
        for event in &input.events {
            match event {
                Event::Text(text) | Event::Paste(text) => letters(font, text, &mut typed, &mut missing),
                Event::Key { key, pressed: true, modifiers, .. } if !modifiers.command && !modifiers.ctrl => typed.extend(match key {
                    Key::Enter => Some(Typed::Line),
                    Key::Backspace => Some(Typed::Back),
                    Key::Delete => Some(Typed::Forward),
                    Key::ArrowLeft => Some(Typed::Step(-1)),
                    Key::ArrowRight => Some(Typed::Step(1)),
                    Key::ArrowUp => Some(Typed::Up(true)),
                    Key::ArrowDown => Some(Typed::Up(false)),
                    Key::Home => Some(Typed::End(false)),
                    Key::End => Some(Typed::End(true)),
                    _ => None,
                }),
                _ => {}
            }
        }
    });
    if !missing.is_empty() {
        page.cx.say(format!("The font has no glyph for {missing}"));
    }
    if typed.is_empty() {
        return;
    }
    page.cx.change_tab(move |tab| {
        for typed in typed {
            let Caret { line, at } = tab.caret();
            match typed {
                Typed::Letters(letters) => tab.insert(letters),
                Typed::Line => {
                    tab.new_line();
                    // The new line can't be seen beside the old one from nearer.
                    tab.go(View::AllLines);
                }
                Typed::Back => tab.delete_back(),
                Typed::Forward => {
                    tab.step_caret(1);
                    if tab.caret() != (Caret { line, at }) {
                        tab.delete_back();
                    }
                }
                Typed::Step(by) => tab.step_caret(by),
                Typed::Up(true) => tab.set_caret(Caret { line: line.saturating_sub(1), at }),
                Typed::Up(false) => tab.set_caret(Caret { line: line.saturating_add(1), at }),
                Typed::End(end) => tab.set_caret(Caret { line, at: if end { usize::MAX } else { 0 } }),
            }
        }
        tab.leave_text();
    });
    ui.ctx().request_repaint();
}

/// The glyphs of a text, and the characters the font has none for.
fn letters(font: &Font, text: &str, typed: &mut Vec<Typed>, missing: &mut String) {
    let mut row = Vec::new();
    for character in text.chars().take(MOST) {
        if character == '\n' {
            typed.push(Typed::Letters(std::mem::take(&mut row)));
            typed.push(Typed::Line);
            continue;
        }
        let code = u32::from(character);
        match font.glyphs.iter().find(|glyph| glyph.unicodes.contains(&code)) {
            Some(glyph) => row.push(glyph.name.to_string()),
            None if character.is_control() || missing.contains(character) || missing.chars().count() >= 12 => {}
            None => missing.push(character),
        }
    }
    if !row.is_empty() {
        typed.push(Typed::Letters(row));
    }
}
