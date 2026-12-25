//! Attributes: stroke, fill, gradient, shadows and pattern image of the selected paths of a full-colour layer, each control running an
//! `attributes.*` command on those paths (rows `inspector.attributes`, `inspector.attributes.gradientBar`).
//!
//! | Control | Command |
//! |---|---|
//! | Add: Gradient, Shadow, Inner Shadow, Pattern Image | `attributes.addAttribute` |
//! | Stroke width; emptied, no stroke width | `attributes.setStrokeWidth` |
//! | Stroke alignment: centre, inside, outside | `attributes.setStrokeAlignment` |
//! | Stroke colour | `attributes.setStrokeColor` |
//! | Remove Stroke | `attributes.removeStroke` |
//! | Fill colour (hidden while a gradient is present) | `attributes.setFillColor` |
//! | Remove Fill | `attributes.removeFill` |
//! | Gradient type: linear, radial, conic | `attributes.setGradientType` |
//! | Remove Gradient | `attributes.removeGradient` |
//! | a radial gradient's radii (percent of the path's width), rotation and Keep Circular; a conic one's start and sweep | `attributes.setGradientGeometry` |
//! | Remove Shadow, Remove Inner Shadow, Remove Pattern Image | `attributes.removeAttribute` |
//! | the gradient bar: a stop added, removed, dragged or recoloured | `attributes.addGradientStop`, `removeGradientStop`, `setGradientStopColor` |
//! | Add Stop: a stop in the middle of the widest gap | `attributes.addGradientStop` |
//! | a stop's offset or colour | `attributes.setGradientStopColor` with `offset` or `color` |
//! | a stop's Remove (never below two stops) | `attributes.removeGradientStop` |
//!
//! A colour shows as a well beside its `#RRGGBBAA` text; a click on the well opens a colour picker with an opacity
//! row. A fully transparent colour is a removed fill or stroke. A colour field commits on Enter or leaving it, and the
//! picker and the gradient bar commit when a gesture ends, so one edit is one undo step. With several paths, a control shows
//! a value only when every path has it. Without a path to edit the panel says what to do to get one.

use craft::behavior::Mixed;
use craft::color_ui::ui::gradient::{ColorStop, GradientEditor, GradientStops, StopRows, StopRules};
use craft::color_ui::ui::{ColorPopover, PickedColor};
use craft::theme::Srgba;
use craft::ui::buttons::Button;
use craft::ui::choice::{Checkbox, Segmented};
use craft::ui::contract::{Bind, Entry, Props as _, Show as _, ShowContainer as _, Tracked, Trigger};
use craft::ui::display::{Shade, Text};
use craft::ui::layout_components::Row;
use craft::ui::menu::Menu;
use craft::ui::runtime::env::{Env, Label};
use craft::ui::text::TextField;
use egui::Ui;
use serde_json::{Value, json};

use super::widgets::{self, NumberEdit};
use crate::app::Msg;
use crate::app::models::color::{AttributesModel, GradientShape, Missing, Rgba8, ShadowLine, hex, parse_hex};
use crate::app::models::palette::Targets;

/// Longest colour text a colour field takes.
const MAX_COLOR_TEXT: usize = 16;

