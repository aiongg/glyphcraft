//! The Custom Parameters section of the Font, Masters and Exports tabs: the shared rows under a heading whose arrows
//! move the selected parameter one place up or down (`font.customParameters.move`).
//!
//! The order counts for parameters that may repeat: filters run from the first row to the last. A click on a
//! parameter's name selects its row. The arrows show from two parameters on, and are disabled, with the reason in
//! their tooltip, unless one row of one target is selected.

use craft::behavior::IconId;
use craft::ui::buttons::IconButton;
use craft::ui::contract::{Props as _, Show as _, TooltipSpec};
use craft::ui::runtime::env::{Env, Label};
use egui::Ui;
use serde_json::{Map, Value, json};

use super::rows;
use crate::app::Msg;
use crate::app::models::font_info::{RowMark, RowModel};
use crate::shell::font_info::{RowKey, Target, select_rows};

craft::ui::words! {
    /// The words of the arrows.
    pub struct ParamOrderWords {
        up: "glyphcraftParamOrder.up" = "Move the selected parameter up";
        down: "glyphcraftParamOrder.down" = "Move the selected parameter down";
        select_one: "glyphcraftParamOrder.selectOne" = "Click the name of a parameter first, then move it";
        one_target: "glyphcraftParamOrder.oneTarget" = "Select a single entry of the list to move its parameters";
        at_end: "glyphcraftParamOrder.atEnd" = "The parameter is at the end of the list";
    }
}

/// The section with the parameter rows `params` of `target`; true when its plus was clicked.
#[allow(clippy::too_many_arguments)]
pub fn section(
    ui: &mut Ui,
    salt: &str,
    title: Label,
    plus: Label,
    params: &[RowModel],
    target: &Target,
    masters: &[(String, String)],
    sent: &mut Vec<Msg>,
) -> bool {
    let mut moved = Vec::new();
    let arrows = |ui: &mut Ui| arrows(ui, params, target, &mut moved);
    let clicked = rows::section_with(ui, salt, title, plus, arrows, |ui| rows::rows(ui, params, target, masters, sent));
    sent.append(&mut moved);
    clicked
}

fn arrows(ui: &mut Ui, params: &[RowModel], target: &Target, sent: &mut Vec<Msg>) {
    if params.len() < 2 {
        return;
    }
    let words = Env::of(ui).words::<ParamOrderWords>();
    let mut marked = params.iter().enumerate().filter(|(_, r)| r.mark != RowMark::None).map(|(at, _)| at);
    let selected = marked.next().filter(|_| marked.next().is_none());
    let up = selected.and_then(|at| at.checked_sub(1));
    let down = selected.map(|at| at.saturating_add(1)).filter(|to| *to < params.len());
    let single = !target.below_font() || target.indices.len() == 1;
    for (icon, label, to) in [("chevron_up", &words.up, up), ("chevron_down", &words.down, down)] {
        let place = selected.zip(to).filter(|_| single);
        let why = if !single {
            &words.one_target
        } else if selected.is_none() {
            &words.select_one
        } else {
            &words.at_end
        };
        let tip = TooltipSpec::new(label.clone()).disabled_text(why.clone());
        let arrow = IconButton::new(IconId::new(icon)).label(label.clone()).tooltip(tip).enabled(place.is_some()).id_salt(("paramOrder", icon));
        if arrow.show(ui).clicked()
            && let Some((at, to)) = place
        {
            sent.extend(move_row(params, target, at, to));
        }
    }
}

/// The messages that move the row at `at` of the one target's `params` to its neighbour's place `to`. The rows of one
/// target are its whole list in order, so a place among them is the command's row number.
fn move_row(params: &[RowModel], target: &Target, at: usize, to: usize) -> Vec<Msg> {
    let (Some(row), Some(neighbour)) = (params.get(at), params.get(to)) else { return Vec::new() };
    let mut p = Map::new();
    p.insert("scope".into(), json!(target.scope.name()));
    if target.below_font() {
        p.insert("target".into(), json!(target.first()));
    }
    p.insert("row".into(), json!(at));
    p.insert("toIndex".into(), json!(to));
    let mut out = vec![Msg::run("font.customParameters.move", Value::Object(p))];
    // Rows of one name are told apart by their order: the moved one now has its neighbour's number.
    if row.key == neighbour.key {
        let key = RowKey { index: neighbour.occurrence, ..row.key() };
        out.push(Msg::Shell(select_rows(target.scope, &[key], "set")));
    }
    out
}
