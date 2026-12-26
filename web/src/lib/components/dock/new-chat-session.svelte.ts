/**
 * The new chat's message box (NewChatView): the first message creates the chat with the draft's role and units, and
 * the chat takes the draft's tab. Until then nothing exists on the server, so no agent runs and All chats doesn't list
 * it. The effort picked here is the one the chat starts with. Words only: pictures go in from the second message.
 */
import { api } from '#lib/api/client.ts';
import type { CourseStore } from '#lib/api/events.svelte.ts';
import type { Effort } from '#lib/api/bindings.ts';
import { nextChatEffort, rememberChatEffort } from '#lib/effort.svelte.ts';
import { ui } from '#lib/ui.svelte.ts';
import { Compose } from './compose.svelte.ts';
import { startBody, type NewChatDraft } from './new-chat.ts';

export class NewChatSession extends Compose {
	#store: () => CourseStore;
	#draft: () => NewChatDraft;

	constructor(store: () => CourseStore, draft: () => NewChatDraft) {
		super();
		this.#store = store;
		this.#draft = draft;
		this.keep(store().id);
	}

	get store(): CourseStore {
		return this.#store();
	}
	get role() {
		return this.#draft().role;
	}
	effort = $derived(nextChatEffort(this.store.id) ?? this.store.graph.value?.course.settings.effort ?? 'normal');
	locked = $derived(this.agentOff);
	readonly working = false;
	readonly takesPictures = false;
	get hint() {
		if (this.role === 'tutor') return this.#draft().unitIds.length ? 'Ask the tutor…' : 'What do you want to learn?';
		return this.role === 'builder' ? 'What should change on the map?' : 'Ask the guide…';
	}

	async setEffort(e: Effort) {
		rememberChatEffort(this.store.id, e);
	}

	protected async deliver(text: string) {
		// Send is only on with words in the box (no pictures here), so there is a body
		const chat = await api.createChat(startBody(this.store.id, this.#draft(), text, nextChatEffort(this.store.id))!);
		this.store.upsertChat(chat);
		ui.dock.started(this.store.id, chat.id);
	}
}
