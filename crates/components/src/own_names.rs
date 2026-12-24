//! The names a font gives the places of its marks: a font may call the place above its capitals `UCtop`, and its marks
//! then attach by `_UCtop`.
//!
//! Row: `glyph.setAnchors`. Set Anchors goes by these names ([`crate::default_anchors::font_anchors`]):
//! - An anchor does the job of a default when marks of that kind attach by its name: marks above, below, above right,
//!   ogoneks, overlays. A name that marks of several kinds attach by counts for the kind most of them are, and for another
//!   kind only where no mark of it attaches by the default name. The default name itself always does its job.
//! - A layer that has an anchor for the job gets no other one. One without gets the name the glyph has on its other master
//!   layers, else the one its components give it, else the one most other letters of its case have (letters without a case:
//!   of its script; marks: marks of the same kind, those for capitals among themselves), else the default name.
//!
//! In a font whose marks attach by the default names only, all of this comes to the default names.

use std::cmp::Reverse;
use std::collections::{BTreeMap, HashMap, HashSet};

use glyphcraft_glyphdata::{Case, GlyphData};
use glyphcraft_model::{Font, Glyph, Layer};

use crate::compose::case_of;
use crate::default_anchors::{Role, role};

/// What a place is for: the kind of the marks that attach there.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
enum Job {
    Above,
    Below,
    AboveRight,
    Ogonek,
    Overlay,
}

impl Job {
    const ALL: [Job; 5] = [Job::Above, Job::Below, Job::AboveRight, Job::Ogonek, Job::Overlay];

    /// The job of the place a mark of `role` attaches to.
    fn of_mark(role: Role) -> Option<Job> {
        match role {
            Role::MarkAbove => Some(Job::Above),
            Role::MarkBelow => Some(Job::Below),
            Role::MarkAboveRight | Role::MarkHorn | Role::MarkCaronAlt => Some(Job::AboveRight),
            Role::MarkOgonek => Some(Job::Ogonek),
            Role::MarkOverlay => Some(Job::Overlay),
            Role::Segment | Role::Brush | Role::Ligature(_) | Role::Letter | Role::Other => None,
        }
    }

    /// The name of its anchor in the table of defaults.
    fn default_name(self) -> &'static str {
        match self {
            Job::Above => "top",
            Job::Below => "bottom",
            Job::AboveRight => "topright",
            Job::Ogonek => "ogonek",
            Job::Overlay => "center",
        }
    }

    fn of_default(name: &str) -> Option<Job> {
        Job::ALL.into_iter().find(|job| job.default_name() == name)
    }
}

/// The glyphs that are asked together.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
enum Group {
    Case(Case),
    /// Letters without a case.
    Script(String),
    /// Marks, and whether they are drawn for capitals.
    Marks(Job, bool),
}

impl Group {
    fn of(font: &Font, data: &GlyphData, glyph: &Glyph) -> Option<Group> {
        let role = role(font, data, &glyph.name);
        if role == Role::Letter {
            return Some(match case_of(font, data, &glyph.name) {
                Some(case) => Group::Case(case),
                None => Group::Script(data.lookup(&glyph.name, &glyph.unicodes).script.map(|s| s.value).unwrap_or_default()),
            });
        }
        let capitals = data.split_suffix(&glyph.name).1.is_some_and(|s| s.split('.').any(|part| part == "case"));
        Job::of_mark(role).map(|job| Group::Marks(job, capitals))
    }
}

/// The name of the place, and whether it is that of a mark that attaches there.
fn parts(name: &str) -> (&str, bool) {
    match name.strip_prefix('_') {
        Some(bare) => (bare, true),
        None => (name, false),
    }
}

/// A default anchor as a font names it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Named {
    pub name: String,
    /// The name in the table of defaults, which says where it goes.
    pub like: String,
}

/// A layer that gets default anchors.
#[derive(Clone, Copy)]
pub(crate) struct On<'a> {
    pub glyph: &'a Glyph,
    pub layer: &'a str,
    /// The names of the anchors it has.
    pub here: &'a [&'a str],
    /// Those of the anchors its components give it.
    pub given: &'a [&'a str],
}

/// The names of the places in one font. The one by [`Default`] knows the default names only.
#[derive(Clone, Debug, Default)]
pub struct OwnNames {
    /// The names marks of each kind attach by, where they are others than the default one.
    jobs: BTreeMap<Job, HashSet<String>>,
    /// The glyphs of each group that have an anchor of each name.
    used: HashMap<Group, BTreeMap<String, HashSet<String>>>,
}

