//! The list of the window's parts: every menu with its rows, every panel, window and dialog, with the numbers of the
//! feature list, `spec/features` areas 18 to 24. Nothing of it is typed in code.

use std::collections::HashMap;
use std::sync::OnceLock;

use serde::Deserialize;

/// One part of the window.
#[derive(Debug, Deserialize)]
pub struct Entry {
    /// Its number in the feature list, such as `20.1.6`.
    pub id: String,
    /// The title of its sub-group.
    #[serde(skip)]
    pub group: String,
    pub name: String,
    #[serde(default)]
    pub what: String,
    /// How one gets to it; the first way, when the list names several.
    #[serde(default, deserialize_with = "first")]
    pub how: String,
    #[serde(default)]
    pub key: Option<String>,
    /// The buttons of a dialog: `*Cancel*, **Add**`; the bold one is on Return.
    #[serde(default)]
    pub buttons: Option<String>,
    /// `question` for a dialog without a title bar, which hangs in its window.
    #[serde(default)]
    pub kind: Option<String>,
    /// The one of its buttons that loses something: red, at the left.
    #[serde(default)]
    pub loses: Option<String>,
    #[serde(default, rename = "when", deserialize_with = "is_later")]
    pub later: bool,
    #[serde(default)]
    pub rows: Vec<Row>,
}

/// One line in a part: a row, a heading or a separator.
#[derive(Debug, Default, Deserialize)]
pub struct Row {
    #[serde(default)]
    pub label: Option<String>,
    #[serde(default)]
    pub heading: Option<String>,
    #[serde(default)]
    pub line: bool,
    #[serde(default)]
    pub key: Option<String>,
    /// Where the key works: `letter`, `line` or `glyphs`.
    #[serde(default)]
    pub at: Option<String>,
    /// How deep it lies inside the rows before it.
    #[serde(default)]
    pub level: usize,
    #[serde(default)]
    pub note: Option<String>,
    /// The system has this row in every app.
    #[serde(default)]
    pub system: bool,
    #[serde(default, rename = "when", deserialize_with = "is_later")]
    pub later: bool,
}

/// What a [`Surface`] is shown as.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Panel,
    Window,
    Dialog,
    /// A dialog without a title bar that hangs in the window it is about, and ends with one of its buttons.
    Question,
}

impl Kind {
    /// Whether it has buttons at its foot and keeps the window behind it still.
    pub fn asks(self) -> bool {
        matches!(self, Kind::Dialog | Kind::Question)
    }
}

/// Something that opens: a panel, a window or a dialog. One whose content the list splits has several entries: Font Info
/// one for each page, Properties one for each kind of selection.
#[derive(Debug)]
pub struct Surface {
    /// The number of its entry, or of the group of its entries (`20.2`, `22.1`).
    pub id: &'static str,
    pub name: &'static str,
    pub kind: Kind,
    pub entries: Vec<&'static Entry>,
    pub later: bool,
}

/// A row of a menu.
#[derive(Debug)]
pub enum Node {
    Line,
    Row(MenuRow),
}

#[derive(Debug)]
pub struct MenuRow {
    /// The menu and the labels on the way to it, in small letters: `path.remove-overlap`, `file.import.outlines`.
    pub id: &'static str,
    pub label: &'static str,
    pub key: Option<&'static str>,
    /// Where the key works: `letter`, `line` or `glyphs`; everywhere without it.
    pub at: Option<&'static str>,
    pub note: Option<&'static str>,
    pub system: bool,
    pub later: bool,
    pub rows: Vec<Node>,
}

#[derive(Debug)]
pub struct Menu {
    pub name: &'static str,
    pub rows: Vec<Node>,
}

static AREAS: &[&str] = &[
    include_str!("../../../spec/features/views.toml"),
    include_str!("../../../spec/features/window-parts.toml"),
    include_str!("../../../spec/features/panels.toml"),
    include_str!("../../../spec/features/menus.toml"),
    include_str!("../../../spec/features/windows.toml"),
    include_str!("../../../spec/features/dialogs-and-messages.toml"),
    include_str!("../../../spec/features/states.toml"),
];

#[derive(Deserialize)]
struct Area {
    group: Vec<Group>,
}

#[derive(Deserialize)]
struct Group {
    title: String,
    f: Vec<Entry>,
}

fn first<'de, D: serde::Deserializer<'de>>(how: D) -> Result<String, D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum How {
        One(String),
        Several(Vec<String>),
    }
    Ok(match How::deserialize(how)? {
        How::One(way) => way,
        How::Several(ways) => ways.into_iter().next().unwrap_or_default(),
    })
}

fn is_later<'de, D: serde::Deserializer<'de>>(when: D) -> Result<bool, D::Error> {
    Ok(String::deserialize(when)? == "later")
}

/// Every entry, in the order of the feature list.
pub fn entries() -> &'static [Entry] {
    static ENTRIES: OnceLock<Vec<Entry>> = OnceLock::new();
    ENTRIES.get_or_init(|| {
        let mut entries = Vec::new();
        for text in AREAS {
            match toml::from_str::<Area>(text) {
                Ok(area) => {
                    for group in area.group {
                        entries.extend(group.f.into_iter().map(|entry| Entry { group: group.title.clone(), ..entry }));
                    }
                }
                Err(e) => log::error!("the list of parts: {e}"),
            }
        }
        entries
    })
}

