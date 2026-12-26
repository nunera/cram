// node --test: where you are, what is next, and the way between them on the map (route.ts)
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { studyRoute, type RouteUnit } from './route.ts';
import type { Prereq, UnitStatus } from '../../api/bindings.ts';

const u = (id: string, status: UnitStatus, startedAt: number | null = null): RouteUnit => ({ id, status, startedAt });
const p = (from: string, to: string): Prereq => ({ from, to });
const none = { last: [], planned: [] };

/** Every edge key is a real prerequisite and, walked in order, they lead from `here` to `next`. */
function walks(edges: string[], prereqs: Prereq[], here: string, next: string) {
	let at = here;
	for (const key of edges) {
		const [a, b] = key.split('>');
		assert.ok(
			prereqs.some((x) => x.from === a && x.to === b),
			`${key} is not an edge`
		);
		assert.ok(a === at || b === at, `${key} does not continue from ${at}`);
		at = a === at ? b : a;
	}
	assert.equal(at, next);
}

test('a unit under way is here, the plan’s next one after it is next, joined by their edge', () => {
	const units = [u('a', 'mastered', 1), u('b', 'learning', 5), u('c', 'ready')];
	const prereqs = [p('a', 'b'), p('b', 'c')];
	const r = studyRoute({ units, prereqs, last: [], planned: ['b', 'c'] });
	assert.deepEqual(r, { here: 'b', next: 'c', edges: ['b>c'], direct: false });
});

test('nothing under way: only where to start, and no path', () => {
	const units = [u('a', 'ready'), u('b', 'locked')];
	const r = studyRoute({ units, prereqs: [p('a', 'b')], last: [], planned: ['a'] });
	assert.deepEqual(r, { here: null, next: 'a', edges: [], direct: false });
});

test('next is the plan’s first lesson, the same unit Begin teaches, before learning order', () => {
	const units = [u('a', 'ready'), u('b', 'ready'), u('c', 'ready')];
	assert.equal(studyRoute({ units, prereqs: [], last: [], planned: ['c', 'a'] }).next, 'c');
	assert.equal(studyRoute({ units, prereqs: [], ...none }).next, 'a');
});

test('the lesson last open marks where you are over a unit started later', () => {
	const units = [u('a', 'learning', 9), u('b', 'learning', 2), u('c', 'ready')];
	assert.equal(studyRoute({ units, prereqs: [], last: ['b'], planned: [] }).here, 'b');
	assert.equal(studyRoute({ units, prereqs: [], ...none }).here, 'a');
});

test('a finished lesson no longer marks where you are', () => {
	const units = [u('a', 'mastered', 9), u('b', 'learning', 2), u('c', 'ready')];
	assert.equal(studyRoute({ units, prereqs: [], last: ['a'], planned: [] }).here, 'b');
});

test('next is never the unit you are on, even when the plan teaches it first', () => {
	const units = [u('a', 'learning', 1), u('b', 'ready'), u('c', 'ready')];
	const prereqs = [p('a', 'b'), p('a', 'c')];
	for (const planned of [['a'], ['a', 'c'], []]) {
		const r = studyRoute({ units, prereqs, last: ['a'], planned });
		assert.equal(r.here, 'a');
		assert.notEqual(r.next, 'a');
		assert.ok(r.next);
		walks(r.edges, prereqs, r.here, r.next);
	}
	assert.equal(studyRoute({ units, prereqs, last: ['a'], planned: ['a', 'c'] }).next, 'c');
});

test('the path follows the arrows when it can, and takes the fewest steps', () => {
	// a → b → c → e, and a shortcut a → d → e
	const units = [u('a', 'learning', 1), u('b', 'locked'), u('c', 'locked'), u('d', 'locked'), u('e', 'locked')];
	const prereqs = [p('a', 'b'), p('b', 'c'), p('c', 'e'), p('a', 'd'), p('d', 'e')];
	const r = studyRoute({ units, prereqs, last: [], planned: ['e'] });
	assert.equal(r.edges.length, 2);
	walks(r.edges, prereqs, 'a', 'e');
});

test('siblings are joined through what they share, along real edges', () => {
	const units = [u('a', 'mastered', 1), u('b', 'learning', 2), u('c', 'ready')];
	const prereqs = [p('a', 'b'), p('a', 'c')];
	const r = studyRoute({ units, prereqs, last: [], planned: ['c'] });
	assert.equal(r.direct, false);
	assert.deepEqual(r.edges, ['a>b', 'a>c']);
	walks(r.edges, prereqs, 'b', 'c');
});

test('units with no edges between them get one direct line instead', () => {
	const units = [u('a', 'learning', 1), u('b', 'ready')];
	const r = studyRoute({ units, prereqs: [], last: [], planned: ['b'] });
	assert.deepEqual(r, { here: 'a', next: 'b', edges: [], direct: true });
});

test('a unit you know is never what is next, so once you know them all nothing is', () => {
	const units = [u('a', 'known'), u('b', 'known'), u('c', 'ready')];
	const prereqs = [p('a', 'b'), p('b', 'c')];
	assert.equal(studyRoute({ units, prereqs, ...none }).next, 'c');
	const all = units.map((x) => u(x.id, 'known'));
	assert.deepEqual(studyRoute({ units: all, prereqs, ...none }), { here: null, next: null, edges: [], direct: false });
});

test('a finished course has nothing next, and no path', () => {
	const units = [u('a', 'mastered', 1), u('b', 'mastered', 2)];
	const r = studyRoute({ units, prereqs: [p('a', 'b')], last: ['b'], planned: [] });
	assert.deepEqual(r, { here: null, next: null, edges: [], direct: false });
});

test('ids the map does not have are ignored', () => {
	const units = [u('a', 'ready')];
	const r = studyRoute({ units, prereqs: [p('gone', 'a')], last: ['gone'], planned: ['gone'] });
	assert.deepEqual(r, { here: null, next: 'a', edges: [], direct: false });
});
