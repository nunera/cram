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
import type { Chat, ChatRole, Difficulty, PrimingMode, QuizKind } from './api/bindings.ts';
import { unitHref } from './components/unit/unit.ts';
import { learning } from './learning.svelte.ts';
import { startsWithNotes } from './components/unit/study.ts';
import { ROLE_LABEL, defaultQuizConfig, quizKindLabel, topoOrder } from './model.ts';
import { minutes, pct } from './format.ts';
import { lastSeen } from './last.svelte.ts';
import { nextChatEffort } from './effort.svelte.ts';
import { hasProgress, isOpen, primable, primeMinutes, unproven } from './priming.ts';
import { ui } from './ui.svelte.ts';
import { lessonFinished } from './tutorhome.ts';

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
		ui.dock.open({ courseId: store.id, chatId: existing.id });
		markStarted(store, unitId);
		if (existing.status === 'working' || existing.status === 'asking') return;
		try {
			const quizzes = store.quizzes.value ?? (await api.quizzes(store.id));
			const taken = quizzes
				.filter((q) => q.status === 'done' && (q.finishedAt ?? 0) > existing.updatedAt && q.questions.some((x) => x.unitId === unitId))
				.sort((a, b) => (b.finishedAt ?? 0) - (a.finishedAt ?? 0))[0];
			if (!taken) return;
			// CRAM tells the tutor in its own voice; nothing is posted as if the learner had typed it
			await api.goOverQuiz(existing.id, taken.id);
		} catch (e) {
			ui.say(`Couldn’t tell the tutor about your quiz: ${message(e)}`, { label: 'Retry', run: () => void learnWithTutor(store, unitId) });
		}
		return;
	}
	await newTutorSession(store, unitId);
}

/**
 * A new tutor session, beside any earlier ones: on a unit (marked started the first time), or with no unit on the
 * whole course, where the tutor asks what you want to learn.
 */
export async function newTutorSession(store: CourseStore, unitId: string | null): Promise<void> {
	try {
		// an empty first message: the server starts teaching on its own
		const chat = await api.createChat({ courseId: store.id, role: 'tutor', unitIds: unitId ? [unitId] : [], message: '', effort: nextChatEffort(store.id) });
		store.upsertChat(chat);
		ui.dock.open({ courseId: store.id, chatId: chat.id });
		if (unitId) markStarted(store, unitId);
	} catch (e) {
		ui.say(`Couldn’t start the tutor: ${message(e)}`, { label: 'Retry', run: () => void newTutorSession(store, unitId) });
	}
}

/** Started today: the plan's Learn for the unit is done, so the play button moves on to the next step. */
function markStarted(store: CourseStore, unitId: string): void {
	if (store.graph.value?.units.find((u) => u.id === unitId)?.startedAt !== null) return;
	void api
		.startUnit(unitId)
		.then(() => store.plan.load())
		.catch(() => undefined);
}

/** A chat of any role attached to units, with an optional first message. */
export async function startChat(store: CourseStore, role: ChatRole, unitIds: string[], text: string): Promise<void> {
	try {
		const chat = await api.createChat({ courseId: store.id, role, unitIds, message: text, effort: nextChatEffort(store.id) });
		store.upsertChat(chat);
		ui.dock.open({ courseId: store.id, chatId: chat.id });
	} catch (e) {
		ui.say(`Couldn’t start the chat: ${message(e)}`);
		throw e;
	}
}

/** The chat and every branch under it, the chat first. */
export function chatTree(chats: Chat[], chatId: string): string[] {
	const out = [chatId];
	for (let i = 0; i < out.length; i++) for (const c of chats) if (c.parentId === out[i]) out.push(c.id);
	return out;
}

/**
 * Deletes chats, each with every branch under it (the server stops their agents), one after another; pass the chats
 * picked, not their branches. Their tabs close, so the dock shows the next chat, and Continue forgets them. A failure
 * stops there and says so, offering to retry the rest. Answers whether all of them were deleted.
 */
