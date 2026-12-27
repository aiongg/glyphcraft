//! The incompatibility indicators: the corner of each Font View cell whose layers cannot interpolate, with the reason the
//! engine gives (`fontView.cell.badgeIncompatible`), and that reason in the status line for the edited glyph. On the canvas
//! the row over the axes says what is missing (`places::edit::missing`).
//!
//! The answers are the engine's (`SessionInterpExt`), kept there until a glyph changes. Working them out for a large
//! font takes longer than a frame, so one projection does at most [`WORK_PER_PASS`] of it: [`scan`] runs before the
//! models are projected and checks the cells in view first, then the rest of the font; [`project`] checks the edited
//! glyph. While answers are missing the next frame is asked for, a cell without one shows no corner, and
//! the sidebar's counts and the filters take the answers there are; they are projected once more when the last one is
//! in. Nothing is drawn while Enforce Compatibility Check is present and off.

use std::sync::Arc;

use craft::ui::contract::{PlainData, Tracked};
use glyphcraft_engine::Session;
use glyphcraft_engine::interp_cache::KnownCompat;
use glyphcraft_engine::prelude::*;

use super::ProjectCx;
use super::compatibility::CompatibilityModel;
use super::font_view::{FontViewModel, GlyphRow};
use crate::app::GlyphCraftApp;
use crate::shell::dock::PanelId;

/// How much checking one projection does, in compared nodes: about two milliseconds.
pub const WORK_PER_PASS: usize = 20_000;
/// Most cells in view one pass asks for.
pub const MAX_CELLS: usize = 4_096;

/// What a Font View cell shows of its glyph's compatibility.
#[derive(PlainData, Clone, Debug, Default, PartialEq, Eq)]
pub enum CellCompat {
    /// No corner: the layers interpolate, or the font shows no indicators.
    #[default]
    Fine,
    /// Not checked yet.
    Unchecked,
    /// The layers cannot interpolate, and why.
    Differs(Arc<str>),
}

/// Where the checks stand.
#[derive(Default)]
pub struct Scan {
    /// The cells in view without an answer, as the grid reported them.
    cells: Vec<String>,
    /// The whole font's answers were not all in after the last pass.
    waiting: bool,
    /// The last [`scan`] worked something out.
    moved: bool,
    /// The edited glyph waits for its answer.
    edited_waiting: bool,
}

impl Scan {
    /// The grid drew these cells without an answer.
    pub fn ask(&mut self, mut cells: Vec<String>) {
        cells.truncate(MAX_CELLS);
        self.cells = cells;
    }

    /// Answers are still missing: another pass is wanted.
    pub fn waiting(&self) -> bool {
        self.waiting || self.edited_waiting || self.moved
    }
}

/// Before the projections: checks part of the font for Font View, the sidebar and its filters, whichever show. When the
/// last answer of several passes is in, the models are projected again.
pub fn scan(app: &mut GlyphCraftApp) {
    let sidebar = app.view.panel_shows(PanelId::Sidebar);
    let cells = std::mem::take(&mut app.models.compat_scan.cells);
    let waited = app.models.compat_scan.waiting;
    let waiting = (sidebar || app.font_view_shows()) && app.session.check_some_compat(&cells, true, WORK_PER_PASS);
    let scan = &mut app.models.compat_scan;
    scan.moved = waited || !cells.is_empty();
    scan.waiting = waiting;
    if waited && !waiting {
        app.view_changed();
    }
}

fn states(session: &mut Session, rows: &[GlyphRow]) -> Vec<CellCompat> {
    if !session.compat_indicators() {
        return vec![CellCompat::Fine; rows.len()];
    }
    let names: Vec<&str> = rows.iter().map(|r| r.name.as_str()).collect();
    let state = |known: KnownCompat| match known {
        KnownCompat::Compatible => CellCompat::Fine,
        KnownCompat::Unchecked => CellCompat::Unchecked,
        KnownCompat::Differs(reason) => CellCompat::Differs(reason),
    };
    session.known_compat_states(&names).into_iter().map(state).collect()
}

/// Sets the rows' states from the answers there are.
pub fn mark(session: &mut Session, rows: &mut [GlyphRow]) {
    let states = states(session, rows);
    for (row, state) in rows.iter_mut().zip(states) {
        row.compat = state;
    }
}

