//! What an export wrote, in the place of the choices; or why it wrote nothing.

use craft::ui::sections::{DialogRole, FooterBar, FooterButton};
use egui::{Sense, Ui, vec2};
use glyphcraft_kit::controls::{Face, or_return, words_as};
use glyphcraft_kit::engine::lost_kerning::{tells_pairs_apart, tells_pairs_left_out};
use glyphcraft_kit::{Cx, Label, Look, Way, count, gap, icons, own, sentence, size, t, told};
use glyphcraft_widgets::blocks::{Drawn, ProblemHit, ProblemRow, ProblemRows, StyleRow, StyleRows, folder_path};

use super::carry::{Done, Said};
use super::listed::{Listed, Lost};
use super::place::{ends, folders};
use super::problems::{Short, empty_row, kerning_row, named, row, short};
use super::{Export, ID};

const SHOW: &str = if cfg!(target_os = "macos") { "Show in Finder" } else { "Show in Folder" };
/// How the engine begins what it could not put back after a failed export.
const NOT_UNDONE: &str = "could not be put back";

/// What a person did with it.
pub enum Left {
    Stays,
    /// Back to the choices.
    Back,
    Closed,
}

fn size_words(bytes: u64) -> String {
    match bytes {
        0..1_000_000 => format!("{} KB", bytes.div_ceil(1000)),
        _ => format!("{:.1} MB", bytes as f64 / 1_000_000.0),
    }
}

/// How many files an export wrote, and `why` something was left out of them, in English.
pub(super) fn said(count: usize, why: Option<&str>) -> String {
    match why {
        Some(why) => format!("Exported {count} file{}. Left out: {why}", if count == 1 { "" } else { "s" }),
        None => format!("Exported {count} file{}", if count == 1 { "" } else { "s" }),
    }
}

/// The first line: a sign, what happened in bold, and the folder at the end.
fn title<'l>(ui: &mut Ui, good: bool, words: impl Into<Label<'l>>, folder: &str) {
    let words = words.into();
    ends(
        ui,
        |ui| folder_path(ui, &folders(folder), own(folder), false, ui.available_width() * 0.6),
        |ui| {
            let look = Look::of(ui);
            let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), size::control()), Sense::hover());
            let way = Way::of(rect);
            let (icon, ink) = if good { ("check", look.good) } else { ("error", look.bad) };
            icons::paint(ui.painter(), way.pos(rect.left_center() + vec2(size::ICON / 2.0, 0.0)), icon, size::ICON, ink);
            words_as(ui, way.rect(rect.with_min_x(rect.left() + size::ICON + gap::s())), &words, Face::Bold, look.text);
        },
    );
    ui.add_space(gap::m());
}

/// Says at the foot of the window of the font what an export wrote that ended without its own window.
pub(super) fn tell(cx: &Cx<'_>, done: &Done, installed: bool) {
    let left_out = done.said.iter().find(|one| one.left_out).map(|one| {
        let about = if one.about.is_empty() { one.glyph.as_deref().unwrap_or_default() } else { &one.about };
        [about, &one.words].into_iter().filter(|words| !words.is_empty()).collect::<Vec<_>>().join(", ")
    });
    if installed {
        let said = match left_out {
            Some(why) => format!("The fonts are installed. Left out: {why}"),
            None => "The fonts are installed".to_owned(),
        };
        return cx.say(said);
    }
    let folder = done.folder.clone();
    cx.say_with(said(done.count(), left_out.as_deref()), SHOW, move |cx| cx.show_in_folder(&folder));
}

