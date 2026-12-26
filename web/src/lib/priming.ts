/**
 * "Find what you know" (docs/priming.md) in the learner's words: the three levels, what a unit's prior means, and
 * the live plan line.
 */
import type { Familiarity, PrimingSession, PrimingStatus, Unit } from './api/bindings.ts';
import { dayStart, minutes, shortDate } from './format.ts';

export const LEVELS: readonly { value: Familiarity; label: string }[] = [
	{ value: 'known', label: 'Know it' },
	{ value: 'partial', label: 'Some of it' },
	{ value: 'new', label: 'New' }
];

/** What a level is called in counts and on the result. */
export const LEVEL_WORD: Record<Familiarity, string> = { known: 'Known', partial: 'Some of it', new: 'New' };

/** A session the learner is still in: being prepared, answering, or stuck on an error they can retry. */
export function isOpen(s: PrimingSession | null | undefined): s is PrimingSession {
	return !!s && (s.status === 'preparing' || s.status === 'ready' || s.status === 'failed');
}

/** How the map shows a unit while a session is on screen: what the session thinks of it so far. */
export type MapCell = { level: Familiarity | null; inferred: boolean; asking: boolean };

/**
 * What the map colours its units by while an open session is on screen beside it (`onScreen`), else null: a session
 * left open and out of sight never covers where the units stand.
 */
export function mapCells(s: PrimingSession | null | undefined, onScreen: boolean): Map<string, MapCell> | null {
	if (!onScreen || !isOpen(s)) return null;
	const asking = s.feedback?.question.unitId ?? s.current?.unitId ?? null;
	return new Map(s.beliefs.map((b) => [b.unitId, { level: b.level, inferred: b.source === 'inferred', asking: b.unitId === asking }]));
}

/** Every question is answered and every unit has its level: only putting the result on the map is left. */
export function isAnswered(s: PrimingSession): boolean {
	return s.mode === 'questions' && s.status === 'ready' && s.answered > 0 && !s.current && !s.feedback && s.beliefs.every((b) => b.level !== null);
}

/** The key that starts (or resumes) finding what you know, anywhere in a course. */
export const PRIME_KEY = 'F';

/**
 * Whether a course offers Find what you know at all (map, palette, the F key): not with its pretest turned off, and
 * never on a quick cram, which is one thing gone over with the tutor with nothing to place.
 */
export const primable = (course: { quick?: boolean; settings: { pretest?: boolean } }) => !course.quick && course.settings.pretest !== false;

/**
 * The course-wide entry (the palette): resume an open session, find what you know on a course never
 * primed (or skipped), check again once it's done.
 */
export function primeEntry(status: PrimingStatus, session: PrimingSession | null | undefined): { label: string; hint: string } {
	if (isOpen(session)) return { label: 'Find what you know', hint: 'pick up where you left off' };
	if (status === 'done') return { label: 'Check what I still know', hint: 'the whole course again' };
	return { label: 'Find what you know', hint: 'so the plan skips what you know' };
}

/** Units a first session has to place: everything not mastered or tested out (those start settled as known). */
export function unproven(units: readonly Unit[]): Unit[] {
	return units.filter((u) => u.masteredAt === null && !u.testedOut);
}

/** Learning has begun: a unit started, mastered or tested out. */
export function hasProgress(units: readonly Unit[]): boolean {
	return units.some((u) => u.startedAt !== null || u.masteredAt !== null || u.testedOut);
}

/**
 * About how long finding what you know takes over `units` units: most of the question cap (docs/priming.md) at about
 * half a minute each, at most the plan's 10 minutes; sorting by hand is quicker.
 */
export function primeMinutes(units: number, selfSort: boolean): number {
	if (selfSort) return Math.min(5, Math.max(2, Math.ceil(units / 5)));
	const cap = Math.min(2 * units, Math.max(8, Math.ceil(1.6 * Math.sqrt(units)) * 3));
	return Math.min(10, Math.max(3, Math.ceil(cap * 0.35)));
}

/** What is known of a unit now. Mastered and tested-out units are known; never primed reads as new. */
export function levelNow(u: Unit): Familiarity {
	return u.testedOut || u.masteredAt !== null ? 'known' : (u.prior?.level ?? 'new');
}

/** "Plan: 14 h → 8 h 40 min so far", or the settled version once the session is over. */
export function planLine(before: number, now: number, settled = false): string {
	if (before === now) return `Plan: ${minutes(before)}${settled ? ', unchanged' : ', nothing taken off yet'}`;
	return `Plan: ${minutes(before)} → ${minutes(now)}${settled ? '' : ' so far'}`;
}

/** "Ready by Dec 15 instead of Dec 18", when the exam gives the plan an end. */
export function readyLine(before: string | null, after: string | null): string | null {
	if (!after) return null;
	const day = (d: string) => (/^\d{4}-\d{2}-\d{2}$/.test(d) ? shortDate(dayStart(d)) : d);
	if (!before || before === after) return `Ready by ${day(after)}.`;
	return `Ready by ${day(after)} instead of ${day(before)}.`;
}

