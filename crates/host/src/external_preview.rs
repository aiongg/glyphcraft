//! External Preview: a page any browser on the local network can open to watch the active tab. The
//! engine half, with the setting and the device lists, is `glyphcraft_engine::cmd::sharing`.
//!
//! Rows: `settings.sharing`, `sharing.*`, `settings.resetTrustedDevices`.
//!
//! - The server runs while `sharing.enableExternalPreview` is on (off by default), on a free port
//!   under a random path ([`crate::server`]); `sharing.status` gives the address to type on the
//!   device.
//! - A device is its IP address. A device the person has not trusted gets a page that asks it to
//!   wait, and is listed in `sharing.status` until `sharing.answerDevice` answers it. A refused
//!   device is told so while the preview runs. Trusted devices are kept until
//!   `settings.resetTrustedDevices`.
//! - A trusted device gets the tab's line ([`Line`]) drawn as SVG by `preview.render`: the text in
//!   the tab's master, shaped with its features, in colour while the current glyph has a colour
//!   drawing, inside an HTML page that reloads itself every [`REFRESH_SECONDS`] with a meta
//!   refresh. The page has no script; the browser's own zoom and scrolling move around in it.
//!
//! The host calls [`ExternalPreview::sync`] once per frame or wake-up ([`crate::services::Host`]
//! does). The server threads never touch the session: they read the device lists and the last
//! drawing the host hands them, and they collect the devices that asked, which the next call
//! passes to the session.

use std::net::IpAddr;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use glyphcraft_engine::Session;
use glyphcraft_engine::cmd::sharing::{self, MAX_PENDING_DEVICES, SharingState};
use glyphcraft_engine::text_session::{DEFAULT_TAB, SessionTextExt as _};
use serde_json::{Map, Value, json};

use crate::server::{Limits, Pages, Reply, Server};
use crate::{Scope, escape};

/// How often a trusted device's page reloads, in seconds.
pub const REFRESH_SECONDS: u32 = 1;
/// How often a waiting device's page asks again, in seconds.
pub const WAIT_REFRESH_SECONDS: u32 = 2;
/// The shortest time between two drawings of the tab; edits in between are drawn after it.
pub const MIN_DRAW_INTERVAL: Duration = Duration::from_millis(250);
/// How long after a failed start the server is tried again: the computer may have joined a network since.
pub const RETRY_INTERVAL: Duration = Duration::from_secs(30);
/// The drawing's heights in pixels, tried in turn until the line fits `preview.render`'s width
/// limit. The page scales the drawing to the width of the screen.
const DRAW_HEIGHTS: [f64; 6] = [400.0, 160.0, 64.0, 32.0, 16.0, 8.0];

/// Asks the host for a frame or wake-up from a server thread.
pub type Wake = Arc<dyn Fn() + Send + Sync>;

/// A tab's line: the parameters `preview.render` draws it with (`glyphs`, `master`, `features`,
/// `script`, `language`, `direction`, `color`), as `preview.editViewLine` gives them.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Line(pub Map<String, Value>);

impl Line {
    /// Whether it has no glyph to draw.
    fn is_empty(&self) -> bool {
        self.0.get("glyphs").and_then(Value::as_array).is_none_or(Vec::is_empty)
    }
}

/// The Edit View tab the page shows.
#[derive(Clone, Debug, PartialEq)]
pub struct Tab {
    /// The id of the document it shows.
    pub document: u64,
    pub title: String,
    /// What it shows and how.
    pub line: Line,
}

impl Tab {
    /// The active document's text session `tab` (`None`: the showing Edit View tab's, else the default tab), with the
    /// features it is shaped with, in `master` (`None`: the one the tab draws in, else the first). `None` when no
    /// document is open or the tab or master cannot be read.
    pub fn read(session: &mut Session, tab: Option<&str>, master: Option<&str>) -> Option<Tab> {
        let showing = session.showing_tab().map(|id| id.to_string());
        let tab = tab.or(showing.as_deref()).unwrap_or(DEFAULT_TAB);
        let (document, title) = session.active().map(|d| (d.id, d.title.clone()))?;
        let mut params = Map::new();
        params.insert("tab".into(), json!(tab));
        if let Some(master) = master {
            params.insert("master".into(), json!(master));
        }
        if let Some(features) = session.text_session(tab).map(|t| &t.features) {
            params.insert("features".into(), json!(features.active));
            params.insert("localized".into(), json!(features.localized));
            for (key, value) in [("script", &features.script), ("language", &features.language)] {
                if let Some(value) = value {
                    params.insert(key.into(), json!(value));
                }
            }
        }
        let reply = session.query("preview.editViewLine", &Value::Object(params)).ok()?;
        let line = reply.get("line").and_then(Value::as_object).cloned().unwrap_or_default();
        Some(Tab { document, title, line: Line(line) })
    }
}

