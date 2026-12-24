plugin({ name: 'Chemistry', about: 'Balanced equations, molar masses, the elements and titrations', author: 'Pentine', version: '1.0' });

// Symbol, name and standard atomic weight, in order. Brackets in the last mean the longest-lived isotope.
const E = `H Hydrogen 1.008|He Helium 4.0026|Li Lithium 6.94|Be Beryllium 9.0122|B Boron 10.81|C Carbon 12.011|N Nitrogen 14.007|O Oxygen 15.999|F Fluorine 18.998|Ne Neon 20.180|Na Sodium 22.990|Mg Magnesium 24.305|Al Aluminium 26.982|Si Silicon 28.085|P Phosphorus 30.974|S Sulfur 32.06|Cl Chlorine 35.45|Ar Argon 39.95|K Potassium 39.098|Ca Calcium 40.078|Sc Scandium 44.956|Ti Titanium 47.867|V Vanadium 50.942|Cr Chromium 51.996|Mn Manganese 54.938|Fe Iron 55.845|Co Cobalt 58.933|Ni Nickel 58.693|Cu Copper 63.546|Zn Zinc 65.38|Ga Gallium 69.723|Ge Germanium 72.630|As Arsenic 74.922|Se Selenium 78.971|Br Bromine 79.904|Kr Krypton 83.798|Rb Rubidium 85.468|Sr Strontium 87.62|Y Yttrium 88.906|Zr Zirconium 91.224|Nb Niobium 92.906|Mo Molybdenum 95.95|Tc Technetium (97)|Ru Ruthenium 101.07|Rh Rhodium 102.91|Pd Palladium 106.42|Ag Silver 107.87|Cd Cadmium 112.41|In Indium 114.82|Sn Tin 118.71|Sb Antimony 121.76|Te Tellurium 127.60|I Iodine 126.90|Xe Xenon 131.29|Cs Caesium 132.91|Ba Barium 137.33|La Lanthanum 138.91|Ce Cerium 140.12|Pr Praseodymium 140.91|Nd Neodymium 144.24|Pm Promethium (145)|Sm Samarium 150.36|Eu Europium 151.96|Gd Gadolinium 157.25|Tb Terbium 158.93|Dy Dysprosium 162.50|Ho Holmium 164.93|Er Erbium 167.26|Tm Thulium 168.93|Yb Ytterbium 173.05|Lu Lutetium 174.97|Hf Hafnium 178.49|Ta Tantalum 180.95|W Tungsten 183.84|Re Rhenium 186.21|Os Osmium 190.23|Ir Iridium 192.22|Pt Platinum 195.08|Au Gold 196.97|Hg Mercury 200.59|Tl Thallium 204.38|Pb Lead 207.2|Bi Bismuth 208.98|Po Polonium (209)|At Astatine (210)|Rn Radon (222)|Fr Francium (223)|Ra Radium (226)|Ac Actinium (227)|Th Thorium 232.04|Pa Protactinium 231.04|U Uranium 238.03|Np Neptunium (237)|Pu Plutonium (244)|Am Americium (243)|Cm Curium (247)|Bk Berkelium (247)|Cf Californium (251)|Es Einsteinium (252)|Fm Fermium (257)|Md Mendelevium (258)|No Nobelium (259)|Lr Lawrencium (262)|Rf Rutherfordium (267)|Db Dubnium (268)|Sg Seaborgium (269)|Bh Bohrium (270)|Hs Hassium (269)|Mt Meitnerium (277)|Ds Darmstadtium (281)|Rg Roentgenium (282)|Cn Copernicium (285)|Nh Nihonium (286)|Fl Flerovium (290)|Mc Moscovium (290)|Lv Livermorium (293)|Ts Tennessine (294)|Og Oganesson (294)`
  .split('|').map((l, i) => { const [s, name, m] = l.split(' '); return { s, name, z: i + 1, m: parseFloat(m.replace('(', '')), made: m[0] === '(' }; });
