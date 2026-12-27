//! 23.7.8 About GlyphCraft: the version, and the notices of the code and data the app ships.

use egui::{Label, RichText, ScrollArea};
use glyphcraft_kit::{Cx, Look, Part, Room, RowDef, Ui, gap, size};

/// The number of the dialog.
const ABOUT: &str = "23.7.8";
const NOTICE: &str = include_str!("../../../../NOTICE");
/// The table of every asset in the repository, with its author and license.
const ASSETS: &str = include_str!("../../../../ASSETS.md");

pub const ROW: RowDef = RowDef::new("glyphcraft.about-glyphcraft", |cx| cx.open(ABOUT));

pub struct About {
    notices: Vec<String>,
}

impl Default for About {
    fn default() -> About {
        let mut notices = paragraphs(NOTICE);
        notices.push("Assets".to_owned());
        notices.extend(ASSETS.lines().filter_map(asset));
        About { notices }
    }
}

/// The paragraphs of a text with hard line ends; an item of a list is one of its own.
fn paragraphs(text: &str) -> Vec<String> {
    let mut found: Vec<String> = Vec::new();
    let mut open = false;
    for line in text.lines().map(str::trim) {
        match found.last_mut().filter(|_| open && !line.is_empty() && !line.starts_with("- ")) {
            Some(last) => {
                last.push(' ');
                last.push_str(line);
            }
            None if line.is_empty() => open = false,
            None => {
                found.push(line.to_owned());
                open = true;
            }
        }
    }
    found
}

/// A row of the table: path, what it is, author, source, license.
fn asset(row: &str) -> Option<String> {
    let cells: Vec<String> = row.trim().strip_prefix('|')?.strip_suffix('|')?.split('|').map(|cell| cell.trim().replace('`', "")).collect();
    let [path, _, author, _, license] = cells.as_slice() else { return None };
    (path != "Path" && !path.is_empty() && !path.starts_with("--")).then(|| format!("{path}: {author}; {license}"))
}

impl Part for About {
    fn show(&mut self, ui: &mut Ui, _: &Cx<'_>) {
        let look = Look::of(ui);
        ui.label(RichText::new("GlyphCraft").size(18.0).color(look.text));
        ui.label(RichText::new(format!("Version {}", env!("CARGO_PKG_VERSION"))).size(size::WORDS).color(look.quiet));
        ui.add_space(gap::M);
        ui.label(RichText::new("A font editor and font tools, open source. Licensed MIT or Apache 2.0.").size(size::WORDS).color(look.text));
        ui.add_space(gap::M);
        ScrollArea::vertical().id_salt("notices").max_height(NOTICES).auto_shrink([false, true]).show(ui, |ui| {
            for notice in &self.notices {
                ui.add(Label::new(RichText::new(notice).size(size::SMALL).color(look.quiet)).wrap());
                ui.add_space(gap::S);
            }
        });
    }

    fn room(&self) -> Room {
        Room::Size([520.0, 460.0])
    }
}

/// The height of the notices.
const NOTICES: f32 = 300.0;
