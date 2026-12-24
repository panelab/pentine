plugin({ name: 'Maths', about: 'Equations solved step by step, derivatives, trigonometry, triangles and matrices', author: 'Pentine', version: '1.0' });

// Equations.

const straight = (m, b) => calc(`${+m.toFixed(4)}*x + ${+b.toFixed(4)}`).tidy().text;
const eachRoot = (rs, x) => rs.map((r, i) => `${x}${rs.length > 1 ? `_{${i + 1}}` : ''} ${fraction(r, 200) ? '=' : '\\approx'} ${texnum(r)}`).join(', \\quad ');
const poly = (c, x) => { let e = '0'; c.forEach((v, i) => { if (v) e += ` + (${v})*${x}^${i}`; }); return calc(e).tidy().tex; };

const solve = (src, from, to) => {
  const [l, r, more] = src.split('=');
  if (r === undefined || more !== undefined) throw new Error('An equation has one = in it, like 2x + 3 = 7');
  const a = calc(l), b = calc(r), names = [...new Set([...a.names, ...b.names])];
  if (!names.length) return [math(`${a.tex} = ${b.tex}`), text(Math.abs(a.value - b.value) < 1e-9 ? 'This is true.' : 'This isn\'t true.', { bold: true })];
  const x = names.includes('x') ? 'x' : names[0];
  if (names.length > 1) throw new Error(`There's more than one unknown here: ${names.join(', ')}. Use a system of equations for those`);
  const f = a.minus(b), c = f.poly(x), out = [], step = (why, t) => out.push(row({ gap: 16, align: 'center' }, col({ w: 150 }, small(why)), col({ grow: 1 }, math(t, { align: 'start' }))));
  step('The equation', `${a.tex} = ${b.tex}`);
  if (c && c.length === 1) return [...out, text(Math.abs(c[0]) < 1e-9 ? 'Every number works.' : 'Nothing works: the two sides never meet.', { bold: true })];
  if (c && c.length === 2) {
    const [q, p] = c;
    if (q) step(q > 0 ? `Take ${fmt(q)} from both sides` : `Add ${fmt(-q)} to both sides`, `${poly([0, p], x)} = ${texnum(-q)}`);
    if (p !== 1) step(`Divide both sides by ${fmt(p)}`, `${x} = ${texnum(-q / p)}`);
    return [...out, answer(`${x} = ${texnum(-q / p)}`)];
  }
  if (c && c.length === 3) {
    let [k, m, n] = c;
    const whole = [k, m, n].map(v => fraction(v, 200));
    if (whole.every(Boolean)) { const q = whole.reduce((s, w) => s * w[1] / gcd(s, w[1]), 1), g = [k, m, n].reduce((s, v) => gcd(s, Math.round(v * q)), 0); const by = (n < 0 ? -1 : 1) * q / g; [k, m, n] = [k, m, n].map(v => Math.round(v * by)); }
    step('Everything on one side', `${poly([k, m, n], x)} = 0`);
    const d = m * m - 4 * n * k;
    step('The discriminant', `b^2 - 4ac = ${m < 0 ? `(${texnum(m)})` : texnum(m)}^2 - 4 \\cdot ${texnum(n)} \\cdot ${k < 0 ? `(${texnum(k)})` : texnum(k)} = ${texnum(d)}`);
    if (d < 0) {
      step('The formula', `${x} = \\frac{${texnum(-m)} \\pm \\sqrt{${texnum(d)}}}{${texnum(2 * n)}}`);
      return [...out, answer(`${x} = ${m ? texnum(-m / 2 / n) : ''} \\pm ${root(-d, 2 * n)}\\,i`), small('It never crosses the axis, so the answers are complex.')];
    }
    const s = Math.sqrt(d), rs = d ? [(-m - s) / 2 / n, (-m + s) / 2 / n].sort((p, q) => p - q) : [-m / 2 / n];
    step('The formula', `${x} = \\frac{-b \\pm \\sqrt{b^2 - 4ac}}{2a} = \\frac{${texnum(-m)} \\pm \\sqrt{${texnum(d)}}}{${texnum(2 * n)}}`);
    const neat = rs.every(v => fraction(v, 200));
    if (neat && d) step('In factors', `${n === 1 ? '' : texnum(n)}${rs.map(v => `\\left(${poly([-v, 1], x)}\\right)`).join('')} = 0`);
    if (!neat && Number.isInteger(d)) step('Exactly', `${x} = ${m ? texnum(-m / 2 / n) : ''} \\pm ${root(d, 2 * n)}`);
    return [...out, answer(eachRoot(rs, x))];
  }
  const rs = f.roots(from, to, x);
  step('Everything on one side', `${f.tidy().tex} = 0`);
  if (!rs.length) return [...out, text(`Nothing between ${fmt(from)} and ${fmt(to)} makes it true.`, { bold: true })];
  const pi = rs.filter(v => fraction(v / Math.PI, 24)).length > rs.length / 2;
  out.push(small(`Found by looking between ${fmt(from)} and ${fmt(to)}.`));
  return [...out, answer(rs.slice(0, 8).map((v, i) => `${x}${rs.length > 1 ? `_{${i + 1}}` : ''} = ${pi ? texpi(v) : texnum(v)}`).join(', \\quad ') + (rs.length > 8 ? ', \\ldots' : ''))];
};
const root = (d, q) => { if (!Number.isInteger(d)) return texnum(Math.sqrt(d) / q); let [o, i] = surd(d); const g = gcd(o, q); o /= g; q = Math.abs(q / g); const t = i === 1 ? String(o) : `${o === 1 ? '' : o}\\sqrt{${i}}`; return q === 1 ? t : `\\frac{${t}}{${q}}`; };
const answer = t => card({ color: 'green' }, math(t));

