//! `cargo xtask perf`: times the operations that have a budget (`xtask/perf-budgets.toml`) on a
//! family built in code (`perf/family.rs`) and on Inter Roman from the corpus, and compares each
//! median with its budget and, with `--baseline`, with an earlier run.
//!
//! Only a release build is judged: debug-build numbers are printed and marked `unjudged`. The
//! report records the date and the machine (processor model and thread count, no host name).
//! The smoke test at the bottom runs the whole suite on a tiny family and checks that every case
//! ran; it checks no time.

mod family;

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::time::Instant;

use glyphcraft_engine::Session;
use glyphcraft_engine::compile::preview::{PreviewKind, layout_font};
use serde_json::{Value, json};

const BUDGETS: &str = include_str!("../perf-budgets.toml");
const USAGE: &str =
    "usage: cargo xtask perf [--runs N] [--glyphs N] [--subject synthetic|inter]... [--save FILE] [--baseline FILE] [--threshold PCT] [--json]";
/// Most glyphs `--glyphs` accepts: the suite builds the family in memory four times over.
const MAX_GLYPHS: usize = 70_000;
/// A baseline comparison ignores differences below this many milliseconds.
const NOISE_MS: f64 = 0.5;

#[derive(Clone, Debug)]
pub struct Options {
    pub runs: usize,
    pub glyphs: usize,
    pub subjects: Vec<String>,
    pub save: Option<PathBuf>,
    pub baseline: Option<PathBuf>,
    pub threshold: f64,
    pub json: bool,
}

impl Default for Options {
    fn default() -> Self {
        Options { runs: 5, glyphs: 3000, subjects: Vec::new(), save: None, baseline: None, threshold: 20.0, json: false }
    }
}

#[derive(Clone, Debug)]
pub struct Measure {
    pub id: &'static str,
    pub subject: String,
    /// Milliseconds per run, in run order. Empty when `error` is set.
    pub samples: Vec<f64>,
    pub error: Option<String>,
}

impl Measure {
    pub fn median(&self) -> Option<f64> {
        let mut v = self.samples.clone();
        v.sort_by(f64::total_cmp);
        v.get(v.len() / 2).copied()
    }
    fn min(&self) -> Option<f64> {
        self.samples.iter().copied().min_by(f64::total_cmp)
    }
}

pub fn run(root: &Path, args: &[&str]) -> Result<(), String> {
    let opts = parse(args)?;
    let measures = suite(root, &opts);
    let budgets = budgets()?;
    let release = !cfg!(debug_assertions);
    let baseline = match &opts.baseline {
        Some(p) => Some(read_json(p)?),
        None => None,
    };

    let mut failed = 0usize;
    let mut rows = Vec::new();
    for m in &measures {
        let budget = budgets.iter().find(|b| b.0 == m.id && b.1 == m.subject).map(|b| b.2);
        let med = m.median();
        let mut status = match (&m.error, med, budget) {
            (Some(_), _, _) => "ERROR",
            (None, Some(t), Some(b)) if release => {
                if t <= b {
                    "ok"
                } else {
                    "OVER"
                }
            }
            (None, _, _) if !release => "unjudged",
            (None, _, None) => "no budget",
            _ => "ok",
        }
        .to_string();
        let mut vs_base = None;
        if let (Some(base), Some(t)) = (&baseline, med)
            && let Some(b) = baseline_median(base, m.id, &m.subject)
        {
            let pct = (t - b) / b * 100.0;
            vs_base = Some(pct);
            if release && t - b > NOISE_MS && pct > opts.threshold && status == "ok" {
                status = "REGRESSED".into();
            }
        }
        if matches!(status.as_str(), "ERROR" | "OVER" | "REGRESSED") {
            failed += 1;
        }
        rows.push((m, budget, status, vs_base));
    }

    let report = json!({
        "date": today(),
        "machine": machine(),
        "build": if release { "release" } else { "debug" },
        "glyphs": opts.glyphs,
        "runs": opts.runs,
        "results": rows.iter().map(|(m, budget, status, vs)| json!({
            "id": m.id, "subject": m.subject, "median_ms": m.median(), "min_ms": m.min(), "samples": m.samples,
            "budget_ms": budget, "status": status, "vs_baseline_pct": vs, "error": m.error,
        })).collect::<Vec<_>>(),
    });
    if let Some(path) = &opts.save {
        let text = serde_json::to_string_pretty(&report).map_err(|e| e.to_string())?;
        std::fs::write(path, text + "\n").map_err(|e| format!("{}: {e}", path.display()))?;
    }
    if opts.json {
        println!("{}", serde_json::to_string_pretty(&report).map_err(|e| e.to_string())?);
    } else {
        println!(
            "{} on {} ({} build, {} glyphs, {} runs)",
            report["date"].as_str().unwrap_or(""),
            report["machine"],
            report["build"].as_str().unwrap_or(""),
            opts.glyphs,
            opts.runs
        );
        for (m, budget, status, vs) in &rows {
            let t = m.median().map_or("-".to_string(), |t| format!("{t:.2}"));
            let b = budget.map_or("-".to_string(), |b| format!("{b}"));
            let v = vs.map_or(String::new(), |p| format!("  {p:+.0}% vs baseline"));
            println!("{:<18} {:<10} {:>10} ms  budget {:>6}  {status}{v}", m.id, m.subject, t, b);
            if let Some(e) = &m.error {
                println!("    {e}");
            }
        }
        if !release {
            println!("debug build: nothing judged; run `cargo run --release -p xtask -- perf` for numbers that count");
        }
    }
    if failed > 0 { Err(format!("{failed} case(s) over budget, regressed or failed")) } else { Ok(()) }
}

