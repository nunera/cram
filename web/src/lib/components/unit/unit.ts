// The unit page's words: where a unit lives, the line under its title and each card's state.
import type { Card, Unit } from '../../api/bindings.ts';
import { chapterTitle, minutes, until } from '../../format.ts';

/** A unit's own page. */
export function unitHref(courseId: string, unitId: string): string {
	return `/c/${encodeURIComponent(courseId)}/unit/${encodeURIComponent(unitId)}`;
}

const WEIGHT = ['', 'minor', 'important', 'central'];

/** "Differentiation · 50 min · central on the exam" (the module without its textbook sections); a quick cram has no modules or exam weight. */
export function aboutLine(u: Unit, quick: boolean): string {
	return [u.module ? chapterTitle(u.module) : quick ? '' : 'No module', minutes(u.estMinutes), quick || !WEIGHT[u.weight] ? '' : `${WEIGHT[u.weight]} on the exam`].filter(Boolean).join(' · ');
}

/**
 * Where a card stands: paused, keeps slipping (in Calm mode, comes back often), new, ready to review, or when it comes
 * back ("back in 2 days").
 */
export function cardState(c: Card, now = Date.now(), calm = false): string {
	if (c.suspended) return 'paused';
	if (c.leech) return calm ? 'comes back often' : 'keeps slipping';
	if (c.memory.phase === 'new') return 'new';
	if (c.memory.due <= now) return 'ready to review';
	return `back ${until(c.memory.due, now)}`;
}

/**
 * A card front for a one-line row: each fenced code block turns into inline code (its language dropped; a longer fence
 * when the code holds a backtick), and every line break into a space.
 */
export function oneLine(front: string): string {
	return front
		.replace(/```[^\n`]*\n([\s\S]*?)\n?```/g, (_, code: string) => {
			const flat = code.replace(/\s+/g, ' ').trim();
			if (!flat) return '';
			return flat.includes('`') ? `\`\` ${flat} \`\`` : `\`${flat}\``;
		})
		.replace(/\s+/g, ' ')
		.trim();
}
