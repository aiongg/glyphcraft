//! Layers to draw on beside the drawing of a glyph. Such a layer is a backup layer that says so in its user data: every
//! source format keeps it with its glyph and no export writes it.

pub use glyphcraft_model::backgrounds::{DRAWING_GROUP, DRAWING_LAYER};

use glyphcraft_model::backgrounds::{BACKGROUND_NAME, SHAPE_NAME};
use glyphcraft_model::plist::{Str, Value as Stored};
use glyphcraft_model::{AxisRule, Font, Glyph, Layer, PerAxis};
use serde_json::{Value, json};

use super::layers::{MAX_LAYERS, layer_name, new_layer_id};
use super::*;
use crate::params::{Params, TargetKind};
use crate::stated_placement::Copies;

/// Most bytes in a group name.
const MAX_NAME: usize = 255;

/// Whether `layer` is one to draw on, not a kept version of the drawing.
pub fn is_drawing_layer(layer: &Layer) -> bool {
    layer.is_background_layer()
}

/// The group `layer` is in.
pub fn drawing_group(layer: &Layer) -> Option<&str> {
    layer.info.user_data.get(DRAWING_GROUP).and_then(|v| v.as_str())
}

pub fn specs() -> Vec<CommandSpec> {
    vec![
        cmd!(
            "layers.addDrawingLayer",
            "New Background",
            [],
            None,
            "{glyph: name, master?: id (default: the first master), allMasters?: bool (default: false), name?: string (default: Background, Background 2 and so on)} add an empty background behind the drawings of the master, or behind those of all masters. It is a layer of its own; the background a layer holds itself is another one. No export writes it; the source formats keep it → {glyph, layer: id, name}",
            has_doc,
            add
        )
        .targets(&[TargetKind::Glyphs]),
        cmd!(
            "layers.moveBackground",
            "Move Background",
            [],
            None,
            "{glyph: name, layer: id, side?: \"background\" (the background the layer holds itself; left out: `layer` is a background), master?: id | allMasters?: true, copy?: bool (default: false), at?: number (with `master`: its place among the backgrounds of that master as they are listed, 0 the topmost, where the one the layer holds itself is the first; left out: the last)} put a background behind the drawings of another master or behind those of all masters, or a copy of it there. The background of `side` becomes a layer of its own → {glyph, layer: id of the background, name}",
            has_doc,
            place
        )
        .targets(&[TargetKind::Glyphs]),
        cmd!(
            "layers.nameShape",
            "Rename Alternate Shape",
            [],
            None,
            "{glyph: name, layer: id, name: string (at most 255 bytes, no control characters; empty removes the name)} name the shape that `layer` draws, in every master: all layers with the same axis rules, or the master layers for a layer without any → {glyph, layers: [ids], name: string | null}",
            has_doc,
            name_shape
        )
        .targets(&[TargetKind::Layer]),
        cmd!(
            "layers.setDrawingGroup",
            "Group Layers",
            [],
            None,
            "{glyph: name, layers: [ids], group?: string (left out: in no group)} put layers to draw on into a group. A group is there while a layer is in it → {glyph, layers}",
            has_doc,
            group
        )
        .targets(&[TargetKind::Glyphs]),
    ]
    .into_iter()
    .chain(super::file_background::specs())
    .collect()
}

fn drawn<'f>(p: &Params, font: &'f Font, glyph: &str) -> Result<&'f Glyph> {
    let held = font.glyph(glyph).ok_or_else(|| p.bad(format!("there is no glyph `{glyph}`")))?;
    crate::check_unlocked(held)?;
    Ok(held)
}

pub(super) fn has_room(p: &Params, held: &Glyph) -> Result<()> {
    if held.layers.len() >= MAX_LAYERS {
        return Err(p.bad(format!("glyph `{}` has {} layers; at most {MAX_LAYERS} are allowed", held.name, held.layers.len())));
    }
    Ok(())
}

/// The width of the drawing for `master`.
pub(super) fn width_in(p: &Params, held: &Glyph, master: &str) -> Result<f64> {
    Ok(held.layer(master).ok_or_else(|| p.bad(format!("glyph `{}` has no drawing for master `{master}`", held.name)))?.width)
}

/// The names of the backgrounds of `master`, or of all masters without one.
fn names_behind<'g>(glyph: &'g Glyph, master: Option<&'g str>) -> impl Iterator<Item = &'g str> {
    let beside =
        move |l: &&Layer| l.is_background_layer() && if l.is_for_all_masters() { master.is_none() } else { master == Some(l.master.as_str()) };
    let further = glyph.layers.iter().filter(beside).filter_map(|l| l.info.name.as_deref());
    let held = move |l: &&Layer| master == Some(l.master.as_str()) && l.info.background.as_ref().is_some_and(|b| !b.is_empty());
    further.chain(glyph.layers.iter().filter(held).map(|l| l.own_text(BACKGROUND_NAME).unwrap_or("Background")))
}

