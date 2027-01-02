//! Typing with the Text tool: letters, Return, Backspace and the arrows, at the text cursor.

use std::sync::Arc;

use egui::{Align2, Event, FontId, Id, Key, Ui, vec2};
use glyphcraft_kit::engine::model::Font;
use glyphcraft_kit::state::{Line, Mode, Tab};
use glyphcraft_kit::{Caret, Cx, Front, Place, Value, clip, gap, json, plain, size, t};
use glyphcraft_spacing::kerning::{Direction, KernIndex};
use glyphcraft_widgets::copied_glyphs;
use glyphcraft_widgets::pair_context::PairContext;

use crate::plan::Flow;
use crate::{Page, accents, behind, gaps, put};

/// The most characters taken at once: a longer text is pasted by mistake.
const MOST: usize = 20_000;
/// The longest glyph name that is read back from a line.
const MOST_NAME: usize = 64;

enum Typed {
    Letters(Vec<String>),
    Line,
    Back,
    Forward,
    Step(isize),
    /// To the place beside it on the screen; `true` when that is further on in the text.
    To(Caret, bool),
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
    if !page.cx.types_line() {
        put::typed(ui, page);
        return;
    }
    if spaced(ui, page) {
        return;
    }
    let Some(mut caret) = page.cx.tab().map(glyphcraft_kit::state::Tab::caret) else { return };
    let left = page.plan.caret(caret.line, caret.at).is_some_and(|(_, row)| row.right_to_left);
    let mut typed = Vec::new();
    let mut missing = String::new();
    let (mut pasted, mut ends) = (false, false);
    let (mut words, mut refused) = (None, None);
    let mut lacking = String::new();
    let flow = page.plan.flow;
    ui.input(|input| {
        for event in &input.events {
            match event {
                // A space or a slash ends a name after a slash: each is taken on its own, so that the name before it is read.
                Event::Text(text) => {
                    for part in text.split_inclusive([' ', '/']) {
                        ends |= part.ends_with([' ', '/']);
                        letters(font, part, false, &mut typed, &mut missing);
                    }
                }
                Event::Paste(text) => {
                    // Glyphs copied in Glyphs stand in the line as letters.
                    let glyphs = glyphs_as_text(font, text);
                    let text = glyphs.as_ref().map_or(text, |(slashed, lacks)| {
                        lacking.clone_from(lacks);
                        slashed
                    });
                    refused = clip::no_words(text);
                    if refused.is_some() {
                        continue;
                    }
                    pasted = true;
                    words = Some(text.clone());
                    letters(font, text, true, &mut typed, &mut missing);
                }
                Event::Key { key, pressed: true, modifiers, .. } if !modifiers.command && !modifiers.ctrl => typed.extend(
                    match along_line(flow, *key) {
                        _ if modifiers.alt && matches!(key, Key::ArrowUp | Key::ArrowDown) => None,
                        Key::Enter => Some(Typed::Line),
                        Key::Backspace => Some(Typed::Back),
                        Key::Delete => Some(Typed::Forward),
                        Key::ArrowLeft if modifiers.alt => Some(Typed::Word(left)),
                        Key::ArrowRight if modifiers.alt => Some(Typed::Word(!left)),
                        Key::ArrowLeft | Key::ArrowRight => {
                            let right = along_line(flow, *key) == Key::ArrowRight;
                            Some(match page.plan.beside(caret.line, caret.at, right) {
                                Some(at) => {
                                    caret.at = at;
                                    Typed::To(caret, left != right)
                                }
                                None => Typed::Step(if left == right { -1 } else { 1 }),
                            })
                        }
                        // Only the plain arrows go from line to line, and with ⇧ they select. With ⌥ they show another master.
                        Key::ArrowUp | Key::ArrowDown if modifiers.alt => None,
                        Key::ArrowUp => Some(Typed::Up(true)),
                        Key::ArrowDown => Some(Typed::Up(false)),
                        Key::Home => Some(Typed::End(false)),
                        Key::End => Some(Typed::End(true)),
                        _ => None,
                    }
                    .map(|typed| (typed, modifiers.shift)),
                ),
                _ => {}
            }
        }
    });
    if let Some(why) = refused {
        page.cx.say(why);
    }
    if !lacking.is_empty() {
        page.cx.say(format!("Not in the font yet: {lacking}"));
    }
    if !missing.is_empty() {
        page.cx.say(format!("Not in the font yet: {missing}. Double-click it with Select to add it"));
    }
    if typed.is_empty() {
        return;
    }
    if missing.is_empty()
        && let ([(Typed::Letters(row), _)], Some(tab)) = (typed.as_slice(), page.cx.tab())
        && let ([accent], Some(master)) = (row.as_slice(), page.cx.master_at(Place { line: caret.line, letter: caret.at }))
        && let Some(before) = tab.lines().get(caret.line).and_then(|line| line.letters.get(..caret.at))
        && let Some(words) = accents::unplaced(font, master, before, accent)
    {
        // The font's own code can place what the anchors don't.
        let start = before.len().saturating_sub(8);
        let mut glyphs: Vec<String> = before.get(start..).unwrap_or_default().to_vec();
        glyphs.push(accent.clone());
        let question = json!({ "master": master, "glyphs": glyphs });
        page.cx.look(move |session, _, _| {
            let answer = session.query("font.markPlaced", &question).ok();
            let placed = answer.and_then(|answer| answer.get("placed").and_then(Value::as_bool));
            (placed != Some(true)).then_some(words)
        });
    }
    if pasted {
        let copied = words.and_then(|words| looks_of(ui.ctx(), font, &words));
        page.cx.change_tab(move |tab| {
            tab.as_one(|tab| {
                let first = tab.text_selection().map_or_else(|| tab.caret(), |(from, _)| from).line;
                carry_out(tab, None, typed);
                if let Some(looks) = copied {
                    tab.dress(first, &looks);
                }
            });
            tab.leave_text();
        });
    } else if ends {
        page.cx.look(move |session, desk, stand| {
            if let Front::Tab(id) = stand.front
                && let Some(tab) = desk.tab_mut(id)
            {
                carry_out(tab, session.font().ok(), typed);
                tab.leave_text();
            }
            None
        });
    } else {
        page.cx.change_tab(move |tab| {
            carry_out(tab, None, typed);
            tab.leave_text();
        });
    }
    ui.ctx().request_repaint();
}

