//! The last line of defence: a bug that panics must not take the user's work with it.
//!
//! Shipped code does not panic (AGENTS.md › Never crash); fallible work returns `Result`. If a bug
//! panics anyway, every entry point (command dispatch here, the MCP server, the control channel,
//! the UI frame) runs under [`catch_panic`], puts its state back and reports an internal error.
//!
//! On wasm a panic aborts, so this net only exists in native builds. The rule is what protects
//! the web app.

use std::any::Any;
use std::cell::RefCell;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Once;

use crate::crash;

/// Where and how the last panic of this thread happened, as the hook of [`install_hook`] saw it.
struct Seen {
    location: Option<String>,
    backtrace: String,
}

thread_local! {
    static LAST: RefCell<Option<Seen>> = const { RefCell::new(None) };
}

/// Makes the process remember, per thread, where a panic happened and its backtrace, so a crash report can say. The
/// earlier hook still runs. Calling it again does nothing.
pub fn install_hook() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        let previous = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| {
            let seen = Seen {
                location: info.location().map(|l| format!("{}:{}", l.file(), l.line())),
                backtrace: std::backtrace::Backtrace::force_capture().to_string(),
            };
            LAST.with(|last| {
                if let Ok(mut last) = last.try_borrow_mut() {
                    *last = Some(seen);
                }
            });
            previous(info);
        }));
    });
}

/// Runs `f`; a panic becomes `Err(message)`. The caller must leave its state consistent after an
/// `Err` (restore a snapshot, or rebuild what `f` was working on). The panic is also written as a
/// local crash report when a folder is set ([`crash::set_folder`]).
pub fn catch_panic<T>(f: impl FnOnce() -> T) -> Result<T, String> {
    catch_panic_in("", f)
}

/// [`catch_panic`] that names what was running (a command id) in the crash report.
pub fn catch_panic_in<T>(context: &str, f: impl FnOnce() -> T) -> Result<T, String> {
    catch_unwind(AssertUnwindSafe(f)).map_err(|payload| {
        let message = panic_message(payload.as_ref());
        log::error!("recovered from a panic: {message}");
        let seen = LAST.with(|last| last.try_borrow_mut().ok().and_then(|mut last| last.take()));
        if let Some(dir) = crash::folder() {
            let (location, backtrace) = seen.map_or((None, None), |s| (s.location, Some(s.backtrace)));
            if let Err(e) = crash::write(&dir, &crash::Report::new(context, &message, location, backtrace)) {
                log::warn!("the crash report could not be written to {}: {e}", dir.display());
            }
        }
        message
    })
}

/// The text of a panic payload (`panic!("…")` carries a `&str` or a `String`).
pub fn panic_message(payload: &(dyn Any + Send)) -> String {
    if let Some(s) = payload.downcast_ref::<&str>() {
        (*s).to_string()
    } else if let Some(s) = payload.downcast_ref::<String>() {
        s.clone()
    } else {
        "unknown panic".to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_panic_becomes_an_error_message() {
        assert_eq!(catch_panic(|| 7), Ok(7));
        assert_eq!(catch_panic(|| -> i32 { panic!("boom {}", 1) }), Err("boom 1".to_string()));
        assert_eq!(catch_panic(|| -> i32 { std::panic::panic_any(5_u8) }), Err("unknown panic".to_string()));
    }
}
