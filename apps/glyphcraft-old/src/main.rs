//! GlyphCraft, the desktop app: the window of `glyphcraft-ui` on the craft framework.
//!
//! A FILE argument opens that font with a tab per display string it stores; a `glyphcraft://show/?…` URL opens its
//! files and shows its glyphs (`url.show`). Either takes the place of the Start Window, which also shows when they
//! open nothing.
//! `--safe-mode`, or Alt and Shift held as the window opens, lists the extension modules but runs none.
//! `--control PORT` listens on `127.0.0.1:PORT` for the JSON control protocol
//! (`docs/control-protocol.md`). `--automation-read-root` and `--automation-write-root` (or
//! `GLYPHCRAFT_AUTOMATION_READ_ROOT` / `_WRITE_ROOT`) confine the files control requests read and write.
//!
//! While `sharing.enableExternalPreview` is on, it serves External Preview to the local network
//! ([`external_preview`], run each frame through the UI's frame hook). `glyphcraft_host::server` is the
//! web server behind it and behind the TrueType preview page. The user's settings, the window's layout and custom glyph
//! data are read from the settings folder when the window opens, and the settings and the layout written back whenever
//! they change ([`user_files`] over `glyphcraft_engine::settings_file`; `GLYPHCRAFT_SETTINGS_DIR` replaces the folder); the window's place, the snippets and the
//! extension folders (Modules and Macros) are in it too. The engine gets the system clock for Last Changed stamps. The PDF a drawing app puts on
//! the clipboard is read off the window's thread for a paste on the canvas ([`clipboard`]). The Extension Manager's
//! HTTPS downloads are [`net`]. File › Print… prints through the system's queue ([`spooler`]).
#![forbid(unsafe_code)]
// A release build for Windows opens no console window beside its own.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

#[cfg(not(target_arch = "wasm32"))]
#[path = "../../glyphcraft/src/app_icon.rs"]
mod app_icon;
#[cfg(not(target_arch = "wasm32"))]
mod clipboard;
#[cfg(not(target_arch = "wasm32"))]
mod external_preview;
#[cfg(not(target_arch = "wasm32"))]
mod layout_file;
#[cfg(not(target_arch = "wasm32"))]
mod net;
#[cfg(not(target_arch = "wasm32"))]
mod spooler;
#[cfg(not(target_arch = "wasm32"))]
mod user_files;

use std::process::ExitCode;

#[cfg(not(target_arch = "wasm32"))]
const USAGE: &str = "\
GlyphCraft, the font editor

USAGE:
  glyphcraft [FILE | URL] [--safe-mode] [--new-window] [--language-file CODE=FILE]
            [--control PORT [--automation-read-root DIR] [--automation-write-root DIR]]

  FILE             a font file to open (default: the Start Window, or a new font when the
                   Start Window is turned off)
  URL              a glyphcraft://show/?path=…&glyph=… URL: open its files and show its glyphs
                   in a new tab
  --safe-mode      start with every extension module off (also: hold Alt and Shift while the
                   window opens); Help › Load Extensions turns them on for the session
  --new-window     open the window with places (Start, Glyphs, Edit …) instead of the one with
                   panels; Settings › Appearance has the same choice for every start
  --language-file CODE=FILE
                   a translation of the interface to try out, such as de=glyphcraft.tsv; Settings ›
                   General lists its language. Can be given more than once
  --control PORT   listen on 127.0.0.1:PORT for the JSON control protocol (no authentication:
                   enable it only while you use it)
  --automation-read-root DIR, --automation-write-root DIR
                   control requests read files only inside the read root and write files only
                   inside the write root (also --flag=DIR, or GLYPHCRAFT_AUTOMATION_READ_ROOT and
                   GLYPHCRAFT_AUTOMATION_WRITE_ROOT; a flag replaces its variable). Each must be an
                   existing folder; a root left out grants none of its access. What you do in the
                   window is not confined, except for what it works out by itself, such as the
                   checks in Release. What you press in the moment a request arrives can count as
                   the request's: a save is refused then, and works when you press again.
                   Without --control they are ignored.
                   They are no sandbox: a client you don't trust needs an app that runs as a
                   user who can reach only those files.
  -h, --help       this text
  -V, --version    the version

  Settings, the window's layout and custom glyph data are read from the settings folder, and the
  settings and the layout are written back there when they change; extension modules and macros
  come from its Modules and Macros folders. GLYPHCRAFT_SETTINGS_DIR replaces the folder; set but
  empty, it keeps everything in memory.
";

#[cfg(not(target_arch = "wasm32"))]
fn main() -> ExitCode {
    let options = match options(arguments(std::env::args_os().skip(1))) {
        Ok(Some(options)) => options,
        Ok(None) => return ExitCode::SUCCESS,
        Err(error) => {
            report(&error);
            return ExitCode::from(2);
        }
    };
    match glyphcraft_ui::run(options) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            report(&error.to_string());
            ExitCode::FAILURE
        }
    }
}

