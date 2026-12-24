# Writing a plugin

A plugin is one JavaScript file. It can add blocks to write with, functions for graphs and tables, and buttons for the maths panel. The equation solver, the unit circle, charts, tables and diagrams in Pentine are all plugins written with exactly what's below, and their code can be read and copied from Settings, Plugins.

There are three ways to start:

- In Pentine: Settings, Plugins, then any of the four under Write one. The code is on the left and what it draws is on the right as it's typed.
- In any editor: put a `.js` file in the plugins folder (Settings, Plugins, Open folder). Pentine picks up changes when its window is looked at again.
- From a terminal: `pentine plugin new "Dice"`, then `pentine plugin check dice.js` and `pentine plugin add dice.js`.

To share one, send the file. Whoever gets it uses Add from a file or a link.

## The smallest one

```js
plugin({ name: 'Dice', about: 'Rolls dice', author: 'Me', version: '1.0' });

block({
  name: 'dice',
  title: 'Dice',
  about: 'What two dice add up to, and how likely that is.',
  fields: [{ key: 'total', label: 'Total', value: 7, min: 2, max: 12, step: 1 }],
  draw(v) {
    const ways = 6 - Math.abs(7 - v.total);
    return col(
      math(`P(${v.total}) = \\frac{${ways}}{36}`),
      slider('total', { label: 'Total', min: 2, max: 12, step: 1 }),
    );
  },
});
```

It's on the page as plain text, so a page still reads fine in any Markdown editor:

    ```dice
    total: 7
    ```

Nobody has to type that. Pressing `/` on the page and typing "dice" puts it in, and clicking it opens a form made from its `fields`.

## `block({ ... })`

| Key | What it is |
|---|---|
| `name` | The word on the fence. Small letters, digits and dashes |
| `title`, `about`, `also` | What the menu calls it, a sentence on what it does, and other words that find it |
| `group` | The heading it's under in the menu, such as `Maths` or `Charts` |
| `fields` | What can be set in the form |
| `body` | `'text'` for lines of words under the fields, `'table'` for a grid of cells |
| `label`, `start` | What the form calls the body, and what's in it to begin with |
| `draw(v, c)` | Gives back what to show. Called again whenever something changes |
| `drag(id, x, y, v, c)` | A handle in a picture was pulled to `x, y`. Gives back the fields to change |
| `act(name, v, c)` | A button was pressed. Gives back the fields to change |

`v` has the fields by key, already numbers and true or false where they should be. `c` has `body`, `lines` (without empty ones), `rows` (cells, read from commas, bars, tabs or semicolons), `width` in pixels and `dark`.

Changing the body from `drag` or `act` works too: give back `{ body: '...' }`.

### Fields

`{ key, label, type, value, options, min, max, step, hint }`. The type is worked out from `value` when it isn't given.

| Type | In the form |
|---|---|
| `number` | A box, and a slider as well when it has `min` and `max`. `pi/2` and `3/4` are numbers |
| `text` | A box |
| `choice` | One of `options` |
| `toggle` | A switch |
| `color` | One of the seven inks |

## What `draw` can give back

Any of these, inside each other as deep as needed. A plain string is Markdown, with `$x^2$` for maths.

| Call | What it draws |
|---|---|
| `col(...)`, `row(...)` | Things under or beside each other. Options go first: `row({ gap: 20, align: 'center' }, a, b)`. In a row, `w` fixes a width and `grow: 1` takes what's left. `h` keeps room for something whose height changes, so nothing under it jumps |
| `card({ color: 'green' }, ...)` | A tinted box |
| `md(s)` | Markdown: headings, lists, tables, code, maths |
| `text(s, { size, bold, color, align })`, `small(s)` | Words as they are, without Markdown |
| `math(s, { align })`, `lines(a, b, ...)` | LaTeX on its own line, in the middle unless `align` is `'start'`, or several lined up at `&` |
| `note(s, kind)` | A callout: `note`, `tip`, `important`, `warning`, `caution` |
| `table(rows, { align })` | Rows of cells, the first one the headings. `align` is `start`, `middle` or `end` for each column |
| `chart({ kind, labels, sets, title, unit, width, height })` | `kind` is `bars`, `stacked`, `across`, `lines`, `area`, `points` or `pie`. Each set is `{ name, values, color }` |
| `plot('y = sin(x)', { h })` | A graph, with everything the Graph shape can read. A list draws several curves |
| `mermaid(s)` | A Mermaid diagram |
| `picture(w, h, p => ...)` | Anything else, drawn by hand |
| `space(h)` | Room |
| `slider(key, { label, min, max, step, unit })` | Sets a number field as it's pulled |
| `choice(key, options, { label })` | Sets a field to one of a few |
| `button(label, { set: { a: 1 } })`, `button(label, { act: 'roll' })` | Sets fields, or calls `act` |

