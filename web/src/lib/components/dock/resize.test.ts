// node --test: where a drag of the dock's edge puts it, and how it keeps up with the pointer (resize.ts)
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { aim, keepUp, QUICK, REST, type Aim } from './resize.ts';

// the screen and the dock share 1000 px, from 200 to 1200, with 8 px between them
const room = { left: 200, right: 1200, gap: 8 };

test('the edge goes where the pointer is, from the narrowest dock to the narrowest screen', () => {
	assert.deepEqual(aim(800, room), { size: 'side', width: 400, closing: false });
	assert.deepEqual(aim(950, room), { size: 'side', width: 320, closing: false });
	assert.deepEqual(aim(420, room), { size: 'side', width: 680, closing: false });
});

test('near the middle it snaps to half and half, near the left to full, and near the right it closes', () => {
	assert.deepEqual(aim(710, room), { size: 'half', width: 496, closing: false });
	assert.deepEqual(aim(690, room), { size: 'half', width: 496, closing: false });
	assert.deepEqual(aim(330, room), { size: 'full', width: 1000, closing: false });
	assert.deepEqual(aim(1100, room), { size: 'side', width: 320, closing: true });
});

/** A dock under the pointer: what it was laid out at, what it was slid to, and timers run by hand. */
function dock(cost: number) {
	const seen: string[] = [];
	let due: (() => void) | null = null;
	let after = 0;
	return {
		seen,
		/** laying it out takes this long from now on */
		takes: (ms: number) => void (cost = ms),
		keep: keepUp(
			(to: Aim) => (seen.push(`laid ${to.width}`), cost),
			(to: Aim | null) => void seen.push(to ? `slid ${to.width}` : 'in place'),
			(run, ms) => ((due = run), (after = ms), 1),
			() => void (due = null)
		),
		/** the hand rests */
		rest: () => {
			assert.equal(after, REST);
			due?.();
			due = null;
		},
		waits: () => due !== null
	};
}
const at = (width: number): Aim => ({ size: 'side', width, closing: false });

test('while laying out is quick, the screen and the chat keep up at every step', () => {
	const s = dock(QUICK / 2);
	for (const w of [400, 410, 420]) s.keep.to(at(w));
	assert.deepEqual(s.seen.filter((x) => x !== 'in place'), ['laid 400', 'laid 410', 'laid 420']);
	assert.equal(s.waits(), false);
});

test('once it is slow, the dock slides to the pointer, and is laid out where the hand rests', () => {
	const s = dock(QUICK * 5);
	s.keep.to(at(400));
	s.seen.length = 0;
	for (const w of [410, 420, 430]) s.keep.to(at(w));
	assert.deepEqual(s.seen, ['slid 410', 'slid 420', 'slid 430']);
	s.rest();
	assert.deepEqual(s.seen.slice(3), ['in place', 'laid 430']);
	assert.equal(s.waits(), false);
});

test('letting go lays it out at once, where the pointer let go', () => {
	const s = dock(QUICK * 5);
	s.keep.to(at(400));
	s.keep.to(at(410));
	s.keep.to(at(420));
	s.seen.length = 0;
	s.keep.settle();
	assert.deepEqual(s.seen, ['in place', 'laid 420']);
	assert.equal(s.waits(), false);
	s.keep.settle();
	assert.equal(s.seen.length, 2);
});

test('called off, it goes back to where it was laid out', () => {
	const s = dock(QUICK * 5);
	s.keep.to(at(400));
	s.keep.to(at(410));
	s.seen.length = 0;
	s.keep.stop();
	assert.deepEqual(s.seen, ['in place']);
	assert.equal(s.waits(), false);
	s.keep.settle();
	assert.deepEqual(s.seen, ['in place']);
});

test('quick again (a short chat, another page), it keeps up again', () => {
	const s = dock(QUICK * 5);
	s.keep.to(at(400));
	s.keep.to(at(410));
	s.takes(1);
	s.rest();
	s.seen.length = 0;
	s.keep.to(at(420));
	assert.deepEqual(s.seen.filter((x) => x !== 'in place'), ['laid 420']);
});
