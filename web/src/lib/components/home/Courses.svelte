<script lang="ts">
	import { flip } from 'svelte/animate';
	import FolderIcon from '@lucide/svelte/icons/folder-plus';
	import { reducedMotion } from '#lib/dx/dither.ts';
	import { live } from '#lib/api/events.svelte.ts';
	import type { Course } from '#lib/api/bindings.ts';
	import CoursePane from '#lib/components/CoursePane.svelte';
	import CourseTint from '#lib/components/CourseTint.svelte';
	import { Drag } from './drag.svelte.ts';
	import { carryOut, renameFolder, ungroup } from './folder-actions.ts';
	import { suggestName, tiles, type Drop } from './folders.ts';
	import FolderOpen from './FolderOpen.svelte';
	import FolderTile from './FolderTile.svelte';

	/**
	 * Home's grid of courses and folders. Drag a course onto another and they become a folder; onto a folder and it
	 * goes in; open a folder and drag a course out of it and it is back on Home (drag.svelte.ts, folders.ts). Folders
	 * come from the server like courses do, so Home on a phone and on the laptop group alike.
	 */
	let { courses }: { courses: Course[] } = $props();

	$effect(() => live.folders.ensure());

	const grid = $derived(tiles(courses, live.folders.value ?? []));
	let openId = $state<string | null>(null);
	// a folder just made is asked for its name straight away
	let renaming = $state(false);

	const open = $derived.by(() => {
		for (const t of grid) if (t.kind === 'folder' && t.folder.id === openId) return t;
		return null;
	});
	// the folder went (its last course left, or Ungroup): nothing to keep open
	$effect(() => {
		if (openId && live.folders.value && !open) openId = null;
	});

	async function ondrop(drop: Drop) {
		const nameFor = (ids: string[]) => suggestName(ids.flatMap((id) => courses.find((c) => c.id === id) ?? []));
		const made = await carryOut(drop, nameFor);
		if (made) {
			openId = made.id;
			renaming = true;
		}
	}
	const drag = new Drag(ondrop, () => {
		openId = null;
		renaming = false;
	});

	const held = $derived(drag.held ? courses.find((c) => c.id === drag.held?.courseId) : undefined);
	const duration = $derived(reducedMotion() ? 0 : 160);
	const aimedAt = (kind: 'course' | 'folder', id: string) => drag.over?.kind === kind && 'id' in drag.over && drag.over.id === id && drag.held?.courseId !== id;
</script>

<div class="widgets">
	{#each grid as t (t.key)}
		<div class="cell" animate:flip={{ duration }}>
			{#if t.kind === 'course'}
				{@const target = aimedAt('course', t.course.id)}
				<!-- svelte-ignore a11y_no_static_element_interactions -->
				<div
					class="tile"
					class:held={drag.held?.courseId === t.course.id}
					class:target
					data-drop={`course:${t.course.id}`}
					onpointerdown={(e) => drag.press(e, t.course.id, null)}
					ondragstart={(e) => e.preventDefault()}
				>
					<CourseTint course={t.course}><CoursePane course={t.course} /></CourseTint>
					{#if target}<p class="hint dx-label"><FolderIcon aria-hidden="true" />Make a folder</p>{/if}
				</div>
			{:else}
				<FolderTile
					folder={t.folder}
					courses={t.courses}
					target={aimedAt('folder', t.folder.id)}
					onopen={() => ((openId = t.folder.id), (renaming = false))}
					onrename={(name) => renameFolder(t.folder.id, name)}
				/>
			{/if}
		</div>
	{/each}
</div>

{#if open}
	<FolderOpen
		folder={open.folder}
		courses={open.courses}
		{drag}
		bind:renaming
		onclose={() => ((openId = null), (renaming = false))}
		onrename={(name) => renameFolder(open.folder.id, name)}
		onungroup={() => ungroup(open.folder.id)}
	/>
{/if}

{#if drag.held && held}
	<div class="ghost" inert aria-hidden="true" style:translate={`${drag.held.x - drag.held.grabX}px ${drag.held.y - drag.held.grabY}px`} style:width={`${drag.held.w}px`} style:height={`${drag.held.h}px`}>
		<CourseTint course={held}><CoursePane course={held} /></CourseTint>
	</div>
{/if}

<style>
	/* equal cells: every row as tall as the tallest pane, so all panes share one size */
	.widgets {
		display: grid;
		grid-template-columns: repeat(auto-fill, minmax(320px, 1fr));
		grid-auto-rows: 1fr;
		gap: var(--dx-gap);
		align-items: stretch;
	}
	.cell {
		display: grid;
		min-inline-size: 0;
	}
	.tile {
		position: relative;
		display: grid;
		min-inline-size: 0;
		/* a finger scrolls along the page, and holds to pick a course up */
		touch-action: pan-y;
		user-select: none;
		-webkit-user-select: none;
		transition:
			opacity 140ms var(--dx-ease),
			translate 160ms var(--dx-ease);
	}
	/* it was picked up from here: the lifted copy is the one that moves */
	.tile.held {
		opacity: 0.3;
	}
	.tile.target {
		translate: 0 -3px;
	}
	.tile.target :global(.pane) {
		border-color: var(--dx-accent);
	}
	.hint {
		position: absolute;
		z-index: 3;
		inset-inline: 0;
		inset-block-start: 22px;
		margin-inline: auto;
		inline-size: fit-content;
		display: flex;
		align-items: center;
		gap: 6px;
		padding: 3px 8px;
		border: 1px solid var(--dx-accent);
		border-radius: var(--dx-r);
		background: var(--dx-pane-solid);
		color: var(--dx-accent-ink);
		pointer-events: none;
	}
	.hint :global(svg) {
		inline-size: 13px;
		block-size: 13px;
	}
	/* the course in the pointer's hand: a layer of its own, which moves without being drawn again */
	.ghost {
		position: fixed;
		inset: 0 auto auto 0;
		will-change: translate;
		z-index: 70;
		display: grid;
		pointer-events: none;
		scale: 1.03;
		rotate: -1deg;
		filter: drop-shadow(0 18px 24px oklch(0 0 0 / 0.55));
		opacity: 0.96;
	}
	.ghost > :global(*) {
		min-block-size: 0;
	}
	/* the panes are a little see-through on Home; in the hand the one under it must not show */
	.ghost :global(.pane) {
		background-color: var(--dx-pane-solid);
	}
	.ghost :global(.band) {
		background: color-mix(in oklch, var(--dx-accent) 10%, var(--dx-pane-solid));
	}
	:global(html[data-dragging]) {
		cursor: grabbing;
		user-select: none;
		-webkit-user-select: none;
	}
	:global(html[data-dragging] *) {
		cursor: grabbing !important;
	}
	@media (max-width: 760px) {
		.widgets {
			grid-template-columns: minmax(0, 1fr);
		}
	}
</style>
