//! The files of a font with more glyphs than one file holds: the family name of each, what is in it and how full it is.

use egui::{Align, Align2, FontId, Rect, Role, Sense, Stroke, StrokeKind, Ui, UiBuilder, WidgetInfo, pos2, vec2};
use glyphcraft_kit::controls::{Face, Typed, field_in_place, icon_button, words_as, words_in};
use glyphcraft_kit::engine::model::{Font, MAX_COMPILED_GLYPHS};
use glyphcraft_kit::menu::{context_menu, menu_button, menu_row, menu_row_why, submenu};
use glyphcraft_kit::tongue::{self, Tongue};
use glyphcraft_kit::{Cx, Label, Look, Value, Way, count, gap, json, ours, own, plain, size, way};
use glyphcraft_widgets::Beside;
use glyphcraft_widgets::blocks::grouped;

use super::Export;

const ROW: f32 = 36.0;
/// Where the contents begin, as a share of the width.
const CONTENTS: f32 = 0.36;
/// Most files a font is split into.
const MOST: usize = 64;
/// How many scripts are named beside the largest.
const NAMED: usize = 3;
/// The glyphs an export can add: `.notdef` and the space.
const ADDED: usize = 2;
const MENU: &str = "File of the Split Font";

#[derive(Default)]
pub struct Files {
    asked: Beside<Value>,
    /// The file whose name is changed, and what is typed.
    naming: Option<(usize, String)>,
    /// How many there are; none while the font fits into one.
    pub count: usize,
}

/// What a person did with a file.
enum Did {
    Name(usize, String),
    /// A block of one file goes to another, or to a new one.
    Move(usize, String, Option<usize>),
}

/// Whether `font` can have more glyphs than one file holds.
pub fn is_large(font: &Font) -> bool {
    font.glyphs.len().saturating_add(ADDED) > MAX_COMPILED_GLYPHS
}

fn list<'a>(value: &'a Value, key: &str) -> &'a [Value] {
    value.get(key).and_then(Value::as_array).map_or(&[], Vec::as_slice)
}

fn word<'a>(value: &'a Value, key: &str) -> &'a str {
    value.get(key).and_then(Value::as_str).unwrap_or_default()
}

fn number(value: &Value, key: &str) -> u64 {
    value.get(key).and_then(Value::as_u64).unwrap_or(0)
}

/// Where a script stands among the others: Latin first, those of East Asia last.
fn rank(script: &str) -> usize {
    match script {
        "latin" => 0,
        "kana" | "hiragana" | "katakana" => 2,
        "hangul" => 3,
        "han" => 4,
        _ => 1,
    }
}

/// `Latin, kana, and 27,596 Han`: the largest script at the end with its characters.
fn contents(file: &Value) -> Label<'static> {
    let english = tongue::with(Tongue::is_english);
    let name = |one: &Value| match word(one, "name") {
        "Kana" if english => "kana".to_owned(),
        name => ours(name).shown().to_owned(),
    };
    let Some((largest, others)) = list(file, "scripts").split_first() else {
        let count = number(file, "characters");
        let n = usize::try_from(count).unwrap_or(usize::MAX);
        return count!(n, "{count} character", "{count} characters", count = own(grouped(count)));
    };
    let largest = format!("{} {}", grouped(number(largest, "characters")), name(largest));
    let mut others: Vec<&Value> = others.iter().take(NAMED).collect();
    others.sort_by_key(|one| rank(word(one, "script")));
    let others: Vec<String> = others.into_iter().map(name).collect();
    own(match others.as_slice() {
        [] => largest,
        // Commas alone make a list in every language.
        all if !english => format!("{}, {largest}", all.join(", ")),
        [one] => format!("{one} and {largest}"),
        all => format!("{}, and {largest}", all.join(", ")),
    })
}

/// The files as the exports take them, with what was done to them.
fn chosen(files: &[Value], did: Did) -> Vec<Value> {
    let named = |file: &Value| file.get("named").and_then(Value::as_bool).unwrap_or(false).then(|| word(file, "name").to_owned());
    let blocks = |file: &Value| list(file, "blocks").iter().map(|block| word(block, "name").to_owned()).collect();
    let mut out: Vec<(Option<String>, Vec<String>)> = files.iter().map(|file| (named(file), blocks(file))).collect();
    match did {
        Did::Name(at, name) => {
            if let Some(file) = out.get_mut(at) {
                file.0 = Some(name).filter(|name| !name.is_empty());
            }
        }
        Did::Move(from, block, to) => {
            let to = to.unwrap_or_else(|| {
                out.push((None, Vec::new()));
                out.len() - 1
            });
            if let Some(file) = out.get_mut(to) {
                file.1.push(block.clone());
            }
            if let Some(file) = out.get_mut(from) {
                file.1.retain(|name| *name != block);
                if file.1.is_empty() {
                    out.remove(from);
                }
            }
        }
    }
    let file = |(name, blocks): (Option<String>, Vec<String>)| match name {
        Some(name) => json!({ "name": name, "blocks": blocks }),
        None => json!({ "blocks": blocks }),
    };
    out.into_iter().map(file).collect()
}

