//! The image files the font links to (1.5.7): list them, link a file's images to another one, take in a changed file, and
//! copy files to the font.
//!
//! A command on a link changes every image that names its file, in every glyph, master and background, as one step. It works
//! in locked glyphs and on locked images too: the drawing stays the same, and traced images are always locked.
//!
//! | The font | Copy to Font Folder puts a file into |
//! |---|---|
//! | is a folder | its `images/` |
//! | is a .glyphs file or package | `<name> images/` beside it |
//! | is a single file, a finished font, or was never saved | the font itself ([`crate::links::PACKED`]) |
//! | is a UFO | nothing: a save puts the images into its `images/` |

use std::collections::{BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use glyphcraft_model::SourceFormat;
use serde_json::{Map, Value, json};
use unicode_normalization::UnicodeNormalization as _;

use super::*;
use crate::EngineError;
use crate::links::{self, Facts, Link, Linked, Trouble};
use crate::locks::Lock;
use crate::own_pictures::{Placing, Writes, beside};
use crate::params::Params;

/// Most files of a folder looked at for missing ones.
const MAX_LOOKED_AT: usize = 100_000;

pub fn specs() -> Vec<CommandSpec> {
    vec![
        cmd!(
            query "links.list",
            "List Links",
            [],
            None,
            "{} every image file the font links to, by name, with the images that use it: on the foreground and the background of every layer. `state` is ok, missing, changed (another file than the images were fitted to: links.update), unreadable (no image, or a damaged one) or tooLarge (not drawn); `held`: the font holds the file itself; `inFontFolder`: it is where links.copyToFontFolder puts it → {links: [{link, name, folder, path, state, problem?, format, pixelWidth?, pixelHeight?, held, inFontFolder, glyphs: [{glyph, layer, master, side, crop, locked}]}]}",
            has_doc,
            list
        ),
        cmd!(
            "links.relink",
            "Relink…",
            [],
            None,
            "{link: text, to: path, others?: bool (default true)} link every image of a file to the file `to`. `link` is what links.list gives, the path in the font, or the file's name when only one file has it. The same part of the page stays at the same place on the letter when the new file has another size. With `others`, other missing files are linked too: those that lie as they did beside the chosen one, or have the same name in its folder. Works in locked glyphs → {relinked: [{link, name, to, glyphs}], stillMissing: [name], cropsLost: [glyph]}",
            has_doc,
            relink
        )
        .files(const { &[FileParam::read("to").from_document()] }),
        cmd!(
            "links.update",
            "Update Links",
            [],
            None,
            "{links?: [text] (default: every changed file)} fit the images of changed files to the files as they are now: the same part of the page stays at the same place on the letter → {updated: [{link, name, glyphs}], cropsLost: [glyph]}",
            has_doc,
            update
        ),
        cmd!(
            "links.copyToFontFolder",
            "Copy to Font Folder",
            [],
            None,
            "{links?: [text] (default: every file that is not there yet)} copy image files to the font and link its images to the copies: into images/ of a font that is a folder, into \"<name> images\" beside a .glyphs file or package, and into the font itself when it is a single file or was never saved. No file is replaced; a name that is taken gets a number. A UFO takes its images in when it is saved and refuses this → {copied: [{link, name, path}], skipped: [{name, reason}], cropsLost: [glyph]}",
            can_copy,
            copy
        )
        .writes_files(),
    ]
}

// ── which one ───────────────────────────────────────────────────────────────────────────────────

fn named<'l>(s: &Session, p: &Params, links: &'l [Link], text: &str) -> Result<&'l Link> {
    s.find_link(links, text).ok_or_else(|| {
        let same = links.iter().filter(|link| link.name() == text || link.path == text).count();
        match same {
            0 => p.bad(format!("the font links to no file `{text}`")),
            _ => p.bad(format!("{same} files have the name `{text}`: give `link` as links.list has it")),
        }
    })
}

