//! `file.exportWebPage`: a page beside font files that are written already, where anybody can try them in a browser
//! ([`glyphcraft_proof::WebPage`]). It loads no script from elsewhere, and holds the fonts or links the files by relative paths.
//!
//! The fonts are read one after the other, and only what the page says of them is kept. One that cannot be read or linked
//! is left out with a warning; without any there is no page, and one from before stays as it is. The command changes no
//! document, so it is not journalled.

use base64::Engine as _;
use std::path::{Component, Path, PathBuf};

use glyphcraft_features::registry;
use glyphcraft_proof::{WebFeature, WebFont, WebPage, WebPageOptions, WebWords};
use serde_json::{Map, Value, json};

use super::file_io::{self, OutputRequest};
use super::*;
use crate::EngineError;
use crate::params::Params;

const ID: &str = "file.exportWebPage";
/// Most font files a page is made from: a hundred styles in every format, and more.
const MAX_FILES: usize = 1_024;
/// Most characters of a word of the page and of a feature's name.
const MAX_WORD: usize = 200;
/// Most characters of the sample and of the line of the rows.
const MAX_SAMPLE: usize = 20_000;
/// Most names of features.
const MAX_NAMES: usize = 1_024;
/// Most characters the name of the page takes from the family, and most bytes, of which file systems allow 255 for a name.
const MAX_FAMILY: usize = 64;
const MAX_FAMILY_BYTES: usize = 200;
/// How many letters stand for a font that has none of the sample texts.
const LETTERS: usize = 64;
/// The sample texts, in the order they are tried.
const SAMPLES: [&str; 4] = [
    "The quick brown fox jumps over the lazy dog. 0123456789",
    "The quick brown fox jumps over the lazy dog",
    "Ξεσκεπάζω την ψυχοφθόρα βδελυγμία.",
    "Съешь же ещё этих мягких французских булок, да выпей чаю.",
];

pub fn specs() -> Vec<CommandSpec> {
    vec![
        cmd!(
            query "file.exportWebPage",
            "Export Test Page for the Web",
            [],
            None,
            "{files: [path], embed?: bool (default true), output?: path, language?: string, sample?: string, line?: string, words?: {styles?, variable?, size?, features?, dark?, text?, reset?, sizes?, characters?}, featureNames?: {tag: name}} writes an HTML page that works without a network and shows exported font files (TTF, OTF, WOFF, WOFF2; at most 1,024) in a browser: a field for text of one's own, the styles, steps, sliders and value fields for the axes of a variable font (with a short script in the page), sizes, switches for the features a reader turns on or off, the characters (at most 1,000) and the CSS for a page of one's own. For an icon font (half of its characters or more are of private use) it lists each icon with its name and code, and the CSS has a class for each. With embed the page holds the fonts and works alone, so whoever has it can take the fonts out; files past 64 MiB together are linked, with a warning. Without it the page links the files by relative paths. Of one style in several formats it has the first of WOFF2, WOFF, TTF and OTF. Without output it is FAMILY-Test.html beside the first file; a page of that name is replaced. language (BCP 47, default en) is that of words, which stand in for the English ones; sample is the text in the field and line that of the rows (default a sentence the font has the letters of, else its first letters); featureNames go before the names the fonts give their features. A file that cannot be read or linked is left out with a warning → {path, name, bytes, fonts: the number of styles, warnings: [string]}",
            always,
            export
        )
        .files(const { &[FileParam::read("files"), FileParam::write("output")] })
        .writes_files(),
    ]
}

