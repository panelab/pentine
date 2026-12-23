plugin({ name: 'My block', about: 'What it does, in a line', author: '', version: '1.0' });

block({
  name: 'times-table',                 // what it's called in the page: ```times-table
  title: 'Times table',                // and in the / menu
  about: 'A times table of any number.',
  group: 'Mine',
  fields: [
    { key: 'of', label: 'Times', value: 7, min: 1, max: 20, step: 1 },
    { key: 'up_to', label: 'Up to', value: 10 },
    { key: 'words', label: 'Say it in words', value: false },
  ],
  draw(v, c) {
    const rows = range(1, v.up_to).map(n => [`$${n} \\times ${v.of}$`, n * v.of]);
    return col({ gap: 10 },
      md(`### The ${v.of} times table`),
      slider('of', { label: 'Times', min: 1, max: 20, step: 1, value: v.of }),
      table([['Sum', 'Is'], ...rows], { align: ['start', 'end'] }),
      v.words && note(`${v.of} times ${v.up_to} is ${v.of * v.up_to}.`, 'tip'),
    );
  },
});