block({
  name: 'equation', title: 'Solve an equation', group: 'Maths', also: 'algebra quadratic linear roots solver x unknown',
  about: 'Type an equation and see it solved a step at a time. Straight lines and quadratics are worked out exactly, anything else is searched.',
  fields: [
    { key: 'solve', label: 'Equation', type: 'text', value: '2x^2 - 5x = 3', hint: 'sin(x) = 1/2 works too' },
    { key: 'steps', label: 'Show steps', value: true }, { key: 'graph', label: 'Show graph', value: false },
    { key: 'from', label: 'Look from', value: -10 }, { key: 'to', label: 'to', value: 10 },
  ],
  draw(v, c) {
    const out = solve(v.solve, Math.min(v.from, v.to), Math.max(v.from, v.to));
    const [l, r] = v.solve.split('=');
    const x = calc(l).minus(calc(r)).names[0], as = t => (x && x !== 'x' ? calc(t).put(x, calc('x')) : calc(t)).text;
    return col({ gap: 6 }, v.steps ? out : out.slice(out.findIndex(o => o.t !== 'row')), v.graph && x && plot([`y = ${as(l)}`, `y = ${as(r)}`]));
  },
});

block({
  name: 'system', title: 'System of equations', group: 'Maths', also: 'simultaneous linear equations unknowns algebra',
  about: 'Two or more straight-line equations, solved together by elimination.',
  body: 'text', label: 'Equations, one a line', start: 'x + y = 10\n2x - y = 5',
  fields: [{ key: 'graph', label: 'Show graph', value: true }],
  draw(v, c) {
    const eqs = c.lines.map(l => { const [a, b] = l.split('='); if (b === undefined) throw new Error(`"${l}" has no = in it`); return calc(a).minus(calc(b)); });
    const xs = [...new Set(eqs.flatMap(e => e.names))].sort();
    const zero = Object.fromEntries(xs.map(x => [x, 0]));
    const m = eqs.map((e, i) => { const k = e.at(zero); return [...xs.map(x => { const p = e.at({ ...zero, [x]: 1 }) - k, q = e.at({ ...zero, [x]: 2 }) - k; if (Math.abs(q - 2 * p) > 1e-9) throw new Error(`"${c.lines[i]}" isn't a straight line in ${x}`); return p; }), -k]; });
    const show = m => `\\left[\\begin{array}{${'r'.repeat(xs.length)}|r} ${m.map(r => r.map(q => texnum(q)).join(' & ')).join(' \\\\ ')} \\end{array}\\right]`;
    const first = show(m), n = xs.length;
    let row_ = 0; const lead = [];
    for (let k = 0; k < n && row_ < m.length; k++) {
      let best = row_; for (let i = row_; i < m.length; i++) if (Math.abs(m[i][k]) > Math.abs(m[best][k])) best = i;
      if (Math.abs(m[best][k]) < 1e-10) continue;
      [m[row_], m[best]] = [m[best], m[row_]];
      const d = m[row_][k]; m[row_] = m[row_].map(q => q / d);
      m.forEach((r, i) => { if (i !== row_ && r[k]) { const f = r[k]; m[i] = r.map((q, j) => { const w = q - f * m[row_][j]; return Math.abs(w) < 1e-10 ? 0 : w; }); } });
      lead.push(k); row_++;
    }
    const none = m.some(r => r.slice(0, n).every(q => Math.abs(q) < 1e-10) && Math.abs(r[n]) > 1e-9);
    const say = none ? text('No values work for all of them.', { bold: true }) : lead.length < n ? text('There are endlessly many answers: one of these follows from the others.', { bold: true }) : card({ color: 'green' }, math(xs.map((x, i) => `${x} = ${texnum(m[i][n])}`).join(', \\quad ')));
    const flat = n === 2 && v.graph && eqs.map(e => { const k = e.at(zero), a = e.at({ ...zero, [xs[0]]: 1 }) - k, b = e.at({ ...zero, [xs[1]]: 1 }) - k; return b ? `y = ${straight(-a / b, -k / b)}` : null; }).filter(Boolean);
    const at = !none && lead.length === 2 && n === 2 ? [m[0][2], m[1][2]] : null, reach = q => Math.max(5, Math.ceil(Math.abs(q) * 1.4)), w = at ? reach(at[0]) : 10, h = at ? reach(at[1]) : 10;
    return col({ gap: 8 }, math(`\\begin{cases} ${c.lines.map(l => l.split('=').map(s => calc(s).tex).join(' = ')).join(' \\\\ ')} \\end{cases}`), math(`${first} \\;\\longrightarrow\\; ${show(m)}`), say, flat && flat.length === eqs.length && plot([...flat, `x = ${-w}..${w}`, `y = ${-h}..${h}`, at && `(${at[0]}, ${at[1]})`].filter(Boolean)));
  },
});

