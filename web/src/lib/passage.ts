/**
 * A selected passage as Markdown, to ask an agent about it and to show it again on the chat: its words, with a blank
 * line between blocks, and every formula and drawing it touches whole, as it was written (`data-tex` from markdown.ts,
 * `data-figure` from Figure.svelte, a mermaid block's `data-src`), since what is drawn can't be read back. Buttons and
 * fields among the words are left out.
 */
const DRAWING = '[data-figure], .mermaid[data-src]';
const SKIP = 'button:not([data-part-toggle]), input, textarea, select, svg, canvas, [data-no-highlight]';
const BLOCK = 'p, h1, h2, h3, h4, h5, h6, blockquote, ul, ol, figure, figcaption, table, tr, div, section';
const FENCE = '```';

const elementOf = (n: Node) => (n instanceof Element ? n : n.parentElement);

function read(n: Node): string {
	if (n.nodeType === Node.TEXT_NODE) return (n.nodeValue ?? '').replace(/\s+/g, ' ');
	// two formulas side by side: `$a$$b$` would read as one, displayed
	const inner = () => [...n.childNodes].map(read).reduce((a, b) => a + (a.endsWith('$') && b.startsWith('$') ? ' ' : '') + b, '');
	if (!(n instanceof Element)) return inner();
	if (n.matches(DRAWING)) {
		const figure = n.getAttribute('data-figure');
		return `\n\n${FENCE}${figure === null ? 'mermaid' : 'figure'}\n${(figure ?? n.getAttribute('data-src') ?? '').trim()}\n${FENCE}\n\n`;
	}
	if (n.matches(SKIP)) return '';
	const tex = n.getAttribute('data-tex');
	if (tex !== null) return n.classList.contains('katex-display') ? `\n\n$$${tex}$$\n\n` : `$${tex}$`;
	if (n.matches('pre')) return `\n\n${FENCE}\n${(n.textContent ?? '').trimEnd()}\n${FENCE}\n\n`;
	if (n.matches('code')) return `\`${n.textContent}\``;
	if (n.matches('li')) return `\n- ${inner().trim()}\n`;
	if (n.matches('td, th')) return `${inner().trim()} | `;
	return n.matches(BLOCK) ? `\n\n${inner().trim()}\n\n` : inner();
}

export function passage(selected: Range): string {
	const range = selected.cloneRange();
	const code = elementOf(range.commonAncestorContainer)?.closest('pre, code');
	if (code) return code.closest('pre') ? `${FENCE}\n${range.toString().replace(/^\n+|\s+$/g, '')}\n${FENCE}` : `\`${range.toString().trim()}\``;
	const [first, last] = [range.startContainer, range.endContainer].map((n) => elementOf(n)?.closest(DRAWING) ?? elementOf(n)?.closest('[data-tex]'));
	if (first) range.setStartBefore(first);
	if (last) range.setEndAfter(last);
	return read(range.cloneContents())
		.replace(/ *\n(?: *\n)+/g, '\n\n')
		.trim();
}
