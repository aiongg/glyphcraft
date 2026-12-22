//! Network access for extension indexes, entry files and screenshots: the desktop app and
//! `glyphcraft-cli extensions` both download through [`fetch`].
//!
//! Downloads use a Rust HTTPS client (rustls). Only `https://` is allowed, for the request and
//! for every redirect. The user name and password of an index URL go in the `Authorization`
//! header, never in the address the client sees, so no error text or log line carries them; a
//! redirect keeps them only to the same host. Each download has a size cap (on the decoded body
//! too), a connection timeout
//! and an overall timeout. [`fetch_with`] can also allow plain `http://` to a loopback address
//! (no redirects then), for tests and local index servers. The browser build has no HTTPS
//! client: there every download fails with a message.
#![cfg_attr(target_arch = "wasm32", allow(dead_code, unused_imports))]

use std::io::Read as _;
use std::time::Duration;

/// Seconds allowed to connect.
const CONNECT_TIMEOUT_S: u64 = 15;
/// Seconds allowed for a whole download.
const TOTAL_TIMEOUT_S: u64 = 120;
/// Most redirects followed.
const MAX_REDIRECTS: u32 = 5;
/// Longest error text kept from the HTTPS client.
const MAX_ERROR_CHARS: usize = 500;

/// Downloads `url` (an `https://` URL, which may carry `user:password@`) and returns its body,
/// refusing one over `max` bytes. `language` is sent as `Accept-Language`.
pub fn fetch(url: &str, max: usize, language: &str) -> Result<Vec<u8>, String> {
    fetch_with(url, max, language, false)
}

/// As [`fetch`]; with `loopback_http` an `http://` URL whose host is `127.0.0.1`, `localhost` or
/// `[::1]` is fetched too, without following redirects.
pub fn fetch_with(url: &str, max: usize, language: &str, loopback_http: bool) -> Result<Vec<u8>, String> {
    let shown = redact(url);
    let (scheme, rest) = match (url.strip_prefix("https://"), url.strip_prefix("http://")) {
        (Some(rest), _) => ("https", rest),
        (None, Some(rest)) if loopback_http && is_loopback(rest) => ("http", rest),
        _ => return Err(format!("{shown}: only https:// is fetched")),
    };
    let (credentials, address) = split_credentials(rest);
    download(scheme, address, credentials, max, language, &shown)
}

#[cfg(target_arch = "wasm32")]
fn download(_scheme: &str, _address: &str, _credentials: Option<&str>, _max: usize, _language: &str, shown: &str) -> Result<Vec<u8>, String> {
    Err(format!("{shown}: downloads are not available in the browser build"))
}

#[cfg(not(target_arch = "wasm32"))]
fn download(scheme: &str, address: &str, credentials: Option<&str>, max: usize, language: &str, shown: &str) -> Result<Vec<u8>, String> {
    let plain = scheme == "http";
    let config = ureq::Agent::config_builder()
        .https_only(!plain)
        .max_redirects(if plain { 0 } else { MAX_REDIRECTS })
        .redirect_auth_headers(ureq::config::RedirectAuthHeaders::SameHost)
        .timeout_connect(Some(Duration::from_secs(CONNECT_TIMEOUT_S)))
        .timeout_global(Some(Duration::from_secs(TOTAL_TIMEOUT_S)))
        .build();
    let agent = ureq::Agent::new_with_config(config);
    let mut request = agent.get(format!("{scheme}://{address}")).header("Accept-Language", language);
    if let Some(user) = credentials {
        request = request.header("Authorization", format!("Basic {}", base64(user_pass(user).as_bytes())));
    }
    let failed = |e: ureq::Error| format!("{shown}: {}", e.to_string().chars().take(MAX_ERROR_CHARS).collect::<String>());
    let mut response = request.call().map_err(failed)?;
    // With redirects off the client hands a redirect back as if it were the file.
    if !response.status().is_success() {
        return Err(format!("{shown}: the server answered {} instead of the file", response.status()));
    }
    let limit = u64::try_from(max).unwrap_or(u64::MAX);
    // The client's limit counts the bytes on the wire; the second one counts them after the client has undone a
    // `Content-Encoding`, which a build of it with compression does.
    let mut body = Vec::new();
    let read = response.body_mut().with_config().limit(limit).reader().take(limit.saturating_add(1)).read_to_end(&mut body);
    match read.map_err(ureq::Error::from) {
        Ok(_) if body.len() <= max => Ok(body),
        Ok(_) | Err(ureq::Error::BodyExceedsLimit(_)) => Err(format!("{shown}: larger than {max} bytes")),
        Err(e) => Err(failed(e)),
    }
}

/// Whether the host of `rest` (an address after `http://`) is a loopback name.
fn is_loopback(rest: &str) -> bool {
    let (_, address) = split_credentials(rest);
    let host_end = address.find(['/', '?', '#']).unwrap_or(address.len());
    let authority = address.get(..host_end).unwrap_or(address);
    let host = if authority.starts_with('[') {
        authority.split_once(']').map_or(authority, |(h, _)| h.trim_start_matches('['))
    } else {
        authority.split(':').next().unwrap_or(authority)
    };
    matches!(host, "127.0.0.1" | "localhost" | "::1")
}

/// `url` without the user name and password, for messages.
fn redact(url: &str) -> String {
    let Some((scheme, rest)) = url.split_once("://") else { return url.to_string() };
    let authority_end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    match rest.get(..authority_end).and_then(|a| a.rfind('@')) {
        Some(at) => format!("{scheme}://{}", rest.get(at.saturating_add(1)..).unwrap_or_default()),
        None => url.to_string(),
    }
}