const RULES = { power: 'power rule', product: 'product rule', quotient: 'quotient rule', chain: 'chain rule', trig: 'trig derivatives', exponential: 'exponential rule', logarithm: 'log rule' };
block({
  name: 'derivative', title: 'Derivative', group: 'Maths', also: 'differentiate calculus slope tangent gradient',
  about: 'Differentiates a function, says which rules it took, and draws the tangent where the slider is.',
  fields: [{ key: 'of', label: 'Function', type: 'text', value: 'x^2 sin(x)' }, { key: 'at', label: 'Tangent at', value: 1 }, { key: 'graph', label: 'Show graph', value: true }],
  draw(v) {
    const f = calc(v.of), x = f.names[0] || 'x', d = f.diff(x), dd = d.diff(x), y = f.f(v.at, x), m = d.f(v.at, x), as = e => (x === 'x' ? e : e.put(x, calc('x'))).text;
    return col({ gap: 6 },
      lines(`f(${x}) &= ${f.tex}`, `f'(${x}) &= ${d.tex}`, `f''(${x}) &= ${dd.tex}`),
      d.rules.length > 0 && small('With the ' + d.rules.map(r => RULES[r]).join(', ') + '.'),
      v.graph && plot([`y = ${as(f)}`, `y = ${as(d)}`, Number.isFinite(m) && Number.isFinite(y) && `y = ${straight(m, y - m * v.at)}`, Number.isFinite(y) && `(${v.at}, ${y})`, `x = ${Math.min(-5, v.at - 2)}..${Math.max(5, v.at + 2)}`].filter(Boolean)),
      v.graph && slider('at', { label: x, min: -5, max: 5, step: 0.1, value: v.at }),
      Number.isFinite(m) && md(`At $${x} = ${texnum(v.at)}$ the height is $${texnum(y)}$ and the slope is $${texnum(m)}$.`));
  },
});

// Trigonometry.