/// The name of the page for `family`, as the font files have theirs: without spaces and what file systems refuse.
pub fn file_name(family: &str) -> String {
    let refused = |c: char| c.is_whitespace() || c.is_control() || matches!(c, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|');
    let mut bytes = 0_usize;
    let fits = |c: &char| {
        bytes = bytes.saturating_add(c.len_utf8());
        bytes <= MAX_FAMILY_BYTES
    };
    let kept: String = family.chars().filter(|c| !refused(*c)).skip_while(|c| *c == '.').take(MAX_FAMILY).take_while(fits).collect();
    format!("{}-Test.html", if kept.is_empty() { "Font" } else { &kept })
}

fn export(s: &mut Session, params: &Value) -> Result<Value> {
    let p = Params::new(ID, params)?;
    let files = p.strings("files")?;
    if files.is_empty() || files.len() > MAX_FILES {
        return Err(p.bad(format!("`files` must name from 1 to {MAX_FILES} font files")));
    }
    let words = words(&p)?;
    let names = named(&p, "featureNames", MAX_NAMES)?;
    let sample = text(&p, "sample")?;
    let line = text(&p, "line")?;
    let language = p.opt_str("language")?.map(|tag| super::proof::language_tag(&p, tag)).transpose()?.unwrap_or_else(|| "en".to_string());

    // The page lies beside the first file unless `output` says where, so its folder is known before a font is read.
    let output = p.opt_str("output")?.map(PathBuf::from);
    let beside = output.as_deref().or_else(|| files.first().map(|file| Path::new(*file))).map(folder_of).unwrap_or_default();
    let mut fonts = Vec::with_capacity(files.len());
    let mut warnings = Vec::new();
    let mut room = if p.bool_or("embed", true)? { MAX_HELD_BYTES } else { 0 };
    let linked = room == 0;
    for file in &files {
        crate::work::check()?;
        let path = Path::new(*file);
        match read(path, &beside, &mut room) {
            Ok((font, false)) if !linked => {
                warnings.push(format!("{} is linked, not in the page: the fonts are larger than {} MiB", path.display(), MAX_HELD_BYTES >> 20));
                fonts.push(font);
            }
            Ok((font, _)) => fonts.push(font),
            Err(EngineError::Cancelled) => return Err(EngineError::Cancelled),
            Err(why) => warnings.push(format!("{} is not on the page: {why}", path.display())),
        }
    }
    let Some(page) = WebPage::new(fonts) else {
        return Err(EngineError::Input(format!("no page: {}", warnings.first().map_or("no font can be read", String::as_str))));
    };
    let Some(main) = page.main() else { return Err(EngineError::Internal("the page has no font".into())) };

    let output = output.unwrap_or_else(|| folder_as_given(files.first().copied().unwrap_or_default()).join(file_name(main.family())));
    keeps(s, &p, &files, &output)?;
    let own = SAMPLES.iter().find(|text| main.has(text)).map_or_else(|| main.letters(LETTERS), |text| (*text).to_string());
    let sample = sample.unwrap_or_else(|| if main.has(main.family()) { format!("{}\n{own}", main.family()) } else { own.clone() });
    let line = line.unwrap_or(own);
    let options = WebPageOptions { language, words, sample, line, features: features(&page, &names) };
    let html = page.write(&options);
    crate::work::check()?;
    file_io::write_output(&output, html.as_bytes(), &OutputRequest { output: Some(output.clone()), ..OutputRequest::default() })?;
    Ok(json!({
        "path": output.display().to_string(),
        "name": output.file_name().map(|name| name.to_string_lossy()).unwrap_or_default(),
        "bytes": html.len(),
        "fonts": page.count(),
        "warnings": warnings,
    }))
}

/// Most bytes of font files one page holds.
const MAX_HELD_BYTES: usize = 64 << 20;

/// Reads the font at `path` for a page in the folder `from`, and whether the page holds it: it does while `room` has the
/// bytes for it.
fn read(path: &Path, from: &Path, room: &mut usize) -> Result<(WebFont, bool)> {
    let input = file_io::read_input(path)?;
    let left = room.checked_sub(input.bytes.len());
    let link = link(from, path);
    let name = || path.file_name().map(|name| name.to_string_lossy().into_owned()).into_iter().collect::<Vec<_>>();
    let link = match (link, left) {
        (Some(link), _) => link,
        // A font in the page needs no path to it.
        (None, Some(_)) => name(),
        (None, None) => return Err(EngineError::Input("no relative path leads to it".into())),
    };
    let font = WebFont::read(&input.bytes, &link)?;
    let Some(left) = left else { return Ok((font, false)) };
    *room = left;
    Ok((font.held(&base64::engine::general_purpose::STANDARD.encode(&input.bytes)), true))
}

/// The folder part of `path` as it was written.
fn folder_as_given(path: &str) -> PathBuf {
    Path::new(path).parent().map(Path::to_path_buf).unwrap_or_default()
}

/// The folder `path` lies in, whichever way it is written.
fn folder_of(path: &Path) -> PathBuf {
    let folder = path.parent().filter(|folder| !folder.as_os_str().is_empty()).unwrap_or(Path::new("."));
    file_io::resolved(folder)
}

/// The folders and the file name that lead from the folder `from` to `file`. `None` from one drive to another, and for a
/// name that is no Unicode.
fn link(from: &Path, file: &Path) -> Option<Vec<String>> {
    let name = file.file_name()?.to_str()?;
    let folder = folder_of(file);
    let (from, to): (Vec<Component<'_>>, Vec<Component<'_>>) = (from.components().collect(), folder.components().collect());
    let shared = from.iter().zip(&to).take_while(|(a, b)| a == b).count();
    if shared == 0 {
        return None;
    }
    let up = from.iter().skip(shared).map(|_| Some("..".to_string()));
    let down = to.iter().skip(shared).map(|part| part.as_os_str().to_str().map(str::to_string));
    up.chain(down).chain([Some(name.to_string())]).collect()
}

/// Refuses an `output` that is one of the fonts or the file of an open document.
fn keeps(s: &Session, p: &Params<'_>, files: &[&str], output: &Path) -> Result<()> {
    let place = file_io::resolved(output);
    if files.iter().any(|file| file_io::resolved(Path::new(file)) == place) {
        return Err(p.bad(format!("{} is one of the fonts: choose another output", output.display())));
    }
    if s.documents().iter().filter_map(|doc| doc.path.as_deref()).any(|open| file_io::resolved(open) == place) {
        return Err(p.bad(format!("{} is the file of an open document: choose another output", output.display())));
    }
    Ok(())
}

/// The switches of the page: the features a reader turns on or off, called as `names` says, else as the font, else as the
/// registry does.
fn features(page: &WebPage, names: &Map<String, Value>) -> Vec<WebFeature> {
    let switched = page.features().into_iter().filter(|(tag, _)| registry::optional(tag));
    let switch = |(tag, own): (String, Option<String>)| {
        let given = names.get(&tag).and_then(Value::as_str).map(str::trim).filter(|name| !name.is_empty()).map(str::to_string);
        let known = || registry::lookup(&tag).map(|feature| feature.name.to_string());
        let name = given.or(own).or_else(known).unwrap_or_else(|| tag.clone());
        WebFeature { on: registry::default_on(&tag), name, tag }
    };
    switched.map(switch).collect()
}

/// A text of at most [`MAX_SAMPLE`] characters with plain line feeds; `None` where it is blank.
fn text(p: &Params<'_>, key: &str) -> Result<Option<String>> {
    let Some(text) = p.opt_str(key)?.filter(|text| !text.trim().is_empty()) else { return Ok(None) };
    if text.chars().nth(MAX_SAMPLE).is_some() {
        return Err(p.bad(format!("`{key}` holds at most {MAX_SAMPLE} characters")));
    }
    Ok(Some(text.replace("\r\n", "\n").replace('\r', "\n")))
}

/// The object `key`, whose values are texts of at most [`MAX_WORD`] characters.
fn named(p: &Params<'_>, key: &str, most: usize) -> Result<Map<String, Value>> {
    let Some(map) = p.opt_object(key)? else { return Ok(Map::new()) };
    if map.len() > most {
        return Err(p.bad(format!("`{key}` holds at most {most} names")));
    }
    if map.values().any(|value| value.as_str().is_none_or(|text| text.chars().nth(MAX_WORD).is_some())) {
        return Err(p.bad(format!("`{key}` holds texts of at most {MAX_WORD} characters")));
    }
    Ok(map.clone())
}

/// `words` in place of the English ones; a blank one leaves the English word.
fn words(p: &Params<'_>) -> Result<WebWords> {
    let mut words = WebWords::default();
    for (key, value) in named(p, "words", MAX_NAMES)? {
        let word = match key.as_str() {
            "styles" => &mut words.styles,
            "variable" => &mut words.variable,
            "size" => &mut words.size,
            "features" => &mut words.features,
            "dark" => &mut words.dark,
            "text" => &mut words.text,
            "reset" => &mut words.reset,
            "sizes" => &mut words.sizes,
            "characters" => &mut words.characters,
            other => return Err(p.bad(format!("`words` has no `{other}`"))),
        };
        if let Some(given) = value.as_str().map(str::trim).filter(|given| !given.is_empty()) {
            *word = given.to_string();
        }
    }
    Ok(words)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_page_is_named_as_the_font_files_are() {
        for (family, name) in [
            ("Harbor", "Harbor-Test.html"),
            ("My Family 2", "MyFamily2-Test.html"),
            ("../a\\b:c", "abc-Test.html"),
            (" ", "Font-Test.html"),
            ("Ħafna", "Ħafna-Test.html"),
        ] {
            assert_eq!(file_name(family), name);
        }
        assert!(file_name(&"𐐀".repeat(300)).len() <= 255);
    }

    #[cfg(unix)]
    #[test]
    fn a_link_leads_from_the_folder_of_the_page_to_the_file() {
        let link = |from: &str, file: &str| link(Path::new(from), Path::new(file)).unwrap().join("/");
        assert_eq!(link("/none/out", "/none/out/A.ttf"), "A.ttf");
        assert_eq!(link("/none/out", "/none/out/web/A.woff2"), "web/A.woff2");
        assert_eq!(link("/none/out/page", "/none/out/web/A.woff2"), "../web/A.woff2");
    }
}
