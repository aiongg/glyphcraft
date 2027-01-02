//! Part of `cmd::spacing_shared`: what only this area uses of it.

pub use glyphcraft_engine_base::cmd::spacing_shared::*;

use super::*;
use crate::params::TargetKind;

pub fn specs() -> Vec<CommandSpec> {
    vec![
        cmd!(
            query "spacing.getSharedMetrics",
            "Get Shared Metrics",
            [],
            None,
            "{glyphs: [names], layer?: id (default: the first master's layer)} what the metric and kerning group fields show for these glyphs together: a field shows a value only when every glyph shares it. A metric field reads each glyph's layer: while the glyphs share the metrics key that applies (`==…` for a layer's own key) it shows that key; with no key on any of them it shows the measured value they share to two decimals (null for empty layers); otherwise it is mixed. Glyphs without the layer are listed and left out of the metric fields; refused when none has it. Group fields compare every glyph → {glyphs: [names whose layer was read], layer, missing: [names without the layer], fields: {left|right|width|top|bottom|vertWidth|vertOrigin: {key: text | null (the shared key), value: number | null (the shared measured value), mixed: bool, range?: {least, most, none?: true (some have no number)} (where mixed: the smallest and the largest measured value; absent when no layer has one, and for the sidebearings of more than 2000 glyphs)}}, groups: {left|right|top|bottom: {value: name | null, mixed: bool}}, derived: [fields that automatic alignment sets on at least one of the layers]}",
            has_doc,
            get_shared
        )
        .targets(&[TargetKind::Glyphs]),
    ]
}
