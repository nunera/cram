/**
 * Crossing out choices while answering, as on paper: a line through what it can't be. A choice crossed out is never a
 * pick: crossing a pick out takes it back, and picking a crossed-out choice takes its line off. It is only on screen;
 * nothing about it is sent or graded.
 */

/** The marks on a question's choices, by index: the picks (at most one unless several fit) and those crossed out. */
export type ChoiceMarks = { picks: number[]; out: number[] };

const without = (list: number[], i: number) => list.filter((x) => x !== i);

/** Crosses choice `i` out, or takes its line off. */
export function crossOut({ picks, out }: ChoiceMarks, i: number): ChoiceMarks {
	return { picks: without(picks, i), out: out.includes(i) ? without(out, i) : [...out, i] };
}

/** Picks choice `i`, the only pick. */
export function pickOne({ out }: ChoiceMarks, i: number): ChoiceMarks {
	return { picks: [i], out: without(out, i) };
}

/** Where several fit: picks choice `i` too, or takes it back. */
export function toggleOne({ picks, out }: ChoiceMarks, i: number): ChoiceMarks {
	return { picks: picks.includes(i) ? without(picks, i) : [...picks, i], out: without(out, i) };
}

/**
 * The choice, of `count`, that Shift and its number cross out; null for any other key. Read off the key itself, since
 * Shift types something else on it (! " §); on a keyboard that types its digits with Shift, those pick instead.
 */
export function crossKey(e: Pick<KeyboardEvent, 'code' | 'key' | 'shiftKey'>, count: number): number | null {
	if (!e.shiftKey || /^\d$/.test(e.key)) return null;
	const n = Number(/^Digit([1-9])$/.exec(e.code)?.[1] ?? 0);
	return n >= 1 && n <= count ? n - 1 : null;
}
