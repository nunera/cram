/**
 * Development-only demo data behind the same `Api` interface as the server: a MATH 251 (Calculus III) course with
 * a unit map, prerequisites, cards with memory, chats (one asking an inline question, one branch), quizzes, a plan
 * and insights, published as a share link that has changed since; and ECEN 214, imported from a classmate's link,
 * with her next revision waiting (priming skipped at import). MATH 251 was primed a week ago (priors on its later
 * units, a Prove it quiz waiting); MATH 253 is the same map made before priming existed, so it offers "Find what you
 * know" and runs a whole session (questions written on Start, adaptive next question, result). Import previews answer
 * the demo share links (k3x9m2q7td, r8vb4n6c1p, h7q2w9xk3m, and Marcus's m4c1v8z2pq, m9rb3t6wkd, m2pc7n5fhs)
 * and any `.cram` file. Writes mutate it in memory and emit the same events the server would, with agent replies streamed
 * word by word, so every screen can be exercised and screenshotted without `cram` running. Loaded only when
 * `?fixture=1` or `VITE_FIXTURE=1` is set in a dev build; the UI labels it "Demo data".
 * Accounts: signed in as Zachary Stubbs with three friends, a friend request, a course Priya sent and profiles with
 * listed courses; `?account=out` starts signed out (the sign-in page), `?account=new` as a first sign-in (no school),
 * `?account=local` with only a profile on this computer and Google sign-in not set up (`&google=off` alone: the latter),
 * `?account=skipped` signed out after "Use without an account". `&device=wait|expired|failed` holds a device sign-in
 * in that state (it otherwise finishes on its own after six seconds).
 */
import { http, type Api, type StreamState } from './client.ts';
import type {
	Account,
	UnitLevel,
	AgentInfo,
	Answer,
	Card,
	CardDraft,
	CardKind,
	Chat,
	ChatMessage,
	CheckResult,
	ConfidentMiss,
	Course,
	CourseGraph,
	CourseSettings,
	CramSheet,
	LearningCatalog,
	LearningProfile,
	RecipeId,
	FriendRequest,
	Friends,
	AuthStart,
	OpenInvite,
	OutgoingRequest,
	SignInStatus,
	Event,
	Folder,
	Familiarity,
	ImportPreview,
	Insights,
	InboxItem,
	LessonStep,
	LocalProfile,
	Memory,
	Me,
	MergeReport,
	Plan,
	PlanDay,
	PlanItem,
	Person,
	PlanItemKind,
	Prereq,
	PrimingAnswer,
	PrimingNext,
	StrugglingWith,
	PrimingMode,
	PrimingResult,
	PrimingSession,
	PrimingStatus,
	PrimingTier,
	ProfileCourse,
	Prior,
	PriorSource,
	ProgressKind,
	ProgressLine,
	Question,
	Quiz,
	QuizConfig,
	Rating,
	Readiness,
	ReviewItem,
	ReviewLog,
	SentCourse,
	ShareOptions,
	Source,
	StuckRung,
	Visibility,
	Unit,
	UnitState,
	SchedulerInfo,
	UnitStatus,
	Videos,
	Widget,
	Heard,
	UnitNotes,
	CourseVoice
} from './bindings.ts';
import { DAY, HOUR, MIN, dayKey, startOfToday } from '../format.ts';
import { ancestors, clozeAnswers, defaultQuizConfig, sameAnswer, topoOrder } from '../model.ts';
import { placed } from '../placement.ts';
import { tally } from '../quizflags.ts';
import { createTogether } from './fixture-together.ts';
import { noVoice } from '../components/voice/voice.ts';

const now = () => Date.now();
let seq = 0;
const id = (p: string) => `${p}_${(++seq).toString(36).padStart(4, '0')}${Math.random().toString(36).slice(2, 6)}`;
const clone = <T>(v: T): T => structuredClone(v);
/** a ```figure block, as an agent writes one */
const fig = (spec: object) => '```figure\n' + JSON.stringify(spec) + '\n```';
const wait = (ms: number) => {
	const { promise, resolve } = Promise.withResolvers<void>();
	setTimeout(resolve, ms);
	return promise;
};

/** How you learn as the server serves it (`GET /api/learning/catalog`; crates/cram-core/src/learning.rs). */
const LEARNING_CATALOG: LearningCatalog = {
	recipes: [
		{ id: 'deep', name: 'Deep notes', tag: 'read deep, prove it', steps: ['In-depth notes', 'Quiz', 'Fix mistakes', 'Level up'], note: 'No flashcards: misses come back as quiz questions.', tweaks: { notes: true, cards: false, chat: true }, style: 'teach' },
		{ id: 'quiz', name: 'Quiz first', tag: 'test, then teach', steps: ['Quiz', 'Learn the misses', 'Re-quiz'], note: 'Only teaches what you got wrong.', tweaks: { notes: false, cards: true, chat: true }, style: 'drill' },
		{ id: 'show', name: 'Show me, then let me', tag: 'watch, then do', steps: ['Solved example', 'Half-solved', 'Your turn', 'Checkpoint'], note: 'The default.', tweaks: { notes: false, cards: true, chat: true }, style: 'teach' },
		{ id: 'socratic', name: 'Socratic sparring', tag: 'questions only', steps: ['Check-in', 'One question at a time', 'Surprise review', 'Mixed test'], note: 'Never told, always asked.', tweaks: { notes: false, cards: true, chat: true }, style: 'socratic' },
		{ id: 'cards', name: 'Flashcard heavy', tag: 'little and often', steps: ['Short lesson', 'Cards', 'Daily review', 'Weekly quiz'], note: 'Cards from everything.', tweaks: { notes: false, cards: true, chat: true }, style: 'drill' },
		{ id: 'cram', name: 'Last-minute cram', tag: 'exam is close', steps: ['High-yield once-over', 'Mock exam', 'Sure-but-wrong first'], note: 'For the last few days.', tweaks: { notes: false, cards: true, chat: true }, style: 'drill' },
		{ id: 'solo', name: 'Solo, no chat', tag: 'just the material', steps: ['Notes', 'Quiz', 'Review'], note: 'The tutor only when you ask.', tweaks: { notes: true, cards: true, chat: false }, style: 'answer' },
		{ id: 'ladder', name: 'Problem ladder', tag: 'step by step up', steps: ['Easy problem', 'Harder', 'Harder', 'Exam-level'], note: 'Hints on tap.', tweaks: { notes: false, cards: true, chat: true }, style: 'teach' }
	],
	styles: [
		{ id: 'teach', name: 'Teach', does: 'explains, then checks' },
		{ id: 'socratic', name: 'Socratic', does: 'only questions' },
		{ id: 'drill', name: 'Drill', does: 'quick fire' },
		{ id: 'answer', name: 'Just answer', does: 'no lesson' }
	],
	comfort: [
		{ id: 'readAloud', name: 'Read it to me', does: 'lessons read aloud' },
		{ id: 'biggerText', name: 'Bigger text', does: 'everything a size up' },
		{ id: 'shortBursts', name: 'Short bursts', does: '10-minute pieces' },
		{ id: 'calm', name: 'Calm mode', does: 'no streaks or clocks' },
		{ id: 'simplerEnglish', name: 'Simpler English', does: 'short sentences' },
		{ id: 'typedAnswers', name: 'Typed answers', does: 'type, don’t pick' },
		{ id: 'noTimers', name: 'No timers', does: 'no countdowns' },
		{ id: 'focus', name: 'Focus mode', does: 'one thing at a time' }
	],
	habits: [
		{ id: 'askFirst', name: 'Ask before teaching', does: 'Quick answer or a lesson: you say' },
		{ id: 'checkFirst', name: 'Check what you know first', does: 'Questions before any teaching' },
		{ id: 'oneQuestion', name: 'One question at a time', does: 'One question, then it stops' },
		{ id: 'fiveKinds', name: 'Five kinds of questions', does: 'Predict, why, flaw, apply, connect' },
		{ id: 'newAngle', name: 'Re-test from a new angle', does: 'Asked again another way after a fix' },
		{ id: 'surpriseReview', name: 'Surprise review', does: 'An older unit drops in now and then' },
		{ id: 'teachBack', name: 'Level 5: teach it back', does: 'Edge case, then explain it back' },
		{ id: 'mixedTest', name: 'Final mixed test', does: 'Checkpoints: one per part + a joiner' },
		{ id: 'mistakeMemory', name: 'Mistake memory', does: 'Starts from what you got wrong' },
		{ id: 'noFlattery', name: 'No flattery', does: '“Not quite” and the gap, no praise' }
	],
	maxRules: 8,
	maxRuleChars: 120
};

/** The first sentence of `s` (or all of it). */
const firstSentence = (s: string) => /^[\s\S]*?[.!?](?=\s|$)/.exec(s.trim())?.[0] ?? s.trim();

/** The demo's stand-in for the card writer (an omp worker on the server): one canned change per chip. */
function demoRewrite(c: Card, ask: string): CardDraft {
	const d: CardDraft = { kind: c.kind, front: c.front, back: c.back, explanation: c.explanation, hint: c.hint };
	const a = ask.toLowerCase();
	if (a.includes('easier')) d.hint = `Start from what the answer begins with: ${firstSentence(c.back || c.front)}`;
	else if (a.includes('worked example')) d.back = `${c.back}\n\n**Worked example.** Take the simplest case from the notes and apply it step by step: the answer above falls out at the last step.`;
	else if (a.includes('shorter')) {
		d.front = firstSentence(c.front);
		d.explanation = firstSentence(c.explanation);
	} else if (a.includes('another way')) d.front = `Spot the error: someone says the opposite of this. Why are they wrong?\n\n${c.front}`;
	else d.explanation = `${c.explanation}${c.explanation ? '\n\n' : ''}(${ask.trim()})`;
	if (d.front === c.front && d.back === c.back && d.explanation === c.explanation && d.hint === c.hint) d.hint = `${c.hint} Picture it before you answer.`.trim();
	return d;
}

const MONTHS = ['jan', 'feb', 'mar', 'apr', 'may', 'jun', 'jul', 'aug', 'sep', 'oct', 'nov', 'dec'];

/**
 * The demo's stand-in for the hearer (an omp worker on the server), covering the common phrasings only: a course
 * code, "December 20", "at 9 am", a list after "covers", one after "worried about", "N minutes a day", a textbook.
 */
