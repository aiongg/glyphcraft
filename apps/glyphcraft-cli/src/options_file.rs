//! Option files (`cli.global.optionsFile`): `--options FILE.toml` gives the options of the run and
//! `--save-options FILE` writes them. In the file the keys are long option names without dashes: a
//! switch is `true` or `false`, a list an array, any other value a string or a number. Relative
//! paths in it are relative to the file's folder.

use std::path::Path;

use glyphcraft_engine::format::write_atomic;

use crate::args::{MAX_RESPONSE_DEPTH, check_options_file, names_options_file, read_small, split_words};
use crate::io::{Failure, usage};

/// Most keys one options file holds.
const MAX_KEYS: usize = 1_000;

/// What an option takes, for [`words`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Shape {
    /// `--name` and, when there is one, the spelling that turns it off. With `or_value` the
    /// option also takes a value, as `--name=value`.
    Switch { on: String, off: Option<String>, or_value: bool },
    /// `--name=value`; `path` when the value names a file or folder. An array is one
    /// comma-separated value, or with `each` the option once per item.
    Value { name: String, path: bool, each: bool },
}

/// Whether a value placeholder (`FILE`, `DIR`) stands for a path.
pub fn is_path(value_name: &str) -> bool {
    ["FILE", "DIR", "PATH", "OUT"].iter().any(|w| value_name.contains(w))
}

/// A path as an options file holds it: absolute, since a relative one is read relative to the file.
pub fn path_value(path: &str) -> String {
    if path.is_empty() || path.contains(['<', ',']) || path == "-" {
        return path.to_string();
    }
    std::path::absolute(path).map_or_else(|_| path.to_string(), |p| p.to_string_lossy().into_owned())
}

/// Whether `file` is read as TOML rather than as a response file.
pub fn is_toml(file: &str) -> bool {
    Path::new(file).extension().is_some_and(|e| e.eq_ignore_ascii_case("toml"))
}

/// Whether `file` is a makeotf project file.
pub fn is_project(file: &str) -> bool {
    Path::new(file).extension().is_some_and(|e| e.eq_ignore_ascii_case("fpr"))
}

/// The arguments the TOML options file `file` stands for. `shape` describes the option a key names.
pub fn words(file: &str, shape: &dyn Fn(&str) -> Option<Shape>) -> Result<Vec<String>, Failure> {
    let text = read_small(file)?;
    let table: toml::Table = toml::from_str(&text).map_err(|e| Failure::Input(format!("{file}: {}", e.message())))?;
    if table.len() > MAX_KEYS {
        return Err(usage(format!("{file}: more than {MAX_KEYS} options")));
    }
    let folder = Path::new(file).parent().unwrap_or(Path::new(""));
    let mut out = Vec::new();
    for (key, value) in &table {
        let shape = shape(key).ok_or_else(|| usage(format!("{file}: `{key}` is not an option of this subcommand")))?;
        let bad = |what: &str| usage(format!("{file}: `{key}` needs {what}"));
        match shape {
            Shape::Switch { on, off, or_value } => match value {
                toml::Value::Boolean(true) => out.push(on),
                toml::Value::Boolean(false) => out.push(off.ok_or_else(|| bad("to be true or left out"))?),
                toml::Value::String(v) if or_value => out.push(format!("{on}={v}")),
                toml::Value::Integer(v) if or_value => out.push(format!("{on}={v}")),
                _ => return Err(bad(if or_value { "true, false or a value" } else { "true or false" })),
            },
            Shape::Value { name, path, each } => {
                let one = |v: &toml::Value| -> Option<String> {
                    match v {
                        toml::Value::String(s) if path && !s.is_empty() && s != "-" => Some(folder.join(s).to_string_lossy().into_owned()),
                        toml::Value::String(s) => Some(s.clone()),
                        toml::Value::Integer(i) => Some(i.to_string()),
                        toml::Value::Float(f) if f.is_finite() => Some(f.to_string()),
                        toml::Value::Boolean(b) => Some(b.to_string()),
                        _ => None,
                    }
                };
                let values = match value {
                    toml::Value::Array(items) => {
                        let items = items.iter().map(one).collect::<Option<Vec<_>>>().ok_or_else(|| bad("strings or numbers"))?;
                        if each { items } else { vec![items.join(",")] }
                    }
                    v => vec![one(v).ok_or_else(|| bad("a string, a number or a list of them"))?],
                };
                out.extend(values.into_iter().map(|text| format!("{name}={text}")));
            }
        }
    }
    Ok(out)
}

