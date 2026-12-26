<script lang="ts">
	import Check from '@lucide/svelte/icons/check';
	import ChevronDown from '@lucide/svelte/icons/chevron-down';
	import ListChecks from '@lucide/svelte/icons/list-checks';
	import Markdown from '#lib/components/Markdown.svelte';
	import type { LessonOutline } from '#lib/api/bindings.ts';

	/**
	 * The tutor's lesson plan (`set_outline`), pinned over the chat: where you are and about how long is left; opens
	 * to every step with its goal, done ones checked, in at most a third of the window so the chat still reads under it.
	 */
	let { outline, open = $bindable(false) }: { outline: LessonOutline; open?: boolean } = $props();
	const total = $derived(outline.steps.length);
	const done = $derived(outline.current >= total);
	const here = $derived(done ? undefined : outline.steps[outline.current]);
	const left = $derived(outline.steps.slice(outline.current).reduce((n, s) => n + s.minutes, 0));
</script>

<section class="plan" aria-label="Lesson plan">
	<button type="button" class="bar" aria-expanded={open} onclick={() => (open = !open)}>
		<ListChecks size={14} aria-hidden="true" />
		{#if here}
			<span class="dx-label num">Step {outline.current + 1} of {total}</span>
			<span class="now"><Markdown text={here.title} inline /></span>
			<span class="dx-label num left">About {left} min left</span>
		{:else}
			<span class="now">Every step done</span>
			<span class="dx-label num left">{total} of {total}</span>
		{/if}
		<ChevronDown size={14} aria-hidden="true" style={open ? 'rotate: 180deg' : ''} />
	</button>
	{#if open}
		<ol>
			{#each outline.steps as s, i (i)}
				<li class:done={i < outline.current} class:current={i === outline.current} aria-current={i === outline.current ? 'step' : undefined}>
					<span class="mark num" aria-hidden="true">{#if i < outline.current}<Check size={12} />{:else}{i + 1}{/if}</span>
					<span class="what">
						<span class="title"><Markdown text={s.title} inline /></span>
						{#if s.objective}<span class="goal"><Markdown text={s.objective} inline /></span>{/if}
					</span>
					<span class="dx-label num">{s.minutes} min</span>
				</li>
			{/each}
		</ol>
	{/if}
</section>

<style>
	.plan {
		border-block-end: 1px solid var(--dx-line);
		background: var(--dx-sunk);
	}
	.bar {
		display: flex;
		align-items: center;
		gap: 10px;
		inline-size: 100%;
		min-block-size: var(--dx-tap);
		padding: 6px 14px;
		background: none;
		border: 0;
		color: var(--dx-ink-2);
		font: inherit;
		font-size: 13px;
		text-align: start;
		cursor: pointer;
	}
	.bar:hover {
		color: var(--dx-ink);
	}
	.bar > :global(svg) {
		flex: none;
		color: var(--dx-ink-3);
	}
	.now {
		flex: 1;
		min-inline-size: 0;
		overflow: hidden;
		text-overflow: ellipsis;
		white-space: nowrap;
		color: var(--dx-ink);
	}
	.left {
		white-space: nowrap;
	}
	ol {
		max-block-size: 33vh;
		overflow: auto;
		display: grid;
		gap: 2px;
		margin: 0;
		padding: 0 14px 10px;
		list-style: none;
	}
	li {
		display: grid;
		grid-template-columns: 20px minmax(0, 1fr) auto;
		align-items: baseline;
		gap: 10px;
		padding: 6px 0;
		border-block-start: 1px solid var(--dx-line);
		color: var(--dx-ink-3);
	}
	.mark {
		font-variant-numeric: tabular-nums;
		font-size: 11px;
		text-align: center;
	}
	.what {
		display: grid;
		gap: 2px;
		min-inline-size: 0;
	}
	.title {
		font-size: 13px;
	}
	.goal {
		font-size: 12px;
		color: var(--dx-ink-3);
	}
	.done .title {
		color: var(--dx-ink-2);
	}
	.done .mark {
		color: var(--dx-accent-ink);
	}
	.current .title {
		color: var(--dx-ink);
		font-weight: 600;
	}
	.current .mark {
		color: var(--dx-ground);
		background: var(--dx-accent-ink);
	}
</style>
