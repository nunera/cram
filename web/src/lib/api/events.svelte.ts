/**
 * Live state: one event stream for the whole app (reconnecting with backoff, see client.ts), typed dispatch, and rune
 * stores per course (graph, chats, messages with streaming deltas, quizzes, plan, insights, cards). Screens read
 * these stores and call `api` for writes; the events keep every open view current.
 */
import { api, type StreamState } from './client.ts';
import { account } from '../account.svelte.ts';
import { build } from '../build.svelte.ts';
import { together } from '../components/together/room.svelte.ts';
import { learning } from '../learning.svelte.ts';
import type { ShareProgress } from '../share.ts';
import type {
	AgentInfo,
	Card,
	UnitNotes,
	CourseVoice,
	Chat,
	ChatMessage,
	Course,
	CourseGraph,
	CramSheet,
	Event,
	Folder,
	Insights,
	MergeReport,
	Plan,
	PrimingResult,
	PrimingSession,
	ProgressLine,
	Quiz,
	UnitLevel,
	UpdateCheck
} from './bindings.ts';

/** A value fetched from the server, with its error in place and a retry. */
export class Resource<T> {
	value = $state<T | undefined>(undefined);
	error = $state<string | null>(null);
	loading = $state(false);
	#fetch: () => Promise<T>;
	#seq = 0;
	#queued = false;

	constructor(fetch: () => Promise<T>) {
		this.#fetch = fetch;
	}

