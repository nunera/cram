/**
 * Picking a course up on Home and putting it down, the way an iPhone moves its apps: press and drag with a mouse or
 * pen, press and hold with a finger (a quick swipe still scrolls). The course follows the pointer as a lifted copy;
 * what it is over is `over` (folders.ts says what letting go there does); Esc, or the browser taking over, puts it
 * back. Inside an open folder, leaving the folder's pane lets the folder go (`onleave`: Home closes it) so the course
 * can be dropped on Home. Pointer events, because HTML drag and drop does not do touch and has no lifted copy.
 */
import { perFrame } from '../../dx/frame.ts';
import { dropFor, type Drop, type Target } from './folders.ts';

/** The course in the pointer's hand: where it is and how big it was where it was picked up. */
export type Held = { courseId: string; folderId: string | null; x: number; y: number; grabX: number; grabY: number; w: number; h: number };

/** A finger must rest this long before a course lifts. */
const HOLD_MS = 360;
/** A mouse lifts after moving this far. */
const MOVE_PX = 6;
/** A finger that moves this far before the hold is up is scrolling. */
const SLOP_PX = 10;
/** Near the top or bottom edge the page scrolls under a held course. */
const EDGE_PX = 72;

type Press = { pointerId: number; courseId: string; folderId: string | null; sx: number; sy: number; grabX: number; grabY: number; w: number; h: number; touch: boolean; timer: number };

export class Drag {
	held = $state<Held | null>(null);
	over = $state<Target | null>(null);
	/** The open folder's pane, while one is open. */
	panel: HTMLElement | null = null;

	readonly #ondrop: (drop: Drop, courseId: string) => void;
	readonly #onleave: () => void;
	#press: Press | null = null;
	/** The folder the held course came from was let go of (it left the pane). */
	#left = false;
	#scroll = 0;
	#stop: (() => void) | undefined;

	constructor(ondrop: (drop: Drop, courseId: string) => void, onleave: () => void) {
		this.#ondrop = ondrop;
		this.#onleave = onleave;
	}

	/** `pointerdown` on a course (`folderId`: the folder it is in, if open). Buttons and fields on it are left alone. */
	press(e: PointerEvent, courseId: string, folderId: string | null): void {
		if (e.button !== 0 || this.#press || !e.isPrimary) return;
		if ((e.target as Element).closest('button, input, textarea, select, [data-nodrag]')) return;
		const box = (e.currentTarget as HTMLElement).getBoundingClientRect();
		const p: Press = {
			pointerId: e.pointerId,
			courseId,
			folderId,
			sx: e.clientX,
			sy: e.clientY,
			grabX: e.clientX - box.left,
			grabY: e.clientY - box.top,
			w: box.width,
			h: box.height,
			touch: e.pointerType !== 'mouse',
			timer: 0
		};
		this.#press = p;
		if (p.touch) p.timer = window.setTimeout(() => this.#lift(e.clientX, e.clientY), HOLD_MS);

		const move = (m: PointerEvent) => this.#move(m);
		const up = (u: PointerEvent) => u.pointerId === p.pointerId && this.#release(true);
		const cancel = (c: PointerEvent) => c.pointerId === p.pointerId && this.#release(false);
		const esc = (k: KeyboardEvent) => k.key === 'Escape' && this.held && (k.stopPropagation(), this.#release(false));
		// once lifted, a finger moving must not scroll the page; the listener has to exist before the touch moves
		const hold = (t: TouchEvent) => this.held && t.cancelable && t.preventDefault();
		const menu = (c: Event) => p.touch && c.preventDefault();
		addEventListener('pointermove', move);
		addEventListener('pointerup', up);
		addEventListener('pointercancel', cancel);
		addEventListener('keydown', esc, true);
		addEventListener('touchmove', hold, { passive: false });
		addEventListener('contextmenu', menu);
		this.#stop = () => {
			removeEventListener('pointermove', move);
			removeEventListener('pointerup', up);
			removeEventListener('pointercancel', cancel);
			removeEventListener('keydown', esc, true);
			removeEventListener('touchmove', hold);
			removeEventListener('contextmenu', menu);
		};
	}

	#lift(x: number, y: number): void {
		const p = this.#press;
		if (!p) return;
		this.held = { courseId: p.courseId, folderId: p.folderId, x, y, grabX: p.grabX, grabY: p.grabY, w: p.w, h: p.h };
		document.documentElement.dataset.dragging = '';
		getSelection()?.removeAllRanges();
		if (p.touch) navigator.vibrate?.(8);
		this.#aim(x, y);
		this.#autoscroll();
	}

	#move(e: PointerEvent): void {
		const p = this.#press;
		if (!p || e.pointerId !== p.pointerId) return;
		if (!this.held) {
			const far = Math.hypot(e.clientX - p.sx, e.clientY - p.sy);
			if (p.touch && far > SLOP_PX) this.#release(false);
			else if (!p.touch && far > MOVE_PX) this.#lift(e.clientX, e.clientY);
			return;
		}
		this.#follow(e.clientX, e.clientY);
	}

	readonly #follow = perFrame((x: number, y: number) => {
		if (!this.held) return;
		this.held = { ...this.held, x, y };
		this.#aim(x, y);
	});

	/** What is under the pointer: the open folder's pane, a course or folder on Home, or bare Home. */
	#aim(x: number, y: number): void {
		const held = this.held;
		if (!held) return;
		if (held.folderId && !this.#left && this.panel) {
			const r = this.panel.getBoundingClientRect();
			if (x >= r.left && x <= r.right && y >= r.top && y <= r.bottom) {
				this.over = { kind: 'panel' };
				return;
			}
			this.#left = true;
			this.#onleave();
		}
		this.over = { kind: 'grid' };
		for (const el of document.elementsFromPoint(x, y)) {
			const [kind, id] = el.closest<HTMLElement>('[data-drop]')?.dataset.drop?.split(':') ?? [];
			if ((kind === 'course' || kind === 'folder') && id) {
				this.over = { kind, id };
				return;
			}
		}
	}

	#autoscroll(): void {
		cancelAnimationFrame(this.#scroll);
		const step = () => {
			const h = this.held;
			if (!h) return;
			if (h.y < EDGE_PX) scrollBy(0, -Math.ceil((EDGE_PX - h.y) / 5));
			else if (h.y > innerHeight - EDGE_PX) scrollBy(0, Math.ceil((h.y - (innerHeight - EDGE_PX)) / 5));
			this.#scroll = requestAnimationFrame(step);
		};
		this.#scroll = requestAnimationFrame(step);
	}

	/** Pointer up (`drop`: put it down where it is) or anything that ends a press (put it back). */
	#release(drop: boolean): void {
		if (drop) this.#follow.flush();
		else this.#follow.stop();
		const p = this.#press;
		const held = this.held;
		const over = this.over;
		clearTimeout(p?.timer);
		cancelAnimationFrame(this.#scroll);
		this.#stop?.();
		this.#stop = undefined;
		this.#press = null;
		this.held = null;
		this.over = null;
		this.#left = false;
		delete document.documentElement.dataset.dragging;
		if (!p || !held) return;
		// the click that ends a drag must not open the course it was dropped from
		const swallow = (c: Event) => (c.preventDefault(), c.stopPropagation());
		addEventListener('click', swallow, { capture: true, once: true });
		setTimeout(() => removeEventListener('click', swallow, true), 60);
		const act = drop ? dropFor({ id: held.courseId, folderId: held.folderId }, over) : null;
		if (act) this.#ondrop(act, held.courseId);
	}
}
