/**
 * The agent dock's state, per course: its tabs (chats, or a view such as Find what you know), the one showing, and
 * how big it is. Sizes: `closed`; `side`, a column of `width` px beside the screen; `half`, the screen and the dock
 * side by side; `full`, the dock over the whole screen. Everything is remembered per course on this computer.
 *
 * Every screen opens things here with `ui.dock.open({ chatId })` or `ui.dock.open({ view: 'priming', size: 'full' })`,
 * and a new chat with `ui.dock.open({ draft })`: a draft in its own tab (`NEW_TAB`, one per course) until its first
 * message creates it (`started`). The course shell renders it (Dock.svelte). On phones any open size is a full-screen
 * layer. While the Cat tutor easter egg is on, a tutor chat the learner opens shows on the cat's stage over the course
 * (`stage`, CatStage.svelte); closing the stage leaves it in the dock.
 */
import { goto } from '$app/navigation';
import { page } from '$app/state';
import { DOCK_MIN } from './components/dock/resize.ts';
import type { DockViewId } from './components/dock/views.ts';
import { ROLES, type NewChatDraft } from './components/dock/new-chat.ts';
import { theme } from './dx/theme.svelte.ts';

export type DockSize = 'closed' | 'side' | 'half' | 'full';
export type OpenSize = Exclude<DockSize, 'closed'>;
/** A tab: a chat id, `view:<id>` for a registered view, or `NEW_TAB` for the new chat not created yet. */
export type DockTab = string;
export type CourseDock = { tabs: DockTab[]; active: DockTab | null; size: DockSize; width: number; last: OpenSize; draft: NewChatDraft | null };

export const DOCK_DEFAULT = 440;
const KEY = 'cram.dock';
const SIZES: readonly DockSize[] = ['closed', 'side', 'half', 'full'];

export const viewTab = (v: DockViewId): DockTab => `view:${v}`;
/** The view a tab shows, or null for a chat. */
export const tabView = (t: DockTab): DockViewId | null => (t.startsWith('view:') ? (t.slice(5) as DockViewId) : null);
/** The new chat's tab, until its first message. */
export const NEW_TAB: DockTab = 'new';

function savedDraft(v: unknown): NewChatDraft | null {
	if (!v || typeof v !== 'object') return null;
	const d = v as Partial<NewChatDraft>;
	if (!ROLES.includes(d.role!) || !Array.isArray(d.unitIds)) return null;
	const unitIds = d.unitIds.filter((u): u is string => typeof u === 'string');
	return { role: d.role!, unitIds, ...(typeof d.excerpt === 'string' && { excerpt: d.excerpt }) };
}

function saved(): Record<string, CourseDock> {
	try {
		const v: unknown = JSON.parse(localStorage.getItem(KEY) ?? 'null');
		if (!v || typeof v !== 'object') return {};
		const out: Record<string, CourseDock> = {};
		for (const [course, d] of Object.entries(v as Record<string, Partial<CourseDock>>)) {
			if (!d || !Array.isArray(d.tabs)) continue;
			const draft = savedDraft(d.draft);
			const tabs = d.tabs.filter((t): t is string => typeof t === 'string' && (t !== NEW_TAB || draft !== null));
			const size = SIZES.includes(d.size as DockSize) ? (d.size as DockSize) : 'side';
			const last = d.last && d.last !== ('closed' as DockSize) && SIZES.includes(d.last) ? d.last : 'side';
			out[course] = {
				tabs,
				active: typeof d.active === 'string' && tabs.includes(d.active) ? d.active : (tabs.at(-1) ?? null),
				size,
				width: typeof d.width === 'number' && Number.isFinite(d.width) ? Math.max(DOCK_MIN, d.width) : DOCK_DEFAULT,
				last,
				draft
			};
		}
		return out;
	} catch {
		return {};
	}
}

export class Dock {
	courses = $state<Record<string, CourseDock>>(saved());
	/** The tab whose message box takes the cursor as soon as it shows (then cleared). */
	focusTab = $state<DockTab | null>(null);
	/** Phones: the dock is a full-screen layer, up or not; the sizes are the laptop's and stay as they were. */
	phone = $state(false);
	layer = $state(false);
	/** The chat on the Cat tutor's stage, while the egg is on; the stage shows it only for a tutor chat. */
	stage = $state<{ courseId: string; chatId: string } | null>(null);

	constructor() {
		if (typeof matchMedia === 'undefined') return;
		const mq = matchMedia('(max-width: 760px)');
		this.phone = mq.matches;
		mq.addEventListener('change', () => (this.phone = mq.matches));
	}

	/** The course's dock as it is, for reading (a course seen for the first time: at the side, no tabs yet). */
	at(courseId: string): CourseDock {
		return this.courses[courseId] ?? { tabs: [], active: null, size: 'side', width: DOCK_DEFAULT, last: 'side', draft: null };
	}

