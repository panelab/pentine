plugin({ name: 'My functions', about: 'Functions and symbols of my own', author: '', version: '1.0' });

// Usable at once in a graph as y = triple(x), and in a table as =TRIPLE(A1).
func('triple(x)', '3x', 'Three times as much');
func('compound(amount, rate, years)', (a, r, n) => a * (1 + r) ** n, 'What savings grow to');
// Three dots take any number of values, such as =RMS(A1:A9).
func('rms(...values)', (...a) => Math.sqrt(mean(a.map(x => x * x))), 'Root mean square');

// A tab of buttons in the maths panel: what's shown, what's typed (| is the caret), its name.
symbols('Physics', [
  ['F{=}ma', 'F = ma', 'Newton\'s second law'],
  ['\\hbar', '\\hbar ', 'Reduced Planck constant'],
  ['\\vec{F}', '\\vec{|}', 'Vector'],
]);