/// The key that does the same in a line: in columns ↑ and ↓ go along the column, and ← and → from column to column.
fn along_line(flow: Flow, key: Key) -> Key {
    let Flow::Columns { rightward } = flow else { return key };
    match key {
        Key::ArrowUp => Key::ArrowLeft,
        Key::ArrowDown => Key::ArrowRight,
        Key::ArrowLeft if rightward => Key::ArrowUp,
        Key::ArrowLeft => Key::ArrowDown,
        Key::ArrowRight if rightward => Key::ArrowDown,
        Key::ArrowRight => Key::ArrowUp,
        other => other,
    }
}

/// `font`: the names typed after a slash become their glyphs.
fn carry_out(tab: &mut Tab, font: Option<&Font>, typed: Vec<(Typed, bool)>) {
    for (typed, shift) in typed {
        let Caret { line, at } = tab.caret();
        let moves = !matches!(typed, Typed::Letters(_) | Typed::Line | Typed::Back | Typed::Forward);
        let (from, held) = (tab.text_from(), tab.text_selection());
        match typed {
            // Without ⇧ an arrow goes to the end of what is selected.
            Typed::Step(by) if !shift && held.is_some() => {
                tab.set_caret(held.map_or(Caret { line, at }, |(start, end)| if by > 0 { end } else { start }))
            }
            Typed::To(_, on) if !shift && held.is_some() => {
                tab.set_caret(held.map_or(Caret { line, at }, |(start, end)| if on { end } else { start }))
            }
            Typed::Forward if held.is_some() => tab.delete_back(),
            Typed::Letters(letters) => {
                tab.insert(letters);
                if let Some(font) = font {
                    set_named(tab, font);
                }
            }
            Typed::Line => tab.new_line(),
            Typed::Back => tab.delete_back(),
            Typed::Forward => tab.as_one(|tab| {
                tab.step_caret(1);
                if tab.caret() != (Caret { line, at }) {
                    tab.delete_back();
                }
            }),
            Typed::Step(by) => tab.step_caret(by),
            Typed::To(caret, _) => tab.set_caret(caret),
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
        if moves && shift {
            let to = tab.caret();
            tab.select_text(from, to);
        }
    }
}

/// What a key has just changed at a letter, for the number that shows there for a moment.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Changed {
    /// The left side, or the top of a letter that stands in a column.
    Left,
    /// The right side, or the bottom.
    Right,
    Both,
    Kerning,
}

