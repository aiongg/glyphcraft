//! Part of `cmd::instances`: what more than one area uses of it.

use std::collections::{HashMap, HashSet};

use glyphcraft_model::axes::mapping;
use glyphcraft_model::{Axes, Font, Instance};

use super::*;
use crate::params::kind;

/// The style name of a new instance.
pub const DEFAULT_STYLE_NAME: &str = "Regular";

/// Two coordinates closer than this, in design units, are the same place on an axis.
const SAME_PLACE: f64 = 1e-5;

/// Whether an export entry is one static font, and no setting for a variable one.
pub fn is_static(inst: &Instance) -> bool {
    inst.kind.as_deref() != Some("variable")
}

/// The order static instances stand in: those that differ in weight alone rise in weight, since some applications show a
/// family in stored order (`check.variations.instancesInOrder`). A new instance and Clean Up Instances both go by it.
pub struct WeightOrder {
    /// The weight axis, by its place among `axes`.
    weight: usize,
    axes: Axes,
    /// The design values of the axis fall while the weights rise.
    falls: bool,
}

impl WeightOrder {
    /// The order in `font`, `None` without a weight axis. An axis without a map of its own takes its map from the
    /// instances, so all of them have to be in the font.
    pub fn of(font: &Font) -> Option<Self> {
        let weight = font.axes.iter().position(|a| a.tag == "wght")?;
        let map = mapping(font, weight);
        let falls = map.pairs().first().zip(map.pairs().last()).is_some_and(|(light, heavy)| heavy.1 < light.1);
        Some(Self { weight, axes: font.axes.clone(), falls })
    }

    /// A number that rises with the weight of `inst`.
    fn weight_of(&self, inst: &Instance) -> f64 {
        let at = inst.location.design(&self.axes, self.weight);
        if self.falls { -at } else { at }
    }

    fn differ_in_weight_alone(&self, a: &Instance, b: &Instance) -> bool {
        let apart = |i: usize| (a.location.design(&self.axes, i) - b.location.design(&self.axes, i)).abs();
        (0..self.axes.len()).all(|i| i == self.weight || apart(i) < SAME_PLACE)
    }

    /// The index `new` goes to in `list`: behind the last of its line that is not heavier, else before the first of the
    /// line, and to the end when nothing differs from it in weight alone.
    pub fn place(&self, list: &[Instance], new: &Instance) -> usize {
        let beside = list.iter().enumerate().filter(|(_, i)| is_static(i) && self.differ_in_weight_alone(i, new));
        let line: Vec<(usize, f64)> = beside.map(|(n, i)| (n, self.weight_of(i))).collect();
        let own = self.weight_of(new);
        let behind = line.iter().rfind(|(_, weight)| *weight <= own).map(|(n, _)| n.saturating_add(1));
        behind.or_else(|| line.first().map(|(n, _)| *n)).unwrap_or(list.len())
    }

    /// The static instances `list` in order: the ones that differ in weight alone share out the places they have by
    /// weight, and those of one weight keep their order.
    pub fn sorted(&self, list: &[Instance]) -> Vec<Instance> {
        let mut out = list.to_vec();
        let mut left: Vec<(usize, &Instance)> = list.iter().enumerate().collect();
        while let Some((_, first)) = left.first().copied() {
            let (line, others): (Vec<_>, Vec<_>) = left.into_iter().partition(|(_, i)| self.differ_in_weight_alone(first, i));
            left = others;
            let mut by_weight: Vec<&Instance> = line.iter().map(|(_, i)| *i).collect();
            by_weight.sort_by(|a, b| self.weight_of(a).total_cmp(&self.weight_of(b)));
            for ((n, _), inst) in line.iter().zip(by_weight) {
                if let Some(slot) = out.get_mut(*n) {
                    *slot = inst.clone();
                }
            }
        }
        out
    }
}

/// The first of `name copy`, `name copy 2`… that is not in `taken`, at most `limit` bytes long; `numbers` holds where to go on
/// for a name already copied.
pub fn copy_name(name: &str, limit: usize, taken: &mut HashSet<String>, numbers: &mut HashMap<String, usize>) -> String {
    let name = if name.is_empty() { DEFAULT_STYLE_NAME } else { name };
    // Room for the suffix within the limit.
    let mut end = name.len().min(limit.saturating_sub(32));
    while !name.is_char_boundary(end) {
        end = end.saturating_sub(1);
    }
    let base = name.get(..end).unwrap_or(name);
    let number = numbers.entry(base.to_string()).or_insert(1);
    loop {
        let candidate = if *number == 1 { format!("{base} copy") } else { format!("{base} copy {number}") };
        *number = number.saturating_add(1);
        if taken.insert(candidate.clone()) {
            return candidate;
        }
    }
}
