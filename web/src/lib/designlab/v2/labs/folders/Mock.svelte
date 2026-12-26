<script lang="ts">
	import Ellipsis from '@lucide/svelte/icons/ellipsis';
	import Folder from '@lucide/svelte/icons/folder';
	import Pencil from '@lucide/svelte/icons/pencil';
	import X from '@lucide/svelte/icons/x';
	import { untrack } from 'svelte';

	/**
	 * Home with two course panes and a folder, drawn small with fake data. `q` is the question (renaming, or the moment
	 * a folder is made) and `k` the option. In the card it shows the interesting state; in "Look closer" it is live:
	 * click, double-click, press Enter or Esc.
	 */
	let { q, k }: { q: 'rename' | 'new'; k: string } = $props();

	const COURSES = [
		{ title: 'PHYS 206', subject: 'Newtonian mechanics', tone: 190 },
		{ title: 'ECEN 214', subject: 'Circuit theory', tone: 300 }
	];
	const INSIDE = [
		{ title: 'MATH 251', tone: 30 },
		{ title: 'MATH 253', tone: 55 }
	];

	// an option never changes its question or key: they only start the state below
	const { q: Q, k: K } = untrack(() => ({ q, k }));
	const asking = Q === 'new';
	let name = $state(asking ? 'MATH' : 'Math');
	let editing = $state(asking && (K === 'open' || K === 'tile'));
	let menu = $state(false);
	let draft = $state(asking ? 'MATH' : 'Math');
	// a folder opened over Home: where its title is the name, so the tile's own field stays out of the way
	let panel = $state((Q === 'rename' && K === 'inside') || (asking && K === 'open'));
	let field = $state<HTMLInputElement>();
	let barOpen = $state(K === 'bar');

	$effect(() => {
		if (editing && field) {
			draft = name;
			field.focus();
			queueMicrotask(() => field?.select());
		}
	});

	function save() {
		const v = draft.split(/\s+/).filter(Boolean).join(' ');
		if (v) name = v;
		editing = false;
		barOpen = false;
	}
	function key(e: KeyboardEvent) {
		if (e.key === 'Enter') save();
		else if (e.key === 'Escape') (editing = false), (barOpen = false);
	}
	const rename = () => ((menu = false), (editing = true));
	// the card is a picture: the folder is drawn as if pointed at, so the pencil shows
	const hot = Q === 'rename' && K === 'name';
</script>

