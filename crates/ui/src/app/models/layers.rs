//! The Layers panel's and the master switcher's view models.

use std::collections::HashMap;

use craft::ui::contract::{PlainData, Tracked};
use glyphcraft_engine::Session;
use glyphcraft_engine::cmd::layers_rows as engine;
use glyphcraft_engine::model::{Font, Master};

use super::ProjectCx;
use crate::app::ViewState;
use crate::shell::masters::{self, LayersView};

pub use glyphcraft_engine::cmd::layers_rows::{DEFAULT_ICON, ICON_GLYPH_PARAM, ICON_WIDTHS, MAX_CHOOSER_ROWS, ROW_CONTEXT};

/// The part of a special layer's label: `{…}` for an intermediate layer, `[…]` for an alternate one.
#[derive(PlainData, Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    Intermediate,
    Alternate,
}

impl Part {
    /// The name `layers.editSpecialLayerSettings` takes.
    pub fn name(self) -> &'static str {
        match self {
            Part::Intermediate => "intermediate",
            Part::Alternate => "alternate",
        }
    }
}

/// The layers of the panel's glyphs as the Layers panel lists them: the glyphs selected in Font View, those of the text
/// selection, else the shown glyph. With several glyphs the rows are the layers all of them have ([`shared`]).
#[derive(PlainData, Clone, Debug, Default, PartialEq)]
pub struct LayersModel {
    /// The glyphs the rows belong to and the panel's commands change; empty without an open document or glyph.
    pub glyphs: Vec<String>,
    /// Every row in the first glyph's palette order, filters ignored: `layers.reorder` counts hidden rows too.
    pub all: Vec<LayerRow>,
    /// The ids of the rows the filters keep, in order.
    pub shown: Vec<String>,
    /// The row the glyphs are shown in, when it is one row.
    pub active_layer: Option<String>,
    /// The active layer's master, else the current master.
    pub active_master: Option<String>,
    /// The selected rows; the active layer's row when nothing else is.
    pub selection: Vec<String>,
    pub current_master_only: bool,
    pub hide_backups: bool,
    /// The commands of a row's context menu, in order.
    pub row_menu: Vec<RowCommand>,
    /// The row whose context menu is open.
    pub menu_row: Option<String>,
}

impl LayersModel {
    pub fn row(&self, id: &str) -> Option<&LayerRow> {
        self.all.iter().find(|r| r.id == id)
    }
}

/// One layer of the first glyph and the layers it stands for in the others.
#[derive(PlainData, Clone, Debug, Default, PartialEq)]
pub struct LayerRow {
    /// The layer's id in the first glyph.
    pub id: String,
    /// The ids of the layers it stands for in the glyphs where the layer has another id, with the glyph's place in
    /// [`LayersModel::glyphs`], in that order.
    pub others: Vec<(usize, String)>,
    /// Its name; the master's name for a master layer.
    pub name: String,
    /// `master`, `backup`, or the kind `layers.list` reports.
    pub kind: String,
    pub master: String,
    pub visible: bool,
    /// `[…]`: an alternate layer's ranges.
    pub bracket: Option<String>,
    /// `{…}`: an intermediate layer's coordinates.
    pub brace: Option<String>,
    pub color: Option<ColorEntry>,
}

impl LayerRow {
    pub fn is_master(&self) -> bool {
        self.kind == "master"
    }

    pub fn is_backup(&self) -> bool {
        self.kind == "backup"
    }

    /// The layer's id in the glyph at `index`.
    pub fn layer_in(&self, index: usize) -> &str {
        self.others.binary_search_by_key(&index, |(at, _)| *at).ok().and_then(|at| self.others.get(at)).map_or(&self.id, |(_, id)| id)
    }

