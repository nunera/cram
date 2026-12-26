// node --test: readiness by chapter and objective (exam.ts): chapters from units' modules with their exam-weighted
// standing; objectives with their quiz evidence or no state at all
import { test } from 'node:test';
import assert from 'node:assert/strict';
import type { Readiness, ReadinessBand, Unit, UnitReadiness, WeakObjective } from './api/bindings.ts';
import { chapters, objectiveBand } from './exam.ts';

const ready = (units: UnitReadiness[]): Readiness => ({ ready: 0, unitsTotal: units.length, unitsStrong: units.filter((u) => u.band === 'strong').length, units });
const ur = (unitId: string, band: ReadinessBand, score = 0): UnitReadiness => ({ unitId, band, score });
const unit = (id: string, module: string, weight = 1, objectives: string[] = []): Unit => ({
	id,
	courseId: 'c',
	title: id.toUpperCase(),
	summary: '',
	objectives,
	estMinutes: 30,
	weight,
	sourceRefs: [],
	module,
	pos: null,
	testedOut: false,
	masteredAt: null,
	startedAt: null,
	prior: null,
	createdAt: 0
});

test('chapters follow the map order of their modules and hold only units readiness has', () => {
	const units = [unit('a', 'Limits'), unit('b', 'Derivatives'), unit('c', 'Limits'), unit('x', 'Integrals'), unit('d', '')];
	// x has no readiness yet (added since it was read): the chapters leave it out too
	const r = ready([ur('a', 'strong'), ur('b', 'shaky'), ur('c', 'notStarted'), ur('d', 'notStarted')]);
	const cs = chapters(units, r, []);
	assert.deepEqual(
		cs.map((c) => [c.name, c.units.map((u) => u.unit.id)]),
		[
			['Limits', ['a', 'c']],
			['Derivatives', ['b']],
			['', ['d']]
		]
	);
});

test('a chapter stands where its units do, weighted by exam weight', () => {
	const units = [unit('a', 'M', 3), unit('b', 'M', 1), unit('c', 'N'), unit('d', 'N'), unit('e', 'S'), unit('f', 'S')];
	const r = ready([ur('a', 'strong', 0.9), ur('b', 'shaky', 0.5), ur('c', 'strong', 1), ur('d', 'strong', 0.8), ur('e', 'notStarted'), ur('f', 'notStarted')]);
	const [m, n, s] = chapters(units, r, []);
	assert.ok(Math.abs(m.score - (3 * 0.9 + 0.5) / 4) < 1e-9);
	assert.equal(m.band, 'shaky', 'one unit not strong yet');
	assert.equal(n.band, 'strong', 'every unit strong');
	assert.equal(s.band, 'notStarted', 'nothing started');
	assert.equal(s.score, 0);
});

test('objectives carry their quiz evidence, or no state when nothing has been asked', () => {
	const units = [unit('a', 'M', 1, ['limits', 'continuity', 'asymptotes'])];
	const scored: WeakObjective[] = [
		{ unitId: 'a', objective: 'continuity', score: 0.5, attempts: 2 },
		{ unitId: 'a', objective: 'asymptotes', score: 1, attempts: 3 },
		{ unitId: 'other', objective: 'limits', score: 0, attempts: 4 }
	];
	const [c] = chapters(units, ready([ur('a', 'shaky')]), scored);
	assert.deepEqual(
		c.units[0].objectives.map((o) => [o.text, o.band, o.attempts]),
		[
			['limits', null, 0],
			['continuity', 'shaky', 2],
			['asymptotes', 'strong', 3]
		]
	);
});

test('an objective is strong at 80% on three or more answers, like a unit', () => {
	assert.equal(objectiveBand(0.8, 3), 'strong');
	assert.equal(objectiveBand(0.79, 10), 'shaky');
	assert.equal(objectiveBand(1, 2), 'shaky', 'too few answers to call it strong');
	assert.equal(objectiveBand(0, 1), 'shaky');
	assert.equal(objectiveBand(null, 0), null);
});