	/** Fetches (again); concurrent loads resolve to the latest. Errors stay on the resource, never thrown. */
	async load(): Promise<void> {
		const seq = ++this.#seq;
		this.loading = true;
		try {
			const v = await this.#fetch();
			if (seq !== this.#seq) return;
			this.value = v;
			this.error = null;
		} catch (e) {
			if (seq !== this.#seq) return;
			this.error = message(e);
		} finally {
			if (seq === this.#seq) this.loading = false;
		}
	}

	/** Loads once; later calls are no-ops while a value or a load exists. */
	ensure(): void {
		if (this.value === undefined && !this.loading && !this.#queued) {
			this.#queued = true;
			queueMicrotask(() => {
				this.#queued = false;
				if (this.value === undefined && !this.loading) void this.load();
			});
		}
	}
}

/** Starts a first load outside the current reaction, so screens can ask for data from `$derived`. */
function later(r: Resource<unknown>): void {
	queueMicrotask(() => void r.load());
}

export function message(e: unknown): string {
	return e instanceof Error ? e.message : String(e);
}

/** A message being streamed: its text so far. */
export type Streaming = { chatId: string; text: string };

export class CourseStore {
	readonly id: string;
	readonly graph: Resource<CourseGraph>;
	readonly quizzes: Resource<Quiz[]>;
	readonly plan: Resource<Plan>;
	readonly insights: Resource<Insights>;
	/** Every unit's level (docs/levels.md), loaded by what shows it; refreshed whenever answers or twins may move it. */
	readonly levels: Resource<UnitLevel[]>;
	/** Cards per unit id, loaded when a unit is opened. Each resource is reactive; the maps only cache them. */
	readonly cards = new Map<string, Resource<Card[]>>();
	/** Messages per chat id, loaded when a chat is opened. */
	readonly messages = new Map<string, Resource<ChatMessage[]>>();
	/** Notes per unit id, loaded when a unit is opened. */
	readonly notes = new Map<string, Resource<UnitNotes>>();
	/** The course's voice card, loaded by what shows it (Sources, Settings). */
	readonly voice: Resource<CourseVoice>;
	/** Assistant messages being written, by message id. */
	streaming = $state<Record<string, Streaming>>({});
	/** Single quizzes opened for taking, by id. */
	readonly quiz = new Map<string, Resource<Quiz>>();
	/** The progress log of quizzes being written (or that failed), by quiz id, loaded when one is opened. */
	readonly progress = new Map<string, Resource<ProgressLine[]>>();
	/** Whether the share this course came from has a newer revision (imported courses only). */
	readonly update: Resource<UpdateCheck>;
	/** The update revision the learner chose "Later" for; the banner stays away until a newer one. */
	updateLater = $state(0);
	#forceUpdate = false;
	/** "Find what you know": the course's open session (resumed after a reload), or the one just finished. */
	readonly priming: Resource<PrimingSession | null>;
	/** What the last finished session found, shown on the map until the learner moves on. */
	primingResult = $state<PrimingResult | null>(null);
	/** How far the publish in progress got (`shareProgress` events); null when none runs. */
	shareProgress = $state<ShareProgress | null>(null);
	/** The cram sheet, loaded when it is opened. */
	readonly sheet: Resource<CramSheet>;

	constructor(id: string) {
		this.id = id;
		this.graph = new Resource(() => api.graph(id));
		this.quizzes = new Resource(() => api.quizzes(id));
		this.plan = new Resource(() => api.plan(id));
		this.insights = new Resource(() => api.insights(id));
		this.levels = new Resource(() => api.levels(id));
		this.update = new Resource(() => {
			const force = this.#forceUpdate;
			this.#forceUpdate = false;
			return api.checkUpdate(id, force);
		});
		this.priming = new Resource(() => api.openPriming(id));
		this.sheet = new Resource(() => api.sheet(id));
		this.voice = new Resource(() => api.voice(id));
	}

	/**
	 * Takes a session the server sent (a response or an event's refetch). A slower, older copy of the same session never
	 * replaces a newer one: answers only go up, and a finished session stays finished.
	 */
	setPriming(s: PrimingSession): void {
		const cur = this.priming.value;
		if (cur && cur.id === s.id) {
			const closed = (x: PrimingSession) => x.status === 'done' || x.status === 'abandoned';
			if (s.answered < cur.answered || (closed(cur) && !closed(s))) return;
		} else if (cur && (cur.status === 'preparing' || cur.status === 'ready') && s.createdAt < cur.createdAt) return;
		this.priming.value = s;
	}

	/**
	 * Asks whether the share this course came from (callers check it came from one) has a newer revision. Cheap to
	 * call on every open: the server answers from its last check for a few hours; `force` asks the share now.
	 */
	checkForUpdate(force = false): void {
		if (this.update.loading && !force) return;
		this.#forceUpdate = force;
		void this.update.load();
	}

	/** Applies the share's newer revision (Update on the map and in Settings) and reloads what it changed. */
	async applyUpdate(): Promise<MergeReport> {
		const report = await api.applyUpdate(this.id);
		const c = this.update.value;
		if (c) this.update.value = { ...c, available: false, current: c.latest, changes: null };
		void this.graph.load();
		void this.plan.load();
		void live.courses.load();
		return report;
	}

	get chats(): Chat[] {
		return this.graph.value?.chats ?? [];
	}

	/** One unit's cards; `''`: every card of the course. */
	cardsOf(unitId: string): Resource<Card[]> {
		let r = this.cards.get(unitId);
		if (!r) {
			r = new Resource(() => api.cards(this.id, unitId));
			this.cards.set(unitId, r);
			later(r);
		}
		return r;
	}

	/** One unit's notes. */
	notesOf(unitId: string): Resource<UnitNotes> {
		let r = this.notes.get(unitId);
		if (!r) {
			r = new Resource(() => api.unitNotes(unitId));
			this.notes.set(unitId, r);
			later(r);
		}
		return r;
	}

	messagesOf(chatId: string): Resource<ChatMessage[]> {
		let r = this.messages.get(chatId);
		if (!r) {
			r = new Resource(() => api.messages(chatId));
			this.messages.set(chatId, r);
			later(r);
		}
		return r;
	}

	quizOf(id: string): Resource<Quiz> {
		let r = this.quiz.get(id);
		if (!r) {
			r = new Resource(() => api.quiz(id));
			this.quiz.set(id, r);
			later(r);
		}
		return r;
	}

	progressOf(quizId: string): Resource<ProgressLine[]> {
		let r = this.progress.get(quizId);
		if (!r) {
			r = new Resource(() => api.quizProgress(quizId));
			this.progress.set(quizId, r);
			later(r);
		}
		return r;
	}

	/** Puts a chat into the graph's list (new or changed) without waiting for a refetch. */
	upsertChat(chat: Chat): void {
		const g = this.graph.value;
		if (!g) return;
		const i = g.chats.findIndex((c) => c.id === chat.id);
		if (i >= 0) g.chats[i] = chat;
		else g.chats.push(chat);
	}

	/** Takes deleted chats out of the graph's list and drops their messages, without waiting for a refetch. */
	removeChats(ids: string[]): void {
		const g = this.graph.value;
		if (g) g.chats = g.chats.filter((c) => !ids.includes(c.id));
		for (const id of ids) this.messages.delete(id);
	}

	/** Puts a quiz into the list and the single-quiz cache. */
	upsertQuiz(q: Quiz): void {
		const list = this.quizzes.value;
		if (list) {
			const i = list.findIndex((x) => x.id === q.id);
			if (i >= 0) list[i] = q;
			else list.unshift(q);
		}
		const one = this.quiz.get(q.id);
		if (one) one.value = q;
	}

	/** Takes a deleted quiz out of the list and the single-quiz cache; a page still open on it says it was deleted. */
	removeQuiz(id: string): void {
		if (this.quizzes.value) this.quizzes.value = this.quizzes.value.filter((q) => q.id !== id);
		const one = this.quiz.get(id);
		if (one) {
			one.value = undefined;
			one.error = 'It was deleted.';
		}
		this.progress.delete(id);
	}

	hasChat(chatId: string): boolean {
		return this.chats.some((c) => c.id === chatId) || this.messages.has(chatId);
	}

	apply(e: Event): void {
		switch (e.type) {
			case 'chatDelta': {
				const s = this.streaming[e.messageId];
				this.streaming[e.messageId] = { chatId: e.chatId, text: (s?.text ?? '') + e.delta };
				break;
			}
			case 'chatMessage': {
				const m = e.message;
				delete this.streaming[m.id];
				const r = this.messages.get(m.chatId);
				if (r?.value) {
					const i = r.value.findIndex((x) => x.id === m.id);
					if (i >= 0) r.value[i] = m;
					else r.value.push(m);
				}
				break;
			}
			case 'chatStatus': {
				const c = this.chats.find((x) => x.id === e.chatId);
				if (c) {
					c.status = e.status;
					c.error = e.error;
				}
				if (e.status !== 'working') {
					// whatever was streaming for this chat is final now or abandoned; the stored message replaces it
					for (const [id, s] of Object.entries(this.streaming)) if (s.chatId === e.chatId && e.status === 'error') delete this.streaming[id];
				}
				break;
			}
			case 'chatCreated':
				this.upsertChat(e.chat);
				break;
			case 'graphChanged':
				void this.graph.load();
				if (this.levels.value) void this.levels.load();
				break;
			case 'cardsChanged': {
				const targets = e.unitId ? [this.cards.get(e.unitId), this.cards.get('')] : [...this.cards.values()];
				for (const r of targets) if (r) void r.load();
				void this.graph.load();
				if (this.levels.value) void this.levels.load();
				if (this.insights.value) void this.insights.load();
				break;
			}
			case 'quizChanged':
				void api.quiz(e.quizId).then(
					(q) => this.upsertQuiz(q),
					async () => {
						// deleted, here or in another window, unless the list still has it
						await this.quizzes.load();
						if (this.quizzes.value && !this.quizzes.value.some((q) => q.id === e.quizId)) this.removeQuiz(e.quizId);
					}
				);
				break;
			case 'quizProgress': {
				const list = this.progress.get(e.quizId)?.value;
				if (list) {
					// like the server: a count right after a count replaces it, and the last 50 are kept
					if (e.line.kind === 'count' && list.at(-1)?.kind === 'count') list[list.length - 1] = e.line;
					else list.push(e.line);
					if (list.length > 50) list.splice(0, list.length - 50);
				}
				break;
			}
			case 'planChanged':
				if (this.plan.value || this.plan.loading) void this.plan.load();
				break;
			case 'shareProgress':
				this.shareProgress = { sent: e.sent, total: e.total };
				break;
			case 'courseChanged':
				void this.graph.load();
				if (this.plan.value) void this.plan.load();
				void live.courses.load();
				break;
			case 'primingChanged':
				void api.primingSession(e.sessionId).then(
					(s) => {
						const before = this.priming.value;
						this.setPriming(s);
						// finishing or stopping changes the course's priming state, the units' priors and the plan
						if ((s.status === 'done' || s.status === 'abandoned') && before?.id === s.id && before.status !== s.status) {
							void this.graph.load();
							if (this.plan.value) void this.plan.load();
							void live.courses.load();
						}
					},
					() => void this.priming.load()
				);
				break;
			case 'sheetChanged':
				if (this.sheet.value || this.sheet.loading) void this.sheet.load();
				break;
			case 'notesChanged':
				void this.notes.get(e.unitId)?.load();
				break;
			case 'voiceChanged':
				if (this.voice.value || this.voice.loading) void this.voice.load();
				break;
			case 'notesProgress': {
				const list = this.notes.get(e.unitId)?.value?.progress;
				if (list) {
					// like the server: a count right after a count replaces it, and the last 50 are kept
					if (e.line.kind === 'count' && list.at(-1)?.kind === 'count') list[list.length - 1] = e.line;
					else list.push(e.line);
					if (list.length > 50) list.splice(0, list.length - 50);
				}
				break;
			}
		}
	}
}

class Live {
	state = $state<StreamState>('connecting');
	readonly agent = new Resource<AgentInfo>(() => api.agent());
	readonly courses = new Resource<Course[]>(() => api.courses());
	/** Home's folders, loaded by what shows them. */
	readonly folders = new Resource<Folder[]>(() => api.folders());
	#stores = new Map<string, CourseStore>();
	#close: (() => void) | undefined;
	/** The stream dropped since it was last open (a retry goes `retrying` → `connecting` → `open`). */
	#gap = false;

	/** Opens the stream once for the app's lifetime. */
	start(): () => void {
		if (!this.#close) {
			this.#close = api.subscribe(
				(e) => this.#dispatch(e),
				(s) => {
					this.state = s;
					build.up = s === 'open';
					if (s === 'retrying') this.#gap = true;
					// back after a gap: events were missed, so everything open is refetched, and the server may be a
					// newer CRAM
					if (s === 'open' && this.#gap) {
						this.#gap = false;
						this.#refreshAll();
						void build.check();
					}
				}
			);
		}
		return () => {
			this.#close?.();
			this.#close = undefined;
		};
	}

	course(id: string): CourseStore {
		let s = this.#stores.get(id);
		if (!s) {
			s = new CourseStore(id);
			this.#stores.set(id, s);
		}
		return s;
	}

	/** Forgets a deleted course's store. */
	drop(id: string): void {
		this.#stores.delete(id);
	}

	#dispatch(e: Event) {
		if ('courseId' in e) {
			this.#stores.get(e.courseId)?.apply(e);
			if (e.type === 'courseChanged' && !this.#stores.has(e.courseId)) void this.courses.load();
			return;
		}
		if (e.type === 'chatCreated') {
			this.#stores.get(e.chat.courseId)?.apply(e);
			return;
		}
		if (e.type === 'accountChanged') {
			account.changed();
			return;
		}
		if (e.type === 'togetherChanged') {
			together.apply(e.together);
			return;
		}
		if (e.type === 'learningChanged') {
			learning.changed();
			return;
		}
		if (e.type === 'agentChanged') {
			void this.agent.load();
			return;
		}
		if (e.type === 'foldersChanged') {
			if (this.folders.value) void this.folders.load();
			return;
		}
		const chatId = e.type === 'chatMessage' ? e.message.chatId : e.chatId;
		for (const s of this.#stores.values()) if (s.hasChat(chatId)) s.apply(e);
	}

	#refreshAll() {
		void this.courses.load();
		if (this.folders.value) void this.folders.load();
		void this.agent.load();
		together.refresh();
		for (const s of this.#stores.values()) {
			if (s.graph.value) void s.graph.load();
			if (s.plan.value) void s.plan.load();
			if (s.quizzes.value) void s.quizzes.load();
			for (const r of s.quiz.values()) if (r.value) void r.load();
			for (const r of s.progress.values()) void r.load();
			for (const r of s.messages.values()) void r.load();
			for (const r of s.notes.values()) void r.load();
			if (s.priming.value !== undefined) void s.priming.load();
			if (s.sheet.value) void s.sheet.load();
			if (s.voice.value) void s.voice.load();
		}
	}
}

export const live = new Live();
