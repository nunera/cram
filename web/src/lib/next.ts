/**
 * What's next: the units the learner can take up now, in the order the planner would take them, each with why it's
 * worth it; then the locked ones a single prerequisite away, with what's missing. Open, known or locked is the
 * server's word for it (`UnitState.status`), so every gating mode is respected: Strict locks until mastered, Open with
 * a note never locks, and a unit you know counts as met and is not left to learn.
 */
import type { CourseGraph, Plan, Unit } from './api/bindings.ts';
import { studiesUnit, topoOrder } from './model.ts';

export type NextUnit = {
	unit: Unit;
	/** Short reasons: "Started", "Struggling", "Unlocks 3", "Key for the exam". */
	why: string[];
	/** The planner's pick: first in its order. */
	top: boolean;
};
export type SoonUnit = { unit: Unit; missing: Unit };
/** `review`: some cards are at their forgetting point (never how many). `left`: units not learned yet. */
export type Roadmap = { now: NextUnit[]; soon: SoonUnit[]; review: boolean; left: number };

/** Mastered, tested out, or (by its state) known, mastered or fading: nothing left to learn, and it blocks nothing. */
function learned(g: CourseGraph, u: Unit): boolean {
	const s = g.states.find((x) => x.unitId === u.id)?.status;
	return u.masteredAt !== null || u.testedOut || s === 'known' || s === 'mastered' || s === 'fading';
}

/** The planner's learning order: today's and later Learn items, then the map's order. */
function planOrder(g: CourseGraph, plan: Plan | null | undefined): string[] {
	const out: string[] = [];
	const add = (id: string | null | undefined) => {
		if (id && !out.includes(id)) out.push(id);
	};
	for (const d of plan?.days ?? []) for (const i of d.items) if (!i.done && studiesUnit(i.kind)) add(i.unitId);
	for (const id of topoOrder(g.units, g.prereqs)) add(id);
	return out;
}

export function roadmap(g: CourseGraph, plan: Plan | null | undefined): Roadmap {
	const byId = new Map(g.units.map((u) => [u.id, u]));
	const state = new Map(g.states.map((s) => [s.unitId, s]));
	const open = g.units.filter((u) => !learned(g, u));
	const order = planOrder(g, plan);
	const rank = (id: string) => {
		const i = order.indexOf(id);
		return i < 0 ? order.length : i;
	};
	const sorted = [...open].sort((a, b) => rank(a.id) - rank(b.id));
	const now: NextUnit[] = [];
	const soon: SoonUnit[] = [];
	for (const u of sorted) {
		const s = state.get(u.id);
		if (s?.status === 'locked') {
			const missing = s.blockedBy.map((id) => byId.get(id)).filter((p): p is Unit => !!p);
			if (missing.length === 1) soon.push({ unit: u, missing: missing[0] });
			continue;
		}
		const unlocks = g.prereqs.filter((p) => p.from === u.id && byId.has(p.to) && !learned(g, byId.get(p.to)!)).length;
		const why: string[] = [];
		if (s?.status === 'learning') why.push('Started');
		if (u.struggling) why.push('Struggling');
		if (unlocks) why.push(`Unlocks ${unlocks}`);
		if (u.weight >= 3) why.push('Key for the exam');
		now.push({ unit: u, why, top: now.length === 0 });
	}
	return { now, soon, review: g.states.some((s) => s.cardsDue > 0), left: open.length };
}
