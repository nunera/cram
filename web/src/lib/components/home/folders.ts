/**
 * Home's tiles and what a drag does. Courses and folders sit in one grid, soonest exam first (a folder where its
 * soonest course would). Dragging a course onto another course makes a folder of both, onto a folder puts it in,
 * and out of an open folder takes it out again. Pure, so node can check it (folders.test.ts); the drag itself is
 * drag.svelte.ts.
 */
import type { Course, Folder } from '../../api/bindings.ts';

/** Courses by exam (soonest first), then quick crams, newest first. */
export function byExam(a: Course, b: Course): number {
	return (
		Number(!!a.quick) - Number(!!b.quick) ||
		(a.quick ? b.createdAt - a.createdAt : (a.examAt ?? Infinity) - (b.examAt ?? Infinity) || a.title.localeCompare(b.title))
	);
}

export type Tile = { kind: 'course'; key: string; course: Course } | { kind: 'folder'; key: string; folder: Folder; courses: Course[] };

/**
 * Home's grid: the courses that are in no folder and the folders, ordered by their soonest course. A folder's own
 * courses keep that order too. Courses a folder names but the list doesn't have (just deleted) are left out, and a
 * folder with none left is not shown.
 */
export function tiles(courses: readonly Course[], folders: readonly Folder[]): Tile[] {
	const byId = new Map(courses.map((c) => [c.id, c]));
	const inside = new Set<string>();
	const out: Tile[] = [];
	for (const folder of folders) {
		const mine = folder.courseIds.flatMap((id) => {
			const c = byId.get(id);
			return c && !inside.has(id) ? [c] : [];
		});
		if (!mine.length) continue;
		for (const c of mine) inside.add(c.id);
		out.push({ kind: 'folder', key: `f-${folder.id}`, folder, courses: mine.sort(byExam) });
	}
	for (const c of courses) if (!inside.has(c.id)) out.push({ kind: 'course', key: `c-${c.id}`, course: c });
	const lead = (t: Tile) => (t.kind === 'course' ? t.course : t.courses[0]);
	return out.sort((a, b) => byExam(lead(a), lead(b)) || Number(a.kind === 'folder') - Number(b.kind === 'folder'));
}

/** What the pointer is over while a course is dragged. */
export type Target = { kind: 'course'; id: string } | { kind: 'folder'; id: string } | { kind: 'panel' } | { kind: 'grid' };

/** What letting go does. */
export type Drop =
	| { kind: 'newFolder'; courseIds: [string, string] }
	| { kind: 'intoFolder'; folderId: string; courseId: string }
	| { kind: 'out'; folderId: string; courseId: string };

/**
 * `dragged` is the course being dragged and the folder it came from (null: Home). `target` is what it is over:
 * another course or a folder on Home's grid, the open folder's own pane, or bare Home. Nothing happens over itself,
 * over its own folder, inside the open folder, or (from Home) over bare Home.
 */
export function dropFor(dragged: { id: string; folderId: string | null }, target: Target | null): Drop | null {
	if (!target) return null;
	switch (target.kind) {
		case 'course':
			return target.id === dragged.id ? null : { kind: 'newFolder', courseIds: [target.id, dragged.id] };
		case 'folder':
			return target.id === dragged.folderId ? null : { kind: 'intoFolder', folderId: target.id, courseId: dragged.id };
		case 'grid':
			return dragged.folderId ? { kind: 'out', folderId: dragged.folderId, courseId: dragged.id } : null;
		case 'panel':
			return null;
	}
}

/**
 * What a new folder of these courses is called: the word they start with when it is the same ("MATH 251" and
 * "MATH 152" make MATH), else nothing, which the server turns into "Folder". The learner types over it right away.
 */
export function suggestName(courses: readonly Pick<Course, 'title'>[]): string {
	const first = courses.map((c) => /^[\p{L}\p{N}]+/u.exec(c.title.trim())?.[0]);
	const word = first[0];
	if (!word || courses.length < 2) return '';
	return first.every((w) => w?.toLowerCase() === word.toLowerCase()) && /\p{L}/u.test(word) ? word : '';
}
