//! `glyphcraft-cli control`.

use super::Subcommand;
use crate::args;
use crate::io::{Failure, Outcome, usage};
use crate::user_settings::KeptSettings;
use std::path::Path;

use glyphcraft_engine::file_access::AutomationRoots;
use glyphcraft_host::Scope;
use glyphcraft_mcp::control::{self, Control};
use glyphcraft_mcp::{Headless, Policy, Server};

pub const SUBCOMMAND: Subcommand =
    Subcommand { name: "control", summary: "Serve the control channel without a window", usage: USAGE, options: &[], actions: &[], run: control_cmd };

/// The option spellings of `control`, which reads its own arguments.
pub const SPELLINGS: &[&str] = &[
    "--listen",
    "--headless",
    "--read-only",
    "--allow",
    "--deny",
    "--automation-read-root",
    "--automation-write-root",
    "--settings-dir",
    "--recovery",
];

const USAGE: &str = "\
  glyphcraft-cli control [--listen PORT|ADDR] [--headless] [--automation-read-root DIR]
                        [--automation-write-root DIR] [--read-only] [--allow PATTERN]... [--deny PATTERN]...
                        [--settings-dir DIR] [--recovery]
      Serve the control channel of docs/control-protocol.md over an engine session in this
      process, as `glyphcraft --control PORT` does for the app: one JSON request per line on
      127.0.0.1:PORT (default 7985), one JSON reply per line. Methods: engine.execute,
      engine.queries, engine.commands, document.inspect, events.list, events.clear,
      events.subscribe, events.unsubscribe, interaction.* (live previews), edit.* (the
      pointer tools), control.cancel and control.methods; the ui.* methods need the app. There is no authentication: a
      non-loopback ADDR lets anyone who can reach it edit. --headless is accepted for
      symmetry with `mcp`; this server never opens a window. The roots, --read-only,
      --allow and --deny are those of `mcp`. The session starts with a new font.
      --settings-dir DIR: the settings folder, whose settings, glyph data, groups, snippets,
      extension modules and macros apply and where changed settings are written (default:
      GLYPHCRAFT_SETTINGS_DIR, else the app's folder; an empty DIR keeps the settings in memory).
      --recovery: keep copies of unsaved documents as the app does, at most every 30 seconds, and
      list those an earlier run left (app.recoverDocuments); copies of documents still unsaved
      when the server ends stay for the next start.
      While the setting sharing.enableExternalPreview is on, trusted devices of the local network
      can watch the text of tab \"1\" (sharing.status gives the address); never with a root.
";

fn control_cmd(args: &[String]) -> Outcome {
    let mut listen: Option<String> = None;
    let mut policy = Policy::unrestricted();
    let (mut read_root, mut write_root): (Option<String>, Option<String>) = (None, None);
    let mut settings_dir: Option<String> = None;
    let mut recovery = false;
    let mut it = args.iter();
    while let Some(arg) = it.next() {
        let arg = args::spell_long(SPELLINGS, arg)?;
        // The roots also come as `--flag=DIR`.
        let (flag, inline) = match arg.split_once('=') {
            Some((f, v)) if f.starts_with("--automation-") => (f, Some(v.to_string())),
            _ => (arg.as_str(), None),
        };
        match flag {
            "--listen" => listen = Some(it.next().ok_or_else(|| usage("--listen needs a port or an address such as 127.0.0.1:7985"))?.clone()),
            "--headless" => {}
            "--read-only" => policy = policy.read_only(true),
            "--allow" => {
                policy = policy.allow(it.next().ok_or_else(|| usage("--allow needs a pattern"))?).map_err(|e| usage(format!("--allow: {e}")))?
            }
            "--deny" => policy = policy.deny(it.next().ok_or_else(|| usage("--deny needs a pattern"))?).map_err(|e| usage(format!("--deny: {e}")))?,
            "--automation-read-root" | "--automation-write-root" => {
                let dir = inline.or_else(|| it.next().cloned()).ok_or_else(|| usage(format!("{flag} needs a folder")))?;
                let slot = if flag == "--automation-read-root" { &mut read_root } else { &mut write_root };
                if slot.replace(dir).is_some() {
                    return Err(usage(format!("{flag} is given twice: it takes one folder")));
                }
            }
            "--settings-dir" => settings_dir = Some(it.next().ok_or_else(|| usage("--settings-dir needs a folder"))?.clone()),
            "--recovery" => recovery = true,
            other => return Err(usage(format!("unknown control option `{other}`"))),
        }
    }
    let addr = match listen.as_deref() {
        None => format!("127.0.0.1:{}", control::DEFAULT_PORT),
        Some(text) if text.parse::<u16>().is_ok() => format!("127.0.0.1:{text}"),
        Some(text) => text.to_string(),
    };
    let roots = AutomationRoots::new(read_root.as_deref().map(Path::new), write_root.as_deref().map(Path::new)).map_err(Failure::Failed)?;
    if let Some(roots) = &roots {
        crate::io::note(&roots.describe());
    }
    let listener = std::net::TcpListener::bind(&addr).map_err(|e| Failure::Failed(format!("cannot listen on {addr}: {e}")))?;
    let local = listener.local_addr().map_err(|e| Failure::Failed(format!("cannot listen on {addr}: {e}")))?;
    if !local.ip().is_loopback() {
        crate::io::warn(&format!("{local} is reachable from other computers, and the control channel has no authentication"));
    }
    // An editing session like the app's: changed glyphs get Last Changed stamps.
    let mut session = Headless::with_document();
    session.0.set_clock(Some(glyphcraft_engine::clock::system_clock()));
    // Roots confine what leaves this computer too: turning the preview on is refused with them, and a stored setting
    // does not get round that.
    let preview = roots.is_none().then_some(Scope::LocalNetwork);
    let session = KeptSettings::timed(session, settings_dir.as_deref(), recovery, preview);
    let server = Server::with_policy(Box::new(session), policy).with_roots(roots);
    crate::io::note(&format!("control channel at {local}"));
    control::serve(Control::new(server), listener).map_err(|e| Failure::Failed(format!("control channel: {e}")))
}
