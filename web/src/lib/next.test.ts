// node --test: What's next (next.ts): the units still to learn, and which of them are open now
import { test } from 'node:test';
import assert from 'node:assert/strict';
import type { CourseGraph, Prereq, Unit, UnitState, UnitStatus } from './api/bindings.ts';
import { roadmap, type Roadmap } from './next.ts';

const unit = (id: string, more: Partial<Unit> = {}): Unit => ({ id, title: id, module: '', weight: 2, masteredAt: null, testedOut: false, struggling: false, createdAt: 0, ...more }) as Unit;
const state = (unitId: string, status: UnitStatus, blockedBy: string[] = []): UnitState => ({ unitId, status, blockedBy, cardsDue: 0 }) as unknown as UnitState;
const graph = (units: Unit[], states: UnitState[], prereqs: Prereq[] = []): CourseGraph => ({ units, states, prereqs }) as unknown as CourseGraph;
const ids = (r: Roadmap) => r.now.map((n) => n.unit.id);

test('a unit the placement test found you know is not left to learn', () => {
	const units = [unit('limits'), unit('derivatives'), unit('integrals')];
	const before = roadmap(graph(units, [state('limits', 'ready'), state('derivatives', 'ready'), state('integrals', 'ready')]), null);
	assert.deepEqual([ids(before), before.left], [['limits', 'derivatives', 'integrals'], 3]);

	const after = roadmap(graph(units, [state('limits', 'known'), state('derivatives', 'known'), state('integrals', 'ready')]), null);
	assert.deepEqual([ids(after), after.left], [['integrals'], 1]);
	assert.equal(after.now[0].top, true, 'the first one left is the pick');

	const all = roadmap(graph(units, units.map((u) => state(u.id, 'known'))), null);
	assert.deepEqual([all.now, all.left], [[], 0]);
});

test('a unit does not count as unlocking one you already know', () => {
	const units = [unit('a'), unit('b'), unit('c')];
	const prereqs = [
		{ from: 'a', to: 'b' },
		{ from: 'a', to: 'c' }
	];
	const r = roadmap(graph(units, [state('a', 'ready'), state('b', 'known'), state('c', 'locked', ['a'])], prereqs), null);
	assert.deepEqual(r.now[0].why, ['Unlocks 1']);
	assert.deepEqual(
		r.soon.map((s) => s.unit.id),
		['c']
	);
});

test('mastered, fading and tested-out units are done; learning ones say so', () => {
	const units = [unit('m', { masteredAt: 1 }), unit('f', { masteredAt: 1 }), unit('t', { testedOut: true }), unit('l')];
	const r = roadmap(graph(units, [state('m', 'mastered'), state('f', 'fading'), state('t', 'mastered'), state('l', 'learning')]), null);
	assert.deepEqual([ids(r), r.left], [['l'], 1]);
	assert.deepEqual(r.now[0].why, ['Started']);
});
