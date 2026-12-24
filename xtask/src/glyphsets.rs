//! `cargo xtask glyphsets`: the sources of the built-in language and glyph-set data.
//!
//! The pins are in `xtask/glyphsets.toml`. `--fetch` downloads the Unicode CLDR locale files, the
//! Google Fonts language data and the Google Fonts glyph sets at their commits (a sparse, blob-less git fetch of the listed
//! paths, as `glyphdata --fetch` does) into `data-sources/glyphsets/` (git-ignored). `--generate`
//! builds `crates/glyphdata/data/sets.bin` and writes the licence notices beside it. The sources
//! stay out of `corpus/` because the corpus tests read every `.glyphs` file there, and the glyph
//! set files are lists, not fonts.
//!
//! Languages: every CLDR locale whose file, in `common/main` or `exemplars/main`, has its own main
//! exemplar set (`<exemplarCharacters>` without a `type` or `alt`), parsed as a UnicodeSet. Strings
//! such as `{dž}` add each of their characters and are also kept as sequences, with their uppercase
//! form. CLDR lists letters in lowercase, so each character's uppercase form is added when it is a
//! single character ([`capital`]). The `auxiliary`, `numbers` and `punctuation` sets are kept beside
//! the letters. A language is listed under the glyph database's script that most of its characters
//! belong to (characters of the Unicode scripts Common and Inherited do not count); a letter of
//! another script is left out unless the pins name it.
//! Its English name comes from `en.xml`: the longest leading run of subtags with a language name,
//! then the script, region and variant names in brackets; the language subtag registry names the
//! languages `en.xml` does not. Its own name comes from its own file. How many people use it is summed over the
//! territories of CLDR's `supplementalData.xml` ([`speakers`]).
//!
//! The entries of the Google Fonts language data the pins list are read the same way, from the
//! textproto fields `base`, `auxiliary`, `marks`, `numerals`, `punctuation` and `autonym`.
//!
//! Languages neither source has letters for are entries of our own in `xtask/languages.toml` ([`OwnEntry`]). A source
//! with the same id wins over them.
//!
//! Glyph sets: each `data/results/glyphs/<file>.glyphs` listed in the pins, read for every glyph's
//! name and code point.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::process::Command;

use glyphcraft_glyphdata::GlyphData;
use glyphcraft_glyphdata::sets::{GlyphSet, Language, SetGlyph, Sets, capital, is_mark, marks_of};
use toml::Table;

use crate::glyphdata::GitPin;

pub struct SetPin {
    pub file: String,
    pub id: String,
    pub name: String,
    pub script: String,
    pub default: bool,
}

pub struct Pins {
    pub cldr: GitPin,
    /// The Google Fonts language data.
    pub languages: GitPin,
    /// The entries used of it, by file name without `.textproto`.
    pub entries: Vec<String>,
    /// The letters of another script a language really writes, `*` for all.
    pub other_scripts: BTreeMap<String, String>,
    pub cldr_release: String,
    pub glyphsets: GitPin,
    pub sets: Vec<SetPin>,
}

const TOML: &str = "xtask/glyphsets.toml";
const OWN_TOML: &str = "xtask/languages.toml";

/// A language of `xtask/languages.toml`. The letters are written as [`listed`] reads them.
#[derive(Clone, Debug, Default)]
struct OwnEntry {
    id: String,
    name: String,
    own_name: String,
    script: String,
    letters: String,
    digraphs: String,
    marks: String,
    extra: String,
    figures: String,
    punctuation: String,
}

/// The entries of our own, from the text of `xtask/languages.toml`. A misspelt field is an error, not a missing letter.
fn own_entries(text: &str) -> Result<Vec<OwnEntry>, String> {
    let t: Table = text.parse().map_err(|e| format!("{OWN_TOML}: {e}"))?;
    let mut out: Vec<OwnEntry> = Vec::new();
    for (i, fields) in t.get("language").and_then(|v| v.as_array()).map(Vec::as_slice).unwrap_or(&[]).iter().enumerate() {
        let fields = fields.as_table().ok_or_else(|| format!("{OWN_TOML}: `language` is a list of tables"))?;
        let mut entry = OwnEntry::default();
        let mut sources = 0;
        for (key, value) in fields {
            if key == "source" {
                sources = value.as_array().map_or(0, |a| a.iter().filter(|s| s.as_str().is_some_and(|s| !s.trim().is_empty())).count());
                continue;
            }
            let place = match key.as_str() {
                "id" => &mut entry.id,
                "name" => &mut entry.name,
                "own_name" => &mut entry.own_name,
                "script" => &mut entry.script,
                "letters" => &mut entry.letters,
                "digraphs" => &mut entry.digraphs,
                "marks" => &mut entry.marks,
                "extra" => &mut entry.extra,
                "figures" => &mut entry.figures,
                "punctuation" => &mut entry.punctuation,
                _ => return Err(format!("{OWN_TOML}: [[language]] {} has an unknown field `{key}`", i + 1)),
            };
            *place = value.as_str().ok_or_else(|| format!("{OWN_TOML}: `{key}` of [[language]] {} is not a text", i + 1))?.to_string();
        }
        let blank = |text: &String| text.trim().is_empty();
        if [&entry.id, &entry.name, &entry.own_name, &entry.script, &entry.letters].into_iter().any(blank) || sources == 0 {
            return Err(format!("{OWN_TOML}: [[language]] {} needs an id, a name, an own_name, a script, letters and a source", i + 1));
        }
        if out.iter().any(|e| e.id == entry.id) {
            return Err(format!("{OWN_TOML}: {} stands twice", entry.id));
        }
        out.push(entry);
    }
    Ok(out)
}

/// Adds the entries of our own to the languages of the sources, which win.
fn add_own(data: &GlyphData, entries: &[OwnEntry], out: &mut Vec<Language>, notes: &mut Vec<String>) -> Result<(), String> {
    let sources = out.len();
    for entry in entries {
        let id = &entry.id;
        if out.iter().any(|l| &l.id == id) {
            notes.push(format!("{id}: a source has it, the entry in {OWN_TOML} is not used and can go"));
            continue;
        }
        let mut main = listed(&entry.letters);
        let digraphs = listed(&entry.digraphs);
        main.characters.extend(digraphs.characters);
        main.strings.extend(digraphs.strings);
        let written = Written {
            main,
            extra: listed(&entry.extra),
            marks: listed(&entry.marks).characters,
            figures: listed(&entry.figures).characters,
            punctuation: listed(&entry.punctuation).characters,
        };
        let names = (id.clone(), entry.name.clone(), entry.own_name.clone());
        // No letters of another script are meant here, so none is left out.
        let kept = BTreeMap::from([(id.clone(), "*".to_string())]);
        let language = language(data, &kept, names, written, notes).ok_or_else(|| format!("{OWN_TOML}: {id}: no script for its letters"))?;
        if language.script != entry.script {
            return Err(format!("{OWN_TOML}: {id} is of the script {}, its letters are {}", entry.script, language.script));
        }
        let same = |l: &&Language| l.script == language.script && l.id.split('-').next() == id.split('-').next();
        let near: Vec<&str> = out.iter().take(sources).filter(same).map(|l| l.id.as_str()).collect();
        if !near.is_empty() {
            notes.push(format!("{id}: a source has the language in this script as {}: is the entry in {OWN_TOML} still needed?", near.join(", ")));
        }
        out.push(language);
    }
    Ok(())
}

