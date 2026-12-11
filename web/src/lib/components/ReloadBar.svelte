<script lang="ts">
	import { untrack } from 'svelte';
	import X from '@lucide/svelte/icons/x';
	import Button from '#lib/dx/Button.svelte';
	import DitherFill from '#lib/dx/DitherFill.svelte';
	import { dissolve } from '#lib/dx/dither.ts';
	import { ink } from '#lib/dx/theme.svelte.ts';
	import { build } from '#lib/build.svelte.ts';
	import { ui } from '#lib/ui.svelte.ts';

	/**
	 * Top centre of every screen, when a newer CRAM is running than this tab loaded (build.svelte.ts): Reload, or
	 * Escape and × to hide it until the next update. Escape goes to an open sheet or the palette first, and to a field
	 * being typed in.
	 */
	$effect(() => untrack(() => build.start()));

	const typing = (t: EventTarget | null) => t instanceof HTMLElement && (/^(INPUT|TEXTAREA|SELECT)$/.test(t.tagName) || t.isContentEditable);

	function key(e: KeyboardEvent) {
		if (e.key !== 'Escape' || !build.newer || e.defaultPrevented || ui.palette || typing(e.target)) return;
		if (document.querySelector('[aria-modal="true"]')) return;
		e.preventDefault();
		e.stopPropagation();
		build.dismiss();
	}
</script>

<svelte:window onkeydowncapture={key} />

{#if build.newer}
	<div class="bar dx-pane dx-raised" role="status" transition:dissolve={{ duration: 180 }}>
		<span class="dot" aria-hidden="true"><DitherFill ramp="flat" from={0.6} to={0.6} cell={2} fill={1} colors={[ink.accent]} /></span>
		<span class="text">CRAM was updated</span>
		<Button variant="primary" onclick={() => location.reload()}>Reload</Button>
		<button type="button" class="dx-icon" aria-label="Hide until the next update" title="Hide (Esc)" onclick={() => build.dismiss()}><X /></button>
	</div>
{/if}

<style>
	.bar {
		position: fixed;
		z-index: 95;
		inset-block-start: 8px;
		inset-inline: 0;
		margin-inline: auto;
		inline-size: max-content;
		max-inline-size: calc(100% - 24px);
		display: flex;
		align-items: center;
		gap: 10px;
		padding: 4px 4px 4px 14px;
		font-size: 13.5px;
	}
	.dot {
		position: relative;
		flex: none;
		inline-size: 10px;
		block-size: 10px;
	}
	.text {
		min-inline-size: 0;
		color: var(--dx-ink);
	}
</style>
