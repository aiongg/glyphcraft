//! A designspace source that names a `layer` of a UFO no source uses through its default layer.
//!
//! ufo2ft and fontmake take the glyphs of such a source from the layer, and the default source's font
//! information, kerning, groups and features from its UFO. So one source of the UFO is read as the
//! UFO's master with the named layer in the default layer's place, `glyphs`, and the default layer in
//! the named one's: everything that reads or writes a master's UFO then works on it as on any other.
//! The exchange is in memory alone. The master keeps what undoes it ([`OwnLayer`], under
//! [`OWN_LAYER`]), and the writer of a designspace puts each layer back where the files have it.
//!
//! Names are exchanged too, as `public.default` and `<layer>.background` have a meaning in the model:
//! the named layer is `public.default` there, and its background `public.background`.

use std::collections::HashSet;

use glyphcraft_model::{Family, Master, OWN_LAYER};
use glyphcraft_plist::{Array, Dict, Str, Value};

use crate::Files;
use crate::names::layer_dir_name;
use crate::ufo::{BACKGROUND, BACKGROUND_SUFFIX, DEFAULT_DIR, DEFAULT_LAYER, LAYERCONTENTS, named_layer, str_value};

/// The model's name for the UFO's default layer, where the file's cannot stay.
const FOREGROUND: &str = "foreground";

/// How the layers of one UFO trade places between the files and the model.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct OwnLayer {
    /// The named layer, as the document and the UFO have it.
    pub layer: String,
    /// Its directory in the UFO.
    dir: String,
    /// The layers with another name in the model: the UFO's name, the model's.
    names: Vec<(String, String)>,
    /// `layercontents.plist` as the UFO has it.
    list: Value,
}

/// The name and directory pairs of a `layercontents.plist`.
pub(crate) fn pairs(list: &Value) -> Vec<(&str, &str)> {
    let items = list.as_array().map(|a| a.items.as_slice()).unwrap_or_default();
    items
        .iter()
        .filter_map(|p| match p.as_array().map(|a| a.items.as_slice()) {
            Some([n, d]) => Some((n.as_str()?, d.as_str()?)),
            _ => None,
        })
        .collect()
}

/// `base`, or the first of `base #2`, `base #3`… that `free` takes.
pub(crate) fn first_free(base: &str, free: impl Fn(&str) -> bool) -> String {
    let mut name = base.to_string();
    let mut n = 2usize;
    while !free(&name) {
        name = format!("{base} #{n}");
        n += 1;
    }
    name
}

impl OwnLayer {
    /// The exchange for the layer at `at` of `list`, a UFO's layers as its `layercontents.plist` has
    /// them, `root` being that file. `others` are the layers other sources of the UFO name: a
    /// background among them is a layer of its own.
    pub(crate) fn new(list: &[(String, String)], at: usize, root: &Value, others: &[&str]) -> Option<Self> {
        let (layer, dir) = list.get(at)?;
        let mut names: Vec<(String, String)> = Vec::new();
        if dir != DEFAULT_DIR {
            let (default, _) = list.iter().find(|(_, d)| d == DEFAULT_DIR)?;
            let mut taken: HashSet<String> = list.iter().map(|(n, _)| n.clone()).collect();
            taken.extend([DEFAULT_LAYER.to_string(), BACKGROUND.to_string()]);
            names.push((layer.clone(), DEFAULT_LAYER.to_string()));
            for other in others.iter().filter(|o| **o != layer) {
                let Some(base) = other.strip_suffix(BACKGROUND_SUFFIX) else { continue };
                if list.iter().any(|(n, _)| n == other) && !names.iter().any(|(n, _)| n == other) {
                    let name = first_free(&format!("{base} background"), |n| !taken.contains(n));
                    taken.insert(name.clone());
                    names.push(((*other).to_string(), name));
                }
            }
            let background = |n: &str| format!("{n}{BACKGROUND_SUFFIX}");
            if !names.iter().any(|(n, _)| n == default) {
                let stays = !default.is_empty() && default != DEFAULT_LAYER && default != BACKGROUND && !taken.contains(&background(default));
                let name = if stays { default.clone() } else { first_free(FOREGROUND, |n| !taken.contains(n) && !taken.contains(&background(n))) };
                names.push((default.clone(), name));
            }
            let default = names.iter().find(|(n, _)| n == default).map(|(_, m)| m.clone())?;
            for (file, model) in [(background(layer), BACKGROUND.to_string()), (BACKGROUND.to_string(), background(&default))] {
                if !names.iter().any(|(n, _)| *n == file) {
                    names.push((file, model));
                }
            }
        }
        Some(Self { layer: layer.clone(), dir: dir.clone(), names, list: root.clone() })
    }

