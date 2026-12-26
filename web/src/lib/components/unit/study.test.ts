// node --test: studying a unit's notes (study.ts): highlights found again by their words after a rewrite, the print
// sheet with its blanks and answers, the four-step path's state, and where shaky parts and the path are reached
import { test } from 'node:test';
import assert from 'node:assert/strict';
import type { NotesHighlight } from '../../api/bindings.ts';
import { parseNotes, partAnchor, type Notes } from './notes.ts';
import { anchorOf, firstShaky, findHighlight, pathState, placeHighlights, printSheet, startsWithNotes, type PathInput } from './study.ts';

function parsed(body: string): Notes {
	const r = parseNotes(body);
	if (!r.ok) throw new Error(r.error);
	return r.notes;
}

const hl = (id: string, text: string, start: number, end: number) => ({ id, createdAt: 0, crossedOut: false, ...anchorOf(text, start, end) });

// ── highlights ──

const BEFORE = 'Treat y as a function of x. Every y-term picks up a factor y′ from the chain rule. Plug the point in last.';

test('a highlight is found where it was while the notes are the same', () => {
	const at = BEFORE.indexOf('picks up a factor');
	const h = hl('h1', BEFORE, at, at + 'picks up a factor'.length);
	assert.equal(h.quote, 'picks up a factor');
	assert.ok(h.before.endsWith('Every y-term ') && h.before.length <= 32);
	assert.ok(h.after.startsWith(' y′ from') && h.after.length <= 32);
	assert.deepEqual(findHighlight(BEFORE, h), { start: at, end: at + h.quote.length });
});

test('after a rewrite a highlight follows its words, to the copy its context matches', () => {
	const at = BEFORE.indexOf('the chain rule');
	const h = hl('h1', BEFORE, at, at + 'the chain rule'.length);
	// a new paragraph in front, the words used twice, the line broken differently
	const after =
		'Why it works: the chain rule, applied to y(x).\n\nTreat y as a function of x. Every y-term picks up\na factor y′ from the chain rule. Plug the point in last.';
	const found = findHighlight(after, h);
	assert.ok(found);
	assert.equal(after.slice(found.start, found.end), 'the chain rule');
	assert.ok(found.start > after.indexOf('\n\n'), 'the copy with its old context, not the first one');
});

test('words crossed out are found again like highlights, but once gone there is nothing to list', () => {
	const cross = (quote: string): NotesHighlight => ({ id: quote, quote, before: '', after: '', crossedOut: true, createdAt: 1 });
	const lit: NotesHighlight = { ...cross('y'), id: 'lit', quote: 'function', crossedOut: false };
	const { placed, orphans } = placeHighlights('Treat y as a function of x.', [cross('Treat y'), lit, cross('a line the rewrite dropped')]);
	assert.deepEqual(placed, [
		{ id: 'Treat y', crossedOut: true, start: 0, end: 7 },
		{ id: 'lit', crossedOut: false, start: 13, end: 21 }
	]);
	assert.deepEqual(orphans, []);
});

test('a highlight whose words are gone is listed apart, never dropped', () => {
	const a = BEFORE.indexOf('Plug the point in last');
	const b = BEFORE.indexOf('function of x');
	const gone = hl('gone', BEFORE, a, a + 'Plug the point in last'.length);
	const kept = hl('kept', BEFORE, b, b + 'function of x'.length);
	const rewritten = 'Treat y as a function of x. Substitute the point at the end.';
	assert.equal(findHighlight(rewritten, gone), null);
	const { placed, orphans } = placeHighlights(rewritten, [gone, kept]);
	assert.deepEqual(
		placed.map((p) => [p.id, rewritten.slice(p.start, p.end)]),
		[['kept', 'function of x']]
	);
	assert.deepEqual(
		orphans.map((o) => o.id),
		['gone']
	);
});

// ── print with blanks ──

const PRINT = `Lead line.

## Tangent lines {goals 1}

Plug the point in last.

:::example Find the tangent to $x^2 + y^2 = 25$ at $(3, 4)$.
1. $2x + 2yy' = 0$ — differentiate both sides
2. $y' = -x/y$ — solve for y′
3. $y - 4 = -\\tfrac34(x - 3)$ — point-slope form
:::

:::order The method
1. Differentiate both sides
2. Collect the $y'$ terms
3. Factor and divide
:::

## Pass by value {goal 2}

:::predict cpp
\`\`\`cpp
int main() { int a = 4; std::cout << a; }
\`\`\`
:::output
4
:::

:::explain Why does every $y$-term pick up a $y'$?
- $y$ is a function of $x$
- the chain rule
:::

:::example One step only.
1. $x = 1$
:::
`;