fn git_pin(t: &Table, key: &str) -> Result<GitPin, String> {
    let s = t.get(key).and_then(|v| v.as_table()).ok_or_else(|| format!("{TOML}: no [{key}]"))?;
    let get = |k: &str| s.get(k).and_then(|v| v.as_str()).unwrap_or("").to_string();
    let paths = s
        .get("paths")
        .and_then(|v| v.as_array())
        .map(|a| a.iter().filter_map(|x| x.as_str().map(str::to_string)).collect::<Vec<_>>())
        .unwrap_or_default();
    let pin = GitPin { repo: get("repo"), commit: get("commit"), paths };
    if pin.commit.len() != 40 || !pin.commit.chars().all(|c| c.is_ascii_hexdigit()) || !pin.repo.starts_with("https://") || pin.paths.is_empty() {
        return Err(format!("{TOML}: [{key}] needs an https repo, a 40-digit commit and paths"));
    }
    Ok(pin)
}

pub fn pins(root: &Path) -> Result<Pins, String> {
    let path = root.join(TOML);
    let t: Table =
        std::fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?.parse().map_err(|e| format!("{}: {e}", path.display()))?;
    let cldr_release = t.get("cldr").and_then(|c| c.get("release")).and_then(|v| v.as_str()).unwrap_or("").to_string();
    if cldr_release.is_empty() {
        return Err(format!("{TOML}: [cldr] needs a release"));
    }
    let mut sets = Vec::new();
    for (i, s) in t.get("set").and_then(|v| v.as_array()).map(Vec::as_slice).unwrap_or(&[]).iter().enumerate() {
        let get = |k: &str| s.get(k).and_then(|v| v.as_str()).unwrap_or("").to_string();
        let pin = SetPin {
            file: get("file"),
            id: get("id"),
            name: get("name"),
            script: get("script"),
            default: s.get("default").and_then(|v| v.as_bool()).unwrap_or(false),
        };
        if pin.file.is_empty() || pin.id.is_empty() || pin.name.is_empty() || !is_script_id(&pin.script) {
            return Err(format!("{TOML}: [[set]] {} needs a file, an id, a name and a script id", i + 1));
        }
        if sets.iter().any(|p: &SetPin| p.id == pin.id || p.file == pin.file) {
            return Err(format!("{TOML}: [[set]] {} repeats an id or a file", pin.id));
        }
        sets.push(pin);
    }
    if sets.is_empty() {
        return Err(format!("{TOML}: no [[set]]"));
    }
    let entries: Vec<String> = t
        .get("languages")
        .and_then(|l| l.get("entries"))
        .and_then(|v| v.as_array())
        .map(|a| a.iter().filter_map(|x| x.as_str().map(str::to_string)).collect())
        .unwrap_or_default();
    if entries.is_empty() || entries.iter().any(|e| e.is_empty() || !e.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')) {
        return Err(format!("{TOML}: [languages] needs entries, each a file name of letters, digits and `_`"));
    }
    let other_scripts = t
        .get("letters_of_other_scripts")
        .and_then(|v| v.as_table())
        .map(|t| t.iter().filter_map(|(id, v)| Some((id.clone(), v.as_str()?.to_string()))).collect())
        .unwrap_or_default();
    Ok(Pins {
        cldr: git_pin(&t, "cldr")?,
        languages: git_pin(&t, "languages")?,
        entries,
        other_scripts,
        cldr_release,
        glyphsets: git_pin(&t, "glyphsets")?,
        sets,
    })
}

pub fn dir(root: &Path) -> PathBuf {
    root.join("data-sources/glyphsets")
}

/// A script id as the sidebar accepts it for a script without glyph names: lowercase letters, digits, `_` or `-`.
fn is_script_id(s: &str) -> bool {
    !s.is_empty() && s.len() <= 64 && s.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_' || c == '-')
}

fn git(dir: &Path, args: &[&str]) -> Result<String, String> {
    let out = Command::new("git").current_dir(dir).args(args).output().map_err(|e| format!("git {}: {e}", args.join(" ")))?;
    if out.status.success() {
        Ok(String::from_utf8_lossy(&out.stdout).trim().to_string())
    } else {
        Err(format!("git {}: {}", args.join(" "), String::from_utf8_lossy(&out.stderr).trim()))
    }
}

fn fetch_git(dir: &Path, pin: &GitPin) -> Result<(), String> {
    let mut sparse = vec!["sparse-checkout", "set", "--no-cone"];
    sparse.extend(pin.paths.iter().map(String::as_str));
    if dir.join(".git").exists() && git(dir, &["rev-parse", "HEAD"]).ok().as_deref() == Some(pin.commit.as_str()) {
        // The pins may name more paths than at the last fetch.
        return git(dir, &sparse).map(|_| ());
    }
    std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    if !dir.join(".git").exists() {
        git(dir, &["init", "-q"])?;
        git(dir, &["remote", "add", "origin", &pin.repo])?;
    }
    eprintln!("fetching {} at {}…", pin.repo, &pin.commit[..12]);
    git(dir, &["fetch", "-q", "--depth", "1", "--filter=blob:none", "origin", &pin.commit])?;
    git(dir, &sparse)?;
    git(dir, &["checkout", "-q", "--detach", "FETCH_HEAD"])?;
    Ok(())
}

fn read(path: &Path) -> Result<String, String> {
    std::fs::read_to_string(path).map_err(|e| format!("{}: {e} (run `cargo xtask glyphsets --fetch`)", path.display()))
}

fn check_head(d: &Path, name: &str, pin: &GitPin) -> Result<(), String> {
    if git(&d.join(name), &["rev-parse", "HEAD"]).unwrap_or_default() != pin.commit {
        return Err(format!("data-sources/glyphsets/{name} is not at the pinned commit (run `cargo xtask glyphsets --fetch`)"));
    }
    Ok(())
}

// ── A little XML, enough for CLDR's locale files ────────────────────────────────────────────────

/// `text` with `&amp;`, `&lt;`, `&gt;`, `&quot;`, `&apos;` and numeric references decoded.
fn unescape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find('&') {
        out.push_str(&rest[..at]);
        let tail = &rest[at..];
        let Some(end) = tail.find(';') else {
            out.push_str(tail);
            return out;
        };
        let entity = &tail[1..end];
        let decoded = match entity {
            "amp" => Some('&'),
            "lt" => Some('<'),
            "gt" => Some('>'),
            "quot" => Some('"'),
            "apos" => Some('\''),
            e if e.starts_with("#x") || e.starts_with("#X") => u32::from_str_radix(&e[2..], 16).ok().and_then(char::from_u32),
            e if e.starts_with('#') => e[1..].parse::<u32>().ok().and_then(char::from_u32),
            _ => None,
        };
        match decoded {
            Some(c) => out.push(c),
            None => out.push_str(&tail[..=end]),
        }
        rest = &tail[end + 1..];
    }
    out.push_str(rest);
    out
}

fn strip_comments(xml: &str) -> String {
    let mut out = String::with_capacity(xml.len());
    let mut rest = xml;
    while let Some(at) = rest.find("<!--") {
        out.push_str(&rest[..at]);
        match rest[at..].find("-->") {
            Some(end) => rest = &rest[at + end + 3..],
            None => return out,
        }
    }
    out.push_str(rest);
    out
}

