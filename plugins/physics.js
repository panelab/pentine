plugin({ name: 'Physics', about: 'Motion, projectiles, waves, lenses and circuits to pull about', author: 'Pentine', version: '1.0' });

const answer = t => card({ color: 'green' }, math(t));
const step = (why, t) => row({ gap: 16, align: 'center' }, col({ w: 150 }, small(why)), col({ grow: 1 }, math(t, { align: 'start' })));
const n = v => { const s = Math.abs(v) >= 1e5 || v && Math.abs(v) < 1e-3 ? v.toExponential(3) : String(+v.toPrecision(4)); const [a, e] = s.split('e'); return e === undefined ? a : `${+a} \\times 10^{${+e}}`; };

// Steady acceleration: three known give the other two.
block({
  name: 'motion', title: 'Steady acceleration', group: 'Physics', also: 'suvat kinematics velocity displacement time equations of motion free fall',
  about: 'Fill in any three of the five and leave the other two empty. It says which equation gives each one.',
  fields: [
    { key: 's', label: 'Displacement s, m', type: 'text', value: '' }, { key: 'u', label: 'Starting velocity u, m/s', type: 'text', value: '0' }, { key: 'v', label: 'Final velocity v, m/s', type: 'text', value: '' },
    { key: 'a', label: 'Acceleration a, m/s²', type: 'text', value: '9.81' }, { key: 't', label: 'Time t, s', type: 'text', value: '3' }, { key: 'graph', label: 'Show graph', value: true },
  ],
  draw(f, c) {
    const k = {}; for (const q of 'suvat') if (String(f[q]).trim() !== '') k[q] = calc(String(f[q])).value;
    if (Object.keys(k).length !== 3) return small(`Fill in three of the five. There ${Object.keys(k).length === 1 ? 'is 1' : `are ${Object.keys(k).length}`} now.`);
    const has = w => [...w].every(q => k[q] !== undefined), out = [];
    const put = (q, v, why, tex) => { if (!Number.isFinite(v)) throw new Error('Nothing moves like that: check the numbers'); if (q === 't' && v < -1e-9) throw new Error('That only fits a time before the start'); k[q] = v; out.push(step(why, `${tex} = ${n(v)}`)); };
    const root = (v, why) => { if (v < -1e-9) throw new Error(why); return Math.sqrt(Math.max(0, v)); };
    if (has('uat')) { put('v', k.u + k.a * k.t, 'v = u + at', `v = ${n(k.u)} + (${n(k.a)})(${n(k.t)})`); put('s', k.u * k.t + k.a * k.t ** 2 / 2, 's = ut + ½at²', `s = (${n(k.u)})(${n(k.t)}) + \\tfrac12(${n(k.a)})(${n(k.t)})^2`); }
    else if (has('uvt')) { put('a', (k.v - k.u) / k.t, 'a = (v − u) / t', `a = \\frac{${n(k.v)} - (${n(k.u)})}{${n(k.t)}}`); put('s', (k.u + k.v) / 2 * k.t, 's = ½(u + v)t', `s = \\tfrac12(${n(k.u)} + (${n(k.v)}))(${n(k.t)})`); }
    else if (has('uva')) { put('t', (k.v - k.u) / k.a, 't = (v − u) / a', `t = \\frac{${n(k.v)} - (${n(k.u)})}{${n(k.a)}}`); put('s', (k.v ** 2 - k.u ** 2) / 2 / k.a, 's = (v² − u²) / 2a', `s = \\frac{${n(k.v)}^2 - (${n(k.u)})^2}{2(${n(k.a)})}`); }
    else if (has('vat')) { put('u', k.v - k.a * k.t, 'u = v − at', `u = ${n(k.v)} - (${n(k.a)})(${n(k.t)})`); put('s', k.v * k.t - k.a * k.t ** 2 / 2, 's = vt − ½at²', `s = (${n(k.v)})(${n(k.t)}) - \\tfrac12(${n(k.a)})(${n(k.t)})^2`); }
    else if (has('sut')) { put('a', 2 * (k.s - k.u * k.t) / k.t ** 2, 'a = 2(s − ut) / t²', `a = \\frac{2(${n(k.s)} - (${n(k.u)})(${n(k.t)}))}{${n(k.t)}^2}`); put('v', k.u + k.a * k.t, 'v = u + at', `v = ${n(k.u)} + (${n(k.a)})(${n(k.t)})`); }
    else if (has('svt')) { put('u', 2 * k.s / k.t - k.v, 'u = 2s/t − v', `u = \\frac{2(${n(k.s)})}{${n(k.t)}} - (${n(k.v)})`); put('a', (k.v - k.u) / k.t, 'a = (v − u) / t', `a = \\frac{${n(k.v)} - (${n(k.u)})}{${n(k.t)}}`); }
    else if (has('sat')) { put('u', k.s / k.t - k.a * k.t / 2, 'u = s/t − ½at', `u = \\frac{${n(k.s)}}{${n(k.t)}} - \\tfrac12(${n(k.a)})(${n(k.t)})`); put('v', k.u + k.a * k.t, 'v = u + at', `v = ${n(k.u)} + (${n(k.a)})(${n(k.t)})`); }
    else if (has('suv')) { put('a', (k.v ** 2 - k.u ** 2) / 2 / k.s, 'a = (v² − u²) / 2s', `a = \\frac{${n(k.v)}^2 - (${n(k.u)})^2}{2(${n(k.s)})}`); put('t', 2 * k.s / (k.u + k.v), 't = 2s / (u + v)', `t = \\frac{2(${n(k.s)})}{${n(k.u)} + (${n(k.v)})}`); }
    else {
      // s, a and one velocity: the other is a root, and the one that comes at a time after the start is it.
      const from = k.u !== undefined, r = root(from ? k.u ** 2 + 2 * k.a * k.s : k.v ** 2 - 2 * k.a * k.s, 'It never gets that far'), time = w => from ? (w - k.u) / k.a : (k.v - w) / k.a;
      const all = [r, -r].filter(w => time(w) >= -1e-9).sort((p, q) => time(p) - time(q)); if (!all.length) throw new Error('It never gets that far');
      if (from) put('v', all[0], 'v² = u² + 2as', `v = ${all[0] < 0 ? '-' : ''}\\sqrt{(${n(k.u)})^2 + 2(${n(k.a)})(${n(k.s)})}`); else put('u', all[0], 'u² = v² − 2as', `u = ${all[0] < 0 ? '-' : ''}\\sqrt{(${n(k.v)})^2 - 2(${n(k.a)})(${n(k.s)})}`);
      put('t', time(all[0]), 't = (v − u) / a', `t = \\frac{${n(k.v)} - (${n(k.u)})}{${n(k.a)}}`);
      if (all.length > 1 && Math.abs(time(all[1]) - time(all[0])) > 1e-9) out.push(small(`It's there again after ${fmt(time(all[1]), 3)} s, going at ${fmt(all[1], 3)} m/s.`));
    }
    return col({ gap: 6 }, out, answer(`s = ${n(k.s)}\\,\\text{m}, \\quad u = ${n(k.u)}\\,\\tfrac{\\text{m}}{\\text{s}}, \\quad v = ${n(k.v)}\\,\\tfrac{\\text{m}}{\\text{s}}, \\quad a = ${n(k.a)}\\,\\tfrac{\\text{m}}{\\text{s}^2}, \\quad t = ${n(k.t)}\\,\\text{s}`),
      f.graph && k.t > 0 && chart({ kind: 'lines', title: 'Velocity and displacement over time', unit: '', labels: range(0, 8).map(i => fmt(k.t * i / 8, 2)), sets: [{ name: 'v, m/s', values: range(0, 8).map(i => k.u + k.a * k.t * i / 8) }, { name: 's, m', values: range(0, 8).map(i => { const t = k.t * i / 8; return k.u * t + k.a * t * t / 2; }) }], height: 180 }));
  },
});