#[derive(Clone, Copy)]
struct Flash {
    since: f64,
    tab: glyphcraft_kit::TabId,
    at: Place,
    changed: Changed,
}

/// How long the number stays, in seconds.
const FLASH: f64 = 1.5;

fn flash_id() -> Id {
    Id::new("canvas-spaced")
}

fn flash(ui: &Ui, page: &Page<'_>, at: Place, changed: Changed) {
    let Some(tab) = page.cx.tab() else { return };
    let since = ui.input(|input| input.time);
    ui.ctx().data_mut(|data| data.insert_temp(flash_id(), Flash { since, tab: tab.id, at, changed }));
}

/// The new sidebearing or kerning under the letter whose key has just changed it.
pub(crate) fn changed(ui: &Ui, page: &Page<'_>) {
    let Some(flash) = ui.ctx().data(|data| data.get_temp::<Flash>(flash_id())) else { return };
    let left = FLASH - (ui.input(|input| input.time) - flash.since);
    let (Some(tab), Some(doc)) = (page.cx.tab(), page.cx.doc()) else { return };
    let Some((row, letter)) = page.plan.letter(flash.at).filter(|_| left > 0.0 && tab.id == flash.tab) else { return };
    if row.scale <= 0.0 {
        return;
    }
    let sides = || gaps::sides(page.cx, doc, letter).map(|(a, b)| (a.round(), b.round()));
    let [start, end] = if letter.stands() { ["Top", "Bottom"] } else { ["Left", "Right"] };
    let (x, words) = match flash.changed {
        Changed::Kerning => (letter.edges[0], sides_words("Kerning", (letter.kern / row.scale).round())),
        Changed::Left => match sides() {
            Some((value, _)) => (letter.x, sides_words(start, value)),
            None => return,
        },
        Changed::Right => match sides() {
            Some((_, value)) => (letter.x + letter.advance, sides_words(end, value)),
            None => return,
        },
        Changed::Both => match sides() {
            Some((a, b)) => (letter.x + letter.advance / 2.0, format!("{}  ·  {}", sides_words(start, a), sides_words(end, b))),
            None => return,
        },
    };
    let (spot, align) = if page.plan.flow.columns() {
        page.under(x, row, gap::l())
    } else {
        (page.screen(x, letter.baseline) + vec2(0.0, gap::l()), Align2::CENTER_TOP)
    };
    let painter = ui.painter().with_clip_rect(page.room);
    let galley = painter.layout_no_wrap(words, FontId::proportional(size::WORDS), page.look.paper);
    let pill = align.anchor_size(spot, galley.size()).expand2(vec2(gap::s(), gap::xs()));
    painter.rect_filled(pill, size::RADIUS, page.look.hand);
    painter.galley(pill.min + vec2(gap::s(), gap::xs()), galley, page.look.paper);
    ui.ctx().request_repaint_after(std::time::Duration::from_secs_f64(left));
}

fn sides_words(name: &'static str, value: f64) -> String {
    format!("{} {value}", t(name))
}

