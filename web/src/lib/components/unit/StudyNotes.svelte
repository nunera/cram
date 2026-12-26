<script lang="ts">
	import { page } from '$app/state';
	import { onDestroy, tick, type Snippet } from 'svelte';
	import { api } from '#lib/api/client.ts';
	import { message } from '#lib/api/events.svelte.ts';
	import type { NotesHighlight, NotesStudy, PartMark } from '#lib/api/bindings.ts';
	import { passage } from '#lib/passage.ts';
	import { ui } from '#lib/ui.svelte.ts';
	import type { Form, Notes, Part } from './notes.ts';
	import { anchorOf, firstShaky, placeHighlights, type Placed } from './study.ts';
	import { offsetAt, rangeOf, textMap } from './textmap.ts';

	/**
	 * The notes with what you add to them: Got it / Shaky closing each part (Shaky brings the unit back in the plan,
	 * before its next quiz), your highlights, and the words you crossed out (select words, Highlight or Cross out; click
	 * one to take it off). Both are found again by their words, so they outlive a rewrite; in the Detailed notes the
	 * highlights whose words are gone are listed under them. In any form, Ask tutor takes the words selected to a new
	 * tutor chat. `#shaky` in the address goes to the first shaky part, open. `body` draws the notes, with the marks as
	 * its `partFoot`.
	 */
	let {
		unitId,
		notes,
		form,
		agentOff,
		body
	}: { unitId: string; notes: Notes; form: Form; agentOff: boolean; body: Snippet<[Snippet<[Part, number]>]> } = $props();

	let study = $state<NotesStudy | null>(null);
	$effect(() => {
		// again after a rewrite: marks on parts that went are no longer listed
		void notes;
		api.notesStudy(unitId).then(
			(s) => (study = s),
			(e: unknown) => ui.say(`Couldn’t load your marks and highlights: ${message(e)}`)
		);
	});

	// ── Got it / Shaky ──
	const markOf = (part: string) => study?.marks.find((m) => m.part === part)?.mark ?? null;
	let saving = $state<string | null>(null);
	async function setMark(part: string, mark: PartMark | null) {
		saving = part;
		try {
			study = await api.markPart(unitId, { part, mark });
		} catch (e) {
			ui.say(`Couldn’t mark it: ${message(e)}`);
		} finally {
			saving = null;
		}
	}

	// `#shaky`: the first shaky part, once the marks are in. The address then names that part, so it is gone to as any
	// part's anchor is, opened first when it is folded (NotesBody); with none Shaky, the notes.
	let arrived = false;
	$effect(() => {
		if (arrived || !study || page.url.hash !== '#shaky') return;
		arrived = true;
		const id = firstShaky(notes, study.marks);
		void tick().then(() => (id ? location.replace(`#${id}`) : document.getElementById('notes')?.scrollIntoView({ block: 'start' })));
	});

	// ── highlights and crossed-out words ──
	const LIT = 'cram-notes';
	const OUT = 'cram-notes-out';
	const painting = typeof CSS !== 'undefined' && 'highlights' in CSS;
	let box = $state<HTMLElement>();
	let placed: Placed[] = [];
	let orphans = $state<NotesHighlight[]>([]);

	/** Finds them all in the notes as they read now and paints them (nothing on the page changes). */
	function paint() {
		if (!box || !study) return;
		const map = textMap(box);
		const found = placeHighlights(map.text, study.highlights);
		placed = form === 'summary' ? [] : found.placed;
		if (form === 'detailed') orphans = found.orphans;
		if (!painting) return;
		for (const name of [LIT, OUT]) {
			const ranges = placed.filter((p) => p.crossedOut === (name === OUT)).flatMap((p) => rangeOf(map, p.start, p.end) ?? []);
			CSS.highlights.set(name, new Highlight(...ranges));
		}
	}
	let frame = 0;
	const repaint = () => {
		cancelAnimationFrame(frame);
		frame = requestAnimationFrame(paint);
	};
	$effect(() => {
		void study?.highlights.length;
		void form;
		if (!box) return;
		repaint();
		// steps revealed, blocks opened: the text moved
		const watch = new MutationObserver(repaint);
		watch.observe(box, { childList: true, subtree: true, characterData: true });
		return () => watch.disconnect();
	});
	onDestroy(() => {
		cancelAnimationFrame(frame);
		if (painting) for (const name of [LIT, OUT]) CSS.highlights.delete(name);
	});

	/**
	 * The little bar over a selection (Highlight and Cross out, not in the Summary; Ask tutor), or over highlighted or
	 * crossed-out words clicked (take it off).
	 */
	let bar = $state<{ x: number; y: number; add: { start: number; end: number; text: string; range: Range } | null; under: Placed[] } | null>(null);
	const lit = $derived(bar?.under.filter((p) => !p.crossedOut) ?? []);
	const out = $derived(bar?.under.filter((p) => p.crossedOut) ?? []);
	let barWidth = $state(0);
	let barHeight = $state(0);
	/** its middle and foot, moved in from the window's edges as far as it takes to show all of it (a long selection starts above) */
	const barX = $derived(Math.max(barWidth / 2 + 8, Math.min(bar?.x ?? 0, innerWidth - barWidth / 2 - 8)));
	const barY = $derived(Math.max(barHeight + 14, bar?.y ?? 0));
	function selected() {
		const sel = getSelection();
		if (!box || !sel?.rangeCount) return (bar = null);
		const r = sel.getRangeAt(0);
		if (!box.contains(r.commonAncestorContainer)) return (bar = null);
		const map = textMap(box);
		const start = offsetAt(map, r.startContainer, r.startOffset);
		const end = offsetAt(map, r.endContainer, r.endOffset);
		const under = placed.filter((p) => (start === end ? p.start <= start && start < p.end : p.start < end && p.end > start));
		const add = start < end && map.text.slice(start, end).trim() ? { start, end, text: map.text, range: r.cloneRange() } : null;
		if (!add && !under.length) return (bar = null);
		const rect = add ? r.getBoundingClientRect() : (r.getClientRects()[0] ?? r.getBoundingClientRect());
		bar = { x: rect.left + rect.width / 2, y: rect.top, add, under };
	}
	async function highlight(crossedOut: boolean) {
		const a = bar?.add;
		bar = null;
		if (!a || !study) return;
		try {
			const h = await api.addHighlight(unitId, { ...anchorOf(a.text, a.start, a.end), crossedOut });
			study.highlights.push(h);
			getSelection()?.removeAllRanges();
		} catch (e) {
			ui.say(`Couldn’t ${crossedOut ? 'cross it out' : 'highlight it'}: ${message(e)}`);
		}
	}
	/** A new tutor chat beside the notes, with the passage on top and the cursor in its box; nothing runs until it is asked. */
	function askTutor() {
		const a = bar?.add;
		bar = null;
		if (!a) return;
		ui.dock.open({ draft: { role: 'tutor', unitIds: [unitId], excerpt: passage(a.range) }, focus: true });
		getSelection()?.removeAllRanges();
	}
	async function unhighlight(hs: { id: string }[]) {
		bar = null;
		try {
			for (const { id } of hs) study = await api.removeHighlight(unitId, id);
		} catch (e) {
			ui.say(`Couldn’t remove it: ${message(e)}`);
		}
	}