/// Every `<tag attr="…">text</tag>` (or `<tag …/>`) in `xml`: its attributes and its text, decoded.
fn elements(xml: &str, tag: &str) -> Vec<(BTreeMap<String, String>, String)> {
    let open = format!("<{tag}");
    let close = format!("</{tag}>");
    let mut out = Vec::new();
    let mut rest = xml;
    while let Some(at) = rest.find(&open) {
        let after = &rest[at + open.len()..];
        // `<tag` must not be the start of a longer name.
        if !after.starts_with(|c: char| c.is_whitespace() || c == '>' || c == '/') {
            rest = after;
            continue;
        }
        let Some(gt) = after.find('>') else { break };
        let head = &after[..gt];
        let attrs = attributes(head.trim_end_matches('/'));
        if head.ends_with('/') {
            out.push((attrs, String::new()));
            rest = &after[gt + 1..];
            continue;
        }
        let body = &after[gt + 1..];
        let Some(end) = body.find(&close) else { break };
        out.push((attrs, unescape(&body[..end])));
        rest = &body[end + close.len()..];
    }
    out
}

fn attributes(head: &str) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    let mut rest = head;
    while let Some(eq) = rest.find('=') {
        let name = rest[..eq].trim().to_string();
        let after = rest[eq + 1..].trim_start();
        let Some(quote) = after.chars().next().filter(|c| *c == '"' || *c == '\'') else { break };
        let Some(end) = after[1..].find(quote) else { break };
        out.insert(name, unescape(&after[1..end + 1]));
        rest = &after[end + 2..];
    }
    out
}

/// The text of the elements `<tag type="…">` inside `<section>` that have no `alt`, by type.
fn display_names(xml: &str, section: &str, tag: &str) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    for (_, body) in elements(xml, section) {
        for (attrs, text) in elements(&body, tag) {
            if let Some(t) = attrs.get("type")
                && !attrs.contains_key("alt")
                && !text.trim().is_empty()
            {
                out.entry(t.clone()).or_insert_with(|| text.trim().to_string());
            }
        }
    }
    out
}

/// The first name of each language in the language subtag registry, by subtag. Records are parted by `%%`; a line that
/// begins with two spaces goes on with the one before.
fn registry_names(text: &str) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    for record in text.split("%%") {
        let joined = record.replace("\r\n", "\n").replace("\n  ", " ");
        let field = |name: &str| joined.lines().find_map(|l| l.strip_prefix(name)).map(str::trim).filter(|v| !v.is_empty());
        if field("Type:") == Some("language")
            && let (Some(tag), Some(name)) = (field("Subtag:"), field("Description:"))
        {
            out.insert(tag.to_string(), name.to_string());
        }
    }
    out
}

/// English display names from CLDR's `en.xml`, with the registry's for the languages it does not name.
struct Names {
    languages: BTreeMap<String, String>,
    scripts: BTreeMap<String, String>,
    territories: BTreeMap<String, String>,
    variants: BTreeMap<String, String>,
}

impl Names {
    fn read(en_xml: &str, registry: &str) -> Names {
        let xml = strip_comments(en_xml);
        let mut languages = registry_names(registry);
        languages.extend(display_names(&xml, "languages", "language"));
        Names {
            languages,
            scripts: display_names(&xml, "scripts", "script"),
            territories: display_names(&xml, "territories", "territory"),
            variants: display_names(&xml, "variants", "variant"),
        }
    }

    fn qualifier(&self, subtag: &str) -> String {
        let is_script = subtag.len() == 4 && subtag.starts_with(|c: char| c.is_ascii_uppercase());
        let is_region = (subtag.len() == 2 && subtag.chars().all(|c| c.is_ascii_uppercase()))
            || (subtag.len() == 3 && subtag.chars().all(|c| c.is_ascii_digit()));
        let found = if is_script {
            self.scripts.get(subtag)
        } else if is_region {
            self.territories.get(subtag)
        } else {
            self.variants.get(&subtag.to_ascii_uppercase())
        };
        found.cloned().unwrap_or_else(|| subtag.to_string())
    }

    /// `sr_Latn_BA` → `Serbian (Latin, Bosnia & Herzegovina)`; `zh_Hant` → `Traditional Chinese`.
    fn english(&self, locale: &str) -> String {
        let parts: Vec<&str> = locale.split('_').collect();
        for k in (1..=parts.len()).rev() {
            if let Some(base) = self.languages.get(&parts[..k].join("_")) {
                let quals: Vec<String> = parts[k..].iter().map(|p| self.qualifier(p)).collect();
                return if quals.is_empty() { base.clone() } else { format!("{base} ({})", quals.join(", ")) };
            }
        }
        locale.replace('_', "-")
    }
}

// ── UnicodeSet, the subset CLDR's exemplar sets use ─────────────────────────────────────────────

/// Largest range `a-z` accepted in a set.
const MAX_RANGE: u32 = 0x1_0000;

/// One character at `i`, with escapes (`\uXXXX`, `\UXXXXXXXX`, `\x{…}`, `\` before any other
/// character); returns it and the position after it.
fn set_char(chars: &[char], i: usize) -> Result<(u32, usize), String> {
    let c = *chars.get(i).ok_or("a set ends early")?;
    if c != '\\' {
        return Ok((c as u32, i + 1));
    }
    let next = *chars.get(i + 1).ok_or("a set ends with `\\`")?;
    let hex = |from: usize, len: usize| -> Result<u32, String> {
        let digits: String = chars.get(from..from + len).ok_or("a short escape")?.iter().collect();
        u32::from_str_radix(&digits, 16).map_err(|_| format!("a bad escape `{digits}`"))
    };
    match next {
        'u' => Ok((hex(i + 2, 4)?, i + 6)),
        'U' => Ok((hex(i + 2, 8)?, i + 10)),
        'x' if chars.get(i + 2) == Some(&'{') => {
            let end = (i + 3..chars.len()).find(|&j| chars[j] == '}').ok_or("an unclosed `\\x{`")?;
            Ok((hex(i + 3, end - i - 3)?, end + 1))
        }
        'x' => Ok((hex(i + 2, 2)?, i + 4)),
        other => Ok((other as u32, i + 2)),
    }
}

/// The code points of a UnicodeSet such as `[a b {dž} c-e ́]`, and those among them that stand by themselves, not only
/// in a string of several characters.
fn unicode_set(text: &str) -> Result<(BTreeSet<u32>, BTreeSet<u32>), String> {
    let inner = text.trim().strip_prefix('[').and_then(|t| t.strip_suffix(']')).ok_or("a set is not in brackets")?;
    let chars: Vec<char> = inner.chars().collect();
    let mut out = BTreeSet::new();
    let mut alone = BTreeSet::new();
    let mut last: Option<u32> = None;
    let mut i = 0;
    while let Some(&c) = chars.get(i) {
        match c {
            c if c.is_whitespace() => i += 1,
            '{' => {
                i += 1;
                let mut string = Vec::new();
                loop {
                    match chars.get(i) {
                        None => return Err("an unclosed `{`".into()),
                        Some('}') => {
                            i += 1;
                            break;
                        }
                        Some(_) => {
                            let (cp, next) = set_char(&chars, i)?;
                            string.push(cp);
                            i = next;
                        }
                    }
                }
                if string.len() == 1 {
                    alone.extend(&string);
                }
                out.extend(string);
                last = None;
            }
            '-' if last.is_some() && chars.get(i + 1).is_some() => {
                // Whitespace inside a set means nothing, also around `-`.
                let from = (i + 1..chars.len()).find(|&j| !chars[j].is_whitespace()).ok_or("a range has no end")?;
                let (end, next) = set_char(&chars, from)?;
                let start = last.unwrap_or(end);
                if end < start || end - start > MAX_RANGE {
                    return Err(format!("a bad range {start:X}-{end:X}"));
                }
                alone.extend(start..=end);
                last = None;
                i = next;
            }
            '[' | ']' | '^' | '$' | '&' => return Err(format!("set syntax `{c}` is not supported")),
            _ => {
                let (cp, next) = set_char(&chars, i)?;
                alone.insert(cp);
                last = Some(cp);
                i = next;
            }
        }
    }
    out.extend(&alone);
    if out.iter().any(|&cp| char::from_u32(cp).is_none()) {
        return Err("a set holds something that is not a character".into());
    }
    Ok((out, alone))
}

