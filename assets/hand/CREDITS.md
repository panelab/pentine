# What the handwriting reader is made from

`symbols.bin` is a small network I trained on single symbols, and on formulas and lines of words put together from them. The samples aren't part of the app. They come from:

- **HWRT database of handwritten symbols**, Martin Thoma, 2015, with samples from Detexify by Daniel Kirsch. [Open Database License 1.0](https://opendatacommons.org/licenses/odbl/1-0/).
- **UJI Pen Characters (Version 2)**, D. Llorens and others, UCI Machine Learning Repository. [CC BY 4.0](https://creativecommons.org/licenses/by/4.0/).

`letters.bin` and `words.txt` count how often letters follow each other, and the common words, in three public-domain books from Project Gutenberg: two editions of Darwin's *On the Origin of Species*, and Pascal's *Pensées* in English.

`tests/hand/two.json` is made of strokes from UJI Pen Characters, by a writer the network wasn't trained on.