const EXACT = { 0: '0', 30: '\\frac{1}{2}', 45: '\\frac{\\sqrt{2}}{2}', 60: '\\frac{\\sqrt{3}}{2}', 90: '1' };
const sine = d => { d = ((d % 360) + 360) % 360; const s = d > 180 ? '-' : '', q = d % 180, k = q > 90 ? 180 - q : q; const e = EXACT[Math.round(k * 1e6) / 1e6]; return e ? (e === '0' ? '0' : s + e) : `${fmt(Math.sin(d * Math.PI / 180)).replace('−', '-')}`; };
const tangent = d => { const q = ((d % 180) + 180) % 180, t = { 0: '0', 30: '\\frac{\\sqrt{3}}{3}', 45: '1', 60: '\\sqrt{3}', 90: '\\text{undefined}', 120: '-\\sqrt{3}', 135: '-1', 150: '-\\frac{\\sqrt{3}}{3}' }[q]; return t ?? fmt(Math.tan(d * Math.PI / 180)).replace('−', '-'); };

block({
  name: 'unit-circle', title: 'Unit circle', group: 'Trigonometry', also: 'trig sine cosine tangent angle radians degrees',
  about: 'Drag the point round the circle: sine, cosine and tangent follow, with exact values where there are any.',
  fields: [{ key: 'angle', label: 'Angle in degrees', value: 45, min: 0, max: 360, step: 1 }, { key: 'wave', label: 'Show the wave', value: true }],
  drag(id, x, y, v) { const a = Math.atan2(150 - y, x - 150) * 180 / Math.PI, d = Math.round((a + 360) % 360), near = [0, 30, 45, 60, 90, 120, 135, 150, 180, 210, 225, 240, 270, 300, 315, 330, 360].find(k => Math.abs(k - d) < 3); return { angle: near ?? d }; },
  draw(v, c) {
    const a = v.angle * Math.PI / 180, R = 112, o = 150, X = o + R * Math.cos(a), Y = o - R * Math.sin(a), wide = v.wave && c.width >= 560, W = wide ? 640 : 300;
    const pic = picture(W, 300, p => {
      p.line(18, o, 282, o, { color: 'faint' }).line(o, 18, o, 282, { color: 'faint' }).circle(o, o, R, { color: 'muted', width: 1.5 });
      [30, 45, 60, 90, 120, 135, 150, 180, 210, 225, 240, 270, 300, 315, 330, 360].forEach(d => { const t = d * Math.PI / 180; p.line(o + (R - 4) * Math.cos(t), o - (R - 4) * Math.sin(t), o + (R + 4) * Math.cos(t), o - (R + 4) * Math.sin(t), { color: 'muted', width: 1 }); });
      p.wedge(o, o, 26, 0, v.angle, { fill: 'violet/30' }).arc(o, o, 26, 0, v.angle, { color: 'violet' });
      p.line(o, o, X, o, { color: 'blue', width: 3.5 }).line(X, o, X, Y, { color: 'red', width: 3.5 }).line(o, o, X, Y, { width: 2 });
      p.text((o + X) / 2, o + (Y > o ? -12 : 14), 'cos', { at: 'middle', size: 12, color: 'blue' }).text(X + (X >= o ? 8 : -8), (o + Y) / 2, 'sin', { at: X >= o ? 'start' : 'end', size: 12, color: 'red' });
      if (wide) {
        const L = 340, w = 280, x = d => L + d / 360 * w, y = s => o - s * R;
        p.line(L, o, L + w, o, { color: 'faint' }).line(L, y(1), L, y(-1), { color: 'faint' });
        [90, 180, 270, 360].forEach(d => p.line(x(d), o - 3, x(d), o + 3, { color: 'muted', width: 1 }).text(x(d), o + R + 20, d + '°', { at: 'middle', size: 11, color: 'muted' }));
        p.curve(d => Math.cos(d * Math.PI / 180), { from: 0, to: 360, x, y, color: 'blue/45', width: 2 }).curve(d => Math.sin(d * Math.PI / 180), { from: 0, to: 360, x, y, color: 'red', width: 2.4 });
        const d = ((v.angle % 360) + 360) % 360 || (v.angle ? 360 : 0);
        p.line(X, Y, x(d), Y, { color: 'faint', dash: true }).dot(x(d), Y, { color: 'red' }).dot(x(d), y(Math.cos(a)), { color: 'blue' });
      }
      p.handle('p', X, Y);
    });
    return col({ gap: 8, align: 'center' }, pic,
      slider('angle', { label: 'Angle', min: 0, max: 360, step: 1, value: v.angle, unit: '°' }),
      col({ h: 60 }, math(`\\theta = ${texnum(v.angle)}^\\circ = ${texpi(a)} \\qquad \\cos\\theta = ${sine(v.angle + 90)} \\qquad \\sin\\theta = ${sine(v.angle)} \\qquad \\tan\\theta = ${tangent(v.angle)}`)));
  },
});