/// The links a list names, each once; `None` when there is no list.
fn wanted(s: &Session, p: &Params, links: &[Link]) -> Result<Option<Vec<Link>>> {
    let Some(texts) = p.opt_strings("links")? else { return Ok(None) };
    let mut out: Vec<Link> = Vec::new();
    for text in texts {
        let link = named(s, p, links, text)?;
        if out.iter().all(|one| one.id != link.id) {
            out.push(link.clone());
        }
    }
    Ok(Some(out))
}

/// How a link stands, as `links.list` names it.
pub fn state(s: &Session, link: &Link, facts: &Facts) -> &'static str {
    match &facts.trouble {
        Some((Trouble::Missing, _)) => "missing",
        Some((Trouble::Unreadable, _)) => "unreadable",
        Some((Trouble::TooLarge, _)) => "tooLarge",
        None if s.link_changed(link, facts) => "changed",
        None => "ok",
    }
}

fn why(facts: &Facts) -> String {
    facts.trouble.as_ref().map_or_else(|| "it is not an image file".into(), |(_, why)| why.clone())
}

// ── where copies go ─────────────────────────────────────────────────────────────────────────────

/// Where Copy to Font Folder puts files.
pub enum Place {
    /// Into the font.
    Inside,
    Folder(PathBuf),
}

/// `None` for a UFO, which takes its images in as it is saved, and without a document.
pub fn place(s: &Session) -> Option<Place> {
    let doc = s.active()?;
    let format = doc.file_format();
    if glyphcraft_model::is_ufo_family(format) {
        return None;
    }
    let has_folder = matches!(format, SourceFormat::NativeFolder | SourceFormat::Glyphs | SourceFormat::GlyphsPackage);
    match doc.image_base().filter(|_| has_folder && cfg!(not(target_arch = "wasm32"))) {
        Some(path) => {
            // As the files of links are spelled, which lie in it or not.
            let folder = beside(&std::path::absolute(&path).unwrap_or(path));
            Some(Place::Folder(crate::assets::normalize(&folder).unwrap_or(folder)))
        }
        None => Some(Place::Inside),
    }
}

/// Whether the file is where a copy of it would go.
pub fn is_there(place: &Place, link: &Link) -> bool {
    match place {
        Place::Inside => link.held,
        Place::Folder(folder) => link.file.as_ref().is_some_and(|file| file.starts_with(folder)),
    }
}

fn can_copy(s: &Session) -> std::result::Result<(), String> {
    has_doc(s)?;
    place(s).map(|_| ()).ok_or_else(|| "a UFO takes its images in when it is saved".into())
}

// ── commands ────────────────────────────────────────────────────────────────────────────────────

fn list(s: &mut Session, v: &Value) -> Result<Value> {
    Params::new("links.list", v)?;
    let (found, font, place) = (s.links()?, s.font()?, place(s));
    let mut out = Vec::with_capacity(found.len());
    for link in &found {
        let facts = s.link_facts(&link.stored);
        let glyphs: Vec<Value> = link
            .uses
            .iter()
            .map(|one| {
                let layer = font.glyph(&one.glyph).and_then(|glyph| glyph.layers.iter().find(|layer| layer.id == one.layer));
                let image = layer.and_then(|layer| links::image_at(layer, one.spot));
                json!({
                    "glyph": one.glyph, "layer": one.layer, "master": one.master,
                    "side": if one.spot.behind() { "background" } else { "foreground" },
                    "crop": image.and_then(|image| image.shown_crop()), "locked": image.is_some_and(|image| image.locked),
                })
            })
            .collect();
        let mut m = Map::new();
        m.insert("link".into(), json!(link.id));
        m.insert("name".into(), json!(link.name()));
        m.insert("folder".into(), json!(link.file.as_deref().and_then(Path::parent).map(|folder| folder.to_string_lossy())));
        m.insert("path".into(), json!(link.path));
        m.insert("state".into(), json!(state(s, link, &facts)));
        if let Some((_, why)) = &facts.trouble {
            m.insert("problem".into(), json!(why));
        }
        m.insert("format".into(), json!(crate::cmd::image::format_name(facts.format)));
        if let Some((width, height)) = facts.pixels {
            m.insert("pixelWidth".into(), json!(width));
            m.insert("pixelHeight".into(), json!(height));
        }
        m.insert("held".into(), json!(link.held));
        m.insert("inFontFolder".into(), json!(place.as_ref().is_some_and(|place| is_there(place, link))));
        m.insert("glyphs".into(), Value::Array(glyphs));
        out.push(Value::Object(m));
    }
    Ok(json!({ "links": out }))
}