test('print hides the answers as numbered blanks, in reading order, and lists them last', () => {
	const sheet = printSheet(parsed(PRINT));
	assert.equal(sheet.lead, 'Lead line.');
	const [tangent, value] = sheet.parts;
	assert.equal(tangent.title, 'Tangent lines');

	// prose stays; a worked example keeps its first step and its whys, the rest are blanks
	assert.deepEqual(tangent.blocks[0], { kind: 'text', text: 'Plug the point in last.' });
	const ex = tangent.blocks[1];
	assert.ok(ex.kind === 'example');
	assert.equal(ex.first?.work, "$2x + 2yy' = 0$");
	assert.deepEqual(ex.blanks, [
		{ n: 1, why: 'solve for y′' },
		{ n: 2, why: 'point-slope form' }
	]);
	// steps in order: shown mixed up, one blank for the order
	const order = tangent.blocks[2];
	assert.ok(order.kind === 'order');
	assert.equal(order.n, 3);
	assert.deepEqual([...order.mixed.map((m) => m.text)].sort(), ['Collect the $y\'$ terms', 'Differentiate both sides', 'Factor and divide']);
	assert.notDeepEqual(
		order.mixed.map((m) => m.text),
		['Differentiate both sides', "Collect the $y'$ terms", 'Factor and divide'],
		'not in the right order on paper'
	);
	assert.deepEqual(
		order.mixed.map((m) => m.letter),
		['A', 'B', 'C']
	);
	// the output and each key point
	const predict = value.blocks[0];
	assert.ok(predict.kind === 'predict' && predict.n === 4 && predict.code.includes('cout'));
	const explain = value.blocks[1];
	assert.ok(explain.kind === 'explain');
	assert.deepEqual(explain.blanks, [5, 6]);
	// a one-step example hides nothing
	const one = value.blocks[2];
	assert.ok(one.kind === 'example' && one.blanks.length === 0);

	// the answer list: every blank once, numbered 1…n, with what was hidden
	assert.deepEqual(
		sheet.answers.map((a) => a.n),
		[1, 2, 3, 4, 5, 6]
	);
	assert.equal(sheet.answers[0].text, "$y' = -x/y$");
	assert.equal(sheet.answers[1].text, '$y - 4 = -\\tfrac34(x - 3)$');
	const letters = order.mixed.map((m) => m.text);
	const right = ['Differentiate both sides', "Collect the $y'$ terms", 'Factor and divide'].map((s) => order.mixed[letters.indexOf(s)].letter);
	assert.equal(sheet.answers[2].text, right.join(', '));
	assert.deepEqual([sheet.answers[3].text, sheet.answers[3].code], ['4', true]);
	assert.equal(sheet.answers[4].text, '$y$ is a function of $x$');
	assert.equal(sheet.answers[5].text, 'the chain rule');
	assert.deepEqual(
		sheet.answers.map((a) => a.part),
		['Tangent lines', 'Tangent lines', 'Tangent lines', 'Pass by value', 'Pass by value', 'Pass by value']
	);
});

test('notes with nothing to hide print with no answers', () => {
	const sheet = printSheet(parsed('## Only prose {goals 1}\n\nJust words.\n'));
	assert.deepEqual(sheet.answers, []);
});

// ── the four-step path ──

const level = (toFix: number, n = 1) => ({ level: n, toFix });
const input = (p: Partial<PathInput>): PathInput => ({ quiz: null, level: level(0), ...p });

test('the path starts at the notes until a quiz on the unit is started', () => {
	const s = pathState(input({}));
	assert.equal(s.at, 'notes');
	assert.deepEqual(s.states, { notes: 'current', quiz: 'todo', fix: 'todo', level: 'todo' });
});

test('a quiz under way is the current step; notes are done', () => {
	for (const status of ['writing', 'ready', 'inProgress', 'grading'] as const) {
		const s = pathState(input({ quiz: { status } }));
		assert.equal(s.at, 'quiz', status);
		assert.deepEqual(s.states, { notes: 'done', quiz: 'current', fix: 'todo', level: 'todo' });
	}
});

test('a finished quiz with misses waiting goes to Fix; with none left, to the level', () => {
	const fix = pathState(input({ quiz: { status: 'done' }, level: level(2) }));
	assert.equal(fix.at, 'fix');
	assert.deepEqual(fix.states, { notes: 'done', quiz: 'done', fix: 'current', level: 'todo' });
	const up = pathState(input({ quiz: { status: 'done' }, level: level(0, 2) }));
	assert.equal(up.at, 'level');
	assert.deepEqual(up.states, { notes: 'done', quiz: 'done', fix: 'done', level: 'current' });
});

test('a failed quiz leaves the path at the quiz', () => {
	assert.equal(pathState(input({ quiz: { status: 'failed' } })).at, 'quiz');
});

// ── where it is reached ──

test('the path is where a plan Notes step goes when the recipe starts with notes', () => {
	const p = (recipe: string, notes: boolean) => ({ recipe, tweaks: { notes, cards: true, chat: true } }) as Parameters<typeof startsWithNotes>[0];
	assert.equal(startsWithNotes(p('deep', true)), true);
	assert.equal(startsWithNotes(p('solo', false)), true);
	assert.equal(startsWithNotes(p('quiz', true)), true, 'the Notes first tweak');
	assert.equal(startsWithNotes(p('show', false)), false);
	assert.equal(startsWithNotes(null), false);
});

test('a shaky step opens the notes at the first shaky part in reading order', () => {
	const notes = parsed('## The idea {goals 1}\n\nA.\n\n## Tangent lines {goal 1}\n\nB.\n\n## Mistakes\n\nC.\n');
	const mark = (part: string, m: 'got' | 'shaky') => ({ part, mark: m, at: 0 });
	assert.equal(firstShaky(notes, [mark('Mistakes', 'shaky'), mark('Tangent lines', 'shaky'), mark('The idea', 'got')]), partAnchor(1, 'Tangent lines'));
	assert.equal(firstShaky(notes, [mark('The idea', 'got')]), null);
	assert.equal(firstShaky(notes, [mark('Gone part', 'shaky')]), null);
});
