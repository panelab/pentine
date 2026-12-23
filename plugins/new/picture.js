plugin({ name: 'My picture', about: 'Something to drag about', author: '', version: '1.0' });

const S = 40;                          // how many points one unit is

block({
  name: 'vector',
  title: 'Vector',
  about: 'An arrow to drag, with its length and angle.',
  group: 'Mine',
  fields: [{ key: 'x', value: 3 }, { key: 'y', value: 2 }],

  // Called as the handle is dragged. What it gives back is written into the fields.
  drag(id, px, py) {
    const snap = n => Math.round(n * 2) / 2;
    return { x: snap((px - 200) / S), y: snap((150 - py) / S) };
  },

  draw(v) {
    const ex = 200 + v.x * S, ey = 150 - v.y * S;
    return col({ gap: 8, align: 'center' },
      picture(400, 300, p => {
        for (let x = 0; x <= 400; x += S) p.line(x, 0, x, 300, { color: 'line', width: 1 });
        for (let y = 30; y <= 300; y += S) p.line(0, y, 400, y, { color: 'line', width: 1 });
        p.line(0, 150, 400, 150, { color: 'muted' }).line(200, 0, 200, 300, { color: 'muted' });
        p.line(200, 150, ex, 150, { color: 'blue', dash: true }).line(ex, 150, ex, ey, { color: 'red', dash: true });
        p.arrow(200, 150, ex, ey, { color: 'accent', width: 3 });
        p.handle('tip', ex, ey);
      }),
      math(`|v| = \\sqrt{${v.x}^2 + ${v.y}^2} = ${texnum(Math.hypot(v.x, v.y), 3)} \\qquad \\theta = ${texnum(Math.atan2(v.y, v.x) * 180 / Math.PI, 1)}^\\circ`),
    );
  },
});
