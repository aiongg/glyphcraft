//! The reference font built through gftools' builder (`--mode gftools`), as Google Fonts builds
//! a family: the builder reads a configuration file, runs fontmake (or fontc, with
//! `--experimental-fontc`) and post-processes the font.
//!
//! One source is built (`--experimental-single-source`, relative to the configuration's folder)
//! into an output folder of its own (`--experimental-simple-output`), which must then hold
//! exactly one font. Options GlyphCraft is given the same way (`--keep-overlaps`,
//! `--no-production-names`) reach fontmake through the configuration's `extraFontmakeArgs`: a
//! copy of the configuration with them added is written beside it for the build and removed
//! afterwards.

use std::path::{Component, Path, PathBuf};
use std::process::Command;

use crate::RunOptions;
use crate::tools::{Built, Oracle, Request};

/// The environment variable that names gftools' path, ahead of `PATH`.
pub const ENV_VAR: &str = "GLYPHCRAFT_GFTOOLS";
/// How to install gftools.
pub const INSTALL_HINT: &str = "install it with `uv tool install gftools` or `pip install gftools`";
/// The configuration files looked for beside a source when none is given.
pub const CONFIG_NAMES: &[&str] = &["config.yaml", "config.yml"];
/// Largest configuration file read.
const MAX_CONFIG: u64 = 1 << 20;
/// Most files looked at in the builder's output folder.
const MAX_OUTPUT_FILES: usize = 1_000;
/// The configuration key that holds fontmake's extra arguments.
const EXTRA_ARGS: &str = "extraFontmakeArgs";

/// Finds gftools: `explicit` when given, else [`ENV_VAR`], `PATH`, then the documented install
/// locations under the home folder.
pub fn locate(explicit: Option<&Path>) -> Option<PathBuf> {
    if let Some(path) = explicit {
        return path.is_file().then(|| path.to_path_buf());
    }
    if let Some(path) = std::env::var_os(ENV_VAR).map(PathBuf::from).filter(|p| p.is_file()) {
        return Some(path);
    }
    if let Some(dirs) = std::env::var_os("PATH")
        && let Some(found) = std::env::split_paths(&dirs).map(|d| d.join("gftools")).find(|p| p.is_file())
    {
        return Some(found);
    }
    let home = std::env::var_os("HOME").map(PathBuf::from)?;
    [".local/share/uv/tools/gftools/bin/gftools", ".local/bin/gftools"].iter().map(|rel| home.join(rel)).find(|p| p.is_file())
}

/// The configuration for `source`: `given`, else the first of [`CONFIG_NAMES`] beside it.
pub fn config_for(source: &Path, given: Option<&Path>) -> Result<PathBuf, String> {
    if let Some(c) = given {
        return if c.is_file() { Ok(c.to_path_buf()) } else { Err(format!("{}: no such gftools configuration", c.display())) };
    }
    let dir = source.parent().unwrap_or(Path::new("."));
    CONFIG_NAMES
        .iter()
        .map(|n| dir.join(n))
        .find(|p| p.is_file())
        .ok_or_else(|| format!("no gftools configuration beside {} ({}); pass --config", source.display(), CONFIG_NAMES.join(" or ")))
}

/// Builds `req.source` through gftools' builder. The reference compiler is fontmake, or fontc
/// (`req.tool`) handed to the builder.
pub fn build(req: &Request, options: &RunOptions) -> Result<Built, String> {
    let gftools = options.gftools.as_deref().ok_or("gftools mode needs gftools' executable")?;
    let source = std::fs::canonicalize(req.source).map_err(|e| format!("{}: {e}", req.source.display()))?;
    let config = std::fs::canonicalize(config_for(req.source, options.config.as_deref())?).map_err(|e| e.to_string())?;
    let config_dir = config.parent().ok_or("the gftools configuration has no folder")?;
    let single = relative(&source, config_dir);
    let extra: Vec<&str> = req.flags.fontmake_args(true);
    let temporary = if extra.is_empty() { None } else { Some(TempConfig::write(&config, &extra)?) };
    let used = temporary.as_ref().map_or(config.as_path(), |t| t.path.as_path());
    let out_dir = req.work_dir.join("gftools");
    let mut cmd = Command::new(gftools);
    cmd.arg("builder").arg(used).arg("--experimental-simple-output").arg(&out_dir).arg("--experimental-single-source").arg(&single);
    let mut command =
        format!("gftools builder {} --experimental-simple-output OUT --experimental-single-source {}", config.display(), single.display());
    if req.oracle == Oracle::Fontc {
        cmd.arg("--experimental-fontc").arg(req.tool);
        command.push_str(" --experimental-fontc FONTC");
    }
    if !extra.is_empty() {
        command.push_str(&format!(" ({EXTRA_ARGS} + {})", extra.join(" ")));
    }
    crate::tools::run(req, cmd)?;
    drop(temporary);
    let mut outputs: Vec<PathBuf> = std::fs::read_dir(&out_dir)
        .map_err(|e| format!("gftools finished but its output folder cannot be read: {e}"))?
        .take(MAX_OUTPUT_FILES)
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.is_file())
        .collect();
    outputs.sort();
    match outputs.as_slice() {
        [] => Err("gftools finished but wrote no font".into()),
        [one] => Ok(Built { path: one.clone(), command, notes: vec!["built through gftools' builder".into()], alternatives: Vec::new() }),
        many => {
            let names: Vec<String> = many.iter().take(6).filter_map(|p| p.file_name().map(|n| n.to_string_lossy().into_owned())).collect();
            Err(format!("gftools wrote {} files where one was expected: {}", many.len(), names.join(", ")))
        }
    }
}

