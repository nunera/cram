/**
 * The study actions several screens share: learn a unit with the tutor, review a branch, set up a quiz, find what the
 * learner already knows, and the one play button for today (Continue what you were on, else Begin the next step).
 * Failures surface as a notice with the server's words, never silently.
 */
import { goto } from '$app/navigation';
import { page } from '$app/state';
import { api } from './api/client.ts';
import type { CourseStore } from './api/events.svelte.ts';
import { live, message } from './api/events.svelte.ts';
import type { ChatRole, CramSession, PrimingMode, QuizKind, UnitFlag } from './api/bindings.ts';
import { ROLE_LABEL, defaultQuizConfig, isCrunch, quizKindLabel, topoOrder } from './model.ts';
import { activeIndex, isOpenCram, nextIndex, teaches } from './crunch.ts';
import { HOUR, minutes, pct } from './format.ts';
import { lastSeen } from './last.svelte.ts';
import { hasProgress, isOpen, primeMinutes, unproven } from './priming.ts';
import { ui } from './ui.svelte.ts';

/**
 * Opens the latest tutor chat for a unit, or starts one (and marks the unit started; the server's first prompt points
 * the tutor at the unit's latest quiz). A quiz on the unit finished since the open chat last moved is sent to it, so
 * the tutor goes over it: what they were sure about and got wrong, and their comments, first.
 */
export async function learnWithTutor(store: CourseStore, unitId: string): Promise<void> {
	const g = store.graph.value;
	const unit = g?.units.find((u) => u.id === unitId);
	if (!g || !unit) return;
	const existing = g.chats
		.filter((c) => c.role === 'tutor' && c.parentId === null && c.unitIds.includes(unitId))
		.sort((a, b) => b.updatedAt - a.updatedAt)[0];
	if (existing) {
		ui.openChat(store.id, existing.id);
		if (existing.status === 'working' || existing.status === 'asking') return;
		try {
			const quizzes = store.quizzes.value ?? (await api.quizzes(store.id));
			const taken = quizzes
				.filter((q) => q.status === 'done' && (q.finishedAt ?? 0) > existing.updatedAt && q.questions.some((x) => x.unitId === unitId))
				.sort((a, b) => (b.finishedAt ?? 0) - (a.finishedAt ?? 0))[0];
			if (!taken) return;
			const result = taken.score === null ? '' : ` (${pct(taken.score)}${taken.passed === true ? ', passed' : taken.passed === false ? ', not passed' : ''})`;
			await api.send(existing.id, { text: `I took “${taken.title}”${result}. Go over it with me: start with what I was sure about and got wrong, and my comments.` });
		} catch (e) {
			ui.say(`Couldn’t tell the tutor about your quiz: ${message(e)}`, { label: 'Retry', run: () => void learnWithTutor(store, unitId) });
		}
		return;
	}
	try {
		// an empty first message: the server starts teaching on its own
		const chat = await api.createChat({ courseId: store.id, role: 'tutor', unitIds: [unitId], message: '' });
		store.upsertChat(chat);
		ui.openChat(store.id, chat.id);
		if (unit.startedAt === null) void api.startUnit(unitId).catch(() => undefined);
	} catch (e) {
		ui.say(`Couldn’t start the tutor: ${message(e)}`, { label: 'Retry', run: () => void learnWithTutor(store, unitId) });
	}
}

/** A chat of any role attached to units, with an optional first message. */
export async function startChat(store: CourseStore, role: ChatRole, unitIds: string[], text: string): Promise<void> {
	try {
		const chat = await api.createChat({ courseId: store.id, role, unitIds, message: text });
		store.upsertChat(chat);
		ui.openChat(store.id, chat.id);
	} catch (e) {
		ui.say(`Couldn’t start the chat: ${message(e)}`);
		throw e;
	}
}