block({
  name: 'wave', title: 'Sine wave', group: 'Trigonometry', also: 'trig amplitude period phase frequency cosine function',
  about: 'Pull the amplitude, frequency, phase and height of a wave about and watch what each one does.',
  fields: [{ key: 'function', label: 'Function', type: 'choice', options: ['sin', 'cos', 'tan'] }, { key: 'a', label: 'Amplitude', value: 2 }, { key: 'b', label: 'Frequency', value: 1 }, { key: 'c', label: 'Phase', value: 0 }, { key: 'd', label: 'Height', value: 0 }],
  draw(v) {
    const e = calc(`${v.a}*${v.function}(${v.b}*(x-(${v.c})))+(${v.d})`), s = (k, label, min, max) => slider(k, { label, min, max, step: 0.1, value: v[k] });
    const T = v.b ? (v.function === 'tan' ? Math.PI : 2 * Math.PI) / Math.abs(v.b) : Infinity;
    return col({ gap: 8 }, col({ h: 56 }, math(`y = ${e.tidy().tex}`)), plot([`y = ${e.tidy().text}`, `y = ${v.function}(x)`, 'x = -6.5..6.5']),
      row({ gap: 24 }, col({ grow: 1, gap: 4 }, s('a', 'Amplitude', -4, 4), s('b', 'Frequency', 0, 5)), col({ grow: 1, gap: 4 }, s('c', 'Phase', -3.2, 3.2), s('d', 'Height', -3, 3))),
      md(`It repeats every $${texpi(T)}$${v.function === 'tan' ? '.' : ` and goes between $${texnum(v.d - Math.abs(v.a))}$ and $${texnum(v.d + Math.abs(v.a))}$.`}`));
  },
});

