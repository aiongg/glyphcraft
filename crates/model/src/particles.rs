//! The building blocks of style names: names for places on each axis (`Condensed` at 75, `Bold` at 700), from which the
//! names of the styles are composed. They are the font's own data ([`fc_keys::NAME_PARTICLES`]):
//! `{tag: [{"name", "place": design coordinate, "elidable"?: 0|1, "names"?: {language: text}}]}`.
//!
//! What a file holds is untrusted: an entry without a name of 1 to [`MAX_NAME_BYTES`] bytes or a usable place is left out,
//! and so is one at the place of an earlier one and a name in no language the fonts know. At most [`MAX_PARTICLES`] entries
//! of an axis and [`MAX_LANGUAGES`] names of one are read.

use std::sync::Arc;

use glyphcraft_plist::{Array, Dict, Num, Number, Str, Value};

use crate::axes::number_value;
use crate::info::param_flag;
use crate::{DEFAULT_LANGUAGE, Font, MAX_COORDINATE, fc_keys, language_id};

/// Most building blocks of one axis.
pub const MAX_PARTICLES: usize = 100;
/// Most names in other languages of one building block.
pub const MAX_LANGUAGES: usize = 64;
/// Longest name of a building block, in each language.
pub const MAX_NAME_BYTES: usize = 1_000;
/// Two coordinates this close are one place.
pub const SAME_PLACE: f64 = 1e-3;
/// The name of a style of which every building block falls away.
pub const PLAIN: &str = "Regular";

/// One building block: the name of a place on an axis.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Particle {
    pub name: String,
    /// The design coordinate.
    pub place: f64,
    /// Whether it falls away beside another one; `None`: only one called [`PLAIN`] does.
    pub elidable: Option<bool>,
    /// Its name in other languages, by language tag.
    pub names: Vec<(String, String)>,
}

impl Particle {
    pub fn falls_away(&self) -> bool {
        self.elidable.unwrap_or(self.name == PLAIN)
    }

    /// The name in `language`: the default one where it has none.
    fn name_in(&self, language: &str) -> &str {
        self.names.iter().find(|(l, _)| l == language).map_or(&self.name, |(_, name)| name)
    }

    fn read(v: &Value) -> Option<Self> {
        let d = v.as_dict()?;
        let name = usable_name(d.get("name")?.as_str()?)?.to_string();
        let place = d.get("place").and_then(Value::as_num).map(Num::as_f64).filter(|v| v.is_finite() && v.abs() <= MAX_COORDINATE)?;
        let names = d.get("names").and_then(Value::as_dict).into_iter().flat_map(|names| names.entries.iter().take(MAX_LANGUAGES));
        Some(Self {
            name,
            place,
            elidable: d.get("elidable").and_then(param_flag),
            names: names
                .filter(|(language, _)| is_language(language.as_str()))
                .filter_map(|(language, name)| Some((language.as_str().to_string(), usable_name(name.as_str()?)?.to_string())))
                .collect(),
        })
    }

    /// `None` for a place that is no number.
    fn written(&self) -> Option<Value> {
        let text = |text: &str| Value::String(Str::new(text));
        let mut out = Dict::new();
        out.insert("name", text(&self.name));
        out.insert("place", number_value(self.place)?);
        if let Some(on) = self.elidable {
            out.insert("elidable", Value::Number(Number::int(i64::from(on))));
        }
        if !self.names.is_empty() {
            let mut names = Dict::new();
            self.names.iter().for_each(|(language, name)| names.insert(language.as_str(), text(name)));
            out.insert("names", Value::Dict(names));
        }
        Some(Value::Dict(out))
    }
}

/// `name` without the spaces around it; `None` for one that is empty or longer than [`MAX_NAME_BYTES`].
pub fn usable_name(name: &str) -> Option<&str> {
    Some(name.trim()).filter(|name| (1..=MAX_NAME_BYTES).contains(&name.len()))
}

/// Whether `tag` is a language a building block can have a name in besides its default one, such as `DEU`.
pub fn is_language(tag: &str) -> bool {
    tag != DEFAULT_LANGUAGE && language_id(tag).is_some()
}

/// `list` without those at the place of an earlier one.
fn one_at_each_place(list: Vec<Particle>) -> Vec<Particle> {
    let mut out: Vec<Particle> = Vec::with_capacity(list.len());
    for particle in list {
        if !out.iter().any(|other| (other.place - particle.place).abs() <= SAME_PLACE) {
            out.push(particle);
        }
    }
    out
}

