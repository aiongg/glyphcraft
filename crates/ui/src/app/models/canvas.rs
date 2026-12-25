//! The canvas's view model: the edited glyph in font units, resolved once per engine revision.
//!
//! Composites, component outlines and states, the metric lines the glyph's scope leaves, the background and the
//! crossings of Extra Nodes take boolean operations and font lookups, so the projection does them; the paint layers
//! only map the result through the camera.

use craft::ui::contract::{PlainData, Tracked};
pub use glyphcraft_engine::cmd::layer_display::{Placeholder, State, extra_nodes, out_of_scope, state, vertical_span};
use glyphcraft_engine::cmd::layer_display::{display, resolved};
use glyphcraft_engine::cmd::stroke::shown_outline;
use glyphcraft_engine::model::glyphdata::{Category, GlyphData, is_blank};
use glyphcraft_engine::model::{Font, Glyph, Layer, LayerSide, Master};
use glyphcraft_geom::BezPath;

use super::ProjectCx;
use crate::shell::masters;

/// What the canvas draws; `glyph` is `None` without an open font or glyph.
#[derive(PlainData, Clone, Debug, Default, PartialEq)]
pub struct CanvasModel {
    pub glyph: Option<EditedGlyph>,
    /// The edited glyph in colour (`canvas::color`).
    pub color: Option<crate::canvas::color::ColorPicture>,
    /// The interpolation paths, while the Higher-Order Interpolation tool is the current one (`canvas::hoi`).
    #[plain_data(assume = "owned points, strings and numbers, no interior mutability")]
    pub hoi: Option<glyphcraft_tools::hoi::HoiMarks>,
    /// The edited glyph interpolated at the location the previews show, under `view.showOutlineAtLocation`.
    #[plain_data(assume = "a kurbo path: owned points")]
    pub at_location: Option<BezPath>,
}

/// The edited glyph in its active layer, in font units.
#[derive(PlainData, Clone, Debug, PartialEq)]
pub struct EditedGlyph {
    pub name: String,
    pub master: String,
    pub width: f64,
    /// The master's descender and ascender: the document's bottom and top.
    pub descender: f64,
    pub ascender: f64,
    /// The horizontal metric lines the glyph shows: name and height.
    pub lines: Vec<(String, f64)>,
    /// Alignment zones as (bottom, top).
    pub zones: Vec<(f64, f64)>,
    /// The edited side of the layer, as a layer: the background's shapes while the background is edited.
    #[plain_data(assume = "a model value: owned data, no interior mutability")]
    pub layer: Layer,
    /// The composite outline (strokes expanded, masks applied); the plain outline while the background is edited.
    #[plain_data(assume = "a kurbo path: owned points")]
    pub outline: BezPath,
    /// The outline as Fill Preview fills it, when it has open corners that an export erases.
    #[plain_data(assume = "a kurbo path: owned points")]
    pub fill: Option<BezPath>,
    /// The paths as drawn, when strokes or masks make the composite differ from them.
    #[plain_data(assume = "a kurbo path: owned points")]
    pub source: Option<BezPath>,
    pub components: Vec<ComponentMark>,
    /// The other side of the layer: its outline, and its shapes for Show Nodes › In Background.
    #[plain_data(assume = "a model value and a kurbo path: owned data")]
    pub background: Option<(BezPath, Layer)>,
    /// The outlines of the glyph's other layers whose eye is on.
    #[plain_data(assume = "kurbo paths: owned points")]
    pub other_layers: Vec<BezPath>,
    /// Where paths of the edited side cross: Extra Nodes.
    pub extra_nodes: Vec<[f64; 2]>,
    /// The highlight bands of the corner and cap components: the parts of their host paths that fitting them put in.
    pub attachments: Vec<super::components::AttachmentBand>,
    /// The colour (RGBA from 0 to 1) of the status the glyph is in: its stored status, else the font's default.
    pub status: Option<[f64; 4]>,
}

/// One component of the edited side.
#[derive(PlainData, Clone, Debug, PartialEq)]
pub struct ComponentMark {
    /// Its index among the edited side's shapes.
    pub shape: usize,
    pub base: String,
    #[plain_data(assume = "a plain engine enum")]
    pub state: State,
    /// Its outline in the edited glyph's units; empty for a placeholder.
    #[plain_data(assume = "a kurbo path: owned points")]
    pub outline: BezPath,
    /// A placeholder's box corners in the edited glyph's units: bottom left, bottom right, top right, top left.
    pub placeholder: Option<[[f64; 2]; 4]>,
    /// What stands in the box of a base glyph that has a character and is not drawn yet.
    pub sign: Option<PartSign>,
}