block({
  name: 'triangle', title: 'Triangle solver', group: 'Trigonometry', also: 'geometry sides angles sine rule cosine rule pythagoras area',
  about: 'Give any three of its sides and angles, with at least one side, and it finds the rest and says how.',
  fields: ['a', 'b', 'c'].map((k, i) => ({ key: k, label: `Side ${k}`, type: 'text', value: ['5', '7', ''][i], hint: 'leave empty to find it' })).concat(['A', 'B', 'C'].map((k, i) => ({ key: 'angle' + k, label: `Angle ${k}`, type: 'text', value: ['', '', '60'][i], hint: 'degrees' }))),
  draw(v, c) {
    const get = k => { const t = String(v[k]).trim(); if (!t) return null; const q = calc(t).value; if (!(q > 0)) throw new Error(`"${t}" can't be a side or an angle`); return q; };
    const s = ['a', 'b', 'c'].map(get), g = ['angleA', 'angleB', 'angleC'].map(k => { const q = get(k); return q == null ? null : q * Math.PI / 180; });
    const names = 'abc', caps = 'ABC', how = [], known = () => s.filter(q => q != null).length, sin = Math.sin, cos = Math.cos;
    if (known() + g.filter(q => q != null).length !== 3) return note('Fill in exactly three of the six, with at least one side.', 'tip');
    if (!known()) return note('Three angles give the shape but not the size. Give a side too.', 'tip');
    const third = () => { for (let i = 0; i < 3; i++) if (g[i] == null && g[(i + 1) % 3] != null && g[(i + 2) % 3] != null) { g[i] = Math.PI - g[(i + 1) % 3] - g[(i + 2) % 3]; how.push([`The angles add up to 180°`, `${caps[i]} = 180^\\circ - ${texnum(g[(i + 1) % 3] * 180 / Math.PI, 2)}^\\circ - ${texnum(g[(i + 2) % 3] * 180 / Math.PI, 2)}^\\circ = ${texnum(g[i] * 180 / Math.PI, 2)}^\\circ`]); } };
    third();
    if (g.some(q => q != null && q <= 0)) throw new Error('Those angles are more than 180° together');
    for (let i = 0; i < 3; i++) { const [j, k] = [(i + 1) % 3, (i + 2) % 3];
      if (s[i] == null && s[j] != null && s[k] != null && g[i] != null) { s[i] = Math.sqrt(s[j] ** 2 + s[k] ** 2 - 2 * s[j] * s[k] * cos(g[i])); how.push(['Cosine rule', `${names[i]} = \\sqrt{${names[j]}^2 + ${names[k]}^2 - 2${names[j]}${names[k]}\\cos ${caps[i]}} = ${texnum(s[i], 3)}`]); } }
    let two = '';
    if (known() === 3) for (let i = 0; i < 3; i++) { const [j, k] = [(i + 1) % 3, (i + 2) % 3]; if (g[i] == null && g.filter(q => q != null).length < 2) { const q = (s[j] ** 2 + s[k] ** 2 - s[i] ** 2) / (2 * s[j] * s[k]); if (Math.abs(q) >= 1) throw new Error('Those sides don\'t reach: two of them together have to be longer than the third'); g[i] = Math.acos(q); how.push(['Cosine rule', `\\cos ${caps[i]} = \\frac{${names[j]}^2 + ${names[k]}^2 - ${names[i]}^2}{2${names[j]}${names[k]}} \\Rightarrow ${caps[i]} = ${texnum(g[i] * 180 / Math.PI, 2)}^\\circ`]); } }
    third();
    const p = [0, 1, 2].find(i => s[i] != null && g[i] != null);
    if (known() === 2) { const i = [0, 1, 2].find(i => s[i] != null && i !== p), q = s[i] * sin(g[p]) / s[p]; if (q > 1) throw new Error('No triangle has those: the side opposite the angle is too short'); g[i] = Math.asin(q); if (s[i] > s[p] && q < 1) two = `There's a second triangle too, with $${caps[i]} = ${texnum(180 - g[i] * 180 / Math.PI, 2)}^\\circ$.`; how.push(['Sine rule', `\\sin ${caps[i]} = \\frac{${names[i]} \\sin ${caps[p]}}{${names[p]}} \\Rightarrow ${caps[i]} = ${texnum(g[i] * 180 / Math.PI, 2)}^\\circ`]); third(); }
    for (let i = 0; i < 3; i++) if (s[i] == null) { s[i] = s[p] * sin(g[i]) / sin(g[p]); how.push(['Sine rule', `${names[i]} = \\frac{${names[p]} \\sin ${caps[i]}}{\\sin ${caps[p]}} = ${texnum(s[i], 3)}`]); }
    // A at the left, B at the right, C above.
    const w = Math.min(c.width, 460), P = [[0, 0], [s[2], 0], [s[1] * cos(g[0]), s[1] * sin(g[0])]], x0 = Math.min(0, P[2][0]), x1 = Math.max(s[2], P[2][0]), k = Math.min((w - 90) / (x1 - x0), 200 / P[2][1]), h = P[2][1] * k + 64, off = (w - (x1 - x0) * k) / 2;
    const q = P.map(([x, y]) => [off + (x - x0) * k, h - 30 - y * k]), mid = [sum(q.map(a => a[0])) / 3, sum(q.map(a => a[1])) / 3], away = (a, d) => { const l = Math.hypot(a[0] - mid[0], a[1] - mid[1]) || 1; return [a[0] + (a[0] - mid[0]) / l * d, a[1] + (a[1] - mid[1]) / l * d]; };
    const area = s[0] * s[1] * sin(g[2]) / 2;
    return col({ gap: 6 }, col({ align: 'center' }, picture(w, h, d => {
      d.shape(q, { fill: 'blue/16', color: 'blue', width: 2.2 });
      g.forEach((t, i) => { if (Math.abs(t - Math.PI / 2) < 1e-6) { const [a, b] = [q[(i + 1) % 3], q[(i + 2) % 3]].map(z => { const l = Math.hypot(z[0] - q[i][0], z[1] - q[i][1]); return [(z[0] - q[i][0]) / l * 13, (z[1] - q[i][1]) / l * 13]; }); d.poly([[q[i][0] + a[0], q[i][1] + a[1]], [q[i][0] + a[0] + b[0], q[i][1] + a[1] + b[1]], [q[i][0] + b[0], q[i][1] + b[1]]], { color: 'blue', width: 1.5 }); } });
      [0, 1, 2].forEach(i => { const v = away(q[i], 22); d.text(v[0], v[1], `${caps[i]} ${fmt(g[i] * 180 / Math.PI, 1)}°`, { at: 'middle', size: 12.5, bold: true }); const m = [(q[(i + 1) % 3][0] + q[(i + 2) % 3][0]) / 2, (q[(i + 1) % 3][1] + q[(i + 2) % 3][1]) / 2], e = away(m, 15); d.text(e[0], e[1], `${names[i]} = ${fmt(s[i], 2)}`, { at: e[0] < mid[0] - 8 ? 'end' : e[0] > mid[0] + 8 ? 'start' : 'middle', size: 12.5, color: 'blue' }); });
    })), how.map(([why, t]) => row({ gap: 16, align: 'center' }, col({ w: 170 }, small(why)), col({ grow: 1 }, math(t, { align: 'start' })))), md(`Its area is $${texnum(area, 3)}$ and its perimeter is $${texnum(sum(s), 3)}$. ${two}`));
  },
});