fn parse(args: &[&str]) -> Result<Options, String> {
    let mut o = Options::default();
    let mut it = args.iter();
    while let Some(a) = it.next() {
        let mut val = |what: &str| it.next().map(|s| s.to_string()).ok_or(format!("{a} needs {what}\n{USAGE}"));
        match *a {
            "--runs" => o.runs = val("a number")?.parse().map_err(|_| "--runs needs a whole number".to_string())?,
            "--glyphs" => o.glyphs = val("a number")?.parse().map_err(|_| "--glyphs needs a whole number".to_string())?,
            "--subject" => {
                let s = val("synthetic or inter")?;
                if s != "synthetic" && s != "inter" {
                    return Err(format!("--subject is synthetic or inter, not `{s}`"));
                }
                o.subjects.push(s);
            }
            "--save" => o.save = Some(val("a file")?.into()),
            "--baseline" => o.baseline = Some(val("a file")?.into()),
            "--threshold" => o.threshold = val("a percentage")?.parse().map_err(|_| "--threshold needs a number".to_string())?,
            "--json" => o.json = true,
            other => return Err(format!("unknown argument `{other}`\n{USAGE}")),
        }
    }
    o.runs = o.runs.clamp(1, 100);
    o.glyphs = o.glyphs.clamp(2, MAX_GLYPHS);
    if o.subjects.is_empty() {
        o.subjects = vec!["synthetic".into(), "inter".into()];
    }
    Ok(o)
}

/// (id, subject, milliseconds) of every budget.
fn budgets() -> Result<Vec<(String, String, f64)>, String> {
    let v: toml::Value = toml::from_str(BUDGETS).map_err(|e| format!("xtask/perf-budgets.toml: {e}"))?;
    let list = v.get("budget").and_then(|b| b.as_array()).ok_or("xtask/perf-budgets.toml: no [[budget]] rows")?;
    list.iter()
        .map(|b| {
            let id = b.get("id").and_then(|x| x.as_str()).ok_or("a budget has no id")?;
            let subject = b.get("subject").and_then(|x| x.as_str()).ok_or("a budget has no subject")?;
            let ms = b.get("ms").and_then(|x| x.as_float().or_else(|| x.as_integer().map(|i| i as f64))).ok_or("a budget has no ms")?;
            Ok((id.to_string(), subject.to_string(), ms))
        })
        .collect()
}

fn read_json(path: &Path) -> Result<Value, String> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    serde_json::from_str(&text).map_err(|e| format!("{}: {e}", path.display()))
}

fn baseline_median(base: &Value, id: &str, subject: &str) -> Option<f64> {
    base.get("results")?.as_array()?.iter().find(|r| r["id"] == id && r["subject"] == subject)?.get("median_ms")?.as_f64().filter(|b| *b > 0.0)
}

