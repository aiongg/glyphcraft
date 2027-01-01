//! Finished drawings of letters into the font: traced ones, each with the picture it was made from behind it.
//! Command: `glyph.addTraced`. The command of the whole way, from pages to letters, ends in [`add`] too.
//!
//! | Step | Function |
//! |---|---|
//! | The glyph of a letter of the page, and of its further drawings | [`glyph_of`], [`alternate`] |
//! | What happens to each drawing | [`plan`] |
//! | The pictures' files | [`crate::own_pictures`] |
//! | All of it as one step of Undo | [`add`] |

use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::Arc;

use base64::Engine as _;
use glyphcraft_features::turns::{self, Turning};
use glyphcraft_geom::{BezPath, Point, Rect, Shape as _, Vec2, round_to_grid};
use glyphcraft_model::glyphdata::{GlyphData, code_point_name};
use glyphcraft_model::{
    Anchor, Extra, FileStore, Font, Glyph, Image, Layer, MAX_COORDINATE, MAX_GLYPHS, MAX_NAME_LEN, MAX_OUTLINE_ELEMENTS, Path, Shape, Transform,
    insert_by_sort_key,
};
use glyphcraft_pathops::contours_from_bez;
use glyphcraft_scan::{Picture, forms};
use serde_json::{Value, json};
use unicode_normalization::UnicodeNormalization as _;

use super::autotrace::to_path;
use super::common::grid;
use super::glyph_set::fresh_glyph;
use super::layers::new_layer_id;
use super::*;
use crate::EngineError;
use crate::params::Params;

pub const ID: &str = "glyph.addTraced";

/// Most drawings one call adds.
const MAX_DRAWINGS: usize = 20_000;
/// Most nodes of all of them.
const MAX_NODES: usize = 4_000_000;
/// Most bytes of all their pictures.
const MAX_PICTURES: usize = 1 << 30;
/// The room beside a letter without one, as a share of the em.
const USUAL_ROOM: f64 = 0.05;
/// Alternates are stylistic sets as long as those have numbers.
const LAST_SET: usize = 20;
/// The name of the background with the picture.
const SCAN: &str = "Scan";
/// Ligatures with a character of their own.
const LIGATURES: [(&str, u32); 5] = [("ff", 0xFB00), ("fi", 0xFB01), ("fl", 0xFB02), ("ffi", 0xFB03), ("ffl", 0xFB04)];

pub fn specs() -> Vec<CommandSpec> {
    vec![cmd!(
        "glyph.addTraced",
        "Add Traced Letters",
        [],
        None,
        "{drawings: [{name: string (the letter as the page has it: \"a\", \"fi\"; \"a.sc\" a small capital, \"1.osf\" an old-style figure, \"T.initial\" an initial), outline: SVG path data (y up, in units, (0, 0) = the letter's anchor on the baseline), picture?: {png: base64, anchor: [x, y] (in pixels from the bottom left), unitsPerPixel: number}, left?, right?: number (sidebearings; default: 5 % of the em), leftCut?, rightCut?: [x, y] (where joined writing was cut from its neighbours, in units from the anchor: the anchors `entry` and `exit`)}], master?: id (default: the first), existing?: \"keep\" | \"replace\" | \"background\" (default: keep; what happens to glyphs that are drawn in this master), alternatesInTurn?: bool (default: false; rules in `calt` give a letter with several drawings another one each time it comes again), space?: number (width of the space, where the font has none or nothing is drawn yet)} put finished drawings into the font as one step of Undo. The first drawing of a name is the glyph, the next ones its alternates a.ss01, a.ss02… Each picture lies on a locked background layer exactly behind its outline. With `background` outline and picture go behind the glyph and it stays as it is. Only `master` is drawn in; locked glyphs are kept → {added: [names], replaced: [names], background: [names], kept: [names], count, folder?: path of the pictures}",
        has_doc,
        add_traced
    )]
}

/// What happens to a letter whose glyph is drawn already.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Existing {
    #[default]
    Keep,
    Replace,
    Background,
}

impl Existing {
    pub fn read(p: &Params) -> Result<Existing> {
        match p.opt_str("existing")? {
            None | Some("keep") => Ok(Existing::Keep),
            Some("replace") => Ok(Existing::Replace),
            Some("background") => Ok(Existing::Background),
            Some(other) => Err(p.bad(format!("`existing` is \"keep\", \"replace\" or \"background\", not \"{other}\""))),
        }
    }
}