    /// The layers the row stands for in `glyphs` ([`LayersModel::glyphs`]): each id with the glyphs that have it, the
    /// row's own id first.
    pub fn layers<'g>(&self, glyphs: &'g [String]) -> Vec<(&str, Vec<&'g str>)> {
        let mut others = self.others.iter().peekable();
        let mut out: Vec<(&str, Vec<&'g str>)> = vec![(self.id.as_str(), Vec::new())];
        let mut at: HashMap<&str, usize> = HashMap::from([(self.id.as_str(), 0)]);
        for (index, glyph) in glyphs.iter().enumerate() {
            let id = others.next_if(|(other, _)| *other == index).map_or(self.id.as_str(), |(_, id)| id.as_str());
            let group = *at.entry(id).or_insert_with(|| {
                out.push((id, Vec::new()));
                out.len().saturating_sub(1)
            });
            if let Some((_, names)) = out.get_mut(group) {
                names.push(glyph);
            }
        }
        out.retain(|(_, names)| !names.is_empty());
        out
    }

    /// Whether the layer has the status `part` names.
    pub fn has(&self, part: Part) -> bool {
        match part {
            Part::Intermediate => self.brace.is_some(),
            Part::Alternate => self.bracket.is_some(),
        }
    }
}

/// What a colour layer's row shows after its name.
#[derive(PlainData, Clone, Debug, PartialEq)]
pub enum ColorEntry {
    /// A Color Palette layer: its entry (`None` for the text colour) and palette 0 of the palettes that apply to its
    /// master.
    Palette {
        label: String,
        current: Option<u16>,
        palette: Vec<[u8; 4]>,
    },
    Full {
        label: String,
    },
    IColor {
        label: String,
        size: u16,
    },
    Svg {
        label: String,
    },
}

/// A command of the row menu.
#[derive(PlainData, Clone, Debug, Default, PartialEq)]
pub struct RowCommand {
    pub id: String,
    pub label: String,
    /// Why the command cannot run now, whatever the row.
    pub refused: Option<String>,
}

/// The masters the master switcher shows.
#[derive(PlainData, Clone, Debug, Default, PartialEq)]
pub struct MastersModel {
    pub masters: Vec<MasterEntry>,
    /// The master glyphs are drawn in.
    pub current: Option<String>,
}

#[derive(PlainData, Clone, Debug, PartialEq)]
pub struct MasterEntry {
    pub id: String,
    pub name: String,
    pub icon: MasterIcon,
}

/// A master's icon (`font.master.setIcon`).
#[derive(PlainData, Clone, Debug, PartialEq, craft::ui::contract::MemoProps)]
pub enum MasterIcon {
    /// A built-in icon: a lowercase n at a weight row and a width column of the 5 by 5 grid.
    Builtin { weight: u8, width: u8 },
    /// A glyph of the font in the master, as polylines on a unit square with y pointing down.
    Outline(Vec<Vec<[f32; 2]>>),
}

pub fn project(model: &mut Tracked<LayersModel>, cx: &mut ProjectCx<'_>) {
    let value = layers(cx.session, cx.view).unwrap_or_default();
    super::set(model, value);
}

pub fn project_masters(model: &mut Tracked<MastersModel>, cx: &mut ProjectCx<'_>) {
    let value = cx.session.font().map(|font| masters(font, &cx.view.layers)).unwrap_or_default();
    super::set(model, value);
}

fn layers(session: &mut Session, view: &ViewState) -> Option<LayersModel> {
    let (glyphs, all) = panel_rows(session, view)?;
    let font = session.font().ok()?;
    let (active_layer, active_master) = active(font, view, &glyphs, &all);
    let shown: Vec<String> = filtered(&all, view, active_master.as_deref()).map(|r| r.id.clone()).collect();
    // The buttons and the row menu act on the selection, so a row the filters hide is not part of it.
    let mut selection: Vec<String> = view.layers.selection.iter().filter(|id| shown.contains(id)).cloned().collect();
    if selection.is_empty() {
        selection.extend(active_layer.clone().filter(|id| shown.contains(id)));
    }
    Some(LayersModel {
        glyphs,
        all,
        shown,
        active_layer,
        active_master,
        selection,
        current_master_only: view.layers.current_master_only,
        hide_backups: view.layers.hide_backups,
        row_menu: row_menu(session),
        menu_row: view.layers.menu_row.clone(),
    })
}