/// The menu of file `at`.
fn menu(ui: &mut Ui, files: &[Value], at: usize, naming: &mut Option<(usize, String)>, did: &mut Option<Did>) {
    let Some(file) = files.get(at) else { return };
    if menu_row(ui, "Rename", true) {
        *naming = Some((at, word(file, "name").to_owned()));
    }
    let blocks = list(file, "blocks");
    submenu(ui, "Move Block", |ui| {
        for block in blocks {
            let name = word(block, "name");
            submenu(ui, ours(name), |ui| {
                for (to, other) in files.iter().enumerate().filter(|(to, _)| *to != at) {
                    let fits = list(block, "fits").iter().any(|place| place.as_u64() == u64::try_from(to).ok());
                    let count = grouped(number(block, "characters"));
                    let why = format!("No room for its {count} characters");
                    if menu_row_why(ui, own(word(other, "name")), fits, &why) {
                        *did = Some(Did::Move(at, name.to_owned(), Some(to)));
                    }
                }
                if menu_row(ui, "New File", blocks.len() > 1 && files.len() < MOST) {
                    *did = Some(Did::Move(at, name.to_owned(), None));
                }
            });
        }
    });
}

/// A file in `rect`. `free` while what is done here is done to what is shown.
fn row(ui: &mut Ui, rect: Rect, files: &[Value], at: usize, free: bool, naming: &mut Option<(usize, String)>) -> Option<Did> {
    let file = files.get(at)?;
    let (look, way) = (Look::of(ui), Way::of(rect));
    let mut did = None;
    let (called, holds) = (word(file, "name"), contents(file));
    let glyphs = number(file, "glyphs");
    let (have, of) = (grouped(glyphs), format!("/{}", grouped(MAX_COMPILED_GLYPHS as u64)));
    let response = ui.interact(rect, ui.scope_id().with("row"), Sense::click());
    response.widget_info(|| WidgetInfo::labeled(Role::Label, true, format!("{called}: {holds}, {have}{of}")));
    if free {
        context_menu(ui, &response, MENU, |ui| menu(ui, files, at, naming, &mut did));
    }

    let inner = rect.with_min_x(rect.left() + gap::m());
    let button = inner.with_min_x(inner.right() - size::control() - gap::xs());
    let mut end = ui.new_child(UiBuilder::new().max_rect(way.rect(button)).id_salt("menu").layout(way::from_start(Align::Center)));
    menu_button(&mut end, "more", MENU, free, |ui| menu(ui, files, at, naming, &mut did));

    let font = FontId::proportional(size::WORDS);
    let wide = |words: &str| ui.painter().layout_no_wrap(words.to_owned(), font.clone(), look.quiet).size().x.ceil();
    let count = inner.with_max_x(button.left() - gap::xs());
    let ink = if glyphs > MAX_COMPILED_GLYPHS as u64 { look.bad } else { look.ink };
    // Both numbers are one line, which is written from the left in every language.
    let pair = way.rect(count.with_min_x(count.right() - wide(&of) - wide(&have) - 1.0));
    way::as_it_is(|| {
        words_in(ui, pair, own(&of), font.clone(), look.quiet, Align2::RIGHT_CENTER);
        words_in(ui, pair.with_max_x(pair.right() - wide(&of)), own(&have), font.clone(), ink, Align2::RIGHT_CENTER);
    });

    let middle = rect.left() + rect.width() * CONTENTS;
    let most = format!("{0}/{0}", grouped(MAX_COMPILED_GLYPHS as u64));
    let held = Rect::from_min_max(pos2(middle, rect.top()), pos2(count.right() - wide(&most) - gap::m(), rect.bottom()));
    let held = way.rect(held);
    words_in(ui, held, &holds, font, look.quiet, Align2::LEFT_CENTER);
    let scripts: Vec<String> =
        list(file, "scripts").iter().map(|one| format!("{} {}", grouped(number(one, "characters")), ours(word(one, "name")))).collect();
    if scripts.len() > NAMED {
        ui.interact(held, ui.scope_id().with("contents"), Sense::hover()).on_hover_text(scripts.join("\n"));
    }

    let name = way.rect(Rect::from_min_max(inner.min, pos2(middle - gap::m(), rect.bottom())));
    if let Some((_, typed)) = naming.as_mut().filter(|(of, _)| *of == at) {
        let field = Rect::from_center_size(name.center(), vec2(name.width() + 2.0 * gap::s(), size::control()));
        let ended = field_in_place(ui, field, "Family Name", typed);
        if let Some(ended) = ended {
            let typed = typed.trim().to_owned();
            *naming = None;
            if ended != Typed::Left && typed != called {
                did = Some(Did::Name(at, typed));
            }
        }
    } else {
        words_in(ui, name, own(called), FontId::proportional(size::WORDS), look.ink, Align2::LEFT_CENTER);
        let clicked = ui.interact(name, ui.scope_id().with("name"), Sense::click()).on_hover_cursor(egui::CursorIcon::Text);
        if free {
            context_menu(ui, &clicked, MENU, |ui| menu(ui, files, at, naming, &mut did));
        }
        if clicked.clicked() && free {
            *naming = Some((at, called.to_owned()));
        }
    }
    did.filter(|_| free)
}

