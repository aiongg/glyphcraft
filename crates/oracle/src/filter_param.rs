//! `--filter-param`: a copy of a `.glyphs` source with one more `Filter` custom parameter on every
//! master, so both compilers run the same export-time filter (`Transformations;OffsetX:10`):
//! GlyphCraft's export step and fontmake's ufo2ft filter.

use std::path::{Path, PathBuf};

/// Longest filter string accepted.
pub const MAX_VALUE: usize = 4096;
/// Largest source read, in bytes.
const MAX_SOURCE: u64 = 512 << 20;

/// `text` (the contents of a `.glyphs` file) with a `Filter` parameter holding `value` added to
/// every master, in front of the parameters it already has. glyphsLib hands only master and
/// instance level `Filter` parameters to ufo2ft (a font-level one stays a passthrough value), and
/// GlyphCraft's export reads the master's too. Works for both file formats: the new dictionary is
/// written with commas, which the older and the newer reading both take.
pub fn inject(text: &str, value: &str) -> Result<String, String> {
    check_value(value)?;
    let entry = format!("{{\nname = Filter;\nvalue = {};\n}},\n", quote(value));
    let mut out = String::with_capacity(text.len() + 256);
    // Nesting inside `fontMaster`: 1 between master dictionaries, 2 directly in one; 0 outside.
    let mut depth = 0usize;
    let (mut seen, mut done) = (false, false);
    let mut has_list = false;
    let mut masters = 0usize;
    for line in text.split_inclusive('\n') {
        let key = line.trim_end_matches(['\r', '\n']);
        if !seen && key == "fontMaster = (" {
            seen = true;
            depth = 1;
            out.push_str(line);
            continue;
        }
        if !seen || done {
            out.push_str(line);
            continue;
        }
        if depth == 2 && key.starts_with('}') {
            // The end of a master: add its list when it had none.
            if !has_list {
                out.push_str(&format!("customParameters = (\n{entry});\n"));
            }
            has_list = false;
            masters += 1;
        }
        out.push_str(line);
        if depth == 2 && key == "customParameters = (" {
            out.push_str(&entry);
            has_list = true;
        }
        if key.starts_with('}') || key.starts_with(')') {
            depth = depth.saturating_sub(1);
            done = depth == 0;
        } else if key == "{" || key.ends_with("= (") {
            depth += 1;
        }
    }
    if masters == 0 {
        return Err("the source has no masters to put a Filter parameter in".into());
    }
    Ok(out)
}

fn check_value(value: &str) -> Result<(), String> {
    if value.trim().is_empty() {
        return Err("--filter-param needs a filter string such as `Transformations;OffsetX:10`".into());
    }
    if value.len() > MAX_VALUE {
        return Err(format!("--filter-param is longer than {MAX_VALUE} bytes"));
    }
    if value.chars().any(char::is_control) {
        return Err("--filter-param holds a control character".into());
    }
    Ok(())
}

/// `value` as a quoted property-list string.
fn quote(value: &str) -> String {
    let mut out = String::with_capacity(value.len() + 2);
    out.push('"');
    for c in value.chars() {
        if c == '"' || c == '\\' {
            out.push('\\');
        }
        out.push(c);
    }
    out.push('"');
    out
}

/// Writes the copy of `source` with the parameter into `dir` under the source's file name and
/// returns its path. Only a `.glyphs` file can be copied.
pub fn write_copy(source: &Path, value: &str, dir: &Path) -> Result<PathBuf, String> {
    let name = source
        .file_name()
        .and_then(|n| n.to_str())
        .filter(|n| n.ends_with(".glyphs"))
        .ok_or_else(|| format!("{}: --filter-param works on .glyphs files", source.display()))?;
    let meta = std::fs::metadata(source).map_err(|e| format!("{}: {e}", source.display()))?;
    if meta.len() > MAX_SOURCE {
        return Err(format!("{}: larger than {MAX_SOURCE} bytes", source.display()));
    }
    let text = std::fs::read_to_string(source).map_err(|e| format!("{}: {e}", source.display()))?;
    let changed = inject(&text, value).map_err(|e| format!("{}: {e}", source.display()))?;
    std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let path = dir.join(name);
    std::fs::write(&path, changed).map_err(|e| format!("{}: {e}", path.display()))?;
    Ok(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Two masters, the first with a list and a nested dictionary list, the second without.
    const TWO: &str = "{\ncustomParameters = (\n{\nname = font;\nvalue = 1;\n}\n);\nfontMaster = (\n{\ncustomParameters = (\n{\nname = a;\nvalue = 1;\n}\n);\nmetricValues = (\n{\npos = 5;\n},\n{\n}\n);\nname = A;\n},\n{\nid = m2;\nname = B;\n}\n);\nglyphs = (\n{\nglyphname = a;\n}\n);\n}\n";

    #[test]
    fn every_master_gets_the_parameter_and_the_font_level_stays_alone() {
        let out = inject(TWO, "Transformations;OffsetX:10").unwrap();
        assert_eq!(out.matches("name = Filter;").count(), 2);
        // The font's list is untouched; the first master's has it first, the second gets a list.
        assert!(out.starts_with("{\ncustomParameters = (\n{\nname = font;"));
        assert!(out.contains("name = A;\n},\n{\nid = m2;\nname = B;\ncustomParameters = (\n{\nname = Filter;"));
        assert!(
            out.contains("fontMaster = (\n{\ncustomParameters = (\n{\nname = Filter;\nvalue = \"Transformations;OffsetX:10\";\n},\n{\nname = a;")
        );
        // Nothing is added in the glyphs.
        assert!(out.ends_with("glyphs = (\n{\nglyphname = a;\n}\n);\n}\n"));
    }

    #[test]
    fn quotes_in_the_value_are_escaped_and_bad_input_refused() {
        assert!(inject(TWO, "a\"b").unwrap().contains("value = \"a\\\"b\";"));
        assert!(inject(TWO, "  ").is_err());
        assert!(inject(TWO, "a\nb").is_err());
        assert!(inject("{\nglyphs = (\n);\n}\n", "x").is_err());
    }
}