/// The picture behind a drawing.
#[derive(Clone, Debug)]
pub struct Behind {
    pub png: Arc<[u8]>,
    /// `(0, 0)` of the outline, in pixels from the bottom left.
    pub anchor: Point,
    pub units_per_pixel: f64,
}

/// One finished drawing of a letter.
#[derive(Clone, Debug)]
pub struct Drawing {
    /// A name of [`glyphcraft_scan::reading::Reading::examples`].
    pub name: String,
    pub outline: BezPath,
    pub picture: Option<Behind>,
    pub left: Option<f64>,
    pub right: Option<f64>,
    pub left_cut: Option<Point>,
    pub right_cut: Option<Point>,
}

#[derive(Clone, Debug, Default)]
pub struct Options {
    /// The first when `None`.
    pub master: Option<String>,
    pub existing: Existing,
    pub space: Option<f64>,
    /// The letters with several drawings take turns ([`glyphcraft_features::turns`]).
    pub in_turn: bool,
}

/// Ink on paper as a gray PNG file. The paper is white: black ink alone would not be seen on a dark canvas.
pub fn png_of(picture: &Picture) -> Result<Arc<[u8]>> {
    let pixels = picture.ink().iter().flat_map(|ink| [255 - ink, 255 - ink, 255 - ink, 255]).collect();
    let image = glyphcraft_imagery::Rgba8 { width: picture.width(), height: picture.height(), pixels };
    glyphcraft_imagery::to_png(&image).map(Arc::from).map_err(|e| EngineError::Io(e.to_string()))
}

fn add_traced(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new(ID, v)?;
    let given = p.array("drawings")?;
    if given.len() > MAX_DRAWINGS {
        return Err(p.bad(format!("more than {MAX_DRAWINGS} drawings at once")));
    }
    let mut bytes = 0usize;
    let mut drawings = Vec::with_capacity(given.len());
    for (n, one) in given.iter().enumerate() {
        let drawing = read(one, &mut bytes).map_err(|why| p.bad(format!("drawing {}: {why}", n + 1)))?;
        drawings.push(drawing);
    }
    let options = Options {
        master: p.opt_str("master")?.map(str::to_owned),
        existing: Existing::read(&p)?,
        space: p.opt_f64("space")?,
        in_turn: p.bool_or("alternatesInTurn", false)?,
    };
    add(s, &p, drawings, &options)
}

fn read(v: &Value, bytes: &mut usize) -> std::result::Result<Drawing, String> {
    let pair = |v: Option<&Value>, key: &str| -> std::result::Result<Option<Point>, String> {
        let Some(v) = v.filter(|v| !v.is_null()) else { return Ok(None) };
        let numbers: Option<Vec<f64>> = v.as_array().and_then(|list| list.iter().map(Value::as_f64).collect());
        match numbers.as_deref() {
            Some([x, y]) if x.abs() <= MAX_COORDINATE && y.abs() <= MAX_COORDINATE => Ok(Some(Point::new(*x, *y))),
            _ => Err(format!("`{key}` is [x, y]")),
        }
    };
    let number = |v: &Value, key: &str| -> std::result::Result<Option<f64>, String> {
        let Some(v) = v.get(key).filter(|v| !v.is_null()) else { return Ok(None) };
        v.as_f64().filter(|v| v.abs() <= MAX_COORDINATE).map(Some).ok_or_else(|| format!("`{key}` is a number within ±{MAX_COORDINATE}"))
    };
    let text = |key: &str| v.get(key).and_then(Value::as_str).ok_or_else(|| format!("`{key}` is missing"));
    let outline = BezPath::from_svg(text("outline")?).map_err(|e| format!("`outline`: {e}"))?;
    let picture = match v.get("picture").filter(|v| !v.is_null()) {
        None => None,
        Some(picture) => {
            let data = picture.get("png").and_then(Value::as_str).ok_or("`picture` has no `png`")?;
            *bytes = bytes.saturating_add(data.len() / 4 * 3);
            if *bytes > MAX_PICTURES {
                return Err(format!("the pictures are more than {MAX_PICTURES} bytes together"));
            }
            let png = base64::engine::general_purpose::STANDARD.decode(data).map_err(|e| format!("`png`: {e}"))?;
            let info = glyphcraft_imagery::sniff(&png).map_err(|e| format!("`png`: {e}"))?;
            if info.format != glyphcraft_imagery::ImageFormat::Png {
                return Err("`png` is no PNG file".into());
            }
            let units_per_pixel = number(picture, "unitsPerPixel")?.filter(|u| *u > 0.0).ok_or("`unitsPerPixel` is more than 0")?;
            let anchor = pair(picture.get("anchor"), "anchor")?.ok_or("`picture` has no `anchor`")?;
            Some(Behind { png: Arc::from(png), anchor, units_per_pixel })
        }
    };
    Ok(Drawing {
        name: text("name")?.to_owned(),
        outline,
        picture,
        left: number(v, "left")?,
        right: number(v, "right")?,
        left_cut: pair(v.get("leftCut"), "leftCut")?,
        right_cut: pair(v.get("rightCut"), "rightCut")?,
    })
}

