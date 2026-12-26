// node --test: a new chat as a draft in the dock until its first message (new-chat.ts)
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { attach, detach, draftFor, rolePick, withRole } from './new-chat.ts';

test('one unit selected on the map: a Tutor on it; none or several: a Guide on all of them', () => {
	assert.deepEqual(draftFor(['u1']), { role: 'tutor', unitIds: ['u1'] });
	assert.deepEqual(draftFor([]), { role: 'guide', unitIds: [] });
	assert.deepEqual(draftFor(['u1', 'u2']), { role: 'guide', unitIds: ['u1', 'u2'] });
});

test('a caller may ask for a role; a Tutor still takes one unit at most', () => {
	assert.deepEqual(draftFor(['u1'], 'guide'), { role: 'guide', unitIds: ['u1'] });
	assert.deepEqual(draftFor(['u1', 'u2'], 'tutor'), { role: 'tutor', unitIds: ['u1'] });
	assert.deepEqual(draftFor(['u1', 'u2'], 'builder'), { role: 'builder', unitIds: ['u1', 'u2'] });
});

test('the selection is copied, not shared', () => {
	const sel = ['u1', 'u2'];
	const d = draftFor(sel);
	sel.push('u3');
	assert.deepEqual(d.unitIds, ['u1', 'u2']);
});

test('switching to Tutor keeps the first unit; switching away keeps them all', () => {
	assert.deepEqual(withRole({ role: 'guide', unitIds: ['u1', 'u2'] }, 'tutor'), { role: 'tutor', unitIds: ['u1'] });
	assert.deepEqual(withRole({ role: 'tutor', unitIds: ['u1'] }, 'builder'), { role: 'builder', unitIds: ['u1'] });
});

test('attaching: a Tutor’s unit is replaced, others gather units once each', () => {
	assert.deepEqual(attach({ role: 'tutor', unitIds: ['u1'] }, 'u2'), { role: 'tutor', unitIds: ['u2'] });
	assert.deepEqual(attach({ role: 'guide', unitIds: ['u1'] }, 'u2'), { role: 'guide', unitIds: ['u1', 'u2'] });
	assert.deepEqual(attach({ role: 'guide', unitIds: ['u1'] }, 'u1'), { role: 'guide', unitIds: ['u1'] });
	assert.deepEqual(detach({ role: 'guide', unitIds: ['u1', 'u2'] }, 'u1'), { role: 'guide', unitIds: ['u2'] });
});

test('a draft on a passage (Ask tutor in the notes) keeps it whatever role and units are picked', () => {
	const on = { role: 'tutor' as const, unitIds: ['u1'], excerpt: 'The sum is called a Riemann sum.' };
	const d = detach(attach(withRole(on, 'guide'), 'u2'), 'u1');
	assert.deepEqual(d, { role: 'guide', unitIds: ['u2'], excerpt: on.excerpt });
});

test('the role button: the same role does nothing; an empty chat switches in place; one with messages opens a new chat', () => {
	assert.equal(rolePick('guide', 'guide', true), 'same');
	assert.equal(rolePick('guide', 'tutor', true), 'switch');
	assert.equal(rolePick('guide', 'tutor', false), 'new');
	assert.equal(rolePick('guide', 'guide', false), 'same');
});
