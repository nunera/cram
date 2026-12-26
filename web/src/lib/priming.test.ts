// node --test: Find what you know on the map (priming.ts): when a session colours it, and when a session is over
import { test } from 'node:test';
import assert from 'node:assert/strict';
import type { PrimingSession, UnitBelief } from './api/bindings.ts';
import { isAnswered, mapCells } from './priming.ts';

const belief = (unitId: string, more: Partial<UnitBelief> = {}): UnitBelief => ({ unitId, level: null, settled: false, source: 'unreached', asked: 0, missedObjectives: [], ...more });
const session = (more: Partial<PrimingSession> = {}): PrimingSession =>
	({
		id: 's',
		mode: 'questions',
		status: 'ready',
		answered: 2,
		current: { id: 'q', unitId: 'limits' },
		feedback: null,
		beliefs: [belief('limits'), belief('rules', { level: 'known', source: 'inferred', settled: true })],
		...more
	}) as PrimingSession;

test('the map shows an open session only while it is on screen', () => {
	const cells = mapCells(session(), true)!;
	assert.deepEqual(cells.get('limits'), { level: null, inferred: false, asking: true });
	assert.deepEqual(cells.get('rules'), { level: 'known', inferred: true, asking: false });
	// left open and closed on screen, for days maybe: the map is the units' own again
	assert.equal(mapCells(session(), false), null);
});

test('a session that is over, or none, never colours the map', () => {
	for (const status of ['done', 'abandoned'] as const) assert.equal(mapCells(session({ status }), true), null, status);
	assert.equal(mapCells(null, true), null);
	assert.equal(mapCells(undefined, true), null);
});

test('a session is answered once nothing is asked and every unit has its level', () => {
	const placed = [belief('limits', { level: 'partial' }), belief('rules', { level: 'known' })];
	const over = session({ current: null, beliefs: placed });
	assert.equal(isAnswered(over), true);

	assert.equal(isAnswered(session({ beliefs: placed })), false, 'a question is on screen');
	assert.equal(isAnswered({ ...over, feedback: { question: { unitId: 'limits' } } } as PrimingSession), false, 'its feedback is');
	assert.equal(isAnswered({ ...over, status: 'preparing' }), false, 'more questions are being written');
	assert.equal(isAnswered({ ...over, mode: 'selfSort' }), false, 'sorting by hand ends when the learner says so');
	assert.equal(isAnswered({ ...over, beliefs: [...placed, belief('integrals')] }), false, 'a unit without questions is left to sort by hand');
	assert.equal(isAnswered({ ...over, answered: 0 }), false, 'nothing was asked');
});
