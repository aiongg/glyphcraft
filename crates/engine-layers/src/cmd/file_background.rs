//! A background from a file: the letter of another font as outlines, or a picture, each on a background layer of its own.
//! A layer of a font keeps the file, the glyph and the style it came from in its user data, so both can be changed later.
//! No export writes such a layer.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use glyphcraft_container::{Kind, sfnt, sniff};
use glyphcraft_geom::BezPath;
use glyphcraft_interp::instance::{InterpOptions, interpolate_layer};
use glyphcraft_interp::{Designspace, GlyphSources};
use glyphcraft_model::backgrounds::BACKGROUND_SOURCE;
use glyphcraft_model::plist::{Dict, Str, Value as Stored};
use glyphcraft_model::{Font, Glyph, Layer, Shape, SourceFormat};
use serde_json::{Value, json};

use super::common::locked_entry;
use super::drawing_layers::{append, has_room, width_in};
use super::image::{ReadImage, glyph_name_of, read_image};
use super::layers::new_layer_id;
use super::paste_scale::{self, PasteScale};
use super::*;
use crate::assets::MAX_ADD_IMAGE_FILES;
use crate::params::{Params, TargetKind};

/// Most members of a font collection that are offered as styles.
const MAX_FACES: u32 = 64;
/// Most glyphs that the components of one glyph lead through.
const MAX_PARTS: usize = 256;
/// Most backgrounds one call makes.
const MAX_MADE: usize = 10_000;
/// Most glyphs of a font file that are drawn for a choice.
const MAX_OUTLINED: usize = 70_000;
/// Most bytes of a layer name.
const MAX_NAME: usize = 255;
/// The tables of a compiled font that say which glyph a letter has and how it is drawn.
const DRAWN_FROM: [&[u8; 4]; 9] = [b"maxp", b"cmap", b"loca", b"glyf", b"CFF ", b"CFF2", b"fvar", b"avar", b"gvar"];
const PICTURES: [&str; 8] = ["png", "jpg", "jpeg", "tif", "tiff", "psd", "pdf", "svg"];

pub fn specs() -> Vec<CommandSpec> {
    vec![
        cmd!(
            "layers.backgroundFromFile",
            "Background from File…",
            ["Path"],
            None,
            "{files: [path], glyphs?: [names], master?: id (default: the first master), allMasters?: bool (default: false), sourceGlyph?: name, style?: name} put font or picture files behind glyphs, each on a new background layer of its own; no background is replaced. A font file gives the outlines of the glyph of the same name, else of the same Unicode value (or `sourceGlyph`), scaled to this font's units per em; its style is `style`, else the one named like the master, else the regular one. A font that is open is read as it is now. With `allMasters` each master gets a background of its own, from the style of its name, else the nearest in weight, else the regular one. A picture is locked. Without `glyphs`, each picture goes on the glyph it is named after. Glyphs a font lacks are listed and get no layer → {added: [{glyph, layer, name}], lacking: [{glyph, file}], unmatched: [file], skipped: [{glyph, reason}]}",
            has_doc,
            add
        )
        .files(const { &[FileParam::read("files").from_document()] })
        .targets(&[TargetKind::Glyphs]),
        cmd!(
            "layers.backgroundSource",
            "Background Source",
            [],
            None,
            "{file: path, outlines?: bool, master?: id (with `outlines`: the style named like it)} or {glyph: name, layer: id} the styles and glyphs of a font file, or of the one a background came from → {file, sourceGlyph, style, missing, styles: [names], glyphs: [names]}; {file: null} for a background that came from no font file. With `outlines` also {unitsPerEm, outlines: [SVG path], unicodes: [code | null]}, one for each of `glyphs`; the paths in font units of the file, empty where there is no drawing",
            has_doc,
            source_of
        )
        .files(const { &[FileParam::read("file").from_document()] }),
        cmd!(
            "layers.setBackgroundSource",
            "Change Background",
            [],
            None,
            "{glyph: name, layer: id, sourceGlyph?: name, style?: name} take another glyph or style of the font file a background came from → {glyph, layer, name}",
            has_doc,
            set_source
        )
        .targets(&[TargetKind::Glyphs]),
    ]
}