/// The `{…}` strings of two or more characters in a UnicodeSet [`unicode_set`] accepts.
fn unicode_strings(text: &str) -> Result<BTreeSet<String>, String> {
    let chars: Vec<char> = text.trim().chars().collect();
    let mut out = BTreeSet::new();
    let mut string: Option<String> = None;
    let mut i = 0;
    while let Some(&c) = chars.get(i) {
        match c {
            '{' => {
                string = Some(String::new());
                i += 1;
            }
            '}' => {
                out.extend(string.take().filter(|s| s.chars().count() > 1));
                i += 1;
            }
            _ => {
                let (cp, next) = set_char(&chars, i)?;
                if let Some(s) = &mut string {
                    s.extend(char::from_u32(cp));
                }
                i = next;
            }
        }
    }
    Ok(out)
}

/// The strings with the uppercase form of each added.
fn with_uppercase_strings(strings: &BTreeSet<String>) -> Vec<String> {
    let mut out = strings.clone();
    out.extend(strings.iter().map(|s| s.chars().map(|c| capital(c).unwrap_or(c)).collect::<String>()));
    out.into_iter().collect()
}

/// The set with the single-character uppercase form of each character added.
fn with_uppercase(set: &BTreeSet<u32>) -> Vec<u32> {
    let mut out = set.clone();
    for &cp in set {
        let Some(c) = char::from_u32(cp) else { continue };
        if let Some(u) = capital(c) {
            out.insert(u as u32);
        }
    }
    out.into_iter().collect()
}

/// The script most of the characters belong to: the glyph database's id, or the Unicode script
/// name in lowercase when the database has none. Ties go to the first in alphabetical order.
fn script_of(data: &GlyphData, characters: &[u32]) -> Option<String> {
    let mut votes: BTreeMap<String, usize> = BTreeMap::new();
    for &cp in characters {
        let Some(unicode) = data.unicode_script(cp) else { continue };
        if matches!(unicode, "Common" | "Inherited" | "Unknown") {
            continue;
        }
        let id = match data.script_for_code_point(cp) {
            Some(s) => s.to_string(),
            None => unicode.to_lowercase().replace([' ', '-'], "_"),
        };
        *votes.entry(id).or_default() += 1;
    }
    let best = votes.values().copied().max()?;
    votes.into_iter().find(|(_, n)| *n == best).map(|(s, _)| s)
}

/// What an exemplar set lists.
#[derive(Clone, Debug, Default, PartialEq)]
struct Exemplars {
    /// Every character, those of the strings too.
    characters: BTreeSet<u32>,
    /// The strings of several characters.
    strings: BTreeSet<String>,
    /// The characters listed by themselves.
    alone: BTreeSet<u32>,
}

/// What a locale file writes for a set its parent locale gives.
const INHERITED: &str = "\u{2191}\u{2191}\u{2191}";

/// The text of an exemplar set in a locale file, the main one for `None`.
fn exemplar_text(xml: &str, kind: Option<&str>) -> Option<String> {
    let of_kind = |a: &BTreeMap<String, String>| a.get("type").map(String::as_str) == kind && !a.contains_key("alt");
    let (_, text) = elements(xml, "exemplarCharacters").into_iter().find(|(a, _)| of_kind(a))?;
    Some(text.trim().to_string()).filter(|t| !t.is_empty())
}

/// The main exemplar set of a locale file, `None` when it has none of its own.
fn main_exemplars(xml: &str) -> Result<Option<Exemplars>, String> {
    match exemplar_text(xml, None) {
        Some(text) if text != INHERITED => parsed(&text),
        _ => Ok(None),
    }
}

/// Another exemplar set of a locale, from its file in the first of `folders` that has one or from those of the locales
/// it is a region or variant of. The root locale's set stands only where a file says it is inherited.
fn other_exemplars(folders: [&Path; 2], locale: &str, kind: &str) -> Result<Option<Exemplars>, String> {
    let (mut file, mut inherits) = (locale, false);
    loop {
        let xml = folders.iter().find_map(|f| std::fs::read_to_string(f.join(format!("{file}.xml"))).ok()).unwrap_or_default();
        match exemplar_text(&strip_comments(&xml), Some(kind)) {
            Some(text) if text == INHERITED => inherits = true,
            Some(text) => return parsed(&text),
            None => {}
        }
        file = match file.rsplit_once('_') {
            Some((shorter, last)) if !is_script_subtag(last) => shorter,
            _ if inherits && file != "root" => "root",
            _ => return Ok(None),
        };
    }
}

/// An exemplar set as it is written, `None` when it is empty.
fn parsed(text: &str) -> Result<Option<Exemplars>, String> {
    let (characters, alone) = unicode_set(text)?;
    Ok(if characters.is_empty() { None } else { Some(Exemplars { characters, strings: unicode_strings(text)?, alone }) })
}

/// What a source says of a language's letters and signs.
#[derive(Default)]
struct Written {
    main: Exemplars,
    extra: Exemplars,
    /// Marks the source names beside the letters.
    marks: BTreeSet<u32>,
    figures: BTreeSet<u32>,
    punctuation: BTreeSet<u32>,
}