/// `user:password@host/path` → (`user:password`, `host/path`); the `@` must be in the authority.
fn split_credentials(rest: &str) -> (Option<&str>, &str) {
    let authority_end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    match rest.get(..authority_end).and_then(|a| a.rfind('@')) {
        Some(at) => (rest.get(..at), rest.get(at.saturating_add(1)..).unwrap_or_default()),
        None => (None, rest),
    }
}

/// The `user:password` a Basic `Authorization` header encodes (RFC 7617), from the URL's user information. The colon is
/// there without a password too, as for an access token given as the user name (`https://TOKEN@host/`).
fn user_pass(credentials: &str) -> String {
    let mut decoded = percent_decode(credentials);
    if !credentials.contains(':') {
        decoded.push(':');
    }
    decoded
}

/// Standard base64 with padding (RFC 4648), for the Basic `Authorization` header.
fn base64(bytes: &[u8]) -> String {
    const DIGITS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3).saturating_mul(4));
    for chunk in bytes.chunks(3) {
        let byte = |i: usize| u32::from(chunk.get(i).copied().unwrap_or(0));
        let n = (byte(0) << 16) | (byte(1) << 8) | byte(2);
        for k in 0..4usize {
            let digit = usize::try_from((n >> (18 - 6 * k)) & 63).ok().and_then(|d| DIGITS.get(d));
            out.push(if k <= chunk.len() { digit.map_or('=', |d| char::from(*d)) } else { '=' });
        }
    }
    out
}

/// Decodes `%XX` escapes of a URL's user information; anything else stays as it is.
fn percent_decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while let Some(&b) = bytes.get(i) {
        let hex = bytes
            .get(i.saturating_add(1)..i.saturating_add(3))
            .and_then(|h| std::str::from_utf8(h).ok())
            .and_then(|h| u8::from_str_radix(h, 16).ok());
        match (b, hex) {
            (b'%', Some(v)) => {
                out.push(v);
                i = i.saturating_add(3);
            }
            _ => {
                out.push(b);
                i = i.saturating_add(1);
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

    use super::*;

    #[test]
    fn credentials_are_split_decoded_and_encoded() {
        assert_eq!(split_credentials("u:p%40ss@host/a@b.json"), (Some("u:p%40ss"), "host/a@b.json"));
        assert_eq!(split_credentials("host/a@b.json"), (None, "host/a@b.json"));
        assert_eq!(percent_decode("u:p%40ss%zz"), "u:p@ss%zz");
        assert_eq!(user_pass("u:p%40ss"), "u:p@ss");
        assert_eq!(user_pass("to%2Dken"), "to-ken:", "a user name alone still has its colon");
        assert_eq!(base64(b"u:p@ss"), "dTpwQHNz");
        assert_eq!(base64(b"ab"), "YWI=");
        assert_eq!(base64(b"a"), "YQ==");
        assert!(fetch("http://example.com/index.json", 10, "en").unwrap_err().contains("https"));
        assert!(fetch_with("http://example.com/index.json", 10, "en", true).unwrap_err().contains("https"));
    }

    /// Serves `body` once on a loopback port; returns the port and the request text it saw.
    fn serve(body: Vec<u8>) -> (u16, std::thread::JoinHandle<String>) {
        serve_with("200 OK", body)
    }

    /// [`serve`] with another status line and headers.
    fn serve_with(status: &'static str, body: Vec<u8>) -> (u16, std::thread::JoinHandle<String>) {
        use std::io::{Read, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let handle = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut seen = vec![0u8; 4096];
            let n = stream.read(&mut seen).unwrap();
            let head = format!("HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len());
            stream.write_all(head.as_bytes()).unwrap();
            stream.write_all(&body).unwrap();
            String::from_utf8_lossy(seen.get(..n).unwrap()).into_owned()
        });
        (port, handle)
    }

    #[test]
    fn a_loopback_server_is_fetched_within_the_cap_and_sends_credentials_as_a_header() {
        let (port, seen) = serve(b"hello".to_vec());
        let url = format!("http://u:p%40ss@127.0.0.1:{port}/index.json");
        assert_eq!(fetch_with(&url, 100, "de", true).unwrap(), b"hello");
        let request = seen.join().unwrap().to_ascii_lowercase();
        assert!(request.starts_with("get /index.json "), "{request}");
        assert!(request.contains("authorization: basic dtpwqhnz"), "{request}");
        assert!(request.contains("accept-language: de"), "{request}");
        assert!(!request.contains("p%40ss"));

        let (port, _seen) = serve(vec![b'x'; 50]);
        let error = fetch_with(&format!("http://u:secret@127.0.0.1:{port}/big"), 10, "en", true).unwrap_err();
        assert!(error.contains("larger than 10 bytes") && !error.contains("secret"), "{error}");
    }

    #[test]
    fn a_redirect_that_is_not_followed_is_an_error_and_not_the_file() {
        let (port, _seen) = serve_with("302 Found\r\nLocation: http://127.0.0.1:1/elsewhere", b"moved".to_vec());
        let error = fetch_with(&format!("http://127.0.0.1:{port}/index.json"), 100, "en", true).unwrap_err();
        assert!(error.contains("302"), "{error}");
    }

    #[test]
    fn plain_http_needs_the_switch_and_a_loopback_host() {
        assert!(fetch_with("http://127.0.0.1:1/x", 10, "en", false).unwrap_err().contains("only https"));
        assert!(is_loopback("localhost:80/x") && is_loopback("[::1]:80/x") && is_loopback("u:p@127.0.0.1/x"));
        assert!(!is_loopback("127.0.0.1.example.com/x") && !is_loopback("example.com/127.0.0.1"));
    }
}
