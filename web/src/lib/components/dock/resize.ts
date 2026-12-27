/**
 * The dock's edge under the pointer. It is always where the pointer is. Laying the screen and the chat out at a new width
 * is another matter: a long chat full of maths, or a busy computer, takes longer over it than a picture lasts. So the dock
 * slides to the pointer as it is, and the two are laid out again where the hand rests or lets go. Where that turns out to
 * be quick, they keep up at every step from then on.
 */
import type { OpenSize } from '../../dock.svelte.ts';
import { perFrame } from '../../dx/frame.ts';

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

/** Pictures come 16 ms apart; one that took this long, in ms, was late. */
const LATE = 25;
/** The hand rests once the pointer has stood still this long, in ms. */
export const REST = 120;

/**
 * `lay` lays the page out for an aim; `slide` only shows the dock there (null: where it is laid out). What laying out costs
 * is seen by when the next picture comes: that counts the painting too. A first drag slides, as trying it out would be a
 * hitch at its very start.
 */
export function keepUp(lay: (to: Aim) => void, slide: (to: Aim | null) => void) {
	let quick = false;
	let waiting: Aim | null = null;
	let rest: ReturnType<typeof setTimeout> | undefined;
	const settle = () => {
		const to = waiting;
		if (!to) return;
		stop();
		lay(to);
	};
	/** within a picture */
	const timed = () => {
		const began = performance.now();
		settle();
		requestAnimationFrame(() => (quick = performance.now() - began < LATE));
	};
	const rested = perFrame(timed);
	const stop = () => {
		clearTimeout(rest);
		rested.stop();
		waiting = null;
		slide(null);
	};
	return {
		/** once a picture */
		to(at: Aim) {
			waiting = at;
			if (quick) return timed();
			slide(at);
			clearTimeout(rest);
			rested.stop();
			rest = setTimeout(rested, REST);
		},
		settle,
		stop
	};
}
