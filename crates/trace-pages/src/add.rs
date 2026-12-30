//! The traced letters into the font: the parameters of `glyph.addTraced`, and the command itself.

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use glyphcraft_geom::BezPath;
use glyphcraft_imagery::{Rgba8, to_png};
use glyphcraft_kit::engine::Session;
use glyphcraft_kit::engine::model::Shape;
use glyphcraft_kit::{Value, json, plain};
use glyphcraft_scan::{Kind, Picture, drawn};

use crate::drawings::Drawings;
use crate::numbers::Outlines;
use crate::work::State;

const COMMAND: &str = "glyph.addTraced";

/// Black ink on white paper, as a scan is.
fn png(picture: &Picture) -> Option<String> {
    let pixels = picture.ink().iter().flat_map(|ink| [255 - ink, 255 - ink, 255 - ink, 255]).collect();
    let bytes = to_png(&Rgba8 { width: picture.width(), height: picture.height(), pixels }).ok()?;
    Some(STANDARD.encode(bytes))
}

pub fn params(state: &State, drawings: &Drawings, outlines: &Outlines, master: Option<&str>, x_height: f64) -> Value {
    let hand = state.reading.kind() == Kind::Handwriting;
    let joined = hand && drawn::joined(&state.reading);
    let rooms = drawings.rooms(state);
    let mut all = Vec::new();
    for drawing in &drawings.list {
        let Some(glyph) = drawings.session.font().ok().and_then(|font| font.glyph(&drawing.glyph)) else { continue };
        let paths = glyph.layers.first().map(|layer| layer.shapes.as_slice()).unwrap_or_default();
        let paths = paths.iter().filter_map(|shape| if let Shape::Path(path) = shape { path.to_bez().ok() } else { None });
        let outline: BezPath = paths.flatten().collect();
        if outline.elements().is_empty() {
            continue;
        }
        let mut one = json!({ "name": drawing.key.name, "outline": outline.to_svg() });
        let mut say = |key: &str, value: Value| {
            if let Some(one) = one.as_object_mut() {
                one.insert(key.to_owned(), value);
            }
        };
        if let Some((_, pictures)) = drawings.pictures(drawing) {
            let written = &pictures.written;
            if let Some(png) = png(&written.picture) {
                let (anchor, by) = ([written.anchor.x, written.anchor.y], written.units_per_pixel(x_height));
                say("picture", json!({ "png": png, "anchor": anchor, "unitsPerPixel": by }));
            }
            let drawn = &pictures.drawn;
            for (key, cut) in [("leftCut", drawn.left_cut), ("rightCut", drawn.right_cut)] {
                if let Some(cut) = cut.filter(|_| joined).map(|cut| drawn.cut_in_units(cut, x_height)) {
                    say(key, json!([cut.x, cut.y]));
                }
            }
        }
        if let Some([left, right]) = rooms.map(|rooms| rooms.of(&drawing.key.name)) {
            say("left", json!((left * x_height).round()));
            say("right", json!((right * x_height).round()));
        }
        all.push(one);
    }
    let mut params = json!({
        "drawings": all, "existing": outlines.existing.id(), "alternatesInTurn": hand && outlines.in_turn,
    });
    if let Some(params) = params.as_object_mut() {
        if let Some(master) = master {
            params.insert("master".to_owned(), json!(master));
        }
        if let Some(rooms) = rooms {
            params.insert("space".to_owned(), json!((rooms.space() * x_height).round()));
        }
    }
    params
}

/// What came of it: the glyphs to show, or why nothing was added.
pub fn run(session: &mut Session, params: &Value) -> Result<Vec<String>, String> {
    let reply = session.execute(COMMAND, params).map_err(|e| plain(&e))?;
    let names = ["added", "replaced", "background"].into_iter().filter_map(|key| reply.get(key).and_then(Value::as_array)).flatten();
    Ok(names.filter_map(|name| name.as_str().map(str::to_owned)).collect())
}
