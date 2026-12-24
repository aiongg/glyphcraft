//! The icons of the new window, by what they say: each is a drawing of the app's set ([`crate::icons`]).

use egui::{Color32, Painter, Rect};

use crate::icons;

/// An icon.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Icon {
    Plus,
    Down,
    Fold,
    Save,
    Undo,
    Redo,
    Panes,
    PaneLeft,
    PaneRight,
    Setup,
    Find,
    Beside,
    Below,
    Swap,
    Dots,
    Close,
    Gear,
    Dark,
    Check,
    /// Moves together with other letters.
    Chain,
    /// Only this one, although it could follow.
    Unchain,
    /// Cannot be changed here.
    Lock,
    /// Something is missing.
    Warning,
    /// Looked at.
    Seen,
    Grid,
    Select,
    Pen,
    Pencil,
    Shapes,
    Ruler,
    Type,
    Hand,
    Stems,
    Behind,
    Weights,
    Opened,
    Picture,
    MirrorAcross,
    MirrorDown,
    Turn,
    AddPart,
    Share,
    Print,
    /// A copy of something.
    Copy,
    /// A letter that is part of another.
    Part,
    Kerning,
    /// The space at the sides of a letter.
    Sides,
    /// Every letter as wide as the others.
    OneWidth,
    Size,
    Bolder,
    Wider,
    Slant,
    Corners,
    SmallCaps,
    /// Raised and lowered figures.
    SmallFigures,
    /// Letters drawn as one.
    Joined,
    /// One that stands alone though it could follow others.
    Broken,
    /// The place on a letter where marks sit.
    Anchor,
    /// A letter with its mark.
    Marks,
    /// A point where the outline turns.
    NodeCorner,
    /// A point the outline runs through smoothly.
    NodeSmooth,
    /// The point a path begins at.
    NodeStart,
    /// A straight piece of outline.
    Straight,
    /// A curved piece of outline.
    Curved,
    JoinPaths,
    OpenPath,
    /// The kinds of corners.
    Sharp,
    Round,
    Trap,
    OpenCorner,
    Loop,
    Across,
    UpDown,
    /// Back to how it was drawn.
    Reset,
    Language,
}

impl Icon {
    /// The name of its drawing in the set.
    fn name(self) -> &'static str {
        match self {
            Icon::Plus => "plus",
            Icon::Down => "chevron-down",
            Icon::Fold => "chevron-right",
            Icon::Save => "save",
            Icon::Undo => "undo",
            Icon::Redo => "redo",
            Icon::Panes => "panes",
            Icon::PaneLeft => "pane-left",
            Icon::PaneRight => "pane-right",
            Icon::Setup => "setup",
            Icon::Find => "search",
            Icon::Beside => "beside",
            Icon::Below => "below",
            Icon::Swap => "swap",
            Icon::Dots => "more",
            Icon::Close => "close",
            Icon::Gear => "settings",
            Icon::Dark => "dark",
            Icon::Check => "check",
            Icon::Chain => "link",
            Icon::Unchain => "link-broken",
            Icon::Lock => "lock",
            Icon::Warning => "warning",
            Icon::Seen => "eye",
            Icon::Grid => "view-grid",
            Icon::Select => "tool-selection",
            Icon::Pen => "tool-pen",
            Icon::Pencil => "tool-pencil",
            Icon::Shapes => "shapes",
            Icon::Ruler => "tool-measure",
            Icon::Type => "tool-type",
            Icon::Hand => "tool-hand",
            Icon::Stems => "stems",
            Icon::Behind => "letter-behind",
            Icon::Weights => "weights-behind",
            Icon::Opened => "panel-history",
            Icon::Picture => "picture",
            Icon::MirrorAcross => "flip-horizontal",
            Icon::MirrorDown => "flip-vertical",
            Icon::Turn => "rotate-clockwise",
            Icon::AddPart => "part-add",
            Icon::Share => "kern-group",
            Icon::Print => "print",
            Icon::Copy => "copy",
            Icon::Part => "part",
            Icon::Kerning => "kerning",
            Icon::Sides => "sides",
            Icon::OneWidth => "one-width",
            Icon::Size => "font-size",
            Icon::Bolder => "weights",
            Icon::Wider => "hscale",
            Icon::Slant => "skew",
            Icon::Corners => "corner",
            Icon::SmallCaps => "small-caps",
            Icon::SmallFigures => "small-figures",
            Icon::Joined => "ligature",
            Icon::Broken => "link-broken",
            Icon::Anchor => "anchor",
            Icon::Marks => "marks",
            Icon::NodeCorner => "node-corner",
            Icon::NodeSmooth => "node-smooth",
            Icon::NodeStart => "node-start",
            Icon::Straight => "segment-line",
            Icon::Curved => "segment-curve",
            Icon::JoinPaths => "path-join",
            Icon::OpenPath => "path-open",
            Icon::Sharp => "corner-sharp",
            Icon::Round => "corner-round",
            Icon::Trap => "corner-trap",
            Icon::OpenCorner => "corner-open",
            Icon::Loop => "corner-loop",
            Icon::Across => "arrows-across",
            Icon::UpDown => "arrows-down",
            Icon::Reset => "refresh",
            Icon::Language => "language",
        }
    }
}

