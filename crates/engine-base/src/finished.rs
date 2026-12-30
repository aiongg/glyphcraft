//! The font as its styles come out, for what shows the finished font rather than the drawings.
//!
//! Row: `glyph.setSourceActive`.
//!
//! A drawing that is left out of the interpolation is not in a style that stands at its place: that has what the other
//! drawings give there. So has a glyph without a layer for a master. The document keeps the drawing, and whoever draws in it sees it. A view that stands for the finished
//! font reads [`finished`] at a master instead, for the outline, the width and the anchors alike. Between the masters it blends
//! [`Finished::between`], which leaves these drawings out itself. In both, what is built on such a drawing follows the finished
//! one ([`glyphcraft_compile::followers`]). The active document's own views of a place do so by themselves
//! ([`crate::interp_cache::SessionInterpExt`]).

use std::sync::Arc;

use glyphcraft_components::propagate::{needs_layers, pass_part_anchors};
use glyphcraft_interp::Designspace;
use glyphcraft_interp::sources::{set_inactive, source_use};
use glyphcraft_model::alternates::normal_layer;
use glyphcraft_model::glyphdata::GlyphData;
use glyphcraft_model::sources::is_inactive;
use glyphcraft_model::{Font, Glyph, GlyphTable, Layer, Master};

use crate::interp_cache::{InterpCache, parts_read, unblended};

/// A font, and what [`finished`] makes of it. After an edit the next one is made from it ([`Finished::of`]).
#[derive(Clone, Debug)]
pub struct Finished {
    from: Arc<Font>,
    /// The glyph data that says which glyphs are marks.
    data: Option<Arc<GlyphData>>,
    /// `from` with what is built on a drawing that is left out or missing in its finished place.
    between: Arc<Font>,
    font: Option<Arc<Font>>,
}

/// `font` with every master drawing that is left out or missing as a style at that place has it, with its anchors and those it
/// takes from smart and pinned components. The layers keep their ids, one that was missing has its master's, and all are left
/// out, so nothing is interpolated from them. A glyph stays as it is where the others do not blend, and color layers always do. A rule of the designspace swaps no glyph for
/// another one here. `None` when that changes nothing.
pub fn finished(font: &Arc<Font>, data: Option<&Arc<GlyphData>>) -> Option<Arc<Font>> {
    Finished::of(font, data, None).font
}