export async function deleteChats(store: CourseStore, chatIds: string[]): Promise<boolean> {
	for (const [i, chatId] of chatIds.entries()) {
		const gone = chatTree(store.chats, chatId);
		try {
			await api.deleteChat(chatId);
		} catch (e) {
			const rest = chatIds.slice(i);
			ui.say(`Couldn’t delete ${rest.length === 1 ? 'the chat' : `${rest.length} of the chats`}: ${message(e)}`, { label: 'Retry', run: () => void deleteChats(store, rest) });
			return false;
		}
		lastSeen.forgetChats(store.id, gone);
		for (const id of gone) ui.dock.closeTab(store.id, id);
		store.removeChats(gone);
	}
	return true;
}

/** A review session, of these units (all when none) and, with `extra`, beyond what is due. */
export function reviewUnits(courseId: string, unitIds: string[] = [], extra = false): void {
	const q = new URLSearchParams();
	if (unitIds.length) q.set('units', unitIds.join(','));
	if (extra) q.set('extra', '1');
	const s = q.toString();
	void goto(`/c/${courseId}/review${s ? `?${s}` : ''}`);
}

export function newQuiz(store: CourseStore, kind: QuizKind, unitIds: string[], difficulty?: Difficulty): void {
	const course = store.graph.value?.course;
	if (!course) return;
	const config = defaultQuizConfig(kind, unitIds, course);
	ui.quizSheet = { courseId: store.id, config: difficulty ? { ...config, difficulty } : config };
}

/**
 * A plan's Notes step: the unit page at its notes, or the four-step path through the unit (Notes → Quiz → Fix →
 * Level) when the recipe starts with notes. The unit counts as started, so the step is done.
 */
export async function openNotes(store: CourseStore, unitId: string): Promise<void> {
	api.startUnit(unitId).catch((e: unknown) => ui.say(`Couldn’t mark the unit started: ${message(e)}`));
	await learning.load();
	await goto(startsWithNotes(learning.profile) ? `${unitHref(store.id, unitId)}/path` : `${unitHref(store.id, unitId)}#notes`);
}

/** A plan's Shaky parts step: the unit's notes, at the first part marked Shaky. */
export function openShaky(store: CourseStore, unitId: string): void {
	void goto(`${unitHref(store.id, unitId)}#shaky`);
}

/** A plan's Practice step: a practice quiz on its unit (or what has been learned), as hard as the step says. */
export function practice(store: CourseStore, unitId: string | null, difficulty?: Difficulty | null): void {
	newQuiz(store, 'practice', unitId ? [unitId] : [], difficulty ?? undefined);
}

/**
 * "Find what you know" over the whole course (no `unitIds`) or a unit and its branch, in the dock beside the map (half
 * and half, so the map colours itself as the answers come in; expanded, it is full screen), wherever it is started: a
 * unit's notes beside it would give the answers. An open session is resumed instead of starting a second one.
 */