/// A link on its way to another file.
struct Move {
    link: Link,
    /// The path the font stores for the new file.
    path: String,
    now: Linked,
    first: Option<Linked>,
}

/// Points the images of each at its new file, as one step. The glyphs that lost their crop come back.
fn repoint(s: &mut Session, label: &str, moves: &[Move]) -> Result<BTreeSet<String>> {
    s.edit_with(label, Lock::Relinks, |font, _| {
        let mut lost = BTreeSet::new();
        for one in moves {
            lost.extend(links::repoint(font, &one.link, &one.path, &one.now, one.first.as_ref())?);
            crate::kept_pages::follow_link(font, &one.link, &one.path);
        }
        let left: Vec<String> = moves.iter().flat_map(|one| one.link.records.iter().chain([&one.link.path])).cloned().collect();
        links::drop_unused(font, &left);
        Ok(lost)
    })
}

fn relink(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("links.relink", v)?;
    let (text, to, others) = (p.str("link")?, p.str("to")?, p.bool_or("others", true)?);
    let all = s.links()?;
    let link = named(s, &p, &all, text)?.clone();
    let path = s.stored_image_path(to).ok_or_else(|| p.bad(format!("`{to}` is not a usable file path")))?;
    let facts = s.link_facts(&path);
    let Some(now) = facts.linked.clone().filter(|_| facts.is_image()) else {
        return Err(p.bad(format!("`{to}` cannot be linked: {}", why(&facts))));
    };
    let chosen = s.asset_file(&path).and_then(|file| crate::assets::normalize(&file));
    let mut moves = vec![Move { first: s.first_seen(&link), path, now, link: link.clone() }];
    let mut still = Vec::new();
    if others {
        let missing: Vec<&Link> =
            all.iter().filter(|one| one.id != link.id && !one.held && !one.id.is_empty() && !s.assets().exists(&one.stored)).collect();
        if !missing.is_empty() {
            let found = chosen.as_deref().and_then(Path::parent).map(|folder| Beside::read(folder, &link, &missing)).unwrap_or_default();
            for other in missing {
                let there = found.places_of(other).into_iter().find_map(|file| {
                    let path = s.stored_image_path(file.to_str()?)?;
                    let facts = s.link_facts(&path);
                    let now = facts.linked.clone().filter(|_| facts.is_image())?;
                    Some(Move { first: s.first_seen(other), path, now, link: other.clone() })
                });
                match there {
                    Some(there) => moves.push(there),
                    None => still.push(other.name().to_owned()),
                }
            }
        }
    }
    let lost = repoint(s, "Relink", &moves)?;
    let relinked: Vec<Value> =
        moves.iter().map(|one| json!({ "link": one.link.id, "name": one.link.name(), "to": one.path, "glyphs": one.link.glyphs().len() })).collect();
    Ok(json!({ "relinked": relinked, "stillMissing": still, "cropsLost": lost }))
}

/// Where missing files may be, once one of them was found.
#[derive(Default)]
struct Beside {
    folder: PathBuf,
    /// The folder the found one was in.
    old: Option<PathBuf>,
    /// The names in `folder`, as [`same_name`] has them; `None` for one that two files share.
    names: HashMap<String, Option<PathBuf>>,
    /// The names several missing files have: a file of that name could be any of them.
    shared: BTreeSet<String>,
}

/// A name as file systems compare them that take capitals and accents in either form for the same.
fn same_name(name: &str) -> String {
    name.nfc().flat_map(char::to_lowercase).collect()
}

