<script lang="ts">
	import DitherFill from './DitherFill.svelte';
	import { accentHere } from './theme.svelte.ts';

	/**
	 * A dithered level bar: dense up to `value`, a sparse tail past it. `mark` draws a hairline (the target). The
	 * bar is presentational; `label` gives it words for assistive tech.
	 */
	let {
		value,
		mark,
		height = 8,
		label
	}: { value: number; mark?: number; height?: number; label: string } = $props();

	const v = $derived(Math.max(0, Math.min(1, value)));
	/** the accent here: a course pane's own look on Home, else the app's */
	const accent = accentHere();
</script>

<div class="meter" role="meter" aria-label={label} aria-valuemin={0} aria-valuemax={100} aria-valuenow={Math.round(v * 100)} style:height={`${height}px`}>
	<div class="fill" style:inline-size={`${v * 100}%`}>
		<DitherFill ramp="left" from={0.55} to={1} cell={2} colors={[accent()]} />
	</div>
	{#if mark !== undefined}<span class="mark" style:inset-inline-start={`${Math.max(0, Math.min(1, mark)) * 100}%`}></span>{/if}
</div>

<style>
	.meter {
		position: relative;
		inline-size: 100%;
		background: var(--dx-sunk);
		border: 1px solid var(--dx-line);
	}
	.fill {
		position: absolute;
		inset-block: 0;
		inset-inline-start: 0;
		transition: inline-size 300ms var(--dx-ease);
	}
	.mark {
		position: absolute;
		inset-block: -3px;
		inline-size: 1px;
		background: var(--dx-ink-2);
	}
</style>
