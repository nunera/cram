<script lang="ts" module>
	import Check from '@lucide/svelte/icons/check';

	/** A lucide icon. */
	export type Icon = typeof Check;
	/** One row of a unit menu: a step, or a switch (`checked`); `off` greys it out and says why; `rule` draws a line above it. */
	export type MenuItem = { key: string; label: string; about?: string; icon: Icon; run: () => void; off?: string; checked?: boolean; rule?: boolean; warn?: boolean };
</script>

<script lang="ts">
	import ChevronDown from '@lucide/svelte/icons/chevron-down';
	import { dissolve } from '#lib/dx/dither.ts';

	/**
	 * A quiet button that opens a list of steps under it: the unit page's More. Arrow keys move through the
	 * rows, Esc or a click away closes it and focus goes back to the button.
	 */
	let { label, icon: Glyph, items }: { label: string; icon: Icon; items: MenuItem[] } = $props();

	let open = $state(false);
	let button = $state<HTMLButtonElement>();
	let list = $state<HTMLElement>();
	const id = $props.id();

	const rows = () => [...(list?.querySelectorAll<HTMLButtonElement>('[role^="menuitem"]:not(:disabled)') ?? [])];
	function close(focus = true) {
		open = false;
		if (focus) button?.focus();
	}
	function pick(it: MenuItem) {
		close(false);
		it.run();
	}
	$effect(() => {
		if (!open) return;
		rows()[0]?.focus();
		const away = (e: PointerEvent) => {
			if (!list?.contains(e.target as Node) && !button?.contains(e.target as Node)) close(false);
		};
		addEventListener('pointerdown', away);
		return () => removeEventListener('pointerdown', away);
	});
	function key(e: KeyboardEvent) {
		const all = rows();
		const at = all.indexOf(document.activeElement as HTMLButtonElement);
		const to = { ArrowDown: at + 1, ArrowUp: at - 1, Home: 0, End: all.length - 1 }[e.key];
		if (e.key === 'Escape') close();
		else if (e.key === 'Tab') close(false);
		else if (to !== undefined) all[(to + all.length) % all.length]?.focus();
		else return;
		if (e.key !== 'Tab') e.preventDefault();
	}
</script>

<div class="menu">
	<button
		bind:this={button}
		type="button"
		class="opener dx-dith"
		aria-haspopup="menu"
		aria-expanded={open}
		aria-controls={open ? id : undefined}
		onclick={() => (open = !open)}
		onkeydown={(e) => {
			if (e.key === 'ArrowDown' && !open) {
				e.preventDefault();
				open = true;
			}
		}}><Glyph aria-hidden="true" />{label}<ChevronDown class="chev" aria-hidden="true" /></button
	>
	{#if open}
		<!-- svelte-ignore a11y_interactive_supports_focus -->
		<div bind:this={list} {id} class="list dx-pane dx-raised" role="menu" aria-label={label} tabindex="-1" onkeydown={key} transition:dissolve={{ duration: 120 }}>
			{#each items as it (it.key)}
				{#if it.rule}<hr />{/if}
				<button
					type="button"
					role={it.checked === undefined ? 'menuitem' : 'menuitemcheckbox'}
					aria-checked={it.checked}
					class="row dx-dith"
					class:warn={it.warn}
					disabled={!!it.off}
					onclick={() => pick(it)}
				>
					<it.icon aria-hidden="true" />
					<span class="name">{it.label}</span>
					{#if it.checked}<Check class="tick" aria-hidden="true" />{/if}
					{#if it.off ?? it.about}<span class="about">{it.off ?? it.about}</span>{/if}
				</button>
			{/each}
		</div>
	{/if}
</div>

<style>
	.menu {
		position: relative;
	}
	.opener {
		display: inline-flex;
		align-items: center;
		gap: 6px;
		min-block-size: var(--dx-tap);
		padding: 0 8px 0 10px;
		border: 1px solid var(--dx-line);
		border-radius: var(--dx-r);
		background: none;
		font-family: var(--dx-mono);
		font-size: 12px;
		color: var(--dx-ink-2);
		cursor: pointer;
	}
	.opener:hover,
	.opener[aria-expanded='true'] {
		color: var(--dx-ink);
		border-color: var(--dx-line-2);
	}
	.opener > :global(svg) {
		inline-size: 14px;
		block-size: 14px;
	}
	.opener > :global(.chev) {
		inline-size: 12px;
		block-size: 12px;
		color: var(--dx-ink-3);
	}
	.list {
		position: absolute;
		z-index: 10;
		inset-block-start: calc(100% + 4px);
		inset-inline-end: 0;
		inline-size: max-content;
		min-inline-size: 240px;
		max-inline-size: min(340px, calc(100vw - 24px));
		display: grid;
		padding: 4px;
		outline: none;
	}
	hr {
		margin: 4px 0;
		border: 0;
		border-block-start: 1px solid var(--dx-line);
	}
	.row {
		display: grid;
		grid-template-columns: 16px minmax(0, 1fr) auto;
		column-gap: 10px;
		align-items: center;
		padding: 7px 10px;
		border: 0;
		border-radius: var(--dx-r);
		background: none;
		text-align: start;
		cursor: pointer;
	}
	.row > :global(svg:first-child) {
		inline-size: 14px;
		block-size: 14px;
		color: var(--dx-ink-3);
	}
	.row:hover > :global(svg:first-child),
	.row:focus-visible > :global(svg:first-child) {
		color: var(--dx-accent-ink);
	}
	.name {
		font-size: 13.5px;
		color: var(--dx-ink);
	}
	.row > :global(.tick) {
		inline-size: 13px;
		block-size: 13px;
		color: var(--dx-accent-ink);
	}
	.about {
		grid-column: 2 / -1;
		font-size: 12px;
		color: var(--dx-ink-3);
	}
	.row.warn .name {
		color: var(--dx-a2);
	}
	.row:disabled {
		cursor: not-allowed;
	}
	.row:disabled .name {
		color: var(--dx-ink-3);
	}
	@media (pointer: coarse) {
		.row {
			min-block-size: 44px;
		}
	}
</style>