</script>

<svelte:document onscrollcapture={() => (bar = null)} />

{#snippet foot(p: Part)}
	{@const m = markOf(p.title)}
	<div class="marks" data-no-highlight aria-busy={saving === p.title || undefined}>
		<button type="button" class="mark" aria-pressed={m === 'got'} disabled={!study} onclick={() => setMark(p.title, m === 'got' ? null : 'got')}>Got it</button>
		<button
			type="button"
			class="mark shaky"
			aria-pressed={m === 'shaky'}
			disabled={!study}
			title="The plan brings this part back before the unit’s next quiz"
			onclick={() => setMark(p.title, m === 'shaky' ? null : 'shaky')}>Shaky</button
		>
	</div>
{/snippet}

<div class="study" bind:this={box} onpointerup={() => setTimeout(selected)} onkeyup={selected} role="presentation">
	{@render body(foot)}
</div>

{#if form === 'detailed' && orphans.length}
	<section class="gone" aria-label="Highlights no longer in the notes">
		<h3 class="dx-label">Highlights no longer in the notes</h3>
		<ul>
			{#each orphans as h (h.id)}
				<li><mark>{h.quote}</mark><button type="button" class="dx-link" onclick={() => unhighlight([h])}>Remove</button></li>
			{/each}
		</ul>
	</section>
{/if}

{#if bar}
	<div class="bar" bind:offsetWidth={barWidth} bind:offsetHeight={barHeight} style:left="{barX}px" style:top="{barY}px" role="toolbar" aria-label="Selection" tabindex="-1" onpointerdown={(e) => e.preventDefault()}>
		{#if bar.add}
			{#if form !== 'summary'}
				<button type="button" onclick={() => highlight(false)}>Highlight</button>
				<button type="button" onclick={() => highlight(true)}>Cross out</button>
			{/if}
			<button type="button" disabled={agentOff} title={agentOff ? 'The agents are off' : undefined} onclick={askTutor}>Ask tutor</button>
		{/if}
		{#if lit.length}<button type="button" onclick={() => unhighlight(lit)}>Remove highlight</button>{/if}
		{#if out.length}<button type="button" onclick={() => unhighlight(out)}>Take the line off</button>{/if}
	</div>
{/if}

<style>
	.study {
		display: contents;
	}
	:global(::highlight(cram-notes)) {
		background-color: oklch(0.85 0.15 90 / 0.32);
	}
	:global(::highlight(cram-notes-out)) {
		color: var(--dx-ink-3);
		text-decoration: line-through 1.5px;
	}
	.marks {
		display: flex;
		justify-content: flex-end;
		gap: 4px;
	}
	.mark {
		padding: 3px 10px;
		border: 1px solid var(--dx-line-2);
		border-radius: 3px;
		background: none;
		color: var(--dx-ink-3);
		font: 11px var(--dx-mono);
		cursor: pointer;
	}
	.mark:hover:not(:disabled) {
		border-color: var(--dx-line-3);
		color: var(--dx-ink-2);
	}
	.mark[aria-pressed='true'] {
		border-color: var(--dx-accent);
		color: var(--dx-ink);
		background: color-mix(in oklch, var(--dx-accent) 14%, transparent);
	}
	.mark.shaky[aria-pressed='true'] {
		border-color: var(--dx-a2);
		background: color-mix(in oklch, var(--dx-a2) 16%, transparent);
	}
	.gone {
		display: grid;
		gap: 6px;
		padding: 12px 14px;
		border: 1px dashed var(--dx-line-3);
	}
	.gone h3 {
		margin: 0;
	}
	.gone ul {
		display: grid;
		gap: 4px;
		margin: 0;
		padding: 0;
		list-style: none;
		font-size: 13px;
	}
	.gone li {
		display: flex;
		align-items: baseline;
		gap: 10px;
	}
	.gone mark {
		background: oklch(0.85 0.15 90 / 0.25);
		color: var(--dx-ink);
	}
	.gone button {
		font-size: 12px;
	}
	.bar {
		position: fixed;
		z-index: 30;
		display: flex;
		flex-wrap: wrap;
		gap: 2px;
		inline-size: max-content;
		max-inline-size: calc(100vw - 16px);
		padding: 3px;
		transform: translate(-50%, calc(-100% - 6px));
		border: 1px solid var(--dx-line-3);
		border-radius: 4px;
		background: var(--dx-pane-solid, var(--dx-pane));
	}
	.bar button {
		padding: 4px 10px;
		border: 0;
		border-radius: 3px;
		background: none;
		color: var(--dx-ink);
		font: 12px var(--dx-mono);
		cursor: pointer;
	}
	.bar button:hover {
		background: color-mix(in oklch, var(--dx-accent) 18%, transparent);
	}
	.bar button:disabled {
		opacity: 0.4;
		background: none;
		cursor: not-allowed;
	}
	@media (pointer: coarse) {
		.bar button {
			min-block-size: var(--dx-tap);
		}
	}
</style>
