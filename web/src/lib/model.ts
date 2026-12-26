/**
 * Plain-language labels for the contract's enums, small graph helpers the screens need (ancestors for "review this
 * branch"), quiz defaults for the New quiz sheet, and cloze text helpers.
 */
import type {
	CardKind,
	ChatRole,
	Course,
	CourseGraph,
	Difficulty,
	PlanItemKind,
	Prereq,
	QuestionKind,
	QuizConfig,
	Quiz,
	QuizKind,
	Rating,
	SourceKind,
	Unit,
	UnitState,
	UnitStatus
} from './api/bindings.ts';

export const STATUS_WORD: Record<UnitStatus, string> = {
	locked: 'Locked',
	ready: 'Ready',
	known: 'Known',
	learning: 'Learning',
	mastered: 'Mastered',
	fading: 'Fading'
};

export const STATUS_ABOUT: Record<UnitStatus, string> = {
	locked: 'Waiting on a prerequisite.',
	ready: 'Everything it needs is in place. Not started.',
	known: 'You know it already. Pass Prove it and it counts as mastered.',
	learning: 'Started; the checkpoint is still ahead.',
	mastered: 'Checkpoint passed and the cards are holding.',
	fading: 'Was mastered; its cards need a review to hold until the exam.'
};

/** The kinds a file can be (a Link is added by its address, never picked for a file). */
export const SOURCE_KINDS: readonly { value: SourceKind; label: string }[] = [
	{ value: 'syllabus', label: 'Syllabus' },
	{ value: 'textbook', label: 'Textbook' },
	{ value: 'slides', label: 'Slides' },
	{ value: 'notes', label: 'Notes' },
	{ value: 'pastExam', label: 'Past exam' },
	{ value: 'other', label: 'Other' }
];
export const sourceKindLabel = (k: SourceKind) => (k === 'link' ? 'Link' : (SOURCE_KINDS.find((s) => s.value === k)?.label ?? k));

/** Guesses a file's kind from its name; the chip stays editable. */
export function guessKind(name: string): SourceKind {
	const n = name.toLowerCase();
	if (/syllab|outline|schedule/.test(n)) return 'syllabus';
	if (/exam|midterm|final|quiz|test/.test(n)) return 'pastExam';
	if (/slide|lecture|\.pptx?$|\.key$/.test(n)) return 'slides';
	if (/note|summary|cheat/.test(n)) return 'notes';
	if (/book|text|chapter|ch\d|edition/.test(n)) return 'textbook';
	return 'other';
}

export const CARD_KINDS: readonly { value: CardKind; label: string; about: string }[] = [
	{ value: 'basic', label: 'Basic', about: 'Question and answer.' },
	{ value: 'cloze', label: 'Cloze', about: 'A passage with {{blanks}}.' },
	{ value: 'explain', label: 'Explain', about: 'Explain why or how; an agent checks it.' },
	{ value: 'problem', label: 'Problem', about: 'Solve, then compare with the worked solution.' }
];

export const ROLE_LABEL: Record<ChatRole, string> = { builder: 'Builder', tutor: 'Tutor', guide: 'Guide' };
/** each role's own hue: the chat box's edge and caret, the rule beside a reply */
export const ROLE_HUE: Record<ChatRole, number> = { guide: 190, tutor: 310, builder: 58 };
export const ROLE_ABOUT: Record<ChatRole, string> = {
	builder: 'Reads your sources and edits the map and cards.',
	tutor: 'Teaches a unit, or whatever you ask it: explains, checks, writes cards.',
	guide: 'Talk about anything in the course.'
};

/**
 * Units as dropdown choices, under their modules when the course has more than one (in the map's order, each module's
 * units together). `off` says why one can't be picked ("Attached"), or nothing.
 */