Everything changed by a slider, a button or a handle is written into the block's text and can be undone.

### Pictures

`x` runs right and `y` runs down from the top left. Angles are in degrees and turn left. Every call gives `p` back, so they can be chained.

| Call | Options |
|---|---|
| `p.line(x1, y1, x2, y2, o)`, `p.arrow(...)`, `p.poly(points, o)` | `color`, `width`, `dash`, `tip` |
| `p.shape(points, o)`, `p.rect(x, y, w, h, o)`, `p.circle(x, y, r, o)`, `p.dot(x, y, o)` | also `fill`, and `radius` on a rect |
| `p.arc(x, y, r, from, to, o)`, `p.wedge(x, y, r, from, to, o)` | `hole` on a wedge makes a ring |
| `p.curve(f, { from, to, x, y, ...o })` | `x` and `y` turn values into places |
| `p.text(x, y, words, o)` | `at` is `start`, `middle` or `end`; `size`, `bold`, `color`. `$x$` is maths |
| `p.handle(id, x, y)` | A point to drag |

`tip` is what's shown when the pointer rests there.

Colours are names, so a block suits light, dark and every theme: `blue`, `red`, `green`, `orange`, `violet`, `yellow`, `grey`, `accent`, `text`, `muted`, `faint`, `line`, `sheet`, `none`. A slash and a number is how strong it is: `blue/20`. `#rrggbb` works, and `hue(i)` gives the seven inks in turn.

```js
block({
  name: 'lever', title: 'Lever', fields: [{ key: 'at', value: 200 }],
  drag: (id, x) => ({ at: Math.round(Math.max(20, Math.min(380, x))) }),
  draw: v => picture(400, 120, p => p.line(20, 80, 380, 80, { width: 4 }).shape([[v.at, 82], [v.at - 14, 108], [v.at + 14, 108]]).handle('at', v.at, 95)),
});
```

## Maths

`calc('x^2 sin(x)')` reads an expression the way it's written by hand: `2x`, `sin^2 x`, `|x|`, `√2`, `5!`. What it gives back has:

| | |
|---|---|
| `.f(2)`, `.at({ x: 2, a: 1 })`, `.value` | Its value |
| `.diff('x')` | Its derivative. `.rules` on that lists the rules it took |
| `.tidy()` | Like terms together |
| `.roots(from, to)` | Where it's nought |
| `.poly('x')` | What multiplies each power, from the constant up, or `null` |
| `.put('x', 3)`, `.minus(other)` | Another expression |
| `.tex`, `.text`, `.names` | As LaTeX, as plain text, and the letters in it |

Numbers: `fmt(v, places)`, `texnum(v)` (a fraction when it is one), `texpi(radians)`, `fraction(v)` as `[top, bottom]`, `surd(18)` as `[3, 2]`, `sum`, `mean`, `gcd`, `range(from, to, step)`, `ticks(lo, hi, count)` as `[start, end, step]`, `zeros(f, from, to)`.

Words and tables: `csv(text)` for rows, `number(cell)` for `1,200` and `45%`, `series(rows)` for what `chart` takes, `outline(text)` for a tree from an indented list, `wide(words, size)` and `wrap(words, width, size)` for fitting them.

## Functions and symbols

```js
func('clamp(x, lo, hi)', (x, lo, hi) => Math.min(hi, Math.max(lo, x)), 'x kept between two numbers');
func('bump(x)', 'exp(-x^2)');

symbols('Sets', [['∪', '\\cup', 'Union'], ['∩', '\\cap', 'Intersection']]);
```

A function works in graphs (`y = clamp(x, -1, 1)`) and in table cells (`=CLAMP(A1, 0, 10)`). `...values` takes any number of arguments. A symbol is what the button shows, the LaTeX it types, and its name.

## What it can't do

Each plugin runs in a sandbox of its own. It has no files, no network, no timers and nothing from other plugins or pages. A `draw` that takes longer than 0.4 seconds is stopped, and a function in a graph gets 0.03. An error in a block shows where the block is, with the line it's on, and the rest of the page carries on.

A plugin of mine with the same file name as one that came with Pentine (`maths.js`, `charts.js`, `tables.js`, `diagrams.js`, `functions.js`, `physics.js`, `chemistry.js`, `statistics.js`) takes its place.
