plugin({ name: 'Charts', about: 'Charts from numbers typed straight into cells', author: 'Pentine', version: '1.0' });

const KINDS = { bars: 'Bars', stacked: 'Stacked', across: 'Across', lines: 'Lines', area: 'Area', points: 'Points', pie: 'Pie' };
block({
  name: 'chart', title: 'Chart', group: 'Charts', also: 'bar line area pie column graph plot data statistics',
  about: 'Type numbers in cells and pick how they\'re drawn. A spreadsheet can be pasted straight in.',
  body: 'table', label: 'Numbers, with headings if there are any',
  start: 'Day, Read, Practised\nMon, 20, 35\nTue, 45, 25\nWed, 30, 50\nThu, 60, 40\nFri, 35, 55',
  fields: [{ key: 'kind', label: 'Drawn as', options: Object.keys(KINDS) }, { key: 'title', type: 'text' }, { key: 'unit', type: 'text', hint: 'such as % or km' }, { key: 'height', value: 280, min: 160, max: 520, step: 10 }],
  draw(v, c) { return chart({ ...series(c.rows), kind: v.kind, title: v.title, unit: v.unit, width: c.width, height: Math.min(800, Math.max(120, v.height)) }); },
});

block({
  name: 'scatter', title: 'Scatter plot', group: 'Charts', also: 'correlation regression line of best fit statistics points',
  about: 'Pairs of numbers as points, with the straight line that fits them best and how well it does.',
  body: 'table', label: 'Two columns: across, then up', start: 'Hours, Score\n1, 52\n2, 55\n3, 61\n4, 60\n5, 68\n6, 74\n7, 73\n8, 82',
  fields: [{ key: 'fit', label: 'Line of best fit', value: true }],
  draw(v, c) {
    const all = c.rows, head = all.length && !Number.isFinite(number(all[0][0])) ? all[0] : null;
    const p = (head ? all.slice(1) : all).map(r => [number(r[0] ?? ''), number(r[1] ?? '')]).filter(q => q.every(Number.isFinite));
    if (p.length < 2) return small('It needs two points or more');
    const W = c.width, H = 300, xs = p.map(q => q[0]), ys = p.map(q => q[1]);
    const [x0, x1, sx] = ticks(Math.min(...xs), Math.max(...xs), W / 90), [y0, y1, sy] = ticks(Math.min(...ys), Math.max(...ys), 6);
    const x = q => 48 + (q - x0) / (x1 - x0) * (W - 62), y = q => H - 42 - (q - y0) / (y1 - y0) * (H - 56);
    const mx = mean(xs), my = mean(ys), xx = sum(xs.map(q => (q - mx) ** 2)), xy = sum(p.map(q => (q[0] - mx) * (q[1] - my))), yy = sum(ys.map(q => (q - my) ** 2)), m = xy / xx, k = my - m * mx, r = xy / Math.sqrt(xx * yy);
    const g = picture(W, H, d => {
      for (let t = x0; t <= x1 + sx / 9; t += sx) d.line(x(t), y(y0), x(t), y(y1), { color: 'line', width: 1 }).text(x(t), H - 28, fmt(t), { at: 'middle', size: 11, color: 'muted' });
      for (let t = y0; t <= y1 + sy / 9; t += sy) d.line(x(x0), y(t), x(x1), y(t), { color: 'line', width: 1 }).text(40, y(t), fmt(t), { at: 'end', size: 11, color: 'muted' });
      if (head) d.text((W + 34) / 2, H - 10, head[0], { at: 'middle', size: 12 }).text(48, 4, head[1] ?? '', { size: 12 });
      if (v.fit && xx) { const cut = q => { const u = m * q + k, t = Math.max(y0, Math.min(y1, u)); return m ? [x((t - k) / m), y(t)] : [x(q), y(k)]; }; d.poly([cut(x0), cut(x1)], { color: 'red', width: 2 }); }
      p.forEach(q => d.dot(x(q[0]), y(q[1]), { r: 5, color: 'blue', tip: `${fmt(q[0])}, ${fmt(q[1])}` }));
    });
    return col({ gap: 6 }, g, v.fit && xx > 0 && md(`$y = ${texnum(+m.toFixed(3), 3)}x ${k < 0 ? '-' : '+'} ${texnum(+Math.abs(k).toFixed(3), 3)}$, with $r = ${r.toFixed(3)}$: ${Math.abs(r) > 0.8 ? 'a strong' : Math.abs(r) > 0.5 ? 'a fair' : 'a weak'} link.`));
  },
});

block({
  name: 'histogram', title: 'Histogram', group: 'Charts', also: 'distribution statistics mean median spread standard deviation frequency',
  about: 'How a pile of numbers is spread, with its middle and its spread worked out.',
  body: 'text', label: 'The numbers, any way round', start: '62 71 55 68 74 80 66 71 59 77 69 72 64 85 70 67 73 61 76 68',
  fields: [{ key: 'bins', label: 'Bars, or 0 to pick', value: 0, min: 0, max: 30, step: 1 }],
  draw(v, c) {
    const a = c.body.split(/[\s,;]+/).map(number).filter(Number.isFinite).sort((p, q) => p - q);
    if (a.length < 2) return small('It needs a few numbers');
    const [lo, hi, st] = v.bins ? [a[0], a[a.length - 1], (a[a.length - 1] - a[0] || 1) / Math.max(1, Math.round(v.bins))] : ticks(a[0], a[a.length - 1] + 1e-9, Math.ceil(Math.log2(a.length)) + 1);
    const n = Math.min(200, Math.max(1, Math.round((hi - lo) / st))), bins = Array(n).fill(0); a.forEach(q => bins[Math.min(n - 1, Math.max(0, Math.floor((q - lo) / st + 1e-9)))]++);
    const W = c.width, H = 250, most = ticks(0, Math.max(...bins), 5), x = q => 34 + (q - lo) / (n * st) * (W - 40), y = q => H - 28 - q / most[1] * (H - 44), m = mean(a), mid = a.length % 2 ? a[(a.length - 1) / 2] : (a[a.length / 2 - 1] + a[a.length / 2]) / 2, sd = Math.sqrt(sum(a.map(q => (q - m) ** 2)) / (a.length - 1));
    return col({ gap: 8 }, picture(W, H, p => {
      for (let t = 0; t <= most[1] + 1e-9; t += Math.max(1, most[2])) p.line(34, y(t), W - 6, y(t), { color: 'line', width: 1 }).text(26, y(t), fmt(t), { at: 'end', size: 11, color: 'muted' });
      bins.forEach((b, i) => { if (b) p.rect(x(lo + i * st) + 1, y(b), x(lo + st) - x(lo) - 2, y(0) - y(b), { fill: 'blue/75', radius: 2, tip: `${fmt(lo + i * st, 2)} to ${fmt(lo + (i + 1) * st, 2)}: ${b}` }); });
      const every = Math.ceil(n / (W / 60)); for (let i = 0; i <= n; i += every) p.text(x(lo + i * st), H - 12, fmt(lo + i * st, 2), { at: 'middle', size: 11, color: 'muted' });
      p.line(x(m), y(most[1]), x(m), y(0), { color: 'red', width: 1.8, dash: true }).text(x(m), y(most[1]) - 9, 'mean', { at: 'middle', size: 11, color: 'red' });
    }), table([['Count', 'Mean', 'Median', 'Spread (sd)', 'Least', 'Most'], [a.length, +m.toFixed(3), mid, +sd.toFixed(3), a[0], a[a.length - 1]]]));
  },
});
