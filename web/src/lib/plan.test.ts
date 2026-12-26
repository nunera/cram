// node --test: the Exam prep plan's arithmetic (plan.ts): the road's stops and their step counts, how the road winds,
// and the exam line
import { test } from 'node:test';
import assert from 'node:assert/strict';
import type { Plan, PlanDay, PlanItem, PlanItemKind } from './api/bindings.ts';
import { counts, examLine, snake, stops } from './plan.ts';

const it = (kind: PlanItemKind, done = false): PlanItem => ({ kind, unitId: null, title: kind, minutes: 30, done });
const day = (d: string, items: PlanItem[], isExamDay = false): PlanDay => ({ day: d, items, isExamDay });
const plan = (pace: Plan['pace'], days: PlanDay[]): Plan => ({ courseId: 'c', generatedAt: 0, days, pace, notes: [] });

test('a stop counts its steps by kind, done ones too, and leaves rest out', () => {
	const d = day('d0', [it('review', true), it('learn', true), it('checkpoint'), it('learn'), it('checkpoint'), it('rest')]);
	assert.deepEqual(counts(d), [
		{ kind: 'review', n: 1, done: 1 },
		{ kind: 'learn', n: 2, done: 1 },
		{ kind: 'checkpoint', n: 2, done: 0 }
	]);
	assert.deepEqual(counts(day('d1', [it('rest')])), []);
});

test('the road has a stop for every plan day, today first, and a missed or ahead stop before today', () => {
	const days = [day('d0', [it('learn')]), day('d1', []), day('d2', [it('review')]), day('d3', [], true)];
	const onTrack = stops(plan({ kind: 'onTrack' }, days));
	assert.deepEqual(
		onTrack.map((s) => (s.kind === 'day' ? s.day.day : s.kind)),
		['d0', 'd1', 'd2', 'd3']
	);
	assert.deepEqual(
		onTrack.map((s) => (s.kind === 'day' ? s.index : -1)),
		[0, 1, 2, 3]
	);
	const behind = stops(plan({ kind: 'behind', units: 2 }, days));
	assert.deepEqual(behind[0], { kind: 'pace', pace: 'behind', units: 2 });
	assert.equal(behind[1].kind === 'day' && behind[1].index, 0, 'you are on the stop right after it');
	assert.equal(behind.length, 5);
	assert.deepEqual(stops(plan({ kind: 'ahead', units: 3 }, days))[0], { kind: 'pace', pace: 'ahead', units: 3 });
	assert.equal(stops(plan({ kind: 'done' }, days)).length, 4, 'nothing to be behind or ahead on');
	assert.deepEqual(stops(plan({ kind: 'onTrack' }, [])), []);
});

test('the road winds: rows of stops alternate direction', () => {
	assert.deepEqual(snake(7, 3), [
		{ row: 0, col: 0 },
		{ row: 0, col: 1 },
		{ row: 0, col: 2 },
		{ row: 1, col: 2 },
		{ row: 1, col: 1 },
		{ row: 1, col: 0 },
		{ row: 2, col: 0 }
	]);
	assert.deepEqual(snake(0, 4), []);
	// every stop gets its own place
	const at = snake(48, 8).map((p) => `${p.row}:${p.col}`);
	assert.equal(new Set(at).size, 48);
	assert.ok(snake(48, 8).every((p) => p.col >= 0 && p.col < 8));
});

test('Calm mode: the exam line has no countdown', () => {
	const now = new Date(2026, 11, 16, 12).getTime();
	const feb1 = new Date(2027, 1, 1, 9).getTime();
	assert.match(examLine(feb1, 'Final', now), /in 47 days/);
	assert.doesNotMatch(examLine(feb1, 'Final', now, true), /\bin \d+ days?\b|tomorrow/);
	assert.match(examLine(feb1, 'Final', now, true), /^Final on /);
});