/// In columns these are ↑ and ↓, the sides are top and bottom, and an upright pair takes the vertical kerning.
///
/// ← and → with ⌘ change the right side of the letter at the cursor, with ⌥⌘ its left side, with ⌃⌘ they move its
/// drawing, and with ⌃⌥ they kern the pair at the cursor; off a Mac that is Alt alone. ⇧ takes 10. `true` when one was pressed.
fn spaced(ui: &Ui, page: &Page<'_>) -> bool {
    let mac = cfg!(target_os = "macos");
    let columns = page.plan.flow.columns();
    let (back, on) = if columns { (Key::ArrowUp, Key::ArrowDown) } else { (Key::ArrowLeft, Key::ArrowRight) };
    let pressed = ui.input(|input| {
        input.events.iter().find_map(|event| match event {
            Event::Key { key, pressed: true, modifiers, .. } if *key == back || *key == on => Some((*key == on, *modifiers)),
            _ => None,
        })
    });
    let (Some((wider, held)), Some(tab)) = (pressed, page.cx.tab()) else { return false };
    // Alt with ↑ and ↓ shows another master, also in columns.
    let kerns = if mac { held.ctrl && held.alt && !held.command } else { held.alt && !held.ctrl && !columns };
    let (Caret { line, at }, by) = (tab.caret(), if held.shift { 10 } else { 1 });
    let letter = |at: Option<usize>| at.and_then(|letter| tab.shown_letter(Place { line, letter })).map(str::to_owned);
    let stands = |at: Option<usize>| at.and_then(|letter| page.plan.letter(Place { line, letter })).is_some_and(|(_, letter)| letter.stands());
    if kerns {
        let master = page.cx.master_beside(tab.caret());
        if tab.mode == Mode::Spacing {
            page.cx.say("Kerning is off in the mode Spacing".to_owned());
        } else if master.is_none() {
            page.cx.say(glyphcraft_kit::TWO_MASTERS.to_owned());
        } else if let Some(master) = master
            && let (Some(left), Some(right)) = (letter(at.checked_sub(1)), letter(Some(at)))
        {
            let upright = stands(Some(at));
            if stands(at.checked_sub(1)) != upright {
                page.cx.say("No kerning counts between an upright letter and one on its side".to_owned());
                return true;
            }
            flash(ui, page, Place { line, letter: at }, Changed::Kerning);
            if tab.mode == Mode::Context && !upright {
                context(page, &tab.shown_line(line), at, master, if wider { by } else { -by });
                return true;
            }
            let command = if wider { "kerning.increaseLeft" } else { "kerning.decreaseLeft" };
            let direction = match (upright, page.plan.reads_left(line, at)) {
                (true, _) => "vertical",
                (false, true) => "rtl",
                (false, false) => "ltr",
            };
            page.cx.run(command, json!({ "left": left, "right": right, "master": master, "direction": direction, "amount": by }));
        }
        return true;
    }
    if !held.command {
        return false;
    }
    let own = tab.letter_at_cursor();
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
    } else if let (Some(own), Some(name), Some(master)) =
        (own, own.and_then(|own| tab.shown_letter(own)).map(str::to_owned), own.and_then(|own| page.cx.master_at(own)).map(str::to_owned))
    {
        let changed = match (mac && held.ctrl, held.alt) {
            (true, _) => Changed::Both,
            (false, true) => Changed::Left,
            (false, false) => Changed::Right,
        };
        flash(ui, page, own, changed);
        let mut order = (command, json!({ "glyphs": [name], "layer": master, "amount": by }));
        // A letter that stands in a column has a top and a bottom, which are set to numbers.
        if let Some((_, letter)) = page.plan.letter(own).filter(|(_, letter)| letter.stands()) {
            let Some((top, bottom)) = page.cx.doc().and_then(|doc| gaps::sides(page.cx, doc, letter)) else { return true };
            let by = f64::from(if wider { by } else { -by });
            let set = |command: &str, value: f64| json!({ "command": command, "params": { "glyphs": [name], "layer": master, "value": value } });
            let (label, steps) = match changed {
                Changed::Both => {
                    ("Shift Outline", vec![set("spacing.setTopSidebearing", top + by), set("spacing.setBottomSidebearing", bottom - by)])
                }
                Changed::Left => ("Top Side", vec![set("spacing.setTopSidebearing", top + by)]),
                _ => ("Bottom Side", vec![set("spacing.setBottomSidebearing", bottom + by)]),
            };
            order = ("command.batch", json!({ "label": format!("{label} of {name}"), "steps": steps }));
        }
        let (command, params) = order;
        page.cx.work(move |session, _, _| match session.execute(command, &params) {
            Ok(reply) if reply.get("skipped").and_then(|skipped| skipped.as_array()).is_some_and(|skipped| !skipped.is_empty()) => {
                Some(format!("{name} keeps its sides: it is locked, or its components set them"))
            }
            Ok(_) => None,
            Err(e) => Some(plain(&e)),
        });
    }
    true
}

