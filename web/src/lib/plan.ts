/**
 * The Exam prep page's plan arithmetic: the road's stops (every plan day, after a stop for what was missed or done
 * early) and how they wind, each day's steps by kind, and the exam line. Counts only, never hours or minutes: the plan
 * has no time budget and spreads what is left over the days left by itself (cram-core::plan).
 */
import type { Plan, PlanDay, PlanItemKind } from './api/bindings.ts';
import { daysUntil, shortDate } from './format.ts';

export type Count = { kind: PlanItemKind; n: number; done: number };

/** A day's steps by kind, in the order they first come, and how many of each are done; rest is no step. */
export function counts(d: PlanDay): Count[] {
	const out: Count[] = [];
	for (const it of d.items) {
		if (it.kind === 'rest') continue;
		let c = out.find((x) => x.kind === it.kind);
		if (!c) out.push((c = { kind: it.kind, n: 0, done: 0 }));
		c.n++;
		if (it.done) c.done++;
	}
	return out;
}

/**
 * A stop on the road: a plan day (`index` 0 is today), or what the plan just absorbed, standing before today: units
 * missed (already rolled into the days left) or done early (the rest moved up).
 */
export type Stop = { kind: 'day'; day: PlanDay; index: number } | { kind: 'pace'; pace: 'behind' | 'ahead'; units: number };

export function stops(p: Plan): Stop[] {
	const days: Stop[] = p.days.map((day, index) => ({ kind: 'day', day, index }));
	const pace = p.pace;
	if (!days.length || (pace.kind !== 'behind' && pace.kind !== 'ahead')) return days;
	return [{ kind: 'pace', pace: pace.kind, units: pace.units }, ...days];
}

/** Where each of `n` stops sits on a road of rows `per` stops wide, every other row running back the other way. */
export function snake(n: number, per: number): { row: number; col: number }[] {
	return Array.from({ length: n }, (_, i) => {
		const row = Math.floor(i / per);
		const c = i % per;
		return { row, col: row % 2 ? per - 1 - c : c };
	});
}

/** "Final exam on Feb 1, in 47 days", "No exam date"; in Calm mode no countdown: "Final exam on Feb 1". */
export function examLine(at: number | null, label: string, now = Date.now(), calm = false): string {
	if (at === null) return 'No exam date';
	const d = daysUntil(at, now);
	if (d < 0) return `${label} was ${shortDate(at)}`;
	if (d === 0) return `${label} on ${shortDate(at)}, today`;
	return calm ? `${label} on ${shortDate(at)}` : `${label} on ${shortDate(at)}, ${d === 1 ? 'tomorrow' : `in ${d} days`}`;
}
