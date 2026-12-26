<script lang="ts">
	import type { Component } from 'svelte';
	import Ellipsis from '@lucide/svelte/icons/ellipsis';
	import Trash2 from '@lucide/svelte/icons/trash-2';
	import Button from '#lib/dx/Button.svelte';
	import { dissolve } from '#lib/dx/dither.ts';
	import { api } from '#lib/api/client.ts';
	import { live, message } from '#lib/api/events.svelte.ts';
	import type { Course } from '#lib/api/bindings.ts';
	import { ui } from '#lib/ui.svelte.ts';

	/**
	 * A small ⋯ beside a course with one step, Delete course, which asks in place before anything goes: on a Home
	 * pane (`cover`) the question covers the pane, in a list row it takes the row's width. Deleting drops the course
	 * from the live list at once, so its pane or row goes; a failure says so in the notice and the course stays.
	 * `extra` are more steps above it (Home's "Move to a folder").
	 */
	let {
		course,
		cover = false,
		extra = []
	}: { course: Pick<Course, 'id' | 'title'>; cover?: boolean; extra?: { label: string; icon: Component<{ 'aria-hidden'?: boolean | 'true' | 'false' }>; run: () => void }[] } = $props();

	let open = $state(false);
	let asking = $state(false);
	let busy = $state(false);
	let button = $state<HTMLButtonElement>();
	let list = $state<HTMLElement>();
	let keep = $state<HTMLElement>();
	const id = $props.id();

	$effect(() => {
		if (!open) return;
		list?.querySelector<HTMLButtonElement>('[role="menuitem"]')?.focus();
		const away = (e: PointerEvent) => {
			if (!list?.contains(e.target as Node) && !button?.contains(e.target as Node)) open = false;
		};
		addEventListener('pointerdown', away);
		return () => removeEventListener('pointerdown', away);
	});
	// the question takes focus on Keep, the safe answer
	$effect(() => {
		if (asking) keep?.querySelector('button')?.focus();
	});

	function menuKey(e: KeyboardEvent) {
		if (e.key === 'Escape') {
			e.preventDefault();
			open = false;
			button?.focus();
		} else if (e.key === 'Tab') open = false;
	}
	function ask() {
		open = false;
		asking = true;
	}
	function step(run: () => void) {
		open = false;
		button?.focus();
		run();
	}
	function cancel() {
		asking = false;
		queueMicrotask(() => button?.focus());
	}

	async function remove() {
		busy = true;
		try {
			await api.deleteCourse(course.id);
		} catch (err) {
			busy = false;
			ui.say(`Couldn’t delete ${course.title}: ${message(err)}`);
			return;
		}
		live.drop(course.id);
		if (live.courses.value) live.courses.value = live.courses.value.filter((c) => c.id !== course.id);
		void live.courses.load();
	}
</script>

{#if asking}
	<!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
	<div
		class="ask"
		class:cover
		class:dx-pane={cover}
		role="alertdialog"
		aria-labelledby={`${id}-q`}
		tabindex="-1"
		onkeydown={(e) => e.key === 'Escape' && !busy && cancel()}
		transition:dissolve={{ duration: 120 }}
	>
		<p id={`${id}-q`}>Delete <span class="name">{course.title}</span>? This removes its cards and progress.</p>
		<div class="row">
			<Button variant="primary" {busy} onclick={remove}>Delete</Button>
			<span bind:this={keep} class="keep"><Button variant="quiet" disabled={busy} onclick={cancel}>Keep</Button></span>
		</div>
	</div>
{:else}
	<div class="more" class:cover>
		<button
			bind:this={button}
			type="button"
			class="dx-icon"
			title="More"
			aria-label={`More for ${course.title}`}
			aria-haspopup="menu"
			aria-expanded={open}
			aria-controls={open ? id : undefined}
			onclick={() => (open = !open)}><Ellipsis aria-hidden="true" /></button
		>
		{#if open}
			<!-- svelte-ignore a11y_interactive_supports_focus -->
			<div bind:this={list} {id} class="list dx-pane dx-raised" role="menu" aria-label={`More for ${course.title}`} tabindex="-1" onkeydown={menuKey} transition:dissolve={{ duration: 120 }}>
				{#each extra as e (e.label)}
					<button type="button" role="menuitem" class="item go dx-dith" onclick={() => step(e.run)}><e.icon aria-hidden="true" />{e.label}</button>
				{/each}
				<button type="button" role="menuitem" class="item dx-dith" onclick={ask}><Trash2 aria-hidden="true" />Delete course</button>
			</div>
		{/if}
	</div>
{/if}

<style>
	.more {
		position: relative;
		flex: none;
	}
	/* on a pane: in the top corner, beside the arrow, quiet until the pane is pointed at */
	.more.cover {
		position: absolute;
		z-index: 2;
		inset-block-start: 12px;
		inset-inline-end: 10px;
	}
	.more .dx-icon {
		inline-size: 28px;
		block-size: 28px;
	}
	.list {
		position: absolute;
		z-index: 10;
		inset-block-start: calc(100% + 4px);
		inset-inline-end: 0;
		inline-size: max-content;
		display: grid;
		padding: 4px;
		outline: none;
	}
	.item {
		display: flex;
		align-items: center;
		gap: 10px;
		padding: 7px 10px;
		border: 0;
		border-radius: var(--dx-r);
		background: none;
		font: inherit;
		font-size: 13.5px;
		color: var(--dx-a2);
		text-align: start;
		cursor: pointer;
	}
	/* moving is not the dangerous step: only Delete is in the warning colour */
	.item.go {
		color: var(--dx-ink);
	}
	.item > :global(svg) {
		inline-size: 14px;
		block-size: 14px;
	}
	.ask {
		display: grid;
		gap: 10px;
		flex-basis: 100%;
		outline: none;
	}
	/* on a pane the question covers it, solid so the pane under doesn't show through */
	.ask.cover {
		position: absolute;
		z-index: 2;
		inset: 0;
		align-content: center;
		padding: 18px;
		background-color: var(--dx-pane-solid);
		border-color: var(--dx-line-2);
	}
	.ask p {
		margin: 0;
		font-size: 14px;
		line-height: 1.45;
		color: var(--dx-ink);
		overflow-wrap: anywhere;
	}
	.name {
		font-family: var(--dx-pixel);
	}
	.row {
		display: flex;
		flex-wrap: wrap;
		gap: 8px;
	}
	.keep {
		display: contents;
	}
	@media (pointer: coarse) {
		.item {
			min-block-size: 44px;
		}
	}
</style>