/// The character of a part that is not drawn yet.
#[derive(PlainData, Clone, Debug, PartialEq)]
pub struct PartSign {
    pub character: char,
    /// It stands on another letter.
    pub mark: bool,
    /// The em, in font units.
    pub em: f64,
}

/// The sign of the empty glyph `base`; `None` for one without a character that shows.
pub(crate) fn part_sign(font: &Font, data: Option<&GlyphData>, base: &str) -> Option<PartSign> {
    let codes = &font.glyph(base)?.unicodes;
    let code = codes.first().copied().filter(|code| !is_blank(*code))?;
    let category = data.and_then(|data| data.lookup(base, codes).category).map(|c| c.value);
    Some(PartSign { character: char::from_u32(code)?, mark: category == Some(Category::Mark), em: f64::from(font.units_per_em) })
}

pub fn project(model: &mut Tracked<CanvasModel>, files: &mut crate::canvas::color::ColorFiles, cx: &mut ProjectCx<'_>) {
    let glyph = cx.session.font().ok().and_then(|font| crate::canvas::tools::edited_glyph(font, cx.view)).map(str::to_string);
    let side = if cx.view.edits_background() { LayerSide::Background } else { LayerSide::Foreground };
    let data = cx.session.glyph_data().ok();
    let edited = cx.session.font().ok().and_then(|font| Some((font, font.glyph(glyph.as_deref()?)?))).and_then(|(font, glyph)| {
        let layer = masters::shown_layer(font, cx.view.tab(), glyph)?;
        let master = masters::layer_master(font, cx.view.tab(), layer)?;
        edited_glyph(font, data.as_deref(), glyph, layer, master, side)
    });
    let hoi = cx.session.font().ok().and_then(|font| super::hoi::marks(font, cx.view));
    let at_location = model.at_location.clone();
    super::set(model, CanvasModel { glyph: edited, color: crate::canvas::color::project(cx, files), hoi, at_location });
    project_location(model, cx);
}

/// Brings the outline at the previews' location up to date.
pub fn project_location(model: &mut Tracked<CanvasModel>, cx: &mut ProjectCx<'_>) {
    let shows = cx.view.display.outline_at_location && !cx.view.tabs().font_view_shows();
    let outline = if shows { location_outline(cx) } else { None };
    if model.at_location != outline {
        model.edit(|m| m.at_location = outline);
    }
}

fn location_outline(cx: &mut ProjectCx<'_>) -> Option<BezPath> {
    use glyphcraft_engine::interp_cache::SessionInterpExt as _;
    let designspace = cx.session.designspace().ok()?;
    let name = super::glyph::shown_glyph(cx)?;
    let font = cx.session.font().ok()?;
    let location = crate::shell::axis_sweep::previewed_location(font, &designspace, cx.view);
    let there = cx.session.location_view(&location, std::slice::from_ref(&name)).ok()?;
    let master = there.masters.first()?.id.clone();
    shown_outline(&there, there.glyph(&name)?, &master).ok()
}

/// The canvas's picture of `glyph`'s layer `full`, editing its `side`, with the metric lines and zones of `master`.
pub fn edited_glyph(font: &Font, data: Option<&GlyphData>, glyph: &Glyph, full: &Layer, master: &Master, side: LayerSide) -> Option<EditedGlyph> {
    let (layer, d) = display(font, data, glyph, full, master, side);
    let components = d
        .components
        .into_iter()
        .map(|c| {
            let sign = (c.state == State::Placeholder(Placeholder::Empty)).then(|| part_sign(font, data, &c.base)).flatten();
            ComponentMark { shape: c.shape, base: c.base, state: c.state, outline: c.outline, placeholder: c.placeholder, sign }
        })
        .collect();
    let background = layer.info.background.as_ref().map(|bg| {
        let shown = Layer { shapes: bg.shapes.clone(), ..Layer::new(layer.master.clone(), layer.width) };
        (resolved(font, &bg.shapes, &layer.master), shown)
    });
    let other_layers = glyph.layers.iter().filter(|l| l.id != full.id && l.info.visible).map(|l| resolved(font, &l.shapes, &l.master)).collect();
    Some(EditedGlyph {
        name: glyph.name.clone(),
        master: master.id.clone(),
        width: layer.width,
        descender: d.descender,
        ascender: d.ascender,
        lines: d.lines,
        zones: d.zones,
        extra_nodes: d.extra_nodes,
        attachments: super::components::attachment_bands(font, &layer),
        status: glyphcraft_engine::cmd::status::effective_status(font, &glyph.name).map(|def| def.color),
        layer,
        outline: d.outline,
        fill: d.fill,
        source: d.source,
        components,
        background,
        other_layers,
    })
}