craft::ui::words! {
    /// The words of the Attributes panel.
    pub struct AttributesWords {
        add: "glyphcraftAttributes.add" = "Add";
        gradient: "glyphcraftAttributes.gradient" = "Gradient";
        shadow: "glyphcraftAttributes.shadow" = "Shadow";
        inner_shadow: "glyphcraftAttributes.innerShadow" = "Inner Shadow";
        pattern_image: "glyphcraftAttributes.patternImage" = "Pattern Image";
        stroke_width: "glyphcraftAttributes.strokeWidth" = "Stroke Width";
        alignment: "glyphcraftAttributes.alignment" = "Stroke Alignment";
        centre: "glyphcraftAttributes.centre" = "Center";
        inside: "glyphcraftAttributes.inside" = "Inside";
        outside: "glyphcraftAttributes.outside" = "Outside";
        stroke_color: "glyphcraftAttributes.strokeColor" = "Stroke Color";
        remove_stroke: "glyphcraftAttributes.removeStroke" = "Remove Stroke";
        fill_color: "glyphcraftAttributes.fillColor" = "Fill Color";
        remove_fill: "glyphcraftAttributes.removeFill" = "Remove Fill";
        gradient_type: "glyphcraftAttributes.gradientType" = "Gradient Type";
        linear: "glyphcraftAttributes.linear" = "Linear";
        radial: "glyphcraftAttributes.radial" = "Radial";
        conic: "glyphcraftAttributes.conic" = "Conic";
        start_radius: "glyphcraftAttributes.startRadius" = "Start Radius (% of width)";
        end_radius: "glyphcraftAttributes.endRadius" = "End Radius (% of width)";
        rotation: "glyphcraftAttributes.rotation" = "Rotation (°)";
        circle: "glyphcraftAttributes.circle" = "Keep Circular";
        start_angle: "glyphcraftAttributes.startAngle" = "Start Angle (°)";
        sweep: "glyphcraftAttributes.sweep" = "Sweep (°)";
        remove_gradient: "glyphcraftAttributes.removeGradient" = "Remove Gradient";
        gradient_bar: "glyphcraftAttributes.gradientBar" = "Gradient Stops";
        add_stop: "glyphcraftAttributes.addStop" = "Add Stop";
        stop_offset: "glyphcraftAttributes.stopOffset" = "Offset";
        stop_color: "glyphcraftAttributes.stopColor" = "Stop Color";
        remove_stop: "glyphcraftAttributes.removeStop" = "Remove Stop";
        shadow_line: template "glyphcraftAttributes.shadowLine" = "Shadow: blur {blur}, offset {x}, {y}";
        inner_shadow_line: template "glyphcraftAttributes.innerShadowLine" = "Inner Shadow: blur {blur}, offset {x}, {y}";
        remove_shadow: "glyphcraftAttributes.removeShadow" = "Remove Shadow";
        remove_inner_shadow: "glyphcraftAttributes.removeInnerShadow" = "Remove Inner Shadow";
        pattern_line: template "glyphcraftAttributes.patternLine" = "Pattern Image: {file}";
        remove_pattern: "glyphcraftAttributes.removePattern" = "Remove Pattern Image";
        /// Shown while no glyph is edited.
        no_glyph: "glyphcraftAttributes.noGlyph" = "Open a glyph and select a path on a layer of the kind Color";
        /// Shown on a layer without colours of its own.
        no_color_layer: "glyphcraftAttributes.noColorLayer" = "The paths of this layer have no colors of their own. In the Layers panel, click New Backup Layer, select the new layer and choose Color Layer › Color. Then select a path.";
        /// Shown on a full-colour layer without a selected path.
        no_path: "glyphcraftAttributes.noPath" = "Select a path to set its fill, stroke or gradient";
    }
}

craft::ui::words! {
    /// The words of a colour field.
    pub struct ColorFieldWords {
        /// The name of the swatch beside the field.
        swatch: template "glyphcraftColorField.swatch" = "{label} swatch";
    }
}

pub struct Props<'a> {
    pub model: &'a Tracked<AttributesModel>,
    pub sent: &'a mut Vec<Msg>,
}

/// The part a pane shows that has fill, stroke and stops of its own: the shape of a gradient, shadows and the pattern.
pub fn rest(ui: &mut Ui, props: Props<'_>) {
    let words = Env::of(ui).words::<AttributesWords>();
    let Props { model, sent } = props;
    let m: &AttributesModel = model;
    let Some(targets) = &m.targets else { return };
    if let Some(shape) = m.gradient_shape.filter(|_| m.any_gradient)
        && let Some(params) = geometry(ui, &words, shape)
    {
        sent.push(Msg::run("attributes.setGradientGeometry", targets.with(params)));
    }
    effects(ui, &words, m, targets, sent);
    add(ui, &words, targets, addable(&words).get(1..).unwrap_or_default(), sent);
}

pub fn show(ui: &mut Ui, mut props: Props<'_>) {
    super::widgets::scrolling(ui, |ui| view(&mut props, ui));
}

/// `c` as craft's colour.
pub fn srgba([r, g, b, a]: Rgba8) -> Srgba {
    Srgba::new(f32::from(r) / 255.0, f32::from(g) / 255.0, f32::from(b) / 255.0, f32::from(a) / 255.0)
}

/// A colour well of `color` beside its `#RRGGBBAA` text (`None`: mixed, an empty field). A click on the well opens a
/// colour picker with an opacity row. Returns the colour, once, when the picker ends an edit or the field commits a
/// readable colour other than `color`.
pub fn color_field(ui: &mut Ui, label: &Label, color: Option<Rgba8>, salt: impl std::hash::Hash + std::fmt::Debug) -> Option<Rgba8> {
    color_cell(ui, label, color, salt).0
}

