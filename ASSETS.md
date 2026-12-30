# Assets

Every icon, image, font source, test fixture, data table and other non-code file that ships in
this repository has a row here. `cargo xtask assets` (part of `cargo xtask ci`) fails on a file
under `assets/`, under any `tests/data/` folder or under a crate's `data/` folder that has no row,
and on any compiled font anywhere in the tree.

An asset must be one of: original work made for GlyphCraft by a contributor (licensed MIT OR
Apache-2.0), OSI open source, public domain or CC0, or Creative Commons with redistribution
allowed. Never anything taken from a reference app: no icons, glyph artwork, sample text, presets,
example fonts or screenshots. If where a file came from is unclear, it does not go in.

Rules for fonts (the full text is in [docs/clean-room.md](docs/clean-room.md)):

- **Compiled fonts are never committed.** Tests build the fonts they need in code. Real fonts come
  from the pinned corpus (`cargo xtask corpus --fetch`, git-ignored).
- **Font sources** (`.glyphs`, `.ufo`, `.designspace`…) are committed only as small fixtures
  written for GlyphCraft, under a `tests/data/` folder, with a row below.
- Fonts the app itself draws its interface with, when it needs more than the toolkit's defaults,
  come from the shared craft-fonts repository as an optional build input, as in the sibling apps.

The packages carry the fonts that show every script, each a file of its own that `cargo fonts` fetches unchanged; none is in
the repository. The address, version and SHA-256 of each stand in `xtask/fonts/fonts.toml`, and their licence texts go along:

| Fonts | Author | Source | Licence |
|---|---|---|---|
| Noto Sans, Noto Serif, Noto Music and the Noto fonts for single scripts, Regular | The Noto Project Authors | notofonts.github.io commit e0ddd89 | OFL-1.1 (`LICENSE-Noto.txt`) |
| Noto Sans CJK SC Regular | Adobe; Google | noto-cjk commit f8d1575 | OFL-1.1 (`LICENSE-NotoSansCJK.txt`) |
| Noto Emoji (one color) | Google | google/fonts commit d50d12f | OFL-1.1 (`LICENSE-NotoEmoji.txt`) |
| Plangothic P1 and P2 Regular | The Plangothic Project | Plangothic_Project V2.9.5795 | OFL-1.1 (`LICENSE-Plangothic.txt`) |
| UniHieroglyphica | Regents of the University of California, with the others its licence names | unihieroglyphica commit 9375eba | OFL-1.1 (`LICENSE-UniHieroglyphica.txt`) |
| Unifont Upper | The Unifont authors | unifoundry.com, 18.0.02 | OFL-1.1 (`LICENSE-Unifont.txt`) |

