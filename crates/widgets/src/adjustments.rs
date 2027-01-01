//! The adjustments and the mask of a picture behind a letter: what the window calls them, and what adds and selects them.

use glyphcraft_kit::engine::model::{AdjustmentKind, Image, Layer, LayerSide};
use glyphcraft_kit::state::{AdjustmentAt, Drawing, Front, PictureAt};
use glyphcraft_kit::{Cx, Desk, Stand, Value, json, plain};

/// The name of each kind in commands, its label and its icon.
pub const KINDS: [(&str, &str, &str); 4] = [
    ("levels", "Levels", "dark"),
    ("invert", "Invert", "swap"),
    ("evenPaper", "Even Paper", "filter"),
    ("straighten", "Straighten", "rotate-clockwise"),
];

/// The label and the icon of an adjustment.
pub fn sign(kind: &AdjustmentKind) -> (&'static str, &'static str) {
    KINDS.iter().find(|(name, ..)| *name == kind.name()).map_or(("Adjustment", "filter"), |(_, label, icon)| (label, icon))
}

pub fn side(at: &PictureAt) -> LayerSide {
    if at.background { LayerSide::Background } else { LayerSide::Foreground }
}

/// `params` with the picture they are about.
pub fn of(at: &PictureAt, mut params: Value) -> Value {
    if let Some(map) = params.as_object_mut() {
        map.insert("glyph".to_owned(), json!(at.glyph));
        map.insert("layer".to_owned(), json!(at.layer));
        if at.background {
            map.insert("side".to_owned(), json!("background"));
        }
    }
    params
}

pub fn picture<'a>(cx: &Cx<'a>, at: &PictureAt) -> Option<(&'a Layer, &'a Image)> {
    let layer = cx.font()?.glyph(&at.glyph)?.layers.iter().find(|layer| layer.id == at.layer)?;
    Some((layer, layer.image_on(side(at))?))
}

/// Whether the picture can have adjustments, and whether it can get a mask.
pub fn takes(cx: &Cx<'_>, at: &PictureAt) -> (bool, bool) {
    let Some((layer, image)) = picture(cx, at) else { return (false, false) };
    // One that is exported with its glyph shows its file as it is.
    let fine = image.path.is_some() && !layer.exports_image();
    (fine, fine && image.mask.is_none())
}

/// Opens the drawing that has the picture, or the mask of it. Nothing is selected then.
fn open(desk: &mut Desk, stand: &mut Stand, at: &PictureAt, master: Option<&str>, mask: bool) {
    if let Some(master) = master {
        desk.show_letter_master(stand, master);
    }
    stand.adjustment = None;
    if let Front::Tab(id) = stand.front
        && let Some(tab) = desk.tab_mut(id)
    {
        let layer = (master != Some(at.layer.as_str())).then(|| at.layer.clone());
        tab.open_drawing(Drawing { layer, background: at.background, mask });
        tab.selection.clear();
    }
    stand.wish = Some("edit.deselect-all");
}

/// The master whose letter shows the picture; `None` for a background of all masters, which shows in the one in hand.
fn master(cx: &Cx<'_>, at: &PictureAt) -> Option<String> {
    picture(cx, at).filter(|(layer, _)| !layer.is_for_all_masters()).map(|(layer, _)| layer.master.clone())
}

/// Selects an adjustment: Properties shows its numbers.
pub fn select(cx: &Cx<'_>, at: PictureAt, id: u32) {
    let master = master(cx, &at);
    cx.desk(move |desk, stand| {
        open(desk, stand, &at, master.as_deref(), false);
        stand.adjustment = Some(AdjustmentAt { of: at, id });
    });
}

pub fn open_mask(cx: &Cx<'_>, at: PictureAt) {
    let master = master(cx, &at);
    cx.desk(move |desk, stand| open(desk, stand, &at, master.as_deref(), true));
}

/// Adds an adjustment on top of the others and selects it.
pub fn add(cx: &Cx<'_>, at: PictureAt, kind: &'static str) {
    let master = master(cx, &at);
    cx.work(move |session, desk, stand| {
        let added = match session.execute("image.addAdjustment", &of(&at, json!({ "kind": kind }))) {
            Ok(added) => added,
            Err(e) => return Some(plain(&e)),
        };
        open(desk, stand, &at, master.as_deref(), false);
        let id = added.get("adjustment").and_then(Value::as_u64).and_then(|id| u32::try_from(id).ok());
        stand.adjustment = id.map(|id| AdjustmentAt { of: at, id });
        None
    });
}

/// Gives the picture a mask as large as the letter's box and opens it.
pub fn add_mask(cx: &Cx<'_>, at: PictureAt) {
    let master = master(cx, &at);
    cx.work(move |session, desk, stand| {
        if let Err(e) = session.execute("image.addMask", &of(&at, json!({}))) {
            return Some(plain(&e));
        }
        open(desk, stand, &at, master.as_deref(), true);
        None
    });
}