/// Kerns the pair before and after `at` by `by`, only beside the letters around it.
fn context(page: &Page<'_>, letters: &[String], at: usize, master: &str, by: i32) {
    let cx = page.cx;
    let right_to_left = page.plan.reads_left(cx.tab().map_or(0, |tab| tab.caret().line), at);
    let direction = if right_to_left { Direction::Rtl } else { Direction::Ltr };
    let found = cx.font().and_then(|font| PairContext::at(&KernIndex::new(font), direction, master, letters, at));
    match found {
        Some(found) => cx.run("kerning.setContext", found.set(Some(found.value.unwrap_or(0.0) + f64::from(by)))),
        None => cx.say("Context Kerning needs a letter beside the pair".to_owned()),
    }
}

/// The names of the glyphs that `text` types, and the characters the font has none for.
pub(crate) fn names(font: &Font, text: &str, named: bool, missing: &mut String) -> Vec<String> {
    let mut typed = Vec::new();
    letters(font, text, named, &mut typed, missing);
    typed.into_iter().filter_map(|(one, _)| if let Typed::Letters(row) = one { Some(row) } else { None }).flatten().collect()
}

/// Copied glyphs as a text of `/name`s, and the names the font has no glyph for; `None` for any other text.
pub(crate) fn glyphs_as_text(font: &Font, text: &str) -> Option<(String, String)> {
    let text = clip::own(text);
    let names = copied_glyphs::names(text);
    if names.is_empty() {
        return None;
    }
    let (there, lacks): (Vec<String>, Vec<String>) = names.into_iter().take(MOST).partition(|name| font.glyph(name).is_some());
    Some((there.iter().map(|name| format!("/{name} ")).collect(), lacks.join(", ")))
}

/// The glyphs of a text, and the characters the font has none for. `named`: `/a.sc` means the glyph of that name.
fn letters(font: &Font, text: &str, named: bool, typed: &mut Vec<(Typed, bool)>, missing: &mut String) {
    let mut row = Vec::new();
    let mut rest = text;
    let mut joined = false;
    for _ in 0..MOST {
        let mut characters = rest.chars();
        let Some(character) = characters.next() else { break };
        rest = characters.as_str();
        if character == '\n' {
            typed.push((Typed::Letters(std::mem::take(&mut row)), false));
            typed.push((Typed::Line, false));
            joined = false;
            continue;
        }
        if let Some((name, after)) = (named && character == '/').then(|| by_name(font, rest, joined)).flatten() {
            row.push(name);
            rest = after;
            joined = false;
            continue;
        }
        joined = character.is_ascii_alphabetic();
        let code = u32::from(character);
        match font.glyphs.iter().find(|glyph| glyph.unicodes.contains(&code)) {
            Some(glyph) => row.push(glyph.name.to_string()),
            None if character.is_control() => {}
            None => {
                // It stays in the line as a pale letter.
                row.extend(behind::data().map(|data| data.nice_name(code)));
                if !missing.contains(character) && missing.chars().count() < 12 {
                    missing.push(character);
                }
            }
        }
    }
    if !row.is_empty() {
        typed.push((Typed::Letters(row), false));
    }
}