/// Puts a language together. `None`, with a note, when no script can be told from its letters.
fn language(
    data: &GlyphData,
    other_scripts: &BTreeMap<String, String>,
    (id, name, own_name): (String, String, String),
    mut written: Written,
    notes: &mut Vec<String>,
) -> Option<Language> {
    let characters: Vec<u32> = written.main.characters.iter().copied().collect();
    let Some(script) = script_of(data, &characters).filter(|s| data.has_script(s) || is_script_id(s)) else {
        notes.push(format!("{id}: no script for its characters, left out"));
        return None;
    };
    let kept = other_scripts.get(&id).map(String::as_str).unwrap_or_default();
    if kept != "*" {
        let own: BTreeSet<&str> = characters
            .iter()
            .filter(|c| script_of(data, &[**c]).as_deref() == Some(script.as_str()))
            .filter_map(|c| data.unicode_script(*c))
            .collect();
        let stray = |c: u32| {
            let of = data.unicode_script(c).unwrap_or("Unknown");
            !matches!(of, "Common" | "Inherited" | "Unknown") && !own.contains(of) && !kept.chars().any(|k| u32::from(k) == c)
        };
        let strays: String = characters.iter().filter(|c| stray(**c)).filter_map(|c| char::from_u32(*c)).collect();
        if !strays.is_empty() {
            notes.push(format!("{id}: letters of another script left out: {strays}"));
            written.main.characters.retain(|c| !stray(*c));
            written.main.alone.retain(|c| !stray(*c));
            written.main.strings.retain(|s| !s.chars().any(|c| stray(u32::from(c))));
        }
    }
    let characters = with_uppercase(&written.main.characters);
    let sequences = with_uppercase_strings(&written.main.strings);
    let mut marks: BTreeSet<u32> = marks_of(data, &characters).into_iter().collect();
    marks.extend(&written.marks);
    let listed_alone = written.main.alone.iter().chain(&written.extra.alone).chain(&written.marks);
    let free_marks: BTreeSet<u32> = listed_alone.copied().filter(|c| is_mark(data, *c)).collect();
    let has: BTreeSet<u32> = characters.iter().copied().collect();
    Some(Language {
        id,
        name,
        own_name,
        script,
        // Counted when all languages are read.
        speakers: 0,
        marks: marks.into_iter().collect(),
        free_marks: free_marks.into_iter().collect(),
        extra: with_uppercase(&written.extra.characters).into_iter().filter(|c| !has.contains(c)).collect(),
        extra_sequences: with_uppercase_strings(&written.extra.strings).into_iter().filter(|s| !sequences.contains(s)).collect(),
        figures: written.figures.into_iter().collect(),
        punctuation: written.punctuation.into_iter().collect(),
        characters,
        sequences,
    })
}

/// How many people use each language, by CLDR's code (`uz`, `uz_Cyrl`): over all territories, the population times the
/// share that uses the language, as a first or a further one.
fn speakers(supplemental_xml: &str) -> BTreeMap<String, f64> {
    let number = |attrs: &BTreeMap<String, String>, key: &str| {
        attrs.get(key).and_then(|v| v.parse::<f64>().ok()).filter(|n| n.is_finite() && *n >= 0.0).unwrap_or_default()
    };
    let mut out: BTreeMap<String, f64> = BTreeMap::new();
    for (_, territories) in elements(&strip_comments(supplemental_xml), "territoryInfo") {
        for (territory, languages) in elements(&territories, "territory") {
            for (language, _) in elements(&languages, "languagePopulation") {
                if let Some(code) = language.get("type") {
                    *out.entry(code.clone()).or_default() += number(&territory, "population") * number(&language, "populationPercent") / 100.0;
                }
            }
        }
    }
    out
}

/// The number for a language id: its own, else that of the language it is a region or variant of. A number without a
/// script is for the script the language is mostly written in, so it does not stand for an id that names a script.
fn speakers_of(counted: &BTreeMap<String, f64>, id: &str) -> u32 {
    let code = id.replace('-', "_");
    let mut code = code.as_str();
    loop {
        if let Some(n) = counted.get(code) {
            return n.round().min(f64::from(u32::MAX)) as u32;
        }
        match code.rsplit_once('_') {
            Some((shorter, last)) if !is_script_subtag(last) => code = shorter,
            _ => return 0,
        }
    }
}

fn is_script_subtag(subtag: &str) -> bool {
    subtag.len() == 4 && subtag.starts_with(|c: char| c.is_ascii_uppercase())
}

/// The name of a locale in its own language: from its file, else from the file of the locale it
/// is a region or variant of.
fn own_name(main: &Path, locale: &str) -> String {
    let mut file = locale;
    loop {
        if let Ok(xml) = std::fs::read_to_string(main.join(format!("{file}.xml"))) {
            let names = display_names(&strip_comments(&xml), "languages", "language");
            let mut key = locale;
            loop {
                if let Some(name) = names.get(key).filter(|n| !n.contains('\u{2191}')) {
                    return name.clone();
                }
                match key.rsplit_once('_') {
                    Some((shorter, _)) => key = shorter,
                    None => break,
                }
            }
        }
        match file.rsplit_once('_') {
            Some((shorter, last)) if !is_script_subtag(last) => file = shorter,
            _ => return String::new(),
        }
    }
}

fn xml_files(folder: &Path) -> Result<Vec<PathBuf>, String> {
    let mut files: Vec<PathBuf> = std::fs::read_dir(folder)
        .map_err(|e| format!("{}: {e} (run `cargo xtask glyphsets --fetch`)", folder.display()))?
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().is_some_and(|e| e == "xml"))
        .collect();
    files.sort();
    Ok(files)
}

/// The values of the string fields of a textproto file, by name, in order. Nested messages are not
/// told apart: the names of the fields read here stand in one message only.
fn textproto_strings(text: &str) -> BTreeMap<String, Vec<String>> {
    let mut out: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let mut rest = text;
    while let Some(at) = rest.find('"') {
        let key = rest[..at]
            .trim_end()
            .strip_suffix(':')
            .map(|k| k.rsplit(|c: char| !(c.is_ascii_alphanumeric() || c == '_')).next().unwrap_or_default().to_string());
        let mut value = String::new();
        let mut chars = rest[at + 1..].char_indices();
        let mut end = rest.len();
        while let Some((i, c)) = chars.next() {
            match c {
                '"' => {
                    end = at + 1 + i + 1;
                    break;
                }
                '\\' => match chars.next() {
                    Some((_, 'n')) => value.push('\n'),
                    Some((_, other)) => value.push(other),
                    None => {}
                },
                c => value.push(c),
            }
        }
        rest = &rest[end..];
        // A string without a name goes on with the one before; no field read here is written so.
        if let Some(key) = key {
            out.entry(key).or_default().push(value);
        }
    }
    out
}

/// The letters of a textproto exemplar field: words between spaces, those of several characters in
/// braces, marks on a dotted circle.
fn listed(text: &str) -> Exemplars {
    let mut out = Exemplars::default();
    for word in text.split_whitespace() {
        let word: String = match word.strip_prefix('{').and_then(|w| w.strip_suffix('}')) {
            Some(inner) if !inner.is_empty() => inner,
            _ => word,
        }
        .chars()
        .filter(|c| *c != '\u{25CC}')
        .collect();
        out.characters.extend(word.chars().map(u32::from));
        if word.chars().count() > 1 {
            out.strings.insert(word);
        } else {
            out.alone.extend(word.chars().map(u32::from));
        }
    }
    out
}