| Path | What | Author | Source | Licence |
|---|---|---|---|---|
| `assets/app-icon/` | The GlyphCraft app icon (an engraved ibis): the master SVGs and the PNG, `.ico` and `.icns` renders made from them by `packaging/icons.sh` | The project owner (drawn in ArtCraft, vectorised) | original, see `assets/app-icon/README.md` | MIT OR Apache-2.0 (`assets/app-icon/LICENSE.txt`) |
| `packaging/macos/dmg/` | The macOS disk image's window: `background.svg` (the app icon, lines and an arrow), and `background.tiff` and `dmg-layout.DS_Store` written from it by `generate.py` | GlyphCraft and FontCraft contributors | adapted from `packaging/macos/dmg` of github.com/storytold/fontcraft at 891252d | MIT OR Apache-2.0 |
| `crates/ui/src/panels/master_icons.rs` | The 25 built-in master icons (a lowercase n at five weights and five widths), drawn in code | GlyphCraft contributors | original | MIT OR Apache-2.0 |
| `crates/glyphdata/data/glyphdata.bin` | The built-in glyph database: the records of GlyphsInfo's `GlyphData.xml` and `GlyphData_Ideographs.xml`, the Adobe Glyph List and AGLFN, and the Unicode 17.0 general categories, bidi classes, scripts, canonical decompositions and combining classes, compiled by `cargo xtask glyphdata --generate` | Georg Seifert (GlyphsInfo); Adobe (AGL, AGLFN); Unicode, Inc. (UCD) | GlyphsInfo commit 1f126bd, agl-aglfn commit 4036a9c, UCD 17.0.0 (pins in `xtask/glyphdata.toml`) | BSD-3-Clause (GlyphsInfo, `LICENSE-GlyphsInfo.txt`); BSD-3-Clause (AGL, `LICENSE-AGL.txt`); Unicode-3.0 (`LICENSE-Unicode.txt`) |
| `crates/glyphdata/data/LICENSE-GlyphsInfo.txt` | GlyphsInfo's licence at the pinned commit, with the Adobe Glyph List notice of its README | Georg Seifert; Adobe | GlyphsInfo commit 1f126bd | BSD-3-Clause |
| `crates/glyphdata/data/LICENSE-AGL.txt` | The notice of the Adobe Glyph List files | Adobe | agl-aglfn commit 4036a9c | BSD-3-Clause |
| `crates/glyphdata/data/han-sets.txt` | The characters of the character sets for China, Hong Kong, Japan and Taiwan, as code point ranges, from the Unihan database: China `kTGH` (the 2013 General Standard list), Hong Kong `kHKGlyph`, Japan `kJis0` with `kJoyoKanji` and `kJinmeiyoKanji`, Taiwan the first level of `kBigFive` and 彞, which is in the Ministry of Education's list of common characters (1982); made by `cargo run -p glyphcraft-han-data -- han-sets` | Unicode, Inc. (Unihan) | UCD 18.0.0 `Unihan.zip` (SHA-256 4c93ea9c1f636451729a840978f1667a53886af37ba854fdcce109721c63d43e) | Unicode-3.0 (`LICENSE-Unicode.txt`) |
| `crates/glyphdata/data/han-readings.bin` | How the Han characters are read, without tones: Mandarin `kMandarin` and `kTGHZ2013`, Cantonese `kCantonese`, Japanese `kJapaneseOn` and `kJapaneseKun`, Korean `kHangul`; made by `cargo run -p glyphcraft-han-data -- han-readings` | Unicode, Inc. (Unihan) | UCD 18.0.0 `Unihan.zip` (SHA-256 4c93ea9c1f636451729a840978f1667a53886af37ba854fdcce109721c63d43e) | Unicode-3.0 (`LICENSE-Unicode.txt`) |
| `crates/glyphdata/data/han-parts.bin` | The components of Han characters in the order to draw them, traced outlines of their official pictures, and the components of every character of the list; made by `cargo run -p glyphcraft-han-data -- han-parts` | Ministry of Digital Affairs, Taiwan (CNS11643 open data) | `Properties.zip` 20261228 and `MapingTables.zip` 20261028 from data.cns11643.gov.tw | Open Government Data License 1.0 (`LICENSE-CNS11643.txt`) |
| The pictures of the 38 strokes in `crates/glyphdata/data/han-parts.bin` | Outlines of U+31C0 to U+31E5, made by `cargo run -p glyphcraft-han-data -- han-parts` | Jigmo (from GlyphWiki data) | `Jigmo.CJK-Strokes.woff2` | CC0 1.0 |
| `crates/glyphdata/data/han-places.bin` | Where the components of Han characters stand, as boxes, for the characters and components of `han-parts.bin`; made by `cargo run -p glyphcraft-han-data -- han-places` | The structure of each character from BabelStone's `IDS.TXT`; the boxes measured on the outlines of Jigmo (from GlyphWiki data); the components and stroke counts from Taiwan's CNS11643 open data | `IDS.TXT` of 2025-06-27 (babelstone.co.uk/CJK/IDS.TXT); Jigmo 2025-09-12 (woff2 files of the npm package `@vp-tw/cjk-web-fonts-jigmo` 0.0.1); `Properties.zip` 20261228 | `IDS.TXT`: free for every use, as its header says; Jigmo: CC0 1.0; CNS11643: Open Government Data License 1.0 (`LICENSE-CNS11643.txt`) |
| `crates/glyphdata/data/LICENSE-CNS11643.txt` | The prescribed attribution and the address of the licence | Ministry of Digital Affairs, Taiwan | data.gov.tw/license | Open Government Data License 1.0 |
| `crates/glyphdata/data/LICENSE-Unicode.txt` | The Unicode License v3 | Unicode, Inc. | unicode.org/license.txt | Unicode-3.0 |
| `crates/tables/data/east_asian.bin` | The characters of Shift-JIS, GB 2312, Big5, EUC-KR and Johab, for the `name` records of old fonts, written by `crates/tables/crosscheck/east_asian.py` | Python Software Foundation; Hye-Shik Chang (CJKCodecs) | the codecs of CPython 3.12.13 | PSF-2.0 |
| `crates/glyphdata/data/countries.txt` | The countries with their continent, their names in English and in their own languages, and their official and widely used languages, from the Unicode CLDR: the territory information and containment of `common/supplemental/supplementalData.xml` and the display names of `common/main/*.xml`; made by `cargo run -p glyphcraft-glyphdata --example countries` | Unicode, Inc. (CLDR) | CLDR release-48-2 (commit 1129998, the pin in `xtask/glyphsets.toml`) | Unicode-3.0 (`LICENSE-CLDR.txt`) |
| `crates/glyphdata/data/sets.bin` | The built-in language and glyph-set data: the exemplar characters and strings, the names and the number of speakers of the Unicode CLDR locales, and the characters and names of the languages of the Google Fonts language data that `xtask/glyphsets.toml` lists, those of the languages in `xtask/languages.toml`, grouped by script, and the Google Fonts glyph sets (glyph names and code points), compiled by `cargo xtask glyphsets --generate` | Unicode, Inc. (CLDR); IANA (names of the language subtag registry); Google Fonts (language data, glyph sets); GlyphCraft contributors (`xtask/languages.toml`) | CLDR release-48-2 (commit 1129998), lang commit 732e9ed, glyphsets commit 432104e (pins in `xtask/glyphsets.toml`) | Unicode-3.0 (`LICENSE-CLDR.txt`); CC0-1.0 (the registry); Apache-2.0 (`LICENSE-gflanguages.txt`); Apache-2.0 (`LICENSE-glyphsets.txt`; its characters come from gflanguages, Apache-2.0, adapted from CLDR); MIT OR Apache-2.0 (`xtask/languages.toml`) |
| `crates/engine-core/data/words` | Word lists to look at letters in: ordinary words of 31 languages, one file per language | GlyphCraft contributors | written for GlyphCraft | MIT OR Apache-2.0 |
| `crates/glyphdata/data/LICENSE-CLDR.txt` | The Unicode CLDR licence at the pinned release | Unicode, Inc. | CLDR release-48-2 | Unicode-3.0 |
| `crates/glyphdata/data/LICENSE-gflanguages.txt` | The Google Fonts language data licence at the pinned commit | Google Fonts | lang commit 732e9ed | Apache-2.0 |
| `crates/glyphdata/data/LICENSE-glyphsets.txt` | The Google Fonts glyph sets licence at the pinned commit | Google Fonts | glyphsets commit 432104e | Apache-2.0 |
| `docs/handbook/src/pictures/` | The pictures of the handbook: GlyphCraft's own window, showing the fonts named on the pages | GlyphCraft contributors | photographed from the app | MIT OR Apache-2.0; the letters shown are the fonts' own |
| `docs/handbook/theme/favicon.png` | The GlyphCraft app icon at 32 px, for the browser's tab | The project owner | `assets/app-icon/` | MIT OR Apache-2.0 (`assets/app-icon/LICENSE.txt`) |
| `packaging/licenses/texts` | Licence texts of packages that are published without them, for `THIRD-PARTY-LICENSES.txt`; the two `NOTICE.txt` were written for GlyphCraft | the authors named in each | the repositories and commits in its `README.md` | each text is its package's licence |
| `crates/features/src/unicode18.rs` | The Unicode 18.0 changes to Script_Extensions and Bidi_Class over the ICU4X 2.1 data, as range tables the kern writer reads | Unicode, Inc. (UCD); the fontc authors (tables generated from the UCD) | fontc commit 4504578 (`fontdrasil/src/unicode18.rs`), UCD 18.0.0 | Apache-2.0 (fontc); Unicode-3.0 (`crates/glyphdata/data/LICENSE-Unicode.txt`) |
| `crates/tables/src/subset/mirror.rs` | The bidirectional mirroring pairs the subsetter's bidi closure reads, as a sorted table | Unicode, Inc. (UCD); the fontTools authors (the Python table it was generated from) | UCD 18.0.0 `BidiMirroring.txt` via fontTools 4.66.1 `unicodedata/Mirrored.py` | Unicode-3.0 (`crates/glyphdata/data/LICENSE-Unicode.txt`); MIT (fontTools) |
| `crates/features/tests/data/variable_syntax` | Two small .glyphs sources (axes and masters only), feature texts in the reference's variable syntax, and glyphsLib 6.15.0's conversion of each, the expected output of the variable syntax lowering | GlyphCraft contributors (sources and texts); output of glyphsLib | written for GlyphCraft; expected texts made with `crates/features/tests/oracle/convert.py` | MIT OR Apache-2.0 |
| `crates/features/tests/data/tokens` | One small two-master .glyphs source, feature texts with number, property and predicate tokens, and glyphsLib 6.17.2's expansion of each, the expected output of the token measure | GlyphCraft contributors (source and texts); output of glyphsLib | written for GlyphCraft; expected texts made with `crates/features/tests/oracle/tokens.py` | MIT OR Apache-2.0 |
| `crates/decompile/tests/data/ps_type1.txt` | Charstring programs of the Type 1 test font that `tests/decompile/ps_fonts.rs` builds | GlyphCraft contributors | original | MIT OR Apache-2.0 |
| `crates/decompile/tests/data/ps_cff.txt` | Charstring programs of the bare CFF test font that `tests/decompile/ps_fonts.rs` builds | GlyphCraft contributors | original | MIT OR Apache-2.0 |
| `crates/decompile/tests/data/ps_type1.dicts.txt` | The Type 1 test font's dictionaries as AFDKO tx 5.0.1 dumps them, the expected output of the reader | GlyphCraft contributors (the test font); output of AFDKO tx | made with tx from the font that `tests/decompile/ps_fonts.rs` builds | MIT OR Apache-2.0 |
| `crates/decompile/tests/data/ps_type1.glyphs.txt` | The Type 1 test font's glyphs as AFDKO tx 5.0.1 dumps them, the expected output of the reader | GlyphCraft contributors (the test font); output of AFDKO tx | made with tx from the font that `tests/decompile/ps_fonts.rs` builds | MIT OR Apache-2.0 |
| `crates/decompile/tests/data/ps_cff.dicts.txt` | The bare CFF test font's dictionaries as AFDKO tx 5.0.1 dumps them, the expected output of the reader | GlyphCraft contributors (the test font); output of AFDKO tx | made with tx from the font that `tests/decompile/ps_fonts.rs` builds | MIT OR Apache-2.0 |
| `crates/decompile/tests/data/ps_cff.glyphs.txt` | The bare CFF test font's glyphs as AFDKO tx 5.0.1 dumps them, the expected output of the reader | GlyphCraft contributors (the test font); output of AFDKO tx | made with tx from the font that `tests/decompile/ps_fonts.rs` builds | MIT OR Apache-2.0 |
| `crates/decompile/tests/data/corpus_TestT1-Regular.pfa.txt` | AFDKO tx 5.0.1's dump of the corpus font `TestT1-Regular.pfa`, the expected output of the reader | the fontTools authors (the font); output of AFDKO tx | made with tx from fontTools `Tests/t1Lib/data/TestT1-Regular.pfa` (corpus) | MIT |
| `crates/decompile/tests/data/corpus_TestT1-Regular.pfb.txt` | AFDKO tx 5.0.1's dump of the corpus font `TestT1-Regular.pfb`, the expected output of the reader | the fontTools authors (the font); output of AFDKO tx | made with tx from fontTools `Tests/t1Lib/data/TestT1-Regular.pfb` (corpus) | MIT |
| `crates/decompile/tests/data/corpus_TestT1-weird-zeros.pfa.txt` | AFDKO tx 5.0.1's dump of the corpus font `TestT1-weird-zeros.pfa`, the expected output of the reader | the fontTools authors (the font); output of AFDKO tx | made with tx from fontTools `Tests/t1Lib/data/TestT1-weird-zeros.pfa` (corpus) | MIT |
| `crates/decompile/tests/data/corpus_TestT1-ellipsis-hinted.pfa.txt` | AFDKO tx 5.0.1's dump of the corpus font `TestT1-ellipsis-hinted.pfa`, the expected output of the reader | the fontTools authors (the font); output of AFDKO tx | made with tx from fontTools `Tests/t1Lib/data/TestT1-ellipsis-hinted.pfa` (corpus) | MIT |
| `crates/decompile/tests/data/corpus_TestSupplementEncoding.cff.txt` | AFDKO tx 5.0.1's dump of the corpus font `TestSupplementEncoding.cff`, the expected output of the reader | the fontTools authors (the font); output of AFDKO tx | made with tx from fontTools `Tests/cffLib/data/TestSupplementEncoding.cff` (corpus) | MIT |