block({
  name: 'projectile', title: 'Projectile', group: 'Physics', also: 'throw launch parabola range height angle gravity motion',
  about: 'Something thrown, without air. Pull the point or the sliders to change the throw.',
  fields: [{ key: 'speed', label: 'Speed, m/s', value: 20, min: 1, max: 60, step: 1 }, { key: 'angle', label: 'Angle, °', value: 45, min: 0, max: 90, step: 1 }, { key: 'from', label: 'Height, m', value: 0, min: 0, max: 50, step: 1 }, { key: 'g', label: 'Gravity, m/s²', value: 9.81 }],
  drag(id, x, y, v, c) { const s = scene(v, c), dx = Math.max(0, x - s.x(0)), dy = s.y(v.from) - y; return { angle: Math.round(Math.max(0, Math.min(90, Math.atan2(Math.max(0, dy), dx) * 180 / Math.PI))), speed: Math.max(1, Math.min(60, Math.round(Math.hypot(dx, dy) / 3))) }; },
  draw(v, c) {
    const s = scene(v, c), { vx, vy, T, R, H, top } = s, a = v.angle * Math.PI / 180;
    return col({ gap: 8 }, picture(s.w, s.h, p => {
      p.line(0, s.y(0), s.w, s.y(0), { color: 'line', width: 1.5 });
      if (v.from > 0) p.rect(s.x(0) - 14, s.y(v.from), 14, s.y(0) - s.y(v.from), { fill: 'grey/20', color: 'grey/40' });
      p.curve(t => v.from + vy * t - v.g * t * t / 2, { from: 0, to: T, n: 60, x: t => s.x(vx * t), y: s.y, color: 'blue', width: 2.4 });
      p.line(s.x(vx * top), s.y(H), s.x(vx * top), s.y(0), { color: 'faint', dash: true }).dot(s.x(vx * top), s.y(H), { color: 'orange', tip: `Highest: ${fmt(H, 2)} m after ${fmt(top, 2)} s` });
      p.dot(s.x(R), s.y(0), { color: 'red', tip: `Lands after ${fmt(T, 2)} s` }).text(s.x(vx * top) + 8, s.y(H) + 14, `${fmt(H, 1)} m`, { size: 12, color: 'muted' }).text(s.x(R), s.y(0) + 14, `${fmt(R, 1)} m`, { at: R > 0 ? 'end' : 'start', size: 12, color: 'muted' });
      const L = v.speed * 3, hx = s.x(0) + L * Math.cos(a), hy = s.y(v.from) - L * Math.sin(a);
      p.arrow(s.x(0), s.y(v.from), hx, hy, { color: 'green', width: 2.2 }).handle('v', hx, hy);
    }), row({ gap: 20 }, slider('speed', { label: 'Speed', min: 1, max: 60, step: 1, unit: ' m/s' }), slider('angle', { label: 'Angle', min: 0, max: 90, step: 1, unit: '°' })),
    lines(`t &= \\frac{v\\sin\\theta + \\sqrt{(v\\sin\\theta)^2 + 2gh}}{g} = ${n(T)}\\,\\text{s}`, `R &= v\\cos\\theta \\cdot t = ${n(R)}\\,\\text{m}`, `H &= h + \\frac{(v\\sin\\theta)^2}{2g} = ${n(H)}\\,\\text{m}`));
  },
});
const scene = (v, c) => {
  if (!(v.g > 0)) throw new Error('Gravity has to be more than 0');
  const a = v.angle * Math.PI / 180, vx = v.speed * Math.cos(a), vy = v.speed * Math.sin(a), T = (vy + Math.sqrt(vy * vy + 2 * v.g * v.from)) / v.g, R = Math.abs(vx * T) < 1e-9 ? 0 : vx * T, top = vy / v.g, H = v.from + vy * vy / 2 / v.g;
  const w = c.width, h = 250, k = Math.min((w - 60) / Math.max(R, 1), (h - 60) / Math.max(H, 1)); return { vx, vy, T, R, top, H, w, h, x: m => 24 + m * k, y: m => h - 26 - m * k };
};

