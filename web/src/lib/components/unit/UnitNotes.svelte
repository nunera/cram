<script lang="ts">
	import ReadAloud from '#lib/components/comfort/ReadAloud.svelte';
	import { comfort } from '#lib/comfort/comfort.svelte.ts';
	import { page } from '$app/state';
	import { flushSync, tick } from 'svelte';
	import Printer from '@lucide/svelte/icons/printer';
	import Button from '#lib/dx/Button.svelte';
	import Loader from '#lib/dx/Loader.svelte';
	import Segmented from '#lib/dx/Segmented.svelte';
	import Markdown from '#lib/components/Markdown.svelte';
	import { api } from '#lib/api/client.ts';
	import { message, type CourseStore } from '#lib/api/events.svelte.ts';
	import type { UnitNotes } from '#lib/api/bindings.ts';
	import { ui } from '#lib/ui.svelte.ts';
	import NotesBody from './NotesBody.svelte';
	import NotesPrint from './NotesPrint.svelte';
	import StudyNotes from './StudyNotes.svelte';
	import { coverage, parseNotes, type Form, type Notes } from './notes.ts';

	/**
	 * A unit's notes (`#notes`): written on demand from every page the unit cites and checked against them; read as
	 * Detailed, Summary or Interactive. While they are written the writer's latest line shows; a failure says why and
	 * keeps the notes written before. Got it / Shaky and highlights come with the notes (`StudyNotes`); Print puts the
	 * Detailed notes on paper with blanks (`NotesPrint`).
	 */
	let {
		store,
		unitId,
		notes,
		parsed,
		form = $bindable(),
		agentOff
	}: {
		store: CourseStore;
		unitId: string;
		notes: UnitNotes | undefined;
		/** The chosen form's notes, parsed (or why they don't parse); `null` when there are none. */
		parsed: { ok: true; notes: Notes } | { ok: false; error: string } | null;
		form: Form;
		agentOff: boolean;
	} = $props();

	const FORMS: { value: Form; label: string }[] = [
		{ value: 'detailed', label: 'Detailed' },
		{ value: 'summary', label: 'Summary' },
		{ value: 'interactive', label: 'Interactive' }
	];

	const writing = $derived(notes?.status === 'writing');
	const have = $derived(!!notes?.detailed);
	const check = $derived(notes?.check ?? null);
	const cov = $derived(check ? coverage(check) : null);
	const quotes = $derived(check && check.quotes ? `${check.quotesFound}/${check.quotes} quotes on their pages` : '');
	const last = $derived(notes?.progress.at(-1)?.text ?? 'Starting');

	// a clock for "2 min" while the writer works
	let now = $state(Date.now());
	$effect(() => {
		if (!writing) return;
		const t = setInterval(() => (now = Date.now()), 1000);
		return () => clearInterval(t);
	});
	const elapsed = $derived.by(() => {
		const s = Math.max(0, Math.round((now - (notes?.startedAt ?? now)) / 1000));
		return s < 60 ? `${s} s` : `${Math.floor(s / 60)} min`;
	});

	let starting = $state(false);
	async function write() {
		starting = true;
		try {
			const n = await api.writeNotes(unitId);
			const r = store.notesOf(unitId);
			r.value = n;
		} catch (err) {
			ui.say(`Couldn’t write the notes: ${message(err)}`);
		} finally {
			starting = false;
		}
	}

	// `#notes` (or a part's anchor) in the address: go there once the notes are on the page
	let box = $state<HTMLElement>();
	let readable = $state<HTMLElement>();
	let arrived = false;
	$effect(() => {
		const hash = page.url.hash.slice(1);
		if (arrived || !box || !notes || !hash || !(hash === 'notes' || hash.startsWith('notes-'))) return;
		arrived = true;
		void tick().then(() => document.getElementById(hash)?.scrollIntoView({ block: 'start' }));
	});

	// Print (or the browser's own print): the Detailed notes with blanks, alone on the paper
	let printing = $state(false);
	const printed = $derived.by(() => {
		if (!printing || !notes?.detailed) return null;
		const p = parseNotes(notes.detailed);
		return p.ok ? p.notes : null;
	});
	const unitTitle = $derived(store.graph.value?.units.find((u) => u.id === unitId)?.title ?? 'Notes');
</script>