/// [`color_field`], with the response of its row.
pub fn color_cell(ui: &mut Ui, label: &Label, color: Option<Rgba8>, salt: impl std::hash::Hash + std::fmt::Debug) -> (Option<Rgba8>, egui::Response) {
    let shown = color.map(hex).unwrap_or_default();
    let mut picked = None;
    let row = Row::new().show(ui, |ui, _| {
        let well = color.map_or(Mixed::Mixed, |c| Mixed::Same(PickedColor::rgb(srgba(c))));
        let swatch = Env::of(ui).words::<ColorFieldWords>().swatch.fill(&[("label", label.as_str())]);
        let popover = ColorPopover::new(Label::from(swatch), Bind::given(well)).picker(|p| p.alpha(true)).show(ui);
        if let Some(c) = popover.events.committed().map(|p| rgba8(p.color))
            && Some(c) != color
        {
            picked = Some(c);
        }
        let out = TextField::new(label.clone(), Bind::given(shown.clone())).mono().limit(MAX_COLOR_TEXT).id_salt(&salt).show(ui);
        if let Some(text) = out.events.committed()
            && let Some(c) = parse_hex(text)
            && Some(c) != color
        {
            picked = Some(c);
        }
    });
    (picked, row.output)
}

/// craft's colour as 8-bit components; a component that is not a number is 0.
pub fn rgba8(c: Srgba) -> Rgba8 {
    let byte = |v: f32| if v.is_finite() { (v.clamp(0.0, 1.0) * 255.0).round() as u8 } else { 0 };
    [byte(c.r), byte(c.g), byte(c.b), byte(c.a)]
}

/// Most stops a gradient holds (the attributes commands' limit).
const MAX_STOPS: usize = 256;
/// Offsets closer than this are the same.
const OFFSET_EPSILON: f64 = 1e-4;

/// `stops` as the gradient bar's stops, each tagged with its index plus one so an edit can be traced to the stop it
/// touched.
pub fn gradient_stops(stops: &[(f64, Rgba8)]) -> GradientStops {
    GradientStops::new(
        stops
            .iter()
            .enumerate()
            .map(|(i, (offset, colour))| {
                let mut stop = ColorStop::new(offset.clamp(0.0, 1.0) as f32, srgba(*colour));
                stop.tag = i as u64 + 1;
                stop
            })
            .collect(),
    )
}

/// The command one edit of the gradient bar makes of `old`, the stops the paths hold: a stop the bar added (tag 0),
/// a stop it removed, or a stop it moved or recoloured. `None` when nothing changed.
pub fn stop_edit(old: &[(f64, Rgba8)], new: &GradientStops) -> Option<(&'static str, Value)> {
    if let Some(added) = new.color.iter().find(|s| s.tag == 0) {
        return Some((
            "attributes.addGradientStop",
            json!({ "offset": f64::from(added.location).clamp(0.0, 1.0), "color": hex(rgba8(added.color)) }),
        ));
    }
    let kept = |i: usize| new.color.iter().any(|s| s.tag == i as u64 + 1);
    if let Some(gone) = (0..old.len()).find(|&i| !kept(i)) {
        return Some(("attributes.removeGradientStop", json!({ "stop": gone })));
    }
    new.color.iter().find_map(|s| {
        let i = usize::try_from(s.tag.checked_sub(1)?).ok()?;
        let (offset, colour) = old.get(i)?;
        let mut params = serde_json::Map::new();
        params.insert("stop".into(), json!(i));
        let at = f64::from(s.location).clamp(0.0, 1.0);
        if (at - offset).abs() > OFFSET_EPSILON {
            params.insert("offset".into(), json!(at));
        }
        let c = rgba8(s.color);
        if c != *colour {
            params.insert("color".into(), json!(hex(c)));
        }
        (params.len() > 1).then_some(("attributes.setGradientStopColor", Value::Object(params)))
    })
}

/// The offset in the middle of the widest gap between `stops` (0 and 1 count as ends).
pub fn new_stop_offset(stops: &[(f64, Rgba8)]) -> f64 {
    let mut at: Vec<f64> = stops.iter().map(|(o, _)| *o).filter(|o| o.is_finite()).collect();
    at.push(0.0);
    at.push(1.0);
    at.sort_by(f64::total_cmp);
    at.windows(2)
        .filter_map(|w| Some((*w.first()?, *w.get(1)?)))
        .max_by(|a, b| (a.1 - a.0).total_cmp(&(b.1 - b.0)))
        .map_or(0.5, |(a, b)| (a + b) / 2.0)
}

