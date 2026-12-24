<img src="assets/icon.svg" width="64" height="64" alt="">

# Pentine

My desktop app for learning things. Text, ink, live graphs, spreadsheets, workflows, kanban boards, videos, slides and flashcards share one page, on a board with no edges. It has a command line and an MCP server, so an agent can read, see and draw on the same pages. It's written in Rust with [Rune](https://github.com/anomalyco/rune).

![A page with a graph, a table and working beside it](docs/dark.png)

![The same app in light](docs/light.png)

![The theme generator](docs/theme.png)

![A workflow an agent drew from one line of text](docs/flow.png)

## Run it

```sh
cargo run --release
```

`rust-toolchain.toml` picks the compiler. The first build takes a few minutes, because Rune builds from source.

On macOS, install `librsvg` with Homebrew and run `./scripts/package-macos.sh` to create `target/release/Pentine.app`. Drag the app into Applications.

## The page

Click any words to change them, or empty space on the page to write. The text is Markdown with LaTeX (`$inline$` and `$$display$$`), highlighted code and `mermaid` diagrams, and each block is edited where it stands, without moving anything round it.

- A table is typed in a cell at a time. `Tab` goes to the next cell, `Enter` to the one below, and either adds a row at the end. The bar under it adds and deletes rows and columns.
- Math and diagrams stay drawn, with their source in a panel beside them. For math the panel has 108 signs on six tabs, and pointing at one shows its LaTeX.
- `/note`, `/tip`, `/important`, `/warning` and `/caution` make a coloured box. In Markdown it's the `> [!NOTE]` GitHub uses.
- **Edit as Markdown** shows any of these as plain source.

`/` on an empty line opens a menu: table, graph, math, diagram, flashcard, to-do, headings and more. `Alt` with the up and down arrows moves a block.

- A graph, table, chart or image dropped on the text docks into it, and the text makes room. Drag it off to take it out.
- Ink drawn over words belongs to them. When the text above grows, the ink moves too.
- The space round the page is for working things out.

A line with ` :: ` in it is a flashcard:

```
derivative of $\sin x$ :: $\cos x$
```

Double braces hide words to recall, one card for each: `The {{mitochondria}} makes {{ATP}}` asks two questions.

Drag over words to pick them, across as many paragraphs as I like. A box drawn from beside the words takes every paragraph it touches. A double click takes a word, a triple click the block. `Ctrl A` takes the block being typed in, then the whole text, then the board too. What's picked can be copied, cut, typed over, or made bold, italic or code.

## Videos, pictures and websites

Paste a link on an empty line or on the board and it becomes the thing it links to. Files can be dropped, or picked from the box `U` opens. `Ctrl Shift V` pastes a link as words, and a link pasted over a picked word goes behind it.

![Videos and websites on a page](docs/media.png)

- YouTube plays on the page. It starts from a stream while `yt-dlp` copies the video in at a better quality, then carries on from the copy, so jumping about in it works. The copies are kept in the data folder, up to 6 GB, with the ones watched longest ago going first. Settings, Data picks 360p to 1080p. `Space` plays and pauses, `Left` and `Right` jump 5 seconds, `J` and `L` 10, `,` and `.` go a frame at a time, `<` and `>` change the speed, `F` fills the screen. If YouTube refuses, it opens in the browser.
- My own videos play the same way. They're linked or copied into `media/` in the data folder.
- A website shows its title and picture, and opens in the browser. Rune has no web view on Linux, so it can't be used on the page.

This runs `curl`, `yt-dlp`, `ffmpeg` and Chromium when they're installed. Without `yt-dlp` YouTube opens in the browser, without Chromium a site with no picture of its own has none, and without `ffmpeg` my own videos have no still.

## Papers and slides as PDFs

Drop a PDF on the window, or run **Open a PDF** in `Ctrl K`. Its pages go on the board, to write and draw on. Dragging over words picks them, to highlight, copy or make a card from. Picking stays within one page.

## Recordings

![A recording with what was written while it ran](docs/sound.png)

`J` records from the microphone, and the header shows the time and how loud it is. When it stops, the recording goes to the top of the page it was begun on. What I typed and drew while it ran is tied to the moment: playing it marks what I was writing, and **Hear what was said** in the right-click menu goes the other way, starting three seconds earlier. The ticks on its track are the things I wrote. An `mp3`, `m4a`, `wav`, `ogg`, `opus`, `flac` or `aac` file dropped on the page plays the same way, without the ticks.