block({
  name: 'waves', title: 'Adding waves', group: 'Physics', also: 'superposition interference beats standing wave sine phase frequency',
  about: 'Two waves and their sum. In step they build up, half a turn apart they cancel, and close frequencies beat.',
  fields: [{ key: 'a1', label: 'First size', value: 1, min: 0, max: 2, step: 0.1 }, { key: 'f1', label: 'First frequency, Hz', value: 2, min: 0.5, max: 10, step: 0.1 }, { key: 'a2', label: 'Second size', value: 1, min: 0, max: 2, step: 0.1 }, { key: 'f2', label: 'Second frequency, Hz', value: 2.5, min: 0.5, max: 10, step: 0.1 }, { key: 'phase', label: 'Second behind by, °', value: 0, min: 0, max: 360, step: 5 }],
  draw(v, c) {
    const T = 4, w = c.width, ph = v.phase * Math.PI / 180, one = t => v.a1 * Math.sin(2 * Math.PI * v.f1 * t), two = t => v.a2 * Math.sin(2 * Math.PI * v.f2 * t - ph), big = Math.max(v.a1 + v.a2, 0.1);
    const beat = Math.abs(v.f1 - v.f2);
    return col({ gap: 8 }, picture(w, 250, p => { const x = t => t / T * w, lane = (f, y0, s, color, width) => p.line(0, y0, w, y0, { color: 'line/45' }).curve(f, { from: 0, to: T, n: 400, x, y: q => y0 - q * s, color, width });
      lane(one, 34, 28 / big, 'blue', 1.6); lane(two, 92, 28 / big, 'orange', 1.6); lane(t => one(t) + two(t), 180, 58 / big, 'violet', 2.4);
      p.text(4, 10, 'First', { size: 12, color: 'blue' }).text(4, 68, 'Second', { size: 12, color: 'orange' }).text(4, 114, 'Together', { size: 12, color: 'violet' }); }),
    row({ gap: 20 }, slider('f2', { label: 'Frequency 2', min: 0.5, max: 10, step: 0.1, unit: ' Hz' }), slider('phase', { label: 'Behind by', min: 0, max: 360, step: 5, unit: '°' })),
    beat < 1e-9 ? math(`A = \\sqrt{A_1^2 + A_2^2 + 2A_1A_2\\cos\\varphi} = ${n(Math.sqrt(Math.max(0, v.a1 ** 2 + v.a2 ** 2 + 2 * v.a1 * v.a2 * Math.cos(ph))))}`) : math(`f_{\\text{beat}} = |f_1 - f_2| = ${n(beat)}\\,\\text{Hz}`));
  },
});