/// The glyph a text after a slash names, and what follows it. A space ends the name and is no letter. `joined`: a letter
/// stands right before the slash.
fn by_name<'t>(font: &Font, text: &'t str, joined: bool) -> Option<(String, &'t str)> {
    let end = text.find(|c: char| !(c.is_alphanumeric() || matches!(c, '.' | '_' | '-'))).unwrap_or(text.len());
    let (name, after) = text.split_at_checked(end)?;
    let glyph = named(font, name, joined)?;
    Some((glyph, after.strip_prefix(' ').unwrap_or(after)))
}

/// The glyph called `name`, where a slash before it means the name. A glyph of one letter with a character is typed as
/// it is, so right behind another letter its slash stays a slash, as in `km/h`.
fn named(font: &Font, name: &str, joined: bool) -> Option<String> {
    let glyph = font.glyph(name)?;
    let plain = joined && name.chars().nth(1).is_none() && !glyph.unicodes.is_empty();
    (!plain).then(|| glyph.name.to_string())
}

/// After a space or a slash was typed: sets the glyph whose name stands before it behind a slash, as one step of its own,
/// so that Undo gives the typed text back. An unknown name stays.
fn set_named(tab: &mut Tab, font: &Font) {
    let Caret { line, at } = tab.caret();
    let Some(row) = tab.lines().get(line).map(|row| row.letters.as_slice()) else { return };
    let character = |place: usize| {
        let name = row.get(place)?;
        match font.glyph(name) {
            Some(glyph) => char::from_u32(*glyph.unicodes.first()?),
            // A font without them still has the pale letters of a typed space and slash.
            None => match name.as_str() {
                "space" => Some(' '),
                "slash" => Some('/'),
                _ => None,
            },
        }
    };
    let Some(end) = at.checked_sub(1) else { return };
    let ended = character(end);
    if !matches!(ended, Some(' ' | '/')) {
        return;
    }
    // The letters of the name, the last first, back to its slash.
    let mut name = String::new();
    let mut slash = None;
    for place in (0..end).rev().take(MOST_NAME) {
        match character(place) {
            Some('/') => {
                slash = Some(place);
                break;
            }
            Some(one) if one.is_alphanumeric() || matches!(one, '.' | '_' | '-') => name.insert(0, one),
            _ => return,
        }
    }
    let Some(slash) = slash else { return };
    let joined = slash.checked_sub(1).and_then(character).is_some_and(|before| before.is_ascii_alphabetic());
    let Some(glyph) = named(font, &name, joined) else { return };
    tab.as_one(|tab| {
        // A space only ends the name; a slash begins the next one and stays.
        let to = if ended == Some(' ') { at } else { end };
        tab.select_text(Caret { line, at: slash }, Caret { line, at: to });
        tab.insert([glyph]);
        if ended == Some('/') {
            tab.step_caret(1);
        }
    });
}

/// The selected letters as text: a glyph without a character as its name after a slash.
fn as_text(font: &Font, tab: &Tab) -> Option<String> {
    let lines = tab.selected_letters();
    let line = |places: &Vec<Place>| -> String {
        let letter = |place: &Place| {
            let name = tab.letter(*place)?;
            Some(glyphcraft_kit::spell::written(Some(font), name))
        };
        places.iter().filter_map(letter).collect()
    };
    (!lines.is_empty()).then(|| lines.iter().map(line).collect::<Vec<_>>().join("\n"))
}

const COPIED: &str = "copied-lines";

/// What was copied from a tab, beside the text the clipboard holds: the look of each line. Every window of the app
/// reads it.
struct Copied {
    words: String,
    lines: Vec<Line>,
}

/// The looks of the lines of `words`, when they are what was copied from a tab last. Masters the font doesn't have are
/// left out.
fn looks_of(ctx: &egui::Context, font: &Font, words: &str) -> Option<Vec<Line>> {
    let copied = ctx.data(|data| data.get_temp::<Arc<Copied>>(Id::new(COPIED)))?;
    if words.replace('\r', "") != copied.words {
        return None;
    }
    let mut lines = copied.lines.clone();
    for line in &mut lines {
        line.master = line.master.take().filter(|id| font.master(id).is_ok());
        line.own.retain(|_, id| font.master(id).is_ok());
    }
    Some(lines)
}

