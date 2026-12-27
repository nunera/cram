/**
 * The dock's edge under the pointer. It is always where the pointer is. Laying the screen and the chat out at a new width
 * is another matter: a long chat full of maths, or a busy computer, takes longer over it than a picture lasts. So they
 * keep up at every step while that is quick; once it is not, the dock slides to the pointer as it is, and the two are laid
 * out again where the hand rests or lets go.
 */
import type { OpenSize } from '../../dock.svelte.ts';

/** Where the dock goes: its size, how wide that shows, and whether letting go here closes it. */
export type Aim = { size: OpenSize; width: number; closing: boolean };
/** What the screen and the dock share, and the gap between them. */
export type Room = { left: number; right: number; gap: number };

/** The narrowest dock, and the narrowest screen beside one, in px. */
export const DOCK_MIN = 320;
const SCREEN_MIN = 320;

/** The pointer at `x`: any width at the side; near the middle half and half, near the left full, near the right closing. */
export function aim(x: number, { left, right, gap }: Room): Aim {
	const span = right - left;
	const width = right - x;
	if (width < 180) return { size: 'side', width: DOCK_MIN, closing: true };
	if (width > span - 140) return { size: 'full', width: span, closing: false };
	if (Math.abs(width - span / 2) < 28) return { size: 'half', width: (span - gap) / 2, closing: false };
	return { size: 'side', width: Math.max(DOCK_MIN, Math.min(span - SCREEN_MIN, width)), closing: false };
}

/** Laying out may take this much of a picture's 16 ms: painting it takes about as long again. */
export const QUICK = 6;
/** The hand rests once the pointer has stood still this long, in ms. */
export const REST = 120;

/** `lay` lays the page out for an aim and says how many ms that took; `slide` only shows the dock there (null: where it is laid out). */
export function keepUp(lay: (to: Aim) => number, slide: (to: Aim | null) => void, wait: (run: () => void, ms: number) => number = (run, ms) => window.setTimeout(run, ms), drop: (id: number) => void = clearTimeout) {
	let quick = true;
	let waiting: Aim | null = null;
	let timer = 0;
	const stop = () => {
		drop(timer);
		waiting = null;
		slide(null);
	};
	const settle = () => {
		const to = waiting;
		if (!to) return;
		stop();
		quick = lay(to) < QUICK;
	};
	return {
		to(at: Aim) {
			waiting = at;
			if (quick) return settle();
			slide(at);
			drop(timer);
			timer = wait(settle, REST);
		},
		settle,
		stop
	};
}
