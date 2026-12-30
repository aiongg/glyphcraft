'use strict';
const $ = s => document.querySelector(s), GRADES = ['complete', 'mostly', 'partial', 'none'];
const WORDS = { complete: 'done', mostly: 'mostly done', partial: 'partly done', none: 'not started' };
const picks = { when: $('#when'), status: $('#status') }, q = $('#q');
const cards = [], byId = new Map();   // card: { f, area, node, text, details }
const AT = { letter: 'in the letter', line: 'in the line', glyphs: 'in the Glyphs view', select: 'with the Select tool', pen: 'with the Pen', page: 'on the page', box: 'in the window', field: 'in the field', code: 'in the code' };

function el(tag, props, ...kids) {
  const e = Object.assign(document.createElement(tag), props);
  e.append(...kids.flat().filter(k => k != null && k !== false));
  return e;
}
const to = (id, ...text) => el('a', { href: '#' + id }, ...text);
// Text with `code`, **bold**, *italic* and numbers of other entries.
function rich(s) {
  const out = []; let at = 0;
  for (const m of s.matchAll(/`([^`]+)`|\*\*(.+?)\*\*|\*([^*]+)\*|(?<![\d.])\d{1,2}\.\d{1,2}(?:\.\d{1,2})?(?![\d.]*\d)/g)) {
    const link = !m[1] && !m[2] && !m[3]; if (link && !byId.has(m[0])) continue;
    out.push(s.slice(at, m.index), link ? to(m[0], m[0]) : m[1] ? el('code', {}, m[1]) : el(m[2] ? 'strong' : 'em', {}, rich(m[2] || m[3])));
    at = m.index + m[0].length;
  }
  out.push(s.slice(at)); return out;
}
const num = n => el('span', { className: 'num' }, n);
const tag = grade => grade && el('span', { className: 'tag ' + grade }, WORDS[grade]);
const fold = (title, body) => el('details', { className: 'fold' }, el('summary', {}, title), body);
// Names in some sub-groups are short ("Masters", "Path"): those are shown with the title of the sub-group.
const SHORT = ['19.2', '19.3', '20.2', '22.1'];
const full = c => (SHORT.includes(c.group.n) ? c.group.title + ' › ' : '') + c.f.name;
const names = ids => el('ul', { className: 'links' }, ids.map(i => el('li', {}, to(i, num(i), full(byId.get(i))))));
const list = (kind, items) => el(kind, {}, items.map(x => el('li', {}, rich(x))));

function row(r) {
  if (r.line) return el('li', { className: 'sep', ariaHidden: 'true' });
  const li = el('li', { className: r.heading ? 'sect' : '' }, rich(r.heading || r.label),
    r.key && el('kbd', {}, r.key), r.at && el('small', {}, ' ' + (AT[r.at] || r.at)), r.when && el('small', {}, ' · later'),
    r.note && el('small', {}, ' · ', rich(r.note)), r.system && el('small', {}, ' · expected by macOS or Windows'),
    r.serves && r.serves.map(i => { const a = to(i, i); a.className = 'to'; a.title = full(byId.get(i)); return a; }));
  if (r.level) li.style.setProperty('--l', r.level);
  return li;
}

function card(c) {
  const { f, area } = c, how = f.how;
  const kids = [
    el('h4', {}, to(f.id, num(f.id), full(c))),
    el('div', { className: 'tags' }, f.when !== 'v1' && el('span', { className: 'tag' }, f.when === 'later' ? 'later' : 'not planned'), tag(f.status)),
    el('p', {}, rich(f.what)),
    how && (Array.isArray(how) ? [el('p', { className: 'lab' }, 'How'), list('ol', how)] : el('p', {}, el('span', { className: 'lab' }, 'How'), rich(how))),
    f.key && el('p', {}, el('span', { className: 'lab' }, 'Key'), el('kbd', {}, f.key)),
    f.buttons && el('p', {}, el('span', { className: 'lab' }, 'Buttons'), rich(f.buttons)),
    el('p', {}, el('span', { className: 'lab' }, 'When'), f.when === 'v1' ? 'v1' : f.when === 'later' ? 'later' : 'not planned'),
    f.missing && el('p', {}, el('span', { className: 'lab' }, 'Still missing'), rich(f.missing)),
    f.ref && el('p', {}, el('span', { className: 'lab' }, 'Ref'), rich(f.ref)), f.fix && el('p', {}, el('span', { className: 'lab' }, 'Fix'), rich(f.fix)), f.why && el('p', {}, el('span', { className: 'lab' }, 'Why not'), rich(f.why)),
    f.rows && fold(`Contents · ${f.rows.filter(r => r.label).length}`, el('ul', { className: 'rows' }, f.rows.map(row))),
    f.details && (c.details = fold(`Details · ${f.details.length}`, list('ul', f.details))),
    f.open && fold(`Open questions · ${f.open.length}`, el('ul', {}, f.open.map(([a, b]) => el('li', {}, rich(a), ' ', el('em', {}, 'Suggestion: ', rich(b)))))),
    f.serves && fold(`Features here · ${f.serves.length}`, names(f.serves)),
    f.needs && fold(`Where in the window · ${f.needs.length}`, names(f.needs)),
  ];
  return el('article', { className: 'f', id: f.id }, ...kids);
}

const count = (fs, g) => fs.filter(f => f.status === g).length;
const bar = fs => el('div', { className: 'bar', ariaHidden: 'true' }, GRADES.filter(g => count(fs, g)).map(g => { const i = el('i', { className: g }); i.style.flexGrow = count(fs, g); return i; }));

function area(a) {
  const fs = a.groups.flatMap(g => g.f), v1 = fs.filter(f => f.when === 'v1');
  const body = el('div', {}, a.intro && el('p', { className: 'muted' }, rich(a.intro)));
  for (const g of a.groups) {
    const s = el('section', {}, a.groups.length > 1 && el('h3', {}, num(g.n), g.title));
    for (const f of g.f) { const c = byId.get(f.id); c.node = card(c); s.append(c.node); }
    body.append(s);
  }
  return el('details', { className: 'area', id: 'area-' + a.n },
    el('summary', {}, el('h2', {}, num(a.n), el('span', {}, a.name), v1.length > 0 && el('small', {}, el('b', {}, Math.floor(100 * count(v1, 'complete') / v1.length) + '%'), ` of ${v1.length}`)), v1.length > 0 && bar(v1)), body);
}

const text = (f, g) => [f.id, SHORT.includes(g.n) && g.title, f.name, f.what, f.how, f.key, f.missing, f.buttons].flat().filter(Boolean).join(' ').toLowerCase();
const lines = f => [...(f.details || []), ...(f.rows || []).map(r => [r.label || r.heading, r.key, r.note].filter(Boolean).join(' · '))];
const inside = f => lines(f).join(' ').toLowerCase();

function filter() {
  const words = q.value.trim().toLowerCase().split(/\s+/).filter(Boolean), number = /^\d+(\.\d+)*\.?$/.test(q.value.trim()) && q.value.trim();
  for (const k in picks) picks[k].classList.toggle('on', !!picks[k].value);
  const active = words.length || Object.values(picks).some(p => p.value); let n = 0;
  for (const c of cards) {
    const f = c.f;
    let ok = Object.entries(picks).every(([k, p]) => !p.value || f[k] === p.value), deep = false;
    if (ok && number) ok = f.id === number || f.id.startsWith(number.replace(/\.?$/, '.'));
    else if (ok && words.length) { ok = words.every(w => c.text.includes(w)); if (!ok) ok = deep = words.every(w => c.text.includes(w) || c.inside.includes(w)); }
    c.node.hidden = !ok; if (ok) n++;
    c.node.querySelector('.hit')?.remove();
    if (deep) {   // the word stands in a fold only: show the line
      const line = lines(f).find(x => words.some(w => !c.text.includes(w) && x.toLowerCase().includes(w)));
      if (line) c.node.append(el('p', { className: 'hit' }, el('span', { className: 'lab' }, f.rows ? 'Contents' : 'Details'), rich(line)));
    }
  }
  for (const s of document.querySelectorAll('.area section')) s.hidden = ![...s.querySelectorAll('.f')].some(x => !x.hidden);
  for (const a of document.querySelectorAll('.area')) { a.hidden = ![...a.querySelectorAll('.f')].some(x => !x.hidden); if (active) a.open = true; else a.open = false; }
  document.body.classList.toggle('filtering', !!active); $('#top').hidden = !!active; $('#found').hidden = !active;
  $('#found').replaceChildren(n === 1 ? '1 entry found' : `${n} entries found`);
}

function go() {
  const c = byId.get(decodeURIComponent(location.hash.slice(1)));
  document.querySelector('.f.at')?.classList.remove('at');
  if (!c) return;
  if (c.node.hidden || !$('#found').hidden) { q.value = ''; for (const k in picks) picks[k].value = ''; filter(); }
  c.node.closest('.area').open = true; c.node.classList.add('at'); c.node.scrollIntoView();
}

fetch('features.json', { cache: 'no-cache' }).then(r => r.json()).then(D => {
  for (const a of D.areas) for (const g of a.groups) for (const f of g.f) { const c = { f, area: a, group: g, text: text(f, g), inside: inside(f) }; cards.push(c); byId.set(f.id, c); }
  const all = cards.map(c => c.f).filter(f => f.when === 'v1');
  const part = (name, fs) => el('div', { className: 'part' }, el('h3', {}, el('span', {}, name), el('small', {}, `${count(fs, 'complete')} of ${fs.length}`)), bar(fs));
  const of = p => cards.filter(c => !!c.area.part === p && c.f.when === 'v1').map(c => c.f), open = cards.filter(c => c.f.when === 'v1' && c.f.status !== 'complete');
  open.sort((a, b) => GRADES.indexOf(b.f.status) - GRADES.indexOf(a.f.status));
  $('#top').append(el('div', { className: 'total' }, el('h1', {}, `${count(all, 'complete')} of ${all.length} done`), bar(all),
    part('Features', of(false)), part('Parts of the window', of(true)),
    el('ul', { className: 'key' }, GRADES.map(g => el('li', {}, el('i', { className: g }), `${count(all, g)} ${WORDS[g]}`))),
    D.at && el('p', { className: 'muted' }, 'Last change: ' + new Date(D.at * 1000).toLocaleString(undefined, { dateStyle: 'medium', timeStyle: 'short' }))),
    open.length > 0 && el('div', { className: 'total' }, el('h2', {}, `Still open \u00b7 ${open.length}`), el('ul', { className: 'todo' }, open.map(c =>
      el('li', { className: c.f.status }, el('i', { title: WORDS[c.f.status] }), el('div', {}, to(c.f.id, num(c.f.id), full(c)), c.f.missing && el('p', { title: c.f.missing.replace(/^Larger: /, '') }, c.f.missing.replace(/^Larger: /, '').replace(/^./, x => x.toUpperCase()))))))));
  for (const g of GRADES) picks.status.append(el('option', { value: g }, WORDS[g][0].toUpperCase() + WORDS[g].slice(1)));
  if (D.private) picks.when.append(el('option', { value: 'no' }, 'Not planned'));
  const boxes = D.areas.map(area), share = a => { const f = a.groups.flatMap(g => g.f).filter(f => f.when === 'v1'); return f.length ? count(f, 'complete') / f.length : 1; };
  const sort = el('select', { ariaLabel: 'Order of the areas' }, el('option', { value: 'number' }, 'By number'), el('option', { value: 'least' }, 'Least done first'), el('option', { value: 'most' }, 'Most done first'));
  sort.onchange = () => {
    const by = sort.value, turn = by === 'least' ? 1 : -1, order = D.areas.map((a, i) => i);
    if (by !== 'number') order.sort((a, b) => turn * (share(D.areas[a]) - share(D.areas[b])) || a - b);
    order.forEach(i => $('#areas').append(boxes[i]));
  };
  $('#areas').replaceChildren(el('div', { className: 'head' }, el('h2', {}, `All ${boxes.length} areas`), sort), ...boxes);
  const change = () => { filter(); scrollTo(0, 0); };
  q.oninput = change; for (const k in picks) picks[k].onchange = change;
  $('#search').onsubmit = e => { e.preventDefault(); q.blur(); };
  addEventListener('hashchange', go); go();
  document.querySelector('.brand').onclick = e => { e.preventDefault(); history.pushState(null, '', location.pathname); q.value = ''; for (const k in picks) picks[k].value = ''; filter(); scrollTo(0, 0); };
}).catch(e => { $('#areas').textContent = 'The list could not be loaded. ' + e.message; });
