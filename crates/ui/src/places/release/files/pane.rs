//! The panel Export at the right: what is wrong, the formats, the styles, the options, and the buttons that write.

use std::rc::Rc;

use craft::ui::runtime::commands::CommandRef;
use craft::ui::runtime::env::Env;
use egui::{Align, Layout, Rect, Ui, pos2, vec2};
use serde_json::json;

use super::{FOLDERS, Files, FilesWords, REMOVED, label, varies};
use crate::places::kit::panel::{self, Button, HeadIcon, IconButton, MenuRow, Row, RowTurn, Section, Text};
use crate::places::kit::{self, Icon};
use crate::places::release::{Errors, parts};
use crate::places::shared::line::Line;
use crate::places::tokens::{Look, part};
use crate::places::weights::family;
use crate::places::{PlaceCx, edit};

/// The rows of styles that show without scrolling in the list.
const ROWS: f32 = 24.0;
/// The size of the name of a style in its own letters.
const STYLE_NAME: f32 = 15.0;

/// What was pressed in the bottom row.
enum Foot {
    Install,
    Export,
}

impl Files {
    /// Draws the panel, called `title`. `errors`: how many there are in the font and its files.
    pub fn right(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>, title: &str, errors: Errors) {
        let words = Env::of(ui).words::<FilesWords>();
        let rows = [
            MenuRow::new("profiles", words.profiles.as_str()),
            MenuRow::new("settings", words.settings.as_str()),
            MenuRow::Line,
            MenuRow::new("remove", words.remove.as_str()).off(!FOLDERS),
            MenuRow::Line,
            MenuRow::new("compare", words.compare.as_str()),
        ];
        match panel::tabs(ui, cx.slot.with("export.tabs"), &[title], 0, (words.menu.as_str(), &rows)).1 {
            Some("profiles") => cx.fire(CommandRef::new("file.exportWithProfiles")),
            Some("settings") => cx.fire(CommandRef::new("file.export")),
            Some("remove") => cx.ask(REMOVED, "file.removeTestInstalls", json!({})),
            Some("compare") => cx.fire(edit::panels::compare::command()),
            _ => {}
        }
        errors_bar(ui, cx, errors, &words);
        let count = self.plan.last().map_or(0, |plan| plan.written().count());
        let main = match count {
            _ if !FOLDERS => words.export_dialog.as_str().to_string(),
            0 => words.export_none.as_str().to_string(),
            1 => words.export_one.as_str().to_string(),
            _ => words.export.fill(&[("n", count.to_string().as_str())]),
        };
        let idle = self.running.is_none();
        let ready = !FOLDERS || (idle && count > 0 && self.plan.fresh(&self.question(cx)));
        let install = FOLDERS && idle;
        let (_, pressed) = panel::body_and_foot(
            ui,
            "export",
            |ui| {
                self.formats_section(ui, cx, &words);
                self.styles_section(ui, cx, &words);
                self.options_section(ui, cx, &words);
            },
            |ui| foot(ui, (words.install.as_str(), install), (&main, ready)),
        );
        match pressed {
            Some(Foot::Install) => self.install(cx),
            Some(Foot::Export) if FOLDERS => self.write(ui, cx),
            Some(Foot::Export) => cx.fire(CommandRef::new("file.export")),
            None => {}
        }
    }

    /// The formats, two beside each other.
    fn formats_section(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>, words: &FilesWords) {
        let vary = varies(cx);
        let now = self.formats;
        // By the names `Formats` keeps them under: whether each is on, and whether the font has it.
        let formats = [
            ("print", words.otf.as_str(), now.print, true),
            ("computers", words.ttf.as_str(), now.computers, true),
            ("whole", words.variable.as_str(), now.whole, vary),
            ("web", words.web.as_str(), now.web, true),
            ("webWhole", words.web_variable.as_str(), now.web_whole, vary),
        ];
        Section::new("export.formats", words.formats.as_str()).show(ui, cx, |ui, _| {
            for two in formats.chunks(2) {
                let line = ui.allocate_space(vec2(ui.available_width(), part::check())).1;
                let half = ((line.width() - part::L) / 2.0).max(0.0);
                let mut left = line.left();
                for (id, name, on, has) in two {
                    let at = Rect::from_min_size(pos2(left, line.top()), vec2(half, line.height()));
                    left = at.right() + part::L;
                    let turned = kit::part(ui, at, *id, Layout::top_down(Align::Min), |ui| panel::check(ui, name, Some(*on && *has), !has));
                    if let Some(turned) = turned
                        && let Some((_, format)) = self.formats.all().into_iter().find(|(of, _)| of == id)
                    {
                        *format = turned;
                    }
                }
            }
        });
    }

