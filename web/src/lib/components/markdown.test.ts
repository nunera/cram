// node --test: code blocks in markdown (markdown.ts) are syntax highlighted, and stay escaped
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { codeLanguage, render } from './markdown.ts';

const fork = 'pid_t pid = fork();\nif (pid == 0) {\n    printf("child\\n");\n} else {\n    wait(NULL);\n}';

test('a labelled block is highlighted in its language', () => {
	const html = render('```cpp\n' + fork + '\n```');
	assert.match(html, /<pre><code class="hljs language-cpp">/);
	assert.match(html, /<span class="hljs-keyword">if<\/span>/);
	assert.match(html, /<span class="hljs-string">&quot;child\\n&quot;<\/span>/);
});

test('an unlabelled block is highlighted in the language it looks like', () => {
	const html = render('```\n' + fork + '\n```');
	assert.match(html, /<code class="hljs language-(c|cpp)">/);
	assert.match(html, /<span class="hljs-keyword">if<\/span>/);
});

test('a block in an unknown language is still highlighted by guessing', () => {
	const html = render('```notalanguage\ndef f(x):\n    return x + 1\n```');
	assert.match(html, /<span class="hljs-keyword">def<\/span>/);
});

test('a formula carries the TeX it was written in, so a passage with math in it can be read back', () => {
	assert.match(render('So $f(x_i^*)$ is a height.'), /<span data-tex="f\(x_i\^\*\)" class="katex">/);
	assert.match(render('$$\\int_a^b f(x)\\,dx$$'), /<span data-tex="\\int_a\^b f\(x\)\\,dx" class="katex-display">/);
	assert.match(render('If $a<b$ and "$c$"'), /data-tex="a&lt;b"/);
	assert.match(render('Broken: $\\frac{1$'), /<span data-tex="\\frac\{1" class="katex-error"/);
});

test('a plain text block stays plain', () => {
	const html = render('```text\nif you can, return early\n```');
	assert.equal(html.trim(), '<pre><code class="hljs language-text">if you can, return early</code></pre>');
});

test('markup inside code is shown as text, never injected', () => {
	const html = render('```html\n<script>alert(1)</script>\n```');
	assert.doesNotMatch(html, /<script>/);
	assert.match(html, /&lt;/);
	const guessed = render('```\n<img src=x onerror=alert(1)>\n```');
	assert.doesNotMatch(guessed, /<img/);
});

test('mermaid blocks are left for the diagram renderer', () => {
	const html = render('```mermaid\ngraph TD; A-->B\n```');
	assert.match(html, /^<div class="mermaid" data-src="graph TD; A--&gt;B"><pre><code>graph TD; A--&gt;B<\/code><\/pre><\/div>/);
});

// a passage quoted from a real tutor message: the indented lines under `>` are an indented code block to markdown
const quoted =
	"> Error 2: you said −∞ at 3+. Put in the side you're approaching from and read off the sign of each factor:\n" +
	'> \n' +
	">     every factor that doesn't go to zero → plug in the number\n" +
	'>     the factor that goes to zero → 0+ or 0−, depending on the side\n' +
	'> \n' +
	'> A positive number over a tiny positive number is a huge positive number.';

test('only code is coloured: prose in a code block stays plain', () => {
	assert.equal(codeLanguage("every factor that doesn't go to zero → plug in the number\nthe factor that goes to zero → 0+ or 0−, depending on the side"), null);
	assert.equal(codeLanguage('Four score and seven years ago our fathers brought forth on this continent a new nation,\nconceived in Liberty.'), null);
	assert.equal(codeLanguage('The mitochondria (as the text puts it) is where the student(s) should look first.', 'quote'), null);
	assert.equal(codeLanguage('if you can, return early', 'text'), 'text');
});

test('only code is coloured: code in a block is coloured', () => {
	assert.equal(codeLanguage(fork, 'cpp'), 'cpp');
	assert.equal(codeLanguage(fork, 'C++ main.cpp'), 'c++');
	assert.equal(codeLanguage(fork), 'auto');
	assert.equal(codeLanguage('def f(x):\n    return x + 1', 'notalanguage'), 'auto');
	assert.equal(codeLanguage('a = 1\nb = a + 2'), 'auto');
});

test('a quoted prose passage renders without code colours', () => {
	const html = render(quoted);
	assert.match(html, /<blockquote>/);
	assert.doesNotMatch(html, /hljs-/);
	assert.match(html, /<pre><code class="hljs">every factor that doesn&#39;t go to zero|<pre><code class="hljs">every factor that doesn't go to zero/);
});

test('a typed prose answer shown back as code stays plain', () => {
	assert.doesNotMatch(render('```\nThe reference changes b, so it prints 1 and then 11 because the copy is left alone.\n```'), /hljs-/);
	assert.match(render('```\nint main() { return 0; }\n```'), /hljs-keyword/);
});

test('inline code is shown as code, uncoloured, as before', () => {
	assert.equal(render('Use `fork()` here.').trim(), '<p>Use <code>fork()</code> here.</p>');
});