/// Says why the app does not start: on standard error, and in a message box where a release build has no console.
#[cfg(not(target_arch = "wasm32"))]
fn report(error: &str) {
    eprintln!("glyphcraft: {error}");
    #[cfg(all(windows, not(debug_assertions)))]
    {
        // Without the help text that follows the message about an unknown option: it is taller than a small screen.
        let message = error.split("\n\n").next().unwrap_or(error);
        rfd::MessageDialog::new().set_level(rfd::MessageLevel::Error).set_title("GlyphCraft").set_description(message).show();
    }
}

/// The arguments as text. A file manager can hand over a file name that is not valid Unicode; its bad bytes are
/// replaced, so that the window opens and says which file it cannot find.
#[cfg(not(target_arch = "wasm32"))]
fn arguments(args: impl Iterator<Item = std::ffi::OsString>) -> impl Iterator<Item = String> {
    args.map(|arg| arg.to_string_lossy().into_owned())
}

/// The options of the command line; `None` when it only asked for the help or the version.
#[cfg(not(target_arch = "wasm32"))]
fn options(mut args: impl Iterator<Item = String>) -> Result<Option<glyphcraft_ui::Options>, String> {
    let root_env = |name: &str| std::env::var_os(name).filter(|v| !v.is_empty()).map(std::path::PathBuf::from);
    let mut read_root = root_env("GLYPHCRAFT_AUTOMATION_READ_ROOT");
    let mut write_root = root_env("GLYPHCRAFT_AUTOMATION_WRITE_ROOT");
    let (mut read_given, mut write_given) = (false, false);
    let mut port = None;
    let mut safe_mode = false;
    let mut new_window = false;
    let mut languages = Vec::new();
    let mut launch = None;
    while let Some(arg) = args.next() {
        // The roots also come as `--flag=DIR`.
        let (flag, inline) = match arg.split_once('=') {
            Some((f, v)) if f.starts_with("--automation-") => (f.to_string(), Some(v.to_string())),
            _ => (arg.clone(), None),
        };
        if flag == "--automation-read-root" || flag == "--automation-write-root" {
            let dir = inline.or_else(|| args.next()).ok_or_else(|| format!("{flag} needs a folder"))?;
            let (slot, given) =
                if flag == "--automation-read-root" { (&mut read_root, &mut read_given) } else { (&mut write_root, &mut write_given) };
            if std::mem::replace(given, true) {
                return Err(format!("{flag} is given twice: it takes one folder"));
            }
            *slot = Some(dir.into());
            continue;
        }
        if flag == "--language-file" {
            let value = inline.or_else(|| args.next()).ok_or("--language-file needs CODE=FILE")?;
            languages.push(glyphcraft_ui::app::tongue::Extra::read(&value).map_err(|e| format!("--language-file: {e}"))?);
            continue;
        }
        match arg.as_str() {
            "-h" | "--help" => {
                print!("{USAGE}");
                return Ok(None);
            }
            "-V" | "--version" => {
                println!("glyphcraft {}", env!("CARGO_PKG_VERSION"));
                return Ok(None);
            }
            "--safe-mode" => safe_mode = true,
            "--new-window" => new_window = true,
            "--control" => {
                let value = args.next().ok_or("--control needs a port number")?;
                port = Some(value.parse::<u16>().map_err(|_| format!("--control: `{value}` is not a port number"))?);
            }
            other => launch = Some(launch_arg(other)?),
        }
    }
    let (control, roots) = match port {
        Some(port) => control(port, read_root.as_deref(), write_root.as_deref())?,
        None => (None, None),
    };
    Ok(Some(desktop(glyphcraft_ui::Options { control, control_port: port, roots, safe_mode, new_window, languages, launch, ..Default::default() })))
}

/// What a command-line argument that is no option opens: a `glyphcraft:` URL, else a font file. An unknown option is
/// refused.
#[cfg(not(target_arch = "wasm32"))]
fn launch_arg(arg: &str) -> Result<glyphcraft_ui::app::startup::Launch, String> {
    use glyphcraft_ui::app::startup::Launch;
    if arg.starts_with('-') {
        return Err(format!("unknown option `{arg}`\n\n{USAGE}"));
    }
    const SCHEME: &str = "glyphcraft:";
    if arg.get(..SCHEME.len()).is_some_and(|s| s.eq_ignore_ascii_case(SCHEME)) {
        return Ok(Launch::Url(arg.to_string()));
    }
    Ok(Launch::File(arg.to_string()))
}

