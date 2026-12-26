<script lang="ts">
	import type { Snippet } from 'svelte';
	import Markdown from '#lib/components/Markdown.svelte';

	/**
	 * The passage a chat was opened on, on top of it: a few lines tall until asked for, so the chat starts near its
	 * first message. `children`: where it is from.
	 */
	let { text, children }: { text: string; children?: Snippet } = $props();

	let open = $state(false);
	let el = $state<HTMLElement>();
	let clipped = $state(false);
	$effect(() => {
		const box = el;
		if (!box) return;
		const ro = new ResizeObserver(() => (clipped = open || box.scrollHeight > box.clientHeight + 1));
		ro.observe(box);
		return () => ro.disconnect();
	});
</script>

<blockquote>
	<div class="excerpt" class:open class:clipped={clipped && !open} bind:this={el}><Markdown {text} /></div>
	{#if clipped}<button type="button" class="more dx-link" onclick={() => (open = !open)} aria-expanded={open}>{open ? 'Show less' : 'Show all'}</button>{/if}
	{@render children?.()}
</blockquote>

<style>
	blockquote {
		margin: 0;
		padding: 10px 16px;
		border-inline-start: 3px solid var(--dx-chat);
		background: var(--dx-sunk);
		font-style: italic;
		color: var(--dx-ink-2);
		display: grid;
		gap: 4px;
	}
	.excerpt {
		max-block-size: 4.6lh;
		overflow: hidden;
	}
	.excerpt.clipped {
		mask-image: linear-gradient(to bottom, #000 55%, transparent);
	}
	.excerpt.open {
		max-block-size: none;
		mask-image: none;
	}
	.excerpt :global(:is(p, ul, ol, h1, h2, h3, h4, pre)) {
		margin: 0 0 4px;
		font-size: inherit;
	}
	.more {
		justify-self: start;
		font-size: 12px;
		font-style: normal;
	}
</style>