export function unitChoices(
	units: readonly Pick<Unit, 'id' | 'title' | 'module'>[],
	off: (id: string) => string | false = () => false
): { value: string; label: string; group?: string; disabled?: string | false }[] {
	const modules = [...new Set(units.map((u) => u.module.trim() || 'No module'))];
	const grouped = modules.length > 1;
	return modules.flatMap((m) =>
		units
			.filter((u) => (u.module.trim() || 'No module') === m)
			.map((u) => ({ value: u.id, label: u.title, group: grouped ? m : undefined, disabled: off(u.id) }))
	);
}

/** The quiz kinds; `about` is said in a few words on the choice itself, in the New quiz sheet. */
export const QUIZ_KINDS: readonly { value: QuizKind; label: string; about: string }[] = [
	{ value: 'checkpoint', label: 'Checkpoint', about: 'Pass to unlock what’s next' },
	{ value: 'pretest', label: 'Pretest', about: 'Before learning, not scored' },
	{ value: 'placement', label: 'Placement', about: 'Know it? Test out' },
	{ value: 'practice', label: 'Practice', about: 'Any units, any time' },
	{ value: 'mock', label: 'Mock exam', about: 'Like the real exam' }
];
export const quizKindLabel = (k: QuizKind) => QUIZ_KINDS.find((q) => q.value === k)?.label ?? k;
/** The most questions a quiz of each kind may have; mirrors `quiz::max_count` on the server. */
export const maxQuizCount = (k: QuizKind) => (k === 'practice' || k === 'mock' ? 100 : k === 'placement' ? 60 : 40);
/** A kind's set number of questions, when it isn't Auto. */
export const setQuizCount = (k: QuizKind) => (k === 'mock' ? 20 : k === 'pretest' ? 5 : k === 'placement' ? 10 : 8);
/** An Auto quiz whose writer is still planning how many questions it needs (no plan yet). */
export const planning = (q: Quiz) => q.status === 'writing' && !!q.config.autoCount && !q.plan?.length;

export const QUESTION_KINDS: readonly { value: QuestionKind; label: string }[] = [
	{ value: 'mcq', label: 'Multiple choice' },
	{ value: 'multiSelect', label: 'Select all' },
	{ value: 'trueFalse', label: 'True / false' },
	{ value: 'short', label: 'Short answer' },
	{ value: 'numeric', label: 'Number' },
	{ value: 'cloze', label: 'Fill the blank' },
	{ value: 'explain', label: 'Explain' },
	{ value: 'problem', label: 'Problem' }
];

/** A quiz kind's question kinds under the course's question types: multiple choice only, or that kind's own mix. */
function defaultKinds(kind: QuizKind, course: Course): QuestionKind[] {
	if (course.settings.questionTypes !== 'mixed') return ['mcq'];
	switch (kind) {
		case 'pretest':
			return ['mcq', 'trueFalse', 'short'];
		case 'practice':
			return ['mcq', 'multiSelect', 'short', 'numeric', 'explain'];
		case 'mock':
			return ['mcq', 'multiSelect', 'trueFalse', 'short', 'numeric', 'cloze', 'explain', 'problem'];
		default:
			return ['mcq', 'short', 'explain', 'numeric'];
	}
}

export const DIFFICULTIES: readonly { value: Difficulty; label: string }[] = [
	{ value: 'easier', label: 'Easier' },
	{ value: 'mixed', label: 'Mixed' },
	{ value: 'harder', label: 'Harder' },
	{ value: 'adaptive', label: 'My weak spots' }
];

/** A plan step that studies its unit before the checkpoint: a tutor lesson, a once-over, the notes or a practice quiz. */
export const studiesUnit = (k: PlanItemKind) => k === 'learn' || k === 'onceOver' || k === 'notes' || k === 'practice';

export const RATING_LABEL: Record<Rating, string> = { again: 'Again', hard: 'Hard', good: 'Good', easy: 'Easy' };

/** Every unit that must come before `id`, nearest first. */
export function ancestors(prereqs: readonly Prereq[], id: string): string[] {
	const out: string[] = [];
	const seen = new Set([id]);
	let frontier = [id];
	while (frontier.length) {
		const next: string[] = [];
		for (const t of frontier)
			for (const p of prereqs)
				if (p.to === t && !seen.has(p.from)) {
					seen.add(p.from);
					out.push(p.from);
					next.push(p.from);
				}
		frontier = next;
	}
	return out;
}