block({
  name: 'lens', title: 'Lens', group: 'Physics', also: 'optics rays image focal length converging diverging magnification light',
  about: 'Where a thin lens puts the image, with the rays that show it. Pull the arrow along. A focal length below 0 is a diverging lens.',
  fields: [{ key: 'f', label: 'Focal length, cm', value: 10, min: -30, max: 30, step: 1 }, { key: 'at', label: 'Object, cm away', value: 25, min: 1, max: 60, step: 1 }, { key: 'tall', label: 'Object height, cm', value: 6, min: 1, max: 12, step: 1 }],
  drag: (id, x, y, v, c) => ({ at: Math.max(1, Math.min(60, Math.round((c.width / 2 - x) / view(v, c)))) }),
  draw(v, c) {
    if (!v.f) return small('A focal length of 0 bends nothing. Try 10, or -10.');
    const w = c.width, h = 260, k = view(v, c), X = q => w / 2 + q * k, Y = q => h / 2 - q * k, far = Math.abs(v.at - v.f) < 1e-9, di = far ? Infinity : 1 / (1 / v.f - 1 / v.at), m = far ? Infinity : -di / v.at;
    const pic = picture(w, h, p => {
      p.line(0, Y(0), w, Y(0), { color: 'line' }).line(X(0), 14, X(0), h - 14, { color: 'blue/70', width: 2.5 });
      for (const [y, d] of [[14, v.f > 0 ? 1 : -1], [h - 14, v.f > 0 ? -1 : 1]]) p.poly([[X(0) - 6, y + 6 * d], [X(0), y], [X(0) + 6, y + 6 * d]], { color: 'blue/70', width: 2.5 });
      for (const q of [-v.f, v.f]) p.dot(X(q), Y(0), { color: 'muted' }).text(X(q), Y(0) + 14, 'F', { at: 'middle', size: 12, color: 'muted' });
      const o = [-v.at, v.tall], end = w / 2 / k;
      // Level in and through the focus, straight through the middle, and through the near focus out level.
      const hits = [[v.tall, -v.tall / v.f, 'red'], [0, -v.tall / v.at, 'green'], ...(far || Math.abs(v.tall * v.f / (v.at - v.f)) * k > h ? [] : [[-v.tall * v.f / (v.at - v.f), 0, 'orange']])];
      for (const [y, slope, color] of hits) { p.line(X(o[0]), Y(o[1]), X(0), Y(y), { color, width: 1.5 }).line(X(0), Y(y), X(end), Y(y + slope * end), { color, width: 1.5 }); if (di < 0) p.line(X(0), Y(y), X(di), Y(y + slope * di), { color: `${color}/45`, dash: true }); }
      p.arrow(X(o[0]), Y(0), X(o[0]), Y(o[1]), { color: 'text', width: 3 }).handle('o', X(o[0]), Y(0));
      if (Number.isFinite(di) && Math.abs(di * k) < w) p.arrow(X(di), Y(0), X(di), Y(v.tall * m), { color: 'violet', width: 3, dash: di < 0 });
    });
    return col({ gap: 8 }, pic, row({ gap: 20 }, slider('at', { label: 'Object', min: 1, max: 60, step: 1, unit: ' cm' }), slider('f', { label: 'Focal length', min: -30, max: 30, step: 1, unit: ' cm' })),
      far ? text('At the focus the rays come out side by side, so there is no image.', { bold: true }) : col({ gap: 4 }, math(`\\frac{1}{d_i} = \\frac{1}{f} - \\frac{1}{d_o} \\;\\Rightarrow\\; d_i = ${n(di)}\\,\\text{cm}, \\quad m = -\\frac{d_i}{d_o} = ${n(m)}`), text(`The image is ${di > 0 ? 'real, on the far side' : 'virtual, on the same side as the object'}, ${m > 0 ? 'upright' : 'upside down'} and ${Math.abs(Math.abs(m) - 1) < 1e-9 ? 'the same size' : Math.abs(m) > 1 ? 'larger' : 'smaller'}.`)));
  },
});
const view = (v, c) => c.width / 2 / 62;

