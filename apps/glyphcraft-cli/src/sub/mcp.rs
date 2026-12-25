//! `glyphcraft-cli mcp`.

use super::Subcommand;
use crate::agents::Live;
use crate::io::{Failure, Outcome, usage};
use crate::user_settings::KeptSettings;
use std::path::Path;

use glyphcraft_engine::file_access::AutomationRoots;
use glyphcraft_engine::settings_file::settings_dir as app_settings_dir;
use glyphcraft_host::agents::{Saved, suite::WhenAppClosed};
use glyphcraft_mcp::{Backend, DEFAULT_ADDR, Headless, Policy, Remote, Server, http};

pub const SUBCOMMAND: Subcommand =
    Subcommand { name: "mcp", summary: "Run the MCP server on stdio or HTTP", usage: USAGE, options: &[], actions: &[], run: mcp };

/// The option spellings of `mcp`, which reads its own arguments.
pub const SPELLINGS: &[&str] = &[
    "--connect",
    "--headless",
    "--when-closed",
    "--transport",
    "--listen",
    "--read-only",
    "--allow",
    "--deny",
    "--automation-read-root",
    "--automation-write-root",
    "--settings-dir",
    "--recovery",
];

/// Those of them that take a value ([`crate::args::own_args`]).
pub const VALUED: &[&str] = &[
    "--connect",
    "--when-closed",
    "--transport",
    "--listen",
    "--allow",
    "--deny",
    "--automation-read-root",
    "--automation-write-root",
    "--settings-dir",
];

