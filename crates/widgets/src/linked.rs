//! 3.3.4 Nodes linked to a guide or to one of the heights: which they are, which could be, and the command that changes it.
//! The control bar, the menus and the canvas read it here.

use glyphcraft_kit::engine::model::guide_data::{self, Link, MetricLine};
use glyphcraft_kit::engine::model::guide_follow::{Holder, placed};
use glyphcraft_kit::engine::model::{Font, Glyph, Guide, Layer, LayerSide, Shape};
use glyphcraft_kit::{Value, json};
use glyphcraft_tools::{GuideRef, GuideScope};

/// How far from a line a node lies on it still, in font units: what the engine takes.
const ON: f64 = 0.5;

/// What nodes are linked to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum To {
    Guide(GuideRef),
    /// A height, by its place in the font's list.
    Height(usize),
}

/// How the open letter stands to such a line.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Linked {
    /// The nodes of this letter that are linked, by shape and node.
    pub nodes: Vec<[usize; 2]>,
    /// Those that lie on the line.
    on: Vec<[usize; 2]>,
    /// Why nothing can be changed.
    pub why: Option<&'static str>,
}

/// A guide as it is stored, and as it stands in this letter.
pub fn guide_at(font: &Font, layer: &Layer, of: GuideRef) -> Option<(Guide, Guide)> {
    let (guide, holder) = match of.scope {
        GuideScope::Local => (layer.info.guides.get(of.index)?, Holder::Layer),
        GuideScope::Global => (font.master(&layer.master).ok()?.guides.get(of.index)?, Holder::Master),
    };
    Some((guide.clone(), placed(guide, holder, layer.width)))
}

impl Linked {
    /// `layer` is the side `side` of a drawing of `glyph`, as `side_view` gives it.
    pub fn of(font: &Font, glyph: &Glyph, layer: &Layer, side: LayerSide, to: To) -> Option<Linked> {
        let (links, line, locked) = match to {
            To::Guide(of) => {
                let (stored, placed) = guide_at(font, layer, of)?;
                (guide_data::links(&stored), placed, stored.locked)
            }
            To::Height(metric) => {
                let (master, own) = (font.master(&layer.master).ok()?, MetricLine { metric, zone: false });
                let y = guide_data::line_position(font, master, own)?;
                let links = guide_data::line_links(master).into_iter().filter(|(line, _)| *line == own).map(|(_, link)| link).collect();
                (links, Guide { y, ..Guide::default() }, false)
            }
        };
        let shared = !matches!(to, To::Guide(GuideRef { scope: GuideScope::Local, .. }));
        let of_master = glyph.layers.iter().any(|own| own.id == layer.id && own.is_master_layer()) && side == LayerSide::Foreground;
        let here = |link: &Link| if shared { of_master && link.glyph.as_deref() == Some(glyph.name.as_str()) } else { link.glyph.is_none() };
        let nodes: Vec<[usize; 2]> = links.iter().filter(|link| here(link)).map(|link| [link.shape, link.node]).collect();
        let on = nodes_on(layer, &line);
        let why = if glyph.info.locked {
            Some("The letter is locked")
        } else if locked {
            Some("The guide is locked")
        } else if shared && !of_master {
            Some("Works in the drawing of a master")
        } else if nodes.is_empty() && on.is_empty() {
            Some("No node lies on this line")
        } else {
            None
        };
        Some(Linked { nodes, on, why })
    }

    pub fn is_linked(&self) -> bool {
        !self.nodes.is_empty()
    }

    /// The command that links the nodes on the line, or unlinks those of this letter.
    pub fn turn(&self, glyph: &str, layer: &str, side: LayerSide, to: To) -> (&'static str, Value) {
        let (command, label, nodes) = if self.is_linked() {
            ("guide.unlinkPowerGuides", "Unlink Nodes", &self.nodes)
        } else {
            ("guide.makePowerGuide", "Link Nodes", &self.on)
        };
        let guide = match to {
            To::Guide(of) => json!(of),
            To::Height(index) => json!({ "scope": "metric", "index": index }),
        };
        let mut params = json!({ "glyph": glyph, "layer": layer, "guides": [guide], "nodes": nodes });
        if let Some(params) = params.as_object_mut().filter(|_| side == LayerSide::Background) {
            params.insert("side".to_owned(), json!(side.as_str()));
        }
        ("command.batch", json!({ "label": label, "steps": [{ "command": command, "params": params }] }))
    }
}

/// The nodes of the drawing that lie on the line, without those of locked paths.
fn nodes_on(layer: &Layer, line: &Guide) -> Vec<[usize; 2]> {
    let (sin, cos) = line.angle.to_radians().sin_cos();
    let paths = layer.shapes.iter().enumerate().filter_map(|(at, shape)| match shape {
        Shape::Path(path) if !path.info.locked => Some((at, path)),
        _ => None,
    });
    paths
        .flat_map(|(shape, path)| {
            let path = path.settled();
            let near = |x: f64, y: f64| ((y - line.y) * cos - (x - line.x) * sin).abs() <= ON;
            let on = path.nodes.iter().enumerate().filter(|(_, node)| node.on_curve() && near(node.x, node.y));
            on.map(|(node, _)| [shape, node]).collect::<Vec<_>>()
        })
        .collect()
}