/// Draws `icon` in the middle of `rect`, `side` points high: [`size::icon`](crate::places::tokens::size::icon) wherever
/// the icon is not part of a drawing of its own size.
pub fn paint(painter: &Painter, rect: Rect, icon: Icon, side: f32, colour: Color32) {
    icons::paint(painter, rect.center(), icon.name(), side, colour);
}

#[cfg(test)]
mod tests {
    use craft::ui::primitives::has_icon;

    use super::*;

    #[test]
    fn every_icon_has_its_drawing() {
        // The enum is counted by its last value, so that a new one cannot be forgotten here.
        let all = [
            Icon::Plus,
            Icon::Down,
            Icon::Fold,
            Icon::Save,
            Icon::Undo,
            Icon::Redo,
            Icon::Panes,
            Icon::PaneLeft,
            Icon::PaneRight,
            Icon::Setup,
            Icon::Find,
            Icon::Beside,
            Icon::Below,
            Icon::Swap,
            Icon::Dots,
            Icon::Close,
            Icon::Gear,
            Icon::Dark,
            Icon::Check,
            Icon::Chain,
            Icon::Unchain,
            Icon::Lock,
            Icon::Warning,
            Icon::Seen,
            Icon::Grid,
            Icon::Select,
            Icon::Pen,
            Icon::Pencil,
            Icon::Shapes,
            Icon::Ruler,
            Icon::Type,
            Icon::Hand,
            Icon::Stems,
            Icon::Behind,
            Icon::Weights,
            Icon::Opened,
            Icon::Picture,
            Icon::MirrorAcross,
            Icon::MirrorDown,
            Icon::Turn,
            Icon::AddPart,
            Icon::Share,
            Icon::Print,
            Icon::Copy,
            Icon::Part,
            Icon::Kerning,
            Icon::Sides,
            Icon::OneWidth,
            Icon::Size,
            Icon::Bolder,
            Icon::Wider,
            Icon::Slant,
            Icon::Corners,
            Icon::SmallCaps,
            Icon::SmallFigures,
            Icon::Joined,
            Icon::Broken,
            Icon::Anchor,
            Icon::Marks,
            Icon::NodeCorner,
            Icon::NodeSmooth,
            Icon::NodeStart,
            Icon::Straight,
            Icon::Curved,
            Icon::JoinPaths,
            Icon::OpenPath,
            Icon::Sharp,
            Icon::Round,
            Icon::Trap,
            Icon::OpenCorner,
            Icon::Loop,
            Icon::Across,
            Icon::UpDown,
            Icon::Reset,
            Icon::Language,
        ];
        assert_eq!(all.len(), Icon::Language as usize + 1);
        for icon in all {
            assert!(has_icon(&icons::id(icon.name())), "{icon:?}");
        }
    }
}