/// What the page of a trusted device shows.
#[derive(Clone, Debug, Default, PartialEq)]
struct View {
    title: String,
    /// The `<svg>` element, or `None` with `note` saying why there is none.
    svg: Option<String>,
    note: String,
}

/// What the host hands the server threads, and what they collect for it.
#[derive(Default)]
struct ViewerState {
    trusted: Vec<String>,
    pending: Vec<String>,
    refused: Vec<String>,
    /// Devices that asked and are not yet in `pending`, oldest first.
    asking: Vec<String>,
    view: Arc<View>,
}

/// External Preview's [`Pages`].
pub struct Viewer {
    state: Mutex<ViewerState>,
    /// Called when a new device asks, so it is listed while the host is idle.
    wake: Wake,
}

impl Viewer {
    fn new(wake: Wake) -> Viewer {
        Viewer { state: Mutex::new(ViewerState::default()), wake }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, ViewerState> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl Pages for Viewer {
    fn answer(&self, rest: &str, peer: IpAddr) -> Reply {
        if !rest.is_empty() {
            return Reply::text(404, "Not found.");
        }
        let device = peer.to_canonical().to_string();
        let mut state = self.lock();
        if state.trusted.contains(&device) {
            let view = Arc::clone(&state.view);
            drop(state);
            return Reply::page(200, preview_page(&view));
        }
        if state.refused.contains(&device) {
            return Reply::page(
                403,
                page(
                    "External Preview",
                    None,
                    "<p>The computer refused this device. It can ask again once External Preview is turned off and on.</p>",
                ),
            );
        }
        let new = !state.pending.contains(&device) && !state.asking.contains(&device);
        if new && state.asking.len() < MAX_PENDING_DEVICES {
            state.asking.push(device.clone());
            drop(state);
            (self.wake)();
        }
        let body = format!(
            "<p>Waiting for the computer to confirm this device ({}). Accept it there; this page then shows the active Edit View.</p>",
            escape(&device)
        );
        Reply::page(200, page("External Preview", Some(WAIT_REFRESH_SECONDS), &body))
    }
}

/// The trusted device's page.
fn preview_page(view: &View) -> String {
    let body = match &view.svg {
        Some(svg) => format!("<main>{svg}</main>"),
        None => format!("<p>{}</p>", escape(&view.note)),
    };
    page(&view.title, Some(REFRESH_SECONDS), &body)
}

/// A page with no script; `refresh` reloads it after that many seconds.
fn page(title: &str, refresh: Option<u32>, body: &str) -> String {
    let refresh = refresh.map(|s| format!("<meta http-equiv=\"refresh\" content=\"{s}\">")).unwrap_or_default();
    format!(
        "<!doctype html><html lang=\"en\"><head><meta charset=\"utf-8\"><meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">{refresh}<title>{}</title><style>body{{margin:0;background:#fff;color:#000;font:16px system-ui,sans-serif}}main{{padding:16px}}svg{{display:block;width:100%;height:auto}}p{{margin:16px}}</style></head><body>{body}</body></html>",
        escape(title)
    )
}

/// What a drawing was made from: the tab and its document's revision.
#[derive(Clone, Debug, PartialEq)]
struct Drawn {
    tab: Option<Tab>,
    revision: u64,
}

/// External Preview: the server while the setting is on, and the hand-over between the
/// server threads and the session.
pub struct ExternalPreview {
    scope: Scope,
    wake: Wake,
    server: Option<Server<Viewer>>,
    /// The settings revision a start failed at, and when: the next try comes when the settings change or after
    /// [`RETRY_INTERVAL`].
    failed_at: Option<(u64, Instant)>,
    /// The device lists last handed to the server: trusted, pending, refused.
    devices: (Vec<String>, Vec<String>, Vec<String>),
    /// What the page shows was drawn from, and when.
    drawn: Option<(Drawn, Instant)>,
}

impl ExternalPreview {
    /// `scope`: the local network in an app, this computer in tests. `wake` is called from a server thread when a new
    /// device asks.
    pub fn new(scope: Scope, wake: Wake) -> ExternalPreview {
        ExternalPreview { scope, wake, server: None, failed_at: None, devices: Default::default(), drawn: None }
    }

    /// Once per frame: starts or stops the server with the setting, lists the devices that asked
    /// in the session, hands the server the device lists, and draws the tab `tab` reads when a
    /// trusted device may see it and it changed; `tab` is not called while no device is trusted.
    /// Returns how long until the next call is needed, when a drawing waits for
    /// [`MIN_DRAW_INTERVAL`] or a start that failed for [`RETRY_INTERVAL`].
    pub fn sync(&mut self, session: &mut Session, tab: impl FnOnce(&mut Session) -> Option<Tab>) -> Option<Duration> {
        if !sharing::enabled(session.settings()) {
            self.close(session);
            return None;
        }
        if self.server.is_none() {
            let revision = session.settings().revision();
            if let Some((failed, at)) = self.failed_at
                && failed == revision
                && let Some(left) = RETRY_INTERVAL.checked_sub(at.elapsed()).filter(|left| !left.is_zero())
            {
                return Some(left);
            }
            match Server::serve(Arc::new(Viewer::new(Arc::clone(&self.wake))), self.scope, Limits::default()) {
                Ok(server) => {
                    let state = session.sharing_mut();
                    state.address = Some(server.address.clone());
                    state.problem = None;
                    self.failed_at = None;
                    self.server = Some(server);
                }
                Err(problem) => {
                    let state = session.sharing_mut();
                    state.address = None;
                    state.problem = Some(problem);
                    self.failed_at = Some((revision, Instant::now()));
                    return Some(RETRY_INTERVAL);
                }
            }
        }
        let viewer = Arc::clone(self.server.as_ref()?.pages());

        let trusted = sharing::trusted_devices(session.settings());
        let asked = std::mem::take(&mut viewer.lock().asking);
        for device in &asked {
            session.sharing_mut().ask(device, &trusted);
        }
        let devices = (trusted, session.sharing().pending.clone(), session.sharing().refused.clone());
        if devices != self.devices {
            let mut state = viewer.lock();
            state.trusted.clone_from(&devices.0);
            state.pending.clone_from(&devices.1);
            state.refused.clone_from(&devices.2);
            drop(state);
            self.devices = devices;
        }

        // Nothing is drawn while no device may see it.
        if self.devices.0.is_empty() {
            self.drawn = None;
            return None;
        }
        let tab = tab(session);
        let revision = tab.as_ref().and_then(|t| session.documents().iter().find(|d| d.id == t.document)).map_or(0, |d| d.revision);
        let now = Drawn { tab, revision };
        if let Some((before, at)) = &self.drawn {
            if *before == now {
                return None;
            }
            let since = at.elapsed();
            if since < MIN_DRAW_INTERVAL {
                return Some(MIN_DRAW_INTERVAL.saturating_sub(since));
            }
        }
        let view = draw(session, now.tab.as_ref());
        viewer.lock().view = Arc::new(view);
        self.drawn = Some((now, Instant::now()));
        None
    }

    /// Closes the port and forgets the address and the waiting and refused devices.
    pub fn close(&mut self, session: &mut Session) {
        if let Some(mut server) = self.server.take() {
            server.stop();
        }
        self.failed_at = None;
        self.devices = Default::default();
        self.drawn = None;
        if *session.sharing() != SharingState::default() {
            *session.sharing_mut() = SharingState::default();
        }
    }
}

/// Draws `tab` with `preview.render`, or says why it cannot be drawn.
fn draw(session: &mut Session, tab: Option<&Tab>) -> View {
    let say = |title: &str, why: &str| View { title: title.to_string(), svg: None, note: why.to_string() };
    let Some(tab) = tab else { return say("External Preview", "The computer shows no Edit View.") };
    if session.active().map(|d| d.id) != Some(tab.document) {
        return say(&tab.title, "The Edit View's font is not the active document.");
    }
    if tab.line.is_empty() {
        return say(&tab.title, "The Edit View shows no glyphs.");
    }
    let mut shown = tab.line.clone();
    // The page shows the line as Edit View does, whatever the tab's Preview Area is set to.
    for (key, plain) in [("invert", json!(false)), ("flip", json!(false)), ("blur", json!(0))] {
        shown.0.entry(key).or_insert(plain);
    }
    // A master the font no longer has is drawn in the first master, as the tab draws it.
    let first = session.font().ok().and_then(|font| font.masters.first()).map(|m| m.id.clone());
    let mut lines = vec![shown.clone()];
    if let Some(first) = first
        && shown.0.insert("master".into(), json!(first)).is_some()
    {
        lines.push(shown);
    }
    let mut problem = String::new();
    for line in &lines {
        for size in DRAW_HEIGHTS {
            let mut params = line.0.clone();
            params.insert("format".into(), json!("svg"));
            params.insert("size".into(), json!(size));
            let params = Value::Object(params);
            match session.query("preview.render", &params) {
                Ok(reply) => {
                    return match reply.get("svg").and_then(Value::as_str) {
                        Some(svg) => View { title: tab.title.clone(), svg: Some(svg.to_string()), note: String::new() },
                        None => say(&tab.title, "The Edit View could not be drawn."),
                    };
                }
                Err(e) => problem = e.to_string(),
            }
        }
    }
    say(&tab.title, &format!("The Edit View could not be drawn: {problem}"))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing, clippy::string_slice)]

    use std::io::{Read, Write};
    use std::net::{SocketAddr, TcpStream};

    use super::*;

    /// Fetches `address` (`http://ip:port/token/`) and returns the status code and the body.
    fn fetch(address: &str) -> (u16, String) {
        let rest = address.strip_prefix("http://").unwrap();
        let (host, path) = rest.split_once('/').unwrap();
        let at: SocketAddr = host.parse().unwrap();
        let mut stream = TcpStream::connect(at).unwrap();
        stream.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        stream.write_all(format!("GET /{path} HTTP/1.1\r\nHost: {at}\r\n\r\n").as_bytes()).unwrap();
        let mut out = Vec::new();
        stream.read_to_end(&mut out).unwrap();
        let text = String::from_utf8(out).unwrap();
        let (head, body) = text.split_once("\r\n\r\n").unwrap();
        (head[9..12].parse().unwrap(), body.to_string())
    }

    fn tab(session: &mut Session) -> Option<Tab> {
        Tab::read(session, None, None)
    }

    #[test]
    fn external_preview_waits_for_confirmation_shows_the_tab_and_forgets_on_reset() {
        let mut session = Session::with_document();
        session.execute("path.addRectangle", &json!({"glyph": "A", "x": 0, "y": 0, "width": 400, "height": 600})).unwrap();
        session.execute("editView.setText", &json!({"text": "A"})).unwrap();
        let woken = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let counter = Arc::clone(&woken);
        let mut preview = ExternalPreview::new(
            Scope::ThisComputer,
            Arc::new(move || {
                counter.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            }),
        );

        // Off by default: nothing listens.
        preview.sync(&mut session, |_| None);
        assert_eq!(session.sharing().address, None);

        session.execute("settings.set", &json!({"id": "sharing.enableExternalPreview", "value": true})).unwrap();
        preview.sync(&mut session, |_| None);
        let address = session.sharing().address.clone().expect("the server runs once the setting is on");

        // A new device waits and is listed once the host looks.
        let (status, body) = fetch(&address);
        assert_eq!(status, 200);
        assert!(body.contains("Waiting") && !body.contains("<svg"), "{body}");
        assert!(body.contains("http-equiv=\"refresh\""), "the waiting page asks again by itself");
        assert_eq!(woken.load(std::sync::atomic::Ordering::SeqCst), 1, "a new device wakes the host");
        preview.sync(&mut session, tab);
        assert_eq!(session.sharing().pending, ["127.0.0.1"]);

        // Once trusted, it gets the tab as SVG, with no script.
        session.execute("sharing.answerDevice", &json!({"device": "127.0.0.1", "trust": true})).unwrap();
        preview.sync(&mut session, tab);
        let (status, body) = fetch(&address);
        assert_eq!(status, 200);
        assert!(body.contains("<svg"), "{body}");
        assert!(!body.contains("<script"), "{body}");

        // Reset: the device must be confirmed again.
        session.execute("settings.resetTrustedDevices", &json!({})).unwrap();
        preview.sync(&mut session, |_| None);
        let (_, body) = fetch(&address);
        assert!(body.contains("Waiting") && !body.contains("<svg"), "{body}");

        // A refused device is told so.
        preview.sync(&mut session, |_| None);
        session.execute("sharing.answerDevice", &json!({"device": "127.0.0.1", "trust": false})).unwrap();
        preview.sync(&mut session, |_| None);
        assert_eq!(fetch(&address).0, 403);

        // Off again: the port closes and the session forgets the address and the lists.
        session.execute("settings.set", &json!({"id": "sharing.enableExternalPreview", "value": false})).unwrap();
        preview.sync(&mut session, |_| None);
        assert_eq!(*session.sharing(), SharingState::default());
        let at: SocketAddr = address.strip_prefix("http://").unwrap().split_once('/').unwrap().0.parse().unwrap();
        assert!(TcpStream::connect_timeout(&at, Duration::from_secs(2)).is_err());
    }

    /// A start that failed is tried again after a while, without a change of the settings.
    #[test]
    fn a_failed_start_is_tried_again_later() {
        let mut session = Session::with_document();
        session.execute("settings.set", &json!({"id": "sharing.enableExternalPreview", "value": true})).unwrap();
        let mut preview = ExternalPreview::new(Scope::ThisComputer, Arc::new(|| {}));
        let revision = session.settings().revision();
        preview.failed_at = Some((revision, Instant::now()));
        let wait = preview.sync(&mut session, |_| None).expect("the host is asked to come back");
        assert!(wait <= RETRY_INTERVAL && session.sharing().address.is_none(), "{wait:?}");

        preview.failed_at = Some((revision, Instant::now().checked_sub(RETRY_INTERVAL).expect("a computer up for longer")));
        preview.sync(&mut session, |_| None);
        assert!(session.sharing().address.is_some());
        preview.close(&mut session);
    }

    #[test]
    fn the_tab_is_read_with_its_features_and_an_empty_one_is_said_to_be_empty() {
        let mut session = Session::with_document();
        assert!(Tab::read(&mut Session::new(), None, None).is_none(), "no document");
        assert!(Tab::read(&mut session, None, Some("no such master")).is_none());
        let empty = Tab::read(&mut session, None, None).unwrap();
        assert!(empty.line.is_empty());
        let view = draw(&mut session, Some(&empty));
        assert!(view.svg.is_none() && view.note.contains("no glyphs"), "{view:?}");

        session.execute("editView.setText", &json!({"tab": "two", "text": "BA"})).unwrap();
        let mut text = session.text_session("two").unwrap().clone();
        text.features.active = vec!["liga".into()];
        text.features.localized = true;
        text.features.script = Some("latn".into());
        session.put_text_session("two", text).unwrap();
        let line = Tab::read(&mut session, Some("two"), None).unwrap().line.0;
        assert_eq!((&line["glyphs"], &line["features"]), (&json!(["B", "A"]), &json!(["liga"])));
        assert_eq!((&line["script"], &line["language"]), (&json!("latn"), &json!("dflt")));

        // The showing tab is the one a host without tabs of its own shows, as Edit View draws it.
        session.execute("path.addRectangle", &json!({"glyph": "A", "x": 0, "y": 0, "width": 400, "height": 600})).unwrap();
        session.execute("view.newTab", &json!({"glyphs": ["A"]})).unwrap();
        let showing = Tab::read(&mut session, None, None).unwrap();
        assert_eq!(showing.line.0["glyphs"], json!(["A"]));
        let plain = draw(&mut session, Some(&showing));
        assert!(plain.svg.is_some(), "{plain:?}");
        session.execute("preview.invert", &json!({"on": true})).unwrap();
        session.execute("preview.flip", &json!({"on": true})).unwrap();
        assert_eq!(draw(&mut session, Some(&showing)), plain, "the Preview Area's settings are its own");
    }
}