/// `fill`, which fills a template, with the values of the shadow `s`.
fn shadow_text(s: &ShadowLine, fill: impl Fn(&[(&str, &str)]) -> String) -> String {
    let [blur, x, y] = [s.blur, s.x, s.y].map(widgets::format_number);
    fill(&[("blur", &blur), ("x", &x), ("y", &y)])
}

/// [`color_field`] with its label shown beside it.
fn labelled_color(ui: &mut Ui, label: &Label, color: Option<Rgba8>, salt: &str) -> Option<Rgba8> {
    widgets::labelled(ui, label, |ui| color_field(ui, label, color, salt)).flatten()
}

fn view(props: &mut Props<'_>, ui: &mut Ui) {
    let words = Env::of(ui).words::<AttributesWords>();
    let m: &AttributesModel = props.model;
    let sent = &mut *props.sent;
    let Some(targets) = &m.targets else {
        let text = match m.missing {
            Missing::Glyph => &words.no_glyph,
            Missing::ColorLayer => &words.no_color_layer,
            Missing::Path => &words.no_path,
        };
        Text::new(text.clone()).shade(Shade::Muted).show(ui);
        return;
    };
    let run = |sent: &mut Vec<Msg>, id: &str, extra: Value| sent.push(Msg::run(id, targets.with(extra)));

    add(ui, &words, targets, addable(&words).as_slice(), sent);

    // Stroke: width, alignment, colour, remove.
    match widgets::clearable_number(ui, words.stroke_width.clone(), m.stroke_width) {
        Some(NumberEdit::Set(v)) => run(sent, "attributes.setStrokeWidth", json!({ "width": v.max(0.0) })),
        Some(NumberEdit::Clear) => run(sent, "attributes.setStrokeWidth", json!({ "width": null })),
        None => {}
    }
    let alignments = [("center", &words.centre), ("inside", &words.inside), ("outside", &words.outside)];
    if let Some(word) = segmented(ui, &words.alignment, m.alignment.as_ref(), &alignments) {
        run(sent, "attributes.setStrokeAlignment", json!({ "alignment": word }));
    }
    let _ = Row::new().wrap(true).show(ui, |ui, _| {
        if let Some(c) = labelled_color(ui, &words.stroke_color, m.stroke_color, "glyphcraftAttributes.strokeColor") {
            run(sent, "attributes.setStrokeColor", json!({ "color": hex(c) }));
        }
        if Button::new(words.remove_stroke.clone()).show(ui).clicked() {
            run(sent, "attributes.removeStroke", json!({}));
        }
    });

    // Fill: hidden while a gradient replaces it.
    if !m.any_gradient {
        let _ = Row::new().wrap(true).show(ui, |ui, _| {
            if let Some(c) = labelled_color(ui, &words.fill_color, m.fill_color, "glyphcraftAttributes.fillColor") {
                run(sent, "attributes.setFillColor", json!({ "color": hex(c) }));
            }
            if Button::new(words.remove_fill.clone()).show(ui).clicked() {
                run(sent, "attributes.removeFill", json!({}));
            }
        });
    }

    if m.any_gradient {
        let kinds = [("linear", &words.linear), ("radial", &words.radial), ("conic", &words.conic)];
        if let Some(kind) = segmented(ui, &words.gradient_type, m.gradient_type.as_ref(), &kinds) {
            run(sent, "attributes.setGradientType", json!({ "type": kind }));
        }
        if let Some(shape) = m.gradient_shape
            && let Some(params) = geometry(ui, &words, shape)
        {
            run(sent, "attributes.setGradientGeometry", params);
        }
        let bar = GradientEditor::new(words.gradient_bar.clone(), Bind::given(gradient_stops(&m.stops)))
            .rules(StopRules::new(StopRows::Combined).stops(2, MAX_STOPS))
            .midpoints(false)
            .fields(false)
            .color_popover(true)
            .picker(|p| p.alpha(true))
            .show(ui);
        if let Some((id, params)) = bar.edit.events.committed().and_then(|stops| stop_edit(&m.stops, stops)) {
            run(sent, id, params);
        }
        let _ = Row::new().wrap(true).show(ui, |ui, _| {
            if Button::new(words.add_stop.clone()).show(ui).clicked() {
                run(sent, "attributes.addGradientStop", json!({ "offset": new_stop_offset(&m.stops) }));
            }
            if Button::new(words.remove_gradient.clone()).show(ui).clicked() {
                run(sent, "attributes.removeGradient", json!({}));
            }
        });
        for (i, (offset, colour)) in m.stops.iter().enumerate() {
            let _ = Row::new().wrap(true).id_salt(("glyphcraftAttributes.stop", i)).show(ui, |ui, _| {
                if let Some(v) = widgets::number(ui, words.stop_offset.clone(), Some(*offset)) {
                    run(sent, "attributes.setGradientStopColor", json!({ "stop": i, "offset": v.clamp(0.0, 1.0) }));
                }
                if let Some(c) = color_field(ui, &words.stop_color, Some(*colour), ("glyphcraftAttributes.stopColor", i)) {
                    run(sent, "attributes.setGradientStopColor", json!({ "stop": i, "color": hex(c) }));
                }
                if m.stops.len() > 2 && Button::new(words.remove_stop.clone()).show(ui).clicked() {
                    run(sent, "attributes.removeGradientStop", json!({ "stop": i }));
                }
            });
        }
    }

    effects(ui, &words, m, targets, sent);
}

