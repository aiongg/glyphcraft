//! The kinds of notes and of hints one can choose.

use crate::places::kit::Icon;

craft::ui::words! {
    /// The kinds of notes.
    pub struct ChoiceWords {
        choose: "glyphcraftEdit.chooseNote" = "Select note";
        text: "glyphcraftEdit.noteText" = "Text note";
        arrow: "glyphcraftEdit.noteArrow" = "Arrow";
        circle: "glyphcraftEdit.noteCircle" = "Circle";
        plus: "glyphcraftEdit.notePlus" = "Plus sign";
        minus: "glyphcraftEdit.noteMinus" = "Minus sign";
    }
}

/// The format of the hints one sets.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Hints {
    #[default]
    PostScript,
    TrueType,
}

impl Hints {
    pub fn id(self) -> &'static str {
        match self {
            Hints::PostScript => "postscript",
            Hints::TrueType => "truetype",
        }
    }

    pub fn find(id: &str) -> Option<Hints> {
        [Hints::PostScript, Hints::TrueType].into_iter().find(|kind| kind.id() == id)
    }
}

/// One tool for notes: its id, its icon and its name.
pub type NoteTool = (&'static str, Icon, fn(&ChoiceWords) -> &str);

/// The tools of today's canvas that make notes.
pub const NOTES: [NoteTool; 6] = [
    ("annotationText", Icon::Type, |w| w.text.as_str()),
    ("annotationArrow", Icon::NoteArrow, |w| w.arrow.as_str()),
    ("annotationCircle", Icon::NoteCircle, |w| w.circle.as_str()),
    ("annotationPlus", Icon::Plus, |w| w.plus.as_str()),
    ("annotationMinus", Icon::Minus, |w| w.minus.as_str()),
    ("annotationSelect", Icon::NoteSelect, |w| w.choose.as_str()),
];

/// The tool for notes called `id`.
pub fn note_tool(id: &str) -> Option<&'static str> {
    NOTES.iter().map(|(tool, _, _)| *tool).find(|tool| *tool == id)
}