/// What a copy of the background `name` is called where one of that name lies already: Sketch 2 and so on.
fn copy_name(glyph: &Glyph, master: Option<&str>, name: &str) -> String {
    let taken: std::collections::HashSet<&str> = names_behind(glyph, master).collect();
    if !taken.contains(name) {
        return name.to_owned();
    }
    let number = name.rsplit_once(' ').and_then(|(stem, digits)| Some((stem, digits.parse::<u32>().ok()?)));
    let (stem, from) = number.unwrap_or((name, 1));
    let next =
        (from.saturating_add(1)..).take(taken.len().saturating_add(1)).map(|at| format!("{stem} {at}")).find(|new| !taken.contains(new.as_str()));
    next.unwrap_or_else(|| name.to_owned())
}

/// The next name nobody gave among the backgrounds of `master`, or of all masters without one: Background, then Background 2
/// and so on. The background a layer holds itself goes by the first.
fn next_name(glyph: &Glyph, master: Option<&str>) -> String {
    let number = |name: &str| match name.strip_prefix("Background")? {
        "" => Some(1),
        rest => rest.strip_prefix(' ')?.parse::<u32>().ok(),
    };
    let last = names_behind(glyph, master).filter_map(number).max();
    last.map_or_else(|| "Background".to_owned(), |last| format!("Background {}", last.saturating_add(1)))
}

/// Whether `layer` is a background of `master` that was given the first name.
fn named_first(layer: &Layer, master: &str) -> bool {
    layer.master == master && layer.is_background_layer() && !layer.is_for_all_masters() && layer.info.name.as_deref() == Some("Background")
}

/// Puts `layer` after the others of its master.
pub(super) fn append(glyph: &mut Glyph, layer: Layer) {
    let at = glyph.layers.iter().rposition(|l| l.master == layer.master).map_or(glyph.layers.len(), |i| i.saturating_add(1));
    glyph.layers.insert(at.min(glyph.layers.len()), layer);
}

fn add(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("layers.addDrawingLayer", v)?;
    let font = s.font()?;
    let master = match p.opt_str("master")? {
        Some(id) => font.master(id).map_err(|_| p.bad(format!("there is no master `{id}`")))?.id.clone(),
        None => font.default_master()?.id.clone(),
    };
    let for_all = p.bool_or("allMasters", false)?;
    let glyph = p.str("glyph")?.to_string();
    let held = drawn(&p, font, &glyph)?;
    has_room(&p, held)?;
    let name = layer_name(&p, "name")?.unwrap_or_else(|| next_name(held, (!for_all).then_some(master.as_str())));
    let width = width_in(&p, held, &master)?;
    let id = new_layer_id(&format!("{glyph}|{master}|draw|{}", held.layers.len()), |id| held.layers.iter().any(|l| l.id == id))
        .ok_or_else(|| p.bad("could not find a free layer id"))?;
    s.edit("New Background", |font| {
        let mut g = font.glyph_mut(&glyph)?;
        let mut layer = Layer::new(master.clone(), width);
        layer.id = id.clone();
        layer.info.name = Some(name.clone());
        layer.info.visible = true;
        layer.make_background(for_all);
        append(&mut g, layer);
        Ok(())
    })?;
    Ok(json!({"glyph": glyph, "layer": id, "name": name}))
}