/// A style of a font file.
struct Style {
    name: String,
    face: usize,
    at: At,
}

enum At {
    Master(String),
    Instance(usize),
}

/// A font file as it is read: the members of a collection, or the one font, and their styles.
struct Fonts {
    faces: Vec<Font>,
    styles: Vec<Style>,
}

impl Fonts {
    fn of(faces: Vec<Font>) -> Fonts {
        let mut styles = Vec::new();
        for (face, font) in faces.iter().enumerate() {
            let instances = || {
                let named = font.instances.iter().enumerate().filter(|(_, i)| !font.axes.is_empty() && !i.name.trim().is_empty());
                named.map(|(at, i)| Style { name: i.name.clone(), face, at: At::Instance(at) })
            };
            // A compiled variable font offers its named styles; the masters it was taken apart into have no names of their own.
            if font.source.format == SourceFormat::Binary && instances().next().is_some() {
                styles.extend(instances());
                continue;
            }
            let masters = font.masters.iter().map(|m| Style { name: font.master_name(m).to_string(), face, at: At::Master(m.id.to_string()) });
            styles.extend(masters);
            let more: Vec<Style> = instances().filter(|i| !styles.iter().any(|s| s.name.eq_ignore_ascii_case(&i.name))).collect();
            styles.extend(more);
        }
        Fonts { faces, styles }
    }

    fn named(&self, name: &str) -> Option<usize> {
        self.styles.iter().position(|s| s.name.eq_ignore_ascii_case(name))
    }

    /// The style for a master of the name `wanted`: that one, else with `weight` the nearest in weight, else the regular one.
    fn preferred(&self, wanted: &str, weight: Option<f64>) -> usize {
        let near = || {
            let weight = weight?;
            let far = |style: &Style| Some((self.weight(style)? - weight).abs());
            let all = self.styles.iter().enumerate().filter_map(|(at, s)| Some((at, far(s)?)));
            all.min_by(|a, b| a.1.total_cmp(&b.1)).map(|(at, _)| at)
        };
        let default = || {
            let id = self.faces.first()?.default_master().ok()?.id.to_string();
            self.styles.iter().position(|s| s.face == 0 && matches!(&s.at, At::Master(own) if *own == id))
        };
        self.named(wanted).or_else(near).or_else(|| self.named("Regular")).or_else(default).unwrap_or(0)
    }

    /// Where a style sits on the weight axis, in the values a user sees.
    fn weight(&self, style: &Style) -> Option<f64> {
        let font = self.faces.get(style.face)?;
        let axis = font.axes.iter().position(|a| a.tag == "wght")?;
        let location = match &style.at {
            At::Master(id) => &font.masters.iter().find(|m| m.id == *id)?.location,
            At::Instance(at) => &font.instances.get(*at)?.location,
        };
        location.in_order(&font.axes).get(axis).copied()
    }

    /// The face of the style and its glyph for `target`: the one named `name`, else the one of a Unicode value of `target`.
    fn find(&self, style: usize, name: &str, target: Option<&Glyph>) -> Option<(&Font, &Style, String)> {
        let style = self.styles.get(style)?;
        let font = self.faces.get(style.face)?;
        let by_code = || {
            let codes = &target?.unicodes;
            font.glyphs.iter().find(|g| g.unicodes.iter().any(|code| codes.contains(code))).map(|g| g.name.to_string())
        };
        let found = font.glyph(name).map(|_| name.to_string()).or_else(by_code)?;
        Some((font, style, found))
    }

    /// What the layer of the style is called.
    fn title(&self, style: &Style) -> String {
        let family = self.faces.get(style.face).map_or("", |f| f.family_name.as_str());
        let mut name = format!("{family} {}", style.name).trim().to_string();
        while name.len() > MAX_NAME {
            name.pop();
        }
        name
    }
}