/** A review session; from a cram session (`back: 'cram'`) it is sized to the block and returns to the runner. */
export function reviewUnits(courseId: string, unitIds: string[] = [], extra = false, from?: { back: 'cram'; minutes: number }): void {
	const q = new URLSearchParams();
	if (unitIds.length) q.set('units', unitIds.join(','));
	if (extra) q.set('extra', '1');
	if (from) {
		q.set('back', from.back);
		q.set('minutes', String(from.minutes));
	}
	const s = q.toString();
	void goto(`/c/${courseId}/review${s ? `?${s}` : ''}`);
}

export function newQuiz(store: CourseStore, kind: QuizKind, unitIds: string[]): void {
	const course = store.graph.value?.course;
	if (!course) return;
	ui.quizSheet = { courseId: store.id, config: defaultQuizConfig(kind, unitIds, course) };
}

/**
 * "Find what you know" over the whole course (no `unitIds`) or a unit and its branch, full screen at
 * `/c/[id]/prime`. An open session is resumed instead of starting a second one.
 */
export async function startPriming(store: CourseStore, unitIds: string[] = [], mode: PrimingMode | null = null): Promise<void> {
	const prime = `/c/${store.id}/prime`;
	const open = () => (page.url.pathname === prime ? undefined : goto(prime));
	if (isOpen(store.priming.value)) {
		await open();
		return;
	}
	try {
		const s = await api.startPriming(store.id, { unitIds, mode });
		store.primingResult = null;
		store.setPriming(s);
		ui.selected = [];
		void store.graph.load();
		await open();
	} catch (e) {
		ui.say(`Couldn’t start finding what you know: ${message(e)}`, { label: 'Retry', run: () => void startPriming(store, unitIds, mode) });
	}
}

/** "Skip, teach me everything": every unit stays new, and the offer goes away. */
export async function skipPriming(store: CourseStore): Promise<void> {
	try {
		const c = await api.skipPriming(store.id);
		const g = store.graph.value;
		if (g) g.course = c;
		void store.plan.load();
	} catch (e) {
		ui.say(`Couldn’t skip it: ${message(e)}`);
	}
}

/** Opens the unfinished Prove it quiz, or sets one up over the units marked Known when there isn't one. */
export async function openProveIt(store: CourseStore): Promise<void> {
	try {
		const list = store.quizzes.value ?? (store.quizzes.value = await api.quizzes(store.id));
		const quiz = list
			.filter((q) => q.config.kind === 'placement' && q.title.startsWith('Prove it') && q.status !== 'done' && q.status !== 'failed')
			.sort((a, b) => b.createdAt - a.createdAt)[0];
		if (quiz) {
			await goto(`/c/${store.id}/quiz/${quiz.id}`);
			return;
		}
	} catch (e) {
		ui.say(`Couldn’t open Prove it: ${message(e)}`);
		return;
	}
	const known = store.graph.value?.units.filter((u) => u.prior?.level === 'known' && !u.testedOut).map((u) => u.id) ?? [];
	newQuiz(store, 'placement', known);
}

/**
 * Begin's "How long do you have right now?". It lives in the course shell, so from a focus screen (review, quiz,
 * the cram sheet) it opens over the plan.
 */
export async function askHowLong(courseId: string): Promise<void> {
	const path = page.url.pathname;
	if (!path.startsWith(`/c/${courseId}`) || /\/(review|quiz|sheet)(\/|$)/.test(path)) await goto(`/c/${courseId}/plan`);
	ui.howLong = courseId;
}

/** Must cover, Not on my exam, or neither (`null`). The plan is recomputed by the server. */
export async function setFlag(store: CourseStore, unitId: string, flag: UnitFlag | null): Promise<void> {
	const unit = store.graph.value?.units.find((u) => u.id === unitId);
	const before = unit?.flag ?? null;
	if (unit) unit.flag = flag;
	try {
		const u = await api.setFlag(unitId, { flag });
		const g = store.graph.value;
		const i = g?.units.findIndex((x) => x.id === u.id) ?? -1;
		if (g && i >= 0) g.units[i] = u;
		void store.plan.load();
	} catch (e) {
		if (unit) unit.flag = before;
		ui.say(`Couldn’t change it: ${message(e)}`, { label: 'Retry', run: () => void setFlag(store, unitId, flag) });
	}
}

