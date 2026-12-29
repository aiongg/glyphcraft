//! 10.2.3 Filters in the sidebar: dragging them into folders and into another order.

use egui::{Rect, Response, Stroke, StrokeKind};
use glyphcraft_kit::scrub::row_drag_given_up;
use glyphcraft_kit::{Cx, Look, Ui, json, plain, size};

/// The section of the filters kept on this computer.
const COMPUTER: &str = "filters";
/// The part of a folder's row, at its top and at its foot, that means beside it and not into it.
const EDGE: f32 = 0.25;

/// A row a filter can be dropped at.
struct Place {
    rect: Rect,
    path: String,
    folder: bool,
    /// Its place among the filters beside it.
    index: usize,
}

/// Where a filter goes, and what shows it: a line between two rows, or a frame around a folder.
struct Target {
    parent: String,
    index: usize,
    mark: Rect,
    into: bool,
}

#[derive(Default)]
pub(crate) struct Filing {
    dragged: Option<String>,
    let_go: bool,
    places: Vec<Place>,
}

/// The folder a path lies in; a section counts as one.
fn parent_of(path: &str) -> &str {
    path.rsplit_once('/').map_or("", |(parent, _)| parent)
}

/// Where the filters of a path are kept: in the font or on this computer.
fn shelf_of(path: &str) -> &str {
    path.split('/').next().unwrap_or("")
}

impl Filing {
    pub(crate) fn begin(&mut self) {
        self.places.clear();
        self.let_go = false;
    }

    /// Takes in the row of a filter or folder made here.
    pub(crate) fn row(&mut self, rect: Rect, response: &Response, path: &str, folder: bool) {
        if response.drag_started_by(egui::PointerButton::Primary) {
            self.dragged = Some(path.to_owned());
        }
        self.let_go |= response.drag_stopped() && self.dragged.as_deref() == Some(path);
        let index = self.places.iter().filter(|place| parent_of(&place.path) == parent_of(path)).count();
        self.places.push(Place { rect, path: path.to_owned(), folder, index });
    }

    fn target(&self, dragged: &str, at: egui::Pos2) -> Option<Target> {
        // The nearest row: above the first one means before it, under the last one after it.
        let near = |place: &&Place| ((place.rect.center().y - at.y).abs() * 16.0) as u32;
        let place = self.places.iter().filter(|place| shelf_of(&place.path) == shelf_of(dragged)).min_by_key(near)?;
        if place.path == dragged || place.path.strip_prefix(dragged).is_some_and(|rest| rest.starts_with('/')) {
            return None;
        }
        let height = (at.y - place.rect.top()) / place.rect.height();
        if place.folder && (EDGE..1.0 - EDGE).contains(&height) {
            let index = self.places.iter().filter(|own| parent_of(&own.path) == place.path && own.path != dragged).count();
            return Some(Target { parent: place.path.clone(), index, mark: place.rect, into: true });
        }
        let after = height > 0.5;
        let y = if after { place.rect.bottom() } else { place.rect.top() };
        let parent = parent_of(&place.path);
        // The engine counts the places without the filter that moves.
        let leaves = self.places.iter().any(|own| own.path == dragged && parent_of(dragged) == parent && own.index < place.index);
        let index = place.index.saturating_add(usize::from(after)).saturating_sub(usize::from(leaves));
        let mark = Rect::from_x_y_ranges(place.rect.x_range(), y..=y);
        Some(Target { parent: parent.to_owned(), index, mark, into: false })
    }

    /// Shows where the dragged filter would go, and moves it when it is let go.
    pub(crate) fn end(&mut self, ui: &Ui, cx: &Cx<'_>) {
        if self.dragged.is_some() && row_drag_given_up(ui) {
            self.dragged = None;
        }
        let Some(dragged) = &self.dragged else { return };
        let (down, at) = ui.input(|input| (input.pointer.primary_down(), input.pointer.interact_pos()));
        let target = at.and_then(|at| self.target(dragged, at));
        if let Some(target) = &target {
            let stroke = Stroke::new(2.0, Look::of(ui).hold);
            if target.into {
                ui.painter().rect_stroke(target.mark, size::RADIUS, stroke, StrokeKind::Inside);
            } else {
                ui.painter().hline(target.mark.x_range(), target.mark.top(), stroke);
            }
        }
        if down && !self.let_go {
            return;
        }
        let Some((from, target)) = self.dragged.take().zip(target).filter(|_| self.let_go) else { return };
        cx.work(move |session, _, stand| {
            let mut params = json!({ "filter": from, "index": target.index });
            // The filters on this computer have no folder at the top.
            if target.parent != COMPUTER
                && let Some(params) = params.as_object_mut()
            {
                params.insert("parent".to_owned(), json!(target.parent));
            }
            if let Err(e) = session.execute("fontView.moveFilter", &params) {
                return Some(plain(&e));
            }
            // What is selected goes along.
            let name = from.rsplit('/').next().unwrap_or("");
            let to = format!("{}/{name}", target.parent);
            for path in &mut stand.overview.entries {
                if let Some(rest) = path.strip_prefix(from.as_str()).filter(|rest| rest.is_empty() || rest.starts_with('/')) {
                    *path = format!("{to}{rest}");
                }
            }
            None
        });
        ui.ctx().request_repaint();
    }
}
