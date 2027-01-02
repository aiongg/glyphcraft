//! 20.2.6 Picture, one adjustment of it: its numbers, and whether they count for all glyphs of the page or for the open one.

use egui::{Rect, Sense, vec2};
use glyphcraft_kit::controls::{longer, words};
use glyphcraft_kit::engine::DocState;
use glyphcraft_kit::engine::model::{Adjustment, AdjustmentKind, Glyph, GlyphTable, Image, LayerSide, MOST_TILT, ScanPage};
use glyphcraft_kit::state::{AdjustmentAt, PictureAt};
use glyphcraft_kit::{Cx, Label, Look, Ui, Value, fill, json, size, t};
use glyphcraft_widgets::adjustments::{of, picture, sign};
use glyphcraft_widgets::blocks::line as rule;
use glyphcraft_widgets::blocks::tabs::Tabs;
use glyphcraft_widgets::fields::Num;

use crate::head::{GAP, Head, from_left, plain_row};

/// The column of the words before the fields, and a field.
const WORD: f32 = 64.0;
const FIELD: f32 = 78.0;
/// The words before the fields, which share a column.
const WORDS: [&str; 5] = ["Black", "White", "Angle", "Tilt", "Glyphs"];
/// How far apart black and white stay, in percent.
const APART: f64 = 1.0;

pub struct Chosen<'a> {
    pub at: &'a PictureAt,
    image: &'a Image,
    page: &'a ScanPage,
    one: Adjustment,
}

impl<'a> Chosen<'a> {
    /// The adjustment that is selected, when it is one of the drawing that is open.
    pub fn of(cx: &Cx<'a>, selected: &'a AdjustmentAt, layer: &str) -> Option<Chosen<'a>> {
        let at = &selected.of;
        let background = cx.side() == LayerSide::Background;
        if cx.in_mask() || at.background != background || at.layer != layer || Some(at.glyph.as_str()) != cx.letter() {
            return None;
        }
        let (_, image) = picture(cx, at)?;
        let font = cx.font()?;
        let one = font.adjustments_of(image).into_iter().find(|one| one.id == selected.id)?;
        Some(Chosen { at, image, page: font.scan_of(image)?, one })
    }

    fn set(&self, cx: &Cx<'_>, mut values: Value) {
        if let Some(map) = values.as_object_mut() {
            map.insert("adjustment".to_owned(), json!(self.one.id));
        }
        cx.run("image.setAdjustment", of(self.at, values));
    }
}

#[derive(Default)]
pub struct Adjustments {
    count: Option<Counted>,
}

/// How many glyphs lie on a page, for one state of the font. Only what changed since is counted again: a number that is dragged
/// changes the font at every step.
struct Counted {
    font: u64,
    revision: u64,
    page: String,
    glyphs: GlyphTable,
    count: usize,
}

impl Counted {
    fn new(doc: &DocState, page: &str) -> Counted {
        let glyphs = doc.font.glyphs.clone();
        let count = glyphs.iter().filter(|glyph| lies_on(glyph, page)).count();
        Counted { font: doc.id, revision: doc.revision, page: page.to_owned(), glyphs, count }
    }

    /// The same for `doc` as it is now.
    fn now(mut self, doc: &DocState) -> Counted {
        if self.revision == doc.revision {
            return self;
        }
        let glyphs = &doc.font.glyphs;
        let (mut came, mut went) = (0_usize, glyphs.gone_since(&self.glyphs).filter(|glyph| lies_on(glyph, &self.page)).count());
        for (now, was) in glyphs.changed_since(&self.glyphs) {
            came = came.saturating_add(usize::from(lies_on(now, &self.page)));
            went = went.saturating_add(usize::from(was.is_some_and(|was| lies_on(was, &self.page))));
        }
        self.count = self.count.saturating_add(came).saturating_sub(went);
        (self.glyphs, self.revision) = (glyphs.clone(), doc.revision);
        self
    }
}