/// What the menu of [`add`] offers, the gradient first.
fn addable(words: &AttributesWords) -> [(&'static str, &Label); 4] {
    [("gradient", &words.gradient), ("shadow", &words.shadow), ("innerShadow", &words.inner_shadow), ("patternImage", &words.pattern_image)]
}

/// The button whose menu gives the paths an attribute.
fn add(ui: &mut Ui, words: &AttributesWords, targets: &Targets, addable: &[(&str, &Label)], sent: &mut Vec<Msg>) {
    let entries: Vec<Entry<String>> = addable.iter().map(|(n, l)| Entry::new((*n).to_string(), (*l).clone())).collect();
    let opener = Button::new(words.add.clone()).show(ui);
    if let Some(attribute) = Menu::new(words.add.clone()).opened_by(&opener, Trigger::Click).pick(ui, &entries).picked {
        sent.push(Msg::run("attributes.addAttribute", targets.with(json!({ "attribute": attribute }))));
    }
}

/// The shadows and the pattern of the paths, each with the button that takes it away. They are stored, and drawn by
/// image export only; listed so the person knows they are there.
fn effects(ui: &mut Ui, words: &AttributesWords, m: &AttributesModel, targets: &Targets, sent: &mut Vec<Msg>) {
    let effects = [
        ("shadow", m.shadow.as_ref().map(|s| shadow_text(s, |values| words.shadow_line.fill(values))), &words.remove_shadow),
        ("innerShadow", m.inner_shadow.as_ref().map(|s| shadow_text(s, |values| words.inner_shadow_line.fill(values))), &words.remove_inner_shadow),
        ("patternImage", m.pattern_image.as_ref().map(|file| words.pattern_line.fill(&[("file", file.as_str())])), &words.remove_pattern),
    ];
    for (attribute, line, remove) in effects {
        let Some(line) = line else { continue };
        let _ = Row::new().wrap(true).id_salt(("glyphcraftAttributes.effect", attribute)).show(ui, |ui, _| {
            Text::new(Label::from(line.clone())).shade(Shade::Muted).show(ui);
            if Button::new(remove.clone()).show(ui).clicked() {
                sent.push(Msg::run("attributes.removeAttribute", targets.with(json!({ "attribute": attribute }))));
            }
        });
    }
}

/// Largest radius the fields take, in percent of the path's width (the command's limit).
const MAX_RADIUS: f64 = 100_000.0;
/// Largest angle either way, in degrees.
const MAX_ANGLE: f64 = 360.0;

/// The fields of a radial or conic gradient's numbers; the parameters of the one that changed.
fn geometry(ui: &mut Ui, words: &AttributesWords, shape: GradientShape) -> Option<Value> {
    let mut changed = None;
    let angle = |ui: &mut Ui, label: &Label, key: &str, value: f64| {
        widgets::number(ui, label.clone(), Some(value)).map(|v| json!({ key: v.clamp(-MAX_ANGLE, MAX_ANGLE) }))
    };
    match shape {
        GradientShape::Radial { start_radius, end_radius, angle: rotation, circle } => {
            for (label, key, value) in [(&words.start_radius, "startRadius", start_radius), (&words.end_radius, "endRadius", end_radius)] {
                if let Some(v) = widgets::number(ui, label.clone(), Some(value * 100.0)) {
                    changed = Some(json!({ key: v.clamp(0.0, MAX_RADIUS) / 100.0 }));
                }
            }
            // A circle has no rotation.
            if !circle && let Some(params) = angle(ui, &words.rotation, "angle", rotation) {
                changed = Some(params);
            }
            if let Some(on) = Checkbox::new(Bind::given(circle)).label(words.circle.clone()).show(ui).events.committed() {
                changed = Some(json!({ "circle": on }));
            }
        }
        GradientShape::Conic { start_angle, sweep } => {
            for (label, key, value) in [(&words.start_angle, "startAngle", start_angle), (&words.sweep, "sweep", sweep)] {
                if let Some(params) = angle(ui, label, key, value) {
                    changed = Some(params);
                }
            }
        }
    }
    changed
}

/// A segmented row named `label` over `current` (`None`: mixed, no segment on); the value picked.
fn segmented(ui: &mut Ui, label: &Label, current: Option<&String>, options: &[(&str, &Label)]) -> Option<String> {
    let entries: Vec<Entry<String>> = options.iter().map(|(name, l)| Entry::new((*name).to_string(), (*l).clone())).collect();
    let was = current.cloned().unwrap_or_default();
    let mut value = was.clone();
    Segmented::new(label.clone(), Bind::bound(&mut value), &entries).show(ui);
    (value != was).then_some(value)
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::rc::Rc;

    use craft::ui::contract::Tracked;
    use craft::ui::testing::Fixture;
    use egui::{Key, Modifiers};
    use serde_json::json;

    use super::{Props, gradient_stops, new_stop_offset, rgba8, show, srgba, stop_edit};
    use crate::app::Msg;
    use crate::app::models::color::{AttributesModel, GradientShape, Missing, ShadowLine};
    use crate::app::models::palette::Targets;

    fn fixture(model: AttributesModel) -> (Fixture, Rc<RefCell<Vec<Msg>>>) {
        let model = Tracked::new(model);
        let posted = Rc::new(RefCell::new(Vec::new()));
        let seen = Rc::clone(&posted);
        let fixture = Fixture::new(move |ui| {
            let mut sent = Vec::new();
            show(ui, Props { model: &model, sent: &mut sent });
            seen.borrow_mut().extend(sent);
        });
        (fixture, posted)
    }

    fn targets() -> Option<Targets> {
        Some(Targets { json: json!({"glyph": "A", "layer": "color", "shapes": [0]}).to_string(), ..Default::default() })
    }

    /// A typed fill colour and Remove Stroke run their commands on the selected paths.
    #[test]
    fn the_fill_colour_and_remove_stroke_run_the_attributes_commands() {
        let (mut fixture, posted) = fixture(AttributesModel { targets: targets(), fill_color: Some([128, 128, 128, 255]), ..Default::default() });
        fixture.settle();
        let fill = fixture.by_label("Fill Color").expect("the fill color field");
        fixture.click(&fill).key(Key::A, Modifiers::COMMAND).type_text("#FF000080").key(Key::Enter, Modifiers::NONE).settle();
        let remove = fixture.by_label("Remove Stroke").expect("the Remove Stroke button");
        fixture.click(&remove).settle();
        assert_eq!(
            *posted.borrow(),
            vec![
                Msg::run("attributes.setFillColor", json!({"glyph": "A", "layer": "color", "shapes": [0], "color": "#FF000080"})),
                Msg::run("attributes.removeStroke", json!({"glyph": "A", "layer": "color", "shapes": [0]})),
            ]
        );
    }

    /// With a gradient the fill row hides, and Add Stop adds one in the widest gap.
    #[test]
    fn a_gradient_hides_the_fill_and_adds_stops_in_the_widest_gap() {
        let stops = vec![(0.0, [255, 0, 0, 255]), (0.25, [0, 255, 0, 255]), (1.0, [0, 0, 255, 255])];
        assert!((new_stop_offset(&stops) - 0.625).abs() < 1e-9);
        let (mut fixture, posted) =
            fixture(AttributesModel { targets: targets(), any_gradient: true, gradient_type: Some("linear".into()), stops, ..Default::default() });
        fixture.settle();
        assert!(fixture.by_label("Fill Color").is_none(), "the gradient replaces the fill row");
        let add = fixture.by_label("Add Stop").expect("the Add Stop button");
        fixture.click(&add).settle();
        assert_eq!(
            *posted.borrow(),
            vec![Msg::run("attributes.addGradientStop", json!({"glyph": "A", "layer": "color", "shapes": [0], "offset": 0.625}))]
        );
    }

    /// A radial gradient's radius is typed in percent of the path's width, and a shadow has a button that removes it.
    #[test]
    fn a_radius_and_remove_shadow_run_their_commands() {
        let (mut fixture, posted) = fixture(AttributesModel {
            targets: targets(),
            any_gradient: true,
            gradient_type: Some("radial".into()),
            stops: vec![(0.0, [255, 0, 0, 255]), (1.0, [0, 0, 255, 255])],
            gradient_shape: Some(GradientShape::Radial { start_radius: 0.0, end_radius: 0.5, angle: 0.0, circle: true }),
            shadow: Some(ShadowLine { blur: 10.0, x: 10.0, y: -10.0 }),
            ..Default::default()
        });
        // Tall enough for the shadow's row at the end of the panel.
        fixture.room(egui::vec2(400.0, 900.0)).settle();
        assert!(fixture.by_label("Rotation (°)").is_none(), "a circle has no rotation");
        let end = fixture.by_label("End Radius (% of width)").expect("the end radius field");
        fixture.click(&end).key(Key::A, Modifiers::COMMAND).type_text("75").key(Key::Enter, Modifiers::NONE).settle();
        let remove = fixture.by_label("Remove Shadow").expect("the Remove Shadow button");
        fixture.click(&remove).settle();
        assert_eq!(
            *posted.borrow(),
            vec![
                Msg::run("attributes.setGradientGeometry", json!({"glyph": "A", "layer": "color", "shapes": [0], "endRadius": 0.75})),
                Msg::run("attributes.removeAttribute", json!({"glyph": "A", "layer": "color", "shapes": [0], "attribute": "shadow"})),
            ]
        );
    }

    /// Without a path to edit the panel says how to get one: the way to a colour layer, or to select a path.
    #[test]
    fn an_empty_panel_says_what_to_do() {
        let words = super::AttributesWords::default();
        for (missing, text) in [(Missing::Glyph, &words.no_glyph), (Missing::ColorLayer, &words.no_color_layer), (Missing::Path, &words.no_path)] {
            let (mut fixture, _) = fixture(AttributesModel { missing, ..Default::default() });
            fixture.settle();
            assert!(fixture.by_label(text.as_str()).is_some(), "{missing:?}");
        }
    }

    /// Each edit of the gradient bar becomes one stop command: an added stop with its offset and colour, a removed
    /// stop, a dragged or recoloured stop by its index.
    #[test]
    fn gradient_bar_edits_become_stop_commands() {
        let old = vec![(0.0, [255, 0, 0, 255]), (1.0, [0, 0, 255, 128])];
        let bar = gradient_stops(&old);
        assert_eq!(bar.color.iter().map(|s| s.tag).collect::<Vec<_>>(), vec![1, 2]);
        assert_eq!(rgba8(bar.color[1].color), [0, 0, 255, 128], "the opacity rides in the color");
        assert_eq!(stop_edit(&old, &bar), None, "nothing changed");

        let mut added = bar.clone();
        added.color.insert(1, craft::color_ui::ui::gradient::ColorStop::new(0.5, srgba([0, 255, 0, 255])));
        assert_eq!(stop_edit(&old, &added), Some(("attributes.addGradientStop", json!({"offset": 0.5, "color": "#00FF00FF"}))));

        let three = vec![(0.0, [255, 0, 0, 255]), (0.5, [0, 255, 0, 255]), (1.0, [0, 0, 255, 255])];
        let mut removed = gradient_stops(&three);
        removed.color.remove(1);
        assert_eq!(stop_edit(&three, &removed), Some(("attributes.removeGradientStop", json!({"stop": 1}))));

        let mut moved = bar.clone();
        moved.color[0].location = 0.25;
        moved.color[0].color = srgba([255, 255, 0, 255]);
        assert_eq!(stop_edit(&old, &moved), Some(("attributes.setGradientStopColor", json!({"stop": 0, "offset": 0.25, "color": "#FFFF00FF"}))));
    }
}
