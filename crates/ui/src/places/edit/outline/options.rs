//! The choices of a drawing tool in the options row, and what Properties has for hints and curves between weights.
//!
//! | Tool | In the row |
//! |---|---|
//! | Note | text, arrow, circle, plus, minus, and choosing notes |
//! | Pixel | the grid of the font |
//! | Hint | PostScript or TrueType, and what can be set at the selected points |
//! | Curve interpolation | the axis |

use craft::ui::contract::Entry;
use craft::ui::runtime::commands::CommandRef;
use craft::ui::runtime::env::Env;
use egui::{Ui, vec2};
use glyphcraft_tools::tt_instructor::TtDirection;
use serde_json::json;

use crate::app::GlyphCraftApp;
use crate::app::catalog::SELECT_TOOL;
use crate::canvas::hoi;
use crate::panels::{info_box_hoi, info_box_ps_hint, info_box_tt};
use crate::places::kit::controls::shortcut;
use crate::places::kit::{self, Icon};
use crate::places::shared::words::PICKER;
use crate::places::tokens::{Look, font, gap, size};
use crate::places::{PlaceCx, inset};

craft::ui::words! {
    /// The words of the choices.
    pub struct ChoiceWords {
        choose: "glyphcraftEdit.chooseNote" = "Choose notes";
        text: "glyphcraftEdit.noteText" = "Text note";
        arrow: "glyphcraftEdit.noteArrow" = "Arrow";
        circle: "glyphcraftEdit.noteCircle" = "Circle";
        plus: "glyphcraftEdit.notePlus" = "Plus sign";
        minus: "glyphcraftEdit.noteMinus" = "Minus sign";
        grid: "glyphcraftEdit.grid" = "Grid";
        no_grid: "glyphcraftEdit.noGrid" = "0 to 10000";
        axis: "glyphcraftEdit.axis" = "Axis";
        /// Names of formats.
        postscript: "glyphcraftEdit.postscript" = "PostScript";
        truetype: "glyphcraftEdit.truetype" = "TrueType";
        horizontal: "glyphcraftEdit.hintHorizontal" = "Horizontal";
        vertical: "glyphcraftEdit.hintVertical" = "Vertical";
        ghost: "glyphcraftEdit.hintGhost" = "Ghost";
        /// What a TrueType instruction does with the points.
        snap: "glyphcraftEdit.hintSnap" = "Snap";
        stem: "glyphcraftEdit.hintStem" = "Stem";
        shift: "glyphcraftEdit.hintShift" = "Shift";
        between: "glyphcraftEdit.hintInterpolate" = "Interpolate";
        delta: "glyphcraftEdit.hintDelta" = "Delta";
        auto: "glyphcraftEdit.hintAuto" = "Auto";
        clear: "glyphcraftEdit.hintClear" = "Remove all";
    }
}

/// The width of the field of the grid.
const GRID: f32 = 56.0;
/// The widest grid the font takes.
const MAX_GRID: f64 = 10_000.0;

/// The kind of hints one sets.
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
type NoteTool = (&'static str, Icon, fn(&ChoiceWords) -> &str);

/// The tools of today's canvas that make notes.
const NOTES: [NoteTool; 6] = [
    ("annotationSelect", Icon::NoteSelect, |w| w.choose.as_str()),
    ("annotationText", Icon::Note, |w| w.text.as_str()),
    ("annotationArrow", Icon::NoteArrow, |w| w.arrow.as_str()),
    ("annotationCircle", Icon::NoteCircle, |w| w.circle.as_str()),
    ("annotationPlus", Icon::Plus, |w| w.plus.as_str()),
    ("annotationMinus", Icon::Minus, |w| w.minus.as_str()),
];

/// The tool for notes called `id`.
pub fn note_tool(id: &str) -> Option<&'static str> {
    NOTES.iter().map(|(tool, _, _)| *tool).find(|tool| *tool == id)
}

pub fn notes(ui: &mut Ui, cx: &mut PlaceCx<'_>) {
    let words = Env::of(ui).words::<ChoiceWords>();
    let now = cx.old_window().view.tool;
    for (tool, icon, name) in NOTES {
        if kit::icon_button(ui, icon, name(&words), "", Some(tool == now), true).clicked() {
            cx.run(SELECT_TOOL, json!({ "tool": tool }));
        }
    }
}