    /// The exchange for the layer `layer` of the UFO that `holder` is the master of, when the source of
    /// that layer becomes its master. `others` are the layers the UFO's further sources name.
    pub(crate) fn for_layer(holder: &Master, layer: &str, others: &[&str]) -> Option<Self> {
        let root = Self::of(holder).map(|own| own.list).or_else(|| holder.extra.get(Family::Ufo, LAYERCONTENTS).cloned());
        let mut list: Vec<(String, String)> =
            root.as_ref().map(pairs).unwrap_or_default().into_iter().map(|(n, d)| (n.to_string(), d.to_string())).collect();
        if !list.iter().any(|(_, d)| d == DEFAULT_DIR) {
            list.insert(0, (DEFAULT_LAYER.to_string(), DEFAULT_DIR.to_string()));
        }
        let at = match named_layer(&list, layer) {
            Some(at) => at,
            None => {
                let taken = list.iter().map(|(_, d)| d.to_lowercase()).collect();
                list.push((layer.to_string(), layer_dir_name(layer, &taken)?));
                list.len() - 1
            }
        };
        let root = root.filter(|root| pairs(root).len() == list.len()).unwrap_or_else(|| list_value(&list));
        Self::new(&list, at, &root, others)
    }

    /// The `layercontents.plist` of the UFO as the model has it.
    pub(crate) fn model_list(&self) -> Value {
        let mut list: Vec<(String, String)> = pairs(&self.list).into_iter().map(|(n, d)| (n.to_string(), d.to_string())).collect();
        let mut root = self.list.clone();
        self.to_model(&mut list, &mut root);
        root
    }

    /// What `m` was read with, when it is such a source.
    pub(crate) fn of(m: &Master) -> Option<Self> {
        let d = m.extra.get(Family::Designspace, OWN_LAYER)?.as_dict()?;
        let text = |key: &str| d.get(key).and_then(Value::as_str).map(str::to_string);
        let names = d.get("names").map(pairs).unwrap_or_default();
        Some(Self {
            layer: text("layer")?,
            dir: text("dir")?,
            names: names.into_iter().map(|(a, b)| (a.to_string(), b.to_string())).collect(),
            list: d.get("list")?.clone(),
        })
    }

    /// Keeps the exchange on `m`.
    pub(crate) fn keep(&self, m: &mut Master) {
        let names = self.names.iter().map(|(a, b)| pair_value(a, b)).collect();
        let mut d = Dict::new();
        d.insert("layer", str_value(&self.layer));
        d.insert("dir", str_value(&self.dir));
        d.insert("names", Value::Array(Array { items: names, ..Default::default() }));
        d.insert("list", self.list.clone());
        m.extra.insert(Family::Designspace, OWN_LAYER, Value::Dict(d));
    }

    /// Whether the named layer is another than the UFO's default one.
    pub(crate) fn trades(&self) -> bool {
        self.dir != DEFAULT_DIR
    }

    /// Whether the UFO had a layer of this name.
    pub(crate) fn lists(&self, layer: &str) -> bool {
        pairs(&self.list).iter().any(|(n, _)| *n == layer)
    }