impl Finished {
    /// [`finished`] of `font`. A glyph that is still as it was in the font of `before`, with all it is made of, is taken from there.
    pub fn of(font: &Arc<Font>, data: Option<&Arc<GlyphData>>, before: Option<&Finished>) -> Finished {
        let itself = Finished { from: Arc::clone(font), data: data.cloned(), between: Arc::clone(font), font: None };
        let masters: Vec<&Master> = font.masters.iter().filter(|m| m.own_layer().is_none() && !font.gives_only_glyphs(m)).collect();
        let lacks = |glyph: &Glyph, master: &Master| normal_layer(glyph, &master.id).is_none();
        let incomplete = |glyph: &Glyph| glyph.layers.iter().any(is_inactive) || masters.iter().any(|master| lacks(glyph, master));
        if font.axes.is_empty() || !font.glyphs.iter().any(|glyph| incomplete(glyph)) {
            return itself;
        }
        let Ok(space) = Designspace::new(font) else { return itself };
        let before = before.filter(|before| before.goes_for(font, data));
        let itself =
            Finished { between: with_followers(font, data, before.map(|before| &*before.between)).unwrap_or_else(|| Arc::clone(font)), ..itself };
        let from = Arc::clone(&itself.between);
        let font = &from;
        let mut glyphs: Vec<Arc<Glyph>> = font.glyphs.iter().cloned().collect();
        let mut changed = !Arc::ptr_eq(font, &itself.from);
        // The place of each glyph to draw where a drawing is left out or missing, and the layers of it that are left out.
        let mut open: Vec<(usize, Vec<&str>)> = Vec::new();
        for (nth, (glyph, slot)) in font.glyphs.iter().zip(&mut glyphs).enumerate() {
            if !incomplete(glyph) {
                continue;
            }
            if let Some(kept) = before.and_then(|before| before.kept(font, glyph)) {
                changed |= !Arc::ptr_eq(kept, glyph);
                *slot = Arc::clone(kept);
                continue;
            }
            let out = |layer: &&Layer| source_use(font, &space, glyph, layer).is_some_and(|used| !used.active);
            open.push((nth, glyph.layers.iter().filter(out).map(|layer| layer.id.as_str()).collect()));
        }
        let from = with_passed_anchors(font, data, &open);
        let mut blends = InterpCache::new();
        for master in font.masters.iter() {
            for (nth, layers) in &open {
                let Some(glyph) = font.glyphs.as_arcs().get(*nth) else { continue };
                let own = normal_layer(glyph, &master.id).map(|layer| layer.id.as_str());
                let to_draw = match own {
                    Some(id) => layers.contains(&id),
                    None => masters.iter().any(|m| m.id == master.id),
                };
                if !to_draw {
                    continue;
                }
                let Some(new) = drawn_at(&mut blends, &from, master, &glyph.name) else { continue };
                let Some(drawn) = glyphs.get_mut(*nth).map(Arc::make_mut) else { continue };
                match own {
                    Some(id) => {
                        let Some(layer) = drawn.layers.iter_mut().find(|layer| layer.id == id) else { continue };
                        redraw(layer, new);
                    }
                    None => {
                        let mut layer = Layer { id: master.id.clone(), master: master.id.clone(), ..new };
                        set_inactive(&mut layer, true);
                        drawn.layers.push(layer);
                    }
                }
                changed = true;
            }
        }
        if !changed {
            return itself;
        }
        Finished { font: Some(Arc::new(Font { glyphs: GlyphTable::from_glyphs(glyphs), ..Font::clone(font) })), ..itself }
    }

    /// What is made of a font that is finished: it stays as it is.
    pub fn itself(font: &Arc<Font>) -> Finished {
        Finished { from: Arc::clone(font), data: None, between: Arc::clone(font), font: None }
    }

    /// The finished font; `None` where that is the font itself.
    pub fn font(&self) -> Option<&Arc<Font>> {
        self.font.as_ref()
    }

    /// The font to blend for a place between the masters: the document with what is built on a left-out or missing drawing in its
    /// finished place. The left-out drawings are in it with their mark.
    pub fn between(&self) -> &Arc<Font> {
        &self.between
    }

    /// The font to show at a master.
    pub fn shown(&self) -> &Arc<Font> {
        self.font.as_ref().unwrap_or(&self.between)
    }

    /// Whether all that a glyph is interpolated by, beside the glyphs, is in `font` as it was.
    fn goes_for(&self, font: &Font, data: Option<&Arc<GlyphData>>) -> bool {
        let from = &self.from;
        from.axes.shares(&font.axes)
            && from.metrics.shares(&font.metrics)
            && from.units_per_em == font.units_per_em
            && Arc::ptr_eq(&from.masters, &font.masters)
            && Arc::ptr_eq(&from.instances, &font.instances)
            && Arc::ptr_eq(&from.info, &font.info)
            && Arc::ptr_eq(&from.files, &font.files)
            && Arc::ptr_eq(&from.extra, &font.extra)
            && self.data.as_ref().map(Arc::as_ptr) == data.map(Arc::as_ptr)
    }

    /// The finished `glyph` of `font`, when that is still as it was with every glyph it is made of.
    fn kept(&self, font: &Font, glyph: &Glyph) -> Option<&Arc<Glyph>> {
        let same = |name: &String| match (font.glyph(name), self.between.glyph(name)) {
            (Some(now), Some(then)) => Arc::ptr_eq(now, then),
            (now, then) => now.is_none() && then.is_none(),
        };
        if !parts_read(font, std::slice::from_ref(&glyph.name)).iter().all(same) {
            return None;
        }
        self.shown().glyph(&glyph.name)
    }
}