	/** The course's dock, for changing: created on first use. */
	of(courseId: string): CourseDock {
		return (this.courses[courseId] ??= this.at(courseId));
	}

	/** The chat showing in the course's dock, if a chat is showing. */
	activeChat(courseId: string): string | null {
		const a = this.courses[courseId]?.active ?? null;
		return a && a !== NEW_TAB && !tabView(a) ? a : null;
	}

	isOpen(courseId: string): boolean {
		return this.phone ? this.layer : (this.courses[courseId]?.size ?? 'side') !== 'closed';
	}

	/**
	 * Opens the dock (at `size`, else the size it last had) on a chat, a view or a new chat (`draft`, which takes the
	 * course's new-chat tab, replacing a draft already there), adding its tab when it is new. With none it just opens.
	 * `focus` puts the cursor in the chat's message box. The course is the one on screen unless given; from a screen
	 * without the dock (a quiz, a review, Home) it goes to the course's map first.
	 */
	open(o: { courseId?: string; chatId?: string; view?: DockViewId; draft?: NewChatDraft; size?: OpenSize; focus?: boolean } = {}) {
		const courseId = o.courseId ?? page.params.id;
		if (!courseId) return;
		const d = this.of(courseId);
		if (o.draft) d.draft = o.draft;
		const tab = o.chatId ?? (o.view ? viewTab(o.view) : o.draft ? NEW_TAB : null);
		if (tab) {
			if (!d.tabs.includes(tab)) d.tabs.push(tab);
			d.active = tab;
		}
		if (o.chatId) this.#onStage(courseId, o.chatId);
		if (this.phone) this.layer = true;
		else this.resize(courseId, o.size ?? (d.size === 'closed' ? d.last : d.size));
		if (o.focus && d.active) this.focusTab = d.active;
		this.save();
		// every screen in the course's shell has the dock; from anywhere else, its map
		if (page.params.id !== courseId || !page.route.id?.includes('/(shell)')) void goto(`/c/${courseId}`);
	}

	/** The new chat's role or units changed. */
	setDraft(courseId: string, draft: NewChatDraft) {
		this.of(courseId).draft = draft;
		this.save();
	}

	/** The new chat's first message created it: the chat takes the draft's tab, the cursor in its box. */
	started(courseId: string, chatId: string) {
		const d = this.of(courseId);
		const i = d.tabs.indexOf(NEW_TAB);
		if (i < 0) d.tabs.push(chatId);
		else d.tabs[i] = chatId;
		d.draft = null;
		d.active = chatId;
		this.focusTab = chatId;
		this.#onStage(courseId, chatId);
		this.save();
	}

	/** Shows a tab that is already open. */
	show(courseId: string, tab: DockTab) {
		const d = this.of(courseId);
		if (!d.tabs.includes(tab)) d.tabs.push(tab);
		d.active = tab;
		this.save();
	}

	/** The learner picked a tab (or a chat in All chats): shows it, and a tutor chat on the cat's stage while that is on. */
	pick(courseId: string, tab: DockTab) {
		this.show(courseId, tab);
		if (tab !== NEW_TAB && !tabView(tab)) this.#onStage(courseId, tab);
	}

	#onStage(courseId: string, chatId: string) {
		if (theme.cat) this.stage = { courseId, chatId };
	}

	/** Closes a tab; the one beside it shows. */
	closeTab(courseId: string, tab: DockTab) {
		const d = this.of(courseId);
		const i = d.tabs.indexOf(tab);
		if (i < 0) return;
		d.tabs.splice(i, 1);
		if (d.active === tab) d.active = d.tabs[Math.min(i, d.tabs.length - 1)] ?? null;
		if (tab === NEW_TAB) d.draft = null;
		this.save();
	}

	resize(courseId: string, size: DockSize) {
		const d = this.of(courseId);
		d.size = size;
		if (size !== 'closed') d.last = size;
		this.save();
	}

	/** The side column's width, after a drag. */
	setWidth(courseId: string, width: number) {
		const d = this.of(courseId);
		d.width = Math.max(DOCK_MIN, Math.round(width));
		d.size = 'side';
		d.last = 'side';
	}

	close(courseId: string) {
		if (this.phone) this.layer = false;
		else this.resize(courseId, 'closed');
	}

	/** Open it as it last was, or close it. */
	toggle(courseId: string) {
		if (this.isOpen(courseId)) this.close(courseId);
		else this.open({ courseId });
	}

	save() {
		try {
			localStorage.setItem(KEY, JSON.stringify(this.courses));
		} catch {
			// not persisted; fine for this tab
		}
	}
}
