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
    /// The guide; of a height its line and the far edge of its zone.
    lines: Vec<Line>,
    /// Why nothing can be changed.
    pub why: Option<&'static str>,
    /// Of a global guide: why its nodes in all glyphs can't be linked. `None` of any other line.
    all: Option<Option<&'static str>>,
    /// Of a global guide: why its links in all glyphs can't be removed. `None` of any other line.
    all_off: Option<Option<&'static str>>,
}

#[derive(Clone, Debug, PartialEq)]
struct Line {
    guide: Value,
    linked: Vec<[usize; 2]>,
    /// The nodes that lie on it.
    on: Vec<[usize; 2]>,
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
        let shared = !matches!(to, To::Guide(GuideRef { scope: GuideScope::Local, .. }));
        let of_master = glyph.layers.iter().any(|own| own.id == layer.id && own.is_master_layer()) && side == LayerSide::Foreground;
        let here = |link: &Link| if shared { of_master && link.glyph.as_deref() == Some(glyph.name.as_str()) } else { link.glyph.is_none() };
        let line = |guide: Value, place: &Guide, links: &[Link]| Line {
            guide,
            linked: links.iter().filter(|link| here(link)).map(|link| [link.shape, link.node]).collect(),
            on: nodes_on(layer, place),
        };
        let mut locked = false;
        // Whether a glyph that isn't locked has a node on the global guide.
        let mut anywhere = false;
        let lines: Vec<Line> = match to {
            To::Guide(of) => {
                let (stored, placed) = guide_at(font, layer, of)?;
                locked = stored.locked;
                let links = guide_data::links(&stored);
                anywhere = links.iter().filter_map(|link| link.glyph.as_deref()).any(|name| font.glyph(name).is_none_or(|g| !g.info.locked));
                vec![line(json!(of), &placed, &links)]
            }
            To::Height(metric) => {
                let master = font.master(&layer.master).ok()?;
                let links = guide_data::line_links(master);
                let edge = |zone: bool| {
                    let own = MetricLine { metric, zone };
                    let y = guide_data::line_position(font, master, own)?;
                    let links: Vec<Link> = links.iter().filter(|(line, _)| *line == own).map(|(_, link)| link.clone()).collect();
                    let guide = json!({ "scope": if zone { "zone" } else { "metric" }, "index": metric });
                    Some(line(guide, &Guide { y, ..Guide::default() }, &links))
                };
                [edge(false)?].into_iter().chain(edge(true)).collect()
            }
        };
        let nodes: Vec<[usize; 2]> = lines.iter().flat_map(|line| line.linked.iter().copied()).collect();
        let why = if glyph.info.locked {
            Some("The letter is locked")
        } else if locked {
            Some("The guide is locked")
        } else if shared && !of_master {
            Some("Works in the drawing of a master")
        } else if nodes.is_empty() && lines.iter().all(|line| line.on.is_empty()) {
            Some("No node lies on this line")
        } else {
            None
        };
        let global = matches!(to, To::Guide(GuideRef { scope: GuideScope::Global, .. }));
        let all = global.then(|| match () {
            () if locked => Some("The guide is locked"),
            () if !of_master => Some("Works in the drawing of a master"),
            () => None,
        });
        // Removing takes what linking takes, and a link to remove.
        let all_off = all.map(|why| why.or((!anywhere).then_some("No node is linked to this guide")));
        Some(Linked { nodes, lines, why, all, all_off })
    }

    /// For a global guide: why the nodes on it can't be linked in all glyphs, when they can't.
    pub fn all_glyphs(&self) -> Option<Option<&'static str>> {
        self.all
    }

    /// For a global guide: why its links in all glyphs can't be removed, when they can't.
    pub fn unlinking_all(&self) -> Option<Option<&'static str>> {
        self.all_off
    }

    /// The command that removes the links of the guide in every glyph of the master of `layer`.
    pub fn unlink_all(&self, glyph: &str, layer: &str) -> (&'static str, Value) {
        let guides: Vec<&Value> = self.lines.iter().map(|line| &line.guide).collect();
        ("guide.unlinkPowerGuides", json!({ "glyph": glyph, "layer": layer, "guides": guides, "allGlyphs": true }))
    }

    /// The command that links the nodes on the guide in every glyph of the master of `layer`.
    pub fn link_all(&self, glyph: &str, layer: &str) -> (&'static str, Value) {
        let guides: Vec<&Value> = self.lines.iter().map(|line| &line.guide).collect();
        ("guide.makePowerGuide", json!({ "glyph": glyph, "layer": layer, "guides": guides, "allGlyphs": true }))
    }

    pub fn is_linked(&self) -> bool {
        !self.nodes.is_empty()
    }

    /// The command that links the nodes on the line, or unlinks those of this letter.
    pub fn turn(&self, glyph: &str, layer: &str, side: LayerSide) -> (&'static str, Value) {
        let (command, label) = if self.is_linked() { ("guide.unlinkPowerGuides", "Unlink Nodes") } else { ("guide.makePowerGuide", "Link Nodes") };
        let step = |line: &Line| {
            let nodes = if self.is_linked() { &line.linked } else { &line.on };
            let mut params = json!({ "glyph": glyph, "layer": layer, "guides": [line.guide], "nodes": nodes });
            if let Some(params) = params.as_object_mut().filter(|_| side == LayerSide::Background) {
                params.insert("side".to_owned(), json!(side.as_str()));
            }
            (!nodes.is_empty()).then(|| json!({ "command": command, "params": params }))
        };
        let steps: Vec<Value> = self.lines.iter().filter_map(step).collect();
        ("command.batch", json!({ "label": label, "steps": steps }))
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
