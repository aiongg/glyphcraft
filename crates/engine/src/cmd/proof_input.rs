//! The font files `font.proof` reads: compiled fonts, Type 1 and bare CFF programs (through the
//! reader of `font.convert`) and sources, which are compiled in memory as the open document is.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use glyphcraft_model::{Font, Instance, Target};
use glyphcraft_tables::convert::{PsSource, read_postscript};
use serde_json::Value;

use super::file_io::{self, Input, InputKind};
use super::proof::{Built, Source};
use crate::params::Params;
use crate::{EngineError, Result, Session};

/// What compiling a source takes from the session, taken before the proof is made.
pub(super) struct Env {
    glyph_data: crate::glyph_data::CustomData,
    assets: Arc<dyn glyphcraft_color::AssetStore>,
    alignment_off: bool,
}

impl Env {
    pub(super) fn of(s: &Session) -> Env {
        Env {
            glyph_data: s.user_glyph_data.clone(),
            assets: s.assets(),
            alignment_off: s.settings().get_bool(super::shared::DISABLE_ALIGNMENT_FOR_IMPORTED) == Some(true),
        }
    }
}

/// A file of `fonts`, read but not yet compiled.
pub(super) enum Read {
    Compiled(Input),
    PostScript(Input),
    Source(PathBuf),
}

/// Reads `path` and says what it is by its content; a folder is a source.
pub(super) fn read(path: &str) -> Result<Read> {
    let path = Path::new(path);
    let held = glyphcraft_format::output::held(path).is_some();
    let folder = !held && (glyphcraft_format::output::held_dir(path) || path.is_dir());
    if folder {
        return Ok(Read::Source(path.to_path_buf()));
    }
    let input = file_io::read_input(path)?;
    if input.kind.is_font() {
        return Ok(Read::Compiled(input));
    }
    if input.kind == InputKind::Ttx {
        return Err(EngineError::Unsupported(format!("proofs of TTX text ({}): compile it with tables.import first", path.display())));
    }
    Ok(match PsSource::sniff(&input.bytes) {
        Some(_) => Read::PostScript(input),
        None => Read::Source(input.path),
    })
}

/// The Type 1 font or bare CFF table of `input` as an OpenType font.
pub(super) fn postscript(input: Input) -> Result<Input> {
    let ps = read_postscript(&input.bytes).map_err(super::file_io::input_error)?;
    let bytes = glyphcraft_tables::write(&ps.font, &glyphcraft_tables::WriteOptions::default())?;
    Ok(Input { path: input.path, bytes, kind: InputKind::Cff })
}

/// The source at `path` compiled in memory at the master or instance `p` names, or at `location`
/// (user coordinates; axes left out sit at their default), `shaped` with its layout tables.
pub(super) fn compile(env: &Env, p: &Params<'_>, path: &Path, location: &[([u8; 4], f64)], shaped: bool) -> Result<Built> {
    let mut native = false;
    let (font, _) = crate::io::open_source(path, None, &mut native)?;
    let mut warnings = Vec::new();
    let font = crate::linked::resolve(&font, Some(path), &mut warnings)?.unwrap_or(font);
    // As `file.open` does: a native file holds its composites' positions, others may not.
    let mut font = if native { font } else { super::shared::align_unless(env.alignment_off, font, &mut warnings).0 };
    let at = if location.is_empty() { None } else { Some(add_instance(&mut font, p, location)?) };
    let glyph_data = crate::project::glyph_data_for(&env.glyph_data, &font, path, &mut warnings)?;
    let source = Source::from_file(path.to_path_buf(), font, glyph_data, Arc::clone(&env.assets));
    match at {
        Some((label, target)) => source.build_target(&mut Default::default(), label, target, shaped),
        None => source.build(&mut Default::default(), p, shaped),
    }
}

/// Adds an instance at `location` to the copy of the source that is compiled, and returns its
/// label and target. A value outside an axis's range is clamped to it, as for a compiled font.
fn add_instance(font: &mut Font, p: &Params<'_>, location: &[([u8; 4], f64)]) -> Result<(String, Target)> {
    use glyphcraft_model::axes;
    if font.axes.is_empty() {
        return Err(p.bad("the source has no axes: leave `location` out"));
    }
    let default = axes::origin(font).or_else(|| font.masters.first()).map(|m| m.location.clone()).unwrap_or_default();
    let mut design: Vec<f64> = (0..font.axes.len()).map(|i| axes::design_value(&default, i)).collect();
    let mut parts = Vec::with_capacity(location.len());
    for (tag, value) in location {
        let name = String::from_utf8_lossy(tag).trim_end().to_string();
        let found = font.axes.iter().position(|a| a.tag.chars().take(4).collect::<String>().trim_end() == name);
        let i = found.ok_or_else(|| p.bad(format!("the source has no axis `{name}`")))?;
        let range = axes::range(font, i);
        // Not f64::clamp: a source may state a minimum above its maximum.
        let user = value.max(range.minimum).min(range.maximum);
        if let Some(slot) = design.get_mut(i) {
            *slot = axes::mapping(font, i).to_design(user);
        }
        parts.push(format!("{name}={user}"));
    }
    let label = parts.join(" ");
    let index = font.instances.len();
    Arc::make_mut(&mut font.instances).push(Instance { name: label.clone(), location: design, ..Instance::default() });
    Ok((label, Target::Instance(index)))
}

