// node --test: where a drag of the dock's edge puts it, and how it keeps up with the pointer (resize.ts)
import { afterEach, mock, test } from 'node:test';
import assert from 'node:assert/strict';
import { aim, keepUp, REST, type Aim } from './resize.ts';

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

/** A dock under the pointer, in a page whose pictures take `cost` ms once it is laid out: what it was laid out at and what it was slid to. */
function dock(cost: number) {
	const seen: string[] = [];
	const due = new Map<number, () => void>();
	let asked = 0;
	let now = 0;
	let laid = false;
	mock.timers.enable({ apis: ['setTimeout'] });
	mock.method(performance, 'now', () => now);
	Object.assign(globalThis, { requestAnimationFrame: (run: () => void) => (due.set(++asked, run), asked), cancelAnimationFrame: (id: number) => due.delete(id) });
	const keep = keepUp(
		(to) => void (seen.push(`laid ${to.width}`), (laid = true)),
		(to) => void seen.push(to ? `slid ${to.width}` : 'in place')
	);
	/** a picture: what was asked for it, then as long as it takes */
	const picture = () => {
		const runs = [...due.values()];
		due.clear();
		for (const run of runs) run();
		now += laid ? cost : 16;
		laid = false;
	};
	return {
		seen,
		keep,
		picture,
		/** laying it out takes this long from now on */
		takes: (ms: number) => void (cost = ms),
		/** the pointer moves, and a picture shows it */
		to: (width: number) => (requestAnimationFrame(() => keep.to(at(width))), picture()),
		/** the hand rests this long */
		rest: (ms = REST) => (mock.timers.tick(ms), picture())
	};
}
const at = (width: number): Aim => ({ size: 'side', width, closing: false });
afterEach(() => mock.reset());

test('a first drag slides the dock, so that it never starts with a hitch, and lays it out where the hand rests', () => {
	const s = dock(16);
	for (const w of [410, 420, 430]) s.to(w);
	s.rest(REST - 1);
	assert.deepEqual(s.seen, ['slid 410', 'slid 420', 'slid 430']);
	s.rest(1);
	assert.deepEqual(s.seen.slice(3), ['in place', 'laid 430']);
	s.rest();
	assert.equal(s.seen.length, 5);
});

test('while pictures come in time, the screen and the chat then keep up at every step', () => {
	const s = dock(16);
	s.to(400);
	s.rest();
	s.seen.length = 0;
	for (const w of [410, 420, 430]) s.to(w);
	assert.deepEqual(s.seen.filter((x) => x !== 'in place'), ['laid 410', 'laid 420', 'laid 430']);
});

test('once one is late, painting and all, the dock slides again', () => {
	const s = dock(16);
	s.to(400);
	s.rest();
	s.takes(60);
	s.seen.length = 0;
	for (const w of [410, 420, 430]) s.to(w);
	assert.deepEqual(s.seen.filter((x) => x !== 'in place'), ['laid 410', 'slid 420', 'slid 430']);
	s.rest();
	assert.deepEqual(s.seen.slice(-2), ['in place', 'laid 430']);
	s.to(440);
	assert.equal(s.seen.at(-1), 'slid 440');
});

test('letting go lays it out at once, where the pointer let go, and only once', () => {
	const s = dock(60);
	s.to(410);
	s.to(420);
	s.seen.length = 0;
	s.keep.settle();
	assert.deepEqual(s.seen, ['in place', 'laid 420']);
	s.rest();
	s.keep.settle();
	assert.equal(s.seen.length, 2);
});

test('called off, it goes back to where it was laid out', () => {
	const s = dock(60);
	s.to(410);
	mock.timers.tick(REST);
	s.seen.length = 0;
	s.keep.stop();
	assert.deepEqual(s.seen, ['in place']);
	s.picture();
	s.keep.settle();
	assert.deepEqual(s.seen, ['in place']);
});
