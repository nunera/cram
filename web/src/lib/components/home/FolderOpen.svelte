<script lang="ts">
	import { fade } from 'svelte/transition';
	import ArrowLeft from '@lucide/svelte/icons/arrow-left';
	import Button from '#lib/dx/Button.svelte';
	import { cubicOut } from 'svelte/easing';
	import { levelTile, reducedMotion } from '#lib/dx/dither.ts';
	import { ink } from '#lib/dx/theme.svelte.ts';
	import CoursePane from '#lib/components/CoursePane.svelte';
	import CourseTint from '#lib/components/CourseTint.svelte';
	import type { Course, Folder } from '#lib/api/bindings.ts';
	import type { Drag } from './drag.svelte.ts';
	import FolderName from './FolderName.svelte';

	/**
	 * An open folder: a pane over a dithered scrim with the folder's name (click it to rename) and its courses as
	 * the panes they are on Home, each in its own colours. The arrow (or Esc, or the scrim) goes back to Home; a course
	 * dragged out of the pane lets the folder go and can be dropped on Home; Ungroup puts every course back on Home.
	 */
	let {
		folder,
		courses,
		drag,
		renaming = $bindable(false),
		onclose,
		onrename,
		onungroup
	}: {
		folder: Folder;
		courses: Course[];
		drag: Drag;
		renaming?: boolean;
		onclose: () => void;
		onrename: (name: string) => unknown;
		onungroup: () => void;
	} = $props();

	/** In and out in a tenth of a second: the pane fades and settles from just under its size. (The dither dissolve masks the whole pane, and every course on it, on each step: too slow to click through.) */
	function pop(_: HTMLElement) {
		if (reducedMotion()) return { duration: 0 };
		return { duration: 110, easing: cubicOut, css: (t: number) => `opacity: ${t}; scale: ${0.97 + 0.03 * t}` };
	}

	let panel = $state<HTMLElement>();
	const scrim = $derived(levelTile(20, 2, ink.scrim));
	const id = $props.id();

	// Home needs the pane to tell inside from outside while a course is held
	$effect(() => {
		drag.panel = panel ?? null;
		return () => (drag.panel = null);
	});
	// focus moves in on open (to the name when it is being typed) and back to what had it on close
	$effect(() => {
		const back = document.activeElement as HTMLElement | null;
		if (!renaming) panel?.focus();
		return () => back?.focus?.();
	});

	function key(e: KeyboardEvent) {
		if (e.key === 'Escape') {
			e.stopPropagation();
			if (!drag.held) onclose();
			return;
		}
		if (e.key !== 'Tab' || !panel) return;
		const f = [...panel.querySelectorAll<HTMLElement>('button, [href], input, [tabindex]:not([tabindex="-1"])')].filter((el) => !el.hasAttribute('disabled') && el.offsetParent !== null);
		if (!f.length) return;
		if (e.shiftKey && document.activeElement === f[0]) {
			e.preventDefault();
			f[f.length - 1].focus();
		} else if (!e.shiftKey && document.activeElement === f[f.length - 1]) {
			e.preventDefault();
			f[0].focus();
		}
	}
</script>

<div class="scrim dx-scrim" class:carrying={drag.held} style:--scrim-tile={`url(${scrim.url})`} style:--scrim-size={`${scrim.css}px`} onclick={onclose} role="presentation" transition:fade={{ duration: 90 }}></div>
<div
	bind:this={panel}
	class="panel dx-pane dx-raised"
	class:carrying={drag.held}
	role="dialog"
	aria-modal="true"
	aria-labelledby={`${id}-n`}
	tabindex="-1"
	onkeydown={key}
	transition:pop
>
	<header>
		<button type="button" class="dx-icon back" aria-label="Back to your courses" title="Back to your courses (Esc)" onclick={onclose}><ArrowLeft /></button>
		<div class="who">
			<span id={`${id}-n`} class="sr">{folder.name}</span>
			<FolderName name={folder.name} {onrename} bind:editing={renaming} size="panel" />
			<p class="dx-label">{courses.length} {courses.length === 1 ? 'course' : 'courses'}. Drag one out to take it out.</p>
		</div>
		<Button variant="quiet" onclick={onungroup} title="Put every course back on Home and remove the folder">Ungroup</Button>
	</header>
	<div class="grid">
		{#each courses as c (c.id)}
			<!-- svelte-ignore a11y_no_static_element_interactions -->
			<div class="tile" class:held={drag.held?.courseId === c.id} onpointerdown={(e) => drag.press(e, c.id, folder.id)} ondragstart={(e) => e.preventDefault()}>
				<CourseTint course={c}><CoursePane course={c} folderId={folder.id} /></CourseTint>
			</div>
		{/each}
	</div>
</div>

<style>
	.scrim {
		position: fixed;
		inset: 0;
		z-index: 60;
	}
	.panel {
		position: fixed;
		z-index: 61;
		inset-block-start: 6vh;
		inset-inline: 0;
		margin-inline: auto;
		inline-size: min(1000px, calc(100% - 24px));
		max-block-size: calc(100dvh - 12vh);
		display: flex;
		flex-direction: column;
		outline: none;
	}
	/* a course is on its way out: nothing here may catch it, so Home underneath answers where it is dropped */
	.carrying {
		pointer-events: none;
	}
	header {
		flex: none;
		display: flex;
		align-items: flex-start;
		gap: 10px;
		padding: 18px 18px 14px 22px;
		border-block-end: 1px solid var(--dx-line);
	}
	.back {
		margin-block-start: 2px;
	}
	.who {
		flex: 1;
		display: grid;
		gap: 4px;
		min-inline-size: 0;
	}
	.sr {
		position: absolute;
		inline-size: 1px;
		block-size: 1px;
		overflow: hidden;
		clip-path: inset(50%);
	}
	.grid {
		flex: 1 1 auto;
		min-block-size: 0;
		overflow: auto;
		display: grid;
		grid-template-columns: repeat(auto-fill, minmax(300px, 1fr));
		grid-auto-rows: 1fr;
		gap: var(--dx-gap);
		padding: 18px 22px 22px;
		/* a course lifted out of the grid must not be clipped by the grid's own scroll box */
		overscroll-behavior: contain;
	}
	.tile {
		display: grid;
		min-inline-size: 0;
		touch-action: pan-y;
		user-select: none;
		-webkit-user-select: none;
		transition: opacity 140ms var(--dx-ease);
	}
	.tile.held {
		opacity: 0.3;
	}
	@media (max-width: 600px) {
		.panel {
			inset: 0;
			inline-size: 100%;
			max-block-size: none;
			block-size: 100%;
			border: 0;
		}
		.grid {
			grid-template-columns: minmax(0, 1fr);
			padding: 14px;
		}
	}
</style>