{#snippet label()}
	{#if editing && !panel}
		<input bind:this={field} bind:value={draft} class="field" maxlength="60" aria-label="Folder name" onkeydown={key} onblur={save} />
	{:else if q === 'rename' && k === 'pencil'}
		<span class="nm">{name}</span>
		<button type="button" class="ico" aria-label="Rename" onclick={rename}><Pencil /></button>
	{:else if q === 'rename' && k === 'double'}
		<!-- svelte-ignore a11y_no_static_element_interactions -->
		<span class="nm" ondblclick={rename}>{name}</span>
	{:else if q === 'rename' && (k === 'menu' || k === 'inside')}
		<span class="nm">{name}</span>
	{:else}
		<button type="button" class="nm click" class:hot onclick={rename}>{name}<Pencil /></button>
	{/if}
{/snippet}

<div class="home">
	<div class="grid">
		{#each COURSES as c (c.title)}
			<div class="pane" style:--tone={`oklch(0.72 0.15 ${c.tone})`}>
				<span class="band"></span>
				<span class="ttl">{c.title}</span>
				<span class="sub">{c.subject}</span>
			</div>
		{/each}

		<div class="pane folder" class:on={asking && k !== 'quiet' && !panel}>
			<span class="band neutral"></span>
			<div class="head">
				<Folder class="fi" />
				{@render label()}
				{#if q === 'rename' && k === 'menu'}
					<span class="more">
						<button type="button" class="ico" aria-label="More" aria-expanded={menu} onclick={() => (menu = !menu)}><Ellipsis /></button>
						{#if menu}
							<span class="menu">
								<button type="button" onclick={rename}><Pencil />Rename</button>
								<button type="button" onclick={() => (menu = false)}>Ungroup</button>
							</span>
						{/if}
					</span>
				{/if}
			</div>
			<span class="sub">2 courses{#if q === 'rename' && k === 'double' && !editing} · double-click the name to rename{/if}</span>
			<div class="minis">
				{#each INSIDE as c (c.title)}
					<span class="mini" style:--tone={`oklch(0.72 0.15 ${c.tone})`}><i></i>{c.title}</span>
				{/each}
			</div>
			{#if q === 'new' && k === 'bar' && barOpen}
				<span class="bar">
					<input bind:value={draft} class="field small" aria-label="Folder name" onkeydown={key} />
					<button type="button" onclick={save}>Keep</button>
				</span>
			{/if}
		</div>
	</div>

	{#if panel}
		<div class="scrim">
			<div class="panel">
				<div class="phead">
					{#if editing}
						<input bind:this={field} bind:value={draft} class="field big" maxlength="60" aria-label="Folder name" onkeydown={key} onblur={save} />
					{:else}
						<button type="button" class="nm big click" class:hot={q === 'rename'} onclick={rename}>{name}<Pencil /></button>
					{/if}
					<button type="button" class="ico" aria-label="Close" onclick={() => (panel = false)}><X /></button>
				</div>
				<span class="sub">2 courses. Drag one out to take it out.</span>
				<div class="row">
					{#each INSIDE as c (c.title)}
						<div class="pane small" style:--tone={`oklch(0.72 0.15 ${c.tone})`}><span class="band"></span><span class="ttl">{c.title}</span></div>
					{/each}
				</div>
			</div>
		</div>
	{/if}
</div>

<style>
	.home {
		position: relative;
		box-sizing: border-box;
		block-size: 100%;
		padding: 28px;
		background: var(--dx-ground);
		color: var(--dx-ink);
		font-family: var(--dx-sans);
	}
	.home :global(*) {
		box-sizing: border-box;
	}
	.grid {
		display: grid;
		grid-template-columns: repeat(3, minmax(0, 1fr));
		gap: 8px;
	}
	.pane {
		position: relative;
		display: grid;
		align-content: start;
		gap: 8px;
		min-block-size: 190px;
		padding: 0 18px 16px;
		border: 1px solid var(--dx-line);
		background: var(--dx-glass);
	}
	.pane.small {
		min-block-size: 110px;
		inline-size: 240px;
	}
	.pane.folder.on {
		border-color: var(--dx-accent);
	}
	.band {
		display: block;
		block-size: 56px;
		margin: 0 -18px 10px;
		background-image: radial-gradient(circle, var(--tone) 40%, transparent 48%);
		background-size: 5px 5px;
		opacity: 0.85;
	}
	.band.neutral {
		--tone: var(--dx-ink-3);
		opacity: 0.5;
	}
	.ttl {
		font-family: var(--dx-pixel);
		font-size: 24px;
		line-height: 1.1;
	}
	.sub {
		color: var(--dx-ink-3);
		font-family: var(--dx-mono);
		font-size: 11px;
	}
	.head {
		display: flex;
		align-items: center;
		gap: 10px;
		min-inline-size: 0;
	}
	.head :global(.fi) {
		flex: none;
		inline-size: 18px;
		block-size: 18px;
		color: var(--dx-ink-3);
	}
	.nm {
		display: inline-flex;
		align-items: center;
		gap: 8px;
		padding: 2px 6px;
		margin-inline-start: -6px;
		border: 1px solid transparent;
		border-radius: var(--dx-r);
		background: none;
		color: var(--dx-ink);
		font: inherit;
		font-family: var(--dx-pixel);
		font-size: 24px;
		line-height: 1.1;
	}
	.nm.big {
		font-size: 26px;
	}
	.nm.click {
		cursor: text;
	}
	.nm :global(svg) {
		inline-size: 13px;
		block-size: 13px;
		color: var(--dx-ink-3);
		opacity: 0;
	}
	.nm.click:hover,
	.nm.hot {
		border-color: var(--dx-line-2);
	}
	.nm.click:hover :global(svg),
	.nm.hot :global(svg) {
		opacity: 1;
	}
	.ico {
		display: inline-grid;
		place-items: center;
		inline-size: 26px;
		block-size: 26px;
		border: 1px solid transparent;
		border-radius: var(--dx-r);
		background: none;
		color: var(--dx-ink-3);
		cursor: pointer;
	}
	.ico:hover {
		color: var(--dx-ink);
		border-color: var(--dx-line-2);
	}
	.ico :global(svg) {
		inline-size: 14px;
		block-size: 14px;
	}
	.field {
		min-inline-size: 0;
		inline-size: 100%;
		padding: 1px 6px;
		margin-inline-start: -6px;
		border: 1px solid var(--dx-accent);
		border-radius: var(--dx-r);
		background: var(--dx-sunk);
		color: var(--dx-ink);
		font-family: var(--dx-pixel);
		font-size: 24px;
		line-height: 1.1;
		outline: none;
	}
	.field.big {
		font-size: 26px;
	}
	.field.small {
		margin: 0;
		font-family: var(--dx-mono);
		font-size: 12px;
		padding: 4px 8px;
	}
	.more {
		position: relative;
		margin-inline-start: auto;
	}
	.menu {
		position: absolute;
		inset-block-start: 30px;
		inset-inline-end: 0;
		z-index: 3;
		display: grid;
		inline-size: max-content;
		padding: 4px;
		border: 1px solid var(--dx-line-2);
		background: var(--dx-pane-2);
	}
	.menu button {
		display: flex;
		align-items: center;
		gap: 8px;
		padding: 6px 10px;
		border: 0;
		background: none;
		color: var(--dx-ink);
		font: inherit;
		font-size: 13px;
		text-align: start;
		cursor: pointer;
	}
	.menu button :global(svg) {
		inline-size: 13px;
		block-size: 13px;
	}
	.minis {
		display: grid;
		grid-template-columns: 1fr 1fr;
		gap: 8px;
		margin-block-start: 6px;
	}
	.mini {
		display: grid;
		gap: 6px;
		padding: 7px 8px;
		border: 1px solid var(--dx-line-2);
		border-radius: var(--dx-r);
		font-family: var(--dx-pixel);
		font-size: 12px;
		color: var(--dx-ink-2);
	}
	.mini i {
		block-size: 8px;
		background-image: radial-gradient(circle, var(--tone) 38%, transparent 46%);
		background-size: 4px 4px;
	}
	.bar {
		position: absolute;
		inset-inline: 10px;
		inset-block-end: 10px;
		display: flex;
		gap: 6px;
		padding: 6px;
		border: 1px solid var(--dx-accent);
		background: var(--dx-pane-solid);
	}
	.bar button {
		padding: 0 10px;
		border: 1px solid var(--dx-line-2);
		border-radius: var(--dx-r);
		background: none;
		color: var(--dx-ink);
		font-family: var(--dx-mono);
		font-size: 12px;
		cursor: pointer;
	}
	.scrim {
		position: absolute;
		inset: 0;
		display: grid;
		place-items: center;
		background: color-mix(in oklch, var(--dx-ground) 82%, transparent);
	}
	.panel {
		display: grid;
		gap: 8px;
		inline-size: 640px;
		padding: 18px 20px 22px;
		border: 1px solid var(--dx-line-2);
		background: var(--dx-pane-2);
	}
	.phead {
		display: flex;
		align-items: center;
		justify-content: space-between;
		gap: 8px;
	}
	.row {
		display: flex;
		gap: 8px;
		margin-block-start: 8px;
	}
</style>