/// The glyph a letter of the page is, with its characters. One the font has under another name counts.
pub fn glyph_of(font: &Font, data: &GlyphData, name: &str) -> (String, Vec<u32>) {
    let (text, form) = forms::parted(name);
    let text: String = text.nfc().collect();
    let codes: Vec<u32> = text.chars().map(u32::from).collect();
    let having = |code: u32| font.glyphs.iter().find(|g| g.unicodes.contains(&code)).map(|g| g.name.clone());
    let single = match codes.as_slice() {
        [one] => Some(*one),
        _ => LIGATURES.iter().find(|(letters, _)| *letters == text).map(|(_, code)| *code),
    };
    let joined = || {
        let names: Vec<String> = codes.iter().map(|code| code_point_name(*code)).collect();
        let nice = || codes.iter().map(|code| data.nice_name(*code)).collect::<Vec<_>>().join("_");
        data.canonical_name(&names.join("_")).unwrap_or_else(nice)
    };
    let base = match single {
        Some(code) => {
            having(code).or_else(|| (codes.len() > 1).then(joined).filter(|name| font.glyph(name).is_some())).unwrap_or_else(|| data.nice_name(code))
        }
        None => joined(),
    };
    if form.is_empty() { (base, single.into_iter().collect()) } else { (format!("{base}{form}"), Vec::new()) }
}

/// The name of the drawing `n` of a glyph, from 1 on.
fn alternate(glyph: &str, n: usize) -> String {
    if n <= LAST_SET { format!("{glyph}.ss{n:02}") } else { format!("{glyph}.alt{n}") }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Fate {
    Add,
    Replace,
    /// Behind the glyph, which stays.
    Behind,
}

/// A drawing on its way into the font, in the units of its glyph.
struct Job {
    glyph: String,
    fate: Fate,
    codes: Vec<u32>,
    paths: Vec<Path>,
    width: f64,
    entry: Option<Point>,
    exit: Option<Point>,
    /// The picture, with where it lies.
    picture: Option<(Arc<[u8]>, Transform)>,
}

fn drawn<'f>(font: &'f Font, glyph: &str, master: &str) -> Option<&'f Layer> {
    font.glyph(glyph)?.layer(master).filter(|layer| !layer.shapes.is_empty())
}

