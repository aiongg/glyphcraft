//! Typing with the Text tool: letters, Return, Backspace and the arrows, at the text cursor.

use egui::{Event, Key, Ui};
use glyphcraft_kit::engine::model::Font;
use glyphcraft_kit::state::Mode;
use glyphcraft_kit::{Caret, Place, View, json, plain};

use crate::Page;

/// The most characters taken at once: a longer text is pasted by mistake.
const MOST: usize = 20_000;

enum Typed {
    Letters(Vec<String>),
    Line,
    Back,
    Forward,
    Step(isize),
    /// To the place beside it on the screen.
    To(Caret),
    /// To the next space, or the one before.
    Word(bool),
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
    if spaced(ui, page) {
        return;
    }
    let Some(mut caret) = page.cx.tab().map(glyphcraft_kit::state::Tab::caret) else { return };
    let left = page.plan.caret(caret.line, caret.at).is_some_and(|(_, row)| row.right_to_left);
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
                    Key::ArrowLeft if modifiers.alt => Some(Typed::Word(left)),
                    Key::ArrowRight if modifiers.alt => Some(Typed::Word(!left)),
                    Key::ArrowLeft | Key::ArrowRight => {
                        let right = *key == Key::ArrowRight;
                        Some(match page.plan.beside(caret.line, caret.at, right) {
                            Some(at) => {
                                caret.at = at;
                                Typed::To(caret)
                            }
                            None => Typed::Step(if left == right { -1 } else { 1 }),
                        })
                    }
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
                Typed::To(caret) => tab.set_caret(caret),
                Typed::Word(on) => {
                    let letters = tab.lines().get(line).map(|line| line.letters.as_slice()).unwrap_or_default();
                    let space = |at: usize| letters.get(at).is_some_and(|letter| letter == "space");
                    let at = if on {
                        (at.saturating_add(1)..letters.len()).find(|at| space(*at)).unwrap_or(letters.len())
                    } else {
                        (1..at).rev().find(|at| space(at.saturating_sub(1))).unwrap_or(0)
                    };
                    tab.set_caret(Caret { line, at });
                }
                Typed::Up(true) => tab.set_caret(Caret { line: line.saturating_sub(1), at }),
                Typed::Up(false) => tab.set_caret(Caret { line: line.saturating_add(1), at }),
                Typed::End(end) => tab.set_caret(Caret { line, at: if end { usize::MAX } else { 0 } }),
            }
        }
        tab.leave_text();
    });
    ui.ctx().request_repaint();
}

/// ← and → with ⌘ change the right side of the letter after the cursor, with ⌥⌘ its left side, with ⌃⌘ they move its
/// drawing, and with ⌃⌥ they kern the pair at the cursor; off a Mac that is Alt alone. ⇧ takes 10. `true` when one was pressed.
fn spaced(ui: &Ui, page: &Page<'_>) -> bool {
    let mac = cfg!(target_os = "macos");
    let pressed = ui.input(|input| {
        input.events.iter().find_map(|event| match event {
            Event::Key { key: key @ (Key::ArrowLeft | Key::ArrowRight), pressed: true, modifiers, .. } => Some((*key == Key::ArrowRight, *modifiers)),
            _ => None,
        })
    });
    let (Some((wider, held)), Some(tab)) = (pressed, page.cx.tab()) else { return false };
    let kerns = if mac { held.ctrl && held.alt && !held.command } else { held.alt && !held.ctrl };
    let (Caret { line, at }, by) = (tab.caret(), if held.shift { 10 } else { 1 });
    let letter = |at: Option<usize>| at.and_then(|letter| tab.shown_letter(Place { line, letter })).map(str::to_owned);
    let Some(master) = page.plan.rows.iter().find(|row| row.line == line).map(|row| row.master.clone()) else { return false };
    if kerns {
        if tab.mode == Mode::Spacing {
            page.cx.say("Kerning is off in the mode Spacing".to_owned());
        } else if let (Some(left), Some(right)) = (letter(at.checked_sub(1)), letter(Some(at))) {
            let command = if wider { "kerning.increaseLeft" } else { "kerning.decreaseLeft" };
            let direction = if page.plan.reads_left(line, at) { "rtl" } else { "ltr" };
            page.cx.run(command, json!({ "left": left, "right": right, "master": master, "direction": direction, "amount": by }));
        }
        return true;
    }
    if !held.command {
        return false;
    }
    let command = match (mac && held.ctrl, held.alt, wider) {
        (true, _, true) => "spacing.shiftOutlineRight",
        (true, _, false) => "spacing.shiftOutlineLeft",
        (_, true, true) => "spacing.increaseLeftSidebearing",
        (_, true, false) => "spacing.decreaseLeftSidebearing",
        (_, _, true) => "spacing.increaseRightSidebearing",
        (_, _, false) => "spacing.decreaseRightSidebearing",
    };
    if tab.mode == Mode::Kerning {
        page.cx.say("Spacing is locked in the mode Kerning".to_owned());
    } else if let Some(name) = letter(Some(at)) {
        page.cx.work(move |session, _, _| match session.execute(command, &json!({ "glyphs": [name], "layer": master, "amount": by })) {
            Ok(reply) if reply.get("skipped").and_then(|skipped| skipped.as_array()).is_some_and(|skipped| !skipped.is_empty()) => {
                Some(format!("{name} keeps its sides: it is locked, or its components set them"))
            }
            Ok(_) => None,
            Err(e) => Some(plain(&e)),
        });
    }
    true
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