/// `file` as an absolute path: a relative one starts at the folder of the document.
fn full_path(s: &Session, file: &str) -> PathBuf {
    let path = PathBuf::from(file);
    match s.doc().ok().and_then(|d| d.path.as_deref()).and_then(Path::parent) {
        Some(folder) if path.is_relative() => folder.join(path),
        _ => path,
    }
}

fn open_document<'s>(s: &'s Session, path: &Path) -> Option<&'s Font> {
    let same = |own: &Path| own == path || matches!((own.canonicalize(), path.canonicalize()), (Ok(a), Ok(b)) if a == b);
    s.documents().iter().find(|d| d.path.as_deref().is_some_and(same)).map(|d| &*d.font)
}

/// Whether member `face` of the font file `bytes` has all of each table in [`DRAWN_FROM`] that it lists. The reader takes a
/// table that ends past the end of the file for one the font doesn't have, and gives empty glyphs or the wrong style.
/// Reading a WOFF or WOFF2 file that is cut short fails by itself, and other files have no table directory.
fn has_its_drawings(bytes: &[u8], face: u32) -> bool {
    let start = match sniff(bytes) {
        Some(Kind::TrueType | Kind::Cff) => Some(0),
        Some(Kind::Collection) => sfnt::collection_header(bytes).ok().and_then(|header| header.offsets.get(face as usize).copied()),
        _ => return true,
    };
    let directory = start.and_then(|at| bytes.get(at..)).and_then(|font| font.split_at_checked(12));
    let Some(([_, _, _, _, high, low, ..], records)) = directory else { return false };
    let count = usize::from(u16::from_be_bytes([*high, *low]));
    let mut records = records.chunks_exact(16).take(count);
    records.len() == count
        && records.all(|record| {
            let [t0, t1, t2, t3, _, _, _, _, o0, o1, o2, o3, l0, l1, l2, l3] = record else { return false };
            let end = u64::from(u32::from_be_bytes([*o0, *o1, *o2, *o3])) + u64::from(u32::from_be_bytes([*l0, *l1, *l2, *l3]));
            !DRAWN_FROM.contains(&&[*t0, *t1, *t2, *t3]) || end <= bytes.len() as u64
        })
}

/// The font at `path`: as it is in the app when it is open there, else from the file.
fn load(s: &Session, p: &Params, path: &Path) -> Result<Fonts> {
    let unreadable = || p.bad("This font can't be read");
    if let Some(font) = open_document(s, path) {
        return Ok(Fonts::of(vec![font.clone()]));
    }
    crate::file_access::check_read(path).map_err(|e| p.bad(e))?;
    // A source that is a folder has no bytes of its own.
    let bytes = crate::io::read_file(path).unwrap_or_default();
    let faces = match crate::io::open(path, None) {
        Ok(_) if !has_its_drawings(&bytes, 0) => return Err(unreadable()),
        Ok((font, _)) => vec![font],
        // A collection opens one member at a time.
        Err(_) => {
            let members = (0..MAX_FACES).map_while(|face| Some((face, crate::io::open(path, Some(face)).ok()?.0)));
            let faces: Vec<Font> = members.filter(|(face, _)| has_its_drawings(&bytes, *face)).map(|(_, font)| font).collect();
            if faces.is_empty() {
                return Err(unreadable());
            }
            faces
        }
    };
    for font in &faces {
        font.check().map_err(|_| unreadable())?;
    }
    let fonts = Fonts::of(faces);
    if fonts.styles.is_empty() {
        return Err(p.bad(format!("`{}`: the font has no style", path.display())));
    }
    Ok(fonts)
}

