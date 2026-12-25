//! The Pairs & Phrases view model: the shown work list, each pair row with the value it has in the
//! current master, and the auto-kerning proposal under review.

use craft::ui::contract::{PlainData, Tracked};
use glyphcraft_engine::cmd::pair_list::{PairListRow, char_map, row_pair};
use glyphcraft_spacing::kerning::{Direction, KernIndex, Side};
use serde_json::Value;

use super::ProjectCx;
use crate::shell::dock::PanelId;
use crate::shell::kerning_review::ListMode;

/// Proposal lines the panel lists.
pub const MAX_PROPOSAL_LINES: usize = 200;

/// One row of the work list.
#[derive(PlainData, Clone, Debug, Default, PartialEq)]
pub struct PairRow {
    pub label: String,
    /// The value of a pair row's two sides, of their own or through their groups; `None` for a phrase or an unkerned pair.
    pub value: Option<f64>,
    pub pair: bool,
}

/// One pair of an auto-kerning proposal, as `kerning.autoKern` reports it.
#[derive(PlainData, Clone, Debug, Default, PartialEq)]
pub struct ProposalLine {
    pub left: String,
    pub right: String,
    pub value: String,
    pub previous: String,
    pub result: String,
}

#[derive(PlainData, Clone, Debug, Default, PartialEq)]
pub struct PairsModel {
    pub has_font: bool,
    pub mode: ListMode,
    /// The pairs list shows (else the phrases list).
    pub pairs: bool,
    /// The file the rows came from, `text`, or `None` for the built-in list.
    pub source: Option<String>,
    pub rows: Vec<PairRow>,
    pub current: Option<usize>,
    pub selected: Vec<usize>,
    /// The proposal under review; `None` when there is none.
    pub proposal: Option<Vec<ProposalLine>>,
}

pub fn project(model: &mut Tracked<PairsModel>, cx: &mut ProjectCx<'_>) {
    let state = &cx.view.kerning_review;
    let has_font = cx.session.font().is_ok();
    if !has_font || !cx.view.panel_shows(PanelId::PairsAndPhrases) {
        super::set(
            model,
            PairsModel { has_font, mode: state.mode, pairs: state.shows_pairs(crate::canvas::text::text_mode(cx.view)), ..PairsModel::default() },
        );
        return;
    }
    let pairs = state.shows_pairs(crate::canvas::text::text_mode(cx.view));
    let list = state.list(pairs);
    let rows = list.rows(pairs);
    let rows = rows
        .iter()
        .zip(if pairs { values(cx, &rows) } else { vec![None; rows.len()] })
        .map(|(r, value)| PairRow { label: r.label(), value, pair: r.is_pair() })
        .collect();
    let proposal = state.auto_kern.as_ref().map(|p| {
        let text = |v: &Value, k: &str| v.get(k).map_or(String::new(), |v| v.as_str().map_or_else(|| v.to_string(), str::to_string));
        let list = p.reply.get("pairs").and_then(Value::as_array).map(Vec::as_slice).unwrap_or_default();
        list.iter()
            .take(MAX_PROPOSAL_LINES)
            .map(|v| ProposalLine {
                left: text(v, "left"),
                right: text(v, "right"),
                value: text(v, "value"),
                previous: text(v, "previous"),
                result: text(v, "result"),
            })
            .collect()
    });
    let value = PairsModel {
        has_font,
        mode: state.mode,
        pairs,
        source: list.source.clone(),
        rows,
        current: list.current,
        selected: list.selected.clone(),
        proposal,
    };
    super::set(model, value);
}

/// The value each pair row has from left to right in the current master, of its own or through its groups.
fn values(cx: &ProjectCx<'_>, rows: &[PairListRow]) -> Vec<Option<f64>> {
    let none = || vec![None; rows.len()];
    let Ok(font) = cx.session.font() else { return none() };
    let Some(master) = crate::shell::masters::current_master(font, &cx.view.layers) else { return none() };
    let index = KernIndex::new(font);
    let Ok(table) = index.table(Direction::Ltr, &master.id) else { return none() };
    let chars = char_map(font);
    rows.iter()
        .map(|r| {
            if !r.is_pair() {
                return None;
            }
            let (left, right) = row_pair(font, &chars, r)?.ok()?;
            table.value(&Side::parse(&left).ok()?, &Side::parse(&right).ok()?)
        })
        .collect()
}
