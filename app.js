'use strict';
const $ = s => document.querySelector(s), main = $('#main'), q = $('#q'), kind = $('#kind');
let D, byArea;
const LIMIT = 200;
const STATUS = { built: 'Built', window: 'Window only', partial: 'Partly built', missing: 'Not built' };
const state = $('#state');

function el(tag, props, ...kids) {
  const e = Object.assign(document.createElement(tag), props);
  e.append(...kids.filter(k => k != null));
  return e;
}
// Text with `code` spans.
const rich = t => t.split('`').map((s, i) => i % 2 ? el('code', {}, s) : s);
const n = x => x.toLocaleString('en');
const plural = c => `${n(c)} feature${c === 1 ? '' : 's'}`;

function feature(f, showArea) {
  const d = el('details', { className: 'f' }), a = byArea.get(f.area);
  d.append(el('summary', {}, f.name, el('small', {}, showArea ? `${a.name} · ${f.kind}` : f.kind),
    f.status === 'built' ? null : el('span', { className: 'tag ' + f.status }, STATUS[f.status])));
  d.addEventListener('toggle', () => {
    if (!d.open || d.children.length > 1) return;
    const link = el('a', { href: `#/feature/${f.id}` }, 'Link to this feature');
    d.append(el('div', {}, el('p', {}, ...rich(f.text)),
      el('p', {}, el('span', { className: 'tag ' + f.status }, STATUS[f.status]), f.gap ? ' ' + f.gap : ''),
      f.menu ? el('p', { className: 'muted' }, 'Menu: ' + f.menu) : null,
      f.keys ? el('p', { className: 'muted' }, 'Shortcut: ', el('kbd', {}, f.keys)) : null, el('p', {}, link)));
  });
  return d;
}

function tally(list) { const c = { built: 0, window: 0, partial: 0, missing: 0 }; for (const f of list) c[f.status]++; return c; }
function bar(list) {
  const c = tally(list), b = el('div', { className: 'bar' });
  for (const s in c) if (c[s]) { const i = el('i', { className: s }); i.style.flexGrow = c[s]; b.append(i); }
  return b;
}
const words = list => Object.entries(tally(list)).filter(([s, k]) => k && s !== 'built').map(([s, k]) => `${n(k)} ${STATUS[s].toLowerCase()}`).join(' · ');

function overview(list) {
  const of = new Map(D.areas.map(a => [a.key, []])); for (const f of list) of.get(f.area).push(f);
  const c = tally(list);
  main.append(el('h1', {}, plural(list.length)), bar(list), el('ul', { className: 'key' }, ...Object.entries(STATUS).filter(([s]) => c[s]).map(([s, w]) =>
    el('li', {}, el('i', { className: s }), `${w} ${n(c[s])}`))),
    el('p', { className: 'muted' }, 'Window only: panels, menus and view switches that belong to today’s window.'),
    el('p', { className: 'muted' }, 'The status comes from work records. When 44 features recorded as complete were tried out, 10 turned out to lack something, so “built” does not mean finished in every detail.'));
  main.append(el('ul', { className: 'areas' }, ...D.areas.filter(a => of.get(a.key).length).map(a => {
    const fs = of.get(a.key);
    return el('li', {}, el('a', { href: `#/area/${a.key}` }, el('strong', {}, a.name, el('span', {}, n(fs.length))), bar(fs),
      el('small', {}, words(fs) || 'All built')));
  })));
}

function area(key, list, openId) {
  const a = byArea.get(key); list = list.filter(f => f.area === key);
  main.append(el('p', {}, el('a', { href: '#/' }, 'All areas')), el('h1', {}, a.name),
    el('p', { className: 'muted' }, `${plural(list.length)}${a.about ? ': ' + a.about : ''}`), bar(list), el('p', { className: 'muted' }, words(list) || 'All built'));
  const groups = new Map(); for (const f of list) groups.has(f.group) ? groups.get(f.group).push(f) : groups.set(f.group, [f]);
  const order = [...groups].sort((x, y) => (x[0] === 'Other') - (y[0] === 'Other') || y[1].length - x[1].length);
  let target;
  for (const [name, fs] of order) {
    const g = el('details', { className: 'group' }, el('summary', {}, el('h2', {}, name), el('span', {}, [n(fs.length), words(fs)].filter(Boolean).join(' · '))));
    for (const f of fs) { const d = feature(f); if (f.id === openId) { d.open = g.open = true; target = d; } g.append(d); }
    main.append(g);
  }
  return target;
}

function results(text, list) {
  const words = text.toLowerCase().split(/\s+/).filter(Boolean);
  const hit = [];
  for (const f of list) {
    const name = f.name.toLowerCase(), all = `${name} ${f.group} ${f.text} ${f.menu || ''}`.toLowerCase();
    if (words.every(w => all.includes(w))) hit.push([words.every(w => name.includes(w)) ? 0 : 1, f]);
  }
  hit.sort((a, b) => a[0] - b[0]);
  main.append(el('h1', {}, plural(hit.length)), el('p', { className: 'muted' }, (text ? `matching “${text}”` : STATUS[state.value]) + (hit.length > LIMIT ? `, the first ${LIMIT} shown` : '')));
  if (hit.length) main.append(el('section', { className: 'group' }, ...hit.slice(0, LIMIT).map(h => feature(h[1], true))));
}

function show() {
  const [, view, arg] = location.hash.split('/'), text = q.value.trim();
  const list = D.features.filter(f => (!kind.value || f.kind === kind.value) && (!state.value || f.status === state.value));
  main.replaceChildren(); let target;
  if (text || (state.value && state.value !== 'built' && view !== 'area' && view !== 'feature')) results(text, list);
  else if (view === 'area' && byArea.has(arg)) area(arg, list);
  else if (view === 'feature' && D.features.some(f => f.id === arg)) {
    target = area(D.features.find(f => f.id === arg).area, D.features, arg);
  } else overview(list);
  target ? target.scrollIntoView({ block: 'center' }) : scrollTo(0, 0);
}

fetch('features.json').then(r => { if (!r.ok) throw Error(r.status); return r.json(); }).then(d => {
  D = d; byArea = new Map(d.areas.map(a => [a.key, a]));
  for (const k of [...new Set(d.features.map(f => f.kind))].sort()) kind.append(el('option', {}, k));
  $('#foot').textContent = `Feature list of ${d.date}.`;
  let t; q.addEventListener('input', () => { clearTimeout(t); t = setTimeout(show, 150); });
  for (const s in STATUS) state.append(el('option', { value: s }, STATUS[s]));
  kind.addEventListener('change', show); state.addEventListener('change', show);
  $('#search').addEventListener('submit', e => { e.preventDefault(); show(); q.blur(); });
  addEventListener('hashchange', () => { q.value = ''; show(); });
  $('.brand').addEventListener('click', () => { q.value = ''; kind.value = state.value = ''; if (location.hash === '#/') show(); });
  show();
}).catch(() => { main.textContent = 'The feature list did not load. Reload the page to try again.'; });
