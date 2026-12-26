<script lang="ts">
	import FolderIcon from '@lucide/svelte/icons/folder';
	import DitherFill from '#lib/dx/DitherFill.svelte';
	import { PALETTES, lookOf } from '#lib/dx/palettes.ts';
	import { ink } from '#lib/dx/theme.svelte.ts';
	import type { Course, Folder } from '#lib/api/bindings.ts';
	import FolderName from './FolderName.svelte';

	/**
	 * A folder on Home, made like a course pane so the grid reads as one thing: a dithered band on top, then a pane with
	 * the folder's name (click it to rename) and a small square for each of its first four courses, in that course's
	 * own colour. The whole tile opens the folder. Dragged over, it takes the course in.
	 */
	let {
		folder,
		courses,
		target = false,
		onopen,
		onrename
	}: { folder: Folder; courses: Course[]; target?: boolean; onopen: () => void; onrename: (name: string) => unknown } = $props();

	// four squares; with more courses the fourth says how many there are
	const shown = $derived(courses.length > 4 ? courses.slice(0, 3) : courses);
	const more = $derived(courses.length > 4 ? courses.length - 3 : 0);
	const tone = (c: Course) => {
		const look = lookOf(c.settings);
		return look ? PALETTES[look].accent : 'var(--dx-accent)';
	};
</script>

<div class="wrap" class:target data-drop={`folder:${folder.id}`}>
	<div class="tint">
		<div class="band" aria-hidden="true"><DitherFill ramp="up" from={0.1} to={1} colors={ink.sweep} cell={3} /></div>
		<div class="pane dx-pane">
			<header>
				<FolderIcon aria-hidden="true" />
				<FolderName name={folder.name} {onrename} />
			</header>
			<p class="count dx-label">{courses.length} {courses.length === 1 ? 'course' : 'courses'}</p>
			<div class="minis" aria-hidden="true">
				{#each shown as c (c.id)}
					<span class="mini"><span class="strip" style:--tone={tone(c)}></span><span class="t dx-pixel">{c.title}</span></span>
				{/each}
				{#if more}<span class="mini more dx-pixel">+{more}</span>{/if}
			</div>
			{#if target}<p class="hint dx-label">Put it in {folder.name}</p>{/if}
		</div>
	</div>
	<button type="button" class="hit" aria-label={`Open ${folder.name}, ${courses.length} ${courses.length === 1 ? 'course' : 'courses'}`} onclick={onopen}></button>
</div>

<style>
	.wrap {
		position: relative;
		display: grid;
		min-inline-size: 0;
		transition: translate 160ms var(--dx-ease);
	}
	.tint {
		display: grid;
		grid-template-rows: auto 1fr;
		min-inline-size: 0;
	}
	.band {
		position: relative;
		block-size: 72px;
		overflow: hidden;
		border: 1px solid var(--dx-line);
		border-block-end: 0;
		background: color-mix(in oklch, var(--dx-accent) 10%, var(--dx-glass));
	}
	.pane {
		display: flex;
		flex-direction: column;
		gap: 12px;
		min-inline-size: 0;
		padding: 18px 18px 16px;
		background-color: var(--dx-glass);
		transition: border-color 160ms var(--dx-ease);
	}
	/* the button over the whole tile; the name sits above it so it takes its own clicks */
	.hit {
		position: absolute;
		inset: 0;
		z-index: 1;
		border: 0;
		background: none;
		cursor: pointer;
	}
	.hit:focus-visible {
		outline: 1px solid var(--dx-accent);
		outline-offset: 3px;
	}
	.wrap:hover .pane {
		border-color: var(--dx-line-3);
	}
	header {
		display: flex;
		align-items: center;
		gap: 10px;
		min-inline-size: 0;
		pointer-events: none;
	}
	header > :global(*) {
		pointer-events: auto;
		position: relative;
		z-index: 2;
	}
	header > :global(svg) {
		flex: none;
		inline-size: 18px;
		block-size: 18px;
		color: var(--dx-ink-3);
		pointer-events: none;
	}
	.count {
		margin-block-start: -6px;
	}
	.minis {
		display: grid;
		grid-template-columns: repeat(2, minmax(0, 1fr));
		gap: 8px;
		margin-block-start: auto;
	}
	.mini {
		position: relative;
		display: grid;
		align-content: space-between;
		gap: 6px;
		min-inline-size: 0;
		block-size: 54px;
		padding: 7px 8px;
		border: 1px solid var(--dx-line-2);
		border-radius: var(--dx-r);
		background: color-mix(in oklch, var(--dx-ground) 40%, transparent);
		overflow: hidden;
	}
	/* a small run of the course's own dither: the same dots as the band on its pane */
	.strip {
		inline-size: 100%;
		block-size: 8px;
		background-image: radial-gradient(circle, var(--tone) 38%, transparent 46%);
		background-size: 4px 4px;
		opacity: 0.85;
	}
	.t {
		font-size: 12px;
		line-height: 1.15;
		color: var(--dx-ink-2);
		white-space: nowrap;
		overflow: hidden;
		text-overflow: ellipsis;
	}
	.mini.more {
		place-items: center;
		font-size: 16px;
		color: var(--dx-ink-3);
	}
	.hint {
		position: absolute;
		inset-inline: 18px;
		inset-block-end: 14px;
		padding: 2px 6px;
		inline-size: fit-content;
		border: 1px solid var(--dx-accent);
		border-radius: var(--dx-r);
		background: var(--dx-pane-solid);
		color: var(--dx-accent-ink);
		pointer-events: none;
	}
	/* a held course is over it: it lifts toward the pointer and its edge takes the accent */
	.wrap.target {
		translate: 0 -3px;
	}
	.wrap.target .pane {
		border-color: var(--dx-accent);
	}
</style>