/// The outline of each glyph of `font` in `style`, as a background gets it; empty where there is none.
fn all_outlines(p: &Params, font: &Font, style: &Style) -> Result<Vec<String>> {
    let fail = |why: String| p.bad(format!("the font file: {why}"));
    let worked_out;
    let (from, master) = match &style.at {
        At::Master(id) => (font, id.clone()),
        At::Instance(at) => {
            let space = Designspace::new(font).map_err(|e| fail(e.to_string()))?;
            let location = space.instance_location(font, *at).map_err(|e| fail(e.to_string()))?;
            let origin = space.origin().map(|m| m.id.clone()).ok_or_else(|| fail("the font has no master".into()))?;
            let mut there = font.clone();
            for glyph in font.glyphs.iter().take(MAX_OUTLINED) {
                // A glyph that can't be interpolated keeps the drawing of the origin.
                let Ok(sources) = GlyphSources::of(font, &space, &glyph.name) else { continue };
                let Ok(layer) = interpolate_layer(font, &sources, &location, &InterpOptions::default()) else { continue };
                if let Some(held) = there.glyph_mut(&glyph.name)?.layer_mut(&origin) {
                    held.shapes = layer.shapes;
                }
            }
            worked_out = there;
            (&worked_out, origin.to_string())
        }
    };
    let outline = |glyph: &Glyph| {
        let shapes = glyph.layer(&master).and_then(|layer| crate::export_steps::as_paths(from, &layer.shapes, &master).ok());
        let mut all = BezPath::new();
        for shape in shapes.iter().flatten() {
            if let Shape::Path(path) = shape
                && let Ok(drawn) = path.to_bez()
            {
                all.extend(drawn.elements().iter().copied());
            }
        }
        all.to_svg()
    };
    Ok(from.glyphs.iter().take(MAX_OUTLINED).map(|glyph| outline(glyph)).collect())
}

/// The glyph `name` and every glyph its components lead to.
fn with_parts(font: &Font, name: &str) -> Vec<String> {
    let mut found = vec![name.to_string()];
    let mut seen: HashSet<String> = found.iter().cloned().collect();
    let mut at = 0;
    while let Some(glyph) = found.get(at).and_then(|name| font.glyph(name)) {
        for shape in glyph.layers.iter().flat_map(|l| &l.shapes) {
            if let Shape::Component(part) = shape
                && found.len() < MAX_PARTS
                && seen.insert(part.glyph.to_string())
            {
                found.push(part.glyph.to_string());
            }
        }
        at += 1;
    }
    found
}

/// The drawing of the glyph `name` in the style, all of it as paths.
fn drawing(p: &Params, font: &Font, style: &Style, name: &str) -> Result<Layer> {
    let fail = |why: String| p.bad(format!("glyph `{name}` of the font file: {why}"));
    let (mut layer, shapes) = match &style.at {
        At::Master(id) => {
            let layer = font.glyph(name).and_then(|g| g.layer(id)).ok_or_else(|| fail(format!("no drawing for `{}`", style.name)))?;
            let shapes = crate::export_steps::as_paths(font, &layer.shapes, id).map_err(fail)?;
            (layer.clone(), shapes)
        }
        At::Instance(at) => {
            let space = Designspace::new(font).map_err(|e| fail(e.to_string()))?;
            let location = space.instance_location(font, *at).map_err(|e| fail(e.to_string()))?;
            let origin = space.origin().map(|m| m.id.clone()).ok_or_else(|| fail("the font has no master".into()))?;
            // Components are drawn from their base glyphs, so those are worked out at the same place.
            let mut there = font.clone();
            let mut own = None;
            for part in with_parts(font, name) {
                let sources = GlyphSources::of(font, &space, &part).map_err(|e| fail(e.to_string()))?;
                let layer = interpolate_layer(font, &sources, &location, &InterpOptions::default()).map_err(|e| fail(e.to_string()))?;
                if part == name {
                    own = Some(layer.clone());
                }
                if let Some(held) = there.glyph_mut(&part)?.layer_mut(&origin) {
                    held.shapes = layer.shapes;
                }
            }
            let layer = own.ok_or_else(|| fail("it cannot be worked out".into()))?;
            let shapes = crate::export_steps::as_paths(&there, &layer.shapes, &origin).map_err(fail)?;
            (layer, shapes)
        }
    };
    layer.shapes = shapes;
    // A background takes the outlines only.
    layer.anchors.clear();
    Ok(layer)
}

