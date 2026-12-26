// node --test: Home's grid of courses and folders, what dropping a dragged course does, and the name a new folder
// starts with (folders.ts)
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { dropFor, suggestName, tiles } from './folders.ts';
import type { Course, Folder } from '../../api/bindings.ts';

const DAY = 86_400_000;
const NOW = Date.UTC(2026, 11, 16);
const course = (id: string, over: Partial<Course> = {}): Course => ({ id, title: id, subject: '', examAt: null, examLabel: 'Final exam', createdAt: NOW, quick: false, ...over }) as Course;
const folder = (id: string, courseIds: string[], name = 'Folder'): Folder => ({ id, name, courseIds, createdAt: NOW });
const keys = (t: ReturnType<typeof tiles>) => t.map((x) => x.key);

test('courses in a folder leave the grid and the folder takes the place of its soonest course', () => {
	const courses = [course('a', { examAt: NOW + 9 * DAY }), course('b', { examAt: NOW + 2 * DAY }), course('c', { examAt: NOW + 5 * DAY }), course('d')];
	const t = tiles(courses, [folder('f', ['a', 'b'])]);
	assert.deepEqual(keys(t), ['f-f', 'c-c', 'c-d'], 'f leads with b, its soonest');
	const f = t[0];
	assert.equal(f.kind === 'folder' && f.courses.map((c) => c.id).join(), 'b,a', 'inside, soonest first too');
});

test('quick crams sit after exam courses, a folder of them with them', () => {
	const courses = [course('q1', { quick: true, createdAt: NOW }), course('q2', { quick: true, createdAt: NOW + DAY }), course('m', { examAt: NOW + 30 * DAY })];
	assert.deepEqual(keys(tiles(courses, [])), ['c-m', 'c-q2', 'c-q1']);
	assert.deepEqual(keys(tiles(courses, [folder('f', ['q1', 'q2'])])), ['c-m', 'f-f']);
});

test('a course the list lacks, or a folder with none left, is not drawn; a course is drawn once', () => {
	const courses = [course('a'), course('b')];
	assert.deepEqual(keys(tiles(courses, [folder('gone', ['x', 'y']), folder('half', ['b', 'x'])])), ['c-a', 'f-half']);
		const t = tiles(courses, [folder('one', ['a']), folder('two', ['a', 'b'])]);
	assert.equal(t.flatMap((x) => (x.kind === 'folder' ? x.courses.map((c) => c.id) : [x.course.id])).sort().join(), 'a,b');
});

test('over another course makes a folder of both, the one pointed at first', () => {
	assert.deepEqual(dropFor({ id: 'a', folderId: null }, { kind: 'course', id: 'b' }), { kind: 'newFolder', courseIds: ['b', 'a'] });
	assert.equal(dropFor({ id: 'a', folderId: null }, { kind: 'course', id: 'a' }), null, 'not over itself');
});

test('over a folder puts it in, unless it is that folder already', () => {
	assert.deepEqual(dropFor({ id: 'a', folderId: null }, { kind: 'folder', id: 'f' }), { kind: 'intoFolder', folderId: 'f', courseId: 'a' });
	assert.deepEqual(dropFor({ id: 'a', folderId: 'g' }, { kind: 'folder', id: 'f' }), { kind: 'intoFolder', folderId: 'f', courseId: 'a' }, 'from one folder to another');
	assert.equal(dropFor({ id: 'a', folderId: 'f' }, { kind: 'folder', id: 'f' }), null);
});

test('out of an open folder onto bare Home takes it out; inside the folder or off the page does nothing', () => {
	assert.deepEqual(dropFor({ id: 'a', folderId: 'f' }, { kind: 'grid' }), { kind: 'out', folderId: 'f', courseId: 'a' });
	assert.equal(dropFor({ id: 'a', folderId: 'f' }, { kind: 'panel' }), null);
	assert.equal(dropFor({ id: 'a', folderId: null }, { kind: 'grid' }), null, 'from Home onto Home: nothing moves');
	assert.equal(dropFor({ id: 'a', folderId: 'f' }, null), null);
});

test('a new folder is named for the word its courses start with, else left for the server to name', () => {
	const t = (...titles: string[]) => suggestName(titles.map((title) => ({ title })));
	assert.equal(t('MATH 251', 'MATH 152'), 'MATH');
	assert.equal(t('math 251', 'MATH 152'), 'math', 'as the first course has it');
	assert.equal(t('Calculus I', 'Calculus II'), 'Calculus');
	assert.equal(t('MATH 251', 'PHYS 206'), '');
	assert.equal(t('101 Dalmatians', '101 Ways'), '', 'a number is not a name');
	assert.equal(t('MATH 251'), '');
	assert.equal(t(), '');
});
