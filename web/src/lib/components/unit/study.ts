// Studying a unit's notes (docs/notes.md § "Studying the notes"): highlights found again by their words, the print
// sheet with answers as numbered blanks, the four-step path's state, and where shaky parts and the path are reached.
import type { LearningProfile, NewHighlight, NotesHighlight, NotesMark, QuizStatus, UnitLevel } from '../../api/bindings.ts';
import { partAnchor, type Notes, type Step } from './notes.ts';

// ── highlights ──

/** How much text either side of a highlight is kept to tell its words apart from the same words elsewhere. */
export const CONTEXT = 32;

/** What to keep of `text` from `start` to `end` to highlight it or cross it out: the words and a little text either side. */
export function anchorOf(text: string, start: number, end: number): NewHighlight {
	return { quote: text.slice(start, end), before: text.slice(Math.max(0, start - CONTEXT), start), after: text.slice(end, end + CONTEXT) };
}

/** Text with each run of white space as one space, and where each of its characters was in the original. */
function fold(text: string): { s: string; at: number[] } {
	let s = '';
	const at: number[] = [];
	let space = false;
	for (let i = 0; i < text.length; i++) {
		if (/\s/.test(text[i])) {
			if (space) continue;
			space = true;
			s += ' ';
		} else {
			space = false;
			s += text[i];
		}
		at.push(i);
	}
	return { s, at };
}

const flat = (s: string) => fold(s).s;

function sharedEnd(a: string, b: string): number {
	let n = 0;
	while (n < a.length && n < b.length && a[a.length - 1 - n] === b[b.length - 1 - n]) n++;
	return n;
}

function sharedStart(a: string, b: string): number {
	let n = 0;
	while (n < a.length && n < b.length && a[n] === b[n]) n++;
	return n;
}

/**
 * Where a highlight's words are in `text` now (white space aside): of several copies, the one whose surroundings
 * match the text kept either side best (the first on a tie). `null` when the words are gone.
 */
export function findHighlight(text: string, h: NewHighlight): { start: number; end: number } | null {
	const quote = flat(h.quote).trim();
	if (!quote) return null;
	const { s, at } = fold(text);
	const before = flat(h.before);
	const after = flat(h.after);
	let best = -1;
	let score = -1;
	for (let i = s.indexOf(quote); i >= 0; i = s.indexOf(quote, i + 1)) {
		const k = sharedEnd(before, s.slice(Math.max(0, i - before.length - 1), i)) + sharedStart(after, s.slice(i + quote.length, i + quote.length + after.length + 1));
		if (k > score) [best, score] = [i, k];
	}
	return best < 0 ? null : { start: at[best], end: at[best + quote.length - 1] + 1 };
}

/** Where a highlight, or words crossed out, are on the page. */
export type Placed = { id: string; crossedOut: boolean; start: number; end: number };

/**
 * The highlights and crossed-out words found in `text`, and the highlights whose words are gone (in the order given).
 * Crossed-out words that are gone are left out: a line through nothing says nothing.
 */
export function placeHighlights(text: string, hs: NotesHighlight[]): { placed: Placed[]; orphans: NotesHighlight[] } {
	const placed: Placed[] = [];
	const orphans: NotesHighlight[] = [];
	for (const h of hs) {
		const r = findHighlight(text, h);
		if (r) placed.push({ id: h.id, crossedOut: h.crossedOut, ...r });
		else if (!h.crossedOut) orphans.push(h);
	}
	return { placed, orphans };
}

// ── print with blanks ──

export type PrintBlock =
	| { kind: 'text'; text: string }
	| { kind: 'figure'; src: string }
	/** The first step shown; every later one a blank, its why kept as the hint. */
	| { kind: 'example'; problem: string; first: Step | null; blanks: { n: number; why: string }[] }
	/** The output is the blank. */
	| { kind: 'predict'; lang: string; code: string; n: number }
	/** The steps mixed up and lettered; the order is the blank. */
	| { kind: 'order'; title: string; mixed: { letter: string; text: string }[]; n: number }
	/** One blank per key point. */
	| { kind: 'explain'; prompt: string; blanks: number[] };
export type PrintPart = { title: string; blocks: PrintBlock[] };
/** What a blank hides; `code`: printed as code (a program's output). */
export type Answer = { n: number; text: string; part: string; code: boolean };

