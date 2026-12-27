//! Part of `cmd::session`: what more than one area uses of it.

use super::*;

/// Runs `f`, which keeps the results of the steps it runs (`macros::hold_result`), and takes them off the count when
/// it ends: a run around it counts what `f` returns.
pub fn holding_results<T>(s: &mut Session, f: impl FnOnce(&mut Session) -> T) -> T {
    // Outside a batch nothing is held: anything still counted is from a run that was cut short.
    let before = if s.batch_is_idle() { 0 } else { s.extensions().results_held };
    s.extensions_mut().results_held = before;
    let out = f(s);
    s.extensions_mut().results_held = before;
    out
}

/// Runs the steps `f` as one undo step of `command` ([`Session::one_step`]). When they fail or are cancelled, the
/// documents are put back and so are the files: what the steps created is removed and what they replaced is
/// restored. A file that cannot be put back stays, and the error names it. Inside a running batch the batch does this.
/// The results `f` keeps are counted as [`holding_results`] says.
pub fn one_step_naming_files<T>(s: &mut Session, label: &str, command: &str, f: impl FnOnce(&mut Session) -> Result<T>) -> Result<T> {
    holding_results(s, |s| run_naming_files(s, label, command, f))
}

fn run_naming_files<T>(s: &mut Session, label: &str, command: &str, f: impl FnOnce(&mut Session) -> Result<T>) -> Result<T> {
    let outermost = s.batch_is_idle();
    if !outermost {
        return s.one_step(label, f);
    }
    let mut journal = None;
    let (outcome, written) = glyphcraft_format::written::collect(|| {
        let (outcome, kept) = glyphcraft_format::rollback::collect(|| s.one_step(label, f));
        journal = Some(kept);
        outcome
    });
    let Some(journal) = journal.filter(|j| !j.is_empty() || written.count > 0) else { return outcome };
    // A cancel after the last step is either noticed here or too late.
    match outcome.and_then(|out| crate::work::seal().map(|()| out)) {
        Ok(out) => Ok(out),
        Err(e) => {
            let left = journal.undo();
            if left.is_empty() {
                return Err(e);
            }
            let why = match e {
                crate::EngineError::BadParams { message, .. } => message,
                e => e.to_string(),
            };
            Err(crate::EngineError::BadParams { command: command.into(), message: format!("{why}; {}", glyphcraft_format::rollback::names(&left)) })
        }
    }
}
