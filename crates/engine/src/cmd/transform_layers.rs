//! What the commands that transform a layer, or set numbers of what is on it, do beyond the edited shapes:
//!
//! - [`matched`]: the other layers of the glyph that take the same change (`matchLayers`).
//! - [`leave_where_put`]: components that automatic alignment would put back
//!   (`components.autoAlignedCannotMove`). Alignment runs after every edit and sets the position of a component again,
//!   while its scale, turn and slant stay: turned about the middle of its box, it would end up turned about the zero
//!   point of its layer.

use std::collections::BTreeSet;

use glyphcraft_components::align::aligned_placement;
use glyphcraft_geom::{Affine, Point};
use glyphcraft_model::{Alignment, Font, LayerSide, Shape};
use serde_json::{Value, json};

use super::node::Plan;
use crate::params::{Params, ResolvedTargets, Targets};
use crate::{EngineError, Result};

/// A component this close to where alignment puts it stands there, in font units.
const SAME_PLACE: f64 = 1e-3;

/// The layers that take the same change as the one `t` names, before the change, and `t` on each of them. A layer that
/// `check` refuses, as one with a locked component among the targets, is left out and named.
pub(super) fn matched(
    p: &Params,
    font: &Font,
    t: &Targets,
    check: impl Fn(&Targets, &ResolvedTargets<'_>) -> Result<()>,
) -> Result<(Option<Plan>, Vec<Targets>)> {
    let Some(mut plan) = Plan::of(font, p, t)? else { return Ok((None, Vec::new())) };
    let of_layers = plan.targets(t);
    plan.leave_out(font, |layer| {
        let at = of_layers.iter().find(|at| at.layer.as_ref() == Some(&layer.id))?;
        match at.resolve(font).and_then(|r| check(at, &r)) {
            Ok(()) => None,
            Err(EngineError::BadParams { message, .. }) => Some(message),
            Err(other) => Some(other.to_string()),
        }
    });
    let targets = plan.targets(t);
    Ok((Some(plan), targets))
}

/// Takes the components `moved` of the layer `t` names, which a change has just placed, out of automatic alignment when
/// it would put one of them elsewhere. They go together, so that the layer looks as the change left it and keeps its
/// width. Returns `{glyph, layer, components}` for the reply, `None` when they all go on being placed.
pub(super) fn leave_where_put(font: &mut Font, t: &Targets, moved: &BTreeSet<usize>) -> Result<Option<Value>> {
    if t.side != LayerSide::Foreground || moved.is_empty() {
        return Ok(None);
    }
    let (layer, freed) = {
        let r = t.resolve(font)?;
        // The transform commands hand over no session: a mark that only the document's glyph data names is not known here.
        let data = crate::glyph_data::builtin()?;
        // A layer that cannot be laid out is not placed again either.
        let placed = aligned_placement(font, &data, &t.glyph, &r.layer.id).unwrap_or_default();
        let at = |m: Affine| m * Point::ZERO;
        let elsewhere = placed.iter().filter(|a| moved.contains(&a.shape)).any(
            |a| matches!(r.parts.shapes.get(a.shape), Some(Shape::Component(c)) if at(c.affine()).distance(at(a.transform.affine())) > SAME_PLACE),
        );
        let freed: Vec<usize> = placed.iter().map(|a| a.shape).filter(|shape| elsewhere && moved.contains(shape)).collect();
        (r.layer.id.clone(), freed)
    };
    if freed.is_empty() {
        return Ok(None);
    }
    t.edit_layer(font, |l| {
        crate::stated_placement::alignment_chosen(l);
        for &i in &freed {
            if let Some(Shape::Component(c)) = l.shapes.get_mut(i) {
                c.info.alignment = Alignment::Disabled;
            }
        }
        Ok(())
    })?;
    Ok(Some(json!({ "glyph": t.glyph, "layer": layer, "components": freed })))
}

/// Adds `freed`, the entries of [`leave_where_put`], to a reply when there are any.
pub(super) fn report_freed(reply: &mut Value, freed: &[Value]) {
    if let Some(out) = reply.as_object_mut().filter(|_| !freed.is_empty()) {
        out.insert("freed".into(), json!(freed));
    }
}
