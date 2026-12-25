//! Make: a shared part from what is drawn and selected in Edit. One command whose name follows the selection: a corner shape or
//! a stroke end from nodes, a component from whole paths. The menu bar, the right click, Properties and Search all show it, with
//! how many equal drawings of the glyph become the part in the same step; [`doors`](super::doors) stands beside it with what one
//! does next.
//!
//! What the selection is for is read at once ([`drawn_as`]). The count, and whether the glyph would keep its look, take trying the
//! part on every master, which goes on beside the window ([`tend`]); until the answer is there the name stands without a count.

use craft::ui::runtime::commands::CommandRef;
use craft::ui::runtime::env::WordSet as _;
use glyphcraft_engine::cmd::make_shape::{Drawing, drawn_as};
use glyphcraft_engine::model::{Glyph, Layer, LayerSide, Shape};
use glyphcraft_tools::{Selection, side_view};
use serde_json::{Value, json};

use super::commands::edit_side;
use super::doors::SELECT_FIRST as SELECT;
use super::kit::panel::MenuRow;
use super::release::work::Checked;
use crate::app::notices::counted;
use crate::app::targets::no_drawing;
use crate::app::tongue::Tongue;
use crate::app::{GlyphCraftApp, Msg, plain_text};
use crate::canvas::text::text_mode;
use crate::canvas::tools::{edited_glyph, side};
use crate::shell::commands::{Module, UiCommand};
use crate::shell::masters::shown_layer;

#[cfg(test)]
mod tests;

pub const MAKE: &str = "places.makeShape";
/// The command it stands for where whole paths are selected. That one asks for a name first; it keeps its place among the
/// commands for one master.
pub const COMPONENT: &str = "glyph.componentFromSelection";

pub const MODULE: Module = Module { commands: COMMANDS, run };

const COMMANDS: &[UiCommand] = &[UiCommand {
    id: MAKE,
    label: "Make Shape",
    menu: &["Glyph"],
    shortcut: None,
    params: "{} makes a shared part of the drawing selected in Edit and selects it there: a corner shape of nodes at a corner, a stroke end of nodes across the end of a stroke, a component of whole paths; equal drawings of the glyph become the same part, in every master that matches, and the glyph looks as before. glyph.shapeFromSelection says beforehand what it gives; the three commands it names take the drawing as parameters. Refused with the reason where nothing can be made, and while the window with panels shows",
}];

const BACKGROUND: &str = "this works on the foreground: leave the background first";
const LONE: &str = "a component is a shared part already";

craft::ui::words! {
    pub struct MakeWords {
        corner: "glyphcraftMake.corner" = "Make Corner Shape";
        cap: "glyphcraftMake.cap" = "Make Stroke End";
        component: "glyphcraftMake.component" = "Make Component";
        /// With the selected one counted.
        corners: count "glyphcraftMake.corners" = "Make Corner Shape for {n} Corner" | "Make Corner Shape for {n} Corners";
        caps: count "glyphcraftMake.caps" = "Make Stroke End for {n} End" | "Make Stroke End for {n} Ends";
        components: count "glyphcraftMake.components" = "Make Component for {n} Drawing" | "Make Component for {n} Drawings";
    }
}

/// A drawing somebody could make a part of, in the font as it is.
#[derive(Clone, Debug, PartialEq)]
struct Question {
    font: (u64, u64),
    drawing: Drawing,
    params: Value,
}

/// How many equal drawings become the part as well, or why it can't be made.
type Answer = Result<usize, String>;

/// What is known of the drawing that is selected.
#[derive(Default)]
pub struct Makes {
    asked: Checked<Question, Answer>,
    /// How many answers came: what shows one is drawn anew when this moves.
    pub came: u64,
}

impl Makes {
    fn answer(&self, question: &Question) -> Option<&Answer> {
        self.asked.known().filter(|(of, _)| *of == question).map(|(_, answer)| answer)
    }
}

