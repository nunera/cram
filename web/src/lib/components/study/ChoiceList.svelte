<script lang="ts">
	import Check from '@lucide/svelte/icons/check';
	import Strikethrough from '@lucide/svelte/icons/strikethrough';
	import X from '@lucide/svelte/icons/x';
	import Markdown from '#lib/components/Markdown.svelte';
	import { crossOut, pickOne, toggleOne, type ChoiceMarks } from './crossout.ts';

	/**
	 * The choices of a multiple choice question, in our look: square rows, a key badge, faint dither on hover and the
	 * accent dither rising on the one picked. Before the reveal a click (or the parent's 1–9) picks, and can change;
	 * with `multi` it adds a pick or takes it back. The button at a row's end (or the parent's Shift 1–9) crosses that
	 * choice out, and takes the line off again.
	 * Once `revealed`, they stop taking clicks: the right one is solid in the right colour (purple) with a check, a
	 * wrong pick dashed in the wrong colour (orange) with a cross, and each says "Right answer" / "Your pick". Lines
	 * stay, except through the right answer: that one says it was crossed out.
	 */
	let {
		choices,
		marks = $bindable({ picks: [], out: [] }),
		multi = false,
		right = null,
		revealed = false,
		disabled = false,
		label = 'Choices',
		onpick
	}: {
		choices: string[];
		marks?: ChoiceMarks;
		multi?: boolean;
		right?: number | null;
		revealed?: boolean;
		disabled?: boolean;
		label?: string;
		onpick?: (i: number) => void;
	} = $props();

	function pick(i: number) {
		if (revealed || disabled) return;
		marks = multi ? toggleOne(marks, i) : pickOne(marks, i);
		onpick?.(i);
	}
</script>

{#if revealed}
	<ul class="choices" aria-label={label}>
		{#each choices as c, i (i)}
			{@const mine = marks.picks.includes(i)}
			{@const out = marks.out.includes(i)}
			<li class="row" class:right={right === i} class:mine class:missed={mine && right !== null && right !== i} class:out={out && right !== i}>
				<kbd class="key">{i < 9 ? i + 1 : String.fromCharCode(65 + i)}</kbd>
				<span class="text"><Markdown text={c} inline /></span>
				<span class="tags">
					{#if right === i && out}<span class="tag dx-label">Crossed out</span>{/if}
					{#if right === i}<span class="tag dx-label good"><Check size={13} aria-hidden="true" />Right answer</span>{/if}
					{#if mine}<span class="tag dx-label" class:bad={right !== null && right !== i}>{#if right !== null && right !== i}<X size={13} aria-hidden="true" />{/if}Your pick</span>{/if}
				</span>
			</li>
		{/each}
	</ul>
{:else}
	<div class="choices" role={multi ? 'group' : 'radiogroup'} aria-label={label}>
		{#each choices as c, i (i)}
			{@const on = marks.picks.includes(i)}
			{@const out = marks.out.includes(i)}
			<div class="choice">
				<button type="button" role={multi ? 'checkbox' : 'radio'} class="row dx-dith" class:on class:out aria-checked={on} {disabled} onclick={() => pick(i)}>
					<kbd class="key">{i < 9 ? i + 1 : String.fromCharCode(65 + i)}</kbd>
					<span class="text"><Markdown text={c} inline /></span>
				</button>
				<button
					type="button"
					class="cross"
					aria-pressed={out}
					aria-label="Cross out choice {i + 1}"
					title="{out ? 'Take the line off' : 'Cross it out'}{i < 9 ? ` (Shift ${i + 1})` : ''}"
					{disabled}
					onclick={() => (marks = crossOut(marks, i))}><Strikethrough size={16} aria-hidden="true" /></button
				>
			</div>
		{/each}
	</div>
{/if}

<style>
	.choices {
		display: grid;
		gap: 4px;
		margin: 0;
		padding: 0;
		list-style: none;
	}
	.row {
		position: relative;
		isolation: isolate;
		display: flex;
		align-items: center;
		gap: 12px;
		min-block-size: var(--dx-tap);
		padding: 8px 12px;
		border: 1px solid var(--dx-line-2);
		border-radius: var(--dx-r);
		background: var(--dx-sunk);
		color: var(--dx-ink);
		font: inherit;
		font-size: 15px;
		text-align: start;
	}
	.choice {
		position: relative;
		display: grid;
	}
	/* its end is left to the cross-out button */
	button.row {
		padding-inline-end: var(--dx-tap);
		cursor: pointer;
	}
	button.row:hover {
		border-color: var(--dx-line-3);
	}
	button.row.on {
		border-color: var(--dx-accent);
	}
	button.row:disabled {
		cursor: default;
		opacity: 0.6;
	}
	.key {
		flex: none;
		display: inline-grid;
		place-items: center;
		min-inline-size: 22px;
		block-size: 22px;
		border: 1px solid var(--dx-line-3);
		border-radius: var(--dx-r-sm);
		font-family: var(--dx-mono);
		font-size: 11px;
		color: var(--dx-ink-2);
		background: var(--dx-pane-solid);
	}
	.on .key {
		border-color: var(--dx-accent);
		color: var(--dx-ink);
	}
	.cross {
		position: absolute;
		inset-block: 0;
		inset-inline-end: 0;
		z-index: 1;
		display: grid;
		place-items: center;
		inline-size: var(--dx-tap);
		padding: 0;
		border: 0;
		background: none;
		color: var(--dx-ink-3);
		cursor: pointer;
	}
	.cross:hover,
	.cross[aria-pressed='true'] {
		color: var(--dx-ink);
	}
	.cross:disabled {
		opacity: 0.6;
		cursor: default;
	}
	.out .key {
		opacity: 0.6;
	}
	.out .text {
		color: var(--dx-ink-3);
		text-decoration: line-through 1.5px var(--dx-ink-2);
	}
	/* maths is set in boxes a text line doesn't cross: one line behind the whole formula, just above its minus signs
	   and fraction bars so they still read */
	.out .text :global(.katex-html) {
		background: linear-gradient(var(--dx-ink-2), var(--dx-ink-2)) 0 47% / 100% 1.5px no-repeat;
	}
	.text {
		flex: 1;
		min-inline-size: 0;
	}
	/* writers put figures in the prompt (the server refuses one in a choice); one that got here anyway is a small
	   still picture: a click on it picks the row, and it has no slider or readout of its own */
	.text :global(.fig) {
		max-inline-size: 280px;
		margin: 6px 0 0;
		pointer-events: none;
	}
	.text :global(.fig .slide) {
		display: none;
	}
	li.row {
		color: var(--dx-ink-3);
	}
	li.row.right {
		color: var(--dx-ink);
		border-color: var(--dx-right);
		background: color-mix(in oklab, var(--dx-right) 16%, var(--dx-sunk));
	}
	li.row.right .key {
		border-color: var(--dx-right);
		color: var(--dx-ink);
	}
	li.row.mine {
		color: var(--dx-ink-2);
	}
	li.row.missed {
		border-style: dashed;
		border-color: var(--dx-wrong);
		background: color-mix(in oklab, var(--dx-wrong) 10%, var(--dx-sunk));
	}
	li.row.missed .key {
		border-style: dashed;
		border-color: var(--dx-wrong);
	}
	.tags {
		display: flex;
		gap: 8px;
		margin-inline-start: auto;
	}
	.tag {
		display: inline-flex;
		align-items: center;
		gap: 4px;
		white-space: nowrap;
	}
	.tag.good {
		color: var(--dx-right-ink);
	}
	.tag.bad {
		color: var(--dx-wrong-ink);
	}
</style>
