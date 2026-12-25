//! The icons of the new window, by what they say: each is a drawing of the app's set ([`crate::icons`]). One icon has one
//! meaning, and a meaning one icon.

use craft::ui::primitives::IconSpec;
use egui::{Color32, Painter, Rect};

use crate::icons;

/// Lists each icon once: its name here and that of its drawing in the set.
macro_rules! icons {
    ($($(#[$doc:meta])* $name:ident = $drawing:literal,)*) => {
        /// An icon.
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
        pub enum Icon {
            $($(#[$doc])* $name,)*
        }

        impl Icon {
            pub const ALL: &[Icon] = &[$(Icon::$name),*];

            /// The name of its drawing in the set.
            pub const fn name(self) -> &'static str {
                match self {
                    $(Icon::$name => $drawing,)*
                }
            }
        }
    };
}

icons! {
    Plus = "plus",
    Down = "chevron-down",
    Fold = "chevron-right",
    Save = "save",
    Undo = "undo",
    Redo = "redo",
    Panes = "panes",
    PaneLeft = "pane-left",
    PaneRight = "pane-right",
    Setup = "setup",
    Find = "search",
    Beside = "beside",
    Below = "below",
    Swap = "swap",
    Dots = "more",
    Close = "close",
    Gear = "settings",
    Dark = "dark",
    Check = "check",
    /// Moves together with other letters.
    Chain = "link",
    /// Only this one, although it could follow.
    Unchain = "link-broken",
    /// Cannot be changed here.
    Lock = "lock",
    /// Something is missing.
    Warning = "warning",
    /// Looked at.
    Seen = "eye",
    Select = "tool-selection",
    Pen = "tool-pen",
    Pencil = "tool-pencil",
    Shapes = "shapes",
    Ruler = "tool-measure",
    Type = "tool-type",
    Hand = "tool-hand",
    Stems = "stems",
    Behind = "letter-behind",
    Weights = "weights-behind",
    Opened = "panel-history",
    Picture = "picture",
    MirrorAcross = "flip-horizontal",
    MirrorDown = "flip-vertical",
    Turn = "rotate-clockwise",
    AddPart = "part-add",
    Print = "print",
    /// A copy of something.
    Copy = "copy",
    /// A letter that is part of another.
    Part = "part",
    Kerning = "kerning",
    /// The space at the sides of a letter.
    Sides = "sides",
    /// Every letter as wide as the others.
    OneWidth = "one-width",
    Size = "font-size",
    Bolder = "weights",
    Wider = "hscale",
    Slant = "skew",
    Corners = "corner",
    SmallCaps = "small-caps",
    /// Raised and lowered figures.
    SmallFigures = "small-figures",
    /// Letters drawn as one.
    Joined = "ligature",
    /// One that stands alone though it could follow others.
    Broken = "link-broken",
    /// The place on a letter where marks sit.
    Anchor = "anchor",
    /// A letter with its mark.
    Marks = "marks",
    Lasso = "tool-lasso",
    Scale = "tool-scale",
    Rotate = "tool-rotate",
    Rapid = "tool-rapid",
    Spiro = "tool-spiro",
    Pixel = "tool-pixel",
    Rectangle = "tool-rect",
    Oval = "tool-ellipse",
    Knife = "tool-knife",
    Eraser = "tool-erase",
    Note = "tool-note",
    NoteSelect = "note-select",
    NoteArrow = "note-arrow",
    NoteCircle = "note-circle",
    Minus = "minus",
    Hint = "tool-hint",
    /// Curves on the way from one weight to the next.
    Curves = "tool-hoi",
    /// A point where the outline turns.
    NodeCorner = "node-corner",
    /// A point the outline runs through smoothly.
    NodeSmooth = "node-smooth",
    /// A smooth node at which both curves bend alike.
    NodeStar = "node-star",
    /// A smooth node whose curve may change its bend faster.
    NodeLoose = "node-loose",
    /// A smooth node where a curve goes over into a line, and one where a line goes over into a curve.
    NodeCurveLine = "node-curve-line",
    NodeLineCurve = "node-line-curve",
    /// The point a path begins at.
    NodeStart = "node-start",
    /// A straight piece of outline.
    Straight = "segment-line",
    /// A curved piece of outline.
    Curved = "segment-curve",
    JoinPaths = "path-join",
    OpenPath = "path-open",
    /// The kinds of corners.
    Sharp = "corner-sharp",
    Round = "corner-round",
    Trap = "corner-trap",
    OpenCorner = "corner-open",
    Loop = "corner-loop",
    Across = "arrows-across",
    UpDown = "arrows-down",
    /// Back to how it was drawn.
    Reset = "reset",
    Language = "language",
    /// Bring up to date.
    Refresh = "refresh",
    Blur = "blur",
    Pixels = "tool-pixel",
    Unite = "pf-add",
    Subtract = "pf-subtract",
    Intersect = "pf-intersect",
    AlignLeft = "objalign-left",
    AlignAcross = "objalign-hcenter",
    AlignRight = "objalign-right",
    AlignTop = "objalign-top",
    AlignDown = "objalign-vcenter",
    AlignBottom = "objalign-bottom",
    /// Advance width.
    Advance = "advance",
    Angle = "angle",
    /// Draw as Stroke.
    AsStroke = "as-stroke",
    Axis = "axis",
    Batch = "batch",
    /// Show Bounding Box.
    Bbox = "bbox",
    Becomes = "becomes",
    /// Butt cap.
    CapButt = "cap-butt",
    /// Round cap.
    CapRound = "cap-round",
    /// Square cap.
    CapSquare = "cap-square",
    Changed = "changed",
    /// Checked.
    Checks = "checks",
    ChevronUp = "chevron-up",
    ClosedPath = "closed-path",
    /// Add Color Layer.
    ColorLayer = "color-layer",
    /// Overlay Glyphs.
    Compare = "compare",
    /// Cubic curves.
    Cubic = "cubic",
    /// Keep Curve Shape.
    Curvature = "curvature",
    CutOut = "cut-out",
    CutShape = "cut-shape",
    /// Decompose Component.
    Decompose = "decompose",
    /// Tip size.
    Diameter = "diameter",
    /// Counterclockwise.
    DirCcw = "dir-ccw",
    /// Clockwise.
    DirCw = "dir-cw",
    Direction = "direction",
    TopToBottom = "direction-ttb",
    /// Display Options.
    Display = "display",
    /// Distribute Horizontally.
    DistributeH = "distribute-h",
    /// Distribute Vertically.
    DistributeV = "distribute-v",
    Empty = "empty",
    /// Error.
    Fault = "error",
    Exception = "exception",
    /// Open Large View.
    Expand = "expand",
    /// Exported.
    Export = "export",
    /// Not exported.
    ExportOff = "export-off",
    /// Hidden.
    EyeOff = "eye-off",
    Fill = "fill",
    /// Smart set.
    Filter = "filter",
    /// Fit All Lines.
    FitAll = "fit-all",
    FitGlyph = "fit-glyph",
    FitLine = "fit-line",
    Fix = "fix",
    /// Open….
    Folder = "folder",
    /// New Font….
    FontNew = "font-new",
    /// Snap to Grid.
    GridSnap = "grid-snap",
    /// Drag to reorder.
    Grip = "grip",
    Guide = "guide",
    Handle = "handle",
    /// Incoming handle.
    HandleIn = "handle-in",
    /// Outgoing handle.
    HandleOut = "handle-out",
    /// Height lines.
    Heights = "heights",
    /// Ghost hint.
    HintGhost = "hint-ghost",
    /// Vertical stem.
    HintH = "hint-h",
    /// Horizontal stem.
    HintV = "hint-v",
    /// Information.
    Info = "info",
    /// Join Groups.
    Join = "join",
    /// Kerning group.
    KernGroup = "kern-group",
    /// New Layer.
    LayerAdd = "layer-add",
    /// Add Line.
    LineAdd = "line-add",
    LineSpacing = "line-spacing",
    /// Not locked.
    Unlocked = "lock-open",
    MoveDown = "move-down",
    MoveUp = "move-up",
    /// Add Nodes.
    NodeAdd = "node-add",
    /// Show Numbers.
    Numbers = "numbers",
    Opacity = "opacity",
    /// Edit Base Glyph.
    OpenGlyph = "open-glyph",
    OriginPoint = "origin-point",
    Outline = "outline",
    Path = "path",
    LeftToRight = "pdir-ltr",
    RightToLeft = "pdir-rtl",
    Exclude = "pf-exclude",
    /// Run.
    Play = "play",
    Preview = "preview",
    /// Quadratic curves.
    Quadratic = "quadratic",
    Range = "range",
    /// Rotate Counterclockwise.
    RotateCcw = "rotate-ccw",
    /// Rotate Clockwise.
    RotateCw = "rotate-cw",
    ScaleDown = "scale-down",
    ScaleUp = "scale-up",
    Script = "script",
    /// Glyph set.
    Set = "set",
    /// Left sidebearing.
    SideLeft = "side-left",
    /// Right sidebearing.
    SideRight = "side-right",
    /// Create Groups from Shapes….
    Similar = "similar",
    SlantDown = "slant-down",
    SlantLeft = "slant-left",
    SlantRight = "slant-right",
    SlantUp = "slant-up",
    Sort = "sort",
    /// Stroke in the center.
    StrokeCenter = "stroke-center",
    /// Stroke on the left.
    StrokeLeft = "stroke-left",
    /// Stroke on the right.
    StrokeRight = "stroke-right",
    /// Stroke thickness.
    StrokeWidth = "stroke-width",
    /// Swap Unicode Values.
    SwapCode = "swap-code",
    /// Palettes.
    Swatches = "swatches",
    /// Round tip.
    TipRound = "tip-round",
    /// Square tip.
    TipSquare = "tip-square",
    /// Convert Node.
    Convert = "tool-convert",
    /// Snap to Outlines.
    Magnet = "tool-magnet",
    /// Edit All Masters.
    AllMasters = "tool-select-weights",
    TypeVertical = "tool-type-vertical",
    Zoom = "tool-zoom",
    Transform = "transform",
    /// Delete.
    Trash = "trash",
    /// Turn Upside Down.
    UpsideDown = "upside-down",
    /// New Version.
    VersionAdd = "version-add",
    Grid = "view-grid",
    /// Lines.
    ViewLines = "view-lines",
    ViewList = "view-list",
    /// One Glyph.
    ViewOne = "view-one",
    /// Table.
    ViewTable = "view-table",
    ZoomOut = "zoom-out",
}

impl Icon {
    /// The icon for craft's rows and buttons.
    pub fn spec(self) -> IconSpec<'static> {
        IconSpec::svg(icons::id_as_read(self.name()))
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
        for icon in Icon::ALL {
            assert!(has_icon(&icons::id(icon.name())), "{icon:?}");
        }
    }
}