<svelte:window onbeforeprint={() => have && flushSync(() => (printing = true))} onafterprint={() => (printing = false)} />
{#if printed}<NotesPrint notes={printed} title={unitTitle} courseId={store.id} />{/if}

<section id="notes" class="notes" aria-label="Notes" bind:this={box}>
	<div class="bar">
		<h2 class="dx-label">Notes</h2>
		{#if have}
			<Segmented options={FORMS} bind:value={form} label="Notes form" />
			{#if cov}
				<span class="cov dx-faint" title={check?.unchecked || undefined}>
					{cov.line}{quotes ? ` · ${quotes}` : ''}{check?.unchecked ? ' · no page checks' : ''}
				</span>
			{/if}
			<span class="end">
				{#if comfort.readAloud}<ReadAloud id={`notes:${unitId}:${form}`} target={() => readable} />{/if}
				<Button variant="quiet" title="The Detailed notes with the answers as blanks, listed on the last page" onclick={() => window.print()}>
					{#snippet icon()}<Printer />{/snippet}Print
				</Button>
				<Button variant="quiet" busy={starting} disabled={writing || agentOff} title={agentOff ? 'The agents are off' : 'Write them again from the pages'} onclick={write}>Rewrite</Button>
			</span>
		{/if}
	</div>

	{#if !notes}
		<p class="dx-faint small">Loading notes…</p>
	{:else}
		{#if writing}
			<div class="state" role="status">
				<Loader kind="scan" size={18} label="Writing notes" />
				<b>Writing notes</b>
				<span class="dx-faint">{comfort.calm ? 'usually 4–7 min' : `${elapsed} · usually 4–7 min`}</span>
				<span class="line dx-soft">{last}</span>
			</div>
		{:else if notes.status === 'failed'}
			<div class="state failed" role="alert">
				<span><b>The notes weren’t written.</b> {notes.error}</span>
				<Button disabled={agentOff} busy={starting} onclick={write}>Try again</Button>
			</div>
		{:else if notes.status === 'missing'}
			<div class="state">
				<Button disabled={agentOff} busy={starting} title={agentOff ? 'The agents are off' : undefined} onclick={write}>Generate notes</Button>
				<span class="dx-faint">From every page this unit cites · 4–7 min</span>
			</div>
		{/if}

		{#if have}
			{#if check?.unchecked}<p class="dx-faint small">No page checks: {check.unchecked}</p>{/if}
			{#if check?.misses.length}
				<details class="misses">
					<summary class="dx-faint">The checker still flags {check.misses.length} {check.misses.length === 1 ? 'thing' : 'things'}</summary>
					<ul>
						{#each check.misses as m, i (i)}<li><Markdown text={m} inline /></li>{/each}
					</ul>
				</details>
			{/if}
			<!-- what Read it to me reads; no box of its own -->
			<div class="readable" bind:this={readable}>
			{#if form === 'summary' && !notes.summary}
				<p class="dx-soft small">No Summary was written with these notes. Rewrite to try again.</p>
			{:else if parsed?.ok}
				<StudyNotes {unitId} notes={parsed.notes} {form} {agentOff}>
					{#snippet body(foot)}<NotesBody notes={parsed.notes} {form} courseId={store.id} {unitId} partFoot={foot} />{/snippet}
				</StudyNotes>
			{:else if parsed}
				<p class="dx-soft small">These notes don’t read as notes ({parsed.error}); here they are as written.</p>
				<Markdown text={form === 'summary' ? notes.summary : notes.detailed} />
			{/if}
			</div>
		{/if}
	{/if}
</section>

<style>
	.readable {
		display: contents;
	}
	.notes {
		display: grid;
		/* a wide formula or table scrolls in its own box; it never widens the notes past the page */
		grid-template-columns: minmax(0, 1fr);
		gap: 16px;
		scroll-margin-block-start: 16px;
	}
	.bar {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		gap: 10px 16px;
		padding-block-end: 12px;
		border-block-end: 1px solid var(--dx-line);
	}
	.cov {
		font: 12px var(--dx-mono);
	}
	.end {
		display: flex;
		align-items: center;
		gap: 4px;
		margin-inline-start: auto;
	}
	.state {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		gap: 8px 12px;
		font-size: 14px;
	}
	.state .line {
		flex-basis: 100%;
		font-size: 13px;
	}
	.failed {
		padding: 10px 14px;
		border: 1px dashed var(--dx-line-3);
	}
	.small {
		margin: 0;
		font-size: 13px;
	}
	.misses summary {
		cursor: pointer;
		font-size: 13px;
	}
	.misses ul {
		margin: 6px 0 0;
		padding-inline-start: 18px;
		font-size: 13px;
		color: var(--dx-ink-2);
	}
</style>