/// `path` relative to the folder `base`, both absolute.
pub(crate) fn relative(path: &Path, base: &Path) -> PathBuf {
    let p: Vec<Component> = path.components().collect();
    let b: Vec<Component> = base.components().collect();
    let common = p.iter().zip(&b).take_while(|(x, y)| x == y).count();
    let mut out = PathBuf::new();
    for _ in common..b.len() {
        out.push("..");
    }
    for c in p.iter().skip(common) {
        out.push(c.as_os_str());
    }
    if out.as_os_str().is_empty() { PathBuf::from(".") } else { out }
}

/// A copy of a configuration with arguments added to its `extraFontmakeArgs`, removed on drop.
struct TempConfig {
    path: PathBuf,
}

impl TempConfig {
    fn write(config: &Path, extra: &[&str]) -> Result<TempConfig, String> {
        use std::io::Read;
        use std::sync::atomic::{AtomicUsize, Ordering};
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let mut text = String::new();
        std::fs::File::open(config)
            .and_then(|f| f.take(MAX_CONFIG + 1).read_to_string(&mut text))
            .map_err(|e| format!("{}: {e}", config.display()))?;
        if text.len() as u64 > MAX_CONFIG {
            return Err(format!("{}: larger than {MAX_CONFIG} bytes", config.display()));
        }
        let changed = with_extra_args(&text, extra).ok_or_else(|| format!("{}: cannot add options to its {EXTRA_ARGS}", config.display()))?;
        let dir = config.parent().ok_or("the gftools configuration has no folder")?;
        // Beside the original, so that the paths it names resolve the same way.
        let path = dir.join(format!(".glyphcraft-oracle-{}-{}.yaml", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed)));
        std::fs::write(&path, changed).map_err(|e| format!("cannot write {}: {e}", path.display()))?;
        Ok(TempConfig { path })
    }
}

impl Drop for TempConfig {
    fn drop(&mut self) {
        // Best effort: a stray copy is harmless and named after the harness.
        let _ = std::fs::remove_file(&self.path);
    }
}

/// `config` (YAML) with `extra` appended to its top-level `extraFontmakeArgs`, which is added when
/// absent. `None` when the key holds something other than a plain one-line text.
pub(crate) fn with_extra_args(config: &str, extra: &[&str]) -> Option<String> {
    let quote = |s: &str| format!("\"{}\"", s.replace('\\', "\\\\").replace('"', "\\\""));
    let mut out = String::with_capacity(config.len() + 64);
    let mut found = false;
    for line in config.split_inclusive('\n') {
        let body = line.trim_end_matches(['\n', '\r']);
        if let Some(rest) = body.strip_prefix(EXTRA_ARGS).and_then(|r| r.trim_start().strip_prefix(':')) {
            let value = rest.trim();
            let plain = if let Some(q) = value.chars().next().filter(|c| matches!(c, '"' | '\'')) {
                // A quoted value, then at most a comment. Escapes are not read: such a value is refused.
                let inner = value.get(1..)?;
                let end = inner.find(q)?;
                let (v, after) = (inner.get(..end)?, inner.get(end + 1..)?);
                let after_ok = after.is_empty() || (after.starts_with(char::is_whitespace) && after.trim_start().starts_with('#'));
                if v.contains('\\') || !after_ok {
                    return None;
                }
                v
            } else if value.starts_with(['|', '>', '[', '{', '&', '*', '!']) {
                return None;
            } else {
                // A comment after a plain value is not part of it.
                value.split(" #").next().unwrap_or("").trim()
            };
            let mut args: Vec<&str> = plain.split_whitespace().collect();
            args.extend(extra);
            out.push_str(&format!("{EXTRA_ARGS}: {}\n", quote(&args.join(" "))));
            found = true;
        } else {
            out.push_str(line);
        }
    }
    if !found {
        if !out.is_empty() && !out.ends_with('\n') {
            out.push('\n');
        }
        out.push_str(&format!("{EXTRA_ARGS}: {}\n", quote(&extra.join(" "))));
    }
    Some(out)
}
