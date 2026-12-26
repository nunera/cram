// node --test: what a placement quiz says of each unit it asked about (placement.ts)
import { test } from 'node:test';
import assert from 'node:assert/strict';
import type { CourseGraph, Quiz, UnitStatus } from './api/bindings.ts';
import { opened, placed } from './placement.ts';

/** A finished placement over units a, b, c and d: each question is its unit and its score (null: left blank). */
function quiz(questions: [unitId: string, score: number | null][], more: Partial<Quiz> = {}): Quiz {
	return {
		config: { kind: 'placement', unitIds: ['a', 'b', 'c', 'd'], passMark: 0.8 },
		questions: questions.map(([unitId], i) => ({ id: `q${i}`, unitId })),
		answers: questions.flatMap(([, score], i) => (score === null ? [] : [{ questionId: `q${i}`, score }])),
		flagged: [],
		...more
	} as unknown as Quiz;
}

test('each unit passes or fails on its own questions, whatever the whole quiz scored', () => {
	const r = placed(quiz([['a', 1], ['a', 1], ['b', 1], ['b', 0], ['c', 0]]));
	assert.deepEqual(r, { out: ['a'], learn: ['b', 'c'] }, 'd got no question, so nothing is said of it');
});

test('a question left blank is a miss, and a flagged one does not count', () => {
	assert.deepEqual(placed(quiz([['a', 1], ['a', null]])), { out: [], learn: ['a'] });
	assert.deepEqual(placed(quiz([['a', 1], ['a', 0]], { flagged: ['q1'] })), { out: ['a'], learn: [] });
	assert.deepEqual(placed(quiz([['a', 0]], { flagged: ['q0'] })), { out: [], learn: [] }, 'its only question was flagged');
});

test('what a quiz opens is the units outside it, next in line and not begun', () => {
	const builds: [string, string][] = [['a', 'b'], ['a', 'next'], ['a', 'begun'], ['a', 'known'], ['a', 'held'], ['b', 'beyond']];
	const status: Record<string, UnitStatus> = { a: 'mastered', b: 'ready', next: 'ready', begun: 'learning', known: 'known', held: 'ready', beyond: 'ready' };
	const g = {
		prereqs: builds.map(([from, to]) => ({ from, to })),
		states: Object.entries(status).map(([unitId, s]) => ({ unitId, status: s, blockedBy: unitId === 'held' ? ['x'] : [] }))
	} as unknown as CourseGraph;
	assert.deepEqual(opened(g, ['a'], ['a', 'b']), ['next'], 'b was asked about and missed: it is to learn, not news');
	assert.deepEqual(opened(g, ['a'], ['a']), ['b', 'next']);
	assert.deepEqual(opened(g, [], ['a', 'b']), []);
});