/// The building blocks of a font by axis tag; no axis has an empty list, and no two of an axis are at one place.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct NameParticles(pub Vec<(String, Vec<Particle>)>);

impl NameParticles {
    pub fn of(font: &Font) -> Self {
        let stored = font.info.user_data.get(fc_keys::NAME_PARTICLES).and_then(Value::as_dict);
        let axes = stored.into_iter().flat_map(|axes| axes.entries.iter()).filter_map(|(tag, list)| {
            let list = one_at_each_place(list.as_array()?.items.iter().take(MAX_PARTICLES).filter_map(Particle::read).collect());
            (!list.is_empty()).then(|| (tag.as_str().to_string(), list))
        });
        Self(axes.collect())
    }

    /// Those of the axis `tag`, in their order.
    pub fn on(&self, tag: &str) -> &[Particle] {
        self.0.iter().find(|(t, _)| t == tag).map_or(&[], |(_, list)| list)
    }

    /// Gives the axis `tag` the building blocks `list`, sorted by place, of those at one place the first; an empty one
    /// takes them all away.
    pub fn set(&mut self, tag: &str, list: Vec<Particle>) {
        let mut list = one_at_each_place(list);
        list.sort_by(|a, b| a.place.total_cmp(&b.place));
        let at = self.0.iter().position(|(t, _)| t == tag);
        match (at.and_then(|at| self.0.get_mut(at)), list.is_empty()) {
            (Some((_, old)), false) => *old = list,
            (None, false) => self.0.push((tag.to_string(), list)),
            (_, true) => self.0.retain(|(t, _)| t != tag),
        }
    }

    /// Writes them to `font`, whose key goes when there are none.
    pub fn store(&self, font: &mut Font) {
        let data = &mut Arc::make_mut(&mut font.info).user_data.0;
        if self.0.is_empty() {
            data.retain(|key, _| key != fc_keys::NAME_PARTICLES);
            return;
        }
        let mut axes = Dict::new();
        for (tag, list) in &self.0 {
            let items = list.iter().filter_map(Particle::written).collect();
            axes.insert(tag.as_str(), Value::Array(Array { items, ..Array::default() }));
        }
        data.insert(fc_keys::NAME_PARTICLES, Value::Dict(axes));
    }
}

/// Moves the building blocks of the axis `tag` of `font` to `place` of where they were. One that stays gives way to one that
/// comes to its place, as that one goes with a style.
pub fn move_places<E>(font: &mut Font, tag: &str, mut place: impl FnMut(f64) -> Result<f64, E>) -> Result<(), E> {
    let mut all = NameParticles::of(font);
    let (mut moved, mut stayed) = (Vec::new(), Vec::new());
    for mut particle in all.on(tag).to_vec() {
        let to = place(particle.place)?;
        let list = if to == particle.place { &mut stayed } else { &mut moved };
        particle.place = to;
        list.push(particle);
    }
    if moved.is_empty() {
        return Ok(());
    }
    moved.append(&mut stayed);
    all.set(tag, moved);
    all.store(font);
    Ok(())
}

/// The building blocks of the axis `tag` of `font` go to the tag `to`, or away with the axis.
pub fn retag(font: &mut Font, tag: &str, to: Option<&str>) {
    let mut all = NameParticles::of(font);
    let list = all.on(tag).to_vec();
    if list.is_empty() {
        return;
    }
    all.set(tag, Vec::new());
    if let Some(to) = to {
        all.set(to, list);
    }
    all.store(font);
}

