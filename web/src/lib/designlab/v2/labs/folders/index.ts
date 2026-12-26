// Home folders: courses grouped by dragging one onto another, like apps on an iPhone. The drag itself is built (Home);
// this section is about naming: how a folder is renamed, and what happens to its name the moment it is made.
// `Mock.svelte` draws every option on a small Home with fake courses; in "Look closer" it is live.
import type { LabSection } from '../../types.ts';
import Mock from './Mock.svelte';

const CANVAS = { width: 940, height: 420 };

const section: LabSection = {
	id: 'folders',
	title: 'Folders on Home',
	blurb: 'Drag a course onto another to make a folder; drag it out to take it out. How should naming work?',
	order: 5,
	questions: [
		{
			id: 'rename',
			title: 'Renaming a folder',
			ask: 'What do you click to rename a folder?',
			layout: 'wide',
			canvas: CANVAS,
			options: [
				{ id: 'A', name: 'Click the name', why: 'On Home and inside the folder; a pencil shows when you point at it. This is what Home does now.', preview: Mock, props: { q: 'rename', k: 'name' }, recommended: true },
				{ id: 'B', name: 'A pencil button', why: 'The name is just a title; a small pencil beside it is always there.', preview: Mock, props: { q: 'rename', k: 'pencil' } },
				{ id: 'C', name: 'Double-click the name', why: 'No icon at all; a quiet hint under the name.', preview: Mock, props: { q: 'rename', k: 'double' } },
				{ id: 'D', name: 'A ⋯ menu', why: 'Rename sits in the folder’s ⋯ with Ungroup, like a course’s Delete.', preview: Mock, props: { q: 'rename', k: 'menu' } },
				{ id: 'E', name: 'Only inside the folder', why: 'The tile’s name is plain; open the folder and click its title.', preview: Mock, props: { q: 'rename', k: 'inside' } }
			]
		},
		{
			id: 'new',
			title: 'A new folder’s name',
			ask: 'You drop one course on another. What happens to the name?',
			layout: 'wide',
			canvas: CANVAS,
			options: [
				{ id: 'A', name: 'Opens, name ready to type', why: 'The folder opens with a name already suggested (MATH) and selected, as on an iPhone. This is what Home does now.', preview: Mock, props: { q: 'new', k: 'open' }, recommended: true },
				{ id: 'B', name: 'Named quietly', why: 'It is just called “MATH”; nothing opens. Rename it later.', preview: Mock, props: { q: 'new', k: 'quiet' } },
				{ id: 'C', name: 'Name box on the tile', why: 'The folder stays closed; its name turns into a field right where it landed.', preview: Mock, props: { q: 'new', k: 'tile' } },
				{ id: 'D', name: 'A small “Name it” bar', why: 'A bar under the tile with the suggestion and Keep / Rename.', preview: Mock, props: { q: 'new', k: 'bar' } }
			]
		}
	]
};

export default section;