// Matrices, vectors and number lines.

const det = m => { m = m.map(r => [...r]); let d = 1; for (let i = 0; i < m.length; i++) { let b = i; for (let k = i; k < m.length; k++) if (Math.abs(m[k][i]) > Math.abs(m[b][i])) b = k; if (Math.abs(m[b][i]) < 1e-12) return 0; if (b !== i) { [m[i], m[b]] = [m[b], m[i]]; d = -d; } d *= m[i][i]; for (let k = i + 1; k < m.length; k++) { const f = m[k][i] / m[i][i]; for (let j = i; j < m.length; j++) m[k][j] -= f * m[i][j]; } } return Math.abs(d - Math.round(d)) < 1e-9 ? Math.round(d) : d; };
const inverse = m => { const n = m.length, a = m.map((r, i) => [...r, ...r.map((_, j) => +(i === j))]); for (let i = 0; i < n; i++) { let b = i; for (let k = i; k < n; k++) if (Math.abs(a[k][i]) > Math.abs(a[b][i])) b = k; [a[i], a[b]] = [a[b], a[i]]; const d = a[i][i]; a[i] = a[i].map(v => v / d); a.forEach((r, k) => { if (k !== i) { const f = r[i]; a[k] = r.map((v, j) => v - f * a[i][j]); } }); } return a.map(r => r.slice(n).map(v => Math.abs(v) < 1e-12 ? 0 : v)); };
const grid = m => `\\begin{bmatrix} ${m.map(r => r.map(v => texnum(v)).join(' & ')).join(' \\\\ ')} \\end{bmatrix}`;
block({
  name: 'matrix', title: 'Matrix', group: 'Maths', also: 'determinant inverse transpose linear algebra eigenvalues transformation',
  about: 'Its determinant, inverse, transpose and eigenvalues. A two by two one shows what it does to a square.',
  body: 'table', label: 'The matrix', start: '2, 1\n1, 3', fields: [{ key: 'picture', label: 'Show what it does', value: true }],
  draw(v, c) {
    const m = c.rows.map(r => r.map(t => { const q = t === '' ? 0 : calc(t).value; if (!Number.isFinite(q)) throw new Error(`"${t}" isn't a number`); return q; })), n = m.length;
    if (!n) return small('Put some numbers in');
    if (m.some(r => r.length !== m[0].length)) throw new Error('Every row has to be as long as the first');
    const T = m[0].map((_, j) => m.map(r => r[j]));
    if (n !== m[0].length) return lines(`A &= ${grid(m)}`, `A^T &= ${grid(T)}`);
    const d = det(m), out = [`A &= ${grid(m)} & A^T &= ${grid(T)}`, `\\det A &= ${texnum(d)} & A^{-1} &= ${d ? grid(inverse(m)) : '\\text{none: it flattens space}'}`];
    if (n !== 2) return lines(...out);
    const tr = m[0][0] + m[1][1], q = tr * tr / 4 - d;
    out.push(`\\lambda &= ${q >= 0 ? [tr / 2 - Math.sqrt(q), tr / 2 + Math.sqrt(q)].map(e => texnum(e)).join(',\\;') : `${texnum(tr / 2)} \\pm ${texnum(Math.sqrt(-q))}i`} & \\operatorname{tr} A &= ${texnum(tr)}`);
    const S = 110 / Math.max(1.6, ...m.flat().map(Math.abs), Math.abs(m[0][0] + m[0][1]), Math.abs(m[1][0] + m[1][1])), at = (x, y) => [125 + x * S, 125 - y * S], by = (x, y) => at(m[0][0] * x + m[0][1] * y, m[1][0] * x + m[1][1] * y);
    return row({ gap: 28, align: 'center', wrap: true }, col({ grow: 1 }, lines(...out)), v.picture && picture(250, 250, p => {
      p.line(6, 125, 244, 125, { color: 'faint' }).line(125, 6, 125, 244, { color: 'faint' });
      p.shape([at(0, 0), at(1, 0), at(1, 1), at(0, 1)], { fill: 'grey/25', color: 'muted' }).shape([by(0, 0), by(1, 0), by(1, 1), by(0, 1)], { fill: 'blue/20', color: 'blue/60' });
      p.arrow(125, 125, ...by(1, 0), { color: 'green', width: 2.6 }).arrow(125, 125, ...by(0, 1), { color: 'red', width: 2.6 });
    }));
  },
});