/// `args` with every `--options FILE` and `@FILE` replaced by what the file holds, for a
/// subcommand with its own parser, whose spellings are `own`. The options of a TOML or project
/// file come first, so that the line overrides them. `takes_next` says whether the argument after
/// one is its value; a response file that ends with an option needing its value is refused.
pub fn expand(
    args: &[String],
    own: &[&str],
    shape: &dyn Fn(&str) -> Option<Shape>,
    takes_next: &dyn Fn(&str) -> bool,
) -> Result<Vec<String>, Failure> {
    let (mut first, mut rest) = (Vec::new(), Vec::new());
    expand_into(args, own, shape, takes_next, None, &mut first, &mut rest)?;
    first.extend(rest);
    Ok(first)
}

/// `inside`: the response file `args` were read from and how deep it is nested.
fn expand_into(
    args: &[String],
    own: &[&str],
    shape: &dyn Fn(&str) -> Option<Shape>,
    takes_next: &dyn Fn(&str) -> bool,
    inside: Option<(&str, usize)>,
    first: &mut Vec<String>,
    rest: &mut Vec<String>,
) -> Result<bool, Failure> {
    let mut it = args.iter();
    while let Some(arg) = it.next() {
        if arg == "--" {
            rest.push(arg.clone());
            rest.extend(it.by_ref().cloned());
            return Ok(true);
        }
        let options = names_options_file(arg, own);
        let file = if let Some(path) = arg.strip_prefix('@').filter(|p| !p.is_empty()) {
            path.to_string()
        } else if options {
            check_options_file()?;
            match arg.split_once('=') {
                Some((_, file)) => file.to_string(),
                None => it.next().ok_or_else(|| usage("--options needs a file"))?.clone(),
            }
        } else {
            rest.push(arg.clone());
            if takes_next(arg) {
                match (it.next(), inside) {
                    (Some(value), _) => rest.push(value.clone()),
                    (None, Some((file, _))) => return Err(usage(format!("{arg} at the end of {file} needs its value in the file"))),
                    (None, None) => {}
                }
            }
            continue;
        };
        if options && is_toml(&file) {
            first.extend(words(&file, shape)?);
        } else if options && is_project(&file) {
            first.extend(["--project-file".to_string(), file]);
        } else {
            let depth = inside.map_or(0, |(_, depth)| depth);
            if depth >= MAX_RESPONSE_DEPTH {
                return Err(usage(format!("response files nest more than {MAX_RESPONSE_DEPTH} deep at {file}")));
            }
            let inner = split_words(&read_small(&file)?);
            if expand_into(&inner, own, shape, takes_next, Some((&file, depth.saturating_add(1))), first, rest)? {
                rest.extend(it.by_ref().cloned());
                return Ok(true);
            }
        }
    }
    Ok(false)
}

/// Deepest nesting of tables and arrays in a parameter file.
const MAX_PARAMS_DEPTH: usize = 64;

/// The parameter object in `file`: TOML when its extension is `.toml`, else JSON. A TOML date or
/// time becomes its text, since JSON has none.
pub fn read_params(file: &str) -> Result<serde_json::Value, Failure> {
    let text = read_small(file)?;
    if !is_toml(file) {
        return serde_json::from_str(&text).map_err(|e| usage(format!("{file} is not valid JSON: {e}")));
    }
    let table: toml::Table = toml::from_str(&text).map_err(|e| usage(format!("{file} is not valid TOML: {}", e.message())))?;
    json_of(&toml::Value::Table(table), 0).map_err(|why| usage(format!("{file}: {why}")))
}

/// `value` as JSON.
fn json_of(value: &toml::Value, depth: usize) -> Result<serde_json::Value, String> {
    use serde_json::Value;
    if depth > MAX_PARAMS_DEPTH {
        return Err(format!("nested more than {MAX_PARAMS_DEPTH} deep"));
    }
    Ok(match value {
        toml::Value::String(s) => Value::String(s.clone()),
        toml::Value::Integer(i) => Value::from(*i),
        toml::Value::Float(f) => Value::Number(serde_json::Number::from_f64(*f).ok_or("a number that is not finite")?),
        toml::Value::Boolean(b) => Value::Bool(*b),
        toml::Value::Datetime(d) => Value::String(d.to_string()),
        toml::Value::Array(items) => Value::Array(items.iter().map(|v| json_of(v, depth.saturating_add(1))).collect::<Result<Vec<_>, String>>()?),
        toml::Value::Table(table) => {
            Value::Object(table.iter().map(|(k, v)| Ok((k.clone(), json_of(v, depth.saturating_add(1))?))).collect::<Result<_, String>>()?)
        }
    })
}

