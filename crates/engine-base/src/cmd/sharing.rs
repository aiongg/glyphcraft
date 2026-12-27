//! Part of `cmd::sharing`: what more than one area uses of it.

use std::net::IpAddr;

use super::*;

/// Most devices waiting for an answer at once; more are not listed until one is answered.
pub const MAX_PENDING_DEVICES: usize = 8;

/// Longest device text read from parameters, in bytes (an IPv6 address with a zone fits).
pub const MAX_DEVICE_BYTES: usize = 64;

/// External Preview while the app runs it: what the server and the commands share.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SharingState {
    /// The page's address while a host serves it.
    pub address: Option<String>,
    /// Why the server could not start, while it cannot.
    pub problem: Option<String>,
    /// Devices that asked to see the preview and wait for an answer, oldest first.
    pub pending: Vec<String>,
    /// Devices refused while the preview runs, oldest first.
    pub refused: Vec<String>,
}

impl SharingState {
    /// Lists `device` as waiting for an answer unless it is trusted, refused, already waiting, or
    /// [`MAX_PENDING_DEVICES`] wait. Returns whether it was added.
    pub fn ask(&mut self, device_text: &str, trusted: &[String]) -> bool {
        let Some(d) = device(device_text) else { return false };
        if trusted.contains(&d) || self.refused.contains(&d) || self.pending.contains(&d) || self.pending.len() >= MAX_PENDING_DEVICES {
            return false;
        }
        self.pending.push(d);
        true
    }
}

/// A device as the lists keep it: the IP address in its canonical text (an IPv4 address mapped
/// into IPv6 as plain IPv4). `None` when `text` is not an IP address.
pub fn device(text: &str) -> Option<String> {
    let text = text.trim();
    if text.len() > MAX_DEVICE_BYTES {
        return None;
    }
    text.parse::<IpAddr>().ok().map(|ip| ip.to_canonical().to_string())
}
