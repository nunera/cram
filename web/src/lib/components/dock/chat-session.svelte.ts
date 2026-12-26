/**
 * One chat as both of its faces read it: the dock's ChatView and the Cat tutor's stage. Its messages and the ones
 * still streaming, whether the agent works or waits, which lesson step listens, the stuck ladder, and (from
 * `Compose`) the learner's draft with Send; Stop.
 */
import { api } from '#lib/api/client.ts';
import { message, type CourseStore } from '#lib/api/events.svelte.ts';
import type { Chat, ChatMessage, Effort, StuckRung } from '#lib/api/bindings.ts';
import { lessonDone } from '#lib/actions.ts';
import { rememberChatEffort } from '#lib/effort.svelte.ts';
import { ROLE_LABEL } from '#lib/model.ts';
import { ui } from '#lib/ui.svelte.ts';
import { Compose } from './compose.svelte.ts';

export class ChatSession extends Compose {
	#store: () => CourseStore;
	#chat: () => Chat;

	constructor(store: () => CourseStore, chat: () => Chat) {
		super();
		this.#store = store;
		this.#chat = chat;
		this.keep(chat().id);
	}

	get store(): CourseStore {
		return this.#store();
	}
	get chat(): Chat {
		return this.#chat();
	}
	get role() {
		return this.chat.role;
	}
	get effort() {
		return this.chat.effort;
	}
	readonly takesPictures = true;

	res = $derived(this.store.messagesOf(this.chat.id));
	messages = $derived(this.res.value ?? []);
	streaming = $derived(
		Object.entries(this.store.streaming)
			.filter(([id, s]) => s.chatId === this.chat.id && !this.messages.some((m) => m.id === id))
			.map(([id, s]) => ({ id, text: s.text }))
	);
	working = $derived(this.chat.status === 'working');
	/** Loaded, with no message yet and no agent at it: the role and units can still change in place. */
	empty = $derived(this.res.value !== undefined && this.messages.length === 0 && this.chat.status !== 'working' && this.chat.status !== 'asking');
	/** the lesson plan is pinned over the log, not shown in it */
	log = $derived(this.messages.filter((m) => !m.outline));
	outline = $derived(this.messages.findLast((m) => m.outline)?.outline ?? null);
	openWidget = $derived(this.messages.some((m) => m.widget && !m.widget.reply));
	/** a waiting lesson step still takes words: only an open question holds the composer */
	locked = $derived(this.agentOff || (this.chat.status === 'asking' && this.openWidget));
	lessonWaits = $derived(this.chat.status === 'asking' && !this.openWidget);
	hint = $derived(
		this.lessonWaits
			? 'Or tell the tutor what’s unclear'
			: this.working
				? 'Add a follow-up (sent when it’s done)'
				: this.chat.excerpt && !this.messages.length
					? 'What do you want to know about this passage?'
					: `Ask the ${ROLE_LABEL[this.chat.role].toLowerCase()}…`
	);
	/** the step the tutor listens to: the newest, unanswered, with no question open after it */
	liveLesson = $derived.by(() => {
		if (this.working || this.openWidget) return null;
		const last = this.messages.findLast((m) => m.lesson)?.lesson;
		return last && !last.response ? last.id : null;
	});
	/** the lesson is over (plan done, or the unit mastered): the Tutor offers what to learn next */
	finished = $derived(this.chat.role === 'tutor' && !this.working && this.chat.status !== 'asking' && lessonDone(this.store, this.chat));
	/** the stuck ladder climbs across the tutor's retries of a problem: hint, next step, solution, then afresh */
	rungs = $derived.by(() => {
		const out = new Map<string, StuckRung>();
		let prev: StuckRung | null = null;
		for (const m of this.messages) {
			if (!m.widget) continue;
			out.set(m.widget.id, prev === 'hint' ? 'step' : prev === 'step' ? 'solution' : 'hint');
			prev = m.widget.reply?.stuck ?? null;
		}
		return out;
	});

	protected async deliver(text: string, pictures: Blob[]) {
		await api.send(this.chat.id, { text }, pictures);
	}

	/** The pick sticks to this chat, and the next new one starts with it. */
	async setEffort(e: Effort) {
		rememberChatEffort(this.store.id, e);
		this.store.upsertChat(await api.patchChat(this.chat.id, { effort: e }));
	}

	async stop() {
		try {
			await api.stop(this.chat.id);
		} catch (err) {
			ui.say(`Couldn’t stop it: ${message(err)}`);
		}
	}

	/** "Why does that work?" under a lesson step: a side thread on that step in a new tab; the lesson keeps waiting. */
	async whyBranch(m: ChatMessage) {
		const l = m.lesson;
		if (!l) return;
		const excerpt = `${l.title}: ${l.explanation}`.slice(0, 600);
		const c = await api.branch(this.chat.id, { messageId: m.id, excerpt, message: 'Why does that work?' });
		this.store.upsertChat(c);
		ui.dock.open({ courseId: this.store.id, chatId: c.id });
	}
}
