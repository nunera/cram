import { test } from 'node:test';
import assert from 'node:assert/strict';
import { perFrame } from './frame.ts';

/** Frames the tests run by hand, as `requestAnimationFrame` and `cancelAnimationFrame` hand them out. */
function screen() {
	const due = new Map<number, () => void>();
	let n = 0;
	return {
		ask: (run: () => void) => (due.set(++n, run), n),
		drop: (id: number) => void due.delete(id),
		/** the next picture is drawn */
		frame: () => {
			const now = [...due.values()];
			due.clear();
			for (const run of now) run();
		}
	};
}

test('however many moves arrive before a picture, the drag follows the newest once', () => {
	const s = screen();
	const at: number[] = [];
	const follow = perFrame((x: number) => at.push(x), s.ask, s.drop);
	for (const x of [10, 11, 12, 13]) follow(x);
	assert.deepEqual(at, []);
	s.frame();
	assert.deepEqual(at, [13]);
	s.frame();
	assert.deepEqual(at, [13]);
	follow(20);
	s.frame();
	assert.deepEqual(at, [13, 20]);
});

test('letting go lands at the last move at once; with none waiting, nothing moves', () => {
	const s = screen();
	const at: number[] = [];
	const follow = perFrame((x: number) => at.push(x), s.ask, s.drop);
	follow.flush();
	assert.deepEqual(at, []);
	follow(10);
	follow(14);
	follow.flush();
	assert.deepEqual(at, [14]);
	follow.flush();
	s.frame();
	assert.deepEqual(at, [14]);
});

test('a drag called off leaves nothing to follow', () => {
	const s = screen();
	const at: number[] = [];
	const follow = perFrame((x: number) => at.push(x), s.ask, s.drop);
	follow(10);
	follow.stop();
	s.frame();
	assert.deepEqual(at, []);
});