block({
  name: 'circuit', title: 'Resistors', group: 'Physics', also: 'ohm law series parallel resistance current voltage power electricity',
  about: 'Resistors in series and parallel. Write them like 100 + (200 || 300), and k works for thousands.',
  fields: [{ key: 'r', label: 'Resistors, Ω', type: 'text', value: '100 + (200 || 300)', hint: '+ is one after another, || side by side' }, { key: 'v', label: 'Voltage, V', value: 12, min: 0, max: 48, step: 0.5 }],
  draw(v) {
    const t = v.r.replace(/\s+/g, ''), parts = t.match(/\d+(?:\.\d+)?[kM]?|\|\||\+|\(|\)/g) || []; if (parts.join('') !== t) throw new Error('Only numbers, +, || and brackets, like 100 + (200 || 300)');
    let i = 0; const all = []; // || holds tighter than +
    const one = () => { const q = parts[i++]; if (q === '(') { const s = sumOf(); if (parts[i++] !== ')') throw new Error('A bracket is left open'); return s; } const m = /^([\d.]+)([kM]?)$/.exec(q || ''); if (!m) throw new Error('There\'s a resistor missing'); const e = { r: m[1] * ({ k: 1e3, M: 1e6 }[m[2]] || 1), n: all.length + 1 }; if (!(e.r > 0)) throw new Error('A resistor has to be more than 0 Ω'); all.push(e); return e; };
    const side = () => { const k = [one()]; while (parts[i] === '||') { i++; k.push(one()); } return k.length > 1 ? { side: k, r: 1 / sum(k.map(e => 1 / e.r)) } : k[0]; };
    const sumOf = () => { const k = [side()]; while (parts[i] === '+') { i++; k.push(side()); } return k.length > 1 ? { line: k, r: sum(k.map(e => e.r)) } : k[0]; };
    const whole = sumOf(); if (i < parts.length) throw new Error('There\'s a bracket too many');
    const flow = (e, V) => { e.V = V; e.I = V / e.r; (e.side || []).forEach(k => flow(k, V)); (e.line || []).forEach(k => flow(k, e.I * k.r)); }; flow(whole, v.v);
    const tex = e => e.side ? `\\left(${e.side.map(k => `\\frac{1}{${tex(k)}}`).join(' + ')}\\right)^{-1}` : e.line ? e.line.map(tex).join(' + ') : n(e.r);
    return col({ gap: 8 }, slider('v', { label: 'Voltage', min: 0, max: 48, step: 0.5, unit: ' V' }), math(`R = ${tex(whole)} = ${n(whole.r)}\\,\\Omega`), answer(`I = \\frac{V}{R} = ${n(whole.I)}\\,\\text{A}, \\quad P = VI = ${n(whole.I * v.v)}\\,\\text{W}`),
      table([['Resistor', 'Ω', 'Volts', 'Amps', 'Watts'], ...all.map(e => [`R${e.n}`, fmt(e.r, 3), fmt(e.V, 4), fmt(e.I, 5), fmt(e.V * e.I, 5)])], { align: ['start', 'end', 'end', 'end', 'end'] }));
  },
});

symbols('Physics', [
  ['F{=}ma', 'F = ma', 'Second law'], ['E_k', 'E_k = \\tfrac{1}{2}mv^2', 'Kinetic energy'], ['E_p', 'E_p = mgh', 'Potential energy'], ['p', 'p = mv', 'Momentum'], ['F_g', 'F = \\frac{G m_1 m_2}{r^2}', 'Gravity'], ['F_e', 'F = \\frac{k q_1 q_2}{r^2}', 'Coulomb\'s law'],
  ['V{=}IR', 'V = IR', 'Ohm\'s law'], ['\\lambda f', 'v = \\lambda f', 'Wave speed'], ['hf', 'E = hf', 'Photon energy'], ['\\Delta x', '\\Delta x\\,\\Delta p \\ge \\frac{\\hbar}{2}', 'Uncertainty'], ['pV', 'pV = nRT', 'Ideal gas'], ['mc^2', 'E = mc^2', 'Rest energy'],
]);