const by = new Map(E.map(e => [e.s, e]));

// How many of each atom are in a formula, and its charge: Ca(OH)2, CuSO4·5H2O, SO4^2-, Fe^3+.
const atoms = src => {
  let t = src.trim().replace(/\((?:s|l|g|aq)\)$/, '').replace(/[₀-₉]/g, d => '₀₁₂₃₄₅₆₇₈₉'.indexOf(d)).replace(/\s/g, ''), charge = 0;
  const q = /\^?\{?(\d*)([+-])\}?$/.exec(t); if (q && (t.includes('^') || !q[1])) { charge = (q[1] ? +q[1] : 1) * (q[2] === '+' ? 1 : -1); t = t.slice(0, q.index); }
  if (t === 'e' && charge === -1) return { n: new Map(), charge };
  const all = new Map(), put = (into, k, c) => into.set(k, (into.get(k) || 0) + c);
  for (const part of t.split(/[·*.]/)) {
    const m = /^(\d*)(.*)$/.exec(part), body = m[2], stack = [new Map()]; let i = 0; if (!body) throw new Error(`"${src.trim()}" isn't a formula`);
    const num = () => { const d = /^\d+/.exec(body.slice(i)); if (d) i += d[0].length; return d ? +d[0] : 1; };
    while (i < body.length) {
      if ('([{'.includes(body[i])) { i++; stack.push(new Map()); continue; }
      if (')]}'.includes(body[i])) { i++; if (stack.length < 2) throw new Error(`"${src.trim()}" has a bracket too many`); const c = num(), top = stack.pop(); top.forEach((v, k) => put(stack[stack.length - 1], k, v * c)); continue; }
      const s = /^[A-Z][a-z]?/.exec(body.slice(i)); if (!s) throw new Error(`"${src.trim()}": elements start with a capital, like NaCl`);
      const el = by.has(s[0]) ? s[0] : by.has(s[0][0]) ? s[0][0] : null; if (!el) throw new Error(`There's no element ${s[0]}`);
      i += el.length; put(stack[stack.length - 1], el, num());
    }
    if (stack.length > 1) throw new Error(`"${src.trim()}" has a bracket left open`);
    stack[0].forEach((v, k) => put(all, k, v * (m[1] ? +m[1] : 1)));
  }
  return { n: all, charge };
};
const tex = src => { const st = /\((s|l|g|aq)\)$/.exec(src.trim()); let t = src.trim().replace(/\((?:s|l|g|aq)\)$/, ''); const q = /\^?\{?(\d*)([+-])\}?$/.exec(t); let up = ''; if (q && (t.includes('^') || !q[1])) { up = `^{${q[1]}${q[2]}}`; t = t.slice(0, q.index); }
  return `\\mathrm{${t.replace(/([A-Za-z)\]])(\d+)/g, '$1_{$2}').replace(/[·*]/g, '\\cdot ')}}${up}${st ? `\\,(\\mathrm{${st[1]}})` : ''}`; };