fn stored(file: &Path, glyph: &str, style: &str) -> Stored {
    let text = |t: &str| Stored::String(Str::from(t));
    let mut dict = Dict::new();
    dict.insert(Str::from("file"), text(&file.to_string_lossy()));
    dict.insert(Str::from("glyph"), text(glyph));
    dict.insert(Str::from("style"), text(style));
    Stored::Dict(dict)
}

/// The file, glyph and style the background `layer` came from.
pub fn source_in(layer: &Layer) -> Option<(String, String, String)> {
    let Stored::Dict(dict) = layer.info.user_data.get(BACKGROUND_SOURCE)? else { return None };
    let text = |key: &str| dict.get(key).and_then(Stored::as_str).map(str::to_owned);
    Some((text("file")?, text("glyph")?, text("style")?))
}

/// The outlines of the style for `glyph` of this font, as the content of a background layer.
fn outlines(p: &Params, here: &Font, from: (&Font, &Style, &str), glyph: &str) -> Result<Layer> {
    let (font, style, name) = from;
    let mut copy = drawing(p, font, style, name)?;
    if let Some(scale) = PasteScale::new(p, Some(font.units_per_em), here)? {
        scale.scaler.layer(&mut copy, &format!("glyph `{glyph}`")).map_err(|e| paste_scale::refused(p, &e))?;
    }
    Ok(copy)
}

enum Content {
    Outlines { shapes: Vec<Shape>, source: Stored },
    Picture(glyphcraft_model::Image),
}

struct Made {
    glyph: String,
    master: String,
    name: String,
    content: Content,
}

fn is_picture(file: &str) -> bool {
    let kind = Path::new(file).extension().and_then(|k| k.to_str());
    kind.is_some_and(|kind| PICTURES.iter().any(|own| own.eq_ignore_ascii_case(kind)))
}

