"""Causes of the on-curve count differences between `cargo xtask overlap --editor --dump` and
skia-pathops. Run locally; not part of the gate.

Reads OUT/layers.jsonl and OUT/ours.jsonl, which the xtask writes, and OUT/union.jsonl,
OUT/difference.jsonl and OUT/intersection.jsonl from reference.py. For every result whose
on-curve count differs from the reference's, it names each point that only one side has:

- "ref: splits a curve" or "ref: point on our straight line": the reference has a point inside
  one of our segments, so the outlines agree there and only the reference splits the segment
  ("ref start" when skia starts its contour there, "input node" when an input contour had a node
  there).
- "ours: point on ref straight line (drawn node)": a node the designer drew on a straight line,
  which Remove Overlap keeps.
- "ref: a contour under 4 u² ours rounds away", "ref: a segment under 0.75 units": pieces smaller
  than the grid, which the editor's results lose when rounded.
- "point not on our outline" / "not on ref outline": a real difference in shape; look at these.

Usage (with a Python that has fontTools):

    python -I crates/pathops/crosscheck/classify.py OUT
"""
import json, sys, math, collections
from fontTools.svgLib.path import parse_path
from fontTools.pens.recordingPen import RecordingPen

if len(sys.argv) != 2:
    sys.exit("usage: classify.py OUT")
O = sys.argv[1]
TOL = 0.75

def contours(d):
    pen = RecordingPen(); parse_path(d, pen)
    out = []; cur = None; start = None; last = None
    for op, args in pen.value:
        if op == 'moveTo':
            cur = {'start': args[0], 'segs': []}; out.append(cur); last = args[0]; start = args[0]
        elif op in ('lineTo', 'qCurveTo', 'curveTo'):
            if op == 'qCurveTo' and len(args) > 2:  # implied points
                pts = list(args); p0 = last
                for i in range(len(pts) - 2):
                    mid = ((pts[i][0] + pts[i+1][0]) / 2, (pts[i][1] + pts[i+1][1]) / 2)
                    cur['segs'].append(('q', p0, (pts[i],), mid)); p0 = mid
                cur['segs'].append(('q', p0, (pts[-2],), pts[-1])); last = pts[-1]; continue
            kind = {'lineTo': 'l', 'qCurveTo': 'q', 'curveTo': 'c'}[op]
            cur['segs'].append((kind, last, tuple(args[:-1]), args[-1])); last = args[-1]
        elif op in ('closePath', 'endPath'):
            if cur and last != start and math.dist(last, start) > 1e-9:
                cur['segs'].append(('l', last, (), start))
            last = start
    return out

def on_points(cs):
    pts = []
    for c in cs:
        for s in c['segs']:
            pts.append((s[3], s[0], c))
    return pts

def ev(s, t):
    k, p0, ctrl, p1 = s
    if k == 'l': return (p0[0] + (p1[0]-p0[0])*t, p0[1] + (p1[1]-p0[1])*t)
    if k == 'q':
        c = ctrl[0]; mt = 1 - t
        return (mt*mt*p0[0] + 2*mt*t*c[0] + t*t*p1[0], mt*mt*p0[1] + 2*mt*t*c[1] + t*t*p1[1])
    a, b = ctrl; mt = 1 - t
    return tuple(mt**3*p0[i] + 3*mt*mt*t*a[i] + 3*mt*t*t*b[i] + t**3*p1[i] for i in range(2))

def dist_seg(p, a, b):
    ab = (b[0]-a[0], b[1]-a[1]); L = ab[0]**2 + ab[1]**2
    if L == 0: return math.dist(p, a)
    t = max(0, min(1, ((p[0]-a[0])*ab[0] + (p[1]-a[1])*ab[1]) / L))
    return math.dist(p, (a[0]+ab[0]*t, a[1]+ab[1]*t))