## Faces of the interface

A release embeds faces of craft-fonts, at the commit `craft-fonts.rev` names ([`docs/development.md`](docs/development.md) says
which). The font files are not in this repository; their licence texts are, so that every release
carries them.

| Path | What | Author | Source | Licence |
|---|---|---|---|---|
| `crates/shell/licenses/OFL-Source-Sans-3.txt` | The licence of the face the window is written in, Source Sans 3 Regular and Semibold | Paul D. Hunt (Adobe) | [adobe-fonts/source-sans 3.052R](https://github.com/adobe-fonts/source-sans/releases/tag/3.052R) through craft-fonts | OFL-1.1 |
| `crates/ui/licenses/OFL-Noto.txt` | The licence of the embedded interface faces for Arabic, Devanagari and Hebrew | The Noto Project Authors | Noto Sans Arabic (variable) from [google/fonts@7085eb8](https://github.com/google/fonts/tree/7085eb89a950e85db5b166b7a58d414544b4140c/ofl/notosansarabic); Noto Sans Devanagari Regular from [notofonts/devanagari NotoSansDevanagari-v2.007](https://github.com/notofonts/devanagari/releases/tag/NotoSansDevanagari-v2.007); Noto Sans Hebrew Regular from [notofonts/hebrew NotoSansHebrew-v3.001](https://github.com/notofonts/hebrew/releases/tag/NotoSansHebrew-v3.001) | OFL-1.1 |
| `crates/ui/licenses/OFL-BIZ-UDPGothic.txt` | The licence of the interface face for Japanese, BIZ UDPGothic, embedded cut to the characters of the catalogs | The BIZ UDGothic Project Authors | [googlefonts/morisawa-biz-ud-gothic](https://github.com/googlefonts/morisawa-biz-ud-gothic) through craft-fonts | OFL-1.1 |
| `crates/ui/licenses/OFL-Noto-CJK.txt` | The licence of the interface faces for Chinese, Noto Sans SC UI and TC UI, embedded cut to the characters of the catalogs | The Noto Project Authors (Adobe, Google) | [notofonts/noto-cjk](https://github.com/notofonts/noto-cjk) through craft-fonts | OFL-1.1 |

## Icons of the interface

The icon set (`crates/ui/src/icons/`): SVG on a 16-unit grid, stroke 1, in the style of DesignCraft's set
(https://github.com/storytold/designcraft), from which the icons that mean the same there are taken. None is taken from,
traced from or redrawn after an icon of a reference app. Letters in icons are outlines of Inter 4.001
(https://github.com/rsms/inter, OFL-1.1, see `NOTICE`) or drawn by hand.

| Path | What | Author | Source | Licence |
|---|---|---|---|---|
| `assets/icons/advance-height.svg` | Interface icon | GlyphCraft contributors | original, written as SVG for GlyphCraft | MIT OR Apache-2.0 |
| `assets/icons/advance.svg` | Interface icon | GlyphCraft contributors | original, written as SVG for GlyphCraft | MIT OR Apache-2.0 |
| `assets/icons/box-slanted.svg` | Interface icon | GlyphCraft contributors | original, written as SVG for GlyphCraft | MIT OR Apache-2.0 |
| `assets/icons/box-upright.svg` | Interface icon | GlyphCraft contributors | original, written as SVG for GlyphCraft | MIT OR Apache-2.0 |
| `assets/icons/kerning-vertical.svg` | Interface icon | GlyphCraft contributors | original, written as SVG for GlyphCraft | MIT OR Apache-2.0 |
| `assets/icons/keyboard.svg` | Interface icon | GlyphCraft contributors | original, written as SVG for GlyphCraft | MIT OR Apache-2.0 |
| `assets/icons/code.svg` | Interface icon | GlyphCraft contributors | original, written as SVG for GlyphCraft | MIT OR Apache-2.0 |
| `assets/icons/medial-axis.svg` | Interface icon | GlyphCraft contributors | original, written as SVG for GlyphCraft | MIT OR Apache-2.0 |
| `assets/icons/page-upright.svg` | Interface icon | GlyphCraft contributors | original, written as SVG for GlyphCraft | MIT OR Apache-2.0 |
| `assets/icons/page-across.svg` | Interface icon | GlyphCraft contributors | original, written as SVG for GlyphCraft | MIT OR Apache-2.0 |
| `assets/icons/palette.svg` | Interface icon | GlyphCraft contributors | original, written as SVG for GlyphCraft | MIT OR Apache-2.0 |
| `assets/icons/corner-cut.svg` | Interface icon | GlyphCraft contributors | original, written as SVG for GlyphCraft | MIT OR Apache-2.0 |
| `assets/icons/crop.svg` | Interface icon | GlyphCraft contributors | original, written as SVG for GlyphCraft | MIT OR Apache-2.0 |
| `assets/icons/node-end.svg` | Interface icon | GlyphCraft contributors | original, written as SVG for GlyphCraft | MIT OR Apache-2.0 |
| `assets/icons/panel-glyph-info.svg` | Interface icon | GlyphCraft contributors | original, written as SVG for GlyphCraft | MIT OR Apache-2.0 |
| `assets/icons/pin.svg` | Interface icon | GlyphCraft contributors | original, written as SVG for GlyphCraft | MIT OR Apache-2.0 |
| `assets/icons/anchor.svg` | Interface icon | GlyphCraft contributors | original, written as SVG for GlyphCraft | MIT OR Apache-2.0 |
| `assets/icons/rate-after.svg` | Interface icon | GlyphCraft contributors | original, written as SVG for GlyphCraft | MIT OR Apache-2.0 |
| `assets/icons/rate-before.svg` | Interface icon | GlyphCraft contributors | original, written as SVG for GlyphCraft | MIT OR Apache-2.0 |
| `assets/icons/stroke-thick.svg` | Interface icon | GlyphCraft contributors | original, written as SVG for GlyphCraft | MIT OR Apache-2.0 |
| `assets/icons/stroke-thin.svg` | Interface icon | GlyphCraft contributors | original, written as SVG for GlyphCraft | MIT OR Apache-2.0 |
| `assets/icons/width-add.svg` | Interface icon | GlyphCraft contributors | original, written as SVG for GlyphCraft | MIT OR Apache-2.0 |
| `assets/icons/angle.svg` | Interface icon | GlyphCraft contributors | original, written as SVG for GlyphCraft | MIT OR Apache-2.0 |
| `assets/icons/arrows-across.svg` | Interface icon | GlyphCraft contributors | original, written as SVG for GlyphCraft | MIT OR Apache-2.0 |
| `assets/icons/arrows-down.svg` | Interface icon | GlyphCraft contributors | original, written as SVG for GlyphCraft | MIT OR Apache-2.0 |
| `assets/icons/as-stroke.svg` | Interface icon | GlyphCraft contributors | original, written as SVG for GlyphCraft | MIT OR Apache-2.0 |
| `assets/icons/axis.svg` | Interface icon | GlyphCraft contributors | original, written as SVG for GlyphCraft | MIT OR Apache-2.0 |
| `assets/icons/batch.svg` | Interface icon | GlyphCraft contributors | original, written as SVG for GlyphCraft | MIT OR Apache-2.0 |
| `assets/icons/bbox.svg` | Interface icon | GlyphCraft contributors | original, written as SVG for GlyphCraft | MIT OR Apache-2.0 |
| `assets/icons/becomes.svg` | Interface icon | GlyphCraft contributors | original, written as SVG for GlyphCraft | MIT OR Apache-2.0 |
| `assets/icons/background.svg` | Interface icon | GlyphCraft contributors | original, written as SVG for GlyphCraft | MIT OR Apache-2.0 |
| `assets/icons/cap-aligned.svg` | Interface icon | GlyphCraft contributors | original, written as SVG for GlyphCraft | MIT OR Apache-2.0 |
| `assets/icons/cap-inset.svg` | Interface icon | GlyphCraft contributors | original, written as SVG for GlyphCraft | MIT OR Apache-2.0 |
| `assets/icons/from-both.svg` | Interface icon | GlyphCraft contributors | original, written as SVG for GlyphCraft | MIT OR Apache-2.0 |
| `assets/icons/from-center.svg` | Interface icon | GlyphCraft contributors | original, written as SVG for GlyphCraft | MIT OR Apache-2.0 |
| `assets/icons/from-left.svg` | Interface icon | GlyphCraft contributors | original, written as SVG for GlyphCraft | MIT OR Apache-2.0 |
| `assets/icons/from-parts.svg` | Interface icon | GlyphCraft contributors | original, written as SVG for GlyphCraft; its letters are Inter 4.001 outlines (OFL-1.1) | MIT OR Apache-2.0 |
| `assets/icons/from-right.svg` | Interface icon | GlyphCraft contributors | original, written as SVG for GlyphCraft | MIT OR Apache-2.0 |
| `assets/icons/gone.svg` | Interface icon | GlyphCraft contributors | original, written as SVG for GlyphCraft | MIT OR Apache-2.0 |
| `assets/icons/layer-path.svg` | Interface icon | GlyphCraft contributors | original, written as SVG for GlyphCraft | MIT OR Apache-2.0 |
| `assets/icons/mask.svg` | Interface icon | GlyphCraft contributors | original, written as SVG for GlyphCraft | MIT OR Apache-2.0 |
| `assets/icons/below.svg` | Interface icon | GlyphCraft contributors | original, written as SVG for GlyphCraft | MIT OR Apache-2.0 |
| `assets/icons/beside.svg` | Interface icon | GlyphCraft contributors | original, written as SVG for GlyphCraft | MIT OR Apache-2.0 |
| `assets/icons/blur.svg` | Interface icon | GlyphCraft contributors | original, written as SVG for GlyphCraft | MIT OR Apache-2.0 |
| `assets/icons/cap-butt.svg` | Interface icon | GlyphCraft contributors | original, written as SVG for GlyphCraft | MIT OR Apache-2.0 |
| `assets/icons/cap-round.svg` | Interface icon | GlyphCraft contributors | original, written as SVG for GlyphCraft | MIT OR Apache-2.0 |
| `assets/icons/cap-square.svg` | Interface icon | GlyphCraft contributors | original, written as SVG for GlyphCraft | MIT OR Apache-2.0 |
| `assets/icons/changed.svg` | Interface icon | GlyphCraft contributors | original, written as SVG for GlyphCraft | MIT OR Apache-2.0 |
| `assets/icons/check.svg` | Interface icon | GlyphCraft contributors | original, written as SVG for GlyphCraft | MIT OR Apache-2.0 |
| `assets/icons/checks.svg` | Interface icon | GlyphCraft contributors | original, written as SVG for GlyphCraft | MIT OR Apache-2.0 |
| `assets/icons/chevron-down.svg` | Interface icon | DesignCraft contributors | DesignCraft commit 7676a8180a, unchanged | MIT OR Apache-2.0 |
| `assets/icons/chevron-right.svg` | Interface icon | DesignCraft contributors | DesignCraft commit 7676a8180a, unchanged | MIT OR Apache-2.0 |
| `assets/icons/chevron-up.svg` | Interface icon | GlyphCraft contributors | original, written as SVG for GlyphCraft | MIT OR Apache-2.0 |
| `assets/icons/close.svg` | Interface icon | GlyphCraft contributors | original, written as SVG for GlyphCraft | MIT OR Apache-2.0 |
| `assets/icons/closed-path.svg` | Interface icon | GlyphCraft contributors | original, written as SVG for GlyphCraft | MIT OR Apache-2.0 |
| `assets/icons/color-layer.svg` | Interface icon | GlyphCraft contributors | original, written as SVG for GlyphCraft | MIT OR Apache-2.0 |
| `assets/icons/compare.svg` | Interface icon | GlyphCraft contributors | original, written as SVG for GlyphCraft | MIT OR Apache-2.0 |
| `assets/icons/copy.svg` | Interface icon | GlyphCraft contributors | original, written as SVG for GlyphCraft | MIT OR Apache-2.0 |
| `assets/icons/corner.svg` | Interface icon | DesignCraft contributors | DesignCraft commit 7676a8180a, unchanged | MIT OR Apache-2.0 |
| `assets/icons/corner-loop.svg` | Interface icon | GlyphCraft contributors | original, written as SVG for GlyphCraft | MIT OR Apache-2.0 |
| `assets/icons/corner-open.svg` | Interface icon | GlyphCraft contributors | original, written as SVG for GlyphCraft | MIT OR Apache-2.0 |
| `assets/icons/corner-round.svg` | Interface icon | GlyphCraft contributors | original, written as SVG for GlyphCraft | MIT OR Apache-2.0 |
| `assets/icons/corner-sharp.svg` | Interface icon | GlyphCraft contributors | original, written as SVG for GlyphCraft | MIT OR Apache-2.0 |
| `assets/icons/corner-trap.svg` | Interface icon | GlyphCraft contributors | original, written as SVG for GlyphCraft | MIT OR Apache-2.0 |
| `assets/icons/cubic.svg` | Interface icon | GlyphCraft contributors | original, written as SVG for GlyphCraft | MIT OR Apache-2.0 |
| `assets/icons/curvature.svg` | Interface icon | GlyphCraft contributors | original, written as SVG for GlyphCraft | MIT OR Apache-2.0 |
| `assets/icons/cut-out.svg` | Interface icon | GlyphCraft contributors | original, written as SVG for GlyphCraft | MIT OR Apache-2.0 |
| `assets/icons/cut-shape.svg` | Interface icon | GlyphCraft contributors | original, written as SVG for GlyphCraft | MIT OR Apache-2.0 |
| `assets/icons/dark.svg` | Interface icon | GlyphCraft contributors | original, written as SVG for GlyphCraft | MIT OR Apache-2.0 |
| `assets/icons/decompose.svg` | Interface icon | GlyphCraft contributors | original, written as SVG for GlyphCraft | MIT OR Apache-2.0 |
| `assets/icons/diameter.svg` | Interface icon | GlyphCraft contributors | original, written as SVG for GlyphCraft | MIT OR Apache-2.0 |
| `assets/icons/dir-ccw.svg` | Interface icon | GlyphCraft contributors | original, written as SVG for GlyphCraft | MIT OR Apache-2.0 |
| `assets/icons/dir-cw.svg` | Interface icon | GlyphCraft contributors | original, written as SVG for GlyphCraft | MIT OR Apache-2.0 |
| `assets/icons/direction.svg` | Interface icon | GlyphCraft contributors | original, written as SVG for GlyphCraft | MIT OR Apache-2.0 |
| `assets/icons/direction-ttb.svg` | Interface icon | GlyphCraft contributors | original, written as SVG for GlyphCraft | MIT OR Apache-2.0 |
| `assets/icons/display.svg` | Interface icon | GlyphCraft contributors | original, written as SVG for GlyphCraft | MIT OR Apache-2.0 |
| `assets/icons/distribute-h.svg` | Interface icon | GlyphCraft contributors | original, written as SVG for GlyphCraft | MIT OR Apache-2.0 |
| `assets/icons/distribute-v.svg` | Interface icon | GlyphCraft contributors | original, written as SVG for GlyphCraft | MIT OR Apache-2.0 |
| `assets/icons/empty.svg` | Interface icon | GlyphCraft contributors | original, written as SVG for GlyphCraft | MIT OR Apache-2.0 |
| `assets/icons/error.svg` | Interface icon | GlyphCraft contributors | original, written as SVG for GlyphCraft | MIT OR Apache-2.0 |
| `assets/icons/exception.svg` | Interface icon | GlyphCraft contributors | original, written as SVG for GlyphCraft | MIT OR Apache-2.0 |
| `assets/icons/ends.svg` | Interface icon | GlyphCraft contributors | original, written as SVG for GlyphCraft | MIT OR Apache-2.0 |
| `assets/icons/expand.svg` | Interface icon | GlyphCraft contributors | original, written as SVG for GlyphCraft | MIT OR Apache-2.0 |
| `assets/icons/export.svg` | Interface icon | GlyphCraft contributors | original, written as SVG for GlyphCraft | MIT OR Apache-2.0 |
| `assets/icons/export-off.svg` | Interface icon | GlyphCraft contributors | original, written as SVG for GlyphCraft | MIT OR Apache-2.0 |
| `assets/icons/eye.svg` | Interface icon | DesignCraft contributors | DesignCraft commit 7676a8180a, unchanged | MIT OR Apache-2.0 |
| `assets/icons/eye-off.svg` | Interface icon | GlyphCraft contributors | original, written as SVG for GlyphCraft | MIT OR Apache-2.0 |
| `assets/icons/fill.svg` | Interface icon | GlyphCraft contributors | original, written as SVG for GlyphCraft | MIT OR Apache-2.0 |
| `assets/icons/filter.svg` | Interface icon | GlyphCraft contributors | original, written as SVG for GlyphCraft | MIT OR Apache-2.0 |
| `assets/icons/fit-all.svg` | Interface icon | GlyphCraft contributors | original, written as SVG for GlyphCraft | MIT OR Apache-2.0 |
| `assets/icons/fit-glyph.svg` | Interface icon | GlyphCraft contributors | original, written as SVG for GlyphCraft | MIT OR Apache-2.0 |
| `assets/icons/fit-line.svg` | Interface icon | GlyphCraft contributors | original, written as SVG for GlyphCraft | MIT OR Apache-2.0 |
| `assets/icons/fix.svg` | Interface icon | GlyphCraft contributors | original, written as SVG for GlyphCraft | MIT OR Apache-2.0 |
| `assets/icons/flip-horizontal.svg` | Interface icon | DesignCraft contributors | DesignCraft commit 7676a8180a, unchanged | MIT OR Apache-2.0 |
| `assets/icons/flip-vertical.svg` | Interface icon | DesignCraft contributors | DesignCraft commit 7676a8180a, unchanged | MIT OR Apache-2.0 |
| `assets/icons/folder.svg` | Interface icon | GlyphCraft contributors | original, written as SVG for GlyphCraft | MIT OR Apache-2.0 |
| `assets/icons/font-new.svg` | Interface icon | GlyphCraft contributors | original, written as SVG for GlyphCraft | MIT OR Apache-2.0 |
| `assets/icons/font-size.svg` | Interface icon | DesignCraft contributors | DesignCraft commit 7676a8180a, unchanged; its letters are Inter 4.001 outlines (OFL-1.1) | MIT OR Apache-2.0 |
| `assets/icons/globe.svg` | Interface icon | GlyphCraft contributors | Drawn for GlyphCraft | MIT OR Apache-2.0 |
| `assets/icons/glyphs-all.svg` | Interface icon | GlyphCraft contributors | original, written as SVG for GlyphCraft | MIT OR Apache-2.0 |
| `assets/icons/glyphs-selected.svg` | Interface icon | GlyphCraft contributors | original, written as SVG for GlyphCraft | MIT OR Apache-2.0 |
| `assets/icons/grid-snap.svg` | Interface icon | GlyphCraft contributors | original, written as SVG for GlyphCraft | MIT OR Apache-2.0 |
| `assets/icons/grip.svg` | Interface icon | GlyphCraft contributors | original, written as SVG for GlyphCraft | MIT OR Apache-2.0 |
| `assets/icons/guide.svg` | Interface icon | GlyphCraft contributors | original, written as SVG for GlyphCraft | MIT OR Apache-2.0 |
| `assets/icons/handle.svg` | Interface icon | GlyphCraft contributors | original, written as SVG for GlyphCraft | MIT OR Apache-2.0 |
| `assets/icons/handle-in.svg` | Interface icon | GlyphCraft contributors | original, written as SVG for GlyphCraft | MIT OR Apache-2.0 |
| `assets/icons/handle-out.svg` | Interface icon | GlyphCraft contributors | original, written as SVG for GlyphCraft | MIT OR Apache-2.0 |
| `assets/icons/heights.svg` | Interface icon | GlyphCraft contributors | original, written as SVG for GlyphCraft | MIT OR Apache-2.0 |
| `assets/icons/hint-ghost.svg` | Interface icon | GlyphCraft contributors | original, written as SVG for GlyphCraft | MIT OR Apache-2.0 |
| `assets/icons/hint-h.svg` | Interface icon | GlyphCraft contributors | original, written as SVG for GlyphCraft | MIT OR Apache-2.0 |
| `assets/icons/hint-v.svg` | Interface icon | GlyphCraft contributors | original, written as SVG for GlyphCraft | MIT OR Apache-2.0 |
| `assets/icons/hscale.svg` | Interface icon | DesignCraft contributors | DesignCraft commit 7676a8180a, unchanged; its letters are Inter 4.001 outlines (OFL-1.1) | MIT OR Apache-2.0 |
| `assets/icons/info.svg` | Interface icon | GlyphCraft contributors | original, written as SVG for GlyphCraft | MIT OR Apache-2.0 |
| `assets/icons/join.svg` | Interface icon | GlyphCraft contributors | original, written as SVG for GlyphCraft | MIT OR Apache-2.0 |
| `assets/icons/label.svg` | Interface icon, a color label | GlyphCraft contributors | original, written as SVG for GlyphCraft | MIT OR Apache-2.0 |
| `assets/icons/kern-groups.svg` | Interface icon, `@A` | Paul D. Hunt (Adobe) | the outlines of `@` and `A` of Source Sans 3 Semibold, [adobe-fonts/source-sans 3.052R](https://github.com/adobe-fonts/source-sans/releases/tag/3.052R), scaled and set close | OFL-1.1 |
| `assets/icons/kern-group.svg` | Interface icon | GlyphCraft contributors | original, written as SVG for GlyphCraft | MIT OR Apache-2.0 |
| `assets/icons/kern-group-left.svg` | Interface icon | GlyphCraft contributors | original, written as SVG for GlyphCraft | MIT OR Apache-2.0 |
| `assets/icons/kern-group-right.svg` | Interface icon | GlyphCraft contributors | original, written as SVG for GlyphCraft | MIT OR Apache-2.0 |
| `assets/icons/kerning.svg` | Interface icon | DesignCraft contributors | DesignCraft commit 7676a8180a, unchanged; its letters are Inter 4.001 outlines (OFL-1.1) | MIT OR Apache-2.0 |
| `assets/icons/language.svg` | Interface icon | GlyphCraft contributors | original, written as SVG for GlyphCraft | MIT OR Apache-2.0 |
| `assets/icons/layer-add.svg` | Interface icon | GlyphCraft contributors | original, written as SVG for GlyphCraft | MIT OR Apache-2.0 |
| `assets/icons/letter-behind.svg` | Interface icon | GlyphCraft contributors | original, written as SVG for GlyphCraft | MIT OR Apache-2.0 |
| `assets/icons/ligature.svg` | Interface icon | GlyphCraft contributors | original, written as SVG for GlyphCraft; its letters are Inter 4.001 outlines (OFL-1.1) | MIT OR Apache-2.0 |
| `assets/icons/line-add.svg` | Interface icon | GlyphCraft contributors | original, written as SVG for GlyphCraft | MIT OR Apache-2.0 |
| `assets/icons/line-spacing.svg` | Interface icon | GlyphCraft contributors | original, written as SVG for GlyphCraft | MIT OR Apache-2.0 |
| `assets/icons/link.svg` | Interface icon | DesignCraft contributors | DesignCraft commit 7676a8180a, unchanged | MIT OR Apache-2.0 |
| `assets/icons/link-broken.svg` | Interface icon | DesignCraft contributors | DesignCraft commit 7676a8180a, unchanged | MIT OR Apache-2.0 |
| `assets/icons/lock.svg` | Interface icon | DesignCraft contributors | DesignCraft commit 7676a8180a, unchanged | MIT OR Apache-2.0 |
| `assets/icons/lock-open.svg` | Interface icon | GlyphCraft contributors | original, written as SVG for GlyphCraft | MIT OR Apache-2.0 |
| `assets/icons/marks.svg` | Interface icon | GlyphCraft contributors | original, written as SVG for GlyphCraft; its letters are Inter 4.001 outlines (OFL-1.1) | MIT OR Apache-2.0 |
| `assets/icons/minus.svg` | Interface icon | GlyphCraft contributors | original, written as SVG for GlyphCraft | MIT OR Apache-2.0 |
| `assets/icons/more.svg` | Interface icon | DesignCraft contributors | DesignCraft commit 7676a8180a, unchanged | MIT OR Apache-2.0 |
| `assets/icons/move-down.svg` | Interface icon | GlyphCraft contributors | original, written as SVG for GlyphCraft | MIT OR Apache-2.0 |
| `assets/icons/move-left.svg` | Interface icon | GlyphCraft contributors | original, written as SVG for GlyphCraft | MIT OR Apache-2.0 |
| `assets/icons/chevrons-right.svg` | Interface icon | GlyphCraft contributors | original, written as SVG for GlyphCraft | MIT OR Apache-2.0 |
| `assets/icons/move-right.svg` | Interface icon | GlyphCraft contributors | original, written as SVG for GlyphCraft | MIT OR Apache-2.0 |
| `assets/icons/move-up.svg` | Interface icon | GlyphCraft contributors | original, written as SVG for GlyphCraft | MIT OR Apache-2.0 |
| `assets/icons/node-add.svg` | Interface icon | GlyphCraft contributors | original, written as SVG for GlyphCraft | MIT OR Apache-2.0 |
| `assets/icons/node-corner.svg` | Interface icon | GlyphCraft contributors | original, written as SVG for GlyphCraft | MIT OR Apache-2.0 |
| `assets/icons/node-curve-line.svg` | Interface icon | GlyphCraft contributors | original, written as SVG for GlyphCraft | MIT OR Apache-2.0 |
| `assets/icons/node-line-curve.svg` | Interface icon | GlyphCraft contributors | original, written as SVG for GlyphCraft | MIT OR Apache-2.0 |
| `assets/icons/node-loose.svg` | Interface icon | GlyphCraft contributors | original, written as SVG for GlyphCraft | MIT OR Apache-2.0 |
| `assets/icons/node-smooth.svg` | Interface icon | GlyphCraft contributors | original, written as SVG for GlyphCraft | MIT OR Apache-2.0 |
| `assets/icons/node-star.svg` | Interface icon | GlyphCraft contributors | original, written as SVG for GlyphCraft | MIT OR Apache-2.0 |
| `assets/icons/node-start.svg` | Interface icon | GlyphCraft contributors | original, written as SVG for GlyphCraft | MIT OR Apache-2.0 |
| `assets/icons/not-drawn.svg` | Interface icon | GlyphCraft contributors | original, written as SVG for GlyphCraft | MIT OR Apache-2.0 |
| `assets/icons/note-arrow.svg` | Interface icon | GlyphCraft contributors | original, written as SVG for GlyphCraft | MIT OR Apache-2.0 |
| `assets/icons/note-circle.svg` | Interface icon | GlyphCraft contributors | original, written as SVG for GlyphCraft | MIT OR Apache-2.0 |
| `assets/icons/note-select.svg` | Interface icon | GlyphCraft contributors | original, written as SVG for GlyphCraft | MIT OR Apache-2.0 |
| `assets/icons/numbers.svg` | Interface icon | GlyphCraft contributors | original, written as SVG for GlyphCraft | MIT OR Apache-2.0 |
| `assets/icons/objalign-bottom.svg` | Interface icon | DesignCraft contributors | DesignCraft commit 7676a8180a, unchanged | MIT OR Apache-2.0 |
| `assets/icons/objalign-hcenter.svg` | Interface icon | DesignCraft contributors | DesignCraft commit 7676a8180a, unchanged | MIT OR Apache-2.0 |
| `assets/icons/objalign-left.svg` | Interface icon | DesignCraft contributors | DesignCraft commit 7676a8180a, unchanged | MIT OR Apache-2.0 |
| `assets/icons/objalign-right.svg` | Interface icon | DesignCraft contributors | DesignCraft commit 7676a8180a, unchanged | MIT OR Apache-2.0 |
| `assets/icons/objalign-top.svg` | Interface icon | DesignCraft contributors | DesignCraft commit 7676a8180a, unchanged | MIT OR Apache-2.0 |
| `assets/icons/objalign-vcenter.svg` | Interface icon | DesignCraft contributors | DesignCraft commit 7676a8180a, unchanged | MIT OR Apache-2.0 |
| `assets/icons/one-width.svg` | Interface icon | GlyphCraft contributors | original, written as SVG for GlyphCraft | MIT OR Apache-2.0 |
| `assets/icons/opacity.svg` | Interface icon | GlyphCraft contributors | original, written as SVG for GlyphCraft | MIT OR Apache-2.0 |
| `assets/icons/open-glyph.svg` | Interface icon | GlyphCraft contributors | original, written as SVG for GlyphCraft | MIT OR Apache-2.0 |
| `assets/icons/origin-point.svg` | Interface icon | GlyphCraft contributors | original, written as SVG for GlyphCraft | MIT OR Apache-2.0 |
| `assets/icons/outline.svg` | Interface icon | GlyphCraft contributors | original, written as SVG for GlyphCraft | MIT OR Apache-2.0 |
| `assets/icons/pane-left.svg` | Interface icon | GlyphCraft contributors | original, written as SVG for GlyphCraft | MIT OR Apache-2.0 |
| `assets/icons/pane-right.svg` | Interface icon | GlyphCraft contributors | original, written as SVG for GlyphCraft | MIT OR Apache-2.0 |
| `assets/icons/panel-dimensions.svg` | Interface icon | GlyphCraft contributors | original, written as SVG for GlyphCraft | MIT OR Apache-2.0 |
| `assets/icons/panel-glyphs.svg` | Interface icon | DesignCraft contributors | DesignCraft commit 7676a8180a, unchanged | MIT OR Apache-2.0 |
| `assets/icons/panel-history.svg` | Interface icon | DesignCraft contributors | DesignCraft commit 7676a8180a, unchanged | MIT OR Apache-2.0 |
| `assets/icons/panel-layers.svg` | Interface icon | DesignCraft contributors | DesignCraft commit 7676a8180a, unchanged | MIT OR Apache-2.0 |
| `assets/icons/panel-properties.svg` | Interface icon | DesignCraft contributors | DesignCraft commit 7676a8180a, unchanged | MIT OR Apache-2.0 |
| `assets/icons/panel-swatches.svg` | Interface icon | DesignCraft contributors | DesignCraft commit 7676a8180a, unchanged | MIT OR Apache-2.0 |
| `assets/icons/panel-transform.svg` | Interface icon | DesignCraft contributors | DesignCraft commit 7676a8180a, unchanged | MIT OR Apache-2.0 |
| `assets/icons/panes.svg` | Interface icon | GlyphCraft contributors | original, written as SVG for GlyphCraft | MIT OR Apache-2.0 |
| `assets/icons/part.svg` | Interface icon | GlyphCraft contributors | original, written as SVG for GlyphCraft; its letters are Inter 4.001 outlines (OFL-1.1) | MIT OR Apache-2.0 |
| `assets/icons/part-add.svg` | Interface icon | GlyphCraft contributors | original, written as SVG for GlyphCraft; its letters are Inter 4.001 outlines (OFL-1.1) | MIT OR Apache-2.0 |
| `assets/icons/partly.svg` | Interface icon | GlyphCraft contributors | original, written as SVG for GlyphCraft | MIT OR Apache-2.0 |
| `assets/icons/path.svg` | Interface icon | GlyphCraft contributors | original, written as SVG for GlyphCraft | MIT OR Apache-2.0 |
| `assets/icons/path-join.svg` | Interface icon | GlyphCraft contributors | original, written as SVG for GlyphCraft | MIT OR Apache-2.0 |
| `assets/icons/path-open.svg` | Interface icon | GlyphCraft contributors | original, written as SVG for GlyphCraft | MIT OR Apache-2.0 |
| `assets/icons/pdir-ltr.svg` | Interface icon | DesignCraft contributors | DesignCraft commit 7676a8180a, unchanged; its letters are Inter 4.001 outlines (OFL-1.1) | MIT OR Apache-2.0 |
| `assets/icons/pdir-rtl.svg` | Interface icon | DesignCraft contributors | DesignCraft commit 7676a8180a, unchanged; its letters are Inter 4.001 outlines (OFL-1.1) | MIT OR Apache-2.0 |
| `assets/icons/pf-add.svg` | Interface icon | DesignCraft contributors | DesignCraft commit 7676a8180a, unchanged | MIT OR Apache-2.0 |
| `assets/icons/pf-exclude.svg` | Interface icon | GlyphCraft contributors | original, written as SVG for GlyphCraft | MIT OR Apache-2.0 |
| `assets/icons/pf-intersect.svg` | Interface icon | DesignCraft contributors | DesignCraft commit 7676a8180a, unchanged | MIT OR Apache-2.0 |
| `assets/icons/pf-subtract.svg` | Interface icon | DesignCraft contributors | DesignCraft commit 7676a8180a, unchanged | MIT OR Apache-2.0 |
| `assets/icons/picture.svg` | Interface icon | GlyphCraft contributors | original, written as SVG for GlyphCraft | MIT OR Apache-2.0 |
| `assets/icons/pixels.svg` | Interface icon | GlyphCraft contributors | original, written as SVG for GlyphCraft | MIT OR Apache-2.0 |
| `assets/icons/play.svg` | Interface icon | GlyphCraft contributors | original, written as SVG for GlyphCraft | MIT OR Apache-2.0 |
| `assets/icons/plus.svg` | Interface icon | DesignCraft contributors | DesignCraft commit 7676a8180a, unchanged | MIT OR Apache-2.0 |
| `assets/icons/pop-out.svg` | Interface icon | GlyphCraft contributors | Drawn for GlyphCraft | MIT OR Apache-2.0 |
| `assets/icons/preview.svg` | Interface icon | GlyphCraft contributors | original, written as SVG for GlyphCraft | MIT OR Apache-2.0 |
| `assets/icons/print.svg` | Interface icon | GlyphCraft contributors | original, written as SVG for GlyphCraft | MIT OR Apache-2.0 |
| `assets/icons/quadratic.svg` | Interface icon | GlyphCraft contributors | original, written as SVG for GlyphCraft | MIT OR Apache-2.0 |
| `assets/icons/range.svg` | Interface icon | GlyphCraft contributors | original, written as SVG for GlyphCraft | MIT OR Apache-2.0 |
| `assets/icons/redo.svg` | Interface icon | GlyphCraft contributors | original, written as SVG for GlyphCraft | MIT OR Apache-2.0 |
| `assets/icons/refresh.svg` | Interface icon | GlyphCraft contributors | original, written as SVG for GlyphCraft | MIT OR Apache-2.0 |
| `assets/icons/reset.svg` | Interface icon | GlyphCraft contributors | original, written as SVG for GlyphCraft | MIT OR Apache-2.0 |
| `assets/icons/rotate-ccw.svg` | Interface icon | GlyphCraft contributors | original, written as SVG for GlyphCraft | MIT OR Apache-2.0 |
| `assets/icons/rotate-clockwise.svg` | Interface icon | DesignCraft contributors | DesignCraft commit 7676a8180a, unchanged | MIT OR Apache-2.0 |
| `assets/icons/rotate-cw.svg` | Interface icon | GlyphCraft contributors | original, written as SVG for GlyphCraft | MIT OR Apache-2.0 |
| `assets/icons/save.svg` | Interface icon | GlyphCraft contributors | original, written as SVG for GlyphCraft | MIT OR Apache-2.0 |
| `assets/icons/scale-down.svg` | Interface icon | GlyphCraft contributors | original, written as SVG for GlyphCraft | MIT OR Apache-2.0 |
| `assets/icons/scale-up.svg` | Interface icon | GlyphCraft contributors | original, written as SVG for GlyphCraft | MIT OR Apache-2.0 |
| `assets/icons/screen.svg` | Interface icon | GlyphCraft contributors | original, written as SVG for GlyphCraft | MIT OR Apache-2.0 |
| `assets/icons/script.svg` | Interface icon | GlyphCraft contributors | original, written as SVG for GlyphCraft | MIT OR Apache-2.0 |
| `assets/icons/search.svg` | Interface icon | DesignCraft contributors | DesignCraft commit 7676a8180a, unchanged | MIT OR Apache-2.0 |
| `assets/icons/segment-curve.svg` | Interface icon | GlyphCraft contributors | original, written as SVG for GlyphCraft | MIT OR Apache-2.0 |
| `assets/icons/segment-line.svg` | Interface icon | GlyphCraft contributors | original, written as SVG for GlyphCraft | MIT OR Apache-2.0 |
| `assets/icons/serif-x.svg` | Interface icon | GlyphCraft contributors | original, written as SVG for GlyphCraft | MIT OR Apache-2.0 |
| `assets/icons/serif-y.svg` | Interface icon | GlyphCraft contributors | original, written as SVG for GlyphCraft | MIT OR Apache-2.0 |
| `assets/icons/set.svg` | Interface icon | GlyphCraft contributors | original, written as SVG for GlyphCraft | MIT OR Apache-2.0 |
| `assets/icons/settings.svg` | Interface icon | GlyphCraft contributors | original, written as SVG for GlyphCraft | MIT OR Apache-2.0 |
| `assets/icons/setup.svg` | Interface icon | GlyphCraft contributors | original, written as SVG for GlyphCraft | MIT OR Apache-2.0 |
| `assets/icons/shadow-cut.svg` | Interface icon | GlyphCraft contributors | original, written as SVG for GlyphCraft | MIT OR Apache-2.0 |
| `assets/icons/shadow-filled.svg` | Interface icon | GlyphCraft contributors | original, written as SVG for GlyphCraft | MIT OR Apache-2.0 |
| `assets/icons/shapes.svg` | Interface icon | GlyphCraft contributors | original, written as SVG for GlyphCraft | MIT OR Apache-2.0 |
| `assets/icons/side-bottom.svg` | Interface icon | GlyphCraft contributors | original, written as SVG for GlyphCraft | MIT OR Apache-2.0 |
| `assets/icons/side-left.svg` | Interface icon | GlyphCraft contributors | original, written as SVG for GlyphCraft | MIT OR Apache-2.0 |
| `assets/icons/side-right.svg` | Interface icon | GlyphCraft contributors | original, written as SVG for GlyphCraft | MIT OR Apache-2.0 |
| `assets/icons/side-top.svg` | Interface icon | GlyphCraft contributors | original, written as SVG for GlyphCraft | MIT OR Apache-2.0 |
| `assets/icons/sides.svg` | Interface icon | GlyphCraft contributors | original, written as SVG for GlyphCraft | MIT OR Apache-2.0 |
| `assets/icons/similar.svg` | Interface icon | GlyphCraft contributors | original, written as SVG for GlyphCraft | MIT OR Apache-2.0 |
| `assets/icons/size-x.svg` | Interface icon | GlyphCraft contributors | original, written as SVG for GlyphCraft | MIT OR Apache-2.0 |
| `assets/icons/size-y.svg` | Interface icon | GlyphCraft contributors | original, written as SVG for GlyphCraft | MIT OR Apache-2.0 |
| `assets/icons/skew.svg` | Interface icon | DesignCraft contributors | DesignCraft commit 7676a8180a, unchanged; its letters are Inter 4.001 outlines (OFL-1.1) | MIT OR Apache-2.0 |
| `assets/icons/slant-down.svg` | Interface icon | GlyphCraft contributors | original, written as SVG for GlyphCraft | MIT OR Apache-2.0 |
| `assets/icons/slant-left.svg` | Interface icon | GlyphCraft contributors | original, written as SVG for GlyphCraft | MIT OR Apache-2.0 |
| `assets/icons/slant-right.svg` | Interface icon | GlyphCraft contributors | original, written as SVG for GlyphCraft | MIT OR Apache-2.0 |
| `assets/icons/slant-up.svg` | Interface icon | GlyphCraft contributors | original, written as SVG for GlyphCraft | MIT OR Apache-2.0 |
| `assets/icons/small-caps.svg` | Interface icon | DesignCraft contributors | DesignCraft commit 7676a8180a, unchanged; its letters are Inter 4.001 outlines (OFL-1.1) | MIT OR Apache-2.0 |
| `assets/icons/small-figures.svg` | Interface icon | GlyphCraft contributors | original, written as SVG for GlyphCraft; its letters are Inter 4.001 outlines (OFL-1.1) | MIT OR Apache-2.0 |
| `assets/icons/sort.svg` | Interface icon | GlyphCraft contributors | original, written as SVG for GlyphCraft | MIT OR Apache-2.0 |
| `assets/icons/stem-horizontal.svg` | Interface icon | GlyphCraft contributors | original, written as SVG for GlyphCraft | MIT OR Apache-2.0 |
| `assets/icons/stem-vertical.svg` | Interface icon | GlyphCraft contributors | original, written as SVG for GlyphCraft | MIT OR Apache-2.0 |
| `assets/icons/stems.svg` | Interface icon | GlyphCraft contributors | original, written as SVG for GlyphCraft | MIT OR Apache-2.0 |
| `assets/icons/stroke-center.svg` | Interface icon | GlyphCraft contributors | original, written as SVG for GlyphCraft | MIT OR Apache-2.0 |
| `assets/icons/stroke-left.svg` | Interface icon | GlyphCraft contributors | original, written as SVG for GlyphCraft | MIT OR Apache-2.0 |
| `assets/icons/stroke-right.svg` | Interface icon | GlyphCraft contributors | original, written as SVG for GlyphCraft | MIT OR Apache-2.0 |
| `assets/icons/stroke-width.svg` | Interface icon | GlyphCraft contributors | original, written as SVG for GlyphCraft | MIT OR Apache-2.0 |
| `assets/icons/swap.svg` | Interface icon | DesignCraft contributors | DesignCraft commit 7676a8180a, unchanged | MIT OR Apache-2.0 |
| `assets/icons/swap-code.svg` | Interface icon | GlyphCraft contributors | original, written as SVG for GlyphCraft | MIT OR Apache-2.0 |
| `assets/icons/swatches.svg` | Interface icon | GlyphCraft contributors | original, written as SVG for GlyphCraft | MIT OR Apache-2.0 |
| `assets/icons/tag.svg` | Interface icon | GlyphCraft contributors | original, written as SVG for GlyphCraft | MIT OR Apache-2.0 |
| `assets/icons/tip-round.svg` | Interface icon | GlyphCraft contributors | original, written as SVG for GlyphCraft | MIT OR Apache-2.0 |
| `assets/icons/tip-square.svg` | Interface icon | GlyphCraft contributors | original, written as SVG for GlyphCraft | MIT OR Apache-2.0 |
| `assets/icons/tool-convert.svg` | Interface icon | GlyphCraft contributors | original, written as SVG for GlyphCraft | MIT OR Apache-2.0 |
| `assets/icons/tool-ellipse.svg` | Interface icon | DesignCraft contributors | DesignCraft commit 7676a8180a, unchanged | MIT OR Apache-2.0 |
| `assets/icons/tool-erase.svg` | Interface icon | DesignCraft contributors | DesignCraft commit 7676a8180a, unchanged | MIT OR Apache-2.0 |
| `assets/icons/tool-hand.svg` | Interface icon | DesignCraft contributors | DesignCraft commit 7676a8180a, unchanged; proportions after the hands of Phosphor and Tabler (MIT), no path data copied | MIT OR Apache-2.0 |
| `assets/icons/tool-hint.svg` | Interface icon | GlyphCraft contributors | original, written as SVG for GlyphCraft | MIT OR Apache-2.0 |
| `assets/icons/tool-hoi.svg` | Interface icon | GlyphCraft contributors | original, written as SVG for GlyphCraft | MIT OR Apache-2.0 |
| `assets/icons/tool-knife.svg` | Interface icon | GlyphCraft contributors | original, written as SVG for GlyphCraft | MIT OR Apache-2.0 |
| `assets/icons/tool-lasso.svg` | Interface icon | GlyphCraft contributors | original, written as SVG for GlyphCraft | MIT OR Apache-2.0 |
| `assets/icons/tool-magnet.svg` | Interface icon | GlyphCraft contributors | original, written as SVG for GlyphCraft | MIT OR Apache-2.0 |
| `assets/icons/tool-measure.svg` | Interface icon | DesignCraft contributors | DesignCraft commit 7676a8180a, unchanged | MIT OR Apache-2.0 |
| `assets/icons/tool-note.svg` | Interface icon | DesignCraft contributors | DesignCraft commit 7676a8180a, unchanged | MIT OR Apache-2.0 |
| `assets/icons/tool-pen.svg` | Interface icon | DesignCraft contributors | DesignCraft commit 7676a8180a, unchanged | MIT OR Apache-2.0 |
| `assets/icons/tool-pencil.svg` | Interface icon | DesignCraft contributors | DesignCraft commit 7676a8180a, unchanged | MIT OR Apache-2.0 |
| `assets/icons/tool-pixel.svg` | Interface icon | GlyphCraft contributors | original, written as SVG for GlyphCraft | MIT OR Apache-2.0 |
| `assets/icons/tool-rapid.svg` | Interface icon | GlyphCraft contributors | original, written as SVG for GlyphCraft | MIT OR Apache-2.0 |
| `assets/icons/tool-rect.svg` | Interface icon | DesignCraft contributors | DesignCraft commit 7676a8180a, unchanged | MIT OR Apache-2.0 |
| `assets/icons/tool-rotate.svg` | Interface icon | DesignCraft contributors | DesignCraft commit 7676a8180a, unchanged | MIT OR Apache-2.0 |
| `assets/icons/tool-scale.svg` | Interface icon | DesignCraft contributors | DesignCraft commit 7676a8180a, unchanged | MIT OR Apache-2.0 |
| `assets/icons/tool-select-weights.svg` | Interface icon | GlyphCraft contributors | original, written as SVG for GlyphCraft | MIT OR Apache-2.0 |
| `assets/icons/tool-selection.svg` | Interface icon | DesignCraft contributors; GlyphCraft contributors | DesignCraft commit 7676a8180a, the arrow filled with the ink | MIT OR Apache-2.0 |
| `assets/icons/tool-spiro.svg` | Interface icon | GlyphCraft contributors | original, written as SVG for GlyphCraft | MIT OR Apache-2.0 |
| `assets/icons/tool-type.svg` | Interface icon | DesignCraft contributors | DesignCraft commit 7676a8180a, unchanged; its letters are Inter 4.001 outlines (OFL-1.1) | MIT OR Apache-2.0 |
| `assets/icons/tool-type-vertical.svg` | Interface icon | DesignCraft contributors | DesignCraft commit 7676a8180a, unchanged; its letters are Inter 4.001 outlines (OFL-1.1) | MIT OR Apache-2.0 |
| `assets/icons/tool-zoom.svg` | Interface icon | DesignCraft contributors | DesignCraft commit 7676a8180a, unchanged | MIT OR Apache-2.0 |
| `assets/icons/transform.svg` | Interface icon | GlyphCraft contributors | original, written as SVG for GlyphCraft | MIT OR Apache-2.0 |
| `assets/icons/trash.svg` | Interface icon | DesignCraft contributors | DesignCraft commit 7676a8180a, unchanged | MIT OR Apache-2.0 |
| `assets/icons/undo.svg` | Interface icon | GlyphCraft contributors | original, written as SVG for GlyphCraft | MIT OR Apache-2.0 |
| `assets/icons/unicode.svg` | Interface icon | GlyphCraft contributors | original, written as SVG for GlyphCraft | MIT OR Apache-2.0 |
| `assets/icons/upside-down.svg` | Interface icon | GlyphCraft contributors | original, written as SVG for GlyphCraft | MIT OR Apache-2.0 |
| `assets/icons/version.svg` | Interface icon | GlyphCraft contributors | original, written as SVG for GlyphCraft | MIT OR Apache-2.0 |
| `assets/icons/version-add.svg` | Interface icon | GlyphCraft contributors | original, written as SVG for GlyphCraft | MIT OR Apache-2.0 |
| `assets/icons/view-grid.svg` | Interface icon | GlyphCraft contributors | original, written as SVG for GlyphCraft | MIT OR Apache-2.0 |
| `assets/icons/view-lines.svg` | Interface icon | GlyphCraft contributors | original, written as SVG for GlyphCraft | MIT OR Apache-2.0 |
| `assets/icons/view-list.svg` | Interface icon | GlyphCraft contributors | original, written as SVG for GlyphCraft | MIT OR Apache-2.0 |
| `assets/icons/view-one.svg` | Interface icon | GlyphCraft contributors | original, written as SVG for GlyphCraft | MIT OR Apache-2.0 |
| `assets/icons/view-table.svg` | Interface icon | GlyphCraft contributors | original, written as SVG for GlyphCraft | MIT OR Apache-2.0 |
| `assets/icons/warning.svg` | Interface icon | GlyphCraft contributors | original, written as SVG for GlyphCraft | MIT OR Apache-2.0 |
| `assets/icons/weights.svg` | Interface icon | GlyphCraft contributors | original, written as SVG for GlyphCraft | MIT OR Apache-2.0 |
| `assets/icons/weights-behind.svg` | Interface icon | GlyphCraft contributors | original, written as SVG for GlyphCraft | MIT OR Apache-2.0 |
| `assets/icons/x-height.svg` | Interface icon | GlyphCraft contributors | original, written as SVG for GlyphCraft | MIT OR Apache-2.0 |
| `assets/icons/zoom-out.svg` | Interface icon | GlyphCraft contributors | original, written as SVG for GlyphCraft | MIT OR Apache-2.0 |