fn place(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("layers.moveBackground", v)?;
    let font = s.font()?;
    let glyph = p.str("glyph")?.to_string();
    let from = p.str("layer")?.to_string();
    let copies = p.bool_or("copy", false)?;
    let held = drawn(&p, font, &glyph)?;
    let missing = || p.bad(format!("glyph `{glyph}` has no layer `{from}`"));
    let source = held.layers.iter().find(|l| l.id == from).ok_or_else(missing)?;
    let own = match p.opt_str("side")? {
        None => false,
        Some("background") => true,
        Some(side) => return Err(p.bad(format!("`side` must be \"background\", got \"{side}\""))),
    };
    let (master, for_all) = match (p.opt_str("master")?, p.bool_or("allMasters", false)?) {
        (Some(id), false) => (font.master(id).map_err(|_| p.bad(format!("there is no master `{id}`")))?.id.clone(), false),
        (None, true) => (source.master.clone(), true),
        _ => return Err(p.bad("takes either `master` or `allMasters`")),
    };
    let width = width_in(&p, held, &master)?;
    let empty = || p.bad(format!("layer `{from}` of glyph `{glyph}` has no background"));
    if own {
        source.info.background.as_ref().filter(|b| !b.is_empty()).ok_or_else(empty)?;
    } else if !source.is_background_layer() {
        return Err(p.bad(format!("layer `{from}` of glyph `{glyph}` is not a background")));
    }
    let at_place = p.opt_int("at", 0, i64::try_from(MAX_LAYERS).unwrap_or(i64::MAX))?.and_then(|n| usize::try_from(n).ok());
    if at_place.is_some() && (for_all || copies) {
        return Err(p.bad("`at` goes with `master`, without `copy`"));
    }
    // The background the master holds itself is listed first. It becomes a layer of its own too when another goes above it.
    let holds = held.layers.iter().any(|l| l.id == master && l.info.background.as_ref().is_some_and(|b| !b.is_empty()));
    let under = (at_place == Some(0) && holds && !(own && from == master)).then(|| {
        has_room(&p, held)?;
        let id = new_layer_id(&format!("{glyph}|{master}|held|{}", held.layers.len()), |id| held.layers.iter().any(|l| l.id == id))
            .ok_or_else(|| p.bad("could not find a free layer id"))?;
        let own = held.layers.iter().find(|l| l.id == master).and_then(|l| l.own_text(BACKGROUND_NAME));
        Ok::<_, crate::EngineError>((id, own.map_or_else(|| "Background".to_owned(), str::to_owned)))
    });
    let under = under.transpose()?;
    let behind = (!for_all).then_some(master.as_str());
    let name = match source.info.name.as_deref().filter(|_| !own).or_else(|| source.own_text(BACKGROUND_NAME).filter(|_| own)) {
        Some(name) if copies => copy_name(held, behind, name),
        Some(name) => name.to_owned(),
        // The unnamed one a master holds keeps its name when it changes its place behind that master.
        None if own && !copies && behind == Some(from.as_str()) && !held.layers.iter().any(|l| named_first(l, &from)) => "Background".to_owned(),
        None => next_name(held, behind),
    };
    let id = if own || copies {
        has_room(&p, held)?;
        new_layer_id(&format!("{glyph}|{from}|{master}|behind|{}", held.layers.len()), |id| held.layers.iter().any(|l| l.id == id))
            .ok_or_else(|| p.bad("could not find a free layer id"))?
    } else {
        from.clone()
    };
    let data = s.glyph_data()?;
    s.edit(if copies { "Copy Background" } else { "Move Background" }, |font| {
        let mut held = Copies::new(font, font, &data);
        let mut g = font.glyph_mut(&glyph)?;
        let at = g.layers.iter().position(|l| l.id == from).ok_or_else(missing)?;
        let source = g.layers.get_mut(at).ok_or_else(missing)?;
        let mut layer = if own {
            let background = if copies { source.info.background.clone() } else { source.info.background.take() };
            if !copies {
                source.set_own_text(BACKGROUND_NAME, None);
            }
            let mut layer = glyphcraft_io_ufo::ufo::background_on_its_own(background.ok_or_else(empty)?, &master);
            layer.info.visible = true;
            if copies {
                layer.forget_ids();
            }
            layer
        } else if copies {
            let mut layer = source.clone();
            held.place(&glyph, [&*source], &mut layer);
            layer
        } else {
            g.layers.remove(at)
        };
        (layer.id, layer.master, layer.width) = (id.clone(), master.clone(), width);
        layer.info.name = Some(name.clone());
        layer.make_background(for_all);
        let Some(place) = at_place else {
            append(&mut g, layer);
            return Ok(());
        };
        let further = |g: &Glyph, n: usize| {
            let beside = g.layers.iter().enumerate().filter(|(_, l)| l.master == master && l.is_background_layer() && !l.is_for_all_masters());
            beside.map(|(at, _)| at).nth(n)
        };
        let still_held = g.layers.iter().any(|l| l.id == master && l.info.background.as_ref().is_some_and(|b| !b.is_empty()));
        let below = match &under {
            Some((new, name)) => {
                let source = g.layers.iter_mut().find(|l| l.id == master).ok_or_else(missing)?;
                let background = source.info.background.take().ok_or_else(empty)?;
                source.set_own_text(BACKGROUND_NAME, None);
                let mut moved = glyphcraft_io_ufo::ufo::background_on_its_own(background, &master);
                (moved.id, moved.width, moved.info.visible) = (new.clone(), width, true);
                moved.info.name = Some(name.clone());
                moved.make_background(false);
                Some(moved)
            }
            None => None,
        };
        let index = if still_held && under.is_none() { place.saturating_sub(1) } else { place };
        let to = further(&g, index);
        match to {
            Some(to) => {
                g.layers.insert(to, layer);
                if let Some(below) = below {
                    g.layers.insert(to.saturating_add(1), below);
                }
            }
            None => {
                append(&mut g, layer);
                if let Some(below) = below {
                    append(&mut g, below);
                }
            }
        }
        Ok(())
    })?;
    Ok(json!({"glyph": glyph, "layer": id, "name": name}))
}