const USAGE: &str = "\
  glyphcraft-cli mcp [--connect ADDR | --headless | --when-closed launch|headless|error]
                    [--transport stdio|http] [--listen ADDR] [--automation-read-root DIR]
                    [--automation-write-root DIR] [--read-only]
                    [--allow PATTERN]... [--deny PATTERN]... [--settings-dir DIR] [--recovery]
      Run the MCP server on stdio. While Settings › AI Agents › Let AI agents use this window
      is on, the tools work in the open GlyphCraft window, inside the folders chosen there; no
      port or token is needed. Each call looks for the window, so the app may open and close
      while the server runs. While the app is closed, --when-closed decides, else the setting:
      launch opens it, headless works without a window in the same folders, error asks to open
      it. A session that began without a window stays without one. With --when-closed given, no
      tool works until agents are let in.
      While they are not let in when the server starts: attach to an app at 127.0.0.1:7985
      (glyphcraft --control 7985), else a headless session with a new font.
      --connect ADDR: only the app started with glyphcraft --control. --headless: only a session
      without a window.
      --transport http serves the streamable HTTP transport at http://ADDR/mcp instead;
      --listen ADDR sets the address (default 127.0.0.1:7986, this computer only). The HTTP
      server has no authentication: a non-loopback address lets anyone who can reach it edit,
      also in the open window that lets agents in.
      --automation-read-root DIR: the files commands read must lie inside DIR;
      --automation-write-root DIR: the files they write must lie inside DIR. Each is given once
      (also as --flag=DIR) and must be an existing folder. A root left out grants none of its
      access; without either, files are not confined. The roots confine the headless server and
      imply --headless; a running app confines itself (glyphcraft --control PORT
      --automation-read-root DIR ...), and there they hold for what a request presses in the
      window too. --read-only: only commands that read and write no files
      run. --allow PATTERN: only commands whose id matches a pattern run; --deny PATTERN:
      commands that match are refused, even when allowed. Patterns are shell-style (* and ?)
      over whole command ids, for example 'glyph.*'. With roots or any of these options,
      macros are refused. Refused commands are tool errors; they change nothing.
      --settings-dir DIR: the settings folder of a headless session, whose settings, glyph data
      and groups apply and where changed settings are written (default: GLYPHCRAFT_SETTINGS_DIR,
      else the app's folder; an empty DIR keeps them in memory). A running app uses its own, so
      it implies --headless, as --recovery does.
      --recovery: a headless session keeps copies of its unsaved documents in the app's folder
      of copies (beside the settings folder when --settings-dir names one). After each request a
      document changed since its last copy is copied once 30 seconds have passed since then; the
      copies an earlier run left are listed
      (app.recoverDocuments). Copies of documents still unsaved when the server ends stay for
      the next start.
";

fn mcp(args: &[String]) -> Outcome {
    let mut connect = None;
    let mut headless = false;
    let mut when_closed: Option<WhenAppClosed> = None;
    let mut transport_http = false;
    let mut listen: Option<String> = None;
    let mut policy = Policy::unrestricted();
    let (mut read_root, mut write_root): (Option<String>, Option<String>) = (None, None);
    let mut settings_dir: Option<String> = None;
    let mut recovery = false;
    let mut it = args.iter();
    while let Some(arg) = it.next() {
        let flag = arg.as_str();
        match flag {
            "--connect" => connect = Some(it.next().ok_or_else(|| usage("--connect needs an address"))?.clone()),
            "--headless" => headless = true,
            "--when-closed" => {
                let choice = it.next().and_then(|name| WhenAppClosed::parse(name));
                when_closed = Some(choice.ok_or_else(|| usage("--when-closed takes launch, headless or error"))?);
            }
            "--transport" => match it.next().map(String::as_str) {
                Some("stdio") => transport_http = false,
                Some("http") => transport_http = true,
                _ => return Err(usage("--transport takes stdio or http")),
            },
            "--listen" => listen = Some(it.next().ok_or_else(|| usage("--listen needs an address such as 127.0.0.1:7986"))?.clone()),
            "--read-only" => policy = policy.read_only(true),
            "--allow" => {
                policy = policy.allow(it.next().ok_or_else(|| usage("--allow needs a pattern"))?).map_err(|e| usage(format!("--allow: {e}")))?
            }
            "--deny" => policy = policy.deny(it.next().ok_or_else(|| usage("--deny needs a pattern"))?).map_err(|e| usage(format!("--deny: {e}")))?,
            "--automation-read-root" | "--automation-write-root" => {
                let dir = it.next().cloned().ok_or_else(|| usage(format!("{flag} needs a folder")))?;
                let slot = if flag == "--automation-read-root" { &mut read_root } else { &mut write_root };
                if slot.replace(dir).is_some() {
                    return Err(usage(format!("{flag} is given twice: it takes one folder")));
                }
            }
            "--settings-dir" => settings_dir = Some(it.next().ok_or_else(|| usage("--settings-dir needs a folder"))?.clone()),
            "--recovery" => recovery = true,
            other => return Err(usage(format!("unknown mcp option `{other}`"))),
        }
    }
    if headless && connect.is_some() {
        return Err(usage("use either --connect or --headless"));
    }
    if settings_dir.is_some() && connect.is_some() {
        return Err(usage("--settings-dir names the folder of a headless session; a running app uses its own"));
    }
    if recovery && connect.is_some() {
        return Err(usage("--recovery is for a headless session; a running app keeps its own copies"));
    }
    if when_closed.is_some() && (headless || connect.is_some() || settings_dir.is_some() || recovery || read_root.is_some() || write_root.is_some()) {
        return Err(usage(
            "--when-closed is for the window that takes agents (Settings › AI Agents); it does not go with --connect, --headless or the options of a headless session",
        ));
    }
    // Neither would do anything in a running app.
    let headless = headless || settings_dir.is_some() || recovery;
    if listen.is_some() && !transport_http {
        return Err(usage("--listen is the address of the HTTP transport: add --transport http"));
    }
    let roots = AutomationRoots::new(read_root.as_deref().map(Path::new), write_root.as_deref().map(Path::new)).map_err(Failure::Failed)?;
    if roots.is_some() && connect.is_some() {
        return Err(usage(
            "--automation-read-root and --automation-write-root confine the headless server; a running app confines itself: start it with `glyphcraft --control <port> --automation-read-root <dir> --automation-write-root <dir>`",
        ));
    }
    // A headless session is an editing session like the app's: changed glyphs get Last Changed
    // stamps. The other subcommands leave them out, so their output does not depend on the time.
    let headless_session = || {
        let mut h = Headless::with_document();
        h.0.set_clock(Some(glyphcraft_engine::clock::system_clock()));
        KeptSettings::new(h, settings_dir.as_deref(), recovery)
    };
    let backend: Box<dyn Backend> = if let Some(roots) = &roots {
        crate::io::note(&roots.describe());
        Box::new(headless_session())
    } else if headless {
        Box::new(headless_session())
    } else if let Some(addr) = connect {
        // An explicit address: fail loudly if the app is not there.
        Box::new(Remote::connect(&addr).map_err(|e| Failure::Failed(format!("cannot connect to {addr}: {e}")))?)
    } else if let Some(dir) = app_settings_dir().filter(|dir| when_closed.is_some() || Saved::read(dir).allows()) {
        Box::new(Live::new(dir, when_closed))
    } else if when_closed.is_some() {
        return Err(Failure::Failed("--when-closed: there is no settings folder, by which the window is found".into()));
    } else {
        match Remote::connect(DEFAULT_ADDR) {
            Ok(remote) => Box::new(remote),
            Err(_) => {
                crate::io::note(&format!(
                    "no app at {DEFAULT_ADDR}; running a headless session. To work in the open window, turn on Settings › AI Agents › Let AI agents use this window and start this again"
                ));
                Box::new(headless_session())
            }
        }
    };
    let mut server = Server::with_policy(backend, policy).with_roots(roots);
    if transport_http {
        let addr = listen.as_deref().unwrap_or(http::DEFAULT_LISTEN);
        let listener = std::net::TcpListener::bind(addr).map_err(|e| Failure::Failed(format!("cannot listen on {addr}: {e}")))?;
        let local = listener.local_addr().map_err(|e| Failure::Failed(format!("cannot listen on {addr}: {e}")))?;
        if !local.ip().is_loopback() {
            crate::io::warn(&format!("{local} is reachable from other computers, and the MCP server has no authentication"));
        }
        crate::io::note(&format!("MCP over HTTP at http://{local}{}", http::ENDPOINT));
        return http::serve(server, listener, http::Limits::default()).map_err(|e| Failure::Failed(format!("MCP transport: {e}")));
    }
    // stdout carries only protocol messages; everything else goes to stderr.
    let input = std::io::BufReader::new(std::io::stdin());
    server.serve(input, std::io::stdout()).map_err(|e| Failure::Failed(format!("MCP transport: {e}")))
}
