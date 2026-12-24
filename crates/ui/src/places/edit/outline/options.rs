//! The kinds of notes and of hints one can choose, and what Properties has for hints and curves between weights.

use egui::{Ui, vec2};

use crate::app::GlyphCraftApp;
use crate::panels::{info_box_hoi, info_box_ps_hint, info_box_tt};
use crate::places::kit::Icon;
use crate::places::tokens::gap;
use crate::places::{PlaceCx, inset};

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

/// What Properties shows while one hints or bends curves: the values of the held hint, the pixel size and the held
/// instructions, or the curve of the held point.
pub fn values(ui: &mut Ui, cx: &mut PlaceCx<'_>) {
    inset(ui, gap::L, |ui| {
        ui.spacing_mut().item_spacing = vec2(gap::S, gap::S);
        let GlyphCraftApp { models, sent, .. } = cx.old_window();
        let info = &models.palette.info_box;
        if let Some(tt) = &info.tt {
            info_box_tt::view(ui, tt, sent);
        } else if let Some(hint) = &info.ps_hint {
            info_box_ps_hint::view(ui, hint, sent);
        } else if let Some(curve) = &info.hoi {
            info_box_hoi::view(ui, curve, models.sweep_position(), sent);
        }
    });
}
