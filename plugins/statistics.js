plugin({ name: 'Statistics', about: 'Data summed up, distributions, lines of best fit and tests', author: 'Pentine', version: '1.0' });

const nums = t => { const all = (t.match(/[^\s,;]+/g) || []).map(q => [q, number(q)]), bad = all.find(q => !Number.isFinite(q[1])); if (bad) throw new Error(`"${bad[0]}" isn't a number`); return all.map(q => q[1]); };
const sq = (a, m = mean(a)) => sum(a.map(v => (v - m) ** 2)), sd = a => Math.sqrt(sq(a) / (a.length - 1));
// A quarter of the way along, straight between the two nearest.
const quant = (s, q) => { const i = (s.length - 1) * q, lo = Math.floor(i); return s[lo] + ((s[lo + 1] ?? s[lo]) - s[lo]) * (i - lo); };

const lgamma = z => { const c = [676.5203681218851, -1259.1392167224028, 771.32342877765313, -176.61502916214059, 12.507343278686905, -0.13857109526572012, 9.9843695780195716e-6, 1.5056327351493116e-7]; if (z < 0.5) return Math.log(Math.PI / Math.sin(Math.PI * z)) - lgamma(1 - z); z--; let x = 0.99999999999980993; c.forEach((v, i) => { x += v / (z + i + 1); }); const t = z + 7.5; return Math.log(2 * Math.PI) / 2 + (z + 0.5) * Math.log(t) - t + Math.log(x); };
// The share of a beta distribution below x, by its continued fraction.
const beta = (x, a, b) => { if (x <= 0) return 0; if (x >= 1) return 1; if (x > (a + 1) / (a + b + 2)) return 1 - beta(1 - x, b, a); const f = Math.exp(lgamma(a + b) - lgamma(a) - lgamma(b) + a * Math.log(x) + b * Math.log(1 - x)); let c = 1, d = 1 / (1 - (a + b) * x / (a + 1)), h = d; for (let m = 1; m < 300; m++) { let k = m * (b - m) * x / ((a + 2 * m - 1) * (a + 2 * m)); d = 1 / (1 + k * d); c = 1 + k / c; h *= d * c; k = -(a + m) * (a + b + m) * x / ((a + 2 * m) * (a + 2 * m + 1)); d = 1 / (1 + k * d); c = 1 + k / c; const e = d * c; h *= e; if (Math.abs(e - 1) < 1e-13) break; } return f * h / a; };
const tBelow = (t, df) => { const p = beta(df / (df + t * t), df / 2, 0.5) / 2; return t > 0 ? 1 - p : p; };
// The share of a gamma distribution below x, by its series.
const gammaBelow = (a, x) => { if (x <= 0) return 0; if (x > a + 40 + 12 * Math.sqrt(a)) return 1; let term = 1 / a, s = term; for (let k = 1; k < 2000 && term > s * 1e-15; k++) { term *= x / (a + k); s += term; } return Math.min(1, s * Math.exp(a * Math.log(x) - x - lgamma(a))); };
const zBelow = z => z < 0 ? 1 - zBelow(-z) : 0.5 + gammaBelow(0.5, z * z / 2) / 2;
const inverse = (f, p, lo, hi) => { for (let i = 0; i < 80; i++) { const m = (lo + hi) / 2; if (f(m) < p) lo = m; else hi = m; } return (lo + hi) / 2; };
const small_ = p => p < 0.0001 ? '< 0.0001' : `= ${fmt(p, 4)}`;