/// Cut, Copy, Paste, Delete and Select All, for the text: from the menu Edit, by their keys and from the right-click menu.
pub(crate) fn edit(ctx: &egui::Context, cx: &Cx<'_>, row: &str) {
    let (Some(tab), Some(font)) = (cx.tab(), cx.font()) else { return };
    if matches!(row, "edit.cut" | "edit.copy")
        && let Some(text) = as_text(font, tab)
    {
        let copied = Copied { words: text.clone(), lines: tab.looks(&tab.selected_letters()) };
        ctx.data_mut(|data| data.insert_temp(Id::new(COPIED), Arc::new(copied)));
        ctx.copy_text(text);
    }
    match row {
        "edit.paste" => glyphcraft_kit::controls::ask_paste(ctx),
        "edit.cut" | "edit.delete" => cx.change_tab(|tab| {
            tab.delete_selected();
        }),
        "edit.select-all" => cx.change_tab(|tab| {
            tab.select_text(Caret::default(), Caret { line: usize::MAX, at: usize::MAX });
            tab.leave_text();
        }),
        "edit.deselect-all" => cx.change_tab(|tab| {
            let caret = tab.caret();
            tab.set_caret(caret);
            tab.leave_text();
        }),
        _ => {}
    }
}

/// The word around a letter: the letters between two spaces, or the space itself.
pub(crate) fn word(tab: &Tab, place: Place) -> (Caret, Caret) {
    let letters = tab.lines().get(place.line).map(|line| line.letters.as_slice()).unwrap_or_default();
    let space = |at: usize| letters.get(at).is_some_and(|letter| letter == "space");
    let line = place.line;
    if space(place.letter) {
        return (Caret { line, at: place.letter }, Caret { line, at: place.letter.saturating_add(1) });
    }
    let start = (0..place.letter).rev().find(|at| space(*at)).map_or(0, |at| at.saturating_add(1));
    let end = (place.letter..letters.len()).find(|at| space(*at)).unwrap_or(letters.len());
    (Caret { line, at: start }, Caret { line, at: end })
}

#[cfg(test)]
mod tests {
    use glyphcraft_kit::Desk;
    use glyphcraft_kit::engine::model::{Font, Glyph, GlyphTable};

    use super::{carry_out, letters};

    fn typed(tab: &mut glyphcraft_kit::state::Tab, font: &Font, text: &str) {
        for one in text.chars() {
            let (mut all, mut missing) = (Vec::new(), String::new());
            letters(font, &one.to_string(), false, &mut all, &mut missing);
            carry_out(tab, Some(font), all);
        }
    }

    #[test]
    fn a_name_typed_after_a_slash_becomes_its_glyph_and_undo_gives_the_text_back() {
        let mut font = Font::new("Test");
        font.glyphs = GlyphTable::default();
        let characters = [
            ("space", ' '),
            ("slash", '/'),
            ("A", 'A'),
            ("Aacute", 'Á'),
            ("a", 'a'),
            ("c", 'c'),
            ("u", 'u'),
            ("t", 't'),
            ("e", 'e'),
            ("k", 'k'),
            ("m", 'm'),
            ("h", 'h'),
        ];
        for (name, one) in characters {
            let mut glyph = Glyph::new(name);
            glyph.unicodes = vec![u32::from(one)];
            font.glyphs.push(glyph);
        }
        let mut desk = Desk::default();
        let id = desk.open(&[]).unwrap();
        let tab = desk.tab_mut(id).unwrap();
        let line = |tab: &glyphcraft_kit::state::Tab| tab.lines()[0].letters.join(" ");

        typed(tab, &font, "/Aacute ");
        assert_eq!(line(tab), "Aacute");
        assert!(tab.undo());
        assert_eq!(line(tab), "slash A a c u t e space");

        typed(tab, &font, "/cute km/h /Aacute/h ");
        assert_eq!(line(tab), "slash A a c u t e space slash c u t e space k m slash h space Aacute h");
    }
}
