// node --test: what deleting a quiz asks first (quizdelete.ts)
import { test } from 'node:test';
import assert from 'node:assert/strict';
import type { Quiz, QuizStatus } from '../../api/bindings.ts';
import { deleteWords } from './quizdelete.ts';

const quiz = (status: QuizStatus, answers = 0) => ({ status, answers: Array.from({ length: answers }, () => ({})) }) as unknown as Quiz;

test('a quiz never answered just asks', () => {
	for (const s of ['ready', 'inProgress', 'failed'] as const) assert.deepEqual(deleteWords(quiz(s)), { ask: 'Delete this quiz?', note: '' });
});

test('one being written says the writer stops', () => {
	assert.deepEqual(deleteWords(quiz('writing')), { ask: 'Delete this quiz?', note: 'The writer stops too.' });
});

test('answers go with it, and it says what that changes', () => {
	const done = deleteWords(quiz('done', 20));
	assert.equal(done.ask, 'Delete this quiz and your 20 answers?');
	assert.match(done.note, /how ready you are/);
	assert.match(done.note, /levels and mastered units stay/i);
	assert.equal(deleteWords(quiz('inProgress', 1)).ask, 'Delete this quiz and your answer?');
});

test('on a list, where the question takes the row’s place, it names the quiz', () => {
	assert.equal(deleteWords(quiz('ready'), 'Dot product').ask, 'Delete “Dot product”?');
	assert.equal(deleteWords(quiz('done', 6), 'Dot product').ask, 'Delete “Dot product” and your 6 answers?');
});