/// After the projections: `projected` says that the models were projected on this pass, else only the answers may have
/// moved.
pub fn project(
    scan: &mut Scan,
    font_view: &mut Tracked<FontViewModel>,
    compatibility: &mut Tracked<CompatibilityModel>,
    projected: bool,
    cx: &mut ProjectCx<'_>,
) {
    if scan.moved && !projected && !font_view.rows.is_empty() {
        let states = states(cx.session, &font_view.rows);
        if font_view.rows.iter().zip(&states).any(|(row, state)| row.compat != *state) {
            font_view.edit(|m| {
                for (row, state) in m.rows.iter_mut().zip(states) {
                    row.compat = state;
                }
            });
        }
    }
    if !projected && !scan.edited_waiting && !scan.moved {
        return;
    }
    let mut line = String::new();
    scan.edited_waiting = false;
    if cx.view.tabs().font_view_shows() {
        // The one selected glyph's reason.
        if let [row] = font_view.selected.as_slice()
            && let Some(GlyphRow { name, compat: CellCompat::Differs(reason), .. }) = font_view.rows.get(*row)
        {
            line = told(name, reason);
        }
    } else if let Some(name) = super::glyph::shown_glyph(cx).filter(|_| cx.session.compat_indicators()) {
        scan.edited_waiting = cx.session.check_some_compat(std::slice::from_ref(&name), false, WORK_PER_PASS);
        if cx.session.known_compat(&name).is_some()
            && let Some(reason) = cx.session.compat_reason(&name)
        {
            line = told(&name, &reason);
        }
    }
    if compatibility.reason != line {
        compatibility.edit(|m| m.reason = line);
    }
}

/// The status line's text.
fn told(glyph: &str, reason: &str) -> String {
    format!("{glyph} cannot interpolate: {reason}")
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing, clippy::panic)]
mod tests {
    use glyphcraft_model::PerAxis;
    use std::sync::Arc;

    use craft::host::Host;
    use craft::ui::runtime::commands::CommandRef;
    use glyphcraft_engine::Session;
    use glyphcraft_engine::model::{Glyph, Layer, Path, Shape};
    use serde_json::{Value, json};

    use super::CellCompat;
    use crate::app::{APP, GlyphCraftApp, Msg, ViewMsg};

    /// Masters Light (30) and Bold (120) and an instance between them; `n` has a second path on Bold, `o` matches, and
    /// `extra` more glyphs like `o`.
    fn session(extra: usize) -> Session {
        let mut s = Session::with_document();
        let mut run = |id: &str, params: Value| {
            s.execute(id, &params).unwrap_or_else(|e| panic!("{id}: {e}"));
        };
        run("font.axes.add", json!({"name": "Weight", "tag": "wght", "value": 0}));
        run("font.master.add", json!({}));
        run("font.master.setAxisLocation", json!({"masters": [0], "location": [30]}));
        run("font.master.setAxisLocation", json!({"masters": [1], "location": [120]}));
        s.edit("glyphs", |font| {
            let masters: Vec<String> = font.masters.iter().map(|m| m.id.clone()).collect();
            font.instances = Arc::new(vec![glyphcraft_engine::model::Instance {
                name: "Medium".into(),
                location: PerAxis::as_read(vec![70.0]),
                ..Default::default()
            }]);
            let names = ["n".to_string(), "o".to_string()].into_iter().chain((0..extra).map(|i| format!("x{i}")));
            for name in names {
                let mut g = Glyph::new(name.clone());
                for (i, id) in masters.iter().enumerate() {
                    let mut l = Layer::new(id.as_str(), 500.0);
                    l.shapes.push(Shape::Path(Path::rect(50.0, 0.0, 250.0, 500.0)));
                    if name == "n" && i == 1 {
                        l.shapes.push(Shape::Path(Path::rect(300.0, 0.0, 400.0, 500.0)));
                    }
                    g.layers.push(l);
                }
                if font.glyphs.get(&name).is_some() {
                    let mut slot = font.glyph_mut(&name)?;
                    *slot = g;
                } else {
                    font.glyphs.push(g);
                }
            }
            Ok(())
        })
        .unwrap();
        s
    }

    fn app(extra: usize) -> GlyphCraftApp {
        GlyphCraftApp::with_edit_tab(session(extra), Arc::new(Host::builder(APP).build()))
    }

    fn shell(app: &mut GlyphCraftApp, id: &str, params: Value) {
        app.sent.push(Msg::Shell(CommandRef::with_params(id, params)));
        app.drain();
        assert!(app.status.is_empty(), "{id}: {}", app.status);
    }

    fn cell(app: &GlyphCraftApp, name: &str) -> CellCompat {
        let at = app.models.font_view.row_of(name).unwrap();
        app.models.font_view.rows[at].compat.clone()
    }

    /// Drains until no answer is missing.
    fn settle(app: &mut GlyphCraftApp) {
        for _ in 0..2_000 {
            app.drain();
            if !app.models.compat_scan.waiting() {
                return;
            }
        }
        panic!("the checks come to an end");
    }