/// What is selected in the drawing `layer` of `glyph`, or why it makes no part.
fn drawn(app: &GlyphCraftApp, glyph: &Glyph, layer: &Layer, selection: &Selection) -> Result<Question, String> {
    let font = app.session.active().map(|doc| (doc.id, doc.revision)).ok_or("open a font first")?;
    if selection.points.is_empty() && selection.shapes.is_empty() {
        return Err(SELECT.into());
    }
    let drawing = drawn_as(layer, &selection.points, &selection.shapes)?;
    let mut params = json!({ "glyph": glyph.name, "layer": layer.id });
    match &drawing {
        Drawing::Component(shapes) => {
            if let (Some(only), true) = (shapes.first(), shapes.len() < 2)
                && matches!(layer.shapes.get(*only), Some(Shape::Component(_)))
            {
                return Err(LONE.into());
            }
            super::put(&mut params, "shapes", json!(shapes));
        }
        Drawing::Corner | Drawing::Cap => super::put(&mut params, "points", json!(selection.points)),
    }
    if glyph.info.locked {
        return Err("the glyph is locked: unlock it first".into());
    }
    Ok(Question { font, drawing, params })
}

/// The drawing that is selected on the canvas, or why it makes no part.
fn selected(app: &GlyphCraftApp) -> Result<Question, String> {
    let font = app.session.font().map_err(|_| "open a font first")?;
    if app.font_view_shows() || text_mode(&app.view) {
        return Err(SELECT.into());
    }
    if let Some(weight) = app.between() {
        return Err(no_drawing(&weight));
    }
    let glyph = edited_glyph(font, &app.view).and_then(|name| font.glyph(name)).ok_or(SELECT)?;
    let layer = shown_layer(font, app.view.tab(), glyph).ok_or(SELECT)?;
    let side = side(&app.view);
    let question = drawn(app, glyph, &side_view(layer, side), &app.view.selected().selection)?;
    if side == LayerSide::Background { Err(BACKGROUND.into()) } else { Ok(question) }
}

/// Whether something is selected that the row is about: more than one node, or a path. Nothing is said of a single node, or
/// of a part that is made already.
fn concerns(layer: &Layer, selection: &Selection) -> bool {
    match drawn_as(layer, &selection.points, &selection.shapes) {
        Ok(Drawing::Component(shapes)) => shapes.len() > 1 || shapes.iter().any(|i| matches!(layer.shapes.get(*i), Some(Shape::Path(_)))),
        Ok(_) => true,
        Err(_) => {
            let on_curve = |(shape, node): &&(usize, usize)| layer.path(*shape).and_then(|p| p.nodes.get(*node)).is_some_and(|n| n.on_curve());
            selection.points.iter().filter(on_curve).count() > 1
        }
    }
}

/// Whether the right click on `layer`, the drawing as it shows, has the row.
pub fn has_row(layer: &Layer, selection: &Selection) -> bool {
    concerns(layer, selection)
}

/// Whether whole paths are selected.
pub fn is_component(app: &GlyphCraftApp) -> bool {
    selected(app).is_ok_and(|question| matches!(question.drawing, Drawing::Component(_)))
}

/// Has what is selected tried, and takes the answer that came. Call it once in every pass, before the menus are made.
pub fn tend(app: &mut GlyphCraftApp, ctx: &egui::Context) {
    // While something is dragged the drawing is another one in every pass.
    let still = !app.tools.toolbox.busy() && app.session.interaction().is_none() && !ctx.input(|i| i.pointer.any_down());
    if !still || !app.places.as_ref().is_some_and(|places| edit_side(places).is_some()) {
        return;
    }
    let mut makes = std::mem::take(&mut app.makes);
    let before = makes.came;
    match selected(app) {
        Ok(question) => {
            let known = makes.asked.fresh(&question);
            let params = question.params.clone();
            makes.asked.keep_in(app, ctx, &question, "make a shape", move |session, desk| {
                let reply = desk.run(session, "glyph.shapeFromSelection", &params)?;
                let linked = reply.get("linked").and_then(Value::as_u64).unwrap_or_default();
                Ok(usize::try_from(linked).unwrap_or_default())
            });
            if !known && makes.asked.fresh(&question) {
                makes.came = makes.came.wrapping_add(1);
            }
        }
        Err(_) => makes.asked.halt(|_| true),
    }
    let came = makes.came != before;
    app.makes = makes;
    if came {
        crate::app::context_menu::renew(app);
    }
}