/// Which glyph each drawing goes to and what happens there; `None` for one that is left out, with the names of those kept.
fn plan(
    font: &Font,
    data: &GlyphData,
    drawings: &[Drawing],
    master: &str,
    existing: Existing,
) -> (Vec<Option<(String, Fate, Vec<u32>)>>, Vec<String>) {
    let mut letters: BTreeMap<&str, Vec<usize>> = BTreeMap::new();
    for (i, one) in drawings.iter().enumerate() {
        letters.entry(one.name.as_str()).or_default().push(i);
    }
    let mut out = vec![None; drawings.len()];
    let mut kept = Vec::new();
    let mut taken: HashSet<String> = HashSet::new();
    for (name, places) in letters {
        let (glyph, codes) = glyph_of(font, data, name);
        let locked = |glyph: &str| font.glyph(glyph).is_some_and(|g| g.info.locked);
        let there = drawn(font, &glyph, master).is_some();
        if locked(&glyph) || (there && existing == Existing::Keep) {
            kept.push(glyph);
            continue;
        }
        let mut number = 0;
        for (n, place) in places.into_iter().enumerate() {
            let own = loop {
                let own = if number == 0 { glyph.clone() } else { alternate(&glyph, number) };
                number += 1;
                // Two letters of the page can be one glyph, and a font can have alternates without the glyph.
                let free = !taken.contains(&own) && !locked(&own);
                if free && (existing != Existing::Keep || drawn(font, &own, master).is_none()) {
                    break own;
                }
            };
            let fate = match (drawn(font, &own, master).is_some(), existing) {
                (true, Existing::Background) => (own.clone(), Fate::Behind),
                // An alternate the font does not have lies behind the glyph: no glyph is made for a letter that stays.
                (false, Existing::Background) if there => (glyph.clone(), Fate::Behind),
                (true, _) => (own.clone(), Fate::Replace),
                (false, _) => (own.clone(), Fate::Add),
            };
            taken.insert(own);
            if let Some(slot) = out.get_mut(place) {
                *slot = Some((fate.0, fate.1, if n == 0 { codes.clone() } else { Vec::new() }));
            }
        }
    }
    (out, kept)
}

/// The left and right end of what is drawn on `layer` itself.
fn ends(layer: &Layer) -> Option<(f64, f64)> {
    let paths = layer.shapes.iter().filter_map(|shape| if let Shape::Path(path) = shape { path.to_bez().ok() } else { None });
    let bounds: Option<Rect> = paths.map(|path| path.bounding_box()).reduce(|a, b| a.union(b));
    bounds.map(|b| (b.x0, b.x1))
}