/// Writes `table` to `file`, where `--options` reads it back.
pub fn save(file: &str, table: &toml::Table) -> Result<(), Failure> {
    let text = toml::to_string(table).map_err(|e| Failure::Failed(format!("cannot write {file}: {e}")))?;
    write_atomic(Path::new(file), text.as_bytes()).map_err(|e| Failure::Failed(e.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_toml_file_gives_options_and_the_line_overrides_them() {
        let dir = std::env::temp_dir().join(format!("glyphcraft-options-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("o.toml");
        std::fs::write(&file, "output = \"a.ttf\"\nhinting = false\nglyphs = [\"A\", \"B\"]\nunits = 4\n").unwrap();
        let file = file.to_str().unwrap().to_string();
        let shape = |key: &str| match key {
            "hinting" => Some(Shape::Switch { on: "--hinting".into(), off: Some("--no-hinting".into()), or_value: false }),
            "output" => Some(Shape::Value { name: "--output".into(), path: true, each: false }),
            "glyphs" | "units" => Some(Shape::Value { name: format!("--{key}"), path: false, each: false }),
            "filter" => Some(Shape::Value { name: "--filter".into(), path: false, each: true }),
            _ => None,
        };
        let line = ["in.ttf", "--units", "9", "--options", &file].map(String::from);
        let out = expand(&line, &["--units"], &shape, &|a| a == "--units").unwrap();
        let path = format!("--output={}", dir.join("a.ttf").display());
        let (head, tail) = out.split_at(4);
        for word in ["--no-hinting", &path, "--glyphs=A,B", "--units=4"] {
            assert!(head.iter().any(|w| w == word), "{word}: {out:?}");
        }
        assert_eq!(tail, ["in.ttf", "--units", "9"]);
        std::fs::write(&file, "nosuch = 1\n").unwrap();
        assert_eq!(expand(&line, &["--units"], &shape, &|a| a == "--units").unwrap_err().exit_code(), 2);
        std::fs::write(&file, "filter = [\"a;1,2\", \"b\"]\n").unwrap();
        assert_eq!(words(&file, &shape).unwrap(), ["--filter=a;1,2", "--filter=b"], "an option given once per item");
        // An abbreviated --options is read too; a response file holds whole options.
        let short = ["--opti", file.as_str()].map(String::from);
        assert_eq!(expand(&short, &["--units"], &shape, &|_| false).unwrap().len(), 2);
        let cut = dir.join("cut.txt");
        std::fs::write(&cut, "in.ttf --units").unwrap();
        let line = [format!("@{}", cut.display()), "other.ttf".to_string()];
        let e = expand(&line, &["--units"], &shape, &|a| a == "--units").unwrap_err();
        assert!(e.message().contains("needs its value in the file"), "{e:?}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_parameter_file_is_json_or_toml() {
        let dir = std::env::temp_dir().join(format!("glyphcraft-params-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let toml_file = dir.join("p.toml");
        std::fs::write(
            &toml_file,
            "name = \"A.alt\"\nwidth = 500\nscale = 1.5\nhidden = true\nwhen = 2026-01-02\n[origin]\nx = 1\n[[steps]]\nid = \"a\"\n",
        )
        .unwrap();
        let value = read_params(toml_file.to_str().unwrap()).unwrap();
        assert_eq!(
            value,
            serde_json::json!({"name": "A.alt", "width": 500, "scale": 1.5, "hidden": true, "when": "2026-01-02", "origin": {"x": 1}, "steps": [{"id": "a"}]})
        );
        let json_file = dir.join("p.json");
        std::fs::write(&json_file, "{\"name\": \"B\"}").unwrap();
        assert_eq!(read_params(json_file.to_str().unwrap()).unwrap(), serde_json::json!({"name": "B"}));
        std::fs::write(&toml_file, "name = \n").unwrap();
        assert_eq!(read_params(toml_file.to_str().unwrap()).unwrap_err().exit_code(), 2);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