## Handwriting

Pick some ink, right-click, and **Turn into text** or **Turn into LaTeX**. It's read on this computer, and undo brings the ink back.

- Words work well when the letters are printed: 98.4% of characters right, on lines put together from the letters of 12 people the reader never saw. Joined-up writing isn't read.
- Formulas come out as a first draft to correct, so the source opens beside them. Short, clear ones are often right. On 100 formulas by strangers, most of them long, 6 came out exactly right, 28 within two symbols, and 62% of all symbols were right. Matrices aren't read at all.

What it's trained on is in [assets/hand/CREDITS.md](assets/hand/CREDITS.md).

## Presenting

`F5`, or **Present** in the header, shows any page as slides, full screen. `Shift F5` starts from what's in view. A page with no marks in it is cut at its headings, so most notes can be presented as they are.

![A page as slides](docs/slides.png)

To choose where slides begin, the marks are the ones [Slidev](https://sli.dev) uses, so the Markdown of a Slidev deck pastes in. Its Vue components, HTML and CSS classes don't come along.

````
---
layout: two-cols
transition: fade
---

## The title

* Comes in on a click
* Then this one

::right::

```python {1|3-4|all}
```

<!-- Only I see this -->
````

- Layouts: `cover`, `center`, `two-cols`, `image-left`, `quote`, `fact` and `full`. A slide that names none gets the one that suits what's on it, and one with too much on it is shrunk to fit.
- One at a time: a list with `*` for bullets, anything after `<v-clicks>`, or everything below `+++`. The numbers after a code block's language light those lines, a click each.
- `background:` takes a colour, or `[[id]]` for a picture on the page. `transition:` takes `slide-left`, `slide-up`, `fade`, `zoom` or `none`.
- Graphs still drag, sliders still slide, videos play and covers open. Tables and boards are only for looking at. Shapes beside the text go with the slide they're next to, and ink over the words stays on the page.

| Key | While presenting | Key | |
|---|---|---|---|
| `Space`, arrows | Next, back | `P` | My window: notes, next slide, clock |
| `L` | Laser | `O` | Every slide |
| `D`, `Z`, `C` | Draw, undo, clear | `B` / `W` | Black / white screen |
| `7` `Enter` | Go to slide 7 | `T` | Dark or light |

Pointing at the slide in my window shows the laser on theirs. **Save the slides as a PDF** in `Ctrl K` puts one in Downloads, a picture to a page, so its words can't be picked. It needs `ffmpeg`.

There's a Presentation template to start from, and `/` has New slide, Slide layout, Speaker notes and Pause.

## Rulers, margins and paper

Drag the blue markers on the top ruler to set the margins, and the grey ones to move the page's edges. Drag out of either ruler to pull a guide, and back onto it to remove it. Shapes snap to guides, margins and each other. The corner switches between cm, in and px, and `Shift R` hides the rulers.

Page setup, in the header, has plain, dotted, grid and ruled paper, and widths including A4.

## Tools

| Key | Tool | Key | Tool |
|---|---|---|---|
| `V` | Select | `T` | Text |
| `H` or hold `Space` | Pan | `N` | Sticky note |
| `D` | Draw | `M` | Math |
| `I` | Highlight | `P` | Graph |
| `E` | Erase | `S` | Table |
| `R` / `O` | Rectangle / ellipse | `F` | Flashcard |
| `A` | Arrow | `C` | Cover |
| `L` | Line | `K` | Kanban board |
| `X` | Laser | `Shift T` | Tidy up |
| `Shift F` | Workflow | `B` | Every block |
| `Q` | Hide a label on a picture | `J` | Record sound |

- A cover hides an answer until it's clicked.
- The laser leaves a tail that fades. Hold the button and the stroke stays until I let go. It's never saved.
- Double-click a shape to edit it, or empty board to type there.
- Arrows started or dropped on a shape stay attached when it moves. Between two shapes they run in right angles. Drag the middle handle to move the run, or pick a straight one in the style panel and drag its middle to bend it.
- `Shift` keeps proportions and angles, `Alt`-drag copies, right-click opens the menu.
- `Ctrl` + `Z`, `C`, `X`, `V`, `D` (duplicate), `G` (group), `A`. `[` and `]` change the stacking order.
- `Ctrl` + wheel, `+`, `-` and `0` zoom, `Shift 1` shows everything, `Home` goes back to the page. With `Alt` too, `+`, `-` and `0` resize the whole window's text and buttons.

## Blocks

`/` on the page, or `B` for all of them with a preview to try first. Each opens a form with fields, switches, sliders or cells, so there's nothing to learn to write. A spreadsheet pastes straight into the cells.

| | |
|---|---|
| Maths | Equations solved a step at a time, systems of equations, derivatives with their tangent, matrices, number lines |
| Trigonometry | A unit circle to drag, a sine wave with its amplitude, frequency and phase, a triangle solver |
| Charts | Bars, stacked, across, lines, area, points, pie, scatter with its best line, histogram |
| Tables | Sorted and totalled data, truth tables, tables of values, weighed-up choices |
| Physics | Steady acceleration, projectiles, adding waves, a lens, resistors |
| Chemistry | Balancing a reaction, molar mass, the periodic table, titration |
| Statistics | Data summed up, normal and binomial distributions, a line of best fit, comparing two groups |
| Diagrams | Flow charts, trees, steps, timelines, cycles, Venn diagrams, pyramids, all from plain lines of words |

Sliders and points in a block work on the page and in slides, and each pull is one step to undo. In the page's text a block is a fence with a few `key: value` lines.

## Plugins

Every block above is a plugin, and so is anything I add: one JavaScript file with blocks, functions for graphs and tables, or buttons for the maths panel. **Settings, Plugins** has an editor that draws the block beside the code as it's typed, four ways to start, and the code of the ones that came with the app to copy from. A plugin comes in from a file, a link (GitHub and gists too) or the clipboard, and each has a switch.

```js
plugin({ name: 'Dice' });
block({
  name: 'dice', title: 'Dice',
  fields: [{ key: 'total', value: 7, min: 2, max: 12, step: 1 }],
  draw: v => col(math(`P(${v.total}) = \\frac{${6 - Math.abs(7 - v.total)}}{36}`), slider('total')),
});
```

Each runs in a sandbox with no files and no network, and is stopped when it takes too long. [docs/plugins.md](docs/plugins.md) has all of it.

## Workflows

Pick a box and four dots show round it. Click one for the next box, already joined and waiting for its words. Drag one onto another shape to join the two, or onto empty board to put a box there. Double-click an arrow to write on it.

`Shift F` starts a workflow, or turns picked text into one. One chain a line, with what's on an arrow after a colon:

```
Start([Start]) -> Read -> ok?{Understood?}
ok? -> Done([Done]): yes
ok? -> Read: no
```

Mermaid flowcharts read the same way: `([pill])`, `{decision}`, `[(database)]`, `{{hexagon}}`, and `:::red` for a colour. Arrows go round boxes, and ones that share an end share a trunk. `Shift T` lays the boxes out again.

Sequence, state, class and database diagrams, mind maps, Gantt charts, timelines, pie charts, Git graphs and Sankey diagrams are in the `/` menu and are drawn in the text. A flowchart with `subgraph` groups keeps them there too, but not as boxes on the board.

## Tasks

A kanban board sits on a page like a graph does. Drag tasks between lanes, click one for its note, due date and colour, and add or rename lanes. **Tasks** in the sidebar shows every board on every page, as lanes, a list by date, or a calendar.

## Graphs

Hover to read a curve's value and slope, with its zeros, turns and crossings marked. Drag the background to look around, and click a graph before using the wheel to zoom it. Points drag, sliders slide, and the play button runs a slider by itself.

One statement a line:

```
y = a sin(b x)      a curve
f(x) = x^2          a named curve, usable on other lines
y = d(f(x))         a derivative
area(f(x), 0, a)    a shaded integral, with its value
a = 1.5             a value with a slider
(a, f(a))           a point, which drags when a slider moves it
x = -5..5           the visible range, same for y
```

Besides the usual ones there's `sec`, `csc`, `cot`, the inverse and hyperbolic functions, `cbrt`, `root`, `logb`, `min`, `max`, `mod`, `atan2`, `choose`, `deg`, `rad`, `5!`, `sin^-1`, and whatever a plugin adds: `normal`, `logistic`, `erf`, `step`, `square`, `saw`.

## Tables

They work like Excel: type to replace, `Enter` or double-click to edit, `Tab` and arrows to move, `Shift` to stretch the pick, and the corner of the pick drags to fill. `=SUM(B2:B6)` and the other usual functions work, and clicking a cell while typing a formula puts it in. Right-click adds and removes rows and columns.

Cells copy and paste to and from Excel and Google Sheets. **Chart** on a table draws it as bars, lines or a pie that follows the numbers.

## Themes and settings

`Ctrl ,` opens settings. Appearance has 18 themes, ten dark and eight light, one worn on each side, and can follow the system. On Omarchy there's one more, which copies the desktop's theme and changes with it.

**Make a theme** opens the generator. Shuffle makes one up, on hues that go together the way I pick, or it takes its colours from a picture. The board and accent colours are enough: the rest is worked out from them in OKLCH, with text held to 4.5:1 against everything it sits on. Any of the 15 colours can be set by hand too.

Import file and Paste read a theme's JSON, from here or from T3 Code, and Omarchy's `colors.toml`. My own are kept in `themes/` in the data folder, and the copy button on a theme puts its JSON on the clipboard.

The page's text, its headings, the app and code each have a font of their own. Eight come with the app besides Inter, licences in `assets/fonts/`, and any font installed on the computer can be picked too. Text comes in six sizes and four line spacings.

Graphs and tables sit straight on the page. A switch in Appearance puts them back in boxes. The corners are there too, and Pages sets the paper and width a new page starts with.

## Finding things

The sidebar has search, tasks and what's due for review, then pinned pages, folders, and the rest by when they were last changed. The headings of the open page are at the bottom. Right-click a page to rename, pin, duplicate, file or delete it. The arrow on **New page** starts from a template: lecture notes, Cornell notes, a problem set, data with a chart, a study plan, vocabulary, or a tour of the app.

`Ctrl K` searches every page, down to the words in a shape, and runs commands. Over 200 pages of 300 shapes the first search takes 20 ms and later ones 3 ms. `Ctrl N` starts a page, `Ctrl B` hides the sidebar.

`[[Derivatives]]` in the text links to that page, `[[Derivatives|slopes]]` shows other words for it, and `[[Derivatives#Examples]]` goes to a heading. Typing `[[` lists the pages. A link to a page that isn't there yet makes it. The sidebar lists what links to the open page, renaming a page changes the links to it, and `Alt Left` goes back.

`G` draws a map of the pages and the links between them. Pointing at one lights up what it's linked to, and a click opens it.

`Ctrl F` finds on the open page, in the text and in shapes, and `Ctrl H` replaces.

## Reviewing

Flashcards in the text and on the board share one queue, scheduled with FSRS. Settings, Review sets how much to remember and how many new cards a day (20 to begin with, when all pages are reviewed together), and fits the schedule to my own answers once there are enough of them. `Space` shows the answer and `1` to `4` grade it: again, hard, good, easy. **Review** in the header covers one page, **Review** in the sidebar covers all of them.

On a picture or a PDF page, `Q` and a box over a label makes a card of it: the label is covered, and the answer is what's under it.

Anki decks (`.apkg`, `.colpkg`) come in by dropping them on the window, with their schedules, answers, pictures and hidden labels, and my cards go out as one. Sounds and suspended cards are left out, and it says how many. Cards that came from Anki count as new notes there when they're sent back.

The clock in the header is a focus timer. It rests between stretches and keeps the time each page got, which **Progress** shows.

**Progress** in `Ctrl K` has my streak, how much I remember, half a year of days, what falls due over the next two weeks and the hardest cards. It counts from the first review after this was added.

## From a terminal

The same binary is the command line. With the app open a change shows in it at once, as a step to undo. With it closed the files are changed.

```sh
pentine pages
pentine show derivatives
pentine new "Photosynthesis" '# Light reactions'
pentine flow --page photo 'Sun -> Leaf -> split?{Water split?}; split? -> Sugar: yes'
pentine add graph 'y = a sin(x)' --page photo
pentine link Sun Sugar 'in the end' --page photo
pentine add web https://youtu.be/aircAruvnKk --page photo
pentine add video ~/lecture.mp4 --page photo
pentine find chlorophyll
pentine json photo --at /shapes/0
pentine see photo -o photo.png
pentine see photo --view slides --slide 2 -o two.png
pentine slides photo -o photo.pdf
pentine present photo
pentine task add 'Draw it from memory' --due friday
pentine tasks
pentine import biology.apkg
pentine cards mine.apkg
pentine sync
pentine backup pentine.zip
pentine restore pentine.zip
pentine plugins
pentine plugin new Dice
pentine plugin check dice.js
pentine plugin add dice.js
```

`pentine help` has the rest, and `--json` prints raw answers.

## For an agent

`pentine mcp` serves my pages over MCP on standard input and output. `pentine mcp --config` prints what to paste where. For Claude Code:

```sh
claude mcp add pentine -- /path/to/pentine mcp
```

There are 21 tools. `search` finds words on any page in a few milliseconds and says which shape they're in and where. `read_json` gives a page exactly as it's saved, or one shape or value of it. `see` gives back a picture of a page, part of one, one of its slides, the task board, list or calendar, or the window as it is. `build_flow` draws a workflow from text, `draw` adds or changes any shape, `list_plugins` and `save_plugin` use and write blocks, `bring_in` takes a PDF, Markdown file or Anki deck, `save_cards` writes a deck out, and the others read, write, tidy and keep the tasks. Boxes that aren't given a place are laid out clear of what's there.

The app listens on a socket only I can open, `app.sock` in the data folder. The socket stays on this machine. The network is only used for links I add and a Git address I sync with.

## Speed

One frame of the real view on my machine, in a release build, median of the bench in `src/bench.rs`:

| | Starter page | 200 paragraphs, 2000 shapes | 500 such pages, 100 shapes each |
|---|---|---|---|
| Pan | 0.9 ms | 1.4 ms | 1.0 ms |
| Pan with everything in view | 1.7 ms | 1.4 ms | |
| Zoom | 1.8 ms | 2.7 ms | |
| Move a shape | 1.9 ms | 2.4 ms | |
| Type a letter | 2.2 ms | 4.3 ms | 5.0 ms |

Away from the drawing: 20,000 Anki cards with 100,000 answers are read in 0.2 s, then hold the window up for 0.2 s as they land. Syncing 500 pages takes 0.9 s to a folder and 1.2 s to Git the first time, and under 0.1 s when nothing changed. A map of 500 pages settles in 0.2 s, one of 5,000 in 7 s, and can be used from the first 0.1 s.

Zooming over the 2000 shapes, 95 frames in 100 take under 10 ms and the slowest about 20 ms. Opening 500 pages takes 110 ms.

Panning moves what's built already instead of building it again, blocks out of view are left out, and from far away every plain shape is one drawing (under 25%, or 40% on a page with over 400 shapes). `cargo test --release bench -- --ignored --nocapture --test-threads=1` runs it.

## The same pages on two computers

Settings, Data syncs through a folder (Dropbox, Syncthing, a USB stick) or a Git repository, a few seconds after the app opens, a minute after a change and every ten minutes. When a page changed in both places the later one stays, and the other is kept as a page beside it. A card keeps whichever answer came later. The page I'm typing in waits until I'm done. A backup is one zip, and restoring it brings back what's missing without touching what's there.

## Where pages live

Changes save by themselves, in the background, one JSON file a page, in the platform's data folder for `pentine`. Existing installations keep using their `canvas` folder. `PENTINE_HOME` points it somewhere else. Deleted pages move to `deleted/` in the same folder, and Settings, Data brings them back.

An older version of a page is kept in `history/` every ten minutes or so while it changes: all of them for a day, one a day for 60 days, then one a month. **Older versions** in `Ctrl K` or a page's menu shows them and brings one back, as a step to undo. Cards keep what I've learned since. `views.json` has where I was on each page, and `reviews.log` every answer I've graded.

Pages go out as Markdown files to Downloads, one or all of them, and `.md` files come in from Settings, Data or by dropping them on the page. Shapes on the board aren't in the Markdown.

Pages from before the text and the board were one still open: their text goes to the left of what was drawn.

## Working on it

`cargo test` drives the real view with a pointer and keyboard, without a window. To take a picture instead:

```sh
cargo run -- --scene board --snap board.png --at 2 --realtime --theme dark
```

The scenes are listed in `src/main.rs`. Any `--` flag draws the starter pages, or those in `PENTINE_HOME`, and saves nothing.
