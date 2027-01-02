//! 23.7.8 About GlyphCraft: the version, and the notices of the code and data the app ships, under rows that open.

use glyphcraft_kit::{Cx, Part, Room, RowDef, Ui, gap, own, t};
use glyphcraft_widgets::blocks::{OpenRow, Opened, app_head, open_rows};

/// The number of the dialog.
const ABOUT: &str = "23.7.8";
const NOTICE: &str = include_str!("../../../../NOTICE");
/// The table of every asset in the repository, with its author and license.
const ASSETS: &str = include_str!("../../../../ASSETS.md");
const VERSION: &str = env!("CARGO_PKG_VERSION");
const WEBSITE: &str = env!("CARGO_PKG_REPOSITORY");

pub const ROW: RowDef = RowDef::new("glyphcraft.about-glyphcraft", |cx| cx.open(ABOUT));

struct Group {
    /// Looks the name up, in the language of each frame.
    name: fn() -> &'static str,
    end: String,
    text: Vec<String>,
}

pub struct About {
    groups: Vec<Group>,
    opened: Opened,
    /// The version is to be copied.
    copy: bool,
}

impl Default for About {
    fn default() -> About {
        About { groups: groups(), opened: Opened::default(), copy: false }
    }
}

/// The notices in their groups: the app, the glyph data, the interface fonts, the code of others, and the assets.
fn groups() -> Vec<Group> {
    let group = |name: fn() -> &'static str, end: &str| Group { name, end: end.to_owned(), text: Vec::new() };
    let mut groups = [
        group(|| "GlyphCraft", "MIT, Apache 2.0"),
        group(|| t("Glyph data"), "BSD, Unicode, Apache 2.0, OGDL"),
        group(|| t("Interface fonts"), "OFL"),
        group(|| t("Code of others"), "MIT, Apache 2.0, BSD, MPL 2.0"),
    ];
    let mut at = 0;
    for paragraph in paragraphs(NOTICE) {
        // Where the next group of the file starts.
        let starts = ["crates/glyphdata", "A release embeds", "Rust dependencies"];
        if starts.get(at).is_some_and(|start| paragraph.starts_with(start)) {
            at += 1;
        }
        if let Some(group) = groups.get_mut(at) {
            group.text.push(paragraph);
        }
    }
    let assets: Vec<String> = ASSETS.lines().filter_map(asset).collect();
    let mut groups = Vec::from(groups);
    groups.push(Group { name: || t("Icons and pictures"), end: assets.len().to_string(), text: assets });
    groups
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
        if std::mem::take(&mut self.copy) {
            ui.ctx().copy_text(format!("GlyphCraft {VERSION}, {} {}", std::env::consts::OS, std::env::consts::ARCH));
        }
        app_head(ui, own("GlyphCraft"), own(VERSION), HEAD);
        ui.add_space(gap::m());
        let rows: Vec<OpenRow<'_>> = self.groups.iter().map(|group| OpenRow { name: (group.name)(), end: &group.end, text: &group.text }).collect();
        open_rows(ui, &rows, &mut self.opened, NOTICES);
    }

    fn room(&self) -> Room {
        // With a room of its own the window follows what a row opens.
        Room::Size([400.0, 620.0])
    }

    fn press(&mut self, button: &str, cx: &Cx<'_>) -> bool {
        match button {
            "Website" => cx.open_page(WEBSITE.to_owned()),
            "Copy Version" => self.copy = true,
            _ => return true,
        }
        false
    }
}

const HEAD: f32 = 76.0;
/// The most height of the rows with what is open under them.
const NOTICES: f32 = 340.0;
