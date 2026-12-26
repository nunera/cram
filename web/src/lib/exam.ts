/**
 * Readiness arithmetic: an objective's band, and the chapters that open down to units and objectives. Bands come from
 * cram-core's readiness (`Readiness.units`); an objective's comes from its graded quiz answers
 * (`Insights.weakObjectives`, every scored objective), by the same rule as a unit's.
 */
import type { Readiness, ReadinessBand, Unit, WeakObjective } from './api/bindings.ts';

/** cram-core readiness: strong from 80% on at least three pieces of evidence. */
const STRONG = 0.8;
const STRONG_EVIDENCE = 3;

/** An objective's band from its graded quiz answers: `null` (no state) when none has been asked yet. */
export function objectiveBand(score: number | null, attempts: number): ReadinessBand | null {
	if (score === null || attempts === 0) return null;
	return score >= STRONG && attempts >= STRONG_EVIDENCE ? 'strong' : 'shaky';
}

export type ObjectiveRow = { text: string; score: number | null; attempts: number; band: ReadinessBand | null };
export type UnitRow = { unit: Unit; band: ReadinessBand; objectives: ObjectiveRow[] };
/** `name` is the units' module, '' for units without one; `score` the exam-weighted mean proficiency. */
export type Chapter = { name: string; units: UnitRow[]; score: number; band: ReadinessBand };

/**
 * The units on the exam grouped by module, chapters and units in map order. A chapter is strong when every unit in it
 * is, not started when none is started, shaky otherwise; its score weighs units by exam weight, as readiness does.
 * Objectives are the unit's own, each with its quiz evidence when it has some.
 */
export function chapters(units: Unit[], r: Readiness, scored: WeakObjective[]): Chapter[] {
	const of = new Map(r.units.map((u) => [u.unitId, u]));
	const evidence = new Map(scored.map((o) => [`${o.unitId}\n${o.objective}`, o]));
	const byName = new Map<string, { units: UnitRow[]; weight: number; sum: number }>();
	for (const unit of units) {
		const u = of.get(unit.id);
		if (!u) continue;
		const name = unit.module.trim();
		let c = byName.get(name);
		if (!c) byName.set(name, (c = { units: [], weight: 0, sum: 0 }));
		const w = Math.max(1, unit.weight);
		c.weight += w;
		c.sum += w * u.score;
		c.units.push({
			unit,
			band: u.band,
			objectives: unit.objectives.map((text) => {
				const e = evidence.get(`${unit.id}\n${text}`);
				return { text, score: e?.score ?? null, attempts: e?.attempts ?? 0, band: objectiveBand(e?.score ?? null, e?.attempts ?? 0) };
			})
		});
	}
	return [...byName].map(([name, c]) => ({
		name,
		units: c.units,
		score: c.sum / c.weight,
		band: c.units.every((u) => u.band === 'strong') ? 'strong' : c.units.every((u) => u.band === 'notStarted') ? 'notStarted' : 'shaky'
	}));
}
