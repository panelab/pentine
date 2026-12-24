plugin({ name: 'Tables', about: 'Tables that sort, add up and fill themselves in', author: 'Pentine', version: '1.0' });

block({
  name: 'data', title: 'Data table', group: 'Tables', also: 'sort total sum average csv spreadsheet list',
  about: 'Cells that sort by any column and add up or average the numbers. Paste a spreadsheet or a CSV in.',
  body: 'table', label: 'Headings first', start: 'Book, Pages, Hours\nCalculus, 420, 31\nLinear Algebra, 310, 22.5\nProbability, 275, 18',
  fields: [{ key: 'sort', label: 'Sort by', type: 'text', hint: 'a heading, or nothing' }, { key: 'down', label: 'Biggest first', value: true }, { key: 'foot', label: 'Last row', options: ['none', 'total', 'average'], value: 'total' }, { key: 'bars', label: 'Bars in the cells', value: false }],
  act(name, v) { return name === v.sort ? { down: !v.down } : { sort: name, down: true }; },
  draw(v, c) {
    const [head, ...all] = c.rows; if (!head) return small('Type or paste some cells in');
    const n = head.length, k = head.findIndex(h => h.toLowerCase() === v.sort.trim().toLowerCase());
    const nums = head.map((_, i) => all.length > 0 && all.every(r => !r[i] || Number.isFinite(number(r[i]))) && all.some(r => r[i]));
    const out = all.map(r => head.map((_, i) => r[i] ?? ''));
    if (k >= 0) out.sort((a, b) => (nums[k] ? (number(a[k]) || 0) - (number(b[k]) || 0) : a[k].localeCompare(b[k])) * (v.down ? -1 : 1) * (nums[k] ? 1 : -1));
    const foot = v.foot !== 'none' && nums.some(Boolean) && head.map((_, i) => { const a = all.map(r => number(r[i] ?? '')).filter(Number.isFinite); return nums[i] ? `**${fmt(v.foot === 'total' ? sum(a) : mean(a), 2)}**` : i === 0 ? `**${v.foot === 'total' ? 'Total' : 'Average'}**` : ''; });
    const most = head.map((_, i) => Math.max(1e-9, ...all.map(r => Math.abs(number(r[i] ?? '') || 0))));
    return col({ gap: 6 }, table([head, ...out, ...(foot ? [foot] : [])], { align: nums.map(x => x ? 'end' : 'start') }),
      v.bars && nums.some(Boolean) && chart({ width: c.width, kind: 'across', height: 60, labels: out.map(r => r[0]), sets: head.map((h, i) => ({ name: h, values: out.map(r => number(r[i]) || 0), i })).filter(s => nums[s.i]).slice(0, 3) }),
      head.length > 1 && row({ gap: 6, wrap: true, align: 'center' }, small('Sort by'), head.map((h, i) => button(h + (i === k ? (v.down ? ' ↓' : ' ↑') : ''), { act: h, on: i === k }))));
  },
});

// Logic: not, and, or, xor, implies, iff, in words or signs.
const logic = src => {
  const t = src.replace(/<->|<=>|⇔|↔|\biff\b/gi, '=').replace(/->|=>|→|⇒|\bimplies\b/gi, '>').replace(/¬|~|!|\bnot\b/gi, '!').replace(/∧|&&?|\band\b|\^/gi, '&').replace(/∨|\|\|?|\bor\b/gi, '|').replace(/⊕|\bxor\b/gi, '%').replace(/\s/g, '');
  let p = 0; const LEVELS = ['=', '>', '|', '%', '&'];
  const at = k => { if (k === LEVELS.length) return not(); let a = at(k + 1); while (t[p] === LEVELS[k]) { p++; const b = LEVELS[k] === '>' ? at(k) : at(k + 1); a = { o: LEVELS[k], a, b }; } return a; };
  const not = () => { if (t[p] === '!') { p++; return { o: '!', a: not() }; } if (t[p] === '(') { p++; const a = at(0); if (t[p++] !== ')') throw new Error(`A bracket isn't closed in ${src}`); return a; } if (/[a-z]/i.test(t[p] || '')) return { o: 'v', s: t[p++] }; throw new Error(t[p] ? `"${t[p]}" is out of place in ${src}` : `${src} stops too soon`); };
  const e = at(0); if (p < t.length) throw new Error(`"${t[p]}" is out of place in ${src}`); return e;
};
const SIGN = { '=': '\\Leftrightarrow', '>': '\\Rightarrow', '|': '\\lor', '%': '\\oplus', '&': '\\land' };
const works = (e, s) => { switch (e.o) { case 'v': return /t/i.test(e.s) && !(e.s in s) ? true : !!s[e.s]; case '!': return !works(e.a, s); case '&': return works(e.a, s) && works(e.b, s); case '|': return works(e.a, s) || works(e.b, s); case '%': return works(e.a, s) !== works(e.b, s); case '>': return !works(e.a, s) || works(e.b, s); default: return works(e.a, s) === works(e.b, s); } };
const shown = (e, in_) => e.o === 'v' ? e.s : e.o === '!' ? '\\lnot ' + shown(e.a, true) : (s => in_ ? `(${s})` : s)(`${shown(e.a, true)} ${SIGN[e.o]} ${shown(e.b, true)}`);
const letters = (e, s = new Set()) => { if (e.o === 'v') s.add(e.s); else { letters(e.a, s); if (e.b) letters(e.b, s); } return s; };
block({
  name: 'truth-table', title: 'Truth table', group: 'Tables', also: 'logic boolean and or not xor implies proposition',
  about: 'Every case of some logic, worked out. Words or signs: p and (q or not r), p -> q.',
  body: 'text', label: 'One a line', start: 'p -> q\nnot p or q', fields: [{ key: 'as', label: 'Shown as', options: ['T F', '1 0'] }],
  draw(v, c) {
    const es = c.lines.map(logic), xs = [...new Set(es.flatMap(e => [...letters(e)]))].sort();
    if (!es.length) return small('Write some logic, like p and q');
    if (xs.length > 5) throw new Error('Five letters is the most there\'s room for');
    const [T, F] = v.as.split(' '), all = range(0, 2 ** xs.length - 1).map(i => Object.fromEntries(xs.map((x, k) => [x, !(i >> (xs.length - 1 - k) & 1)])));
    const vals = es.map(e => all.map(s => works(e, s)));
    const said = es.length > 1 && vals.every(a => a.every((q, i) => q === vals[0][i])) ? 'These always agree, so they say the same thing.' : es.length === 1 ? (vals[0].every(Boolean) ? 'Always true: a tautology.' : vals[0].some(Boolean) ? '' : 'Never true: a contradiction.') : '';
    return col({ gap: 6 }, table([[...xs.map(x => `$${x}$`), ...es.map(e => `$${shown(e)}$`)], ...all.map((s, i) => [...xs.map(x => s[x] ? T : F), ...vals.map(a => a[i] ? `**${T}**` : F)])], { align: Array(xs.length + es.length).fill('middle') }), said && small(said));
  },
});