impl Beside {
    fn read(folder: &Path, found: &Link, missing: &[&Link]) -> Beside {
        let mut names: HashMap<String, Option<PathBuf>> = HashMap::new();
        for file in crate::file_access::read_dir(folder).into_iter().flatten().flatten().take(MAX_LOOKED_AT) {
            if let Some(name) = file.file_name().to_str() {
                names.entry(same_name(name)).and_modify(|one| *one = None).or_insert_with(|| Some(file.path()));
            }
        }
        let (mut seen, mut shared) = (BTreeSet::from([same_name(found.name())]), BTreeSet::new());
        for link in missing {
            let name = same_name(link.name());
            if !seen.insert(name.clone()) {
                shared.insert(name);
            }
        }
        Beside { folder: folder.to_owned(), old: found.file.as_deref().and_then(Path::parent).map(Path::to_path_buf), names, shared }
    }

    /// The likeliest first: as far from the chosen file as it was from the old one, then by its name in the same folder.
    fn places_of(&self, link: &Link) -> Vec<PathBuf> {
        let mut out = Vec::new();
        let text = link.file.as_deref().and_then(Path::to_str);
        if let (Some(old), Some(text)) = (&self.old, text)
            && let Some(offset) = crate::assets::relative_to(text, None, old)
            && let Some(file) = crate::assets::normalize(&self.folder.join(offset))
        {
            out.push(file);
        }
        let name = same_name(link.name());
        if !self.shared.contains(&name)
            && let Some(Some(file)) = self.names.get(&name)
        {
            out.push(file.clone());
        }
        out.dedup();
        out
    }
}

fn update(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("links.update", v)?;
    let all = s.links()?;
    let given = wanted(s, &p, &all)?;
    let asked = given.is_some();
    let mut moves = Vec::new();
    for link in given.unwrap_or(all) {
        let facts = s.link_facts(&link.stored);
        let Some(now) = facts.linked.clone().filter(|_| facts.is_image()) else {
            if asked {
                return Err(p.bad(format!("`{}` cannot be updated: {}", link.name(), why(&facts))));
            }
            continue;
        };
        if s.link_changed(&link, &facts) {
            moves.push(Move { first: s.first_seen(&link), path: link.path.clone(), now, link });
        }
    }
    let lost = if moves.is_empty() { BTreeSet::new() } else { repoint(s, "Update Links", &moves)? };
    let updated: Vec<Value> =
        moves.iter().map(|one| json!({ "link": one.link.id, "name": one.link.name(), "glyphs": one.link.glyphs().len() })).collect();
    Ok(json!({ "updated": updated, "cropsLost": lost }))
}

/// A file whose copy is ready for the font.
struct Ready {
    link: Link,
    now: Linked,
    first: Option<Linked>,
    copy: Copy,
}

enum Copy {
    /// For the font itself.
    Bytes(Arc<[u8]>),
    /// The path the font stores for the copy on disk.
    At(String),
}

/// The files and the folder made for copies, which go again when not everything was copied.
struct Made {
    folder: Option<PathBuf>,
    files: Writes,
}

impl Made {
    fn take_back(self) {
        #[cfg(not(target_arch = "wasm32"))]
        crate::own_pictures::take_back(&self.files);
        // Only an empty one goes.
        if let Some(folder) = self.folder {
            let _ = std::fs::remove_dir(folder);
        }
    }
}

fn copy(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("links.copyToFontFolder", v)?;
    let Some(place) = place(s) else { return Err(p.bad("a UFO takes its images in when it is saved")) };
    let all = s.links()?;
    let given = wanted(s, &p, &all)?;
    let asked = given.is_some();
    let links: Vec<Link> = given.unwrap_or(all).into_iter().filter(|link| !is_there(&place, link)).collect();
    let folder = match &place {
        Place::Folder(folder) if !folder.exists() => Some(folder.clone()),
        _ => None,
    };
    let mut made = Made { folder, files: Vec::new() };
    match copy_all(s, &p, &place, links, asked, &mut made) {
        Ok(reply) => Ok(reply),
        Err(e) => {
            made.take_back();
            Err(e)
        }
    }
}

