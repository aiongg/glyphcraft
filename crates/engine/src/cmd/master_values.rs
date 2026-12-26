//! `font.master.copyValues`: the heights, slant, zones, stems and numbers of one master for others. Its drawings, kerning,
//! place, guides and parameters are not touched.

use std::sync::Arc;

use glyphcraft_fontinfo::target;
use glyphcraft_model::{Font, Master, MetricDef, MetricValue, metric};
use serde_json::{Value, json};

use super::masters::targets;
use super::metric_defs::HintLists;
use super::*;
use crate::params::Params;

pub fn specs() -> Vec<CommandSpec> {
    vec![cmd!(
        "font.master.copyValues",
        "Copy Values from Master",
        [],
        None,
        "{from: id|name|index, masters: [id|name|index], values?: [\"heights\" | \"slant\" | \"zones\" | \"stems\" | \"numbers\"] (default: all of them)} give masters the values of another one, in one step. `heights` are the positions and overshoots of all metrics but the Italic Angle, which is `slant`; `zones` are the alignment zones that belong to no metric, and replace those the masters have. Drawings, kerning, places on the axes, guides and parameters stay → {from: id, masters: [id], values: [those that were different in one of the masters]}",
        has_doc,
        copy_values
    )]
}

/// A kind of value a master has.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MasterValues {
    Heights,
    Slant,
    Zones,
    Stems,
    Numbers,
}

impl MasterValues {
    pub const ALL: [MasterValues; 5] = [MasterValues::Heights, MasterValues::Slant, MasterValues::Zones, MasterValues::Stems, MasterValues::Numbers];

    /// Its name in the parameters of the command.
    pub fn name(self) -> &'static str {
        match self {
            MasterValues::Heights => "heights",
            MasterValues::Slant => "slant",
            MasterValues::Zones => "zones",
            MasterValues::Stems => "stems",
            MasterValues::Numbers => "numbers",
        }
    }

    /// Whether two masters of `font` have other values of this kind.
    pub fn differ(self, font: &Font, a: &Master, b: &Master) -> bool {
        match self {
            MasterValues::Heights => self.metrics(font).any(|d| {
                let value = |m: &Master| m.metric_values.on(d.id).copied().unwrap_or_default();
                value(a) != value(b)
            }),
            // A file can keep an overshoot with the angle, which nothing reads or shows.
            MasterValues::Slant => self.metrics(font).any(|d| {
                let angle = |m: &Master| m.metric_values.on(d.id).map_or(0.0, |v| v.pos);
                angle(a) != angle(b)
            }),
            MasterValues::Zones => a.zones != b.zones,
            MasterValues::Stems => font.stems.iter().any(|d| {
                let value = |m: &Master| m.stem_values.on(d.id).copied().unwrap_or_default();
                value(a) != value(b)
            }),
            MasterValues::Numbers => font.numbers.iter().any(|d| {
                let value = |m: &Master| m.number_values.on(d.id).copied().unwrap_or_default();
                value(a) != value(b)
            }),
        }
    }

    /// The metrics it is about.
    fn metrics(self, font: &Font) -> impl Iterator<Item = &MetricDef> {
        font.metrics.iter().filter(move |d| match self {
            MasterValues::Heights => d.kind != metric::ITALIC_ANGLE,
            MasterValues::Slant => d.kind == metric::ITALIC_ANGLE,
            _ => false,
        })
    }

    /// Gives `to` the values `from` has.
    fn copy(self, font: &Font, from: &Master, to: &mut Master) {
        match self {
            MasterValues::Heights => {
                for d in self.metrics(font) {
                    to.metric_values.put(&font.metrics, d.id, from.metric_values.on(d.id).copied().unwrap_or_default());
                }
            }
            MasterValues::Slant => {
                for d in self.metrics(font) {
                    let own = to.metric_values.on(d.id).copied().unwrap_or_default();
                    let pos = from.metric_values.on(d.id).map_or(0.0, |v| v.pos);
                    to.metric_values.put(&font.metrics, d.id, MetricValue { pos, ..own });
                }
            }
            MasterValues::Zones => to.zones.clone_from(&from.zones),
            MasterValues::Stems => {
                for d in font.stems.iter() {
                    to.stem_values.put(&font.stems, d.id, from.stem_values.on(d.id).copied().unwrap_or_default());
                }
            }
            MasterValues::Numbers => {
                for d in font.numbers.iter() {
                    to.number_values.put(&font.numbers, d.id, from.number_values.on(d.id).copied().unwrap_or_default());
                }
            }
        }
    }
}

fn copy_values(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("font.master.copyValues", v)?;
    let font = s.font()?;
    let from = p.get("from").ok_or_else(|| p.bad("`from` is required"))?;
    let refs = target::parse_list(from).map_err(|e| p.bad(e.to_string()))?;
    let from = target::masters(font, &refs).map_err(|e| p.bad(e.to_string()))?;
    let [from] = from.as_slice() else { return Err(p.bad("`from` must name one master")) };
    let source = font.masters.get(*from).cloned().ok_or_else(|| p.bad(format!("there is no master #{from}")))?;
    let to = targets(&p, font, None)?;
    if to.contains(from) {
        return Err(p.bad(format!("`masters` holds `{}`, the master the values come from", font.master_label(&source))));
    }
    let asked = match p.opt_strings("values")? {
        None => MasterValues::ALL.to_vec(),
        Some(names) if names.is_empty() => return Err(p.bad("`values` is empty")),
        Some(names) => {
            if let Some(other) = names.iter().find(|name| !MasterValues::ALL.iter().any(|kind| kind.name() == **name)) {
                return Err(p.bad(format!("`values` must be heights, slant, zones, stems or numbers, not `{other}`")));
            }
            MasterValues::ALL.into_iter().filter(|kind| names.contains(&kind.name())).collect()
        }
    };
    let masters: Vec<&Master> = to.iter().filter_map(|i| font.masters.get(*i)).collect();
    let ids: Vec<String> = masters.iter().map(|m| m.id.clone()).collect();
    let changed: Vec<MasterValues> = asked.into_iter().filter(|kind| masters.iter().any(|m| kind.differ(font, &source, m))).collect();
    if !changed.is_empty() {
        s.edit("Copy Values from Master", |font| {
            let hints = HintLists::of(font);
            let mut masters = Arc::clone(&font.masters);
            for &i in &to {
                let Some(master) = Arc::make_mut(&mut masters).get_mut(i) else { continue };
                for kind in &changed {
                    kind.copy(font, &source, master);
                }
            }
            font.masters = masters;
            hints.follow(&p, font)
        })?;
    }
    let values: Vec<&str> = changed.iter().map(|kind| kind.name()).collect();
    Ok(json!({"from": source.id, "masters": ids, "values": values}))
}
