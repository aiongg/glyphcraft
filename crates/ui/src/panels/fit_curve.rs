//! Palette › Fit Curve: the two range fields (`fitCurve.setRange`), minus, the eight step buttons
//! (`fitCurve.applyStep`), plus, and balance, all on the curve segments of the canvas selection. A field
//! under the steps shows the selected handles' mean length (`fitCurve.getHandleLength`) and sets it
//! (`fitCurve.setHandleLength`), and Harmonize moves the smooth nodes between them (`path.harmonizeNodes`). With Font View in front they act on the
//! glyphs selected there, each with the nodes last selected in it in Edit View, as one undo step.

use craft::ui::buttons::Button;
use craft::ui::contract::{Props as _, Show as _, ShowContainer as _, Tracked};
use craft::ui::display::{Shade, Text};
use craft::ui::layout_components::Row;
use craft::ui::runtime::commands::CommandRef;
use craft::ui::runtime::env::Env;
use egui::Ui;
use serde_json::{Value, json};

use super::widgets::{self, format_number};
use crate::app::Msg;
use crate::app::models::palette::FitCurveModel;

craft::ui::words! {
    /// The words of the Fit Curve section.
    pub struct FitCurveWords {
        min: "glyphcraftFitCurve.min" = "Minimum";
        max: "glyphcraftFitCurve.max" = "Maximum";
        balance: "glyphcraftFitCurve.balance" = "Balance Handles";
        decrease: "glyphcraftFitCurve.decrease" = "Decrease Handle Length";
        increase: "glyphcraftFitCurve.increase" = "Increase Handle Length";
        /// The tooltip of a step.
        step: template "glyphcraftFitCurve.step" = "Fit Curve: {percent}%";
        /// The field with the selected handles' mean length.
        current: "glyphcraftFitCurve.current" = "Handles %";
        hint: "glyphcraftFitCurve.hint" = "Select curve segments";
        /// With Font View in front.
        font_view_hint: "glyphcraftFitCurve.fontViewHint" = "Select glyphs whose nodes you selected in Edit View";
        /// How many selected glyphs a step leaves out.
        skipped: template "glyphcraftFitCurve.skipped" = "Glyphs skipped, no nodes selected: {n}";
        harmonize: "glyphcraftFitCurve.harmonize" = "Harmonize";
        harmonize_tip: "glyphcraftFitCurve.harmonizeTip" = "Same Roundness on Both Sides";
        /// The balance button's face.
        balance_face: "glyphcraftFitCurve.balanceFace" = "=";
        /// The decrease button's face.
        decrease_face: "glyphcraftFitCurve.decreaseFace" = "−";
        /// The increase button's face.
        increase_face: "glyphcraftFitCurve.increaseFace" = "+";
    }
}

/// The step buttons.
const STEPS: u8 = 8;

pub struct Props<'a> {
    pub model: &'a Tracked<FitCurveModel>,
    pub sent: &'a mut Vec<Msg>,
}

pub fn show(ui: &mut Ui, mut props: Props<'_>) {
    super::widgets::scrolling(ui, |ui| view(&mut props, ui));
}

/// The percentage step `step` (1 to 8) applies: the minimum, the maximum and six even steps between.
fn percent(step: u8, min: f64, max: f64) -> f64 {
    min + f64::from(step.saturating_sub(1)) * (max - min) / f64::from(STEPS - 1)
}