    /// Every style in its own letters with the check that makes it files, and the row of the variable font. One whose files
    /// something stops has the sign of an error, which says what.
    fn styles_section(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>, words: &FilesWords) {
        let doc = Rc::clone(&cx.view.doc);
        let styles: Vec<_> = doc.font.instances.iter().enumerate().filter(|(_, style)| style.kind.is_none()).collect();
        let now = self.formats;
        let single = containers(&[(now.print, "OTF"), (now.computers, "TTF"), (now.web, "WOFF2")]);
        let whole = containers(&[(now.whole, "TTF"), (now.web_whole, "WOFF2")]);
        let count = styles.len() + usize::from(varies(cx) && !whole.is_empty());
        let family = self.family.of(&doc);
        let plan = self.plan.last();
        let exported = styles.iter().filter(|(_, style)| style.exports).count();
        let section = Section::new("export.styles", words.styles.as_str()).count(exported).empty(count == 0);
        section.show(ui, cx, |ui, cx| {
            let (mut turned, mut settings) = (None, false);
            panel::long_list(ui, "export.styles", ROWS * part::row(), count, |ui, nth| {
                let bad = Look::of(ui).bad;
                let stops = |style: &str| plan.and_then(|plan| plan.stops(style)).map(|why| why.says(&doc, words));
                if let Some((index, style)) = styles.get(nth) {
                    let name = family::name_of(style);
                    let own = |of: &family::Style| Some(Line::at(&cx.view, &of.weight, &parts::own_letters(&doc, name)?));
                    let line = family.styles.iter().find(|of| of.instance == Some(*index)).and_then(own);
                    let write = |ui: &Ui, room: Rect| {
                        if let Some(line) = &line {
                            parts::set(ui, cx, line, room, STYLE_NAME, Look::of(ui).text);
                        }
                    };
                    let why = if style.exports { stops(&label(*index, style)) } else { None };
                    let mut row = Row::new(("style", *index), name).check(Some(style.exports)).quiet(&single);
                    if line.is_some() {
                        row = row.writes(&write);
                    }
                    if let Some(why) = &why {
                        row = row.sign(Icon::Fault, bad, why);
                    }
                    match row.show(ui).1 {
                        Some(RowTurn::Check(on)) => turned = Some((*index, on)),
                        Some(RowTurn::Press(_) | RowTurn::Open) => turned = Some((*index, !style.exports)),
                        Some(RowTurn::Icon(_)) | None => {}
                    }
                    return;
                }
                // Its name stands under the names of the styles, after the room of their checks.
                let room = part::BOX + part::M - part::S;
                let gear = HeadIcon::new("settings", Icon::Gear, words.variable_settings.as_str());
                let bare = |_: &Ui, _: Rect| {};
                let why = stops("");
                let mut row = Row::new("variable", words.variable.as_str()).paint(room, &bare).quiet(&whole).icons(vec![gear]);
                if let Some(why) = &why {
                    row = row.sign(Icon::Fault, bad, why);
                }
                settings |= matches!(row.show(ui).1, Some(RowTurn::Icon(_)));
            });
            if let Some((index, on)) = turned {
                cx.run("font.instance.set", json!({ "instances": [index], "active": on }));
            }
            if settings {
                cx.fire(CommandRef::with_params("font.info", json!({ "tab": "exports" })));
            }
        });
    }