block({
  name: 'number-line', title: 'Number line', group: 'Maths', also: 'inequality interval range solution set',
  about: 'Inequalities as rays on a line, and points on it. One a line: x > 2, -1 <= x < 3, or a number.',
  body: 'text', label: 'One a line', start: '-1 <= x < 3\nx > 5', fields: [{ key: 'from', value: -4 }, { key: 'to', value: 8 }],
  draw(v, c) {
    const lo = Math.min(v.from, v.to), hi = Math.max(v.from, v.to), W = c.width, x = q => 20 + (q - lo) / (hi - lo) * (W - 40), val = t => calc(t).value;
    const all = c.lines.map(l => { const t = l.replace(/≤/g, '<=').replace(/≥/g, '>='), p = t.split(/(<=|>=|<|>)/).map(s => s.trim());
      if (p.length === 1) return { at: val(p[0]) };
      const name = s => /^[a-z]$/.test(s) && s !== 'e';
      let r = { a: -Infinity, b: Infinity, ia: false, ib: false };
      for (let i = 1; i < p.length; i += 2) { let [l, o, q] = [p[i - 1], p[i], p[i + 1]]; if (name(l)) { [l, q] = [q, l]; o = o.replace(/[<>]/, s => s === '<' ? '>' : '<'); } if (!name(q)) throw new Error(`"${p.join(' ')}" should have a letter in it, like x > 2`); const k = val(l); if (o[0] === '<') { r.a = k; r.ia = o.length > 1; } else { r.b = k; r.ib = o.length > 1; } }
      return r; });
    const [s, , st] = ticks(lo, hi, W / 60), H = 46 + all.filter(r => r.at === undefined).length * 24, y = H - 28;
    return picture(W, H, p => {
      p.arrow(20, y, W - 4, y, { color: 'muted', width: 1.5 }).arrow(W - 20, y, 4, y, { color: 'muted', width: 1.5 });
      for (let t = s; t <= hi + 1e-9; t += st) if (t >= lo - 1e-9) p.line(x(t), y - 4, x(t), y + 4, { color: 'muted', width: 1.2 }).text(x(t), y + 16, fmt(t), { at: 'middle', size: 11.5, color: 'muted' });
      let k = 0;
      all.forEach((r, i) => { const col = hue(i); if (r.at !== undefined) { p.dot(x(r.at), y, { r: 5.5, color: col }); return; }
        const h = y - 20 - 24 * k++, a = Math.max(r.a, lo), b = Math.min(r.b, hi);
        if (a > b) return;
        if (r.b === Infinity) p.arrow(x(a), h, W - 4, h, { color: col, width: 3 }); else if (r.a === -Infinity) p.arrow(x(b), h, 4, h, { color: col, width: 3 }); else p.line(x(a), h, x(b), h, { color: col, width: 3 });
        [[r.a, r.ia], [r.b, r.ib]].forEach(([q, full]) => { if (Number.isFinite(q) && q >= lo && q <= hi) p.line(x(q), h, x(q), y, { color: col + '/45', width: 1, dash: true }).circle(x(q), h, 5, { fill: full ? col : 'sheet', color: col, width: 2 }); }); });
    });
  },
});
