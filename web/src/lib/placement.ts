/** What a finished quiz changes on the map: the units a placement tested out or sent back to learn, and those a quiz opened. */
import type { CourseGraph, Quiz } from './api/bindings.ts';
import { tally } from './quizflags.ts';

/** `out`: tested out. `learn`: still to learn. A unit with no question that counts (all flagged, or none) is in neither. */
export type Placed = { out: string[]; learn: string[] };

/**
 * What a placement says of each unit it asked about, as the server decides it (`grade_placement` in
 * crates/cram-server/src/priming.rs): at or above the pass mark on its own questions it is tested out, below it is to
 * learn.
 */
export function placed(quiz: Quiz): Placed {
	const { counted } = tally(quiz);
	const scores = new Map(quiz.answers.map((a) => [a.questionId, a.score ?? 0]));
	const result: Placed = { out: [], learn: [] };
	for (const id of quiz.config.unitIds) {
		const own = counted.filter((q) => q.unitId === id);
		if (!own.length) continue;
		const score = own.reduce((sum, q) => sum + (scores.get(q.id) ?? 0), 0) / own.length;
		(score >= quiz.config.passMark ? result.out : result.learn).push(id);
	}
	return result;
}

/** The units a quiz opened: outside the ones it `asked` about, built on one that `passed`, and ready to start. */
export function opened(g: CourseGraph, passed: string[], asked: string[]): string[] {
	const next = new Set(g.prereqs.filter((p) => passed.includes(p.from) && !asked.includes(p.to)).map((p) => p.to));
	return [...next].filter((id) => g.states.some((s) => s.unitId === id && s.status === 'ready' && !s.blockedBy.length));
}
