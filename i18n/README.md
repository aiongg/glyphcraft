# Translations of the interface

One catalog per language: `locales/<language>/glyphcraft.tsv`, such as `locales/pt-br/glyphcraft.tsv`. A build embeds
every catalog here (`crates/ui/build.rs`).

The format is that of [craft-i18n](https://github.com/storytold/craft-i18n/blob/main/docs/catalog-format.md), the
catalogs the Craft apps share: `context <TAB> English source text <TAB> translation`, with the same header, escapes,
placeholders, plural forms and folder names. One context more is in use, which craft reads as well:

- `@msgplural`: a finished message whose wording depends on a count. The source is its two English forms,
  `cannot delete {n} page|cannot delete {n} pages`; the translation has the plural forms of the language. `{n}` is the
  count.

Rules:

- A build with a checkout of craft-i18n also has its `common.tsv`, with texts that several apps show, such as Save. A
  row here wins over it. Leave out a row that says the same as the shared one.
- `cargo xtask i18n-report` writes the list of English texts, and what each language lacks. A text without a row shows
  in English; nothing fails for it. A row that craft can't read fails a test of `glyphcraft-ui`.
- Write every translation from the plain meaning of the English, never from another product's
  ([`docs/clean-room.md`](../docs/clean-room.md)).
- A translation that nobody who speaks the language has read is listed in `drafts/<language>/glyphcraft.tsv`: its
  context and English source text, one row each.
- What is never translated: [decision 0011](../docs/decisions/0011-interface-languages.md).