fn languages(root: &Path, pins: &Pins, data: &GlyphData, notes: &mut Vec<String>) -> Result<Vec<Language>, String> {
    let cldr = dir(root).join("cldr");
    let main = cldr.join("common/main");
    let registry = pins.cldr.paths.iter().find(|p| p.ends_with("/language-subtag-registry")).ok_or(format!("{TOML}: no registry"))?;
    let names = Names::read(&read(&main.join("en.xml"))?, &read(&cldr.join(registry.trim_start_matches('/')))?);
    let mut out: Vec<Language> = Vec::new();
    for (folder, whole) in [(main.clone(), true), (cldr.join("exemplars/main"), false)] {
        for path in xml_files(&folder)? {
            let Some(locale) = path.file_stem().and_then(|s| s.to_str()).map(str::to_string) else { continue };
            let id = locale.replace('_', "-");
            if locale == "root" || out.iter().any(|l| l.id == id) {
                continue;
            }
            let xml = strip_comments(&read(&path)?);
            let letters = match main_exemplars(&xml) {
                Ok(Some(letters)) => letters,
                Ok(None) => continue,
                Err(e) if whole => return Err(format!("{locale}.xml: {e}")),
                Err(e) => {
                    notes.push(format!("{id}: left out: {e}"));
                    continue;
                }
            };
            let mut other = |kind: &str| {
                other_exemplars([&folder, &main], &locale, kind).unwrap_or_else(|e| {
                    notes.push(format!("{id}: its {kind} set is left out: {e}"));
                    None
                })
            };
            let written = Written {
                main: letters,
                extra: other("auxiliary").unwrap_or_default(),
                marks: BTreeSet::new(),
                figures: other("numbers").unwrap_or_default().characters,
                punctuation: other("punctuation").unwrap_or_default().characters,
            };
            out.extend(language(data, &pins.other_scripts, (id, names.english(&locale), own_name(&main, &locale)), written, notes));
        }
    }
    let folder = dir(root).join("lang/Lib/gflanguages/data/languages");
    let mut entries = Vec::new();
    for entry in &pins.entries {
        let fields = textproto_strings(&read(&folder.join(format!("{entry}.textproto")))?);
        let first = |key: &str| fields.get(key).and_then(|v| v.first()).cloned().unwrap_or_default();
        let (tag, script) = (first("language"), first("script"));
        if tag.is_empty() || first("base").is_empty() || first("source").is_empty() {
            return Err(format!("{entry}: no language, letters or source"));
        }
        entries.push((tag, script, fields));
    }
    let tags: Vec<String> = out.iter().map(|l| l.id.clone()).chain(entries.iter().map(|e| e.0.clone())).collect();
    for (tag, script, fields) in entries {
        let first = |key: &str| fields.get(key).and_then(|v| v.first()).cloned().unwrap_or_default();
        // The script stands in the id where the language has another entry.
        let others = tags.iter().filter(|t| t.split('-').next() == Some(tag.as_str())).count();
        let locale = if others > 1 { format!("{tag}_{script}") } else { tag };
        let id = locale.replace('_', "-");
        if out.iter().any(|l| l.id == id) {
            return Err(format!("{id}: CLDR has it, take it out of the entries in {TOML}"));
        }
        let own = first("autonym");
        let written = Written {
            main: listed(&first("base")),
            extra: listed(&first("auxiliary")),
            marks: listed(&first("marks")).characters,
            figures: listed(&first("numerals")).characters,
            punctuation: listed(&first("punctuation")).characters,
        };
        // Brackets hold an English remark (`Kanuri (Latin)`), not the language's own name.
        let own = if own.contains('(') { String::new() } else { own };
        out.extend(language(data, &pins.other_scripts, (id, names.english(&locale), own), written, notes));
    }
    let own = std::fs::read_to_string(root.join(OWN_TOML)).map_err(|e| format!("{OWN_TOML}: {e}"))?;
    add_own(data, &own_entries(&own)?, &mut out, notes)?;
    let counted = speakers(&read(&cldr.join("common/supplemental/supplementalData.xml"))?);
    if counted.is_empty() {
        return Err("supplementalData.xml counts no speakers".into());
    }
    for l in &mut out {
        l.speakers = speakers_of(&counted, &l.id);
    }
    // Two languages of one name are told apart by their codes.
    let mut count: BTreeMap<String, usize> = BTreeMap::new();
    for l in &out {
        *count.entry(l.name.clone()).or_default() += 1;
    }
    for l in &mut out {
        if count.get(&l.name).is_some_and(|n| *n > 1) {
            l.name = format!("{} [{}]", l.name, l.id);
        }
    }
    out.sort_by(|a, b| (&a.script, &a.name, &a.id).cmp(&(&b.script, &b.name, &b.id)));
    Ok(out)
}

// ── Glyph sets ──────────────────────────────────────────────────────────────────────────────────

fn plist_text(v: &glyphcraft_plist::Value) -> Option<String> {
    match v {
        glyphcraft_plist::Value::String(s) => Some(s.as_str().to_string()),
        glyphcraft_plist::Value::Number(n) => n.spelling().map(str::to_string),
        _ => None,
    }
}

/// A `unicode` value of a format-3 source: a decimal number, or a list of them.
fn plist_code_points(v: &glyphcraft_plist::Value) -> Result<Vec<u32>, String> {
    let one = |v: &glyphcraft_plist::Value| match v.as_num() {
        Some(glyphcraft_plist::Num::Int(i)) => {
            u32::try_from(i).ok().filter(|cp| char::from_u32(*cp).is_some()).ok_or(format!("{i} is not a code point"))
        }
        _ => Err("a unicode value is not a number".to_string()),
    };
    match v {
        glyphcraft_plist::Value::Array(a) => a.items.iter().map(one).collect(),
        other => one(other).map(|cp| vec![cp]),
    }
}

fn glyph_set(path: &Path, pin: &SetPin, data: &GlyphData, notes: &mut Vec<String>) -> Result<GlyphSet, String> {
    let text = read(path)?;
    let doc = glyphcraft_plist::openstep::parse(&text).map_err(|e| format!("{}: {e}", path.display()))?;
    let version = doc.root.as_dict().and_then(|d| d.get(".formatVersion")).and_then(|v| v.as_num());
    if !matches!(version, Some(glyphcraft_plist::Num::Int(3))) {
        return Err(format!("{}: expected a format-3 source", path.display()));
    }
    let items = doc.root.as_dict().and_then(|d| d.get("glyphs")).and_then(|v| v.as_array()).ok_or(format!("{}: no glyphs", path.display()))?;
    let mut glyphs: Vec<SetGlyph> = Vec::new();
    let mut scripts: BTreeMap<String, usize> = BTreeMap::new();
    for item in &items.items {
        let d = item.as_dict().ok_or(format!("{}: a glyph is not a dictionary", path.display()))?;
        let name = d.get("glyphname").and_then(plist_text).filter(|n| !n.is_empty()).ok_or(format!("{}: a glyph has no name", path.display()))?;
        let codes = match d.get("unicode") {
            Some(v) => plist_code_points(v).map_err(|e| format!("{}: {name}: {e}", path.display()))?,
            None => Vec::new(),
        };
        if codes.len() > 1 {
            notes.push(format!("{}: {name} has {} code points; the first is kept", pin.id, codes.len()));
        }
        let code_point = codes.first().copied();
        if let Some(s) = code_point.and_then(|cp| data.script_for_code_point(cp)) {
            *scripts.entry(s.to_string()).or_default() += 1;
        }
        if glyphs.iter().any(|g| g.name == name) {
            notes.push(format!("{}: {name} is listed twice; the first is kept", pin.id));
            continue;
        }
        glyphs.push(SetGlyph { name, code_point });
    }
    if let Some((most, _)) = scripts.iter().max_by_key(|(_, n)| **n)
        && *most != pin.script
    {
        notes.push(format!("{}: listed under {}, most of its encoded glyphs are {most}", pin.id, pin.script));
    }
    Ok(GlyphSet { id: pin.id.clone(), name: pin.name.clone(), script: pin.script.clone(), default: pin.default, glyphs })
}