/** Begin, answered: a cram session of `minutes`, its first block started, on the session runner. */
export async function beginCram(store: CourseStore, minutes: number): Promise<void> {
	try {
		const s = await api.startCram(store.id, { minutes });
		store.setCram(s);
		await goto(`/c/${store.id}/cram`);
		const i = nextIndex(s);
		if (i >= 0) await startBlock(store, s, i);
	} catch (e) {
		ui.say(`Couldn’t start the session: ${message(e)}`, { label: 'Retry', run: () => void beginCram(store, minutes) });
	}
}

/** Makes a block the active one; a block that teaches opens its tutor chat in the Tutor section right away. */
export async function startBlock(store: CourseStore, s: CramSession, i: number): Promise<void> {
	try {
		const next = await api.startBlock(s.id, i);
		store.setCram(next);
		if (teaches(next.blocks[i])) openBlock(store, next, i);
	} catch (e) {
		ui.say(`Couldn’t start it: ${message(e)}`, { label: 'Retry', run: () => void startBlock(store, s, i) });
	}
}

/** Units a recall block covers: for a recap, what this session taught so far; otherwise whatever is due. */
function recallScope(s: CramSession, i: number): string[] {
	if (s.blocks[i].kind !== 'recap') return [];
	return [...new Set(s.blocks.slice(0, i).flatMap((b) => (b.status === 'done' && b.unitId ? [b.unitId] : [])))];
}

/** Opens where a block happens: the tutor chat, a recall review, the cram sheet, or the mini mock. */
export function openBlock(store: CourseStore, s: CramSession, i: number): void {
	const b = s.blocks[i];
	const course = store.graph.value?.course;
	switch (b.kind) {
		case 'learn':
		case 'onceOver':
			if (b.chatId) {
				if (!store.hasChat(b.chatId)) void store.graph.load();
				ui.openChat(store.id, b.chatId);
			} else if (b.unitId) void learnWithTutor(store, b.unitId);
			break;
		case 'review':
		case 'recap':
		case 'warmup':
		case 'consolidate':
			reviewUnits(store.id, recallScope(s, i), b.kind !== 'review', { back: 'cram', minutes: b.minutes });
			break;
		case 'lastLook':
			void goto(`/c/${store.id}/sheet?back=cram`);
			break;
		case 'miniMock':
			if (course) {
				const covered = (store.plan.value?.units ?? []).filter((u) => u.depth !== null).map((u) => u.unitId);
				ui.quizSheet = { courseId: store.id, config: { ...defaultQuizConfig('mock', [], course), unitIds: covered, count: 12, timeLimitMin: Math.max(10, b.minutes) } };
			}
			break;
		case 'mock':
			newQuiz(store, 'mock', []);
			break;
		case 'checkpoint':
			if (b.unitId) newQuiz(store, 'checkpoint', [b.unitId]);
			break;
		case 'proveIt':
			void openProveIt(store);
			break;
		case 'prime':
			void startPriming(store);
			break;
		case 'break':
		case 'rest':
			break;
	}
}

export type Step = { label: string; detail: string; run: () => void };

/**
 * The one next thing to do today: finding what you know on a course that was never primed, then due reviews, then
 * Prove it, then the next unit to learn with the tutor, then a checkpoint, then practice. Reads today's plan when it
 * is loaded.
 */