/// The name of the style with these building blocks, one for each axis in the order of the axes, and its names in the
/// other languages any of them has. One that falls away is left out beside another; where all do, the name is [`PLAIN`].
pub fn compose(particles: &[&Particle]) -> (String, Vec<(String, String)>) {
    let stay: Vec<&&Particle> = particles.iter().filter(|p| !p.falls_away()).collect();
    if stay.is_empty() {
        let plain = particles.iter().find(|p| p.name == PLAIN);
        return (PLAIN.to_string(), plain.map(|p| p.names.clone()).unwrap_or_default());
    }
    let joined = |name: &dyn Fn(&Particle) -> String| stay.iter().map(|p| name(p)).filter(|n| !n.is_empty()).collect::<Vec<_>>().join(" ");
    let mut languages: Vec<&str> = Vec::new();
    for (language, _) in stay.iter().flat_map(|p| &p.names) {
        if !languages.contains(&language.as_str()) {
            languages.push(language);
        }
    }
    let names = languages.into_iter().map(|language| (language.to_string(), joined(&|p| p.name_in(language).to_string()))).collect();
    (joined(&|p| p.name.clone()), names)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn particle(name: &str, place: f64) -> Particle {
        Particle { name: name.into(), place, ..Particle::default() }
    }

    /// `Regular` falls away beside another word and stands alone where nothing else is left; a language that only one
    /// of the words has takes the others in the default language.
    #[test]
    fn a_name_is_made_of_the_words_that_stay() {
        let regular = particle("Regular", 400.0);
        let normal = Particle { elidable: Some(true), ..particle("Normal", 100.0) };
        let bold = Particle { names: vec![("DEU".into(), "Fett".into())], ..particle("Bold", 700.0) };
        let narrow = particle("Condensed", 75.0);
        assert_eq!(compose(&[&normal, &regular]).0, "Regular");
        assert_eq!(compose(&[&narrow, &regular]).0, "Condensed");
        assert_eq!(compose(&[&narrow, &bold]), ("Condensed Bold".into(), vec![("DEU".into(), "Condensed Fett".into())]));
    }

    /// What is stored reads back; moving an axis moves the places, and a renamed axis keeps its words.
    #[test]
    fn stored_building_blocks_follow_their_axis() {
        let mut font = Font::new("Test");
        let mut all = NameParticles::default();
        let bold = Particle { names: vec![("DEU".into(), "Fett".into())], elidable: Some(false), ..particle("Bold", 700.5) };
        all.set("wght", vec![bold.clone(), particle("Light", 300.0)]);
        all.store(&mut font);
        assert_eq!(NameParticles::of(&font).on("wght"), [particle("Light", 300.0), bold]);
        move_places::<()>(&mut font, "wght", |v| Ok(v * 2.0)).unwrap();
        retag(&mut font, "wght", Some("XWGT"));
        let now = NameParticles::of(&font);
        assert_eq!((now.on("wght").len(), now.on("XWGT").iter().map(|p| p.place).collect::<Vec<_>>()), (0, vec![600.0, 1401.0]));
        retag(&mut font, "XWGT", None);
        assert!(font.info.user_data.is_empty());
    }

    /// Two building blocks never share a place: the one that moves there stays, and of two in a file the first.
    #[test]
    fn a_place_has_one_building_block() {
        let mut font = Font::new("Test");
        let list = vec![particle("Light", 300.0), particle("Regular", 400.0), particle("Bold", 700.0)];
        NameParticles(vec![("wght".into(), [list, vec![particle("Heavy", 700.0)]].concat())]).store(&mut font);
        let names = |font: &Font| NameParticles::of(font).on("wght").iter().map(|p| (p.name.clone(), p.place)).collect::<Vec<_>>();
        assert_eq!(names(&font), [("Light".to_string(), 300.0), ("Regular".to_string(), 400.0), ("Bold".to_string(), 700.0)]);
        move_places::<()>(&mut font, "wght", |v| Ok(if v == 300.0 { 400.0 } else { v })).unwrap();
        assert_eq!(names(&font), [("Light".to_string(), 400.0), ("Bold".to_string(), 700.0)]);
    }

    /// Names a file must not bring in: empty and endless ones, and a language that would stand for the default name.
    #[test]
    fn unusable_names_of_a_file_are_left_out() {
        let mut font = Font::new("Test");
        let names = [("dflt", "Other"), ("no language", "Other"), ("FRA", " "), ("DEU", "Fett")].map(|(l, n)| (l.to_string(), n.to_string()));
        let bold = Particle { names: names.to_vec(), ..particle("Bold", 700.0) };
        let list = vec![particle(" ", 100.0), particle(&"x".repeat(MAX_NAME_BYTES + 1), 200.0), bold];
        NameParticles(vec![("wght".into(), list)]).store(&mut font);
        let kept = Particle { names: vec![("DEU".into(), "Fett".into())], ..particle("Bold", 700.0) };
        assert_eq!(NameParticles::of(&font).on("wght"), [kept]);
    }
}
