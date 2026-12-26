/**
 * The learner's next message, as the Composer reads it: the words and pictures waiting to go, Send, files dragged
 * over the chat, and the effort the agent puts in. A chat's (`ChatSession`) sends into the chat; a new chat's
 * (`NewChatSession`) creates the chat with it.
 */
import { live, message, type CourseStore } from '#lib/api/events.svelte.ts';
import type { ChatRole, Effort } from '#lib/api/bindings.ts';
import { MAX_PICTURES, picturesIn, prepare, room } from '#lib/pictures.ts';

/** A picture waiting in the draft: scaled and re-encoded, with a URL for its thumbnail. */
export type DraftPicture = { id: number; blob: Blob; url: string };
let nextPicture = 0;

/**
 * The words and pictures waiting in each message box, by its chat (a new chat's by its course), since the box is
 * drawn afresh when the dock opens again or shows another tab.
 */
export const drafts = new Map<string, { text: string; pictures: DraftPicture[] }>();

export abstract class Compose {
	abstract readonly store: CourseStore;
	abstract readonly role: ChatRole;
	abstract readonly effort: Effort;
	/** Nothing can be written now (the agents are off, a question waits for its answer). */
	abstract readonly locked: boolean;
	/** The agent is at work: what is sent waits for it. */
	abstract readonly working: boolean;
	/** Pictures can go in (a new chat takes words first). */
	abstract readonly takesPictures: boolean;
	/** The empty box's prompt, when it isn't locked. */
	abstract readonly hint: string;
	/** Changes the effort for the next replies (and the next new chat). */
	abstract setEffort(e: Effort): Promise<void>;
	/** Sends the words and pictures; throws with the reason. */
	protected abstract deliver(text: string, pictures: Blob[]): Promise<void>;

	agentOff = $derived(live.agent.value?.available === false);

	#draft = $state<{ text: string; pictures: DraftPicture[] }>({ text: '', pictures: [] });
	/** Goes on with what was left in the box of `id` (see `drafts`), and leaves what goes in from here on. */
	protected keep(id: string) {
		const left = drafts.get(id);
		if (left) this.#draft = left;
		else drafts.set(id, this.#draft);
	}
	get text() {
		return this.#draft.text;
	}
	set text(text: string) {
		this.#draft.text = text;
	}
	get pictures() {
		return this.#draft.pictures;
	}
	set pictures(pictures: DraftPicture[]) {
		this.#draft.pictures = pictures;
	}
	sending = $state(false);
	sendError = $state<string | null>(null);
	/** pictures still being scaled down */
	preparing = $state(0);
	pictureError = $state<string | null>(null);

	/** Adds pasted, dropped or picked pictures to the draft, up to `MAX_PICTURES`. */
	async addPictures(files: File[]) {
		const { take, dropped } = room(this.pictures.length + this.preparing, files.length);
		this.pictureError = dropped ? `Up to ${MAX_PICTURES} pictures in one message.` : null;
		const list = files.slice(0, take);
		this.preparing += list.length;
		await Promise.all(
			list.map(async (f) => {
				try {
					const blob = await prepare(f);
					this.pictures.push({ id: nextPicture++, blob, url: URL.createObjectURL(blob) });
				} catch (err) {
					this.pictureError = message(err);
				} finally {
					this.preparing--;
				}
			})
		);
	}

	removePicture(id: number) {
		const p = this.pictures.find((x) => x.id === id);
		if (p) URL.revokeObjectURL(p.url);
		this.pictures = this.pictures.filter((x) => x.id !== id);
		this.pictureError = null;
	}

	/** files are being dragged over the chat */
	dragging = $state(false);

	/** Files dragged over the chat may drop there (while a question holds the composer, they may not). */
	dragOver(e: DragEvent) {
		if (!e.dataTransfer?.types.includes('Files')) return;
		e.preventDefault();
		e.dataTransfer.dropEffect = this.locked ? 'none' : 'copy';
		this.dragging = !this.locked;
	}

	dragLeave(e: DragEvent) {
		if (!(e.currentTarget as Node).contains(e.relatedTarget as Node | null)) this.dragging = false;
	}

	/** Dropped files: the pictures among them join the draft. A dropped file never replaces CRAM in the tab. */
	drop(e: DragEvent) {
		this.dragging = false;
		if (!e.dataTransfer?.types.includes('Files')) return;
		e.preventDefault();
		if (this.locked) return;
		const files = picturesIn(e.dataTransfer.files);
		if (!files.length) this.pictureError = 'Only pictures can go in a message.';
		else if (!this.takesPictures) this.pictureError = 'Send your first message, then add pictures.';
		else void this.addPictures(files);
	}

	/** Something to send: words or a picture, with no picture still being prepared. */
	get ready(): boolean {
		return (this.text.trim() !== '' || this.pictures.length > 0) && this.preparing === 0;
	}

	/** Sends the draft; true once it is sent. */
	async send(): Promise<boolean> {
		if (!this.ready || this.sending) return false;
		const pictures = this.pictures;
		this.sending = true;
		this.sendError = null;
		try {
			await this.deliver(
				this.text.trim(),
				pictures.map((p) => p.blob)
			);
			this.text = '';
			for (const p of pictures) URL.revokeObjectURL(p.url);
			this.pictures = [];
			this.pictureError = null;
			return true;
		} catch (err) {
			this.sendError = message(err);
			return false;
		} finally {
			this.sending = false;
		}
	}
}