/// Why it can't be chosen now: the tooltip of its grey row.
pub fn lacks(app: &GlyphCraftApp) -> Option<String> {
    let Some(places) = &app.places else { return Some("only the new window design has this".into()) };
    if app.session.font().is_err() {
        return Some("open a font first".into());
    }
    if edit_side(places).is_none() {
        return Some(SELECT.into());
    }
    selected(app).map_or_else(Some, |question| refused(app, &question))
}

fn refused(app: &GlyphCraftApp, question: &Question) -> Option<String> {
    let why = app.makes.answer(question)?.as_ref().err()?;
    Some(plain_text::without_command(why).into_owned())
}

/// The name of the row for `question`, in the language of `t`.
fn name(app: &GlyphCraftApp, question: &Question, t: &Tongue) -> String {
    let words = t.words::<MakeWords>();
    let linked = app.makes.answer(question).and_then(|answer| answer.as_ref().ok()).copied().unwrap_or_default();
    let (one, more) = match question.drawing {
        Drawing::Corner => (&words.corner, &words.corners),
        Drawing::Cap => (&words.cap, &words.caps),
        Drawing::Component(_) => (&words.component, &words.components),
    };
    if linked == 0 { one.as_str().to_string() } else { counted(t, more, linked.saturating_add(1)) }
}

/// The name of the row for what is selected, in English; `None` while that makes no part.
pub fn label(app: &GlyphCraftApp) -> Option<String> {
    selected(app).ok().map(|question| name(app, &question, &Tongue::default()))
}

/// `label`, a name that [`label`] gave, in the language of `t`.
pub fn label_drawn(t: &Tongue, label: &str) -> String {
    let words = (t.words::<MakeWords>(), MakeWords::english());
    let plain = [(&words.0.corner, &words.1.corner), (&words.0.cap, &words.1.cap), (&words.0.component, &words.1.component)];
    if let Some((shown, _)) = plain.into_iter().find(|(_, english)| english.as_str() == label) {
        return shown.as_str().to_string();
    }
    let count: Option<usize> = label.split(' ').find_map(|word| word.parse().ok());
    let several = [(&words.0.corners, &words.1.corners), (&words.0.caps, &words.1.caps), (&words.0.components, &words.1.components)];
    let found = count.and_then(|n| Some((several.into_iter().find(|(_, english)| counted(&Tongue::default(), english, n) == label)?.0, n)));
    found.map_or_else(|| t.command(MAKE, label).into_owned(), |(shown, n)| counted(t, shown, n))
}

/// The row in the menu of a panel, as it stood when the panel was drawn.
#[derive(Clone)]
pub struct Row(Result<Question, String>, Option<String>);

impl Row {
    /// The row for what is selected in the foreground of `layer`; `None` where that is nothing to make a part of.
    pub fn held(app: &GlyphCraftApp, glyph: &str, layer: &Layer, selection: &Selection) -> Option<Row> {
        if !concerns(layer, selection) {
            return None;
        }
        let glyph = app.session.font().ok()?.glyph(glyph)?;
        let question = drawn(app, glyph, layer, selection);
        let why = question.as_ref().map_or_else(|why| Some(why.clone()), |question| refused(app, question));
        Some(Row(question, why))
    }

    pub fn show(&self, app: &GlyphCraftApp, t: &Tongue) -> MenuRow {
        let words = self.0.as_ref().map_or_else(|_| t.command(MAKE, "Make Shape").into_owned(), |question| name(app, question, t));
        MenuRow::new(MAKE, words).off_for(self.1.as_deref().map(|why| plain_text::refusal(t, why, None)))
    }

    /// The command that makes the part.
    pub fn command(&self) -> Option<CommandRef> {
        self.0.as_ref().ok().map(command)
    }
}

fn command(question: &Question) -> CommandRef {
    CommandRef::with_params(question.drawing.command(), question.params.clone())
}

fn run(app: &mut GlyphCraftApp, _: &CommandRef) -> Result<(), String> {
    if let Some(why) = lacks(app) {
        return Err(why);
    }
    let made = command(&selected(app)?);
    app.sent.push(Msg::Run(made));
    Ok(())
}