fn view(props: &mut Props<'_>, ui: &mut Ui) {
    let words = Env::of(ui).words::<FitCurveWords>();
    let m: &FitCurveModel = props.model;
    let sent = &mut *props.sent;
    let enabled = m.targets.is_some();
    let run = |sent: &mut Vec<Msg>, id: &str, extra: Value| {
        if let Some(t) = &m.targets {
            sent.push(t.run(id, extra));
        }
    };
    let range = json!({"min": m.min, "max": m.max});
    let _ = Row::new().show(ui, |ui, _| {
        if let Some(v) = widgets::number(ui, words.min.clone(), Some(m.min)) {
            sent.push(shell("fitCurve.setRange", json!({ "min": v })));
        }
        if Button::new(words.balance_face.clone()).tooltip(words.balance.clone()).enabled(enabled).show(ui).clicked() && enabled {
            run(sent, "fitCurve.balanceHandles", json!({}));
        }
        if let Some(v) = widgets::number(ui, words.max.clone(), Some(m.max)) {
            sent.push(shell("fitCurve.setRange", json!({ "max": v })));
        }
    });
    let _ = Row::new().wrap(true).show(ui, |ui, _| {
        if Button::new(words.decrease_face.clone()).tooltip(words.decrease.clone()).enabled(enabled).show(ui).clicked() && enabled {
            run(sent, "fitCurve.decrease", range.clone());
        }
        for step in 1..=STEPS {
            let tip = words.step.fill(&[("percent", &format_number(percent(step, m.min, m.max)))]);
            if Button::new(step.to_string()).tooltip(tip).enabled(enabled).show(ui).clicked() && enabled {
                run(sent, "fitCurve.applyStep", json!({"step": step, "min": m.min, "max": m.max}));
            }
        }
        if Button::new(words.increase_face.clone()).tooltip(words.increase.clone()).enabled(enabled).show(ui).clicked() && enabled {
            run(sent, "fitCurve.increase", range.clone());
        }
    });
    if Button::new(words.harmonize.clone()).tooltip(words.harmonize_tip.clone()).enabled(enabled).show(ui).clicked() && enabled {
        run(sent, "path.harmonizeNodes", json!({}));
    }
    match m.percent {
        Some(p) => {
            if let Some(percent) = widgets::number(ui, words.current.clone(), Some(p)) {
                run(sent, "fitCurve.setHandleLength", json!({ "percent": percent }));
            }
        }
        None if !enabled => {
            Text::new(if m.font_view { words.font_view_hint.clone() } else { words.hint.clone() }).shade(Shade::Muted).show(ui);
        }
        None => {}
    }
    if enabled && m.skipped > 0 {
        Text::new(words.skipped.fill(&[("n", m.skipped.to_string().as_str())])).shade(Shade::Muted).show(ui);
    }
}

fn shell(id: &str, params: Value) -> Msg {
    Msg::Shell(CommandRef::with_params(id, params))
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::rc::Rc;

    use craft::ui::contract::Tracked;
    use craft::ui::testing::Fixture;
    use egui::{Key, Modifiers};
    use serde_json::json;

    use super::{Props, percent, show};
    use crate::app::Msg;
    use crate::app::models::palette::{FitCurveModel, Targets};

    /// Step 8 applies the maximum on the selected segments.
    #[test]
    fn a_step_applies_its_percentage() {
        assert_eq!(percent(1, 48.0, 76.0), 48.0);
        assert_eq!(percent(8, 48.0, 76.0), 76.0);
        let model = Tracked::new(FitCurveModel {
            min: 48.0,
            max: 76.0,
            targets: Some(Targets { json: json!({"glyph": "o", "layer": "m01", "points": [[0, 1]]}).to_string(), ..Default::default() }),
            percent: Some(55.0),
            ..Default::default()
        });
        let posted = Rc::new(RefCell::new(Vec::new()));
        let seen = Rc::clone(&posted);
        let mut fixture = Fixture::new(move |ui| {
            let mut sent = Vec::new();
            show(ui, Props { model: &model, sent: &mut sent });
            seen.borrow_mut().extend(sent);
        });
        fixture.settle();
        let eight = fixture.by_label("8").expect("step 8");
        fixture.click(&eight).settle();
        assert_eq!(
            *posted.borrow(),
            vec![Msg::run("fitCurve.applyStep", json!({"glyph": "o", "layer": "m01", "points": [[0, 1]], "step": 8, "min": 48.0, "max": 76.0}))]
        );

        // The field under the steps sets any percentage.
        posted.borrow_mut().clear();
        let field = fixture.by_label("Handles %").expect("the handle length field");
        fixture.click(&field).key(Key::A, Modifiers::COMMAND).type_text("61").key(Key::Enter, Modifiers::NONE).settle();
        assert_eq!(
            *posted.borrow(),
            vec![Msg::run("fitCurve.setHandleLength", json!({"glyph": "o", "layer": "m01", "points": [[0, 1]], "percent": 61.0}))]
        );
    }
}
