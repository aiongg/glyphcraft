// Nothing reads a source by path in the browser, so most of this is unused there.
//! Part of `cmd::instance::source`: what more than one area uses of it.
#![cfg_attr(target_arch = "wasm32", allow(dead_code, unused_imports))]

use glyphcraft_interp::Designspace;
use glyphcraft_model::plist::Value as PValue;
use glyphcraft_model::plist::xml;
use glyphcraft_model::{Family, Font, Shape, SourceFormat};

/// Why a designspace without `<axes>` cannot be built as fontmake builds it; `None` when it can,
/// or when the font is not such a designspace.
///
/// fontTools' reader fails on the first `<location>` it reads ("No axes defined"): one in a
/// location label, a source, an instance, or an instance's glyph or glyph master. Without axes
/// those locations cannot be read. A document without axes and without any location loads, with
/// every source at one location: its sources can be built one by one, but interpolating
/// (`interpolates`) between two or more of them fails ("Locations must be unique"); a single
/// source is its own instance.
///
/// A font without a kept document states a location when `unkept_states_location`: a source
/// file just read always keeps its document, while a font saved as a designspace from another
/// format has none, and its sources state no location for fontTools to refuse.
pub fn without_axes(font: &Font, interpolates: bool, unkept_states_location: bool) -> Option<String> {
    if font.source.format != SourceFormat::Designspace || !font.axes.is_empty() {
        return None;
    }
    let document = font.extra.get(Family::Designspace, "document").and_then(PValue::as_str);
    let states_location = match document.map(xml::parse) {
        Some(Ok(doc)) => states_a_location(&doc.root),
        Some(Err(_)) => true,
        None => unkept_states_location,
    };
    if states_location {
        return Some("the designspace defines no axes, so its sources have no locations to interpolate between".into());
    }
    let sources = font.masters.len();
    (interpolates && sources > 1).then(|| {
        format!("the designspace defines no axes, so its {sources} sources sit at one location and no instance can be interpolated between them")
    })
}

/// Does the designspace `root` have a `<location>` where fontTools' reader reads one?
fn states_a_location(root: &xml::Element) -> bool {
    fn children<'a>(e: &'a xml::Element, list: &str, item: &'a str) -> impl Iterator<Item = &'a xml::Element> {
        e.child(list).into_iter().flat_map(move |l| l.elements().filter(move |c| c.name() == item))
    }
    let instances = || children(root, "instances", "instance");
    let glyphs = || instances().flat_map(|i| children(i, "glyphs", "glyph"));
    let mut places = children(root, "labels", "label")
        .chain(children(root, "sources", "source"))
        .chain(instances())
        .chain(glyphs())
        .chain(glyphs().flat_map(|g| children(g, "masters", "master")));
    places.any(|e| e.child("location").is_some())
}