fn add(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("layers.backgroundFromFile", v)?;
    let files = p.strings("files")?;
    if files.is_empty() || files.len() > MAX_ADD_IMAGE_FILES {
        return Err(p.bad(format!("`files` must name 1 to {MAX_ADD_IMAGE_FILES} files")));
    }
    let font = s.font()?;
    let given = p.opt_glyphs("glyphs", font)?;
    let for_all = p.bool_or("allMasters", false)?;
    let masters: Vec<&glyphcraft_model::Master> = if for_all {
        font.masters.iter().collect()
    } else {
        let id = match p.opt_str("master")? {
            Some(id) => id.to_string(),
            None => font.default_master()?.id.to_string(),
        };
        vec![font.master(&id).map_err(|_| p.bad(format!("there is no master `{id}`")))?]
    };
    let weight_axis = font.axes.iter().position(|a| a.tag == "wght");

    let (mut made, mut lacking, mut unmatched, mut skipped) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
    let mut locked = HashSet::new();
    let store = s.assets();
    let mut pictures: HashMap<&str, ReadImage> = HashMap::new();
    for &file in &files {
        let picture = is_picture(file);
        let targets: Vec<String> = match (&given, picture) {
            (Some(glyphs), _) => glyphs.clone(),
            (None, true) => match glyph_name_of(file).filter(|name| font.glyph(name).is_some()) {
                Some(name) => vec![name.to_string()],
                None => {
                    unmatched.push(file);
                    continue;
                }
            },
            (None, false) => return Err(p.bad("`glyphs` names the glyphs that get the outlines of a font")),
        };
        if made.len().saturating_add(targets.len().saturating_mul(masters.len())) > MAX_MADE {
            return Err(p.bad(format!("more than {MAX_MADE} backgrounds at once")));
        }
        // A file is read once, and before anything changes, so that a bad one refuses the whole call.
        let path = full_path(s, file);
        let fonts = if picture { None } else { Some(load(s, &p, &path)?) };
        for name in targets {
            let Some(glyph) = font.glyph(&name) else { continue };
            if glyph.info.locked {
                if locked.insert(name.clone()) {
                    skipped.push(locked_entry(&name));
                }
                continue;
            }
            for master in &masters {
                let content = match &fonts {
                    None => {
                        let (mut image, ..) = match pictures.get(file) {
                            Some(known) => known.clone(),
                            None => {
                                let known = read_image(s, store.as_ref(), &p, file)?;
                                pictures.insert(file, known.clone());
                                known
                            }
                        };
                        image.locked = true;
                        let stem = Path::new(file).file_stem().and_then(|n| n.to_str()).unwrap_or("Picture");
                        let title: String = stem.chars().take(MAX_NAME / 4).collect();
                        (title, Content::Picture(image))
                    }
                    Some(fonts) => {
                        let weight = weight_axis.and_then(|at| master.location.in_order(&font.axes).get(at).copied()).filter(|_| for_all);
                        let style = match p.opt_str("style")? {
                            Some(wanted) => fonts.named(wanted).ok_or_else(|| p.bad(format!("`{file}` has no style `{wanted}`")))?,
                            None => fonts.preferred(font.master_name(master), weight),
                        };
                        let wanted = p.opt_str("sourceGlyph")?;
                        let found = fonts.find(style, wanted.unwrap_or(&name), Some(&**glyph).filter(|_| wanted.is_none()));
                        let Some((source, style, from)) = found else {
                            lacking.push(json!({"glyph": name, "file": file}));
                            break;
                        };
                        let drawn = outlines(&p, font, (source, style, &from), &name)?;
                        let source = stored(&path, &from, &style.name);
                        (fonts.title(style), Content::Outlines { shapes: drawn.shapes, source })
                    }
                };
                made.push(Made { glyph: name.clone(), master: master.id.to_string(), name: content.0, content: content.1 });
            }
        }
    }

    let mut added = Vec::with_capacity(made.len());
    if !made.is_empty() {
        s.edit("Add Background", |font| {
            for one in made {
                let held = font.glyph(&one.glyph).ok_or_else(|| p.bad(format!("there is no glyph `{}`", one.glyph)))?;
                has_room(&p, held)?;
                let width = width_in(&p, held, &one.master)?;
                let seed = format!("{}|{}|file|{}", one.glyph, one.master, held.layers.len());
                let id = new_layer_id(&seed, |id| held.layers.iter().any(|l| l.id == id)).ok_or_else(|| p.bad("could not find a free layer id"))?;
                let mut layer = Layer::new(one.master, width);
                layer.id = id.clone();
                layer.info.name = Some(one.name.clone());
                layer.info.visible = true;
                layer.make_background(false);
                match one.content {
                    Content::Outlines { shapes, source } => {
                        layer.shapes = shapes;
                        layer.info.user_data.0.insert(BACKGROUND_SOURCE, source);
                    }
                    Content::Picture(image) => layer.info.image = Some(image),
                }
                layer.forget_ids();
                append(&mut *font.glyph_mut(&one.glyph)?, layer);
                added.push(json!({"glyph": one.glyph, "layer": id, "name": one.name}));
            }
            Ok(())
        })?;
    }
    Ok(json!({"added": added, "lacking": lacking, "unmatched": unmatched, "skipped": skipped}))
}

fn layer_of<'f>(p: &Params, font: &'f Font) -> Result<(&'f Glyph, &'f Layer)> {
    let name = p.str("glyph")?;
    let id = p.str("layer")?;
    let glyph = font.glyph(name).ok_or_else(|| p.bad(format!("there is no glyph `{name}`")))?;
    let layer = glyph.layers.iter().find(|l| l.id == id).ok_or_else(|| p.bad(format!("glyph `{name}` has no layer `{id}`")))?;
    Ok((glyph, layer))
}