block({
  name: 'summary', title: 'Sum up data', group: 'Statistics', also: 'mean median mode quartiles standard deviation variance histogram box plot outliers summary',
  about: 'Paste numbers in to see their middle, their spread, a histogram and a box plot with what stands out.',
  body: 'text', label: 'Numbers, any way they come', start: '12, 15, 15, 17, 18, 19, 21, 21, 22, 22, 22, 24, 25, 27, 29, 31, 44',
  fields: [{ key: 'bins', label: 'Bars', value: 0, min: 0, max: 30, step: 1, hint: '0 picks for me' }],
  draw(v, c) {
    const s = nums(c.body).sort((a, b) => a - b), N = s.length; if (N < 2) return small('Write two numbers or more');
    const m = mean(s), [q1, q2, q3] = [0.25, 0.5, 0.75].map(q => quant(s, q)), iqr = q3 - q1, inside = s.filter(q => q >= q1 - 1.5 * iqr && q <= q3 + 1.5 * iqr), out = s.filter(q => !inside.includes(q)), much = new Map(); s.forEach(q => much.set(q, (much.get(q) || 0) + 1));
    const top = Math.max(...much.values()), mode = [...much].filter(q => q[1] === top).map(q => fmt(q[0], 4));
    // Freedman and Diaconis: bars as wide as the spread asks for.
    const span = s[N - 1] - s[0] || 1, k = v.bins || Math.max(1, Math.min(30, iqr ? Math.ceil(span / (2 * iqr / Math.cbrt(N))) : Math.ceil(Math.log2(N) + 1))), wide = span / k, bin = range(0, k - 1).map(() => 0); s.forEach(q => bin[Math.min(k - 1, Math.floor((q - s[0]) / wide))]++);
    const w = c.width, x = q => 20 + (q - s[0]) / span * (w - 40), H = 130, tall = Math.max(...bin);
    return col({ gap: 10 }, picture(w, H + 76, p => {
      bin.forEach((b, i) => { const a = x(s[0] + i * wide), h = b / tall * (H - 16); if (b) p.rect(a + 1, H - h, (w - 40) / k - 2, h, { fill: 'blue/45', radius: 2, tip: `${fmt(s[0] + i * wide, 3)} to ${fmt(s[0] + (i + 1) * wide, 3)}: ${b}` }); }); p.line(20, H, w - 20, H, { color: 'line' });
      const y = H + 28; p.line(x(inside[0]), y, x(q1), y, { color: 'muted' }).line(x(q3), y, x(inside[inside.length - 1]), y, { color: 'muted' }); for (const q of [inside[0], inside[inside.length - 1]]) p.line(x(q), y - 6, x(q), y + 6, { color: 'muted' });
      p.rect(x(q1), y - 12, Math.max(2, x(q3) - x(q1)), 24, { fill: 'green/25', color: 'green', radius: 3 }).line(x(q2), y - 12, x(q2), y + 12, { color: 'green', width: 3 }).dot(x(m), y, { color: 'orange', tip: `Mean ${fmt(m, 3)}` }); out.forEach(q => p.circle(x(q), y, 3.5, { color: 'red', tip: `${fmt(q, 4)} stands out` }));
      p.text(x(s[0]), H + 60, fmt(s[0], 3), { size: 11, color: 'muted' }).text(x(s[N - 1]), H + 60, fmt(s[N - 1], 3), { at: 'end', size: 11, color: 'muted' }); }),
    table([['How many', String(N), 'Median', fmt(q2, 4)], ['Mean', fmt(m, 4), 'Quartiles', `${fmt(q1, 4)} and ${fmt(q3, 4)}`], ['Standard deviation, sample', fmt(sd(s), 4), 'Range', fmt(s[N - 1] - s[0], 4)], ['Standard deviation, everyone', fmt(Math.sqrt(sq(s) / N), 4), 'Most common', top > 1 && mode.length < 4 ? mode.join(', ') : 'None']], { align: ['start', 'end', 'start', 'end'] }),
    out.length > 0 && small(`${out.map(q => fmt(q, 4)).join(', ')} ${out.length === 1 ? 'is' : 'are'} more than one and a half boxes away.`));
  },
});