impl Export {
    /// What decides which glyphs are in which file.
    pub(super) fn split_params(&self) -> Value {
        let mut params = json!({});
        self.holds(&mut params);
        params
    }

    /// How the font is split, for the number of files and for the section, and whether that is so for what is chosen now.
    pub(super) fn ask_split(&mut self, ui: &Ui, cx: &Cx<'_>) -> Option<(Vec<Value>, bool)> {
        let answer = cx.font().filter(|font| is_large(font)).and_then(|_| {
            let params = self.split_params();
            let now =
                self.files.asked.get(ui, cx, &params.to_string(), move |session| session.query("file.exportSplit", &params).map_err(|e| plain(&e)));
            let fresh = now.is_some();
            Some((now.or_else(|| self.files.asked.last(cx))?, fresh))
        });
        // What is wrong with the files is said by the check.
        let files = answer.as_ref().and_then(|(answer, _)| answer.as_ref().as_ref().ok()).map(|answer| list(answer, "files").to_vec());
        let files = files.filter(|files| !files.is_empty());
        self.files.count = files.as_ref().map_or(0, Vec::len);
        files.zip(answer.map(|(_, fresh)| fresh))
    }

    /// The files of a font that is split, each in a row.
    pub(super) fn split_part(&mut self, ui: &mut Ui, files: &[Value], free: bool, can_pack: bool) {
        ui.add_space(gap::l());
        let (line, _) = ui.allocate_exact_size(vec2(ui.available_width(), 1.0), Sense::hover());
        ui.painter().hline(line.x_range(), line.center().y, Look::of(ui).rule());
        ui.add_space(gap::l());
        let changed = !self.choices.split.is_empty();
        let mut reset = false;
        super::place::ends(
            ui,
            |ui| reset = changed && icon_button(ui, "reset", "Reset Files", true),
            |ui| {
                let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), size::control()), Sense::hover());
                let title = count!(files.len(), "Split into {n} File", "Split into {n} Files");
                words_as(ui, rect, &title, Face::Bold, Look::of(ui).text);
                response.widget_info(|| WidgetInfo::labeled(Role::Label, true, title.shown()));
            },
        );
        ui.add_space(gap::s());

        let look = Look::of(ui);
        let high = size::row(ROW);
        let (whole, _) = ui.allocate_exact_size(vec2(ui.available_width(), high * files.len() as f32), Sense::hover());
        ui.painter().rect(whole, size::RADIUS, look.paper, Stroke::new(1.0, look.edge), StrokeKind::Inside);
        let mut did = None;
        for at in 0..files.len() {
            let rect = Rect::from_min_size(pos2(whole.left(), whole.top() + high * at as f32), vec2(whole.width(), high));
            if at > 0 {
                ui.painter().hline(rect.x_range().shrink(1.0), rect.top(), look.rule());
            }
            let naming = &mut self.files.naming;
            did = ui.push_id(("file of the font", at), |ui| row(ui, rect, files, at, free, naming)).inner.or(did);
        }
        if can_pack {
            ui.add_space(gap::s());
            super::fonts::option(ui, "Font Collection", &mut self.choices.split_collection, None);
        }
        if let Some(did) = did {
            self.choices.split = chosen(files, did);
        } else if reset {
            self.choices.split.clear();
            self.files.naming = None;
        }
    }
}
