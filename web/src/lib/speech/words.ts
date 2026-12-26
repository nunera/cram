/**
 * Which word on screen a voice is at. The words on screen are laid out as one text to speak (`layout`), each word's
 * spoken form (maths as several words, a picture as none) starting at a known character; a browser voice reports the
 * character it reached (`wordAt`; Piper's from how far through its clip it is).
 */

/**
 * One word on screen: what the voice says for it, whether a block (a paragraph, a list item) ends with it, and whether
 * it touches the word before it (the comma after a formula).
 */
export type Spoken = { spoken: string; end?: boolean; glued?: boolean };
export type Layout = { text: string; starts: number[] };

/** The words as one text, single spaces between those that don't touch; a block ending without a stop gets one, so the voice pauses. */
export function layout(words: readonly Spoken[]): Layout {
	let text = '';
	const starts: number[] = [];
	for (const w of words) {
		const said = w.spoken.trim();
		const gap = text && !w.glued ? ' ' : '';
		starts.push(text.length + gap.length);
		if (!said) continue;
		text += gap + said;
		if (w.end && !/[.!?:;,]$/.test(said)) text += '.';
	}
	return { text, starts };
}

/** How many words the voice says for word `i` on screen: one for most, a formula's every one. */
export function saidFor({ text, starts }: Layout, i: number): number {
	return text.slice(starts[i], starts[i + 1]).trim().split(' ').length;
}

/** The word holding character `at` of the text (the space after a word is still that word's); -1 before the first. */
export function wordAt(starts: readonly number[], at: number): number {
	let lo = 0;
	let hi = starts.length - 1;
	let found = -1;
	while (lo <= hi) {
		const mid = (lo + hi) >> 1;
		if (starts[mid] <= at) {
			found = mid;
			lo = mid + 1;
		} else hi = mid - 1;
	}
	return found;
}