/// Largest `glyphNotes` file, most points it marks and most lines and characters per line of one
/// glyph's note.
const MAX_NOTES_FILE: usize = 1 << 20;
const MAX_NOTE_POINTS: usize = 10_000;
const MAX_NOTE_LINES: usize = 16;
const MAX_NOTE_CHARS: usize = 200;
/// Largest coordinate of a marked point.
const MAX_POINT: f64 = 100_000.0;

/// The notes file: each line holds a glyph name followed by words and `x,y` points in font units;
/// the words of a line are printed as one line, the points marked on the drawing. Lines starting
/// with `#` and blank lines are skipped; a glyph may take several lines.
pub(super) fn glyph_notes(p: &Params<'_>) -> Result<Vec<glyphcraft_proof::GlyphNote>> {
    let Some(path) = p.get("glyphNotes").and_then(Value::as_str) else {
        return match p.get("glyphNotes") {
            None => Ok(Vec::new()),
            Some(_) => Err(p.bad("`glyphNotes` is the path of a file")),
        };
    };
    let input = file_io::read_input_up_to(Path::new(path), MAX_NOTES_FILE)?;
    if input.bytes.len() > MAX_NOTES_FILE {
        return Err(p.bad(format!("the notes file is larger than {MAX_NOTES_FILE} bytes")));
    }
    parse_notes(&String::from_utf8_lossy(&input.bytes)).map_err(|m| p.bad(format!("glyphNotes: {m}")))
}

fn parse_notes(text: &str) -> std::result::Result<Vec<glyphcraft_proof::GlyphNote>, String> {
    let mut notes: Vec<glyphcraft_proof::GlyphNote> = Vec::new();
    let mut by_name = std::collections::HashMap::new();
    let mut total = 0usize;
    for (number, line) in text.trim_start_matches('\u{feff}').lines().enumerate() {
        let line = line.trim();
        if line.starts_with('#') {
            continue;
        }
        let mut items = line.split_whitespace();
        let Some(name) = items.next() else { continue };
        let index = *by_name.entry(name.to_string()).or_insert_with(|| {
            notes.push(glyphcraft_proof::GlyphNote { glyph: name.to_string(), ..Default::default() });
            notes.len() - 1
        });
        let Some(note) = notes.get_mut(index) else { continue };
        let mut words: Vec<&str> = Vec::new();
        for item in items {
            let coordinate = |t: &str| t.parse::<f64>().ok().filter(|v| v.is_finite() && v.abs() <= MAX_POINT);
            match item.split_once(',').and_then(|(x, y)| Some([coordinate(x)?, coordinate(y)?])) {
                Some(point) => {
                    total += 1;
                    if total > MAX_NOTE_POINTS {
                        return Err(format!("it marks more than {MAX_NOTE_POINTS} points"));
                    }
                    note.points.push(point);
                }
                None => words.push(item),
            }
        }
        if words.is_empty() {
            continue;
        }
        let words = words.join(" ");
        if words.chars().count() > MAX_NOTE_CHARS || note.lines.len() >= MAX_NOTE_LINES {
            return Err(format!("line {}: a glyph takes at most {MAX_NOTE_LINES} lines of {MAX_NOTE_CHARS} characters", number + 1));
        }
        note.lines.push(words);
    }
    Ok(notes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn notes_split_into_lines_and_points_per_glyph() {
        let notes = parse_notes("# header\nA thin apex 10,-20\n\nB 1,2\nA second , 1,x\n").unwrap();
        assert_eq!(notes.len(), 2);
        assert_eq!(notes[0].lines, ["thin apex", "second , 1,x"]);
        assert_eq!(notes[0].points, [[10.0, -20.0]]);
        assert!(notes[1].lines.is_empty());
        assert!(parse_notes(&"A w\n".repeat(MAX_NOTE_LINES + 1)).is_err());
        assert!(parse_notes(&format!("A {}", "x".repeat(MAX_NOTE_CHARS + 1))).is_err());
        assert!(parse_notes(&"A 1,1\n".repeat(MAX_NOTE_POINTS + 1)).is_err());
    }
}
