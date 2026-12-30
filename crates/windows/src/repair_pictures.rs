//! What 23.6.1 Repair shows of each glyph: the repair is made on a copy of the font, and each drawing stands beside what
//! became of it, with the nodes that go and come marked.

use std::sync::Arc;

use glyphcraft_kit::engine::Session;
use glyphcraft_kit::engine::model::{Font, Layer, NodeKind, Shape};
use glyphcraft_kit::letters::BezPath;
use glyphcraft_kit::{Value, plain};
use glyphcraft_widgets::blocks::MarkedDrawing;

/// The most glyphs that are drawn; further ones are listed by their names.
const DRAWN: usize = 600;

#[derive(Clone, Default)]
pub struct Repaired {
    pub name: String,
    /// The drawing and the width, as the glyph is now; `None` for one that isn't drawn here.
    pub drawing: Option<(Arc<BezPath>, f64)>,
    pub before: MarkedDrawing,
    pub after: MarkedDrawing,
    /// The repair changes no outline: `before` and `after` show nothing new.
    pub same_outline: bool,
    /// It changes the spacing: the two drawings stand between their lines.
    pub spacing: bool,
    /// What it changes then, where that is a code, a name or a width: the value now and the one to come.
    pub values: Vec<(String, String)>,
}

/// The glyphs `names` before and after `audit.fix` with `asked`. `report` marks where the problems are.
pub fn repaired(session: &Session, asked: &Value, names: &[String], report: Option<&Value>) -> Result<Vec<Repaired>, String> {
    let mut copy = Session::from(session.detached().map_err(|e| plain(&e))?.session());
    copy.execute("audit.fix", asked).map_err(|e| plain(&e))?;
    let (font, then) = (session.font().map_err(|e| plain(&e))?, copy.font().map_err(|e| plain(&e))?);
    Ok(names
        .iter()
        .enumerate()
        .map(|(at, name)| one(font, then, name, report.filter(|_| at < DRAWN).map(|report| (report, asked)), at < DRAWN))
        .collect())
}

fn one(font: &Font, then: &Font, name: &str, report: Option<(&Value, &Value)>, drawn: bool) -> Repaired {
    let mut made = Repaired { name: name.to_owned(), ..Repaired::default() };
    let Some(before) = font.glyph(name).filter(|_| drawn) else { return made };
    // A renamed glyph keeps its place and its layers.
    let renamed = || {
        let there = font.glyphs.position(name).and_then(|at| then.glyphs.iter().nth(at))?;
        (font.glyph(&there.name).is_none() && there.layers == before.layers).then_some(there)
    };
    let Some(after) = then.glyph(name).or_else(renamed) else { return made };
    let masters = || before.layers.iter().filter(|layer| layer.is_master_layer());
    // The first master in which the drawing changes, else the first.
    let changed = |layer: &&Layer| after.layer(&layer.id).is_some_and(|then| then.shapes != layer.shapes);
    let redrawn = masters().find(changed);
    made.same_outline = redrawn.is_none();
    let Some(layer) = redrawn.or_else(|| masters().next()) else { return made };
    let new = after.layer(&layer.id).unwrap_or(layer);
    let (path, nodes) = drawing(font, layer);
    let (then_path, then_nodes) = drawing(then, new);
    let missing = |from: &[[f64; 2]], node: &[f64; 2]| !from.iter().any(|other| (other[0] - node[0]).abs() < 0.5 && (other[1] - node[1]).abs() < 0.5);
    let mut gone: Vec<[f64; 2]> = nodes.iter().copied().filter(|node| missing(&then_nodes, node)).collect();
    gone.extend(reported(report, name, &layer.id));
    let come = then_nodes.iter().copied().filter(|node| missing(&nodes, node)).collect();
    let path = Arc::new(path);
    made.drawing = Some((Arc::clone(&path), layer.width));
    // A change of spacing alone moves the drawing sideways at most: the marks would say nothing, the numbers do.
    let spacing = moved_sideways(&path, &then_path).is_some_and(|by| by != 0.0 || layer.width != new.width);
    let (gone, come, widths) = match spacing {
        true => (Vec::new(), Vec::new(), [Some(layer.width), Some(new.width)]),
        false => (gone, come, [None, None]),
    };
    made.before = MarkedDrawing { path, marks: gone, width: widths[0] };
    made.after = MarkedDrawing { path: Arc::new(then_path), marks: come, width: widths[1] };
    made.spacing = spacing;
    if made.same_outline || spacing {
        let codes = |codes: &[u32]| match codes {
            [] => "–".to_owned(),
            codes => codes.iter().map(|code| format!("U+{code:04X}")).collect::<Vec<_>>().join(" "),
        };
        let mut both = vec![(name.to_owned(), after.name.clone()), (codes(&before.unicodes), codes(&after.unicodes))];
        if !spacing {
            both.push((layer.width.to_string(), new.width.to_string()));
        }
        made.values = both.into_iter().filter(|(now, then)| now != then).collect();
    }
    made
}

/// How far to the side `then` stands from `now`, where it is the same outline.
fn moved_sideways(now: &BezPath, then: &BezPath) -> Option<f64> {
    let points = |path: &BezPath| path.elements().iter().filter_map(|element| element.end_point()).collect::<Vec<_>>();
    if now.elements().len() != then.elements().len() {
        return None;
    }
    let (now, then) = (points(now), points(then));
    let by = now.first().zip(then.first()).map_or(0.0, |(now, then)| then.x - now.x);
    now.iter().zip(&then).all(|(now, then)| (then.x - now.x - by).abs() < 0.5 && (then.y - now.y).abs() < 0.5).then_some(by)
}

/// The outline of a layer with its components, and its on-curve nodes.
fn drawing(font: &Font, layer: &Layer) -> (BezPath, Vec<[f64; 2]>) {
    let (mut outline, mut nodes) = (BezPath::new(), Vec::new());
    for shape in &layer.shapes {
        match shape {
            Shape::Path(path) => {
                nodes.extend(path.nodes.iter().filter(|node| node.kind != NodeKind::OffCurve).map(|node| [node.x, node.y]));
                outline.extend(path.to_bez().into_iter().flatten());
            }
            Shape::Component(component) => outline.extend(font.component_outline(component, &layer.master).into_iter().flatten()),
            _ => {}
        }
    }
    (outline, nodes)
}

/// The spots in this layer that the repaired checks or results point at; `report` comes with what `audit.fix` was asked.
fn reported<'a>(report: Option<(&'a Value, &'a Value)>, glyph: &'a str, layer: &'a str) -> impl Iterator<Item = [f64; 2]> + 'a {
    let asked = report.map(|(_, asked)| asked);
    let results = report.and_then(|(report, _)| report.get("results")).and_then(Value::as_array).into_iter().flatten();
    let listed = move |key: &str, value: Option<&Value>| {
        asked.and_then(|asked| asked.get(key)).and_then(Value::as_array).is_none_or(|list| value.is_some_and(|value| list.contains(value)))
    };
    let open = results.filter(|result| result.get("ignored").and_then(Value::as_bool) != Some(true));
    let repaired = open.filter(move |result| listed("checks", result.get("check")) && listed("results", result.get("id")));
    repaired.filter_map(move |result| {
        let place = result.get("location")?;
        let text = |key: &str| place.get(key).and_then(Value::as_str);
        let point = place.get("point")?;
        (text("glyph") == Some(glyph) && text("layer") == Some(layer)).then_some([point.get(0)?.as_f64()?, point.get(1)?.as_f64()?])
    })
}