pub fn entry(id: &str) -> Option<&'static Entry> {
    entries().iter().find(|entry| entry.id == id)
}

/// Every panel, window and dialog, in the order of the feature list.
pub fn surfaces() -> &'static [Surface] {
    static SURFACES: OnceLock<Vec<Surface>> = OnceLock::new();
    SURFACES.get_or_init(|| {
        /// Entries that are no window of their own: the second window, a panel pulled out, the handbook (pages in the browser).
        const NOT_OPENED: &[&str] = &["22.2.8", "22.2.9", "22.2.10"];
        let mut surfaces: Vec<Surface> = Vec::new();
        for entry in entries().iter().filter(|entry| !NOT_OPENED.contains(&entry.id.as_str())) {
            let (kind, joined) = match entry.id.split('.').next() {
                Some("20") => (Kind::Panel, entry.id.starts_with("20.2.")),
                Some("22") => (Kind::Window, entry.id.starts_with("22.1.")),
                Some("23") if entry.kind.as_deref() == Some("question") => (Kind::Question, false),
                Some("23") => (Kind::Dialog, false),
                _ => continue,
            };
            let group = entry.id.rsplit_once('.').map_or(entry.id.as_str(), |(group, _)| group);
            match surfaces.last_mut().filter(|last| joined && last.id == group) {
                Some(last) => last.entries.push(entry),
                None => surfaces.push(Surface {
                    id: if joined { group } else { &entry.id },
                    name: if joined { &entry.group } else { &entry.name },
                    kind,
                    entries: vec![entry],
                    later: entry.later,
                }),
            }
        }
        surfaces
    })
}

pub fn surface(id: &str) -> Option<&'static Surface> {
    surfaces().iter().find(|surface| surface.id == id)
}

pub fn panels() -> impl Iterator<Item = &'static Surface> {
    surfaces().iter().filter(|surface| surface.kind == Kind::Panel)
}

/// The menus of the menu bar, in their order.
pub fn menus() -> &'static [Menu] {
    static MENUS: OnceLock<Vec<Menu>> = OnceLock::new();
    MENUS.get_or_init(|| {
        let menus = entries().iter().filter(|entry| entry.id.starts_with("21.1."));
        menus.map(|entry| Menu { name: &entry.name, rows: nested(&kebab(&entry.name), 0, &mut entry.rows.iter().peekable()) }).collect()
    })
}

/// A context menu, by its number.
pub fn context_menu(id: &str) -> Option<Menu> {
    let entry = entry(id).filter(|entry| entry.id.starts_with("21.2."))?;
    Some(Menu { name: &entry.name, rows: nested(&kebab(&entry.name), 0, &mut entry.rows.iter().peekable()) })
}

/// Every row of the menu bar by its id.
pub fn rows() -> &'static HashMap<&'static str, &'static MenuRow> {
    static ROWS: OnceLock<HashMap<&'static str, &'static MenuRow>> = OnceLock::new();
    ROWS.get_or_init(|| {
        fn walk(nodes: &'static [Node], rows: &mut HashMap<&'static str, &'static MenuRow>) {
            for node in nodes {
                if let Node::Row(row) = node {
                    rows.insert(row.id, row);
                    walk(&row.rows, rows);
                }
            }
        }
        let mut rows = HashMap::new();
        for menu in menus() {
            walk(&menu.rows, &mut rows);
        }
        rows
    })
}

/// The rows at `level`, each with those that lie inside it.
fn nested(path: &str, level: usize, rows: &mut std::iter::Peekable<std::slice::Iter<'static, Row>>) -> Vec<Node> {
    let mut nodes = Vec::new();
    while let Some(row) = rows.next_if(|row| row.level >= level) {
        let Some(label) = row.label.as_deref() else {
            if row.line {
                nodes.push(Node::Line);
            }
            continue;
        };
        let id: &'static str = Box::leak(format!("{path}.{}", kebab(label)).into_boxed_str());
        nodes.push(Node::Row(MenuRow {
            id,
            label,
            key: row.key.as_deref(),
            at: row.at.as_deref(),
            note: row.note.as_deref(),
            system: row.system,
            later: row.later,
            rows: nested(id, row.level.saturating_add(1), rows),
        }));
    }
    nodes
}

/// `Remove Overlap…` as `remove-overlap`.
fn kebab(label: &str) -> String {
    let words = label.split(|c: char| !c.is_alphanumeric()).filter(|word| !word.is_empty());
    words.map(str::to_lowercase).collect::<Vec<_>>().join("-")
}

/// The buttons of a dialog, in their order, and which one is on Return. What the list says about them in brackets or
/// after a semicolon is no button.
pub fn buttons(entry: &'static Entry) -> Vec<(&'static str, bool)> {
    let mut found = Vec::new();
    let mut rest = entry.buttons.as_deref().map_or("", |text| text.split([';', '(']).next().unwrap_or(""));
    while let Some((_, after)) = rest.split_once('*') {
        let strong = after.starts_with('*');
        let Some((label, tail)) = after.trim_start_matches('*').split_once('*') else { break };
        found.push((label, strong));
        rest = tail.trim_start_matches('*');
    }
    found
}