/// Puts `drawings` into the font of the active document.
pub fn add(s: &mut Session, p: &Params, drawings: Vec<Drawing>, options: &Options) -> Result<Value> {
    if drawings.is_empty() {
        return Err(p.bad("`drawings` is empty"));
    }
    let data = s.glyph_data()?;
    let font = s.font()?;
    let master = match &options.master {
        Some(id) => font.master(id).map_err(|_| p.bad(format!("there is no master `{id}`")))?.id.clone(),
        None => font.default_master()?.id.clone(),
    };
    let step = grid(font);
    let usual = USUAL_ROOM * f64::from(font.units_per_em);
    let (fates, kept) = plan(font, &data, &drawings, &master, options.existing);

    let mut nodes = 0usize;
    let mut jobs = Vec::new();
    for (n, (one, fate)) in drawings.into_iter().zip(fates).enumerate() {
        let Some((glyph, fate, codes)) = fate else { continue };
        let wrong = |why: String| p.bad(format!("drawing {} (`{}`): {why}", n + 1, one.name));
        if one.name.trim().is_empty() || glyph.len() > MAX_NAME_LEN {
            return Err(wrong("the name is empty or too long".into()));
        }
        let ink = one.outline.bounding_box();
        if one.outline.is_empty() || !(ink.x0.is_finite() && ink.x1.is_finite() && ink.y0.is_finite() && ink.y1.is_finite()) {
            return Err(wrong("there is no outline".into()));
        }
        // Behind a glyph the drawing begins where the glyph does.
        let start = match (fate, drawn(font, &glyph, &master)) {
            (Fate::Behind, Some(layer)) => ends(layer).map_or((layer.width - ink.width()) / 2.0, |(left, _)| left),
            _ => one.left.unwrap_or(usual),
        };
        let shift = Vec2::new(round_to_grid(start, step) - ink.x0, 0.0);
        let mut paths = Vec::new();
        let mut own = 0usize;
        for contour in contours_from_bez(&(glyphcraft_geom::Affine::translate(shift) * one.outline)) {
            own = own.saturating_add(contour.nodes.len());
            paths.extend(to_path(&contour, step).map_err(&wrong)?);
        }
        nodes = nodes.saturating_add(own);
        if own > MAX_OUTLINE_ELEMENTS || nodes > MAX_NODES {
            return Err(wrong("the outlines have too many nodes".into()));
        }
        if paths.is_empty() {
            return Err(wrong("there is no outline".into()));
        }
        let picture = one.picture.map(|picture| {
            let u = picture.units_per_pixel;
            let pos = (shift.x - picture.anchor.x * u, -picture.anchor.y * u);
            (picture.png, Transform::Decomposed { pos, scale: (u, u), angle: 0.0, slant: (0.0, 0.0) })
        });
        jobs.push(Job {
            glyph,
            fate,
            codes,
            paths,
            width: round_to_grid(start + ink.width() + one.right.unwrap_or(usual), step).max(0.0),
            entry: one.left_cut.map(|at| glyphcraft_geom::round_point(at + shift, step)),
            exit: one.right_cut.map(|at| glyphcraft_geom::round_point(at + shift, step)),
            picture,
        });
    }
    let new = jobs.iter().filter(|job| font.glyph(&job.glyph).is_none()).count();
    if font.glyphs.len().saturating_add(new) >= MAX_GLYPHS {
        return Err(p.bad(format!("the font would have more than {MAX_GLYPHS} glyphs")));
    }
    let there = font.glyphs.iter().find(|g| g.name == "space" || g.unicodes.contains(&0x20)).map(|g| g.name.clone());
    // The space of a font where nothing but `.notdef` is drawn is the usual one of new fonts: nobody chose it.
    let begun = font.glyphs.iter().any(|g| g.name != ".notdef" && drawn(font, &g.name, &master).is_some());
    let space = options.space.filter(|width| *width > 0.0 && !(begun && there.is_some()));

    // A UFO holds its pictures. Beside another font they are files, written before the font names them.
    let in_ufo = s.active().is_some_and(|doc| crate::assets::ImageBase::of(doc).in_ufo);
    let pictures = jobs.iter().filter_map(|job| Some((job.glyph.as_str(), &job.picture.as_ref()?.0)));
    let mut store = FileStore::default();
    let mut folder = None;
    let paths: Vec<String> = if in_ufo {
        pictures
            .enumerate()
            .map(|(n, (glyph, png))| {
                let key = format!("images/{n}/{}.png", crate::own_pictures::file_stem(glyph));
                store.0.insert(key.clone(), Arc::clone(png));
                format!("{}{key}", crate::image_carry::KEYED)
            })
            .collect()
    } else {
        let (writes, paths) = s.place_pictures(pictures)?;
        folder = writes.first().and_then(|(file, _)| Some(file.parent()?.to_string_lossy().into_owned()));
        crate::work::check()?;
        s.write_pictures(writes)?;
        paths
    };

    let letters: HashSet<String> = jobs.iter().filter(|job| job.fate != Fate::Behind).map(|job| job.glyph.clone()).collect();
    let mut names: HashMap<Fate, Vec<String>> = HashMap::new();
    let count = jobs.iter().map(|job| job.glyph.as_str()).collect::<HashSet<_>>().len() + usize::from(space.is_some());
    s.edit("Add Traced Letters", |font| {
        let mut new: Vec<Glyph> = Vec::new();
        let mut used: HashSet<u32> = font.glyphs.iter().flat_map(|g| g.unicodes.iter().copied()).collect();
        let mut paths_of = paths.into_iter();
        for mut job in jobs {
            let picture = job.picture.take().and_then(|(_, place)| Some((paths_of.next()?, place)));
            job.codes.retain(|code| used.insert(*code));
            let own = names.entry(job.fate).or_default();
            if own.last() != Some(&job.glyph) {
                own.push(job.glyph.clone());
            }
            if font.glyph(&job.glyph).is_some() {
                let mut glyph = font.glyph_mut(&job.glyph)?;
                if glyph.unicodes.is_empty() {
                    glyph.unicodes = std::mem::take(&mut job.codes);
                }
                draw(&mut glyph, &master, job, picture)?;
            } else {
                let mut glyph = fresh_glyph(font, &data, &job.glyph, &job.codes);
                draw(&mut glyph, &master, job, picture)?;
                new.push(glyph);
            }
        }
        if let Some(width) = space {
            let widen = |glyph: &mut Glyph| {
                if let Some(layer) = glyph.layers.iter_mut().find(|layer| layer.id == master) {
                    layer.width = round_to_grid(width, step);
                }
            };
            if let Some(name) = &there {
                widen(&mut *font.glyph_mut(name)?);
                names.entry(Fate::Replace).or_default().push(name.clone());
            } else {
                let mut glyph = fresh_glyph(font, &data, "space", &[0x20]);
                widen(&mut glyph);
                names.entry(Fate::Add).or_default().push(glyph.name.clone());
                new.push(glyph);
            }
        }
        let added: Vec<String> = new.iter().map(|glyph| glyph.name.clone()).collect();
        insert_by_sort_key(font, &data, new)?;
        super::new_parts::ready_marks(font, &data, &added)?;
        if in_ufo {
            crate::image_carry::settle(font, &store);
        }
        if options.in_turn {
            turn(font, &letters);
        }
        Ok(())
    })?;
    let mut list = |fate: Fate| names.remove(&fate).unwrap_or_default();
    let mut reply = json!({
        "added": list(Fate::Add), "replaced": list(Fate::Replace), "background": list(Fate::Behind), "kept": kept, "count": count,
    });
    if let (Some(folder), Some(reply)) = (folder, reply.as_object_mut()) {
        reply.insert("folder".into(), json!(folder));
    }
    Ok(reply)
}