fn name_shape(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("layers.nameShape", v)?;
    let font = s.font()?;
    let glyph = p.str("glyph")?.to_string();
    let id = p.str("layer")?;
    let name = match p.str("name")? {
        "" => None,
        _ => layer_name(&p, "name")?,
    };
    let held = drawn(&p, font, &glyph)?;
    let of = held.layers.iter().find(|l| l.id == id).ok_or_else(|| p.bad(format!("glyph `{glyph}` has no layer `{id}`")))?;
    // An axis without a rule and one with an open rule are the same.
    let rules = |rules: &PerAxis<AxisRule>| {
        let mut own = rules.in_order(&font.axes).into_owned();
        own.resize(own.len().max(font.axes.len()), AxisRule::default());
        own
    };
    let (range, plain) = (rules(&of.info.attrs.axis_rules), of.info.attrs.axis_rules.is_empty());
    let own = |l: &&Layer| {
        let own = &l.info.attrs.axis_rules;
        if plain { l.is_master_layer() && own.is_empty() } else { !own.is_empty() && rules(own) == range }
    };
    let ids: Vec<String> = held.layers.iter().filter(own).map(|l| l.id.clone()).collect();
    s.edit("Rename Alternate Shape", |font| {
        let mut g = font.glyph_mut(&glyph)?;
        for layer in g.layers.iter_mut().filter(|l| ids.contains(&l.id)) {
            layer.set_own_text(SHAPE_NAME, name.as_deref());
        }
        Ok(())
    })?;
    Ok(json!({"glyph": glyph, "layers": ids, "name": name}))
}

