<script lang="ts">
	import { tick } from 'svelte';
	import { goto } from '$app/navigation';
	import Flag from '@lucide/svelte/icons/flag';
	import Button from '#lib/dx/Button.svelte';
	import type { CourseStore } from '#lib/api/events.svelte.ts';
	import { learnWithTutor, newQuiz, nextUnit } from '#lib/actions.ts';
	import { unitHref } from '#lib/components/unit/unit.ts';
	import { reducedMotion } from '#lib/dx/dither.ts';
	import { chapterTitle } from '#lib/format.ts';
	import { BAND_LABEL, bandMask } from './band.ts';
	import { roadmap, rows, type RoadStop } from './roadmap.ts';

	/**
	 * The exam as a road of topics: every unit in course order, a checkpoint closing each chapter, each stop in its
	 * readiness band (solid strong, dotted shaky, outline not started), the road solid out of every started stop, you on the unit the plan is on now. Every stop is
	 * a button; picking one opens its actions below the road. Arrow keys walk the road, Esc closes the panel.
	 * The rest of the props set its size; left out, it is at its smallest. As many stops go to a row as fit.
	 */
	let {
		store,
		stopSize = 28,
		labelSize = 12,
		rowGap = 46
	}: {
		store: CourseStore;
		/** a stop's side, px */
		stopSize?: number;
		/** a stop's name, px */
		labelSize?: number;
		/** room from a two-line name down to the next row's chapter title or you marker, px */
		rowGap?: number;
	} = $props();
	/** the picked stop's index, -1 for none */
	let picked = $state(-1);
	const g = $derived(store.graph.value!);

	const bands = $derived(new Map(g.readiness.units.map((u) => [u.unitId, u.band])));
	const onExam = $derived(new Set(g.readiness.units.map((u) => u.unitId)));
	const road = $derived(roadmap(g.units, bands, nextUnit(store), onExam));
	const all = $derived(road.stops);
	const you = $derived(road.you);

	/** a stop's slot across, the room its name wraps in (112 at the smallest size) */
	const slotW = $derived(Math.max(112, Math.round(labelSize * 9.3), stopSize + 48));
	const PAD = $derived(slotW / 2);
	/** a row holds the stop, two lines of name under it, 28 above it for a chapter title or the you marker, then the gap */
	const ROW = $derived(stopSize + labelSize * 2.5 + 28 + rowGap);
	const TOP = $derived(44 + (stopSize - 28) / 2);
	let width = $state(1000);
	const per = $derived(Math.max(2, Math.min(9, Math.floor((width - 2 * PAD) / (slotW + 28)) + 1)));
	const firstOfChapter = (i: number) => i === 0 || all[i - 1].kind === 'checkpoint';
	/** left to right, then right to left */
	const slots = $derived(rows(all.length, per));
	const lastRow = $derived(slots.length ? slots[slots.length - 1].row : 0);
	/** room between two stops in a row, which a chapter label may not overrun into the next stop's you marker */
	const gap = $derived((width - 2 * PAD) / (per - 1));
	const x = (col: number) => PAD + col * gap;
	const y = (row: number) => TOP + row * ROW;
	const height = $derived(TOP + lastRow * ROW + 70 + (stopSize - 28) / 2 + (labelSize - 12) * 2.5);

	/**
	 * The road from stop `i` to `i + 1`: straight along a row, else on to the row's end, a half circle round it into
	 * the next row, and along to the stop.
	 */
	function seg(i: number): string {
		const p = slots[i];
		const c = slots[i + 1];
		const d = `M ${x(p.col)} ${y(p.row)}`;
		if (c.row === p.row) return `${d} L ${x(c.col)} ${y(c.row)}`;
		const end = p.row % 2 ? 0 : per - 1;
		const sweep = end ? 1 : 0;
		return `${d} L ${x(end)} ${y(p.row)} A ${ROW / 2} ${ROW / 2} 0 0 ${sweep} ${x(end)} ${y(c.row)} L ${x(c.col)} ${y(c.row)}`;
	}
	/** chapter index of each stop, so alternate chapters wear alternate stretches of road */
	const chapterNo = $derived.by(() => {
		let n = 0;
		return all.map((s, i) => (i > 0 && all[i - 1].kind === 'checkpoint' ? ++n : n));
	});

	const stop = $derived<RoadStop | undefined>(all[picked]);
	let buttons = $state<HTMLButtonElement[]>([]);
	let detail = $state<HTMLElement>();
	async function pick(i: number) {
		picked = picked === i ? -1 : i;
		await tick();
		if (picked >= 0) detail?.scrollIntoView({ block: 'nearest', behavior: reducedMotion() ? 'auto' : 'smooth' });
	}
	function key(e: KeyboardEvent, i: number) {
		const step = e.key === 'ArrowRight' || e.key === 'ArrowDown' ? 1 : e.key === 'ArrowLeft' || e.key === 'ArrowUp' ? -1 : 0;
		if (step) {
			e.preventDefault();
			const j = Math.max(0, Math.min(all.length - 1, i + step));
			buttons[j]?.focus();
			if (picked >= 0) picked = j;
		} else if (e.key === 'Escape' && picked >= 0) {
			e.preventDefault();
			picked = -1;
		}
	}
	function closeKey(e: KeyboardEvent) {
		if (e.key === 'Escape' && picked >= 0) {
			const back = picked;
			picked = -1;
			buttons[back]?.focus();
		}
	}
	const titleOf = $derived(new Map(g.units.map((u) => [u.id, u.title])));
	const chapterName = (c: string) => (c ? chapterTitle(c) : 'Other units');
