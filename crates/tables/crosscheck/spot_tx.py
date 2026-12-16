"""Compare the spot listings and the CFF literal view of `glyphcraft-cli dump` with AFDKO.

    python -I spot_tx.py GLYPHCRAFT_CLI SPOT TX FONT... [--show N]
    python -I spot_tx.py --build-test-cff OUT.cff
    python -I spot_tx.py --build-test-cff2 OUT.otf
    python -I spot_tx.py --listings GLYPHCRAFT_CLI SPOT TX TTX FONT... [--show N]

For each font and each listing the font has the table for, the script runs
`spot -ngid -t TAG=LEVEL FONT` (or `tx -dcf [-0|-1] [-b] [-g 0-3] FONT` for CFF and CFF2) and
`glyphcraft-cli dump FONT -t TAG=VIEW --format text [options]`, and prints one line per
case: `equal` or `different` with the first differing line. The last line gives the counts.

`--listings` compares the readable listings instead: `glyphs list` with `spot -ngid -n` (the
`[GID]=<NAME>` items, which spot prints on one line and GlyphCraft wraps), `glyphs list
--one-per-line` with `spot -ngid -nc` (lines), `glyphs list --columns gid,name,unicodes` with
the standard output of `tx -dump -4` (lines), and the (tag, checksum, offset, length) records of
`tables list` with those of `spot -T` and `ttx -l` (sets, since GlyphCraft lists the tables in
file order). Collections are left out of the table listings.

`--build-test-cff` writes the CFF table of the `cff_literal_view_writes_as_tx_does` test as a
bare CFF file, to run `tx -dcf` on it; `--build-test-cff2` writes the CFF2 table of
`cff2_literal_view_writes_as_tx_does` in an OpenType font.

Expected differences: fonts whose glyphs have no names in `post` or CFF (spot prints glyph
indices, GlyphCraft the names fontTools makes up); `kern` format 0 subtables with a sentinel
pair (spot prints it); spot warnings, which go to standard output in some listings; listings
spot crashes on before it flushes its output (some `kern` and `BASE` tables), which print
nothing from spot unless its standard output is unbuffered (`stdbuf -o0`).
"""

import subprocess
import sys

# (tag, view, spot level, extra glyphcraft-cli options)
SPOT = [
    ("cmap", "hex-gid", "5", []),
    ("cmap", "dec-gid", "6", []),
    ("cmap", "hex-name", "7", []),
    ("cmap", "dec-name", "8", []),
    ("cmap", "summary", "11", []),
    ("hmtx", "advances", "5", []),
    ("hmtx", "advances", "6", ["--units", "1000"]),
    ("hmtx", "advances-lsb", "7", []),
    ("hmtx", "advances-lsb", "8", ["--units", "1000"]),
    ("name", "raw", "2", []),
    ("name", "lines", "3", []),
    ("name", "described", "4", []),
    ("GSUB", "features", "5", []),
    ("GPOS", "features", "5", []),
    ("glyf", "points", "5", []),
    ("VORG", "names", "4", []),
    ("kern", "headers", "2", []),
    ("kern", "indices", "3", []),
    ("kern", "names", "4", []),
    ("kern", "pairs", "5", []),
    ("BASE", "list", "4", []),
    ("BASE", "friendly", "5", []),
    ("GPOS", "pairs", "6", []),
]

# (tx options, glyphcraft-cli options)
TX = [
    ([], []),
    (["-0"], ["--cff-level", "offsets"]),
    (["-1"], ["--cff-level", "bytes"]),
    (["-b", "-T", "tCc"], ["--no-wrap", "--cff-parts", "tCc"]),
    (["-g", "0-3"], ["--glyphs", "0-3"]),
]


def run(cmd):
    p = subprocess.run(cmd, capture_output=True)
    return p.returncode, p.stdout.decode("latin-1")


def tables(path):
    data = open(path, "rb").read()
    start = 0
    if data[:4] == b"ttcf":
        start = int.from_bytes(data[12:16], "big")
    count = int.from_bytes(data[start + 4:start + 6], "big")
    return {data[start + 12 + 16 * i:start + 16 + 16 * i].decode("latin-1") for i in range(count)}


def compare(name, ours, theirs, show, counts):
    if ours == theirs:
        counts["equal"] += 1
        print(f"equal      {name}")
        return
    counts["different"] += 1
    a, b = ours.splitlines(), theirs.splitlines()
    for i in range(max(len(a), len(b))):
        x = a[i] if i < len(a) else "<end>"
        y = b[i] if i < len(b) else "<end>"
        if x != y:
            print(f"different  {name}: line {i + 1}\n  ours:   {x[:show]}\n  theirs: {y[:show]}")
            break


