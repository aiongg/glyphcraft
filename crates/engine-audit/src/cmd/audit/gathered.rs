//! What a run gathers from its checks, until its results are listed.
//!
//! A large font can have millions of findings, of which a run lists at most [`MAX_REPORTED`], and of a capped check with
//! more than `maxResults` results only their number (`audit.resultCap`). So a run with the cap goes through what it holds
//! each time that has grown past a limit: it counts what can no longer be listed and lets go of it. The results are
//! those of a run that holds everything to the end.

use super::*;

/// Findings a run holds before it goes through them for the first time.
const MAX_HELD: usize = 200_000;

/// Findings held before a run goes through them, and results it lists.
#[derive(Clone, Copy)]
pub struct Limits {
    held: usize,
    reported: usize,
}

/// Findings before the result cap, ignore list and sorting, with the index of their font.
pub struct Raw {
    held: Vec<(usize, Finding)>,
    /// Where the findings of each font sort.
    pub(super) places: HashMap<usize, Places>,
    /// The ignore list of the target's source.
    ignored: Vec<prof::IgnoreEntry>,
    /// `None`: every finding is held and listed.
    limits: Option<Limits>,
    /// How many findings to hold until the next look through them.
    next: usize,
    /// The capped checks with too many results, by font, with the number found so far.
    over: BTreeMap<(usize, &'static str), usize>,
    /// Results let go because enough others stand before them.
    lost: usize,
}

impl Raw {
    /// With `cap`, the result cap and the limit of results hold.
    pub(super) fn new(ignored: &[prof::IgnoreEntry], cap: bool) -> Raw {
        Raw::with(ignored, cap.then_some(Limits { held: MAX_HELD, reported: MAX_REPORTED }))
    }

    fn with(ignored: &[prof::IgnoreEntry], limits: Option<Limits>) -> Raw {
        Raw {
            held: Vec::new(),
            places: HashMap::new(),
            ignored: ignored.to_vec(),
            next: limits.map_or(usize::MAX, |l| l.held),
            limits,
            over: BTreeMap::new(),
            lost: 0,
        }
    }

    /// Takes the findings of the font at `font`.
    pub(super) fn take(&mut self, font: usize, findings: &mut Vec<Finding>, run: &Run) {
        self.held.extend(findings.drain(..).map(|f| (font, f)));
        self.sift(run);
    }

    /// [`Raw::take`] for the font at `fi` whose glyphs are at hand.
    pub(super) fn take_on(&mut self, font: &Font, fi: usize, findings: &mut Vec<Finding>, run: &Run) {
        let places = self.places.entry(fi).or_default();
        findings.iter().for_each(|f| places.note(font, &f.location.glyph));
        self.take(fi, findings, run);
    }

    /// Takes what `add` puts in the list, findings with the index of their font.
    pub(super) fn take_from(&mut self, run: &Run, add: impl FnOnce(&mut Vec<(usize, Finding)>)) {
        add(&mut self.held);
        self.sift(run);
    }

    /// Lets go of what can no longer be listed, once enough is held.
    fn sift(&mut self, run: &Run) {
        let Some(limits) = self.limits.filter(|_| self.held.len() >= self.next) else { return };
        let mut hits = settle(std::mem::take(&mut self.held), run, &self.places, &self.ignored);
        count_over(&mut hits, &mut self.over, run.max_results);
        hits.sort_by(in_order);
        // A result of a capped check may still give way to a count, so it takes no other's room and stays.
        let mut capped = Capped::default();
        let mut room = limits.reported;
        let before = hits.len();
        hits.retain(|h| {
            let stays = room > 0 || (!h.ignored && capped.is(h.finding.check));
            if stays && (h.ignored || !capped.is(h.finding.check)) {
                room -= 1;
            }
            stays
        });
        self.lost = self.lost.saturating_add(before - hits.len());
        self.held = hits.into_iter().map(|h| (h.font, h.finding)).collect();
        // Twice what stayed: a run whose results all stay does not go through them again after every layer.
        self.next = limits.held.max(self.held.len().saturating_mul(2));
    }

    /// Lists the results in `ex`: by severity, group, check id, font, glyph order and layer order. The summary of a check
    /// over the cap stands for results the filters kept, so no filter drops it.
    pub(super) fn finish(&mut self, run: &Run, ex: &mut Examined) {
        let held = std::mem::take(&mut self.held);
        self.list(held, run, ex);
    }

    /// As [`Raw::finish`], and keeps the findings, for a run that may go on.
    pub(super) fn finish_so_far(&self, run: &Run, ex: &mut Examined) {
        self.list(self.held.clone(), run, ex);
    }

