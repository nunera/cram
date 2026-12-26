<script lang="ts">
	import Pencil from '@lucide/svelte/icons/pencil';
	import { tick } from 'svelte';

	/**
	 * A folder's name, which is also how it is renamed: click it (or focus it and press Enter) and it turns into a
	 * field with the name selected; Enter or leaving the field keeps what was typed, Esc keeps the old name. A name
	 * left blank or unchanged changes nothing. A pencil shows when the name is pointed at, so it reads as editable.
	 * `editing` opens it from outside too: a folder just made asks for its name straight away.
	 */
	let {
		name,
		onrename,
		editing = $bindable(false),
		size = 'tile'
	}: { name: string; onrename: (name: string) => unknown; editing?: boolean; size?: 'tile' | 'panel' } = $props();

	const MAX = 60;
	let field = $state<HTMLInputElement>();
	let draft = $state('');
	// Esc and Enter close the field before the blur they cause; this keeps that blur from committing twice
	let done = false;

	$effect(() => {
		if (!editing || !field) return;
		done = false;
		draft = name;
		const input = field;
		input.focus();
		// the field shows the name a moment after `draft` is set
		void tick().then(() => input.select());
	});

	function commit() {
		if (done) return;
		done = true;
		editing = false;
		const next = draft.split(/\s+/).filter(Boolean).join(' ');
		if (next && next !== name) void onrename(next);
	}
	function cancel() {
		done = true;
		editing = false;
	}
	function key(e: KeyboardEvent) {
		if (e.key === 'Enter') {
			e.preventDefault();
			commit();
		} else if (e.key === 'Escape') {
			// not the folder's own Esc (which closes it)
			e.stopPropagation();
			cancel();
		}
	}
</script>

{#if editing}
	<input
		bind:this={field}
		bind:value={draft}
		class="rename dx-input dx-pixel {size}"
		maxlength={MAX}
		aria-label="Folder name"
		spellcheck="false"
		autocomplete="off"
		onkeydown={key}
		onblur={commit}
		onpointerdown={(e) => e.stopPropagation()}
	/>
{:else}
	<button type="button" class="name dx-pixel {size}" title="Rename this folder" onclick={() => (editing = true)} onpointerdown={(e) => e.stopPropagation()}>
		<span class="text">{name}</span><Pencil aria-hidden="true" />
	</button>
{/if}

<style>
	.name {
		display: inline-flex;
		align-items: center;
		gap: 8px;
		min-inline-size: 0;
		max-inline-size: 100%;
		padding: 2px 6px;
		margin-inline-start: -6px;
		border: 1px solid transparent;
		border-radius: var(--dx-r);
		background: none;
		color: var(--dx-ink);
		/* buttons and fields do not inherit the pixel face from .dx-pixel */
		font-family: var(--dx-pixel);
		text-align: start;
		cursor: text;
		transition: border-color 140ms var(--dx-ease);
	}
	.name:hover,
	.name:focus-visible {
		border-color: var(--dx-line-2);
	}
	.text {
		overflow: hidden;
		text-overflow: ellipsis;
		white-space: nowrap;
	}
	.name > :global(svg) {
		flex: none;
		inline-size: 13px;
		block-size: 13px;
		color: var(--dx-ink-3);
		opacity: 0;
		transition: opacity 140ms var(--dx-ease);
	}
	.name:hover > :global(svg),
	.name:focus-visible > :global(svg) {
		opacity: 1;
	}
	/* a finger has no hover: the pencil stays */
	@media (hover: none) {
		.name > :global(svg) {
			opacity: 1;
		}
	}
	.rename {
		font-family: var(--dx-pixel);
		min-block-size: 0;
		padding: 1px 6px;
		margin-inline-start: -6px;
		border-color: var(--dx-accent);
		inline-size: 100%;
	}
	/* a course pane's own title size on its tile; the dx-title size in the open folder */
	.tile {
		font-size: 24px;
		line-height: 1.1;
	}
	.panel {
		font-size: 26px;
		line-height: 1.15;
	}
	.panel.name > :global(svg) {
		inline-size: 15px;
		block-size: 15px;
	}
</style>