block({
  name: 'values', title: 'Table of values', group: 'Tables', also: 'function trig sine table degrees numbers',
  about: 'Fills in a table from functions of x, in steps. Handy for trigonometry with degrees on.',
  body: 'text', label: 'Functions of x, one a line', start: 'sin x\ncos x\ntan x',
  fields: [{ key: 'from', value: 0 }, { key: 'to', value: 90 }, { key: 'step', value: 15 }, { key: 'degrees', label: 'x is in degrees', value: true }],
  draw(v, c) {
    if (!(v.step > 0)) throw new Error('The step has to be more than nought');
    const fs = c.lines.map(calc), xs = range(v.from, v.to, v.step).slice(0, 60);
    const show = q => { if (Math.abs(q) > 1e12) return 'undefined'; if (Math.abs(q) < 1e-12) return '0'; const s = q * q; if (Math.abs(q) < 3 && !fraction(q, 12) && fraction(s, 12)) { const [a, b] = fraction(s, 12), [o, i] = surd(a * b), g = gcd(o, b), t = `${o === g ? '' : o / g}\\sqrt{${i}}`; return `$${q < 0 ? '-' : ''}${b === g ? t : `\\frac{${t}}{${b / g}}`}$`; } const f = fraction(q, 12); return f && f[1] > 1 ? `$${texnum(q)}$` : fmt(q); };
    return table([['$x$', ...fs.map(f => `$${f.tex}$`)], ...xs.map(x => [v.degrees ? `${fmt(x)}°` : fmt(x), ...fs.map(f => show(f.f(v.degrees ? x * Math.PI / 180 : x)))])], { align: ['end', ...fs.map(() => 'end')] });
  },
});

block({
  name: 'compare', title: 'Compare', group: 'Tables', also: 'decision matrix score weigh options pros cons choose',
  about: 'Marks a few options against what matters, weighs them up and says which comes out ahead.',
  body: 'table', label: 'What matters, how much, then a mark for each option', start: 'What matters, Weight, Rust, Go, Python\nSpeed, 3, 9, 7, 4\nEasy to learn, 2, 4, 8, 9\nLibraries, 2, 7, 7, 10',
  draw(v, c) {
    const [head, ...all] = c.rows; if (!head || head.length < 3) return small('It needs a heading for each option');
    const w = all.map(r => number(r[1]) || 0), W = sum(w) || 1, names = head.slice(2), scores = names.map((_, i) => sum(all.map((r, k) => w[k] * (number(r[i + 2] ?? '') || 0))) / W), best = Math.max(...scores);
    return col({ gap: 10 }, table([head, ...all, ['**Score**', '', ...scores.map(s => s === best ? `**${fmt(s, 1)}**` : fmt(s, 1))]], { align: ['start', ...head.slice(1).map(() => 'end')] }),
      picture(c.width, names.length * 26 + 4, p => names.forEach((n, i) => { const y = 14 + i * 26, k = scores[i] / Math.max(best, 1e-9), win = scores[i] === best; p.text(108, y, n, { at: 'end', size: 12.5, bold: win }).rect(118, y - 8, Math.max(2, (c.width - 170) * k), 16, { fill: win ? 'accent' : 'grey/40', radius: 4 }).text(126 + (c.width - 170) * k, y, fmt(scores[i], 1), { size: 12, color: 'muted' }); })));
  },
});