fn group(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("layers.setDrawingGroup", v)?;
    let font = s.font()?;
    let glyph = p.str("glyph")?.to_string();
    let held = font.glyph(&glyph).ok_or_else(|| p.bad(format!("there is no glyph `{glyph}`")))?;
    crate::check_unlocked(held)?;
    let name = p.opt_str("group")?.map(str::to_string);
    if name.as_ref().is_some_and(|n| n.trim().is_empty() || n.len() > MAX_NAME || n.chars().any(char::is_control)) {
        return Err(p.bad(format!("`group` must be a line of at most {MAX_NAME} bytes")));
    }
    let list = p.get("layers").and_then(Value::as_array).ok_or_else(|| p.bad("`layers` is required"))?;
    if list.len() > MAX_LAYERS {
        return Err(p.bad(format!("`layers` has more than {MAX_LAYERS} ids")));
    }
    let ids: Vec<String> = list.iter().filter_map(Value::as_str).map(str::to_string).collect();
    if let Some(id) = ids.iter().find(|id| !held.layers.iter().any(|l| l.id == **id && is_drawing_layer(l))) {
        return Err(p.bad(format!("glyph `{glyph}` has no layer to draw on `{id}`")));
    }
    s.edit("Group Layers", |font| {
        let mut g = font.glyph_mut(&glyph)?;
        for layer in g.layers.iter_mut().filter(|l| ids.contains(&l.id)) {
            match &name {
                Some(name) => layer.info.user_data.0.insert(DRAWING_GROUP, Stored::String(Str::from(name.as_str()))),
                None => {
                    let entries = &mut layer.info.user_data.0;
                    if let Some(at) = entries.entries.iter().position(|(k, _)| k.as_str() == DRAWING_GROUP) {
                        entries.remove_at(at);
                    }
                }
            }
        }
        Ok(())
    })?;
    Ok(json!({"glyph": glyph, "layers": ids}))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::indexing_slicing)]

    use super::*;
    use glyphcraft_engine::Session;

    fn run(s: &mut Session, command: &str, params: Value) -> Value {
        s.execute(command, &params).unwrap_or_else(|error| panic!("{command}: {error}"))
    }

    fn text(v: &Value, key: &str) -> String {
        v[key].as_str().unwrap().to_owned()
    }

    fn glyph(s: &Session) -> Glyph {
        Glyph::clone(s.font().unwrap().glyph("dollar").unwrap())
    }

    /// Two masters with a letter that has an alternate shape.
    fn letter() -> (Session, String, String) {
        let mut s = Session::new();
        s.set_clock(Some(crate::clock::fixed_clock(1_791_460_800)));
        run(&mut s, "file.new", json!({"glyphs": "none"}));
        run(&mut s, "font.axes.add", json!({}));
        run(&mut s, "font.master.add", json!({"axes": {"wght": 100}, "name": "Bold"}));
        run(&mut s, "glyph.newGlyph", json!({"name": "dollar", "unicodes": ["0024"]}));
        let masters: Vec<String> = s.font().unwrap().masters.iter().map(|m| m.id.clone()).collect();
        for (master, width) in masters.iter().zip([50, 90]) {
            for x in [0, 100] {
                run(&mut s, "path.addRectangle", json!({"glyph": "dollar", "layer": master, "x": x, "y": 0, "width": width, "height": 300}));
            }
        }
        let made: Vec<Value> =
            masters.iter().map(|m| run(&mut s, "layers.addBackupLayer", json!({"glyphs": ["dollar"], "master": m}))["layer"].clone()).collect();
        run(&mut s, "layers.setAlternate", json!({"glyph": "dollar", "layers": made, "ranges": {"wght": {"min": 60}}}));
        (s, masters[0].clone(), masters[1].clone())
    }

    /// Puts a background in the layer itself, two more in the light master, one in the bold one and one behind all masters.
    fn with_backgrounds(s: &mut Session, light: &str, bold: &str) -> Vec<String> {
        let g = "dollar";
        run(s, "layers.copyShapes", json!({"glyph": g, "layer": light, "shapes": [0], "to": light, "toSide": "background"}));
        run(s, "layers.rename", json!({"glyph": g, "layer": light, "side": "background", "name": "Scan"}));
        let mut ids = Vec::new();
        // Two of the same name, and two with names that mean something in a UFO.
        for (master, name, for_all) in [
            (light, "Idea", false),
            (light, "Idea", false),
            (bold, "public.background", false),
            (bold, "Everywhere", true),
            (bold, "public.default", false),
        ] {
            let made = run(s, "layers.addDrawingLayer", json!({"glyph": g, "master": master, "name": name, "allMasters": for_all}));
            let id = text(&made, "layer");
            let at = ids.len() * 10;
            run(s, "path.addRectangle", json!({"glyph": g, "layer": id, "x": at, "y": 7, "width": 30, "height": 40}));
            ids.push(id);
        }
        run(s, "path.nameContour", json!({"glyph": g, "layer": ids[1], "path": 0, "name": "Slash"}));
        ids
    }

    /// What a person sees of each layer of a glyph; the ids of masters are not kept by every format.
    fn seen(s: &Session, glyph: &str) -> Vec<String> {
        let font = s.font().unwrap();
        let paths = |shapes: &[glyphcraft_model::Shape]| -> Vec<String> {
            let named = |p: &glyphcraft_model::Path| {
                let name = p.extra.get(glyphcraft_model::Family::Native, glyphcraft_model::fc_keys::CONTOUR_NAME);
                let nodes: Vec<(f64, f64)> = p.nodes.iter().map(|n| (n.x, n.y)).collect();
                format!("{:?} {nodes:?}", name.and_then(|v| v.as_str()))
            };
            shapes.iter().map(|shape| if let glyphcraft_model::Shape::Path(p) = shape { named(p) } else { String::new() }).collect()
        };
        let row = |l: &Layer| {
            let all = l.is_for_all_masters();
            let master = if all { "all" } else { &font.masters.iter().find(|m| m.id == l.master).unwrap().name };
            let kind = if l.is_master_layer() { "master" } else { crate::cmd::layers::kind(l) };
            let name = l.info.name.as_deref().filter(|_| matches!(kind, "background" | "backup"));
            let said = [BACKGROUND_NAME, SHAPE_NAME, glyphcraft_model::backgrounds::KEPT].map(|key| l.own_text(key));
            let behind = l.info.background.as_ref().map(|b| paths(&b.shapes));
            format!("{master} {kind} {name:?} {said:?} {:?} {behind:?}", paths(&l.shapes))
        };
        let mut rows: Vec<String> = font.glyph(glyph).unwrap().layers.iter().map(row).collect();
        rows.sort();
        rows
    }

    /// Names that a source format gives a meaning, or that are made of such a name.
    const MEANINGFUL: [&str; 29] = [
        "Idea",
        "idea",
        "V.background",
        "V",
        "Medium",
        "Medium.background",
        "Medium #1",
        "Regular",
        "Bold",
        "Bold.background",
        "{50}",
        "{50}.background",
        "Half {50}",
        "[60]",
        "Idea [60]",
        "]60]",
        "Color",
        "Color 1",
        "Color *",
        "iColor 64",
        "svg",
        "color.0",
        "foreground",
        "public.default",
        "public.default #1",
        "public.background",
        "public.default.background",
        "glyphs",
        "background",
    ];

    /// Backgrounds, versions and the backgrounds these hold themselves, called by each of [`MEANINGFUL`], twice where it counts.
    fn with_meaningful_names(s: &mut Session, glyph: &str, master: &str) {
        let mut x = 1000;
        for name in MEANINGFUL {
            let further = text(&run(s, "layers.addDrawingLayer", json!({"glyph": glyph, "master": master, "name": name})), "layer");
            x += 10;
            let nodes = json!([{"x": x, "y": 0}, {"x": x + 9, "y": 0}, {"x": x, "y": 9}]);
            run(s, "path.addPath", json!({"glyph": glyph, "layer": further, "nodes": nodes}));
            let version = run(s, "layers.addBackupLayer", json!({"glyphs": [glyph], "master": master, "name": name}))["layer"].clone();
            let version = version.as_str().unwrap();
            // No command changes a kept version, and each has to differ from the others here.
            x += 20;
            let drawn = |x: i32| glyphcraft_model::Shape::Path(glyphcraft_model::Path::rect(x.into(), 0.0, (x + 9).into(), 9.0));
            s.edit("Draw", |font| {
                let mut glyph = font.glyph_mut(glyph)?;
                let layer = glyph.layers.iter_mut().find(|l| l.id == version).ok_or_else(|| crate::EngineError::Internal("no layer".into()))?;
                layer.shapes.push(drawn(x - 10));
                layer.info.background.get_or_insert_default().shapes.push(drawn(x));
                Ok(())
            })
            .unwrap();
            run(s, "layers.rename", json!({"glyph": glyph, "layer": version, "side": "background", "name": name}));
        }
    }

    /// Puts a source named Medium into the designspace at `path`, at 50 and in a layer of the first UFO, that draws the dollar
    /// only.
    fn add_layer_source(path: &std::path::Path) {
        let text = std::fs::read_to_string(path).unwrap();
        let after = |text: &str, key: &str| text.split_once(key).unwrap().1.split('"').next().unwrap().to_owned();
        let (file, axis) = (after(&text, "filename=\""), after(&text, "<dimension name=\""));
        let ufo = path.parent().unwrap().join(&file);
        let layer = ufo.join("glyphs.M_edium");
        std::fs::create_dir(&layer).unwrap();
        let listed = std::fs::read_to_string(ufo.join("glyphs/contents.plist")).unwrap();
        let glif = listed.split_once("<key>dollar</key>").unwrap().1.split_once("<string>").unwrap().1.split('<').next().unwrap();
        std::fs::copy(ufo.join("glyphs").join(glif), layer.join(glif)).unwrap();
        let contents = format!("<plist version=\"1.0\"><dict><key>dollar</key><string>{glif}</string></dict></plist>");
        std::fs::write(layer.join("contents.plist"), contents).unwrap();
        let list = std::fs::read_to_string(ufo.join("layercontents.plist")).unwrap();
        let (head, tail) = list.rsplit_once("</array>").unwrap();
        let list = format!("{head}<array><string>Medium</string><string>glyphs.M_edium</string></array></array>{tail}");
        std::fs::write(ufo.join("layercontents.plist"), list).unwrap();
        let source = format!(
            "<source filename=\"{file}\" layer=\"Medium\" name=\"Medium\"><location><dimension name=\"{axis}\" xvalue=\"50\"/></location></source></sources>"
        );
        std::fs::write(path, text.replace("</sources>", &source)).unwrap();
    }

    /// A layer whose name means something in a file is neither another kind of layer nor gone when the file is opened again,
    /// and the font made from the file is the same.
    #[test]
    fn a_name_that_means_something_in_a_file_changes_no_layer() {
        let dir = std::env::temp_dir().join(format!("glyphcraft-meaningful-names-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let at = |name: &str| dir.join(name).to_string_lossy().into_owned();
        let open = |path: &str| {
            let mut s = Session::new();
            run(&mut s, "file.open", json!({"path": path}));
            s
        };
        let font = |path: &str| {
            let (mut s, to) = (open(path), at("font.ttf"));
            let command = if s.font().unwrap().masters.len() > 1 { "file.exportVariable" } else { "file.exportStatic" };
            run(&mut s, command, json!({"destination": to, "timestamp": 0, "removeGlyphs": [".notdef"]}));
            std::fs::read(to).unwrap()
        };
        let mut wrong = Vec::new();
        for (scene, files) in [
            ("sources", &[("a.glyphs", 2), ("b.glyphs", 3), ("a.designspace", 0)][..]),
            ("layer source", &[("c.designspace", 0)]),
            ("one master", &[("a.ufo", 0), ("d.glyphs", 2)]),
        ] {
            // The dollar has a drawing in between and an alternate shape, a second one over the whole axis is in the cent.
            let (mut s, light, bold) = letter();
            run(&mut s, "glyph.newGlyph", json!({"name": "cent", "unicodes": ["00A2"]}));
            for (master, width) in [(&light, 40), (&bold, 80)] {
                run(&mut s, "path.addRectangle", json!({"glyph": "cent", "layer": master, "x": 0, "y": 0, "width": width, "height": 200}));
            }
            let mut masters = vec![light.clone(), bold.clone()];
            match scene {
                "sources" => {
                    run(&mut s, "layers.addIntermediate", json!({"glyph": "dollar", "location": {"wght": 50}}));
                    let made = run(&mut s, "layers.addBackupLayer", json!({"glyphs": ["cent"], "master": light}))["layer"].clone();
                    run(&mut s, "layers.setAlternate", json!({"glyph": "cent", "layers": [made], "ranges": {"wght": {"min": 0}}}));
                }
                "layer source" => {
                    run(&mut s, "file.saveAs", json!({"path": at("m.designspace")}));
                    add_layer_source(&dir.join("m.designspace"));
                    s = open(&at("m.designspace"));
                    masters = s.font().unwrap().masters.iter().map(|m| m.id.clone()).collect();
                    let everywhere = json!({"glyph": "dollar", "master": masters[2], "name": "Medium", "allMasters": true});
                    let made = text(&run(&mut s, "layers.addDrawingLayer", everywhere), "layer");
                    run(&mut s, "path.addRectangle", json!({"glyph": "dollar", "layer": made, "x": 0, "y": 5, "width": 5, "height": 5}));
                }
                _ => drop(run(&mut s, "font.master.remove", json!({"masters": [masters.remove(1)]}))),
            }
            // Version 2 knows such layers by their names only.
            let special = |l: &Layer| match (l.info.attrs.coordinates.is_empty(), l.info.attrs.axis_rules.is_empty()) {
                (false, _) => Some("{50}"),
                (_, false) => Some(if l.shapes.len() == 1 { "[0]" } else { "[60]" }),
                _ => None,
            };
            for glyph in ["dollar", "cent"] {
                for layer in s.font().unwrap().glyph(glyph).unwrap().layers.clone() {
                    if let Some(name) = special(&layer) {
                        run(&mut s, "layers.rename", json!({"glyph": glyph, "layer": layer.id, "name": name}));
                    }
                }
            }
            for glyph in ["dollar", "cent"] {
                for master in masters.iter().take(2) {
                    with_meaningful_names(&mut s, glyph, master);
                }
            }
            let own = at("start.glyphcraft");
            run(&mut s, "file.saveAs", json!({"path": own, "force": true}));
            let (before, made) = (["dollar", "cent"].map(|g| seen(&s, g)), font(&own));
            for (file, version) in files {
                let mut params = json!({"path": at(file)});
                if *version > 0 {
                    params["version"] = json!(version);
                }
                run(&mut open(&own), "file.saveAs", params);
                let after = ["dollar", "cent"].map(|g| seen(&open(&at(file)), g));
                for (before, after) in before.iter().flatten().zip(after.iter().flatten()).filter(|(a, b)| a != b).take(4) {
                    wrong.push(format!("{file} {version}: {before}\n    came back as {after}"));
                }
                if after.iter().flatten().count() != before.iter().flatten().count() {
                    wrong.push(format!("{file} {version}: a layer more or less"));
                }
                if font(&at(file)) != made {
                    wrong.push(format!("{file} {version}: another font"));
                }
            }
        }
        std::fs::remove_dir_all(&dir).unwrap();
        assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    }

    /// What other apps say of a background goes with it when it moves out of its layer.
    #[test]
    fn a_background_that_moves_out_keeps_what_other_apps_say_of_it() {
        use glyphcraft_model::{Family, plist::Dict};
        for (family, key) in [(Family::Glyphs, "userData"), (Family::Ufo, "lib")] {
            let (mut s, light, bold) = letter();
            with_backgrounds(&mut s, &light, &bold);
            let mut said = Dict::default();
            said.insert("org.example.note", Stored::String(Str::from("theirs")));
            s.edit("Note", |font| {
                let mut g = font.glyph_mut("dollar")?;
                let layer = g.layers.iter_mut().find(|l| l.id == light).unwrap();
                layer.info.background.as_mut().unwrap().extra.insert(family, key, Stored::Dict(said));
                Ok(())
            })
            .unwrap();
            let moved = run(&mut s, "layers.moveBackground", json!({"glyph": "dollar", "layer": light, "side": "background", "master": bold}));
            let after = glyph(&s);
            let layer = after.layers.iter().find(|l| l.id == text(&moved, "layer")).unwrap();
            assert_eq!(layer.own_text("org.example.note"), Some("theirs"), "{key}");
        }
    }

    #[test]
    fn backgrounds_names_and_dates_come_back_from_every_source_format() {
        let dir = std::env::temp_dir().join(format!("glyphcraft-backgrounds-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (mut s, light, bold) = letter();
        with_backgrounds(&mut s, &light, &bold);
        let alternate = glyph(&s).layers.iter().find(|l| !l.info.attrs.axis_rules.is_empty()).unwrap().id.clone();
        run(&mut s, "layers.nameShape", json!({"glyph": "dollar", "layer": alternate, "name": "Without Line"}));
        run(&mut s, "layers.nameShape", json!({"glyph": "dollar", "layer": light, "name": "With Line"}));
        run(&mut s, "path.nameContour", json!({"glyph": "dollar", "layer": light, "path": 1, "name": "Stem"}));
        run(&mut s, "layers.addBackupLayer", json!({"glyphs": ["dollar"], "master": bold, "name": "Older"}));
        let seen = |s: &Session| seen(s, "dollar");
        let before = seen(&s);
        assert_eq!(before.iter().filter(|row| row.contains(" background ")).count(), 5, "{before:#?}");
        assert_eq!(before.iter().filter(|row| row.contains("2026-10-08 12:00:00")).count(), 3, "the version and the two drawings made from one");
        for (file, more) in [
            ("a.glyphcraft", json!({})),
            ("three.glyphs", json!({"version": 3})),
            ("four.glyphs", json!({"version": 4})),
            ("a.designspace", json!({})),
        ] {
            let path = dir.join(file).to_string_lossy().into_owned();
            // From the document as it is each time: saving in a format converts it.
            let own = dir.join("start.glyphcraft").to_string_lossy().into_owned();
            run(&mut s, "file.saveAs", json!({"path": own}));
            let mut saving = Session::new();
            run(&mut saving, "file.open", json!({"path": own}));
            let mut params = json!({"path": path});
            params.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
            run(&mut saving, "file.saveAs", params);
            let mut again = Session::new();
            run(&mut again, "file.open", json!({"path": path}));
            assert_eq!(seen(&again), before, "{file}");
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_font_is_exported_as_without_its_backgrounds() {
        let dir = std::env::temp_dir().join(format!("glyphcraft-no-backgrounds-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (mut s, light, bold) = letter();
        let font = |s: &mut Session, name: &str| {
            let path = dir.join(name).to_string_lossy().into_owned();
            run(s, "file.exportVariable", json!({"destination": path, "timestamp": 0, "removeGlyphs": [".notdef"]}));
            std::fs::read(path).unwrap()
        };
        let before = font(&mut s, "a.ttf");
        with_backgrounds(&mut s, &light, &bold);
        assert!(font(&mut s, "b.ttf") == before, "the font holds something of a background");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn undo_brings_backgrounds_back() {
        let (mut s, light, bold) = letter();
        let ids = with_backgrounds(&mut s, &light, &bold);
        let g = "dollar";
        let before = glyph(&s);
        let steps = [
            ("layers.delete", json!({"glyphs": [g], "layers": [ids[1]]})),
            ("layers.moveBackground", json!({"glyph": g, "layer": light, "side": "background", "allMasters": true})),
            ("layers.moveBackground", json!({"glyph": g, "layer": ids[0], "master": bold})),
            ("layers.moveBackground", json!({"glyph": g, "layer": ids[3], "master": light, "copy": true})),
            // The background of all masters outlives the master it is tied to; the other one goes with it.
            ("font.master.remove", json!({"masters": [bold]})),
        ];
        for (command, params) in steps {
            run(&mut s, command, params);
            let after = glyph(&s);
            assert_ne!(after, before, "{command}");
            if command == "font.master.remove" {
                let kept = after.layers.iter().filter(|l| l.is_for_all_masters() && l.master == light && l.shapes.len() == 1).count();
                assert_eq!((kept, after.layers.iter().any(|l| l.id == ids[2])), (1, false));
            }
            run(&mut s, "edit.undo", json!({}));
            assert_eq!(glyph(&s), before, "{command}");
        }
        // What the letter holds itself moves out whole, with its name.
        let moved = run(&mut s, "layers.moveBackground", json!({"glyph": g, "layer": light, "side": "background", "master": bold}));
        let after = glyph(&s);
        let own = after.layers.iter().find(|l| l.id == text(&moved, "layer")).unwrap();
        assert_eq!((own.info.name.as_deref(), own.shapes.len(), own.master.as_str()), (Some("Scan"), 1, bold.as_str()));
        assert!(after.layer(&light).unwrap().info.background.as_ref().is_none_or(|b| b.is_empty()));
    }
}