/// Those of `letters` that have alternates take turns, beside the glyphs that do already.
fn turn(font: &mut Font, letters: &HashSet<String>) {
    let mut turns = turns::read(&font.features).unwrap_or_default();
    let own: Vec<Turning> = turns::found(font).into_iter().filter(|one| letters.contains(&one.glyph)).collect();
    turns.letters.retain(|there| own.iter().all(|one| one.glyph != there.glyph));
    turns.letters.extend(own);
    // Very many letters are looked for less far back; more than that take no turns, as for the command that sets them.
    turns.reach =
        (1..=turns.reach).rev().find(|reach| turns::rules(&turns::Turns { reach: *reach, ..turns.clone() }) <= turns::MAX_TURN_RULES).unwrap_or(0);
    if turns.reach == 0 {
        return;
    }
    font.features = Arc::new(turns::write(&font.features, &turns, font));
}

/// Puts the drawing on the master's layer, or behind it, and its picture behind.
fn draw(glyph: &mut Glyph, master: &str, job: Job, picture: Option<(String, Transform)>) -> Result<()> {
    if glyph.layer(master).is_none() {
        glyph.layers.push(Layer::new(master, job.width));
    }
    let mut behind = Vec::new();
    let mut width = job.width;
    if let Some(layer) = glyph.layers.iter_mut().find(|layer| layer.is_master_layer() && layer.id == master) {
        let shapes: Vec<Shape> = job.paths.into_iter().map(Shape::Path).collect();
        if job.fate == Fate::Behind {
            width = layer.width;
            behind = shapes;
        } else {
            layer.width = width;
            layer.shapes = shapes;
            if !layer.info.hints.is_empty() {
                layer.info.hints.clear();
            }
            for (name, at) in [("entry", job.entry), ("exit", job.exit)] {
                let Some(at) = at else { continue };
                layer.anchors.retain(|anchor| anchor.name != name);
                layer.anchors.push(Anchor::new(name, at.x, at.y));
            }
        }
    }
    if behind.is_empty() && picture.is_none() {
        return Ok(());
    }
    let taken = |name: &str| glyph.layers.iter().any(|layer| layer.info.name.as_deref() == Some(name));
    let title = (1..=glyph.layers.len() + 1).map(|n| if n == 1 { SCAN.to_owned() } else { format!("{SCAN} {n}") }).find(|name| !taken(name));
    let id = new_layer_id(&format!("{}|{master}|scan|{}", glyph.name, glyph.layers.len()), |id| glyph.layers.iter().any(|layer| layer.id == id));
    let mut layer = Layer::new(master, width);
    layer.id = id.ok_or_else(|| EngineError::Internal("no free layer id".into()))?;
    layer.info.name = title;
    layer.info.visible = true;
    layer.make_background(false);
    layer.shapes = behind;
    layer.info.image = picture.map(|(path, transform)| Image {
        id: Default::default(),
        path: Some(path),
        transform,
        crop: None,
        alpha: None,
        locked: true,
        extra: Extra::new(),
        ..Image::default()
    });
    let at = glyph.layers.iter().rposition(|layer| layer.master == master).map_or(glyph.layers.len(), |at| at + 1);
    glyph.layers.insert(at, layer);
    Ok(())
}