impl Export {
    pub(super) fn after(&self, ui: &mut Ui, cx: &Cx<'_>, done: &Done) -> Left {
        title(ui, true, count!(done.count(), "{n} file", "{n} files"), &done.folder);
        let rows: Vec<StyleRow<'_>> = done
            .written
            .iter()
            .map(|one| StyleRow {
                name: own(&one.name),
                word: one.key.as_ref().and_then(|key| self.words.word(key)),
                on: None,
                ends: one.files.iter().map(|(format, size)| [format.clone(), size_words(*size)]).collect(),
            })
            .collect();
        if !rows.is_empty() {
            StyleRows::new("written", &rows).show(ui);
        }
        if let Some(font) = cx.font().filter(|_| !done.said.is_empty() || !done.empty.is_empty()) {
            ui.add_space(gap::l());
            let mut said: Vec<ProblemRow> = Vec::new();
            if !done.empty.is_empty() {
                said.push(empty_row(font, done.empty.len()));
            }
            let tells_pairs = |one: &&Said| !one.left_out && (tells_pairs_left_out(&one.words) || tells_pairs_apart(&one.words));
            // The lists of pairs, and the place of the row that leads to each.
            let listing = || done.said.iter().filter(tells_pairs).map(|one| one.words.as_str());
            let mut pairs: Vec<(usize, Lost<'_>)> = Vec::new();
            for lost in [Lost::of(listing()), Lost::apart(listing())].into_iter().flatten() {
                let place = said.len();
                said.push(kerning_row(font, &lost));
                pairs.push((place, lost));
            }
            for one in done.said.iter().filter(|one| !tells_pairs(one)) {
                let whole = sentence(&one.words);
                let told = match one.words.replace('`', "") {
                    words if !one.left_out => {
                        Some(short(&one.words)).filter(|told| !told.words.is_empty()).unwrap_or(Short { words, ..Short::default() })
                    }
                    why if why.is_empty() => Short { words: "Left out".to_owned(), ..Short::default() },
                    why => {
                        let said = format!("Left out: {why}");
                        Short { words: said, ..Short::default() }
                    }
                };
                let (name, named_by_app, words) =
                    if told.name.is_empty() { (one.about.clone(), false, told.words) } else { (told.name, told.named_by_app, told.words) };
                let glyph = one.glyph.as_deref().filter(|name| font.glyph(name).is_some()).or_else(|| named(font, &one.words));
                let full = if one.about.is_empty() { whole } else { format!("{}: {whole}", one.about) };
                // The same of several places is one row.
                match said.iter_mut().find(|row| row.glyph.as_deref() == glyph && row.name == name && row.words == words) {
                    Some(row) => row.full = format!("{}\n{full}", row.full),
                    None => said.push(ProblemRow { named_by_app, ..row(font, false, glyph, &name, &words, &full) }),
                }
            }
            if let Some(ProblemHit::Open(at)) = ProblemRows::new(&said).show(ui, Drawn::of(cx)) {
                if let Some(name) = said.get(at).and_then(|row| row.glyph.as_deref()) {
                    self.opened.glyph(cx, name);
                } else if let Some((_, lost)) = pairs.iter().find(|(place, _)| *place == at) {
                    *self.listed.borrow_mut() = Some(Listed::kerning(font, lost));
                } else {
                    *self.listed.borrow_mut() = Some(Listed::empty(font, &done.empty));
                }
            }
        }
        ui.add_space(gap::l());
        let buttons = [FooterButton::new(t("Close"), DialogRole::Cancel), FooterButton::new(t(SHOW), DialogRole::Accept)];
        let picked = FooterBar::buttons(buttons).show_footer(ui).picked;
        match or_return(ui, picked, Some(1)) {
            Some(0) => {
                cx.close(ID);
                Left::Closed
            }
            Some(_) => {
                cx.show_in_folder(&done.folder);
                Left::Stays
            }
            None => Left::Stays,
        }
    }

    pub(super) fn failed(&self, ui: &mut Ui, cx: &Cx<'_>, why: &str) -> Left {
        let whole = !why.contains(NOT_UNDONE);
        title(ui, false, if whole { "No file was changed" } else { "The export failed" }, &self.choices.folder);
        ui.add(egui::Label::new(egui::RichText::new(told(why)).size(size::WORDS).color(Look::of(ui).text)).wrap());
        ui.add_space(gap::l());
        let buttons = [FooterButton::new(t("Close"), DialogRole::Cancel), FooterButton::new(t("Back"), DialogRole::Accept)];
        let picked = FooterBar::buttons(buttons).show_footer(ui).picked;
        match or_return(ui, picked, Some(1)) {
            Some(0) => {
                cx.close(ID);
                Left::Closed
            }
            Some(_) => Left::Back,
            None => Left::Stays,
        }
    }
}
