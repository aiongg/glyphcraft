//! The drawing tools on a letter that stands in no tab: a window shows it where it likes, from a session of its own.

use egui::{Pos2, Rect, Response, Stroke, Ui, pos2};
use glyphcraft_editing::ToolSession;
use glyphcraft_editing::target::EditTarget;
use glyphcraft_geom::Point;
use glyphcraft_kit::engine::Session;
use glyphcraft_kit::engine::model::{Layer, LayerSide};
use glyphcraft_kit::{Look, NoteKind, Tool, Value, gap, json};
use glyphcraft_tools::hit::hit_test;
use glyphcraft_tools::{KeyEvent, Modifiers, Overlay, OverlayKind, Scene, Selection, View};

use crate::hand::{Did, NEAR, id_of, in_words, keys, pointer};
use crate::{input, marks, measure, nodes, open};

/// The least and the largest zoom.
pub const LEAST: f64 = crate::camera::LEAST;
pub const MOST: f64 = crate::camera::MOST;

/// Nodes are marks with an edge here, however small the letter is: `nodes` draws dots below this height of the em.
const MARKED: f64 = 150.0;
const SIDE: LayerSide = LayerSide::Foreground;

/// A letter and where it stands: its origin on the screen, and the points for one unit.
#[derive(Clone, Copy)]
pub struct Spot<'a> {
    pub glyph: &'a str,
    pub master: &'a str,
    pub origin: Pos2,
    pub scale: f64,
    /// Only the handles of selected nodes show, and can be taken.
    pub small: bool,
}

impl Spot<'_> {
    pub fn at(&self, x: f64, y: f64) -> Pos2 {
        pos2(self.origin.x + (x * self.scale) as f32, self.origin.y - (y * self.scale) as f32)
    }

    fn view(&self) -> View {
        View::new(self.scale, Point::new(f64::from(self.origin.x), f64::from(self.origin.y)))
    }

    fn layer<'s>(&self, session: &'s Session) -> Option<&'s Layer> {
        session.font().ok()?.glyph(self.glyph)?.layers.iter().find(|layer| layer.id == self.master)
    }
}

#[derive(Default)]
pub struct Lone {
    tools: ToolSession,
    given: Option<&'static str>,
    mods: Modifiers,
    overlays: Vec<Overlay>,
    busy: bool,
    revision: Option<u64>,
    /// What was asked about the line of the Measure tool, and the answer.
    ruler: Option<(Value, Value)>,
}

impl Lone {
    /// A drag or a path that isn't finished.
    pub fn is_busy(&self) -> bool {
        self.busy
    }

    /// Whether a node, a handle or the outline lies at a place on the screen.
    pub fn touches(session: &Session, spot: &Spot<'_>, at: Pos2) -> bool {
        let view = spot.view();
        let at = view.to_font(Point::new(f64::from(at.x), f64::from(at.y)));
        let scene = session.font().ok().and_then(|font| Scene::from_font_side(font, None, spot.glyph, Some(spot.master), SIDE));
        scene.is_some_and(|scene| hit_test(&scene, &view, at, NEAR).is_some())
    }

    /// Lets go of what is drawn or selected.
    pub fn leave(&mut self) {
        *self = Lone::default();
    }

    /// Hands what was done on `response` to the tool. `pans`: the press moves the page. Gives what the tool says.
    pub fn take(
        &mut self,
        ui: &Ui,
        response: &Response,
        session: &mut Session,
        tool: Tool,
        spot: &Spot<'_>,
        room: Rect,
        pans: bool,
    ) -> Option<String> {
        let Some(id) = id_of(tool, NoteKind::Text) else {
            self.overlays.clear();
            return None;
        };
        let view = spot.view();
        let mut did = Vec::new();
        if !pans {
            self.mods = pointer(ui, response, view, true, self.mods, &mut did);
        }
        if !ui.ctx().egui_wants_keyboard_input() {
            glyphcraft_kit::field::page_reads_keys(ui.ctx());
            keys(ui, self.busy, &mut did);
        }
        let revision = session.doc().ok().map(|doc| doc.revision);
        let elsewhere = self.tools.edit_target().glyph.as_deref() != Some(spot.glyph);
        if did.is_empty() && self.given == Some(id) && self.revision == revision && !elsewhere {
            return None;
        }
        for (key, on) in [
            ("annotations", false),
            ("guides", false),
            ("background", false),
            ("anchors", false),
            ("boundingBox", true),
            ("hints", false),
            ("showImage", false),
        ] {
            session.set_view_switch(key, on);
        }
        self.tools.set_view(view, Some((f64::from(room.width()), f64::from(room.height()))));
        self.tools.set_little_room(spot.small);
        if elsewhere {
            let (glyph, master) = (Some(spot.glyph.to_owned()), Some(spot.master.to_owned()));
            self.tools.set_edit_target(EditTarget { glyph, layer: master.clone(), master, side: SIDE, focus: None });
        }
        let mut said = None;
        if self.given != Some(id) {
            match self.tools.select_tool(session, id) {
                Ok(_) => self.given = Some(id),
                Err(e) => said = Some(e),
            }
        }
        for did in did {
            let report = match did {
                Did::Pointer(event) => self.tools.pointer(session, &[event]),
                Did::Key(key, mods) => self.tools.key(session, KeyEvent::press(key, mods)).map(|(report, _)| {
                    let _ = self.tools.key(session, KeyEvent::release(key, mods));
                    report
                }),
                Did::Space(on, mods) => {
                    let key = glyphcraft_tools::Key::Space;
                    self.tools.key(session, if on { KeyEvent::press(key, mods) } else { KeyEvent::release(key, mods) }).map(|(report, _)| report)
                }
                // The window has no menu Edit, and nothing is pasted into a letter here.
                Did::Row(_) | Did::Steps(_) | Did::Paste(_) => continue,
            };
            match report {
                Ok(report) => said = report.status.or_else(|| report.errors.into_iter().next()).or(said),
                Err(e) => said = Some(e),
            }
        }
        let report = self.tools.report(session, Vec::new());
        // The line of the Measure tool stays, and holds nothing back.
        let open = self.tools.open() && tool != Tool::Measure;
        (self.overlays, self.busy) = (report.overlays, report.busy || open);
        self.revision = session.doc().ok().map(|doc| doc.revision);
        said.map(|said| in_words(&said))
    }