const balance = src => {
  const sides = src.split(/\s*(?:<=>|<->|->|→|⇌|=)\s*/); if (sides.length !== 2 || sides.some(s => !s.trim())) throw new Error('Write both sides with an arrow, like H2 + O2 -> H2O');
  const [left, right] = sides.map(s => s.split(/\s+\+\s+|\+(?=\s*[A-Z(\[])/).map(t => t.trim().replace(/^\d+\s*(?=[A-Z(\[])/, '')).filter(Boolean)), all = [...left, ...right], k = all.map(atoms), names = [...new Set(k.flatMap(a => [...a.n.keys()]))];
  const rows = names.map(e => k.map((a, i) => (a.n.get(e) || 0) * (i < left.length ? 1 : -1))); if (k.some(a => a.charge)) rows.push(k.map((a, i) => a.charge * (i < left.length ? 1 : -1)));
  // Whole-number elimination, so nothing is lost to rounding.
  const g = (a, b) => { while (b) [a, b] = [b, a % b]; return a < 0n ? -a : a; }, m = rows.map(r => r.map(BigInt)), lead = []; let r = 0;
  for (let c = 0; c < all.length && r < m.length; c++) { const at = m.findIndex((q, i) => i >= r && q[c]); if (at < 0) continue; [m[r], m[at]] = [m[at], m[r]]; m.forEach((q, i) => { if (i === r || !q[c]) return; const a = m[r][c], b = q[c]; let w = q.map((v, j) => v * a - m[r][j] * b); const d = w.reduce(g, 0n); if (d) w = w.map(v => v / d); m[i] = w; }); lead.push(c); r++; }
  const free = range(0, all.length - 1).filter(c => !lead.includes(c)); if (!free.length) throw new Error('These can\'t balance: check the formulas'); if (free.length > 1) throw new Error('This balances in more than one way. Split it into separate reactions');
  let top = 1n; lead.forEach((c, i) => { const d = m[i][c]; top = top * d / g(top, d); }); if (top < 0n) top = -top;
  let x = all.map((_, c) => c === free[0] ? top : 0n); lead.forEach((c, i) => { x[c] = -m[i][free[0]] * top / m[i][c]; });
  const d = x.reduce(g, 0n) * (x.find(v => v) < 0n ? -1n : 1n); x = x.map(v => Number(v / d)); if (x.some(v => v <= 0)) throw new Error('These can\'t balance: something is missing from one side');
  return { left, right, all, k, names, x };
};

block({
  name: 'reaction', title: 'Balance a reaction', group: 'Chemistry', also: 'chemical equation stoichiometry coefficients combustion moles',
  about: 'Write a reaction without its numbers and get them worked out, with every atom counted. Give a mass to see how much of everything else goes with it.',
  fields: [{ key: 'reaction', label: 'Reaction', type: 'text', value: 'C3H8 + O2 -> CO2 + H2O', hint: 'Charges work too: MnO4^- + Fe^2+ + H^+ -> Mn^2+ + Fe^3+ + H2O' }, { key: 'grams', label: 'Grams of the first', value: 0, hint: '0 leaves the masses out' }, { key: 'count', label: 'Count the atoms', value: true }],
  draw(v) {
    const b = balance(v.reaction), show = (from, to) => b.all.slice(from, to).map((f, i) => `${b.x[from + i] > 1 ? b.x[from + i] : ''}${tex(f)}`).join(' + '), n = b.left.length;
    const mass = b.k.map(a => sum([...a.n].map(([e, c]) => by.get(e).m * c))), mol = v.grams / mass[0] / b.x[0];
    return col({ gap: 8 }, card({ color: 'green' }, math(`${show(0, n)} \\;\\rightarrow\\; ${show(n)}`)),
      v.count && table([['', 'Before', 'After'], ...b.names.map(e => [by.get(e).name, String(sum(b.left.map((_, i) => (b.k[i].n.get(e) || 0) * b.x[i]))), String(sum(b.right.map((_, i) => (b.k[n + i].n.get(e) || 0) * b.x[n + i])))])], { align: ['start', 'end', 'end'] }),
      v.grams > 0 && mass[0] > 0 && table([['', 'Moles', 'Grams'], ...b.all.map((f, i) => [f, fmt(mol * b.x[i], 4), fmt(mol * b.x[i] * mass[i], 3)])], { align: ['start', 'end', 'end'] }));
  },
});

block({
  name: 'molar-mass', title: 'Molar mass', group: 'Chemistry', also: 'molecular weight moles grams formula percent composition',
  about: 'What a mole of something weighs and how much of that each element is. Turns grams into moles as well.',
  fields: [{ key: 'formula', label: 'Formula', type: 'text', value: 'CuSO4·5H2O', hint: 'Ca(OH)2 and CuSO4·5H2O both work. * does for the dot' }, { key: 'grams', label: 'Grams', value: 10 }],
  draw(v, c) {
    const a = atoms(v.formula), part = [...a.n].map(([e, k]) => ({ ...by.get(e), k, w: by.get(e).m * k })), M = sum(part.map(p => p.w)); let at = 0;
    return col({ gap: 8 }, card({ color: 'green' }, math(`M\\left(${tex(v.formula)}\\right) = ${fmt(M, 3)}\\,\\tfrac{\\text{g}}{\\text{mol}}`)),
      picture(c.width, 26, p => part.forEach((q, i) => { const w = q.w / M * c.width; p.rect(at, 0, Math.max(1, w - 2), 26, { fill: hue(i) + '/35', radius: 4, tip: `${q.name}: ${fmt(q.w / M * 100, 2)}%` }); if (w > 34) p.text(at + w / 2, 13, q.s, { at: 'middle', size: 13, bold: true }); at += w; })),
      table([['Element', 'Atoms', 'Each', 'Share'], ...part.map(p => [p.name, String(p.k), fmt(p.m, 4), `${fmt(p.w / M * 100, 2)}%`])], { align: ['start', 'end', 'end', 'end'] }),
      v.grams > 0 && math(`n = \\frac{m}{M} = \\frac{${fmt(v.grams, 4)}}{${fmt(M, 3)}} = ${fmt(v.grams / M, 5)}\\,\\text{mol}`), part.some(p => p.made) && small('One of these has no stable form, so its mass is for the longest-lived one.'));
  },
});

// Column and row of an element in the usual long table.
const spot = z => { if (z === 1) return [0, 0]; if (z === 2) return [17, 0]; for (const [from, y] of [[3, 1], [11, 2]]) if (z < from + 8) { const i = z - from; return [i < 2 ? i : i + 10, y]; } for (const [from, y] of [[19, 3], [37, 4]]) if (z < from + 18) return [z - from, y]; const [from, y] = z < 87 ? [55, 5] : [87, 6], i = z - from; return i < 2 ? [i, y] : i < 17 ? [i, y + 2.4] : [i - 14, y]; };
const sort = z => { const [x, y] = spot(z); if (y > 7) return ['Lanthanides and actinides', 'violet']; if (x === 17) return ['Noble gas', 'grey']; if ([1, 6, 7, 8, 15, 16, 34].includes(z)) return ['Nonmetal', 'green']; if (x === 16) return ['Halogen', 'yellow']; if ([5, 14, 32, 33, 51, 52].includes(z)) return ['Metalloid', 'orange']; if (x === 0) return ['Alkali metal', 'red']; if (x === 1) return ['Alkaline earth metal', 'orange']; return x < 12 ? ['Transition metal', 'blue'] : ['Metal', 'accent']; };
const NOBLE = [[86, 'Rn'], [54, 'Xe'], [36, 'Kr'], [18, 'Ar'], [10, 'Ne'], [2, 'He']];
const ODD = { Cr: '[Ar] 3d^5 4s^1', Cu: '[Ar] 3d^10 4s^1', Nb: '[Kr] 4d^4 5s^1', Mo: '[Kr] 4d^5 5s^1', Ru: '[Kr] 4d^7 5s^1', Rh: '[Kr] 4d^8 5s^1', Pd: '[Kr] 4d^10', Ag: '[Kr] 4d^10 5s^1', La: '[Xe] 5d^1 6s^2', Ce: '[Xe] 4f^1 5d^1 6s^2', Gd: '[Xe] 4f^7 5d^1 6s^2', Pt: '[Xe] 4f^14 5d^9 6s^1', Au: '[Xe] 4f^14 5d^10 6s^1', Ac: '[Rn] 6d^1 7s^2', Th: '[Rn] 6d^2 7s^2', Pa: '[Rn] 5f^2 6d^1 7s^2', U: '[Rn] 5f^3 6d^1 7s^2', Np: '[Rn] 5f^4 6d^1 7s^2', Cm: '[Rn] 5f^7 6d^1 7s^2', Lr: '[Rn] 5f^14 7s^2 7p^1' };
const shells = e => { if (ODD[e.s]) return ODD[e.s]; const core = NOBLE.find(q => q[0] < e.z); let left = e.z - (core ? core[0] : 0), out = []; for (const [o, cap] of [['1s', 2], ['2s', 2], ['2p', 6], ['3s', 2], ['3p', 6], ['4s', 2], ['3d', 10], ['4p', 6], ['5s', 2], ['4d', 10], ['5p', 6], ['6s', 2], ['4f', 14], ['5d', 10], ['6p', 6], ['7s', 2], ['5f', 14], ['6d', 10], ['7p', 6]].slice({ 0: 0, 2: 1, 10: 3, 18: 5, 36: 8, 54: 11, 86: 15 }[core ? core[0] : 0])) { if (left <= 0) break; out.push([o, Math.min(cap, left)]); left -= cap; } return `${core ? `[${core[1]}] ` : ''}${out.sort((a, b) => a[0][0] - b[0][0] || 'spdf'.indexOf(a[0][1]) - 'spdf'.indexOf(b[0][1])).map(q => `${q[0]}^${q[1]}`).join(' ')}`; };

block({
  name: 'elements', title: 'Periodic table', group: 'Chemistry', also: 'element atom atomic number mass electron configuration group period',
  about: 'Every element, with one picked out. Pull the point to look at another.',
  fields: [{ key: 'element', label: 'Element', type: 'text', value: 'Fe', hint: 'A symbol, a name or a number' }],
  drag(id, x, y, v, c) { const w = c.width / 18; let best = E[0], d = Infinity; for (const e of E) { const [a, b] = spot(e.z), q = Math.hypot((a + 0.5) * w - x, (b + 0.5) * w * 0.98 - y); if (q < d) [best, d] = [e, q]; } return { element: best.s }; },
  draw(v, c) {
    const t = String(v.element).trim(), e = by.get(t) || E.find(q => q.name.toLowerCase() === t.toLowerCase() || String(q.z) === t || q.s.toLowerCase() === t.toLowerCase()); if (!e) throw new Error(`There's no element ${t}`);
    const w = c.width / 18, h = w * 0.98, [x, y] = spot(e.z), [what, color] = sort(e.z);
    return col({ gap: 10 }, picture(c.width, h * 9.5, p => { for (const q of E) { const [a, b] = spot(q.z), k = sort(q.z), on = q === e; p.rect(a * w + 1, b * h + 1, w - 2, h - 2, { fill: `${k[1]}/${on ? 60 : 20}`, radius: 3, tip: `${q.z}  ${q.name}` }); if (w > 17) p.text((a + 0.5) * w, (b + 0.5) * h, q.s, { at: 'middle', size: Math.min(13, w * 0.42), bold: on }); } p.rect(x * w, y * h, w, h, { color: 'text', width: 2, radius: 4 }).handle('at', (x + 0.5) * w, (y + 0.95) * h); }),
      row({ gap: 20, align: 'center' }, card({ color }, text(String(e.z), { size: 12, color: 'muted' }), text(e.s, { size: 34, bold: true })), col({ grow: 1, gap: 3 }, text(e.name, { size: 19, bold: true }), text(`${what}. ${y > 7 ? '' : `Group ${x + 1}, `}period ${y > 7 ? y - 1.4 : y + 1}. ${e.made ? `Longest-lived isotope ${e.m}` : `Mass ${e.m}`}`), math(shells(e).replace(/\[(\w+)\]/, '[\\mathrm{$1}]\\,').replace(/\^(\d+)/g, '^{$1}\\,').replace(/([spdf])\^/g, '\\mathrm{$1}^'), { align: 'start' }))));
  },
});

block({
  name: 'titration', title: 'Titration', group: 'Chemistry', also: 'ph curve acid base buffer equivalence pka indicator',
  about: 'How the pH climbs as a strong base goes into an acid. A pKa below 0 is a strong acid. Pull the slider to add the base.',
  fields: [{ key: 'pka', label: 'pKa of the acid', value: 4.76, min: -2, max: 12, step: 0.01 }, { key: 'acid', label: 'Acid, mol/L', value: 0.1 }, { key: 'volume', label: 'Acid, mL', value: 25 }, { key: 'base', label: 'Base, mol/L', value: 0.1 }, { key: 'added', label: 'Base added, mL', value: 12.5, min: 0, max: 50, step: 0.1 }],
  draw(v, c) {
    if (!(v.acid > 0 && v.base > 0 && v.volume > 0)) throw new Error('The acid, its volume and the base have to be more than 0');
    // The charges have to balance: H + Na = OH + A. It only crosses once, so halving finds it.
    const Ka = 10 ** -v.pka, ph = add => { const V = v.volume + add, Ca = v.acid * v.volume / V, Cb = v.base * add / V; let lo = -1, hi = 15; for (let i = 0; i < 60; i++) { const m = (lo + hi) / 2, H = 10 ** -m; if (H + Cb - 1e-14 / H - Ca * Ka / (Ka + H) > 0) lo = m; else hi = m; } return (lo + hi) / 2; };
    const eq = v.acid * v.volume / v.base, most = eq * 2, w = c.width, h = 260, x = a => 36 + a / most * (w - 50), y = q => 10 + (14 - q) / 14 * (h - 40), now = Math.min(v.added, most), at = ph(now);
    return col({ gap: 8 }, picture(w, h, p => {
      for (const q of [0, 2, 4, 6, 8, 10, 12, 14]) p.line(36, y(q), w - 14, y(q), { color: q === 7 ? 'line' : 'line/45' }).text(28, y(q), String(q), { at: 'end', size: 11, color: 'muted' });
      p.line(x(eq), y(14), x(eq), y(0), { color: 'faint', dash: true }).curve(ph, { from: 0, to: most, n: 220, x, y, color: 'blue', width: 2.4 }).dot(x(eq), y(ph(eq)), { color: 'orange', tip: `Even: pH ${fmt(ph(eq), 2)}` }).dot(x(now), y(at), { color: 'red', tip: `pH ${fmt(at, 2)}` });
      if (v.pka > 0) p.dot(x(eq / 2), y(ph(eq / 2)), { color: 'green', tip: 'Half way, where the pH is about the pKa' });
      p.text(x(eq), h - 8, `${fmt(eq, 2)} mL`, { at: 'middle', size: 11, color: 'muted' }); }),
    slider('added', { label: 'Base added', min: 0, max: Math.round(most * 10) / 10, step: 0.1, unit: ' mL' }),
    text(`pH ${fmt(at, 2)} after ${fmt(now, 1)} mL. They're even at ${fmt(eq, 2)} mL, where the pH is ${fmt(ph(eq), 2)}.`));
  },
});

symbols('Chemistry', [
  ['\\rightarrow', '\\rightarrow ', 'Goes to'], ['\\rightleftharpoons', '\\rightleftharpoons ', 'Both ways'], ['H_2O', '\\mathrm{H_2O}', 'Water'], ['{}^{A}_{Z}X', '{}^{|}_{}\\mathrm{X}', 'Isotope'], ['\\Delta H', '\\Delta H^\\circ ', 'Enthalpy'], ['\\Delta G', '\\Delta G = \\Delta H - T\\Delta S', 'Free energy'],
  ['pH', '\\mathrm{pH} = -\\log_{10}[\\mathrm{H^+}]', 'pH'], ['pH{=}pK_a', '\\mathrm{pH} = \\mathrm{p}K_a + \\log_{10}\\frac{[\\mathrm{A^-}]}{[\\mathrm{HA}]}', 'Henderson-Hasselbalch'], ['K_c', 'K_c = \\frac{[C]^c[D]^d}{[A]^a[B]^b}', 'Equilibrium'], ['k', 'k = Ae^{-E_a/RT}', 'Arrhenius'], ['E', 'E = E^\\circ - \\frac{RT}{nF}\\ln Q', 'Nernst'],
]);