export function nextStep(store: CourseStore): Step | null {
	const g = store.graph.value;
	if (!g) return null;
	const today = store.plan.value?.days[0];
	const open = today?.items.filter((i) => !i.done) ?? [];
	if (isOpen(store.priming.value)) return { label: 'Find what you know', detail: 'pick up where you left off', run: () => void startPriming(store) };
	const prime = open.find((i) => i.kind === 'prime');
	if (prime) {
		// a course under way only has the rest to find; the offer card says the same
		const units = hasProgress(g.units) ? unproven(g.units).length : g.units.length;
		const about = primeMinutes(units, live.agent.value?.available === false);
		return { label: 'Find what you know', detail: `about ${about} min`, run: () => void startPriming(store) };
	}
	// short on time: Begin asks how long there is right now, and an open session picks up where it was
	if (isCrunch(store.plan.value?.mode)) {
		const s = store.cram.value;
		if (isOpenCram(s)) {
			const b = s.blocks[activeIndex(s)] ?? s.blocks[nextIndex(s)];
			return { label: 'Back to the session', detail: b?.title ?? 'pick up where you left off', run: () => void goto(`/c/${store.id}/cram`) };
		}
		return { label: 'Study now', detail: 'you pick how long', run: () => (ui.howLong = store.id) };
	}
	const due = g.states.reduce((s, x) => s + x.cardsDue, 0);
	if (due > 0) {
		const m = today?.items.find((i) => i.kind === 'review')?.minutes;
		return { label: 'Review', detail: m ? minutes(m) : 'what’s due', run: () => reviewUnits(store.id) };
	}
	const prove = open.find((i) => i.kind === 'proveIt');
	if (prove) return { label: 'Prove it', detail: minutes(prove.minutes), run: () => void openProveIt(store) };
	const learn = open.find((i) => i.kind === 'learn' && i.unitId);
	const title = (id: string) => g.units.find((u) => u.id === id)?.title ?? 'the next unit';
	if (learn?.unitId) {
		const uid = learn.unitId;
		return { label: 'Learn', detail: title(uid), run: () => void learnWithTutor(store, uid) };
	}
	const statusOf = (id: string) => g.states.find((s) => s.unitId === id)?.status;
	const order = topoOrder(g.units, g.prereqs);
	if (!today) {
		const next = order.find((id) => statusOf(id) === 'learning' || statusOf(id) === 'ready');
		if (next) return { label: 'Learn', detail: title(next), run: () => void learnWithTutor(store, next) };
	}
	const check = open.find((i) => i.kind === 'checkpoint' && i.unitId);
	if (check?.unitId) {
		const uid = check.unitId;
		return { label: 'Checkpoint', detail: title(uid), run: () => newQuiz(store, 'checkpoint', [uid]) };
	}
	if (open.some((i) => i.kind === 'mock')) return { label: 'Mock exam', detail: 'the whole course', run: () => newQuiz(store, 'mock', []) };
	const fading = g.states.filter((s) => s.status === 'fading').map((s) => s.unitId);
	if (fading.length) return { label: 'Review', detail: 'fading units', run: () => reviewUnits(store.id, fading, true) };
	if (!g.units.length) return null;
	return { label: 'Practice', detail: 'your weak spots', run: () => newQuiz(store, 'practice', []) };
}

/** A guide or builder chat left alone this long is no longer what the learner was on, unless it waits on them. */
const STALE = 12 * HOUR;

/**
 * The last thing the learner was on (`lastSeen`) while it is still unfinished, by the server's state: a chat still
 * teaching or waiting on them, a quiz not handed in, an open "Find what you know" or cram session, a review with
 * cards left. `null` once it is finished or gone, and while that state is still loading.
 */