fn caption(ui: &mut Ui, words: &str) {
    let look = Look::of(ui);
    let galley = kit::lay(ui.painter(), words, font(size::TEXT), look.quiet);
    let rect = ui.allocate_space(galley.size()).1;
    ui.painter().galley(rect.min, galley, look.quiet);
    ui.add_space(gap::S);
}

/// The grid of the font, which is the size of a pixel.
pub fn grid(ui: &mut Ui, cx: &mut PlaceCx<'_>) {
    let words = Env::of(ui).words::<ChoiceWords>();
    let now = cx.view.doc.font.info.settings.grid_length.unwrap_or(1.0);
    caption(ui, words.grid.as_str());
    let field = ui.allocate_space(vec2(GRID, size::control())).1;
    let typed = kit::typed_number(ui, field, cx.slot.with("grid"), words.grid.as_str(), &kit::number(now), "", false);
    let Some(entered) = typed.entered else { return };
    match entered.trim().parse::<f64>().ok().filter(|v| (0.0..=MAX_GRID).contains(v)) {
        Some(to) if to != now => cx.run("font.settings.set", json!({ "gridSpacing": to })),
        Some(_) => {}
        None => cx.say(words.no_grid.as_str()),
    }
}

/// The axis along which curves bend.
pub fn axis(ui: &mut Ui, cx: &mut PlaceCx<'_>) {
    let words = Env::of(ui).words::<ChoiceWords>();
    let doc = std::rc::Rc::clone(&cx.view.doc);
    let Some(now) = hoi::axis(&doc.font, &cx.old_window().view).map(str::to_string) else { return };
    let choices: Vec<Entry<String>> = doc.font.axes.iter().map(|axis| Entry::new(axis.tag.clone(), axis.name.clone())).collect();
    if let Some(tag) = kit::pick(ui, words.axis.as_str(), &now, &choices, PICKER) {
        cx.run("hoi.selectAxis", json!({ "axis": tag }));
    }
}

/// PostScript or TrueType, and the hints to set. Returns the other kind when it is chosen.
pub fn hints(ui: &mut Ui, kind: Hints, cx: &mut PlaceCx<'_>) -> Option<Hints> {
    let words = Env::of(ui).words::<ChoiceWords>();
    let kinds = [(Hints::PostScript, words.postscript.as_str(), ""), (Hints::TrueType, words.truetype.as_str(), "")];
    let chosen = kit::segments(ui, kind, &kinds).filter(|to| *to != kind);
    ui.add_space(gap::M);
    let app = cx.old_window();
    let (points, held) = (!app.tools.selection.is_empty(), !app.tools.selection.hints.is_empty());
    let direction = app.view.hinting.instructor.direction;
    // The words, the key while the tool has one, the command, and whether it can work.
    let rows: Vec<(&str, &str, &str, bool)> = match kind {
        Hints::PostScript => vec![
            (words.horizontal.as_str(), "", "hint.ps.addHorizontalHint", true),
            (words.vertical.as_str(), "", "hint.ps.addVerticalHint", true),
            (words.ghost.as_str(), "", "hint.ps.makeGhostHint", held),
            (words.auto.as_str(), "", "hint.ps.autohintGlyph", true),
            (words.clear.as_str(), "", "hint.ps.clearGlyphHints", true),
        ],
        Hints::TrueType => vec![
            (
                if direction == TtDirection::Vertical { words.vertical.as_str() } else { words.horizontal.as_str() },
                "X",
                "hint.tt.toggleDirection",
                true,
            ),
            (words.snap.as_str(), "A", "hint.tt.snapPoint", points),
            (words.stem.as_str(), "S", "hint.tt.addStemHint", points),
            (words.shift.as_str(), "F", "hint.tt.shiftPoints", points),
            (words.between.as_str(), "G", "hint.tt.interpolate", points),
            (words.delta.as_str(), "E", "hint.tt.addDelta", points),
            (words.auto.as_str(), "", "hint.tt.autohintGlyph", true),
            (words.clear.as_str(), "", "hint.tt.removeHints", true),
        ],
    };
    for (name, key, id, works) in rows {
        let mut button = kit::button(ui, name, false, works);
        if !key.is_empty() {
            button = button.on_hover_text(shortcut(ui.ctx(), key));
        }
        if button.clicked() {
            cx.fire(CommandRef::new(id));
        }
    }
    chosen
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