def build_test_cff(out):
    def index(items):
        if not items:
            return bytes([0, 0])
        offs = [1]
        for it in items:
            offs.append(offs[-1] + len(it))
        return bytes([0, len(items), 1]) + bytes(offs) + b"".join(items)

    def i32(v):
        return bytes([29]) + v.to_bytes(4, "big")

    g0 = bytes([248, 136, 14])
    g1 = bytes([248, 236, 139, 189, 18, 239, 189, 19, 0xC0, 149, 159, 21, 32, 10, 14])
    subr = bytes([255, 0, 1, 0x80, 0, 139, 5, 11])
    private = bytes([30, 0x0A, 0x03, 0x96, 0x25, 0xFF, 12, 9, 149, 19])
    top = bytes([139, 139, 248, 236, 249, 80, 5]) + i32(45) + bytes([15]) + i32(48) + bytes([17, 149]) + i32(72) + bytes([18])
    data = bytes([1, 0, 4, 1]) + index([b"T"]) + index([top]) + index([]) + index([])
    data += bytes([0, 0, 34]) + index([g0, g1]) + private + index([subr])
    open(out, "wb").write(data)


def build_test_cff2(out):
    """The CFF2 table of `cff2_literal_view_writes_as_tx_does` in an OpenType font, with the
    glyph names .notdef, A and B in `post`. Prints where the table starts in the file."""
    from fontTools.fontBuilder import FontBuilder
    from fontTools.ttLib.tables.DefaultTable import DefaultTable

    def index(items):
        offs = [1]
        for it in items:
            offs.append(offs[-1] + len(it))
        return len(items).to_bytes(4, "big") + bytes([1]) + bytes(offs) + b"".join(items)

    def i32(v):
        return bytes([29]) + v.to_bytes(4, "big")

    def u16(v):
        return (v & 0xFFFF).to_bytes(2, "big")

    gsubr = bytes([139, 109, 5])
    g0 = bytes([139, 139, 21])
    g1 = bytes([239, 189, 159, 134, 149, 136, 141, 16, 18, 19, 0x80, 149, 159, 21, 32, 10, 32, 29])
    g2 = bytes([139, 15, 169, 179, 21, 189, 144, 137, 140, 16, 139, 5])
    lsubr = bytes([159, 142, 140, 140, 16, 139, 5])
    private0 = bytes([189, 149, 135, 140, 23, 10, 147, 19])
    private1 = bytes([139, 22, 119, 139, 6])
    fd_select = bytes([3]) + u16(2) + u16(0) + bytes([0]) + u16(2) + bytes([1]) + u16(3)
    regions = u16(1) + u16(2) + u16(0) + u16(0x4000) + u16(0x4000) + u16(0xC000) + u16(0xC000) + u16(0)
    ivd = u16(1) + u16(1) + u16(2) + u16(0) + u16(1) + u16(-300) + bytes([0xFB])
    ivs = u16(1) + (12).to_bytes(4, "big") + u16(1) + (12 + len(regions)).to_bytes(4, "big") + regions + ivd
    var_store = u16(len(ivs)) + ivs
    top_len = 26
    gsubrs_at = 5 + top_len
    fd_select_at = gsubrs_at + len(index([gsubr]))
    var_store_at = fd_select_at + len(fd_select)
    fd_array_at = var_store_at + len(var_store)
    charstrings_at = fd_array_at + len(index([bytes(11), bytes(11)]))
    private0_at = charstrings_at + len(index([g0, g1, g2]))
    private1_at = private0_at + len(private0) + len(index([lsubr]))
    top = i32(charstrings_at) + bytes([17]) + i32(fd_array_at) + bytes([12, 36]) + i32(fd_select_at) + bytes([12, 37])
    top += i32(var_store_at) + bytes([24])
    assert len(top) == top_len
    fds = [i32(len(private0)) + i32(private0_at) + bytes([18]), i32(len(private1)) + i32(private1_at) + bytes([18])]
    data = bytes([2, 0, 5]) + u16(top_len) + top + index([gsubr]) + fd_select + var_store + index(fds)
    data += index([g0, g1, g2]) + private0 + index([lsubr]) + private1
    names = [".notdef", "A", "B"]
    fb = FontBuilder(1000, isTTF=False)
    fb.font.recalcBBoxes = False
    fb.setupGlyphOrder(names)
    fb.setupHorizontalMetrics({n: (500, 0) for n in names})
    fb.setupHorizontalHeader()
    table = DefaultTable("CFF2")
    table.data = data
    fb.font["CFF2"] = table
    fb.font.sfntVersion = "OTTO"
    fb.setupPost()
    fb.setupMaxp()
    fb.save(out)
    raw = open(out, "rb").read()
    count = int.from_bytes(raw[4:6], "big")
    for i in range(count):
        rec = raw[12 + 16 * i:28 + 16 * i]
        if rec[:4] == b"CFF2":
            print(f"CFF2 at {int.from_bytes(rec[8:12], 'big'):#x}, {len(data)} bytes")