fn glyph_sets(root: &Path, pins: &Pins, data: &GlyphData, notes: &mut Vec<String>) -> Result<Vec<GlyphSet>, String> {
    let results = dir(root).join("glyphsets/data/results/glyphs");
    let mut found: Vec<String> = std::fs::read_dir(&results)
        .map_err(|e| format!("{}: {e} (run `cargo xtask glyphsets --fetch`)", results.display()))?
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().is_some_and(|e| e == "glyphs"))
        .filter_map(|p| p.file_stem().and_then(|s| s.to_str()).map(str::to_string))
        .collect();
    found.sort();
    let unlisted: Vec<&String> = found.iter().filter(|f| !pins.sets.iter().any(|p| &p.file == *f)).collect();
    if !unlisted.is_empty() {
        return Err(format!("glyph set files not listed in {TOML}: {unlisted:?}"));
    }
    pins.sets.iter().map(|pin| glyph_set(&results.join(format!("{}.glyphs", pin.file)), pin, data, notes)).collect()
}

// ── Licences and the command ────────────────────────────────────────────────────────────────────

fn notices(root: &Path, pins: &Pins) -> Result<Vec<(&'static str, String)>, String> {
    let d = dir(root);
    let cldr = format!(
        "Unicode CLDR ({}), {} (commit {}): the exemplar characters of common/main and exemplars/main, the display names of common/main and the language populations of common/supplemental.\n\n{}\n",
        pins.cldr.repo,
        pins.cldr_release,
        pins.cldr.commit,
        read(&d.join("cldr/LICENSE"))?.trim()
    );
    let languages = format!(
        "Google Fonts language data ({}), Lib/gflanguages/data/languages at commit {}: the letters of the entries \
         xtask/glyphsets.toml lists.\n\n{}\n",
        pins.languages.repo,
        pins.languages.commit,
        read(&d.join("lang/LICENSE.txt"))?.trim()
    );
    let glyphsets = format!(
        "Google Fonts glyph sets ({}), data/results/glyphs at commit {}. Their characters come from gflanguages \
         (https://github.com/googlefonts/lang, Apache License 2.0), adapted from Unicode CLDR (see LICENSE-CLDR.txt).\n\n{}\n",
        pins.glyphsets.repo,
        pins.glyphsets.commit,
        read(&d.join("glyphsets/LICENSE"))?.trim()
    );
    Ok(vec![("LICENSE-CLDR.txt", cldr), ("LICENSE-gflanguages.txt", languages), ("LICENSE-glyphsets.txt", glyphsets)])
}

fn generate(root: &Path, pins: &Pins) -> Result<(), String> {
    let d = dir(root);
    check_head(&d, "cldr", &pins.cldr)?;
    check_head(&d, "lang", &pins.languages)?;
    check_head(&d, "glyphsets", &pins.glyphsets)?;
    let data = GlyphData::new().map_err(|e| e.to_string())?;
    let mut notes = Vec::new();
    let languages = languages(root, pins, &data, &mut notes)?;
    let glyph_sets = glyph_sets(root, pins, &data, &mut notes)?;
    let meta = format!(
        "cldr={} {} {}\nlanguages={} {}\nglyphsets={} {}\nown={OWN_TOML}\n",
        pins.cldr.repo, pins.cldr_release, pins.cldr.commit, pins.languages.repo, pins.languages.commit, pins.glyphsets.repo, pins.glyphsets.commit
    );
    let sets = Sets { meta, languages, glyph_sets };
    let blob = sets.write()?;
    // The reader must accept what was written.
    if Sets::open(&blob).map_err(|e| e.to_string())? != sets {
        return Err("the written data does not read back equal".into());
    }
    let out = root.join("crates/glyphdata/data");
    std::fs::write(out.join("sets.bin"), &blob).map_err(|e| format!("sets.bin: {e}"))?;
    for (file, text) in notices(root, pins)? {
        std::fs::write(out.join(file), text).map_err(|e| format!("{file}: {e}"))?;
    }
    let mut per_script: BTreeMap<&str, usize> = BTreeMap::new();
    for l in &sets.languages {
        *per_script.entry(l.script.as_str()).or_default() += 1;
    }
    let characters: usize = sets.languages.iter().map(|l| l.characters.len()).sum();
    let set_glyphs: std::collections::HashSet<&SetGlyph> = sets.glyph_sets.iter().flat_map(|s| s.glyphs.iter()).collect();
    println!("  {:<28} {}", "languages", sets.languages.len());
    println!("  {:<28} {}", "with an own name", sets.languages.iter().filter(|l| !l.own_name.is_empty()).count());
    println!("  {:<28} {}", "with a number of speakers", sets.languages.iter().filter(|l| l.speakers > 0).count());
    println!("  {:<28} {}", "scripts with languages", per_script.len());
    println!("  {:<28} {}", "language characters", characters);
    println!("  {:<28} {}", "glyph sets", sets.glyph_sets.len());
    println!("  {:<28} {}", "distinct glyph-set glyphs", set_glyphs.len());
    for (script, n) in &per_script {
        println!("    {script:<26} {n}");
    }
    for note in &notes {
        println!("  note: {note}");
    }
    println!("wrote crates/glyphdata/data/sets.bin ({} bytes)", blob.len());
    Ok(())
}