/// The panel's glyphs and their rows, filters ignored. `None` without a glyph.
pub fn panel_rows(session: &mut Session, view: &ViewState) -> Option<(Vec<String>, Vec<LayerRow>)> {
    let font = session.font().ok()?;
    let glyphs = masters::panel_glyphs(font, view);
    if glyphs.is_empty() {
        return None;
    }
    let all = engine::panel_rows(font, &glyphs).into_iter().map(LayerRow::from).collect();
    Some((glyphs, all))
}

/// The rows of the panel's glyphs the filters keep, and the active row.
pub fn shown_rows(session: &mut Session, view: &ViewState) -> Option<(Vec<LayerRow>, Option<String>)> {
    let (glyphs, all) = panel_rows(session, view)?;
    let (layer, master) = active(session.font().ok()?, view, &glyphs, &all);
    Some((filtered(&all, view, master.as_deref()).cloned().collect(), layer))
}

/// The row the panel's glyphs are shown in, when it is one, and its master, else the current master.
fn active(font: &Font, view: &ViewState, glyphs: &[String], all: &[LayerRow]) -> (Option<String>, Option<String>) {
    let current = masters::current_master(font, &view.layers).map(|m| m.id.clone());
    let chosen = crate::app::targets::chosen_glyphs(font, view);
    let shown: HashMap<String, String> = if chosen.is_empty() {
        let layer = masters::panel_layer(font, view).map(|l| l.id.clone());
        glyphs.first().zip(layer).map(|(glyph, id)| (glyph.clone(), id)).into_iter().collect()
    } else {
        chosen.iter().flat_map(|g| g.glyphs.iter().map(|name| (name.clone(), g.layer.clone()))).collect()
    };
    let rows: Vec<engine::LayerRow> = all.iter().cloned().map(Into::into).collect();
    let layer = engine::active_row(glyphs, &rows, &shown).map(|r| r.id.clone());
    let master = layer.as_ref().and_then(|id| all.iter().find(|r| r.id == *id)).map(|r| r.master.clone());
    (layer, master.or(current))
}

fn filtered<'r>(all: &'r [LayerRow], view: &ViewState, master: Option<&str>) -> impl Iterator<Item = &'r LayerRow> {
    let (current_only, no_backups) = (view.layers.current_master_only, view.layers.hide_backups);
    all.iter().filter(move |r| !current_only || Some(r.master.as_str()) == master).filter(move |r| !no_backups || !r.is_backup())
}

fn row_menu(session: &Session) -> Vec<RowCommand> {
    engine::row_menu(session).into_iter().map(|c| RowCommand { id: c.id, label: c.label, refused: c.refused }).collect()
}

fn masters(font: &Font, view: &LayersView) -> MastersModel {
    MastersModel {
        masters: font.masters.iter().map(|m| MasterEntry { id: m.id.clone(), name: m.name.clone(), icon: icon(font, m) }).collect(),
        current: masters::current_master(font, view).map(|m| m.id.clone()),
    }
}

pub fn icon(font: &Font, master: &Master) -> MasterIcon {
    engine::icon(font, master).into()
}

/// The built-in icon `name`.
pub fn builtin(name: &str) -> Option<MasterIcon> {
    engine::builtin(name).map(Into::into)
}

impl From<engine::MasterIcon> for MasterIcon {
    fn from(icon: engine::MasterIcon) -> Self {
        match icon {
            engine::MasterIcon::Builtin { weight, width } => MasterIcon::Builtin { weight, width },
            engine::MasterIcon::Outline(contours) => MasterIcon::Outline(contours),
        }
    }
}

