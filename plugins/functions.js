plugin({ name: 'More functions', about: 'Functions for graphs and tables, and trigonometry for the maths panel', author: 'Pentine', version: '1.0' });

// In a graph: y = normal(x, 0, 1). In a table: =NORMAL(A1, 0, 1).
func('normal(x, mean, sd)', (x, m = 0, s = 1) => Math.exp(-(((x - m) / s) ** 2) / 2) / (s * Math.sqrt(2 * Math.PI)), 'The bell curve');
func('logistic(x)', '1 / (1 + e^(-x))', 'An S from 0 to 1');
func('sinc(x)', x => x === 0 ? 1 : Math.sin(x) / x, 'sin x over x');
func('step(x)', x => +(x >= 0), '0 before nought, 1 after');
func('square(x)', x => Math.sign(Math.sin(x)), 'A square wave');
func('saw(x)', x => 2 * (x / (2 * Math.PI) - Math.floor(x / (2 * Math.PI) + 0.5)), 'A saw-tooth wave');
func('hypot(...sides)', (...a) => Math.hypot(...a), 'The long side of a right triangle');
func('erf(x)', x => { const t = 1 / (1 + 0.3275911 * Math.abs(x)); const y = 1 - (((((1.061405429 * t - 1.453152027) * t) + 1.421413741) * t - 0.284496736) * t + 0.254829592) * t * Math.exp(-x * x); return x < 0 ? -y : y; }, 'The error function');

symbols('Trig', [
  ['\\sin', '\\sin ', 'Sine'], ['\\cos', '\\cos ', 'Cosine'], ['\\tan', '\\tan ', 'Tangent'], ['\\sec', '\\sec ', 'Secant'], ['\\csc', '\\csc ', 'Cosecant'], ['\\cot', '\\cot ', 'Cotangent'],
  ['\\sin^{-1}', '\\sin^{-1} ', 'Inverse sine'], ['\\cos^{-1}', '\\cos^{-1} ', 'Inverse cosine'], ['\\tan^{-1}', '\\tan^{-1} ', 'Inverse tangent'],
  ['\\theta', '\\theta ', 'Theta'], ['{}^\\circ', '^\\circ ', 'Degrees'], ['\\frac{\\pi}{2}', '\\frac{\\pi}{|}', 'Part of pi'],
  ['s^2{+}c^2', '\\sin^2 \\theta + \\cos^2 \\theta = 1', 'Sine and cosine squared'], ['2\\theta', '\\sin 2\\theta = 2 \\sin \\theta \\cos \\theta', 'Double angle'], ['\\alpha{+}\\beta', '\\sin(\\alpha + \\beta) = \\sin \\alpha \\cos \\beta + \\cos \\alpha \\sin \\beta', 'Adding angles'],
  ['\\frac{a}{\\sin}', '\\frac{a}{\\sin A} = \\frac{b}{\\sin B} = \\frac{c}{\\sin C}', 'Sine rule'], ['c^2', 'c^2 = a^2 + b^2 - 2ab \\cos C', 'Cosine rule'], ['e^{i\\theta}', 'e^{i\\theta} = \\cos \\theta + i \\sin \\theta', 'Euler\'s formula'],
]);
