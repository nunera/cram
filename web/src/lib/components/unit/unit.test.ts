// node --test: the unit page's words (unit.ts): where it lives, its one-line facts, each card's state, the recall note
import { test } from 'node:test';
import assert from 'node:assert/strict';
import type { Card, Unit } from '../../api/bindings.ts';
import { aboutLine, cardState, oneLine, unitHref } from './unit.ts';

const DAY = 86_400_000;
const NOW = 1_800_000_000_000;

const card = (over: Partial<Card> & { phase?: Card['memory']['phase']; due?: number } = {}): Card => {
	const { phase = 'review', due = NOW + 2 * DAY, ...rest } = over;
	return { suspended: false, leech: false, memory: { phase, due } as Card['memory'], ...rest } as Card;
};

test('a unit has a page of its own under its course', () => {
	assert.equal(unitHref('c1', 'u7'), '/c/c1/unit/u7');
	assert.equal(unitHref('c 1', 'u/7'), '/c/c%201/unit/u%2F7');
});

test('a card says where it stands: paused, slipping, new, ready to review, or when it comes back', () => {
	assert.equal(cardState(card({ suspended: true, leech: true }), NOW), 'paused');
	assert.equal(cardState(card({ leech: true, due: NOW - DAY }), NOW), 'keeps slipping');
	assert.doesNotMatch(cardState(card({ leech: true, due: NOW - DAY }), NOW, true), /slipping/, 'Calm mode: not a scolding');
	assert.equal(cardState(card({ due: NOW + 2 * DAY }), NOW, true), 'back in 2 days', 'Calm mode changes only the scolding');
	assert.equal(cardState(card({ phase: 'new', due: NOW - DAY }), NOW), 'new');
	assert.equal(cardState(card({ due: NOW }), NOW), 'ready to review');
	assert.equal(cardState(card({ due: NOW - 3 * DAY }), NOW), 'ready to review');
	assert.equal(cardState(card({ due: NOW + 2 * DAY }), NOW), 'back in 2 days');
	assert.equal(cardState(card({ due: NOW + 9 * DAY }), NOW), 'back in 9 days');
});

const unit = (over: Partial<Unit> = {}): Unit => ({ module: 'Differentiation', estMinutes: 50, weight: 3, ...over }) as Unit;

test('the line under the title: module, minutes, weight on the exam', () => {
	assert.equal(aboutLine(unit(), false), 'Differentiation · 50 min · central on the exam');
	assert.equal(aboutLine(unit({ module: '', weight: 1, estMinutes: 90 }), false), 'No module · 1 h 30 min · minor on the exam');
	// a quick cram has no modules and no exam weight to speak of
	assert.equal(aboutLine(unit({ module: '' }), true), '50 min');
	assert.equal(aboutLine(unit(), true), 'Differentiation · 50 min');
	assert.equal(aboutLine(unit({ module: '3. Derivatives (§2.7-3.6)', estMinutes: 55 }), false), '3. Derivatives · 55 min · central on the exam', 'not which textbook sections it came from');
});

test('a card front on one line: a code block becomes inline code, without its language', () => {
	assert.equal(oneLine('What does this print?\n```cpp\nint a = 1;\nstd::cout << a;\n```'), 'What does this print? `int a = 1; std::cout << a;`');
	assert.equal(oneLine('Values of `-7 / 2` and\n`-7 % 2` in C++?'), 'Values of `-7 / 2` and `-7 % 2` in C++?');
	// a backtick inside the code keeps it readable: a longer fence around it
	assert.equal(oneLine('```\nchar c = `a`;\n```'), '`` char c = `a`; ``');
	assert.equal(oneLine('```py\n\n```'), '');
});