block({
  name: 'bell', title: 'Normal distribution', group: 'Statistics', also: 'gaussian bell curve probability z score area percentile',
  about: 'How likely something is to fall between two values. Pull either edge.',
  fields: [{ key: 'mean', label: 'Mean', value: 100 }, { key: 'sd', label: 'Standard deviation', value: 15 }, { key: 'from', label: 'From', value: 85 }, { key: 'to', label: 'To', value: 115 }],
  drag: (id, x, y, v, c) => { const q = +((x - c.width / 2) / (c.width / 8.4) * v.sd + v.mean).toPrecision(3); return id === 'from' ? { from: Math.min(q, v.to) } : { to: Math.max(q, v.from) }; },
  draw(v, c) {
    if (!(v.sd > 0)) throw new Error('The standard deviation has to be more than 0');
    const w = c.width, x = z => w / 2 + z * w / 8.4, y = q => 172 - q * 380, f = z => Math.exp(-z * z / 2) / Math.sqrt(2 * Math.PI), lim = z => Math.max(-4.2, Math.min(4.2, z)), a = (Math.min(v.from, v.to) - v.mean) / v.sd, b = (Math.max(v.from, v.to) - v.mean) / v.sd, P = zBelow(b) - zBelow(a);
    return col({ gap: 8 }, picture(w, 200, p => { p.shape([[x(lim(a)), y(0)], ...range(0, 80).map(i => { const z = lim(a) + (lim(b) - lim(a)) * i / 80; return [x(z), y(f(z))]; }), [x(lim(b)), y(0)]], { fill: 'blue/30' }).curve(f, { from: -4.2, to: 4.2, n: 160, x, y, color: 'blue', width: 2.4 }).line(0, y(0), w, y(0), { color: 'line' });
      for (const z of [-3, -2, -1, 0, 1, 2, 3]) p.line(x(z), y(0), x(z), y(0) + 4, { color: 'line' }).text(x(z), y(0) + 15, fmt(v.mean + z * v.sd, 3), { at: 'middle', size: 11, color: 'muted' });
      p.text(x((lim(a) + lim(b)) / 2), y(0) - 16, `${fmt(P * 100, 2)}%`, { at: 'middle', bold: true }).handle('from', x(lim(a)), y(0)).handle('to', x(lim(b)), y(0)); }),
    lines(`z_1 &= \\frac{${texnum(Math.min(v.from, v.to))} - ${texnum(v.mean)}}{${texnum(v.sd)}} = ${fmt(a, 3)}, \\quad z_2 = ${fmt(b, 3)}`, `P(${fmt(Math.min(v.from, v.to), 4)} \\le X \\le ${fmt(Math.max(v.from, v.to), 4)}) &= ${fmt(P, 4)}`), small(`${fmt(zBelow(a) * 100, 2)}% are below it and ${fmt((1 - zBelow(b)) * 100, 2)}% above.`));
  },
});

block({
  name: 'binomial', title: 'Binomial distribution', group: 'Statistics', also: 'coin flips trials probability successes discrete',
  about: 'How many times something happens in so many tries.',
  fields: [{ key: 'n', label: 'Tries', value: 20, min: 1, max: 100, step: 1 }, { key: 'p', label: 'Chance each time', value: 0.5, min: 0, max: 1, step: 0.01 }, { key: 'k', label: 'Times', value: 12, min: 0, max: 100, step: 1 }],
  draw(v, c) {
    const N = Math.max(1, Math.min(500, Math.round(v.n))), q = Math.max(0, Math.min(1, v.p)), k = Math.max(0, Math.min(N, Math.round(v.k))), of = i => q === 0 ? +(i === 0) : q === 1 ? +(i === N) : Math.exp(lgamma(N + 1) - lgamma(i + 1) - lgamma(N - i + 1) + i * Math.log(q) + (N - i) * Math.log(1 - q)), all = range(0, N).map(of), s = Math.sqrt(N * q * (1 - q)), lo = Math.max(0, Math.floor(Math.min(k, N * q - 4 * s) - 1)), hi = Math.min(N, Math.ceil(Math.max(k, N * q + 4 * s) + 1)), top = Math.max(...all), w = c.width, each = w / (hi - lo + 1);
    return col({ gap: 8 }, picture(w, 180, p => { for (let i = lo; i <= hi; i++) { const h = all[i] / top * 140; p.rect((i - lo) * each + 1, 154 - h, Math.max(1, each - 2), Math.max(h, 0.5), { fill: i === k ? 'orange' : i < k ? 'blue/50' : 'blue/22', radius: 2, tip: `${i}: ${fmt(all[i] * 100, 3)}%` }); if (each > 18 || i % Math.ceil(18 / each) === 0) p.text((i - lo + 0.5) * each, 168, String(i), { at: 'middle', size: 11, color: i === k ? 'text' : 'muted' }); } }),
      row({ gap: 20 }, slider('p', { label: 'Chance', min: 0, max: 1, step: 0.01 }), slider('k', { label: 'Times', min: 0, max: N, step: 1 })),
      lines(`P(X = ${k}) &= \\binom{${N}}{${k}} (${fmt(q, 4)})^{${k}} (${fmt(1 - q, 4)})^{${N - k}} = ${fmt(all[k], 5)}`, `P(X \\le ${k}) &= ${fmt(Math.min(1, sum(all.slice(0, k + 1))), 5)}, \\quad P(X \\ge ${k}) = ${fmt(Math.min(1, sum(all.slice(k))), 5)}`, `\\mu &= np = ${fmt(N * q, 3)}, \\quad \\sigma = \\sqrt{np(1-p)} = ${fmt(s, 3)}`));
  },
});