    /// The names the UFO's layers had, and those its exchanged layers go back to.
    pub(crate) fn file_names(&self) -> impl Iterator<Item = &str> {
        pairs(&self.list).into_iter().map(|(n, _)| n).chain(self.names.iter().map(|(f, _)| f.as_str()))
    }

    /// The model's name of a layer of the UFO.
    pub(crate) fn model_name<'a>(&'a self, file: &'a str) -> &'a str {
        self.names.iter().find(|(f, _)| f == file).map_or(file, |(_, m)| m.as_str())
    }

    /// The name a layer of the model gets in the UFO: the one it was read with, else its own, numbered
    /// when a layer with another name in the model has it.
    pub(crate) fn file_name(&self, model: &str) -> String {
        match self.names.iter().find(|(_, m)| m == model) {
            Some((f, _)) => f.clone(),
            None => first_free(model, |n| !self.names.iter().any(|(f, _)| f == n)),
        }
    }

    /// Whether the model's layer `name` has another name in the UFO.
    pub(crate) fn exchanges(&self, name: &str) -> bool {
        self.names.iter().any(|(_, m)| m == name)
    }

    /// The directory that has the place of `dir`: the named layer's and `glyphs` trade places, either way.
    pub(crate) fn dir<'a>(&'a self, dir: &'a str) -> &'a str {
        if dir == DEFAULT_DIR {
            &self.dir
        } else if dir == self.dir {
            DEFAULT_DIR
        } else {
            dir
        }
    }

    /// The path a file has on the other side.
    pub(crate) fn path(&self, path: &str) -> String {
        match path.split_once('/') {
            Some((dir, rest)) => format!("{}/{rest}", self.dir(dir)),
            None => path.to_string(),
        }
    }

    /// A UFO's files with the two layers exchanged, either way.
    pub(crate) fn files(&self, files: Files) -> Files {
        if self.trades() { files.into_iter().map(|(path, bytes)| (self.path(&path), bytes)).collect() } else { files }
    }

    /// Turns the layers of the file into the model's, in the list and in the `layercontents.plist` it
    /// was read from.
    pub(crate) fn to_model(&self, list: &mut [(String, String)], root: &mut Value) {
        if !self.trades() {
            return;
        }
        for (name, dir) in list.iter_mut() {
            (*name, *dir) = (self.model_name(name).to_string(), self.dir(dir).to_string());
        }
        *root = list_value(list);
    }

    /// The `layercontents.plist` of the UFO for the layers `list` of the model: as read while it says
    /// the same. The UFO's default layer is there, empty where the model has none of its glyphs.
    pub(crate) fn list_back(&self, list: &[(String, String)]) -> Value {
        let mut back: Vec<(String, String)> =
            if self.trades() { list.iter().map(|(n, d)| (self.file_name(n), self.dir(d).to_string())).collect() } else { list.to_vec() };
        if !back.iter().any(|(_, d)| d == DEFAULT_DIR) {
            let name = pairs(&self.list).into_iter().find(|(_, d)| *d == DEFAULT_DIR).map_or(DEFAULT_LAYER, |(n, _)| n);
            back.insert(0, (name.to_string(), DEFAULT_DIR.to_string()));
        }
        let value = list_value(&back);
        if value == self.list { self.list.clone() } else { value }
    }

    /// Whether the layers `list` of the model leave out the UFO's default layer, which must be there.
    pub(crate) fn lacks_default(&self, list: &[(String, String)]) -> bool {
        !list.iter().any(|(_, d)| self.dir(d) == DEFAULT_DIR)
    }
}

fn pair_value(a: &str, b: &str) -> Value {
    Value::Array(Array { items: vec![Value::String(Str::from(a)), Value::String(Str::from(b))], ..Default::default() })
}

fn list_value(list: &[(String, String)]) -> Value {
    Value::Array(Array { items: list.iter().map(|(n, d)| pair_value(n, d)).collect(), ..Default::default() })
}
