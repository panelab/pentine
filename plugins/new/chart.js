plugin({ name: 'My chart', about: 'Numbers typed in cells, drawn my way', author: '', version: '1.0' });

block({
  name: 'goals',
  title: 'Goals',
  about: 'How far along each thing is.',
  group: 'Mine',
  body: 'table',                       // the rest of the block is cells: c.rows
  label: 'Goal, done, out of',
  start: 'Pages read, 180, 420\nProblems, 32, 40\nCards learned, 75, 75',

  draw(v, c) {
    if (!c.rows.length) return small('Add a goal');
    return picture(c.width, c.rows.length * 46, p => {
      c.rows.forEach(([name, done, all], i) => {
        const k = Math.min(1, number(done) / number(all)) || 0, y = i * 46 + 12;
        p.text(0, y, name, { bold: true });
        p.text(c.width, y, `${done} of ${all}`, { at: 'end', color: 'muted' });
        p.rect(0, y + 13, c.width, 8, { fill: 'line', radius: 4 });
        p.rect(0, y + 13, c.width * k, 8, { fill: k === 1 ? 'green' : 'accent', radius: 4, tip: `${fmt(k * 100, 0)}%` });
      });
    });
  },
});
