// node --test: what the Cat tutor says aloud (speakable.ts)
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { mathWords, sentences, speakable } from './speakable.ts';

test('powers, fractions and roots read as words', () => {
	assert.equal(mathWords('x^2'), 'x squared');
	assert.equal(mathWords('y^3 + 1'), 'y cubed plus 1');
	assert.equal(mathWords('e^{-x}'), 'e to the minus x');
	assert.equal(mathWords('x^{10}'), 'x to the 10');
	assert.equal(mathWords('\\frac{a}{b}'), 'a over b');
	assert.equal(mathWords('\\tfrac{x^2}{2}'), 'x squared over 2');
	assert.equal(mathWords('\\sqrt{x}'), 'the square root of x');
	assert.equal(mathWords('a_1 = 2 \\cdot b'), 'a sub 1 equals 2 times b');
});

test('greek letters, limits and relations', () => {
	assert.equal(mathWords('\\theta \\le \\pi'), 'theta is at most pi');
	assert.equal(mathWords('\\lim_{h\\to0} f'), 'the limit as h goes to 0 of f');
	assert.equal(mathWords('\\vec{a} \\ne \\vec{b}'), 'vector a is not vector b');
	assert.equal(mathWords('\\left( x - 1 \\right)'), '(x minus 1)');
});

test('integrals and sums say where they start and end', () => {
	assert.equal(mathWords('\\displaystyle\\int_2^5(4-2x)\\,dx'), 'the integral from 2 to 5 of (4 minus 2x) d x');
	assert.equal(mathWords('\\int_0^{\\sqrt3}\\sqrt{3-x^2}\\,dx'), 'the integral from 0 to the square root of 3, of the square root of 3 minus x squared, d x');
	assert.equal(mathWords('\\int_a^b f(x)\\,dx=\\lim_{n\\to\\infty}\\sum_{i=1}^{n} f(x_i^*)\\,\\Delta x'), 'the integral from a to b of f of (x) d x equals the limit as n goes to infinity of the sum from i equals 1 to n of f of (x sub i star) delta x');
	assert.equal(mathWords('\\sum\\limits^n_{i=1} i'), 'the sum from i equals 1 to n of i');
	assert.equal(mathWords('\\int f(x)\\,dx'), 'the integral of f of (x) d x');
	assert.equal(mathWords('\\iint_D f'), 'the double integral over D of f');
	assert.equal(mathWords('\\Big[2\\sqrt u\\Big]_1^4'), '[2 the square root of u] from 1 to 4');
	assert.equal(mathWords('\\frac{x^3}{3}\\Big|_0^1'), 'x cubed over 3, from 0 to 1');
	assert.equal(mathWords('\\dfrac{dy}{dx}\\Big|_{(0,1)}=1'), 'd y over d x, at (0, 1) equals 1');
});

test('a limit from one side says which', () => {
	assert.equal(mathWords('\\lim_{x\\to a^-} f(x) = L'), 'the limit as x goes to a from the left, of f of (x) equals L');
	assert.equal(mathWords('x\\to3^+'), 'x goes to 3 from the right');
	assert.equal(mathWords('\\lim_{x\\to2^\\pm}g(x)'), 'the limit as x goes to 2 from either side, of g of (x)');
	assert.equal(mathWords('\\lim_{x\\to a^-}'), 'the limit as x goes to a from the left');
	assert.equal(mathWords('\\text{Na}^+'), 'Na plus');
});

test('a derivative is not said like its function', () => {
	assert.equal(mathWords("f'(x)"), 'f prime of (x)');
	assert.equal(mathWords("y''+y=0"), 'y double prime plus y equals 0');
	assert.equal(mathWords("f'(g(x))\\,g'(x)"), 'f prime of (g of (x)) g prime of (x)');
	assert.equal(mathWords("(f^{-1})'(1)"), '(f inverse) prime of (1)');
});

test('a letter before a bracket is a function or a product', () => {
	assert.equal(mathWords('f(a+h)'), 'f of (a plus h)');
	assert.equal(mathWords('v(t)'), 'v of (t)');
	assert.equal(mathWords('O(n \\log n)'), 'O of (n log n)');
	assert.equal(mathWords('x(x-3)'), 'x(x minus 3)');
	assert.equal(mathWords('n(n+1)'), 'n(n plus 1)');
});

test('bars say absolute value, or magnitude around a vector', () => {
	assert.equal(mathWords('|x-2|=-(x-2)'), 'the absolute value of x minus 2 equals minus (x minus 2)');
	assert.equal(mathWords('\\frac{|x|}{x}'), 'the absolute value of x, over x');
	assert.equal(mathWords('\\left|\\frac{a}{b}\\right|<1'), 'the absolute value of a over b is less than 1');
	assert.equal(mathWords('||x|-1|'), 'the absolute value of the absolute value of x, minus 1');
	assert.equal(mathWords('\\lvert x\\rvert'), 'the absolute value of x');
	assert.equal(mathWords('|\\mathbf a||\\mathbf b|\\cos\\theta'), 'the magnitude of a, the magnitude of b, cosine theta');
});

