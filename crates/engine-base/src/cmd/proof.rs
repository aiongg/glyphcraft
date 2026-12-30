//! Part of `cmd::proof`: what more than one area uses of it.

pub use glyphcraft_proof::label_prints;

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;

use glyphcraft_compile::{AssetsRef, DataRef, Flavour, Options};
use glyphcraft_model::{Font, Target};
use glyphcraft_proof::Selection;

use super::proof_color::Letters;
use super::*;
use crate::file_access::PerReader;
use crate::params::Params;

/// The active document compiled for a proof.
#[derive(Clone, Debug)]
pub struct Built {
    /// The family and the master or instance.
    pub label: String,
    pub bytes: Arc<Vec<u8>>,
    /// The compiled name of each glyph, by its name in the document.
    names: Arc<HashMap<String, String>>,
}

impl Built {
    /// The document's name of each glyph of `compiled`, the names of the compiled font.
    pub fn source_names(&self, compiled: &[String]) -> Vec<String> {
        let back: HashMap<&str, &str> = self.names.iter().map(|(source, compiled)| (compiled.as_str(), source.as_str())).collect();
        compiled.iter().map(|name| back.get(name.as_str()).copied().unwrap_or(name).to_string()).collect()
    }

    /// The compiled names of the glyphs `items` name in the source; other items stay.
    pub fn names_of(&self, items: Vec<String>) -> Vec<String> {
        items.into_iter().map(|n| self.names.get(&n).cloned().unwrap_or(n)).collect()
    }

    pub fn notes(&self, notes: &[glyphcraft_proof::GlyphNote]) -> Vec<glyphcraft_proof::GlyphNote> {
        notes.iter().map(|n| glyphcraft_proof::GlyphNote { glyph: self.names.get(&n.glyph).unwrap_or(&n.glyph).clone(), ..n.clone() }).collect()
    }
}

/// What a kept build was made of: the document, its revision, the target, whether it has the layout tables, what
/// stands for the image files and, with layout tables, for the included files ([`crate::kept_files`]), and the filter
/// modules it could run.
pub type BuildKey = (u64, u64, Target, bool, (u64, u64), crate::extensions::ModuleStamp);

/// The last build of a document's proof for each reader: one made for the person holds the rules of files that a request
/// confined to a folder may not read.
#[derive(Clone, Debug, Default)]
pub struct KeptBuild(pub PerReader<(BuildKey, Built)>);

/// The master or instance the parameters name, with its label; the default master by default.
pub fn document_target(font: &Font, p: &Params<'_>) -> Result<(String, Target)> {
    match (p.opt_str("master")?, p.opt_str("instance")?) {
        (Some(_), Some(_)) => Err(p.bad("give `master` or `instance`, not both")),
        (Some(m), None) => {
            let found = font.masters.iter().find(|x| x.id == m).or_else(|| font.masters.iter().find(|x| x.name == m));
            let master = found.ok_or_else(|| p.bad(format!("no master has the id or name `{m}`")))?;
            Ok((master.name.clone(), Target::Master(master.id.clone())))
        }
        (None, Some(name)) => {
            let label = |i: usize, n: &str| if n.is_empty() { format!("#{i}") } else { n.to_string() };
            let found = font.instances.iter().enumerate().find(|(i, inst)| inst.kind.is_none() && label(*i, &inst.name) == name);
            let (i, _) = found.ok_or_else(|| p.bad(format!("the font has no static instance named `{name}`")))?;
            Ok((name.to_string(), Target::Instance(i)))
        }
        (None, None) => {
            let master = font.default_master()?;
            Ok((master.name.clone(), Target::Master(master.id.clone())))
        }
    }
}

/// The active document's master or instance compiled in memory, `shaped` with its layout tables.
pub fn build_document(s: &mut Session, p: &Params<'_>, shaped: bool) -> Result<Built> {
    let source = Source::of(s)?;
    source.build(s.slot_mut::<KeptBuild>(), p, shaped)
}

/// What a document's or a source file's proof is compiled from.
#[derive(Clone)]
pub struct Source {
    id: u64,
    pub revision: u64,
    path: Option<PathBuf>,
    pub font: Arc<Font>,
    pub glyph_data: Arc<glyphcraft_model::glyphdata::GlyphData>,
    pub assets: Arc<dyn glyphcraft_color::AssetStore>,
    include_texts: glyphcraft_fea::IncludeTexts,
    /// For a document, [`crate::kept_files::FilesSeen::number`] and, unless its included files are too many to follow,
    /// [`crate::kept_files::IncludesSeen::key`].
    beside: Option<(u64, Option<u64>)>,
}

impl Source {
    /// A source read from a file, which no kept build stands for.
    pub fn from_file(
        path: PathBuf,
        font: Font,
        glyph_data: Arc<glyphcraft_model::glyphdata::GlyphData>,
        assets: Arc<dyn glyphcraft_color::AssetStore>,
    ) -> Source {
        Source { id: 0, revision: 0, path: Some(path), font: Arc::new(font), glyph_data, assets, include_texts: Default::default(), beside: None }
    }