    fn parameter_off(app: &mut GlyphCraftApp) {
        app.session
            .edit("indicators off", |font| {
                let off = glyphcraft_engine::model::plist::Value::Bool(false);
                Arc::make_mut(&mut font.info).params.set(glyphcraft_engine::interp::params::ENFORCE_COMPATIBILITY_CHECK, off);
                Ok(())
            })
            .unwrap();
        settle(app);
    }

    #[test]
    fn the_status_line_names_the_reason_of_the_edited_glyph_until_it_is_mended_or_hidden() {
        let mut app = app(0);
        shell(&mut app, "editView.setText", json!({"glyphs": ["o", "n"]}));
        shell(&mut app, "editView.setCursor", json!({"index": 0}));
        settle(&mut app);
        assert_eq!(app.models.compatibility.reason, "", "the edited glyph interpolates");
        shell(&mut app, "editView.setCursor", json!({"index": 1}));
        settle(&mut app);
        let masters = app.session.font().unwrap().masters.clone();
        let reason = app.models.compatibility.reason.clone();
        assert!(reason.starts_with(&format!("n cannot interpolate: {} and {}", masters[0].name, masters[1].name)), "the layers' names: {reason}");
        assert!(reason.ends_with("differ: 1 shape against 2"), "{reason}");

        app.session
            .edit("mend", |font| {
                font.glyph_mut("n")?.layers[1].shapes.pop();
                Ok(())
            })
            .unwrap();
        settle(&mut app);
        assert_eq!(app.models.compatibility.reason, "", "mended");
        app.session.execute("edit.undo", &json!({})).unwrap();
        settle(&mut app);
        assert_eq!(app.models.compatibility.reason, reason, "undo brings it back");
        parameter_off(&mut app);
        assert_eq!(app.models.compatibility.reason, "", "Enforce Compatibility Check off hides it");
    }

    #[test]
    fn font_view_marks_the_cells_and_names_the_selected_glyphs_reason() {
        let mut app = app(0);
        shell(&mut app, "fontView.show", json!({}));
        settle(&mut app);
        assert!(matches!(cell(&app, "n"), CellCompat::Differs(r) if r.contains("1 shape against 2")));
        assert_eq!(cell(&app, "o"), CellCompat::Fine);
        shell(&mut app, "fontView.setSelection", json!({"glyphs": ["n"]}));
        assert!(app.models.compatibility.reason.starts_with("n cannot interpolate: "), "{}", app.models.compatibility.reason);
        parameter_off(&mut app);
        assert_eq!(cell(&app, "n"), CellCompat::Fine);

        // Without an instance between the masters nothing needs them both.
        app.session.execute("edit.undo", &json!({})).unwrap();
        app.session
            .edit("no instances", |font| {
                font.instances = Arc::default();
                Ok(())
            })
            .unwrap();
        settle(&mut app);
        assert_eq!(cell(&app, "n"), CellCompat::Fine);
    }

    /// Opening a font of 3,000 glyphs checks a slice of them, the cells in view first; the others follow pass by pass
    /// and the filter's count is right at the end.
    #[test]
    fn a_large_font_answers_the_cells_in_view_first_and_the_rest_in_slices() {
        let mut app = app(3_000);
        shell(&mut app, "fontView.show", json!({}));
        let unchecked = |app: &GlyphCraftApp| app.models.font_view.rows.iter().filter(|r| r.compat == CellCompat::Unchecked).count();
        assert!(unchecked(&app) > 1_000, "one frame leaves most of the font unchecked");
        assert!(app.models.compat_scan.waiting());
        let in_view: Vec<String> = (2_950..2_990).map(|i| format!("x{i}")).collect();
        app.sent.push(Msg::View(ViewMsg::UncheckedCells(in_view.clone())));
        let revision = app.view_revision;
        app.drain();
        assert_eq!(app.view_revision, revision, "the cells in view do not project every model again");
        assert!(in_view.iter().all(|n| cell(&app, n) == CellCompat::Fine), "the cells in view are answered on the next pass");
        assert!(unchecked(&app) > 1_000);
        settle(&mut app);
        assert_eq!(unchecked(&app), 0);
        let filter = app.models.sidebar.rows.iter().find(|r| r.path.last().is_some_and(|p| p == "Incompatible masters"));
        if let Some(filter) = filter {
            let differ = app.models.font_view.rows.iter().filter(|r| matches!(r.compat, CellCompat::Differs(_))).count();
            assert!(differ > 0);
            assert_eq!(filter.count, differ, "the sidebar counts the answers once they are in");
        }

        app.session
            .edit("move", |font| {
                font.glyph_mut("x7")?.layers[0].width = 510.0;
                Ok(())
            })
            .unwrap();
        app.drain();
        assert_eq!(unchecked(&app), 0, "an edit of one glyph is checked on its own pass");
    }
}
