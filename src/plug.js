// What every plugin can use. It's run before the plugin's own file, in a sandbox of that plugin's
// own: no files, no network, no other plugin. docs/plugins.md describes all of it.
(() => {
'use strict';
const G = globalThis;
const made = { info: {}, blocks: [], funcs: [], symbols: [] };
const bad = t => { throw new Error(t); };
const list = v => v == null ? [] : Array.isArray(v) ? v : [v];

// Saying what a plugin has.

G.plugin = i => { made.info = { ...i }; };

const TYPES = ['number', 'text', 'choice', 'toggle', 'color'];
G.block = b => {
  if (!b || typeof b !== 'object') bad('block({ ... }) takes an object');
  if (!/^[a-z][a-z0-9-]*$/.test(b.name || '')) bad(`A block's name has to be small letters, digits and dashes: ${JSON.stringify(b.name)}`);
  if (typeof b.draw !== 'function') bad(`The block "${b.name}" has no draw function`);
  if (made.blocks.some(x => x.name === b.name)) bad(`Two blocks are called "${b.name}"`);
  const fields = list(b.fields).map(f => {
    if (!/^[a-z][a-z0-9_-]*$/i.test(f.key || '')) bad(`A field of "${b.name}" has no usable key: ${JSON.stringify(f.key)}`);
    const type = f.type || (f.options ? 'choice' : typeof f.value === 'boolean' ? 'toggle' : typeof f.value === 'string' ? 'text' : 'number');
    if (!TYPES.includes(type)) bad(`"${f.key}" has a type that isn't one: ${type}. There's ${TYPES.join(', ')}`);
    if (type === 'choice' && !list(f.options).length) bad(`"${f.key}" is a choice with no options`);
    const value = f.value ?? (type === 'number' ? 0 : type === 'toggle' ? false : type === 'choice' ? f.options[0] : type === 'color' ? 'blue' : '');
    return { key: f.key, label: f.label || f.key[0].toUpperCase() + f.key.slice(1), type, value: String(value), options: list(f.options).map(String), min: f.min ?? null, max: f.max ?? null, step: f.step ?? null, hint: f.hint || '' };
  });
  if (b.body && b.body !== 'text' && b.body !== 'table') bad(`The body of "${b.name}" is "text" or "table"`);
  made.blocks.push({ ...b, title: b.title || b.name, fields, body: b.body || '', start: b.start || '' });
};

G.func = (sig, f, about) => {
  const m = /^\s*([a-z][a-z0-9]*)\s*\(([^)]*)\)\s*$/i.exec(sig || '') || bad(`func wants a name and arguments first, like "half(x)": ${sig}`);
  const args = m[2].split(',').map(s => s.trim()).filter(Boolean);
  const many = args.some(a => a.startsWith('...'));
  if (typeof f === 'string') { const e = calc(f); f = (...v) => e.at(Object.fromEntries(args.map((a, i) => [a, v[i]]))); }
  if (typeof f !== 'function') bad(`${m[1]} needs a function or an expression`);
  made.funcs.push({ name: m[1].toLowerCase(), sig: sig.trim(), args: many ? -1 : args.length, about: about || '', f });
};

G.symbols = (tab, signs) => { made.symbols.push({ tab, signs: signs.map(([show, tex, name]) => [show, tex ?? show, name ?? show]) }); };

// What a block can be drawn with.

const kid = k => k == null || k === false || k === true ? null : Array.isArray(k) ? G.col(...k) : typeof k === 'object' ? k : { t: 'md', s: String(k) };
const kids = a => a.flat().map(kid).filter(Boolean);
/** Options first, when the first thing isn't something to draw. */
const pack = (t, a) => { const o = a[0] && typeof a[0] === 'object' && !Array.isArray(a[0]) && !a[0].t ? a.shift() : {}; return { ...o, t, kids: kids(a) }; };
G.row = (...a) => pack('row', a);
G.col = (...a) => pack('col', a);
G.card = (...a) => pack('card', a);
G.md = s => ({ t: 'md', s: String(s) });
G.text = (s, o) => ({ ...o, t: 'text', s: String(s) });
G.small = (s, o) => ({ color: 'muted', ...o, t: 'text', size: 12, s: String(s) });
G.math = (s, o = {}) => ({ t: 'md', s: o.align === 'start' ? `$\\displaystyle ${s}$` : `$$\n${s}\n$$` });
G.lines = (...a) => G.math(`\\begin{aligned} ${a.flat().filter(Boolean).join(' \\\\[4pt] ')} \\end{aligned}`);
G.note = (s, kind = 'note') => ({ t: 'note', kind, s: String(s) });
G.mermaid = s => ({ t: 'md', s: '```mermaid\n' + s + '\n```' });
G.table = (rows, o = {}) => ({ align: [], ...o, t: 'table', rows: rows.map(r => list(r).map(c => typeof c === 'number' ? fmt(c) : String(c ?? ''))) });
// A graph reads 1e-7 as 1 times e, take away 7.
G.plot = (src, o = {}) => ({ h: 300, ...o, t: 'plot', s: list(src).join('\n').replace(/\d+(?:\.\d+)?e[-+]\d+/g, v => (+v).toFixed(12)) });
G.space = (h = 10) => ({ t: 'space', h });
// Controls. Each writes into the block's own fields.
G.slider = (key, o = {}) => ({ min: 0, max: 10, ...o, t: 'slider', key });
G.button = (label, o = {}) => ({ t: 'button', label, set: o.set || null, act: o.act || null });
G.choice = (key, options, o = {}) => ({ ...o, t: 'choice', key, options: options.map(String) });

const COLORS = ['blue', 'red', 'green', 'orange', 'violet', 'yellow', 'grey'];
G.hue = i => COLORS[((i % 7) + 7) % 7];
const n = v => { v = +v; if (!Number.isFinite(v)) bad('A picture was given a place that isn\'t a number'); return Math.round(v * 100) / 100; };
const pts = a => a.map(p => [n(p[0]), n(p[1])]);
const round = (x, y, r, a = 0, b = 360) => {
  const k = Math.max(2, Math.ceil(Math.abs(b - a) / 360 * Math.max(24, Math.min(96, r))));
  return Array.from({ length: k + 1 }, (_, i) => { const t = (a + (b - a) * i / k) * Math.PI / 180; return [x + r * Math.cos(t), y - r * Math.sin(t)]; });
};
/** A picture `w` by `h`: x runs right, y runs down, and angles are in degrees, turning left. */
class Pic {
  constructor() { this.items = []; }
  put(k, o) { this.items.push({ ...o, k }); return this; }
  poly(p, o) { return this.put('poly', { ...o, p: pts(p) }); }
  line(x1, y1, x2, y2, o) { return this.poly([[x1, y1], [x2, y2]], o); }
  shape(p, o = {}) { return this.poly(p, { close: true, fill: 'blue/20', ...o }); }
  arrow(x1, y1, x2, y2, o = {}) {
    const a = Math.atan2(y2 - y1, x2 - x1), s = o.head ?? 9, at = (k, d) => [x2 + d * Math.cos(a + k), y2 + d * Math.sin(a + k)];
    this.line(x1, y1, x2 - s * 0.7 * Math.cos(a), y2 - s * 0.7 * Math.sin(a), o);
    return this.poly([[x2, y2], at(Math.PI - 0.42, s), at(Math.PI + 0.42, s)], { close: true, fill: o.color || 'text', color: 'none' });
  }
  rect(x, y, w, h, o = {}) { return this.put('rect', { fill: 'blue/20', ...o, x: n(x), y: n(y), w: n(w), h: n(h) }); }
  circle(x, y, r, o) { return this.poly(round(x, y, r), { close: true, ...o }); }
  dot(x, y, o = {}) { return this.circle(x, y, o.r ?? 4, { fill: o.color || 'accent', color: 'none', ...o, ...(o.color ? { color: 'none' } : {}) }); }
  arc(x, y, r, a, b, o) { return this.poly(round(x, y, r, a, b), o); }
  wedge(x, y, r, a, b, o = {}) {
    const inner = o.hole ? round(x, y, o.hole, a, b).reverse() : [[x, y]];
    return this.poly([...round(x, y, r, a, b), ...inner], { close: true, fill: 'blue', color: 'none', ...o });
  }
  curve(f, o = {}) {
    const { from = 0, to = 1, n: k = 160, x = v => v, y = v => v, ...rest } = o;
    let run = [];
    const end = () => { if (run.length > 1) this.poly(run, rest); run = []; };
    for (let i = 0; i <= k; i++) { const v = from + (to - from) * i / k, q = f(v); if (Number.isFinite(q)) run.push([x(v), y(q)]); else end(); }
    end();
    return this;
  }
  /** Words. `at` is start, middle or end; `$x$` in them is maths. */
  text(x, y, s, o) { return this.put('text', { ...o, x: n(x), y: n(y), s: String(s) }); }
  /** Something to drag. The block's `drag(id, x, y, v, c)` says what that changes. */
  handle(id, x, y, o) { return this.put('handle', { ...o, id: String(id), x: n(x), y: n(y) }); }
}
G.picture = (w, h, f, o = {}) => { const p = new Pic(); const r = f(p); return { ...o, t: 'picture', w: n(w), h: n(h), items: (r instanceof Pic ? r : p).items }; };

/** Axes, bars, lines, areas and points from plain numbers: `{ labels, sets: [{ name, values, color }] }`. */
G.chart = o => {
  const { width: w = 640, height: h = 300, labels = [], sets = [], kind = 'bars', unit = '', title = '' } = o;
  if (!sets.length || !sets.some(s => s.values.length)) return G.small('No numbers to draw yet');
  const ink = (s, i) => s.color || hue(i), val = v => fmt(v) + unit;
  const key = sets.length > 1 || sets[0].name ? sets.map((s, i) => ({ name: s.name || '', c: ink(s, i) })).filter(s => s.name) : [];
  if (kind === 'pie') {
    const v = sets[0].values.map(x => Math.max(0, x)), all = sum(v) || 1, r = h / 2 - 8;
    return picture(w, h, p => {
      let a = 90;
      v.forEach((x, i) => { const b = a - x / all * 360; p.wedge(r + 8, h / 2, r, a, b, { hole: r * 0.55, fill: hue(i), tip: `${labels[i] ?? ''}  ${val(x)}` }); a = b; });
      p.text(r + 8, h / 2, val(sum(v)), { at: 'middle', size: 17, bold: true });
      const y = h / 2 - v.length * 11 + 11;
      v.forEach((x, i) => p.dot(h + 28, y + i * 22, { color: hue(i) }).text(h + 42, y + i * 22, labels[i] ?? '').text(w - 6, y + i * 22, `${fmt(x / all * 100, 1)}%`, { at: 'end', color: 'muted' }));
    });
  }
  const top = (key.length || title ? 34 : 12), across = kind === 'across', stack = kind === 'stacked';
  const at = i => sets.map(s => s.values[i] ?? 0), m = Math.max(...sets.map(s => s.values.length), labels.length);
  const flat = stack ? Array.from({ length: m }, (_, i) => sum(at(i))) : sets.flatMap(s => s.values);
  const [lo, hi, step] = ticks(Math.min(0, ...flat), Math.max(0, ...flat), across ? w / 110 : h / 55);
  return picture(w, across ? Math.max(h, top + m * 30 + 30) : h, p => {
    let kx = 0;
    if (title) p.text(0, 12, title, { bold: true });
    key.slice().reverse().forEach(k => { kx += k.name.length * 6.6 + 24; p.dot(w - kx + 4, 12, { color: k.c }).text(w - kx + 14, 12, k.name, { size: 12, color: 'muted' }); });
    const H = across ? Math.max(h, top + m * 30 + 30) : h;
    if (across) {
      const l = Math.min(160, 12 + Math.max(...labels.map(s => String(s).length), 1) * 7), x = v => l + (v - lo) / (hi - lo) * (w - l - 44), each = (H - top - 26) / m;
      for (let v = lo; v <= hi + step / 9; v += step) p.line(x(v), top, x(v), H - 24, { color: 'line', width: 1 }).text(x(v), H - 12, fmt(v), { at: 'middle', size: 11, color: 'muted' });
      const bw = Math.min(24, each * 0.7 / sets.length);
      for (let i = 0; i < m; i++) { const y = top + each * (i + 0.5); p.text(l - 10, y, labels[i] ?? '', { at: 'end', size: 12 });
        sets.forEach((s, k) => { const v = s.values[i] ?? 0, a = x(Math.min(0, v)), b = x(Math.max(0, v)); p.rect(a, y + bw * (k - sets.length / 2) + 1, Math.max(1, b - a), bw - 2, { fill: ink(s, k), radius: 3, tip: `${labels[i] ?? ''}  ${val(v)}` }); if (sets.length === 1) p.text(b + 6, y, val(v), { size: 11, color: 'muted' }); }); }
      return;
    }
    const l = 12 + Math.max(fmt(lo).length, fmt(hi).length) * 6.5, y = v => H - 26 - (v - lo) / (hi - lo) * (H - 26 - top), each = (w - l) / m, x = i => l + each * (i + 0.5);
    for (let v = lo; v <= hi + step / 9; v += step) p.line(l, y(v), w, y(v), { color: Math.abs(v) < step / 9 ? 'faint' : 'line', width: 1 }).text(l - 8, y(v), fmt(v), { at: 'end', size: 11, color: 'muted' });
    const every = Math.ceil(Math.max(...labels.map(s => String(s).length), 1) * 6.4 / each);
    labels.forEach((s, i) => { if (i % every === 0) p.text(x(i), H - 11, s, { at: 'middle', size: 11, color: 'muted' }); });
    if (stack) { for (let i = 0; i < m; i++) { let up = 0; const bw = Math.min(64, each * 0.66); sets.forEach((s, k) => { const v = Math.max(0, s.values[i] ?? 0); if (v) p.rect(x(i) - bw / 2, y(up + v), bw, y(up) - y(up + v) - (up ? 1 : 0), { fill: ink(s, k), radius: 2, tip: `${s.name || ''}  ${val(v)}` }); up += v; }); } return; }
    if (kind === 'bars') {
      const bw = Math.min(54, each * 0.72 / sets.length);
      sets.forEach((s, k) => s.values.forEach((v, i) => { const a = y(Math.max(0, v)), b = y(Math.min(0, v)); p.rect(x(i) + bw * (k - sets.length / 2) + 1, a, bw - 2, Math.max(1, b - a), { fill: ink(s, k), radius: 3, tip: `${[labels[i], s.name].filter(Boolean).join(', ')}  ${val(v)}` }); }));
      return;
    }
    sets.forEach((s, k) => { const q = s.values.map((v, i) => [x(i), y(v)]), c = ink(s, k);
      if (kind === 'area') p.shape([[q[0][0], y(0)], ...q, [q[q.length - 1][0], y(0)]], { fill: c + '/22', color: 'none' });
      if (kind !== 'points') p.poly(q, { color: c, width: 2.4 });
      q.forEach((a, i) => p.dot(a[0], a[1], { r: kind === 'points' ? 4.5 : 3.2, color: c, tip: `${[labels[i], s.name].filter(Boolean).join(', ')}  ${val(s.values[i])}` })); });
  });
};
/** Round numbers round a range: where it starts, ends, and the step between. */
G.ticks = (lo, hi, count = 5) => {
  if (hi === lo) hi = lo + 1;
  const raw = (hi - lo) / Math.max(2, count), mag = 10 ** Math.floor(Math.log10(raw)), r = raw / mag;
  const step = mag * (r < 1.5 ? 1 : r < 3.5 ? 2 : r < 7.5 ? 5 : 10);
  return [Math.floor(lo / step + 1e-9) * step, Math.ceil(hi / step - 1e-9) * step, step];
};

// Numbers and words.

/** A number to read: at most `d` places, no trailing noughts. */
G.fmt = (v, d = 4) => {
  if (!Number.isFinite(v)) return v > 0 ? '∞' : v < 0 ? '−∞' : 'undefined';
  if (v !== 0 && (Math.abs(v) >= 1e12 || Math.abs(v) < 10 ** -d / 2)) return v.toExponential(3).replace('-', '−').replace('+', '');
  let s = v.toFixed(d);
  if (s.includes('.')) s = s.replace(/0+$/, '').replace(/\.$/, '');
  return (s === '-0' ? '0' : s).replace('-', '−');
};
G.sum = a => a.reduce((s, v) => s + v, 0);
G.mean = a => a.length ? sum(a) / a.length : NaN;
G.range = (a, b, s = 1) => { const r = []; for (let i = 0; a + i * s <= b + 1e-9 && i < 1e5; i++) r.push(a + i * s); return r; };
G.gcd = (a, b) => { a = Math.abs(a); b = Math.abs(b); while (b) [a, b] = [b, a % b]; return a; };
/** `[top, bottom]` when a number is a simple fraction, else null. */
G.fraction = (v, most = 1000) => {
  if (!Number.isFinite(v)) return null;
  for (let q = 1; q <= most; q++) { const p = Math.round(v * q); if (Math.abs(v * q - p) < 1e-9 * Math.max(1, Math.abs(p))) return [p, q]; }
  return null;
};
/** A number as LaTeX, as a fraction when it is one. */
G.texnum = (v, d = 4) => {
  const f = fraction(v, 200);
  if (f && f[1] === 1) return String(f[0]);
  if (f) return `${v < 0 ? '-' : ''}\\frac{${Math.abs(f[0])}}{${f[1]}}`;
  return Number.isFinite(v) ? String(+v.toFixed(d)) : v > 0 ? '\\infty' : v < 0 ? '-\\infty' : '\\text{undefined}';
};
/** An angle in radians as a multiple of pi, in LaTeX. */
G.texpi = v => {
  const f = fraction(v / Math.PI, 24);
  if (!f) return texnum(v);
  if (!f[0]) return '0';
  const a = Math.abs(f[0]), t = (a === 1 ? '' : a) + '\\pi';
  return (f[0] < 0 ? '-' : '') + (f[1] === 1 ? t : `\\frac{${t}}{${f[1]}}`);
};
/** The root of a whole number, taken out as far as it goes: `[3, 2]` for 18. */
G.surd = v => { let out = 1; for (let k = Math.floor(Math.sqrt(v)); k > 1; k--) if (v % (k * k) === 0) { out = k; v /= k * k; break; } return [out, v]; };
/** Rows of cells from lines of `a, b, c`, `a | b` or a copied spreadsheet. */
G.csv = t => {
  const src = String(t).split('\n').filter(l => l.trim());
  const by = src.some(l => l.includes('\t')) ? '\t' : src.some(l => l.includes(',')) ? ',' : src.some(l => l.includes('|')) ? '|' : src.some(l => l.includes(';')) ? ';' : ',';
  return src.map(l => {
    const out = []; let cell = '', q = false;
    for (let i = 0; i < l.length; i++) {
      const c = l[i];
      if (q) { if (c === '"' && l[i + 1] === '"') { cell += '"'; i++; } else if (c === '"') q = false; else cell += c; }
      else if (c === '"' && !cell.trim()) { q = true; cell = ''; }
      else if (c === by) { out.push(cell.trim()); cell = ''; } else cell += c;
    }
    out.push(cell.trim());
    return out;
  });
};
/** Whether a cell is a number, and which: `1,200`, `45%`, `$3.50` and `2/3` all are. */
G.number = s => {
  s = String(s).trim().replace('−', '-');
  if (!s) return NaN;
  const t = s.replace(/^[£$€¥₹]\s*/, '').replace(/(\d),(?=\d{3}\b)/g, '$1');
  if (/^-?\d+(\.\d+)?%$/.test(t)) return parseFloat(t) / 100;
  if (t !== '' && Number.isFinite(+t)) return +t;
  const f = /^(-?[\d.]+)\s*\/\s*([\d.]+)$/.exec(t);
  return f ? f[1] / f[2] : NaN;
};
/** Numbers as a table and its chart want them: `{ labels, sets }`, with headings found if there are any. */
G.series = rows => {
  if (!rows.length) return { labels: [], sets: [], head: null };
  const isnum = c => Number.isFinite(number(c));
  const wide = Math.max(...rows.map(r => r.length));
  const head = rows.length > 1 && rows[0].slice(wide > 1 ? 1 : 0).every(c => !isnum(c)) ? rows[0] : null;
  const body = head ? rows.slice(1) : rows;
  const named = wide > 1;
  const labels = body.map((r, i) => named ? r[0] ?? '' : String(i + 1));
  const sets = range(named ? 1 : 0, wide - 1).map(c => ({ name: head ? head[c] ?? '' : '', values: body.map(r => number(r[c] ?? '')).map(v => Number.isFinite(v) ? v : 0) }));
  return { labels, sets, head };
};
/** A tree from a list where each step in is a level down. */
G.outline = t => {
  const root = { name: '', kids: [] }, stack = [[-1, root]];
  for (const l of String(t).split('\n')) {
    if (!l.trim()) continue;
    const deep = l.replace(/\t/g, '  ').search(/\S/), node = { name: l.trim().replace(/^[-*+]\s+/, ''), kids: [] };
    while (stack[stack.length - 1][0] >= deep) stack.pop();
    stack[stack.length - 1][1].kids.push(node);
    stack.push([deep, node]);
  }
  return root.kids;
};
/** Roughly how wide words are, for fitting a box round them. */
G.wide = (s, size = 13) => { let w = 0; for (const c of String(s).replace(/\$|\\[a-z]+|[{}]/g, '')) w += 'iljtfr.,:;|!\'()[] '.includes(c) ? 0.31 : 'mwMW'.includes(c) ? 0.86 : /[A-Z0-9]/.test(c) ? 0.63 : 0.545; return w * size; };
/** Words cut into lines that fit. */
G.wrap = (s, most, size = 13) => { const out = ['']; for (const w of String(s).split(/\s+/)) { const t = out[out.length - 1] ? out[out.length - 1] + ' ' + w : w; if (wide(t, size) > most && out[out.length - 1]) out.push(w); else out[out.length - 1] = t; } return out; };

// Algebra: reading an expression, working it out, tidying it, differentiating it, setting it in LaTeX.

const factorial = x => { if (x < 0 || x % 1 || x > 170) return NaN; let r = 1; for (let i = 2; i <= x; i++) r *= i; return r; };
const FN = {
  sin: Math.sin, cos: Math.cos, tan: Math.tan, sec: x => 1 / Math.cos(x), csc: x => 1 / Math.sin(x), cot: x => 1 / Math.tan(x),
  asin: Math.asin, acos: Math.acos, atan: Math.atan, sinh: Math.sinh, cosh: Math.cosh, tanh: Math.tanh, asinh: Math.asinh, acosh: Math.acosh, atanh: Math.atanh,
  exp: Math.exp, ln: Math.log, log: Math.log10, sqrt: Math.sqrt, cbrt: Math.cbrt, abs: Math.abs, floor: Math.floor, ceil: Math.ceil, round: Math.round, sign: Math.sign,
  deg: x => x * 180 / Math.PI, rad: x => x * Math.PI / 180, fact: factorial,
  min: Math.min, max: Math.max, mod: (a, b) => a - b * Math.floor(a / b), atan2: Math.atan2, root: (x, k) => x < 0 && k % 2 ? -((-x) ** (1 / k)) : x ** (1 / k), choose: (a, b) => { let r = 1; for (let i = 1; i <= b; i++) r = r * (a - b + i) / i; return Math.round(r); },
};
const SAME = { arcsin: 'asin', arccos: 'acos', arctan: 'atan', cosec: 'csc', lg: 'log' };
const CONST = { pi: Math.PI, e: Math.E, tau: Math.PI * 2 };
const N = v => ({ k: 'n', v }), V = s => ({ k: 'v', s }), F = (f, ...a) => ({ k: 'f', f, a });
const op = k => (a, b) => ({ k, a, b });
const add = op('+'), sub = op('-'), mul = op('*'), div = op('/'), pow = op('^'), neg = a => ({ k: '~', a });
const is = (e, v) => e.k === 'n' && e.v === v;

const read = src => {
  const s = String(src).replace(/[−–]/g, '-').replace(/[×·]/g, '*').replace(/÷/g, '/').replace(/π/g, 'pi').replace(/τ/g, 'tau').replace(/√/g, 'sqrt').replace(/\*\*/g, '^').replace(/²/g, '^2').replace(/³/g, '^3').replace(/°/g, '*pi/180');
  const names = Object.keys(FN).concat(Object.keys(SAME), Object.keys(CONST)).sort((a, b) => b.length - a.length);
  const toks = [];
  for (let i = 0; i < s.length;) {
    const c = s[i];
    if (/\s/.test(c)) { i++; continue; }
    const num = /^(\d+\.?\d*|\.\d+)(e[+-]?\d+)?/i.exec(s.slice(i));
    if (num) { const w = num[2] && !/^e[+-]?\d/.test(num[2]) ? num[1] : num[0]; toks.push(N(+w)); i += w.length; continue; }
    if (/[a-zA-Zα-ω]/.test(c)) {
      const rest = s.slice(i), name = names.find(w => rest.startsWith(w));
      if (name) { i += name.length; toks.push(name in CONST ? { k: 'v', s: name } : { k: 'fn', f: SAME[name] || name }); continue; }
      const v = /^[a-zA-Zα-ω](_\w+)?/.exec(rest)[0];
      toks.push(V(v)); i += v.length; continue;
    }
    if ('+-*/^(),!|'.includes(c)) { toks.push(c); i++; continue; }
    bad(`I can't read "${c}" in ${src}`);
  }
  let p = 0, bars = 0;
  const peek = () => toks[p], eat = c => toks[p] === c && (p++, true);
  const starts = t => t !== undefined && (typeof t === 'object' || t === '(' || (t === '|' && !bars));
  const sums = () => { let a = prod(); for (;;) { if (eat('+')) a = add(a, prod()); else if (eat('-')) a = sub(a, prod()); else return a; } };
  const prod = () => { let a = unary(); for (;;) { if (eat('*')) a = mul(a, unary()); else if (eat('/')) a = div(a, unary()); else if (starts(peek())) a = mul(a, power()); else return a; } };
  const unary = () => eat('-') ? neg(unary()) : eat('+') ? unary() : power();
  const power = () => { let a = atom(); while (eat('!')) a = F('fact', a); return eat('^') ? pow(a, unary()) : a; };
  const atom = () => {
    const t = toks[p++];
    if (t === '(') { const b = bars; bars = 0; const a = sums(); bars = b; if (!eat(')')) bad(`A bracket isn't closed in ${src}`); return a; }
    if (t === '|') { bars++; const a = sums(); if (!eat('|')) bad(`A | isn't closed in ${src}`); bars--; return F('abs', a); }
    if (t === undefined) bad(String(src).trim() ? `${src} stops too soon` : 'There\'s nothing to work out');
    if (typeof t === 'string') bad(`"${t}" is out of place in ${src}`);
    if (t.k !== 'fn') return t;
    let up = null;
    if (eat('^')) up = unary();
    let a;
    if (eat('(')) { const b = bars; bars = 0; a = [sums()]; while (eat(',')) a.push(sums()); bars = b; if (!eat(')')) bad(`A bracket isn't closed in ${src}`); }
    else { let x = power(); while (starts(peek()) && peek().k !== 'fn') x = mul(x, power()); a = [x]; }
    // sin^-1 is the inverse, sin^2 the square.
    if (up && up.k === '~' && is(up.a, 1) && ('a' + t.f) in FN) return F('a' + t.f, ...a);
    return up ? pow(F(t.f, ...a), up) : F(t.f, ...a);
  };
  const e = sums();
  if (p < toks.length) bad(`"${typeof toks[p] === 'string' ? toks[p] : toks[p].s ?? toks[p].v ?? toks[p].f}" is out of place in ${src}`);
  return e;
};

const run = (e, at) => {
  switch (e.k) {
    case 'n': return e.v;
    case 'v': return at && e.s in at ? +at[e.s] : e.s in CONST ? CONST[e.s] : NaN;
    case '~': return -run(e.a, at);
    case '+': return run(e.a, at) + run(e.b, at);
    case '-': return run(e.a, at) - run(e.b, at);
    case '*': return run(e.a, at) * run(e.b, at);
    case '/': return run(e.a, at) / run(e.b, at);
    case '^': return run(e.a, at) ** run(e.b, at);
    default: return FN[e.f](...e.a.map(a => run(a, at)));
  }
};

const LEVEL = { '+': 1, '-': 1, '~': 2, '*': 3, '/': 3, '^': 5 };
const level = e => e.k === 'n' && (e.v < 0 || e.v % 1) ? (e.v < 0 ? 2 : 6) : LEVEL[e.k] || 6;
const say = (e, least = 0) => {
  const t = (() => { switch (e.k) {
    case 'n': return String(+e.v.toPrecision(12)); case 'v': return e.s;
    case '~': return '-' + say(e.a, 3); case '+': return e.b.k === '~' ? `${say(e.a, 1)} - ${say(e.b.a, 2)}` : `${say(e.a, 1)} + ${say(e.b, 1)}`; case '-': return `${say(e.a, 1)} - ${say(e.b, 2)}`;
    case '*': return `${say(e.a, 3)}*${say(e.b, e.b.k === '*' ? 3 : 4)}`; case '/': return `${say(e.a, 3)}/${say(e.b, 4)}`; case '^': return `${say(e.a, 6)}^${say(e.b, 6)}`;
    default: return `${e.f}(${e.a.map(a => say(a)).join(', ')})`; } })();
  return level(e) < least ? `(${t})` : t;
};
const GREEK = 'alpha beta gamma delta epsilon theta lambda mu rho sigma phi omega pi tau'.split(' ');
const tex = (e, least = 0) => {
  const wrapd = s => `\\left(${s}\\right)`;
  const t = (() => { switch (e.k) {
    case 'n': return texnum(e.v);
    case 'v': return GREEK.includes(e.s) ? '\\' + e.s : e.s.replace(/_(\w+)/, '_{$1}');
    case '~': return '-' + tex(e.a, 3);
    case '+': return e.b.k === '~' ? `${tex(e.a, 1)} - ${tex(e.b.a, 2)}` : `${tex(e.a, 1)} + ${tex(e.b, 1)}`;
    case '-': return `${tex(e.a, 1)} - ${tex(e.b, 2)}`;
    case '*': { const a = tex(e.a, 3), b = tex(e.b, 3); return a + (/^(\d|\\frac\{\d|-)/.test(b) || (/\d$/.test(a) && /^\d/.test(b)) ? ' \\cdot ' : /[a-z]$/i.test(a) && /^[a-z]/i.test(b) ? ' ' : ' ') + b; }
    case '/': return `\\frac{${tex(e.a)}}{${tex(e.b)}}`;
    case '^': return e.a.k === 'f' && e.a.a.length === 1 && !['sqrt', 'abs', 'exp', 'fact', 'cbrt', 'floor', 'ceil'].includes(e.a.f) ? tex(e.a).replace(/^(\\[a-zA-Z]+|\\operatorname\{\w+\})/, `$1^{${tex(e.b)}}`) : `${e.a.k === '/' || (e.a.k === 'n' && e.a.v % 1) ? wrapd(tex(e.a)) : tex(e.a, 6)}^{${tex(e.b)}}`;
    default: {
      const a = e.a.map(x => tex(x)), x = a[0];
      if (e.f === 'sqrt') return `\\sqrt{${x}}`; if (e.f === 'cbrt') return `\\sqrt[3]{${x}}`; if (e.f === 'root') return `\\sqrt[${a[1]}]{${x}}`;
      if (e.f === 'abs') return `\\left|${x}\\right|`; if (e.f === 'exp') return `e^{${x}}`; if (e.f === 'fact') return `${tex(e.a[0], 6)}!`;
      if (e.f === 'floor') return `\\lfloor ${x} \\rfloor`; if (e.f === 'ceil') return `\\lceil ${x} \\rceil`; if (e.f === 'choose') return `\\binom{${a[0]}}{${a[1]}}`;
      const name = /^a(sin|cos|tan)$/.test(e.f) ? '\\arc' + e.f.slice(1) : ['sin', 'cos', 'tan', 'sec', 'csc', 'cot', 'sinh', 'cosh', 'tanh', 'ln', 'log', 'min', 'max'].includes(e.f) ? '\\' + e.f : `\\operatorname{${e.f}}`;
      return a.length === 1 && level(e.a[0]) >= 6 && e.a[0].k !== 'f' ? `${name} ${x}` : `${name}\\left(${a.join(', ')}\\right)`;
    } } })();
  return level(e) < least ? wrapd(t) : t;
};
const has = (e, s) => e.k === 'v' ? e.s === s : e.k === 'f' ? e.a.some(a => has(a, s)) : e.k === 'n' ? false : has(e.a, s) || (e.b ? has(e.b, s) : false);
const names = (e, out = new Set()) => { if (e.k === 'v') { if (!(e.s in CONST)) out.add(e.s); } else if (e.k === 'f') e.a.forEach(a => names(a, out)); else if (e.k !== 'n') { names(e.a, out); if (e.b) names(e.b, out); } return out; };
const degree = e => { switch (e.k) { case 'n': return 0; case 'v': return e.s in CONST ? 0 : 1; case '^': return e.b.k === 'n' ? degree(e.a) * e.b.v : 50; case '*': return degree(e.a) + degree(e.b); case '/': return degree(e.a) - degree(e.b); case '~': return degree(e.a); case 'f': return 0.5; default: return Math.max(degree(e.a), degree(e.b)); } };

/** Tidies: like terms together, like factors together, noughts and ones gone. */
const tidy = e => {
  if (e.k === 'n' || e.k === 'v') return e;
  if (e.k === 'f') {
    const a = e.a.map(tidy), x = a[0];
    if (x.k === 'n') {
      if (x.v === 0 && ['sin', 'tan', 'asin', 'atan', 'sinh', 'tanh', 'sqrt', 'abs'].includes(e.f)) return N(0);
      if (x.v === 0 && ['cos', 'exp', 'cosh', 'sec'].includes(e.f)) return N(1);
      if (x.v === 1 && ['ln', 'log'].includes(e.f)) return N(0);
      const v = FN[e.f](...a.map(q => q.k === 'n' ? q.v : NaN));
      if (Number.isInteger(v) && ['sqrt', 'cbrt', 'abs', 'fact', 'root', 'log', 'min', 'max', 'floor', 'ceil', 'round', 'mod', 'choose'].includes(e.f)) return N(v);
    }
    if (e.f === 'ln' && x.k === 'v' && x.s === 'e') return N(1);
    if (e.f === 'ln' && x.k === 'f' && x.f === 'exp') return x.a[0];
    if (e.f === 'exp' && x.k === 'f' && x.f === 'ln') return x.a[0];
    return { ...e, a };
  }
  if ('+-~'.includes(e.k)) {
    const terms = new Map();
    const walk = (x, s) => {
      if (x.k === '+') { walk(x.a, s); walk(x.b, s); return; }
      if (x.k === '-') { walk(x.a, s); walk(x.b, -s); return; }
      if (x.k === '~') { walk(x.a, -s); return; }
      const [c, r] = coef(x);
      if (r && c !== 1 && '+-~'.includes(r.k)) { walk(r, s * c); return; }
      const id = r ? say(r) : '', was = terms.get(id);
      if (was) was[0] += s * c; else terms.set(id, [s * c, r]);
    };
    const flat = x => '+-~'.includes(x.k) ? { ...x, a: flat(x.a), ...(x.b ? { b: flat(x.b) } : {}) } : tidy(x);
    walk(flat(e), 1);
    const all = [...terms.values()].filter(t => Math.abs(t[0]) > 1e-12).sort((a, b) => (b[1] ? degree(b[1]) : -1) - (a[1] ? degree(a[1]) : -1));
    if (!all.length) return N(0);
    // One that isn't taken away reads better first.
    if (all[0][0] < 0) { const i = all.findIndex(t => t[0] > 0); if (i > 0 && all.length === 2) all.unshift(...all.splice(i, 1)); }
    return all.map(([c, r]) => [c < 0, r ? (Math.abs(c) === 1 ? r : join(Math.abs(c), r)) : N(Math.abs(c))]).reduce((s, [m, t]) => s ? (m ? sub(s, t) : add(s, t)) : m ? (t.k === 'n' ? N(-t.v) : neg(t)) : t, null);
  }
  // A product: a number, and each base with its power.
  let c = 1; const fs = new Map();
  const take = (x, up) => {
    if (x.k === '*') { take(x.a, up); take(x.b, up); return; }
    if (x.k === '/') { take(x.a, up); take(x.b, -up); return; }
    if (x.k === '~') { if (up % 2) c = -c; take(x.a, up); return; }
    if (x.k === 'n') { c *= x.v ** up; return; }
    if (x.k === '^' && x.b.k === 'n') { const b = x.a; if (Number.isInteger(x.b.v) || b.k === 'v') { take(b, up * x.b.v); return; } }
    const base = x.k === 'f' && x.f === 'sqrt' && x.a[0].k !== 'n' ? [x.a[0], up / 2] : [x, up];
    const id = say(base[0]), was = fs.get(id);
    if (was) was[1] += base[1]; else fs.set(id, base);
  };
  if (e.k === '^') {
    const a = tidy(e.a), b = tidy(e.b);
    if (is(b, 0)) return N(1); if (is(b, 1)) return a;
    if (a.k === 'v' && a.s === 'e') return tidy(F('exp', b));
    if (a.k === 'n' && b.k === 'n') { const v = a.v ** b.v; if (Number.isFinite(v) && (fraction(v, 200) || Math.abs(v) < 1e-9)) return N(v); return pow(a, b); }
    if (b.k !== 'n' || !(Number.isInteger(b.v) || a.k === 'v' || a.k === '^') || '+-'.includes(a.k)) return pow(a, b);
    take(pow(a, b), 1);
  } else { take(tidy(e.a), 1); take(tidy(e.b), e.k === '/' ? -1 : 1); }
  if (c === 0) return N(0);
  const up = [], down = [];
  for (const [b, p] of fs.values()) { if (!p) continue; const q = Math.abs(p), t = q === 1 ? b : q === 0.5 ? F('sqrt', b) : pow(b, N(q)); (p > 0 ? up : down).push(t); }
  const order = a => a.sort((x, y) => (x.k === 'f' || (x.k === '^' && x.a.k === 'f') ? 1 : 0) - (y.k === 'f' || (y.k === '^' && y.a.k === 'f') ? 1 : 0));
  const f = fraction(c, 200) || [c, 1], many = a => order(a).reduce((s, x) => s ? mul(s, x) : x, null);
  const top = many(up), bot = many(down), m = Math.abs(f[0]);
  const t = top ? (m === 1 ? top : mul(N(m), top)) : N(m), b = bot ? (f[1] === 1 ? bot : mul(N(f[1]), bot)) : f[1] === 1 ? null : N(f[1]);
  const r = b ? (t.k === 'n' && b.k === 'n' ? N(t.v / b.v) : div(t, b)) : t;
  return f[0] < 0 ? (r.k === 'n' ? N(-r.v) : neg(r)) : r;
};
const coef = e => {
  if (e.k === 'n') return [e.v, null];
  if (e.k === '~') { const [c, r] = coef(e.a); return [-c, r]; }
  if (e.k === '*') { const [c, r] = coef(e.a); if (c !== 1 || !r) return [c, r ? mul(r, e.b) : e.b]; }
  if (e.k === '/' && e.b.k === 'n') { const [c, r] = coef(e.a); return [c / e.b.v, r]; }
  if (e.k === '/') { const [c, r] = coef(e.a); if (c !== 1) return [c, div(r || N(1), e.b)]; }
  return [1, e];
};
const join = (c, r) => { const f = fraction(c, 200); if (f && f[1] > 1) return div(f[0] === 1 ? r : mul(N(f[0]), r), N(f[1])); return r.k === '/' ? div(is(r.a, 1) ? N(c) : mul(N(c), r.a), r.b) : mul(N(c), r); };

const slope = (e, x, used) => {
  const d = a => slope(a, x, used), u = s => used.add(s);
  if (!has(e, x)) return N(0);
  switch (e.k) {
    case 'v': return N(1);
    case '~': return neg(d(e.a));
    case '+': return add(d(e.a), d(e.b));
    case '-': return sub(d(e.a), d(e.b));
    case '*': if (has(e.a, x) && has(e.b, x)) u('product'); return add(mul(d(e.a), e.b), mul(e.a, d(e.b)));
    case '/': if (!has(e.b, x)) return div(d(e.a), e.b); u('quotient'); return div(sub(mul(d(e.a), e.b), mul(e.a, d(e.b))), pow(e.b, N(2)));
    case '^': {
      if (!has(e.b, x)) { u('power'); if (e.a.k !== 'v') u('chain'); return mul(mul(e.b, pow(e.a, sub(e.b, N(1)))), d(e.a)); }
      u('exponential');
      if (!has(e.a, x)) return mul(mul(e, F('ln', e.a)), d(e.b));
      return mul(e, add(mul(d(e.b), F('ln', e.a)), mul(e.b, div(d(e.a), e.a))));
    }
  }
  const a = e.a[0], one = N(1), sq = pow(a, N(2));
  const by = {
    sin: () => F('cos', a), cos: () => neg(F('sin', a)), tan: () => pow(F('sec', a), N(2)), sec: () => mul(F('sec', a), F('tan', a)), csc: () => neg(mul(F('csc', a), F('cot', a))), cot: () => neg(pow(F('csc', a), N(2))),
    asin: () => div(one, F('sqrt', sub(one, sq))), acos: () => neg(div(one, F('sqrt', sub(one, sq)))), atan: () => div(one, add(one, sq)),
    sinh: () => F('cosh', a), cosh: () => F('sinh', a), tanh: () => sub(one, pow(F('tanh', a), N(2))),
    exp: () => e, ln: () => div(one, a), log: () => div(one, mul(a, F('ln', N(10)))), sqrt: () => div(one, mul(N(2), F('sqrt', a))), cbrt: () => div(one, mul(N(3), pow(F('cbrt', a), N(2)))), abs: () => F('sign', a),
  }[e.f] || bad(`I don't know how to differentiate ${e.f}`);
  u(/^(a?(sin|cos|tan|sec|csc|cot)h?)$/.test(e.f) ? 'trig' : e.f === 'exp' ? 'exponential' : e.f === 'ln' || e.f === 'log' ? 'logarithm' : 'power');
  if (a.k !== 'v') u('chain');
  return mul(by(), d(a));
};

/** What multiplies each power of `x`, from the constant up, or null when it isn't a polynomial. */
const powers = (e, x) => {
  const zip = (a, b, s) => range(0, Math.max(a.length, b.length) - 1).map(i => (a[i] || 0) + s * (b[i] || 0));
  const times = (a, b) => { const r = Array(a.length + b.length - 1).fill(0); a.forEach((p, i) => b.forEach((q, j) => { r[i + j] += p * q; })); return r; };
  const go = q => {
    if (!has(q, x)) { const v = run(q); return Number.isFinite(v) ? [v] : null; }
    if (q.k === 'v') return [0, 1];
    if (q.k === 'f') return null;
    const a = go(q.a); if (!a) return null;
    if (q.k === '~') return a.map(v => -v);
    const b = go(q.b); if (!b) return null;
    if (q.k === '+') return zip(a, b, 1); if (q.k === '-') return zip(a, b, -1); if (q.k === '*') return times(a, b);
    if (q.k === '/') return b.length === 1 && b[0] ? a.map(v => v / b[0]) : null;
    if (b.length > 1 || !Number.isInteger(b[0]) || b[0] < 0 || b[0] > 12) return null;
    let r = [1]; for (let i = 0; i < b[0]; i++) r = times(r, a); return r;
  };
  const r = go(e); if (!r) return null;
  while (r.length > 1 && Math.abs(r[r.length - 1]) < 1e-12) r.pop();
  return r;
};

class Expr {
  constructor(e) { this.e = e; }
  /** Worked out, with `at({ x: 2 })` or `f(2)` for one name. */
  at(v) { return run(this.e, v); }
  f(x, name = 'x') { return run(this.e, { [name]: x }); }
  get value() { return run(this.e); }
  get names() { return [...names(this.e)]; }
  has(x) { return has(this.e, x); }
  get tex() { return tex(this.e); }
  get text() { return say(this.e); }
  tidy() { return new Expr(tidy(this.e)); }
  diff(x = 'x') { const used = new Set(), r = new Expr(tidy(slope(this.e, x, used))); r.rules = [...used]; return r; }
  poly(x = 'x') { return powers(this.e, x); }
  minus(o) { return new Expr(sub(this.e, o.e)); }
  put(x, v) { const go = e => e.k === 'v' && e.s === x ? (typeof v === 'number' ? N(v) : v.e) : e.k === 'f' ? { ...e, a: e.a.map(go) } : e.k === 'n' || e.k === 'v' ? e : { ...e, a: go(e.a), ...(e.b ? { b: go(e.b) } : {}) }; return new Expr(go(this.e)); }
  /** Where it's nought between two ends, by looking. */
  roots(from = -20, to = 20, x = 'x') { return zeros(v => this.f(v, x), from, to); }
}
G.calc = s => s instanceof Expr ? s : new Expr(read(s));
G.zeros = (f, from = -20, to = 20) => {
  const out = [], k = 1600, h = (to - from) / k, put = v => { const r = Math.abs(v - Math.round(v)) < 1e-9 ? Math.round(v) : v; if (!out.some(o => Math.abs(o - r) < 1e-6)) out.push(r + 0); };
  let a = from, fa = f(a);
  for (let i = 1; i <= k; i++) {
    const b = from + i * h, fb = f(b);
    if (fa === 0) put(a);
    if (Number.isFinite(fa) && Number.isFinite(fb)) {
      if (fa * fb < 0) { let l = a, r = b; for (let j = 0; j < 80; j++) { const m = (l + r) / 2; if (f(m) * fa > 0) l = m; else r = m; } const m = (l + r) / 2; if (Math.abs(f(m)) < 1e-6 * (1 + Math.abs(fa) + Math.abs(fb))) put(m); }
      else if (fa * fb > 0) {
        // It may touch nought without crossing it.
        const m = f((a + b) / 2);
        if (Math.abs(m) < Math.abs(fa) && Math.abs(m) <= Math.abs(fb)) { let l = a, r = b; for (let j = 0; j < 90; j++) { const p = l + (r - l) / 3, q = r - (r - l) / 3; if (Math.abs(f(p)) < Math.abs(f(q))) r = q; else l = p; } const z = (l + r) / 2; if (Math.abs(f(z)) < 1e-10) put(Math.abs(z - Math.round(z * 1e4) / 1e4) < 1e-6 ? Math.round(z * 1e4) / 1e4 : z); }
      }
    }
    a = b; fa = fb;
  }
  if (fa === 0) put(a);
  return out.sort((p, q) => p - q);
};

// What Pentine calls.

const context = (b, src) => {
  const v = {}, given = JSON.parse(src.values);
  b.fields.forEach((f, i) => {
    const t = given[i] ?? f.value;
    if (f.type === 'number') {
      let x = t.trim() === '' ? NaN : +t;
      if (!Number.isFinite(x)) { try { x = calc(t).value; } catch { x = NaN; } }
      if (!Number.isFinite(x)) bad(`${f.label} has to be a number, not "${t}"`);
      v[f.key] = x;
    } else if (f.type === 'toggle') v[f.key] = /^(true|yes|on|1)$/i.test(t.trim());
    else if (f.type === 'choice') v[f.key] = f.options.find(o => o.toLowerCase() === t.trim().toLowerCase()) ?? f.value;
    else v[f.key] = t;
  });
  const body = src.body;
  return [v, { body, width: src.width, dark: src.dark, get lines() { return body.split('\n').map(s => s.trim()).filter(Boolean); }, get rows() { return csv(body); } }];
};
const changes = r => JSON.stringify(Object.entries(r || {}).map(([k, v]) => [k, typeof v === 'number' ? String(+v.toFixed(6)) : String(v)]));
return {
  about: () => JSON.stringify({ info: made.info, symbols: made.symbols, funcs: made.funcs.map(({ f, ...r }) => r), blocks: made.blocks.map(b => ({ name: b.name, title: b.title, about: b.about || '', also: b.also || '', group: b.group || '', fields: b.fields, body: b.body, start: b.start, label: b.label || '' })) }),
  draw: (i, src) => JSON.stringify(kid(made.blocks[i].draw(...context(made.blocks[i], src))) || { t: 'space', h: 0 }),
  drag: (i, src, id, x, y) => { const b = made.blocks[i]; if (!b.drag) bad(`"${b.name}" has a handle but no drag function`); return changes(b.drag(id, x, y, ...context(b, src))); },
  act: (i, src, name) => { const b = made.blocks[i]; if (!b.act) bad(`"${b.name}" has a button that acts but no act function`); return changes(b.act(name, ...context(b, src))); },
  call: (i, a) => made.funcs[i].f(...a),
};
})()
