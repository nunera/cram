<script lang="ts">
	import Brain from '@lucide/svelte/icons/brain';
	import Wrench from '@lucide/svelte/icons/wrench';
	import ListChecks from '@lucide/svelte/icons/list-checks';
	import Info from '@lucide/svelte/icons/info';
	import Markdown from '#lib/components/Markdown.svelte';
	import type { ProgressKind, ProgressLine } from '#lib/api/bindings.ts';

	/**
	 * What the agent writing a quiz did, a quiet line each like the tutor's tool lines: its thinking, the material it
	 * read, how far through the questions it is, and what CRAM made of them. Each line carries the time since the
	 * quiz was asked for. New lines scroll into view unless the reader has scrolled up to read.
	 */
	let {
		lines,
		from,
		label = 'What the writer is doing',
		empty = ''
	}: { lines: ProgressLine[]; from: number; label?: string; empty?: string } = $props();

	const ICON: Record<ProgressKind, typeof Brain> = { thought: Brain, step: Wrench, count: ListChecks, note: Info };
	let box = $state<HTMLOListElement>();
	/** At the bottom: new lines keep it there. */
	let pinned = true;

	const clock = (ms: number) => {
		const s = Math.max(0, Math.floor(ms / 1000));
		return `${Math.floor(s / 60)}:${String(s % 60).padStart(2, '0')}`;
	};

	$effect(() => {
		void lines.length;
		void lines.at(-1)?.text;
		if (box && pinned) box.scrollTop = box.scrollHeight;
	});
</script>

<ol class="log" bind:this={box} role="log" aria-label={label} onscroll={() => box && (pinned = box.scrollHeight - box.scrollTop - box.clientHeight < 24)}>
	{#each lines as l, i (i)}
		{@const Icon = ICON[l.kind]}
		<li class={l.kind}>
			<Icon size={12} aria-hidden="true" />
			<span><Markdown text={l.text} inline /></span>
			<time class="dx-label num" datetime={new Date(l.at).toISOString()}>{clock(l.at - from)}</time>
		</li>
	{:else}
		{#if empty}<li class="none">{empty}</li>{/if}
	{/each}
</ol>

<style>
	.log {
		inline-size: 100%;
		max-block-size: min(320px, 45vh);
		overflow-y: auto;
		overscroll-behavior: contain;
		margin: 0;
		padding: 2px 0 2px 14px;
		list-style: none;
		display: grid;
		align-content: start;
		gap: 6px;
		border-inline-start: 1px solid var(--dx-line-3);
	}
	li {
		display: flex;
		align-items: baseline;
		gap: 8px;
		font-size: 12.5px;
		line-height: 1.4;
		color: var(--dx-ink-3);
	}
	li :global(svg) {
		flex: none;
		transform: translateY(1px);
	}
	li span {
		flex: 1;
		min-inline-size: 0;
		overflow-wrap: anywhere;
	}
	.thought span {
		font-style: italic;
	}
	.count,
	.note {
		color: var(--dx-ink-2);
	}
	time {
		flex: none;
	}
</style>