function hash(s: string): number {
	let h = 2166136261;
	for (let i = 0; i < s.length; i++) h = Math.imul(h ^ s.charCodeAt(i), 16777619);
	return h >>> 0;
}

/** The indices of `steps` in a fixed mixed-up order that is never the right one (two steps or more). */
function mixUp(steps: string[]): number[] {
	const idx = steps.map((_, i) => i).sort((a, b) => hash(steps[a]) - hash(steps[b]) || a - b);
	return idx.every((v, i) => v === i) ? [...idx.slice(1), idx[0]] : idx;
}

const letter = (i: number) => String.fromCharCode(65 + (i % 26)) + (i >= 26 ? String(Math.floor(i / 26)) : '');

/**
 * The Detailed notes for paper: prose and figures as they are; worked-example steps after the first, outputs to
 * predict, the order of steps in order and key points to explain back hidden as blanks numbered in reading order,
 * each answer listed once.
 */
export function printSheet(notes: Notes): { lead: string; parts: PrintPart[]; answers: Answer[] } {
	const answers: Answer[] = [];
	const blank = (part: string, text: string, code = false) => {
		const n = answers.length + 1;
		answers.push({ n, text, part, code });
		return n;
	};
	const parts = notes.parts.map((p): PrintPart => ({
		title: p.title,
		blocks: p.blocks.map((b): PrintBlock => {
			switch (b.kind) {
				case 'text':
				case 'figure':
					return b;
				case 'example':
					return { kind: 'example', problem: b.problem, first: b.steps[0] ?? null, blanks: b.steps.slice(1).map((s) => ({ n: blank(p.title, s.work), why: s.why })) };
				case 'predict':
					return { kind: 'predict', lang: b.lang, code: b.code, n: blank(p.title, b.output, true) };
				case 'order': {
					const order = mixUp(b.steps);
					const mixed = order.map((k, i) => ({ letter: letter(i), text: b.steps[k] }));
					const right = b.steps.map((_, k) => letter(order.indexOf(k))).join(', ');
					return { kind: 'order', title: b.title, mixed, n: blank(p.title, right) };
				}
				case 'explain':
					return { kind: 'explain', prompt: b.prompt, blanks: b.points.map((pt) => blank(p.title, pt)) };
			}
		})
	}));
	return { lead: notes.lead, parts, answers };
}

// ── the four-step path ──

export type PathStep = 'notes' | 'quiz' | 'fix' | 'level';
export type StepState = 'done' | 'current' | 'todo';
export const PATH_STEPS: readonly PathStep[] = ['notes', 'quiz', 'fix', 'level'];
/** What the path's state is read from: the latest quiz on just the unit (not a Fix), and the unit's level. */
export type PathInput = { quiz: { status: QuizStatus } | null; level: Pick<UnitLevel, 'level' | 'toFix'> | null };

/**
 * Where a unit stands on Notes → Quiz → Fix → Level: at the notes until a quiz on it is started; at the quiz until it
 * is done; then at Fix while misses wait for a twin answered right; then at the level, which is never done.
 */
export function pathState({ quiz, level }: PathInput): { at: PathStep; states: Record<PathStep, StepState> } {
	const at: PathStep = !quiz ? 'notes' : quiz.status !== 'done' ? 'quiz' : (level?.toFix ?? 0) > 0 ? 'fix' : 'level';
	const k = PATH_STEPS.indexOf(at);
	const states = Object.fromEntries(PATH_STEPS.map((s, i) => [s, i < k ? 'done' : i === k ? 'current' : 'todo'])) as Record<PathStep, StepState>;
	return { at, states };
}

// ── where things are reached ──

/** The recipe starts each unit with its notes (Deep notes, Solo, or the Notes first tweak). */
export function startsWithNotes(profile: Pick<LearningProfile, 'recipe' | 'tweaks'> | null): boolean {
	return !!profile && (profile.recipe === 'deep' || profile.recipe === 'solo' || profile.tweaks.notes);
}

/** The anchor of the first part, in reading order, marked Shaky; `null` when none is. */
export function firstShaky(notes: Notes, marks: NotesMark[]): string | null {
	const shaky = new Set(marks.filter((m) => m.mark === 'shaky').map((m) => m.part));
	const i = notes.parts.findIndex((p) => shaky.has(p.title));
	return i < 0 ? null : partAnchor(i, notes.parts[i].title);
}