block({
  name: 'best-fit', title: 'Line of best fit', group: 'Statistics', also: 'regression correlation scatter least squares r squared trend',
  about: 'Two columns of numbers, the straight line nearest to all of them, and how near it is.',
  body: 'table', label: 'x and y', start: 'Hours, Score\n1, 52\n2, 55\n3, 61\n4, 60\n5, 68\n6, 71\n7, 74\n8, 81', fields: [{ key: 'at', label: 'Guess y at x', type: 'text', value: '' }],
  draw(v, c) {
    const head = c.rows[0] && !Number.isFinite(number(c.rows[0][0])) ? c.rows[0] : null, d = c.rows.slice(head ? 1 : 0).map(r => [number(r[0]), number(r[1] ?? '')]).filter(r => r.every(Number.isFinite)); if (d.length < 2) return small('Write two rows or more, an x and a y in each');
    const X = d.map(q => q[0]), Y = d.map(q => q[1]), mx = mean(X), my = mean(Y), sx = sq(X), sy = sq(Y), xy = sum(d.map(q => (q[0] - mx) * (q[1] - my))); if (!sx) throw new Error('Every x is the same, so no line goes through them');
    const m = xy / sx, b = my - m * mx, r = sy ? xy / Math.sqrt(sx * sy) : 0, w = c.width, h = 250, [x0, x1, xs] = ticks(Math.min(...X), Math.max(...X), 7), [y0, y1, ys] = ticks(Math.min(...Y), Math.max(...Y), 5), x = q => 46 + (q - x0) / (x1 - x0 || 1) * (w - 62), y = q => 8 + (y1 - q) / (y1 - y0 || 1) * (h - 40), clip = q => Math.max(y0, Math.min(y1, q)), at = String(v.at).trim() === '' ? null : calc(String(v.at)).value;
    return col({ gap: 8 }, picture(w, h, p => { for (const q of range(y0, y1 + ys / 2, ys)) p.line(46, y(q), w - 16, y(q), { color: 'line/45' }).text(38, y(q), fmt(q, 3), { at: 'end', size: 11, color: 'muted' }); for (const q of range(x0, x1 + xs / 2, xs)) p.text(x(q), h - 18, fmt(q, 3), { at: 'middle', size: 11, color: 'muted' });
      d.forEach(q => p.line(x(q[0]), y(q[1]), x(q[0]), y(clip(m * q[0] + b)), { color: 'orange/60', width: 1.2 })); const ends = [x0, x1].map(q => { const v = clip(m * q + b); return [Math.abs(m) > 1e-12 ? (v - b) / m : q, v]; }); p.line(x(ends[0][0]), y(ends[0][1]), x(ends[1][0]), y(ends[1][1]), { color: 'green', width: 2.4 }); d.forEach(q => p.dot(x(q[0]), y(q[1]), { color: 'blue', tip: `${fmt(q[0], 4)}, ${fmt(q[1], 4)}` })); if (head) p.text(w - 16, h - 4, head[0], { at: 'end', size: 11, color: 'muted' }); }),
    card({ color: 'green' }, math(`y = ${fmt(m, 4)}x ${b < 0 ? '-' : '+'} ${fmt(Math.abs(b), 4)}, \\quad r = ${fmt(r, 4)}, \\quad r^2 = ${fmt(r * r, 4)}`)), small(`The line explains ${fmt(r * r * 100, 1)}% of how ${head ? head[1] : 'y'} varies.`), at !== null && math(`y(${fmt(at, 4)}) = ${fmt(m * at + b, 4)}`));
  },
});