impl Adjustments {
    pub fn show(&mut self, ui: &mut Ui, cx: &Cx<'_>, chosen: &Chosen<'_>) {
        let (name, icon) = sign(&chosen.one.kind);
        Head::new(t(name)).show(ui, |ui, paper| super::icon(ui, paper, icon));
        rule(ui);
        match chosen.one.kind {
            AdjustmentKind::Levels { black, white } => {
                let (black, white) = (black * 100.0, white * 100.0);
                let level = |ui: &mut Ui, name: &'static str, now: f64, least: f64, most: f64| {
                    row(ui, name, |ui, word| {
                        let field = Num::new(name, now).unit("%").decimals(1).held(word).between(least, most);
                        field.show(ui, FIELD).map(|new| new.clamp(least, most))
                    })
                };
                if let Some(new) = level(ui, "Black", black, 0.0, (white - APART).max(0.0)) {
                    chosen.set(cx, json!({ "black": new }));
                }
                if let Some(new) = level(ui, "White", white, (black + APART).min(100.0), 100.0) {
                    chosen.set(cx, json!({ "white": new }));
                }
            }
            AdjustmentKind::Straighten { angle, tilt, .. } => {
                let new =
                    row(ui, "Angle", |ui, word| Num::new("Angle", angle).unit("°").decimals(2).held(word).between(-180.0, 180.0).show(ui, FIELD));
                if let Some(new) = new {
                    chosen.set(cx, json!({ "angle": new.clamp(-180.0, 180.0) }));
                }
                let most = MOST_TILT * 100.0;
                row(ui, "Tilt", |ui, _| {
                    let wide = ((ui.available_width() - GAP) / 2.0).min(FIELD + size::ICON);
                    for (at, name, icon) in from_left([(0, "Tilt Across", "arrows-across"), (1, "Tilt Down", "arrows-down")]) {
                        let now = tilt.map(|tilt| tilt * 100.0);
                        let field = Num::new(name, now.get(at).copied().unwrap_or(0.0)).icon(icon).unit("%").decimals(1).between(-most, most);
                        let Some(new) = field.show(ui, wide) else { continue };
                        let mut tilt = now;
                        if let Some(one) = tilt.get_mut(at) {
                            *one = new.clamp(-most, most);
                        }
                        chosen.set(cx, json!({ "tilt": tilt }));
                    }
                });
            }
            AdjustmentKind::Invert | AdjustmentKind::EvenPaper => {}
        }
        self.glyphs(ui, cx, chosen);
    }

    /// *Glyphs*: all of the page, or the open one alone.
    fn glyphs(&mut self, ui: &mut Ui, cx: &Cx<'_>, chosen: &Chosen<'_>) {
        let Some(doc) = cx.doc() else { return };
        let page = chosen.page.id.as_str();
        let before = self.count.take().filter(|counted| counted.font == doc.id && counted.page == page);
        let counted = before.map_or_else(|| Counted::new(doc, page), |counted| counted.now(doc));
        let count = counted.count;
        self.count = Some(counted);
        let own = chosen.image.own.iter().any(|own| own.id == chosen.one.id && own.kind.same_kind(&chosen.one.kind));
        // One glyph alone on its page has nothing to choose.
        if count < 2 && !own {
            return;
        }
        let choices = [fill!("All {count}", count), glyphcraft_kit::own(&chosen.at.glyph)];
        let taken = row(ui, "Glyphs", |ui, _| Tabs::new("Glyphs", &choices, usize::from(own)).or_menu().show(ui));
        if let Some(taken) = taken {
            chosen.set(cx, json!({ "onlyThis": taken == 1 }));
        }
    }
}

/// A row with a word before its field; `add` gets the place of the word.
fn row<'l, R>(ui: &mut Ui, name: impl Into<Label<'l>>, add: impl FnOnce(&mut Ui, Rect) -> R) -> R {
    plain_row(ui, size::control(), |ui| {
        // A longer word takes only the room a field leaves.
        let free = (ui.available_width() - GAP - FIELD - WORD).max(0.0);
        let word = WORD + longer(ui, &WORDS.map(Label::from)).min(free);
        let (place, _) = ui.allocate_exact_size(vec2(word, size::control()), Sense::hover());
        words(ui, place, name, Look::of(ui).text);
        add(ui, place)
    })
}

/// Whether a picture of `glyph` is a part of the page `id`.
fn lies_on(glyph: &Glyph, id: &str) -> bool {
    let on = |image: Option<&Image>| image.is_some_and(|image| image.scan.as_deref() == Some(id));
    let sides = [LayerSide::Foreground, LayerSide::Background];
    glyph.layers.iter().any(|layer| sides.iter().any(|side| on(layer.image_on(*side))))
}