/// Runs the suite. A case that fails is recorded with its message; the rest still run.
pub fn suite(root: &Path, opts: &Options) -> Vec<Measure> {
    let mut out = Vec::new();
    let dir = std::env::temp_dir().join(format!("glyphcraft-perf-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    for subject in &opts.subjects {
        let work = dir.join(subject);
        let source = match subject.as_str() {
            "synthetic" => write_synthetic(&work, opts.glyphs).map(|p| (p, family::EDITED.to_string())),
            _ => inter_source(root).map(|p| (p, "A".to_string())),
        };
        match source {
            Ok((path, glyph)) => subject_cases(&mut out, subject, &work, &path, &glyph, opts),
            Err(e) => out.push(Measure { id: "setup", subject: subject.clone(), samples: Vec::new(), error: Some(e) }),
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
    out
}

fn write_synthetic(work: &Path, glyphs: usize) -> Result<PathBuf, String> {
    std::fs::create_dir_all(work).map_err(|e| e.to_string())?;
    let font = family::build(glyphs);
    let text = glyphcraft_io_glyphs::write(&font).map_err(|e| format!("write the family: {e}"))?;
    let path = work.join("family.glyphs");
    std::fs::write(&path, text).map_err(|e| format!("{}: {e}", path.display()))?;
    Ok(path)
}

fn inter_source(root: &Path) -> Result<PathBuf, String> {
    let p = root.join("corpus/inter/src/Inter-Roman.glyphspackage");
    if p.exists() { Ok(p) } else { Err("corpus/inter is not fetched (cargo xtask corpus --fetch); skipped".into()) }
}

/// Times `f` `runs` times after one untimed warm-up run.
fn time_runs(runs: usize, mut f: impl FnMut() -> Result<(), String>) -> Result<Vec<f64>, String> {
    guarded(&mut f)?;
    let mut samples = Vec::new();
    for _ in 0..runs {
        let t = Instant::now();
        guarded(&mut f)?;
        samples.push(t.elapsed().as_secs_f64() * 1000.0);
    }
    Ok(samples)
}

fn guarded(f: &mut dyn FnMut() -> Result<(), String>) -> Result<(), String> {
    catch_unwind(AssertUnwindSafe(f)).unwrap_or_else(|_| Err("panicked".into()))
}

fn push(out: &mut Vec<Measure>, id: &'static str, subject: &str, r: Result<Vec<f64>, String>) {
    match r {
        Ok(samples) => out.push(Measure { id, subject: subject.into(), samples, error: None }),
        Err(error) => out.push(Measure { id, subject: subject.into(), samples: Vec::new(), error: Some(error) }),
    }
}

fn exec(s: &mut Session, id: &str, params: Value) -> Result<Value, String> {
    s.execute(id, &params).map_err(|e| format!("{id}: {e}"))
}

fn open(path: &Path) -> Result<Session, String> {
    let mut s = Session::new();
    exec(&mut s, "file.open", json!({"path": path}))?;
    Ok(s)
}

/// The first file with this extension under `dir`.
fn find_ext(dir: &Path, ext: &str) -> Option<PathBuf> {
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        for e in std::fs::read_dir(&d).ok()?.flatten() {
            let p = e.path();
            if p.is_dir() {
                stack.push(p);
            } else if p.extension().is_some_and(|x| x == ext) {
                return Some(p);
            }
        }
    }
    None
}

fn compile(path: &Path, format: &str, dest: &Path, ext: &str) -> Result<PathBuf, String> {
    let _ = std::fs::remove_dir_all(dest);
    let mut s = open(path)?;
    exec(&mut s, "font.compile", json!({"formats": [format], "destination": dest}))?;
    find_ext(dest, ext).ok_or_else(|| format!("font.compile {format} wrote no .{ext} file"))
}

fn subject_cases(out: &mut Vec<Measure>, subject: &str, work: &Path, source: &Path, glyph: &str, opts: &Options) {
    let runs = opts.runs;
    push(out, "open", subject, time_runs(runs, || open(source).map(drop)));

    let mut s = match open(source) {
        Ok(s) => s,
        Err(e) => return out.push(Measure { id: "setup", subject: subject.into(), samples: Vec::new(), error: Some(e) }),
    };
    let width = |i: usize| json!({"glyphs": [glyph], "value": 500 + (i % 200) as i64});

    // Undo and redo: ten edits, then each step timed alone.
    let steps = 10usize;
    let edited: Result<(), String> = (0..steps).try_for_each(|i| exec(&mut s, "spacing.setWidth", width(i)).map(drop));
    let timed = |s: &mut Session, id: &str| -> Result<Vec<f64>, String> {
        (0..steps)
            .map(|_| {
                let t = Instant::now();
                exec(s, id, json!({}))?;
                Ok(t.elapsed().as_secs_f64() * 1000.0)
            })
            .collect()
    };
    push(out, "undo", subject, edited.clone().and_then(|_| timed(&mut s, "edit.undo")));
    push(out, "redo", subject, edited.and_then(|_| timed(&mut s, "edit.redo")));

    // The preview font of one master, rebuilt after an edit.
    let preview = (|| {
        let master = s.font().map_err(|e| e.to_string())?.masters.first().map(|m| m.id.to_string()).ok_or("the font has no master")?;
        let mut i = 100;
        time_runs(runs, || {
            i += 1;
            exec(&mut s, "spacing.setWidth", width(i))?;
            let font = s.font().map_err(|e| e.to_string())?;
            layout_font(font, &master, PreviewKind::GsubOnly).map(drop).map_err(|e| format!("layout_font: {e}"))
        })
    })();
    push(out, "preview", subject, preview);

    // The recovery copy of the whole document (the M14.24 snapshot).
    let recovery = time_runs(runs, || {
        let font = s.font().map_err(|e| e.to_string())?;
        glyphcraft_engine::recovery::encode(font).map(drop)
    });
    push(out, "recovery-copy", subject, recovery);

    // One edit with a long history: each command's rollback snapshot walks the history list.
    let long = (|| {
        for i in 0..1000 {
            exec(&mut s, "spacing.setWidth", width(i))?;
        }
        time_runs(runs, || exec(&mut s, "spacing.setWidth", width(7)).map(drop))
    })();
    push(out, "edit-long-history", subject, long);

    // Compiles, then the tools that read a compiled font.
    let ttf = compile_case(out, "compile-static", subject, source, "ttf", &work.join("static"), "ttf", runs);
    if let Some(vf) = compile_case(out, "compile-variable", subject, source, "variable", &work.join("variable"), "ttf", runs) {
        let inst = work.join("instance.ttf");
        let r = time_runs(runs, || {
            let mut s = Session::new();
            exec(&mut s, "font.instantiate", json!({"input": vf, "static": true, "output": inst, "noClobber": false})).map(drop)
        });
        push(out, "instance", subject, r);
    }
    let Some(ttf) = ttf else { return };
    let mut s = Session::new();
    push(out, "tables-show", subject, time_runs(runs, || exec(&mut s, "tables.show", json!({"font": ttf})).map(drop)));
    push(out, "ttx-dump", subject, time_runs(runs, || exec(&mut s, "font.dumpTables", json!({"font": ttf})).map(drop)));
    let sub = work.join("subset.ttf");
    let basic_latin: Vec<u32> = (0x20..=0x7E).collect();
    push(
        out,
        "subset",
        subject,
        time_runs(runs, || {
            exec(&mut s, "font.subset", json!({"font": ttf, "output": sub, "keep": {"unicodes": basic_latin}, "noClobber": false})).map(drop)
        }),
    );
    push(out, "audit-universal", subject, time_runs(runs, || exec(&mut s, "audit.run", json!({"target": ttf, "profile": "universal"})).map(drop)));
}

/// Times a compile (fewer runs than the quick cases: each is a full build) and returns the file it wrote.
#[allow(clippy::too_many_arguments)]
fn compile_case(
    out: &mut Vec<Measure>,
    id: &'static str,
    subject: &str,
    source: &Path,
    format: &str,
    dest: &Path,
    ext: &str,
    runs: usize,
) -> Option<PathBuf> {
    let r = time_runs(runs.min(3), || compile(source, format, dest, ext).map(drop));
    let ok = r.is_ok();
    push(out, id, subject, r);
    if ok { find_ext(dest, ext) } else { None }
}

fn machine() -> Value {
    let cpu = std::fs::read_to_string("/proc/cpuinfo")
        .ok()
        .and_then(|t| t.lines().find(|l| l.starts_with("model name")).and_then(|l| l.split(':').nth(1)).map(|s| s.trim().to_string()))
        .unwrap_or_else(|| "unknown".into());
    let threads = std::thread::available_parallelism().map_or(0, |n| n.get());
    json!({"cpu": cpu, "threads": threads, "os": std::env::consts::OS, "arch": std::env::consts::ARCH})
}

/// Today's date (UTC) as `YYYY-MM-DD`.
fn today() -> String {
    let secs = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
    let z = (secs / 86_400) as i64 + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!("{y:04}-{m:02}-{d:02}")
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The whole suite on a tiny family: every budgeted case runs and gives a number. No time is
    /// checked; the release numbers come from `cargo run --release -p xtask -- perf`.
    #[test]
    fn the_suite_runs_every_case_on_a_tiny_family() {
        let opts = Options { runs: 1, glyphs: 120, subjects: vec!["synthetic".into()], ..Options::default() };
        let measures = suite(&crate::root(), &opts);
        let failed: Vec<String> = measures.iter().filter_map(|m| m.error.as_ref().map(|e| format!("{}: {e}", m.id))).collect();
        assert!(failed.is_empty(), "cases failed: {failed:?}");
        for (id, subject, _) in budgets().unwrap().iter().filter(|b| b.1 == "synthetic") {
            let m = measures.iter().find(|m| m.id == id && m.subject == *subject);
            let t = m.and_then(Measure::median);
            assert!(t.is_some_and(|t| t.is_finite() && t >= 0.0), "no time for {id}");
        }
    }

    #[test]
    fn budgets_parse_and_the_date_is_a_date() {
        assert!(budgets().unwrap().len() >= 10);
        let d = today();
        assert_eq!(d.len(), 10);
        assert!(d.starts_with("20"));
    }

    #[test]
    fn a_baseline_median_is_found_by_id_and_subject() {
        let base = json!({"results": [{"id": "open", "subject": "synthetic", "median_ms": 12.5}]});
        assert_eq!(baseline_median(&base, "open", "synthetic"), Some(12.5));
        assert_eq!(baseline_median(&base, "open", "inter"), None);
    }
}