    fn list(&self, held: Vec<(usize, Finding)>, run: &Run, ex: &mut Examined) {
        let mut hits = settle(held, run, &self.places, &self.ignored);
        if let Some(limits) = self.limits {
            let mut over = self.over.clone();
            count_over(&mut hits, &mut over, run.max_results);
            hits.extend(over.into_iter().map(|((font, check), n)| hit_of(audit::too_many(check, n, run.max_results), font, self.places.get(&font))));
            hits.sort_by(in_order);
            let dropped = hits.len().saturating_sub(limits.reported).saturating_add(self.lost);
            ex.tally.truncated = ex.tally.truncated.saturating_add(dropped);
            hits.truncate(limits.reported);
        } else {
            hits.sort_by(in_order);
        }
        ex.hits = hits;
    }
}

/// Which checks are capped, each looked up once.
#[derive(Default)]
struct Capped(HashMap<&'static str, bool>);

impl Capped {
    fn is(&mut self, check: &'static str) -> bool {
        *self.0.entry(check).or_insert_with(|| audit::find(check).is_some_and(|c| c.capped))
    }
}

/// Applies the profile's severity overrides, `minSeverity`, the master filter and the list of `ignored` results. What
/// went through it once comes out the same the next time.
fn settle(held: Vec<(usize, Finding)>, run: &Run, places: &HashMap<usize, Places>, ignored: &[prof::IgnoreEntry]) -> Vec<Hit> {
    let ignore = (!ignored.is_empty()).then(|| prof::IgnoreIndex::new(ignored));
    let mut hits = Vec::with_capacity(held.len());
    for (font, mut f) in held {
        if let Some(severity) = run.resolved.module_severity(f.check) {
            f.severity = severity;
        } else if run.resolved.overrides.iter().any(|o| o.check == f.check)
            && let Some(spec) = audit::find(f.check)
        {
            f.severity = run.resolved.severity(spec, f.code);
        }
        if f.severity > run.min_severity {
            continue;
        }
        let mut hit = hit_of(f, font, places.get(&font));
        if run.masters.as_ref().is_some_and(|set| !on_masters(&hit, set)) {
            continue;
        }
        if let Some(entry) = ignore.as_ref().and_then(|ignore| ignored_by(ignore, &hit.finding, &hit.master)) {
            hit.ignored = true;
            hit.why = (entry.reason.is_some() || entry.date.is_some()).then(|| Box::new((entry.reason.clone(), entry.date.clone())));
        }
        hits.push(hit);
    }
    hits
}

/// Adds the results of each capped check with more than `max_results` of them in a font to its count in `over`, and drops
/// them. Results on the ignore list neither count nor go.
fn count_over(hits: &mut Vec<Hit>, over: &mut BTreeMap<(usize, &'static str), usize>, max_results: usize) {
    let mut capped = Capped::default();
    let mut counts: HashMap<(usize, &'static str), usize> = HashMap::new();
    for h in hits.iter().filter(|h| !h.ignored && capped.is(h.finding.check)) {
        *counts.entry((h.font, h.finding.check)).or_default() += 1;
    }
    for (key, n) in counts {
        if let Some(total) = over.get_mut(&key) {
            *total = total.saturating_add(n);
        } else if n > max_results {
            over.insert(key, n);
        }
    }
    hits.retain(|h| h.ignored || !over.contains_key(&(h.font, h.finding.check)));
}

/// The order results are listed in; of two at one place the one on the ignore list comes last.
fn in_order(a: &Hit, b: &Hit) -> std::cmp::Ordering {
    fn key(h: &Hit) -> (Severity, &str, &str, usize, usize, usize, bool) {
        (h.finding.severity, group_of(h.finding.check), h.finding.check, h.font, h.glyph, h.layer, h.ignored)
    }
    key(a).cmp(&key(b))
}

/// Does the hit belong to the masters in `set`? One that compares masters needs all of them there,
/// one on a master or on a layer of it that master; one that names no master belongs to any.
fn on_masters(hit: &Hit, set: &HashSet<String>) -> bool {
    let compared = &hit.finding.location.masters;
    if compared.is_empty() { hit.master.is_empty() || set.contains(&hit.master) } else { compared.iter().all(|m| set.contains(m)) }
}

/// The entry of the ignore list that hides `f`. An entry matches the check, the glyph (none for a result without
/// one), the master and the location keys it holds.
fn ignored_by<'a>(ignore: &prof::IgnoreIndex<'a>, f: &Finding, master: &str) -> Option<&'a prof::IgnoreEntry> {
    let Ok(Value::Object(loc)) = serde_json::to_value(&f.location) else { return None };
    let location = super::super::audit_profiles::result_location(&loc);
    let glyph = (!f.location.glyph.is_empty()).then_some(f.location.glyph.as_str());
    let master = (!master.is_empty()).then_some(master);
    ignore.entry(f.check, glyph, master, &location)
}

#[cfg(test)]
mod tests {
    use super::*;
    use glyphcraft_engine::Session;

    const CAPPED: &str = "check.outlines.collinearLines";
    const ALWAYS_LISTED: &str = "check.outlines.openPath";
    const GLYPHS: usize = 40;

    fn found(check: &'static str, glyph: usize, layer: usize) -> Finding {
        let spec = audit::find(check).unwrap();
        Finding {
            check,
            code: "made-up",
            severity: spec.severity,
            message: format!("{check} on {glyph} {layer}"),
            location: audit::Location { glyph: format!("g{glyph}"), layer: format!("m{layer}"), ..Default::default() },
            data: BTreeMap::new(),
            fix: None,
        }
    }

    /// The results of two fonts and how many are not listed. The first font has the capped check on every layer, the
    /// second on fewer than `maxResults`.
    fn listed(run: &Run, limits: Limits) -> (Vec<(usize, Finding, bool)>, usize) {
        let entry = |check: &str| prof::IgnoreEntry { check: check.into(), glyph: Some("g3".into()), ..Default::default() };
        let mut raw = Raw::with(&[entry(CAPPED), entry(ALWAYS_LISTED)], Some(limits));
        for font in 0..2 {
            let place = raw.places.entry(font).or_default();
            for g in 0..GLYPHS {
                place.glyphs.insert(format!("g{g}"), g);
                for l in 0..2 {
                    place.layers.insert((format!("g{g}"), format!("m{l}")), (l, format!("m{l}")));
                }
            }
        }
        for font in 0..2 {
            for i in 0..GLYPHS {
                // Not in the order they are listed in.
                let g = i * 7 % GLYPHS;
                let mut findings = Vec::new();
                for l in 0..2 {
                    if font == 0 || g < 4 {
                        findings.push(found(CAPPED, g, l));
                    }
                    findings.push(found(ALWAYS_LISTED, g, l));
                    findings.push(found(ALWAYS_LISTED, g, l));
                }
                raw.take(font, &mut findings, run);
            }
        }
        let mut ex = Examined::default();
        raw.finish_so_far(run, &mut ex);
        let so_far = ex.hits.len();
        ex.tally.truncated = 0;
        raw.finish(run, &mut ex);
        assert_eq!(so_far, ex.hits.len());
        (ex.hits.into_iter().map(|h| (h.font, h.finding, h.ignored)).collect(), ex.tally.truncated)
    }

    #[test]
    fn findings_let_go_on_the_way_leave_the_results_of_a_run_that_held_them_all() {
        let s = Session::with_document();
        let font = s.doc().unwrap().font.clone();
        let v = json!({"profile": "outlines", "maxResults": 10});
        let mut run = read_run(&Params::new("audit.run", &v).unwrap(), &s, &font, &mut DocumentSettings::default()).unwrap();
        // One override puts the capped check first, where it would take the room of the others.
        run.resolved.overrides.push(prof::SeverityOverride { check: CAPPED.into(), code: None, severity: Severity::Fail });
        for reported in [1, 7, 30, 1000] {
            let whole = listed(&run, Limits { held: usize::MAX, reported });
            for held in [1, 8, 50] {
                assert!(listed(&run, Limits { held, reported }) == whole, "holding {held}, listing {reported}");
            }
        }
        let (hits, truncated) = listed(&run, Limits { held: 8, reported: 1000 });
        assert_eq!(truncated, 0);
        let of = |font: usize, check: &str, ignored: bool| hits.iter().filter(|h| h.0 == font && h.1.check == check && h.2 == ignored).count();
        assert_eq!((of(0, CAPPED, false), of(0, CAPPED, true)), (1, 2), "one count, and those on the ignore list");
        assert_eq!((of(1, CAPPED, false), of(1, CAPPED, true)), (6, 2));
        assert_eq!((of(0, ALWAYS_LISTED, false), of(0, ALWAYS_LISTED, true)), (156, 4), "never counted instead");
        let count = hits.iter().find(|h| h.1.code == audit::TOO_MANY_RESULTS).unwrap();
        assert_eq!(count.1.data.get("count"), Some(&78.0));
    }
}
