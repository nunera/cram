import type { Quiz } from '../../api/bindings.ts';

/**
 * What deleting a quiz asks (by `name`, where the quiz itself isn't in view), and what it changes. The answers go
 * with the quiz, so they stop counting toward readiness; levels and mastered units are kept apart from quizzes on the
 * server and stay.
 */
export function deleteWords(q: Quiz, name?: string): { ask: string; note: string } {
	const it = name ? `“${name}”` : 'this quiz';
	const n = q.answers.length;
	if (!n) return { ask: `Delete ${it}?`, note: q.status === 'writing' ? 'The writer stops too.' : '' };
	return {
		ask: `Delete ${it} and your ${n === 1 ? 'answer' : `${n} answers`}?`,
		note: `${n === 1 ? 'It stops' : 'They stop'} counting toward how ready you are. Levels and mastered units stay.`
	};
}