/// The control channel's listener, `None` when the port could not be bound, and the folders its requests may use.
#[cfg(not(target_arch = "wasm32"))]
type Control = (Option<std::net::TcpListener>, Option<std::sync::Arc<glyphcraft_engine::file_access::AutomationRoots>>);

/// The control channel on `port` and the folders its requests may use.
#[cfg(not(target_arch = "wasm32"))]
fn control(port: u16, read_root: Option<&std::path::Path>, write_root: Option<&std::path::Path>) -> Result<Control, String> {
    // Checked before anything opens, so a mistyped root never leaves an unconfined channel.
    let roots = glyphcraft_engine::file_access::AutomationRoots::new(read_root, write_root)?;
    if let Some(roots) = &roots {
        eprintln!("glyphcraft: control requests: {}", roots.describe());
    }
    // A port another program holds is reported, and the window opens without the channel.
    let control = match std::net::TcpListener::bind(("127.0.0.1", port)) {
        Ok(listener) => {
            eprintln!("glyphcraft: control channel listening on 127.0.0.1:{port}");
            Some(listener)
        }
        Err(e) => {
            eprintln!("glyphcraft: control channel: cannot listen on 127.0.0.1:{port}: {e}");
            None
        }
    };
    Ok((control, roots))
}

/// `options` with what only the desktop app supplies: the system clock, External Preview's frame hook, the preview web
/// server, the folder of copies of unsaved work (`glyphcraft_engine::recovery`), the settings folder (settings, snippets and extension folders), the system browser and file manager, the
/// system clipboard's text and PDF ([`clipboard`]), and the HTTPS downloads of the Extension Manager.
#[cfg(not(target_arch = "wasm32"))]
fn desktop(options: glyphcraft_ui::Options) -> glyphcraft_ui::Options {
    let frame_hook: glyphcraft_ui::MakeFrameHook = Box::new(|ctx| {
        let ctx = ctx.clone();
        let wake = std::sync::Arc::new(move || ctx.request_repaint());
        Box::new(external_preview::Hook(glyphcraft_host::external_preview::ExternalPreview::new(glyphcraft_host::Scope::LocalNetwork, wake)))
    });
    glyphcraft_ui::Options {
        frame_hook: Some(frame_hook),
        preview_host: Some(Box::new(glyphcraft_host::server::PreviewServer::default())),
        print_host: Some(std::sync::Arc::new(spooler::Spooler)),
        recovery_dir: glyphcraft_engine::recovery::folder(
            user_files::settings_dir().as_deref(),
            glyphcraft_engine::recovery::settings_dir_is_own(None),
            |name| std::env::var_os(name),
        ),
        recovery: glyphcraft_engine::recovery::Copies::open(
            user_files::settings_dir().as_deref(),
            glyphcraft_engine::recovery::settings_dir_is_own(None),
        )
        .unwrap_or_else(|why| {
            eprintln!("glyphcraft: {why}");
            None
        })
        .map(|copies| Box::new(copies) as Box<dyn glyphcraft_ui::app::recovery::RecoveryHost>),
        user_store: Some(Box::new(user_files::UserFiles::in_settings_folder())),
        opener: glyphcraft_ui::Opener::system(),
        clipboard_reader: Some(glyphcraft_ui::app::clipboard::system_text),
        clipboard_flavours: Some(Box::new(clipboard::SystemClipboard::default())),
        fetch: Some(net::fetch),
        settings_dir: user_files::settings_dir(),
        clock: Some(glyphcraft_engine::clock::system_clock()),
        icon: Some(app_icon::viewport_icon(std::env::current_exe().ok().as_deref())),
        ..options
    }
}

#[cfg(target_arch = "wasm32")]
fn main() -> ExitCode {
    ExitCode::SUCCESS
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use glyphcraft_ui::app::startup::Launch;

    use super::{arguments, launch_arg};

    #[test]
    fn an_argument_names_a_url_or_a_file_and_an_unknown_option_is_refused() {
        let url = "GlyphCraft://show/?path=/fonts/a.glyphs&glyph=A";
        assert_eq!(launch_arg(url), Ok(Launch::Url(url.to_string())));
        assert_eq!(launch_arg("fonts/a.glyphs"), Ok(Launch::File("fonts/a.glyphs".to_string())));
        assert!(launch_arg("--safe").is_err_and(|e| e.starts_with("unknown option `--safe`")));
    }

    #[cfg(unix)]
    #[test]
    fn a_file_name_that_is_not_unicode_is_an_argument_like_any_other() {
        use std::os::unix::ffi::OsStringExt;
        let args = arguments([std::ffi::OsString::from_vec(b"caf\xe9.ttf".to_vec()), "--safe-mode".into()].into_iter());
        assert_eq!(args.collect::<Vec<_>>(), ["caf\u{fffd}.ttf", "--safe-mode"]);
    }
}