export async function startPriming(store: CourseStore, unitIds: string[] = [], mode: PrimingMode | null = null): Promise<void> {
	const open = () => {
		ui.dock.open({ courseId: store.id, view: 'priming', size: ui.dock.at(store.id).size === 'full' ? 'full' : 'half' });
		if (page.url.pathname !== `/c/${store.id}`) void goto(`/c/${store.id}`);
	};
	if (isOpen(store.priming.value)) {
		open();
		return;
	}
	try {
		const s = await api.startPriming(store.id, { unitIds, mode });
		store.primingResult = null;
		store.setPriming(s);
		ui.selected = [];
		void store.graph.load();
		open();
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
 * Opens Begin's chooser, What's next. It hangs off Begin in the course shell, so from a focus screen (review, quiz,
 * the cram sheet) it opens over the map.
 */
export async function chooseNext(courseId: string): Promise<void> {
	const path = page.url.pathname;
	if (!path.startsWith(`/c/${courseId}`) || /\/(review|quiz|sheet)(\/|$)/.test(path)) await goto(`/c/${courseId}`);
	ui.whatsNext = courseId;
}

/**
 * One thing to do. `unitIds`: the units it teaches (What's next leaves them out of its list, since Begin already
 * offers them); `chooser`: it only opens What's next.
 */
export type Step = { label: string; detail: string; run: () => void; unitIds?: string[]; chooser?: boolean };

/**
 * The unit to learn next: today's first planned Learn (or once-over) not yet done, else the first unit in learning
 * order being learned or ready to learn. `null` when there is none.
 */
export function nextUnit(store: CourseStore): string | null {
	const g = store.graph.value;
	if (!g) return null;
	store.plan.ensure();
	const planned = store.plan.value?.days[0]?.items.find((i) => (i.kind === 'learn' || i.kind === 'onceOver') && !i.done && i.unitId)?.unitId;
	if (planned) return planned;
	const statusOf = (id: string) => g.states.find((s) => s.unitId === id)?.status;
	return topoOrder(g.units, g.prereqs).find((id) => statusOf(id) === 'learning' || statusOf(id) === 'ready') ?? null;
}

/**
 * The one next thing to do today: a "Find what you know" already under way (some answers in), else today's first
 * open plan item in the plan's order (Find what you know on a course never primed,
 * Learn a unit with the tutor, due reviews, Prove it, a checkpoint, a mock), else due reviews, else What's next.
 * `here`: the chat on screen; the Learn of a unit it teaches is already under way, so the step after it is next.
 */
export function nextStep(store: CourseStore, here: string | null = null): Step | null {
	const g = store.graph.value;
	if (!g) return null;
	store.priming.ensure();
	store.plan.ensure();
	const s = store.priming.value;
	// an open session nobody answered in (opened by a stray click or key) never stands in front of the plan
	if (isOpen(s) && s.answered > 0 && primable(g.course)) return { label: 'Find what you know', detail: `${s.answered} answered`, run: () => void startPriming(store) };
	// the plan decides what comes next: nothing to say until it loaded (unless it can't)
	if (store.plan.value === undefined && !store.plan.error) return null;
	const due = g.states.reduce((n, x) => n + x.cardsDue, 0);
	const title = (id: string) => g.units.find((u) => u.id === id)?.title ?? 'the next unit';
	for (const item of store.plan.value?.days[0]?.items ?? []) {
		if (item.done) continue;
		const uid = item.unitId;
		switch (item.kind) {
			case 'prime': {
				// a course under way only has the rest to find; the offer card says the same
				const units = hasProgress(g.units) ? unproven(g.units).length : g.units.length;
				const about = primeMinutes(units, live.agent.value?.available === false);
				return { label: 'Find what you know', detail: `about ${about} min`, run: () => void startPriming(store) };
			}
			case 'learn':
			case 'onceOver':
				if (uid && !g.chats.some((c) => c.id === here && c.role === 'tutor' && c.unitIds.includes(uid)))
					return { label: `Learn: ${title(uid)}`, detail: `about ${minutes(item.minutes)} with the tutor`, run: () => void learnWithTutor(store, uid), unitIds: [uid] };
				break;
			case 'notes':
				if (uid) return { label: `Notes: ${title(uid)}`, detail: `about ${minutes(item.minutes)}`, run: () => void openNotes(store, uid), unitIds: [uid] };
				break;
			case 'shaky':
				if (uid) return { label: `Shaky parts: ${title(uid)}`, detail: `about ${minutes(item.minutes)}`, run: () => openShaky(store, uid), unitIds: [uid] };
				break;
			case 'practice':
				return { label: item.title, detail: `about ${minutes(item.minutes)}`, run: () => practice(store, uid, item.difficulty) };
			case 'review':
				if (due > 0) return { label: 'Review', detail: minutes(item.minutes), run: () => reviewUnits(store.id) };
				break;
			case 'consolidate': {
				const fading = g.states.filter((x) => x.status === 'fading').map((x) => x.unitId);
				if (fading.length) return { label: 'Review', detail: 'fading units', run: () => reviewUnits(store.id, fading, true) };
				break;
			}
			case 'proveIt':
				return { label: 'Prove it', detail: minutes(item.minutes), run: () => void openProveIt(store) };
			case 'checkpoint':
				// not while its lesson is on screen and still teaching: the lesson offers the checkpoint when it ends
				if (uid && !g.chats.some((c) => c.id === here && c.role === 'tutor' && c.unitIds.includes(uid) && !lessonDone(store, c)))
					return { label: 'Checkpoint', detail: title(uid), run: () => newQuiz(store, 'checkpoint', [uid]) };
				break;
			case 'mock':
				return { label: 'Mock exam', detail: 'the whole course', run: () => newQuiz(store, 'mock', []) };
			case 'rest':
				break;
		}
	}
	if (due > 0) return { label: 'Review', detail: 'what’s ready', run: () => reviewUnits(store.id) };
	// a quick cram of one unit has nothing to choose between
	if (!g.units.length || (g.course.quick && g.units.length === 1)) return null;
	return { label: 'What’s next', detail: 'pick what to learn', run: () => void chooseNext(store.id), chooser: true };
}

/**
 * Makes the quiz or chat messages `resumeStep` reads for the course's last thing, and returns the store. State a
 * Svelte derived creates is not tracked by that same derived, so a derived calling `resumeStep` on its own would
 * never see that quiz or chat arrive; call this in a derived of its own and read the result in the next.
 */
export function withResumeSources(store: CourseStore): CourseStore {
	const last = lastSeen.of(store.id);
	if (last?.kind === 'quiz') store.quizOf(last.quizId);
	else if (last?.kind === 'chat') store.messagesOf(last.chatId);
	return store;
}

/**
 * The last thing the learner was on (`lastSeen`) while it is still unfinished, by the server's state: a tutor lesson
 * still teaching or waiting on them, a builder or guide chat only while a question it asked waits on them (a
 * finished build is not resumable), a quiz not handed in, an open "Find what you know", a review with cards left.
 * `null` once it is finished or gone, and while that state is still loading. Inside a `$derived`, pass the store
 * through `withResumeSources` in a derived of its own first, or the quiz or chat it loads is never seen.
 */
export function resumeStep(store: CourseStore): Step | null {
	const g = store.graph.value;
	const last = lastSeen.of(store.id);
	if (!g || !last) return null;
	switch (last.kind) {
		case 'chat': {
			const c = g.chats.find((x) => x.id === last.chatId);
			if (!c) return null;
			// a recipe without the tutor never sends Continue into a chat
			if (c.role === 'tutor' && learning.profile?.tweaks.chat === false) return null;
			const log = store.messagesOf(c.id).value;
			const label = `${ROLE_LABEL[c.role]}: ${c.title}`;
			if (c.role !== 'tutor') {
				const widget = log?.at(-1)?.widget;
				const asks = c.status === 'asking' || (!!widget && widget.reply === null);
				return asks ? { label, detail: 'your turn', run: () => ui.dock.open({ courseId: store.id, chatId: c.id }) } : null;
			}
			const outline = log?.findLast((m) => m.outline)?.outline ?? null;
			const waiting = c.status === 'asking' || !!log?.findLast((m) => m.lesson)?.lesson?.awaits;
			if (!waiting && c.status !== 'working' && lessonDone(store, c)) return null;
			const detail = waiting
				? 'your turn'
				: c.status === 'working'
					? 'writing…'
					: outline
						? `step ${Math.min(outline.current + 1, outline.steps.length)} of ${outline.steps.length}`
						: 'pick up where you left off';
			return { label, detail, run: () => ui.dock.open({ courseId: store.id, chatId: c.id }), unitIds: c.unitIds };
		}
		case 'quiz': {
			const q = store.quizOf(last.quizId).value;
			if (!q || (q.status !== 'writing' && q.status !== 'ready' && q.status !== 'inProgress')) return null;
			const kind = q.config.kind;
			const label = kind === 'placement' && q.title.startsWith('Prove it') ? 'Prove it' : kind === 'mock' ? 'Mock exam' : `${quizKindLabel(kind)} quiz`;
			const n = q.questions.length;
			const detail = q.status === 'writing' ? 'questions being written' : q.status === 'ready' ? `${n} questions, not started` : `${q.answers.length} of ${n} answered`;
			return { label, detail, run: () => void goto(`/c/${store.id}/quiz/${q.id}`) };
		}
		case 'prime': {
			store.priming.ensure();
			const s = store.priming.value;
			if (!isOpen(s) || !primable(g.course)) return null;
			const detail = s.status === 'preparing' ? 'questions being written' : s.mode === 'selfSort' ? 'sorting the units' : s.answered ? `${s.answered} answered` : 'pick up where you left off';
			return { label: 'Find what you know', detail, run: () => void startPriming(store) };
		}
		case 'review': {
			const q = new URLSearchParams(last.query);
			const units = q.get('units')?.split(',').filter(Boolean) ?? [];
			const due = g.states.filter((s) => !units.length || units.includes(s.unitId)).reduce((n, s) => n + s.cardsDue, 0);
			const left = last.left ?? due;
			if (left <= 0 || (q.get('extra') !== '1' && due === 0)) return null;
			// no count of cards left: Begin never says how many are waiting
			const scope = units.length === 1 ? (g.units.find((u) => u.id === units[0])?.title ?? 'one unit') : units.length ? `${units.length} units` : 'pick up where you left off';
			return { label: 'Review', detail: scope, run: () => void goto(`/c/${store.id}/review${last.query}`) };
		}
	}
}

export type Play = { verb: 'Continue' | 'Begin'; step: Step; title: string };

/**
 * A chat's teaching is over (`lessonFinished`): the Tutor then offers What's next. Messages load once, then the
 * events keep them live.
 */
export function lessonDone(store: CourseStore, c: Chat): boolean {
	const outline = store.messagesOf(c.id).value?.findLast((m) => m.outline)?.outline ?? null;
	return lessonFinished(outline && { current: outline.current, steps: outline.steps.length }, c, store.graph.value?.units);
}

/**
 * The play button: Continue the last thing the learner was on while it is unfinished, else Begin today's next step
 * (`nextStep`: the plan's next item, What's next once the plan has nothing left today).
 * `here` is what the screen shows now (a chat id): Continue never points at the place you are already on.
 */
export function playStep(store: CourseStore, here: string | null = null): Play | null {
	const last = lastSeen.of(store.id);
	const on = last?.kind === 'chat' ? last.chatId : (last?.kind ?? null);
	const resume = on !== here ? resumeStep(store) : null;
	if (resume) return { verb: 'Continue', step: resume, title: `Continue where you left off: ${resume.label} · ${resume.detail}. Once it’s finished, this goes back to the next planned step.` };
	const next = nextStep(store, here);
	if (!next) return null;
	const tutored = last?.kind === 'chat' ? store.graph.value?.chats.find((c) => c.id === last.chatId) : undefined;
	const why = !last
		? ''
		: tutored?.role === 'tutor' && lessonDone(store, tutored)
			? ` (the lesson on ${tutored.title} is finished)`
			: on === here
				? ' (you’re on what you were doing last)'
				: ' (what you were on last is finished)';
	return { verb: 'Begin', step: next, title: `Next planned step${why}: ${next.label} · ${next.detail}` };
}