def records_spot(text):
    out = set()
    for line in text.splitlines():
        if line.startswith("[") and "={'" in line:
            tag, checksum, offset, length = line.split("={", 1)[1].rstrip("}").split(",")
            out.add((tag.strip("'").strip(), checksum.lower(), int(offset, 16), int(length, 16)))
    return out


def records_ttx(text):
    out = set()
    for line in text.splitlines():
        words = line.split()
        if len(words) >= 4 and words[1].startswith("0x"):
            tag, checksum, length, offset = words[:4]
            out.add((tag, checksum[2:].lower(), int(offset), int(length)))
    return out


def listings(argv, show):
    cli, spot, tx, ttx, fonts = argv[0], argv[1], argv[2], argv[3], argv[4:]
    counts = {"equal": 0, "different": 0, "failed": 0}

    def case(name, reference, ours, shape):
        code_a, theirs = run(reference)
        code_b, mine = run(ours)
        if code_a != 0 or code_b != 0:
            counts["failed"] += 1
            print(f"failed     {name}: reference {code_a}, ours {code_b}")
            return
        a, b = shape(mine), shape(theirs)
        if a == b:
            counts["equal"] += 1
            print(f"equal      {name}")
        elif isinstance(a, set):
            counts["different"] += 1
            print(f"different  {name}: ours only {sorted(a - b)[:3]}, theirs only {sorted(b - a)[:3]}"[:show])
        else:
            compare(name, "\n".join(a), "\n".join(b), show, counts)

    def items(text):
        return [w for line in text.splitlines()[1:] for w in line.split()]

    def lines(text):
        return [line.rstrip() for line in text.rstrip("\n").splitlines()]

    for font in fonts:
        glyphs = [cli, "glyphs", "list", font]
        case(f"{font} spot -n", [spot, "-ngid", "-n", font], glyphs, items)
        case(f"{font} spot -nc", [spot, "-ngid", "-nc", font], glyphs + ["--one-per-line"], lines)
        case(f"{font} tx -dump -4", [tx, "-dump", "-4", font], glyphs + ["--columns", "gid,name,unicodes"], lines)
        if open(font, "rb").read(4) == b"ttcf":
            continue
        case(f"{font} spot -T", [spot, "-T", font], [cli, "tables", "list", font], lambda t: records_spot(t) or records_ttx(t))
        case(f"{font} ttx -l", [ttx, "-l", font], [cli, "tables", "list", font], records_ttx)
    print(f"{counts['equal']} equal, {counts['different']} different, {counts['failed']} failed")
    return 1 if counts["different"] or counts["failed"] else 0


def main(argv):
    show = 160
    if "--show" in argv:
        i = argv.index("--show")
        show = int(argv[i + 1])
        del argv[i:i + 2]
    if argv[:1] == ["--listings"]:
        return listings(argv[1:], show)
    if argv[:1] == ["--build-test-cff"]:
        build_test_cff(argv[1])
        return 0
    if argv[:1] == ["--build-test-cff2"]:
        build_test_cff2(argv[1])
        return 0
    cli, spot, tx, fonts = argv[0], argv[1], argv[2], argv[3:]
    counts = {"equal": 0, "different": 0, "failed": 0}
    for font in fonts:
        present = tables(font)
        cases = [(f"{t}={v}{' ' + ' '.join(o) if o else ''}", [spot, "-ngid", f"-t{t}={lvl}", font], ["-t", f"{t}={v}"] + o)
                 for t, v, lvl, o in SPOT if t in present]
        for tag in ("CFF", "CFF2"):
            if tag.ljust(4) in present:
                cases += [(f"{tag}=literal {' '.join(o)}", [tx, "-dcf"] + t + [font], ["-t", f"{tag}=literal"] + o) for t, o in TX]
        for name, reference, ours in cases:
            code_a, theirs = run(reference)
            code_b, mine = run([cli, "dump", font, "--format", "text"] + ours)
            if code_a != 0 or code_b != 0:
                counts["failed"] += 1
                print(f"failed     {font} {name}: reference {code_a}, ours {code_b}")
                continue
            compare(f"{font} {name}", mine.rstrip("\n"), theirs.rstrip("\n"), show, counts)
    print(f"{counts['equal']} equal, {counts['different']} different, {counts['failed']} failed")
    return 1 if counts["different"] or counts["failed"] else 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
