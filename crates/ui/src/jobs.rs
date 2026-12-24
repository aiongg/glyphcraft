//! Work on threads of its own. A thread takes along for whom the work is ([`Scope`]): what a request of the control channel
//! asked for stays inside the automation roots there too.

use craft::host::Host;
use glyphcraft_engine::file_access;

/// Runs `job` through the host's jobs, in the scope this thread works in now.
pub fn spawn(host: &Host, name: &str, job: impl FnOnce() + Send + 'static) {
    let scope = file_access::scope();
    host.jobs().spawn(name, Box::new(move || scope.run(job)));
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use std::path::Path;

    fn starts(dir: &Path, out: &mut Vec<String>) {
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                starts(&path, out);
            } else if path.extension().is_some_and(|e| e == "rs") && path.file_name().is_some_and(|n| n != "jobs.rs") {
                let text: String = std::fs::read_to_string(&path).unwrap().split_whitespace().collect();
                if text.contains("jobs().spawn(") {
                    out.push(path.display().to_string());
                }
            }
        }
    }

    #[test]
    fn every_job_takes_its_scope_along() {
        let mut found = Vec::new();
        starts(&Path::new(env!("CARGO_MANIFEST_DIR")).join("src"), &mut found);
        assert!(found.is_empty(), "start jobs with `crate::jobs::spawn`: {found:?}");
    }
}
