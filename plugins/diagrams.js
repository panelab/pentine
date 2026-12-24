plugin({ name: 'Diagrams', about: 'Diagrams from plain lines of words, with nothing to learn first', author: 'Pentine', version: '1.0' });

const box = (p, x, y, w, h, lines, c, o = {}) => { p.rect(x, y, w, h, { fill: `${c}/${o.strong ? 28 : 15}`, color: `${c}/60`, width: 1.4, radius: o.radius ?? 8 }); lines.forEach((l, i) => p.text(x + w / 2, y + h / 2 + (i - (lines.length - 1) / 2) * 17, l, { at: 'middle', size: 13, bold: o.strong })); };

block({
  name: 'flow', title: 'Flow chart', group: 'Diagrams', also: 'flowchart process arrows steps decision',
  about: 'One arrow a line: Wake up -> Coffee?. End a name with ? for a decision, and put the label after a colon.',
  body: 'text', label: 'One arrow a line', start: 'Read -> Recall\nRecall -> Got it?\nGot it? -> Next topic : yes\nGot it? -> Read : no',
  fields: [{ key: 'way', label: 'Runs', options: ['right', 'down'] }],
  draw(v, c) {
    const id = new Map(), out = [], node = s => { s = s.trim(); if (!id.has(s)) { const k = 'n' + id.size, t = s.replace(/"/g, '\''); id.set(s, k); out.push(`  ${k}${s.endsWith('?') ? `{"${t}"}` : /^\(.*\)$/.test(s) ? `(["${t.slice(1, -1)}"])` : `["${t}"]`}`); } return id.get(s); };
    for (const l of c.lines) { const [way, label] = l.split(/\s+:\s+|:\s+(?=[^:]*$)/), all = way.split(/\s*(?:->|→|>)\s*/).filter(Boolean).map(node); all.slice(1).forEach((b, i) => out.push(`  ${all[i]} -->${label && i === all.length - 2 ? `|"${label.replace(/"/g, '\'')}"|` : ''} ${b}`)); }
    return id.size ? mermaid(`flowchart ${v.way === 'down' ? 'TD' : 'LR'}\n${out.join('\n')}`) : small('Write an arrow, like Read -> Recall');
  },
});

block({
  name: 'tree', title: 'Tree', group: 'Diagrams', also: 'hierarchy organisation chart family outline mind map branches',
  about: 'An indented list drawn as a tree. Each step in is a branch of the line above.',
  body: 'text', label: 'Indent to go down a level', start: 'Numbers\n  Real\n    Rational\n      Whole\n    Irrational\n  Complex', fields: [{ key: 'way', label: 'Grows', options: ['right', 'down'] }],
  draw(v, c) {
    const all = outline(c.body); if (!all.length) return small('Write a list, with branches indented');
    const right = v.way !== 'down', H = 32, size = t => { t.w = Math.max(44, wide(t.name) + 26); t.kids.forEach(size); }; all.forEach(size);
    const deep = []; const depth = (t, d) => { deep[d] = Math.max(deep[d] || 0, t.w); t.kids.forEach(k => depth(k, d + 1)); }; all.forEach(t => depth(t, 0));
    let at = 4, tall = 0; const place = (t, d) => { const each = right ? H + 10 : t.w + 14; if (t.kids.length) { const from = at; t.kids.forEach(k => place(k, d + 1)); t.at = (t.kids[0].at + t.kids[t.kids.length - 1].at) / 2; if (!right && at - from < each) { const by = (each - (at - from)) / 2; const push = k => { k.at += by; k.kids.forEach(push); }; t.kids.forEach(push); t.at += by; at = from + each; } } else { t.at = at + each / 2; at += each; } t.d = d; tall = Math.max(tall, d); }; all.forEach(t => place(t, 0));
    const x = d => sum(deep.slice(0, d)) + d * 40 + 2, W = right ? x(deep.length - 1) + deep[deep.length - 1] + 4 : at + 4, HH = right ? at + 4 : (tall + 1) * 74 - 34;
    return picture(W, HH, p => { const go = (t, k) => { const c = t.d === 0 ? 'blue' : hue(k + 1), y = right ? t.at : t.d * 74 + H / 2 + 2, l = right ? x(t.d) : t.at - t.w / 2;
      t.kids.forEach((u, i) => { const b = t.d === 0 ? i : k, a = right ? [l + t.w, y] : [t.at, y + H / 2], z = right ? [x(u.d), u.at] : [u.at, u.d * 74 + 2], m = right ? (a[0] + z[0]) / 2 : (a[1] + z[1]) / 2; p.curve(s => s, { from: 0, to: 1, n: 24, x: s => right ? a[0] + (z[0] - a[0]) * s : a[0] + (z[0] - a[0]) * (3 * s * s - 2 * s ** 3), y: s => right ? a[1] + (z[1] - a[1]) * (3 * s * s - 2 * s ** 3) : a[1] + (z[1] - a[1]) * s, color: hue(b + 1) + '/60', width: 1.8 }); go(u, b); });
      box(p, l, y - H / 2, t.w, H, [t.name], c, { strong: t.d === 0 }); }; all.forEach((t, i) => go(t, i)); });
  },
});

block({
  name: 'steps', title: 'Steps', group: 'Diagrams', also: 'process chevron stages how to order sequence',
  about: 'Steps in a row, one a line. Words after a colon go underneath.',
  body: 'text', label: 'One a line', start: 'Look: skim the headings\nAsk: what should I know after?\nRead: one part at a time\nRecall: close the book\nReview: tomorrow, then next week',
  draw(v, c) {
    const s = c.lines.map(l => { const i = l.indexOf(':'); return i < 0 ? [l, ''] : [l.slice(0, i).trim(), l.slice(i + 1).trim()]; }); if (!s.length) return small('Write a step on each line');
    const per = Math.max(1, Math.min(s.length, Math.floor(c.width / 118))), w = c.width / per, notes = s.map(q => q[1] ? wrap(q[1], w - 26, 12) : []);
    const rows = range(0, Math.ceil(s.length / per) - 1), tall = rows.map(r => 58 + Math.max(0, ...notes.slice(r * per, r * per + per).map(n => n.length)) * 16);
    return picture(c.width, sum(tall), p => s.forEach((q, i) => { const r = Math.floor(i / per), x = (i % per) * w, y = sum(tall.slice(0, r)) + 2, t = 11, first = i % per === 0;
      p.shape([[x, y], [x + w - t - 3, y], [x + w - 3, y + 20], [x + w - t - 3, y + 40], [x, y + 40], ...(first ? [] : [[x + t, y + 20]])], { fill: hue(i) + '/22', color: hue(i) + '/55', width: 1.3 });
      p.text(x + (w + (first ? -6 : 6)) / 2, y + 20, q[0], { at: 'middle', bold: true }); notes[i].forEach((n, k) => p.text(x + (first ? 2 : t), y + 54 + k * 16, n, { size: 12, color: 'muted' })); }));
  },
});

block({
  name: 'timeline', title: 'Timeline', group: 'Diagrams', also: 'history dates years events chronology',
  about: 'When, a colon, then what. Years are spaced as far apart as they were.',
  body: 'text', label: 'When: what', start: '1687: Newton publishes the Principia\n1865: Maxwell joins light and magnetism\n1905: Special relativity\n1915: General relativity\n1925: Quantum mechanics', fields: [{ key: 'spaced', label: 'Space by date', value: false }],
  draw(v, c) {
    const s = c.lines.map(l => { const i = l.search(/:\s/); return i < 0 ? ['', l] : [l.slice(0, i).trim(), l.slice(i + 1).trim()]; }); if (!s.length) return small('Write a line like 1905: Special relativity');
    const L = Math.max(...s.map(q => wide(q[0], 13.5))) + 14, lines = s.map(q => wrap(q[1], c.width - L - 40, 14)), y = [16], when = s.map(q => parseFloat(q[0]));
    const span = v.spaced && when.every(Number.isFinite) ? Math.abs(when[when.length - 1] - when[0]) || 1 : 0;
    for (let i = 1; i < s.length; i++) y.push(y[i - 1] + Math.max(lines[i - 1].length * 20 + 16, span ? Math.abs(when[i] - when[i - 1]) / span * Math.min(420, s.length * 70) : 0));
    return picture(c.width, y[y.length - 1] + lines[lines.length - 1].length * 20 + 4, p => { p.line(L + 8, y[0], L + 8, y[y.length - 1], { color: 'blue/45', width: 2 }); s.forEach((q, i) => { p.circle(L + 8, y[i], 5.5, { fill: 'sheet', color: hue(i), width: 2.4 }).text(L - 8, y[i], q[0], { at: 'end', size: 13.5, bold: true }); lines[i].forEach((t, k) => p.text(L + 28, y[i] + k * 20, t, { size: 14 })); }); });
  },
});

block({
  name: 'cycle', title: 'Cycle', group: 'Diagrams', also: 'loop circle round repeating process',
  about: 'Things that go round and round, one a line.',
  body: 'text', label: 'One a line', start: 'Evaporation\nCondensation\nRain\nRivers\nSea',
  draw(v, c) {
    const s = c.lines, n = s.length; if (n < 2) return small('It needs two things or more');
    const ws = s.map(t => Math.max(60, wide(t) + 28)), R = Math.max(88, n * 23), W = R * 2 + Math.max(...ws) + 12, H = R * 2 + 48, o = [W / 2, H / 2], at = i => 90 - i * 360 / n, spot = d => [o[0] + R * Math.cos(d * Math.PI / 180), o[1] - R * Math.sin(d * Math.PI / 180)];
    return picture(W, H, p => { s.forEach((t, i) => { const near = (d, w) => { const q = spot(d); return (Math.abs(q[0] - spot(at(w))[0]) < ws[w] / 2 + 8) && (Math.abs(q[1] - spot(at(w))[1]) < 26); }, j = (i + 1) % n; let a = at(i), b = at(i) - 360 / n; while (near(a, i) && a > b) a -= 1; while (near(b, j) && b < a) b += 1; if (a - b > 4) { p.arc(o[0], o[1], R, a, b + 3, { color: hue(i), width: 2.4 }); const e = spot(b + 4), f = spot(b); p.arrow(e[0], e[1], f[0], f[1], { color: hue(i), width: 2.4 }); } }); s.forEach((t, i) => { const q = spot(at(i)); box(p, q[0] - ws[i] / 2, q[1] - 17, ws[i], 34, [t], hue(i), { radius: 17 }); }); });
  },
});

block({
  name: 'venn', title: 'Venn diagram', group: 'Diagrams', also: 'sets overlap union intersection both',
  about: 'Two or three circles. Write a heading with what\'s in it, and A & B for what they share.',
  body: 'text', label: 'Set: things in it. A & B: things in both', start: 'Fish: gills, scales\nMammals: fur, milk\nFish & Mammals: spine, eyes',
  draw(v, c) {
    const sets = [], parts = []; c.lines.forEach(l => { const i = l.indexOf(':'), k = (i < 0 ? l : l.slice(0, i)).split('&').map(s => s.trim()), t = i < 0 ? [] : l.slice(i + 1).split(',').map(s => s.trim()).filter(Boolean); k.forEach(s => { if (!sets.includes(s)) sets.push(s); }); parts.push([k, t]); });
    if (sets.length < 2 || sets.length > 3) return note('A Venn diagram has two or three sets.', 'tip');
    const three = sets.length === 3, r = three ? 118 : 128, W = 430, H = three ? 384 : 300, o = three ? [[148, 146], [282, 146], [215, 258]] : [[145, 160], [285, 160]], mid = [sum(o.map(q => q[0])) / o.length, sum(o.map(q => q[1])) / o.length];
    return col({ align: 'center' }, picture(W, H, p => { o.forEach((q, i) => p.circle(q[0], q[1], r, { fill: hue(i) + '/18', color: hue(i), width: 2 }));
      o.forEach((q, i) => p.text(q[0] + (three ? [-40, 40, 0][i] : [-30, 30][i]), three && i === 2 ? q[1] + r + 12 : q[1] - r - 12, sets[i], { at: 'middle', bold: true, color: hue(i), size: 14 }));
      parts.forEach(([k, t]) => { const on = k.map(s => o[sets.indexOf(s)]), m = [sum(on.map(q => q[0])) / on.length, sum(on.map(q => q[1])) / on.length], f = k.length === sets.length ? 0 : three && k.length === 2 ? 0.52 : three ? 0.5 : 0.75, x = m[0] + (m[0] - mid[0]) * f, y = m[1] + (m[1] - mid[1]) * f; t.forEach((s, i) => p.text(x, y + (i - (t.length - 1) / 2) * 18, s, { at: 'middle', size: 13 })); }); }));
  },
});

block({
  name: 'layers', title: 'Pyramid', group: 'Diagrams', also: 'levels hierarchy layers funnel maslow',
  about: 'Levels, one a line, the top one first. Turned over it\'s a funnel.',
  body: 'text', label: 'The top first', start: 'Create\nEvaluate\nAnalyse\nApply\nUnderstand\nRemember', fields: [{ key: 'funnel', label: 'Upside down', value: false }],
  draw(v, c) {
    const s = c.lines, n = s.length, W = Math.min(c.width, 460), h = 42, H = n * h; if (!n) return small('Write a level on each line');
    const w = y => { const k = y / H; return (v.funnel ? 1 - k * 0.78 : 0.1 + k * 0.9) * W; };
    return col({ align: 'center' }, picture(W, H, p => s.forEach((t, i) => { const a = i * h + 1, b = a + h - 3; p.shape([[W / 2 - w(a) / 2, a], [W / 2 + w(a) / 2, a], [W / 2 + w(b) / 2, b], [W / 2 - w(b) / 2, b]], { fill: hue(i) + '/26', color: hue(i) + '/60', width: 1.2 }).text(W / 2, (a + b) / 2, t, { at: 'middle', bold: true }); })));
  },
});