export function resumeStep(store: CourseStore): Step | null {
	const g = store.graph.value;
	const last = lastSeen.of(store.id);
	if (!g || !last) return null;
	switch (last.kind) {
		case 'chat': {
			const c = g.chats.find((x) => x.id === last.chatId);
			if (!c) return null;
			// its lesson plan says whether the teaching is over (loaded once, then kept live by the events)
			const log = store.messagesOf(c.id).value;
			const outline = log?.findLast((m) => m.outline)?.outline ?? null;
			const waiting = c.status === 'asking' || !!log?.findLast((m) => m.lesson)?.lesson?.awaits;
			const learned = (id: string) => {
				const u = g.units.find((x) => x.id === id);
				return !u || u.masteredAt !== null || u.testedOut;
			};
			const taught = (outline !== null && outline.current >= outline.steps.length) || (c.role === 'tutor' && c.unitIds.length > 0 && c.unitIds.every(learned));
			const stale = c.role !== 'tutor' && Date.now() - last.at > STALE;
			if (!waiting && c.status !== 'working' && (taught || stale)) return null;
			const detail = waiting
				? 'your turn'
				: c.status === 'working'
					? 'writing…'
					: outline
						? `step ${Math.min(outline.current + 1, outline.steps.length)} of ${outline.steps.length}`
						: 'pick up where you left off';
			return { label: `${ROLE_LABEL[c.role]}: ${c.title}`, detail, run: () => ui.openChat(store.id, c.id) };
		}
		case 'quiz': {
			const q = store.quizOf(last.quizId).value;
			if (!q || (q.status !== 'writing' && q.status !== 'ready' && q.status !== 'inProgress' && q.status !== 'rewriting')) return null;
			const kind = q.config.kind;
			const label = kind === 'placement' && q.title.startsWith('Prove it') ? 'Prove it' : kind === 'mock' ? 'Mock exam' : `${quizKindLabel(kind)} quiz`;
			const n = q.questions.length;
			const detail = q.status === 'writing' ? 'questions being written' : q.status === 'rewriting' ? 'turning into multiple choice' : q.status === 'ready' ? `${n} questions, not started` : `${q.answers.length} of ${n} answered`;
			return { label, detail, run: () => void goto(`/c/${store.id}/quiz/${q.id}`) };
		}
		case 'prime': {
			store.priming.ensure();
			const s = store.priming.value;
			if (!isOpen(s)) return null;
			const detail = s.status === 'preparing' ? 'questions being written' : s.mode === 'selfSort' ? 'sorting the units' : s.answered ? `${s.answered} answered` : 'pick up where you left off';
			return { label: 'Find what you know', detail, run: () => void startPriming(store) };
		}
		case 'cram': {
			store.cram.ensure();
			const s = store.cram.value;
			if (!isOpenCram(s)) return null;
			const b = s.blocks[activeIndex(s)] ?? s.blocks[nextIndex(s)];
			return { label: 'Cram session', detail: b?.title ?? 'pick up where you left off', run: () => void goto(`/c/${store.id}/cram`) };
		}
		case 'review': {
			const q = new URLSearchParams(last.query);
			// a cram session's recall block is over with its session
			if (q.get('back') === 'cram') {
				store.cram.ensure();
				if (!isOpenCram(store.cram.value)) return null;
			}
			const units = q.get('units')?.split(',').filter(Boolean) ?? [];
			const due = g.states.filter((s) => !units.length || units.includes(s.unitId)).reduce((n, s) => n + s.cardsDue, 0);
			const left = last.left ?? due;
			if (left <= 0 || (q.get('extra') !== '1' && due === 0)) return null;
			const scope = units.length === 1 ? (g.units.find((u) => u.id === units[0])?.title ?? 'one unit') : units.length ? `${units.length} units` : 'everything due';
			return { label: `Review, ${left} left`, detail: scope, run: () => void goto(`/c/${store.id}/review${last.query}`) };
		}
	}
}

export type Play = { verb: 'Continue' | 'Begin'; step: Step; title: string };

/**
 * The play button: Continue the last thing the learner was on while it is unfinished, else Begin today's next step.
 * `here` is what the screen shows now (a chat id, or `cram`): Continue never points at the place you are already on.
 */
export function playStep(store: CourseStore, here: string | null = null): Play | null {
	const last = lastSeen.of(store.id);
	const on = last?.kind === 'chat' ? last.chatId : (last?.kind ?? null);
	const resume = on !== here ? resumeStep(store) : null;
	if (resume) return { verb: 'Continue', step: resume, title: `Continue where you left off: ${resume.label} · ${resume.detail}. Once it’s finished, this goes back to the next planned step.` };
	const next = nextStep(store);
	if (!next) return null;
	const why = !last ? '' : on === here ? ' (you’re on what you were doing last)' : ' (what you were on last is finished)';
	return { verb: 'Begin', step: next, title: `Next planned step${why}: ${next.label} · ${next.detail}` };
}
