//! 20.2.6 Picture, one adjustment of it: its numbers, and whether they count for all glyphs of the page or for the open one.

use egui::{Rect, Sense, vec2};
use glyphcraft_kit::controls::words;
use glyphcraft_kit::engine::model::{Adjustment, AdjustmentKind, Font, Image, LayerSide, MOST_TILT, ScanPage};
use glyphcraft_kit::state::{AdjustmentAt, PictureAt};
use glyphcraft_kit::{Cx, Look, Ui, Value, json, size};
use glyphcraft_widgets::adjustments::{of, picture, sign};
use glyphcraft_widgets::blocks::line as rule;
use glyphcraft_widgets::blocks::tabs::Tabs;
use glyphcraft_widgets::fields::Num;

use crate::head::{GAP, Head, plain_row};

/// The column of the words before the fields, and a field.
const WORD: f32 = 64.0;
const FIELD: f32 = 78.0;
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
    /// How many glyphs lie on a page, for one state of the font.
    count: Option<((u64, u64, String), usize)>,
}

impl Adjustments {
    pub fn show(&mut self, ui: &mut Ui, cx: &Cx<'_>, chosen: &Chosen<'_>) {
        let (name, icon) = sign(&chosen.one.kind);
        Head::new(name).show(ui, |ui, paper| super::icon(ui, paper, icon));
        rule(ui);
        match chosen.one.kind {
            AdjustmentKind::Levels { black, white } => {
                let (black, white) = (black * 100.0, white * 100.0);
                let level = |ui: &mut Ui, name: &str, now: f64, least: f64, most: f64| {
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
                    for (at, (name, icon)) in [("Tilt Across", "arrows-across"), ("Tilt Down", "arrows-down")].into_iter().enumerate() {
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
        let key = (doc.id, doc.revision, chosen.page.id.clone());
        if self.count.as_ref().is_none_or(|(of, _)| *of != key) {
            self.count = Some((key, count(&doc.font, &chosen.page.id)));
        }
        let count = self.count.as_ref().map_or(1, |(_, count)| *count);
        let own = chosen.image.own.iter().any(|own| own.id == chosen.one.id && own.kind.same_kind(&chosen.one.kind));
        // One glyph alone on its page has nothing to choose.
        if count < 2 && !own {
            return;
        }
        let all = format!("All {count}");
        let taken = row(ui, "Glyphs", |ui, _| Tabs::new("Glyphs", &[&all, &chosen.at.glyph], usize::from(own)).or_menu().show(ui));
        if let Some(taken) = taken {
            chosen.set(cx, json!({ "onlyThis": taken == 1 }));
        }
    }
}

/// A row with a word before its field; `add` gets the place of the word.
fn row<R>(ui: &mut Ui, name: &str, add: impl FnOnce(&mut Ui, Rect) -> R) -> R {
    plain_row(ui, size::control(), |ui| {
        let (place, _) = ui.allocate_exact_size(vec2(WORD, size::control()), Sense::hover());
        words(ui, place, name, Look::of(ui).text);
        add(ui, place)
    })
}

/// The glyphs with a picture on the page `id`.
fn count(font: &Font, id: &str) -> usize {
    let on = |image: Option<&Image>| image.is_some_and(|image| image.scan.as_deref() == Some(id));
    let sides = [LayerSide::Foreground, LayerSide::Background];
    font.glyphs.iter().filter(|glyph| glyph.layers.iter().any(|layer| sides.iter().any(|side| on(layer.image_on(*side))))).count()
}
