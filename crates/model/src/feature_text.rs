//! The model's feature data as one `features.fea` text, as glyphsLib 6.15.0 writes it
//! (`builder/features.py`, Apache-2.0; see `NOTICE`). `glyphcraft_io_ufo::features` documents the
//! layout and reads it back; the compiler compares a UFO master's own file against it
//! ([`UFO_FEATURES`]).

use crate::{DEFAULT_LANGUAGE, Features, Localized, Snippet, language_id};

/// The key, in a UFO master's kept data, of `[default master's features.fea, its own]`, written
/// when the two files differed as read; `false` stands for no file.
pub const UFO_FEATURES: &str = "features.fea";

/// glyphsLib's name for a prefix the text gives no name.
pub const ANONYMOUS: &str = "<anonymous>";
/// The line glyphsLib adds to a manual `kern` feature, where the automatic code goes.
pub const KERN_MARKER: &str = "# Automatic Code";

/// Whether the features are a text kept as written: one unnamed prefix and nothing else.
pub fn is_kept_text(f: &Features) -> bool {
    match (f.prefixes.as_slice(), f.classes.is_empty(), f.features.is_empty()) {
        ([p], true, true) => p.name.is_empty() && !p.automatic && !p.disabled && p.notes.is_empty() && p.labels.is_empty(),
        _ => false,
    }
}

/// Code behind `# disabled`, each line commented out, as glyphsLib writes a disabled feature's.
fn commented_out(code: &str) -> String {
    let mut out = String::from("# disabled\n");
    out.push_str(&code.lines().map(|l| format!("#{l}")).collect::<Vec<_>>().join("\n"));
    out
}

fn automatic(on: bool) -> &'static str {
    if on { "# automatic\n" } else { "" }
}

/// A label's text as a `name` record's string: `\` and `"` escaped.
fn escape(s: &str) -> String {
    s.replace('\\', "\\005c").replace('"', "\\0022")
}

/// The `name` record glyphsLib writes for a label, or `None` for a label it leaves out (no text,
/// or a language without a Windows language id).
pub fn label_record(l: &Localized) -> Option<String> {
    if l.value.is_empty() {
        return None;
    }
    if l.language == DEFAULT_LANGUAGE {
        return Some(format!("  name \"{}\";", escape(&l.value)));
    }
    let id = language_id(&l.language)?;
    Some(format!("  name 3 1 0x{id:X} \"{}\";", escape(&l.value)))
}

/// The `featureNames` block that the notes of a feature without labels give, as lines, and the
/// notes without it. Files of format version 2 keep a stylistic set's name there: a whole
/// `featureNames { … };` block, else a first line `Name: …` (glyphsLib's `builder/features.py`;
/// fontc reads the second form).
pub fn noted_names(notes: &str) -> (Vec<String>, String) {
    let block = notes.find("featureNames {").and_then(|start| {
        let len = notes.get(start..)?.rfind("};")?;
        let end = start.saturating_add(len).saturating_add(2);
        Some((notes.get(start..end)?, notes.get(..start)?, notes.get(end..)?))
    });
    if let Some((block, before, after)) = block {
        return (block.lines().map(str::to_string).collect(), format!("{before}{after}").trim().to_string());
    }
    let (first, rest) = notes.split_once('\n').unwrap_or((notes, ""));
    let name = first.strip_prefix("Name:").map_or("", str::trim);
    if name.is_empty() {
        return (Vec::new(), notes.to_string());
    }
    (vec!["featureNames {".into(), format!("  name \"{}\";", escape(name)), "};".into()], rest.trim().to_string())
}

fn write_feature(f: &Snippet) -> String {
    let mut lines = vec![format!("feature {} {{", f.name)];
    let (noted, rest) = if f.labels.is_empty() { noted_names(&f.notes) } else { (Vec::new(), f.notes.clone()) };
    if !rest.is_empty() {
        lines.push("# notes:".into());
        lines.extend(rest.lines().map(|l| format!("# {l}")));
    }
    let names: Vec<String> = f.labels.iter().filter_map(label_record).collect();
    if !names.is_empty() {
        lines.push("featureNames {".into());
        lines.extend(names);
        lines.push("};".into());
    }
    lines.extend(noted);
    if f.automatic {
        lines.push("# automatic".into());
    }
    if f.disabled {
        lines.push("# disabled".into());
        lines.extend(f.code.lines().map(|l| format!("#{l}")));
    } else {
        lines.push(f.code.clone());
    }
    if f.name == "kern" && !f.automatic && !f.code.contains(KERN_MARKER) {
        lines.push(format!("{KERN_MARKER}\n"));
    }
    lines.push(format!("}} {};", f.name));
    lines.join("\n")
}

/// The features as one `features.fea` text.
pub fn write(f: &Features) -> String {
    if is_kept_text(f) {
        return f.prefixes.first().map(|p| p.code.clone()).unwrap_or_default();
    }
    let classes: Vec<String> = f
        .classes
        .iter()
        .map(|c| {
            let at = if c.name.starts_with('@') { "" } else { "@" };
            let definition = format!("{at}{} = [ {}\n];", c.name, c.code);
            format!("{}{}", automatic(c.automatic), if c.disabled { commented_out(&definition) } else { definition })
        })
        .collect();
    let prefixes: Vec<String> = f
        .prefixes
        .iter()
        .map(|p| {
            // A disabled prefix always names itself, so that it reads back as one.
            let name = if p.name == ANONYMOUS && !p.disabled { String::new() } else { format!("# Prefix: {}\n", p.name) };
            format!("{name}{}{}", automatic(p.automatic), if p.disabled { commented_out(&p.code) } else { p.code.clone() })
        })
        .collect();
    let features: Vec<String> = f.features.iter().map(write_feature).collect();
    let parts: Vec<String> = [classes, prefixes, features].into_iter().map(|p| p.join("\n\n")).filter(|p| !p.is_empty()).collect();
    let text = parts.join("\n\n") + "\n";
    if text.trim().is_empty() { String::new() } else { text }
}
