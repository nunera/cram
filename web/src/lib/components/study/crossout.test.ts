// node --test: crossing out choices while answering (crossout.ts)
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { crossKey, crossOut, pickOne, toggleOne } from './crossout.ts';

test('crossing a choice out draws its line, and again takes it off', () => {
	const once = crossOut({ picks: [], out: [] }, 1);
	assert.deepEqual(once, { picks: [], out: [1] });
	assert.deepEqual(crossOut(once, 2), { picks: [], out: [1, 2] });
	assert.deepEqual(crossOut(once, 1), { picks: [], out: [] });
});

test('a pick crossed out is no longer the pick, and picking a crossed-out choice takes its line off', () => {
	assert.deepEqual(crossOut({ picks: [2], out: [] }, 2), { picks: [], out: [2] });
	assert.deepEqual(pickOne({ picks: [], out: [0, 2] }, 2), { picks: [2], out: [0] });
	// changing the pick doesn't bring the line back
	assert.deepEqual(pickOne({ picks: [2], out: [0] }, 1), { picks: [1], out: [0] });
});

test('where several fit, picking adds or takes back one and leaves the other lines', () => {
	const a = toggleOne({ picks: [0], out: [1, 3] }, 3);
	assert.deepEqual(a, { picks: [0, 3], out: [1] });
	assert.deepEqual(toggleOne(a, 0), { picks: [3], out: [1] });
	assert.deepEqual(crossOut(a, 0), { picks: [3], out: [1, 0] });
});

test('Shift with a choice’s number crosses it out, whatever the layout types with Shift', () => {
	const press = (code: string, key: string, shiftKey = true) => crossKey({ code, key, shiftKey }, 4);
	assert.equal(press('Digit1', '!'), 0);
	assert.equal(press('Digit4', '$'), 3);
	assert.equal(press('Digit2', '"'), 1, 'a British keyboard');
	assert.equal(press('Digit5', '%'), null, 'only four choices');
	assert.equal(press('Digit0', ')'), null);
	assert.equal(press('Digit1', '1', false), null, 'no Shift picks it');
	assert.equal(press('Digit1', '1'), null, 'a French keyboard types digits with Shift: that picks');
	assert.equal(press('KeyN', 'N'), null);
});
