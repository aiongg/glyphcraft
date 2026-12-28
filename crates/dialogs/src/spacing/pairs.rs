//! What the dialogs with kerning pairs share.

use glyphcraft_kit::engine::DocState;
use glyphcraft_spacing::kerning::{Direction, KernIndex, Position, facing};
use glyphcraft_widgets::blocks::Side;

/// The letter a side is shown with: of a group the one named like it, else the first.
pub fn letter(index: &KernIndex, direction: Direction, position: Position, side: &str) -> Option<String> {
    let Some(group) = side.strip_prefix('@') else { return Some(side.to_owned()) };
    let facing = facing(direction, position);
    index.members(facing, group).find(|name| *name == group).or_else(|| index.members(facing, group).next()).map(str::to_owned)
}

/// Two sides as the block with pairs shows them.
pub fn both(left: &str, right: &str) -> [Side; 2] {
    [Side::new(left), Side::new(right)]
}

/// The name of the master with this id, where the font has several.
pub fn master_name<'a>(doc: &'a DocState, id: &str) -> &'a str {
    let several = doc.font.masters.len() > 1;
    doc.font.masters.iter().find(|master| several && master.id == id).map_or("", |master| master.name.as_str())
}