fn copy_all(s: &mut Session, p: &Params, place: &Place, links: Vec<Link>, asked: bool, made: &mut Made) -> Result<Value> {
    let (mut ready, mut skipped) = (Vec::new(), Vec::new());
    // What the font would hold with those that are ready: one without room is not read into memory.
    let mut held = links::packed_bytes(&s.font()?.files);
    crate::work::plan(links.len());
    for link in links {
        // What was copied goes again.
        crate::work::check()?;
        crate::work::advance(1, link.name());
        let facts = s.link_facts(&link.stored);
        let size = facts.linked.as_ref().filter(|_| facts.is_image()).map(|linked| usize::try_from(linked.bytes).unwrap_or(usize::MAX));
        let full = size.filter(|_| matches!(place, Place::Inside)).and_then(|size| links::no_room(link.name(), held, size));
        let read = match (size, full) {
            (None, _) => Err(why(&facts)),
            (_, Some(full)) => Err(full),
            // The record is of the bytes that are copied, whatever the file holds by now.
            _ => s.assets().read(&link.stored).map_err(|e| e.to_string()).and_then(|bytes| {
                let facts = Facts::of(&link.stored, &bytes);
                let now = facts.linked.clone().filter(|_| facts.is_image()).ok_or_else(|| why(&facts))?;
                Ok((now, bytes))
            }),
        };
        let (now, bytes) = match read {
            Ok(read) => read,
            Err(why) if asked => return Err(p.bad(format!("`{}` cannot be copied: {why}", link.name()))),
            Err(why) => {
                skipped.push((link.name().to_owned(), why));
                continue;
            }
        };
        let copy = match place {
            Place::Inside => {
                held = held.saturating_add(bytes.len());
                Copy::Bytes(bytes)
            }
            Place::Folder(folder) => {
                let mut placing = Placing::new(folder.clone());
                let file = placing.put(link.name(), &bytes)?;
                let cannot = || EngineError::Io(format!("{} cannot be named in a font", file.display()));
                let path = file.to_str().and_then(|file| s.stored_image_path(file)).ok_or_else(cannot)?;
                let new = placing.writes.clone();
                for (file, _) in &new {
                    crate::cmd::file_io::check_write(file)?;
                }
                s.write_pictures(placing.writes)?;
                made.files.extend(new);
                Copy::At(path)
            }
        };
        ready.push(Ready { first: s.first_seen(&link), link, now, copy });
    }
    if ready.is_empty() {
        return Ok(reply(&[], &skipped, &BTreeSet::new()));
    }
    let (copied, lost) = s.edit_with("Copy to Font Folder", Lock::Relinks, |font, _| {
        let (mut copied, mut lost) = (Vec::new(), BTreeSet::new());
        for one in &ready {
            let path = match &one.copy {
                Copy::At(path) => path.clone(),
                Copy::Bytes(bytes) => match links::pack(font, one.link.name(), bytes) {
                    Ok(path) => path,
                    Err(why) if asked => return Err(p.bad(why)),
                    Err(why) => {
                        skipped.push((one.link.name().to_owned(), why));
                        continue;
                    }
                },
            };
            // A file that had changed is taken in as it is now.
            lost.extend(links::repoint(font, &one.link, &path, &one.now, one.first.as_ref())?);
            crate::kept_pages::follow_link(font, &one.link, &path);
            copied.push((one.link.id.clone(), one.link.name().to_owned(), path));
        }
        Ok((copied, lost))
    })?;
    Ok(reply(&copied, &skipped, &lost))
}

fn reply(copied: &[(String, String, String)], skipped: &[(String, String)], lost: &BTreeSet<String>) -> Value {
    let copied: Vec<Value> = copied.iter().map(|(link, name, path)| json!({ "link": link, "name": name, "path": path })).collect();
    let skipped: Vec<Value> = skipped.iter().map(|(name, reason)| json!({ "name": name, "reason": reason })).collect();
    json!({ "copied": copied, "skipped": skipped, "cropsLost": lost })
}