fn master_layers(glyph: &Glyph) -> impl Iterator<Item = &Layer> {
    glyph.layers.iter().filter(|l| l.is_master_layer())
}

impl OwnNames {
    pub fn of(font: &Font, data: &GlyphData) -> OwnNames {
        // How many marks of each kind attach by each name.
        let mut marks: BTreeMap<&str, BTreeMap<Job, usize>> = BTreeMap::new();
        for glyph in font.glyphs.iter() {
            let names: HashSet<&str> =
                master_layers(glyph).flat_map(|l| &l.anchors).filter_map(|a| a.name.strip_prefix('_')).filter(|name| !name.is_empty()).collect();
            if names.is_empty() {
                continue;
            }
            let Some(job) = Job::of_mark(role(font, data, &glyph.name)) else { continue };
            for name in names {
                *marks.entry(name).or_default().entry(job).or_default() += 1;
            }
        }
        let default_in_use = |job: Job| marks.get(job.default_name()).is_some_and(|kinds| kinds.contains_key(&job));
        let mut jobs: BTreeMap<Job, HashSet<String>> = BTreeMap::new();
        for (name, kinds) in &marks {
            let most = kinds.iter().max_by_key(|(job, count)| (**count, Reverse(**job))).map(|(job, _)| *job);
            let main = Job::of_default(name).or(most);
            for job in kinds.keys().copied().filter(|job| *name != job.default_name()) {
                if main == Some(job) || !default_in_use(job) {
                    jobs.entry(job).or_default().insert((*name).to_string());
                }
            }
        }
        let mut own = OwnNames { jobs, used: HashMap::new() };
        if own.is_plain() {
            return own;
        }
        for glyph in font.glyphs.iter() {
            let names: HashSet<&str> = master_layers(glyph).flat_map(|l| &l.anchors).map(|a| a.name.as_str()).collect();
            let names: Vec<&str> = names.into_iter().filter(|name| own.any_job(parts(name).0)).collect();
            if names.is_empty() {
                continue;
            }
            let Some(group) = Group::of(font, data, glyph) else { continue };
            let used = own.used.entry(group).or_default();
            for name in names {
                used.entry(name.to_string()).or_default().insert(glyph.name.clone());
            }
        }
        own
    }

    /// The font uses the default names.
    pub(crate) fn is_plain(&self) -> bool {
        self.jobs.is_empty()
    }

    fn does(&self, name: &str, job: Job) -> bool {
        name == job.default_name() || self.jobs.get(&job).is_some_and(|names| names.contains(name))
    }

    fn any_job(&self, name: &str) -> bool {
        Job::ALL.into_iter().any(|job| self.does(name, job))
    }

    /// `defaults`, names of the table, as the layer `on` gets them: by the name of an anchor that does the same there, else
    /// by the one the font uses.
    pub(crate) fn named(&self, font: &Font, data: &GlyphData, on: On<'_>, defaults: Vec<String>) -> Vec<Named> {
        if self.is_plain() {
            return defaults.into_iter().map(|name| Named { like: name.clone(), name }).collect();
        }
        let On { glyph, layer, here, given } = on;
        let used = Group::of(font, data, glyph).and_then(|group| self.used.get(&group));
        // How many other glyphs of its group have an anchor `name`.
        let others = |name: &str| {
            let all = used.and_then(|used| used.get(name));
            all.map_or(0, |all| all.len().saturating_sub(usize::from(all.contains(&glyph.name))))
        };
        let elsewhere: Vec<&str> = master_layers(glyph).filter(|l| l.id != layer).flat_map(|l| &l.anchors).map(|a| a.name.as_str()).collect();
        let usual: Vec<&str> = used.into_iter().flat_map(BTreeMap::keys).map(String::as_str).filter(|name| others(name) > 0).collect();
        let mut out: Vec<Named> = Vec::with_capacity(defaults.len());
        for like in defaults {
            let (bare, attaches) = parts(&like);
            let name = Job::of_default(bare).and_then(|job| {
                let fits = |name: &str| {
                    let (bare, other) = parts(name);
                    other == attaches && self.does(bare, job)
                };
                let most = |names: &[&str]| {
                    let most = names.iter().copied().filter(|name| fits(name)).max_by_key(|name| (others(name), Reverse(*name)));
                    most.map(str::to_string)
                };
                most(here).or_else(|| most(&elsewhere)).or_else(|| most(given)).or_else(|| most(&usual))
            });
            let name = name.unwrap_or_else(|| like.clone());
            if !out.iter().any(|named| named.name == name) {
                out.push(Named { name, like });
            }
        }
        out
    }
}