    /// How the files are made, and the folder they go to.
    fn options_section(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>, words: &FilesWords) {
        Section::new("export.options", words.options.as_str()).show(ui, cx, |ui, cx| {
            if let Some(on) = panel::switch(ui, words.overlaps.as_str(), Some(self.options.overlaps), false) {
                self.options.overlaps = on;
            }
            if let Some(on) = panel::switch(ui, words.hint.as_str(), Some(self.options.hint), false) {
                self.options.hint = on;
            }
            let row = panel::row(ui, words.folder.as_str());
            let side = part::slot();
            let icon = Rect::from_center_size(pos2(row.right() - side / 2.0, row.center().y), vec2(side, side));
            let field = Rect::from_min_max(row.min, pos2((icon.left() - part::S).max(row.left()), row.bottom()));
            let known = self.folder.as_ref().map(|folder| folder.to_string_lossy().into_owned());
            let shown = self.not_a_folder.clone().or(known).unwrap_or_default();
            let text = Text::new(words.folder.as_str(), Some(&shown)).bad(self.not_a_folder.is_some()).off(!FOLDERS);
            if let Some(typed) = text.show(ui, field) {
                self.type_folder(&typed);
            }
            if IconButton::new(Icon::Folder, words.choose.as_str()).off(!FOLDERS).show(ui, icon).clicked() {
                self.pick(ui, cx, false);
            }
        });
    }
}

/// The bar over the sections, with the way to the panel Checks. It is there before the errors are known, so that nothing
/// under it moves when they come.
fn errors_bar(ui: &mut Ui, cx: &mut PlaceCx<'_>, errors: Errors, words: &FilesWords) {
    let top = ui.available_rect_before_wrap();
    let (sign, says) = match errors {
        Errors::Looking => (Icon::Info, words.checking.as_str().to_string()),
        Errors::Unknown => (Icon::Info, words.not_checked.as_str().to_string()),
        Errors::Found { font: 0, files: 0 } => (Icon::Check, words.no_errors.as_str().to_string()),
        Errors::Found { font, files } => (Icon::Fault, words.errors.fill(&[("n", font.saturating_add(files).to_string().as_str())])),
    };
    panel::banner(ui, sign, &says, Vec::new());
    if sign == Icon::Check || errors == Errors::Looking {
        return;
    }
    let button = Button::new(words.show_errors.as_str());
    let wide = button.width(ui);
    let middle = top.top() + part::head() / 2.0;
    let at = Rect::from_min_size(pos2(top.right() - part::S - wide, middle - part::field() / 2.0), vec2(wide, part::field()));
    if button.show(ui, at).clicked() {
        if let Errors::Found { font, files } = errors {
            let most = if files > font { "files" } else { "font" };
            cx.go(edit::DEF.id, json!({ "checks": most }));
        }
        show_errors(cx);
    }
}

/// Opens the panel Checks in Edit.
pub fn show_errors(cx: &mut PlaceCx<'_>) {
    cx.fire(CommandRef::with_params("window.togglePanel", json!({ "panel": edit::panels::checks::DEF.id, "show": true })));
}

/// The two buttons of the bottom row, each with its words and whether it can be pressed.
fn foot(ui: &mut Ui, install: (&str, bool), export: (&str, bool)) -> Option<Foot> {
    let line = ui.available_rect_before_wrap();
    let at = |left: f32, wide: f32| Rect::from_min_size(pos2(left, line.center().y - part::field() / 2.0), vec2(wide, part::field()));
    let main = Button::new(export.0).key("Enter").main().off(!export.1);
    let wide = main.width(ui).min(line.width() - 2.0 * part::S).max(0.0);
    let exports = main.show(ui, at(line.right() - part::S - wide, wide)).clicked();
    let test = Button::new(install.0).off(!install.1);
    let room = (line.width() - wide - 3.0 * part::S).max(0.0);
    let wide = test.width(ui).min(room);
    let installs = test.show(ui, at(line.left() + part::S, wide)).clicked();
    match (exports, installs) {
        (true, _) => Some(Foot::Export),
        (_, true) => Some(Foot::Install),
        _ => None,
    }
}

/// The containers that are on, as a row says them.
fn containers(all: &[(bool, &str)]) -> String {
    all.iter().filter(|(on, _)| *on).map(|(_, name)| *name).collect::<Vec<_>>().join(" · ")
}