/** Learning order: topological, ties by module order of first appearance, then weight, then age. */
export function topoOrder(units: readonly Unit[], prereqs: readonly Prereq[]): string[] {
	const modules: string[] = [];
	for (const u of units) if (!modules.includes(u.module)) modules.push(u.module);
	const indeg = new Map(units.map((u) => [u.id, 0]));
	for (const p of prereqs) if (indeg.has(p.to) && indeg.has(p.from)) indeg.set(p.to, (indeg.get(p.to) ?? 0) + 1);
	const byId = new Map(units.map((u) => [u.id, u]));
	const rank = (id: string) => {
		const u = byId.get(id)!;
		return [modules.indexOf(u.module), -u.weight, u.createdAt] as const;
	};
	const cmp = (a: string, b: string) => {
		const x = rank(a);
		const y = rank(b);
		return x[0] - y[0] || x[1] - y[1] || x[2] - y[2];
	};
	const ready = units.filter((u) => indeg.get(u.id) === 0).map((u) => u.id);
	const out: string[] = [];
	while (ready.length) {
		ready.sort(cmp);
		const id = ready.shift()!;
		out.push(id);
		for (const p of prereqs)
			if (p.from === id && indeg.has(p.to)) {
				const n = (indeg.get(p.to) ?? 0) - 1;
				indeg.set(p.to, n);
				if (n === 0) ready.push(p.to);
			}
	}
	// a cycle never reaches the client, but nothing is ever dropped from view
	for (const u of units) if (!out.includes(u.id)) out.push(u.id);
	return out;
}

export function stateOf(g: CourseGraph, unitId: string): UnitState | undefined {
	return g.states.find((s) => s.unitId === unitId);
}

export function unitTitle(g: CourseGraph | undefined, id: string): string {
	return g?.units.find((u) => u.id === id)?.title ?? 'a unit';
}

/** Default quiz settings for a kind, preselected in the New quiz sheet, where any of it can change. Practice and mock exams
 * are Auto: as many questions as the units need, up to the kind's most (`count` is then that ceiling). */
export function defaultQuizConfig(kind: QuizKind, unitIds: string[], course: Course): QuizConfig {
	const learning = kind === 'pretest' || kind === 'practice';
	const autoCount = kind === 'practice' || kind === 'mock';
	return {
		kind,
		unitIds: kind === 'mock' ? [] : unitIds,
		includePrereqs: kind === 'checkpoint' || kind === 'mock' || kind === 'practice',
		count: autoCount ? maxQuizCount(kind) : setQuizCount(kind),
		autoCount,
		kinds: defaultKinds(kind, course),
		difficulty: kind === 'practice' ? 'adaptive' : 'mixed',
		timeLimitMin: kind === 'mock' ? 50 : null,
		passMark: kind === 'placement' ? Math.max(0.85, course.settings.masteryThreshold) : course.settings.masteryThreshold,
		feedback: learning ? 'immediate' : 'end',
		askConfidence: course.settings.askConfidence,
		shuffle: true,
		instructions: '',
		effort: course.settings.effort ?? 'normal'
	};
}

/** Cloze: `{{answer}}` blanks. */
const CLOZE = /\{\{([^}]+)\}\}/g;
export const clozeAnswers = (text: string) => [...text.matchAll(CLOZE)].map((m) => m[1]);
export const clozeHide = (text: string) => text.replace(CLOZE, '\\_\\_\\_\\_\\_');
export const clozeShow = (text: string) => text.replace(CLOZE, '**$1**');

/** Loose text match for local answer checks: case, spacing, punctuation and `$` ignored. */
export function sameAnswer(a: string, b: string): boolean {
	const n = (s: string) =>
		s
			.toLowerCase()
			.replace(/[$\\{}]/g, '')
			.replace(/[^\p{L}\p{N}.+\-*/^=()]+/gu, ' ')
			.trim();
	return n(a) !== '' && n(a) === n(b);
}
