/**
 * What Home does to folders, one place for the drag, the folder's own buttons and the course menu: ask the server,
 * reload the folders, and say so in the notice when it doesn't work.
 */
import { api } from '#lib/api/client.ts';
import { live, message } from '#lib/api/events.svelte.ts';
import type { Folder } from '#lib/api/bindings.ts';
import { ui } from '#lib/ui.svelte.ts';
import type { Drop } from './folders.ts';

async function run<T>(what: string, go: () => Promise<T>): Promise<T | null> {
	try {
		const out = await go();
		await live.folders.load();
		return out;
	} catch (err) {
		ui.say(`Couldn’t ${what}: ${message(err)}`);
		return null;
	}
}

/** A folder of these courses (empty `name`: the server's "Folder"). */
export function makeFolder(courseIds: string[], name = ''): Promise<Folder | null> {
	return run('make a folder', () => api.createFolder({ name, courseIds }));
}

export function renameFolder(id: string, name: string): Promise<Folder | null> {
	return run('rename the folder', () => api.renameFolder(id, { name }));
}

export function putInFolder(folderId: string, courseId: string): Promise<Folder | null> {
	return run('move the course', () => api.addToFolder(folderId, { courseId }));
}

export function takeOut(folderId: string, courseId: string): Promise<unknown> {
	return run('take the course out', () => api.removeFromFolder(folderId, courseId));
}

export function ungroup(folderId: string): Promise<unknown> {
	return run('ungroup the folder', () => api.deleteFolder(folderId));
}

/** What a drop does (folders.ts `dropFor`). The folder it made, when it made one, so Home can open it. */
export async function carryOut(drop: Drop, nameFor: (ids: string[]) => string): Promise<Folder | null> {
	switch (drop.kind) {
		case 'newFolder':
			return makeFolder(drop.courseIds, nameFor(drop.courseIds));
		case 'intoFolder':
			await putInFolder(drop.folderId, drop.courseId);
			return null;
		case 'out':
			await takeOut(drop.folderId, drop.courseId);
			return null;
	}
}