test('an argument without its braces is the one symbol after', () => {
	assert.equal(mathWords('\\frac43'), '4 over 3');
	assert.equal(mathWords('x^2\\sin\\frac1x'), 'x squared sine 1 over x');
	assert.equal(mathWords('\\tfrac12t'), '1 over 2, t');
	assert.equal(mathWords('\\sqrt\\pi'), 'the square root of pi');
	assert.equal(mathWords('\\sqrt[3]{x} + \\sqrt[n]{x}'), 'the cube root of x, plus the enth root of x');
	assert.equal(mathWords('x^{\\sqrt x}'), 'x to the square root of x');
});

test('a pause says where a part ends, so two formulas never sound the same', () => {
	assert.equal(mathWords('\\frac{x^2-4}{x-2}'), 'x squared minus 4, over x minus 2');
	assert.equal(mathWords('\\frac1x+1'), '1 over x, plus 1');
	assert.equal(mathWords('\\frac1{x+1}'), '1 over x plus 1');
	assert.equal(mathWords('\\frac14\\pi r^2'), '1 over 4, pi r squared');
	assert.equal(mathWords('\\frac1{4\\pi r^2}'), '1 over 4 pi r squared');
	assert.equal(mathWords('\\sqrt{x}+1'), 'the square root of x, plus 1');
	assert.equal(mathWords('\\sqrt{x+1}'), 'the square root of x plus 1');
	assert.equal(mathWords('2^n-1'), '2 to the n, minus 1');
	assert.equal(mathWords('2^{n-1}'), '2 to the n minus 1');
	assert.equal(mathWords('x^{3/2}+1'), 'x to the 3 over 2, plus 1');
	assert.equal(mathWords('a_n-1'), 'a sub n, minus 1');
	assert.equal(mathWords('a_{n-1}'), 'a sub n minus 1');
	assert.equal(mathWords('\\sin^4x'), 'sine to the 4, x');
	assert.equal(mathWords('e^{4x}'), 'e to the 4x');
	// a number up or down there is heard for what it is
	assert.equal(mathWords('x^8+a_1-1'), 'x to the 8 plus a sub 1 minus 1');
	assert.equal(mathWords('=\\frac1{x^2}.'), 'equals 1 over x squared.');
	assert.equal(mathWords('y=.5x'), 'y equals .5x');
});

test('letters side by side are said one by one: “dy” is no “die”', () => {
	assert.equal(mathWords('\\frac{dy}{dx}'), 'd y over d x');
	assert.equal(mathWords('du=2x\\,dx'), 'd u equals 2x d x');
	assert.equal(mathWords('ax+b'), 'a x plus b');
	assert.equal(mathWords("(fg)'"), '(f g) prime');
});

test('vectors, degrees, composition, pieces', () => {
	assert.equal(mathWords('\\mathbf a\\cdot\\mathbf b=2\\cdot3'), 'a dot b equals 2 times 3');
	assert.equal(mathWords('\\vec{a}\\times\\vec{b}'), 'vector a cross vector b');
	assert.equal(mathWords('F=f\\circ g'), 'F equals f composed with g');
	assert.equal(mathWords('\\cos50^\\circ'), 'cosine 50 degrees');
	assert.equal(mathWords('T(z)=2^z\\log_2z'), 'T of (z) equals 2 to the z, log base 2 of z');
	assert.equal(mathWords('\\frac1{13}\\langle5,-12\\rangle\\cdot\\mathbf b'), '1 over 13, the vector 5, minus 12, dot b');
	assert.equal(mathWords('(-\\infty,-1)\\cup(0,2)'), '(minus infinity, minus 1) union (0, 2)');
	assert.equal(
		mathWords('f(x)=\\begin{cases}x^2+k & x<1\\\\[6pt] 3x-1 & \\text{for }x\\ge1\\end{cases}'),
		'f of (x) equals x squared plus k when x is less than 1; 3x minus 1 for x is at least 1'
	);
});

test('markdown loses its symbols and keeps its words', () => {
	assert.equal(speakable('## The idea\n\nThis is **really** _simple_, see [the notes](https://x.org).'), 'The idea. This is really simple, see the notes.');
	assert.equal(speakable('- one\n- two\n1. three'), 'one. two. three.');
	assert.equal(speakable('> quoted `code` here'), 'quoted code here.');
	assert.equal(speakable('Run this:\n```js\nlet x = 1;\n```\nDone.'), 'Run this: Done.');
	assert.equal(speakable('![a cat](cat.png)Meow'), 'Meow.');
});

test('inline and display maths inside a message', () => {
	assert.equal(speakable('So $x^2$ grows fast.'), 'So x squared grows fast.');
	assert.equal(speakable('The rule:\n$$\\frac{a}{b} = c$$'), 'The rule: a over b equals c.');
	assert.equal(speakable('It costs $5 and $6 dollars'), 'It costs $5 and $6 dollars.');
});

test('sentences: short ones ride together, long ones split at commas, nothing lost', () => {
	const long = `${'one, two, three, four, five, six, seven, eight, nine, ten, '.repeat(8)}done.`;
	const text = `Hi. Now the product rule: the first term is u prime v. ${long} What is y prime?`;
	const parts = sentences(text);
	assert.ok(parts.length > 2, `${parts.length} parts`);
	assert.ok(parts.every((p) => p.length <= 300 && p.length > 0));
	assert.equal(parts.join(' ').split(/\s+/).join(' '), text.split(/\s+/).join(' '));
	assert.ok(parts[0].startsWith('Hi. Now the product rule'), 'a tiny first sentence rides with the next');
});