impl From<engine::ColorEntry> for ColorEntry {
    fn from(entry: engine::ColorEntry) -> Self {
        match entry {
            engine::ColorEntry::Palette { label, current, palette } => ColorEntry::Palette { label, current, palette },
            engine::ColorEntry::Full { label } => ColorEntry::Full { label },
            engine::ColorEntry::IColor { label, size } => ColorEntry::IColor { label, size },
            engine::ColorEntry::Svg { label } => ColorEntry::Svg { label },
        }
    }
}

impl From<ColorEntry> for engine::ColorEntry {
    fn from(entry: ColorEntry) -> Self {
        match entry {
            ColorEntry::Palette { label, current, palette } => engine::ColorEntry::Palette { label, current, palette },
            ColorEntry::Full { label } => engine::ColorEntry::Full { label },
            ColorEntry::IColor { label, size } => engine::ColorEntry::IColor { label, size },
            ColorEntry::Svg { label } => engine::ColorEntry::Svg { label },
        }
    }
}

impl From<engine::LayerRow> for LayerRow {
    fn from(r: engine::LayerRow) -> Self {
        LayerRow {
            id: r.id,
            others: r.others,
            name: r.name,
            kind: r.kind,
            master: r.master,
            visible: r.visible,
            bracket: r.bracket,
            brace: r.brace,
            color: r.color.map(Into::into),
        }
    }
}

impl From<LayerRow> for engine::LayerRow {
    fn from(r: LayerRow) -> Self {
        engine::LayerRow {
            id: r.id,
            others: r.others,
            name: r.name,
            kind: r.kind,
            master: r.master,
            visible: r.visible,
            bracket: r.bracket,
            brace: r.brace,
            color: r.color.map(Into::into),
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::indexing_slicing)]
mod tests {
    use std::sync::Arc;

    use craft::host::Host;
    use glyphcraft_engine::Session;
    use serde_json::json;

    use super::{MasterIcon, icon};
    use crate::app::{APP, GlyphCraftApp, Msg};

    /// A master without an icon of its own shows the glyph its Master Icon Glyph Name names, in the switcher's model
    /// too; its own icon wins, and a name that is no glyph leaves the Regular icon.
    #[test]
    fn master_icon_glyph_name_draws_the_glyph_for_a_master_without_an_icon() {
        let mut app = GlyphCraftApp::with_edit_tab(Session::with_document(), Arc::new(Host::builder(APP).build()));
        let mut run = |id: &str, params: serde_json::Value| app.run_now(Msg::run(id, params), false).unwrap();
        run("font.master.add", json!({"name": "Bold"}));
        run("path.addRectangle", json!({"glyph": "A", "x": 0, "y": 0, "width": 300, "height": 600}));
        let regular = icon(app.session.font().unwrap(), &app.session.font().unwrap().masters[0]);
        let first = app.session.font().unwrap().masters[0].id.clone();
        let add = json!({"scope": "master", "targets": first, "name": "Master Icon Glyph Name", "value": "A"});
        app.run_now(Msg::run("font.customParameters.add", add), false).unwrap();
        let font = app.session.font().unwrap();
        assert!(matches!(icon(font, &font.masters[0]), MasterIcon::Outline(ref c) if !c.is_empty()), "the glyph A, drawn");
        assert_eq!(icon(font, &font.masters[1]), regular, "the other master keeps the Regular icon");
        assert!(matches!(app.models.masters.masters[0].icon, MasterIcon::Outline(_)), "the master switcher shows it");

        app.run_now(Msg::run("font.master.setIcon", json!({"masters": [0], "icon": "Bold"})), false).unwrap();
        let font = app.session.font().unwrap();
        assert!(matches!(icon(font, &font.masters[0]), MasterIcon::Builtin { .. }), "the master's own icon wins");

        let unknown = json!({"scope": "master", "targets": 1, "name": "Master Icon Glyph Name", "value": "nosuchglyph"});
        app.run_now(Msg::run("font.customParameters.add", unknown), false).unwrap();
        let font = app.session.font().unwrap();
        assert_eq!(icon(font, &font.masters[1]), regular, "a name that is no glyph leaves the Regular icon");
    }
}