</script>

<!-- svelte-ignore a11y_no_static_element_interactions -->
<div class="topics" onkeydown={closeKey}>
	{#if !all.length}
		<p class="dx-hint">No units on the exam yet.</p>
	{:else}
		<div
			class="road"
			class:big={stopSize !== 28 || labelSize !== 12}
			bind:clientWidth={width}
			style:block-size={`${height}px`}
			style:--stop={`${stopSize}px`}
			style:--label={`${labelSize}px`}
			style:--slot={`${slotW}px`}
		>
			<svg {width} {height} aria-hidden="true">
				{#each all.slice(0, -1) as _, i (i)}
					<path class="seg" class:odd={chapterNo[i + 1] % 2 === 1} class:solid={road.solid[i]} d={seg(i)} />
				{/each}
			</svg>
			<ul class="stops" aria-label="Exam roadmap, a stop per topic">
				{#each all as s, i (s.kind === 'unit' ? s.unitId : `cp:${s.chapter}`)}
					{@const at = slots[i]}
					<li style:inset-inline-start={`${x(at.col)}px`} style:inset-block-start={`${y(at.row)}px`}>
						{#if firstOfChapter(i)}<span class="chapter dx-label" class:odd={chapterNo[i] % 2 === 1} style:max-inline-size={`${at.col === per - 1 ? slotW : Math.min((180 * slotW) / 112, gap - 16)}px`} title={chapterName(s.chapter)}>{chapterName(s.chapter)}</span>{/if}
						<button
							type="button"
							class="stop dx-dith {s.state}"
							class:cp={s.kind === 'checkpoint'}
							class:you={i === you}
							class:first={at.col === 0}
							class:last={at.col === per - 1}
							aria-pressed={picked === i}
							aria-label={`${s.title}, ${BAND_LABEL[s.state]}${i === you ? ', you are here' : ''}`}
							bind:this={buttons[i]}
							onclick={() => pick(i)}
							onkeydown={(e) => key(e, i)}
						>
							{#if i === you}<span class="me dx-label">you</span>{/if}
							<span class="node">
								{#if s.kind === 'checkpoint'}<Flag aria-hidden="true" />{:else}<i class="fill" style:mask={bandMask(s.state)}></i>{/if}
							</span>
							<span class="name">{s.kind === 'checkpoint' ? 'Checkpoint' : s.title}</span>
							<span class="tip" role="tooltip">{s.title} · {BAND_LABEL[s.state]}</span>
						</button>
					</li>
				{/each}
			</ul>
		</div>

		{#if stop}
			<section class="detail" aria-live="polite" bind:this={detail}>
				<header>
					<span class="t">{stop.title}</span>
					<span class="dx-label"><i class="sw {stop.state}" style:mask={bandMask(stop.state)}></i>{BAND_LABEL[stop.state]}</span>
				</header>
				{#if stop.kind === 'unit'}
					{@const id = stop.unitId}
					<div class="acts">
						<Button variant="primary" onclick={() => void learnWithTutor(store, id)}>Learn</Button>
						<Button onclick={() => newQuiz(store, 'checkpoint', [id])}>Quiz</Button>
						<Button onclick={() => void goto(unitHref(g.course.id, id))}>Open</Button>
					</div>
				{:else}
					{@const ids = stop.unitIds}
					<ul class="units">
						{#each ids as id (id)}
							{@const j = all.findIndex((s) => s.kind === 'unit' && s.unitId === id)}
							<li>
								<button type="button" class="member dx-dith" onclick={() => pick(j)}>
									<i class="sw {bands.get(id) ?? 'notStarted'}" style:mask={bandMask(bands.get(id) ?? 'notStarted')}></i>
									<span>{titleOf.get(id)}</span>
								</button>
							</li>
						{/each}
					</ul>
					<div class="acts">
						<Button variant="primary" onclick={() => newQuiz(store, 'checkpoint', ids)}>Take it</Button>
						<Button onclick={() => newQuiz(store, 'practice', ids)}>Practice</Button>
					</div>
				{/if}
			</section>
		{/if}
	{/if}
</div>

<style>
	.topics {
		display: grid;
		gap: 12px;
	}
	.road {
		position: relative;
		min-inline-size: 0;
	}
	svg {
		position: absolute;
		inset: 0;
		overflow: visible;
	}
	.seg {
		fill: none;
		stroke: var(--dx-line-3);
		stroke-width: 2;
		stroke-dasharray: 4 6;
		stroke-linecap: round;
	}
	.seg.odd {
		stroke: var(--dx-ink-3);
	}
	.seg.solid {
		stroke: var(--dx-accent);
		stroke-width: 3;
		stroke-dasharray: none;
	}
	.stops {
		list-style: none;
		margin: 0;
		padding: 0;
	}
	.stops li {
		position: absolute;
		inline-size: var(--slot, 112px);
		transform: translate(-50%, calc(var(--stop, 28px) / -2));
		display: grid;
		justify-items: center;
	}
	.big .chapter {
		/* a chapter title a little under its stops' names, never under 12px so a small road stays readable */
		font-size: max(12px, calc(var(--label) * 0.86));
	}
	.chapter {
		position: absolute;
		inset-inline-start: 0;
		justify-self: start;
		inset-block-end: calc(100% + 2px);
		overflow: hidden;
		white-space: nowrap;
		text-overflow: ellipsis;
		color: var(--dx-ink-2);
	}
	.chapter.odd {
		color: var(--dx-ink-3);
	}
	.stop {
		position: relative;
		display: grid;
		justify-items: center;
		gap: 4px;
		inline-size: 100%;
		padding: 0 2px 4px;
		border: 0;
		border-radius: var(--dx-r);
		background: none;
		color: var(--dx-ink-2);
		cursor: pointer;
		text-align: center;
	}
	.node {
		display: grid;
		place-items: center;
		inline-size: var(--stop, 28px);
		block-size: var(--stop, 28px);
		border: 1px solid var(--dx-line-3);
		border-radius: var(--dx-r-sm);
		background: var(--dx-pane-solid);
		color: var(--dx-ink-2);
	}
	.fill {
		inline-size: 100%;
		block-size: 100%;
		background: var(--dx-accent);
	}
	.notStarted .fill {
		background: none;
	}
	.strong .node,
	.shaky .node {
		border-color: var(--dx-accent);
	}
	.shaky .node {
		border-style: dotted;
	}
	.cp .node {
		color: var(--dx-accent-ink);
	}
	.cp.notStarted .node {
		color: var(--dx-ink-3);
	}
	.node :global(svg) {
		inline-size: calc(var(--stop, 28px) * 0.54);
		block-size: calc(var(--stop, 28px) * 0.54);
	}
	.you .node {
		outline: 2px solid var(--dx-ink);
		outline-offset: 3px;
	}
	[aria-pressed='true'] .node {
		box-shadow: 0 0 0 6px var(--dx-sunk);
	}
	.me {
		position: absolute;
		inset-block-start: -20px;
		color: var(--dx-ink);
	}
	.name {
		font-size: var(--label, 12px);
		line-height: 1.25;
		color: var(--dx-ink);
		display: -webkit-box;
		-webkit-line-clamp: 2;
		line-clamp: 2;
		-webkit-box-orient: vertical;
		overflow: hidden;
	}
	.cp .name {
		color: var(--dx-ink-2);
	}
	.you .name {
		font-weight: 600;
		color: var(--dx-accent-ink);
	}
	.tip {
		position: absolute;
		z-index: 2;
		inset-block-start: calc(100% + 2px);
		inline-size: max-content;
		max-inline-size: 220px;
		padding: 4px 8px;
		border: 1px solid var(--dx-line-2);
		background: var(--dx-pane-solid);
		font-size: 12px;
		color: var(--dx-ink);
		pointer-events: none;
		display: none;
	}
	.first .tip {
		inset-inline-start: 0;
	}
	.last .tip {
		inset-inline-end: 0;
	}
	.stop:hover .tip,
	.stop:focus-visible .tip {
		display: block;
	}
	/* each stop's transform stacks it on its own, so lift the one showing its tooltip over the stops after it, whose
	   chapter titles sit just under a tooltip when the rows are tight */
	.stops li:has(.stop:hover, .stop:focus-visible) {
		z-index: 1;
	}
	.detail {
		display: grid;
		gap: 16px;
		padding: 20px 24px;
		border: 1px solid var(--dx-line-2);
		background: var(--dx-pane-solid);
	}
	.detail header {
		display: flex;
		flex-wrap: wrap;
		align-items: baseline;
		gap: 4px 12px;
	}
	.detail .t {
		font-size: 15px;
		font-weight: 600;
		color: var(--dx-ink);
	}
	.detail .dx-label {
		display: inline-flex;
		align-items: center;
		gap: 5px;
	}
	.sw {
		display: inline-block;
		inline-size: 10px;
		block-size: 10px;
		background: var(--dx-accent);
	}
	.sw.notStarted {
		background: none;
		box-shadow: inset 0 0 0 1px var(--dx-line-3);
	}
	.acts {
		display: flex;
		flex-wrap: wrap;
		gap: 10px;
	}
	.units {
		list-style: none;
		margin: 0;
		padding: 0;
		display: grid;
		grid-template-columns: repeat(auto-fill, minmax(220px, 1fr));
		gap: 4px;
	}
	.member {
		display: flex;
		align-items: center;
		gap: 8px;
		inline-size: 100%;
		padding: 6px 8px;
		border: 1px solid var(--dx-line);
		background: var(--dx-sunk);
		color: var(--dx-ink);
		font-size: 13px;
		text-align: start;
		cursor: pointer;
	}
</style>