pub fn run(root: &Path, args: &[&str]) -> Result<(), String> {
    let pins = pins(root)?;
    let mut did = false;
    if args.contains(&"--fetch") {
        fetch_git(&dir(root).join("cldr"), &pins.cldr)?;
        fetch_git(&dir(root).join("lang"), &pins.languages)?;
        fetch_git(&dir(root).join("glyphsets"), &pins.glyphsets)?;
        println!("language and glyph-set sources are in {}", dir(root).display());
        did = true;
    }
    if args.contains(&"--generate") {
        generate(root, &pins)?;
        did = true;
    }
    if !did {
        return Err("usage: cargo xtask glyphsets [--fetch] [--generate]".into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_pins_are_well_formed() {
        let p = pins(&crate::root()).unwrap();
        assert!(p.sets.iter().any(|s| s.default));
        assert!(!own_entries(&std::fs::read_to_string(crate::root().join(OWN_TOML)).unwrap()).unwrap().is_empty());
    }

    #[test]
    fn entries_of_our_own_are_added_unless_a_source_has_them() {
        let entry = |id: &str, more: &str| {
            format!(
                "[[language]]\nid = \"{id}\"\nname = \"Own\"\nown_name = \"o\"\nscript = \"latin\"\nletters = \"a a\u{30D} o\u{358} c h\"\nsource = [\"A book\"]\n{more}"
            )
        };
        let data = GlyphData::new().unwrap();
        let text = entry("xx-Latn-own", "digraphs = \"ch\"\nextra = \"m\u{300}\"\n") + &entry("yy", "");
        let source = |id: &str| Language { id: id.into(), name: "Source".into(), script: "latin".into(), ..Language::default() };
        let mut out = vec![source("xx-Latn"), source("yy")];
        let mut notes = Vec::new();
        add_own(&data, &own_entries(&text).unwrap(), &mut out, &mut notes).unwrap();
        assert_eq!(
            out.iter().map(|l| (l.id.as_str(), l.name.as_str())).collect::<Vec<_>>(),
            [("xx-Latn", "Source"), ("yy", "Source"), ("xx-Latn-own", "Own")]
        );
        assert_eq!(notes.len(), 2, "one is replaced, one is near: {notes:?}");
        let own = &out[2];
        assert_eq!(own.sequences, ["A\u{30D}", "CH", "O\u{358}", "a\u{30D}", "ch", "o\u{358}"]);
        assert_eq!((own.marks.as_slice(), own.free_marks.len()), ([0x30D, 0x358].as_slice(), 0));
        assert_eq!((own.extra.as_slice(), own.extra_sequences.len()), (['M' as u32, 'm' as u32, 0x300].as_slice(), 2));

        assert!(own_entries(&(entry("a", "") + &entry("a", ""))).is_err(), "an id twice");
        assert!(own_entries(&entry("a", "leters = \"b\"\n")).is_err(), "a misspelt field");
        assert!(own_entries(&entry("a", "").replace("A book", " ")).is_err(), "no source");
        let greek = own_entries(&entry("a", "").replace("\"latin\"", "\"greek\"")).unwrap();
        assert!(add_own(&data, &greek, &mut Vec::new(), &mut Vec::new()).is_err(), "not the script of its letters");
    }

    #[test]
    fn unicode_sets_and_names_read_as_cldr_writes_them() {
        let (set, alone) = unicode_set("[a b {dž} c-e \\u0301 {n\\-} \\:]").unwrap();
        let want: BTreeSet<u32> = ['a', 'b', 'd', 'ž', 'c', 'e', '\u{301}', 'n', '-', ':'].iter().map(|c| *c as u32).collect();
        assert_eq!(set, want);
        assert!(alone.contains(&0x301) && !alone.contains(&('ž' as u32)), "{alone:?}");
        assert!(unicode_set("[[:Latin:]]").is_err());
        assert_eq!(with_uppercase(&['a' as u32, 'ß' as u32].into_iter().collect()), vec!['A' as u32, 'a' as u32, 'ß' as u32]);
        let en = r#"<ldml><!-- <languages><language type="xx">No</language></languages> -->
            <localeDisplayNames><languages><language type="sr">Serbian</language><language type="zh_Hant">Traditional Chinese</language>
            <language type="sr" alt="short">Srb</language></languages><scripts><script type="Latn">Latin</script></scripts>
            <territories><territory type="BA">Bosnia &amp; Herzegovina</territory></territories><variants></variants></localeDisplayNames></ldml>"#;
        let registry = "File-Date: 2026-01-01\n%%\nType: language\nSubtag: xyz\nDescription: Long\n  Name\nDescription: Other\n%%\nType: language\nSubtag: sr\nDescription: Not this\n%%\nType: script\nSubtag: xx\nDescription: No\n";
        let names = Names::read(en, registry);
        assert_eq!(names.english("xyz_Latn"), "Long Name (Latin)");
        assert_eq!(names.english("sr_Latn_BA"), "Serbian (Latin, Bosnia & Herzegovina)");
        assert_eq!(names.english("zh_Hant"), "Traditional Chinese");
        assert_eq!(names.english("xx"), "xx");
        let locale = r#"<characters><exemplarCharacters type="auxiliary">[q]</exemplarCharacters><exemplarCharacters draft="contributed">[a ä]</exemplarCharacters></characters>"#;
        let letters: BTreeSet<u32> = ['a' as u32, 'ä' as u32].into_iter().collect();
        assert_eq!(main_exemplars(locale).unwrap(), Some(Exemplars { characters: letters.clone(), alone: letters, ..Exemplars::default() }));
        let strings = unicode_strings(r"[a {a\u0308} {dž} {q}]").unwrap();
        assert_eq!(with_uppercase_strings(&strings), ["A\u{308}", "DŽ", "a\u{308}", "dž"]);
        assert_eq!(main_exemplars("<exemplarCharacters>↑↑↑</exemplarCharacters>").unwrap(), None);
    }

    #[test]
    fn speakers_are_summed_over_the_territories_and_kept_apart_by_script() {
        let xml = r#"<supplementalData><!-- <territoryInfo><territory type="XX" population="9"><languagePopulation type="uz" populationPercent="100"/></territory></territoryInfo> -->
            <territoryInfo><territory type="AF" gdp="1" population="1000"><languagePopulation type="uz_Arab" populationPercent="8.6"/>
            <languagePopulation type="uz" populationPercent="1" officialStatus="official"/></territory>
            <territory type="AQ" population="50"/>
            <territory type="UZ" population="2000"><languagePopulation type="uz" populationPercent="85"/><languagePopulation type="x"/></territory></territoryInfo></supplementalData>"#;
        let counted = speakers(xml);
        let of = |id: &str| speakers_of(&counted, id);
        assert_eq!([of("uz"), of("uz-Arab"), of("uz-Arab-AF"), of("uz-UZ"), of("uz-Cyrl"), of("x"), of("de")], [1710, 86, 86, 1710, 0, 0, 0]);
    }

    /// CLDR gives German figures as inherited: they stand in the root file.
    #[test]
    fn figures_and_signs_are_inherited_where_the_file_says_so() {
        let folder = std::env::temp_dir().join(format!("glyphsets-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let set = |kind: &str, text: &str| format!("<exemplarCharacters type=\"{kind}\">{text}</exemplarCharacters>");
        for (file, text) in [
            ("root", set("numbers", "[0-9]") + &set("punctuation", "[!]")),
            ("de", set("numbers", INHERITED) + &set("punctuation", "[„]")),
            ("de_CH", String::new()),
            ("xx", String::new()),
        ] {
            std::fs::write(folder.join(format!("{file}.xml")), text).unwrap();
        }
        let of = |locale: &str, kind: &str| other_exemplars([&folder, &folder], locale, kind).unwrap().map(|e| e.characters.len());
        let found = [of("de", "numbers"), of("de_CH", "numbers"), of("de_CH", "punctuation"), of("xx", "numbers"), of("de", "auxiliary")];
        let _ = std::fs::remove_dir_all(&folder);
        assert_eq!(found, [Some(10), Some(10), Some(1), None, None]);
    }

    #[test]
    fn textproto_letters_are_read_and_letters_of_another_script_left_out() {
        let text =
            "language: \"xx\"\nexemplar_chars {\n  base: \"a {a\u{301}} {ng} ʼ γ\"\n  marks: \"\u{25CC}\u{300}\"\n}\nsource: \"A \\\"book\\\"\"\n";
        let fields = textproto_strings(text);
        assert_eq!(fields["source"], ["A \"book\""]);
        let data = GlyphData::new().unwrap();
        let build = |kept: &BTreeMap<String, String>, notes: &mut Vec<String>| {
            let written = Written { main: listed(&fields["base"][0]), marks: listed(&fields["marks"][0]).characters, ..Written::default() };
            language(&data, kept, ("xx".into(), "Test".into(), String::new()), written, notes).unwrap()
        };
        let mut notes = Vec::new();
        let l = build(&BTreeMap::new(), &mut notes);
        assert_eq!(l.script, "latin");
        assert_eq!(l.sequences, ["A\u{301}", "NG", "a\u{301}", "ng"]);
        assert_eq!((l.marks.as_slice(), l.free_marks.as_slice()), ([0x300, 0x301].as_slice(), [0x300].as_slice()));
        assert!(!l.characters.contains(&0x3B3) && l.characters.contains(&0x2BC), "{:?}", l.characters);
        assert_eq!(notes.len(), 1, "{notes:?}");
        let kept = BTreeMap::from([("xx".to_string(), "γ".to_string())]);
        assert!(build(&kept, &mut notes).characters.contains(&0x3B3));
    }
}
