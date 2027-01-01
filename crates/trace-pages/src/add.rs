//! The traced letters into the font: the parameters of `glyph.addTraced`, and the command itself.

use glyphcraft_geom::BezPath;
use glyphcraft_kit::engine::Session;
use glyphcraft_kit::engine::model::Shape;
use glyphcraft_kit::engine::page_work::{self, Numbers};
use glyphcraft_kit::{Value, json, plain};
use glyphcraft_scan::adjust::{Step, Straighten};
use glyphcraft_scan::{Kind, drawn};

use crate::drawings::Drawings;
use crate::numbers::Outlines;
use crate::work::{Sheet, State};

const COMMAND: &str = "glyph.addTraced";

/// An adjustment of a page, as the command takes it.
fn adjustment(step: &Step) -> Value {
    match step {
        Step::Levels { black, white } => json!({ "kind": "levels", "black": 100.0 * black, "white": 100.0 * white }),
        Step::Invert => json!({ "kind": "invert" }),
        Step::EvenPaper => json!({ "kind": "evenPaper" }),
        Step::Straighten(Straighten { angle, tilt: (across, down), lean, flat }) => {
            json!({ "kind": "straighten", "angle": angle, "tilt": [100.0 * across, 100.0 * down], "photo": [lean, flat] })
        }
    }
}

/// `numbers` are those the font has for the examples.
pub fn params(state: &State, drawings: &Drawings, outlines: &Outlines, numbers: &Numbers, master: Option<&str>, x_height: f64) -> Value {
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
            let drawn = &pictures.drawn;
            let place = pictures.sheet.and_then(|id| state.place(id));
            let unit = place.and_then(|place| state.sheets.get(place)).map(|sheet| sheet.unit);
            if let Some(lying) = place.zip(unit).and_then(|(place, unit)| drawn.lying(&state.reading, place, unit, x_height)) {
                let (at, pivot) = ([lying.position.x, lying.position.y], [lying.pivot.x, lying.pivot.y]);
                say("scan", json!({ "page": lying.scan, "position": at, "scale": lying.scale, "pivot": pivot, "mask": lying.mask.to_svg() }));
            }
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
    let sets = page_work::sets_of(state.sheets.iter().map(|sheet| (&*sheet.sum, sheet.source.index + 1, sheet.set.as_deref())));
    let work = |scan: usize, sheet: &Sheet| {
        let here = |name: &str| state.examples.get(name).is_some_and(|places| places.iter().any(|place| place.0 == scan));
        let outlines = outlines.kept(!hand, sheet.id, state.reading.size(scan)?, here);
        let set = sets.get(scan).and_then(Option::as_deref);
        page_work::of(&state.reading, scan, state.script, (set, &sheet.sum), (drawings.choices().cloned(), numbers), outlines)
    };
    let page = |(scan, sheet): (usize, &Sheet)| {
        let adjustments: Vec<Value> = state.reading.steps(scan).iter().map(adjustment).collect();
        json!({ "file": sheet.source.file.to_string_lossy(), "page": sheet.source.index + 1, "sum": &*sheet.sum, "adjustments": adjustments, "work": work(scan, sheet) })
    };
    let pages: Vec<Value> = state.sheets.iter().enumerate().map(page).collect();
    let mut params = json!({
        "drawings": all, "pages": pages, "existing": outlines.existing.id(), "alternatesInTurn": hand && outlines.in_turn,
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

/// What came of it: the glyphs to show and what is to be said of pages whose work the font cannot keep, or why nothing was added.
pub fn run(session: &mut Session, params: &Value) -> Result<(Vec<String>, Option<String>), String> {
    let reply = session.execute(COMMAND, params).map_err(|e| plain(&e))?;
    let names = ["added", "replaced", "background"].into_iter().filter_map(|key| reply.get(key).and_then(Value::as_array)).flatten();
    let lost = reply.get("workNotKept").and_then(Value::as_array).into_iter().flatten().find_map(|page| {
        let file = std::path::Path::new(page.get("file")?.as_str()?).file_name()?.to_string_lossy().into_owned();
        Some(format!("The work on {file} is not kept: {}", page.get("reason")?.as_str()?))
    });
    Ok((names.filter_map(|name| name.as_str().map(str::to_owned)).collect(), lost))
}