    /// The nodes of the letter the tools work on, the box around what is selected in it, and what the tool draws. `beside` gives
    /// the letters of the line for the Measure tool: `{glyph, layer, x, y}`, from the origin of this one.
    pub fn paint(&mut self, ui: &Ui, session: &mut Session, spot: &Spot<'_>, tool: Tool, look: &Look, beside: &dyn Fn() -> Vec<Value>) {
        let at = |x: f64, y: f64| spot.at(x, y);
        if self.tools.edit_target().glyph.as_deref() != Some(spot.glyph) {
            nodes_of(ui, session, spot, &Selection::new(), look);
            return;
        }
        nodes_of(ui, session, spot, self.tools.selection(), look);
        let painter = ui.painter();
        if tool == Tool::Select
            && let (Ok(font), Some(layer)) = (session.font(), spot.layer(session))
            && let Some(glyph) = font.glyph(spot.glyph)
        {
            painter.extend(open::box_around((font, glyph, layer, SIDE), self.tools.selection(), spot.scale, &at, look));
        }
        marks::paint(ui, look, &self.overlays, &at);
        let ruler = self.overlays.iter().find_map(|overlay| match overlay {
            Overlay::Line { kind: OverlayKind::Ruler, from, to } => Some((*from, *to)),
            _ => None,
        });
        let Some((from, to)) = ruler.filter(|_| tool == Tool::Measure) else { return };
        let question = json!({
            "glyph": spot.glyph, "layer": spot.master, "side": SIDE.as_str(), "from": [from.x, from.y], "to": [to.x, to.y], "placements": beside(),
        });
        if self.ruler.as_ref().is_none_or(|(asked, _)| *asked != question) {
            let answer = session.query("measure.ruler", &question).unwrap_or_default();
            self.ruler = Some((question, answer));
        }
        let Some((_, answer)) = &self.ruler else { return };
        let ends = [at(from.x, from.y), at(to.x, to.y)];
        let along = (ends[1] - ends[0]).normalized();
        measure::numbers(ui, (&at, look), answer, along, Some((ends[1] + along * gap::l(), measure::length(from, to))));
    }
}

/// The nodes of a letter.
fn nodes_of(ui: &Ui, session: &Session, spot: &Spot<'_>, selection: &Selection, look: &Look) {
    let (Ok(font), Some(layer)) = (session.font(), spot.layer(session)) else { return };
    let em = (f64::from(font.units_per_em) * spot.scale).max(MARKED);
    let painter = ui.painter();
    let (marks, chosen) = nodes::shapes(layer, (selection, selection), None, (em, spot.small), look, &|x, y| spot.at(x, y), painter.clip_rect());
    painter.extend(marks);
    painter.extend(chosen);
}

/// The nodes of a letter the tools don't work on.
pub fn nodes(ui: &Ui, session: &Session, spot: &Spot<'_>, look: &Look) {
    nodes_of(ui, session, spot, &Selection::new(), look);
}

/// Whether the press that is down moves the page: Space is held, or the Hand is the tool. `before` is the answer of the last frame.
pub fn pans(ui: &Ui, response: &Response, tool: Tool, before: bool) -> bool {
    let pans = input::pans(ui, response, tool, before);
    input::cursor(ui, response, tool, pans);
    pans
}

/// The frame drawn with the Zoom tool in `room`, on the screen.
pub fn zoom_frame(ui: &Ui, room: Rect, look: &Look) -> Option<Rect> {
    let frame = input::frame_in(ui, room)?;
    ui.painter().rect_stroke(frame, 0.0, Stroke::new(1.0, look.hand), egui::StrokeKind::Middle);
    Some(frame)
}
