# Add Glyphs

**Glyph > Add Glyphs…**

<img src="pictures/menu-glyph-add-glyphs.png" width="520" alt="Add Glyphs">

Separate items with spaces or line breaks.

| To add | Type | You get |
|---|---|---|
| A glyph by its name | `adieresis`, `a.sc` | *ä*, a small capital *a* |
| Characters | `ä`, `đẹp` | one glyph, three glyphs |
| A letter with marks | `a̍` | `a_verticallineabovecomb`, built from *a* and the mark |
| A character code | `U+00E4`, `uni00E4`, `0xE4`, `1E55` | *ä*, *ä*, *ä*, *ṕ* |
| A range | `a:z`, `uni0410:uni044F` | *a* to *z*, *А* to *я* |

A plain word such as `abc` is one name, not three letters.

## Recipes {#recipes}

A recipe builds a glyph from parts. The name after `=` can be left out.

| Type | You get |
|---|---|
| `a+acutecomb` | `aacute` |
| `a+030D`, `a+uni030D` | `a_verticallineabovecomb` |
| `a.sc+acutecomb` | `aacute.sc` |
| `f+b` | `f_b` |
| `x+acutecomb=xacute` | `xacute` |
| `d+ezh.connect=dezh` | `dezh`, with the two letters side by side |
| `Eth=Dtail` | `Dtail`, a copy of *Eth* as a component |

- A part is a glyph name, a character or a code.
- Small and capital letters in a code mean the same: `030d`, `uni030d`.
- Don't write `U+` in a recipe: `U+030D` could also mean *U* plus a mark.
- A missing mark is added to the font.
