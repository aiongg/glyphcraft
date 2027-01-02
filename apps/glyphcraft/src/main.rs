//! GlyphCraft, the desktop app: starts the window with everything that stands in it (`registry.rs`).
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod app_icon;
mod registry;

use std::process::ExitCode;

use glyphcraft_shell::{Extra, Options};

const HELP: &str = "glyphcraft [options] [font]
  --control <port>   listen for screenshots, clicks and keys on this computer (docs/window.md);
                     clients sign in with the token in GLYPHCRAFT_CONTROL_TOKEN
  --dark, --light    whatever the system says
  --size <w>x<h>     the size a window has the first time, in points
  --settings <dir>   keep settings, recent fonts and copies of unsaved work in this folder; empty keeps none
  --catalog <code>=<file>
                     a catalog of translations beside those of the app, such as de=glyphcraft.tsv; can be given again
  --times            write into the log after each drag how long its frames took
  --bare-root        with --control: no font stands in the first window of the app, as on a Mac
  --watch            with --control: shows a person where an agent points, what it presses and what it is about to
                     do, with a caption that can pause and stop it";

fn main() -> ExitCode {
    let options = match options(std::env::args_os().skip(1)) {
        Ok(Some(options)) => options,
        Ok(None) => {
            println!("{HELP}");
            return ExitCode::SUCCESS;
        }
        Err(error) => {
            eprintln!("glyphcraft: {error}\n\n{HELP}");
            return ExitCode::from(2);
        }
    };
    let options = Options { icon: Some(app_icon::viewport_icon(std::env::current_exe().ok().as_deref())), ..options };
    match glyphcraft_shell::run(options, registry::registry()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("glyphcraft: {error}");
            ExitCode::FAILURE
        }
    }
}

/// `None` when only the help was asked for.
fn options(mut args: impl Iterator<Item = std::ffi::OsString>) -> Result<Option<Options>, String> {
    let mut options = Options::default();
    while let Some(arg) = args.next() {
        let mut value = |name: &str| args.next().and_then(|value| value.into_string().ok()).ok_or_else(|| format!("{name} needs a value"));
        match arg.to_str() {
            Some("--help" | "-h") => return Ok(None),
            Some("--dark") => options.dark = Some(true),
            Some("--light") => options.dark = Some(false),
            Some("--control") => {
                let port = value("--control")?.parse().map_err(|e| format!("--control: {e}"))?;
                let token = std::env::var("GLYPHCRAFT_CONTROL_TOKEN").ok().filter(|token| !token.is_empty());
                options.control = Some((port, token.ok_or("--control needs a token in GLYPHCRAFT_CONTROL_TOKEN")?));
            }
            Some("--size") => {
                let text = value("--size")?;
                let sides = text.split_once('x').and_then(|(w, h)| Some([w.parse().ok()?, h.parse().ok()?]));
                options.size = Some(sides.ok_or_else(|| format!("--size: `{text}` is not like 1440x900"))?);
            }
            Some("--catalog") => options.catalogs.push(Extra::read(&value("--catalog")?).map_err(|e| format!("--catalog: {e}"))?),
            Some("--times") => options.times = true,
            Some("--bare-root") => options.bare_root = true,
            Some("--watch") => options.watch = true,
            Some("--settings") => options.settings = Some(args.next().ok_or("--settings needs a folder")?),
            Some(unknown) if unknown.starts_with("--") => return Err(format!("unknown option `{unknown}`")),
            _ => options.file = Some(arg.into()),
        }
    }
    if options.watch && options.control.is_none() {
        return Err("--watch goes with --control".to_owned());
    }
    Ok(Some(options))
}
