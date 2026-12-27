//! Part of `cmd::clipboard_masters`: what more than one area uses of it.

use std::hash::{BuildHasher as _, Hasher as _, RandomState};

/// Tells the copies of one session from those of another, since each numbers its documents from 1.
pub struct SessionMark(pub Option<String>);

impl Default for SessionMark {
    /// A new one. In the browser there is none, and a copy goes by the name of its glyph: without the system's random source
    /// the keys of a `RandomState` may be the same in every run.
    fn default() -> Self {
        let random = || format!("{:016x}", RandomState::new().build_hasher().finish());
        Self((!cfg!(target_arch = "wasm32")).then(random))
    }
}
