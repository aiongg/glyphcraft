//! The top-level `<labels>` of a designspace (format 5): names for places in the design space,
//! which become `STAT` format 4 values. The element layout follows fontTools' `designspaceLib`
//! (MIT).

use glyphcraft_model::{LocationLabel, MAX_LOCATION_LABELS};
use glyphcraft_plist::xml::{Element, Node as XNode};

use super::axes::{flag, lang_elements, lang_names};
use super::{AxisInfo, append_child, int_or_float, number};
use crate::Result;

/// One `<label>`; `None` for one without a name, or with a dimension that has no user value or
/// names no axis. The writer leaves such an element where it is.
fn read_one(el: &Element, axes: &[AxisInfo]) -> Result<Option<LocationLabel>> {
    let Some(name) = el.attr("name") else { return Ok(None) };
    let mut location: Vec<(String, f64)> = Vec::new();
    for d in el.child("location").into_iter().flat_map(Element::elements).filter(|e| e.name() == "dimension") {
        let axis = d.attr("name").and_then(|n| axes.iter().find(|a| a.name == n));
        let (Some(axis), Some(value)) = (axis, number(d, "uservalue")?) else { return Ok(None) };
        location.retain(|(t, _)| *t != axis.tag);
        location.push((axis.tag.clone(), value));
    }
    Ok(Some(LocationLabel {
        name: name.to_string(),
        location,
        elidable: flag(el, "elidable"),
        older_sibling: flag(el, "oldersibling"),
        names: lang_names(el),
    }))
}

pub(super) fn read(root: &Element, axes: &[AxisInfo]) -> Result<Vec<LocationLabel>> {
    let mut out = Vec::new();
    for el in root.child("labels").into_iter().flat_map(Element::elements).filter(|e| e.name() == "label") {
        if out.len() >= MAX_LOCATION_LABELS {
            break;
        }
        out.extend(read_one(el, axes)?);
    }
    Ok(out)
}

/// A new `<label>` element. A value on an axis the document does not have is left out.
fn element(label: &LocationLabel, axes: &[AxisInfo]) -> Element {
    let mut el = Element::new("label").with_attr("name", &label.name);
    if label.elidable {
        el.set_attr("elidable", "true");
    }
    if label.older_sibling {
        el.set_attr("oldersibling", "true");
    }
    for n in lang_elements(&label.names) {
        el = el.with_child(n);
    }
    let mut location = Element::new("location");
    for (tag, value) in &label.location {
        if let Some(a) = axes.iter().find(|a| a.tag == *tag) {
            location = location.with_child(Element::new("dimension").with_attr("name", &a.name).with_attr("uservalue", int_or_float(*value)));
        }
    }
    el.with_child(location)
}

/// The `<labels>` element of a new document.
pub(super) fn new_element(labels: &[LocationLabel], axes: &[AxisInfo]) -> Option<Element> {
    if labels.is_empty() {
        return None;
    }
    let mut el = Element::new("labels");
    for l in labels {
        el.children.push(XNode::Element(element(l, axes)));
    }
    Some(el)
}

/// The `<labels>` element that says `labels`, keeping the elements of `kept` that still do and the
/// ones that were not read. `None` when nothing is left.
pub(super) fn patched(kept: Option<&Element>, labels: &[LocationLabel], axes: &[AxisInfo], unit: &str) -> Result<Option<Element>> {
    let mut read = Vec::new();
    let mut unread = Vec::new();
    for el in kept.into_iter().flat_map(Element::elements) {
        match if el.name() == "label" { read_one(el, axes)? } else { None } {
            Some(label) => read.push((label, el.clone())),
            None => unread.push(el.clone()),
        }
    }
    let mut out = Element::new("labels");
    for l in labels {
        let child = read.iter().find(|(was, _)| was == l).map_or_else(|| element(l, axes), |(_, el)| el.clone());
        append_child(&mut out, child, unit, 1);
    }
    for child in unread {
        append_child(&mut out, child, unit, 1);
    }
    let empty = out.elements().next().is_none();
    Ok((!empty).then_some(out))
}