fn source_of(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("layers.backgroundSource", v)?;
    let (file, glyph, style) = match p.opt_str("file")? {
        Some(file) => (file.to_string(), None, None),
        None => match source_in(layer_of(&p, s.font()?)?.1) {
            Some((file, glyph, style)) => (file, Some(glyph), Some(style)),
            None => return Ok(json!({"file": null})),
        },
    };
    let path = full_path(s, &file);
    // A file that is gone or cannot be read leaves the outlines; the fields say so.
    let fonts = load(s, &p, &path).ok();
    let styles: Vec<&str> = fonts.iter().flat_map(|f| &f.styles).map(|s| s.name.as_str()).collect();
    let face = fonts.as_ref().and_then(|f| {
        let at = style.as_deref().and_then(|name| f.named(name)).unwrap_or(0);
        f.faces.get(f.styles.get(at)?.face)
    });
    let glyphs: Vec<&str> = face.iter().flat_map(|f| f.glyphs.iter()).map(|g| g.name.as_str()).collect();
    let mut reply = json!({"file": path, "sourceGlyph": glyph, "style": style, "missing": fonts.is_none(), "styles": styles, "glyphs": glyphs});
    if p.bool_or("outlines", false)?
        && let Some(fonts) = &fonts
        && let Some(map) = reply.as_object_mut()
    {
        let here = s.font()?;
        let master = match p.opt_str("master")? {
            Some(id) => id.to_string(),
            None => here.default_master()?.id.to_string(),
        };
        let master = here.master(&master).map_err(|_| p.bad(format!("there is no master `{master}`")))?;
        if let Some(style) = fonts.styles.get(fonts.preferred(here.master_name(master), None))
            && let Some(face) = fonts.faces.get(style.face)
        {
            // The same face as the names: the one of the preferred style.
            map.insert("glyphs".to_owned(), json!(face.glyphs.iter().take(MAX_OUTLINED).map(|g| g.name.as_str()).collect::<Vec<_>>()));
            map.insert("outlines".to_owned(), json!(all_outlines(&p, face, style)?));
            map.insert("unicodes".to_owned(), json!(face.glyphs.iter().take(MAX_OUTLINED).map(|g| g.unicodes.first()).collect::<Vec<_>>()));
            map.insert("unitsPerEm".to_owned(), json!(face.units_per_em));
        }
    }
    Ok(reply)
}

fn set_source(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("layers.setBackgroundSource", v)?;
    let font = s.font()?;
    let (glyph, layer) = layer_of(&p, font)?;
    crate::check_unlocked(glyph)?;
    let (file, old_glyph, old_style) = source_in(layer).ok_or_else(|| p.bad("the background came from no font file"))?;
    let path = full_path(s, &file);
    let fonts = load(s, &p, &path)?;
    let style = match p.opt_str("style")? {
        Some(wanted) => fonts.named(wanted).ok_or_else(|| p.bad(format!("the font file has no style `{wanted}`")))?,
        None => fonts.named(&old_style).unwrap_or_else(|| fonts.preferred(&old_style, None)),
    };
    let wanted = p.opt_str("sourceGlyph")?.unwrap_or(&old_glyph);
    let (source, style, from) = fonts.find(style, wanted, None).ok_or_else(|| p.bad(format!("the font file has no glyph `{wanted}`")))?;
    let drawn = outlines(&p, font, (source, style, &from), &glyph.name)?;
    // A name the user gave stays.
    let automatic = fonts.named(&old_style).and_then(|at| fonts.styles.get(at)).map(|s| fonts.title(s));
    let name = match &layer.info.name {
        Some(own) if automatic.as_deref() != Some(own.as_str()) => own.to_string(),
        _ => fonts.title(style),
    };
    let kept = stored(&path, &from, &style.name);
    let (glyph, id) = (glyph.name.to_string(), layer.id.clone());
    s.edit("Change Background", |font| {
        let mut held = font.glyph_mut(&glyph)?;
        let layer = held.layers.iter_mut().find(|l| l.id == id).ok_or_else(|| p.bad("the background is gone"))?;
        layer.shapes = drawn.shapes;
        layer.info.name = Some(name.clone());
        layer.info.user_data.0.insert(BACKGROUND_SOURCE, kept);
        layer.forget_ids();
        Ok(())
    })?;
    Ok(json!({"glyph": glyph, "layer": id, "name": name}))
}