function demoHear(text: string): Heard {
	const t = text.replace(/[’]/g, "'");
	const code = /\b([a-z]{2,5})\s?(\d{3,4})\b/i.exec(t);
	const after = code ? /^[,\s]+([a-z][a-z' ]{2,40}?)(?=[,.]|\s+(?:the|and|exam|my|i|it)\b|$)/i.exec(t.slice(code.index + code[0].length)) : null;
	const date = /\b(jan|feb|mar|apr|may|jun|jul|aug|sep|oct|nov|dec)[a-z]*\.?\s+(\d{1,2})(?:st|nd|rd|th)?\b/i.exec(t);
	let examDay: string | null = null;
	if (date) {
		const today = new Date();
		today.setHours(0, 0, 0, 0);
		const d = new Date(today.getFullYear(), MONTHS.indexOf(date[1].toLowerCase()), Number(date[2]));
		if (d < today) d.setFullYear(d.getFullYear() + 1);
		examDay = dayKey(d.getTime());
	}
	const time = /\bat\s+(\d{1,2})(?::(\d{2}))?\s*(am|pm|a\.m\.|p\.m\.)?/i.exec(t);
	let examTime: string | null = null;
	if (time) {
		let h = Number(time[1]);
		const pm = time[3]?.toLowerCase().startsWith('p') ?? (h >= 1 && h <= 7);
		if (pm && h < 12) h += 12;
		if (time[3]?.toLowerCase().startsWith('a') && h === 12) h = 0;
		examTime = `${String(h).padStart(2, '0')}:${time[2] ?? '00'}`;
	}
	const list = (re: RegExp) => {
		const m = re.exec(t);
		if (!m) return [];
		const tail = m[1].split(/[.;!?]|\b(?:i|i'm|my|the exam|exam|but|so)\b/i)[0];
		return tail
			.split(/,|\band\b|\bplus\b/i)
			.map((s) => s.trim().replace(/^(?:the|a|an)\s+/i, ''))
			.filter((s) => s && s.split(/\s+/).length <= 6);
	};
	const label = /\b(midterm|final|exam|test)\s*(\d)?\b/i.exec(t);
	const book = /\b(?:we use|using|the textbook is|from)\s+([a-z][\w' ]{2,30}?(?:,?\s+chapters?\s+\d+(?:\s*(?:to|-|through)\s*\d+)?)?)(?=[,.;]|\s+(?:and|i|my)\b|$)/i.exec(t);
	return {
		course: code ? `${code[1].toUpperCase()} ${code[2]}` : '',
		subject: after ? after[1].trim().replace(/\b\w/g, (c) => c.toUpperCase()) : '',
		examLabel: label ? (label[1].toLowerCase() === 'final' ? 'Final exam' : `${label[1][0].toUpperCase()}${label[1].slice(1).toLowerCase()}${label[2] ? ` ${label[2]}` : ''}`) : '',
		examDay,
		examTime,
		topics: list(/\b(?:covers|covering|topics are|topics include)\s+(.+)/i),
		worries: list(/\b(?:worried about|scared of|struggle with|struggling with|don't understand)\s+(.+)/i),
		materialHints: book ? [book[1].trim().replace(/^\w/, (c) => c.toUpperCase())] : []
	};
}

const SETTINGS: CourseSettings = {
	targetRetention: 0.9,
	masteryThreshold: 0.8,
	gating: 'strict',
	newCardsPerDay: 20,
	sessionMinutes: 25,
	mockExamDaysBefore: 3,
	askConfidence: true,
	typedAnswers: false,
	model: '',
	effort: 'normal',
	questionTypes: 'multipleChoice',
	look: null
};

type UnitSeed = {
	key: string;
	title: string;
	module: string;
	summary: string;
	objectives: string[];
	est: number;
	weight: number;
	locator: string;
	/** days ago mastered; null = not mastered */
	mastered: number | null;
	started: number | null;
	cards: [CardKind, string, string, string][];
};

/** A notes source the demo can open as text, with the passages some cards came from. */
const DEMO_NOTES_ID = 'src4';
const DEMO_NOTES = `# Partial derivatives

If f is a function of two variables, its partial derivatives are the functions f_x and f_y. To find f_x, regard y as a constant and differentiate f(x, y) with respect to x.

Geometrically, f_x(a, b) is the slope of the curve cut from the surface by the plane y = b, at x = a.

Clairaut's theorem: if f_xy and f_yx are both continuous near (a, b), then f_xy(a, b) = f_yx(a, b).

The tangent plane to z = f(x, y) at (a, b) is z = f(a, b) + f_x(a, b)(x − a) + f_y(a, b)(y − b).

## Limits

If two paths into a point give different limits, the limit does not exist there.
`;
/** Seeded cards (`unitKey_index`) and where in the notes they came from. */
const DEMO_QUOTES: Record<string, Card['provenance']> = {
	partials_0: { sourceId: DEMO_NOTES_ID, page: null, quote: 'The tangent plane to z = f(x, y) at (a, b)' },
	partials_1: { sourceId: DEMO_NOTES_ID, page: null, quote: 'if f_xy and f_yx are both continuous near (a, b), then f_xy(a, b) = f_yx(a, b)' },
	partials_2: { sourceId: DEMO_NOTES_ID, page: null, quote: 'the slope of the curve cut from the surface by the plane y = b' },
	multi_0: { sourceId: DEMO_NOTES_ID, page: null, quote: 'If two paths into a point give different limits' }
};

const UNITS: UnitSeed[] = [
	{
		key: 'vec',
		title: 'Vectors and the dot product',
		module: 'Vectors and space',
		summary: 'Vectors in $\\mathbb{R}^3$, length, and the dot product $\\mathbf a\\cdot\\mathbf b = |\\mathbf a||\\mathbf b|\\cos\\theta$ for angles and projections.',
		objectives: ['Compute lengths, unit vectors and dot products', 'Find the angle between two vectors', 'Project one vector onto another'],
		est: 40,
		weight: 2,
		locator: 'Stewart §12.2–12.3',
		mastered: 16,
		started: 20,
		cards: [
			['basic', 'What is $\\mathbf a\\cdot\\mathbf b$ in terms of lengths and angle?', '$|\\mathbf a||\\mathbf b|\\cos\\theta$', 'From the law of cosines on the triangle $\\mathbf a, \\mathbf b, \\mathbf a-\\mathbf b$.'],
			['basic', 'When are two nonzero vectors orthogonal?', 'When $\\mathbf a\\cdot\\mathbf b = 0$', '$\\cos\\theta = 0$ exactly when $\\theta = \\pi/2$.'],
			['cloze', 'The scalar projection of $\\mathbf b$ onto $\\mathbf a$ is {{$\\dfrac{\\mathbf a\\cdot\\mathbf b}{|\\mathbf a|}$}}.', '', 'Length of the shadow of $\\mathbf b$ on the line of $\\mathbf a$.']
		]
	},
	{
		key: 'cross',
		title: 'The cross product',
		module: 'Vectors and space',
		summary: 'A vector orthogonal to both factors with length equal to the parallelogram’s area; orientation by the right-hand rule.',
		objectives: ['Compute $\\mathbf a\\times\\mathbf b$ with a determinant', 'Use $|\\mathbf a\\times\\mathbf b|$ for areas and volumes'],
		est: 35,
		weight: 2,
		locator: 'Stewart §12.4',
		mastered: 14,
		started: 17,
		cards: [
			['basic', 'What is $|\\mathbf a\\times\\mathbf b|$?', '$|\\mathbf a||\\mathbf b|\\sin\\theta$, the area of the parallelogram they span', ''],
			['basic', 'Volume of the parallelepiped spanned by $\\mathbf a,\\mathbf b,\\mathbf c$?', '$|\\mathbf a\\cdot(\\mathbf b\\times\\mathbf c)|$', 'The scalar triple product.'],
			['explain', 'Explain why $\\mathbf a\\times\\mathbf a = \\mathbf 0$.', 'The angle is 0, so $\\sin\\theta=0$; also the determinant has two equal rows.', '']
		]
	},
	{
		key: 'planes',
		title: 'Lines and planes',
		module: 'Vectors and space',
		summary: 'Vector and symmetric equations of lines; planes from a point and a normal vector; distances.',
		objectives: ['Write the equation of a plane through a point with a given normal', 'Find where a line meets a plane', 'Compute the distance from a point to a plane'],
		est: 45,
		weight: 2,
		locator: 'Stewart §12.5',
		mastered: 12,
		started: 14,
		cards: [
			['basic', 'Equation of the plane through $(x_0,y_0,z_0)$ with normal $\\langle a,b,c\\rangle$?', '$a(x-x_0)+b(y-y_0)+c(z-z_0)=0$', ''],
			['problem', 'Distance from $(1,2,3)$ to the plane $2x - y + 2z = 1$.', '$\\dfrac{|2-2+6-1|}{\\sqrt{4+1+4}} = \\dfrac{5}{3}$', 'Use $D = |ax_0+by_0+cz_0-d|/\\sqrt{a^2+b^2+c^2}$.']
		]
	},
	{
		key: 'curves',
		title: 'Vector functions and space curves',
		module: 'Vector functions',
		summary: 'Curves $\\mathbf r(t)$, their derivatives as tangent vectors, arc length and curvature.',
		objectives: ['Differentiate and integrate vector functions', 'Compute arc length', 'Find the unit tangent vector'],
		est: 50,
		weight: 1,
		locator: 'Stewart §13.1–13.3',
		mastered: 9,
		started: 12,
		cards: [
			['basic', 'Arc length of $\\mathbf r(t)$ for $a\\le t\\le b$?', '$\\displaystyle\\int_a^b |\\mathbf r\'(t)|\\,dt$', ''],
			['basic', 'Unit tangent vector $\\mathbf T(t)$?', '$\\mathbf r\'(t)/|\\mathbf r\'(t)|$', '']
		]
	},
	{
		key: 'multi',
		title: 'Functions of several variables',
		module: 'Partial derivatives',
		summary: 'Domains, level curves and surfaces, and limits along paths: a limit exists only if every path agrees.',
		objectives: ['Sketch level curves', 'Show a limit does not exist with two paths'],
		est: 40,
		weight: 2,
		locator: 'Stewart §14.1–14.2',
		mastered: 6,
		started: 8,
		cards: [
			['basic', 'How do you show $\\lim_{(x,y)\\to(0,0)} f$ does not exist?', 'Find two paths into $(0,0)$ that give different limits', ''],
			['basic', 'What is a level curve of $f(x,y)$?', 'The set where $f(x,y)=k$ for a constant $k$', '']
		]
	},
	{
		key: 'partials',
		title: 'Partial derivatives',
		module: 'Partial derivatives',
		summary: 'Rates of change holding the other variables fixed; tangent planes and linear approximation.',
		objectives: ['Compute $f_x$, $f_y$ and second partials', 'Write the tangent plane to $z=f(x,y)$', 'Use the linearization to estimate values'],
		est: 55,
		weight: 3,
		locator: 'Stewart §14.3–14.4',
		mastered: null,
		started: 2,
		cards: [
			['basic', 'Tangent plane to $z=f(x,y)$ at $(a,b)$?', '$z = f(a,b) + f_x(a,b)(x-a) + f_y(a,b)(y-b)$', ''],
			['basic', 'Clairaut’s theorem says…', '$f_{xy} = f_{yx}$ when both are continuous', ''],
			['explain', 'Explain what $f_x(a,b)$ means geometrically.', 'The slope of the curve cut from the surface by the plane $y=b$, at $x=a$.', '']
		]
	},
	{
		key: 'gradient',
		title: 'Chain rule and the gradient',
		module: 'Partial derivatives',
		summary: 'The multivariable chain rule; directional derivatives $D_{\\mathbf u}f = \\nabla f\\cdot\\mathbf u$ and why $\\nabla f$ points uphill.',
		objectives: ['Apply the chain rule with tree diagrams', 'Compute directional derivatives', 'Explain why the gradient is normal to level sets'],
		est: 60,
		weight: 3,
		locator: 'Stewart §14.5–14.6',
		mastered: null,
		started: null,
		cards: []
	},
	{
		key: 'extrema',
		title: 'Extrema and Lagrange multipliers',
		module: 'Partial derivatives',
		summary: 'Critical points and the second-derivative test; constrained optimisation with $\\nabla f = \\lambda\\nabla g$.',
		objectives: ['Classify critical points', 'Solve constrained problems with Lagrange multipliers'],
		est: 70,
		weight: 3,
		locator: 'Stewart §14.7–14.8',
		mastered: null,
		started: null,
		cards: []
	},
	{
		key: 'double',
		title: 'Double integrals',
		module: 'Multiple integrals',
		summary: 'Iterated integrals over general regions, Fubini, and polar coordinates $dA = r\\,dr\\,d\\theta$.',
		objectives: ['Set up iterated integrals over type I and II regions', 'Switch to polar coordinates'],
		est: 60,
		weight: 3,
		locator: 'Stewart §15.1–15.3',
		mastered: null,
		started: null,
		cards: []
	},
	{
		key: 'triple',
		title: 'Triple integrals and coordinates',
		module: 'Multiple integrals',
		summary: 'Triple integrals in rectangular, cylindrical and spherical coordinates; Jacobians.',
		objectives: ['Choose coordinates that fit the region', 'Use $dV=\\rho^2\\sin\\varphi\\,d\\rho\\,d\\varphi\\,d\\theta$'],
		est: 70,
		weight: 2,
		locator: 'Stewart §15.6–15.9',
		mastered: null,
		started: null,
		cards: []
	},
	{
		key: 'line',
		title: 'Line integrals and Green’s theorem',
		module: 'Vector calculus',
		summary: 'Work along a curve, conservative fields and potential functions, and Green’s theorem in the plane.',
		objectives: ['Evaluate line integrals', 'Test whether a field is conservative', 'Apply Green’s theorem'],
		est: 65,
		weight: 3,
		locator: 'Stewart §16.2–16.4',
		mastered: null,
		started: null,
		cards: []
	},
	{
		key: 'curl',
		title: 'Curl and divergence',
		module: 'Vector calculus',
		summary: '$\\nabla\\times\\mathbf F$ measures rotation, $\\nabla\\cdot\\mathbf F$ measures outflow per unit volume.',
		objectives: ['Compute curl and divergence', 'Interpret them physically'],
		est: 40,
		weight: 2,
		locator: 'Stewart §16.5',
		mastered: null,
		started: null,
		cards: []
	},
	{
		key: 'div',
		title: 'Divergence theorem',
		module: 'Vector calculus',
		summary: 'Flux out of a closed surface equals the integral of the divergence inside: $\\iint_S \\mathbf F\\cdot d\\mathbf S = \\iiint_E \\nabla\\cdot\\mathbf F\\,dV$.',
		objectives: ['Compute flux with the divergence theorem', 'Recognise when it simplifies a surface integral'],
		est: 55,
		weight: 3,
		locator: 'Stewart §16.9',
		mastered: null,
		started: null,
		cards: []
	}
];

const EDGES: [string, string][] = [
	['vec', 'cross'],
	['vec', 'planes'],
	['cross', 'planes'],
	['vec', 'curves'],
	['curves', 'multi'],
	['multi', 'partials'],
	['partials', 'gradient'],
	['gradient', 'extrema'],
	['multi', 'double'],
	['double', 'triple'],
	['gradient', 'line'],
	['double', 'line'],
	['partials', 'curl'],
	['curl', 'div'],
	['triple', 'div']
];

/** A course someone else made, as it arrives in an import: units with cards, nothing learned yet. */
type SharedSeed = Pick<UnitSeed, 'key' | 'title' | 'module' | 'summary' | 'objectives' | 'est' | 'weight' | 'cards'>;

/** ECEN 214 as Priya published it at revision 3 (imported here five days ago). */
const ECEN_UNITS: SharedSeed[] = [
	{
		key: 'kcl',
		title: 'Kirchhoff’s laws and Ohm’s law',
		module: 'Resistive circuits',
		summary: 'Charge is conserved at a node (KCL) and energy around a loop (KVL); with $v = iR$ they solve any resistive circuit.',
		objectives: ['Write KCL at a node and KVL around a loop', 'Combine series and parallel resistors', 'Use voltage and current dividers'],
		est: 40,
		weight: 3,
		cards: [
			['basic', 'State Kirchhoff’s current law.', 'The currents leaving a node sum to zero: $\\sum i = 0$.', 'Charge can’t pile up at a node.'],
			['basic', 'Voltage divider: $v_2$ across $R_2$ in series with $R_1$, source $v_s$?', '$v_2 = v_s \\dfrac{R_2}{R_1 + R_2}$', 'Same current through both, so voltage splits in proportion to resistance.'],
			['problem', 'Equivalent resistance of $6\\,\\Omega \\parallel 3\\,\\Omega$ in series with $4\\,\\Omega$?', '$6\\,\\Omega$', '$6\\parallel 3 = \\frac{18}{9} = 2\\,\\Omega$, plus $4\\,\\Omega$.']
		]
	},
	{
		key: 'nodal',
		title: 'Nodal analysis',
		module: 'Resistive circuits',
		summary: 'Pick a reference node, write KCL at every other node in terms of node voltages, and solve the linear system.',
		objectives: ['Set up node-voltage equations', 'Handle voltage sources with supernodes'],
		est: 50,
		weight: 3,
		cards: [
			['basic', 'When do you need a supernode?', 'When a voltage source sits between two non-reference nodes.', 'The source’s current is unknown, so KCL is written around both nodes together.'],
			['basic', 'How many equations does nodal analysis give for $n$ nodes?', '$n - 1$', 'One node is the reference at 0 V.']
		]
	},
	{
		key: 'mesh',
		title: 'Mesh analysis',
		module: 'Resistive circuits',
		summary: 'Assign a current to each window of a planar circuit and write KVL around each; shared branches carry the difference.',
		objectives: ['Set up mesh-current equations', 'Handle current sources with supermeshes'],
		est: 45,
		weight: 2,
		cards: [
			['basic', 'Current in a resistor shared by meshes 1 and 2?', '$i_1 - i_2$ (in the direction of $i_1$)', ''],
			['basic', 'When do you need a supermesh?', 'When a current source sits on a branch shared by two meshes.', '']
		]
	},
	{
		key: 'thevenin',
		title: 'Thévenin and Norton equivalents',
		module: 'Resistive circuits',
		summary: 'Any linear two-terminal circuit acts like a source with one resistor: $v_{th}$ in series with $R_{th}$, or $i_N$ in parallel.',
		objectives: ['Find $v_{th}$ and $R_{th}$', 'Convert between Thévenin and Norton forms', 'Choose the load for maximum power'],
		est: 55,
		weight: 3,
		cards: [
			['basic', 'How do you find $R_{th}$ with only independent sources?', 'Turn the sources off (voltage → short, current → open) and find the resistance seen from the terminals.', ''],
			['basic', 'Load resistance for maximum power transfer?', '$R_L = R_{th}$', 'Then $P_{max} = \\dfrac{v_{th}^2}{4R_{th}}$.'],
			['explain', 'Explain why $i_N = v_{th}/R_{th}$.', 'Shorting the terminals of the Thévenin form drives $v_{th}/R_{th}$ through the short, which is the Norton current by definition.', '']
		]
	},
	{
		key: 'dependent',
		title: 'Dependent sources',
		module: 'Resistive circuits',
		summary: 'Sources whose value is set by another voltage or current in the circuit; they stay on when finding $R_{th}$.',
		objectives: ['Analyse circuits with VCVS, VCCS, CCVS and CCCS', 'Find $R_{th}$ with a test source'],
		est: 40,
		weight: 2,
		cards: [
			['basic', 'How do you find $R_{th}$ when there’s a dependent source?', 'Apply a test source $v_t$, find $i_t$, and take $R_{th} = v_t / i_t$.', 'The dependent source can’t be switched off.']
		]
	},
	{
		key: 'opamp',
		title: 'Operational amplifiers',
		module: 'Op amps',
		summary: 'With negative feedback an ideal op amp keeps $v_+ = v_-$ and draws no input current.',
		objectives: ['Use the two golden rules', 'Analyse inverting and non-inverting amplifiers', 'Design a summing amplifier'],
		est: 50,
		weight: 3,
		cards: [
			['basic', 'Gain of the inverting amplifier?', '$-R_f / R_{in}$', ''],
			['basic', 'Gain of the non-inverting amplifier?', '$1 + R_f / R_g$', '']
		]
	},
	{
		key: 'twoport',
		title: 'Two-port networks',
		module: 'Networks',
		summary: 'Describe a network by its terminal pairs with $z$, $y$ or $h$ parameters.',
		objectives: ['Find $z$ and $y$ parameters'],
		est: 35,
		weight: 1,
		cards: [['basic', 'What does $z_{11}$ measure?', 'The input impedance with port 2 open.', '']]
	},
	{
		key: 'rc',
		title: 'First-order RC and RL circuits',
		module: 'Transient response',
		summary: 'After a switch, every voltage and current moves exponentially from its initial to its final value with $\\tau = RC$ or $L/R$.',
		objectives: ['Find initial and final values', 'Compute the time constant', 'Write the complete response'],
		est: 55,
		weight: 3,
		cards: [
			['basic', 'Complete response of a first-order circuit?', '$x(t) = x(\\infty) + [x(0^+) - x(\\infty)]\\,e^{-t/\\tau}$', ''],
			['basic', 'Time constant of an RL circuit?', '$\\tau = L/R$', ''],
			['basic', 'What can’t change instantly across a capacitor?', 'Its voltage.', 'An instant jump would need infinite current, $i = C\\,dv/dt$.']
		]
	}
];

const ECEN_EDGES: [string, string][] = [
	['kcl', 'nodal'],
	['kcl', 'mesh'],
	['nodal', 'thevenin'],
	['mesh', 'thevenin'],
	['kcl', 'dependent'],
	['nodal', 'opamp'],
	['dependent', 'opamp'],
	['thevenin', 'twoport'],
	['thevenin', 'rc']
];

/**
 * What Priya's revision 4 changes: two new units, a rewritten Thévenin summary, sharper explanations on the
 * resistive-circuit cards, and "Dependent sources" and "Two-port networks" dropped.
 */
const ECEN_REVISION = 4;
const ECEN_ADDED: SharedSeed[] = [
	{
		key: 'rlc',
		title: 'Second-order RLC circuits',
		module: 'Transient response',
		summary: 'Two storage elements give a second-order equation; the damping ratio decides over-, critically or under-damped.',
		objectives: ['Find $\\alpha$ and $\\omega_0$', 'Classify the damping', 'Write the step response'],
		est: 65,
		weight: 3,
		cards: [
			['basic', 'Neper frequency of a series RLC circuit?', '$\\alpha = R / 2L$', ''],
			['basic', 'Resonant frequency $\\omega_0$?', '$1/\\sqrt{LC}$', ''],
			['basic', 'When is the response underdamped?', 'When $\\alpha < \\omega_0$', 'It rings at $\\omega_d = \\sqrt{\\omega_0^2 - \\alpha^2}$.']
		]
	},
	{
		key: 'phasor',
		title: 'Phasors and impedance',
		module: 'AC steady state',
		summary: 'A sinusoid becomes a complex number; inductors and capacitors become impedances $j\\omega L$ and $1/j\\omega C$.',
		objectives: ['Convert between sinusoids and phasors', 'Combine impedances', 'Apply nodal analysis in the phasor domain'],
		est: 60,
		weight: 3,
		cards: [
			['basic', 'Impedance of a capacitor?', '$Z_C = \\dfrac{1}{j\\omega C}$', ''],
			['basic', 'Phasor of $10\\cos(\\omega t + 30^\\circ)$?', '$10\\angle 30^\\circ$', ''],
			['explain', 'Explain why the resistor-only circuit techniques still work with phasors.', 'KCL and KVL hold for phasors and $V = ZI$ has the same form as Ohm’s law, so every method carries over with complex numbers.', '']
		]
	}
];
const ECEN_ADDED_EDGES: [string, string][] = [
	['rc', 'rlc'],
	['thevenin', 'phasor']
];
const ECEN_DROPPED = ['dependent', 'twoport'];
const ECEN_REWORDED_UNITS: Record<string, string> = {
	thevenin: 'Seen from two terminals, any linear circuit is one source and one resistor: $v_{th}$ in series with $R_{th}$, or $i_N$ in parallel with it. Find them, then pick the load.'
};
/** Units whose cards get clearer explanations upstream. */
const ECEN_REWORDED_CARDS = ['kcl', 'nodal', 'mesh', 'thevenin', 'opamp', 'rc'];

/** CHEM 107 from Sam: what the demo share link and a dropped `.cram` contain. */
const CHEM_UNITS: SharedSeed[] = [
	{
		key: 'stoich',
		title: 'Moles and stoichiometry',
		module: 'Foundations',
		summary: 'Balanced equations as mole ratios; limiting reactant and percent yield.',
		objectives: ['Convert between grams, moles and particles', 'Find the limiting reactant'],
		est: 45,
		weight: 3,
		cards: [
			['basic', 'Avogadro’s number?', '$6.022\\times10^{23}\\ \\text{mol}^{-1}$', ''],
			['basic', 'How do you find the limiting reactant?', 'Convert each reactant to moles of product; the smallest amount wins.', '']
		]
	},
	{
		key: 'gases',
		title: 'Gas laws',
		module: 'Foundations',
		summary: 'Ideal gas law $PV = nRT$, partial pressures, and when real gases deviate.',
		objectives: ['Use $PV=nRT$ with consistent units', 'Apply Dalton’s law'],
		est: 40,
		weight: 2,
		cards: [
			['basic', 'Ideal gas law?', '$PV = nRT$', ''],
			['basic', 'Dalton’s law of partial pressures?', '$P_{total} = \\sum_i P_i$', '']
		]
	},
	{
		key: 'thermo',
		title: 'Thermochemistry',
		module: 'Energy',
		summary: 'Enthalpy changes, calorimetry $q = mc\\Delta T$, and Hess’s law.',
		objectives: ['Compute heat with calorimetry', 'Combine reactions with Hess’s law'],
		est: 50,
		weight: 3,
		cards: [
			['basic', 'Sign of $\\Delta H$ for an exothermic reaction?', 'Negative', 'The system releases heat.'],
			['basic', 'Hess’s law says…', '$\\Delta H$ of a reaction is the sum of $\\Delta H$ of the steps that add up to it.', '']
		]
	},
	{
		key: 'atoms',
		title: 'Atomic structure and periodic trends',
		module: 'Structure',
		summary: 'Electron configurations and why radius, ionization energy and electronegativity change across the table.',
		objectives: ['Write electron configurations', 'Explain periodic trends'],
		est: 45,
		weight: 2,
		cards: [
			['basic', 'Trend in atomic radius across a period?', 'It decreases.', 'More protons pull the same shell in tighter.'],
			['basic', 'Electron configuration of O?', '$1s^2\\,2s^2\\,2p^4$', '']
		]
	},
	{
		key: 'bonding',
		title: 'Chemical bonding and Lewis structures',
		module: 'Structure',
		summary: 'Lewis structures, formal charge, VSEPR shapes and polarity.',
		objectives: ['Draw Lewis structures', 'Predict shapes with VSEPR'],
		est: 55,
		weight: 3,
		cards: [
			['basic', 'VSEPR shape of $\\text{CH}_4$?', 'Tetrahedral, $109.5^\\circ$', ''],
			['basic', 'Formal charge formula?', 'valence − nonbonding − ½ bonding electrons', '']
		]
	},
	{
		key: 'equilibrium',
		title: 'Chemical equilibrium',
		module: 'Equilibrium',
		summary: 'Equilibrium constants, $Q$ versus $K$, and Le Chatelier’s principle.',
		objectives: ['Write $K$ expressions', 'Predict shifts with Le Chatelier'],
		est: 50,
		weight: 3,
		cards: [
			['basic', 'If $Q < K$, which way does the reaction go?', 'Forward, toward products.', ''],
			['basic', 'Do pure solids appear in $K$?', 'No', 'Their activity is 1.']
		]
	}
];
const CHEM_EDGES: [string, string][] = [
	['stoich', 'gases'],
	['stoich', 'thermo'],
	['atoms', 'bonding'],
	['thermo', 'equilibrium'],
	['gases', 'equilibrium']
];

/**
 * MATH 151 with the final tomorrow at 8:00. Fourteen units; the derivative's definition is mastered and continuity
 * is known.
 */
const CALC_UNITS: SharedSeed[] = [
	{ key: 'vectors', title: 'Vectors in the plane', module: 'Before calculus', summary: 'Components, magnitude, dot product and projections.', objectives: ['Compute dot products and angles', 'Project one vector on another'], est: 40, weight: 2, cards: [['basic', 'Dot product in components?', '$\\vec a\\cdot\\vec b = a_1b_1 + a_2b_2$', ''], ['basic', 'Angle between vectors?', '$\\cos\\theta = \\dfrac{\\vec a\\cdot\\vec b}{|\\vec a||\\vec b|}$', '']] },
	{ key: 'limits', title: 'Limits', module: 'Limits', summary: 'Limit laws, one-sided limits, and the limits you evaluate by algebra or squeezing.', objectives: ['Evaluate limits algebraically', 'Use the squeeze theorem'], est: 45, weight: 2, cards: [['basic', '$\\lim_{x\\to0} \\frac{\\sin x}{x}$?', '$1$', ''], ['basic', 'When does a two-sided limit exist?', 'When both one-sided limits exist and agree.', '']] },
	{ key: 'continuity', title: 'Continuity', module: 'Limits', summary: 'What continuous means, and the intermediate value theorem.', objectives: ['Check continuity at a point', 'Apply the IVT'], est: 30, weight: 1, cards: [['basic', 'Three conditions for continuity at $a$?', '$f(a)$ defined, $\\lim_{x\\to a}f(x)$ exists, and they are equal.', '']] },
	{ key: 'defn', title: 'The derivative as a limit', module: 'Derivatives', summary: 'The difference quotient and the tangent line.', objectives: ['Differentiate from the definition'], est: 35, weight: 2, cards: [['basic', 'Definition of $f\'(x)$?', '$\\lim_{h\\to0}\\dfrac{f(x+h)-f(x)}{h}$', '']] },
	{ key: 'rules', title: 'Product and quotient rules', module: 'Derivatives', summary: 'Differentiating products and quotients.', objectives: ['Apply the product rule', 'Apply the quotient rule'], est: 35, weight: 3, cards: [['basic', 'Quotient rule?', '$\\left(\\dfrac fg\\right)\' = \\dfrac{f\'g - fg\'}{g^2}$', '']] },
	{ key: 'chain', title: 'Chain rule', module: 'Derivatives', summary: 'Derivatives of compositions, outside then inside.', objectives: ['Differentiate nested functions'], est: 40, weight: 3, cards: [['basic', 'Chain rule?', '$(f\\circ g)\'(x) = f\'(g(x))\\,g\'(x)$', '']] },
	{ key: 'implicit', title: 'Implicit differentiation', module: 'Derivatives', summary: 'Differentiating both sides when $y$ is not solved for.', objectives: ['Find $dy/dx$ implicitly'], est: 35, weight: 3, cards: [['basic', 'Derivative of $y^2$ with respect to $x$?', '$2y\\,\\dfrac{dy}{dx}$', '']] },
	{ key: 'hyperbolic', title: 'Hyperbolic functions', module: 'Derivatives', summary: '$\\sinh$, $\\cosh$ and their derivatives.', objectives: ['Differentiate hyperbolic functions'], est: 25, weight: 1, cards: [['basic', '$\\frac{d}{dx}\\cosh x$?', '$\\sinh x$', '']] },
	{ key: 'related', title: 'Related rates', module: 'Applications', summary: 'Rates of change tied together by one equation.', objectives: ['Set up and solve related rates problems'], est: 45, weight: 3, cards: [['basic', 'First step of a related rates problem?', 'Write the equation linking the quantities, then differentiate in $t$.', '']] },
	{ key: 'extrema', title: 'Extreme values', module: 'Applications', summary: 'Critical points and the closed interval method.', objectives: ['Find absolute extrema on a closed interval'], est: 35, weight: 3, cards: [['basic', 'Closed interval method?', 'Check $f$ at critical points and at both endpoints; largest and smallest win.', '']] },
	{ key: 'shape', title: 'Increasing, decreasing and concavity', module: 'Applications', summary: 'What $f\'$ and $f\'\'$ say about the graph.', objectives: ['Use the first and second derivative tests'], est: 40, weight: 3, cards: [['basic', '$f\'\'>0$ means…', 'Concave up.', '']] },
	{ key: 'optimization', title: 'Optimization', module: 'Applications', summary: 'Word problems that ask for the best value.', objectives: ['Model and optimize a quantity'], est: 50, weight: 3, cards: [['basic', 'After finding a critical point in optimization, what is left?', 'Show it is the max or min (endpoints or a derivative test).', '']] },
	{ key: 'antider', title: 'Antiderivatives', module: 'Integrals', summary: 'Reversing differentiation; the $+C$.', objectives: ['Find general antiderivatives'], est: 30, weight: 3, cards: [['basic', '$\\int x^n\\,dx$ for $n\\ne-1$?', '$\\dfrac{x^{n+1}}{n+1} + C$', '']] },
	{ key: 'ftc', title: 'Fundamental Theorem of Calculus', module: 'Integrals', summary: 'Both parts, and evaluating definite integrals.', objectives: ['Use FTC part 1 and part 2'], est: 45, weight: 3, cards: [['basic', 'FTC part 1?', '$\\dfrac{d}{dx}\\int_a^x f(t)\\,dt = f(x)$', '']] },
	{ key: 'usub', title: 'u-substitution', module: 'Integrals', summary: 'Undoing the chain rule in integrals.', objectives: ['Choose $u$ and change the bounds'], est: 40, weight: 3, cards: [['basic', 'With a definite integral, what happens to the bounds under $u = g(x)$?', 'They become $g(a)$ and $g(b)$.', '']] }
];
const CALC_EDGES: [string, string][] = [
	['limits', 'continuity'],
	['limits', 'defn'],
	['defn', 'rules'],
	['rules', 'chain'],
	['chain', 'implicit'],
	['defn', 'hyperbolic'],
	['implicit', 'related'],
	['rules', 'extrema'],
	['extrema', 'shape'],
	['shape', 'optimization'],
	['rules', 'antider'],
	['antider', 'ftc'],
	['ftc', 'usub'],
	['chain', 'usub']
];
/** What the sheet writer would have written for MATH 151, and the learner's confident misses. */
const CALC_SHEET: Record<string, { body: string; misses: string[] }> = {
	vectors: { body: '- $\\vec a\\cdot\\vec b = a_1b_1+a_2b_2 = |\\vec a||\\vec b|\\cos\\theta$\n- Projection: $\\operatorname{proj}_{\\vec b}\\vec a = \\dfrac{\\vec a\\cdot\\vec b}{|\\vec b|^2}\\vec b$\n- **Trap:** the scalar projection has no $\\vec b$ at the end.', misses: [] },
	limits: { body: '- Plug in first. $\\frac00$: factor, rationalize, or use $\\lim_{x\\to0}\\frac{\\sin x}{x}=1$.\n- Squeeze: $g\\le f\\le h$ and $g,h\\to L$ means $f\\to L$.\n- **Trap:** $\\frac{k}{0}$ with $k\\ne0$ is $\\pm\\infty$ or does not exist; check both sides.', misses: ['$\\lim_{x\\to 0} \\frac{|x|}{x}$ does not exist (you said 1).'] },
	rules: { body: '- $(fg)\' = f\'g + fg\'$\n- $\\left(\\frac fg\\right)\' = \\dfrac{f\'g - fg\'}{g^2}$ (low d-high minus high d-low)\n- **Trap:** the minus sign order in the quotient rule.', misses: ['Quotient rule numerator order: $f\'g - fg\'$, not $fg\' - f\'g$.'] },
	chain: { body: '$$\\frac{d}{dx}f(g(x)) = f\'(g(x))\\,g\'(x)$$\n- Outside first, keep the inside, times the inside’s derivative.\n- $\\frac{d}{dx}\\sin(x^2) = \\cos(x^2)\\cdot 2x$', misses: [] },
	implicit: { body: '- Differentiate both sides in $x$; every $y$ term gets a $\\frac{dy}{dx}$.\n- Collect $\\frac{dy}{dx}$ terms on one side, factor, divide.\n- **Trap:** $\\frac{d}{dx}(xy) = y + x\\frac{dy}{dx}$ (product rule).', misses: ['Forgot the product rule on $xy$.'] },
	related: { body: '1. Draw it, name the variables, write what is given and what is asked.\n2. One equation linking them (Pythagoras, similar triangles, volume).\n3. Differentiate in $t$, **then** plug in numbers.\n- **Trap:** substituting values before differentiating.', misses: [] },
	extrema: { body: '- Critical points: $f\'(c)=0$ or $f\'(c)$ undefined.\n- Closed interval $[a,b]$: compare $f$ at critical points and at $a$, $b$.', misses: [] },
	shape: {
		body:
			'- $f\'>0$ increasing, $f\'<0$ decreasing.\n- $f\'\'>0$ concave up, $f\'\'<0$ concave down; inflection where concavity changes.\n- Second derivative test: $f\'(c)=0$, $f\'\'(c)>0$ is a local min.\n\n' +
			fig({
				x: [-2.5, 2.5],
				y: [-3, 3],
				items: [
					{ type: 'function', fn: 'x^3 - 3x', label: '$f$' },
					{ type: 'point', at: [-1, 2], label: 'max' },
					{ type: 'point', at: [1, -2], label: 'min' },
					{ type: 'point', at: [0, 0], color: 'muted', label: 'inflection' }
				],
				caption: '$f(x) = x^3 - 3x$: $f\'$ changes sign at $\\pm1$, $f\'\'$ at $0$.'
			}),
		misses: ['$f\'\'(c)=0$ alone does not make an inflection point.']
	},
	optimization: { body: '1. Quantity to optimize as one function of one variable (use the constraint).\n2. Domain, critical points, check endpoints or a derivative test.\n- **Trap:** answering with $x$ when the question asks for the area.', misses: [] },
	antider: { body: '- $\\int x^n dx = \\frac{x^{n+1}}{n+1}+C$, $\\int \\frac1x dx = \\ln|x| + C$\n- $\\int \\cos x\\,dx = \\sin x + C$, $\\int e^x dx = e^x + C$', misses: [] },
	ftc: { body: '- Part 1: $\\frac{d}{dx}\\int_a^{g(x)} f(t)\\,dt = f(g(x))\\,g\'(x)$\n- Part 2: $\\int_a^b f(x)\\,dx = F(b) - F(a)$', misses: ['With $g(x)$ as the upper bound, multiply by $g\'(x)$.'] },
	usub: { body: '- Pick $u$ = the inside whose derivative is also there.\n- Definite: change the bounds to $u(a)$, $u(b)$, or switch back to $x$ before evaluating.', misses: [] },
	continuity: { body: '- Continuous at $a$: $\\lim_{x\\to a} f(x) = f(a)$.\n- IVT: continuous on $[a,b]$ and $N$ between $f(a)$, $f(b)$ means some $c$ has $f(c)=N$.', misses: [] }
};

const SHARE_BASE = 'https://cram.songseeker.cc';
const ECEN_SHARE = 'k3x9m2q7td';
const MATH_SHARE = 'h7q2w9xk3m';
const CHEM_SHARE = 'r8vb4n6c1p';
/** Marcus's published courses, which his profile lists. */
const MARCUS_CALC = 'm4c1v8z2pq';
const MARCUS_MARB = 'm9rb3t6wkd';
const MARCUS_OCNG = 'm2pc7n5fhs';

const MARB_UNITS: SharedSeed[] = [
	{ key: 'producers', title: 'Primary producers', module: 'Energy', summary: 'Phytoplankton, kelp and seagrass: who fixes the ocean’s carbon and what limits them.', objectives: ['Name the main marine primary producers', 'Explain light and nutrient limitation'], est: 35, weight: 2, cards: [['basic', 'What limits phytoplankton growth in the open ocean?', 'Nutrients (nitrogen, iron), and light below the mixed layer.', ''], ['basic', 'Where do kelp forests grow?', 'Cold, nutrient-rich, shallow rocky coasts.', '']] },
	{ key: 'webs', title: 'Food webs', module: 'Energy', summary: 'Trophic levels, the microbial loop and why only about 10% passes up each level.', objectives: ['Trace energy through a marine food web', 'Explain the microbial loop'], est: 40, weight: 2, cards: [['basic', 'Roughly how much energy passes to the next trophic level?', 'About 10%.', ''], ['basic', 'What is the microbial loop?', 'Bacteria take up dissolved organic matter and return it to the food web through protists.', '']] },
	{ key: 'intertidal', title: 'Intertidal zonation', module: 'Communities', summary: 'Why rocky shores form bands: desiccation from above, predation and competition from below.', objectives: ['Explain upper and lower zone limits'], est: 30, weight: 1, cards: [['basic', 'What usually sets the upper limit of an intertidal species?', 'Physical stress: drying out and heat.', '']] },
	{ key: 'reefs', title: 'Coral reefs', module: 'Communities', summary: 'Coral–zooxanthellae symbiosis, bleaching and reef growth.', objectives: ['Describe the coral symbiosis', 'Explain bleaching'], est: 35, weight: 2, cards: [['basic', 'What is coral bleaching?', 'Corals expel their zooxanthellae under stress (usually heat), losing colour and most of their food.', '']] }
];
const MARB_EDGES: [string, string][] = [
	['producers', 'webs'],
	['webs', 'reefs']
];
const OCNG_UNITS: SharedSeed[] = [
	{ key: 'water', title: 'Properties of seawater', module: 'Water', summary: 'Salinity, temperature and density, and the layers they make.', objectives: ['Relate temperature and salinity to density'], est: 30, weight: 2, cards: [['basic', 'Average ocean salinity?', 'About 35 g/kg (35 ‰).', ''], ['basic', 'What is a pycnocline?', 'A layer where density changes quickly with depth.', '']] },
	{ key: 'circulation', title: 'Ocean circulation', module: 'Motion', summary: 'Wind-driven gyres, Ekman transport and the thermohaline conveyor.', objectives: ['Explain Ekman transport', 'Describe thermohaline circulation'], est: 40, weight: 2, cards: [['basic', 'Net Ekman transport in the northern hemisphere is…', '90° to the right of the wind.', '']] },
	{ key: 'tides', title: 'Tides', module: 'Motion', summary: 'Spring and neap tides from the Moon and Sun.', objectives: ['Explain spring and neap tides'], est: 25, weight: 1, cards: [['basic', 'When do spring tides happen?', 'At new and full moon, when Sun and Moon line up.', '']] }
];
const OCNG_EDGES: [string, string][] = [['water', 'circulation']];

type PeerKind = 'calc' | 'marb' | 'ocng';
type ShareKind = 'ecen' | 'chem' | 'math' | PeerKind;
/** Courses friends published, which their profiles list and import previews answer. */
const PEER_COURSES: Record<PeerKind, { shareId: string; title: string; subject: string; author: string; note: string; revision: number; seeds: SharedSeed[]; edges: [string, string][] }> = {
	calc: { shareId: MARCUS_CALC, title: 'MATH 151', subject: 'Engineering Mathematics I', author: 'Marcus', note: 'Prof. Diaz’s sections. Related rates has extra cards.', revision: 3, seeds: CALC_UNITS, edges: CALC_EDGES },
	marb: { shareId: MARCUS_MARB, title: 'MARB 310', subject: 'Marine ecology', author: 'Marcus', note: '', revision: 1, seeds: MARB_UNITS, edges: MARB_EDGES },
	ocng: { shareId: MARCUS_OCNG, title: 'OCNG 251', subject: 'Oceanography', author: 'Marcus', note: 'Midterm 1 material.', revision: 2, seeds: OCNG_UNITS, edges: OCNG_EDGES }
};

const TAMUG = 'Texas A&M University Galveston';
/** Someone on CRAM, with what only the share service knows. */
type Someone = Person & { email: string; major: string };
const ME_ID = 'u_zachary';
const PRIYA: Someone = { id: 'u_priya', name: 'Priya Raman', picture: '', school: TAMUG, email: 'priya.raman@tamu.edu', major: 'Electrical Engineering' };
const MARCUS: Someone = { id: 'u_marcus', name: 'Marcus Lee', picture: '', school: TAMUG, email: 'marcus.lee@tamu.edu', major: 'Ocean Engineering' };
const ANA: Someone = { id: 'u_ana', name: 'Ana Torres', picture: '', school: TAMUG, email: 'ana.torres@tamu.edu', major: 'Marine Biology' };
const SAM: Someone = { id: 'u_sam', name: 'Sam Ortiz', picture: '', school: 'Texas A&M University', email: 'sam.ortiz@tamu.edu', major: 'Chemical Engineering' };
/** On CRAM but not connected yet: adding this email sends a request. */
const JORDAN: Someone = { id: 'u_jordan', name: 'Jordan Kim', picture: '', school: TAMUG, email: 'jordan.kim@tamu.edu', major: 'Marine Sciences' };
const PEOPLE = [PRIYA, MARCUS, ANA, SAM, JORDAN];
const personOf = ({ id, name, picture, school }: Someone): Person => ({ id, name, picture, school });

/** Units and cards of a shared course, fresh: nothing started, every card new. */
function plant(courseId: string, seeds: SharedSeed[], edges: [string, string][], at: number) {
	const uid = (k: string) => `u_${courseId}_${k}`;
	const units: Unit[] = seeds.map((s, i) => ({
		id: uid(s.key),
		courseId,
		title: s.title,
		summary: s.summary,
		objectives: s.objectives,
		estMinutes: s.est,
		weight: s.weight,
		sourceRefs: [],
		module: s.module,
		pos: null,
		testedOut: false,
		masteredAt: null,
		startedAt: null,
		prior: null,
		createdAt: at + i
	}));
	const prereqs: Prereq[] = edges.filter(([a, b]) => seeds.some((s) => s.key === a) && seeds.some((s) => s.key === b)).map(([a, b]) => ({ from: uid(a), to: uid(b) }));
	const cards: Card[] = seeds.flatMap((s) =>
		s.cards.map(([kind, front, back, explanation], i) => ({
			id: `c_${courseId}_${s.key}_${i}`,
			unitId: uid(s.key),
			kind,
			front,
			back,
			explanation,
			hint: '',
			sourceLocator: '',
			provenance: null,
			memory: { phase: 'new', stability: 0, difficulty: 0, due: at, lastReview: null, reps: 0, lapses: 0 },
			suspended: false,
			leech: false,
			origin: 'agent',
			createdAt: at
		}))
	);
	return { units, prereqs, cards };
}

const CRC_TABLE = (() => {
	const t = new Uint32Array(256);
	for (let n = 0; n < 256; n++) {
		let c = n;
		for (let k = 0; k < 8; k++) c = c & 1 ? 0xedb88320 ^ (c >>> 1) : c >>> 1;
		t[n] = c >>> 0;
	}
	return t;
})();
function crc32(b: Uint8Array): number {
	let c = 0xffffffff;
	for (const x of b) c = CRC_TABLE[(c ^ x) & 0xff] ^ (c >>> 8);
	return (c ^ 0xffffffff) >>> 0;
}

/** A ZIP of UTF-8 text entries, stored uncompressed: enough for a real, openable demo `.cram`. */
function zip(entries: [string, string][]): Blob {
	const enc = new TextEncoder();
	const local: Uint8Array<ArrayBuffer>[] = [];
	const central: Uint8Array<ArrayBuffer>[] = [];
	let offset = 0;
	for (const [name, text] of entries) {
		const n = enc.encode(name);
		const d = enc.encode(text);
		const crc = crc32(d);
		const h = new DataView(new ArrayBuffer(30));
		h.setUint32(0, 0x04034b50, true);
		h.setUint16(4, 20, true);
		h.setUint16(6, 0x0800, true); // names are UTF-8
		h.setUint16(12, 0x21, true); // 1980-01-01
		h.setUint32(14, crc, true);
		h.setUint32(18, d.length, true);
		h.setUint32(22, d.length, true);
		h.setUint16(26, n.length, true);
		local.push(new Uint8Array(h.buffer), n, d);
		const c = new DataView(new ArrayBuffer(46));
		c.setUint32(0, 0x02014b50, true);
		c.setUint16(4, 20, true);
		c.setUint16(6, 20, true);
		c.setUint16(8, 0x0800, true);
		c.setUint16(14, 0x21, true);
		c.setUint32(16, crc, true);
		c.setUint32(20, d.length, true);
		c.setUint32(24, d.length, true);
		c.setUint16(28, n.length, true);
		c.setUint32(42, offset, true);
		central.push(new Uint8Array(c.buffer), n);
		offset += 30 + n.length + d.length;
	}
	const size = central.reduce((s, b) => s + b.length, 0);
	const e = new DataView(new ArrayBuffer(22));
	e.setUint32(0, 0x06054b50, true);
	e.setUint16(8, entries.length, true);
	e.setUint16(10, entries.length, true);
	e.setUint32(12, size, true);
	e.setUint32(16, offset, true);
	return new Blob([...local, ...central, new Uint8Array(e.buffer)], { type: 'application/zip' });
}

/** FSRS-6-shaped forgetting curve, for demo recall numbers. */
const recall = (m: Memory, at: number) =>
	m.phase === 'new' || m.lastReview === null ? 1 : Math.pow(1 + (19 / 81) * ((at - m.lastReview) / DAY / Math.max(0.1, m.stability)), -0.5);

/** A question the priming writer would have written for a unit (the answer stays here, like on the server). */
type BankQuestion = Omit<Question, 'difficulty'> & { tier: PrimingTier };
type BankSeed = [kind: 'mcq', prompt: string, choices: string[], answer: string, explanation: string, objective: number];
/**
 * Recall, Core and Stretch for every MATH 251 unit, keyed like UNITS. Multiple-choice answers are written first
 * and rotated into place, so the right one isn't always the first choice.
 */
const BANK: Record<string, [recall: BankSeed, core: BankSeed, stretch: BankSeed]> = {
	vec: [
		['mcq', 'For $\\mathbf a=\\langle a_1,a_2,a_3\\rangle$ and $\\mathbf b=\\langle b_1,b_2,b_3\\rangle$, $\\mathbf a\\cdot\\mathbf b$ is', ['$a_1b_1+a_2b_2+a_3b_3$', '$\\langle a_1b_1, a_2b_2, a_3b_3\\rangle$', '$|\\mathbf a|+|\\mathbf b|$', '$a_1b_2-a_2b_1$'], '0', 'The dot product is a number: multiply matching components and add.', 0],
		[
			'mcq',
			'Compute $\\vec a\\cdot\\vec b$ for the two vectors drawn.\n\n' +
				fig({ grid: true, items: [{ type: 'vector', to: [3, 1], label: '$\\vec a$' }, { type: 'vector', to: [1, 2], label: '$\\vec b$' }] }),
			['$5$', '$\\langle 3,2\\rangle$', '$7$', '$\\sqrt{50}$'],
			'0',
			'Read the components off the grid: $\\vec a=\\langle 3,1\\rangle$, $\\vec b=\\langle 1,2\\rangle$, so $3\\cdot1 + 1\\cdot2 = 5$. A dot product is a number, not $\\langle 3,2\\rangle$; $\\sqrt{50}$ is $|\\vec a||\\vec b|$, which forgets the $\\cos\\theta$.',
			0
		],
		['mcq', 'The scalar projection of $\\mathbf b=\\langle 3,4,0\\rangle$ onto $\\mathbf a=\\langle 1,0,0\\rangle$ is', ['$3$', '$4$', '$5$', '$\\langle 3,0,0\\rangle$'], '0', '$\\mathbf a\\cdot\\mathbf b/|\\mathbf a| = 3$. The vector $\\langle 3,0,0\\rangle$ is the vector projection, not the scalar one.', 2]
	],
	cross: [
		['mcq', '$\\mathbf a\\times\\mathbf b$ is', ['orthogonal to both $\\mathbf a$ and $\\mathbf b$', 'parallel to $\\mathbf a$', 'a number', 'in the plane of $\\mathbf a$ and $\\mathbf b$'], '0', 'That is what the cross product is built for; its direction follows the right-hand rule.', 0],
		['mcq', '$\\langle 1,0,0\\rangle\\times\\langle 0,1,0\\rangle =$', ['$\\langle 0,0,1\\rangle$', '$\\langle 0,0,-1\\rangle$', '$0$', '$\\langle 1,1,0\\rangle$'], '0', '$\\mathbf i\\times\\mathbf j=\\mathbf k$; swapping the order gives $-\\mathbf k$.', 0],
		['mcq', 'Area of the parallelogram spanned by $\\langle 2,0,0\\rangle$ and $\\langle 1,3,0\\rangle$?', ['$6$', '$3$', '$2$', '$\\langle 0,0,6\\rangle$'], '0', 'The cross product is $\\langle 0,0,6\\rangle$, length 6.', 1]
	],
	planes: [
		['mcq', 'A normal vector to the plane $2x - y + 3z = 7$ is', ['$\\langle 2,-1,3\\rangle$', '$\\langle 2,1,3\\rangle$', '$\\langle 7,7,7\\rangle$', '$\\langle -1,3,7\\rangle$'], '0', 'Read the coefficients of $x$, $y$, $z$.', 0],
		['mcq', 'The plane through $(1,0,2)$ with normal $\\langle 1,1,1\\rangle$ is', ['$x+y+z=3$', '$x+y+z=0$', '$x+2z=1$', '$x+y+z=1$'], '0', '$1(x-1)+1(y-0)+1(z-2)=0$, so $x+y+z=3$.', 0],
		['mcq', 'Distance from the origin to the plane $2x+y+2z=9$?', ['$3$', '$9$', '$1$', '$9/5$'], '0', '$|{-9}|/\\sqrt{4+1+4} = 9/3 = 3$.', 2]
	],
	curves: [
		['mcq', 'If $\\mathbf r(t)=\\langle t^2, \\sin t, e^t\\rangle$, then $\\mathbf r\'(t)=$', ['$\\langle 2t,\\cos t, e^t\\rangle$', '$\\langle t, -\\cos t, e^t\\rangle$', '$\\langle 2t, \\sin t, e^t\\rangle$', '$2t+\\cos t+e^t$'], '0', 'Differentiate each component; the result is still a vector.', 0],
		['mcq', 'Arc length of $\\mathbf r(t)=\\langle 3t,4t\\rangle$ for $0\\le t\\le 2$?', ['$10$', '$5$', '$14$', '$7$'], '0', '$|\\mathbf r\'(t)| = 5$ over an interval of length 2.', 1],
		['mcq', 'The unit tangent of $\\mathbf r(t)=\\langle \\cos t,\\sin t, t\\rangle$ is', ['$\\tfrac{1}{\\sqrt2}\\langle -\\sin t,\\cos t,1\\rangle$', '$\\langle -\\sin t,\\cos t,1\\rangle$', '$\\langle \\cos t,\\sin t,0\\rangle$', '$\\tfrac12\\langle -\\sin t,\\cos t,1\\rangle$'], '0', '$\\mathbf r\'=\\langle -\\sin t,\\cos t,1\\rangle$ has length $\\sqrt2$; divide by it.', 2]
	],
	multi: [
		['mcq', 'The level curves of $f(x,y)=x^2+y^2$ are', ['circles centred at the origin', 'parallel lines', 'parabolas', 'hyperbolas'], '0', '$x^2+y^2=k$ is a circle of radius $\\sqrt k$.', 0],
		['mcq', 'If $f\\to L$ along every straight line through the origin, then $\\lim_{(x,y)\\to(0,0)} f$', ['may still not exist', 'equals $L$', 'equals $0$', 'exists but may differ from $L$'], '0', 'Lines are not enough: $\\dfrac{x^2y}{x^4+y^2}$ is 0 along every line but $\\tfrac12$ along $y=x^2$.', 1],
		['mcq', 'Along $y=mx$, $\\dfrac{xy}{x^2+y^2}$ tends to', ['$\\dfrac{m}{1+m^2}$', '$0$', '$m$', '$1$'], '0', 'Substitute: $\\dfrac{mx^2}{x^2(1+m^2)}$. It depends on $m$, so the limit does not exist.', 1]
	],
	partials: [
		['mcq', 'For $f(x,y)=x^2y+\\sin y$, $f_x=$', ['$2xy$', '$x^2+\\cos y$', '$2xy+\\cos y$', '$x^2$'], '0', 'Hold $y$ fixed: $\\sin y$ is a constant.', 0],
		['mcq', 'For $f(x,y)=x^2+3xy$, compute $f_y(2,1)$.', ['$6$', '$7$', '$10$', '$3$'], '0', '$f_y = 3x$, so $f_y(2,1)=6$.', 0],
		['mcq', 'Using the linearization of $f(x,y)=\\sqrt{x^2+y^2}$ at $(3,4)$, $f(3.1,3.9)\\approx$', ['$4.98$', '$5.02$', '$5$', '$4.9$'], '0', '$L = 5 + \\tfrac35(0.1) + \\tfrac45(-0.1) = 4.98$.', 2]
	],
	gradient: [
		['mcq', '$\\nabla f$ for $f(x,y)=x^2+y^2$ is', ['$\\langle 2x,2y\\rangle$', '$2x+2y$', '$\\langle x^2,y^2\\rangle$', '$\\langle 2,2\\rangle$'], '0', 'The gradient collects the partial derivatives into a vector.', 1],
		['mcq', 'Directional derivative of $f(x,y)=x^2+y^2$ at $(1,2)$ in the direction of $\\langle 3,4\\rangle$?', ['$4.4$', '$22$', '$\\sqrt{20}$', '$2.2$'], '0', '$\\nabla f(1,2)=\\langle 2,4\\rangle$, unit direction $\\langle 0.6,0.8\\rangle$: $1.2+3.2=4.4$.', 1],
		['mcq', 'If $z=f(x,y)$ with $x=s^2$ and $y=st$, then $\\partial z/\\partial t=$', ['$s\\,f_y$', '$2s\\,f_x + t\\,f_y$', '$t\\,f_y$', '$s\\,f_x$'], '0', 'Only $y$ depends on $t$, and $\\partial y/\\partial t = s$.', 0]
	],
	extrema: [
		['mcq', 'At a critical point with $D=f_{xx}f_{yy}-f_{xy}^2<0$, $f$ has', ['a saddle point', 'a local minimum', 'a local maximum', 'no conclusion'], '0', 'A negative discriminant means the surface curves up one way and down another.', 0],
		['mcq', '$f(x,y)=x^2+y^2-2x$ has a critical point at $(1,0)$. It is', ['a local minimum', 'a local maximum', 'a saddle point', 'not a critical point'], '0', '$D = 2\\cdot2 - 0 = 4 > 0$ and $f_{xx}=2>0$.', 0],
		['mcq', 'Maximize $f=xy$ subject to $x+y=10$. The maximum value?', ['$25$', '$5$', '$50$', '$100$'], '0', '$\\nabla f=\\lambda\\nabla g$ gives $y=x$, so $x=y=5$ and $f=25$.', 1]
	],
	double: [
		['mcq', '$\\int_0^1\\!\\int_0^2 1\\,dy\\,dx$ is the area of', ['a 1 by 2 rectangle', 'a unit disk', 'a triangle', 'a 2 by 2 square'], '0', 'Integrating 1 over a region gives its area.', 0],
		['mcq', '$\\int_0^1\\!\\int_0^2 xy\\,dy\\,dx =$', ['$1$', '$2$', '$\\tfrac12$', '$4$'], '0', 'Inner: $\\int_0^2 xy\\,dy = 2x$. Outer: $\\int_0^1 2x\\,dx = 1$.', 0],
		['mcq', 'In polar coordinates, $dA=$', ['$r\\,dr\\,d\\theta$', '$dr\\,d\\theta$', '$r^2\\,dr\\,d\\theta$', '$\\theta\\,dr\\,d\\theta$'], '0', 'A polar patch is about $r\\,\\Delta\\theta$ by $\\Delta r$.', 1]
	],
	triple: [
		['mcq', 'Which coordinates fit the ball $x^2+y^2+z^2\\le 4$ best?', ['spherical', 'cylindrical', 'rectangular', 'polar'], '0', 'The region is $\\rho\\le 2$: one bound in spherical coordinates.', 0],
		['mcq', 'In spherical coordinates, $dV=$', ['$\\rho^2\\sin\\varphi\\,d\\rho\\,d\\varphi\\,d\\theta$', '$\\rho\\,d\\rho\\,d\\varphi\\,d\\theta$', '$\\rho^2\\,d\\rho\\,d\\varphi\\,d\\theta$', '$r\\,dr\\,d\\theta\\,dz$'], '0', 'The last one is cylindrical; spherical needs $\\rho^2\\sin\\varphi$.', 1],
		['mcq', 'The volume of a ball of radius 3, divided by $\\pi$?', ['$36$', '$27$', '$12$', '$108$'], '0', '$\\tfrac43\\pi\\cdot 27 = 36\\pi$.', 1]
	],
	line: [
		['mcq', '$\\int_C \\nabla f\\cdot d\\mathbf r$ depends on', ['only the endpoints of $C$', 'the length of $C$', 'the whole path $C$', 'the direction only at the start'], '0', 'The fundamental theorem for line integrals: $f(\\text{end}) - f(\\text{start})$.', 1],
		['mcq', '$\\mathbf F=\\langle 2xy, x^2\\rangle$ is conservative with potential', ['$x^2y$', '$xy^2$', '$2x^2y$', '$x^2+y^2$'], '0', '$\\partial_x(x^2y)=2xy$ and $\\partial_y(x^2y)=x^2$.', 1],
		['mcq', 'By Green’s theorem, $\\oint_C x\\,dy$ around the unit square, counterclockwise, equals', ['$1$', '$0$', '$-1$', '$4$'], '0', '$\\oint x\\,dy = \\iint 1\\,dA$, the area.', 2]
	],
	curl: [
		['mcq', '$\\operatorname{div}\\langle P,Q,R\\rangle=$', ['$P_x+Q_y+R_z$', '$\\langle P_x,Q_y,R_z\\rangle$', '$\\nabla\\times\\mathbf F$', '$PQR$'], '0', 'Divergence is a number at each point: the sum of the matching partials.', 0],
		['mcq', '$\\operatorname{div}\\langle x^2, yz, z\\rangle$ at $(1,1,1)$?', ['$4$', '$3$', '$\\langle 2,1,1\\rangle$', '$5$'], '0', '$2x + z + 1 = 4$.', 0],
		['mcq', 'A field with zero curl everywhere on $\\mathbb R^3$ is', ['conservative', 'incompressible', 'constant', 'zero'], '0', 'On all of $\\mathbb R^3$, curl-free means it has a potential.', 1]
	],
	div: [
		['mcq', 'The divergence theorem turns the flux through a closed surface into', ['a triple integral of the divergence', 'a line integral of the curl', 'a double integral of the curl', 'a single integral'], '0', '$\\iint_S \\mathbf F\\cdot d\\mathbf S = \\iiint_E \\operatorname{div}\\mathbf F\\,dV$.', 0],
		['mcq', 'Flux of $\\mathbf F=\\langle x,y,z\\rangle$ out of the unit cube $[0,1]^3$?', ['$3$', '$1$', '$0$', '$6$'], '0', '$\\operatorname{div}\\mathbf F = 3$ over a volume of 1.', 0],
		['mcq', 'The divergence theorem helps most when the surface is', ['closed and the divergence is simple', 'open with a boundary curve', 'a single flat disk', 'not orientable'], '0', 'It needs a closed surface; it pays off when $\\operatorname{div}\\mathbf F$ is easy to integrate.', 1]
	]
};
const TIERS: PrimingTier[] = ['recall', 'core', 'stretch'];

/** The bank for one unit, if the writer has MATH 251 questions for it (matched by title, as a fresh plant keeps it). */
function bankFor(u: Unit): BankQuestion[] {
	const k = UNITS.findIndex((s) => s.title === u.title);
	const seeds = k >= 0 ? BANK[UNITS[k].key] : undefined;
	if (!seeds) return [];
	return seeds.map(([kind, prompt, choices, , explanation, objective], ti) => {
		const tier = TIERS[ti];
		// rotate the right answer (written first) to a fixed, varied place
		const r = (k + ti * 2) % choices.length;
		const out = [...choices.slice(choices.length - r), ...choices.slice(0, choices.length - r)];
		const ans = String(r);
		return {
			id: `pq_${u.id}_${tier}`,
			unitId: u.id,
			tier,
			kind,
			prompt,
			choices: out,
			answer: ans,
			tolerance: 0.01,
			explanation,
			objective: u.objectives[objective] ?? u.objectives[0] ?? u.title
		};
	});
}

/** What MATH 251's priming session a week ago found for the units not yet mastered. */
const SEED_PRIORS: Record<string, Omit<Prior, 'at'>> = {
	partials: { level: 'partial', source: 'asked', missedObjectives: ['Use the linearization to estimate values'] },
	gradient: { level: 'known', source: 'asked', missedObjectives: [] },
	extrema: { level: 'new', source: 'asked', missedObjectives: [] },
	double: { level: 'known', source: 'asked', missedObjectives: [] },
	triple: { level: 'partial', source: 'asked', missedObjectives: ['Use $dV=\\rho^2\\sin\\varphi\\,d\\rho\\,d\\varphi\\,d\\theta$'] },
	line: { level: 'new', source: 'inferred', missedObjectives: [] },
	curl: { level: 'partial', source: 'selfRated', missedObjectives: [] },
	div: { level: 'new', source: 'unreached', missedObjectives: [] }
};

type Db = {
	agent: AgentInfo;
	courses: Course[];
	folders: Folder[];
	sources: Source[];
	units: Unit[];
	prereqs: Prereq[];
	cards: Card[];
	chats: Chat[];
	messages: ChatMessage[];
	quizzes: Quiz[];
	logs: ReviewLog[];
	checkpoints: { unitId: string; score: number; passed: boolean; at: number }[];
	/** Units whose priming questions are written, per course. */
	banked: Map<string, Set<string>>;
	/** Cards seeded as known by priming and not reviewed since: reset if Prove it fails. */
	seeded: Set<string>;
	/** When each course's map was last built (a builder's reply), as the server keeps it. */
	mapBuilt: Map<string, number>;
};

/** The demo's homework photo (a learner's picture in the Tutor chat): a ruled page with a problem written on it. */
const DEMO_RULES = Array.from({ length: 14 }, (_, i) => `<line x1="0" x2="900" y1="${70 + i * 42}" y2="${70 + i * 42}" stroke="#b9cde0" stroke-width="2"/>`).join('');
const DEMO_PICTURE = `data:image/svg+xml,${encodeURIComponent(
	`<svg xmlns="http://www.w3.org/2000/svg" width="900" height="640" viewBox="0 0 900 640"><rect width="900" height="640" fill="#f7f3e8"/>${DEMO_RULES}<line x1="96" x2="96" y1="0" y2="640" stroke="#e3a2a2" stroke-width="2"/><g font-family="'Patrick Hand','Comic Sans MS',cursive" fill="#27324a" font-size="34"><text x="120" y="104">HW 14.3  #21</text><text x="120" y="188">Find f_x and f_y for</text><text x="160" y="272">f(x, y) = x² y + sin y</text><text x="120" y="356">f_x = 2xy</text><text x="120" y="440">f_y = x² + cos y   ← ?</text></g></svg>`
)}`;

function seed(): Db {
	const t = now();
	const today = startOfToday(t);
	const course: Course = {
		id: 'math251',
		title: 'MATH 251',
		subject: 'Calculus III, Engineering Mathematics',
		examAt: today + 11 * DAY + 8 * HOUR,
		examLabel: 'Final exam',
		settings: clone(SETTINGS),
		createdAt: t - 22 * DAY,
		origin: null,
		// published three days ago; the map has changed since, so "Publish update" shows
		share: {
			shareId: MATH_SHARE,
			url: `${SHARE_BASE}/s/${MATH_SHARE}`,
			revision: 2,
			publishedAt: t - 3 * DAY - 4 * HOUR,
			options: {
				unitIds: [],
				includeQuizzes: true,
				includeSources: false,
				includeChats: false,
				includeExamDate: true,
				author: 'Michael',
				note: 'Chapters 12–16 for the Fall 26 final, the way Prof. Lee teaches them.'
			},
			stale: true
		},
		// primed a week ago; Prove it is waiting for the two units marked known
		priming: 'done',
		visibility: 'friends'
	};
	const other: Course = {
		id: 'phys206',
		title: 'PHYS 206',
		subject: 'Newtonian mechanics for engineers',
		examAt: today + 17 * DAY + 13 * HOUR,
		examLabel: 'Final exam',
		// in its own colours, so Home and the course show a course's look
		settings: { ...clone(SETTINGS), look: 'tide' },
		createdAt: t - 30 * DAY,
		origin: null,
		// published for a study group a while ago and kept to himself since
		share: {
			shareId: 'p5hy2d6kvn',
			url: `${SHARE_BASE}/s/p5hy2d6kvn`,
			revision: 1,
			publishedAt: t - 20 * DAY,
			options: { unitIds: [], includeQuizzes: true, includeSources: false, includeChats: false, includeExamDate: true, author: 'Zachary', note: '' },
			stale: false
		},
		priming: 'notStarted',
		visibility: 'private'
	};
	// imported from Priya's link five days ago; she has since published revision 4
	const ecen: Course = {
		id: 'ecen214',
		title: 'ECEN 214',
		subject: 'Electrical circuit theory',
		examAt: today + 14 * DAY + 15 * HOUR,
		examLabel: 'Final exam',
		settings: clone(SETTINGS),
		createdAt: t - 5 * DAY,
		origin: { shareId: ECEN_SHARE, url: `${SHARE_BASE}/s/${ECEN_SHARE}`, author: 'Priya', revision: 3, importedAt: t - 5 * DAY },
		share: null,
		// imported before priming existed and studied a little since: never primed, so the map's button, its offer
		// ("You've started some of this") and Begin all lead to finding what you know for the rest
		priming: 'notStarted',
		visibility: 'private'
	};
	const ecenParts = plant(ecen.id, ECEN_UNITS, ECEN_EDGES, t - 5 * DAY);
	// started "Dependent sources" (so it is kept when the update drops it) and rewrote one KCL card (a kept edit)
	ecenParts.units.find((u) => u.id === 'u_ecen214_dependent')!.startedAt = t - 2 * DAY;
	ecenParts.units.find((u) => u.id === 'u_ecen214_kcl')!.startedAt = t - 3 * DAY;
	const edited = ecenParts.cards.find((c) => c.id === 'c_ecen214_kcl_1')!;
	edited.explanation = 'Same current through both resistors; the bigger resistor takes the bigger share of the voltage.';
	// made before priming existed: a full map, nothing reviewed, never primed (like a real library upgraded in place)
	const fresh: Course = {
		id: 'math253',
		title: 'MATH 253',
		subject: 'Engineering Mathematics III',
		examAt: today + 16 * DAY + 10 * HOUR,
		examLabel: 'Final exam',
		settings: clone(SETTINGS),
		createdAt: t - 2 * DAY,
		origin: null,
		share: null,
		priming: 'notStarted',
		visibility: 'private'
	};
	const freshParts = plant(fresh.id, UNITS, EDGES, t - 2 * DAY);
	// MATH 151: the final is tomorrow at 8:00
	const calc: Course = {
		id: 'math151',
		title: 'MATH 151',
		subject: 'Engineering Mathematics I',
		examAt: today + DAY + 8 * HOUR,
		examLabel: 'Final exam',
		settings: clone(SETTINGS),
		createdAt: t - 40 * DAY,
		origin: null,
		share: {
			shareId: 'c7nk8w3mrt',
			url: `${SHARE_BASE}/s/c7nk8w3mrt`,
			revision: 4,
			publishedAt: t - 12 * DAY,
			options: { unitIds: [], includeQuizzes: true, includeSources: false, includeChats: false, includeExamDate: true, author: 'Zachary', note: 'Everything through the FTC.' },
			stale: false
		},
		priming: 'done',
		visibility: 'public'
	};
	const calcParts = plant(calc.id, CALC_UNITS, CALC_EDGES, t - 40 * DAY);
	const calcUnit = (k: string) => calcParts.units.find((u) => u.id === `u_${calc.id}_${k}`)!;
	calcUnit('defn').startedAt = t - 25 * DAY;
	calcUnit('defn').masteredAt = t - 20 * DAY;
	calcUnit('continuity').prior = { level: 'known', source: 'asked', missedObjectives: [], at: t - 9 * DAY };
	calcUnit('limits').prior = { level: 'partial', source: 'asked', missedObjectives: ['One-sided limits'], at: t - 9 * DAY };
	const sources: Source[] = [
		['MATH251-Fall26-syllabus.pdf', 'syllabus', 182_000],
		['Stewart-Calculus-9e-ch12-16.pdf', 'textbook', 24_800_000],
		['Lecture slides 18–24.pdf', 'slides', 6_200_000],
		['Final-2024.pdf', 'pastExam', 410_000],
		['Lecture notes, partial derivatives.md', 'notes', DEMO_NOTES.length]
	].map(([name, kind, bytes], i) => ({
		id: `src${i}`,
		courseId: course.id,
		name: name as string,
		kind: kind as Source['kind'],
		path: `/home/learner/.local/share/cram/courses/math251/sources/${name}`,
		bytes: bytes as number,
		addedAt: t - 22 * DAY + i * MIN
	}));
	const byKey = new Map<string, string>();
	const units: Unit[] = UNITS.map((s, i) => {
		const uid = `u_${s.key}`;
		byKey.set(s.key, uid);
		return {
			id: uid,
			courseId: course.id,
			title: s.title,
			summary: s.summary,
			objectives: s.objectives,
			estMinutes: s.est,
			weight: s.weight,
			sourceRefs: [{ sourceId: 'src1', locator: s.locator }],
			module: s.module,
			pos: null,
			testedOut: false,
			masteredAt: s.mastered === null ? null : t - s.mastered * DAY,
			startedAt: s.started === null ? null : t - s.started * DAY,
			prior: SEED_PRIORS[s.key] ? { ...SEED_PRIORS[s.key], at: t - 7 * DAY } : null,
			createdAt: t - 22 * DAY + i * 1000
		};
	});
	const prereqs = EDGES.map(([a, b]) => ({ from: byKey.get(a)!, to: byKey.get(b)! }));
	const cards: Card[] = [];
	UNITS.forEach((s, ui) => {
		s.cards.forEach(([kind, front, back, explanation], ci) => {
			const learned = s.mastered !== null;
			const ageDays = s.started ?? 0;
			const stability = learned ? 3 + ((ui * 7 + ci * 3) % 9) : 0.8;
			// "planes" fades: reviewed long ago with short stability
			const lastReview = learned ? t - (s.key === 'planes' ? 9 * DAY : Math.min(ageDays, 2 + ((ui + ci) % 5)) * DAY) : s.started !== null && ci === 0 ? t - DAY : null;
			const phase = lastReview === null ? 'new' : 'review';
			const st = s.key === 'planes' ? 2.2 : stability;
			const mem: Memory = {
				phase,
				stability: phase === 'new' ? 0 : st,
				difficulty: phase === 'new' ? 0 : 4 + ((ci + ui) % 4),
				due: phase === 'new' ? t : (lastReview ?? t) + Math.round(st * 0.9) * DAY - (ui % 3 === 0 ? 2 * DAY : 0),
				lastReview,
				reps: phase === 'new' ? 0 : 3 + (ci % 3),
				lapses: ci === 1 && ui === 2 ? 2 : 0
			};
			cards.push({
				id: `c_${s.key}_${ci}`,
				unitId: byKey.get(s.key)!,
				kind,
				front,
				back,
				explanation,
				hint: '',
				sourceLocator: s.locator,
				provenance: DEMO_QUOTES[`${s.key}_${ci}`] ?? null,
				memory: mem,
				suspended: false,
				leech: false,
				origin: 'agent',
				createdAt: t - (s.started ?? 0) * DAY
			});
		});
	});

	const builder: Chat = {
		id: 'chat_builder',
		courseId: course.id,
		title: 'Built the map',
		role: 'builder',
		unitIds: [],
		parentId: null,
		excerpt: '',
		branchMessageId: null,
		effort: 'normal',
		style: null,
		strictness: null,
		status: 'idle',
		error: '',
		createdAt: t - 22 * DAY,
		updatedAt: t - 22 * DAY
	};
	const tutor: Chat = {
		id: 'chat_tutor',
		courseId: course.id,
		title: 'Partial derivatives',
		role: 'tutor',
		unitIds: ['u_partials'],
		parentId: null,
		excerpt: '',
		branchMessageId: null,
		effort: 'normal',
		style: null,
		strictness: null,
		status: 'asking',
		error: '',
		createdAt: t - 2 * DAY,
		updatedAt: t - 20 * MIN
	};
	const branch: Chat = {
		id: 'chat_branch',
		courseId: course.id,
		title: 'Why hold y fixed?',
		role: 'tutor',
		unitIds: ['u_partials'],
		parentId: 'chat_tutor',
		excerpt: 'hold $y$ fixed and differentiate in $x$ alone',
		branchMessageId: 'm_t2',
		effort: 'extraHigh',
		style: null,
		strictness: null,
		status: 'idle',
		error: '',
		createdAt: t - 40 * MIN,
		updatedAt: t - 35 * MIN
	};
	const lessonChat: Chat = {
		id: 'chat_lesson',
		courseId: course.id,
		title: 'Learning Vectors and the dot product',
		role: 'tutor',
		unitIds: ['u_vec'],
		parentId: null,
		excerpt: '',
		branchMessageId: null,
		effort: 'normal',
		style: null,
		strictness: null,
		status: 'asking',
		error: '',
		createdAt: t - 12 * MIN,
		updatedAt: t - 2 * MIN
	};
	const step = (sid: string, s: Omit<LessonStep, 'id' | 'awaits' | 'response'>, response: LessonStep['response'] = null): LessonStep => ({
		id: sid,
		awaits: true,
		response,
		...s
	});
	const figuresChat: Chat = {
		...lessonChat,
		id: 'chat_figures',
		title: 'Derivatives as slopes',
		status: 'asking',
		createdAt: t - 9 * MIN,
		updatedAt: t - MIN
	};
	const m = (mid: string, chatId: string, author: ChatMessage['author'], text: string, ago: number, extra: Partial<ChatMessage> = {}): ChatMessage => ({
		id: mid,
		chatId,
		author,
		text,
		tool: null,
		widget: null,
		at: t - ago,
		entryId: `e_${mid}`,
		...extra
	});
	const messages: ChatMessage[] = [
		m('m_b0', 'chat_builder', 'learner', 'Only chapters 12–16 are on the final.', 22 * DAY),
		m('m_b1', 'chat_builder', 'system', '', 22 * DAY - MIN, { tool: { name: 'read', summary: 'Read the syllabus and Stewart ch. 12–16', ok: true } }),
		m('m_b2', 'chat_builder', 'system', '', 22 * DAY - 2 * MIN, { tool: { name: 'create_units', summary: 'Created 13 units in 5 modules with 15 prerequisites', ok: true } }),
		m(
			'm_b3',
			'chat_builder',
			'agent',
			'The map follows the syllabus: **vectors** first, then **vector functions**, **partial derivatives**, **multiple integrals**, and the **vector calculus** theorems at the end. The 2024 final leans hard on Lagrange multipliers and the divergence theorem, so those carry weight 3.\n\n```mermaid\ngraph LR\n  V[Vectors] --> P[Partials] --> G[Gradient] --> L[Line integrals]\n  P --> D[Double integrals] --> L\n```',
			22 * DAY - 3 * MIN
		),
		m('m_t0', 'chat_tutor', 'learner', 'Let’s learn partial derivatives. This one’s from my homework.', 2 * DAY, { images: [{ name: 'm_t0-1.png', mime: 'image/png' }] }),
		m(
			'm_t1',
			'chat_tutor',
			'agent',
			'Before I explain anything, a prediction. Take $f(x,y) = x^2y + \\sin y$.',
			2 * DAY - MIN,
			{
				widget: {
					id: 'w_pred',
					kind: 'predict',
					prompt: 'What do you think $\\partial f/\\partial x$ is?',
					choices: ['$2xy$', '$2xy + \\cos y$', '$x^2 + \\cos y$', '$2x$'],
					askConfidence: true,
					askThinking: true,
					reply: { answer: '$2xy$', confidence: 'unsure', sure: 5, thinking: 'Treat y like a number, so sin y disappears?', correct: true },
					answer: 0,
					explanation: 'Hold $y$ fixed: $\\sin y$ is a constant, so it vanishes, and $x^2y$ gives $2xy$.'
				}
			}
		),
		m(
			'm_t2',
			'chat_tutor',
			'agent',
			'Right, and your thinking is exactly the move: to get $f_x$ you **hold $y$ fixed and differentiate in $x$ alone**. So $\\sin y$ is a constant and vanishes, and $x^2y$ gives $2xy$.\n\nGeometrically, $f_x(a,b)$ is the slope of the curve you get by slicing the surface with the plane $y=b$:\n\n$$f_x(a,b) = \\lim_{h\\to 0}\\frac{f(a+h,b)-f(a,b)}{h}$$',
			2 * DAY - 3 * MIN
		),
		m('m_t3', 'chat_tutor', 'system', '', 2 * DAY - 4 * MIN, { tool: { name: 'add_cards', summary: 'Added 3 cards to Partial derivatives', ok: true } }),
		m('m_t4', 'chat_tutor', 'agent', 'Now one for you, no hints.', 20 * MIN, {
			widget: {
				id: 'w_choice',
				kind: 'choice',
				prompt: 'For $g(x,y) = e^{xy}$, which is $g_y$?',
				choices: ['$e^{xy}$', '$xe^{xy}$', '$ye^{xy}$', '$xy\\,e^{xy-1}$'],
				askConfidence: true,
				askThinking: true,
				reply: null
			}
		}),
		m('m_r0', 'chat_branch', 'learner', '> hold $y$ fixed and differentiate in $x$ alone\n\nWhy is it allowed to just freeze $y$?', 40 * MIN),
		m(
			'm_r1',
			'chat_branch',
			'agent',
			'Because $f_x$ is *defined* that way: it asks how $f$ changes when only $x$ moves. Freezing $y=b$ turns $f$ into a one-variable function $g(x) = f(x,b)$, and $f_x(a,b) = g\'(a)$.',
			38 * MIN
		),
		m('m_l0', 'chat_lesson', 'learner', 'I forgot how to do projections.', 12 * MIN),
		m('m_l1', 'chat_lesson', 'agent', '', 11 * MIN, {
			entryId: '',
			outline: {
				current: 1,
				steps: [
					{ title: 'The dot product', objective: 'Compute $\\vec a\\cdot\\vec b$ and read the angle from it', minutes: 5 },
					{ title: 'Projecting onto a vector', objective: 'Find $\\operatorname{proj}_{\\vec b}\\vec a$', minutes: 8 },
					{ title: 'Work along a direction', objective: 'Use a projection to find work done by a force', minutes: 6 }
				]
			}
		}),
		m('m_l2', 'chat_lesson', 'agent', '', 10 * MIN, {
			entryId: '',
			lesson: step(
				'l_dot',
				{
					title: 'The dot product measures how aligned two vectors are',
					explanation:
						'Multiply matching components and add: $\\vec a\\cdot\\vec b = a_1b_1 + a_2b_2$. The same number is $|\\vec a||\\vec b|\\cos\\theta$, so it is large when the vectors point the same way, zero when they are perpendicular, and negative when they point apart (Stewart §12.3, p. 808).',
					picture: fig({
						grid: true,
						items: [
							{ type: 'vector', to: [3, 4], label: '$\\vec a = \\langle 3, 4\\rangle$' },
							{ type: 'vector', to: [2, 1], label: '$\\vec b = \\langle 2, 1\\rangle$' },
							{ type: 'angle', at: [0, 0], from: [2, 1], to: [3, 4], label: '$\\theta$' }
						],
						caption: 'The smaller $\\theta$, the larger $\\vec a\\cdot\\vec b$ for the same lengths.'
					}),
					workedExample: [
						{ step: '$\\vec a = \\langle 3, 4\\rangle$, $\\vec b = \\langle 2, 1\\rangle$', why: 'Write both in components.' },
						{ step: '$\\vec a\\cdot\\vec b = 3\\cdot2 + 4\\cdot1 = 10$', why: 'Multiply matching components, then add.' },
						{ step: '$\\cos\\theta = \\dfrac{10}{5\\sqrt5} \\approx 0.894$, so $\\theta \\approx 26.6^\\circ$', why: 'Divide by the lengths $|\\vec a| = 5$ and $|\\vec b| = \\sqrt5$.' }
					],
					objective: 'Compute a dot product and the angle it gives',
					outlineStep: 0
				},
				{ choice: 'gotIt', text: '' }
			)
		}),
		m('m_l3', 'chat_lesson', 'agent', '', 7 * MIN, {
			entryId: '',
			lesson: step(
				'l_proj',
				{
					title: 'Projecting $\\vec a$ onto $\\vec b$: the shadow of $\\vec a$',
					explanation:
						'The projection keeps only the part of $\\vec a$ that points along $\\vec b$:\n\n$$\\operatorname{proj}_{\\vec b}\\vec a = \\frac{\\vec a\\cdot\\vec b}{|\\vec b|^2}\\,\\vec b$$\n\nThe fraction is a plain number: how many copies of $\\vec b$ the shadow is.',
					picture: '```mermaid\ngraph LR\n  A["a"] -- "drop straight down onto b" --> P["proj_b a"]\n  P -- "lies along" --> B["b"]\n```',
					workedExample: [
						{ step: '$\\vec a = \\langle 3, 4\\rangle$, $\\vec b = \\langle 2, 0\\rangle$', why: 'The floor is the $x$-axis.' },
						{ step: '$\\vec a\\cdot\\vec b = 6$, $|\\vec b|^2 = 4$', why: 'The two numbers the formula needs.' },
						{ step: '$\\operatorname{proj}_{\\vec b}\\vec a = \\tfrac64\\langle 2,0\\rangle = \\langle 3, 0\\rangle$', why: 'Scale $\\vec b$ by $6/4$: the shadow is the $x$-part of $\\vec a$, as it should be.' }
					],
					objective: 'Find the projection of one vector onto another',
					outlineStep: 1
				},
				{ choice: 'anotherExample', text: '' }
			)
		}),
		m('m_l4', 'chat_lesson', 'agent', '', 2 * MIN, {
			entryId: '',
			lesson: step('l_proj2', {
				title: 'Another one: onto a slanted vector',
				explanation: 'Same recipe when $\\vec b$ is not along an axis. Dividing by $|\\vec b|^2$ is what makes the length of $\\vec b$ not matter.',
				picture: fig({
					grid: true,
					items: [
						{ type: 'line', through: [[0, 0], [1, 1]], color: 'muted', dashed: true },
						{ type: 'vector', to: [1, 3], label: '$\\vec a$' },
						{ type: 'vector', to: [1, 1], label: '$\\vec b$' },
						{ type: 'vector', to: [2, 2], color: 'accent', label: '$\\operatorname{proj}_{\\vec b}\\vec a$' },
						{ type: 'segment', from: [1, 3], to: [2, 2], color: 'muted', dashed: true },
						{ type: 'angle', at: [2, 2], from: [1, 3], to: [0, 0] }
					]
				}),
				workedExample: [
					{ step: '$\\vec a = \\langle 1, 3\\rangle$, $\\vec b = \\langle 1, 1\\rangle$', why: 'A slanted $\\vec b$ this time.' },
					{ step: '$\\vec a\\cdot\\vec b = 1 + 3 = 4$', why: 'Matching components, added.' },
					{ step: '$|\\vec b|^2 = 1^2 + 1^2 = 2$', why: 'Squared length, so no square root is needed.' },
					{ step: '$\\operatorname{proj}_{\\vec b}\\vec a = \\tfrac42\\langle1,1\\rangle = \\langle 2, 2\\rangle$', why: 'Two copies of $\\vec b$.' }
				],
				objective: 'Find the projection of one vector onto another',
				outlineStep: 1
			})
		}),
		m('m_f0', 'chat_figures', 'learner', 'Why is the derivative the slope of the tangent line?', 9 * MIN),
		m(
			'm_f1',
			'chat_figures',
			'agent',
			'Take $f(x) = x^2$ at $x = 1$. The secant through $x = 1$ and $x = 1 + h$ has slope $\\frac{f(1+h) - f(1)}{h} = 2 + h$. Drag $h$ toward $0$:\n\n' +
				fig({
					x: [-0.5, 2.8],
					y: [-0.5, 6],
					items: [
						{ type: 'function', fn: 'x^2', label: '$y = x^2$' },
						{ type: 'tangent', fn: 'x^2', at: 1, color: 'accent', dashed: true, label: 'tangent, slope $2$' },
						{ type: 'secant', fn: 'x^2', at: [1, '1 + h'], color: 'a3', label: 'slope $2 + h$' }
					],
					sliders: [{ name: 'h', min: 0.02, max: 1.5, step: 0.01, value: 1, label: '$h$' }]
				}) +
				"\n\nAs $h \\to 0$ the secant turns into the tangent, and its slope $2 + h$ into $f'(1) = 2$.",
			8 * MIN
		),
		m('m_f2', 'chat_figures', 'agent', '', 7 * MIN, {
			entryId: '',
			lesson: step(
				'l_tan',
				{
					title: 'The derivative is the slope of the tangent',
					explanation: "$$f'(a) = \\lim_{h\\to 0}\\frac{f(a+h)-f(a)}{h}$$\n\nThe tangent line at $a$ is $y = f(a) + f'(a)(x - a)$ (Stewart §2.7, p. 143).",
					picture: fig({
						x: [-1, 3],
						items: [
							{ type: 'function', fn: 'x^2', label: '$y = x^2$' },
							{ type: 'tangent', fn: 'x^2', at: 1, label: 'slope $2$ at $x = 1$' },
							{ type: 'point', at: [1, 1], label: '$(1, 1)$' }
						],
						caption: 'The tangent at $(1, 1)$: $y = 1 + 2(x - 1) = 2x - 1$.'
					}),
					workedExample: [
						{ step: '$f(1+h) = 1 + 2h + h^2$', why: 'Expand it fully.' },
						{ step: '$\\frac{f(1+h) - f(1)}{h} = \\frac{2h + h^2}{h} = 2 + h$', why: 'Subtract, then cancel the $h$.' },
						{ step: "$f'(1) = \\lim_{h\\to0}(2 + h) = 2$", why: 'Let $h \\to 0$.' }
					],
					objective: 'Find a tangent line from the limit definition',
					outlineStep: null
				},
				{ choice: 'gotIt', text: '' }
			)
		}),
		m('m_f3', 'chat_figures', 'agent', '', 6 * MIN, {
			entryId: '',
			lesson: step(
				'l_sum',
				{
					title: 'Adding vectors tip to tail',
					explanation:
						'Put the tail of $\\vec b$ on the tip of $\\vec a$; the sum runs from the first tail to the last tip. With $\\vec a = \\langle 3, 0\\rangle$ and $\\vec b = \\langle 0, 4\\rangle$ the sum has length $\\sqrt{3^2 + 4^2} = 5$.',
					picture: fig({
						grid: true,
						items: [
							{ type: 'vector', to: [3, 0], label: '$\\vec a$' },
							{ type: 'vector', from: [3, 0], to: [3, 4], label: '$\\vec b$' },
							{ type: 'vector', to: [3, 4], color: 'accent', label: '$\\vec a + \\vec b$, length $5$' },
							{ type: 'angle', at: [3, 0], from: [0, 0], to: [3, 4] }
						]
					}),
					workedExample: [],
					objective: 'Add vectors and find the length of the sum',
					outlineStep: null
				},
				{ choice: 'gotIt', text: '' }
			)
		}),
		m(
			'm_f4',
			'chat_figures',
			'agent',
			'The area under $y = x^2$ from $0$ to $b$ is $\\int_0^b x^2\\,dx = \\frac{b^3}{3}$. Move $b$ and watch it grow like a cube:\n\n' +
				fig({
					x: [0, 3],
					y: [0, 9],
					items: [
						{ type: 'function', fn: 'x^2', label: '$y = x^2$' },
						{ type: 'area', under: 'x^2', from: 0, to: 'b', label: '$\\frac{b^3}{3}$' }
					],
					sliders: [{ name: 'b', min: 0.5, max: 3, step: 0.01, value: 2, label: '$b$' }]
				}) +
				'\n\nAnd a reply whose figure had a typo, drawn quietly as what went wrong:\n\n' +
				fig({ items: [{ type: 'function', fn: 'sinx' }] }),
			5 * MIN
		),
		m(
			'm_f4b',
			'chat_figures',
			'agent',
			'$f(x) = -(x+3)$ for $x < 3$ and $f(x) = x - 3$ for $x \\ge 3$. The left piece heads to $-6$ but never reaches it (open), the right piece starts at $0$ (closed), so $f$ jumps at $x = 3$:\n\n' +
				fig({
					x: [-6, 8],
					y: [-9, 6],
					grid: true,
					items: [
						{ type: 'function', fn: '-(x+3)', domain: [-6, 3], open: [3], label: '$-(x+3)$ for $x < 3$' },
						{ type: 'function', fn: 'x-3', domain: [3, 8], closed: [3], label: '$x - 3$ for $x \\ge 3$' },
						{ type: 'vline', x: 3, dashed: true }
					]
				}) +
				'\n\nAnd $y = \\frac{1}{x-2} + 1$ never touches its asymptotes; $\\frac{x^2 - 4}{x - 2}$ is the line $x + 2$ with a hole at $x = 2$:\n\n' +
				fig({
					x: [-3, 7],
					y: [-5, 7],
					items: [
						{ type: 'function', fn: '1/(x-2) + 1', label: '$y = \\frac{1}{x-2} + 1$' },
						{ type: 'vline', x: 2, dashed: true, label: '$x = 2$' },
						{ type: 'hline', y: 1, dashed: true, label: '$y = 1$' },
						{ type: 'function', fn: '(x^2-4)/(x-2)', domain: [-3, 3], open: [2], color: 'a3', label: '$\\frac{x^2-4}{x-2}$' }
					]
				}),
			4.7 * MIN
		),
		m(
			'm_f45',
			'chat_figures',
			'agent',
			"Both have $f'(0)$ telling you something different at $0$:\n\n" +
				fig({
					x: [-1.5, 1.5],
					y: [-1.5, 1.5],
					items: [
						{ type: 'function', fn: 'abs(x)', label: "$|x|$: $f'(0)$ undefined, local min" },
						{ type: 'function', fn: 'x^3', label: "$x^3$: $f'(0) = 0$, not an extremum" },
						{ type: 'point', at: [0, 0], label: '$(0, 0)$' }
					]
				}) +
				'\n\nShort labels sit by their curves:\n\n' +
				fig({
					x: [-1.5, 1.5],
					y: [-1.5, 1.5],
					items: [
						{ type: 'function', fn: 'abs(x)', label: '$|x|$' },
						{ type: 'function', fn: 'x^3', label: '$x^3$' },
						{ type: 'point', at: [0, 0], label: '$(0, 0)$' }
					],
					caption: "$|x|$ has a corner at $0$ ($f'(0)$ undefined, a local min); $x^3$ is flat there ($f'(0) = 0$) but keeps rising."
				}),
			4.5 * MIN
		),
		m('m_f5', 'chat_figures', 'agent', 'One for you.', 4 * MIN, {
			widget: {
				id: 'w_line',
				kind: 'choice',
				prompt:
					'Which solution set is drawn?\n\n' +
					fig({ kind: 'numberline', x: [-2, 6], points: [{ at: 3, open: true, label: '$3$' }], intervals: [{ to: 3, ends: '()', label: 'solutions' }] }),
				choices: ['$x < 3$', '$x \\le 3$', '$x > 3$', '$x \\ge 3$'],
				askConfidence: true,
				askThinking: false,
				reply: null
			}
		})
	];

	const qCfg: QuizConfig = {
		kind: 'checkpoint',
		unitIds: ['u_multi'],
		includePrereqs: true,
		count: 4,
		kinds: ['mcq'],
		difficulty: 'mixed',
		timeLimitMin: null,
		passMark: 0.8,
		feedback: 'end',
		askConfidence: true,
		shuffle: true,
		instructions: ''
	};
	const doneQs: Question[] = [
		{
			id: 'q1',
			unitId: 'u_multi',
			kind: 'mcq',
			prompt: 'Along $y = mx$, $\\dfrac{xy}{x^2+y^2}$ tends to…',
			choices: ['$0$', '$\\dfrac{m}{1+m^2}$', '$m$', '$1$'],
			answer: '1',
			tolerance: 0,
			explanation: 'Substitute $y=mx$: $\\dfrac{mx^2}{x^2(1+m^2)} = \\dfrac{m}{1+m^2}$, which depends on $m$, so the limit does not exist.',
			objective: 'Show a limit does not exist with two paths',
			difficulty: 2
		},
		{
			id: 'q2',
			unitId: 'u_multi',
			kind: 'mcq',
			prompt: 'The level curves of $f(x,y)=x^2+y^2$ are',
			choices: ['parabolas', 'circles centred at the origin', 'lines through the origin', 'hyperbolas'],
			answer: '1',
			tolerance: 0,
			explanation: '$x^2+y^2=k$ is a circle of radius $\\sqrt k$.',
			objective: 'Sketch level curves',
			difficulty: 1
		},
		{
			id: 'q3',
			unitId: 'u_curves',
			kind: 'mcq',
			prompt: 'Arc length of $\\mathbf r(t)=\\langle 3t, 4t\\rangle$ for $0\\le t\\le 2$?',
			choices: ['$5$', '$14$', '$10$', '$7$'],
			answer: '2',
			tolerance: 0.01,
			explanation: '$|\\mathbf r\'(t)| = 5$, over an interval of length 2.',
			objective: 'Compute arc length',
			difficulty: 1
		},
		{
			id: 'q4',
			unitId: 'u_multi',
			kind: 'mcq',
			prompt: 'Why is checking the limit along every straight line not enough?',
			choices: [
				'Lines through the origin never reach it',
				'A function can agree on every line but differ along a curve such as $y=x^2$',
				'Lines only test the $x$ direction',
				'It is enough; lines cover every direction'
			],
			answer: '1',
			tolerance: 0,
			explanation: 'Classic example: $\\dfrac{x^2y}{x^4+y^2}$ is 0 along lines but $1/2$ along $y=x^2$.',
			objective: 'Show a limit does not exist with two paths',
			difficulty: 3
		}
	];
	const done: Quiz = {
		id: 'quiz_done',
		courseId: course.id,
		title: 'Checkpoint: Functions of several variables',
		config: qCfg,
		status: 'done',
		questions: doneQs,
		answers: [
			{ questionId: 'q1', response: '1', confidence: 'sure', score: 1, feedback: '', gradedBy: 'auto', elapsedMs: 41_000 },
			{ questionId: 'q2', response: '1', confidence: 'sure', score: 1, feedback: '', gradedBy: 'auto', elapsedMs: 18_000 },
			{ questionId: 'q3', response: '0', confidence: 'sure', score: 0, feedback: '', gradedBy: 'auto', elapsedMs: 30_000 },
			{ questionId: 'q4', response: '1', confidence: 'unsure', score: 1, feedback: '', gradedBy: 'auto', elapsedMs: 95_000 }
		],
		score: 0.75,
		passed: false,
		createdAt: t - 7 * DAY,
		startedAt: t - 7 * DAY + MIN,
		finishedAt: t - 7 * DAY + 6 * MIN,
		error: ''
	};
	const passed: Quiz = {
		...clone(done),
		id: 'quiz_passed',
		answers: done.answers.map((a) => ({ ...a, score: 1, response: a.questionId === 'q3' ? '2' : a.response })),
		score: 1,
		passed: true,
		createdAt: t - 6 * DAY,
		startedAt: t - 6 * DAY + MIN,
		finishedAt: t - 6 * DAY + 5 * MIN
	};
	/** Just failed, on a unit nobody has tutored yet: its results lead into a Tutor lesson on the misses, then What's next. */
	const missed: Quiz = {
		id: 'quiz_missed',
		courseId: course.id,
		title: 'Checkpoint: Double integrals',
		config: { ...qCfg, unitIds: ['u_double'], count: 3 },
		status: 'done',
		questions: [
			{
				id: 'd1',
				unitId: 'u_double',
				kind: 'mcq',
				prompt: '$\\displaystyle\\int_0^1\\!\\int_0^2 xy\\,dx\\,dy$ is',
				choices: ['$1$', '$2$', '$\\tfrac12$', '$4$'],
				answer: '0',
				tolerance: 0,
				explanation: 'Inside first: $\\int_0^2 xy\\,dx = 2y$. Then $\\int_0^1 2y\\,dy = 1$.',
				objective: 'Evaluate an iterated integral',
				difficulty: 1
			},
			{
				id: 'd2',
				unitId: 'u_double',
				kind: 'mcq',
				prompt: 'Swap the order of $\\displaystyle\\int_0^1\\!\\int_x^1 f\\,dy\\,dx$.',
				choices: ['$\\int_0^1\\!\\int_0^y f\\,dx\\,dy$', '$\\int_0^1\\!\\int_y^1 f\\,dx\\,dy$', '$\\int_x^1\\!\\int_0^1 f\\,dx\\,dy$', '$\\int_0^1\\!\\int_0^1 f\\,dx\\,dy$'],
				answer: '0',
				tolerance: 0,
				explanation: 'The region is $0\\le x\\le y\\le 1$: for each $y$, $x$ runs from $0$ to $y$.',
				objective: 'Reverse the order of integration',
				difficulty: 2
			},
			{
				id: 'd3',
				unitId: 'u_double',
				kind: 'mcq',
				prompt: 'In polar coordinates, $dA$ is',
				choices: ['$dr\\,d\\theta$', '$r\\,dr\\,d\\theta$', '$r^2\\,dr\\,d\\theta$', '$\\sin\\theta\\,dr\\,d\\theta$'],
				answer: '1',
				tolerance: 0,
				explanation: 'A polar box is about $r\\,\\Delta\\theta$ wide and $\\Delta r$ deep, so $dA = r\\,dr\\,d\\theta$.',
				objective: 'Change to polar coordinates',
				difficulty: 2
			}
		],
		answers: [
			{ questionId: 'd1', response: '0', confidence: 'sure', sure: 8, score: 1, feedback: '', gradedBy: 'auto', elapsedMs: 35_000 },
			{ questionId: 'd2', response: '1', confidence: 'sure', sure: 9, score: 0, feedback: '', gradedBy: 'auto', elapsedMs: 52_000, note: 'I always mix up which bound depends on which.' },
			{ questionId: 'd3', response: '0', confidence: 'guess', sure: 2, score: 0, feedback: '', gradedBy: 'auto', elapsedMs: 20_000 }
		],
		score: 1 / 3,
		passed: false,
		createdAt: t - 15 * MIN,
		startedAt: t - 14 * MIN,
		finishedAt: t - 10 * MIN,
		error: ''
	};
	const ready: Quiz = {
		id: 'quiz_ready',
		courseId: course.id,
		title: 'Checkpoint: Partial derivatives',
		config: { ...qCfg, unitIds: ['u_partials'], count: 5, feedback: 'immediate', timeLimitMin: 15 },
		status: 'ready',
		questions: [
			{
				id: 'p1',
				unitId: 'u_partials',
				kind: 'mcq',
				prompt: 'If $f(x,y) = x^3y^2$, what is $f_{xy}$?',
				choices: ['$6x^2y$', '$3x^2y^2$', '$6xy^2$', '$2x^3y$'],
				answer: '0',
				tolerance: 0,
				explanation: '$f_x = 3x^2y^2$, then differentiate in $y$: $6x^2y$.',
				objective: 'Compute $f_x$, $f_y$ and second partials',
				difficulty: 1
			},
			{
				id: 'p2',
				unitId: 'u_partials',
				kind: 'mcq',
				prompt: 'For $f(x,y) = x^2 + 3xy$, compute $f_y(2,1)$.',
				choices: ['$7$', '$6$', '$10$', '$3$'],
				answer: '1',
				tolerance: 0.001,
				explanation: '$f_y = 3x$, so $f_y(2,1) = 6$.',
				objective: 'Compute $f_x$, $f_y$ and second partials',
				difficulty: 1
			},
			{
				id: 'p3',
				unitId: 'u_partials',
				kind: 'mcq',
				prompt: 'If $f_{xy}$ and $f_{yx}$ are continuous near a point, then there',
				choices: ['$f_{xy} = -f_{yx}$', '$f_{xy} = f_{yx}$', 'they may differ', 'both are 0'],
				answer: '1',
				tolerance: 0,
				explanation: 'Clairaut’s theorem.',
				objective: 'Compute $f_x$, $f_y$ and second partials',
				difficulty: 1
			},
			{
				id: 'p4',
				unitId: 'u_partials',
				kind: 'mcq',
				prompt: 'The tangent plane to $z = x^2+y^2$ at $(1,1,2)$ is',
				choices: ['$z = x + y$', '$z = 2x + 2y - 2$', '$z = 2x + 2y + 2$', '$z = 2x + 2y$'],
				answer: '1',
				tolerance: 0,
				explanation: '$f_x = 2x$, $f_y = 2y$, both 2 at $(1,1)$; the three forms are rearrangements.',
				objective: 'Write the tangent plane to $z=f(x,y)$',
				difficulty: 2
			},
			{
				id: 'p5',
				unitId: 'u_partials',
				kind: 'mcq',
				prompt: 'Use the linearization of $f(x,y)=\\sqrt{x^2+y^2}$ at $(3,4)$ to estimate $f(3.1, 3.9)$.',
				choices: ['$5.02$', '$5$', '$4.9$', '$4.98$'],
				answer: '3',
				tolerance: 0,
				explanation: 'The linearization is the tangent plane; near the point it hugs the surface.',
				objective: 'Use the linearization to estimate values',
				difficulty: 2
			}
		],
		answers: [],
		score: null,
		passed: null,
		createdAt: t - 30 * MIN,
		startedAt: null,
		finishedAt: null,
		error: ''
	};
	/** Written before every question was multiple choice: typed questions, two answered. Opening it rewrites the rest. */
	const legacyQ = (id: string, kind: Question['kind'], prompt: string, answer: string, explanation: string, choices: string[] = []): Question => ({
		id,
		unitId: 'u_partials',
		kind,
		prompt,
		choices,
		answer,
		tolerance: kind === 'numeric' ? 0.01 : 0,
		explanation,
		objective: 'Compute $f_x$, $f_y$ and second partials',
		difficulty: 2
	});
	const legacy: Quiz = {
		id: 'quiz_legacy',
		courseId: course.id,
		title: 'Checkpoint: Partial derivatives (older)',
		config: { ...qCfg, unitIds: ['u_partials'], count: 5, kinds: ['mcq', 'numeric', 'short', 'problem'], feedback: 'immediate' },
		status: 'inProgress',
		questions: [
			legacyQ('l1', 'numeric', 'For $f(x,y) = x^2y$, compute $f_x(1,2)$.', '4', '$f_x = 2xy$, so $f_x(1,2) = 4$.'),
			legacyQ('l2', 'mcq', 'For $f(x,y) = x^2 + 3xy$, what is $f_y$?', '2', 'Treat $x$ as a constant: $f_y = 3x$.', ['$2x + 3y$', '$3y$', '$3x$', '$2x$']),
			legacyQ('l3', 'short', 'Name the theorem that says $f_{xy} = f_{yx}$ when both are continuous.', 'Clairaut’s theorem', 'Clairaut’s theorem.'),
			legacyQ('l4', 'problem', 'Find the tangent plane to $z = x^2 + y^2$ at $(1,2,5)$, showing the partials.', '$f_x = 2$, $f_y = 4$ there, so $z = 5 + 2(x-1) + 4(y-2)$, i.e. $z = 2x + 4y - 5$.', 'The plane is $z = f(a,b) + f_x(a,b)(x-a) + f_y(a,b)(y-b)$.'),
			legacyQ('l5', 'numeric', 'For $f(x,y) = x^2 + 3xy$, compute $f_x(1,1)$.', '5', '$f_x = 2x + 3y = 5$ at $(1,1)$.')
		],
		answers: [
			{ questionId: 'l1', response: '4', confidence: 'sure', score: 1, feedback: '', gradedBy: 'auto', elapsedMs: 40_000 },
			{ questionId: 'l3', response: 'Clairaut', confidence: 'sure', score: 1, feedback: 'Right: Clairaut’s (or Schwarz’s) theorem.', gradedBy: 'agent', elapsedMs: 20_000 }
		],
		score: null,
		passed: null,
		createdAt: t - 2 * HOUR,
		startedAt: t - 2 * HOUR + MIN,
		finishedAt: null,
		error: ''
	};

	/**
	 * MATH 151 quizzes whose questions draw: a graph to read in the prompt, figures in an explanation and in a model
	 * answer, a number line, and a slider. One to take with feedback after each question, the same one with feedback at
	 * the end, and one already done (a sure miss on the graph question is a card now).
	 */
	const cubic = { type: 'function', fn: 'x^3 - 3x', label: '$f$' };
	const figQs = (p: string): Question[] => [
		{
			id: `${p}1`,
			unitId: calcUnit('shape').id,
			kind: 'mcq',
			prompt: 'The graph of $f$ is drawn. Where is $f$ increasing?\n\n' + fig({ x: [-2.5, 2.5], y: [-3, 3], grid: true, items: [cubic] }),
			choices: ['$(-\\infty, -1)$ and $(1, \\infty)$', '$(-1, 1)$', '$(-\\sqrt3, 0)$ and $(\\sqrt3, \\infty)$', '$(0, \\infty)$'],
			answer: '0',
			tolerance: 0,
			explanation:
				'$f$ rises where the curve climbs left to right: before the peak at $x=-1$ and after the dip at $x=1$. The zeros $\\pm\\sqrt3$ are where $f$ crosses the axis, not where it turns; $f > 0$ is not $f\' > 0$.\n\n' +
				fig({
					x: [-2.5, 2.5],
					y: [-3, 3],
					items: [cubic, { type: 'function', fn: '3x^2 - 3', dashed: true, label: "$f'$" }, { type: 'point', at: [-1, 0] }, { type: 'point', at: [1, 0] }],
					caption: "$f'$ is above the axis exactly where $f$ increases."
				}),
			objective: 'Use the first and second derivative tests',
			difficulty: 1
		},
		{
			id: `${p}2`,
			unitId: calcUnit('defn').id,
			kind: 'numeric',
			prompt: 'Find the slope of the tangent line to $y = x^2$ at $x = 1$.',
			choices: [],
			answer: '2',
			tolerance: 0.01,
			explanation:
				'$\\lim_{h\\to0}\\frac{(1+h)^2 - 1}{h} = \\lim_{h\\to0}(2 + h) = 2$.\n\n' +
				fig({ x: [-1, 3], y: [-1, 5], items: [{ type: 'function', fn: 'x^2', label: '$y = x^2$' }, { type: 'tangent', fn: 'x^2', at: 1, label: 'slope $2$' }] }),
			objective: 'Differentiate from the definition',
			difficulty: 1
		},
		{
			id: `${p}3`,
			unitId: calcUnit('extrema').id,
			kind: 'explain',
			prompt: 'Explain why $f\'(c) = 0$ does not by itself make $f(c)$ a local maximum or minimum.',
			choices: [],
			answer:
				'$f\'(c) = 0$ only makes $c$ a critical number. An extremum needs $f\'$ to change sign at $c$. For $f(x) = x^3$, $f\'(0) = 0$ but $f\' \\ge 0$ on both sides, so $f$ keeps rising through $0$: no max, no min.\n\n' +
				fig({ x: [-1.5, 1.5], y: [-2, 2], items: [{ type: 'function', fn: 'x^3', label: '$x^3$' }, { type: 'tangent', fn: 'x^3', at: 0, label: "$f'(0) = 0$" }] }),
			tolerance: 0,
			explanation: 'The first derivative test asks for a sign change of $f\'$, not just a zero.',
			objective: 'Find absolute extrema on a closed interval',
			difficulty: 2
		},
		{
			id: `${p}4`,
			unitId: calcUnit('shape').id,
			kind: 'mcq',
			prompt:
				'The number line shows where $f\'(x) \\ge 0$. In interval notation that set is\n\n' +
				fig({ kind: 'numberline', x: [-3, 4], points: [{ at: -1, label: '$-1$' }, { at: 2, open: true, label: '$2$' }], intervals: [{ from: -1, to: 2, ends: '[)' }] }),
			choices: ['$[-1, 2)$', '$(-1, 2]$', '$(-\\infty, -1] \\cup (2, \\infty)$', '$(-1, 2)$'],
			answer: '0',
			tolerance: 0,
			explanation: 'A filled dot is included, so $[-1$; an open dot is left out, so $2)$.',
			objective: 'Use the first and second derivative tests',
			difficulty: 1
		},
		{
			id: `${p}5`,
			unitId: calcUnit('defn').id,
			kind: 'mcq',
			prompt:
				'Drag $h$ toward $0$: the secant through $x = 1$ and $x = 1 + h$ on $y = x^3$ turns into the tangent. What slope does it approach?\n\n' +
				fig({
					x: [-0.5, 2.5],
					y: [-1, 9],
					items: [{ type: 'function', fn: 'x^3', label: '$y = x^3$' }, { type: 'secant', fn: 'x^3', at: [1, '1 + h'], label: 'secant' }],
					sliders: [{ name: 'h', min: 0.05, max: 1, step: 0.05, value: 1, label: '$h$' }]
				}),
			choices: ['$3$', '$1$', '$7$', '$0$'],
			answer: '0',
			tolerance: 0,
			explanation: 'The secant slope is $\\frac{(1+h)^3 - 1}{h} = 3 + 3h + h^2 \\to 3$. $7$ is the secant at $h = 1$; $1$ is $f(1)$, not a slope.',
			objective: 'Differentiate from the definition',
			difficulty: 2
		},
		{
			id: `${p}6`,
			unitId: calcUnit('ftc').id,
			kind: 'trueFalse',
			prompt:
				'True or false: the shaded area is $\\int_0^2 x^2\\,dx = \\tfrac83$.\n\n' +
				fig({ x: [-0.5, 2.5], y: [0, 5], items: [{ type: 'function', fn: 'x^2' }, { type: 'area', under: 'x^2', from: 0, to: 2, label: '$A$' }] }),
			choices: ['True', 'False'],
			answer: '0',
			tolerance: 0,
			explanation: '$\\int_0^2 x^2\\,dx = \\left[\\tfrac{x^3}{3}\\right]_0^2 = \\tfrac83$.',
			objective: 'Use FTC part 1 and part 2',
			difficulty: 1
		}
	];
	const figCfg: QuizConfig = {
		...qCfg,
		kind: 'practice',
		unitIds: ['defn', 'extrema', 'shape', 'ftc'].map((k) => calcUnit(k).id),
		includePrereqs: false,
		count: 6,
		kinds: ['mcq', 'numeric', 'explain', 'trueFalse'],
		feedback: 'immediate',
		shuffle: false
	};
	const figNow: Quiz = {
		id: 'quiz_fig_now',
		courseId: calc.id,
		title: 'Practice: reading graphs',
		config: figCfg,
		status: 'ready',
		questions: figQs('fn'),
		answers: [],
		score: null,
		passed: null,
		createdAt: t - 20 * MIN,
		startedAt: null,
		finishedAt: null,
		error: ''
	};
	const figEnd: Quiz = { ...clone(figNow), id: 'quiz_fig_end', title: 'Practice: reading graphs (feedback at the end)', config: { ...figCfg, feedback: 'end', askConfidence: false }, questions: figQs('fe'), createdAt: t - 25 * MIN };
	const figDoneQs = figQs('fd');
	const missCard: Card = {
		id: 'c_math151_fig_miss',
		unitId: calcUnit('shape').id,
		kind: 'basic',
		front: `${figDoneQs[0].prompt}\n\n${figDoneQs[0].choices.map((c, i) => `- ${String.fromCharCode(65 + i)}. ${c}`).join('\n')}`,
		back: `A. ${figDoneQs[0].choices[0]}`,
		explanation: figDoneQs[0].explanation,
		hint: '',
		sourceLocator: '',
		provenance: null,
		memory: { phase: 'learning', stability: 0.2, difficulty: 7, due: t - MIN, lastReview: t - 2 * HOUR, reps: 1, lapses: 0 },
		suspended: false,
		leech: false,
		origin: 'agent',
		createdAt: t - 2 * HOUR
	};
	const figDone: Quiz = {
		...clone(figNow),
		id: 'quiz_fig_done',
		title: 'Practice: reading graphs (done)',
		status: 'done',
		questions: figDoneQs,
		answers: [
			{ questionId: 'fd1', response: '2', confidence: 'sure', sure: 9, score: 0, feedback: '', gradedBy: 'auto', elapsedMs: 30_000, cardId: missCard.id, note: 'I read off where $f > 0$.' },
			{ questionId: 'fd2', response: '2', confidence: 'sure', sure: 8, score: 1, feedback: '', gradedBy: 'auto', elapsedMs: 25_000 },
			{
				questionId: 'fd3',
				response: 'A zero derivative is only a critical point; the derivative has to change sign.',
				confidence: 'unsure',
				sure: 6,
				score: 0.5,
				feedback: 'Right idea; an example like $x^3$ would show it.',
				gradedBy: 'agent',
				elapsedMs: 80_000
			},
			{ questionId: 'fd4', response: '1', confidence: 'guess', sure: 3, score: 0, feedback: '', gradedBy: 'auto', elapsedMs: 15_000 },
			{ questionId: 'fd5', response: '', confidence: null, sure: null, score: 0, feedback: '', gradedBy: 'auto', elapsedMs: 12_000, pass: 'notSure' },
			{ questionId: 'fd6', response: '0', confidence: 'sure', sure: 9, score: 1, feedback: '', gradedBy: 'auto', elapsedMs: 20_000 }
		],
		score: 2.5 / 6,
		passed: false,
		createdAt: t - 2 * HOUR - 10 * MIN,
		startedAt: t - 2 * HOUR - 9 * MIN,
		finishedAt: t - 2 * HOUR
	};

	const logs: ReviewLog[] = [];
	for (let d = 29; d >= 0; d--) {
		const n = d % 7 === 3 ? 0 : 6 + ((d * 13) % 17);
		for (let k = 0; k < n; k++) {
			const c = cards[(d * 5 + k) % cards.length];
			const confidence = (['guess', 'unsure', 'sure'] as const)[(d + k) % 3];
			const right = confidence === 'sure' ? (d + k) % 11 !== 0 : confidence === 'unsure' ? (d + k) % 3 !== 0 : (d + k) % 2 === 0;
			logs.push({
				id: id('log'),
				cardId: c.id,
				unitId: c.unitId,
				at: today - d * DAY + 19 * HOUR + k * MIN,
				rating: right ? 'good' : 'again',
				confidence,
				response: '',
				predicted: 0.88,
				elapsedMs: 9000,
				confidentError: confidence === 'sure' && !right
			});
		}
	}

	// the Prove it check the week-old priming session wrote for the two units marked known
	const proveUnits = units.filter((u) => u.prior?.level === 'known' && !u.testedOut);
	const proveIt: Quiz = {
		id: 'quiz_prove',
		courseId: course.id,
		title: 'Prove it',
		config: { ...qCfg, kind: 'placement', unitIds: proveUnits.map((u) => u.id), includePrereqs: false, count: proveUnits.length * 2, kinds: ['mcq'], askConfidence: false },
		status: 'ready',
		questions: proveUnits.flatMap((u) =>
			bankFor(u)
				.filter((q) => q.tier !== 'recall')
				.map(({ tier, ...q }) => ({ ...q, id: `prove_${q.id}`, difficulty: tier === 'stretch' ? 2 : 1 }))
		),
		answers: [],
		score: null,
		passed: null,
		createdAt: t - 7 * DAY,
		startedAt: null,
		finishedAt: null,
		error: ''
	};
	// a mock exam the writer is working on, and one it gave up on (their progress logs are played in createFixture)
	const mockCfg: QuizConfig = {
		...qCfg,
		kind: 'mock',
		unitIds: [],
		includePrereqs: false,
		count: 30,
		kinds: ['mcq', 'multiSelect', 'trueFalse'],
		timeLimitMin: 90,
		passMark: 0.7,
		askConfidence: false,
		effort: 'max'
	};
	const writing: Quiz = { ...proveIt, id: 'quiz_writing', title: 'Mock exam', config: mockCfg, status: 'writing', questions: [], createdAt: t - 3 * MIN - 12_000 };
	const failed: Quiz = {
		...writing,
		id: 'quiz_failed',
		config: { ...mockCfg, count: 40 },
		status: 'failed',
		createdAt: t - 2 * HOUR,
		error: 'The questions could not be written: the agent’s process exited before it finished: provider connection reset.'
	};

	return {
		agent: { available: true, installed: true, version: '14.2.0', model: 'anthropic/claude-sonnet-5', models: ['anthropic/claude-sonnet-5', 'openai/gpt-6', 'groq/llama-5-fast'], noThinking: ['groq/llama-5-fast'], running: 1, error: '' },
		courses: [course, other, ecen, fresh, calc],
		folders: [],
		sources,
		units: [...units, ...ecenParts.units, ...freshParts.units, ...calcParts.units],
		prereqs: [...prereqs, ...ecenParts.prereqs, ...freshParts.prereqs, ...calcParts.prereqs],
		cards: [...cards, ...ecenParts.cards, ...freshParts.cards, ...calcParts.cards, missCard],
		chats: [builder, tutor, branch, lessonChat, figuresChat],
		messages,
		quizzes: [proveIt, ready, legacy, passed, done, missed, writing, failed, figNow, figEnd, figDone],
		logs,
		checkpoints: [
			{ unitId: 'u_multi', score: 1, passed: true, at: t - 6 * DAY },
			...['u_vec', 'u_cross', 'u_planes', 'u_curves'].map((u, i) => ({ unitId: u, score: 0.85 + i * 0.03, passed: true, at: t - (16 - i * 2) * DAY }))
		],
		// MATH 251's questions were written when it was primed; MATH 253's are written when Start is pressed
		banked: new Map([[course.id, new Set(units.map((u) => u.id))]]),
		seeded: new Set(),
		// MATH 251's map was built right after its five sources went in
		mapBuilt: new Map([[course.id, t - 22 * DAY + 10 * MIN]])
	};
}

export function createFixture(): Api {
	const db = seed();
	// the demo has no Piper, so the cat falls back to the browser's voice; `?tts=live` (kept for the tab, `?tts=0`
	// forgets it) asks the real server behind the dev proxy instead, to hear Piper with the demo's chats
	const ttsParam = new URLSearchParams(location.search).get('tts');
	if (ttsParam === 'live') sessionStorage.setItem('cram.fixture.tts', 'live');
	if (ttsParam === '0') sessionStorage.removeItem('cram.fixture.tts');
	const liveTts = sessionStorage.getItem('cram.fixture.tts') === 'live';
	const listeners = new Set<(e: Event) => void>();
	const emit = (e: Event) => {
		for (const l of listeners) l(clone(e));
	};
	const course = (cid: string) => {
		const c = db.courses.find((x) => x.id === cid);
		if (!c) throw new Error('That course no longer exists.');
		return c;
	};
	const folder = (fid: string) => {
		const f = db.folders.find((x) => x.id === fid);
		if (!f) throw new Error('Folder not found');
		return f;
	};
	/** Takes a course out of whatever folder holds it; a folder left empty goes, as on the server. */
	const leaveFolders = (cid: string) => {
		for (const f of db.folders) f.courseIds = f.courseIds.filter((x) => x !== cid);
		db.folders = db.folders.filter((f) => f.courseIds.length);
	};
	const unitsOf = (cid: string) => db.units.filter((u) => u.courseId === cid);
	/** Each unit's step and Stay here (levels); a unit not in it is on the floor. */
	const levels = new Map<string, { level: number; held: boolean; since: number }>();
	const levelOf = (unitId: string): UnitLevel => {
		const s = levels.get(unitId) ?? { level: 0, held: false, since: 0 };
		return { unitId, ...s, window: [], fromMemory: false, toFix: 0, fixable: 0, making: 0, later: 0, ready: false };
	};
	/** What each quiz's writer did, kept like the server keeps it: a count right after a count replaces it, the last 50. */
	const progress = new Map<string, ProgressLine[]>();
	const tell = (q: Quiz, kind: ProgressKind, text: string, at = now()) => {
		const list = progress.get(q.id) ?? [];
		const line: ProgressLine = { kind, text, at };
		if (kind === 'count' && list.at(-1)?.kind === 'count') list[list.length - 1] = line;
		else list.push(line);
		if (list.length > 50) list.splice(0, list.length - 50);
		progress.set(q.id, list);
		emit({ type: 'quizProgress', courseId: q.courseId, quizId: q.id, line });
	};
	const EFFORT_WORDS = { low: 'low', medium: 'medium', normal: 'normal', extraHigh: 'extra high', max: 'max' } as const;
	/**
	 * A writer's moves for a quiz, like the server streams them: it plans, reads and thinks, then writes each question;
	 * over 20 questions in near-equal batches of at most 15, each a call of its own. The third field is how many are
	 * written once that line is told (the end of a batch).
	 */
	const writerScript = (q: Quiz): [ProgressKind, string, number?][] => {
		const scope = q.config.unitIds.length ? q.config.unitIds.map((u) => db.units.find((x) => x.id === u)).filter((u) => !!u) : unitsOf(q.courseId);
		const effort = q.config.effort ?? course(q.courseId).settings.effort ?? 'normal';
		const n = q.config.count;
		const parts = n > 20 ? Math.ceil(n / 15) : 1;
		const lines: [ProgressKind, string, number?][] = [
			['note', 'Starting the question writer'],
			['note', `Writing ${n} questions${parts > 1 ? ` in ${parts} parts` : ''} at ${EFFORT_WORDS[effort]} effort, taking as long as it needs`],
			['thought', 'Planning the quiz'],
			['thought', `${n} questions over ${scope.length === 1 ? 'one unit' : `${scope.length} units`}. I’ll read each section first, then spread the kinds and the difficulty evenly.`]
		];
		const why = ['ask for the reason, not just the result', 'catch the usual sign slip', 'need one line of working'];
		scope.slice(0, 5).forEach((u, i) => {
			const ref = u.sourceRefs[0];
			if (ref && db.sources.some((s) => s.id === ref.sourceId)) lines.push(['step', `Reading ${ref.locator}`]);
			lines.push(['thought', `${u.title}: ${u.objectives[0] ?? u.summary}. These should ${why[i % why.length]}.`]);
		});
		let from = 0;
		for (let p = 0; p < parts; p++) {
			const size = Math.floor(n / parts) + (p < n % parts ? 1 : 0);
			if (parts > 1) lines.push(['note', `Writing questions ${from + 1}–${from + size} of ${n}`]);
			lines.push(['thought', p ? 'Different angles from the ones already written, then the next questions.' : 'Writing them now, checking each answer against the worked examples.']);
			for (let i = 1; i <= size; i++) lines.push(['count', `Writing question ${from + i} of ${n}`]);
			from += size;
			lines.push(['note', 'Delivered, and every one checks out', from]);
		}
		return lines;
	};
	/**
	 * Plays a writer's script from line `from`, one line every `every` ms; each finished batch is kept on the quiz
	 * (the page says how many are written), then the quiz is ready (unless stopped or deleted).
	 */
	const playWriter = (q: Quiz, every: number, from = 0) => {
		const script = writerScript(q);
		script.slice(from).forEach(([kind, text, written], i) =>
			void wait(every * (i + 1)).then(() => {
				if (q.status !== 'writing') return;
				tell(q, kind, text);
				if (written !== undefined && written < q.config.count) {
					q.questions = questionsFor(q.courseId, q.config).slice(0, written);
					emit({ type: 'quizChanged', courseId: q.courseId, quizId: q.id });
				}
			})
		);
		void wait(every * (script.length - from + 1)).then(() => {
			if (q.status !== 'writing' || !db.quizzes.includes(q)) return;
			q.questions = questionsFor(q.courseId, q.config);
			q.status = 'ready';
			progress.delete(q.id);
			emit({ type: 'quizChanged', courseId: q.courseId, quizId: q.id });
		});
	};
	// the seeded mock exam: three minutes in, its first batch written (those lines already told), slow enough to watch
	for (const q of db.quizzes.filter((x) => x.status === 'writing')) {
		const script = writerScript(q);
		const head = script.slice(0, script.findIndex(([, , written]) => written !== undefined) + 3);
		head.forEach(([kind, text], i) => tell(q, kind, text, q.createdAt + Math.round(((i + 1) / head.length) * (now() - q.createdAt - 5000))));
		q.questions = questionsFor(q.courseId, q.config).slice(0, head.findLast(([, , written]) => written !== undefined)?.[2] ?? 0);
		playWriter(q, 2500, head.length);
	}
	// the seeded failure: it read, thought and wrote 23 of its 40 questions, then went quiet
	for (const q of db.quizzes.filter((x) => x.status === 'failed')) {
		const script = writerScript(q);
		const head = script.slice(0, script.findIndex(([, text]) => text === `Writing question 23 of ${q.config.count}`) + 1);
		head.forEach(([kind, text], i) => tell(q, kind, text, q.createdAt + (i + 1) * 21_000));
	}
	/** The app-wide scheduler: the demo library is short of a fit, so it runs on the defaults until one is made. */
	const SCHEDULER_NEEDED = 1000;
	let fit: { at: number; improvement: number } | null = null;
	const schedulerInfo = (): SchedulerInfo => ({
		model: 'FSRS-7',
		fitted: fit !== null,
		reviews: db.logs.length,
		needed: SCHEDULER_NEEDED,
		fittedAt: fit?.at ?? null,
		improvement: fit?.improvement ?? null,
		fitting: false,
		error: ''
	});
	const prereqsOf = (cid: string) => {
		const ids = new Set(unitsOf(cid).map((u) => u.id));
		return db.prereqs.filter((p) => ids.has(p.from) && ids.has(p.to));
	};
	/** Marked known (by a session or by hand) and not yet confirmed by Prove it or a checkpoint. */
	const knownUnproven = (u: Unit | undefined) => !!u && u.prior?.level === 'known' && !u.testedOut && u.masteredAt === null;

	function states(cid: string): UnitState[] {
		const c = course(cid);
		const t = now();
		const us = unitsOf(cid);
		const pre = prereqsOf(cid);
		// as cram-core: with the pretest off, what you already knew is out of use
		const known = (u: Unit | undefined) => c.settings.pretest !== false && knownUnproven(u);
		const target = c.settings.targetRetention;
		const base = new Map<string, UnitStatus>();
		const out: UnitState[] = [];
		const order = topoOrder(us, pre);
		for (const uid of order) {
			const u = us.find((x) => x.id === uid)!;
			// as cram-core: a course with its flashcards off counts no cards
			const cs = c.settings.flashcards === false ? [] : db.cards.filter((x) => x.unitId === uid && !x.suspended);
			const reviewed = cs.filter((x) => x.memory.phase !== 'new');
			const r = reviewed.length ? reviewed.reduce((s, x) => s + recall(x.memory, t), 0) / reviewed.length : null;
			const rExam = c.examAt && reviewed.length ? reviewed.reduce((s, x) => s + recall(x.memory, c.examAt!), 0) / reviewed.length : null;
			const best = Math.max(0, ...db.checkpoints.filter((k) => k.unitId === uid).map((k) => k.score));
			// a unit the learner knows (not proven yet) counts as done for what builds on it
			const blockedBy = pre.filter((p) => p.to === uid && !['mastered', 'fading'].includes(base.get(p.from) ?? 'locked') && !known(us.find((x) => x.id === p.from))).map((p) => p.from);
			let status: UnitStatus;
			if (u.masteredAt !== null || u.testedOut) status = r !== null && r < target - 0.1 ? 'fading' : 'mastered';
			else if (known(u)) status = 'known';
			else if (blockedBy.length && c.settings.gating === 'strict') status = 'locked';
			else if (u.startedAt !== null || reviewed.length) status = 'learning';
			else status = 'ready';
			base.set(uid, status);
			const mastery = status === 'mastered' && !reviewed.length ? best : 0.6 * best + 0.4 * (r ?? 0);
			out.push({
				unitId: uid,
				status,
				mastery,
				recall: r,
				recallAtExam: rExam,
				cardsTotal: cs.length,
				cardsDue: cs.filter((x) => x.memory.phase !== 'new' && x.memory.due <= t).length,
				cardsNew: cs.filter((x) => x.memory.phase === 'new').length,
				blockedBy,
				bestCheckpoint: db.checkpoints.some((k) => k.unitId === uid) ? best : null
			});
		}
		return us.map((u) => out.find((s) => s.unitId === u.id)!);
	}

	/** Like cram-core's readiness, with each unit's mastery standing in for its evidence. */
	function readiness(cid: string, st: UnitState[]): Readiness {
		const us = unitsOf(cid);
		const total = us.reduce((n, u) => n + Math.max(1, u.weight), 0);
		const of = (id: string) => st.find((s) => s.unitId === id);
		return {
			ready: total ? us.reduce((n, u) => n + Math.max(1, u.weight) * (of(u.id)?.mastery ?? 0), 0) / total : 0,
			unitsTotal: us.length,
			unitsStrong: us.filter((u) => of(u.id)?.status === 'mastered').length,
			units: us.map((u) => {
				const s = of(u.id);
				const band = s?.status === 'mastered' ? 'strong' : s && (s.status === 'learning' || s.status === 'fading' || s.mastery > 0) ? 'shaky' : 'notStarted';
				return { unitId: u.id, score: s?.mastery ?? 0, band };
			})
		};
	}

	function graph(cid: string): CourseGraph {
		const st = states(cid);
		return clone({
			course: course(cid),
			sources: db.sources.filter((s) => s.courseId === cid),
			units: unitsOf(cid).map((u) => ({ ...u, struggling: unitStruggling(u.id) })),
			prereqs: prereqsOf(cid),
			states: st,
			readiness: readiness(cid, st),
			chats: db.chats.filter((x) => x.courseId === cid),
			mapBuiltAt: db.mapBuilt.get(cid) ?? null
		});
	}

	/** When a card comes back after a grade: ten minutes after Again, else its stability stretched by the grade. */
	function dueAfter(c: Card, t: number, rating: Rating): number {
		const s = Math.max(1, c.memory.stability || 1);
		return rating === 'again' ? t + 10 * MIN : t + Math.round(s * (rating === 'hard' ? 1.2 : rating === 'good' ? 2.5 : 4)) * DAY;
	}

	/**
	 * The plan, with each unit's prior (or `levels` in its place: the plan a session's beliefs would give). Known units
	 * get one Prove it instead of lessons, Some of it a shorter refresher; a course never primed starts with
	 * "Find what you know".
	 */
	function plan(cid: string, levels?: Map<string, Familiarity | null>): Plan {
		const c = course(cid);
		const t = now();
		const today = startOfToday(t);
		const st = states(cid);
		const us = unitsOf(cid);
		// as cram-core: with flashcards off no card review of any kind is planned; with the pretest off, priors are left
		// unused and nothing offers finding what you know
		const flashcards = c.settings.flashcards !== false;
		const pretest = c.settings.pretest !== false;
		const dueNow = st.reduce((s, x) => s + x.cardsDue, 0);
		const review = (i: number): PlanItem => {
			const n = i === 0 ? dueNow : Math.max(3, 18 - i * 2 + (i % 3) * 4);
			return { kind: 'review', unitId: null, title: `Review ${n} cards`, minutes: Math.ceil(n / 4), done: i === 0 && dueNow === 0 };
		};
		// as cram-core: the exam is over, reviews only
		if (c.examAt !== null && c.examAt <= t) return { courseId: cid, generatedAt: t, days: [{ day: dayKey(today), items: flashcards && dueNow ? [review(0)] : [], isExamDay: false }], pace: { kind: 'done' }, notes: [] };
		const levelOf = (u: Unit) => (!pretest ? null : levels?.has(u.id) ? levels.get(u.id)! : (u.prior?.level ?? null));
		const proven = (u: Unit) => u.testedOut || u.masteredAt !== null;
		const toProve = us.filter((u) => !proven(u) && levelOf(u) === 'known');
		const order = topoOrder(us, prereqsOf(cid)).filter(
			(id) => !['mastered', 'fading'].includes(st.find((s) => s.unitId === id)!.status) && !toProve.some((u) => u.id === id)
		);
		// as cram-core::plan: what is left spread evenly over the learning days left (none in the last two before the
		// exam), or 2 a day without an exam
		const last = c.examAt ? startOfToday(c.examAt) : today + 13 * DAY;
		const learnDays = c.examAt ? Math.max(1, Math.round((last - today) / DAY) - 2) : 14;
		const share = (n: number, days: number) => (c.examAt ? Math.ceil(n / Math.max(1, days)) : Math.min(2, n));
		const quota: number[] = [];
		let rest = order.length;
		for (let i = 0; i < learnDays; i++) {
			const q = Math.min(rest, share(rest, learnDays - i));
			quota.push(q);
			rest -= q;
		}
		// as cram-core: offered until priming starts, while any unit is still unproven (progress or not)
		const prime = pretest && c.priming === 'notStarted' && us.some((u) => !proven(u));
		const days: PlanDay[] = [];
		let next = 0;
		for (let d = today, i = 0; d <= last; d += DAY, i++) {
			const isExam = c.examAt !== null && d === last;
			const daysLeft = Math.round((last - d) / DAY);
			const items: PlanItem[] = [];
			if (!isExam) {
				if (flashcards) items.push(review(i));
				if (prime && i === 0) items.unshift({ kind: 'prime', unitId: null, title: 'Find what you know', minutes: 10, done: false });
				if (toProve.length && i === 0) {
					const one = toProve.length === 1 ? toProve[0] : null;
					items.push({ kind: 'proveIt', unitId: one?.id ?? null, title: one ? `Prove it: ${one.title}` : `Prove it: ${toProve.length} units`, minutes: Math.max(10, 5 * toProve.length), done: false });
				}
				for (let k = 0; k < (quota[i] ?? 0); k++, next++) {
					const u = us.find((x) => x.id === order[next])!;
					const refresh = levelOf(u) === 'partial';
					items.push({ kind: 'learn', unitId: u.id, title: `${refresh ? 'Refresh' : 'Learn'}: ${u.title}`, minutes: refresh ? Math.max(10, Math.round(0.4 * u.estMinutes)) : u.estMinutes, done: false });
					items.push({ kind: 'checkpoint', unitId: u.id, title: `Checkpoint: ${u.title}`, minutes: 10, done: false });
				}
				if (c.examAt && daysLeft === c.settings.mockExamDaysBefore) items.push({ kind: 'mock', unitId: null, title: 'Mock exam', minutes: 45, done: false });
				if (flashcards && c.examAt && daysLeft === 1) items.push({ kind: 'consolidate', unitId: null, title: 'Consolidate fading units', minutes: 30, done: false });
			}
			days.push({ day: dayKey(d), items, isExamDay: isExam });
		}
		// yesterday's share against what was finished yesterday
		const doneYesterday = us.filter((u) => u.masteredAt !== null && u.masteredAt >= today - DAY && u.masteredAt < today).length;
		const leftYesterday = order.length + doneYesterday;
		const balance = c.createdAt < today ? doneYesterday - share(leftYesterday, learnDays + 1) : 0;
		const pace: Plan['pace'] =
			!order.length && !toProve.length ? { kind: 'done' } : balance > 0 ? { kind: 'ahead', units: balance } : balance < 0 ? { kind: 'behind', units: -balance } : { kind: 'onTrack' };
		const notes: string[] = [];
		const mock = days.find((d) => d.items.some((x) => x.kind === 'mock'));
		if (mock) notes.push(`Mock exam on ${new Date(dayStartOf(mock.day)).toLocaleDateString(undefined, { weekday: 'long', month: 'short', day: 'numeric' })}.`);
		return { courseId: cid, generatedAt: t, days, pace, notes };
	}
	const dayStartOf = (day: string) => {
		const [y, m, d] = day.split('-').map(Number);
		return new Date(y, m - 1, d).getTime();
	};

	const sheets = new Map<string, CramSheet>();
	/** The sheet for every unit, worth the most first; written for MATH 151, card backs elsewhere. */
	function sheetOf(cid: string): CramSheet {
		const have = sheets.get(cid);
		if (have) return have;
		const order = [...unitsOf(cid)].sort((a, b) => b.weight - a.weight);
		const written = cid === 'math151';
		const s: CramSheet = {
			courseId: cid,
			sections: order.map((u) => {
				const w = CALC_SHEET[u.id.replace(`u_${cid}_`, '')];
				const backs = db.cards.filter((x) => x.unitId === u.id).map((x) => `- ${x.front.replace(/\n/g, ' ')} ${x.back.replace(/\n/g, ' ')}`);
				return { unitId: u.id, title: u.title, body: written && w ? w.body : backs.join('\n') || u.summary, yourMisses: written && w ? w.misses : [] };
			}),
			written,
			updating: false,
			updatedAt: now() - 40 * MIN
		};
		sheets.set(cid, s);
		return s;
	}

	// ── "Find what you know" (docs/priming.md): the same rules as cram-core::priming, small enough to read ──
	type Run = {
		s: PrimingSession;
		/** The course's priming state before this session (Stop puts it back). */
		prev: PrimingStatus;
		bank: BankQuestion[];
		asked: Set<string>;
		/** The tier to ask next for a unit already asked once. */
		stage: Map<string, PrimingTier>;
		coreObjective: Map<string, string>;
		/** Sure and wrong somewhere: never Known by inference. */
		noKnown: Set<string>;
		misses: ConfidentMiss[];
		/** What the learner wrote they knew and didn't, by question id (trimmed; none when blank). */
		notes: Map<string, string>;
		timers: number[];
		/** The answer shown back, with how sure it was given, until the learner goes on and it counts. */
		waiting: { q: BankQuestion; response: string; sure: number | null; correct: boolean; dontKnow: boolean; notSure: boolean } | null;
	};
	const runs = new Map<string, Run>();
	/** Questions the learner said they're struggling with: the question stays; its unit moves up the plan. */
	const strugglingQuestions = new Set<string>();
	/** Units marked on their panel (never asked about, or marked there). */
	const strugglingUnits = new Set<string>();
	/** A unit is marked when it is, or any of its questions is. */
	const unitStruggling = (unitId: string) => {
		const u = db.units.find((x) => x.id === unitId);
		return strugglingUnits.has(unitId) || (!!u && bankFor(u).some((x) => strugglingQuestions.has(x.id)));
	};
	/** Taking the mark back clears it from the unit and every question of it. */
	function clearStruggling(unitId: string) {
		strugglingUnits.delete(unitId);
		const u = db.units.find((x) => x.id === unitId);
		for (const x of u ? bankFor(u) : []) strugglingQuestions.delete(x.id);
	}
	const run = (sid: string) => {
		const r = runs.get(sid);
		if (!r) throw new Error('That session no longer exists.');
		return r;
	};
	const proven = (u: Unit) => u.testedOut || u.masteredAt !== null;
	/** A level below Known is newer than whatever mastered the unit: it is to learn again, from the start. */
	function setPrior(u: Unit, prior: Prior | null) {
		if (prior && prior.level !== 'known' && proven(u)) Object.assign(u, { masteredAt: null, testedOut: false, startedAt: null });
		u.prior = prior;
	}
	const openRun = (cid: string) => [...runs.values()].find((r) => r.s.courseId === cid && ['preparing', 'ready', 'failed'].includes(r.s.status));

	function descendants(pre: Prereq[], id: string): string[] {
		const out: string[] = [];
		const seen = new Set([id]);
		let frontier = [id];
		while (frontier.length) {
			const next: string[] = [];
			for (const f of frontier)
				for (const p of pre)
					if (p.from === f && !seen.has(p.to)) {
						seen.add(p.to);
						out.push(p.to);
						next.push(p.to);
					}
			frontier = next;
		}
		return out;
	}

	/** At most max(8, ⌈1.6√n⌉ × 3) questions, never more than two per unit. */
	const questionCap = (n: number) => Math.min(2 * n, Math.max(8, Math.ceil(1.6 * Math.sqrt(n)) * 3));

	/** Learning minutes the plan holds for these levels (each unit's prior where `levels` says nothing). */
	function learningMinutes(cid: string, levels?: Map<string, Familiarity | null>): number {
		let m = 0;
		for (const u of unitsOf(cid)) {
			const listed = levels?.get(u.id) ?? 'known';
			if (proven(u) && listed === 'known') continue;
			const l = levels?.has(u.id) ? levels.get(u.id) : (u.prior?.level ?? null);
			m += l === 'known' ? 0 : l === 'partial' ? Math.max(10, Math.round(0.4 * u.estMinutes)) : u.estMinutes;
		}
		return m;
	}

	/** The levels the session has settled so far, for the live plan line. */
	function beliefLevels(r: Run): Map<string, Familiarity | null> {
		return new Map(r.s.beliefs.filter((b) => b.settled && b.level).map((b) => [b.unitId, b.level]));
	}

	const belief = (r: Run, uid: string) => r.s.beliefs.find((b) => b.unitId === uid)!;
	function settle(r: Run, uid: string, level: Familiarity, source: PriorSource, missed: string[] = []) {
		const b = belief(r, uid);
		Object.assign(b, { level, settled: true, source, missedObjectives: missed });
		r.stage.delete(uid);
	}
	/** Mastered or tested out, and nothing missed on it in this session. */
	const holds = (r: Run, uid: string) => belief(r, uid).asked === 0 && proven(db.units.find((u) => u.id === uid)!);
	/** Known spreads to every unsettled prerequisite; New to every unsettled unit built on it that isn't mastered. */
	function spread(r: Run, uid: string, level: 'known' | 'new') {
		const pre = prereqsOf(r.s.courseId);
		for (const id of level === 'known' ? ancestors(pre, uid) : descendants(pre, uid)) {
			const b = r.s.beliefs.find((x) => x.unitId === id);
			if (!b || b.settled || (level === 'known' && r.noKnown.has(id))) continue;
			if (level === 'new' && holds(r, id)) continue;
			settle(r, id, level, holds(r, id) ? 'proven' : 'inferred');
		}
	}

	function bankQuestion(r: Run, uid: string, tier: PrimingTier): BankQuestion | undefined {
		if (!db.banked.get(r.s.courseId)?.has(uid)) return undefined;
		return r.bank.find((q) => q.unitId === uid && q.tier === tier && !r.asked.has(q.id));
	}

	/**
	 * The next question: a pending follow-up (Stretch after an unsure Core, Recall after a wrong one), else the Core
	 * of the unsettled unit that would settle the most (weight × (1 + unsettled ancestors + descendants)), ties to the
	 * one nearest the middle of its chain, then by id.
	 */
	function nextQuestion(r: Run): BankQuestion | null {
		if (r.s.answered >= questionCap(r.s.unitIds.length)) return null;
		for (const [uid, tier] of r.stage) {
			const q = belief(r, uid).settled ? undefined : bankQuestion(r, uid, tier);
			if (q) return q;
		}
		const cid = r.s.courseId;
		const pre = prereqsOf(cid).filter((p) => r.s.unitIds.includes(p.from) && r.s.unitIds.includes(p.to));
		const unsettled = new Set(r.s.beliefs.filter((b) => !b.settled).map((b) => b.unitId));
		const order = topoOrder(unitsOf(cid).filter((u) => r.s.unitIds.includes(u.id)), pre);
		const depth = new Map<string, number>();
		for (const id of order) depth.set(id, Math.max(0, ...pre.filter((p) => p.to === id).map((p) => (depth.get(p.from) ?? 0) + 1)));
		const deepest = Math.max(0, ...depth.values());
		let best: { q: BankQuestion; score: number; mid: number; id: string } | null = null;
		for (const id of unsettled) {
			const q = belief(r, id).asked === 0 ? (bankQuestion(r, id, 'core') ?? bankQuestion(r, id, 'recall') ?? bankQuestion(r, id, 'stretch')) : undefined;
			if (!q) continue;
			const u = db.units.find((x) => x.id === id)!;
			const reach = [...ancestors(pre, id), ...descendants(pre, id)].filter((x) => unsettled.has(x)).length;
			const cand = { q, score: u.weight * (1 + reach), mid: Math.abs((depth.get(id) ?? 0) - deepest / 2), id };
			if (!best || cand.score > best.score || (cand.score === best.score && (cand.mid < best.mid || (cand.mid === best.mid && cand.id < best.id)))) best = cand;
		}
		return best?.q ?? null;
	}

	/** Recomputes what the learner sees: the current question, "about N more" and the live plan minutes. */
	function refresh(r: Run) {
		const s = r.s;
		const q = s.status === 'ready' && s.mode === 'questions' ? nextQuestion(r) : null;
		const unit = q ? db.units.find((u) => u.id === q.unitId) : undefined;
		s.current = q
			? { id: q.id, unitId: q.unitId, unitTitle: unit?.title ?? '', tier: q.tier, kind: q.kind, prompt: q.prompt, choices: q.choices, struggling: unitStruggling(q.unitId) }
			: null;
		const open = s.beliefs.filter((b) => !b.settled && !!r.bank.some((x) => x.unitId === b.unitId)).length;
		s.remainingEstimate = q ? Math.max(1, Math.min(questionCap(s.unitIds.length) - s.answered, r.stage.size + Math.ceil(open * 0.55))) : 0;
		s.planMinutesNow = learningMinutes(s.courseId, beliefLevels(r));
	}
	const changed = (r: Run) => emit({ type: 'primingChanged', courseId: r.s.courseId, sessionId: r.s.id });

	function gradePriming(q: BankQuestion, response: string): boolean {
		return response.trim() === q.answer;
	}
	const shown = (q: BankQuestion, response: string) => q.choices[Number(response)] ?? response;

	function startRun(cid: string, body: { unitIds?: string[]; mode?: PrimingMode | null }): PrimingSession {
		const c = course(cid);
		const open = openRun(cid);
		if (open) return clone(open.s);
		const us = unitsOf(cid);
		if (!us.length) throw new Error('This course has no units yet.');
		const scope = body.unitIds?.length ? us.filter((u) => body.unitIds!.includes(u.id)) : us;
		// a course placed before, or units picked by hand, is checked again: what is mastered is asked about too
		const again = c.priming === 'done' || !!body.unitIds?.length;
		const mode: PrimingMode = body.mode ?? (db.agent.available ? 'questions' : 'selfSort');
		const r: Run = {
			s: {
				id: id('prime'),
				courseId: cid,
				mode,
				status: 'ready',
				unitIds: scope.map((u) => u.id),
				beliefs: scope.map((u) =>
					proven(u)
						? { unitId: u.id, level: 'known', settled: !again, source: 'proven', asked: 0, missedObjectives: [] }
						: { unitId: u.id, level: null, settled: false, source: 'unreached', asked: 0, missedObjectives: [] }
				),
				current: null,
				feedback: null,
				flagged: [],
				answered: 0,
				remainingEstimate: 0,
				planMinutesBefore: learningMinutes(cid),
				planMinutesNow: 0,
				error: '',
				createdAt: now()
			},
			prev: c.priming,
			bank: mode === 'questions' ? scope.filter((u) => again || !proven(u)).flatMap(bankFor) : [],
			asked: new Set(),
			stage: new Map(),
			coreObjective: new Map(),
			noKnown: new Set(),
			misses: [],
			notes: new Map(),
			timers: [],
			waiting: null
		};
		runs.set(r.s.id, r);
		c.priming = 'inProgress';
		// an existing course's questions are written now, about eight units at a time; the first batch opens it
		const banked = db.banked.get(cid) ?? new Set<string>();
		db.banked.set(cid, banked);
		const order = topoOrder(scope, prereqsOf(cid));
		const missing = order.filter((uid) => r.bank.some((q) => q.unitId === uid) && !banked.has(uid));
		if (mode === 'questions' && missing.length) {
			r.s.status = 'preparing';
			for (let i = 0; i * 8 < missing.length; i++) {
				const batch = missing.slice(i * 8, i * 8 + 8);
				r.timers.push(
					window.setTimeout(
						() => {
							if (r.s.status !== 'preparing' && r.s.status !== 'ready') return;
							for (const uid of batch) banked.add(uid);
							r.s.status = 'ready';
							refresh(r);
							changed(r);
						},
						4000 + i * 3500
					)
				);
			}
		}
		refresh(r);
		changed(r);
		emit({ type: 'courseChanged', courseId: cid });
		return clone(r.s);
	}

	/** Grades an answer given with how sure (before the reveal) and shows it back; it counts once the learner goes on. */
	function answerRun(sid: string, a: PrimingAnswer): PrimingSession {
		const r = run(sid);
		if (r.waiting?.q.id === a.questionId) return clone(r.s);
		if (r.waiting) throw new Error('Go on from the last answer first.');
		const q = r.bank.find((x) => x.id === a.questionId);
		if (!q || r.s.current?.id !== q.id) throw new Error('That question was already answered. The next one is on screen.');
		if (a.dontKnow && a.notSure) throw new Error('Answer either “I haven’t learned this yet” or “Not sure”, not both.');
		const notSure = !!a.notSure;
		const passed = a.dontKnow || notSure;
		const sure = passed ? null : (a.sure ?? null);
		if (!passed && sure === null) throw new Error('Set how sure you are, from 1 to 10, before checking.');
		if (sure !== null && (sure < 1 || sure > 10)) throw new Error('How sure is a number from 1 to 10.');
		const response = passed ? '' : a.response;
		r.waiting = { q, response, sure, correct: !passed && gradePriming(q, response), dontKnow: a.dontKnow, notSure };
		r.s.feedback = { question: clone(r.s.current), response, sure, correct: r.waiting.correct, dontKnow: a.dontKnow, notSure, answer: q.answer, explanation: q.explanation };
		changed(r);
		return clone(r.s);
	}

	/** Makes the waiting answer count, its `sure` read as cram-core does: 1–4 guess, 5–7 unsure, 8–10 sure. */
	function countAnswer(r: Run, note = '') {
		const w = r.waiting;
		if (!w) return;
		r.waiting = null;
		r.s.feedback = null;
		const q = w.q;
		const uid = q.unitId;
		r.asked.add(q.id);
		if (note) r.notes.set(q.id, note);
		r.s.answered++;
		const held = holds(r, uid);
		belief(r, uid).asked++;
		const coreObj = r.coreObjective.get(uid) ?? q.objective;
		if (held && w.correct) {
			// it passed its own quiz already: a right answer holds it, however sure
			settle(r, uid, 'known', 'proven');
			if (q.tier === 'core' && (w.sure ?? 0) >= 8) spread(r, uid, 'known');
		} else if (w.dontKnow) {
			settle(r, uid, 'new', 'asked');
			spread(r, uid, 'new');
		} else if (w.notSure) {
			// seen it, can't answer: some of it, missing this objective (and the Core one after a miss there); spreads nowhere
			settle(r, uid, 'partial', 'asked', [...new Set(q.tier === 'recall' ? [coreObj, q.objective] : [q.objective])]);
		} else {
			const right = w.correct;
			const isSure = w.sure !== null && w.sure >= 8;
			if (!right && isSure) {
				r.noKnown.add(uid);
				r.misses.push({ unitId: uid, prompt: q.prompt, response: shown(q, w.response), answer: shown(q, q.answer), explanation: q.explanation, note });
			}
			const has = (tier: PrimingTier) => r.bank.some((x) => x.unitId === uid && x.tier === tier && !r.asked.has(x.id));
			if (q.tier === 'core') {
				r.coreObjective.set(uid, q.objective);
				if (right && isSure) {
					settle(r, uid, 'known', 'asked');
					spread(r, uid, 'known');
				} else if (right) {
					if (has('stretch')) r.stage.set(uid, 'stretch');
					else settle(r, uid, 'partial', 'asked');
				} else if (has('recall')) r.stage.set(uid, 'recall');
				else {
					settle(r, uid, 'new', 'asked');
					spread(r, uid, 'new');
				}
			} else if (q.tier === 'stretch') {
				if (right && !r.noKnown.has(uid)) {
					settle(r, uid, 'known', 'asked');
					spread(r, uid, 'known');
				} else settle(r, uid, 'partial', 'asked', right ? [] : [q.objective]);
			} else if (right) settle(r, uid, 'partial', 'asked', [coreObj]);
			else {
				settle(r, uid, 'new', 'asked');
				spread(r, uid, 'new');
			}
		}
	}

	function nextRun(sid: string, n: PrimingNext): PrimingSession {
		const r = run(sid);
		if (r.asked.has(n.questionId)) return clone(r.s);
		const note = (n.note ?? '').trim();
		if ([...note].length > 2000) throw new Error('Keep the note under 2000 characters.');
		if (r.waiting?.q.id !== n.questionId) throw new Error('That answer isn’t the one on screen. Reload to see where you are.');
		countAnswer(r, note);
		refresh(r);
		changed(r);
		return clone(r.s);
	}

	/**
	 * "I'm struggling with this": the question stays; its unit moves up the plan and the tutor starts there. The mark
	 * is the unit's: every question of it shows it, and taking it back clears the whole unit.
	 */
	function strugglingRun(sid: string, f: StrugglingWith): PrimingSession {
		const r = run(sid);
		const ours = r.s.current?.id === f.questionId || r.asked.has(f.questionId) || r.waiting?.q.id === f.questionId;
		if (!ours) throw new Error('That question isn’t part of this session.');
		const unitId = r.bank.find((x) => x.id === f.questionId)?.unitId ?? r.waiting?.q.unitId ?? r.s.current?.unitId ?? '';
		if (f.struggling) strugglingQuestions.add(f.questionId);
		else clearStruggling(unitId);
		if (r.s.current?.unitId === unitId) r.s.current.struggling = f.struggling;
		if (r.s.feedback?.question.unitId === unitId) r.s.feedback.question.struggling = f.struggling;
		changed(r);
		emit({ type: 'graphChanged', courseId: r.s.courseId });
		return clone(r.s);
	}

	/** Flags the question on screen, or takes a flag of this session off. The demo has no writer: the unit's other
	 * questions go on. */
	function flagRun(sid: string, qid: string, flagged: boolean): PrimingSession {
		const r = run(sid);
		if (flagged) {
			if (r.s.current?.id !== qid && r.waiting?.q.id !== qid) throw new Error('Only the question on screen can be flagged.');
			if (r.waiting?.q.id === qid) {
				r.waiting = null;
				r.s.feedback = null;
			}
			r.asked.add(qid);
			r.s.flagged = [...r.s.flagged, qid];
		} else {
			if (!r.s.flagged.includes(qid)) throw new Error('That question wasn’t flagged in this session.');
			r.asked.delete(qid);
			r.s.flagged = r.s.flagged.filter((x) => x !== qid);
		}
		refresh(r);
		changed(r);
		return clone(r.s);
	}

	function finishRun(sid: string): PrimingResult {
		const r = run(sid);
		// "Good enough" while an answer's feedback shows: it counts, with the how-sure it was given with
		countAnswer(r);
		const cid = r.s.courseId;
		const c = course(cid);
		const t = now();
		const readyDay = (p: Plan) => (c.examAt ? ([...p.days].reverse().find((d) => d.items.some((i) => ['learn', 'checkpoint', 'proveIt'].includes(i.kind)))?.day ?? null) : null);
		const before = readyDay(plan(cid));
		const scope = unitsOf(cid).filter((u) => r.s.unitIds.includes(u.id));
		const back: string[] = [];
		for (const u of scope) {
			const b = belief(r, u.id);
			if (proven(u)) {
				// only a miss on it, or the learner's own word, takes back what a quiz proved
				if (b.level === 'known' || b.source === 'proven' || b.source === 'unreached') continue;
				back.push(u.id);
			}
			setPrior(u, b.settled && b.level ? { level: b.level, source: b.source, missedObjectives: b.missedObjectives, at: t } : { level: 'new', source: 'unreached', missedObjectives: [], at: t });
			if (u.prior?.level !== 'known') continue;
			// a known unit's cards come back spaced, as after one Good review today, not daily
			for (const card of db.cards)
				if (card.unitId === u.id && card.memory.reps === 0) {
					card.memory = { phase: 'review', stability: 3.2, difficulty: 5, due: t + 3 * DAY, lastReview: t, reps: 1, lapses: 0 };
					db.seeded.add(card.id);
				}
		}
		for (const x of r.timers) clearTimeout(x);
		c.priming = 'done';
		Object.assign(r.s, { status: 'done', current: null, remainingEstimate: 0, planMinutesNow: learningMinutes(cid) });
		const known = scope.filter(knownUnproven);
		let proveItQuizId: string | null = null;
		if (known.length) {
			const q: Quiz = {
				id: id('quiz'),
				courseId: cid,
				title: 'Prove it',
				config: { ...defaultPlacement(c, known.map((u) => u.id)), count: known.length * 2 },
				status: 'writing',
				questions: [],
				answers: [],
				score: null,
				passed: null,
				createdAt: t,
				startedAt: null,
				finishedAt: null,
				error: ''
			};
			db.quizzes.push(q);
			proveItQuizId = q.id;
			void wait(1500).then(() => {
				q.questions = known.flatMap((u) =>
					bankFor(u)
						.filter((x) => x.tier !== 'recall')
						.map(({ tier, ...x }) => ({ ...x, id: id('q'), difficulty: tier === 'stretch' ? 2 : 1 }))
				);
				if (!q.questions.length) q.questions = questionsFor(cid, { ...q.config, kinds: ['mcq'] });
				q.status = 'ready';
				emit({ type: 'quizChanged', courseId: cid, quizId: q.id });
			});
		}
		const counts = { known: 0, partial: 0, new: 0 };
		for (const u of scope) counts[proven(u) ? 'known' : (u.prior?.level ?? 'new')]++;
		changed(r);
		emit({ type: 'graphChanged', courseId: cid });
		emit({ type: 'cardsChanged', courseId: cid, unitId: null });
		emit({ type: 'planChanged', courseId: cid });
		return clone({ session: r.s, ...counts, back, confidentMisses: r.misses, proveItQuizId, readyBefore: before, readyAfter: readyDay(plan(cid)) });
	}

	/** Prove it's settings: a placement check, no feedback until the end, the course's mastery bar. */
	const defaultPlacement = (c: Course, unitIds: string[]): QuizConfig => ({
		kind: 'placement',
		unitIds,
		includePrereqs: false,
		count: unitIds.length * 2,
		kinds: ['mcq'],
		difficulty: 'mixed',
		timeLimitMin: null,
		passMark: c.settings.masteryThreshold,
		feedback: 'end',
		askConfidence: false,
		shuffle: true,
		instructions: ''
	});

	/**
	 * A placement (Prove it too) decides each unit it asked about: passed units are tested out; the rest become
	 * refreshers on what was missed, even if they were mastered.
	 */
	function gradePlacement(q: Quiz) {
		const { counted } = tally(q);
		const { out } = placed(q);
		for (const uid of q.config.unitIds) {
			const u = db.units.find((x) => x.id === uid);
			const qs = counted.filter((x) => x.unitId === uid);
			if (!u || !qs.length) continue;
			const scores = qs.map((x) => q.answers.find((a) => a.questionId === x.id)?.score ?? 0);
			const score = scores.reduce((s, x) => s + x, 0) / scores.length;
			db.checkpoints.push({ unitId: uid, score, passed: out.includes(uid), at: now() });
			if (out.includes(uid)) {
				if (proven(u)) continue;
				u.testedOut = true;
				u.prior = { level: 'known', source: 'proven', missedObjectives: [], at: now() };
			} else {
				const missed = [...new Set(qs.filter((_, i) => scores[i] < 1).map((x) => x.objective))];
				setPrior(u, { level: 'partial', source: 'proven', missedObjectives: missed, at: now() });
				for (const card of db.cards)
					if (card.unitId === uid && db.seeded.has(card.id) && card.memory.reps === 1) {
						card.memory = { phase: 'new', stability: 0, difficulty: 0, due: now(), lastReview: null, reps: 0, lapses: 0 };
						db.seeded.delete(card.id);
					}
			}
		}
		emit({ type: 'graphChanged', courseId: q.courseId });
		emit({ type: 'cardsChanged', courseId: q.courseId, unitId: null });
		emit({ type: 'planChanged', courseId: q.courseId });
	}

	function insights(cid: string): Insights {
		const c = course(cid);
		const t = now();
		const today = startOfToday(t);
		const end = c.examAt ? startOfToday(c.examAt) : today + 30 * DAY;
		const reviewed = db.cards.filter((x) => unitsOf(cid).some((u) => u.id === x.unitId) && x.memory.phase !== 'new');
		const forecast = [];
		for (let d = today; d <= end; d += DAY) {
			const at = d + 12 * HOUR;
			forecast.push({ day: dayKey(d), recall: reviewed.length ? reviewed.reduce((s, x) => s + recall(x.memory, at), 0) / reviewed.length : 1 });
		}
		const logs = db.logs.filter((l) => unitsOf(cid).some((u) => u.id === l.unitId));
		const calibration = (['guess', 'unsure', 'sure'] as const).map((conf) => {
			const ls = logs.filter((l) => l.confidence === conf);
			return { confidence: conf, total: ls.length, correct: ls.filter((l) => l.rating !== 'again').length };
		});
		const activity = [];
		for (let d = today - 29 * DAY; d <= today; d += DAY) {
			const n = logs.filter((l) => l.at >= d && l.at < d + DAY).length;
			activity.push({ day: dayKey(d), reviews: n, minutes: Math.round(n * 0.4) });
		}
		return {
			forecast,
			dueWeek: db.cards.filter((x) => unitsOf(cid).some((u) => u.id === x.unitId) && !x.suspended && x.memory.phase !== 'new' && x.memory.due <= t + 7 * DAY).length,
			calibration,
			mistakes: [
				{
					unitId: 'u_curves',
					prompt: 'Arc length of $\\mathbf r(t)=\\langle 3t, 4t\\rangle$ for $0\\le t\\le 2$?',
					response: '5',
					correct: '10',
					confident: true,
					at: t - 7 * DAY,
					cardId: null,
					questionId: 'q3',
					note: ''
				},
				{
					unitId: 'u_planes',
					prompt: 'Equation of the plane through $(x_0,y_0,z_0)$ with normal $\\langle a,b,c\\rangle$?',
					response: '$ax + by + cz = 0$',
					correct: '$a(x-x_0)+b(y-y_0)+c(z-z_0)=0$',
					confident: true,
					at: t - 2 * DAY,
					cardId: 'c_planes_0',
					questionId: null,
					note: ''
				},
				{
					unitId: 'u_cross',
					prompt: 'Volume of the parallelepiped spanned by $\\mathbf a,\\mathbf b,\\mathbf c$?',
					response: '$|\\mathbf a\\times\\mathbf b|$',
					correct: '$|\\mathbf a\\cdot(\\mathbf b\\times\\mathbf c)|$',
					confident: false,
					at: t - 3 * DAY,
					cardId: 'c_cross_1',
					questionId: null,
					note: ''
				}
			],
			weakObjectives: [
				{ unitId: 'u_curves', objective: 'Compute arc length', score: 0.5, attempts: 2 },
				{ unitId: 'u_planes', objective: 'Compute the distance from a point to a plane', score: 0.62, attempts: 4 },
				{ unitId: 'u_multi', objective: 'Show a limit does not exist with two paths', score: 0.75, attempts: 4 }
			],
			activity
		};
	}

	/** Streams an agent reply into a chat, then stores it: the same events the server sends. */
	async function reply(chat: Chat, text: string, extra: Partial<ChatMessage> = {}) {
		chat.status = 'working';
		emit({ type: 'chatStatus', chatId: chat.id, status: 'working', error: '' });
		const mid = id('m');
		const words = text.split(/(?<=\s)/);
		for (const w of words) {
			if (chat.status !== 'working') return;
			await wait(28);
			emit({ type: 'chatDelta', chatId: chat.id, messageId: mid, delta: w });
		}
		const msg: ChatMessage = { id: mid, chatId: chat.id, author: 'agent', text, tool: null, widget: null, at: now(), entryId: `e_${mid}`, ...extra };
		db.messages.push(msg);
		emit({ type: 'chatMessage', message: msg });
		chat.status = (msg.widget && !msg.widget.reply) || (msg.lesson?.awaits && !msg.lesson.response) ? 'asking' : 'ready';
		chat.updatedAt = now();
		emit({ type: 'chatStatus', chatId: chat.id, status: chat.status, error: '' });
		if (chat.role === 'builder') {
			db.mapBuilt.set(chat.courseId, now());
			emit({ type: 'graphChanged', courseId: chat.courseId });
		}
	}

	function note(chat: Chat, summary: string, name = 'tool') {
		const msg: ChatMessage = { id: id('m'), chatId: chat.id, author: 'system', text: '', tool: { name, summary, ok: true }, widget: null, at: now(), entryId: '' };
		db.messages.push(msg);
		emit({ type: 'chatMessage', message: msg });
	}

	/** Pictures sent in this demo session, by `ChatImage` name (the seeded one is `DEMO_PICTURE`). */
	const pictureUrls = new Map<string, string>();

	/** What the demo's agent says first to a message with pictures. */
	const sawPictures = (pictures: Blob[]) =>
		pictures.length
			? `I can see your ${pictures.length === 1 ? 'picture' : `${pictures.length} pictures`}. In the demo I can’t read them, but the real tutor works from what’s in them: the problem, your steps, where it went wrong.\n\n`
			: '';

	function learner(chat: Chat, text: string, pictures: Blob[] = []) {
		const mid = id('m');
		const images = pictures.map((p, i) => {
			const name = `${mid}-${i + 1}.${p.type === 'image/jpeg' ? 'jpg' : (p.type.split('/')[1] ?? 'png')}`;
			pictureUrls.set(name, URL.createObjectURL(p));
			return { name, mime: p.type };
		});
		const msg: ChatMessage = { id: mid, chatId: chat.id, author: 'learner', text, tool: null, widget: null, at: now(), entryId: '', images };
		db.messages.push(msg);
		emit({ type: 'chatMessage', message: msg });
	}

	/** The right choice of each tutor question the fixture asks (the server keeps it with the open call). */
	const widgetKeys = new Map<string, { answer: string; why: string }>([
		['w_choice', { answer: '$xe^{xy}$', why: 'Freeze $x$: $e^{xy}$ is $e^{(\\text{const})\\cdot y}$, so the chain rule brings down $x$. $ye^{xy}$ is $g_x$.' }]
	]);
	const PROJECTION_WHY = '$\\operatorname{proj}_{\\vec b}\\vec a = \\dfrac{\\vec a\\cdot\\vec b}{|\\vec b|^2}\\,\\vec b$: divide by the **squared** length, and the result is a multiple of $\\vec b$, not a number.';

	/** The tutor's projection problem, faded: the first step is done. Multiple choice, like every question. */
	function projectionProblem(
		prompt = 'Project $\\vec a = \\langle 4, 2\\rangle$ onto $\\vec b = \\langle 0, 3\\rangle$. Done for you: $\\vec a\\cdot\\vec b = 6$. Finish it.',
		choices = ['$\\langle 0, 2\\rangle$', '$\\langle 0, 6\\rangle$', '$2$', '$\\langle 0, \\tfrac23\\rangle$'],
		right = 0
	): Widget {
		const w: Widget = { id: id('w'), kind: 'choice', prompt, choices, askConfidence: true, askThinking: true, reply: null };
		widgetKeys.set(w.id, { answer: choices[right], why: PROJECTION_WHY });
		return w;
	}

	function anotherExample(l: LessonStep): LessonStep {
		return {
			...clone(l),
			id: id('l'),
			title: 'One more: a vector in three dimensions',
			explanation: 'Nothing changes in 3D: dot product on top, squared length below, times $\\vec b$.',
			picture: '',
			workedExample: [
				{ step: '$\\vec a = \\langle 2, 0, 1\\rangle$, $\\vec b = \\langle 1, 2, 2\\rangle$', why: 'Three components each.' },
				{ step: '$\\vec a\\cdot\\vec b = 2 + 0 + 2 = 4$, $|\\vec b|^2 = 9$', why: 'The two numbers the formula needs.' },
				{ step: '$\\operatorname{proj}_{\\vec b}\\vec a = \\tfrac49\\langle 1, 2, 2\\rangle$', why: 'Leave it as a multiple of $\\vec b$.' }
			],
			response: null
		};
	}

	function differently(l: LessonStep): LessonStep {
		return {
			...anotherExample(l),
			title: 'The same idea with numbers first',
			explanation:
				'Walk along $\\vec b$ one unit at a time. $\\dfrac{\\vec a\\cdot\\vec b}{|\\vec b|}$ is how far you get before you are right under the tip of $\\vec a$; the projection is that far along $\\vec b$.'
		};
	}

	const STUCK: Record<Exclude<StuckRung, 'solution'>, string> = {
		hint: 'Hint: you already have $\\vec a\\cdot\\vec b$. The formula needs one more number from $\\vec b$ alone.',
		step: 'Next step: $|\\vec b|^2 = 0^2 + 3^2 = 9$, because the formula divides by the squared length of $\\vec b$. Now finish it.'
	};

	/** The stuck ladder: a hint or the next step, then the same problem; the solution, then a similar one. */
	async function stuckReply(chat: Chat, prompt: string, rung: StuckRung) {
		if (rung !== 'solution') {
			await reply(chat, STUCK[rung], { widget: projectionProblem(prompt) });
			return;
		}
		await reply(chat, '', {
			lesson: {
				id: id('l'),
				title: 'The whole solution',
				explanation: 'Here is every step of that problem.',
				picture: '',
				workedExample: [
					{ step: '$\\vec a\\cdot\\vec b = 4\\cdot0 + 2\\cdot3 = 6$', why: 'Matching components, added.' },
					{ step: '$|\\vec b|^2 = 9$', why: 'Squared length of $\\vec b$.' },
					{ step: '$\\operatorname{proj}_{\\vec b}\\vec a = \\tfrac69\\langle 0, 3\\rangle = \\langle 0, 2\\rangle$', why: 'The shadow is the $y$-part of $\\vec a$.' }
				],
				objective: 'Find the projection of one vector onto another',
				outlineStep: 1,
				awaits: false,
				response: null
			}
		});
		await reply(chat, 'A similar one, on your own.', {
			widget: projectionProblem('Project $\\vec a = \\langle 5, 1\\rangle$ onto $\\vec b = \\langle 2, 0\\rangle$.', ['$\\langle 10, 0\\rangle$', '$\\langle 5, 0\\rangle$', '$5$', '$\\langle \\tfrac52, 0\\rangle$'], 1)
		});
	}

	function cannedReply(chat: Chat, said: string): string {
		const unit = db.units.find((u) => chat.unitIds.includes(u.id));
		if (chat.role === 'builder') return 'Done. I re-read the sources and kept the map as it is; nothing in them contradicts the current prerequisites.';
		if (/why|how/i.test(said))
			return `Good question. Think of it this way: ${unit ? `in **${unit.title}**, ` : ''}every step is a one-variable idea applied while everything else stands still. For example $\\dfrac{\\partial}{\\partial y}\\big(x^2y\\big) = x^2$, because $x^2$ is just a coefficient when only $y$ moves.`;
		return `Here’s the core of ${unit ? `**${unit.title}**` : 'it'} in one line: $f_x(a,b) = \\lim_{h\\to0}\\frac{f(a+h,b)-f(a,b)}{h}$. Try the next widget when you’re ready, or select any sentence to branch off with a side question.`;
	}

	/** A Tutor chat started without a unit asks what to learn, with a few units worth the time now. */
	function openTutorAsk(chat: Chat): string {
		const open = unitsOf(chat.courseId)
			.filter((u) => u.masteredAt === null)
			.slice(0, 3)
			.map((u) => `**${u.title}**`);
		const some = open.length > 1 ? `${open.slice(0, -1).join(', ')} or ${open.at(-1)}` : (open[0] ?? '');
		return `What do you want to learn?${some ? ` Worth your time now: ${some}.` : ''} Or name anything in the course, and say how deep.`;
	}

	/** Like the server's `attach_unit`: a Tutor without a unit links itself to the unit its topic belongs to. */
	function attachTopic(chat: Chat, said: string) {
		if (chat.role !== 'tutor' || chat.unitIds.length) return;
		const words = said.toLowerCase().match(/[a-z]{4,}/g) ?? [];
		const best = unitsOf(chat.courseId)
			.map((u) => ({ u, n: words.filter((w) => u.title.toLowerCase().includes(w)).length }))
			.filter((x) => x.n > 0)
			.sort((a, b) => b.n - a.n)[0]?.u;
		if (!best) return;
		chat.unitIds = [best.id];
		if (chat.title === 'Tutor') chat.title = `Learning ${best.title}`;
		note(chat, `Linked this chat to ${best.title}`, 'attach_unit');
		emit({ type: 'graphChanged', courseId: chat.courseId });
	}

	/** A quick cram's tutor: reads what was added, gives the topic objectives, pins a short plan and teaches step one. */
	async function quickTutor(chat: Chat) {
		chat.status = 'working';
		emit({ type: 'chatStatus', chatId: chat.id, status: 'working', error: '' });
		const unit = db.units.find((u) => chat.unitIds.includes(u.id));
		const read = db.sources.filter((s) => s.courseId === chat.courseId);
		await wait(600);
		if (read.length) note(chat, `Read ${read.map((s) => s.name).join(', ')}`, 'read');
		const objectives = ['Say what the idea is and when it applies', 'Work one example through, step by step', 'Spot the usual mistake before it costs you'];
		if (unit) {
			unit.objectives = objectives;
			emit({ type: 'graphChanged', courseId: chat.courseId });
			note(chat, `Gave ${unit.title} 3 objectives`, 'update_unit');
		}
		const topic = unit?.title ?? 'this';
		await reply(chat, '', {
			outline: {
				current: 0,
				steps: [
					{ title: 'The idea', objective: objectives[0], minutes: 6 },
					{ title: 'One worked through', objective: objectives[1], minutes: 8 },
					{ title: 'Your turn', objective: objectives[2], minutes: 6 }
				]
			}
		});
		await reply(chat, `About 20 minutes on **${topic}**${read.length ? ', from what you added' : ''}. First the idea, then one worked through, then one on your own.`);
		await reply(chat, '', {
			lesson: {
				id: id('l'),
				title: `${topic}: the idea first`,
				explanation: `Demo data: here the tutor explains **${topic}** in a few plain sentences (what it is, why it works, when you reach for it), in your material’s notation and citing it, before asking you anything.`,
				picture: '',
				workedExample: [
					{ step: 'Write down what the problem gives you and what it asks for', why: 'Naming both tells you which tool fits.' },
					{ step: 'Apply the one rule this topic is about', why: 'Each step is the rule, used once.' },
					{ step: 'Check the answer against a quick estimate', why: 'Catches the usual slip before it costs marks.' }
				],
				objective: objectives[0],
				outlineStep: 0,
				awaits: true,
				response: null
			}
		});
	}

	/** Lessons planned from a quiz: per chat, its outline message and the missed question each step teaches. */
	const quizLessons = new Map<string, { outline: ChatMessage; steps: Question[] }>();

	/** The newest finished quiz with a miss on one of the chat's units: what a Tutor chat plans from (`latestQuiz`). */
	function missedQuiz(chat: Chat): Quiz | undefined {
		return db.quizzes
			.filter((q) => q.status === 'done' && q.questions.some((x) => chat.unitIds.includes(x.unitId) && !(q.answers.find((a) => a.questionId === x.id)?.score === 1)))
			.sort((a, b) => (b.finishedAt ?? 0) - (a.finishedAt ?? 0))[0];
	}

	function quizStep(q: Question, i: number): LessonStep {
		return {
			id: id('l'),
			title: q.objective,
			explanation: `Demo data: the tutor teaches this from scratch, then the question you missed. ${q.explanation}`,
			picture: '',
			workedExample: [
				{ step: q.prompt, why: 'The question from your quiz.' },
				{ step: `Answer: ${q.choices[Number(q.answer)] ?? q.answer}`, why: q.explanation }
			],
			objective: q.objective,
			outlineStep: i,
			awaits: true,
			response: null
		};
	}

	/** A Tutor lesson planned from the quiz: one step per missed objective, sure misses and their comments first. */
	async function quizTutor(chat: Chat, quiz: Quiz) {
		const answer = (x: Question) => quiz.answers.find((a) => a.questionId === x.id);
		const misses = quiz.questions
			.filter((x) => chat.unitIds.includes(x.unitId) && answer(x)?.score !== 1)
			.sort((a, b) => Number(answer(b)?.confidence === 'sure') - Number(answer(a)?.confidence === 'sure'));
		const steps = misses.filter((x, i) => misses.findIndex((y) => y.objective === x.objective) === i).slice(0, 3);
		await reply(chat, '', { outline: { current: 0, steps: steps.map((x) => ({ title: x.objective, objective: x.objective, minutes: 6 })) } });
		const outline = db.messages.findLast((m) => m.chatId === chat.id && m.outline)!;
		quizLessons.set(chat.id, { outline, steps });
		const sure = steps.filter((x) => answer(x)?.confidence === 'sure');
		const said = steps.map((x) => answer(x)?.note).filter(Boolean);
		await reply(
			chat,
			`From **${quiz.title}**: you missed ${steps.length === 1 ? 'one objective' : `${steps.length} objectives`}.${sure.length ? ` You were sure about *${sure[0].objective}*, so we start there.` : ''}${said.length ? ` You said: “${said[0]}”. Let’s fix exactly that.` : ''}`
		);
		await reply(chat, '', { lesson: quizStep(steps[0], 0) });
	}

	/** The next step of a quiz lesson, or its end: every step done, and the Tutor offers What's next. */
	async function quizLessonNext(chat: Chat, done: number) {
		const l = quizLessons.get(chat.id)!;
		l.outline.outline = { ...l.outline.outline!, current: done + 1 };
		emit({ type: 'chatMessage', message: clone(l.outline) });
		if (done + 1 < l.steps.length) await reply(chat, 'Good. Next one.', { lesson: quizStep(l.steps[done + 1], done + 1) });
		else await reply(chat, 'That’s everything you missed on the quiz. Retake the checkpoint when you like; for now, pick what to learn next below.');
	}

	/** A new course's map grows unit by unit while the builder "reads"; with videos it then finds a few per unit. */
	async function buildMap(cid: string, chat: Chat, videos: Videos = 'off') {
		await wait(500);
		note(chat, `Read ${db.sources.filter((s) => s.courseId === cid).length || 'no'} source files`, 'read');
		const seeds = UNITS.slice(0, 7);
		const made: string[] = [];
		for (const s of seeds) {
			await wait(650);
			const uid = id('u');
			made.push(uid);
			db.units.push({
				id: uid,
				courseId: cid,
				title: s.title,
				summary: s.summary,
				objectives: s.objectives,
				estMinutes: s.est,
				weight: s.weight,
				sourceRefs: [],
				module: s.module,
				pos: null,
				testedOut: false,
				masteredAt: null,
				startedAt: null,
				prior: null,
				createdAt: now()
			});
			const k = made.length - 1;
			if (k > 0) db.prereqs.push({ from: made[k === 2 ? 0 : k - 1], to: uid });
			emit({ type: 'graphChanged', courseId: cid });
		}
		note(chat, `Created ${seeds.length} units with ${seeds.length - 1} prerequisites`, 'create_units');
		if (videos !== 'off') {
			for (const uid of made.slice(0, 3)) {
				const u = db.units.find((x) => x.id === uid);
				if (!u) continue;
				await wait(600);
				note(chat, `Searched the web for “${u.title} explained”`, 'web_search');
				const length = videos === 'short' ? '6:12' : '24:05';
				const s: Source = {
					id: id('src'),
					courseId: cid,
					name: `${u.title}, explained (${length})`,
					kind: 'link',
					path: `https://www.youtube.com/results?search_query=${encodeURIComponent(`${u.title} explained`)}`,
					bytes: 0,
					addedAt: now()
				};
				db.sources.push(s);
				u.sourceRefs = [...u.sourceRefs, { sourceId: s.id, locator: `video, ${length}` }];
				note(chat, `Added a link: ${s.name}`, 'add_link');
				emit({ type: 'graphChanged', courseId: cid });
			}
		}
		// a new course's priming questions are written while the builder wraps up, so Start opens straight away
		db.banked.set(cid, new Set([...(db.banked.get(cid) ?? []), ...made]));
		await reply(
			chat,
			'The map is ready: start at the left. Each unit unlocks once its checkpoint is passed.\n\nBefore I plan, let’s find what you already know. It takes about 10 minutes: press **Start** on the card on the map.'
		);
		emit({ type: 'planChanged', courseId: cid });
	}

	function questionsFor(cid: string, cfg: QuizConfig): Question[] {
		const scope = cfg.unitIds.length ? cfg.unitIds : unitsOf(cid).map((u) => u.id);
		const withPre = cfg.includePrereqs ? [...new Set([...scope, ...scope.flatMap((u) => ancestors(prereqsOf(cid), u).slice(0, 2))])] : scope;
		const pool = db.cards.filter((c) => withPre.includes(c.unitId));
		const units = withPre.map((u) => db.units.find((x) => x.id === u)!).filter(Boolean);
		const qs: Question[] = [];
		for (let i = 0; i < cfg.count; i++) {
			const c = pool[i % Math.max(1, pool.length)];
			const u = c ? db.units.find((x) => x.id === c.unitId)! : units[i % units.length];
			// every question is multiple choice: a card's answer among others, or the unit's idea among other units'
			const others = c ? pool.filter((x) => x.id !== c.id && x.back).slice(i, i + 3).map((x) => x.back) : [];
			const fromCard = !!c && i % 2 === 0 && others.length >= 2;
			const right = fromCard ? c.back || clozeAnswers(c.front)[0] || 'None of these' : u.summary;
			const wrong = fromCard ? others : db.units.filter((x) => x.id !== u.id && x.summary).slice(i % 3, (i % 3) + 3).map((x) => x.summary);
			const choices = [right, ...wrong].slice(0, 4);
			const at = i % choices.length;
			[choices[0], choices[at]] = [choices[at], choices[0]];
			qs.push({
				id: id('q'),
				unitId: u.id,
				kind: 'mcq',
				prompt: fromCard ? c.front.replace(/\{\{[^}]+\}\}/g, '\\_\\_\\_') : `Which is the key idea of **${u.title}**?`,
				choices,
				answer: String(at),
				tolerance: 0,
				explanation: (fromCard && c.explanation) || u.summary,
				objective: u.objectives[i % Math.max(1, u.objectives.length)] ?? u.title,
				difficulty: 2
			});
		}
		return qs;
	}

	function autoGrade(q: Question, response: string): number | null {
		switch (q.kind) {
			case 'mcq':
			case 'trueFalse':
				return response.trim() === q.answer ? 1 : 0;
			case 'multiSelect': {
				const norm = (s: string) => s.split(',').map((x) => x.trim()).filter(Boolean).sort().join(',');
				return norm(response) === norm(q.answer) ? 1 : 0;
			}
			case 'numeric': {
				const a = Number(q.answer);
				const r = Number(response.replace(/,/g, ''));
				if (!Number.isFinite(r)) return 0;
				return Math.abs(r - a) <= Math.abs(a) * Math.max(q.tolerance, 1e-9) + 1e-9 ? 1 : 0;
			}
			case 'short':
			case 'cloze':
				return sameAnswer(q.answer, response) ? 1 : null;
			default:
				return null;
		}
	}

	/** Like the server: every answer they were sure about and didn't get fully right becomes a card due in a minute. */
	function seedSureMisses(q: Quiz) {
		const t = now();
		for (const question of q.questions) {
			const a = q.answers.find((x) => x.questionId === question.id);
			if (a?.confidence !== 'sure' || a.score === null || a.score >= 1) continue;
			const u = db.units.find((x) => x.id === question.unitId);
			if (!u) continue;
			// like the server: made by the tutor, with the choices on the front, and kept on the answer
			const choice = (question.kind === 'mcq' || question.kind === 'multiSelect') && question.choices.length > 0;
			const letter = (i: number) => String.fromCharCode(65 + i);
			const cardId = id('card');
			db.cards.push({
				id: cardId,
				unitId: u.id,
				kind: question.kind === 'explain' ? 'explain' : question.kind === 'problem' ? 'problem' : 'basic',
				front: choice ? `${question.prompt}\n\n${question.choices.map((c, i) => `- ${letter(i)}. ${c}`).join('\n')}` : question.prompt,
				back: choice
					? question.answer
							.split(',')
							.filter(Boolean)
							.map((i) => `${letter(Number(i))}. ${question.choices[Number(i)] ?? ''}`)
							.join('; ')
					: question.answer,
				explanation: question.explanation,
				hint: '',
				sourceLocator: '',
				provenance: null,
				memory: { phase: 'learning', stability: 0.2, difficulty: 7, due: t + 60_000, lastReview: t, reps: 1, lapses: 0 },
				suspended: false,
				leech: false,
				origin: 'agent',
				createdAt: t
			});
			a.cardId = cardId;
			touched(u.courseId);
			emit({ type: 'cardsChanged', courseId: u.courseId, unitId: u.id });
		}
	}

	function finalize(q: Quiz) {
		// like the server: flagged questions (wrong or unclear) don't count
		const flagged = new Set(q.flagged ?? []);
		const graded = q.answers.filter((a) => a.score !== null && !flagged.has(a.questionId));
		const pending = q.answers.some((a) => a.gradedBy === 'pending' && !flagged.has(a.questionId));
		const total = Math.max(1, q.questions.filter((x) => !flagged.has(x.id)).length);
		q.score = graded.length ? graded.reduce((s, a) => s + (a.score ?? 0), 0) / total : 0;
		if (!pending && (q.status === 'grading' || q.status === 'done')) {
			if (q.status === 'grading') seedSureMisses(q);
			q.status = 'done';
			q.passed = q.score >= q.config.passMark;
			if (q.config.kind === 'placement') gradePlacement(q);
			else if (q.passed && q.config.kind === 'checkpoint') {
				for (const uid of q.config.unitIds) {
					const u = db.units.find((x) => x.id === uid);
					if (!u) continue;
					u.masteredAt = now();
					db.checkpoints.push({ unitId: uid, score: q.score, passed: true, at: now() });
				}
				emit({ type: 'graphChanged', courseId: q.courseId });
				emit({ type: 'planChanged', courseId: q.courseId });
			}
		}
	}

	const chat = (cid: string) => {
		const c = db.chats.find((x) => x.id === cid);
		if (!c) throw new Error('That chat no longer exists.');
		return c;
	};
	const quiz = (qid: string) => {
		const q = db.quizzes.find((x) => x.id === qid);
		if (!q) throw new Error('That quiz no longer exists.');
		return q;
	};
	const tick = async () => wait(120);

	// how you learn (crates/cram-server/src/learning.rs): kept here only, like the server keeps it on this computer
	let learning: LearningProfile | null = null;
	const learningChanged = (p: LearningProfile) => {
		p.updatedAt = now();
		learning = p;
		emit({ type: 'learningChanged' });
		return clone(p);
	};
	const tweaksOf = (r: RecipeId) => ({ ...LEARNING_CATALOG.recipes.find((x) => x.id === r)!.tweaks });
	const newProfile = (recipe: RecipeId): LearningProfile => ({
		recipe,
		tweaks: tweaksOf(recipe),
		rules: [],
		comfort: [],
		devilsAdvocate: true,
		habits: LEARNING_CATALOG.habits.map((h) => h.id).filter((h) => h !== 'checkFirst'),
		strictness: 55,
		kept: [],
		updatedAt: now()
	});
	// `?learning=deep`: Deep notes with a rule, as after the deck
	if (new URLSearchParams(location.search).get('learning') === 'deep') learning = { ...newProfile('deep'), rules: ['Always show a picture first'] };

	// sharing (docs/sharing.md): the demo share service, imports and updates
	/** Imported items the learner edited since; an update keeps their version. Starts with one KCL card. */
	const localEdits = new Set(['c_ecen214_kcl_1']);
	/** Previews handed out, by token. */
	const previews = new Map<string, { kind: ShareKind; preview: ImportPreview; url: string }>();
	/** Courses whose Find what you know questions were made in the share sheet. */
	const probesMade = new Set<string>();
	const SHARE_COURSES = { [ECEN_SHARE]: 'ecen', [CHEM_SHARE]: 'chem', [MATH_SHARE]: 'math', [MARCUS_CALC]: 'calc', [MARCUS_MARB]: 'marb', [MARCUS_OCNG]: 'ocng' } as const;

	// accounts (the local server's /api/account, /api/friends, /api/inbox): the demo learner and the people around him
	const accountParam = new URLSearchParams(location.search).get('account');
	const me: Me = {
		id: ME_ID,
		name: 'Zachary Stubbs',
		email: 'zachary.stubbs@tamu.edu',
		picture: '',
		school: accountParam === 'new' ? '' : TAMUG,
		major: accountParam === 'new' ? '' : 'Marine Biology',
		friends: 0
	};
	let signedIn = accountParam !== 'out' && accountParam !== 'local' && accountParam !== 'skipped';
	let skipped = accountParam === 'skipped';
	const deviceParam = new URLSearchParams(location.search).get('device');
	/** `?account=local`: a profile made on this computer, no online account, and Google sign-in not set up yet. */
	let local: LocalProfile | null = accountParam === 'local' ? { name: 'Zachary Stubbs', school: TAMUG, major: 'Marine Biology' } : null;
	const googleOff = accountParam === 'local' || new URLSearchParams(location.search).get('google') === 'off';
	let friendIds = [PRIYA.id, MARCUS.id, ANA.id];
	let incoming: FriendRequest[] = [{ id: 'fr_sam', person: personOf(SAM), at: now() - 2 * HOUR }];
	/** Requests sent by email: only the address typed shows, whoever has it. */
	let outgoing: OutgoingRequest[] = [];
	let blocked: Person[] = [];
	let invites: (OpenInvite & { code: string })[] = [];
	let findable = false;
	/** The device sign-in waiting: it finishes on its own a few seconds after it starts, as if done on a phone. */
	let pendingSignIn: AuthStart | null = null;
	let signInStartedAt = 0;
	let inbox: InboxItem[] = [
		{
			id: 'in_priya_chem',
			from: personOf(PRIYA),
			shareId: CHEM_SHARE,
			code: 'CHEM 107',
			title: 'General chemistry for engineers',
			note: 'Sam’s chem course. The stoichiometry part saved me last week.',
			at: now() - 3 * HOUR
		}
	];
	/** How many friends the others have (not counting a new friendship with the learner). */
	const THEIR_FRIENDS: Record<string, number> = { [PRIYA.id]: 14, [MARCUS.id]: 9, [ANA.id]: 6, [SAM.id]: 3, [JORDAN.id]: 2 };
	const listed = (k: PeerKind, visibility: Visibility, updatedAt: number): ProfileCourse => {
		const x = PEER_COURSES[k];
		return { shareId: x.shareId, code: x.title, title: x.subject, units: x.seeds.length, visibility, updatedAt, similarTo: null, overlap: null };
	};
	/** What each person lists, before filtering for the viewer. */
	const LISTINGS: Record<string, ProfileCourse[]> = {
		[MARCUS.id]: [listed('ocng', 'public', now() - 16 * DAY), listed('marb', 'friends', now() - 9 * DAY), listed('calc', 'public', now() - 4 * DAY)],
		[PRIYA.id]: [
			{ shareId: ECEN_SHARE, code: 'ECEN 214', title: 'Electrical circuit theory', units: ECEN_UNITS.length - ECEN_DROPPED.length + ECEN_ADDED.length, visibility: 'public', updatedAt: now() - DAY }
		],
		[SAM.id]: [
			{ shareId: CHEM_SHARE, code: 'CHEM 107', title: 'General chemistry for engineers', units: CHEM_UNITS.length, visibility: 'public', updatedAt: now() - 6 * DAY },
			{ shareId: 'r2xq9m4kcd', code: 'CHEM 108', title: 'General chemistry II', units: 7, visibility: 'friends', updatedAt: now() - 2 * DAY }
		]
	};
	/** How much of a listed course matches the learner's course with the same code. */
	const OVERLAP: Record<string, number> = { [MARCUS_CALC]: 0.82 };
	const meNow = (): Me => ({ ...me, friends: friendIds.length, findable });
	const friendsNow = (): Friends =>
		clone({
			friends: friendIds.map((uid) => personOf(PEOPLE.find((p) => p.id === uid)!)),
			incoming,
			outgoing,
			blocked,
			invites: invites.map(({ id, at, expiresAt }) => ({ id, at, expiresAt }))
		});
	const needAccount = () => {
		if (!signedIn) throw new Error('Sign in to CRAM first.');
	};
	/** Someone's listing as the learner may see it: public, friends-only for friends, similar ones first. */
	function seenListing(uid: string, isFriend: boolean): ProfileCourse[] {
		const mine = db.courses.filter((c) => c.share && (c.visibility ?? 'private') !== 'private');
		/** Codes match ignoring case and spaces ("MATH 151" = "math151"). */
		const code = (s: string) => s.replace(/\s+/g, '').toLowerCase();
		return (LISTINGS[uid] ?? [])
			.filter((c) => c.visibility === 'public' || (c.visibility === 'friends' && isFriend))
			.map((c) => {
				const m = mine.find((x) => code(x.title) === code(c.code));
				return m ? { ...c, similarTo: m.title, overlap: OVERLAP[c.shareId] ?? 0.5 } : { ...c };
			})
			.sort((a, b) => Number(!!b.similarTo) - Number(!!a.similarTo) || b.updatedAt - a.updatedAt);
	}

	/** Content changed: a published course is stale until the next publish, and an imported item counts as edited. */
	function touched(cid: string, itemId?: string) {
		const c = db.courses.find((x) => x.id === cid);
		if (c?.share) c.share.stale = true;
		if (itemId && c?.origin) localEdits.add(itemId);
	}

	function newShareId(): string {
		const abc = '0123456789abcdefghjkmnpqrstvwxyz';
		return Array.from(crypto.getRandomValues(new Uint8Array(10)), (b) => abc[b % 32]).join('');
	}

	/** Priya's revision 4 merged into a copy of ECEN 214: what it would do (`dry`), or doing it. */
	function mergeEcen(cid: string, dry: boolean): MergeReport {
		const t = now();
		const uid = (k: string) => `u_${cid}_${k}`;
		const unit = (k: string) => db.units.find((x) => x.id === uid(k));
		const r: MergeReport = {
			unitsAdded: [],
			unitsUpdated: [],
			unitsRemoved: [],
			unitsKept: [],
			cardsAdded: 0,
			cardsUpdated: 0,
			cardsRemoved: 0,
			keptLocalEdits: 0,
			prereqsAdded: 0,
			prereqsRemoved: 0,
			quizzesAdded: 0,
			sourcesAdded: 0,
			chatsAdded: 0
		};
		const fresh = ECEN_ADDED.filter((s) => !unit(s.key));
		const added = plant(cid, fresh, [], t);
		r.unitsAdded = fresh.map((s) => s.title);
		r.cardsAdded = added.cards.length;
		const present = (id: string) => db.units.some((x) => x.id === id) || added.units.some((x) => x.id === id);
		const edges = ECEN_ADDED_EDGES.map(([a, b]) => ({ from: uid(a), to: uid(b) })).filter(
			(p) => present(p.from) && present(p.to) && !db.prereqs.some((x) => x.from === p.from && x.to === p.to)
		);
		r.prereqsAdded = edges.length;

		const summaries = Object.entries(ECEN_REWORDED_UNITS).flatMap(([k, summary]) => {
			const u = unit(k);
			return u && u.summary !== summary ? [{ u, summary }] : [];
		});
		for (const { u } of summaries) {
			if (localEdits.has(u.id)) r.keptLocalEdits++;
			else r.unitsUpdated.push(u.title);
		}
		// upstream added a hint to every card in these units
		const hinted = ECEN_REWORDED_CARDS.flatMap((k) => {
			const u = unit(k);
			const seed = ECEN_UNITS.find((s) => s.key === k)!;
			return u ? db.cards.filter((c) => c.unitId === u.id && c.id.startsWith(`c_${cid}_${k}_`) && !c.hint).map((c) => ({ c, hint: `Start from: ${seed.objectives[0]}.` })) : [];
		});
		for (const { c } of hinted) {
			if (localEdits.has(c.id)) r.keptLocalEdits++;
			else r.cardsUpdated++;
		}

		const removed: Unit[] = [];
		for (const k of ECEN_DROPPED) {
			const u = unit(k);
			if (!u) continue;
			const reviewed = db.cards.some((c) => c.unitId === u.id && c.memory.phase !== 'new');
			if (u.startedAt !== null || reviewed || localEdits.has(u.id)) r.unitsKept.push(u.title);
			else {
				removed.push(u);
				r.unitsRemoved.push(u.title);
				r.cardsRemoved += db.cards.filter((c) => c.unitId === u.id).length;
				r.prereqsRemoved += db.prereqs.filter((p) => p.from === u.id || p.to === u.id).length;
			}
		}
		if (dry) return r;

		db.units.push(...added.units);
		db.cards.push(...added.cards);
		db.prereqs.push(...edges);
		for (const { u, summary } of summaries) if (!localEdits.has(u.id)) u.summary = summary;
		for (const { c, hint } of hinted) if (!localEdits.has(c.id)) c.hint = hint;
		const gone = new Set(removed.map((u) => u.id));
		db.units = db.units.filter((u) => !gone.has(u.id));
		db.cards = db.cards.filter((c) => !gone.has(c.unitId));
		db.prereqs = db.prereqs.filter((p) => !gone.has(p.from) && !gone.has(p.to));
		const c = course(cid);
		c.examAt ??= startOfToday(t) + 14 * DAY + 15 * HOUR;
		return r;
	}

	function previewFor(kind: ShareKind, viaLink: boolean, size?: number): ImportPreview {
		const t = now();
		const today = startOfToday(t);
		const existing = (sid: string) => (viaLink ? (db.courses.find((c) => c.origin?.shareId === sid)?.id ?? null) : null);
		const token = id('tok');
		const modulesOf = (seeds: SharedSeed[]) => [...new Set(seeds.map((s) => s.module))];
		let p: ImportPreview;
		if (kind === 'ecen') {
			const seeds = [...ECEN_UNITS.filter((s) => !ECEN_DROPPED.includes(s.key)), ...ECEN_ADDED];
			p = {
				token,
				title: 'ECEN 214',
				subject: 'Electrical circuit theory',
				author: 'Priya',
				note: 'Revision 4 adds second-order circuits and phasors for the second half. Dependent sources and two-ports are off the final this year.',
				examLabel: 'Final exam',
				examAt: today + 14 * DAY + 15 * HOUR,
				units: seeds.length,
				modules: modulesOf(seeds),
				cards: seeds.reduce((n, s) => n + s.cards.length, 0),
				quizzes: 0,
				sources: 0,
				sourcesIncluded: false,
				chats: 0,
				revision: ECEN_REVISION,
				bytes: size ?? 41_216,
				existingCourseId: existing(ECEN_SHARE)
			};
		} else if (kind === 'chem') {
			p = {
				token,
				title: 'CHEM 107',
				subject: 'General chemistry for engineers',
				author: 'Sam',
				note: 'Made from Dr. Ortiz’s Fall 26 slides. Equilibrium is thin for now; I’ll add more before the final.',
				examLabel: 'Final exam',
				examAt: today + 16 * DAY + 10 * HOUR,
				units: CHEM_UNITS.length,
				modules: modulesOf(CHEM_UNITS),
				cards: CHEM_UNITS.reduce((n, s) => n + s.cards.length, 0),
				quizzes: 0,
				sources: 1,
				sourcesIncluded: true,
				chats: 0,
				revision: 2,
				bytes: size ?? 38_912,
				existingCourseId: existing(CHEM_SHARE)
			};
		} else if (kind === 'calc' || kind === 'marb' || kind === 'ocng') {
			const x = PEER_COURSES[kind];
			p = {
				token,
				title: x.title,
				subject: x.subject,
				author: x.author,
				note: x.note,
				examLabel: 'Final exam',
				examAt: today + 15 * DAY + 13 * HOUR,
				units: x.seeds.length,
				modules: modulesOf(x.seeds),
				cards: x.seeds.reduce((n, s) => n + s.cards.length, 0),
				quizzes: 0,
				sources: 0,
				sourcesIncluded: false,
				chats: 0,
				revision: x.revision,
				bytes: size ?? 30_720,
				existingCourseId: existing(x.shareId)
			};
		} else {
			const c = course('math251');
			const s = c.share;
			p = {
				token,
				title: c.title,
				subject: c.subject,
				author: s?.options.author ?? '',
				note: s?.options.note ?? '',
				examLabel: c.examLabel,
				examAt: s?.options.includeExamDate === false ? null : c.examAt,
				units: UNITS.length,
				modules: modulesOf(UNITS),
				cards: UNITS.reduce((n, x) => n + x.cards.length, 0),
				quizzes: 0,
				sources: 0,
				sourcesIncluded: false,
				chats: 0,
				revision: s?.revision ?? 1,
				bytes: size ?? 52_224,
				existingCourseId: existing(MATH_SHARE)
			};
		}
		return p;
	}

	/** A share id from a share page URL, a bundle URL or a bare id. */
	function shareIdIn(text: string): string | null {
		const s = text.trim();
		return /\/s\/([0-9a-z]+)/i.exec(s)?.[1] ?? /\/shares\/([0-9a-z]+)/i.exec(s)?.[1] ?? (/^[0-9a-z]{10}$/i.test(s) ? s : null);
	}

	const api: Api = {
		async agent() {
			await tick();
			return clone(db.agent);
		},
		async useKey(key) {
			await wait(900);
			if (!/^(sk-|AIza)\S+$/.test(key.trim())) throw new Error('That doesn’t look like an API key.');
			db.agent = { ...db.agent, available: true, error: '' };
			return clone(db.agent);
		},
		async signInAgent() {
			await tick();
		},
		async signedInAgent() {
			await tick();
			return clone(db.agent);
		},
		async courses() {
			await tick();
			return clone(db.courses);
		},
		async createCourse(b) {
			await tick();
			const c: Course = {
				id: id('course'),
				title: b.title,
				subject: b.subject,
				examAt: b.examAt,
				examLabel: b.examLabel || 'Final exam',
				settings: b.settings ?? clone(SETTINGS),
				createdAt: now(),
				origin: null,
				share: null,
				priming: 'notStarted',
				visibility: b.visibility ?? 'private'
			};
			db.courses.push(c);
			return clone(c);
		},
		async patchCourse(cid, b) {
			await tick();
			const c = course(cid);
			if (b.title != null) c.title = b.title;
			if (b.subject != null) c.subject = b.subject;
			if (b.examAt != null) c.examAt = b.examAt;
			if (b.clearExam) c.examAt = null;
			if (b.examLabel != null) c.examLabel = b.examLabel;
			if (b.settings != null) c.settings = clone(b.settings);
			if (b.visibility != null) c.visibility = b.visibility;
			emit({ type: 'courseChanged', courseId: cid });
			emit({ type: 'planChanged', courseId: cid });
			return clone(c);
		},
		async deleteCourse(cid) {
			await tick();
			db.courses = db.courses.filter((c) => c.id !== cid);
			leaveFolders(cid);
			emit({ type: 'foldersChanged' });
		},
		async folders() {
			await tick();
			return clone(db.folders);
		},
		async createFolder(b) {
			await tick();
			if (!b.courseIds.length) throw new Error('A folder needs a course.');
			for (const cid of b.courseIds) course(cid);
			const name = (b.name ?? '').split(/\s+/).filter(Boolean).join(' ').slice(0, 60);
			for (const cid of b.courseIds) leaveFolders(cid);
			const f: Folder = { id: id('folder'), name: name || 'Folder', courseIds: [...new Set(b.courseIds)], createdAt: now() };
			db.folders.push(f);
			emit({ type: 'foldersChanged' });
			return clone(f);
		},
		async renameFolder(fid, b) {
			await tick();
			const name = b.name.split(/\s+/).filter(Boolean).join(' ').slice(0, 60);
			if (!name) throw new Error('Give the folder a name.');
			const f = folder(fid);
			f.name = name;
			emit({ type: 'foldersChanged' });
			return clone(f);
		},
		async addToFolder(fid, b) {
			await tick();
			const f = folder(fid);
			course(b.courseId);
			if (!f.courseIds.includes(b.courseId)) {
				leaveFolders(b.courseId);
				f.courseIds.push(b.courseId);
			}
			emit({ type: 'foldersChanged' });
			return clone(f);
		},
		async removeFromFolder(fid, cid) {
			await tick();
			const f = folder(fid);
			if (!f.courseIds.includes(cid)) throw new Error('That course in the folder not found');
			leaveFolders(cid);
			emit({ type: 'foldersChanged' });
		},
		async deleteFolder(fid) {
			await tick();
			folder(fid);
			db.folders = db.folders.filter((f) => f.id !== fid);
			emit({ type: 'foldersChanged' });
		},
		async createQuick(b, files) {
			await tick();
			const topic = (b.topic ?? '').split(/\s+/).filter(Boolean).join(' ');
			if (!topic) throw new Error('Say what you want to go over.');
			const title = topic.length <= 60 ? topic : `${topic.slice(0, 60).trimEnd()}…`;
			const c: Course = {
				id: id('course'),
				title,
				subject: '',
				examAt: null,
				examLabel: '',
				settings: clone(SETTINGS),
				createdAt: now(),
				origin: null,
				share: null,
				priming: 'skipped',
				visibility: 'private',
				quick: true
			};
			const u: Unit = {
				id: id('u'),
				courseId: c.id,
				title,
				summary: `What the learner wants to go over, in their words: “${topic}”`,
				objectives: [],
				estMinutes: 20,
				weight: 2,
				sourceRefs: [],
				module: '',
				pos: null,
				testedOut: false,
				masteredAt: null,
				startedAt: null,
				prior: null,
				createdAt: now()
			};
			const links = (b.links ?? []).map((l) => {
				const url = (l.url ?? '').trim();
				if (!/^https?:\/\/[^\s/]+\.[^\s]*$/.test(url) || /\/\/(localhost|127\.|10\.|192\.168\.)/.test(url))
					throw new Error(`That isn’t a public web address (${url.slice(0, 60)}).`);
				return url;
			});
			db.courses.push(c);
			db.units.push(u);
			for (const url of links)
				db.sources.push({ id: id('src'), courseId: c.id, name: url.replace(/^https?:\/\//, ''), kind: 'link', path: url, bytes: 0, addedAt: now(), accepted: true });
			for (const f of files)
				db.sources.push({ id: id('src'), courseId: c.id, name: f.name, kind: 'notes', path: `/demo/${f.name}`, bytes: f.size, addedAt: now(), accepted: true });
			u.startedAt = now();
			const chat = await api.createChat({ courseId: c.id, role: 'tutor', unitIds: [u.id], message: topic });
			emit({ type: 'courseChanged', courseId: c.id });
			emit({ type: 'graphChanged', courseId: c.id });
			return { course: clone(c), unit: clone(u), chat };
		},
		async graph(cid) {
			await tick();
			return graph(cid);
		},
		async uploadSources(cid, files) {
			await wait(400);
			const out = files.map(
				(f): Source => ({ id: id('src'), courseId: cid, name: f.file.name, kind: f.kind, path: `/demo/${f.file.name}`, bytes: f.file.size, addedAt: now() })
			);
			db.sources.push(...out);
			emit({ type: 'graphChanged', courseId: cid });
			return clone(out);
		},
		async addLink(cid, b) {
			await tick();
			const url = (b.url ?? '').trim();
			if (!/^https?:\/\/[^\s/]+\.[^\s]*$/.test(url)) throw new Error('That isn’t a web address. Paste a link that starts with https://.');
			const s: Source = { id: id('src'), courseId: cid, name: (b.title ?? '').trim() || url.replace(/^https?:\/\//, '').replace(/\/$/, ''), kind: 'link', path: url, bytes: 0, addedAt: now() };
			db.sources.push(s);
			emit({ type: 'graphChanged', courseId: cid });
			return clone(s);
		},
		async checkLink(b) {
			await tick();
			const url = (b.url ?? '').trim();
			const host = /^https?:\/\/([^\s/:?#]+)/i.exec(url)?.[1]?.toLowerCase();
			if (!host || !host.includes('.') || /\s/.test(url)) throw new Error('That isn’t a web address. Paste a link that starts with https://.');
			if (/^(localhost|127\.|10\.|192\.168\.|172\.(1[6-9]|2\d|3[01])\.)|\.(local|lan|internal|home)$/.test(host))
				throw new Error('That link points at this computer or a private network. Only public web pages and videos can be sources.');
			return { url, host: host.replace(/^www\./, '') };
		},
		async hear(b) {
			// omp takes a moment to read it
			await wait(1200);
			return demoHear(b.text ?? '');
		},
		async tts(b) {
			if (liveTts) return http.tts(b);
			await tick();
			throw new Error('The demo has no Piper voice.');
		},
		async transcriber() {
			await tick();
			return { state: 'missing', message: 'The demo has no whisper.cpp, so it can’t hear recordings. Type instead.', model: '', done: 0, total: 0 };
		},
		async fetchTranscriber() {
			return this.transcriber();
		},
		async transcribe() {
			await tick();
			throw new Error('The demo has no whisper.cpp, so it can’t hear recordings. Type instead.');
		},
		sourceUrl: (sid) => {
			const s = db.sources.find((x) => x.id === sid);
			if (s?.kind === 'link') return s.path;
			if (s?.id === DEMO_NOTES_ID) return `data:text/markdown;charset=utf-8,${encodeURIComponent(DEMO_NOTES)}`;
			return `data:text/plain;charset=utf-8,${encodeURIComponent(`Demo data: ${s?.name ?? 'source'} would open here.`)}`;
		},
		// the demo has no PDFs to draw: each source shows its kind's tile
		sourceThumbUrl: () => null,
		chatImageUrl: (_cid, image) => pictureUrls.get(image.name) ?? DEMO_PICTURE,
		async deleteSource(sid) {
			await tick();
			const s = db.sources.find((x) => x.id === sid);
			db.sources = db.sources.filter((x) => x.id !== sid);
			if (s) emit({ type: 'graphChanged', courseId: s.courseId });
		},
		async acceptSource(sid) {
			await tick();
			const s = db.sources.find((x) => x.id === sid);
			if (!s) throw new Error('That source is gone.');
			s.accepted = true;
			emit({ type: 'graphChanged', courseId: s.courseId });
			return clone(s);
		},
		async patchSource(sid, patch) {
			await tick();
			const s = db.sources.find((x) => x.id === sid);
			if (!s) throw new Error('That source is gone.');
			if (patch.priority != null) s.priority = patch.priority;
			if (patch.note != null) s.note = patch.note.trim();
			if (patch.kind != null) {
				if ((patch.kind === 'link') !== (s.kind === 'link')) throw new Error(s.kind === 'link' ? 'A link stays a link.' : 'A file can’t become a link. Add web addresses as links.');
				s.kind = patch.kind;
			}
			emit({ type: 'graphChanged', courseId: s.courseId });
			return clone(s);
		},
		async build(cid, instructions, choices) {
			await tick();
			const c: Chat = {
				id: id('chat'),
				courseId: cid,
				title: 'Building the map',
				role: 'builder',
				unitIds: [],
				parentId: null,
				excerpt: '',
				branchMessageId: null,
				effort: choices?.effort ?? course(cid).settings.effort ?? 'normal',
				style: null,
				strictness: null,
				status: 'working',
				error: '',
				createdAt: now(),
				updatedAt: now()
			};
			db.chats.push(c);
			emit({ type: 'chatCreated', chat: clone(c) });
			if (instructions) learner(c, instructions);
			if (unitsOf(cid).length === 0) void buildMap(cid, c, choices?.videos ?? 'off');
			else void reply(c, cannedReply(c, instructions));
			return clone(c);
		},
		async createUnit(cid, b) {
			await tick();
			const u: Unit = { id: id('u'), courseId: cid, ...b, pos: null, testedOut: false, masteredAt: null, startedAt: null, prior: null, createdAt: now() };
			db.units.push(u);
			touched(cid);
			emit({ type: 'graphChanged', courseId: cid });
			emit({ type: 'planChanged', courseId: cid });
			return clone(u);
		},
		async patchUnit(uid, b) {
			await tick();
			const u = db.units.find((x) => x.id === uid);
			if (!u) throw new Error('That unit no longer exists.');
			for (const k of ['title', 'summary', 'objectives', 'estMinutes', 'weight', 'module', 'sourceRefs', 'pos'] as const) if (b[k] != null) Object.assign(u, { [k]: b[k] });
			if (b.clearPos) u.pos = null;
			if ((['title', 'summary', 'objectives', 'estMinutes', 'weight', 'module', 'sourceRefs'] as const).some((k) => b[k] != null)) touched(u.courseId, u.id);
			emit({ type: 'graphChanged', courseId: u.courseId });
			return clone(u);
		},
		async deleteUnit(uid) {
			await tick();
			const u = db.units.find((x) => x.id === uid);
			db.units = db.units.filter((x) => x.id !== uid);
			db.prereqs = db.prereqs.filter((p) => p.from !== uid && p.to !== uid);
			db.cards = db.cards.filter((c) => c.unitId !== uid);
			if (u) touched(u.courseId);
			for (const c of db.chats) c.unitIds = c.unitIds.filter((x) => x !== uid);
			if (u) {
				emit({ type: 'graphChanged', courseId: u.courseId });
				emit({ type: 'planChanged', courseId: u.courseId });
			}
		},
		async startUnit(uid) {
			await tick();
			const u = db.units.find((x) => x.id === uid);
			if (!u) throw new Error('That unit no longer exists.');
			u.startedAt ??= now();
			emit({ type: 'graphChanged', courseId: u.courseId });
			return clone(u);
		},
		async addPrereq(p) {
			await tick();
			const u = db.units.find((x) => x.id === p.to);
			if (!u) throw new Error('That unit no longer exists.');
			if (p.from === p.to || ancestors(db.prereqs, p.from).includes(p.to)) throw new Error('That would make a loop: the second unit already comes before the first.');
			if (!db.prereqs.some((x) => x.from === p.from && x.to === p.to)) db.prereqs.push(clone(p));
			touched(u.courseId);
			emit({ type: 'graphChanged', courseId: u.courseId });
			emit({ type: 'planChanged', courseId: u.courseId });
		},
		async removePrereq(p) {
			await tick();
			db.prereqs = db.prereqs.filter((x) => !(x.from === p.from && x.to === p.to));
			const u = db.units.find((x) => x.id === p.to);
			if (u) touched(u.courseId);
			if (u) {
				emit({ type: 'graphChanged', courseId: u.courseId });
				emit({ type: 'planChanged', courseId: u.courseId });
			}
		},
		async cards(cid, uid) {
			await tick();
			return clone(db.cards.filter((c) => (uid ? c.unitId === uid : unitsOf(cid).some((u) => u.id === c.unitId))));
		},
		async createCard(b) {
			await tick();
			const c: Card = {
				id: id('card'),
				...b,
				provenance: b.provenance ?? null,
				memory: { phase: 'new', stability: 0, difficulty: 0, due: now(), lastReview: null, reps: 0, lapses: 0 },
				suspended: false,
				leech: false,
				origin: 'user',
				createdAt: now()
			};
			db.cards.push(c);
			const u = db.units.find((x) => x.id === b.unitId);
			if (u) touched(u.courseId);
			if (u) emit({ type: 'cardsChanged', courseId: u.courseId, unitId: u.id });
			return clone(c);
		},
		async rewriteCard(cid, b) {
			// omp takes a moment to rewrite it
			await wait(1400);
			const c = db.cards.find((x) => x.id === cid);
			if (!c) throw new Error('That card no longer exists.');
			const ask = (b.ask ?? '').trim();
			if (!ask) throw new Error('Say what to change about the card.');
			if (!db.agent.available) throw new Error('The agents are off, so the card can’t be rewritten.');
			return demoRewrite(c, ask);
		},
		async patchCard(cid, b) {
			await tick();
			const c = db.cards.find((x) => x.id === cid);
			if (!c) throw new Error('That card no longer exists.');
			for (const k of ['front', 'back', 'explanation', 'hint', 'kind', 'suspended', 'provenance'] as const) if (b[k] != null) Object.assign(c, { [k]: b[k] });
			const u = db.units.find((x) => x.id === c.unitId);
			if (u) touched(u.courseId, c.id);
			if (u) emit({ type: 'cardsChanged', courseId: u.courseId, unitId: u.id });
			return clone(c);
		},
		async deleteCard(cid) {
			await tick();
			const c = db.cards.find((x) => x.id === cid);
			db.cards = db.cards.filter((x) => x.id !== cid);
			const u = c && db.units.find((x) => x.id === c.unitId);
			if (u) touched(u.courseId);
			if (u) emit({ type: 'cardsChanged', courseId: u.courseId, unitId: u.id });
		},
		async reviewQueue(q) {
			await wait(200);
			const t = now();
			const scope = new Set(q.unitIds.length ? q.unitIds : unitsOf(q.courseId).map((u) => u.id));
			const st = states(q.courseId);
			const pool = db.cards.filter((c) => scope.has(c.unitId) && !c.suspended);
			const due = pool.filter((c) => c.memory.phase !== 'new' && c.memory.due <= t).sort((a, b) => recall(a.memory, t) - recall(b.memory, t));
			const learning = new Set(st.filter((s) => s.status === 'learning').map((s) => s.unitId));
			const fresh = pool.filter((c) => c.memory.phase === 'new' && learning.has(c.unitId)).slice(0, 6);
			let picked: { c: Card; reason: ReviewItem['reason'] }[] = [...due.map((c) => ({ c, reason: 'due' as const })), ...fresh.map((c) => ({ c, reason: 'new' as const }))];
			if (!picked.length && q.extra)
				picked = pool
					.filter((c) => c.memory.phase !== 'new')
					.sort((a, b) => recall(a.memory, t) - recall(b.memory, t))
					.slice(0, 8)
					.map((c) => ({ c, reason: 'extra' as const }));
			const items: ReviewItem[] = picked.slice(0, 14).map(({ c, reason }) => ({
				card: clone(c),
				unitTitle: db.units.find((u) => u.id === c.unitId)?.title ?? '',
				reason,
				recall: recall(c.memory, t)
			}));
			const minutes = Math.max(1, Math.round(items.reduce((s, i) => s + (i.card.kind === 'explain' || i.card.kind === 'problem' ? 60 : i.reason === 'new' ? 30 : 15), 0) / 60));
			return { items, minutes, moreDue: Math.max(0, due.length - items.length) };
		},
		async grade(g) {
			await tick();
			const c = db.cards.find((x) => x.id === g.cardId);
			if (!c) throw new Error('That card no longer exists.');
			const t = now();
			const rating: Rating = g.rating;
			c.memory = {
				phase: rating === 'again' ? 'relearning' : 'review',
				stability: rating === 'again' ? Math.max(0.5, c.memory.stability * 0.4) : Math.max(1, (c.memory.stability || 1) * (rating === 'hard' ? 1.2 : rating === 'good' ? 2.5 : 4)),
				difficulty: Math.min(10, Math.max(1, (c.memory.difficulty || 5) + (rating === 'again' ? 1 : rating === 'easy' ? -0.5 : 0))),
				due: dueAfter(c, t, rating),
				lastReview: t,
				reps: c.memory.reps + 1,
				lapses: c.memory.lapses + (rating === 'again' ? 1 : 0)
			};
			db.logs.push({
				id: id('log'),
				cardId: c.id,
				unitId: c.unitId,
				at: t,
				rating,
				confidence: g.confidence,
				response: g.response,
				predicted: 0.88,
				elapsedMs: g.elapsedMs,
				confidentError: g.confidence === 'sure' && rating === 'again'
			});
			const leech = c.memory.lapses >= 6 && !c.leech;
			c.leech ||= leech;
			const u = db.units.find((x) => x.id === c.unitId);
			if (u) {
				u.startedAt ??= t;
				emit({ type: 'cardsChanged', courseId: u.courseId, unitId: u.id });
			}
			return { card: clone(c), requeue: rating === 'again', becameLeech: leech };
		},
		async check(r): Promise<CheckResult> {
			await wait(900);
			const c = db.cards.find((x) => x.id === r.cardId);
			if (!c) throw new Error('That card no longer exists.');
			const words = (s: string) => new Set(s.toLowerCase().replace(/[^a-z0-9 ]/g, ' ').split(/\s+/).filter((w) => w.length > 3));
			const want = words(c.back);
			const got = words(r.response);
			const hit = [...want].filter((w) => got.has(w)).length / Math.max(1, want.size);
			if (hit > 0.5) return { verdict: 'correct', feedback: 'That covers the key idea, in your own words.', suggested: 'good' };
			if (hit > 0.2) return { verdict: 'partial', feedback: 'Part of it is there; the worked answer adds the reason it holds.', suggested: 'hard' };
			return { verdict: 'incorrect', feedback: 'This misses the main point; compare with the answer below.', suggested: 'again' };
		},
		async quizzes(cid) {
			await tick();
			return clone(db.quizzes.filter((q) => q.courseId === cid).sort((a, b) => b.createdAt - a.createdAt));
		},
		async createQuiz(cid, cfg) {
			await tick();
			const units = cfg.unitIds.map((u) => db.units.find((x) => x.id === u)?.title).filter(Boolean);
			const label = cfg.kind === 'mock' ? 'Mock exam' : `${cfg.kind[0].toUpperCase()}${cfg.kind.slice(1)}`;
			const q: Quiz = {
				id: id('quiz'),
				courseId: cid,
				title: `${label}${units.length ? `: ${units.length > 2 ? `${units[0]} and ${units.length - 1} more` : units.join(', ')}` : ''}`,
				config: clone(cfg),
				status: 'writing',
				questions: [],
				answers: [],
				score: null,
				passed: null,
				createdAt: now(),
				startedAt: null,
				finishedAt: null,
				error: ''
			};
			db.quizzes.push(q);
			if (!cfg.autoCount) {
				// the writer's progress plays over about eight seconds, then the quiz is ready
				playWriter(q, Math.max(60, Math.round(8000 / writerScript(q).length)));
				return clone(q);
			}
			// Auto, like the server: planning first (one point per objective in scope), then the plan written in
			// batches of up to 15, each shown as it lands.
			tell(q, 'note', 'Starting the question writer');
			tell(q, 'step', `Planning how many questions the units need (at most ${cfg.count})`);
			void wait(6000).then(() => {
				if (q.status !== 'writing') return;
				const scope = cfg.unitIds.length ? cfg.unitIds : unitsOf(cid).map((u) => u.id);
				const points = scope
					.flatMap((u) => db.units.find((x) => x.id === u)?.objectives.map((o) => ({ unitId: u, objective: o })) ?? [])
					.slice(0, cfg.count);
				q.plan = points.map((p) => ({ ...p, tests: p.objective, kind: cfg.kinds[0] ?? 'mcq', difficulty: 2 }));
				q.config.count = Math.max(1, q.plan.length);
				tell(q, 'note', `Planned ${q.config.count} questions`);
				emit({ type: 'quizChanged', courseId: cid, quizId: q.id });
				playWriter(q, Math.max(60, Math.round(8000 / writerScript(q).length)), 1);
			});
			return clone(q);
		},
		async quiz(qid) {
			await tick();
			return clone(quiz(qid));
		},
		async quizProgress(qid) {
			await tick();
			quiz(qid);
			return clone(progress.get(qid) ?? []);
		},
		async stopQuiz(qid) {
			await wait(120);
			const q = quiz(qid);
			if (q.status === 'writing') {
				// the played writer sees it and stops telling
				q.status = 'failed';
				q.questions = [];
				q.error = 'You stopped the writer before it finished.';
				emit({ type: 'quizChanged', courseId: q.courseId, quizId: q.id });
			}
			return clone(q);
		},
		async startQuiz(qid) {
			await tick();
			const q = quiz(qid);
			q.status = 'inProgress';
			q.startedAt ??= now();
			return clone(q);
		},
		async answer(qid, b) {
			await wait(150);
			const q = quiz(qid);
			const question = q.questions.find((x) => x.id === b.questionId);
			if (!question) throw new Error('That question is not in this quiz.');
			// like the server: an answer is final once revealed (feedback after each question)
			const given = q.answers.find((x) => x.questionId === b.questionId);
			if (given && q.config.feedback === 'immediate') return clone(given);
			// "Not sure" / "I don't know" are wrong answers with nothing picked and no how-sure
			const pass = b.pass ?? null;
			const sure = pass ? null : (b.sure ?? null);
			if (q.config.askConfidence && !pass && sure === null) throw new Error('Set how sure you are, from 1 to 10, before checking.');
			const response = pass ? '' : b.response;
			const score = pass ? 0 : autoGrade(question, response);
			if (q.status === 'ready') {
				q.status = 'inProgress';
				q.startedAt ??= now();
			}
			const a: Answer = {
				questionId: b.questionId,
				response,
				confidence: sure === null ? null : sure <= 4 ? 'guess' : sure <= 7 ? 'unsure' : 'sure',
				sure,
				score,
				feedback: '',
				gradedBy: score === null ? 'pending' : 'auto',
				elapsedMs: b.elapsedMs,
				pass
			};
			q.answers = [...q.answers.filter((x) => x.questionId !== b.questionId), a];
			if (score === null)
				void wait(2200).then(() => {
					const stored = q.answers.find((x) => x.questionId === b.questionId);
					if (!stored) return;
					const long = b.response.trim().split(/\s+/).length;
					stored.score = long > 12 ? 1 : long > 5 ? 0.5 : 0;
					stored.gradedBy = 'agent';
					stored.feedback =
						stored.score === 1 ? 'Clear and complete: the reason is stated, not just the result.' : stored.score > 0 ? 'Right direction; say why it holds, not only what.' : 'Too short to show the idea; see the model answer.';
					finalize(q);
					emit({ type: 'quizChanged', courseId: q.courseId, quizId: q.id });
				});
			return clone(a);
		},
		async reflectAnswer(qid, b) {
			await wait(80);
			const a = quiz(qid).answers.find((x) => x.questionId === b.questionId);
			if (!a) throw new Error('Answer the question first.');
			a.note = (b.note ?? '').trim();
			return clone(a);
		},
		async finishQuiz(qid) {
			await wait(200);
			const q = quiz(qid);
			q.finishedAt = now();
			q.status = 'grading';
			finalize(q);
			return clone(q);
		},
		async deleteQuiz(qid) {
			await tick();
			const q = db.quizzes.find((x) => x.id === qid);
			if (!q) throw new Error('Quiz not found');
			db.quizzes = db.quizzes.filter((x) => x !== q);
			emit({ type: 'quizChanged', courseId: q.courseId, quizId: qid });
			emit({ type: 'graphChanged', courseId: q.courseId });
		},
		// levels: the demo keeps each unit's step and Stay here; it has no agent to make twins, so nothing to fix
		async levels(cid) {
			await tick();
			return unitsOf(cid).map((u) => levelOf(u.id));
		},
		async moveLevel(uid, b) {
			await tick();
			const u = db.units.find((x) => x.id === uid);
			if (!u) throw new Error('That unit no longer exists.');
			const s = levels.get(uid) ?? { level: 0, held: false, since: 0 };
			if (b.action === 'up') levels.set(uid, { level: Math.min(5, s.level + 1), held: false, since: now() });
			else levels.set(uid, { ...s, held: b.action === 'stay' });
			emit({ type: 'graphChanged', courseId: u.courseId });
			return levelOf(uid);
		},
		async fixLevel() {
			await tick();
			throw new Error('Nothing to fix right now: no twin is ready.');
		},
		async quizAtLevel(uid) {
			const u = db.units.find((x) => x.id === uid);
			if (!u) throw new Error('That unit no longer exists.');
			const c = db.courses.find((x) => x.id === u.courseId);
			if (!c) throw new Error('That course no longer exists.');
			return api.createQuiz(u.courseId, { ...defaultQuizConfig('practice', [uid], c), count: 5, autoCount: false });
		},
		async madeQuestions() {
			await tick();
			return [];
		},
		async likeQuestion() {
			await tick();
			throw new Error('New questions are made by an agent; the demo course has none.');
		},
		async likeWidget() {
			await tick();
			throw new Error('New questions are made by an agent; the demo course has none.');
		},
		async flagQuestion(qid, questionId, b) {
			await tick();
			const q = quiz(qid);
			if (q.status !== 'inProgress') throw new Error('Flags change only while the quiz is being taken.');
			const rest = (q.flagged ?? []).filter((x) => x !== questionId);
			q.flagged = b.flagged ? [...rest, questionId] : rest;
			emit({ type: 'quizChanged', courseId: q.courseId, quizId: q.id });
			return clone(q);
		},
		async flagWidget(wid, b) {
			await tick();
			const m = db.messages.find((x) => x.widget?.id === wid);
			if (!m?.widget?.reply) throw new Error('Answer the question first; then it can be flagged.');
			m.widget.flagged = b.flagged;
			emit({ type: 'chatMessage', message: clone(m) });
			return clone(m);
		},
		async plan(cid) {
			await tick();
			return plan(cid);
		},
		async insights(cid) {
			await wait(200);
			return insights(cid);
		},
		async chats(cid) {
			await tick();
			return clone(db.chats.filter((c) => c.courseId === cid));
		},
		async lessons(cid) {
			await tick();
			const mine = new Set(db.chats.filter((c) => c.courseId === cid).map((c) => c.id));
			const plans = new Map(db.messages.filter((m) => m.outline && mine.has(m.chatId)).map((m) => [m.chatId, m.outline!]));
			return [...plans].map(([chatId, o]) => ({ chatId, current: o.current, steps: o.steps.length }));
		},
		async createChat(b, pictures = []) {
			await tick();
			const units = b.unitIds.map((u) => db.units.find((x) => x.id === u)?.title).filter(Boolean);
			const asked = b.message || pictures.length;
			const c: Chat = {
				id: id('chat'),
				courseId: b.courseId,
				title: (b.excerpt && b.message) || (units[0] ?? (b.role === 'tutor' ? (b.message ? `Learning ${b.message}` : 'Tutor') : b.role === 'guide' ? 'Ask anything' : 'New chat')),
				role: b.role,
				unitIds: b.unitIds,
				parentId: null,
				excerpt: b.excerpt ?? '',
				branchMessageId: null,
				effort: b.effort ?? db.courses.find((x) => x.id === b.courseId)?.settings.effort ?? 'normal',
				style: null,
				strictness: null,
				status: 'ready',
				error: '',
				createdAt: now(),
				updatedAt: now()
			};
			db.chats.push(c);
			emit({ type: 'chatCreated', chat: clone(c) });
			if (asked) learner(c, b.message, pictures);
			if (b.message) attachTopic(c, b.message);
			if (b.role === 'tutor' && course(b.courseId).quick) void quickTutor(c);
			else if (asked) void reply(c, sawPictures(pictures) + cannedReply(c, b.message));
			else if (b.role === 'tutor' && !b.unitIds.length) void reply(c, openTutorAsk(c));
			else if (b.role === 'tutor' && missedQuiz(c)) void quizTutor(c, missedQuiz(c)!);
			else if (b.role === 'tutor') void reply(c, cannedReply(c, ''));
			return clone(c);
		},
		async patchChat(cid, b) {
			await tick();
			const c = chat(cid);
			if (b.title != null) c.title = b.title;
			if (b.unitIds != null) c.unitIds = b.unitIds;
			if (b.effort != null) c.effort = b.effort;
			if (b.clearTeaching) {
				c.style = null;
				c.strictness = null;
			}
			if (b.style != null) c.style = b.style;
			if (b.strictness != null) c.strictness = Math.max(0, Math.min(100, Math.round(b.strictness)));
			// like the server: only before the first message
			if (b.role != null && b.role !== c.role) {
				if (db.messages.some((m) => m.chatId === cid)) throw new Error('This chat has started; open a new chat for another role.');
				c.role = b.role;
			}
			emit({ type: 'graphChanged', courseId: c.courseId });
			return clone(c);
		},
		async deleteChat(cid) {
			await tick();
			const c = chat(cid);
			// like the server: every branch under it goes too
			const gone = new Set([cid]);
			for (let n = 0; n !== gone.size; ) {
				n = gone.size;
				for (const x of db.chats) if (x.parentId && gone.has(x.parentId)) gone.add(x.id);
			}
			db.chats = db.chats.filter((x) => !gone.has(x.id));
			db.messages = db.messages.filter((m) => !gone.has(m.chatId));
			emit({ type: 'graphChanged', courseId: c.courseId });
		},
		async messages(cid) {
			await tick();
			return clone(db.messages.filter((m) => m.chatId === cid));
		},
		async send(cid, b, pictures = []) {
			await tick();
			if (!b.text.trim() && !pictures.length) throw new Error('The message is empty.');
			const c = chat(cid);
			learner(c, b.text, pictures);
			attachTopic(c, b.text);
			const quiz = c.role === 'tutor' && b.text.startsWith('I took “') ? missedQuiz(c) : undefined;
			void (quiz ? quizTutor(c, quiz) : reply(c, sawPictures(pictures) + cannedReply(c, b.text)));
		},
		async justTellMe(cid) {
			await tick();
			const c = chat(cid);
			learner(c, 'Just tell me');
			// the server tells the tutor, for this turn only, to explain directly and then ask one check question
			void reply(c, `${cannedReply(c, 'Just tell me')}\n\nOne check: can you say it back in a sentence?`);
		},
		async goOverQuiz(cid, qid) {
			await tick();
			const c = chat(cid);
			const quiz = db.quizzes.find((q) => q.id === qid);
			if (!quiz) throw new Error('That quiz is gone.');
			// CRAM tells the tutor in its own voice, never as the learner
			note(c, `Took ${quiz.title}`, 'quiz');
			void quizTutor(c, quiz);
		},
		async stop(cid) {
			await tick();
			const c = chat(cid);
			// like the server: a stop of something running stays in the chat, so a reload still shows it stopped
			if (c.status === 'working' || c.status === 'asking') note(c, 'You stopped it here', 'stop');
			c.status = 'ready';
			emit({ type: 'chatStatus', chatId: cid, status: 'ready', error: '' });
		},
		async branch(cid, b) {
			await tick();
			const parent = chat(cid);
			const c: Chat = {
				id: id('chat'),
				courseId: parent.courseId,
				title: b.excerpt.trim() ? `“${b.excerpt.trim().slice(0, 40)}”` : `Branch of ${parent.title}`,
				role: 'guide',
				unitIds: [...parent.unitIds],
				parentId: parent.id,
				excerpt: b.excerpt,
				branchMessageId: b.messageId,
				effort: parent.effort,
				style: parent.style,
				strictness: parent.strictness,
				status: b.message.trim() ? 'ready' : 'idle',
				error: '',
				createdAt: now(),
				updatedAt: now()
			};
			db.chats.push(c);
			emit({ type: 'chatCreated', chat: clone(c) });
			// like the server: opened empty ("New chat from this"), nothing runs until the learner asks
			if (b.message.trim()) {
				learner(c, b.message.trim());
				void reply(c, cannedReply(c, b.message));
			}
			return clone(c);
		},
		async replyWidget(wid, b) {
			await tick();
			const m = db.messages.find((x) => x.widget?.id === wid);
			if (!m || !m.widget) throw new Error('That question was already closed.');
			if (m.widget.reply) throw new Error('That question was already answered.');
			// graded at once, like the server: the verdict, the right choice and the why show on the card
			const key = widgetKeys.get(wid);
			const right = !b.stuck && key ? b.answer === key.answer : null;
			const sure = b.sure ?? null;
			m.widget.reply = { ...clone(b), confidence: sure === null ? null : sure <= 4 ? 'guess' : sure <= 7 ? 'unsure' : 'sure', correct: right };
			if (key && right !== null) {
				m.widget.answer = m.widget.choices.indexOf(key.answer);
				m.widget.explanation = key.why;
			}
			emit({ type: 'chatMessage', message: clone(m) });
			const c = chat(m.chatId);
			if (b.stuck) {
				void stuckReply(c, m.widget.prompt, b.stuck);
				return;
			}
			void reply(
				c,
				wid !== 'w_choice'
					? right
						? 'Yes: dot product over the squared length of $\\vec b$, times $\\vec b$.'
						: 'Not quite. Divide $\\vec a\\cdot\\vec b$ by $|\\vec b|^2$, not $|\\vec b|$, and keep the result a multiple of $\\vec b$.'
					: right
						? 'Yes: with $x$ frozen, $\\dfrac{\\partial}{\\partial y}e^{xy} = x\\,e^{xy}$ by the ordinary chain rule.'
						: 'Not quite. Freeze $x$: then $e^{xy}$ is $e^{(\\text{const})\\cdot y}$, whose derivative in $y$ is $x\\,e^{xy}$.'
			);
		},
		async replyLesson(lid, b) {
			await tick();
			const m = db.messages.find((x) => x.lesson?.id === lid);
			if (!m?.lesson) throw new Error('That lesson step is gone.');
			if (m.lesson.response) throw new Error('You already answered this step.');
			m.lesson.response = clone(b);
			emit({ type: 'chatMessage', message: clone(m) });
			const c = chat(m.chatId);
			if (quizLessons.has(c.id) && m.lesson.outlineStep !== null && b.choice !== 'anotherExample' && b.choice !== 'differently') {
				void quizLessonNext(c, m.lesson.outlineStep);
			} else if (b.choice === 'anotherExample' || b.choice === 'differently') {
				void reply(c, '', { lesson: b.choice === 'differently' ? differently(m.lesson) : anotherExample(m.lesson) });
			} else {
				void reply(c, b.choice === 'gotIt' ? 'Good. Now one with the first step done for you.' : 'Your turn.', { widget: projectionProblem() });
			}
		},
		async exportCourse(cid, o) {
			await wait(500);
			const c = course(cid);
			const all = unitsOf(cid);
			if (o.unitIds.some((u) => !all.some((x) => x.id === u))) throw new Error('A unit you picked is no longer in this course.');
			const scope = new Set(o.unitIds.length ? o.unitIds : all.map((u) => u.id));
			const units = all.filter((u) => scope.has(u.id));
			const cards = db.cards.filter((x) => scope.has(x.unitId));
			const prereqs = prereqsOf(cid).filter((p) => scope.has(p.from) && scope.has(p.to));
			const sources = db.sources.filter((s) => s.courseId === cid);
			const quizzes = o.includeQuizzes ? db.quizzes.filter((q) => q.courseId === cid && q.status !== 'writing' && q.status !== 'failed') : [];
			const chats = o.includeChats ? db.chats.filter((x) => x.courseId === cid) : [];
			const json = (v: unknown) => JSON.stringify(v, null, 1);
			const { model: _model, ...settings } = c.settings;
			const entries: [string, string][] = [
				[
					'manifest.json',
					json({
						format: 'cram-course',
						version: 1,
						revision: c.share ? c.share.revision : 0,
						title: c.title,
						subject: c.subject,
						author: o.author,
						note: o.note,
						createdAt: now(),
						counts: { units: units.length, cards: cards.length, quizzes: quizzes.length, sources: sources.length, chats: chats.length },
						includes: { quizzes: o.includeQuizzes, sources: o.includeSources, chats: o.includeChats, examDate: o.includeExamDate },
						modules: [...new Set(units.map((u) => u.module).filter(Boolean))]
					})
				],
				['course.json', json({ title: c.title, subject: c.subject, examLabel: c.examLabel, examAt: o.includeExamDate ? c.examAt : null, settings })],
				[
					'units.json',
					json(
						units.map((u) => ({
							key: u.id,
							title: u.title,
							summary: u.summary,
							objectives: u.objectives,
							estMinutes: u.estMinutes,
							weight: u.weight,
							module: u.module,
							sourceRefs: u.sourceRefs.map((r) => ({ sourceKey: r.sourceId, locator: r.locator }))
						}))
					)
				],
				['prereqs.json', json(prereqs)],
				[
					'cards.json',
					json(cards.map((x) => ({ key: x.id, unitKey: x.unitId, kind: x.kind, front: x.front, back: x.back, explanation: x.explanation, hint: x.hint, sourceLocator: x.sourceLocator, suspended: x.suspended })))
				],
				['sources.json', json(sources.map((s) => ({ key: s.id, name: s.name, kind: s.kind, bytes: s.bytes, included: false })))]
			];
			if (quizzes.length)
				entries.push([
					'quizzes.json',
					json(
						quizzes.map((q) => {
							const { unitIds, ...config } = q.config;
							return { key: q.id, title: q.title, config: { ...config, unitKeys: unitIds }, questions: q.questions.map(({ unitId, ...rest }) => ({ ...rest, unitKey: unitId })) };
						})
					)
				]);
			for (const ch of chats)
				entries.push([
					`chats/${ch.id}.json`,
					json({
						key: ch.id,
						title: ch.title,
						role: ch.role,
						unitKeys: ch.unitIds,
						parentKey: ch.parentId,
						excerpt: ch.excerpt,
						messages: db.messages.filter((m) => m.chatId === ch.id).map((m) => ({ author: m.author, text: m.text, tool: m.tool, widget: m.widget, at: m.at }))
					})
				]);
			// the demo has no file bytes to pack: sources stay as page references even when asked for
			return { blob: zip(entries), filename: `${c.title}.cram` };
		},
		async publish(cid, o) {
			await wait(900);
			const c = course(cid);
			const options: ShareOptions = clone(o);
			if (c.share) c.share = { ...c.share, revision: c.share.revision + 1, publishedAt: now(), options, stale: false };
			else {
				const sid = newShareId();
				c.share = { shareId: sid, url: `${SHARE_BASE}/s/${sid}`, revision: 1, publishedAt: now(), options, stale: false };
			}
			emit({ type: 'courseChanged', courseId: cid });
			return { share: clone(c.share) };
		},
		async unpublish(cid) {
			await wait(400);
			const c = course(cid);
			if (!c.share) throw new Error('This course isn’t shared.');
			c.share = null;
			emit({ type: 'courseChanged', courseId: cid });
		},
		// the fixture has no question bank: none yet, and "making" them gives every unit one at once
		async probeBank(cid) {
			await wait(150);
			return { unitIds: probesMade.has(cid) ? unitsOf(cid).map((u) => u.id) : [], writing: false };
		},
		async makeProbes(cid) {
			await wait(600);
			probesMade.add(cid);
			return { unitIds: unitsOf(cid).map((u) => u.id), writing: false };
		},
		async checkUpdate(cid) {
			await wait(300);
			const o = course(cid).origin;
			const checkedAt = Date.now();
			if (!o?.shareId) return { available: false, current: o?.revision ?? 0, latest: o?.revision ?? 0, changes: null, error: 'This course didn’t come from a share link.', checkedAt };
			const latest = o.shareId === ECEN_SHARE ? ECEN_REVISION : o.revision;
			if (latest <= o.revision) return { available: false, current: o.revision, latest: o.revision, changes: null, error: '', checkedAt };
			return { available: true, current: o.revision, latest, changes: mergeEcen(cid, true), error: '', checkedAt };
		},
		async applyUpdate(cid) {
			await wait(700);
			const o = course(cid).origin;
			if (o?.shareId !== ECEN_SHARE || o.revision >= ECEN_REVISION) throw new Error('There’s no newer revision to apply.');
			const r = mergeEcen(cid, false);
			o.revision = ECEN_REVISION;
			emit({ type: 'graphChanged', courseId: cid });
			emit({ type: 'cardsChanged', courseId: cid, unitId: null });
			emit({ type: 'planChanged', courseId: cid });
			return r;
		},
		async importPreview(from) {
			await wait(450);
			let kind: ShareKind;
			let url = '';
			if (typeof from === 'string') {
				const sid = shareIdIn(from);
				if (sid) {
					const k = SHARE_COURSES[sid.toLowerCase() as keyof typeof SHARE_COURSES];
					if (!k) throw new Error('That share was removed, or the link has a typo.');
					kind = k;
					url = `${SHARE_BASE}/s/${sid.toLowerCase()}`;
				} else if (/^https?:\/\/\S+\.cram$/i.test(from.trim())) kind = 'chem';
				else throw new Error('That doesn’t look like a share link. They look like https://cram.songseeker.cc/s/k3x9m2q7td.');
			} else {
				if (!/\.cram$/i.test(from.name)) throw new Error(`${from.name} isn’t a .cram file.`);
				kind = /ecen/i.test(from.name) ? 'ecen' : /math/i.test(from.name) ? 'math' : 'chem';
			}
			const preview = previewFor(kind, url !== '', typeof from === 'string' ? undefined : from.size);
			previews.set(preview.token, { kind, preview, url });
			return clone(preview);
		},
		async importCourse(token) {
			await wait(800);
			const p = previews.get(token);
			if (!p) throw new Error('That preview has expired. Open the link or file again.');
			previews.delete(token);
			const pv = p.preview;
			if (pv.existingCourseId) {
				const c = course(pv.existingCourseId);
				if (p.kind === 'ecen' && c.origin && c.origin.revision < ECEN_REVISION) {
					mergeEcen(c.id, false);
					c.origin.revision = ECEN_REVISION;
					emit({ type: 'graphChanged', courseId: c.id });
					emit({ type: 'planChanged', courseId: c.id });
				}
				return clone(c);
			}
			const t = now();
			const c: Course = {
				id: id('course'),
				title: pv.title,
				subject: pv.subject,
				examAt: pv.examAt,
				examLabel: pv.examLabel,
				settings: clone(SETTINGS),
				createdAt: t,
				origin: { shareId: p.url ? (shareIdIn(p.url) ?? '') : '', url: p.url, author: pv.author, revision: pv.revision, importedAt: t },
				share: null,
				// arrives never primed: the map offers "Find what you know"
				priming: 'notStarted',
				visibility: 'private'
			};
			const peer = p.kind === 'calc' || p.kind === 'marb' || p.kind === 'ocng' ? PEER_COURSES[p.kind] : null;
			const parts = peer
				? plant(c.id, peer.seeds, peer.edges, t)
				: p.kind === 'ecen'
					? plant(c.id, [...ECEN_UNITS.filter((s) => !ECEN_DROPPED.includes(s.key)), ...ECEN_ADDED], [...ECEN_EDGES, ...ECEN_ADDED_EDGES], t)
					: p.kind === 'math'
						? plant(c.id, UNITS, EDGES, t)
						: plant(c.id, CHEM_UNITS, CHEM_EDGES, t);
			db.courses.push(c);
			db.units.push(...parts.units);
			db.prereqs.push(...parts.prereqs);
			db.cards.push(...parts.cards);
			if (p.kind === 'chem') db.sources.push({ id: id('src'), courseId: c.id, name: 'CHEM107-Fall26-syllabus.pdf', kind: 'syllabus', path: '', bytes: 96_000, addedAt: t });
			return clone(c);
		},
		async startPriming(cid, b) {
			await tick();
			return startRun(cid, b);
		},
		async openPriming(cid) {
			await tick();
			const r = openRun(cid);
			return r ? clone(r.s) : null;
		},
		async primingSession(sid) {
			await tick();
			return clone(run(sid).s);
		},
		async answerPriming(sid, a) {
			await wait(180);
			return answerRun(sid, a);
		},
		async nextPriming(sid, b) {
			await wait(120);
			return nextRun(sid, b);
		},
		async strugglingPriming(sid, b) {
			await wait(80);
			return strugglingRun(sid, b);
		},
		async flagPriming(sid, qid, b) {
			await wait(80);
			return flagRun(sid, qid, b.flagged);
		},
		async ratePriming(sid, b) {
			await tick();
			const r = run(sid);
			if (!r.s.unitIds.includes(b.unitId)) throw new Error('That unit isn’t part of this session.');
			settle(r, b.unitId, b.level, 'selfRated');
			refresh(r);
			changed(r);
			return clone(r.s);
		},
		async finishPriming(sid) {
			await wait(500);
			return finishRun(sid);
		},
		async abandonPriming(sid) {
			await tick();
			const r = run(sid);
			for (const x of r.timers) clearTimeout(x);
			r.s.status = 'abandoned';
			r.s.current = null;
			r.s.feedback = null;
			r.waiting = null;
			course(r.s.courseId).priming = r.prev;
			changed(r);
			emit({ type: 'courseChanged', courseId: r.s.courseId });
		},
		async skipPriming(cid) {
			await tick();
			const c = course(cid);
			c.priming = 'skipped';
			emit({ type: 'courseChanged', courseId: cid });
			emit({ type: 'planChanged', courseId: cid });
			return clone(c);
		},
		async patchPrior(uid, b) {
			await tick();
			const u = db.units.find((x) => x.id === uid);
			if (!u) throw new Error('That unit no longer exists.');
			// by hand: Known still needs Prove it; a refresher keeps the objectives it already had
			setPrior(u, b.level === null ? null : { level: b.level, source: 'selfRated', missedObjectives: b.level === 'partial' && u.prior?.level === 'partial' ? u.prior.missedObjectives : [], at: now() });
			emit({ type: 'graphChanged', courseId: u.courseId });
			emit({ type: 'planChanged', courseId: u.courseId });
			return clone(u);
		},
		async sheet(cid) {
			await wait(200);
			return clone(sheetOf(cid));
		},
		async regenerateSheet(cid) {
			await tick();
			const s = sheetOf(cid);
			s.updating = true;
			setTimeout(() => {
				sheets.delete(cid);
				const fresh = sheetOf(cid);
				fresh.updatedAt = now();
				emit({ type: 'sheetChanged', courseId: cid });
			}, 2200);
			return clone(s);
		},
		async unitNotes(uid): Promise<UnitNotes> {
			await tick();
			if (!db.units.some((x) => x.id === uid)) throw new Error('That unit no longer exists.');
			return { unitId: uid, status: 'missing', detailed: '', summary: '', check: null, error: '', progress: [], startedAt: null, writtenAt: null };
		},
		async writeNotes() {
			await tick();
			throw new Error('Notes are written by an agent from your book’s pages; the demo course has no agent.');
		},
		async explainBack() {
			await tick();
			throw new Error('Answers are checked by an agent; the demo course has no agent.');
		},
		async sourcePage() {
			await tick();
			throw new Error('The demo course’s books have no page text.');
		},
		async notesStudy(uid) {
			await tick();
			if (!db.units.some((x) => x.id === uid)) throw new Error('That unit no longer exists.');
			return { unitId: uid, marks: [], highlights: [] };
		},
		async markPart(_uid, b) {
			await tick();
			throw new Error(`The notes have no part “${b.part}”.`);
		},
		async addHighlight() {
			await tick();
			throw new Error('The demo course has no notes to highlight.');
		},
		async removeHighlight() {
			await tick();
			throw new Error('Highlight not found');
		},
		async unitPath(uid) {
			await tick();
			if (!db.units.some((x) => x.id === uid)) throw new Error('That unit no longer exists.');
			const q = db.quizzes
				.filter((x) => x.config.unitIds.length === 1 && x.config.unitIds[0] === uid && (x.config.kind === 'checkpoint' || x.config.kind === 'practice'))
				.sort((a, b) => b.createdAt - a.createdAt)[0];
			return { unitId: uid, quizId: q?.id ?? null, fixQuizId: null };
		},
		async voice(courseId): Promise<CourseVoice> {
			await tick();
			if (!db.courses.some((c) => c.id === courseId)) throw new Error('That course no longer exists.');
			return noVoice(courseId);
		},
		async writeVoice() {
			await tick();
			throw new Error('The voice card is written by an agent from your book’s pages; the demo course has no agent.');
		},
		async patchVoice() {
			await tick();
			throw new Error('Voice is off: turn it on from a book first.');
		},
		async voiceOff(courseId) {
			await tick();
			return noVoice(courseId);
		},
		async setStruggling(uid, b) {
			await tick();
			const u = db.units.find((x) => x.id === uid);
			if (!u) throw new Error('That unit no longer exists.');
			if (b.struggling) strugglingUnits.add(uid);
			else clearStruggling(uid);
			emit({ type: 'graphChanged', courseId: u.courseId });
			emit({ type: 'planChanged', courseId: u.courseId });
			return { ...clone(u), struggling: b.struggling };
		},
		async scheduler() {
			await tick();
			return schedulerInfo();
		},
		async fitScheduler() {
			await tick();
			if (db.logs.length < SCHEDULER_NEEDED) throw new Error(`Fitting needs ${SCHEDULER_NEEDED} reviews; there are ${db.logs.length} so far.`);
			await wait(1200);
			fit = { at: now(), improvement: 0.031 };
			return schedulerInfo();
		},
		async account(): Promise<Account> {
			await tick();
			return signedIn ? { signedIn: true, me: meNow(), skipped: false, local: clone(local) } : { signedIn: false, me: null, skipped, local: clone(local) };
		},
		async startSignIn() {
			await tick();
			if (googleOff) throw new Error('Google sign-in isn’t set up yet. Make a profile on this computer for now.');
			pendingSignIn = { code: 'KQTM-BXPD', url: `${SHARE_BASE}/link`, expiresAt: now() + 10 * 60_000 };
			signInStartedAt = now();
			return clone(pendingSignIn);
		},
		async signInStatus(): Promise<SignInStatus> {
			await tick();
			if (pendingSignIn) {
				if (deviceParam === 'wait') return { state: 'waiting', start: clone(pendingSignIn), message: '' };
				if (deviceParam === 'expired' || deviceParam === 'failed') {
					if (now() - signInStartedAt < 3000) return { state: 'waiting', start: clone(pendingSignIn), message: '' };
					pendingSignIn = null;
					return deviceParam === 'expired'
						? { state: 'expired', start: null, message: 'The code ran out. Start again for a new one.' }
						: { state: 'failed', start: null, message: 'Google said no to the sign-in there. Try again, or go on without an account.' };
				}
			}
			if (!pendingSignIn) return { state: signedIn ? 'done' : 'idle', start: null, message: '' };
			if (now() - signInStartedAt < 6000) return { state: 'waiting', start: clone(pendingSignIn), message: '' };
			// Google comes back with only a name, email and photo: the first sign-in asks for the school
			pendingSignIn = null;
			signedIn = true;
			skipped = false;
			me.school = '';
			me.major = '';
			emit({ type: 'accountChanged' });
			return { state: 'done', start: null, message: '' };
		},
		async cancelSignIn() {
			await tick();
			pendingSignIn = null;
		},
		async deleteAccount() {
			await wait(400);
			needAccount();
			signedIn = false;
			friendIds = [];
			incoming = [];
			outgoing = [];
			invites = [];
			inbox = [];
		},
		async answerProfileOffer() {
			await tick();
			return api.account();
		},
		async removeFromProfile(shareId) {
			await tick();
			needAccount();
			const c = db.courses.find((x) => x.share?.shareId === shareId);
			if (c) {
				c.visibility = 'private';
				emit({ type: 'courseChanged', courseId: c.id });
			}
		},
		async localProfile() {
			await tick();
			return clone(local);
		},
		async putLocalProfile(b) {
			await tick();
			const p: LocalProfile = { name: b.name.trim(), school: b.school.trim(), major: b.major.trim(), picture: local?.picture ?? '' };
			if (!p.name) throw new Error('Your name can’t be empty.');
			local = p;
			return clone(p);
		},
		async learningCatalog() {
			await tick();
			return clone(LEARNING_CATALOG);
		},
		async learning() {
			await tick();
			return clone(learning);
		},
		async patchLearning(b) {
			await tick();
			if (b.strictness != null && (b.strictness < 0 || b.strictness > 100)) throw new Error('Strictness goes from 0 to 100.');
			const rules = b.rules?.map((r) => r.trim()).filter(Boolean);
			if (rules && rules.length > LEARNING_CATALOG.maxRules) throw new Error(`Keep it to ${LEARNING_CATALOG.maxRules} rules.`);
			if (rules?.some((r) => [...r].length > LEARNING_CATALOG.maxRuleChars)) throw new Error(`A rule is at most ${LEARNING_CATALOG.maxRuleChars} characters.`);
			const p = learning ? clone(learning) : newProfile(b.recipe ?? 'show');
			if (b.recipe) Object.assign(p, { recipe: b.recipe, tweaks: tweaksOf(b.recipe) });
			if (b.tweaks) p.tweaks = { ...b.tweaks };
			if (rules) p.rules = rules;
			if (b.comfort) p.comfort = [...new Set(b.comfort)];
			if (b.devilsAdvocate != null) p.devilsAdvocate = b.devilsAdvocate;
			if (b.habits) p.habits = LEARNING_CATALOG.habits.map((h) => h.id).filter((h) => b.habits!.includes(h));
			if (b.strictness != null) p.strictness = b.strictness;
			return learningChanged(p);
		},
		// the demo records nothing to see a pattern in, so it never suggests a switch
		async learningSuggestion() {
			await tick();
			return null;
		},
		async answerSuggestion(b) {
			await tick();
			if (!learning) throw new Error('Pick a recipe first.');
			const p = clone(learning);
			p.kept = p.kept.filter((k) => k.kind !== b.kind && k.until > now());
			if (b.switch) {
				const to: RecipeId = { examClose: 'cram', sureButWrong: 'quiz', justTellMe: 'show', noTutor: 'solo' }[b.kind] as RecipeId;
				Object.assign(p, { recipe: to, tweaks: tweaksOf(to) });
			} else p.kept.push({ kind: b.kind, until: now() + 14 * DAY });
			return learningChanged(p);
		},
		// the demo keeps the photo as an object URL for this page's life, checked like the server does
		async putLocalPhoto(photo, onProgress) {
			if (photo.size > 5 * 1024 * 1024) throw new Error('That picture is over 5 MB. Choose a smaller one.');
			const b = new Uint8Array(await photo.slice(0, 12).arrayBuffer());
			const ascii = (from: number, to: number) => String.fromCharCode(...b.slice(from, to));
			const png = b[0] === 0x89 && ascii(1, 4) === 'PNG';
			const jpeg = b[0] === 0xff && b[1] === 0xd8 && b[2] === 0xff;
			const webp = ascii(0, 4) === 'RIFF' && ascii(8, 12) === 'WEBP';
			if (!png && !jpeg && !webp) throw new Error('That file isn’t a PNG, JPEG or WebP picture. Choose a photo in one of those formats.');
			if (!local && !signedIn) throw new Error('Make your profile first, then add a photo.');
			for (const sent of [0.25, 0.6, 0.9, 1]) {
				await wait(140);
				onProgress?.(sent);
			}
			if (local?.picture) URL.revokeObjectURL(local.picture);
			const picture = URL.createObjectURL(photo);
			local = local ? { ...local, picture } : { name: me.name, school: me.school ?? '', major: me.major ?? '', picture };
			return clone(local);
		},
		async deleteLocalPhoto() {
			await tick();
			if (local?.picture) {
				URL.revokeObjectURL(local.picture);
				local = { ...local, picture: '' };
			}
			return clone(local);
		},
		async signOut() {
			await tick();
			signedIn = false;
			skipped = false;
		},
		async skipAccount() {
			await tick();
			skipped = true;
		},
		async patchMe(b) {
			await tick();
			needAccount();
			if (b.name != null) {
				const name = b.name.trim();
				if (!name) throw new Error('Your name can’t be empty.');
				me.name = name;
			}
			if (b.school != null) me.school = b.school.trim();
			if (b.major != null) me.major = b.major.trim();
			if (b.findable != null) findable = b.findable;
			return meNow();
		},
		async user(uid) {
			await tick();
			needAccount();
			if (uid === me.id) {
				const m = meNow();
				// his published courses, private ones shown to himself only
				const courses: ProfileCourse[] = db.courses
					.filter((c) => c.share)
					.map((c) => ({ shareId: c.share!.shareId, code: c.title, title: c.subject, units: unitsOf(c.id).length, visibility: c.visibility ?? 'private', updatedAt: c.share!.publishedAt }))
					.sort((a, b) => b.updatedAt - a.updatedAt);
				return { id: m.id, name: m.name, picture: m.picture, school: m.school, major: m.major, friends: m.friends, isFriend: false, isMe: true, courses };
			}
			const s = PEOPLE.find((p) => p.id === uid);
			if (!s) throw new Error('That person isn’t on CRAM.');
			const isFriend = friendIds.includes(uid);
			return {
				...personOf(s),
				major: s.major,
				friends: (THEIR_FRIENDS[uid] ?? 0) + Number(isFriend),
				isFriend,
				isMe: false,
				courses: seenListing(uid, isFriend)
			};
		},
		async friends() {
			await tick();
			needAccount();
			return friendsNow();
		},
		async addFriend(b) {
			await wait(300);
			needAccount();
			const email = (b.email ?? '').trim().toLowerCase();
			if (!email) throw new Error('Type their email first.');
			if (email === me.email) throw new Error('That’s your own email.');
			// the same answer whoever has the address: only what was typed shows until they accept
			const s = PEOPLE.find((p) => p.email === email);
			const theirs = s && incoming.find((r) => r.person.id === s.id);
			if (s && theirs) {
				// they already asked: asking back makes you friends
				incoming = incoming.filter((r) => r !== theirs);
				friendIds = [...friendIds, s.id];
			} else if (!outgoing.some((r) => r.label === email) && !(s && friendIds.includes(s.id))) {
				outgoing = [...outgoing, { id: id('fr'), label: email, at: now() }];
			}
			return friendsNow();
		},
		async acceptFriend(rid) {
			await tick();
			needAccount();
			const r = incoming.find((x) => x.id === rid);
			if (!r) throw new Error('That request is gone.');
			incoming = incoming.filter((x) => x !== r);
			friendIds = [...friendIds, r.person.id];
			return friendsNow();
		},
		async declineFriend(rid) {
			await tick();
			needAccount();
			incoming = incoming.filter((x) => x.id !== rid);
			outgoing = outgoing.filter((x) => x.id !== rid);
			return friendsNow();
		},
		async removeFriend(uid) {
			await tick();
			needAccount();
			friendIds = friendIds.filter((x) => x !== uid);
			return friendsNow();
		},
		async createInvite() {
			await tick();
			needAccount();
			if (invites.length >= 5) throw new Error('You have 5 open invites. Cancel one first.');
			const code = Array.from({ length: 8 }, () => 'ABCDEFGHJKLMNPQRSTUVWXYZ'[Math.floor(Math.random() * 24)]).join('').replace(/^(.{4})/, '$1-');
			const inv = { id: id('inv'), code, at: now(), expiresAt: now() + 7 * DAY };
			invites = [...invites, inv];
			return { id: inv.id, code, url: `${SHARE_BASE}/f/${code}`, expiresAt: inv.expiresAt };
		},
		async redeemInvite(code) {
			await wait(300);
			needAccount();
			if (!/^[A-Z]{4}-?[A-Z]{4}$/i.test(code.trim())) throw new Error('That code didn’t work. Check it, or ask for a new one.');
			// the demo's code always belongs to Jordan
			if (!friendIds.includes(JORDAN.id)) friendIds = [...friendIds, JORDAN.id];
			return friendsNow();
		},
		async cancelInvite(iid) {
			await tick();
			needAccount();
			invites = invites.filter((x) => x.id !== iid);
			return friendsNow();
		},
		async block(uid) {
			await tick();
			needAccount();
			const s = PEOPLE.find((p) => p.id === uid);
			if (s && !blocked.some((p) => p.id === uid)) blocked = [...blocked, personOf(s)];
			friendIds = friendIds.filter((x) => x !== uid);
			incoming = incoming.filter((r) => r.person.id !== uid);
			return friendsNow();
		},
		async unblock(uid) {
			await tick();
			needAccount();
			blocked = blocked.filter((p) => p.id !== uid);
			return friendsNow();
		},
		async inbox() {
			await tick();
			needAccount();
			return clone(inbox);
		},
		async openInbox(iid) {
			needAccount();
			const it = inbox.find((x) => x.id === iid);
			if (!it) throw new Error('That course isn’t in your inbox any more.');
			return api.importPreview(it.shareId);
		},
		async dismissInbox(iid) {
			await tick();
			needAccount();
			inbox = inbox.filter((x) => x.id !== iid);
		},
		async sendCourse(cid, b) {
			await wait(600);
			needAccount();
			const c = course(cid);
			const to = b.to ?? [];
			if (!to.length) throw new Error('Pick a friend to send it to.');
			if (to.some((u) => !friendIds.includes(u))) throw new Error('You can only send courses to friends.');
			if (!c.share) {
				if (!b.publish) throw new Error('Share it first: sending needs a link.');
				const sid = newShareId();
				c.share = { shareId: sid, url: `${SHARE_BASE}/s/${sid}`, revision: 1, publishedAt: now(), options: clone(b.publish), stale: false };
				emit({ type: 'courseChanged', courseId: cid });
			}
			const sent: SentCourse = { sent: to.length, course: clone(c) };
			return sent;
		},
		...createTogether(
			emit,
			course,
			() => db.quizzes,
			(cid) => db.cards.filter((c) => db.units.some((u) => u.id === c.unitId && u.courseId === cid)),
			() => db.courses[0]
		),
		subscribe(onEvent: (e: Event) => void, onState: (s: StreamState) => void) {
			listeners.add(onEvent);
			queueMicrotask(() => onState('open'));
			return () => listeners.delete(onEvent);
		}
	};
	return api;
}