def on_outline(p, cs):
    """The kind of segment of cs that passes through p (not at its ends), or None."""
    for c in cs:
        for s in c['segs']:
            if math.dist(p, s[1]) < TOL or math.dist(p, s[3]) < TOL: continue
            if s[0] == 'l':
                if dist_seg(p, s[1], s[3]) < TOL: return 'line'
            else:
                prev = s[1]
                for i in range(1, 65):
                    q = ev(s, i / 64)
                    if dist_seg(p, prev, q) < TOL: return 'curve'
                    prev = q
    return None

def area(c):
    a = 0.0
    for s in c['segs']:
        pts = [s[1], *s[2], s[3]]
        for q0, q1 in zip(pts, pts[1:]):
            a += q0[0] * q1[1] - q1[0] * q0[1]
    return abs(a) / 2

def near(p, pts):
    return any(math.dist(p, q) < TOL for q in pts)

def load(path, key_extra=('op', 'pair')):
    m = {}
    for l in open(path):
        r = json.loads(l)
        if 'd' not in r: continue
        m[(r['source'], r['glyph'], r['layer'], r.get('op', 'union'), r.get('pair'))] = r['d']
    return m

inputs = {(r['source'], r['glyph'], r['layer']): r for r in map(json.loads, open(f"{O}/layers.jsonl"))}
ours = load(f"{O}/ours.jsonl")
refs = {}
for op in ('union', 'difference', 'intersection'):
    refs.update(load(f"{O}/{op}.jsonl"))

stats = collections.defaultdict(collections.Counter)
examples = collections.defaultdict(lambda: collections.defaultdict(list))
for k, d in ours.items():
    if k not in refs: continue
    op = k[3] + (f" {k[4]}" if k[4] else "")
    oc, rc = contours(d), contours(refs[k])
    op_, rp_ = on_points(oc), on_points(rc)
    if len(op_) == len(rp_):
        stats[op]['same'] += 1; continue
    inp = inputs[k[:3]]
    src = contours(inp['input'])
    if k[4]: src += contours(inp[k[4]])
    in_pts = [p for p, _, _ in on_points(src)]
    starts = [c['segs'][-1][3] for c in oc if c['segs']]
    rstarts = [c['start'] for c in rc]
    causes = []
    for p, kind, c in rp_:
        if near(p, [q for q, _, _ in op_]): continue
        where = on_outline(p, oc)
        if where == 'line':
            causes.append('ref: point on our straight line' + (' (ref start)' if near(p, rstarts) else ' (input node)' if near(p, in_pts) else ''))
        elif where == 'curve':
            causes.append('ref: splits a curve' + (' (ref start)' if near(p, rstarts) else ''))
        elif area(c) < 4.0:
            causes.append('ref: a contour under 4 u² ours rounds away')
        else:
            causes.append('ref: point not on our outline')
    for p, kind, c in op_:
        if near(p, [q for q, _, _ in rp_]): continue
        where = on_outline(p, rc)
        if where == 'line':
            causes.append('ours: point on ref straight line' + (' (drawn node)' if near(p, in_pts) else ' (new)') + (' (our start)' if near(p, starts) else ''))
        elif where == 'curve':
            causes.append('ours: splits a ref curve' + (' (drawn node)' if near(p, in_pts) else ' (new)'))
        else:
            causes.append('ours: point not on ref outline')
    if not causes:
        short = lambda cs: any(math.dist(s[1], s[3]) < 0.75 for c in cs for s in c['segs'])
        causes.append('ref: a segment under 0.75 units' if short(rc) else 'ours: a segment under 0.75 units' if short(oc) else 'same places, different count')
    label = ' + '.join(sorted(set(causes)))
    stats[op][label] += 1
    examples[op][label].append(' › '.join(k[:3]))

for op, c in stats.items():
    total = sum(c.values())
    print(f"\n== {op}: {total} layers, same {c['same']} ({100*c['same']/total:.2f}%)")
    for label, n in c.most_common():
        if label == 'same': continue
        ex = examples[op][label]
        print(f"  {n:5d}  {label}\n         e.g. {ex[0]}" + (f"\n              {ex[1]}" if len(ex) > 1 else ""))