    pub fn of(s: &Session) -> Result<Source> {
        Self::from_doc(s, s.doc()?)
    }

    pub fn from_doc(s: &Session, doc: &crate::DocState) -> Result<Source> {
        let (id, revision, path, font) = (doc.id, doc.revision, doc.path.clone(), doc.font.clone());
        let include_texts = doc.changed_includes().clone();
        s.look_again();
        let assets = s.files_seen();
        let beside = Some((assets.number(), s.includes_seen(doc).included.as_ref().map(|included| included.key)));
        Ok(Source { id, revision, path, font, glyph_data: s.glyph_data_of(doc)?, assets, include_texts, beside })
    }

    /// The colors of the letters of `built`, which was built with the parameters `p`.
    pub fn letters(&self, p: &Params<'_>, built: &Built) -> Result<Letters> {
        let (_, target) = document_target(&self.font, p)?;
        let units_per_em = crate::preview_font::units_per_em(&built.bytes).unwrap_or_else(|| f64::from(self.font.units_per_em));
        let font = self.filtered(&target)?.map_or_else(|| Arc::clone(&self.font), Arc::new);
        // The colors stand where the built letters do.
        let font = crate::finished::with_followers(&font, Some(&self.glyph_data), None).unwrap_or(font);
        Ok(Letters::new(font, self.revision, target, Arc::clone(&self.assets), &built.names, units_per_em))
    }

    /// The font whose color layers the export of `target` draws, where its filters or its size change them.
    fn filtered(&self, target: &Target) -> Result<Option<Font>> {
        if !self.font.glyphs.iter().any(|g| glyphcraft_color::layers::glyph_color(g) != glyphcraft_color::GlyphColor::None) {
            return Ok(None);
        }
        let job = super::compile::Job { label: String::new(), source: "proof", target: target.clone() };
        let options = Options { glyph_data: DataRef(Some(Arc::clone(&self.glyph_data))), ..Options::default() };
        let ctx = crate::export_steps::StepContext { data: &self.glyph_data };
        // The build of the same letters has reported what there is to say.
        let mut said = Vec::new();
        let prepared = glyphcraft_compile::prepare_source(&self.font, &mut said);
        let fonts = crate::export_steps::job_fonts(&self.font, &prepared, &job, &options, &ctx, &mut said)??;
        Ok(match fonts.source {
            std::borrow::Cow::Owned(font) => Some(font),
            std::borrow::Cow::Borrowed(_) => None,
        })
    }

    /// What a build at `target` is kept by; `None` when nothing tells whether it still stands.
    fn key(&self, target: &Target, shaped: bool) -> Option<BuildKey> {
        let (files, includes) = self.beside?;
        let includes = if shaped { includes? } else { 0 };
        Some((self.id, self.revision, target.clone(), shaped, (files, includes), crate::extensions::ModuleScope::stamp()))
    }

    /// While the document and the files beside it are as they were for the build `kept`, it is not compiled again.
    pub fn build(&self, kept: &mut KeptBuild, p: &Params<'_>, shaped: bool) -> Result<Built> {
        let (name, target) = document_target(&self.font, p)?;
        self.build_target(kept, name, target, shaped)
    }

    /// [`Source::build`] at `target`, whose label is `name`.
    pub fn build_target(&self, kept: &mut KeptBuild, name: String, target: Target, shaped: bool) -> Result<Built> {
        let key = self.key(&target, shaped);
        if let Some((of, built)) = kept.0.get()
            && key.as_ref() == Some(of)
        {
            return Ok(built.clone());
        }
        let mut options = Options {
            glyph_data: DataRef(Some(Arc::clone(&self.glyph_data))),
            assets: AssetsRef(Some(Arc::clone(&self.assets))),
            skip_features: !shaped,
            ..Options::default()
        };
        super::compile::source_includes(&mut options, self.path.as_deref(), &self.include_texts);
        let job = super::compile::Job { label: name.clone(), source: "proof", target };
        // As an export does: text in the proof has its space.
        let spaced = crate::export_steps::with_space(&self.font)?;
        let font = spaced.as_ref().unwrap_or(&self.font);
        let compiled = crate::export_steps::compile_exported(font, &job, Flavour::TrueType, &options, &self.glyph_data)?;
        let named = glyphcraft_proof::select_glyphs(&compiled.bytes, 0, &Selection::default())?;
        let names = compiled.glyph_order.into_iter().zip(named).collect();
        let label = format!("{} {name}", self.font.family_name).trim().to_string();
        let built = Built { label, bytes: Arc::new(compiled.bytes), names: Arc::new(names) };
        match key {
            Some(key) => kept.0.put((key, built.clone())),
            None => kept.0.forget(),
        }
        Ok(built)
    }
}