/// `font` with what follows its left-out and missing drawings; `None` when nothing does. A glyph that is as it was in `before`
/// is taken from there, so that what is made of it is still known.
pub(crate) fn with_followers(font: &Font, data: Option<&Arc<GlyphData>>, before: Option<&Font>) -> Option<Arc<Font>> {
    let mut made = glyphcraft_compile::followers::of(font, data)?;
    if let Some(before) = before {
        let same = |old: &Arc<Glyph>, glyph: &Arc<Glyph>| Arc::ptr_eq(old, glyph) || old == glyph;
        let known = |glyph: &Arc<Glyph>| before.glyph(&glyph.name).filter(|old| same(old, glyph)).unwrap_or(glyph).clone();
        made.glyphs = GlyphTable::from_glyphs(made.glyphs.iter().map(known).collect());
    }
    Some(Arc::new(made))
}

/// `font` with the anchors of smart and pinned components stored in the glyphs of `open`: a drawing between the masters has
/// such a component as paths.
fn with_passed_anchors(font: &Arc<Font>, data: Option<&Arc<GlyphData>>, open: &[(usize, Vec<&str>)]) -> Arc<Font> {
    let glyphs = open.iter().filter_map(|(nth, _)| font.glyphs.as_arcs().get(*nth));
    let hosts: Vec<String> = glyphs.filter(|glyph| needs_layers(font, glyph)).map(|glyph| glyph.name.clone()).collect();
    if hosts.is_empty() {
        return Arc::clone(font);
    }
    let mut passed = Font::clone(font);
    pass_part_anchors(font, data.map(|data| &**data), &mut passed, &hosts);
    Arc::new(passed)
}

/// The glyph `name` as a style at the place of `master` has it; `None` when it or a part of it cannot be made there. It is
/// asked for by itself: beside another glyph a rule could swap the two.
fn drawn_at(blends: &mut InterpCache, font: &Arc<Font>, master: &Master, name: &str) -> Option<Layer> {
    let place: Vec<f64> = (0..font.axes.len()).map(|i| master.location.design(&font.axes, i)).collect();
    let view = blends.location_drawings(font, 0, &place, &[name.to_string()]).ok()?;
    if unblended(font, Some(&*view), &name.into()).is_some() {
        return None;
    }
    view.glyph(name)?.layer(&view.masters.first()?.id).cloned()
}