block({
  name: 't-test', title: 'Compare two groups', group: 'Statistics', also: 't test welch significance p value hypothesis confidence interval paired difference',
  about: 'Whether two groups really differ. One group a line, and the lines can start with a name. Welch\'s test, so their spreads needn\'t match.',
  body: 'text', label: 'A group a line', start: 'Cards: 78, 85, 90, 72, 88, 91, 84\nReread: 70, 75, 81, 68, 77, 72, 79', fields: [{ key: 'paired', label: 'The same people twice', value: false }, { key: 'sure', label: 'Confidence, %', value: 95, min: 80, max: 99.9, step: 0.1 }],
  draw(v, c) {
    const g = c.lines.map((l, i) => { const m = /^\s*([^:]*[^\d\s.,:-][^:]*):(.*)$/.exec(l); return { name: m ? m[1].trim() : `Group ${i + 1}`, v: nums(m ? m[2] : l) }; }); if (g.length !== 2) return small('Write two lines, a group on each'); if (g.some(q => q.v.length < 2)) return small('Each group needs two numbers or more');
    const [a, b] = g, d = mean(a.v) - mean(b.v); let se, df; if (v.paired) { if (a.v.length !== b.v.length) throw new Error('The same people twice means as many numbers in each'); const q = a.v.map((x, i) => x - b.v[i]); se = sd(q) / Math.sqrt(q.length); df = q.length - 1; } else { const p = sd(a.v) ** 2 / a.v.length, q = sd(b.v) ** 2 / b.v.length; se = Math.sqrt(p + q); df = (p + q) ** 2 / (p * p / (a.v.length - 1) + q * q / (b.v.length - 1)); } if (!(se > 0)) throw new Error('Nothing varies, so there\'s nothing to test');
    const t = d / se, P = 2 * tBelow(-Math.abs(t), df), s = Math.max(50, Math.min(99.99, v.sure)) / 100, crit = inverse(q => tBelow(q, df), 0.5 + s / 2, 0, 1000), lo = d - crit * se, hi = d + crit * se, all = [...a.v, ...b.v], [x0, x1] = ticks(Math.min(...all), Math.max(...all), 6), w = c.width, L = Math.min(110, Math.max(...g.map(q => wide(q.name, 13))) + 14), x = q => L + (q - x0) / (x1 - x0 || 1) * (w - L - 14), sure = P < 1 - s;
    return col({ gap: 8 }, picture(w, 100, p => g.forEach((q, i) => { const y = 24 + i * 46, m = mean(q.v); p.text(0, y, q.name, { size: 13, bold: true }).line(L, y, w - 14, y, { color: 'line/45' }); q.v.forEach(z => p.circle(x(z), y, 4.5, { fill: hue(i * 2) + '/50', tip: fmt(z, 4) })); p.line(x(m), y - 14, x(m), y + 14, { color: hue(i * 2), width: 3, tip: `Mean ${fmt(m, 3)}` }); })),
      lines(`\\bar{x}_1 - \\bar{x}_2 &= ${fmt(mean(a.v), 3)} - ${fmt(mean(b.v), 3)} = ${fmt(d, 3)}`, `t &= ${fmt(t, 3)}, \\quad df = ${fmt(df, 2)}, \\quad p ${small_(P)}`),
      card({ color: sure ? 'green' : 'grey' }, text(sure ? `They differ: a gap this big would come up by chance ${P < 0.0001 ? 'less than once in 10,000 times' : `${fmt(P * 100, 2)}% of the time`}.` : `Not clear: with no real difference, a gap this big would still come up ${fmt(P * 100, 1)}% of the time.`)), small(`${fmt(s * 100, 1)}% confident the real gap is between ${fmt(lo, 3)} and ${fmt(hi, 3)}.`));
  },
});

func('normalcdf(x, mean, sd)', (x, m = 0, s = 1) => zBelow((x - m) / s), 'The share of a bell curve below x');
func('tcdf(t, df)', tBelow, 'The share of Student\'s t below a value');

symbols('Statistics', [
  ['\\bar{x}', '\\bar{x}', 'Mean'], ['\\mu', '\\mu ', 'Mean of everyone'], ['\\sigma', '\\sigma ', 'Standard deviation'], ['s^2', 's^2 = \\frac{1}{n-1}\\sum_{i=1}^{n} (x_i - \\bar{x})^2', 'Variance'], ['\\hat{p}', '\\hat{p}', 'Estimate'], ['z', 'z = \\frac{x - \\mu}{\\sigma}', 'Z score'],
  ['P(A|B)', 'P(A \\mid B) = \\frac{P(B \\mid A)\\,P(A)}{P(B)}', 'Bayes'], ['\\binom{n}{k}', '\\binom{n}{|}', 'Choose'], ['X\\sim N', 'X \\sim N(\\mu, \\sigma^2)', 'Normal'], ['E[X]', '\\mathbb{E}[X] = \\sum_x x\\,P(X = x)', 'Expected value'], ['\\chi^2', '\\chi^2 = \\sum \\frac{(O - E)^2}{E}', 'Chi squared'], ['r', 'r = \\frac{\\sum (x-\\bar{x})(y-\\bar{y})}{\\sqrt{\\sum (x-\\bar{x})^2 \\sum (y-\\bar{y})^2}}', 'Correlation'],
]);