/// Puts the drawing `new` into `layer`, which stays the layer it is, left out like before.
fn redraw(layer: &mut Layer, new: Layer) {
    let old = std::mem::replace(layer, new);
    (layer.id, layer.master) = (old.id, old.master);
    let (now, was) = (&mut *layer.info, &*old.info);
    now.name.clone_from(&was.name);
    now.attrs.clone_from(&was.attrs);
    set_inactive(layer, true);
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::indexing_slicing)]

    use glyphcraft_model::{Anchor, Axis, Component, PerAxis, Shape};

    use super::*;

    /// e, 500, 540 and 900 wide in Thin, Mid and Black with an anchor in the middle, a glyph made of it and one beside them. Black
    /// of e is left out.
    fn font() -> Font {
        let mut font = Font::new("Left out");
        font.axes = vec![Axis { name: "Weight".into(), tag: "wght".into(), ..Axis::default() }].into();
        let master = |id: &str, at: f64| Master { id: id.into(), name: id.into(), location: PerAxis::as_read(vec![at]), ..Master::default() };
        font.masters = Arc::new(vec![master("thin", 100.0), master("mid", 500.0), master("black", 900.0)]);
        let (mut e, mut accented, mut beside) = (Glyph::new("e"), Glyph::new("eacute"), Glyph::new("o"));
        for (id, width) in [("thin", 500.0), ("mid", 540.0), ("black", 900.0)] {
            let mut layer = Layer::new(id, width);
            layer.anchors.push(Anchor::new("top", width / 2.0, 500.0));
            set_inactive(&mut layer, id == "black");
            e.layers.push(layer);
            let mut layer = Layer::new(id, width);
            layer.shapes.push(Shape::Component(Component::new("e", 0.0, 0.0)));
            accented.layers.push(layer);
            beside.layers.push(Layer::new(id, width));
        }
        font.glyphs = GlyphTable::from_glyphs([e, accented, beside].map(Arc::new).to_vec());
        font
    }

    #[test]
    fn a_left_out_drawing_gives_way_with_its_width_and_its_anchors() {
        let font = Arc::new(font());
        let made = finished(&font, None).unwrap();
        let black = made.glyph("e").unwrap().layer("black").unwrap();
        assert_eq!((black.width, black.anchors[0].x), (580.0, 290.0));
        assert_eq!(made.glyph("eacute").unwrap().layer("black").unwrap().width, 580.0);
        assert_eq!(font.glyph("eacute").unwrap().layer("black").unwrap().width, 900.0);
        assert!(finished(&made, None).is_some_and(|again| again.glyph("e") == made.glyph("e")), "a finished font stays as it is");
    }

    /// The accent stands over the middle of e as that is drawn, at Black and on the way there.
    #[test]
    fn an_accented_letter_follows_its_finished_base() {
        let mut font = font();
        let mut acute = Glyph::new("acutecomb");
        for (id, middle) in [("thin", 40.0), ("mid", 50.0), ("black", 60.0)] {
            let mut layer = Layer::new(id, 120.0);
            layer.anchors.push(Anchor::new("_top", middle, 500.0));
            acute.layers.push(layer);
        }
        font.glyphs.push(acute);
        for (layer, x) in font.glyph_mut("eacute").unwrap().layers.iter_mut().zip([210.0, 220.0, 390.0]) {
            layer.shapes.push(Shape::Component(Component::new("acutecomb", x, 0.0)));
        }
        let seen = |layer: &Layer| match layer.shapes.get(1) {
            Some(Shape::Component(c)) => (layer.width, c.affine().as_coeffs()[4]),
            _ => (layer.width, f64::NAN),
        };
        let made = Finished::of(&Arc::new(font), None, None);
        assert_eq!(seen(made.shown().glyph("eacute").unwrap().layer("black").unwrap()), (580.0, 230.0));
        let mut blends = InterpCache::new();
        let view = blends.location_drawings(made.between(), 0, &[700.0], &["eacute".to_string()]).unwrap();
        assert_eq!(seen(&view.glyph("eacute").unwrap().layers[0]), (560.0, 225.0));
    }

    /// A style at Black draws a glyph without a layer there from the others, so the page does too.
    #[test]
    fn a_glyph_without_a_layer_at_a_master_is_drawn_from_the_others() {
        let mut font = font();
        font.glyph_mut("e").unwrap().layers.retain(|layer| layer.id != "black");
        let font = Arc::new(font);
        let made = finished(&font, None).unwrap();
        let black = made.glyph("e").unwrap().layer("black").unwrap();
        assert_eq!((black.width, black.anchors[0].x, is_inactive(black)), (580.0, 290.0, true));
        assert!(finished(&made, None).is_some_and(|again| again.glyph("e") == made.glyph("e")), "a finished font stays as it is");
    }

    /// An edit makes only those glyphs again that it reaches.
    #[test]
    fn a_glyph_is_made_again_when_one_of_its_drawings_changed() {
        let font = Arc::new(font());
        let first = Finished::of(&font, None, None);
        let e = |finished: &Finished| Arc::clone(finished.font().unwrap().glyph("e").unwrap());
        let mut other = Font::clone(&font);
        other.glyph_mut("o").unwrap().layers[0].width = 1.0;
        let second = Finished::of(&Arc::new(other), None, Some(&first));
        assert!(Arc::ptr_eq(&e(&first), &e(&second)));
        assert_eq!(second.font().unwrap().glyph("o").unwrap().layers[0].width, 1.0);
        let mut own = Font::clone(&font);
        own.glyph_mut("e").unwrap().layers[1].width = 560.0;
        let third = Finished::of(&Arc::new(own), None, Some(&second));
        assert_eq!(e(&third).layer("black").unwrap().width, 620.0);
        let mut back = Font::clone(&font);
        set_inactive(&mut back.glyph_mut("e").unwrap().layers[2], false);
        assert!(Finished::of(&Arc::new(back), None, Some(&third)).font().is_none());
    }
}
